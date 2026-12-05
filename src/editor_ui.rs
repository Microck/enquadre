//! GPUI editor window.
//!
//! The layout, tools and styling follow edit.here's image editor (MIT, Copyright (c) 2026
//! OpenCore, https://github.com/opencoredev/edit.here): a slim header, a dark dotted stage, a
//! floating tool dock with numbered icons, a settings tray for the active tool or selection, and
//! a zoom pill. Colors, sizes and radii were measured from the running web app. Icons are
//! Hugeicons (MIT), fonts are Inter and Ioskeley Mono (OFL); their licenses live next to the
//! files in `assets/`.
//!
//! The view is platform neutral. The Windows shell opens it from the tray app; on Linux
//! `preview` opens it on a PNG so the interface can be rendered and checked without Windows.

use crate::settings::OcrEngine;
use crate::edit::{Background, Editor, Kind, Pt, Rect, RedactStyle, Shape, pt};
use crate::render::{self, Format, PRESETS};
use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, AnyElement, App, AssetSource, Bounds, BoxShadow, FocusHandle, FontWeight, Hsla, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    RenderImage, ScrollWheelEvent, SharedString, TitlebarOptions, Window, WindowBounds,
    WindowControlArea, WindowOptions, canvas, div, fill, linear_color_stop, linear_gradient,
    point, px, rgb, rgba, size, svg,
};
use image::RgbaImage;
use std::{
    borrow::Cow,
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

// edit.here "Alloy" dark theme tokens.
pub(crate) const BG: u32 = 0x171719; // neutral-1: header and stage
pub(crate) const RAISED: u32 = 0x2a2a2e; // neutral-3: label pills, logo plate
const TRACK: u32 = 0x3b3b40; // neutral-4: slider track
pub(crate) const MUTED: u32 = 0x80808a; // neutral-6: disabled icons only (3.5:1, too faint for text)
pub(crate) const QUIET: u32 = 0x9696a0; // quiet labels: 4.6:1 on the panel
pub(crate) const SUBTLE: u32 = 0xababb4; // neutral-7: number badges, values
pub(crate) const TEXT: u32 = 0xfafafa; // neutral-10
// Burgundy accent (Enquadre's own; edit.here uses lavender). ACCENT is the light wine used
// for lines, rings and slider fills on the dark stage; the Save button uses the deeper
// BUTTON_* shades with light text. Values are OKLCH hue 4 at L 0.70 / 0.50 / 0.44 / 0.54.
pub(crate) const ACCENT: u32 = 0xe07a95;
const ACCENT_TEXT: u32 = 0x202023;
pub(crate) const BUTTON_TOP: u32 = 0xa43459;
pub(crate) const BUTTON_BOTTOM: u32 = 0x8d264a;
pub(crate) const BUTTON_HOVER: u32 = 0xb43e64;
pub(crate) const BUTTON_PRESSED: u32 = 0x7d2142;
const BURGUNDY: u32 = 0x721e3b;
pub(crate) const EDGE: u32 = 0x80808a33; // inset 1px edge on raised controls
pub(crate) const HOVER: u32 = 0x80808a26;
pub(crate) const PRESSED: u32 = 0x80808a40;
// Neutral, not the accent: it must read on the panel and on the burgundy Save button alike.
pub(crate) const FOCUS: u32 = 0xfafafa99;
const DOT: u32 = 0x55555d8c; // stage dot grid

const HEADER: f32 = 52.;
const OCR_PANEL_WIDTH: f32 = 330.;
const OCR_PANEL_MARGIN: f32 = 8.;
/// Space between the header and the image, reserved for the dock and the tool tray so the image
/// does not move when the tray changes.
const STAGE_TOP: f32 = 116.;
const STAGE_PAD: f32 = 32.;
pub(crate) const UI_FONT: &str = "Inter";
pub(crate) const MONO_FONT: &str = "Ioskeley Mono";
const MIN_WIDTH: f32 = 880.;
const MIN_HEIGHT: f32 = 520.;
/// Smallest size the editor opens at (it can still be resized down to the minimum).
const OPEN_WIDTH: f32 = 1080.;
const OPEN_HEIGHT: f32 = 700.;
/// Hit tolerance and handle size, in view pixels.
const GRAB: f32 = 6.;
const HANDLE: f32 = 9.;

/// Stroke palette in toolbar order (edit.here's swatches). Red first: the default color.
pub const COLORS: [u32; 8] = [
    0xff3b30, 0xff9500, 0xffcc00, 0x34c759, 0x0a84ff, 0xaf52de, 0xffffff, 0x1c1c1e,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Step,
    Select,
    Pen,
    Highlight,
    Arrow,
    Rectangle,
    Text,
    Redact,
    Crop,
    Frame,
    Spotlight,
}

/// (tool, icon, label, number key, letter key). Keys follow edit.here; Spotlight is Enquadre's.
const TOOLS: [(Tool, &str, &str, &str, &str); 11] = [
    (Tool::Select, "select.svg", "Select and move", "1", "V"),
    (Tool::Pen, "pen.svg", "Pen", "2", "P"),
    (Tool::Highlight, "highlight.svg", "Highlight", "3", "H"),
    (Tool::Arrow, "arrow.svg", "Arrow", "4", "A"),
    (Tool::Rectangle, "rectangle.svg", "Rectangle", "5", "U"),
    (Tool::Text, "text.svg", "Text", "6", "X"),
    (Tool::Redact, "redact.svg", "Redact", "7", "R"),
    (Tool::Crop, "crop.svg", "Crop", "8", "C"),
    (Tool::Frame, "frame.svg", "Frame and background", "9", "B"),
    (Tool::Spotlight, "spotlight.svg", "Spotlight", "", "S"),
    (Tool::Step, "step.svg", "Numbered step", "", "N"),
];

const ASPECTS: [(&str, Option<f32>); 5] = [
    ("Free", None),
    ("1:1", Some(1.)),
    ("4:3", Some(4. / 3.)),
    ("16:9", Some(16. / 9.)),
    ("9:16", Some(9. / 16.)),
];

const REDACT_STYLES: [(RedactStyle, &str, &str); 3] = [
    (RedactStyle::Pixelate, "pixels.svg", "Pixels"),
    (RedactStyle::Blur, "blur.svg", "Blur"),
    (RedactStyle::Black, "black.svg", "Black"),
];

// Focus handle slots, in tab order.
const TOOL0: usize = 0;
const ROTATE: usize = 10;
const FLIP: usize = 11;
const RESET: usize = 12;
const UNDO: usize = 13;
const REDO: usize = 14;
const COPY: usize = 15;
const SAVE: usize = 16;
const FORMAT: usize = 17;
const KEYS: usize = 18;
const ZOOM_OUT: usize = 19;
const FIT: usize = 20;
const ZOOM_IN: usize = 21;
const SLIDER0: usize = 22; // two sliders
const SEGMENT0: usize = 24; // up to five segments
const ACTION0: usize = 29; // up to six tray buttons
const SWATCH0: usize = 35; // up to fourteen swatches
const QUALITY_DOWN: usize = 49;
const QUALITY_UP: usize = 50;
const COPY_TEXT: usize = 51;
const FIT_ALL: usize = 52;
const REPOSITORY: usize = 53;
const SAVE_AS: usize = 54;
const CONTROLS: usize = 55;

/// Draggable widgets whose painted bounds map pointer positions to values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Probe {
    Size,
    Strength,
    Padding,
    Radius,
    Hue,
    Shade,
}
const PROBES: usize = 6;

/// The project's home, opened by the header's GitHub button and the star reminder.
const REPOSITORY_URL: &str = "https://github.com/Microck/enquadre";

/// Copies and saves (across sessions) before the one-time star reminder may show.
const STAR_AFTER: u32 = 5;
/// How long the editor must sit without input before the reminder shows.
const STAR_IDLE: Duration = Duration::from_secs(10);

/// How long until the one-time GitHub star reminder may show: `None` when it never will (fewer
/// than `STAR_AFTER` copies and saves, or already answered), zero when it is due. It waits for
/// `STAR_IDLE` after the last input, so it never interrupts a task.
fn star_wait(exports: u32, answered: bool, last_input: Instant, now: Instant) -> Option<Duration> {
    (exports >= STAR_AFTER && !answered)
        .then(|| STAR_IDLE.saturating_sub(now.saturating_duration_since(last_input)))
}

/// The star reminder's state in this editor. `exports` and `answered` mirror the settings file,
/// where every editor process shares them.
struct Star {
    exports: u32,
    answered: bool,
    showing: bool,
    /// The last pointer press, drag, key or button use.
    last_input: Instant,
    /// A timer is waiting to show the reminder (`arm_star`).
    armed: bool,
}

macro_rules! bundled {
    ($dir:literal: $($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../assets/", $dir, "/", $name)) as &[u8])),*]
    };
}

const ICONS: &[(&str, &[u8])] = bundled!["icons":
    "arrow.svg", "backward.svg", "black.svg", "blur.svg", "chevron.svg", "close.svg", "copy.svg",
    "crop.svg", "delete.svg", "download.svg", "flip.svg", "forward.svg", "frame.svg",
    "github.svg", "highlight.svg", "image.svg", "keyboard.svg", "logo.svg",
    "maximize.svg", "minus.svg", "pen.svg", "pixels.svg", "plus.svg", "rectangle.svg",
    "redact.svg", "redo.svg", "reset.svg", "rotate.svg", "select.svg", "spotlight.svg", "scan-text.svg", "star.svg", "step.svg", "text.svg",
    "tick.svg", "transparency.svg", "undo.svg",
];



/// Serves the bundled SVG icons to `svg().path(..)`.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| (*name).into()).collect())
    }
}

/// Register the bundled fonts before the first window. Inflate them while the UI platform starts.
pub(crate) fn run(start: impl FnOnce(&mut App) + 'static) {
    let fonts = std::thread::spawn(|| {
        let _span = crate::debug::span("editor.fonts_inflate");
        crate::fonts::editor_faces()
    });
    gpui::Application::new().with_assets(Assets).run(move |cx| {
        crate::debug::mark("editor.gpui_ready");
        {
            let _span = crate::debug::span("editor.fonts_add");
            cx.text_system()
                .add_fonts(fonts.join().expect("bundled font loader panicked"))
                .expect("bundled fonts are valid");
        }
        start(cx);
    });
}

/// Runs a child app until its last window closes.
pub(crate) fn run_windowed(start: impl FnOnce(&mut App) + 'static) {
    run(move |cx| {
        // Both Linux backends stop their event loop when the last window drops. Calling
        // quit here re-enters the X11 client during its WM_DELETE_WINDOW callback.
        #[cfg(not(target_os = "linux"))]
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        start(cx);
    });
}

/// Logical window size that shows `image` at 1:1 with the editor chrome, before clamping to the
/// work area.
pub fn preferred_size((width, height): (u32, u32), scale: f32) -> (f32, f32) {
    // Open with room around the capture for the dock, tray and drawing past its edges; small
    // captures get a comfortable window instead of the resize minimum. The work area clamps it.
    const ROOM: f32 = 160.;
    (
        (width as f32 / scale + 2. * STAGE_PAD + ROOM).clamp(OPEN_WIDTH, 1600.),
        (height as f32 / scale + HEADER + STAGE_TOP + STAGE_PAD + ROOM / 2.)
            .clamp(OPEN_HEIGHT, 1040.),
    )
}

/// Window options shared by every platform: no native caption, since the header doubles as the
/// title bar (drag area plus window controls on Windows).
pub fn window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
        titlebar: Some(TitlebarOptions {
            title: Some("Enquadre".into()),
            appears_transparent: true,
            // Centers macOS's traffic lights in the 52 px header.
            traffic_light_position: Some(point(px(20.), px(19.))),
        }),
        is_minimizable: !cfg!(target_os = "macos") || crate::settings::load().dock_icon,
        ..Default::default()
    }
}

/// What an editor export action should do with the composed image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Copy,
    /// Save in `format`; when `ask` is true, open a file dialog, otherwise write straight to
    /// the configured save folder.
    Save { format: Format, ask: bool },
}

/// Receives the composed image and requested output action. Returns success.
pub type OutputHandler = Rc<dyn Fn(RgbaImage, Output, &mut Window, &mut App) -> bool>;

/// What the editor needs from its platform shell.
pub struct Hooks {
    /// Copy or save the composed image; returns success.
    pub output: OutputHandler,
    /// The clipboard's image, for Ctrl+V.
    pub paste: Rc<dyn Fn(&mut App) -> Option<RgbaImage>>,
    /// Puts recognized text on the clipboard; returns success.
    pub copy_text: Rc<dyn Fn(String, &mut App) -> bool>,
    /// Stores the editor's preferences (an opaque line from `Prefs`), so the next editor opens
    /// with the same tool, colors and sizes.
    pub store_prefs: Rc<dyn Fn(String)>,
    /// Preferences stored by an earlier editor.
    pub prefs: Option<String>,
}

struct OcrPrompt {
    choice: OcrEngine,
    installed: bool,
    error: Option<String>,
}

