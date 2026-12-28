//! The capture screen on macOS, drawn by the tray process itself, as Windows does in
//! `win/overlay.rs`. Starting a GPUI process per capture and piping a Retina screenshot to it
//! cost about 200 ms before anything showed; this window is up a few milliseconds after the
//! screenshot.
//!
//! The window is a borderless non-activating panel over one screen. Non-activating matters: the
//! tray is never the active app, and an inactive app's ordinary windows get no keys, so Escape,
//! Enter and the arrows would go to whatever app was in front. A key non-activating panel gets
//! them without taking the foreground, which is how other capture tools do it.
//!
//! Drawing is Core Animation layers over the screenshot: the GPU composites them, so a drag
//! only moves a few small layers. Selection logic is `crate::selector`, shared with the other
//! platforms; the action bar, badges and magnifier label are `crate::chrome` sprites.

use crate::chrome::{self, Action, Buttons, Sprite};
use crate::protocol::{Outcome, Rect};
use crate::selector::{Key, Mods, Response, Selector};
use crate::settings::QuickActions;
use image::RgbaImage;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSCursor, NSEvent, NSEventModifierFlags, NSPanel, NSResponder, NSScreen, NSTrackingArea,
    NSTrackingAreaOptions, NSView, NSWindow, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CFBoolean, CFData, CFRetained, CFString, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapInfo, CGColor, CGColorRenderingIntent, CGColorSpace, CGContext, CGDataProvider,
    CGDirectDisplayID, CGImage, CGImageAlphaInfo,
};
use objc2_foundation::NSObject;
use objc2_quartz_core::{CALayer, CATransaction, kCAFilterNearest};
use std::cell::RefCell;

/// The magnifier: SPAN x SPAN image pixels around the pointer, CELL points each.
const SPAN: i32 = 15;
const CELL: f64 = 8.;
/// How much the desktop outside the selection darkens, matching the GPUI capture screen.
const DIM: f32 = 1. - 166. / 255.;
/// NSScreenSaverWindowLevel: above the menu bar and the Dock.
const LEVEL: isize = 1000;
/// The Space bar's virtual key code, read on key down and key up.
const KEY_SPACE: u16 = 49;

/// The frozen image in the display's color space. The layer, crop and magnifier share it.
pub struct Screenshot(CFRetained<CGImage>);

// SAFETY: CGImage is immutable, and Core Graphics documents it as safe to use from any thread.
unsafe impl Send for Screenshot {}

impl Screenshot {
    pub fn width(&self) -> u32 {
        CGImage::width(Some(&self.0)) as u32
    }
}

/// Takes a screenshot of `display` at its full (Retina) resolution.
pub fn screenshot(display: CGDirectDisplayID) -> Option<Screenshot> {
    // The full-resolution display image can go straight into the panel's content layer.
    #[allow(deprecated)]
    let image = objc2_core_graphics::CGDisplayCreateImage(display)?;
    Some(Screenshot(image))
}

/// What a capture screen opens on: the screenshot, where its screen is (global points,
/// top-left origin), image pixels per point, snap targets, the region R repeats, and what
/// finishing a selection does at once.
pub struct Shot {
    pub image: Screenshot,
    pub origin: (i32, i32),
    pub scale: f32,
    pub targets: Vec<Rect>,
    pub last: Option<Rect>,
    pub quick: QuickActions,
    /// Include Cursor: show the pointer in the capture and keep it in the result.
    pub cursor: bool,
}

/// The pointer as it looked when the capture started: its image, and where it sits (image
/// pixels). Window-server screenshots leave it out, so it is drawn back in.
struct Pointer {
    image: CFRetained<CGImage>,
    rect: Rect,
}

/// The system pointer at `at` (image pixels), `scale` image pixels per point.
fn system_pointer(at: (i32, i32), scale: f64) -> Option<Pointer> {
    // Deprecated in favor of ScreenCaptureKit's showsCursor, which this capture doesn't use;
    // `currentCursor` would only give this app's own pointer.
    #[allow(deprecated)]
    let cursor = NSCursor::currentSystemCursor()?;
    let picture = cursor.image();
    let (size, hot) = (picture.size(), cursor.hotSpot());
    // Ask for a bitmap at the screen's pixel size, so a Retina pointer stays sharp.
    let mut wanted = CGRect::new(CGPoint::ZERO, CGSize::new(size.width * scale, size.height * scale));
    let image = unsafe { picture.CGImageForProposedRect_context_hints(&mut wanted, None, None) }?;
    let (x, y) = (at.0 - (hot.x * scale) as i32, at.1 - (hot.y * scale) as i32);
    Some(Pointer { image: image.into(), rect: [x, y, x + (size.width * scale) as i32, y + (size.height * scale) as i32] })
}

