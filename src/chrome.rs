//! Capture-overlay chrome: the action bar under a selection and the size badge, drawn in the
//! editor's style (dark raised panel, Inter, Hugeicons, burgundy primary button).
//!
//! The overlay is plain Win32/GDI, which cannot draw antialiased rounded shapes or SVG icons,
//! so each piece is written as a small SVG and rasterized with resvg. Keeping it as SVG keeps
//! the look in one readable place and crisp at any DPI scale. This module has no Win32 code, so
//! the Linux preview build can render it to PNG for checking.

use resvg::{tiny_skia, usvg};
use std::sync::{Arc, Mutex, OnceLock};

/// What the capture screen's buttons do. Every capture screen (Windows, X11/macOS, Wayland)
/// shows these, in this order; the first is the default (Enter).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Copy,
    Save,
    Edit,
}

impl Action {
    pub const ALL: [Action; 3] = [Action::Copy, Action::Save, Action::Edit];

    /// The pre-shaped Inter label and its advance in logical pixels.
    fn label_art(self) -> (std::ops::Range<usize>, f32) {
        match self {
            Self::Copy => COPY,
            Self::Save => SAVE,
            Self::Edit => EDIT,
        }
    }

    /// The icon's file in `assets/icons`.
    pub fn icon(self) -> &'static str {
        match self {
            Action::Copy => "copy.svg",
            Action::Save => "download.svg",
            Action::Edit => "pen.svg",
        }
    }
}

/// Where the action bar goes, in any one coordinate space: right-aligned under `selection`
/// with `gap` between them, or inside the selection's bottom edge when there is no room below,
/// and always inside `area`.
pub fn place_bar(selection: [i32; 4], (w, h): (i32, i32), gap: i32, area: [i32; 4]) -> (i32, i32) {
    let x = (selection[2] - w).min(area[2] - w).max(area[0]);
    let y = if selection[3] + gap + h <= area[3] {
        (selection[3] + gap).max(area[1])
    } else {
        (selection[3] - gap - h).min(area[3] - h).max(area[1])
    };
    (x, y)
}

/// Keyboard focus after Tab (or Shift+Tab when `back`) among `count` buttons.
pub fn cycle_focus(focus: Option<usize>, count: usize, back: bool) -> usize {
    match (focus, back) {
        (None, false) => 0,
        (None, true) => count - 1,
        (Some(i), false) => (i + 1) % count,
        (Some(i), true) => (i + count - 1) % count,
    }
}

const ICONS: [(&str, &str); 3] = [
    ("copy.svg", include_str!("../assets/icons/copy.svg")),
    ("download.svg", include_str!("../assets/icons/download.svg")),
    ("pen.svg", include_str!("../assets/icons/pen.svg")),
];

// The editor's tokens (editor_ui.rs): text, secondary text and the accent.
const TEXT: &str = "#fafafa";
const SUBTLE: &str = "#ababb4";
/// Keyboard focus: a neutral ring that reads on the panel and on the burgundy primary button.
const FOCUS_RING: &str = "#fafafa99";
/// Button fills: hover and pressed, for the primary (burgundy) and ghost buttons.
const PRIMARY_HOVER: &str = "#b43e64";
const PRIMARY_PRESSED: &str = "#7d2142";
const GHOST_HOVER: &str = "#80808a26";
const GHOST_PRESSED: &str = "#80808a40";
/// The bar's shadow margin, logical pixels: it floats over any screenshot, light or dark.
const SHADOW: f32 = 12.;

/// Bar metrics in logical pixels.
pub const BAR_PAD: f32 = 4.;
pub const BUTTON_H: f32 = 32.;
const GAP: f32 = 2.;
// The same bundled fonts shape the fixed overlay labels at build time.
include!(concat!(env!("OUT_DIR"), "/capture-type.rs"));

