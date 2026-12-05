//! The capture screen on Wayland, covering every monitor.
//!
//! Wayland doesn't let an app place a window on a chosen monitor, read the pointer, or list
//! other windows, so the GPUI capture screen used on X11 and macOS can't work here (one window,
//! on whatever monitor the compositor picks). Instead, like other Wayland screenshot tools:
//! - each output is captured at its native resolution with wlr-screencopy (sway, Hyprland,
//!   river, COSMIC), or the desktop portal's screenshot is cut up per output (GNOME, KDE);
//! - each output gets its own full-screen surface: a layer-shell overlay where the compositor
//!   has it, else a toplevel made full screen on that output (GNOME);
//! - drawing happens on the CPU into shared-memory buffers at the capture's own resolution,
//!   scaled to the output by wp_viewporter. Portal captures are resampled when the desktop
//!   raster and the output use different scales.
//! A selection lives on the output where its drag started. Keys match the other platforms:
//! Enter copies, Tab/Space work the buttons, R repeats the last region, Space while dragging
//! moves it, arrows move it (Shift resizes, Ctrl steps 10 px), Escape or right-click cancels.

use crate::{
    chrome::{self, Sprite},
    protocol::{Rect, Report},
    selector::{Key, Mods, Response, Selector},
    settings,
};
use image::RgbaImage;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer,
    delegate_registry, delegate_seat, delegate_shm, delegate_simple, delegate_xdg_shell,
    delegate_xdg_window,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState, SimpleGlobal},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        xdg::{
            XdgShell,
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::{Shm, ShmHandler, slot::{Buffer, SlotPool}},
};
use wayland_client::{
    Connection, Dispatch, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::{self, WpViewport},
    wp_viewporter::WpViewporter,
};

/// The Wayland session check `xcap` and GTK use.
pub fn is_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t == "wayland")
}

/// One output's capture: its name, logical layout and native-resolution pixels.
struct Shot {
    name: String,
    /// Logical position and size, as the compositor lays outputs out.
    logical: (i32, i32, i32, i32),
    image: RgbaImage,
}

struct OutputLayout {
    name: String,
    logical: (i32, i32, i32, i32),
    native: (u32, u32),
}

fn orient_frame(mut image: RgbaImage, transform: wl_output::Transform, logical: (i32, i32)) -> RgbaImage {
    use image::imageops;
    use wl_output::Transform::*;

    // Some compositors (Hyprland) hand screencopy frames over already in the output's
    // logical orientation. A quarter-turn transform whose frame already has the logical
    // aspect must not be rotated again, or the overlay shows it sideways and stretched.
    let quarter = matches!(transform, _90 | _270 | Flipped90 | Flipped270);
    let (lw, lh) = logical;
    if quarter && lw != lh && (image.width() > image.height()) == (lw > lh) {
        return image;
    }

    // Map the raw framebuffer into the logical output, as wlroots does for output geometry.
    match transform {
        _90 => imageops::rotate90(&image),
        _180 => imageops::rotate180(&image),
        _270 => imageops::rotate270(&image),
        Flipped => {
            imageops::flip_horizontal_in_place(&mut image);
            image
        }
        Flipped90 => {
            let mut rotated = imageops::rotate90(&image);
            imageops::flip_horizontal_in_place(&mut rotated);
            rotated
        }
        Flipped180 => {
            imageops::flip_vertical_in_place(&mut image);
            image
        }
        Flipped270 => {
            let mut rotated = imageops::rotate270(&image);
            imageops::flip_horizontal_in_place(&mut rotated);
            rotated
        }
        _ => image,
    }
}

/// Captures every output: wlr-screencopy first (native per output), the portal otherwise.
fn capture(layout: &[OutputLayout]) -> Result<Vec<Shot>, String> {
    // The compositor draws the pointer in when asked; the portal path has no such option.
    let cursor = settings::load().cursor;
    if let Ok(wayshot) = libwayshot::WayshotConnection::new() {
        let span = crate::debug::span("wayland.screencopy");
        let shots: Vec<Shot> = wayshot
            .get_all_outputs()
            .iter()
            .filter_map(|output| {
                let image = wayshot.screenshot_single_output(output, cursor).ok()?.into_rgba8();
                let region = &output.logical_region.inner;
                Some(Shot {
                    name: output.name.clone(),
                    logical: (
                        region.position.x,
                        region.position.y,
                        region.size.width as i32,
                        region.size.height as i32,
                    ),
                    image: orient_frame(image, output.transform, (region.size.width as i32, region.size.height as i32)),
                })
            })
            .collect();
        span.finish_with(|| format!("outputs={} cursor={cursor}", shots.len()));
        if !shots.is_empty() {
            return Ok(shots);
        }
    }
    if layout.is_empty() {
        return Err("no output layout available for the portal screenshot".into());
    }
    let portal_span = crate::debug::span("wayland.portal_screenshot");
    let desktop = portal_screenshot()?;
    portal_span.finish_with(|| format!("{}x{}", desktop.width(), desktop.height()));
    let split_span = crate::debug::span("wayland.portal_shots");
    let shots = portal_shots(&desktop, layout)?;
    split_span.finish_with(|| format!("outputs={}", shots.len()));
    Ok(shots)
}