/// The pixels of `r` (image pixels) as RGBA, drawn in the screenshot's own color space so the
/// values are the captured ones, with `pointer` drawn over them.
fn read_rgba(image: &CGImage, r: Rect, pointer: Option<&Pointer>) -> Option<RgbaImage> {
    let (w, h) = ((r[2] - r[0]) as usize, (r[3] - r[1]) as usize);
    let part = CGImage::with_image_in_rect(
        Some(image),
        CGRect::new(CGPoint::new(f64::from(r[0]), f64::from(r[1])), CGSize::new(w as f64, h as f64)),
    )?;
    let mut rgba = vec![0u8; w * h * 4];
    let space = CGImage::color_space(Some(image));
    let context = unsafe {
        CGBitmapContextCreate(rgba.as_mut_ptr().cast(), w, h, 8, w * 4, space.as_deref(), CGImageAlphaInfo::PremultipliedLast.0)
    }?;
    CGContext::draw_image(Some(&context), CGRect::new(CGPoint::ZERO, CGSize::new(w as f64, h as f64)), Some(&part));
    if let Some(p) = pointer {
        // The context's origin is its bottom-left corner.
        let (pw, ph) = (f64::from(p.rect[2] - p.rect[0]), f64::from(p.rect[3] - p.rect[1]));
        let at = CGPoint::new(f64::from(p.rect[0] - r[0]), h as f64 - f64::from(p.rect[3] - r[1]));
        CGContext::draw_image(Some(&context), CGRect::new(at, CGSize::new(pw, ph)), Some(&p.image));
    }
    drop(context);
    // Screenshots are opaque, so premultiplied and straight alpha agree.
    RgbaImage::from_raw(w as u32, h as u32, rgba)
}

/// The panes inside `window` (image pixels).
fn find_panes(image: &CGImage, window: Rect, scale: f32) -> Vec<Rect> {
    let span = crate::debug::span("mac.panes");
    let Some(pixels) = read_rgba(image, window, None) else {
        return Vec::new();
    };
    let mut panes = crate::panes::find(&pixels, pixels.width() as usize, scale);
    for [x0, y0, x1, y1] in &mut panes {
        (*x0, *x1) = (*x0 + window[0], *x1 + window[0]);
        (*y0, *y1) = (*y0 + window[1], *y1 + window[1]);
    }
    span.finish_with(|| format!("panes={}", panes.len()));
    panes
}

#[test]
fn pane_click_uses_the_frozen_window_in_display_pixels() {
    // The asymmetric split exposes flipped Core Graphics coordinates and doubled offsets.
    let mut sprite = Sprite { width: 1280, height: 900, rgba: vec![255; 1280 * 900 * 4], inset: 0 };
    for pixel in sprite.rgba[..320 * 1280 * 4].chunks_exact_mut(4) {
        pixel[..3].fill(32);
    }
    let image = sprite_image(&sprite).unwrap();
    let window = [64, 80, 1184, 800];
    let targets = vec![window, [0, 0, 1280, 900]];
    let toggles = crate::selector::Toggles { snap: true, ..Default::default() };
    let mut sel = Selector::with((1280, 900), targets, None, 6, toggles);
    sel.instant = true;
    let point = (720, 250);
    sel.pointer_move(point, None);
    assert_eq!(sel.hover, Some(window));
    // As in `open`, the pointer is already over the window when the panes are looked up.
    sel.snap_to_panes(Box::new(move |r| find_panes(&image, r, 2.)));
    assert_eq!(sel.hover, Some([64, 80, 1184, 320]));
    sel.key(Key::Panes, Mods::default());
    assert_eq!(sel.hover, Some(window));
    sel.key(Key::Panes, Mods::default());
    sel.pointer_down(point, None);
    assert_eq!(sel.pointer_up(point, None), Response::Quick);
    assert_eq!(sel.rect(), [64, 80, 1184, 320]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OverlayCursor {
    Crosshair,
    Arrow,
}

impl OverlayCursor {
    fn apply(self) {
        match self {
            Self::Crosshair => NSCursor::crosshairCursor().set(),
            Self::Arrow => NSCursor::arrowCursor().set(),
        }
    }
}

type MainConnectionId = unsafe extern "C" fn() -> std::ffi::c_int;
type SetConnectionProperty =
    unsafe extern "C" fn(std::ffi::c_int, std::ffi::c_int, &CFString, &CFBoolean) -> i32;

/// Resolves WindowServer's private connection-property symbols at runtime so a future macOS
/// release removing them degrades gracefully instead of failing at launch.
fn background_cursor_api() -> Option<(MainConnectionId, SetConnectionProperty)> {
    use std::ffi::{c_char, c_void};
    use std::sync::OnceLock;

    static API: OnceLock<Option<(MainConnectionId, SetConnectionProperty)>> = OnceLock::new();
    *API.get_or_init(|| {
        unsafe extern "C" {
            fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        }
        // RTLD_DEFAULT on macOS (<dlfcn.h>).
        const RTLD_DEFAULT: *mut c_void = std::ptr::without_provenance_mut(-2isize as usize);
        unsafe {
            let conn = dlsym(RTLD_DEFAULT, c"CGSMainConnectionID".as_ptr());
            let conn = if conn.is_null() {
                dlsym(RTLD_DEFAULT, c"_CGSDefaultConnection".as_ptr())
            } else {
                conn
            };
            let set = dlsym(RTLD_DEFAULT, c"CGSSetConnectionProperty".as_ptr());
            if conn.is_null() || set.is_null() {
                return None;
            }
            Some((
                std::mem::transmute::<*mut c_void, MainConnectionId>(conn),
                std::mem::transmute::<*mut c_void, SetConnectionProperty>(set),
            ))
        }
    })
}

/// WindowServer ignores `NSCursor::set()` from inactive apps, and the capture screen is a
/// non-activating panel owned by the inactive tray process. Granting `SetsCursorInBackground`
/// while the overlay is open lets the crosshair take effect without activating the app.
fn set_background_cursor(allow: bool) {
    let Some((main_connection, set_property)) = background_cursor_api() else {
        return;
    };
    let key = CFString::from_static_str("SetsCursorInBackground");
    let value = CFBoolean::new(allow);
    unsafe {
        let cid = main_connection();
        if cid != 0 {
            let _ = set_property(cid, cid, &key, value);
        }
    }
}

/// What the capture screen hands back when it closes, with the screen point (top-left origin,
/// points) the editor or save dialog should open near.
pub type DoneHandler = Box<dyn FnOnce(Outcome, (i32, i32))>;

define_class!(
    /// A borderless panel returns NO from canBecomeKeyWindow unless told otherwise.
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "EnquadreCapturePanel"]
    struct CapturePanel;

    impl CapturePanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            true
        }
    }
);

