//! The X11 connection owns the overlay, grabs and pixmap. Dropping it releases all three.
use crate::{
    chrome::{self, Action, Buttons},
    protocol::{Outcome, Rect},
    selector::{self, Key, Mods, Response, Selector},
    settings::QuickActions,
};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::{Connection, RequestConnection},
    protocol::{
        Event,
        render::{Color, ConnectionExt as _, CreatePictureAux, PictOp, Transform},
        xinput::{self, ConnectionExt as _},
        xkb::{self, ConnectionExt as _},
        xproto::*,
    },
    rust_connection::RustConnection,
    wrapper::GrabServer,
};

type Error = Box<dyn std::error::Error>;

/// Use the base symbol in the event's XKB group. The selector handles modifiers separately.
fn shortcut_keysym(event: &KeyPressEvent, first: Keycode, keys: &[xkb::KeySymMap]) -> Option<xkeysym::Keysym> {
    let key = keys.get(usize::from(event.detail.checked_sub(first)?))?;
    let groups = key.group_info & 0x0f;
    if groups == 0 {
        return None;
    }
    // XkbGroupForCoreState reads the group from bits 13 and 14. A key such as Space
    // can define fewer groups than the keyboard and specify how to map the others.
    let requested = ((event.state.bits() >> 13) & 3) as u8;
    let group = match xkb::GroupsWrap::from(key.group_info & 0xc0) {
        _ if requested < groups => requested,
        xkb::GroupsWrap::CLAMP_INTO_RANGE => groups - 1,
        xkb::GroupsWrap::REDIRECT_INTO_RANGE => {
            let target = (key.group_info >> 4) & 3;
            if target < groups { target } else { 0 }
        }
        _ => requested % groups,
    };
    key.syms.get(usize::from(group) * usize::from(key.width)).copied().map(xkeysym::Keysym::new)
}

struct Overlay {
    scale: f32,
    quick: QuickActions,
    sel: Selector,
    buttons: Buttons,
}

impl Overlay {
    fn new(mut sel: Selector, scale: f32, quick: QuickActions, buttons: Buttons) -> Self {
        sel.last_pixel_is_edge = true;
        sel.instant = quick.any();
        Self { scale, quick, sel, buttons }
    }

    fn key(&mut self, sym: xkeysym::Keysym, event: KeyPressEvent) -> Response {
        let ctrl_only = event.state
            & (KeyButMask::CONTROL | KeyButMask::SHIFT | KeyButMask::MOD1 | KeyButMask::MOD4 | KeyButMask::MOD5)
            == KeyButMask::CONTROL;
        let plain = (event.state & (KeyButMask::CONTROL | KeyButMask::MOD1 | KeyButMask::MOD4)).bits() == 0;
        let Some(key) = selector::from_keysym(sym, ctrl_only, plain) else {
            return Response::Ignored;
        };
        if event.response_type & 127 == KEY_RELEASE_EVENT {
            if key == Key::Space {
                self.sel.space_up();
            }
            return Response::Ignored;
        }
        self.sel.key(
            key,
            Mods { shift: event.state.contains(KeyButMask::SHIFT), ctrl: event.state.contains(KeyButMask::CONTROL) },
        )
    }

    fn bar(&self) -> chrome::BarLayout {
        chrome::BarLayout::place(self.sel.rect(), self.sel.bounds(), self.buttons, self.scale)
    }

    /// The action button under `p` (image pixels of the active screen), while the bar shows.
    fn button_at(&self, p: (i32, i32)) -> Option<usize> {
        self.sel.selected.then(|| self.bar().button_at(p)).flatten()
    }
}

/// All resources live on a private connection, including the input grabs.
struct Frame<'a> {
    c: &'a RustConnection,
    original: Pixmap,
    argb: Pixmap,
    dim: Pixmap,
    frame: Pixmap,
    picture: u32,
    zoom: u32,
    sprite_format: u32,
    sprite_gc: Gcontext,
    gc: Gcontext,
    window: Window,
    width: u16,
    height: u16,
}

fn grab_keyboard(c: &RustConnection, root: Window) -> Result<(), Error> {
    let grab = || c.grab_keyboard(false, root, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC);
    let mut status = grab()?.reply()?.status;
    if status == GrabStatus::ALREADY_GRABBED {
        // The tray or window manager can hold a passive grab until the shortcut
        // comes up. XI 2.1 delivers releases even while another client owns input.
        let version = c.xinput_xi_query_version(2, 1)?.reply()?;
        if (version.major_version, version.minor_version) >= (2, 1) {
            let deviceid = xinput::Device::ALL_MASTER.into();
            let releases = xinput::EventMask { deviceid, mask: vec![xinput::XIEventMask::RAW_KEY_RELEASE] };
            c.xinput_xi_select_events(root, &[releases])?.check()?;
            loop {
                let keys = c.query_keymap()?.reply()?.keys;
                status = grab()?.reply()?.status;
                if status != GrabStatus::ALREADY_GRABBED || keys == [0; 32] {
                    break;
                }
                if let Event::Error(error) = c.wait_for_event()? {
                    return Err(format!("X11 keyboard grab: {error:?}").into());
                }
            }
            c.xinput_xi_select_events(root, &[xinput::EventMask { deviceid, mask: vec![] }])?;
        }
    }
    if status != GrabStatus::SUCCESS {
        return Err(format!("could not grab X11 keyboard ({status:?})").into());
    }
    Ok(())
}