fn portal_shots(desktop: &RgbaImage, layout: &[OutputLayout]) -> Result<Vec<Shot>, String> {
    let left = layout.iter().map(|o| o.logical.0).min().unwrap();
    let top = layout.iter().map(|o| o.logical.1).min().unwrap();
    let right = layout.iter().map(|o| o.logical.0 + o.logical.2).max().unwrap();
    let bottom = layout.iter().map(|o| o.logical.1 + o.logical.3).max().unwrap();

    // The portal uses the highest output scale for the entire desktop. A fractional
    // scale may round the reported logical size, so bound it using both native axes.
    let (mut min_scale, mut max_scale) = (1.0_f64, 1.0_f64);
    for output in layout {
        let (_, _, w, h) = output.logical;
        let (nw, nh) = output.native;
        let (w, h, nw, nh) = (f64::from(w), f64::from(h), f64::from(nw), f64::from(nh));
        let k = nw / w;
        let (low, high) = if k.fract() == 0.0 && nh == h * k {
            (k, k)
        } else {
            ((nw / (w + 0.5)).max(nh / (h + 0.5)), (nw / (w - 0.5)).min(nh / (h - 0.5)))
        };
        min_scale = min_scale.max(low);
        max_scale = max_scale.max(high);
    }
    // Both image dimensions must be consistent with one possible desktop scale.
    let (width, height) = (f64::from(desktop.width()), f64::from(desktop.height()));
    let (logical_w, logical_h) = (f64::from(right - left), f64::from(bottom - top));
    let low = min_scale.max((width - 0.5) / logical_w).max((height - 0.5) / logical_h);
    let high = max_scale.min((width + 0.5) / logical_w).min((height + 0.5) / logical_h);
    let k = (low + high) / 2.0;
    let px = |v| (f64::from(v) * k).round() as u32;
    if low > high || desktop.dimensions() != (px(right - left), px(bottom - top)) {
        return Err(format!(
            "the portal returned a {} × {} image that does not match the desktop layout; share the entire desktop",
            desktop.width(), desktop.height()
        ));
    }

    Ok(layout
        .iter()
        .map(|output| {
            let (lx, ly, lw, lh) = output.logical;
            let (x, y) = (px(lx - left), px(ly - top));
            let (w, h) = (px(lx - left + lw) - x, px(ly - top + lh) - y);
            let crop = image::imageops::crop_imm(desktop, x, y, w, h);
            Shot {
                name: output.name.clone(),
                logical: output.logical,
                image: if (w, h) == output.native {
                    crop.to_image()
                } else {
                    image::imageops::resize(&*crop, output.native.0, output.native.1, image::imageops::FilterType::Triangle)
                },
            }
        })
        .collect())
}

fn portal_screenshot() -> Result<RgbaImage, String> {
    pollster::block_on(async {
        let response = ashpd::desktop::screenshot::Screenshot::request()
            .interactive(false)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .response()
            .map_err(|e| e.to_string())?;
        let uri = response.uri().as_str();
        let encoded = uri
            .strip_prefix("file://")
            .ok_or("the portal returned a non-file screenshot")?;
        let path = std::path::PathBuf::from(
            percent_encoding::percent_decode_str(encoded).decode_utf8_lossy().into_owned(),
        );
        let image = image::open(&path).map_err(|e| e.to_string());
        let _ = std::fs::remove_file(&path);
        Ok(image?.into_rgba8())
    })
}

/// What the capture ended with.
enum Outcome {
    Copy(RgbaImage),
    Save(RgbaImage),
    Edit(RgbaImage, (i32, i32)),
    /// The selection was made under quick copy or save: run these on it.
    Quick(RgbaImage, settings::QuickActions),
}

/// One output's full-screen surface and its capture.
struct Screen {
    name: String,
    logical: (i32, i32, i32, i32),
    image: RgbaImage,
    /// Premultiplied BGRA rows ready for the buffer: the dimmed and the original capture.
    dimmed: Vec<u8>,
    bright: Vec<u8>,
    layer: Option<LayerSurface>,
    window: Option<Window>,
    surface: wl_surface::WlSurface,
    viewport: Option<WpViewport>,
    /// Logical size from the compositor's configure; drawing starts once it arrives.
    size: Option<(u32, u32)>,
    pool: SlotPool,
    /// A frame callback is outstanding: further draws wait for it instead of piling up.
    waiting: bool,
    /// Something changed while waiting; draw once the frame callback arrives.
    dirty: bool,
    /// Two buffers reused for every frame. A fresh wl_buffer per frame makes the compositor
    /// import (upload) the whole output each time; a reused one only needs its damage.
    buffers: Vec<Buffer>,
    /// Overlay bounds in the last two committed frames. Each reused buffer last held the
    /// frame before the previous one, so the damage covers both.
    shown: [Option<Bounds>; 2],
    /// The next commit must damage everything (first frame, or a new surface size).
    full: bool,
}

/// A buffer-pixel rectangle: x0, y0, x1, y1.
type Bounds = (i32, i32, i32, i32);

fn union(a: Option<Bounds>, b: Option<Bounds>) -> Option<Bounds> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
        (a, None) => a,
        (None, b) => b,
    }
}