fn outline(range: std::ops::Range<usize>) -> &'static str {
    static PATHS: OnceLock<String> = OnceLock::new();
    let paths = PATHS.get_or_init(|| {
        let bytes = crate::fonts::inflate(include_bytes!(concat!(env!("OUT_DIR"), "/capture-type.bin")));
        String::from_utf8(bytes).expect("bundled SVG paths")
    });
    &paths[range]
}


/// A rasterized piece: premultiplied RGBA, `width` x `height` physical pixels. `inset` is the
/// margin (physical pixels) around the content for its shadow: drawing the sprite at (x, y)
/// puts the content's top-left there, so blitters start `inset` up and left of it.
pub struct Sprite {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub inset: i32,
}

/// Action button layout in logical pixels. The paddings differ so the visible ink, not the
/// boxes, is centered: icons carry about 1.5 px of transparent inset inside their 16 px box,
/// and the label's measured advance includes side bearings. `button_content_looks_centered`
/// checks the result.
pub const BUTTON_PAD_ICON: f32 = 14.;
pub const BUTTON_PAD_LABEL: f32 = 15.;
pub const BUTTON_ICON: f32 = 16.;
pub const BUTTON_GAP: f32 = 8.;

/// How the capture bar's buttons look: icon and label, or only the icon (the `icon-only`
/// setting). Read once when a capture screen opens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Buttons {
    Labeled,
    IconOnly,
}

impl Buttons {
    #[cfg(not(windows))]
    pub fn saved() -> Self {
        if crate::settings::load().icon_only { Buttons::IconOnly } else { Buttons::Labeled }
    }
}

/// An icon-only button: the 16 px icon with 10 px on each side, a touch wider than tall.
const ICON_ONLY_W: f32 = 36.;

/// An action button's width: padding, icon, gap, label, padding; or the icon-only width.
pub fn button_width(action: Action, buttons: Buttons) -> f32 {
    match buttons {
        Buttons::Labeled => {
            BUTTON_PAD_ICON + BUTTON_ICON + BUTTON_GAP + action.label_art().1.ceil() + BUTTON_PAD_LABEL
        }
        Buttons::IconOnly => ICON_ONLY_W,
    }
}

fn button_widths(buttons: Buttons) -> [f32; Action::ALL.len()] {
    Action::ALL.map(|action| button_width(action, buttons))
}

/// Bar size in logical pixels.
pub fn bar_size(buttons: Buttons) -> (f32, f32) {
    let widths = button_widths(buttons);
    let inner: f32 = widths.iter().sum::<f32>() + GAP * (widths.len() - 1) as f32;
    (inner + 2. * BAR_PAD, BUTTON_H + 2. * BAR_PAD)
}

/// Button rects inside the bar, logical pixels: (x, width).
pub fn button_spans(buttons: Buttons) -> [(f32, f32); Action::ALL.len()] {
    let widths = button_widths(buttons);
    let mut x = BAR_PAD;
    widths.map(|w| {
        let span = (x, w);
        x += w + GAP;
        span
    })
}

/// Placed action bar and its button hit-rects, in one coordinate space (physical pixels on
/// Windows, X11, and Wayland; points at `scale = 1.0` on macOS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarLayout {
    pub origin: (i32, i32),
    pub size: (i32, i32),
    pub buttons: [[i32; 4]; Action::ALL.len()],
}

impl BarLayout {
    /// Places the action bar relative to `selection` inside `area` at `scale`.
    pub fn place(selection: [i32; 4], area: [i32; 4], buttons: Buttons, scale: f32) -> Self {
        let (w, h) = bar_size(buttons);
        let size = (((w * scale).ceil() as i32).min(area[2] - area[0]), (h * scale).ceil() as i32);
        let origin = place_bar(selection, size, (8. * scale).round() as i32, area);
        Self::at(origin, size, buttons, scale)
    }