// A higher window can receive the pointer ungrab event instead of the listener.
// Ignore unmapped windows and those entirely outside the screen.
fn listener_covered(c: &RustConnection, screen: &Screen, window: Window) -> Result<bool, Error> {
    let stack = c.query_tree(screen.root)?.reply()?.children;
    for above in stack.into_iter().rev().take_while(|id| *id != window) {
        if !c.get_window_attributes(above)?.reply().is_ok_and(|attrs| attrs.map_state == MapState::VIEWABLE) {
            continue;
        }
        let Ok(bounds) = c.get_geometry(above)?.reply() else { continue };
        let (x, y) = (i32::from(bounds.x), i32::from(bounds.y));
        let borders = 2 * i32::from(bounds.border_width);
        if x < i32::from(screen.width_in_pixels) && x + i32::from(bounds.width) + borders > 0
            && y < i32::from(screen.height_in_pixels) && y + i32::from(bounds.height) + borders > 0
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn grab_pointer(c: &RustConnection, screen: &Screen) -> Result<bool, Error> {
    let root = screen.root;
    let grab = || -> Result<bool, Error> {
        let status = c
            .grab_pointer(false, root, EventMask::NO_EVENT, GrabMode::ASYNC, GrabMode::ASYNC, NONE, NONE, CURRENT_TIME)?
            .reply()?.status;
        match status {
            GrabStatus::SUCCESS => Ok(true),
            GrabStatus::ALREADY_GRABBED => Ok(false),
            _ => Err(format!("could not grab X11 pointer ({status:?})").into()),
        }
    };
    if grab()? {
        return Ok(true);
    }

    // Let the popup dismiss on focus loss without showing the selector yet.
    let window = c.generate_id()?;
    c.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY))?.check()?;
    c.create_window(
        0, window, root, 0, 0, screen.width_in_pixels, screen.height_in_pixels, 0, WindowClass::INPUT_ONLY, 0,
        &CreateWindowAux::new().override_redirect(1).event_mask(
            EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW | EventMask::FOCUS_CHANGE | EventMask::PROPERTY_CHANGE,
        ),
    )?.check()?;
    // A CLI capture has no shortcut timestamp. Use the server's PropertyNotify
    // time for both focus requests so a newer focus change takes precedence.
    let name = Atom::from(AtomEnum::WM_NAME);
    c.change_property(PropMode::APPEND, window, name, AtomEnum::STRING, 8, 0, &[])?.check()?;
    c.map_window(window)?.check()?;
    let mut restore = None;
    let result = (|| {
        while !grab()? {
            if !c.query_pointer(root)?.reply()?.same_screen {
                return Ok(false);
            }
            match c.wait_for_event()? {
                Event::PropertyNotify(e) if e.window == window && e.atom == name && restore.is_none() => {
                    // Timestamps can tie. Keep the read and write atomic, never the event wait.
                    let guard = GrabServer::grab(c)?;
                    let previous = c.get_input_focus()?;
                    let focus = c.set_input_focus(InputFocus::POINTER_ROOT, window, e.time)?;
                    drop(guard);
                    let current = c.get_input_focus()?.reply()?;
                    focus.check()?;
                    // X11 silently ignores stale focus requests.
                    if current.focus != window {
                        return Ok(false);
                    }
                    restore = Some((previous.reply()?, e.time));
                    crate::trace("x11-waiting-for-pointer");
                }
                Event::MapNotify(_) | Event::ConfigureNotify(_) | Event::CirculateNotify(_) => {
                    if listener_covered(c, screen, window)? {
                        return grab();
                    }
                }
                Event::FocusOut(event) if event.event == window => return Ok(false),
                Event::KeyPress(event) => {
                    let key = c.get_keyboard_mapping(event.detail, 1)?.reply()?;
                    if key.keysyms.contains(&xkeysym::key::Escape) {
                        return Ok(false);
                    }
                }
                Event::Error(error) => return Err(format!("X11 pointer grab: {error:?}").into()),
                _ => {}
            }
        }
        Ok(true)
    })();
    // Leave newer focus choices alone. The former window may have closed.
    if let Some((previous, time)) = restore {
        let _guard = GrabServer::grab(c)?;
        if c.get_input_focus()?.reply()?.focus == window {
            c.set_input_focus(previous.revert_to, previous.focus, time)?.ignore_error();
        }
    }
    c.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT))?;
    // Finish restoring focus before cancellation drops the X11 connection.
    c.destroy_window(window)?.check()?;
    result
}

/// Keep the full screenshot on the X server. Reading it into each short-lived capture
/// thread leaves full-display buffers in the resident tray's allocator arenas.
fn read_pixels(c: &RustConnection, argb: Pixmap, [x, y, right, bottom]: Rect) -> Result<image::RgbaImage, Error> {
    let (w, h) = (u16::try_from(right - x)?, u16::try_from(bottom - y)?);
    let mut pixels = c.get_image(ImageFormat::Z_PIXMAP, argb, x.try_into()?, y.try_into()?, w, h, u32::MAX)?.reply()?.data;
    let little = c.setup().image_byte_order == ImageOrder::LSB_FIRST;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        if little {
            pixel.swap(0, 2);
        } else {
            pixel.rotate_left(1);
        }
        pixel[3] = 255;
    }
    image::RgbaImage::from_raw(w.into(), h.into(), pixels).ok_or_else(|| "invalid X11 image size".into())
}