#[derive(Clone, Copy, Debug)]
enum Action {
    Tool(Tool),
    Paste,
    /// Recognize the text in the image (OCR) and copy it.
    CopyText,
    ReadText(OcrEngine),
    Undo,
    Redo,
    Copy,
    Save,
    SaveAs,
    FormatMenu,
    SetFormat(Format),
    /// Steps JPEG quality by this many points (saved for every editor).
    Quality(i8),
    Shortcuts,
    /// Opens the project's GitHub page in the browser.
    Repository,
    /// The star reminder's Star on GitHub: opens the project page and answers the reminder.
    StarGitHub,
    /// The star reminder's No thanks or close: answers it without opening anything.
    StarDismiss,
    Zoom(i32),
    Fit,
    Actual,
    Rotate,
    Flip,
    Reset,
    Color(u32),
    Picker,
    Style(RedactStyle),
    Aspect(usize),
    CropDone,
    Background(Background),
    FrameOn,
    Shadow,
    Forward,
    Backward,
    Duplicate,
    Delete,
    Adjust(Probe, i32),
}

/// Pointer gesture in progress. Points are in oriented image space.
#[derive(Clone, Copy, Debug)]
enum Drag {
    None,
    /// Drawing a new shape (the last one in the document).
    Create(Pt),
    Move(usize, Pt),
    Handle(usize, usize, Pt),
    /// Crop: the fixed corner while resizing or drawing.
    CropCorner(Pt),
    /// Crop: moving, with the pointer's offset from the crop origin.
    CropMove(Pt),
    Slider(Probe),
}