    /// Computes button hit-rects for a bar already placed at `origin` with `size`.
    pub fn at(origin: (i32, i32), size: (i32, i32), buttons: Buttons, scale: f32) -> Self {
        let top = origin.1 + (BAR_PAD * scale).round() as i32;
        let bh = (BUTTON_H * scale).round() as i32;
        let buttons = button_spans(buttons).map(|(bx, bw)| {
            let left = origin.0 + (bx * scale).round() as i32;
            [left, top, left + (bw * scale).round() as i32, top + bh]
        });
        Self { origin, size, buttons }
    }

    /// Index of the action button containing `p`, if any.
    pub fn button_at(&self, p: (i32, i32)) -> Option<usize> {
        self.buttons
            .iter()
            .position(|&[x0, y0, x1, y1]| p.0 >= x0 && p.0 < x1 && p.1 >= y0 && p.1 < y1)
    }
}

/// The action bar. `hover` lightens a button; `focus` draws the keyboard ring.
pub fn bar(scale: f32, buttons: Buttons, hover: Option<usize>, focus: Option<usize>, pressed: Option<usize>) -> Sprite {
    let (w, h) = bar_size(buttons);
    let body = bar_buttons(buttons, hover, focus, pressed);
    // The buttons go over a cached panel: the panel's shadow blur is most of a bar's cost, and
    // only the buttons change while the pointer moves over them.
    let base = bar_base(scale, buttons);
    let mut out = sprite(&format!("{DEFS}{body}"), w, h, scale, SHADOW);
    for (top, under) in out.rgba.chunks_exact_mut(4).zip(base.rgba.chunks_exact(4)) {
        // Premultiplied "over": the buttons on top of the panel.
        let keep = 255 - u16::from(top[3]);
        for (t, u) in top.iter_mut().zip(under) {
            *t += ((u16::from(*u) * keep + 127) / 255) as u8;
        }
    }
    out
}

/// The bar's buttons as SVG, in the bar's logical coordinates.
fn bar_buttons(buttons: Buttons, hover: Option<usize>, focus: Option<usize>, pressed: Option<usize>) -> String {
    let mut body = String::new();
    for (i, (action, (x, bw))) in Action::ALL.into_iter().zip(button_spans(buttons)).enumerate() {
        let icon = action.icon();
        let primary = i == 0;
        let fill = match (primary, pressed == Some(i), hover == Some(i)) {
            (true, true, _) => PRIMARY_PRESSED,
            (true, false, true) => PRIMARY_HOVER,
            (true, false, false) => "url(#primary)",
            (false, true, _) => GHOST_PRESSED,
            (false, false, true) => GHOST_HOVER,
            (false, false, false) => "none",
        };
        body += &format!(
            r#"<rect x="{x}" y="{BAR_PAD}" width="{bw}" height="{BUTTON_H}" rx="8" fill="{fill}"/>"#
        );
        if primary {
            body += &format!(
                r##"<rect x="{}" y="{}" width="{}" height="{}" rx="7.5" fill="none" stroke="#80808a33"/>"##,
                x + 0.5,
                BAR_PAD + 0.5,
                bw - 1.,
                BUTTON_H - 1.
            );
        }
        if focus == Some(i) {
            body += &focus_ring(x, BAR_PAD, bw, BUTTON_H);
        }
        let icon_y = BAR_PAD + (BUTTON_H - BUTTON_ICON) / 2.;
        if buttons == Buttons::IconOnly {
            body += &icon_svg(icon, x + (bw - BUTTON_ICON) / 2., icon_y, BUTTON_ICON, TEXT);
            continue;
        }
        let label = outline(action.label_art().0);
        body += &icon_svg(icon, x + BUTTON_PAD_ICON, icon_y, BUTTON_ICON, TEXT);
        body += &format!(
            r#"<path transform="translate({} {})" fill="{TEXT}" d="{label}"/>"#,
            x + BUTTON_PAD_ICON + BUTTON_ICON + BUTTON_GAP,
            BAR_PAD + BUTTON_H / 2. + 5.
        );
    }
    body
}