fn sprite_bounds(x: i32, y: i32, sprite: &Sprite) -> Bounds {
    let (x, y) = (x - sprite.inset, y - sprite.inset);
    (x, y, x + sprite.width as i32, y + sprite.height as i32)
}

impl Screen {
    /// Image pixels per logical pixel on this output.
    fn k(&self) -> f32 {
        self.image.width() as f32 / self.logical.2.max(1) as f32
    }
}

fn region_fits(r: Rect, (w, h): (u32, u32)) -> bool {
    0 <= r[0] && r[0] < r[2] && r[2] as u32 <= w
        && 0 <= r[1] && r[1] < r[3] && r[3] as u32 <= h
}

struct App {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    viewporter: SimpleGlobal<WpViewporter, 1>,
    screens: Vec<Screen>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    modifiers: Modifiers,
    /// Index of the screen the selection (or pointer) is on; `sel` works on its pixels.
    active: usize,
    sel: Selector,
    buttons: chrome::Buttons,
    /// What finishing the selection does at once (with `sel.instant`).
    quick: settings::QuickActions,
    /// The last region used, and the output it was on, for R.
    last: Option<(String, Rect)>,
    outcome: Option<Option<Outcome>>,
    draw_stats: crate::debug::FrameStats,
}

impl App {
    fn screen_of(&self, surface: &wl_surface::WlSurface) -> Option<usize> {
        self.screens.iter().position(|s| &s.surface == surface)
    }

    /// Makes screen `index` the one being selected on. Each output is its own capture, so a
    /// click on it selects the whole output (Wayland gives apps no window list to snap to).
    fn activate(&mut self, index: usize) {
        self.active = index;
        let screen = &self.screens[index];
        let size = (screen.image.width() as i32, screen.image.height() as i32);
        let last = self.last.as_ref().filter(|(name, _)| *name == screen.name).map(|(_, r)| *r);
        let slop = (3. * screen.k()).round() as i32;
        self.sel.retarget(size, vec![[0, 0, size.0, size.1]], last, slop);
    }

    /// The action bar's top-left and button spans, in image pixels of the active screen.
    fn bar(&self) -> ((i32, i32), Vec<(i32, i32)>, f32) {
        let screen = &self.screens[self.active];
        let k = screen.k();
        let (w, h) = chrome::bar_size(self.buttons);
        let area = [0, 0, screen.image.width() as i32, screen.image.height() as i32];
        let (x, y) = chrome::place_bar(self.sel.rect(), ((w * k).ceil() as i32, (h * k).ceil() as i32), (8. * k) as i32, area);
        let spans = chrome::button_spans(self.buttons)
            .map(|(bx, bw)| (x + (bx * k) as i32, (bw * k) as i32))
            .to_vec();
        ((x, y), spans, k)
    }

    /// The action button under `p` (image pixels of the active screen), while the bar shows.
    fn button_at(&self, p: (i32, i32)) -> Option<usize> {
        if !self.sel.selected {
            return None;
        }
        let ((_, y), spans, k) = self.bar();
        let bh = (chrome::BUTTON_H * k) as i32;
        let top = y + (chrome::BAR_PAD * k) as i32;
        spans.iter().position(|&(x, w)| p.0 >= x && p.0 < x + w && p.1 >= top && p.1 < top + bh)
    }

    /// Acts on what the selector says an event did; `all` redraws every output (the
    /// selection moved between them).
    fn respond(&mut self, response: Response, all: bool, qh: &QueueHandle<Self>) {
        match response {
            Response::Ignored if !all => {}
            Response::Ignored | Response::Cursor | Response::Redraw => {
                if all { self.draw_all(qh) } else { self.draw(self.active, qh) }
            }
            Response::Done(action) => self.finish(Some(action)),
            Response::Quick => self.finish(None),
            Response::Cancel => self.outcome = Some(None),
        }
    }

    /// Acts on the selection: a button (`Some`), or the quick actions (`None`).
    fn finish(&mut self, action: Option<chrome::Action>) {
        let screen = &self.screens[self.active];
        let r = self.sel.rect();
        let crop_span = crate::debug::span("wayland.crop");
        let image = image::imageops::crop_imm(
            &screen.image,
            r[0] as u32,
            r[1] as u32,
            (r[2] - r[0]) as u32,
            (r[3] - r[1]) as u32,
        )
        .to_image();
        crop_span.finish_with(|| format!("{}x{}", image.width(), image.height()));
        let _ = settings::update(|saved| saved.region = Some((screen.name.clone(), r)));
        if super::unix::reports_to_tray() {
            super::unix::report(Report::Region(r));
        }
        let anchor = (screen.logical.0 + screen.logical.2 / 2, screen.logical.1 + screen.logical.3 / 2);
        self.outcome = Some(Some(match action {
            Some(chrome::Action::Copy) => Outcome::Copy(image),
            Some(chrome::Action::Save) => Outcome::Save(image),
            Some(chrome::Action::Edit) => Outcome::Edit(image, anchor),
            None => Outcome::Quick(image, self.quick),
        }));
    }

    fn draw_all(&mut self, qh: &QueueHandle<Self>) {
        for index in 0..self.screens.len() {
            self.draw(index, qh);
        }
    }