pub struct EditorView {
    model: Editor,
    /// What the header calls the image: "Capture", "Clipboard image" or a file name.
    name: SharedString,
    hooks: Hooks,
    /// The last preferences line handed to `store_prefs`, to skip unchanged writes.
    stored_prefs: String,
    frame: Option<Arc<RenderImage>>,
    /// Output size of `frame`, which differs from the source after crops, turns and frames.
    frame_size: (u32, u32),
    focus: FocusHandle,
    controls: [FocusHandle; CONTROLS],
    tool: Tool,
    /// Stroke color and size for new drawings.
    color: u32,
    highlight: u32,
    size: f32,
    redact: RedactStyle,
    strength: f32,
    aspect: usize,
    format: Format,
    selected: Option<usize>,
    /// Text shape receiving keystrokes; its edit is one undo step.
    typing: Option<usize>,
    drag: Drag,
    /// Logical pixels per output pixel. `None` fits the image to the stage.
    zoom: Option<f32>,
    pan: Point<Pixels>,
    probes: Rc<[Cell<Bounds<Pixels>>; PROBES]>,
    /// Distance from the window's right edge to the OCR button's left edge, so the OCR popup
    /// stays aligned under the button even during a live window resize.
    ocr_button_inset: Rc<Cell<Option<f32>>>,
    picker: Option<(f32, f32, f32)>,
    format_menu: bool,
    shortcuts: bool,
    ocr_prompt: Option<OcrPrompt>,
    ocr_status: Option<&'static str>,
    /// Copy shows a short confirmation ("Copied", "Copied text") briefly; the counter ignores
    /// timers from earlier copies.
    copied: Option<(usize, &'static str)>,
    copies: usize,
    /// Pending OCR may write only if no newer clipboard request occurred.
    copy_request: usize,
    star: Star,
    render_stats: crate::debug::FrameStats,
    frame_stats: crate::debug::FrameStats,
}

impl EditorView {
    pub fn new(image: RgbaImage, name: SharedString, hooks: Hooks, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let span = crate::debug::span("editor.view_new");
        let (img_w, img_h) = image.dimensions();
        let focus = cx.focus_handle();
        focus.focus(window);
        let prefs = hooks.prefs.clone().unwrap_or_default();
        let saved = crate::settings::load();
        // Closing the window from its frame while the star reminder shows answers it, like No
        // thanks. Escape and the header's close button go through `close` instead.
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = this.update(cx, |this, _| {
                if this.star.showing {
                    this.answer_star();
                }
            });
            true
        });
        let mut view = Self {
            model: Editor::new(image),
            name,
            hooks,
            stored_prefs: prefs.clone(),
            frame: None,
            frame_size: (1, 1),
            focus,
            controls: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            tool: Tool::Arrow,
            color: COLORS[0],
            highlight: COLORS[2],
            // The ShareX profile's 4 px strokes.
            size: 4.,
            redact: RedactStyle::Pixelate,
            strength: 0.5,
            aspect: 0,
            format: Format::Png,
            selected: None,
            typing: None,
            drag: Drag::None,
            zoom: None,
            pan: Point::default(),
            probes: Rc::new(std::array::from_fn(|_| Cell::default())),
            ocr_button_inset: Rc::new(Cell::new(None)),
            picker: None,
            format_menu: false,
            shortcuts: false,
            ocr_prompt: None,
            ocr_status: None,
            copied: None,
            copies: 0,
            copy_request: 0,
            star: Star {
                exports: saved.exports,
                answered: saved.star_answered,
                showing: false,
                last_input: Instant::now(),
                armed: false,
            },
            render_stats: crate::debug::FrameStats::new("editor.gpui_render"),
            frame_stats: crate::debug::FrameStats::new("editor.image_frame"),
        };
        view.load_prefs(&prefs);
        view.arm_star(cx);
        span.finish_with(|| format!("{img_w}x{img_h}"));
        view
    }

    // ---- star reminder -------------------------------------------------------------------------

    /// Notes user input, which postpones the star reminder by `STAR_IDLE`.
    fn input(&mut self) {
        self.star.last_input = Instant::now();
    }

    /// Starts waiting for the star reminder if it may show and no wait is running. The wait
    /// sleeps until the editor has been idle for `STAR_IDLE` (sleeping again after any input,
    /// or while a text or drag is unfinished), then shows the card.
    fn arm_star(&mut self, cx: &mut Context<Self>) {
        let star = &self.star;
        if star.armed || star.showing || star_wait(star.exports, star.answered, star.last_input, Instant::now()).is_none() {
            return;
        }
        self.star.armed = true;
        cx.spawn(async move |this, cx| {
            loop {
                let wait = this.update(cx, |this, cx| {
                    let star = &this.star;
                    let busy = this.typing.is_some() || !matches!(this.drag, Drag::None);
                    match star_wait(star.exports, star.answered, star.last_input, Instant::now()) {
                        Some(wait) if wait.is_zero() && busy => Some(STAR_IDLE),
                        Some(wait) if !wait.is_zero() => Some(wait),
                        due => {
                            this.star.armed = false;
                            this.star.showing = due.is_some();
                            cx.notify();
                            None
                        }
                    }
                });
                match wait {
                    Ok(Some(wait)) => cx.background_executor().timer(wait).await,
                    _ => break,
                }
            }
        })
        .detach();
    }

    /// Counts a successful copy or save toward the star reminder. The count lives in the
    /// settings so every editor, now and later, adds to the same total.
    fn exported(&mut self, cx: &mut Context<Self>) {
        if self.star.answered {
            return;
        }
        let star = &mut self.star;
        let _ = crate::settings::update(|saved| {
            saved.exports = saved.exports.saturating_add(1);
            star.exports = saved.exports;
            // Another editor may have answered meanwhile.
            star.answered = saved.star_answered;
        });
        self.arm_star(cx);
    }

    /// Records the reminder as answered (starred, declined, or closed while showing), so it
    /// never shows again in any editor.
    fn answer_star(&mut self) {
        self.star.showing = false;
        self.star.answered = true;
        let _ = crate::settings::update(|saved| saved.star_answered = true);
    }

    /// Closes the editor window, answering the star reminder if it shows.
    fn close(&mut self, window: &mut Window) {
        if self.star.showing {
            self.answer_star();
        }
        window.remove_window();
    }

    /// Shows `label` in the Copy button for a moment.
    fn confirm(&mut self, label: &'static str, cx: &mut Context<Self>) {
        self.copies += 1;
        let copy = self.copies;
        self.copied = Some((copy, label));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1600)).await;
            let _ = this.update(cx, |this, cx| {
                if this.copied.map(|(n, _)| n) == Some(copy) {
                    this.copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ---- preferences ---------------------------------------------------------------------------

    /// Preferences as `key=value` pairs: the tool, stroke and highlight colors, size, redaction
    /// style and strength, and export format.
    fn prefs_line(&self) -> String {
        let tool = TOOLS.iter().position(|t| t.0 == self.tool).unwrap_or(3);
        let redact = REDACT_STYLES.iter().position(|r| r.0 == self.redact).unwrap_or(0);
        let format = Format::ALL.iter().position(|&f| f == self.format).unwrap_or(0);
        format!(
            "tool={tool} color={:06x} highlight={:06x} size={} redact={redact} strength={} format={format}",
            self.color, self.highlight, self.size, self.strength
        )
    }

    /// Applies a line from `prefs_line`; unknown or invalid pairs keep their defaults. Crop and
    /// Frame aren't restored: an editor should open ready to mark up, not mid-crop.
    fn load_prefs(&mut self, line: &str) {
        for (key, value) in line.split_whitespace().filter_map(|pair| pair.split_once('=')) {
            let index = value.parse::<usize>().ok();
            match key {
                "tool" => {
                    if let Some(&(tool, ..)) = index.and_then(|i| TOOLS.get(i))
                        && !matches!(tool, Tool::Crop | Tool::Frame)
                    {
                        self.tool = tool;
                    }
                }
                "color" => self.color = u32::from_str_radix(value, 16).unwrap_or(self.color),
                "highlight" => {
                    self.highlight = u32::from_str_radix(value, 16).unwrap_or(self.highlight)
                }
                "size" => self.size = value.parse::<f32>().unwrap_or(self.size).clamp(1., 24.),
                "redact" => {
                    if let Some(&(style, ..)) = index.and_then(|i| REDACT_STYLES.get(i)) {
                        self.redact = style;
                    }
                }
                "strength" => {
                    self.strength = value.parse::<f32>().unwrap_or(self.strength).clamp(0., 1.)
                }
                "format" => {
                    if let Some(&format) = index.and_then(|i| Format::ALL.get(i)) {
                        self.format = format;
                    }
                }
                _ => {}
            }
        }
    }

    /// Stores the preferences when they changed. Called after discrete changes (a tool, a color,
    /// a slider released), not on every slider move.
    fn store_prefs(&mut self) {
        let line = self.prefs_line();
        if line != self.stored_prefs {
            (self.hooks.store_prefs)(line.clone());
            self.stored_prefs = line;
        }
    }

    /// Adds a pasted or dropped picture as an image layer around `center` (oriented space),
    /// selected and ready to move with the Select tool.
    fn add_layer(&mut self, pixels: RgbaImage, center: Pt, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_text();
        self.drag = Drag::None;
        self.selected = Some(self.model.add_layer(pixels, center));
        self.set_tool(Tool::Select, window, cx);
    }

    /// The center of the part of the image the stage shows, in oriented space: where a pasted
    /// picture goes, so it lands in view even when zoomed in.
    fn visible_center(&self, window: &Window) -> Pt {
        let viewport = window.viewport_size();
        let (bounds, _) = self.layout(viewport, window.scale_factor());
        let stage = Bounds::from_corners(point(px(0.), px(HEADER)), point(viewport.width, viewport.height));
        self.to_work(bounds, stage.intersect(&bounds).center())
    }

    // ---- document helpers ------------------------------------------------------------------

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(frame) = self.frame.take() {
            let _ = window.drop_image(frame);
        }
        cx.notify();
    }

    fn image_frame(&mut self) -> Arc<RenderImage> {
        if self.frame.is_none() {
            let timer = crate::debug::start_frame();
            let crop = self.tool == Tool::Crop;
            let frame = self.model.display(crop);
            let size = frame.size(0);
            self.frame_size = (size.width.0 as u32, size.height.0 as u32);
            let (w, h) = self.frame_size;
            let shapes = self.model.doc().shapes.len();
            let framed = self.model.doc().frame.enabled;
            self.frame_stats.record_with(timer, || {
                format!("{w}x{h} shapes={shapes} framed={framed} crop={crop}")
            });
            self.frame = Some(frame);
        }
        self.frame.clone().expect("frame was just rendered")
    }

    /// Finishes typing: empty text disappears, anything else becomes one undo step.
    fn finish_text(&mut self) {
        if let Some(index) = self.typing.take() {
            if self.model.doc().shapes.get(index).is_some_and(|s| !s.is_visible()) {
                self.model.edit().shapes.remove(index);
                self.selected = None;
            }
            self.model.commit();
        }
    }

    fn selected_shape(&self) -> Option<&Shape> {
        self.selected.and_then(|i| self.model.doc().shapes.get(i))
    }

    /// Applies `f` to the selected shape as one undo step.
    fn restyle(&mut self, f: impl FnOnce(&mut Shape)) {
        if let Some(index) = self.selected
            && index < self.model.doc().shapes.len()
        {
            f(&mut self.model.edit().shapes[index]);
            if self.typing.is_none() {
                self.model.commit();
            }
        }
    }

    fn new_shape(&self, start: Pt) -> Shape {
        let rect = Rect::spanning(start, start);
        let (kind, color) = match self.tool {
            Tool::Pen => (Kind::Pen(vec![start]), self.color),
            Tool::Arrow => (Kind::Arrow(start, start), self.color),
            Tool::Rectangle => (Kind::Rectangle(rect), self.color),
            Tool::Highlight => (Kind::Highlight(rect), self.highlight),
            Tool::Redact => (Kind::Redact(rect, self.redact, self.strength), 0),
            Tool::Text => (Kind::Text(start, String::new()), self.color),
            // Numbers continue from the highest marker, so deleting one never renumbers others.
            Tool::Step => {
                let next = self
                    .model
                    .doc()
                    .shapes
                    .iter()
                    .filter_map(|s| match s.kind {
                        Kind::Step(_, n) => Some(n),
                        _ => None,
                    })
                    .max()
                    .unwrap_or(0)
                    + 1;
                (Kind::Step(start, next), self.color)
            }
            _ => (Kind::Spotlight(rect), 0),
        };
        Shape {
            kind,
            color: render::rgb(color),
            size: self.size,
        }
    }

    fn set_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_text();
        if tool == Tool::Frame && !self.model.doc().frame.enabled {
            // The first visit turns the frame on, since that is what the tool is for.
            self.model.edit().frame.enabled = true;
            self.model.commit();
        }
        if matches!(tool, Tool::Crop | Tool::Frame) {
            self.selected = None;
        }
        self.picker = None;
        self.tool = tool;
        self.store_prefs();
        self.changed(window, cx);
    }

    // ---- geometry --------------------------------------------------------------------------

    /// Image placement on the stage and the zoom it uses.
    fn layout(&self, viewport: gpui::Size<Pixels>, scale: f32) -> (Bounds<Pixels>, f32) {
        let (w, h) = (self.frame_size.0 as f32, self.frame_size.1 as f32);
        let top = HEADER + STAGE_TOP;
        let available_w = (f32::from(viewport.width) - 2. * STAGE_PAD).max(1.);
        let available_h = (f32::from(viewport.height) - top - STAGE_PAD).max(1.);
        // Fitting never enlarges past 100%: small captures stay crisp.
        let fit = (available_w / w).min(available_h / h).min(1. / scale);
        let zoom = self.zoom.unwrap_or(fit);
        let snap = |v: f32| (v * scale).round() / scale;
        let (dw, dh) = (snap(w * zoom).max(1. / scale), snap(h * zoom).max(1. / scale));
        let x = snap(STAGE_PAD + (available_w - dw) / 2. + f32::from(self.pan.x));
        let y = snap(top + (available_h - dh) / 2. + f32::from(self.pan.y));
        (Bounds::new(point(px(x), px(y)), size(px(dw), px(dh))), zoom)
    }

    /// View position to oriented image space, and back.
    fn to_work(&self, bounds: Bounds<Pixels>, p: Point<Pixels>) -> Pt {
        let k = f32::from(bounds.size.width) / self.frame_size.0 as f32;
        let out = pt(
            f32::from(p.x - bounds.origin.x) / k,
            f32::from(p.y - bounds.origin.y) / k,
        );
        self.model.layout(self.tool == Tool::Crop).from_output(out)
    }

    fn to_view(&self, bounds: Bounds<Pixels>, p: Pt) -> Point<Pixels> {
        let k = f32::from(bounds.size.width) / self.frame_size.0 as f32;
        let out = self.model.layout(self.tool == Tool::Crop).to_output(p);
        point(
            bounds.origin.x + px(out.x * k),
            bounds.origin.y + px(out.y * k),
        )
    }

    fn view_scale(&self, bounds: Bounds<Pixels>) -> f32 {
        f32::from(bounds.size.width) / self.frame_size.0 as f32
    }

    fn crop_rect(&self) -> Rect {
        let (w, h) = self.model.orient().size();
        self.model
            .doc()
            .crop
            .unwrap_or(Rect { x: 0., y: 0., w, h })
    }

    /// The crop corner `p` constrained by the aspect preset around the fixed corner.
    fn constrain(&self, fixed: Pt, p: Pt) -> Pt {
        let (w, h) = self.model.orient().size();
        let p = pt(p.x.clamp(0., w), p.y.clamp(0., h));
        let Some(ratio) = ASPECTS[self.aspect].1 else {
            return p;
        };
        let (mut dw, mut dh) = ((p.x - fixed.x).abs(), (p.y - fixed.y).abs());
        if dw / dh.max(1.) > ratio {
            dw = dh * ratio;
        } else {
            dh = dw / ratio;
        }
        pt(
            fixed.x + dw.copysign(p.x - fixed.x),
            fixed.y + dh.copysign(p.y - fixed.y),
        )
    }

    /// Largest crop of the preset's aspect, centered on the current crop.
    fn apply_aspect(&mut self) {
        let Some(ratio) = ASPECTS[self.aspect].1 else {
            return;
        };
        let (w, h) = self.model.orient().size();
        let (cw, ch) = if w / h > ratio { (h * ratio, h) } else { (w, w / ratio) };
        let current = self.crop_rect();
        let center = pt(current.x + current.w / 2., current.y + current.h / 2.);
        let x = (center.x - cw / 2.).clamp(0., w - cw);
        let y = (center.y - ch / 2.).clamp(0., h - ch);
        self.model.set_crop(Rect { x, y, w: cw, h: ch });
        self.model.commit();
    }

    // ---- pointer ---------------------------------------------------------------------------

    fn press(&mut self, event: &MouseDownEvent, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.input();
        self.focus.focus(window);
        self.format_menu = false;
        self.picker = None;
        let tolerance = GRAB / self.view_scale(bounds);
        let p = self.to_work(bounds, event.position);
        match self.tool {
            Tool::Crop => {
                let crop = self.crop_rect();
                let handle = HANDLE / self.view_scale(bounds);
                if let Some(i) = crop.corners().iter().position(|c| {
                    (c.x - p.x).abs() <= handle && (c.y - p.y).abs() <= handle
                }) {
                    self.drag = Drag::CropCorner(crop.corners()[(i + 2) % 4]);
                } else if crop.contains(p, 0.) {
                    self.drag = Drag::CropMove(p - pt(crop.x, crop.y));
                } else {
                    self.drag = Drag::CropCorner(p);
                }
            }
            Tool::Frame => {}
            _ => {
                let typing = self.typing;
                if typing.is_some() && typing != self.model.hit(p, tolerance) {
                    self.finish_text();
                }
                // A selected shape's handles win over drawing.
                if let Some(index) = self.selected {
                    let handle = HANDLE / self.view_scale(bounds);
                    let handles = self.model.oriented(index).handles();
                    if let Some(h) = handles.iter().position(|c| {
                        (c.x - p.x).abs() <= handle && (c.y - p.y).abs() <= handle
                    }) {
                        // Once a box corner crosses the opposite corner, its index changes.
                        let fixed = handles[(h + handles.len() / 2) % handles.len()];
                        self.drag = Drag::Handle(index, h, fixed);
                        return;
                    }
                }
                let hit = self.model.hit(p, tolerance);
                let is_text = |i: usize| matches!(self.model.doc().shapes[i].kind, Kind::Text(..));
                match (self.tool, hit) {
                    (Tool::Select, Some(i)) => {
                        self.selected = Some(i);
                        if event.click_count == 2 && is_text(i) {
                            self.typing = Some(i);
                            self.model.edit();
                        } else if self.typing != Some(i) {
                            self.drag = Drag::Move(i, p);
                        }
                    }
                    (Tool::Select, None) => self.selected = None,
                    (Tool::Text, Some(i)) if is_text(i) => {
                        self.selected = Some(i);
                        if self.typing != Some(i) {
                            self.typing = Some(i);
                            self.model.edit();
                        }
                    }
                    (Tool::Text, _) => {
                        // Text sits with its first line centered on the click.
                        let font = self.size * crate::edit::TEXT_SIZE_FACTOR;
                        let orient = self.model.orient();
                        let shape = self.new_shape(pt(p.x, p.y - font * 0.625)).map(|q| orient.inv(q));
                        let shapes = &mut self.model.edit().shapes;
                        shapes.push(shape);
                        let index = shapes.len() - 1;
                        self.typing = Some(index);
                        self.selected = Some(index);
                    }
                    _ => {
                        let orient = self.model.orient();
                        let shape = self.new_shape(p).map(|q| orient.inv(q));
                        self.model.edit().shapes.push(shape);
                        self.selected = None;
                        self.drag = Drag::Create(p);
                    }
                }
            }
        }
        self.changed(window, cx);
    }

    fn drag_to(&mut self, position: Point<Pixels>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.to_work(bounds, position);
        if !matches!(self.drag, Drag::None) {
            self.input();
        }
        match self.drag {
            Drag::None => return,
            Drag::Slider(probe) => {
                self.slide(probe, position, false);
                cx.notify();
                return;
            }
            Drag::Create(start) => {
                let index = self.model.doc().shapes.len() - 1;
                let mut shape = self.model.oriented(index);
                match &mut shape.kind {
                    Kind::Pen(points) => {
                        if points.last() != Some(&p) {
                            points.push(p);
                        }
                    }
                    Kind::Arrow(_, to) => *to = p,
                    Kind::Rectangle(r)
                    | Kind::Highlight(r)
                    | Kind::Redact(r, ..)
                    | Kind::Spotlight(r) => *r = Rect::spanning(start, p),
                    Kind::Text(..) | Kind::Step(..) | Kind::Image(..) => {}
                }
                self.model.set_oriented(index, &shape);
            }
            Drag::Move(index, last) => {
                let delta = p - last;
                let shape = self.model.oriented(index).map(|q| q + delta);
                self.model.set_oriented(index, &shape);
                self.drag = Drag::Move(index, p);
            }
            Drag::Handle(index, handle, fixed) => {
                let mut shape = self.model.oriented(index);
                shape.drag_handle(handle, fixed, p, self.model.orient().size());
                self.model.set_oriented(index, &shape);
            }
            Drag::CropCorner(fixed) => {
                let corner = self.constrain(fixed, p);
                self.model.set_crop(Rect::spanning(fixed, corner));
            }
            Drag::CropMove(offset) => {
                let crop = self.crop_rect();
                let (w, h) = self.model.orient().size();
                let origin = p - offset;
                self.model.set_crop(Rect {
                    x: origin.x.clamp(0., w - crop.w),
                    y: origin.y.clamp(0., h - crop.h),
                    ..crop
                });
            }
        }
        self.changed(window, cx);
    }

    fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::None => {}
            Drag::Create(_) => {
                let index = self.model.doc().shapes.len() - 1;
                if self.model.doc().shapes[index].is_visible() {
                    self.selected = Some(index);
                } else {
                    self.model.edit().shapes.pop();
                }
                self.model.commit();
            }
            Drag::Slider(_) => {
                self.model.commit();
                self.store_prefs();
            }
            _ => self.model.commit(),
        }
        self.changed(window, cx);
    }

    // ---- sliders and picker ------------------------------------------------------------------

    /// Slider position 0..1 and its label.
    fn probe_value(&self, probe: Probe) -> (f32, String) {
        let frame = self.model.doc().frame;
        let size = self.selected_shape().map_or(self.size, |s| s.size);
        let text = self
            .selected_shape()
            .is_some_and(|s| matches!(s.kind, Kind::Text(..)))
            || (self.selected.is_none() && self.tool == Tool::Text);
        match probe {
            Probe::Size => (
                (size - 1.) / 23.,
                if text {
                    format!("{} px", (size * crate::edit::TEXT_SIZE_FACTOR).round())
                } else {
                    format!("{size} px")
                },
            ),
            Probe::Strength => {
                let strength = match self.selected_shape().map(|s| &s.kind) {
                    Some(Kind::Redact(_, _, strength)) => *strength,
                    _ => self.strength,
                };
                (strength, format!("{}%", (strength * 100.).round()))
            }
            Probe::Padding => (frame.padding / self.max_padding(), format!("{}", frame.padding)),
            Probe::Radius => (frame.radius / 120., format!("{}", frame.radius)),
            Probe::Hue | Probe::Shade => (0., String::new()),
        }
    }

    fn max_padding(&self) -> f32 {
        let (w, h) = self.model.orient().size();
        (w.max(h) * 0.25).clamp(64., 400.).round()
    }

    fn set_probe(&mut self, probe: Probe, t: f32) {
        let t = t.clamp(0., 1.);
        match probe {
            Probe::Size => {
                let size = (1. + t * 23.).round();
                self.size = size;
                if let Some(index) = self.selected {
                    self.model.edit().shapes[index].size = size;
                }
            }
            Probe::Strength => {
                let strength = (t * 20.).round() / 20.;
                self.strength = strength;
                if let Some(index) = self.selected
                    && let Kind::Redact(_, _, s) = &mut self.model.edit().shapes[index].kind
                {
                    *s = strength;
                }
            }
            Probe::Padding => self.model.edit().frame.padding = (t * self.max_padding()).round(),
            Probe::Radius => self.model.edit().frame.radius = (t * 120.).round(),
            Probe::Hue | Probe::Shade => {}
        }
    }

    /// Moves a slider or the color picker to the pointer. `start` begins the gesture.
    fn slide(&mut self, probe: Probe, position: Point<Pixels>, start: bool) {
        let b = self.probes[probe as usize].get();
        let tx = (f32::from(position.x - b.origin.x) / f32::from(b.size.width)).clamp(0., 1.);
        let ty = (f32::from(position.y - b.origin.y) / f32::from(b.size.height)).clamp(0., 1.);
        if start {
            self.drag = Drag::Slider(probe);
        }
        match probe {
            Probe::Hue | Probe::Shade => {
                let (h, s, v) = self.picker.unwrap_or((0., 1., 1.));
                let hsv = if probe == Probe::Hue { (tx, s, v) } else { (h, tx, 1. - ty) };
                self.picker = Some(hsv);
                self.pick(hsv_to_rgb(hsv), false);
            }
            _ => self.set_probe(probe, tx),
        }
    }

    /// Sets the drawing color, and the selected shape's color while `commit` is false keeps the
    /// change live for a picker drag.
    fn pick(&mut self, color: u32, commit: bool) {
        if self.tool == Tool::Frame {
            self.model.edit().frame.background = Background::Solid(render::rgb(color));
            if commit {
                self.model.commit();
            }
            return;
        }
        let highlight = self.tool == Tool::Highlight
            || self
                .selected_shape()
                .is_some_and(|s| matches!(s.kind, Kind::Highlight(_)));
        if highlight {
            self.highlight = color;
        } else {
            self.color = color;
        }
        if let Some(index) = self.selected {
            self.model.edit().shapes[index].color = render::rgb(color);
            if commit && self.typing.is_none() {
                self.model.commit();
            }
        }
    }

    // ---- actions -------------------------------------------------------------------------------

    fn apply(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        self.input();
        if !matches!(action, Action::FormatMenu | Action::SetFormat(_) | Action::Quality(_)) {
            self.format_menu = false;
        }
        match action {
            Action::Tool(tool) => return self.set_tool(tool, window, cx),
            // An image on the clipboard becomes a layer; anything else does nothing.
            Action::Paste => {
                if let Some(image) = (self.hooks.paste)(cx) {
                    let center = self.visible_center(window);
                    self.add_layer(image, center, window, cx);
                }
                return;
            }
            Action::Copy | Action::Save | Action::SaveAs => {
                if matches!(action, Action::Copy) {
                    self.copy_request += 1;
                    self.copied = None;
                }
                self.format_menu = false;
                self.finish_text();
                let render_span = crate::debug::span("editor.export_render");
                let image = self.model.render(false);
                render_span.finish_with(|| {
                    format!(
                        "{}x{} shapes={}",
                        image.width(),
                        image.height(),
                        self.model.doc().shapes.len()
                    )
                });
                let output = match action {
                    Action::Copy => Output::Copy,
                    Action::Save => Output::Save {
                        format: self.format,
                        ask: crate::settings::load().ask_save,
                    },
                    Action::SaveAs => Output::Save {
                        format: self.format,
                        ask: true,
                    },
                    _ => unreachable!(),
                };
                if (self.hooks.output)(image, output, window, cx) {
                    match output {
                        Output::Copy => self.confirm("Copied", cx),
                        Output::Save { ask: false, .. } => self.confirm("Saved", cx),
                        Output::Save { ask: true, .. } => {}
                    }
                    self.exported(cx);
                }
            }
            Action::CopyText => {
                if self.ocr_status.is_some() { return; }
                self.finish_text();
                let Some(package) = crate::paddle::package() else {
                    return self.apply(Action::ReadText(OcrEngine::System), window, cx);
                };
                if let Some(engine) = crate::settings::load().ocr_engine {
                    return self.apply(Action::ReadText(engine), window, cx);
                }
                self.format_menu = false;
                self.ocr_prompt = Some(OcrPrompt { choice: OcrEngine::System, installed: package.installed(), error: None });
                self.focus.focus(window);
            }
            Action::ReadText(engine) => {
                if self.ocr_status.is_some() { return; }
                let prompt = self.ocr_prompt.take();
                if prompt.is_some() {
                    let _ = crate::settings::update(|s| s.ocr_engine = Some(engine));
                }
                let download = engine == OcrEngine::Paddle
                    && crate::paddle::package().is_some_and(|package| !package.installed());
                self.ocr_status = Some(if download { "Downloading PaddleOCR…" } else { "Reading text…" });
                self.copy_request += 1;
                let request = self.copy_request;
                let image = self.model.render(false);
                let copy_text = self.hooks.copy_text.clone();
                cx.spawn_in(window, async move |this, cx| {
                    let text = cx.background_executor().spawn(async move {
                        match engine {
                            OcrEngine::System => crate::ocr::recognize(&image),
                            OcrEngine::Paddle => crate::paddle::package().ok_or("Unsupported device")?.recognize(&image, download),
                        }
                    }).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.ocr_status = None;
                        cx.notify();
                        if this.copy_request != request { return; }
                        let text = match text {
                            Ok(text) => text,
                            Err(error) => {
                                if let Some(package) = crate::paddle::package() {
                                    let fallback = match engine {
                                        OcrEngine::System => OcrEngine::Paddle,
                                        OcrEngine::Paddle => OcrEngine::System,
                                    };
                                    this.ocr_prompt = Some(OcrPrompt { choice: fallback, installed: package.installed(), error: Some(error) });
                                    this.focus.focus(window);
                                } else {
                                    this.confirm("No text recognition", cx);
                                }
                                return;
                            }
                        };
                        let label = if text.is_empty() { "No text found" }
                            else if copy_text(text, cx) { "Copied text" } else { "Could not copy text" };
                        this.confirm(label, cx);
                    });
                }).detach();
            }
            Action::FormatMenu => self.format_menu = !self.format_menu,
            Action::SetFormat(format) => {
                self.format = format;
                self.format_menu = false;
                // The menu item disappears with the menu; keep shortcuts working.
                self.focus.focus(window);
            }
            Action::Shortcuts => self.shortcuts = !self.shortcuts,
            Action::Repository => cx.open_url(REPOSITORY_URL),
            Action::StarGitHub => {
                cx.open_url(REPOSITORY_URL);
                self.answer_star();
            }
            Action::StarDismiss => self.answer_star(),
            Action::Quality(step) => {
                let _ = crate::settings::update(|saved| {
                    saved.quality = (i16::from(saved.quality) + i16::from(step)).clamp(10, 100) as u8;
                });
            }
            Action::Undo | Action::Redo => {
                self.drag = Drag::None;
                if matches!(action, Action::Undo) {
                    self.finish_text();
                    self.model.undo();
                } else {
                    self.typing = None;
                    self.model.redo();
                }
                self.selected = None;
            }
            Action::Zoom(direction) => {
                let (_, current) = self.layout(window.viewport_size(), window.scale_factor());
                let factor = if direction > 0 { 1.25 } else { 0.8 };
                self.zoom = Some((current * factor).clamp(0.05, 16.));
            }
            Action::Fit => {
                self.zoom = None;
                self.pan = Point::default();
            }
            Action::Actual => self.zoom = Some(1. / window.scale_factor()),
            Action::Rotate | Action::Flip | Action::Reset => {
                self.finish_text();
                let oriented = self.model.orient().size();
                let doc = self.model.edit();
                match action {
                    Action::Rotate => doc.rotate(oriented),
                    Action::Flip => doc.flip(oriented),
                    _ => {
                        doc.turns = 0;
                        doc.flip = false;
                        doc.crop = None;
                    }
                }
                self.model.commit();
            }
            Action::Color(color) => {
                self.picker = None;
                self.pick(color, true);
            }
            Action::Picker => {
                self.picker = match self.picker {
                    Some(_) => None,
                    None => Some(rgb_to_hsv(self.current_color())),
                };
            }
            Action::Style(style) => {
                self.redact = style;
                self.restyle(|shape| {
                    if let Kind::Redact(_, s, _) = &mut shape.kind {
                        *s = style;
                    }
                });
            }
            Action::Aspect(index) => {
                self.aspect = index;
                self.apply_aspect();
            }
            Action::CropDone => return self.set_tool(Tool::Select, window, cx),
            Action::Background(background) => {
                self.model.edit().frame.background = background;
                self.model.commit();
            }
            Action::FrameOn => {
                let frame = &mut self.model.edit().frame;
                frame.enabled = !frame.enabled;
                self.model.commit();
            }
            Action::Shadow => {
                let frame = &mut self.model.edit().frame;
                frame.shadow = !frame.shadow;
                self.model.commit();
            }
            Action::Forward | Action::Backward => {
                if let Some(index) = self.selected {
                    let len = self.model.doc().shapes.len();
                    let target = if matches!(action, Action::Forward) {
                        (index + 1).min(len - 1)
                    } else {
                        index.saturating_sub(1)
                    };
                    self.model.edit().shapes.swap(index, target);
                    self.model.commit();
                    self.selected = Some(target);
                }
            }
            Action::Duplicate => {
                self.finish_text();
                if let Some(index) = self.selected {
                    let offset = pt(10., 10.);
                    let copy = self.model.oriented(index).map(|p| p + offset);
                    let orient = self.model.orient();
                    self.model.edit().shapes.push(copy.map(|p| orient.inv(p)));
                    self.model.commit();
                    self.selected = Some(self.model.doc().shapes.len() - 1);
                }
            }
            Action::Delete => {
                if let Some(index) = self.selected.take() {
                    self.typing = None;
                    self.drag = Drag::None;
                    self.model.edit().shapes.remove(index);
                    self.model.commit();
                }
            }
            Action::Adjust(probe, delta) => {
                let (t, _) = self.probe_value(probe);
                let step = match probe {
                    Probe::Size => 1. / 23.,
                    Probe::Strength => 0.05,
                    Probe::Padding => 4. / self.max_padding(),
                    _ => 2. / 120.,
                };
                self.set_probe(probe, t + step * delta as f32);
                if self.typing.is_none() {
                    self.model.commit();
                }
            }
        }
        self.store_prefs();
        self.changed(window, cx);
    }

    fn current_color(&self) -> u32 {
        if self.tool == Tool::Frame {
            return match self.model.doc().frame.background {
                Background::Solid([r, g, b]) => u32::from_be_bytes([0, r, g, b]),
                _ => 0x6366f1,
            };
        }
        match self.selected_shape() {
            Some(shape) => u32::from_be_bytes([0, shape.color[0], shape.color[1], shape.color[2]]),
            None if self.tool == Tool::Highlight => self.highlight,
            None => self.color,
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.input();
        let stroke = &event.keystroke;
        let key = stroke.key.as_str();
        let (ctrl, shift) = (stroke.modifiers.control || stroke.modifiers.platform, stroke.modifiers.shift);

        if let Some(prompt) = &mut self.ocr_prompt {
            let choice = prompt.choice;
            match key {
                "escape" => self.ocr_prompt = None,
                "enter" | "space" => self.apply(Action::ReadText(choice), window, cx),
                "tab" | "up" | "down" => prompt.choice = match choice {
                    OcrEngine::System => OcrEngine::Paddle, OcrEngine::Paddle => OcrEngine::System,
                },
                _ => {}
            }
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if let Some(index) = self.typing {
            let mut text_change = |f: &mut dyn FnMut(&mut String)| {
                if let Kind::Text(_, text) = &mut self.model.edit().shapes[index].kind {
                    f(text);
                }
            };
            match key {
                "escape" => self.finish_text(),
                "enter" if ctrl => self.finish_text(),
                "enter" => text_change(&mut |t| t.push('\n')),
                // GPUI on Windows names Space but gives it no key_char.
                "space" if !ctrl && !stroke.modifiers.alt => text_change(&mut |t| t.push(' ')),
                "backspace" => text_change(&mut |t| {
                    t.pop();
                }),
                _ if !ctrl && !stroke.modifiers.alt => match &stroke.key_char {
                    Some(typed) => {
                        let typed = typed.clone();
                        text_change(&mut |t| t.push_str(&typed));
                    }
                    None => return,
                },
                _ => return,
            }
            cx.stop_propagation();
            return self.changed(window, cx);
        }

        if key == "escape" {
            if self.shortcuts || self.picker.is_some() || self.format_menu {
                self.shortcuts = false;
                self.picker = None;
                self.format_menu = false;
            } else if !matches!(self.drag, Drag::None) {
                self.drag = Drag::None;
                self.model.cancel();
            } else if self.selected.is_some() {
                self.selected = None;
            } else {
                self.close(window);
                return;
            }
            return self.changed(window, cx);
        }
        if key == "tab" {
            if shift {
                window.focus_prev();
            } else {
                window.focus_next();
            }
            return;
        }
        let nudge = |dx: f32, dy: f32| {
            let step = if shift { 10. } else { 1. };
            Some(pt(dx * step, dy * step))
        };
        let delta = match key {
            "left" => nudge(-1., 0.),
            "right" => nudge(1., 0.),
            "up" => nudge(0., -1.),
            "down" => nudge(0., 1.),
            _ => None,
        };
        if let (Some(delta), Some(index)) = (delta, self.selected) {
            let shape = self.model.oriented(index).map(|p| p + delta);
            self.model.set_oriented(index, &shape);
            self.model.commit();
            return self.changed(window, cx);
        }
        let action = if ctrl {
            match key {
                "c" if shift => Some(Action::CopyText),
                "c" => Some(Action::Copy),
                "v" => Some(Action::Paste),
                "s" if shift => Some(Action::SaveAs),
                "s" | "e" => Some(Action::Save),
                "z" if shift => Some(Action::Redo),
                "z" => Some(Action::Undo),
                "y" => Some(Action::Redo),
                "d" => Some(Action::Duplicate),
                "]" => Some(Action::Forward),
                "[" => Some(Action::Backward),
                "0" => Some(Action::Fit),
                "1" => Some(Action::Actual),
                "=" | "+" => Some(Action::Zoom(1)),
                "-" => Some(Action::Zoom(-1)),
                _ => None,
            }
        } else if stroke.modifiers.alt {
            None
        } else {
            match key {
                "delete" | "backspace" => Some(Action::Delete),
                "enter" if self.tool == Tool::Crop => Some(Action::CropDone),
                "r" if shift => Some(Action::Rotate),
                "]" => Some(Action::Rotate),
                "f" => Some(Action::Flip),
                "0" => Some(Action::Reset),
                "=" | "+" => Some(Action::Zoom(1)),
                "-" => Some(Action::Zoom(-1)),
                "z" => Some(Action::Fit),
                "/" | "?" if shift || key == "?" => Some(Action::Shortcuts),
                _ => TOOLS
                    .iter()
                    .find(|(_, _, _, number, letter)| {
                        key == *number || key.eq_ignore_ascii_case(letter)
                    })
                    .map(|t| Action::Tool(t.0)),
            }
        };
        if let Some(action) = action {
            self.apply(action, window, cx);
        }
    }

    // ---- controls -------------------------------------------------------------------------

    /// A focusable control with click, Enter and Space activation, a tooltip, and edit.here's
    /// accent focus ring. Callers add size and look.
    fn control(
        &self,
        id: usize,
        action: Action,
        tip: Option<(SharedString, Option<SharedString>)>,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let focus = self.controls[id].clone();
        div()
            .id(("control", id))
            .track_focus(&focus)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            // On Windows the header is a drag area, and GPUI's hit test returns the first window
            // control area under the pointer. Occluding keeps the header's drag area out of the
            // hit test over buttons, so a click is a click and not a window move.
            .occlude()
            .focus(|s| s.border_color(rgba(FOCUS)))
            .active(|s| s.bg(rgba(PRESSED)))
            .when_some(tip, |this, (label, keys)| {
                this.tooltip(move |_, cx| {
                    let (label, keys) = (label.clone(), keys.clone());
                    cx.new(|_| Tip { label, keys }).into()
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                focus.focus(window);
                this.apply(action, window, cx);
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.apply(action, window, cx);
                    cx.stop_propagation();
                }
            }))
    }

    fn icon_button(
        &self,
        id: usize,
        icon: &'static str,
        action: Action,
        tip: (&'static str, Option<&'static str>),
        enabled: bool,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        self.control(id, action, Some((tip.0.into(), tip.1.map(Into::into))), cx)
            .size(px(32.))
            .hover(|s| s.bg(rgba(HOVER)))
            .child(icon_svg(icon, 16., if enabled { TEXT } else { MUTED }))
    }

    fn tool_button(&self, i: usize, cx: &Context<Self>) -> impl IntoElement {
        let (tool, icon, label, number, letter) = TOOLS[i];
        let active = self.tool == tool;
        let keys = if number.is_empty() {
            letter.to_string()
        } else {
            format!("{number} or {letter}")
        };
        self.control(TOOL0 + i, Action::Tool(tool), Some((label.into(), Some(keys.into()))), cx)
            .relative()
            .size(px(32.))
            .when(active, raised)
            .when(!active, |s| s.hover(|s| s.bg(rgba(HOVER))))
            .child(icon_svg(icon, 16., TEXT))
            .when(!number.is_empty(), |s| {
                s.child(
                    div()
                        .absolute()
                        .right(px(2.))
                        .bottom(px(1.))
                        .font_family(MONO_FONT)
                        .text_size(px(10.))
                        .line_height(px(10.))
                        .text_color(rgb(SUBTLE))
                        .child(number),
                )
            })
    }

    /// Text button used for segments and tray actions.
    fn text_button(
        &self,
        id: usize,
        action: Action,
        label: &'static str,
        icon: Option<&'static str>,
        active: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        self.control(id, action, None, cx)
            .h(px(26.))
            .px(px(8.))
            .gap(px(6.))
            .rounded(px(6.))
            .text_color(rgb(if active { TEXT } else { SUBTLE }))
            .when(active, |s| s.bg(rgb(RAISED)))
            .when(!active, |s| s.hover(|s| s.bg(rgba(HOVER))))
            .when_some(icon, |s, icon| s.child(icon_svg(icon, 14., if active { TEXT } else { SUBTLE })))
            .child(label)
    }

    fn header(&self, cx: &Context<Self>) -> impl IntoElement {
        let (w, h) = self.frame_size;
        // The Copy button only ever says Copy or Copied, at a fixed width, so the header never
        // shifts; other notices (text recognition) show beside the image size instead.
        let copied = self.copied.is_some_and(|(_, label)| label == "Copied");
        let notice = self.ocr_status.or(self.copied.map(|(_, label)| label).filter(|&label| label != "Copied"));
        let brand = div()
            .flex()
            .items_center()
            .gap_2()
            // Clear macOS's traffic lights, which sit over the header's left end.
            .pl(px(if cfg!(target_os = "macos") { 84. } else { 20. }))
            .child(
                // The Crop mark: a round world, and the square piece the frame keeps.
                icon_svg("logo.svg", 22., ACCENT),
            )
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Enquadre"),
            );
        let file = div()
            .flex()
            .items_center()
            .gap_2()
            .ml(px(20.))
            .child(icon_svg("image.svg", 16., 0xcdcdd3))
            .child(div().font_weight(FontWeight::MEDIUM).child(self.name.clone()))
            .child(
                div()
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .text_color(rgb(QUIET))
                    .child(format!("{w} × {h}")),
            )
            .when_some(notice, |file, notice| {
                file.child(
                    div()
                        .ml(px(8.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(px(12.))
                        .text_color(rgb(SUBTLE))
                        .when(matches!(notice, "Copied text" | "Saved"), |s| s.child(icon_svg("tick.svg", 14., ACCENT)))
                        .child(notice),
                )
            });
        let copy = self
            .control(COPY, Action::Copy, Some(("Copy image".into(), Some("Ctrl+C".into()))), cx)
            .h(px(32.))
            .w(px(96.))
            .gap_2()
            .font_weight(FontWeight::MEDIUM)
            .map(raised)
            .hover(|s| s.bg(rgb(0x232326)))
            .child(icon_svg(if copied { "tick.svg" } else { "copy.svg" }, 16., TEXT))
            .child(if copied { "Copied" } else { "Copy" });
        let accent = |el: gpui::Stateful<gpui::Div>| {
            el.h(px(32.))
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(rgb(BUTTON_TOP), 0.),
                    linear_color_stop(rgb(BUTTON_BOTTOM), 1.),
                ))
                .border_color(rgba(EDGE))
                .text_color(rgb(TEXT))
                .font_weight(FontWeight::MEDIUM)
                .hover(|s| s.bg(rgb(BUTTON_HOVER)))
                .active(|s| s.bg(rgb(BUTTON_PRESSED)))
                .focus(|s| s.border_color(rgba(FOCUS)))
        };
        let save = accent(self.control(
            SAVE,
            Action::Save,
            Some((format!("Save {}", self.format.label()).into(), Some("Ctrl+S".into()))),
            cx,
        ))
        .px(px(16.))
        .gap_2()
        .rounded_r(px(0.))
        .child(icon_svg("download.svg", 16., TEXT))
        .child(format!("Save {}", self.format.label()));
        let format = accent(self.control(
            FORMAT,
            Action::FormatMenu,
            Some(("Export format".into(), None)),
            cx,
        ))
        .w(px(28.))
        .rounded_l(px(0.))
        .border_l_1()
        .border_color(rgba(0x20202333))
        .child(icon_svg("chevron.svg", 14., TEXT));
        let window_button = |id: &'static str, icon: &'static str, area, close: bool| {
            div()
                .id(id)
                .window_control_area(area)
                // See `control`: hide the header's drag area behind this button from hit tests.
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .w(px(46.))
                .h_full()
                .when(close, |s| s.hover(|s| s.bg(rgb(0xc42b1c))))
                .when(!close, |s| s.hover(|s| s.bg(rgba(HOVER))))
                .child(icon_svg(icon, 14., SUBTLE))
                // Windows handles these areas through hit testing; clicks reach this listener
                // only on other platforms.
                .on_click(cx.listener(move |this, _, window, _| match area {
                    WindowControlArea::Close => this.close(window),
                    WindowControlArea::Max => window.zoom_window(),
                    _ => window.minimize_window(),
                }))
        };
        div()
            .id("header")
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(HEADER))
            .flex()
            .items_center()
            .bg(rgb(BG))
            .occlude()
            .window_control_area(WindowControlArea::Drag)
            .child(brand)
            .child(file)
            .child(div().flex_1())
            .child(self.icon_button(REPOSITORY, "github.svg", Action::Repository, ("enquadre on GitHub", None), true, cx))
            .child(self.icon_button(KEYS, "keyboard.svg", Action::Shortcuts, ("Keyboard shortcuts", Some("?")), true, cx))
            .child({
                let ocr_inset = self.ocr_button_inset.clone();
                self.icon_button(COPY_TEXT, "scan-text.svg", Action::CopyText, ("Copy text (OCR)", Some("Ctrl+Shift+C")), true, cx)
                    .relative()
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                ocr_inset.set(Some(f32::from(window.viewport_size().width - bounds.origin.x)));
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
            })
            .child(self.icon_button(UNDO, "undo.svg", Action::Undo, ("Undo", Some("Ctrl+Z")),
                self.model.can_undo() || self.typing.is_some() && self.selected_shape().is_some_and(Shape::is_visible), cx))
            .child(self.icon_button(REDO, "redo.svg", Action::Redo, ("Redo", Some("Ctrl+Y")), self.model.can_redo(), cx))
            .child(div().w(px(8.)))
            .child(copy)
            .child(div().w(px(8.)))
            .child(div().flex().child(save).child(format))
            .child(div().w(px(12.)))
            // Windows draws no caption buttons for this frameless window, so the header does.
            // macOS shows its traffic lights and Linux its window manager's title bar instead.
            .when(cfg!(windows), |header| {
                header
                    .child(window_button("minimize", "minus.svg", WindowControlArea::Min, false))
                    .child(window_button("maximize", "maximize.svg", WindowControlArea::Max, false))
                    .child(window_button("close", "close.svg", WindowControlArea::Close, true))
            })
            .when(!cfg!(windows), |header| header.pr(px(16.)))
    }

    fn format_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut menu = panel().id("formats").flex_col().items_start().p(px(4.)).w(px(180.));
        for (i, format) in Format::ALL.into_iter().enumerate() {
            let active = format == self.format;
            menu = menu.child(
                self.control(SEGMENT0 + i, Action::SetFormat(format), None, cx)
                    .w_full()
                    .h(px(30.))
                    .px(px(8.))
                    .justify_between()
                    .rounded(px(8.))
                    .hover(|s| s.bg(rgba(HOVER)))
                    .child(format!("{} image", format.label()))
                    .when(active, |s| s.child(icon_svg("tick.svg", 14., TEXT))),
            );
        }
        // JPEG is the only lossy format; its quality lives here, next to the choice.
        let quality = crate::settings::load().quality;
        menu.child(divider_h()).child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .h(px(30.))
                .pl(px(8.))
                .text_size(px(12.))
                .text_color(rgb(SUBTLE))
                .child("JPEG quality")
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(self.icon_button(QUALITY_DOWN, "minus.svg", Action::Quality(-5), ("Lower quality", None), quality > 10, cx).size(px(28.)))
                        .child(div().w(px(28.)).text_center().font_family(MONO_FONT).text_color(rgb(TEXT)).child(quality.to_string()))
                        .child(self.icon_button(QUALITY_UP, "plus.svg", Action::Quality(5), ("Higher quality", None), quality < 100, cx).size(px(28.))),
                ),
        )
        .child(divider_h())
        .child(
            self.control(SAVE_AS, Action::SaveAs, None, cx)
                .w_full()
                .h(px(30.))
                .px(px(8.))
                .justify_between()
                .rounded(px(8.))
                .hover(|s| s.bg(rgba(HOVER)))
                .child("Save as…")
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(11.))
                        .text_color(rgb(QUIET))
                        .child(platform_keys("Ctrl+Shift+S")),
                ),
        )
    }

    fn dock(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut dock = panel().id("dock").gap(px(2.)).p(px(4.));
        for i in 0..TOOLS.len() {
            if i == 6 {
                dock = dock.child(divider());
            }
            dock = dock.child(self.tool_button(i, cx));
        }
        dock.child(divider())
            .child(self.icon_button(ROTATE, "rotate.svg", Action::Rotate, ("Rotate 90°", Some("]")), true, cx))
            .child(self.icon_button(FLIP, "flip.svg", Action::Flip, ("Flip horizontally", Some("F")), true, cx))
            .child(self.icon_button(RESET, "reset.svg", Action::Reset, ("Reset crop, rotation and flip", Some("0")), true, cx))
    }

    fn swatches(&self, cx: &Context<Self>) -> impl IntoElement {
        let current = self.current_color();
        // 28 px targets that touch: the 18 px dots keep their 10 px spacing.
        let mut row = div().flex().items_center();
        for (i, color) in COLORS.into_iter().enumerate() {
            row = row.child(self.swatch(SWATCH0 + i, Action::Color(color), color, color == current, cx));
        }
        let custom = !COLORS.contains(&current);
        row.child(
            self.control(SWATCH0 + COLORS.len(), Action::Picker, Some(("Custom color".into(), None)), cx)
                .size(px(28.))
                .rounded_full()
                .hover(|s| s.bg(rgba(HOVER)))
                .child(
                    div()
                        .size(px(18.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(0xfafafa26))
                        .bg(if custom {
                            rgb(current).into()
                        } else {
                            linear_gradient(
                                135.,
                                linear_color_stop(rgb(0xff3b30), 0.),
                                linear_color_stop(rgb(0x0a84ff), 1.),
                            )
                        })
                        .when(custom, |s| {
                            s.flex().items_center().justify_center().child(icon_svg(
                                "tick.svg",
                                12.,
                                if is_light(current) { ACCENT_TEXT } else { TEXT },
                            ))
                        }),
                ),
        )
    }

    fn swatch(&self, id: usize, action: Action, color: u32, selected: bool, cx: &Context<Self>) -> impl IntoElement {
        self.control(id, action, None, cx)
            .size(px(28.))
            .rounded_full()
            .hover(|s| s.bg(rgba(HOVER)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(18.))
                    .rounded_full()
                    .bg(rgb(color))
                    .border_1()
                    .border_color(rgba(0xfafafa26))
                    .when(selected, |s| {
                        s.child(icon_svg("tick.svg", 12., if is_light(color) { ACCENT_TEXT } else { TEXT }))
                    }),
            )
    }

    fn slider(&self, slot: usize, probe: Probe, label: &'static str, cx: &Context<Self>) -> impl IntoElement {
        let (t, value) = self.probe_value(probe);
        let t = t.clamp(0., 1.);
        let probes = self.probes.clone();
        let width = 88.;
        let track = div()
            .id(("control", SLIDER0 + slot))
            .track_focus(&self.controls[SLIDER0 + slot])
            .relative()
            .w(px(width))
            .h(px(28.))
            .cursor_pointer()
            .rounded(px(14.))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus(|s| s.border_color(rgba(FOCUS)))
            .child(
                canvas(move |bounds, _, _| probes[probe as usize].set(bounds), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(div().absolute().left(px(6.)).right(px(6.)).top(px(11.)).h(px(4.)).rounded_full().bg(rgb(TRACK)))
            .child(
                div()
                    .absolute()
                    .left(px(6.))
                    .top(px(11.))
                    .h(px(4.))
                    .w(px((width - 12.) * t))
                    .rounded_full()
                    .bg(rgb(ACCENT)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(6.))
                    .left(px((width - 14.) * t - 1.))
                    .size(px(14.))
                    .rounded_full()
                    .bg(rgb(0x202023))
                    .border_2()
                    .border_color(rgb(ACCENT)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.controls[SLIDER0 + slot].focus(window);
                    this.slide(probe, event.position, true);
                    cx.stop_propagation();
                    this.changed(window, cx);
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let delta = match event.keystroke.key.as_str() {
                    "left" | "down" => -1,
                    "right" | "up" => 1,
                    _ => return,
                };
                this.apply(Action::Adjust(probe, delta), window, cx);
                cx.stop_propagation();
            }));
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(quiet(label))
            .child(track)
            .child(
                div()
                    .min_w(px(40.))
                    .text_right()
                    .font_family(MONO_FONT)
                    .text_color(rgb(SUBTLE))
                    .child(value),
            )
    }

    fn tray(&self, cx: &Context<Self>) -> impl IntoElement {
        let selected = self.selected_shape().filter(|_| self.tool != Tool::Crop);
        let label = match selected {
            Some(_) => "Selection",
            // Short names, like edit.here's tray labels.
            None if self.tool == Tool::Frame => "Frame",
            None if self.tool == Tool::Select => "Select",
            None => TOOLS.iter().find(|t| t.0 == self.tool).map_or("", |t| t.2),
        };
        let mut tray = panel()
            .id("tray")
            .h(px(36.))
            .pl(px(6.))
            .pr(px(10.))
            .gap(px(10.))
            .text_size(px(12.))
            .child(
                div()
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(6.))
                    .bg(rgb(RAISED))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            );
        let kind = selected.map(|s| &s.kind);
        let mut items: Vec<AnyElement> = Vec::new();
        let colored = match kind {
            Some(Kind::Redact(..) | Kind::Spotlight(_) | Kind::Image(..)) => false,
            Some(_) => true,
            None => matches!(
                self.tool,
                Tool::Pen | Tool::Arrow | Tool::Rectangle | Tool::Text | Tool::Highlight | Tool::Step
            ),
        };
        let sized = match kind {
            Some(Kind::Pen(_) | Kind::Arrow(..) | Kind::Rectangle(_) | Kind::Text(..) | Kind::Step(..)) => true,
            Some(_) => false,
            None => matches!(self.tool, Tool::Pen | Tool::Arrow | Tool::Rectangle | Tool::Text | Tool::Step),
        };
        let redact = match kind {
            Some(Kind::Redact(_, style, _)) => Some(*style),
            Some(_) => None,
            None => (self.tool == Tool::Redact).then_some(self.redact),
        };
        if colored {
            items.push(quiet("Color").into_any_element());
            items.push(self.swatches(cx).into_any_element());
        }
        if sized {
            if colored {
                items.push(divider().into_any_element());
            }
            items.push(self.slider(0, Probe::Size, "Size", cx).into_any_element());
        }
        if let Some(style) = redact {
            let mut segments = div().flex().items_center().gap(px(2.));
            for (i, (s, icon, name)) in REDACT_STYLES.into_iter().enumerate() {
                segments = segments.child(self.text_button(SEGMENT0 + i, Action::Style(s), name, Some(icon), s == style, cx));
            }
            items.push(quiet("Style").into_any_element());
            items.push(segments.into_any_element());
            if style != RedactStyle::Black {
                items.push(divider().into_any_element());
                items.push(self.slider(0, Probe::Strength, "Strength", cx).into_any_element());
            }
        }
        if selected.is_some() {
            items.push(divider().into_any_element());
            for (i, (icon, action, tip, key)) in [
                ("forward.svg", Action::Forward, "Bring forward", "Ctrl+]"),
                ("backward.svg", Action::Backward, "Send backward", "Ctrl+["),
                ("copy.svg", Action::Duplicate, "Duplicate", "Ctrl+D"),
                ("delete.svg", Action::Delete, "Delete", "Del"),
            ]
            .into_iter()
            .enumerate()
            {
                items.push(
                    self.icon_button(ACTION0 + i, icon, action, (tip, Some(key)), true, cx)
                        .size(px(28.))
                        .into_any_element(),
                );
            }
        } else {
            match self.tool {
                Tool::Crop => {
                    let mut segments = div().flex().items_center().gap(px(2.));
                    for (i, (name, _)) in ASPECTS.into_iter().enumerate() {
                        segments = segments.child(self.text_button(SEGMENT0 + i, Action::Aspect(i), name, None, i == self.aspect, cx));
                    }
                    let crop = self.crop_rect();
                    items.push(segments.into_any_element());
                    items.push(divider().into_any_element());
                    items.push(
                        div()
                            .font_family(MONO_FONT)
                            .text_color(rgb(SUBTLE))
                            .child(format!("{} × {}", crop.w, crop.h))
                            .into_any_element(),
                    );
                    items.push(
                        self.text_button(ACTION0, Action::CropDone, "Done", Some("tick.svg"), true, cx)
                            .into_any_element(),
                    );
                }
                Tool::Frame => {
                    let frame = self.model.doc().frame;
                    items.push(self.text_button(ACTION0, Action::FrameOn, if frame.enabled { "On" } else { "Off" }, None, frame.enabled, cx).into_any_element());
                    let mut row = div().flex().items_center().gap(px(4.));
                    row = row.child(
                        self.control(SWATCH0, Action::Background(Background::None), Some(("No background".into(), None)), cx)
                            .size(px(24.))
                            .rounded_full()
                            .hover(|s| s.bg(rgba(HOVER)))
                            .when(frame.background == Background::None, |s| s.border_color(rgb(TEXT)))
                            .child(icon_svg("transparency.svg", 16., SUBTLE)),
                    );
                    for (i, (name, base, blobs)) in PRESETS.into_iter().enumerate() {
                        let active = frame.background == Background::Preset(i);
                        row = row.child(
                            self.control(SWATCH0 + 1 + i, Action::Background(Background::Preset(i)), Some((name.into(), None)), cx)
                                .size(px(24.))
                                .rounded_full()
                                .hover(|s| s.bg(rgba(HOVER)))
                                .when(active, |s| s.border_color(rgb(TEXT)))
                                .child(
                                    div().size(px(18.)).rounded_full().bg(linear_gradient(
                                        135.,
                                        linear_color_stop(rgb(blobs[0].4), 0.),
                                        linear_color_stop(rgb(blobs.get(1).map_or(base, |b| b.4)), 1.),
                                    )),
                                ),
                        );
                    }
                    let custom = matches!(frame.background, Background::Solid(_));
                    row = row.child(
                        self.control(SWATCH0 + 1 + PRESETS.len(), Action::Picker, Some(("Custom color".into(), None)), cx)
                            .size(px(24.))
                            .rounded_full()
                            .hover(|s| s.bg(rgba(HOVER)))
                            .when(custom, |s| s.border_color(rgb(TEXT)))
                            .child(div().size(px(18.)).rounded_full().bg(if custom {
                                rgb(self.current_color()).into()
                            } else {
                                linear_gradient(135., linear_color_stop(rgb(0xff3b30), 0.), linear_color_stop(rgb(0x0a84ff), 1.))
                            })),
                    );
                    items.push(row.into_any_element());
                    items.push(divider().into_any_element());
                    items.push(self.slider(0, Probe::Padding, "Padding", cx).into_any_element());
                    items.push(self.slider(1, Probe::Radius, "Radius", cx).into_any_element());
                    items.push(self.text_button(ACTION0 + 1, Action::Shadow, "Shadow", None, frame.shadow, cx).into_any_element());
                }
                Tool::Select => items.push(quiet("Click a drawing to select it, then drag to move it").into_any_element()),
                Tool::Highlight => {
                    items.push(divider().into_any_element());
                    items.push(quiet("Drag across the image").into_any_element());
                }
                Tool::Redact => {}
                Tool::Text => {
                    items.push(divider().into_any_element());
                    items.push(quiet("Click to type").into_any_element());
                }
                Tool::Spotlight => items.push(quiet("Drag around the area to keep bright").into_any_element()),
                Tool::Step => {
                    items.push(divider().into_any_element());
                    items.push(quiet("Click to place the next number").into_any_element());
                }
                _ => {}
            }
        }
        for item in items {
            tray = tray.child(item);
        }
        tray
    }

    fn picker_panel(&self, (h, s, v): (f32, f32, f32), cx: &Context<Self>) -> impl IntoElement {
        let probes = self.probes.clone();
        let probes2 = self.probes.clone();
        let hue = hsv_to_rgb((h, 1., 1.));
        let color = hsv_to_rgb((h, s, v));
        let mut hue_bar = div().relative().flex().w(px(200.)).h(px(12.)).rounded(px(6.)).overflow_hidden();
        for i in 0..6 {
            hue_bar = hue_bar.child(div().flex_1().h_full().bg(linear_gradient(
                90.,
                linear_color_stop(rgb(hsv_to_rgb((i as f32 / 6., 1., 1.))), 0.),
                linear_color_stop(rgb(hsv_to_rgb(((i + 1) as f32 / 6., 1., 1.))), 1.),
            )));
        }
        let hue_bar = div()
            .id("hue")
            .relative()
            .cursor_pointer()
            .child(hue_bar)
            .child(canvas(move |b, _, _| probes[Probe::Hue as usize].set(b), |_, _, _, _| {}).absolute().size_full())
            .child(div().absolute().top(px(-2.)).left(px(200. * h - 4.)).w(px(8.)).h(px(16.)).rounded(px(3.)).border_2().border_color(rgb(TEXT)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, window, cx| {
                this.slide(Probe::Hue, e.position, true);
                cx.stop_propagation();
                this.changed(window, cx);
            }));
        let shade = div()
            .id("shade")
            .relative()
            .w(px(200.))
            .h(px(120.))
            .rounded(px(6.))
            .cursor_crosshair()
            .bg(linear_gradient(90., linear_color_stop(rgb(0xffffff), 0.), linear_color_stop(rgb(hue), 1.)))
            .child(
                div().absolute().size_full().rounded(px(6.)).bg(linear_gradient(
                    180.,
                    linear_color_stop(gpui::transparent_black(), 0.),
                    linear_color_stop(gpui::black(), 1.),
                )),
            )
            .child(canvas(move |b, _, _| probes2[Probe::Shade as usize].set(b), |_, _, _, _| {}).absolute().size_full())
            .child(
                div()
                    .absolute()
                    .left(px(200. * s - 6.))
                    .top(px(120. * (1. - v) - 6.))
                    .size(px(12.))
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(TEXT))
                    .bg(rgb(color)),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, window, cx| {
                this.slide(Probe::Shade, e.position, true);
                cx.stop_propagation();
                this.changed(window, cx);
            }));
        panel()
            .id("picker")
            .flex_col()
            .items_start()
            .gap(px(10.))
            .p(px(10.))
            .child(shade)
            .child(hue_bar)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .child(div().size(px(16.)).rounded(px(4.)).bg(rgb(color)))
                    .child(div().font_family(MONO_FONT).text_color(rgb(SUBTLE)).child(format!("#{color:06X}"))),
            )
    }

    fn zoom_pill(&self, zoom: f32, scale: f32, cx: &Context<Self>) -> impl IntoElement {
        let fitted = self.zoom.is_none();
        panel()
            .id("zoom")
            .p(px(4.))
            .gap(px(2.))
            .child(self.icon_button(ZOOM_OUT, "minus.svg", Action::Zoom(-1), ("Zoom out", Some("-")), true, cx))
            .child(
                self.control(FIT, Action::Actual, Some(("Zoom to 100%".into(), Some("Ctrl+1".into()))), cx)
                    .h(px(32.))
                    .w(px(48.))
                    .hover(|s| s.bg(rgba(HOVER)))
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .child(format!("{}%", (zoom * scale * 100.).round())),
            )
            .child(self.icon_button(ZOOM_IN, "plus.svg", Action::Zoom(1), ("Zoom in", Some("=")), true, cx))
            .child(
                self.control(FIT_ALL, Action::Fit, Some(("Fit to window".into(), Some("Z".into()))), cx)
                    .h(px(32.))
                    .px(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(if fitted { MUTED } else { TEXT }))
                    .hover(|s| s.bg(rgba(HOVER)))
                    .child("Fit"),
            )
    }

    /// The one-time GitHub star reminder. Its buttons are plain click targets, not focusable
    /// controls, so it never takes keyboard focus. It fades and rises in once.
    fn star_card(&self, cx: &Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, action: Action| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| this.apply(action, window, cx)))
        };
        let text = |size: f32| div().text_size(px(size)).line_height(px(size * 1.45));
        let actions = div()
            .w_full()
            .mt(px(6.))
            .flex()
            .justify_end()
            .gap(px(8.))
            .child(
                button("star-no", Action::StarDismiss)
                    .h(px(30.))
                    .px(px(12.))
                    .text_size(px(13.))
                    .text_color(rgb(SUBTLE))
                    .hover(|s| s.bg(rgba(HOVER)).text_color(rgb(TEXT)))
                    .active(|s| s.bg(rgba(PRESSED)))
                    .child("No thanks"),
            )
            .child(
                // The Save button's burgundy style.
                button("star-yes", Action::StarGitHub)
                    .h(px(30.))
                    .px(px(12.))
                    .border_1()
                    .border_color(rgba(EDGE))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgb(BUTTON_TOP), 0.),
                        linear_color_stop(rgb(BUTTON_BOTTOM), 1.),
                    ))
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(TEXT))
                    .hover(|s| s.bg(rgb(BUTTON_HOVER)))
                    .active(|s| s.bg(rgb(BUTTON_PRESSED)))
                    .child("Star on GitHub"),
            );
        panel()
            .id("star")
            .relative()
            .w(px(320.))
            .flex_col()
            .items_start()
            .gap(px(6.))
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon_svg("star.svg", 16., ACCENT))
                    .child(text(14.).font_weight(FontWeight::SEMIBOLD).child("Enjoying enquadre?")),
            )
            .child(text(13.).text_color(rgb(SUBTLE)).child(
                "If it saves you time, a star on GitHub helps other people find it. This is the only time enquadre will ask.",
            ))
            .child(actions)
            .child(
                button("star-close", Action::StarDismiss)
                    .absolute()
                    .top(px(10.))
                    .right(px(10.))
                    .size(px(24.))
                    .rounded(px(6.))
                    .hover(|s| s.bg(rgba(HOVER)))
                    .child(icon_svg("close.svg", 12., SUBTLE)),
            )
            .with_animation(
                "star-in",
                Animation::new(Duration::from_millis(200)).with_easing(gpui::ease_out_quint()),
                |card, t| card.opacity(t).top(px(8. * (1. - t))),
            )
    }

    /// Selection outline and handles, crop frame, and the text caret, drawn over the image.
    fn overlays(&self, bounds: Bounds<Pixels>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let k = self.view_scale(bounds);
        let rect_view = |r: Rect| {
            let a = self.to_view(bounds, pt(r.x, r.y));
            let b = self.to_view(bounds, pt(r.right(), r.bottom()));
            Bounds::from_corners(a, b)
        };
        let handle = |c: Point<Pixels>| {
            div()
                .absolute()
                .left(c.x - px(HANDLE / 2.))
                .top(c.y - px(HANDLE / 2.))
                .size(px(HANDLE))
                .rounded(px(2.))
                .bg(rgb(TEXT))
                .border_1()
                .border_color(rgb(BURGUNDY))
                .into_any_element()
        };
        if self.tool == Tool::Crop {
            let crop = rect_view(self.crop_rect());
            let dim = rgba(0x171719b8);
            let whole = bounds;
            // Dim around the crop, then outline it with thirds.
            for b in [
                Bounds::from_corners(whole.origin, point(whole.right(), crop.top())),
                Bounds::from_corners(point(whole.left(), crop.bottom()), whole.bottom_right()),
                Bounds::from_corners(point(whole.left(), crop.top()), point(crop.left(), crop.bottom())),
                Bounds::from_corners(point(crop.right(), crop.top()), point(whole.right(), crop.bottom())),
            ] {
                out.push(boxed(b).bg(dim).into_any_element());
            }
            out.push(boxed(crop).border_1().border_color(rgb(TEXT)).into_any_element());
            for i in 1..3 {
                let f = i as f32 / 3.;
                out.push(boxed(Bounds::new(point(crop.left() + crop.size.width * f, crop.top()), size(px(1.), crop.size.height))).bg(rgba(0xfafafa40)).into_any_element());
                out.push(boxed(Bounds::new(point(crop.left(), crop.top() + crop.size.height * f), size(crop.size.width, px(1.)))).bg(rgba(0xfafafa40)).into_any_element());
            }
            for c in [crop.origin, crop.top_right(), crop.bottom_right(), crop.bottom_left()] {
                out.push(handle(c));
            }
            return out;
        }
        if let Some(index) = self.selected
            && index < self.model.doc().shapes.len()
        {
            let shape = self.model.oriented(index);
            let b = rect_view(shape.bounds());
            out.push(
                boxed(Bounds::from_corners(b.origin - point(px(3.), px(3.)), b.bottom_right() + point(px(3.), px(3.))))
                    .border_1()
                    .border_color(rgba(0xe07a95cc))
                    .rounded(px(3.))
                    .into_any_element(),
            );
            if self.typing != Some(index) {
                for c in shape.handles() {
                    out.push(handle(self.to_view(bounds, c)));
                }
            }
            if self.typing == Some(index)
                && let Kind::Text(at, text) = &shape.kind
            {
                let (cx_, cy) = render::text_caret(text, shape.font_size());
                let top = self.to_view(bounds, pt(at.x + cx_, at.y + cy));
                out.push(
                    div()
                        .absolute()
                        .left(top.x + px(1.))
                        .top(top.y)
                        .w(px(2.))
                        .h(px(shape.font_size() * 1.25 * k))
                        .bg(rgb(ACCENT))
                        .into_any_element(),
                );
            }
        }
        out
    }

    fn ocr_panel(&self, prompt: &OcrPrompt, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let system = match std::env::consts::OS {
            "windows" => "Use Windows text recognition",
            "macos" => "Use macOS text recognition",
            _ => "Use Tesseract",
        };
        let mut menu = panel()
            .id("ocr-menu")
            .flex_col().items_start().w(px(OCR_PANEL_WIDTH)).gap(px(6.)).p(px(12.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Copy text from this capture"));
        if let Some(error) = &prompt.error {
            menu = menu.child(div().text_size(px(12.)).child(error.clone()));
        }
        let paddle = crate::paddle::package().unwrap().label(prompt.installed);
        for (id, engine, title, hint) in [
            ("ocr-system", OcrEngine::System, system.to_owned(), "Copy text now without a download."),
            ("ocr-paddle", OcrEngine::Paddle, paddle, "For more accurate text recognition across languages. Works offline after download."),
        ] {
            menu = menu.child(
                div().id(id).flex().flex_col().w_full().rounded(px(8.)).p(px(8.))
                    .when(prompt.choice == engine, |s| s.bg(rgba(HOVER)))
                    .cursor_pointer().hover(|s| s.bg(rgba(HOVER)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.apply(Action::ReadText(engine), window, cx);
                    }))
                    .child(title)
                    .child(div().text_size(px(12.)).text_color(rgb(SUBTLE)).child(hint)),
            );
        }
        let menu = menu.child(div().text_size(px(12.)).text_color(rgb(SUBTLE)).child("Change this later in Settings."));
        let left = ocr_panel_left(
            f32::from(window.viewport_size().width),
            self.ocr_button_inset.get(),
            OCR_PANEL_WIDTH,
        );
        div().id("ocr-backdrop").absolute().size_full().occlude()
            .on_click(cx.listener(|this, _, _, cx| {
                this.ocr_prompt = None;
                cx.notify();
            }))
            .child(div().absolute().top(px(HEADER - 6.)).left(px(left)).child(menu))
    }

    fn shortcuts_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        let rows: &[(&str, &[(&str, &str)])] = &[
            ("Tools", &[
                ("Select and move", "1 · V"), ("Pen", "2 · P"), ("Highlight", "3 · H"),
                ("Arrow", "4 · A"), ("Rectangle", "5 · U"), ("Text", "6 · X"),
                ("Redact", "7 · R"), ("Crop", "8 · C"), ("Frame", "9 · B"), ("Spotlight", "S"), ("Numbered step", "N"),
            ]),
            ("Edit", &[
                ("Undo / redo", "Ctrl+Z · Ctrl+Y"), ("Copy image", "Ctrl+C"), ("Copy text (OCR)", "Ctrl+Shift+C"), ("Save / Save as", "Ctrl+S · Ctrl+Shift+S"),
                ("Paste an image as a layer", "Ctrl+V"),
                ("Delete selection", "Del"), ("Duplicate", "Ctrl+D"), ("Forward / backward", "Ctrl+] · Ctrl+["),
                ("Nudge (Shift: 10 px)", "Arrows"), ("Rotate / flip / reset", "] · F · 0"),
                ("Finish crop or text", "Enter · Esc"),
            ]),
            ("View", &[("Zoom in / out", "= · -"), ("Fit / 100%", "Z · Ctrl+1"), ("Pan when zoomed", "Wheel")]),
        ];
        let mut columns = div().flex().gap(px(28.));
        for (title, keys) in rows {
            let mut column = div().flex().flex_col().gap(px(6.)).w(px(250.)).child(
                div().text_size(px(12.)).text_color(rgb(QUIET)).font_weight(FontWeight::SEMIBOLD).mb(px(4.)).child(*title),
            );
            for (label, key) in *keys {
                column = column.child(
                    div()
                        .flex()
                        .justify_between()
                        .gap(px(12.))
                        .text_size(px(13.))
                        .child(*label)
                        .child(div().font_family(MONO_FONT).text_size(px(11.)).text_color(rgb(SUBTLE)).child(platform_keys(key))),
                );
            }
            columns = columns.child(column);
        }
        div()
            .id("shortcuts-scrim")
            .absolute()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x0000008c))
            .occlude()
            .on_click(cx.listener(|this, _, window, cx| this.apply(Action::Shortcuts, window, cx)))
            .child(
                panel()
                    .id("shortcuts")
                    .flex_col()
                    .items_start()
                    .gap(px(16.))
                    .p(px(20.))
                    .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child("Keyboard shortcuts"))
                    .child(columns),
            )
    }
}