impl Frame<'_> {
    fn sprite(&self, destination: u32, x: i32, y: i32, sprite: chrome::Sprite) -> Result<(), Error> {
        let (w, h) = (u16::try_from(sprite.width)?, u16::try_from(sprite.height)?);
        let pixmap = self.c.generate_id()?;
        let picture = self.c.generate_id()?;
        self.c.create_pixmap(32, pixmap, self.original, w, h)?;
        let mut pixels = sprite.rgba;
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        use x11rb::image::{BitsPerPixel, Image, ImageOrder::LsbFirst, ScanlinePad};
        let image = Image::new(w, h, ScanlinePad::Pad32, 32, BitsPerPixel::B32, LsbFirst, pixels.into())?;
        image.put(self.c, pixmap, self.sprite_gc, 0, 0)?;
        self.c.render_create_picture(picture, pixmap, self.sprite_format, &CreatePictureAux::new())?;
        self.c.render_composite(
            PictOp::OVER,
            picture,
            NONE,
            destination,
            0,
            0,
            0,
            0,
            (x - sprite.inset) as i16,
            (y - sprite.inset) as i16,
            w,
            h,
        )?;
        self.c.render_free_picture(picture)?;
        self.c.free_pixmap(pixmap)?;
        Ok(())
    }

    fn fill(&self, color: u32, rectangles: &[Rectangle]) -> Result<(), Error> {
        let [_, r, g, b] = color.to_be_bytes();
        let color =
            Color { red: u16::from(r) * 257, green: u16::from(g) * 257, blue: u16::from(b) * 257, alpha: u16::MAX };
        self.c.render_fill_rectangles(PictOp::SRC, self.picture, color, rectangles)?;
        Ok(())
    }

    fn outline(&self, [x, y, right, bottom]: Rect, color: u32, line: u32) -> Result<(), Error> {
        let rect = |x: i32, y: i32, w: u16, h: u16| Rectangle { x: x as i16, y: y as i16, width: w, height: h };
        let (w, h) = ((right - x) as u16, (bottom - y) as u16);
        let line = line as u16;
        self.fill(color, &[rect(x, y, w, line), rect(x, bottom - 1, w, line), rect(x, y, line, h), rect(right - 1, y, line, h)])
    }

    fn draw(&self, overlay: &Overlay) -> Result<(), Error> {
        let c = self.c;
        let sel = &overlay.sel;
        let k = overlay.scale;
        let line = k.round().max(1.) as u32;
        c.copy_area(self.dim, self.frame, self.gc, 0, 0, 0, 0, self.width, self.height)?;
        let live = sel.live();
        if let Some([x, y, right, bottom]) = live {
            c.copy_area(
                self.original,
                self.frame,
                self.gc,
                x as i16,
                y as i16,
                x as i16,
                y as i16,
                (right - x) as u16,
                (bottom - y) as u16,
            )?;
        }
        if let Some(guides) = sel.guides() {
            self.fill(0xe07a95, &guides.map(|[x, y, right, bottom]| Rectangle {
                x: x as i16, y: y as i16, width: (right - x) as u16, height: (bottom - y) as u16,
            }))?;
        }
        if let Some([x, y, right, bottom]) = live {
            let (w, h) = (right - x, bottom - y);
            self.outline([x, y, right, bottom], 0xe07a95, line)?;
            let badge = chrome::badge(k, &format!("{w} × {h}"));
            let above = y - (6. * k) as i32 - badge.height as i32;
            let bx = x.min(i32::from(self.width) - badge.width as i32).max(0);
            self.sprite(self.picture, bx, if above >= 0 { above } else { y + (6. * k) as i32 }, badge)?;
        }
        if sel.selected {
            let (x, y) = overlay.bar().origin;
            self.sprite(self.picture, x, y, chrome::bar(k, overlay.buttons, sel.hot, sel.focus, sel.pressed))?;
        } else if sel.toggles.loupe {
            let (px, py) = sel.cursor;
            let cell = (8. * k).round().max(2.) as i32;
            let side = 15 * cell;
            let gap = (20. * k) as i32;
            let label = (48. * k) as i32;
            let x = if px + gap + side <= self.width.into() { px + gap } else { px - gap - side };
            let y = if py + gap + side + label <= self.height.into() { py + gap } else { py - gap - side - label };
            let one = 1 << 16;
            let transform = Transform {
                matrix11: one / cell,
                matrix13: (px - 7) * one,
                matrix22: one / cell,
                matrix23: (py - 7) * one,
                matrix33: one,
                ..Default::default()
            };
            c.render_set_picture_transform(self.zoom, transform)?;
            c.render_composite(
                PictOp::SRC,
                self.zoom,
                NONE,
                self.picture,
                0,
                0,
                0,
                0,
                x as i16,
                y as i16,
                side as u16,
                side as u16,
            )?;
            self.outline([x, y, x + side, y + side], 0xe07a95, line)?;
            let px_sample = px.clamp(0, i32::from(self.width) - 1);
            let py_sample = py.clamp(0, i32::from(self.height) - 1);
            let pixel = read_pixels(c, self.argb, [px_sample, py_sample, px_sample + 1, py_sample + 1])?;
            let [r, g, b, _] = pixel.get_pixel(0, 0).0;
            let [mr, mg, mb] = chrome::marker_on([r, g, b]);
            self.outline(
                [x + 7 * cell, y + 7 * cell, x + 8 * cell, y + 8 * cell],
                u32::from_be_bytes([0, mr, mg, mb]),
                line,
            )?;
            self.sprite(self.picture, x, y + side + (4. * k) as i32, chrome::loupe_badge(k, px, py, [r, g, b]))?;
        }
        c.copy_area(self.frame, self.window, self.gc, 0, 0, 0, 0, self.width, self.height)?;
        c.flush()?;
        Ok(())
    }
}