    fn draw(&mut self, index: usize, qh: &QueueHandle<Self>) {
        let sel = &self.sel;
        let live = if index == self.active { sel.live() } else { None };
        let bar = (index == self.active && sel.selected).then(|| self.bar());
        let loupe = (sel.loupe && index == self.active && !sel.selected && sel.cursor.0 >= 0).then_some(sel.cursor);
        let (hot, focus, pressed, buttons) = (sel.hot, sel.focus, sel.pressed, self.buttons);
        let screen = &mut self.screens[index];
        if screen.size.is_none() {
            return;
        }
        // Pointer events arrive far faster than the output refreshes (1000 Hz mice); drawing
        // and committing a full-screen buffer for each one floods the compositor. Draw at
        // most once per frame and fold everything that happened in between into that draw.
        if screen.waiting {
            screen.dirty = true;
            return;
        }
        let draw_timer = crate::debug::start_frame();
        screen.dirty = false;
        let mut drawn: Option<Bounds> = None;
        let (w, h) = (screen.image.width() as i32, screen.image.height() as i32);
        let k = screen.k();
        // Draw into whichever of the two buffers the compositor has released.
        let mut fresh = false;
        let slot = match screen.buffers.iter().position(|b| b.canvas(&mut screen.pool).is_some()) {
            Some(slot) => slot,
            None if screen.buffers.len() < 2 => {
                let Ok((buffer, _)) = screen.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else {
                    return;
                };
                screen.buffers.push(buffer);
                fresh = true;
                screen.buffers.len() - 1
            }
            None => {
                screen.dirty = true;
                return;
            }
        };
        let Some(canvas) = screen.buffers[slot].canvas(&mut screen.pool) else {
            return;
        };
        canvas.copy_from_slice(&screen.dimmed);
        if let Some(r) = live {
            for y in r[1].max(0)..r[3].min(h) {
                let row = (y * w) as usize * 4;
                let (a, b) = (row + r[0].max(0) as usize * 4, row + r[2].min(w) as usize * 4);
                canvas[a..b].copy_from_slice(&screen.bright[a..b]);
            }
            let line = (k.round() as i32).max(1);
            let accent = [0x95, 0x7a, 0xe0, 0xff];
            drawn = union(drawn, Some((r[0] - line, r[1] - line, r[2] + line, r[3] + line)));
            for (x0, y0, x1, y1) in [
                (r[0] - line, r[1] - line, r[2] + line, r[1]),
                (r[0] - line, r[3], r[2] + line, r[3] + line),
                (r[0] - line, r[1], r[0], r[3]),
                (r[2], r[1], r[2] + line, r[3]),
            ] {
                fill(canvas, w, h, (x0, y0, x1, y1), accent);
            }
            let badge = chrome::badge(k, &format!("{} × {}", r[2] - r[0], r[3] - r[1]));
            let above = r[1] - line - (6. * k) as i32 - badge.height as i32;
            let by = if above >= 0 { above } else { r[1] + (6. * k) as i32 };
            let bx = r[0].min(w - badge.width as i32).max(0);
            drawn = union(drawn, Some(sprite_bounds(bx, by, &badge)));
            blend(canvas, w, h, bx, by, &badge);
        }
        if let Some(((x, y), _, k)) = bar {
            let sprite = chrome::bar(k, buttons, hot, focus, pressed);
            drawn = union(drawn, Some(sprite_bounds(x, y, &sprite)));
            blend(canvas, w, h, x, y, &sprite);
        }
        if let Some(at) = loupe {
            drawn = union(drawn, Some(draw_loupe(canvas, w, h, &screen.image, at, k)));
        }
        // Damage what is drawn now plus what the previous buffer showed (now dimmed again),
        // so the compositor re-uploads a few hundred pixels instead of the whole output.
        let was_full = screen.full || fresh;
        if was_full {
            screen.surface.damage_buffer(0, 0, w, h);
        } else if let Some((x0, y0, x1, y1)) = union(union(screen.shown[0], screen.shown[1]), drawn) {
            let pad = 2;
            screen.surface.damage_buffer(x0 - pad, y0 - pad, x1 - x0 + 2 * pad, y1 - y0 + 2 * pad);
        }
        screen.full = false;
        screen.shown = [drawn, screen.shown[0]];
        if screen.buffers[slot].attach_to(&screen.surface).is_ok() {
            screen.surface.frame(qh, screen.surface.clone());
            screen.waiting = true;
            screen.surface.commit();
        }
        self.draw_stats.record_with(draw_timer, || format!("{w}x{h} full={was_full}"));
    }
}

/// Fills a rectangle with one BGRA color, clipped to the buffer.
fn fill(canvas: &mut [u8], w: i32, h: i32, (x0, y0, x1, y1): (i32, i32, i32, i32), bgra: [u8; 4]) {
    for y in y0.max(0)..y1.min(h) {
        for x in x0.max(0)..x1.min(w) {
            let i = ((y * w + x) * 4) as usize;
            canvas[i..i + 4].copy_from_slice(&bgra);
        }
    }
}