/// Horizontal position of the OCR popup, aligned with the OCR button's left edge and clamped
/// inside the viewport so it never clips on narrow windows.
fn ocr_panel_left(viewport_width: f32, right_inset: Option<f32>, panel_width: f32) -> f32 {
    let fallback_inset = if cfg!(windows) { 502. } else { 380. };
    let anchor = viewport_width - right_inset.unwrap_or(fallback_inset);
    let max_left = (viewport_width - panel_width - OCR_PANEL_MARGIN).max(OCR_PANEL_MARGIN);
    anchor.clamp(OCR_PANEL_MARGIN, max_left)
}

fn boxed(b: Bounds<Pixels>) -> gpui::Div {
    div().absolute().left(b.left()).top(b.top()).w(b.size.width).h(b.size.height)
}

fn is_light(color: u32) -> bool {
    let [_, r, g, b] = color.to_be_bytes();
    (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000 > 160
}

fn hsv_to_rgb((h, s, v): (f32, f32, f32)) -> u32 {
    let i = (h * 6.).floor();
    let f = h * 6. - i;
    let (p, q, t) = (v * (1. - s), v * (1. - f * s), v * (1. - (1. - f) * s));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let byte = |c: f32| (c * 255.).round() as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

fn rgb_to_hsv(color: u32) -> (f32, f32, f32) {
    let [_, r, g, b] = color.to_be_bytes().map(|c| c as f32 / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0. {
        0.
    } else if max == r {
        ((g - b) / d).rem_euclid(6.) / 6.
    } else if max == g {
        ((b - r) / d + 2.) / 6.
    } else {
        ((r - g) / d + 4.) / 6.
    };
    (h, if max == 0. { 0. } else { d / max }, max)
}

/// A horizontal hairline for menus.
fn divider_h() -> impl IntoElement {
    div().w_full().h(px(1.)).my(px(4.)).bg(rgba(EDGE))
}

pub(crate) fn icon_svg(path: &'static str, size: f32, color: u32) -> gpui::Svg {
    svg().path(path).flex_none().size(px(size)).text_color(rgb(color))
}

/// Shortcut labels as this platform writes them: the editor accepts Cmd for Ctrl on macOS, so
/// its labels say ⌘ (and ⇧ for Shift) there.
fn platform_keys(keys: &str) -> String {
    if cfg!(target_os = "macos") {
        keys.replace("Ctrl+Shift+", "⇧⌘").replace("Ctrl+", "⌘")
    } else {
        keys.to_owned()
    }
}

fn quiet(text: &'static str) -> impl IntoElement {
    div().flex_none().text_color(rgb(QUIET)).child(text)
}

fn divider() -> impl IntoElement {
    div().flex_none().w(px(1.)).h(px(20.)).mx(px(2.)).bg(rgba(EDGE))
}

pub(crate) fn control_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: Hsla::black().opacity(0.25),
        offset: point(px(0.), px(1.)),
        blur_radius: px(3.),
        spread_radius: px(0.),
    }]
}