/// Capture and input both use RandR root-window pixels, including on scaled desktops.
pub fn capture(
    include_cursor: bool,
    quick: QuickActions,
    last_for: impl FnOnce(&str) -> Option<Rect>,
    on_ready: impl FnOnce(),
    mut on_selection: impl FnMut(&image::RgbaImage, Rect, (i32, i32)),
) -> Result<(Outcome, (i32, i32), String, u32), Error> {
    use x11rb::protocol::randr::ConnectionExt as _;
    let (c, index) = x11rb::connect(None)?;
    let root = c.setup().roots[index].root;
    let pointer = c.query_pointer(root)?;
    let monitors = c.randr_get_monitors(root, true)?.reply()?;
    let pointer = pointer.reply()?;
    let position = (i32::from(pointer.root_x), i32::from(pointer.root_y));
    let monitor = monitors
        .monitors
        .iter()
        .find(|m| {
            let (x, y) = (position.0 - i32::from(m.x), position.1 - i32::from(m.y));
            (0..i32::from(m.width)).contains(&x) && (0..i32::from(m.height)).contains(&y)
        })
        .ok_or("no X11 monitor under the pointer")?;
    let origin = (i32::from(monitor.x), i32::from(monitor.y));
    let size = (u32::from(monitor.width), u32::from(monitor.height));
    let freeze_span = crate::debug::span("x11.freeze");
    let Some(buffers) = freeze(&c, index, origin, size, include_cursor)? else {
        return Ok((Outcome::Cancel, origin, String::new(), 0));
    };
    freeze_span.finish_with(|| format!("{}x{} cursor={include_cursor}", size.0, size.1));
    let name = String::from_utf8_lossy(&c.get_atom_name(monitor.name)?.reply()?.name).into_owned();
    let resources = c.get_property(false, root, AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING, 0, u32::MAX)?.reply()?;
    let scale = String::from_utf8_lossy(&resources.value)
        .lines()
        .find_map(|line| line.strip_prefix("Xft.dpi:")?.trim().parse::<f32>().ok().map(|dpi| dpi / 96.))
        .filter(|scale| scale.is_finite() && *scale > 0.)
        .unwrap_or(1.);
    let targets_span = crate::debug::span("x11.window_targets");
    let targets = window_targets(&c, root, origin, size)?;
    targets_span.finish_with(|| format!("targets={}", targets.len()));
    let sel = Selector::new(
        (i32::from(monitor.width), i32::from(monitor.height)),
        targets,
        last_for(&name),
        (3. * scale).round() as i32,
    );
    let overlay = Overlay::new(sel, scale, quick, Buttons::saved());
    let anchor = ((origin.0 as f32 / scale) as i32, (origin.1 as f32 / scale) as i32);
    let (outcome, input_time) = select(&buffers, overlay, on_ready, |image, region| on_selection(image, region, anchor))?;
    Ok((outcome, anchor, name, input_time))
}

/// EWMH orders clients bottom to top. Translate their bare client coordinates to the
/// root because a window manager can put each client inside its own decoration window.
fn window_targets(c: &RustConnection, root: Window, origin: (i32, i32), size: (u32, u32)) -> Result<Vec<Rect>, Error> {
    let atom = c.intern_atom(false, b"_NET_CLIENT_LIST_STACKING")?.reply()?.atom;
    let reply = c.get_property(false, root, atom, AtomEnum::WINDOW, 0, u32::MAX)?.reply()?;
    let windows: Vec<_> = reply.value32().into_iter().flatten().collect();
    let mut requests = Vec::with_capacity(windows.len());
    for window in windows.into_iter().rev() {
        requests.push((
            c.get_window_attributes(window)?,
            c.get_geometry(window)?,
            c.translate_coordinates(window, root, 0, 0)?,
        ));
    }
    let (w, h) = (size.0 as i32, size.1 as i32);
    let mut targets = Vec::new();
    for (attributes, geometry, position) in requests {
        // A client may disappear between the stacking-list and geometry replies.
        let (Ok(attributes), Ok(geometry), Ok(position)) = (attributes.reply(), geometry.reply(), position.reply())
        else {
            continue;
        };
        if attributes.map_state != MapState::VIEWABLE {
            continue;
        }
        let (x, y) = (i32::from(position.dst_x) - origin.0, i32::from(position.dst_y) - origin.1);
        let r = [x.max(0), y.max(0), (x + i32::from(geometry.width)).min(w), (y + i32::from(geometry.height)).min(h)];
        if r[2] - r[0] > 8 && r[3] - r[1] > 8 {
            targets.push(r)
        }
    }
    targets.push([0, 0, w, h]);
    Ok(targets)
}