/// Draws a premultiplied RGBA sprite over the buffer (source-over), clipped.
fn blend(canvas: &mut [u8], w: i32, h: i32, x: i32, y: i32, sprite: &Sprite) {
    let (x, y) = (x - sprite.inset, y - sprite.inset);
    for sy in 0..sprite.height as i32 {
        for sx in 0..sprite.width as i32 {
            let (cx, cy) = (x + sx, y + sy);
            if cx < 0 || cy < 0 || cx >= w || cy >= h {
                continue;
            }
            let s = ((sy * sprite.width as i32 + sx) * 4) as usize;
            let [r, g, b, a] = [sprite.rgba[s], sprite.rgba[s + 1], sprite.rgba[s + 2], sprite.rgba[s + 3]];
            if a == 0 {
                continue;
            }
            let d = ((cy * w + cx) * 4) as usize;
            let inv = 255 - u16::from(a);
            for (i, c) in [b, g, r].into_iter().enumerate() {
                canvas[d + i] = (u16::from(c) + u16::from(canvas[d + i]) * inv / 255) as u8;
            }
            canvas[d + 3] = 255;
        }
    }
}

/// The magnifier: 15 x 15 capture pixels around `at` as sharp cells, the center outlined, and
/// the coordinates under it. Below-right of the pointer, flipped near the edges.
fn draw_loupe(canvas: &mut [u8], w: i32, h: i32, image: &RgbaImage, at: (i32, i32), k: f32) -> Bounds {
    const SPAN: i32 = 15;
    let cell = ((8. * k).round() as i32).max(2);
    let side = SPAN * cell;
    let gap = (20. * k) as i32;
    let label = (30. * k) as i32;
    let x = if at.0 + gap + side <= w { at.0 + gap } else { at.0 - gap - side };
    let y = if at.1 + gap + side + label <= h { at.1 + gap } else { at.1 - gap - side - label };
    for row in 0..SPAN {
        for col in 0..SPAN {
            let (px, py) = (at.0 + col - SPAN / 2, at.1 + row - SPAN / 2);
            let bgra = if px >= 0 && py >= 0 && px < image.width() as i32 && py < image.height() as i32 {
                let [r, g, b, _] = image.get_pixel(px as u32, py as u32).0;
                [b, g, r, 255]
            } else {
                [0, 0, 0, 255]
            };
            let (cx, cy) = (x + col * cell, y + row * cell);
            fill(canvas, w, h, (cx, cy, cx + cell, cy + cell), bgra);
        }
    }
    let line = (k.round() as i32).max(1);
    let outline = |canvas: &mut [u8], (x0, y0, x1, y1): (i32, i32, i32, i32), bgra| {
        for edge in [
            (x0, y0, x1, y0 + line),
            (x0, y1 - line, x1, y1),
            (x0, y0, x0 + line, y1),
            (x1 - line, y0, x1, y1),
        ] {
            fill(canvas, w, h, edge, bgra);
        }
    };
    outline(canvas, (x, y, x + side, y + side), [0x95, 0x7a, 0xe0, 0xff]);
    // A dark line inside the accent keeps the edge visible over pink or red pixels.
    outline(canvas, (x + line, y + line, x + side - line, y + side - line), [0x23, 0x20, 0x20, 0xff]);
    let c = (x + cell * (SPAN / 2), y + cell * (SPAN / 2));
    let [r, g, b, _] = image.get_pixel(at.0.min(image.width() as i32 - 1) as u32, at.1.min(image.height() as i32 - 1) as u32).0;
    let [mr, mg, mb] = chrome::marker_on([r, g, b]);
    outline(canvas, (c.0, c.1, c.0 + cell, c.1 + cell), [mb, mg, mr, 0xff]);
    let badge = chrome::badge(k, &format!("{}, {}", at.0, at.1));
    let by = y + side + (4. * k) as i32;
    blend(canvas, w, h, x, by, &badge);
    union(Some((x, y, x + side, y + side)), Some(sprite_bounds(x, by, &badge))).unwrap()
}

/// Premultiplied BGRA for wl_shm's ARGB8888 (little-endian), optionally dimmed to 65%.
fn to_bgra(image: &RgbaImage, dim: bool) -> Vec<u8> {
    image
        .pixels()
        .flat_map(|p| {
            let [r, g, b, _] = p.0;
            let k = |c: u8| if dim { (u16::from(c) * 166 / 255) as u8 } else { c };
            [k(b), k(g), k(r), 255]
        })
        .collect()
}