define_class!(
    /// The panel's content: routes pointer and key events to the open capture screen.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "EnquadreCaptureView"]
    struct CaptureView;

    impl CaptureView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        /// The first click selects, instead of only focusing the panel.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::crosshairCursor());
        }

        #[unsafe(method(cursorUpdate:))]
        fn cursor_update(&self, event: &NSEvent) {
            let p = event.locationInWindow();
            with_open(|open| open.apply_cursor_at(p));
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            let p = event.locationInWindow();
            with_open(|open| open.apply_cursor_at(p));
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            with_open(|open| {
                open.cursor = OverlayCursor::Arrow;
                open.cursor.apply();
            });
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            pointer(event, Phase::Down);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            pointer(event, Phase::Move);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            pointer(event, Phase::Move);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            pointer(event, Phase::Up);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _event: &NSEvent) {
            if let Some(response) = with_open(|open| open.sel.right_down()) {
                respond(response);
            }
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, _event: &NSEvent) {}

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, _event: &NSEvent) {
            if let Some(response) = with_open(|open| open.sel.right_up()) {
                respond(response);
            }
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            let shortcut = action_shortcut(event);
            if let Some(key) = shortcut
                && let Some(response) = with_open(|open| open.sel.key(key, Mods::default()))
            {
                respond(response);
            }
            shortcut.is_some()
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            key(event);
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            // Releasing Space ends moving the selection with the pointer.
            if event.keyCode() == KEY_SPACE {
                with_open(|open| open.sel.space_up());
            }
        }
    }
);

/// The capture screen while it is open.
struct Open {
    surface: Surface,
    screenshot: CFRetained<CGImage>,
    /// Image pixels per point (the Retina factor).
    scale: f64,
    /// The screen's size in points.
    size: (f64, f64),
    /// The screen's top-left corner in global points (top-left origin), for editor placement.
    origin: (i32, i32),
    sel: Selector,
    buttons: Buttons,
    quick: QuickActions,
    pointer: Option<Pointer>,
    cursor: OverlayCursor,
    on_done: Option<DoneHandler>,
    render_stats: RefCell<crate::debug::FrameStats>,
}

/// The panel and its layers. Creating a screen-sized window costs the window server about
/// 17 ms, so one is made ahead (`prewarm`) and reused: closing only orders it out.
struct Surface {
    panel: Retained<CapturePanel>,
    view: Retained<CaptureView>,
    root: Retained<CALayer>,
    /// The pointer drawn back over the screenshot (Include Cursor), under the darkening.
    pointer: Retained<CALayer>,
    /// The darkening, as four bands around the live area (below, above, left, right) so the
    /// screenshot under it shows through undimmed without copying any of it.
    bands: [Retained<CALayer>; 4],
    layers: Layers,
}

struct Layers {
    guides: [Retained<CALayer>; 2],
    outline: Retained<CALayer>,
    badge: Retained<CALayer>,
    bar: Retained<CALayer>,
    loupe: Retained<CALayer>,
    loupe_center: Retained<CALayer>,
    loupe_label: Retained<CALayer>,
}

impl Layers {
    /// Everything drawn over the screenshot and its darkening.
    fn chrome(&self) -> [&CALayer; 7] {
        [&self.guides[0], &self.guides[1], &self.outline, &self.badge, &self.bar, &self.loupe, &self.loupe_label]
    }
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    /// The surface waiting for the next capture.
    static SPARE: RefCell<Option<Surface>> = const { RefCell::new(None) };
}

fn with_open<R>(f: impl FnOnce(&mut Open) -> R) -> Option<R> {
    OPEN.with_borrow_mut(|open| open.as_mut().map(f))
}

/// Orders the panel invisibly while the capture worker freezes the display.
pub fn prepare(origin: (i32, i32)) {
    let mtm = MainThreadMarker::new().expect("capture preparation needs the main thread");
    if OPEN.with_borrow(|open| open.is_some()) {
        return;
    }
    let spare = SPARE.take();
    if let Some(screen) = screen_at(mtm, origin) {
        let surface = spare.unwrap_or_else(|| Surface::new(mtm));
        surface.prepare(&screen);
        SPARE.set(Some(surface));
    }
}

pub fn cancel_preparation() {
    SPARE.with_borrow(|spare| {
        if let Some(surface) = spare {
            surface.panel.orderOut(None);
        }
    });
}