fn freeze(
    c: &RustConnection,
    index: usize,
    origin: (i32, i32),
    size: (u32, u32),
    include_cursor: bool,
) -> Result<Option<Frame<'_>>, Error> {
    let screen = &c.setup().roots[index];
    let (w, h) = (u16::try_from(size.0)?, u16::try_from(size.1)?);
    let depth = screen.root_depth;
    let win = c.generate_id()?;
    let pixmap = c.generate_id()?;
    let gc = c.generate_id()?;
    let create_original = c.create_pixmap(depth, pixmap, screen.root, w, h)?;
    let create_gc = c.create_gc(
        gc,
        pixmap,
        &CreateGCAux::new().graphics_exposures(0).subwindow_mode(SubwindowMode::INCLUDE_INFERIORS),
    )?;
    // Freeze on the X server. It can display its own copy before this process reads the pixels.
    let freeze = c.copy_area(screen.root, pixmap, gc, origin.0.try_into()?, origin.1.try_into()?, 0, 0, w, h)?;
    let pointer = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
    let mask = pointer | EventMask::KEY_PRESS | EventMask::KEY_RELEASE | EventMask::EXPOSURE;
    c.prefetch_extension_information(xkb::X11_EXTENSION_NAME)?;
    c.create_window(
        depth,
        win,
        screen.root,
        origin.0.try_into()?,
        origin.1.try_into()?,
        w,
        h,
        0,
        WindowClass::INPUT_OUTPUT,
        screen.root_visual,
        &CreateWindowAux::new().override_redirect(1).event_mask(mask),
    )?
    .check()?;
    // Negotiate XKB before mapping the window so even queued events carry the layout.
    let xkb = c.xkb_use_extension(1, 0)?;
    let formats = c.render_query_pict_formats()?.reply()?;
    if !xkb.reply()?.supported {
        return Err("XKB 1.0 is required for capture shortcuts".into());
    }
    create_original.check()?;
    create_gc.check()?;
    freeze.check()?;
    crate::trace("x11-frozen-pixmap");
    let format = formats.screens[index]
        .depths
        .iter()
        .flat_map(|d| &d.visuals)
        .find(|v| v.visual == screen.root_visual)
        .ok_or("missing root picture format")?
        .format;
    let sprite_format = formats
        .formats
        .iter()
        .find(|f| {
            f.depth == 32
                && f.direct.alpha_mask == 255
                && (f.direct.alpha_shift, f.direct.red_shift, f.direct.green_shift, f.direct.blue_shift)
                    == (24, 16, 8, 0)
        })
        .ok_or("missing ARGB32 picture format")?
        .id;
    let dim = c.generate_id()?;
    let frame = c.generate_id()?;
    let dim_picture = c.generate_id()?;
    let picture = c.generate_id()?;
    let zoom = c.generate_id()?;
    let argb = c.generate_id()?;
    let sprite_gc = c.generate_id()?;
    c.create_pixmap(32, argb, screen.root, w, h)?;
    let readback = c.generate_id()?;
    c.render_create_picture(readback, argb, sprite_format, &CreatePictureAux::new())?;
    c.create_gc(sprite_gc, argb, &CreateGCAux::new())?;
    for (id, pic) in [(dim, dim_picture), (frame, picture)] {
        c.create_pixmap(depth, id, screen.root, w, h)?;
        c.render_create_picture(pic, id, format, &CreatePictureAux::new())?;
    }
    c.render_create_picture(zoom, pixmap, format, &CreatePictureAux::new())?;
    c.render_set_picture_filter(zoom, b"nearest", &[])?;
    let buffers = Frame {
        c,
        original: pixmap,
        argb,
        dim,
        frame,
        picture,
        zoom,
        sprite_format,
        sprite_gc,
        gc,
        window: win,
        width: w,
        height: h,
    };
    if include_cursor {
        use x11rb::protocol::xfixes::ConnectionExt as _;
        c.xfixes_query_version(5, 0)?.reply()?;
        let cursor = c.xfixes_get_cursor_image()?.reply()?;
        let rgba = cursor
            .cursor_image
            .into_iter()
            .flat_map(|argb| {
                let [a, r, g, b] = argb.to_be_bytes();
                [r, g, b, a]
            })
            .collect();
        buffers.sprite(
            zoom,
            i32::from(cursor.x) - i32::from(cursor.xhot) - origin.0,
            i32::from(cursor.y) - i32::from(cursor.yhot) - origin.1,
            chrome::Sprite { width: cursor.width.into(), height: cursor.height.into(), inset: 0, rgba },
        )?;
    }
    c.copy_area(pixmap, dim, gc, 0, 0, 0, 0, w, h)?;
    c.render_fill_rectangles(
        PictOp::OVER,
        dim_picture,
        Color { red: 0, green: 0, blue: 0, alpha: 0x5959 },
        &[Rectangle { x: 0, y: 0, width: w, height: h }],
    )?;
    c.change_window_attributes(win, &ChangeWindowAttributesAux::new().background_pixmap(dim))?;
    grab_keyboard(c, screen.root)?;
    if !grab_pointer(c, screen)? {
        return Ok(None);
    }
    // Transfer the pointer grab once the visible selector can receive it.
    c.map_window(win)?;
    let pointer_grab = c.grab_pointer(false, win, pointer, GrabMode::ASYNC, GrabMode::ASYNC, win, NONE, CURRENT_TIME)?;
    // XRender converts the root visual (including 16-bit RGB) into one known readback layout.
    c.render_composite(PictOp::SRC, zoom, NONE, readback, 0, 0, 0, 0, 0, 0, w, h)?;
    c.render_free_picture(readback)?;
    let status = pointer_grab.reply()?.status;
    if status != GrabStatus::SUCCESS {
        return Err(format!("could not grab X11 pointer ({status:?})").into());
    }
    Ok(Some(buffers))
}