/// Runs the capture screen on every output and acts on the choice. Returns once the screen is
/// closed (and, after Copy, once the copied image has been handed over). `quick`: the quick
/// actions, run when the selection is made instead of showing the action bar.
pub fn run(quick: settings::QuickActions) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let (globals, mut queue) = registry_queue_init(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|e| e.to_string())?;
    let layer_shell = LayerShell::bind(&globals, &qh).ok();
    let xdg_shell = XdgShell::bind(&globals, &qh).ok();
    let shm = Shm::bind(&globals, &qh).map_err(|e| e.to_string())?;
    let mut app = App {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        shm,
        viewporter: SimpleGlobal::bind(&globals, &qh).map_err(|e| e.to_string())?,
        screens: Vec::new(),
        keyboard: None,
        pointer: None,
        modifiers: Modifiers::default(),
        active: 0,
        sel: Selector::new((0, 0), Vec::new(), None, 0),
        buttons: chrome::Buttons::saved(),
        quick: settings::QuickActions::default(),
        last: settings::load().region,
        outcome: None,
        draw_stats: crate::debug::FrameStats::new("wayland.draw"),
    };
    // Learn the outputs' names and logical layout before capturing.
    queue.roundtrip(&mut app).map_err(|e| e.to_string())?;
    let (outputs, layout): (Vec<_>, Vec<_>) = app
        .outputs
        .outputs()
        .filter_map(|output| {
            let info = app.outputs.info(&output)?;
            let (x, y) = info.logical_position?;
            let (w, h) = info.logical_size?;
            let mode = info.modes.iter().find(|mode| mode.current)?;
            let (nw, nh) = mode.dimensions;
            if w <= 0 || h <= 0 || nw <= 0 || nh <= 0 {
                return None;
            }
            use wl_output::Transform::*;
            let native = match info.transform {
                _90 | _270 | Flipped90 | Flipped270 => (nh as u32, nw as u32),
                _ => (nw as u32, nh as u32),
            };
            Some((output, OutputLayout {
                name: info.name.unwrap_or_default(),
                logical: (x, y, w, h),
                native,
            }))
        })
        .unzip();
    let shots = capture(&layout)?;
    let prep_span = crate::debug::span("wayland.prepare_screens");
    let shot_count = shots.len();

    for shot in shots {
        let Some((output, _)) = outputs.iter().zip(&layout).find(|(_, o)| o.name == shot.name) else {
            continue;
        };
        let surface = compositor.create_surface(&qh);
        let viewport = app.viewporter.get().ok().map(|v| v.get_viewport(&surface, &qh, ()));
        let (mut layer, mut window) = (None, None);
        if let Some(shell) = &layer_shell {
            let l = shell.create_layer_surface(&qh, surface.clone(), Layer::Overlay, Some("enquadre"), Some(output));
            l.set_anchor(Anchor::all());
            l.set_exclusive_zone(-1);
            l.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
            l.commit();
            layer = Some(l);
        } else if let Some(shell) = &xdg_shell {
            let w = shell.create_window(surface.clone(), WindowDecorations::None, &qh);
            w.set_title("Enquadre capture");
            w.set_app_id("enquadre");
            w.set_fullscreen(Some(output));
            w.commit();
            window = Some(w);
        } else {
            return Err("this compositor has neither layer-shell nor xdg-shell".into());
        }
        let bytes = (shot.image.width() * shot.image.height() * 4) as usize;
        app.screens.push(Screen {
            name: shot.name,
            logical: shot.logical,
            dimmed: to_bgra(&shot.image, true),
            bright: to_bgra(&shot.image, false),
            image: shot.image,
            layer,
            window,
            surface,
            viewport,
            size: None,
            waiting: false,
            dirty: false,
            buffers: Vec::new(),
            shown: [None, None],
            full: true,
            pool: SlotPool::new(bytes * 2, &app.shm).map_err(|e| e.to_string())?,
        });
    }
    prep_span.finish_with(|| format!("screens={}/{}", app.screens.len(), shot_count));
    if app.screens.is_empty() {
        return Err("no output could be captured".into());
    }
    // The monitor name survives mode changes, but the repeat rectangle is in image pixels.
    app.last = app.last.take().filter(|(name, r)| {
        app.screens.iter().any(|s| s.name == *name && region_fits(*r, s.image.dimensions()))
    });
    app.sel.instant = quick.any();
    app.quick = quick;
    app.activate(0);
    let mut editor = None;
    let mut prepared = quick.any();
    while app.outcome.is_none() {
        queue.blocking_dispatch(&mut app).map_err(|e| e.to_string())?;
        if app.outcome.is_some() {
            break;
        }
        // SCTK handles buffer releases during dispatch. A release can be later than
        // the frame callback, so retry a queued draw after either event.
        for index in 0..app.screens.len() {
            let screen = &app.screens[index];
            if screen.dirty && !screen.waiting {
                app.draw(index, &qh);
            }
        }
        if !prepared && app.screens.iter().any(|screen| screen.waiting) {
            conn.flush().map_err(|e| e.to_string())?;
            editor = super::unix::PreparedChild::start("--editor");
            prepared = true;
        }
    }
    // Unmap the capture screen before acting, so a dialog or editor isn't hidden behind it.
    for screen in app.screens.drain(..) {
        drop(screen.layer);
        drop(screen.window);
        screen.surface.destroy();
    }
    let _ = queue.roundtrip(&mut app);
    // Free the capture slot now, so an editor or save dialog left open doesn't block
    // the next shortcut press.
    super::unix::selection_finished();
    if !matches!(app.outcome, Some(Some(Outcome::Edit(..)))) {
        drop(editor.take());
    }
    match app.outcome.take().flatten() {
        None => {}
        Some(Outcome::Copy(image)) => super::unix::copy_and_hold(super::unix::Clip::Image(image)),
        Some(Outcome::Save(image)) => {
            if settings::load().ask_save {
                super::unix::hand_to("--save", image, (0, 0));
            } else {
                super::unix::direct_save(image);
            }
        }
        Some(Outcome::Edit(image, anchor)) => {
            if let Some(editor) = editor {
                editor.send(image, anchor);
            }
        }
        Some(Outcome::Quick(image, quick)) => super::unix::quick_finish(image, quick),
    }
    Ok(())
}