/// Opens the capture screen on `shot` (main thread). Once visible, `on_ready` prepares
/// the editor. `on_done` runs when the capture closes, including failed preparation.
pub fn open(shot: Shot, on_ready: impl FnOnce(), on_done: DoneHandler) {
    crate::trace("main-thread-entry");
    let Some(surface) = SPARE.take() else {
        return on_done(Outcome::Cancel, (0, 0));
    };
    let screenshot = shot.image.0;
    let frame = surface.panel.frame();
    let size = (frame.size.width, frame.size.height);
    let scale = f64::from(shot.scale);
    let image_size = (CGImage::width(Some(&screenshot)) as i32, CGImage::height(Some(&screenshot)) as i32);
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    unsafe { surface.root.setContents(Some(as_object(&*screenshot))) };
    crate::trace("contents-set");
    // A click may wander 3 points and still take the snapped window.
    let slop = (3. * scale).round() as i32;
    // The selector checks that the last region fits this screen before R uses it.
    let mut sel = Selector::new(image_size, shot.targets, shot.last, slop);
    sel.instant = shot.quick.any();
    let (image, image_scale) = (screenshot.clone(), shot.scale);
    let mut open = Open {
        surface,
        screenshot,
        scale,
        size,
        origin: shot.origin,
        sel,
        buttons: Buttons::saved(),
        quick: shot.quick,
        pointer: None,
        cursor: OverlayCursor::Crosshair,
        on_done: Some(on_done),
        render_stats: RefCell::new(crate::debug::FrameStats::new("mac.render")),
    };
    let mouse = NSEvent::mouseLocation();
    let local_mouse = CGPoint::new(mouse.x - frame.origin.x, mouse.y - frame.origin.y);
    let at = open.to_image(local_mouse);
    // Read before the crosshair replaces it.
    if shot.cursor {
        open.pointer = system_pointer(at, scale);
    }
    if let Some(p) = &open.pointer {
        let layer = &open.surface.pointer;
        layer.setFrame(open.frame_px(p.rect));
        unsafe { layer.setContents(Some(as_object(&*p.image))) };
        layer.setHidden(false);
    }
    // Show the snapped window and magnifier under the pointer before it first moves.
    open.sel.pointer_move(at, None);
    // The first frozen frame already has the correct exposure inside the snapped window.
    let live = open.sel.live().map(|rect| open.frame_px(rect));
    open.surface.dim_around(live, frame.size);
    let (panel, view) = (open.surface.panel.clone(), open.surface.view.clone());
    OPEN.set(Some(open));

    CATransaction::commit();
    crate::trace("scene-committed");
    panel.setAlphaValue(1.);
    // Flush the frozen image and panel reveal before drawing the selection chrome.
    CATransaction::flush();
    set_background_cursor(true);
    panel.setIgnoresMouseEvents(false);
    panel.makeKeyWindow();
    crate::trace("panel-revealed");
    panel.makeFirstResponder(Some(&view));
    with_open(|open| open.apply_cursor_at(local_mouse));
    crate::trace("window-shown");
    OPEN.with_borrow(|open| open.as_ref().unwrap().render());
    on_ready();
    // Looking for panes takes tens of milliseconds, so the frozen screen shows first.
    with_open(|open| {
        open.sel.snap_to_panes(Box::new(move |window| find_panes(&image, window, image_scale)));
        open.render();
    });
}