/// edit.here's raised button surface: a soft top-lit gradient over the stage color plus a
/// 1px edge. GPUI has no inset shadows, so the edge is a border.
fn raised<E: Styled>(element: E) -> E {
    element
        .bg(linear_gradient(
            180.,
            linear_color_stop(rgb(0x2c2c2f), 0.),
            linear_color_stop(rgb(0x19191b), 1.),
        ))
        .border_color(rgba(EDGE))
        .shadow(control_shadow())
}

/// The floating panel used by the dock, trays, menus and the zoom pill.
pub(crate) fn panel() -> gpui::Div {
    div()
        .flex()
        .items_center()
        .rounded(px(12.))
        .border_1()
        .border_color(rgba(EDGE))
        .bg(linear_gradient(
            180.,
            linear_color_stop(rgb(0x2e2e31), 0.),
            linear_color_stop(rgb(0x1f1f22), 1.),
        ))
        .shadow(vec![
            BoxShadow {
                color: Hsla::black().opacity(0.18),
                offset: point(px(0.), px(3.)),
                blur_radius: px(9.),
                spread_radius: px(0.),
            },
            BoxShadow {
                color: Hsla::black().opacity(0.28),
                offset: point(px(0.), px(12.)),
                blur_radius: px(36.),
                spread_radius: px(0.),
            },
        ])
        .occlude()
}