impl App {
    fn key(&mut self, keysym: Keysym, qh: &QueueHandle<Self>) {
        let key = match keysym {
            Keysym::Escape => Key::Escape,
            Keysym::Return | Keysym::KP_Enter => Key::Enter,
            Keysym::c | Keysym::C if self.modifiers.ctrl && !self.modifiers.shift
                && !self.modifiers.alt && !self.modifiers.logo => Key::Copy,
            Keysym::space => Key::Space,
            Keysym::Tab | Keysym::ISO_Left_Tab => Key::Tab,
            Keysym::Left => Key::Left,
            Keysym::Right => Key::Right,
            Keysym::Up => Key::Up,
            Keysym::Down => Key::Down,
            Keysym::m | Keysym::M => Key::Magnifier,
            Keysym::w | Keysym::W => Key::Snap,
            Keysym::r | Keysym::R => Key::Repeat,
            _ => return,
        };
        let mods = Mods { shift: self.modifiers.shift || keysym == Keysym::ISO_Left_Tab, ctrl: self.modifiers.ctrl };
        // R brings the last region back on the output it was on, which may not be this one.
        let mut all = false;
        if key == Key::Repeat
            && !self.sel.selected
            && !self.sel.dragging
            && let Some((name, _)) = &self.last
            && let Some(index) = self.screens.iter().position(|s| s.name == *name)
            && index != self.active
        {
            self.activate(index);
            all = true;
        }
        let response = self.sel.key(key, mods);
        self.respond(response, all, qh);
    }
}

// ---- protocol plumbing ---------------------------------------------------------------------------

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(index) = self.screen_of(surface) {
            self.screens[index].waiting = false;
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl App {
    /// A surface got its size: scale the capture onto it and draw.
    fn configured(&mut self, surface: &wl_surface::WlSurface, size: (u32, u32), qh: &QueueHandle<Self>) {
        let Some(index) = self.screen_of(surface) else {
            return;
        };
        let screen = &mut self.screens[index];
        let size = if size.0 == 0 || size.1 == 0 {
            (screen.logical.2 as u32, screen.logical.3 as u32)
        } else {
            size
        };
        screen.size = Some(size);
        screen.full = true;
        match &screen.viewport {
            // The buffer is the capture's native size; the viewport maps it onto the output.
            Some(viewport) => viewport.set_destination(size.0 as i32, size.1 as i32),
            None => screen.surface.set_buffer_scale((screen.k().round() as i32).max(1)),
        }
        self.draw(index, qh);
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.outcome = Some(None);
    }
    fn configure(&mut self, _: &Connection, qh: &QueueHandle<Self>, layer: &LayerSurface, configure: LayerSurfaceConfigure, _: u32) {
        let surface = layer.wl_surface().clone();
        self.configured(&surface, configure.new_size, qh);
    }
}

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.outcome = Some(None);
    }
    fn configure(&mut self, _: &Connection, qh: &QueueHandle<Self>, window: &Window, configure: WindowConfigure, _: u32) {
        let size = (
            configure.new_size.0.map_or(0, |v| v.get()),
            configure.new_size.1.map_or(0, |v| v.get()),
        );
        let surface = window.wl_surface().clone();
        self.configured(&surface, size, qh);
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seats.get_keyboard(qh, &seat, None).ok();
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seats.get_pointer(qh, &seat).ok();
        }
    }
    /// Devices come and go (a USB mouse, a virtual keyboard); drop ours so the next one binds.
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.keyboard.take()
        {
            keyboard.release();
        }
        if capability == Capability::Pointer
            && let Some(pointer) = self.pointer.take()
        {
            pointer.release();
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for App {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) {
        self.key(event.keysym, qh);
    }
    fn repeat_key(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) {
        self.key(event.keysym, qh);
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) {
        if event.keysym == Keysym::space {
            self.sel.space_up();
        }
    }
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, modifiers: Modifiers, _: RawModifiers, _: u32) {
        self.modifiers = modifiers;
    }
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        const BTN_LEFT: u32 = 0x110;
        const BTN_RIGHT: u32 = 0x111;
        for event in events {
            let Some(index) = self.screen_of(&event.surface) else {
                continue;
            };
            // Right-click cancels from any output without switching the active surface.
            if let Some(response) = match event.kind {
                PointerEventKind::Press { button: BTN_RIGHT, .. } => Some(self.sel.right_down()),
                PointerEventKind::Release { button: BTN_RIGHT, .. } => Some(self.sel.right_up()),
                _ => None,
            } {
                self.respond(response, false, qh);
                if self.outcome.is_some() {
                    return;
                }
                continue;
            }
            let screen = &self.screens[index];
            let Some((w, h)) = screen.size else {
                continue;
            };
            let p = (
                (event.position.0 * f64::from(screen.image.width()) / f64::from(w)) as i32,
                (event.position.1 * f64::from(screen.image.height()) / f64::from(h)) as i32,
            );
            // Pressing on, or hovering into, another output moves the selection there (a drag
            // in progress stays on its own output).
            let switch = index != self.active
                && match event.kind {
                    PointerEventKind::Press { button: BTN_LEFT, .. } => !self.sel.right_pressed,
                    PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                        !self.sel.dragging && !self.sel.selected && !self.sel.right_pressed
                    }
                    _ => false,
                };
            if switch {
                self.activate(index);
            } else if index != self.active {
                continue;
            }
            let button = self.button_at(p);
            let response = match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => self.sel.pointer_move(p, button),
                PointerEventKind::Press { button: BTN_LEFT, .. } => self.sel.pointer_down(p, button),
                PointerEventKind::Release { button: BTN_LEFT, .. } => self.sel.pointer_up(p, button),
                _ => Response::Ignored,
            };
            self.respond(response, switch, qh);
            if self.outcome.is_some() {
                return;
            }
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl AsMut<SimpleGlobal<WpViewporter, 1>> for App {
    fn as_mut(&mut self) -> &mut SimpleGlobal<WpViewporter, 1> {
        &mut self.viewporter
    }
}