impl Surface {
    fn new(mtm: MainThreadMarker) -> Self {
        let frame = CGRect::new(CGPoint::ZERO, CGSize::new(1., 1.));
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let panel: Retained<CapturePanel> = unsafe {
            msg_send![
                CapturePanel::alloc(mtm),
                initWithContentRect: frame,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setLevel(LEVEL);
        // A global shortcut must also show the panel after Hide Enquadre or a hidden login launch.
        panel.setCanHide(false);
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        panel.setHidesOnDeactivate(false);
        panel.setHasShadow(false);
        panel.setAcceptsMouseMovedEvents(true);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        let view: Retained<CaptureView> = unsafe { msg_send![CaptureView::alloc(mtm), initWithFrame: frame] };
        // Layer-hosting: the view shows this layer tree as is.
        let root = CALayer::new();
        view.setLayer(Some(&root));
        view.setWantsLayer(true);
        let pointer = CALayer::new();
        root.addSublayer(&pointer);
        let black = CGColor::new_generic_rgb(0., 0., 0., 1.);
        let bands = [(); 4].map(|_| {
            let band = CALayer::new();
            band.setBackgroundColor(Some(&black));
            band.setOpacity(DIM);
            root.addSublayer(&band);
            band
        });
        let layers = Layers {
            guides: [CALayer::new(), CALayer::new()],
            outline: CALayer::new(),
            badge: CALayer::new(),
            bar: CALayer::new(),
            loupe: CALayer::new(),
            loupe_center: CALayer::new(),
            loupe_label: CALayer::new(),
        };
        let [r, g, b] = chrome_accent();
        let accent = CGColor::new_generic_rgb(r, g, b, 1.);
        for guide in &layers.guides {
            guide.setBackgroundColor(Some(&accent));
        }
        layers.outline.setBorderColor(Some(&accent));
        layers.outline.setBorderWidth(1.);
        layers.loupe.setBorderColor(Some(&accent));
        layers.loupe.setBorderWidth(1.);
        layers.loupe.setMagnificationFilter(unsafe { kCAFilterNearest });
        layers.loupe_center.setBorderWidth(1.);
        layers.loupe.addSublayer(&layers.loupe_center);
        for layer in layers.chrome() {
            root.addSublayer(layer);
        }
        // Pointer moves and enter/exit arrive while the app is inactive only through a tracking area.
        let options = NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        let tracking = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), CGRect::ZERO, options, Some(&view), None)
        };
        view.addTrackingArea(&tracking);
        panel.setContentView(Some(&view));
        Self { panel, view, root, pointer, bands, layers }
    }

    fn prepare(&self, screen: &NSScreen) {
        let frame = screen.frame();
        self.panel.setColorSpace(screen.colorSpace().as_deref());
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.panel.setAlphaValue(0.);
        self.panel.setIgnoresMouseEvents(true);
        self.panel.setFrame_display(frame, false);
        let bounds = CGRect::new(CGPoint::ZERO, frame.size);
        self.root.setFrame(bounds);
        self.dim_around(None, frame.size);
        self.pointer.setHidden(true);
        for layer in self.layers.chrome() {
            layer.setHidden(true);
        }
        CATransaction::commit();
        crate::trace("panel-prepared");
        self.panel.orderFrontRegardless();
    }

    /// Darkens everything but `live` (a layer frame), or the whole screen of `size` points.
    fn dim_around(&self, live: Option<CGRect>, size: CGSize) {
        let (w, h) = (size.width, size.height);
        let f = live.unwrap_or(CGRect::new(CGPoint::new(0., h), CGSize::ZERO));
        let (top, right) = (f.origin.y + f.size.height, f.origin.x + f.size.width);
        let rects = [
            (0., 0., w, f.origin.y),
            (0., top, w, h - top),
            (0., f.origin.y, f.origin.x, f.size.height),
            (right, f.origin.y, w - right, f.size.height),
        ];
        for (band, (x, y, bw, bh)) in self.bands.iter().zip(rects) {
            band.setFrame(CGRect::new(CGPoint::new(x, y), CGSize::new(bw.max(0.), bh.max(0.))));
        }
    }

    /// Hides the panel and lets go of the screenshot, ready for the next capture.
    fn put_away(self) {
        self.panel.orderOut(None);
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        unsafe {
            self.root.setContents(None);
            self.pointer.setContents(None);
            self.layers.loupe.setContents(None);
        }
        CATransaction::commit();
        SPARE.set(Some(self));
    }
}

/// Makes the capture screen's panel, and draws a badge and the action bar once on a background
/// thread, so the first capture doesn't pay for the window, loading fonts and blurring the
/// bar's shadow (tens of milliseconds at Retina scale).
pub fn prewarm(mtm: MainThreadMarker) {
    let _span = crate::debug::span("mac.prewarm");
    let surface = Surface::new(mtm);
    if let Some(screen) = NSScreen::mainScreen(mtm) {
        surface.prepare(&screen);
        CATransaction::flush();
    }
    SPARE.set(Some(surface));
    let scale = NSScreen::mainScreen(mtm).map_or(2., |s| s.backingScaleFactor()) as f32;
    std::thread::spawn(move || {
        chrome::badge(scale, "0 × 0");
        chrome::bar(scale, Buttons::saved(), None, None, None);
    });
}

/// The screen holding `origin` (global points, top-left origin, as `xcap` reports monitors).
fn screen_at(mtm: MainThreadMarker, origin: (i32, i32)) -> Option<Retained<NSScreen>> {
    let screens = NSScreen::screens(mtm);
    // AppKit measures from the bottom-left of the primary screen.
    let primary_height = screens.firstObject()?.frame().size.height;
    screens.iter().find(|s| {
        let f = s.frame();
        let top = primary_height - (f.origin.y + f.size.height);
        (f.origin.x as i32, top as i32) == origin
    }).or_else(|| screens.firstObject())
}