/// The bar's panel and shadow without buttons, per scale and button style.
pub(crate) fn bar_base(scale: f32, buttons: Buttons) -> Arc<Sprite> {
    // Reserve the entry before rendering. If warm-up overlaps the first click,
    // only callers for the same scale and button style wait for the blur.
    type Panel = Arc<OnceLock<Arc<Sprite>>>;
    static BASES: Mutex<Vec<(u32, Buttons, Panel)>> = Mutex::new(Vec::new());
    let key = scale.to_bits();
    let entry = {
        let mut bases = BASES.lock().unwrap();
        if let Some((_, _, entry)) = bases.iter().find(|(s, b, _)| *s == key && *b == buttons) {
            entry.clone()
        } else {
            let entry = Panel::default();
            bases.push((key, buttons, entry.clone()));
            entry
        }
    };
    entry.get_or_init(|| {
        let (w, h) = bar_size(buttons);
        Arc::new(sprite(&panel(w, h, 12., true, ""), w, h, scale, SHADOW))
    }).clone()
}

/// The keyboard focus ring for a button at (x, y, w, h): 1.5 px, inset 1 px, concentric with
/// the button's 8 px corners.
fn focus_ring(x: f32, y: f32, w: f32, h: f32) -> String {
    format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="7" fill="none" stroke="{FOCUS_RING}" stroke-width="1.5"/>"#,
        x + 1.,
        y + 1.,
        w - 2.,
        h - 2.
    )
}