impl Dispatch<WpViewport, ()> for App {
    fn event(_: &mut Self, _: &WpViewport, _: wp_viewport::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_keyboard!(App);
delegate_pointer!(App);
delegate_layer!(App);
delegate_xdg_shell!(App);
delegate_xdg_window!(App);
delegate_registry!(App);
delegate_simple!(App, WpViewporter, 1);

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn screencopy_pixels_follow_the_output_transform() {
        use wl_output::Transform::*;

        let raw = RgbaImage::from_fn(3, 2, |x, y| Rgba([(y * 3 + x) as u8, 0, 0, 255]));
        for (transform, dimensions, pixels) in [
            (Normal, (3, 2), [0, 1, 2, 3, 4, 5]),
            (_90, (2, 3), [3, 0, 4, 1, 5, 2]),
            (_180, (3, 2), [5, 4, 3, 2, 1, 0]),
            (_270, (2, 3), [2, 5, 1, 4, 0, 3]),
            (Flipped, (3, 2), [2, 1, 0, 5, 4, 3]),
            (Flipped90, (2, 3), [0, 3, 1, 4, 2, 5]),
            (Flipped180, (3, 2), [3, 4, 5, 0, 1, 2]),
            (Flipped270, (2, 3), [5, 2, 4, 1, 3, 0]),
        ] {
            let logical = (dimensions.0 as i32, dimensions.1 as i32);
            let oriented = orient_frame(raw.clone(), transform, logical);
            assert_eq!(oriented.dimensions(), dimensions, "{transform:?}");
            assert_eq!(oriented.pixels().map(|p| p[0]).collect::<Vec<_>>(), pixels, "{transform:?}");
        }
    }

    #[test]
    fn frames_already_in_logical_orientation_are_not_rotated_again() {
        use wl_output::Transform::*;

        // Hyprland delivers a portrait (transform 270) output's frame already portrait.
        let portrait = RgbaImage::from_fn(2, 3, |x, y| Rgba([(y * 2 + x) as u8, 0, 0, 255]));
        for transform in [_90, _270, Flipped90, Flipped270] {
            let oriented = orient_frame(portrait.clone(), transform, (1080, 1920));
            assert_eq!(oriented.dimensions(), (2, 3), "{transform:?}");
            assert_eq!(oriented.pixels().map(|p| p[0]).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5], "{transform:?}");
        }
    }

    #[test]
    fn portal_crops_at_desktop_scale_then_resizes_to_the_output_mode() {
        let layout = [
            OutputLayout { name: "1x".into(), logical: (-3, -2, 3, 2), native: (3, 2) },
            OutputLayout { name: "2x".into(), logical: (0, 0, 3, 2), native: (6, 4) },
        ];
        let desktop = RgbaImage::from_fn(12, 8, |x, y| Rgba([x as u8 * 20, y as u8 * 20, 0, 255]));
        let shots = portal_shots(&desktop, &layout).unwrap();
        assert_eq!(shots[0].image.dimensions(), (3, 2));
        assert!(shots[0].image.pixels().all(|p| p[0] < 120 && p[1] < 80));
        assert_eq!(shots[1].image, image::imageops::crop_imm(&desktop, 6, 4, 6, 4).to_image());
        for size in [(6, 4), (12, 7), (13, 8)] {
            let error = portal_shots(&RgbaImage::new(size.0, size.1), &layout).err().unwrap();
            assert!(error.contains("share the entire desktop"));
        }
    }

    #[test]
    fn portal_accepts_fractional_scale_with_rounded_logical_size() {
        let layout = [OutputLayout {
            name: "1.25x".into(), logical: (0, 0, 1093, 614), native: (1366, 768),
        }];
        let shots = portal_shots(&RgbaImage::new(1366, 768), &layout).unwrap();
        assert_eq!(shots[0].image.dimensions(), (1366, 768));
    }

    #[test]
    fn repeat_region_must_fit_current_output() {
        let size = (1280, 720);
        for region in [[1700, 100, 1800, 200], [100, 100, 1600, 300], [2, 0, 2, 3], [-1, 0, 2, 3]] {
            assert!(!region_fits(region, size));
        }
        assert!(region_fits([0, 0, 1280, 720], size));
    }
}