/// The selection outline and magnifier edge: the editor's accent.
fn chrome_accent() -> [CGFloat; 3] {
    let rgb = crate::ui::ACCENT;
    [(rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff].map(|c| CGFloat::from(c as u8) / 255.)
}

/// A sprite (premultiplied RGBA) as a CGImage over a copy of its pixels.
fn sprite_image(sprite: &Sprite) -> Option<CFRetained<CGImage>> {
    let data = CFData::from_bytes(&sprite.rgba);
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    let space = CGColorSpace::new_device_rgb()?;
    unsafe {
        CGImage::new(
            sprite.width as usize,
            sprite.height as usize,
            8,
            32,
            sprite.width as usize * 4,
            Some(&space),
            CGBitmapInfo(CGImageAlphaInfo::PremultipliedLast.0),
            Some(&provider),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}

/// A CF object (a CGImage) as the Objective-C object `CALayer.contents` takes. Bounded by
/// `Type` so a `CFRetained` wrapper can't be passed by mistake: only the CF object itself is an
/// Objective-C object.
fn as_object<T: objc2_core_foundation::Type>(cf: &T) -> &AnyObject {
    unsafe { &*(cf as *const T).cast::<AnyObject>() }
}

#[derive(Clone, Copy)]
enum Phase {
    Down,
    Move,
    Up,
}

impl Open {
    /// A point in the view (bottom-left origin) in image pixels (top-left origin).
    fn to_image(&self, p: CGPoint) -> (i32, i32) {
        ((p.x * self.scale) as i32, ((self.size.1 - p.y) * self.scale) as i32)
    }

    /// A rect in points, top-left origin, as a layer frame (bottom-left origin).
    fn frame(&self, x: f64, y: f64, w: f64, h: f64) -> CGRect {
        CGRect::new(CGPoint::new(x, self.size.1 - y - h), CGSize::new(w, h))
    }

    /// An image-pixel rect as a layer frame.
    fn frame_px(&self, r: Rect) -> CGRect {
        let s = self.scale;
        self.frame(f64::from(r[0]) / s, f64::from(r[1]) / s, f64::from(r[2] - r[0]) / s, f64::from(r[3] - r[1]) / s)
    }

    /// Action bar layout in points, top-left origin, placed like the other platforms' bar.
    fn bar(&self) -> chrome::BarLayout {
        let r = self.sel.rect().map(|v| (f64::from(v) / self.scale).round() as i32);
        let area = [0, 0, self.size.0 as i32, self.size.1 as i32];
        chrome::BarLayout::place(r, area, self.buttons, 1.)
    }

    fn button_at(&self, p: CGPoint) -> Option<usize> {
        if !self.sel.selected {
            return None;
        }
        let (x, y) = (p.x.floor() as i32, (self.size.1 - p.y).floor() as i32);
        self.bar().button_at((x, y))
    }

    fn on_bar(&self, p: CGPoint) -> bool {
        if !self.sel.selected {
            return false;
        }
        let bar = self.bar();
        let (x, y) = (p.x.floor() as i32, (self.size.1 - p.y).floor() as i32);
        bar_contains(bar.origin, bar.size, (x, y))
    }

    fn cursor_at(&self, p: CGPoint) -> OverlayCursor {
        if !panel_contains(self.size, p) || self.on_bar(p) {
            OverlayCursor::Arrow
        } else {
            OverlayCursor::Crosshair
        }
    }

    fn apply_cursor_at(&mut self, p: CGPoint) {
        self.cursor = self.cursor_at(p);
        self.cursor.apply();
    }

    fn sync_cursor(&mut self, p: CGPoint) {
        let next = self.cursor_at(p);
        if next != self.cursor {
            self.cursor = next;
            next.apply();
        }
    }

    /// Puts a sprite's content top-left at (x, y) points; its shadow margin spills around it.
    fn place_sprite(&self, layer: &CALayer, sprite: &Sprite, x: f64, y: f64) {
        let s = self.scale;
        let inset = f64::from(sprite.inset) / s;
        layer.setFrame(self.frame(x - inset, y - inset, f64::from(sprite.width) / s, f64::from(sprite.height) / s));
        if let Some(image) = sprite_image(sprite) {
            unsafe { layer.setContents(Some(as_object(&*image))) };
        }
        layer.setHidden(false);
    }

    /// Brings the layers in line with the selector. Implicit animations are off: every change
    /// shows on the next frame.
    fn render(&self) {
        let timer = crate::debug::start_frame();
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let l = &self.surface.layers;
        let scale = self.scale as f32;
        match self.sel.live() {
            Some(r) => {
                let frame = self.frame_px(r);
                self.surface.dim_around(Some(frame), CGSize::new(self.size.0, self.size.1));
                // Outline just outside the area, so it never covers captured pixels.
                l.outline.setFrame(CGRect::new(
                    CGPoint::new(frame.origin.x - 1., frame.origin.y - 1.),
                    CGSize::new(frame.size.width + 2., frame.size.height + 2.),
                ));
                l.outline.setHidden(false);
                let badge = chrome::badge(scale, &format!("{} × {}", r[2] - r[0], r[3] - r[1]));
                let (x, y) = (f64::from(r[0]) / self.scale, f64::from(r[1]) / self.scale);
                // Above the top-left corner, or inside it at the top of the screen.
                let y = if y >= 30. { y - 30. } else { y + 6. };
                let x = x.min(self.size.0 - f64::from(badge.width) / self.scale).max(0.);
                self.place_sprite(&l.badge, &badge, x, y);
            }
            None => {
                self.surface.dim_around(None, CGSize::new(self.size.0, self.size.1));
                for layer in [&l.outline, &l.badge] {
                    layer.setHidden(true);
                }
            }
        }
        if self.sel.selected {
            let sprite = chrome::bar(scale, self.buttons, self.sel.hot, self.sel.focus, self.sel.pressed);
            let (bx, by) = self.bar().origin;
            self.place_sprite(&l.bar, &sprite, f64::from(bx), f64::from(by));
        } else {
            l.bar.setHidden(true);
        }
        let guides = self.sel.guides();
        for (index, layer) in l.guides.iter().enumerate() {
            if let Some(lines) = guides {
                layer.setFrame(self.frame_px(lines[index]));
            }
            layer.setHidden(guides.is_none());
        }
        self.render_loupe();
        CATransaction::commit();
        if crate::debug::enabled() {
            self.render_stats.borrow_mut().record_with(timer, || {
                format!("selected={} loupe={}", self.sel.selected, self.sel.toggles.loupe)
            });
        }
    }

    /// The magnifier while choosing: the pixels around the pointer enlarged, the center pixel
    /// outlined, and the coordinates under it.
    fn render_loupe(&self) {
        let l = &self.surface.layers;
        let (cx, cy) = self.sel.cursor;
        let (w, h) = (CGImage::width(Some(&self.screenshot)) as i32, CGImage::height(Some(&self.screenshot)) as i32);
        if self.sel.selected || !self.sel.toggles.loupe || cx < 0 || cy < 0 || cx >= w || cy >= h {
            l.loupe.setHidden(true);
            l.loupe_label.setHidden(true);
            return;
        }
        let size = CELL * f64::from(SPAN);
        let (label, gap) = (48., 20.);
        let (px, py) = (f64::from(cx) / self.scale, f64::from(cy) / self.scale);
        // Below-right of the pointer, flipped near the edges.
        let x = if px + gap + size <= self.size.0 { px + gap } else { px - gap - size };
        let y = if py + gap + size + label <= self.size.1 { py + gap } else { py - gap - size - label };
        l.loupe.setFrame(self.frame(x, y, size, size));
        // The span is kept inside the image; near an edge the center cell follows the pointer.
        let left = (cx - SPAN / 2).clamp(0, (w - SPAN).max(0));
        let top = (cy - SPAN / 2).clamp(0, (h - SPAN).max(0));
        let crop = CGRect::new(CGPoint::new(f64::from(left), f64::from(top)), CGSize::new(f64::from(SPAN), f64::from(SPAN)));
        if let Some(part) = CGImage::with_image_in_rect(Some(&self.screenshot), crop) {
            unsafe { l.loupe.setContents(Some(as_object(&*part))) };
        }
        // Inside the loupe layer, whose own coordinates are bottom-left too.
        let (col, row) = (f64::from(cx - left), f64::from(cy - top));
        l.loupe_center.setFrame(CGRect::new(
            CGPoint::new(col * CELL, size - (row + 1.) * CELL),
            CGSize::new(CELL, CELL),
        ));
        let p = read_rgba(&self.screenshot, [cx, cy, cx + 1, cy + 1], None).map_or([0; 4], |one| one.get_pixel(0, 0).0);
        let [r, g, b] = chrome::marker_on([p[0], p[1], p[2]]);
        let marker = CGColor::new_generic_rgb(f64::from(r) / 255., f64::from(g) / 255., f64::from(b) / 255., 1.);
        l.loupe_center.setBorderColor(Some(&marker));
        l.loupe.setHidden(false);
        let text = chrome::loupe_badge(self.scale as f32, cx, cy, [p[0], p[1], p[2]]);
        self.place_sprite(&l.loupe_label, &text, x, y + size + 4.);
    }

    fn crop(&self) -> RgbaImage {
        let span = crate::debug::span("mac.crop");
        let r = self.sel.rect();
        let image = read_rgba(&self.screenshot, r, self.pointer.as_ref()).unwrap_or_else(|| RgbaImage::new(1, 1));
        span.finish_with(|| format!("{}x{}", image.width(), image.height()));
        image
    }
}

/// Whether a view-local AppKit point (bottom-left origin) lies on the capture panel.
/// AppKit maps the top edge of a display (CoreGraphics y = 0) to y = size.1, so y == size.1 is inside.
fn panel_contains(size: (f64, f64), point: CGPoint) -> bool {
    point.x >= 0. && point.x < size.0 && point.y >= 0. && point.y <= size.1
}

fn bar_contains(origin: (i32, i32), size: (i32, i32), point: (i32, i32)) -> bool {
    point.0 >= origin.0
        && point.0 < origin.0 + size.0
        && point.1 >= origin.1
        && point.1 < origin.1 + size.1
}

fn pointer(event: &NSEvent, phase: Phase) {
    let p = event.locationInWindow();
    let response = with_open(|open| {
        let button = open.button_at(p);
        let at = open.to_image(p);
        match phase {
            Phase::Down => open.sel.pointer_down(at, button),
            Phase::Move => open.sel.pointer_move(at, button),
            Phase::Up => open.sel.pointer_up(at, button),
        }
    });
    if let Some(response) = response {
        respond(response);
    }
    with_open(|open| open.sync_cursor(p));
}

fn action_shortcut(event: &NSEvent) -> Option<Key> {
    use NSEventModifierFlags as Flags;
    let chord = Flags::Command | Flags::Control | Flags::Option | Flags::Shift;
    if event.modifierFlags() & chord != Flags::Command {
        return None;
    }
    let chars = event.charactersIgnoringModifiers()?;
    Some(Key::Action(match chars.to_string().as_str() {
        "c" | "C" => Action::Copy,
        "s" | "S" => Action::Save,
        "e" | "E" => Action::Edit,
        _ => return None,
    }))
}

fn capture_key(event: &NSEvent) -> Option<Key> {
    if let Some(key) = action_shortcut(event) {
        return Some(key);
    }
    use NSEventModifierFlags as Flags;
    let plain = !event.modifierFlags().intersects(Flags::Command | Flags::Option | Flags::Control);
    Some(match event.keyCode() {
        53 => Key::Escape,
        36 | 76 => Key::Enter,
        KEY_SPACE => Key::Space,
        48 => Key::Tab,
        123 => Key::Left,
        124 => Key::Right,
        125 => Key::Down,
        126 => Key::Up,
        _ if plain => match event.charactersIgnoringModifiers()?.to_string().as_str() {
            "c" | "C" => Key::PickColor,
            "g" | "G" => Key::Guides,
            "m" | "M" => Key::Magnifier,
            "w" | "W" => Key::Snap,
            "p" | "P" if !event.isARepeat() => Key::Panes,
            "r" | "R" => Key::Repeat,
            _ => return None,
        },
        _ => return None,
    })
}

#[test]
fn capture_shortcuts_follow_the_keyboard_layout() {
    use objc2_app_kit::NSEventType;
    use objc2_foundation::NSString;
    use NSEventModifierFlags as Flags;
    let key = |code, text: &str, flags| {
        let chars = NSString::from_str(text);
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown, CGPoint::default(), flags, 0., 0, None, &chars, &chars, false, code,
        ).unwrap();
        capture_key(&event)
    };
    assert_eq!(key(5, "i", Flags::empty()), None);
    assert_eq!(key(32, "g", Flags::empty()), Some(Key::Guides));
    assert_eq!(key(32, "G", Flags::Shift), Some(Key::Guides));
    assert_eq!(key(32, "g", Flags::Option), None);
    assert_eq!(key(34, "c", Flags::empty()), Some(Key::PickColor));
    assert_eq!(key(35, "p", Flags::empty()), Some(Key::Panes));
    assert_eq!(key(35, "p", Flags::Command), None);
    let command = |code, text: &str| key(code, text, Flags::Command);
    // Dvorak puts O, J and period on the US S, C and E keys.
    assert_eq!(command(1, "o"), None);
    assert_eq!(command(8, "j"), None);
    assert_eq!(command(14, "."), None);
    assert_eq!(command(41, "s"), Some(Key::Action(Action::Save)));
    assert_eq!(command(34, "c"), Some(Key::Action(Action::Copy)));
    assert_eq!(command(2, "e"), Some(Key::Action(Action::Edit)));
}

#[test]
fn background_cursor_symbols_resolve() {
    assert!(background_cursor_api().is_some());
}

#[test]
fn panel_contains_excludes_off_panel_points() {
    let size = (1440., 900.);
    assert!(panel_contains(size, CGPoint::new(0., 0.)));
    assert!(panel_contains(size, CGPoint::new(1439.5, 900.)));
    assert!(!panel_contains(size, CGPoint::new(-1., 400.)));
    assert!(!panel_contains(size, CGPoint::new(1440., 400.)));
    assert!(!panel_contains(size, CGPoint::new(400., -1.)));
    assert!(!panel_contains(size, CGPoint::new(400., 901.)));
}

#[test]
fn bar_contains_tracks_action_bar_bounds() {
    assert!(bar_contains((100, 200), (160, 36), (100, 200)));
    assert!(bar_contains((100, 200), (160, 36), (259, 235)));
    assert!(!bar_contains((100, 200), (160, 36), (99, 200)));
    assert!(!bar_contains((100, 200), (160, 36), (260, 200)));
    assert!(!bar_contains((100, 200), (160, 36), (150, 236)));
}

fn key(event: &NSEvent) {
    let Some(key) = capture_key(event) else { return };
    let flags = event.modifierFlags();
    let mods = Mods { shift: flags.contains(NSEventModifierFlags::Shift), ctrl: flags.contains(NSEventModifierFlags::Control) };
    if let Some(response) = with_open(|open| open.sel.key(key, mods)) {
        respond(response);
    }
}

fn respond(response: Response) {
    match response {
        Response::Ignored => {}
        Response::Cursor | Response::Redraw => {
            with_open(|open| {
                open.render();
                let frame = open.surface.panel.frame();
                let mouse = NSEvent::mouseLocation();
                open.sync_cursor(CGPoint::new(mouse.x - frame.origin.x, mouse.y - frame.origin.y));
            });
        }
        Response::Done(action) => close(|open| {
            let (image, rect) = (open.crop(), open.sel.rect());
            match action {
                Action::Copy => Outcome::Copy(image, rect),
                Action::Save => Outcome::Save(image, rect),
                Action::Edit => Outcome::Edit(image, rect),
            }
        }),
        Response::Quick => close(|open| Outcome::Quick(open.crop(), open.sel.rect(), open.quick)),
        Response::PickColor((x, y)) => close(|open| {
            let p = read_rgba(&open.screenshot, [x, y, x + 1, y + 1], None)
                .map_or([0; 4], |one| one.get_pixel(0, 0).0);
            Outcome::Color(chrome::format_hex([p[0], p[1], p[2]]))
        }),
        Response::Cancel => close(|_| Outcome::Cancel),
    }
}

/// Closes the capture screen, then runs its handler on what `outcome` takes from it.
fn close(outcome: impl FnOnce(&Open) -> Outcome) {
    let Some(mut open) = OPEN.take() else {
        return;
    };
    crate::trace("selection-finished");
    let outcome = outcome(&open);
    crate::trace("crop-finished");
    // Restore arrow while background cursor control is still granted, then revoke it so the
    // inactive tray cannot affect another app's cursor after the capture closes.
    NSCursor::arrowCursor().set();
    set_background_cursor(false);
    let r = open.sel.rect();
    // Where the editor or save dialog opens: the selection's bottom-right corner.
    let anchor = (
        open.origin.0 + (f64::from(r[2]) / open.scale) as i32,
        open.origin.1 + (f64::from(r[3]) / open.scale) as i32,
    );
    let on_done = open.on_done.take();
    open.surface.put_away();
    if let Some(on_done) = on_done {
        on_done(outcome, anchor);
    }
}