/// Light tooltip with key hints, as in edit.here.
struct Tip {
    label: SharedString,
    keys: Option<SharedString>,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(8.))
            .bg(rgb(TEXT))
            .shadow(control_shadow())
            .font_family(UI_FONT)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(BG))
            .child(self.label.clone())
            .when_some(self.keys.clone(), |tip, keys| {
                tip.child(
                    div()
                        .px(px(4.))
                        .rounded(px(4.))
                        .bg(rgb(BG))
                        .text_color(rgb(TEXT))
                        .font_family(MONO_FONT)
                        .text_size(px(11.))
                        .child(platform_keys(&keys)),
                )
            })
    }
}

impl Render for EditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_timer = crate::debug::start_frame();
        // Menus and the picker remove their focused controls when they close; keep keyboard
        // shortcuts working by returning focus to the editor when nothing in it has focus.
        if !self.focus.contains_focused(window, cx) {
            self.focus.focus(window);
        }
        let frame = self.image_frame();
        let viewport = window.viewport_size();
        let scale = window.scale_factor();
        let (bounds, zoom) = self.layout(viewport, scale);

        // 24px dot grid centered on the stage, like edit.here's radial-gradient background.
        // The dots never overlap. One layer gives the whole grid one draw-order entry.
        let dots = canvas(
            |_, _, _| {},
            |stage: Bounds<Pixels>, _, window, _| window.paint_layer(stage.dilate(px(1.)), |window| {
                let step = 24.;
                let center = stage.center();
                let left = f32::from(stage.origin.x);
                let top = f32::from(stage.origin.y);
                let x0 = f32::from(center.x) - ((f32::from(center.x) - left) / step).floor() * step;
                let y0 = f32::from(center.y) - ((f32::from(center.y) - top) / step).floor() * step;
                let (right, bottom) = (left + f32::from(stage.size.width), top + f32::from(stage.size.height));
                let mut y = y0;
                while y < bottom {
                    let mut x = x0;
                    while x < right {
                        window.paint_quad(
                            fill(Bounds::new(point(px(x - 1.), px(y - 1.)), size(px(2.), px(2.))), rgba(DOT))
                                .corner_radii(px(1.)),
                        );
                        x += step;
                    }
                    y += step;
                }
            }),
        )
        .absolute()
        .top(px(HEADER))
        .left_0()
        .w_full()
        .bottom_0();

        let cursor_cross = !matches!(self.tool, Tool::Select | Tool::Frame);
        let picture = div()
            .absolute()
            .left(bounds.origin.x)
            .top(bounds.origin.y)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .when(!self.model.doc().frame.enabled || self.tool == Tool::Crop, |s| {
                s.shadow(vec![BoxShadow {
                    color: Hsla::black().opacity(0.35),
                    offset: point(px(0.), px(8.)),
                    blur_radius: px(28.),
                    spread_radius: px(0.),
                }])
            })
            .child(canvas(|_, _, _| {}, move |bounds, _, window, _| {
                if let Err(error) = window.paint_image(bounds, Default::default(), frame, 0, false) {
                    eprintln!("Could not paint the editor image: {error}");
                }
            }).size_full())
            // A faint edge keeps dark screenshots from melting into the dark stage.
            .child(div().absolute().inset_0().border_1().border_color(rgba(0xffffff1a)));

        let centered = |top: f32| div().absolute().top(px(top)).left_0().w_full().flex().justify_center();
        let overlays = self.overlays(bounds);

        let view = div()
            .id("editor")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(BG))
            .font_family(UI_FONT)
            .text_color(rgb(TEXT))
            .text_size(px(14.))
            .when(cursor_cross, |s| s.cursor_crosshair())
            .on_key_down(cx.listener(Self::key))
            // Dropping an image file adds it as a layer at the drop point, like Ctrl+V.
            .on_drop(cx.listener(move |this, paths: &gpui::ExternalPaths, window, cx| {
                if let Some(image) = paths.paths().iter().find_map(|path| image::open(path).ok()) {
                    this.input();
                    let at = this.to_work(bounds, window.mouse_position());
                    this.add_layer(image.into_rgba8(), at, window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if f32::from(event.position.y) > HEADER {
                        this.press(event, bounds, window, cx);
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.drag_to(event.position, bounds, window, cx);
                } else if !matches!(this.drag, Drag::None) {
                    this.release(window, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, window, cx| this.release(window, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, window, cx| this.release(window, cx)))
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, window, cx| {
                let delta = event.delta.pixel_delta(px(20.));
                if event.modifiers.control {
                    let direction = if delta.y > px(0.) { 1 } else { -1 };
                    this.apply(Action::Zoom(direction), window, cx);
                } else if this.zoom.is_some() {
                    this.pan += delta;
                    cx.notify();
                }
            }))
            .child(dots)
            .child(picture)
            .children(overlays)
            .child(self.header(cx))
            .child(centered(HEADER + 4.).child(self.dock(cx)))
            .child(centered(HEADER + 52.).child(self.tray(cx)))
            .when_some(self.picker, |s, hsv| s.child(centered(HEADER + 96.).child(self.picker_panel(hsv, cx))))
            .when(self.format_menu, |s| {
                s.child(div().absolute().top(px(HEADER - 6.)).right(px(150.)).child(self.format_menu(cx)))
            })
            .child(div().absolute().right(px(12.)).bottom(px(12.)).child(self.zoom_pill(zoom, scale, cx)))
            .when(self.star.showing, |s| s.child(div().absolute().left(px(12.)).bottom(px(12.)).child(self.star_card(cx))))
            .when_some(self.ocr_prompt.as_ref(), |s, prompt| s.child(self.ocr_panel(prompt, window, cx)))
            .when(self.shortcuts, |s| s.child(self.shortcuts_panel(cx)));
        let shapes = self.model.doc().shapes.len();
        self.render_stats.record_with(render_timer, || {
            format!("{}x{} shapes={shapes}", self.frame_size.0, self.frame_size.1)
        });
        view
    }
}

/// Linux development preview: opens the editor on `image`. Copy and Save write the composed
/// image next to `output` (Save uses the chosen format's extension) and print what happened, so
/// scripted checks can verify the result.
#[cfg(not(windows))]
pub fn preview(image: RgbaImage, name: String, output: std::path::PathBuf) {
    run_windowed(move |cx| {
        let (w, h) = preferred_size(image.dimensions(), 1.);
        let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
        let on_output: OutputHandler = Rc::new(move |image, out, _, _| {
            let format = match out {
                Output::Copy => Format::Png,
                Output::Save { format, .. } => format,
            };
            let path = output.with_extension(format.extension());
            let saved = render::save(&image, &path, format, crate::settings::load().quality).is_ok();
            println!(
                "{} {} {}x{}",
                if matches!(out, Output::Save { .. }) { "save" } else { "copy" },
                path.display(),
                image.width(),
                image.height()
            );
            saved
        });
        let hooks = Hooks {
            output: on_output,
            paste: Rc::new(|_| None),
            copy_text: Rc::new(|text, _| {
                println!("text {}", text.replace('\n', " | "));
                true
            }),
            store_prefs: Rc::new(|line| println!("prefs {line}")),
            prefs: std::env::var("ENQUADRE_PREFS").ok(),
        };
        cx.open_window(window_options(bounds), |window, cx| {
            cx.new(|cx| EditorView::new(image, name.into(), hooks, window, cx))
        })
        .expect("editor window opens");
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn star_reminder_waits_for_five_exports_and_ten_idle_seconds() {
        let start = Instant::now();
        let later = |secs: u64| start + Duration::from_secs(secs);
        // Too few copies and saves: never, however idle.
        assert_eq!(star_wait(4, false, start, later(60)), None);
        // Enough: it waits out the rest of the idle time after the last input.
        assert_eq!(star_wait(5, false, start, later(3)), Some(Duration::from_secs(7)));
        assert_eq!(star_wait(5, false, start, later(10)), Some(Duration::ZERO));
        assert_eq!(star_wait(12, false, start, later(90)), Some(Duration::ZERO));
        // Answered once: never again.
        assert_eq!(star_wait(50, true, start, later(60)), None);
    }

    #[test]
    fn ocr_panel_aligns_under_button_and_clamps_to_viewport() {
        // Aligned directly under the OCR button when there is room to the right.
        assert_eq!(ocr_panel_left(1600., Some(502.), 330.), 1098.);
        // Tracks the button horizontally as the window resizes because right_inset is fixed.
        assert_eq!(ocr_panel_left(1000., Some(502.), 330.), 498.);
        // Clamps inside the right margin when the button is too close to the right edge.
        assert_eq!(ocr_panel_left(600., Some(200.), 330.), 262.);
        // Clamps inside the left margin on very narrow viewports.
        assert_eq!(ocr_panel_left(360., Some(358.), 330.), 8.);
    }
}