/// Formats an RGB triple as uppercase `#RRGGBB`.
pub fn format_hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// A visible activation prompt while Windows keeps keyboard focus in another app.
#[cfg(windows)]
pub fn activation_prompt(scale: f32) -> Sprite {
    let (path, advance) = ACTIVATE_CAPTURE;
    let path = outline(path);
    let width = advance + 24.;
    let body = format!(r#"<path transform="translate(12 22)" fill="{TEXT}" d="{path}"/>"#);
    sprite(&panel(width, 34., 7., false, &body), width, 34., scale, 0.)
}

/// The "W × H" badge shown above a selection or snapped window.
pub fn badge(scale: f32, text: &str) -> Sprite {
    let size = 12.;
    let w = mono_width(text, size) + 16.;
    let h = 24.;
    let body = number_paths(text, 8., 16.5, size, SUBTLE, &BADGE_GLYPHS);
    // No shadow: the sprite has no margin for one, so it would be blurred and then clipped.
    sprite(&panel(w, h, 7., false, &body), w, h, scale, 0.)
}

/// The magnifier badge under the capture loupe: swatch + `#RRGGBB` on the first line, pointer
/// coordinates on the second. Fixed 120 px width (matching the 15x15 loupe) unless coordinates
/// exceed it so Windows `loupe_rect` invalidation covers the whole sprite.
pub fn loupe_badge(scale: f32, x: i32, y: i32, color: [u8; 3]) -> Sprite {
    let size = 12.;
    let hex = format_hex(color);
    let coords = format!("{x}, {y}");
    let w = (mono_width(&coords, size) + 16.).max(120.);
    let h = 42.;
    let mut body = format!(
        r##"<rect x="8" y="7" width="10" height="10" rx="2.5" fill="{hex}" stroke="#fafafa33" stroke-width="1"/>"##
    );
    body += &number_paths(&hex, 24., 16.5, size, TEXT, &BADGE_GLYPHS);
    body += &number_paths(&coords, 8., 34., size, SUBTLE, &BADGE_GLYPHS);
    sprite(&panel(w, h, 7., false, &body), w, h, scale, 0.)
}

/// The capture-delay countdown shown by the pointer: the seconds left in a small panel, with a
/// margin for the panel's shadow since it floats over whatever is on screen.
pub fn countdown(scale: f32, seconds: u8) -> Sprite {
    let (w, h) = (40., 40.);
    let text = seconds.to_string();
    let x = 20. - text.len() as f32 * 0.6 * 18. / 2.;
    let body = number_paths(&text, x, 27., 18., TEXT, &COUNTDOWN_GLYPHS);
    sprite(&panel(w, h, 12., true, &body), w, h, scale, SHADOW)
}

/// Text here is a physical coordinate, a selection size, a hex color, or the countdown in seconds.
fn number_paths(text: &str, origin: f32, baseline: f32, size: f32, color: &str, glyphs: &[std::ops::Range<usize>]) -> String {
    use std::fmt::Write;
    let mut body = String::new();
    for (position, ch) in text.chars().enumerate() {
        let index = match ch {
            '0'..='9' => ch as usize - '0' as usize,
            '-' => 10,
            ',' => 11,
            '×' => 12,
            '#' => 13,
            'A'..='F' => 14 + (ch as usize - 'A' as usize),
            ' ' => continue,
            _ => unreachable!("capture label character: {ch:?}"),
        };
        let x = origin + position as f32 * (0.6 * size);
        write!(body, r#"<path transform="translate({x} {baseline})" fill="{color}" d="{}"/>"#, outline(glyphs[index].clone())).unwrap();
    }
    body
}

/// The capture label glyphs advance by 0.6 em in Ioskeley Mono.
fn mono_width(text: &str, size: f32) -> f32 {
    (text.chars().count() as f32 * 0.6 * size).ceil()
}

/// The Crop mark at `px` square in `color` (a CSS color).
#[cfg(not(windows))]
pub fn logo_colored(px: u32, color: &str) -> Sprite {
    let svg = include_str!("../assets/icons/logo.svg").replace("#000", color);
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).expect("logo SVG is valid");
    let mut pixmap = tiny_skia::Pixmap::new(px, px).expect("non-empty icon");
    let scale = px as f32 / tree.size().width();
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Sprite {
        width: px,
        height: px,
        rgba: pixmap.take(),
        inset: 0,
    }
}

/// Gradients and the shadow filter the panel and its buttons refer to.
const DEFS: &str = r##"<defs>
<linearGradient id="panel" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#2e2e31"/><stop offset="1" stop-color="#1f1f22"/></linearGradient>
<linearGradient id="primary" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#a43459"/><stop offset="1" stop-color="#8d264a"/></linearGradient>
<filter id="shadow" x="-50%" y="-50%" width="200%" height="200%"><feDropShadow dx="0" dy="2" stdDeviation="3" flood-opacity="0.2"/><feDropShadow dx="0" dy="6" stdDeviation="6" flood-opacity="0.28"/></filter>
</defs>"##;

/// edit.here's floating panel: top-lit gradient, 1px edge, and with `shadow` the editor panels'
/// two-layer shadow (the sprite needs a margin for it).
fn panel(w: f32, h: f32, radius: f32, shadow: bool, body: &str) -> String {
    let filter = if shadow { r#" filter="url(#shadow)""# } else { "" };
    format!(
        r##"{DEFS}<rect width="{w}" height="{h}" rx="{radius}" fill="url(#panel)"{filter}/>
<rect x="0.5" y="0.5" width="{}" height="{}" rx="{}" fill="none" stroke="#80808a33"/>
{body}"##,
        w - 1.,
        h - 1.,
        radius - 0.5
    )
}

/// An icon from `assets/icons` as a nested SVG at (x, y), stroked in `color`.
fn icon_svg(name: &str, x: f32, y: f32, size: f32, color: &str) -> String {
    let source = ICONS.iter().find(|(n, _)| *n == name).expect("known icon").1;
    let inner = &source[source.find('>').expect("svg tag") + 1..source.rfind("</svg>").expect("svg end")];
    format!(
        r#"<svg x="{x}" y="{y}" width="{size}" height="{size}" viewBox="0 0 24 24" fill="none">{}</svg>"#,
        inner.replace("#000", color)
    )
}

/// Renders `body` (a `w` x `h` logical drawing) at `scale`, with `margin` logical pixels of
/// room around it for a shadow.
fn sprite(body: &str, w: f32, h: f32, scale: f32, margin: f32) -> Sprite {
    // Whole physical pixels, so the content lands on the same pixel grid as without a margin.
    let inset = (margin * scale).ceil();
    let m = inset / scale;
    let (w, h) = (w + 2. * m, h + 2. * m);
    let body = format!(r#"<g transform="translate({m} {m})">{body}</g>"#);
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{body}</svg>"#
    );
    let options = usvg::Options::default();
    let tree = usvg::Tree::from_str(&svg, &options).expect("chrome SVG is valid");
    let (pw, ph) = ((w * scale).ceil() as u32, (h * scale).ceil() as u32);
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).expect("non-empty sprite");
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Sprite {
        width: pw,
        height: ph,
        rgba: pixmap.take(),
        inset: inset as i32,
    }
}

/// Black or white, whichever stands out on a pixel of this color: the magnifier's center
/// marker inverts against the pixel it marks, so it shows on white pages and dark themes alike.
pub fn marker_on(rgb: [u8; 3]) -> [u8; 3] {
    let [r, g, b] = rgb.map(u32::from);
    if (r * 299 + g * 587 + b * 114) / 1000 > 140 { [0, 0, 0] } else { [255, 255, 255] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_bar_requests_share_one_panel() {
        // The Wayland warm-up worker can race the first user interaction.
        let start = std::sync::Barrier::new(2);
        let request = || {
            start.wait();
            bar_base(1.375, Buttons::Labeled)
        };
        std::thread::scope(|scope| {
            let worker = scope.spawn(request);
            let panel = request();
            assert!(Arc::ptr_eq(&panel, &worker.join().unwrap()));
        });
    }

    #[test]
    fn bar_over_cached_panel_matches_one_pass() {
        let (w, h) = bar_size(Buttons::Labeled);
        for state in [(None, None, None), (Some(1), Some(0), None), (Some(2), None, Some(2))] {
            let composed = bar(2., Buttons::Labeled, state.0, state.1, state.2);
            let one = sprite(&panel(w, h, 12., true, &bar_buttons(Buttons::Labeled, state.0, state.1, state.2)), w, h, 2., SHADOW);
            let worst = composed.rgba.iter().zip(&one.rgba).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(worst <= 2, "differs by {worst}");
        }
    }

    /// Each button's icon-and-label ink should sit visually centered: the gaps to the button's
    /// edges may differ by the optical allowance, not by a mis-measured label.
    #[test]
    fn button_content_looks_centered() {
        let k = 2.;
        for buttons in [Buttons::Labeled, Buttons::IconOnly] {
        let sprite = bar(k, buttons, None, None, None);
        for (action, (x, w)) in Action::ALL.into_iter().zip(button_spans(buttons)) {
            let (left, right) = ((x * k) as u32 + sprite.inset as u32, ((x + w) * k) as u32 + sprite.inset as u32);
            let ink: Vec<u32> = (left..right)
                .filter(|&px| {
                    (0..sprite.height).any(|py| {
                        let p = &sprite.rgba[((py * sprite.width + px) * 4) as usize..][..4];
                        p[3] == 255 && p[0] > 200 && p[1] > 200
                    })
                })
                .collect();
            let gap_left = (ink[0] - left) as f32 / k;
            let gap_right = (right - 1 - ink[ink.len() - 1]) as f32 / k;
            println!("{buttons:?} {action:?}: {gap_left} | {gap_right}");
            assert!((gap_left - gap_right).abs() <= 2., "{action:?}: {gap_left} vs {gap_right}");
        }
        }
    }

    #[test]
    fn bar_layout_places_and_hit_tests_buttons() {
        let area = [0, 0, 1920, 1080];
        for (buttons, scale) in [(Buttons::Labeled, 1.), (Buttons::Labeled, 2.), (Buttons::IconOnly, 1.5)] {
            let layout = BarLayout::place([200, 100, 600, 400], area, buttons, scale);
            assert!(layout.origin.1 > 400, "places below selection when room allows");
            for (i, &[x0, y0, x1, y1]) in layout.buttons.iter().enumerate() {
                assert_eq!(layout.button_at(((x0 + x1) / 2, (y0 + y1) / 2)), Some(i));
            }
            // Outside bar returns None.
            assert_eq!(layout.button_at((layout.origin.0 - 1, layout.origin.1)), None);
            assert_eq!(layout.button_at((layout.origin.0, layout.origin.1 + layout.size.1 + 1)), None);
        }
        // Selection touching bottom edge places bar inside selection's bottom edge.
        let bottom = BarLayout::place([200, 700, 600, 1080], area, Buttons::Labeled, 1.);
        assert!(bottom.origin.1 + bottom.size.1 <= 1080);
        assert!(bottom.origin.1 < 1080);
    }

    #[test]
    fn bar_renders_at_scale() {
        let sprite = bar(1.5, Buttons::Labeled, Some(1), Some(0), None);
        let (w, h) = bar_size(Buttons::Labeled);
        let margin = 2 * sprite.inset as u32;
        assert_eq!((sprite.width, sprite.height), ((w * 1.5).ceil() as u32 + margin, (h * 1.5).ceil() as u32 + margin));
        // Text and icons put light pixels on the dark panel.
        assert!(sprite.rgba.chunks_exact(4).any(|p| p[0] > 230 && p[3] == 255));
        if let Ok(dir) = std::env::var("CHROME_PNG") {
            let unpremultiply = |s: &Sprite| {
                image::RgbaImage::from_fn(s.width, s.height, |x, y| {
                    let i = ((y * s.width + x) * 4) as usize;
                    let p = &s.rgba[i..i + 4];
                    let a = p[3].max(1) as u32;
                    image::Rgba([
                        (p[0] as u32 * 255 / a) as u8,
                        (p[1] as u32 * 255 / a) as u8,
                        (p[2] as u32 * 255 / a) as u8,
                        p[3],
                    ])
                })
            };
            unpremultiply(&sprite).save(format!("{dir}/bar.png")).unwrap();
            unpremultiply(&bar(1.5, Buttons::IconOnly, None, Some(0), None)).save(format!("{dir}/bar-icons.png")).unwrap();
            unpremultiply(&badge(1.5, "934 × 583")).save(format!("{dir}/badge.png")).unwrap();
            unpremultiply(&loupe_badge(2., 1240, 680, [0x3b, 0x82, 0xf6])).save(format!("{dir}/loupe-badge.png")).unwrap();
        }
    }

    #[test]
    fn loupe_badge_formats_hex_and_renders_swatch() {
        assert_eq!(format_hex([0xe0, 0x7a, 0x95]), "#E07A95");
        assert_eq!(format_hex([0x00, 0x0f, 0xff]), "#000FFF");
        let s = loupe_badge(1., 1240, 680, [0x22, 0xcc, 0x44]);
        assert_eq!((s.width, s.height), (120, 42));
        // Swatch interior around (13, 12) should contain the vivid green sample color.
        let i = ((12 * s.width + 13) * 4) as usize;
        assert!(s.rgba[i + 1] > 180 && s.rgba[i] < 60 && s.rgba[i + 2] < 90);
        // Hex glyphs (#22CC44) put bright TEXT pixels on the upper row.
        assert!(
            (0..22).any(|y| (24..90).any(|x| {
                let p = &s.rgba[((y * s.width + x) * 4) as usize..][..4];
                p[0] > 220 && p[1] > 220 && p[2] > 220
            }))
        );
    }
}