fn select(
    buffers: &Frame<'_>, mut overlay: Overlay, on_ready: impl FnOnce(),
    mut on_selection: impl FnMut(&image::RgbaImage, Rect),
) -> Result<(Outcome, u32), Error> {
    let c = buffers.c;
    let keys = c.send_trait_request_with_reply(xkb::GetMapRequest {
        device_spec: xkb::ID::USE_CORE_KBD.into(),
        full: xkb::MapPart::KEY_SYMS,
        ..Default::default()
    })?;
    let pos = c.query_pointer(buffers.window)?.reply()?;
    let keys = keys.reply()?;
    let symbols = keys.map.syms_rtrn.ok_or("missing XKB key symbols")?;
    overlay.sel.pointer_move((pos.win_x.into(), pos.win_y.into()), None);
    crate::trace("x11-selector-ready");
    let mut draw_stats = crate::debug::FrameStats::new("x11.draw");
    {
        let timer = crate::debug::start_frame();
        buffers.draw(&overlay)?;
        draw_stats.record_with(timer, || format!("{}x{} initial=true", buffers.width, buffers.height));
    }
    c.change_window_attributes(buffers.window, &ChangeWindowAttributesAux::new().background_pixmap(buffers.frame))?;
    c.flush()?;
    on_ready();
    let mut response = Response::Ignored;
    let mut input_time = 0;
    let mut pending = None;
    let mut crop: Option<(Rect, image::RgbaImage)> = None;
    loop {
        match response {
            Response::Cancel => return Ok((Outcome::Cancel, input_time)),
            Response::PickColor((px, py)) => {
                let x = px.clamp(0, i32::from(buffers.width) - 1);
                let y = py.clamp(0, i32::from(buffers.height) - 1);
                let pixel = read_pixels(c, buffers.argb, [x, y, x + 1, y + 1])?;
                let [r, g, b, _] = pixel.get_pixel(0, 0).0;
                return Ok((Outcome::Color(chrome::format_hex([r, g, b])), input_time));
            }
            Response::Quick | Response::Done(_) => {
                crate::trace("selection-finished");
                let r = overlay.sel.rect();
                let image = match crop.take() {
                    Some((rect, image)) if rect == r => image,
                    _ => {
                        let read_span = crate::debug::span("x11.read_pixels");
                        let image = read_pixels(c, buffers.argb, r)?;
                        read_span.finish_with(|| format!("{}x{} preread=false", image.width(), image.height()));
                        image
                    }
                };
                crate::trace("crop-finished");
                return Ok((match response {
                    Response::Done(Action::Copy) => Outcome::Copy(image, r),
                    Response::Done(Action::Save) => Outcome::Save(image, r),
                    Response::Done(Action::Edit) => Outcome::Edit(image, r),
                    _ => Outcome::Quick(image, r, overlay.quick),
                }, input_time));
            }
            Response::Cursor | Response::Redraw => {
                let timer = crate::debug::start_frame();
                buffers.draw(&overlay)?;
                draw_stats.record_with(timer, || format!("{}x{}", buffers.width, buffers.height));
                // The frozen pixmap is immutable. Read settled selections while the
                // action bar is visible, keeping Edit/Copy/Save free of X11 readback.
                if overlay.sel.selected {
                    let rect = overlay.sel.rect();
                    if crop.as_ref().map(|(r, _)| *r) != Some(rect) {
                        let read_span = crate::debug::span("x11.read_pixels");
                        let image = read_pixels(c, buffers.argb, rect)?;
                        read_span.finish_with(|| format!("{}x{} preread=true", image.width(), image.height()));
                        on_selection(&image, rect);
                        crop = Some((rect, image));
                    }
                } else {
                    crop = None;
                }
            }
            Response::Ignored => {}
        }
        let mut event = match pending.take() {
            Some(event) => event,
            None => c.wait_for_event()?,
        };
        // A mouse can deliver hundreds of motions per frame. Keep the newest position,
        // but never consume a button or key transition out of order.
        while matches!(event, Event::MotionNotify(_)) {
            match c.poll_for_event()? {
                Some(next @ Event::MotionNotify(_)) => event = next,
                next => {
                    pending = next;
                    break;
                }
            }
        }
        // Preserve the server timestamp of the input that confirms Edit across the
        // process handoff, so the window manager can apply its normal focus policy.
        match &event {
            Event::ButtonPress(e) | Event::ButtonRelease(e) => input_time = e.time,
            Event::KeyPress(e) | Event::KeyRelease(e) => input_time = e.time,
            _ => {}
        }
        response = match event {
            Event::Expose(e) if e.count == 0 => {
                c.copy_area(buffers.frame, buffers.window, buffers.gc, 0, 0, 0, 0, buffers.width, buffers.height)?;
                c.flush()?;
                Response::Ignored
            }
            Event::MotionNotify(e) => {
                let p = (e.event_x.into(), e.event_y.into());
                overlay.sel.pointer_move(p, overlay.button_at(p))
            }
            Event::ButtonPress(e) | Event::ButtonRelease(e) if e.detail == 1 => {
                let p = (e.event_x.into(), e.event_y.into());
                let hit = overlay.button_at(p);
                if e.response_type & 127 == BUTTON_PRESS_EVENT {
                    overlay.sel.pointer_down(p, hit)
                } else {
                    overlay.sel.pointer_up(p, hit)
                }
            }
            Event::ButtonPress(e) if e.detail == 3 => overlay.sel.right_down(),
            Event::ButtonRelease(e) if e.detail == 3 => overlay.sel.right_up(),
            Event::KeyPress(e) | Event::KeyRelease(e) => {
                shortcut_keysym(&e, keys.first_key_sym, &symbols).map_or(Response::Ignored, |sym| overlay.key(sym, e))
            }
            Event::Error(e) => return Err(format!("X11 overlay: {e:?}").into()),
            _ => Response::Ignored,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selector(targets: Vec<Rect>) -> Selector {
        let sel = Selector::with((320, 240), targets, None, 3, selector::Toggles { snap: true, ..Default::default() });
        Overlay::new(sel, 1., QuickActions { copy: false, save: true }, Buttons::Labeled).sel
    }

    #[test]
    fn drag_includes_only_the_edges_it_reaches() {
        for (start, end, expected) in [
            ((0, 0), (319, 239), [0, 0, 320, 240]),
            ((319, 239), (10, 20), [10, 20, 320, 240]),
            ((10, 20), (319, 100), [10, 20, 320, 100]),
            ((10, 20), (100, 239), [10, 20, 100, 240]),
            ((10, 20), (318, 238), [10, 20, 318, 238]),
        ] {
            let mut s = selector(vec![]);
            s.pointer_down(start, None);
            s.pointer_move(end, None);
            assert_eq!(s.live(), Some(expected));
            assert_eq!(s.pointer_up(end, None), Response::Quick);
            assert_eq!(s.rect(), expected);
        }
    }

    #[test]
    fn clicks_at_the_edge_use_the_press_location_and_pointer_distance() {
        let target = [290, 205, 320, 240];
        for (start, end, expected) in [
            ((319, 239), (319, 239), target),
            ((316, 236), (319, 239), target),
            ((319, 239), (316, 236), target),
            ((315, 235), (319, 239), [315, 235, 320, 240]),
        ] {
            let mut s = selector(vec![target]);
            s.pointer_down(start, None);
            assert_eq!(s.pointer_up(end, None), Response::Quick);
            assert_eq!(s.rect(), expected);
        }
    }

    #[test]
    fn space_without_motion_keeps_edge_clicks_within_slop() {
        let target = [290, 205, 320, 240];
        for (start, end) in [((316, 236), (319, 239)), ((319, 239), (316, 236))] {
            for release_space in [true, false] {
                let mut s = selector(vec![target]);
                s.pointer_down(start, None);
                s.pointer_move(end, None);
                s.key(Key::Space, Mods::default());
                if release_space {
                    s.space_up();
                }
                s.pointer_up(end, None);
                assert_eq!(s.live(), Some(target));
            }
        }
    }

    #[test]
    fn clamped_reverse_drag_tracks_one_pixel_of_pointer_motion() {
        for (release_space, expected) in [(true, [279, 219, 320, 240]), (false, [279, 219, 319, 239])] {
            let mut s = selector(vec![]);
            s.pointer_down((70, 40), None);
            s.pointer_move((30, 20), None);
            s.key(Key::Space, Mods::default());
            s.pointer_move((319, 239), None);
            assert_eq!(s.rect(), [280, 220, 320, 240]);
            if release_space {
                s.space_up();
            }
            s.pointer_up((318, 238), None);
            assert_eq!(s.live(), Some(expected));
        }
    }

    #[test]
    fn a_reverse_drag_one_pixel_wide_survives_release_at_the_edge() {
        for (corner, edge, expected) in [
            ((69, 20), (319, 100), [319, 100, 320, 120]),
            ((30, 39), (110, 239), [110, 239, 150, 240]),
        ] {
            let mut s = selector(vec![]);
            s.pointer_down((70, 40), None);
            s.pointer_move(corner, None);
            s.key(Key::Space, Mods::default());
            s.pointer_move(edge, None);
            assert_eq!(s.live(), Some(expected));
            s.space_up();
            assert_eq!(s.pointer_up(edge, None), Response::Quick);
            assert_eq!(s.rect(), expected);
        }
    }

    #[test]
    fn a_space_drag_to_the_edge_and_back_returns_to_the_original_region() {
        let mut s = selector(vec![]);
        s.pointer_down((10, 10), None);
        s.pointer_move((30, 30), None);
        s.key(Key::Space, Mods::default());
        s.pointer_move((319, 239), None);
        assert_eq!(s.live(), Some([300, 220, 320, 240]));
        s.pointer_move((30, 30), None);
        assert_eq!(s.live(), Some([10, 10, 30, 30]));
        s.space_up();
        s.pointer_up((30, 30), None);
        assert_eq!(s.rect(), [10, 10, 30, 30]);
    }

    #[test]
    fn space_moves_the_selection_to_the_edge_without_resizing_it() {
        let mut s = selector(vec![]);
        s.pointer_down((10, 10), None);
        s.pointer_move((30, 30), None);
        s.key(Key::Space, Mods::default());
        s.pointer_move((319, 30), None);
        assert_eq!(s.rect(), [300, 10, 320, 30]);
        s.space_up();
        s.pointer_up((319, 30), None);
        assert_eq!(s.rect(), [300, 10, 320, 30]);
    }

    #[test]
    #[ignore = "requires an X server, run under xvfb-run"]
    fn drag_to_the_last_pixel_reads_the_last_row_and_column() -> Result<(), Error> {
        let (c, screen) = x11rb::connect(None)?;
        let root = c.setup().roots[screen].root;
        let (w, h) = (320u16, 240u16);
        let pixmap = c.generate_id()?;
        let gc = c.generate_id()?;
        c.create_pixmap(32, pixmap, root, w, h)?;
        c.create_gc(gc, pixmap, &CreateGCAux::new())?;
        let fill = |color: u32, rect: Rectangle| -> Result<(), Error> {
            c.change_gc(gc, &ChangeGCAux::new().foreground(color))?;
            c.poly_fill_rectangle(pixmap, gc, &[rect])?;
            Ok(())
        };
        fill(0x202020, Rectangle { x: 0, y: 0, width: w, height: h })?;
        fill(0x00ff00, Rectangle { x: 0, y: h as i16 - 1, width: w, height: 1 })?;
        fill(0xff00ff, Rectangle { x: w as i16 - 1, y: 0, width: 1, height: h })?;
        let mut sel = selector(vec![]);
        sel.pointer_down((0, 0), None);
        sel.pointer_move((w as i32 - 1, h as i32 - 1), None);
        sel.pointer_up((w as i32 - 1, h as i32 - 1), None);
        let image = read_pixels(&c, pixmap, sel.rect())?;
        assert_eq!(image.dimensions(), (w.into(), h.into()));
        assert_eq!(image.get_pixel(0, h as u32 - 1).0, [0, 255, 0, 255]);
        assert_eq!(image.get_pixel(w as u32 - 1, 0).0, [255, 0, 255, 255]);
        assert_eq!(image.get_pixel(w as u32 - 1, h as u32 - 1).0, [255, 0, 255, 255]);
        Ok(())
    }

    #[test]
    fn shortcuts_follow_the_layout_in_each_key_event() {
        use xkeysym::Keysym;
        // The bottom-left letter is Z on US and W on French. Each layout has four levels.
        let key = xkb::KeySymMap {
            group_info: 2,
            width: 4,
            syms: vec![Keysym::z.raw(), Keysym::Z.raw(), 0, 0, Keysym::w.raw(), Keysym::W.raw(), 0, 0],
            ..Default::default()
        };
        let keys = [xkb::KeySymMap::default(), key];
        let mut event = KeyPressEvent { detail: 52, ..Default::default() };
        assert_eq!(shortcut_keysym(&event, 51, &keys), Some(Keysym::z));
        event.state = KeyButMask::from(1u16 << 13) | KeyButMask::CONTROL;
        assert_eq!(shortcut_keysym(&event, 51, &keys), Some(Keysym::w));
        event.detail = 51;
        assert_eq!(shortcut_keysym(&event, 51, &keys), None);
    }

    #[test]
    fn shortcuts_use_the_keys_own_group_policy() {
        use xkeysym::Keysym;
        let mut keys = [xkb::KeySymMap {
            group_info: 2,
            width: 1,
            syms: vec![Keysym::w.raw(), Keysym::z.raw()],
            ..Default::default()
        }];
        let third = KeyPressEvent { detail: 25, state: KeyButMask::from(2u16 << 13), ..Default::default() };
        assert_eq!(shortcut_keysym(&third, 25, &keys), Some(Keysym::w));
        keys[0].group_info = 2 | u8::from(xkb::GroupsWrap::CLAMP_INTO_RANGE);
        assert_eq!(shortcut_keysym(&third, 25, &keys), Some(Keysym::z));
        keys[0].group_info = 2 | u8::from(xkb::GroupsWrap::REDIRECT_INTO_RANGE) | (1 << 4);
        assert_eq!(shortcut_keysym(&third, 25, &keys), Some(Keysym::z));
    }

    #[test]
    #[ignore = "requires an X server, run under xvfb-run"]
    fn reads_only_selected_pixels_from_the_frozen_pixmap() -> Result<(), Error> {
        let (c, screen) = x11rb::connect(None)?;
        let pixmap = c.generate_id()?;
        let gc = c.generate_id()?;
        c.create_pixmap(32, pixmap, c.setup().roots[screen].root, 4, 3)?;
        c.create_gc(gc, pixmap, &CreateGCAux::new())?;
        // Off-screen colors with distinct channels expose coordinate and byte-order mistakes.
        for (x, color) in [(0, 0x112233), (2, 0xa0b0c0)] {
            c.change_gc(gc, &ChangeGCAux::new().foreground(color))?;
            c.poly_fill_rectangle(pixmap, gc, &[Rectangle { x, y: 1, width: 2, height: 2 }])?;
        }
        let crop = read_pixels(&c, pixmap, [1, 1, 3, 3])?;
        assert_eq!(crop.dimensions(), (2, 2));
        let row = [0x11, 0x22, 0x33, 255, 0xa0, 0xb0, 0xc0, 255];
        assert_eq!(crop.as_raw(), &row.repeat(2));
        let sample = read_pixels(&c, pixmap, [3, 2, 4, 3])?;
        assert_eq!(sample.as_raw(), &[0xa0, 0xb0, 0xc0, 255]);
        Ok(())
    }

    #[test]
    #[ignore = "requires an X server, run under xvfb-run"]
    fn right_click_cancels_the_x11_overlay_on_release() -> Result<(), Error> {
        let (c, screen) = x11rb::connect(None)?;
        let root = c.setup().roots[screen].root;
        let buffers = freeze(&c, screen, (0, 0), (160, 120), false)?.expect("capture was canceled before mapping");
        let send_button = |response_type: u8, detail: u8, x: i16, y: i16| -> Result<(), Error> {
            let mask = if response_type == BUTTON_PRESS_EVENT {
                EventMask::BUTTON_PRESS
            } else {
                EventMask::BUTTON_RELEASE
            };
            c.send_event(
                false,
                buffers.window,
                mask,
                ButtonPressEvent {
                    response_type,
                    detail,
                    sequence: 0,
                    time: CURRENT_TIME,
                    root,
                    event: buffers.window,
                    child: NONE,
                    root_x: x,
                    root_y: y,
                    event_x: x,
                    event_y: y,
                    state: KeyButMask::default(),
                    same_screen: true,
                },
            )?;
            Ok(())
        };
        // A stray release is ignored; a left drag aborted by right-press + left-release + right-release cancels.
        send_button(BUTTON_RELEASE_EVENT, 3, 20, 20)?;
        send_button(BUTTON_PRESS_EVENT, 1, 20, 20)?;
        send_button(BUTTON_PRESS_EVENT, 3, 60, 60)?;
        send_button(BUTTON_RELEASE_EVENT, 1, 60, 60)?;
        send_button(BUTTON_RELEASE_EVENT, 3, 60, 60)?;
        c.flush()?;

        let sel = Selector::with((160, 120), vec![[0, 0, 160, 120]], None, 3, selector::Toggles { snap: true, ..Default::default() });
        let overlay = Overlay::new(sel, 1., QuickActions { copy: true, save: false }, Buttons::Labeled);
        assert!(matches!(select(&buffers, overlay, || {}, |_, _| {})?.0, Outcome::Cancel));
        Ok(())
    }
}
