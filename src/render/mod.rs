//! Pixel compositing shared by the editor preview, Copy and Save, so all three agree.
//!
//! Drawing follows edit.here's renderer (MIT, Copyright (c) 2026 OpenCore): arrow head
//! proportions, text at Inter SemiBold with 1.25 line height, redaction cell sizes scaled to the
//! image, and the mesh-gradient frame presets with ambient plus contact shadow.

mod export;
mod frame;

pub use export::{Format, save, save_new, save_png, write_png};
#[cfg(unix)]
pub(crate) use export::scrub_transparent_rgb_in_place;
pub use frame::{PRESETS, rgb};
pub(crate) use frame::preview_backdrop;

use crate::edit::{Document, Kind, Layer, Layout, Orient, Pt, Rect, RedactStyle, Shape, pt};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{Rgba, RgbaImage, imageops};
use std::{
    borrow::Cow,
    cell::RefCell,
    ops::Range,
    sync::{Arc, LazyLock, OnceLock},
};

static TEXT_FONT: LazyLock<FontRef<'static>> = LazyLock::new(|| {
    FontRef::try_from_slice(crate::fonts::semibold())
        .expect("bundled font parses")
});

/// Shared GPUI text system registered by editor processes so non-Latin glyphs (such as Japanese
/// kana and kanji) resolve through the OS font fallback without bundling heavy CJK fonts.
static TEXT_SYSTEM: OnceLock<Arc<gpui::TextSystem>> = OnceLock::new();
static TEXT_FONT_ID: OnceLock<gpui::FontId> = OnceLock::new();

pub(crate) fn set_text_system(system: Arc<gpui::TextSystem>) {
    let _ = TEXT_SYSTEM.set(system);
}

fn fallback_text_system() -> Option<(&'static gpui::TextSystem, gpui::FontId)> {
    let system = TEXT_SYSTEM.get()?;
    let font_id = *TEXT_FONT_ID.get_or_init(|| {
        let mut font = gpui::font(crate::ui::UI_FONT);
        font.weight = gpui::FontWeight::SEMIBOLD;
        system.resolve_font(&font)
    });
    Some((system.as_ref(), font_id))
}

/// Whether the bundled Inter SemiBold face contains a glyph for every character in `line`.
/// Keeping pure-Latin lines on `ab_glyph` avoids querying OS system fonts until needed.
fn bundled_covers(line: &str) -> bool {
    line.chars().all(|ch| TEXT_FONT.glyph_id(ch).0 != 0)
}

/// ab_glyph scales ascent + descent to the requested size, while GPUI scales the em square.
fn fallback_layout(line: &str, font_size: f32) -> Option<(&'static gpui::TextSystem, gpui::LineLayout)> {
    if bundled_covers(line) {
        return None;
    }
    let (system, font_id) = fallback_text_system()?;
    let units_per_em = TEXT_FONT.units_per_em().expect("bundled font has an em size");
    let em_size = gpui::px(font_size * units_per_em / TEXT_FONT.height_unscaled());
    Some((system, system.layout_line(line, em_size, font_id)))
}

pub const LINE_HEIGHT: f32 = 1.25;
/// Highlight box opacity (the ShareX default, 25%).
const HIGHLIGHT_ALPHA: f32 = 63. / 255.;
/// How much Spotlight darkens outside its box (the ShareX default, 30%).
const SPOTLIGHT_DIM: f32 = 77. / 255.;

fn samples_neighbors(shape: &Shape) -> bool {
    matches!(shape.kind, Kind::Redact(_, RedactStyle::Blur | RedactStyle::Pixelate, ..))
}

/// Composes the document. `framed` adds the frame (background, padding, corners, shadow).
pub fn compose(
    source: RgbaImage,
    doc: &Document,
    orient: Orient,
    layout: Layout,
    framed: bool,
) -> RgbaImage {
    let span = crate::debug::slow_span("render.compose", crate::debug::SLOW_FRAME_US);
    let image = oriented(Cow::Owned(source), doc.turns, doc.flip);
    let r = layout.visible;
    let cropped = if layout.source_clip.is_none() && r.x == 0. && r.y == 0.
        && image.dimensions() == (r.w as u32, r.h as u32)
    {
        image
    } else {
        let clip = layout.source_clip.unwrap_or(r);
        let (x, y, right, bottom) = clip.pixels(image.width(), image.height());
        let mut canvas = RgbaImage::new(r.w as u32, r.h as u32);
        if x < right && y < bottom {
            let source = imageops::crop_imm(&image, x, y, right - x, bottom - y);
            imageops::replace(&mut canvas, &*source, x as i64 - r.x as i64, y as i64 - r.y as i64);
        }
        canvas
    };
    let out = compose_canvas(cropped, doc, orient, layout, framed, 1.);
    span.finish_with(|| {
        format!(
            "{}x{} shapes={} framed={framed}",
            out.width(),
            out.height(),
            doc.shapes.len()
        )
    });
    out
}

pub(crate) fn frame_content(shape: &Shape) -> bool {
    matches!(shape.kind, Kind::Image(..) | Kind::Text(..))
}

pub(crate) fn compose_canvas(
    mut cropped: RgbaImage, doc: &Document, orient: Orient, layout: Layout, framed: bool, scale: f32,
) -> RgbaImage {
    let r = layout.visible;
    // Cropping must never make the redaction grid finer. Frame padding is decorative.
    let long_edge = (orient.width.max(orient.height) * scale).max(r.w).max(r.h);
    let project = |shape: &Shape, offset: Pt| {
        let mut mapped = shape.map(|p| {
            let p = orient.fwd(p);
            pt(p.x * scale, p.y * scale) + offset
        });
        mapped.size *= scale;
        mapped
    };
    let radius = if framed { (doc.frame.radius * scale).clamp(0., r.w.min(r.h) / 2.) } else { 0. };
    let offset = layout.to_output(pt(0., 0.));
    // Keep the dim layer at the first spotlight, even when a frame splits the paint passes.
    let mut first_spot = None;
    let mut openings = Vec::new();
    let padding = 2 * layout.padding as u32;
    for shape in &doc.shapes {
        if matches!(shape.kind, Kind::Spotlight(r) if r.w > 0. && r.h > 0.) {
            first_spot.get_or_insert(shape);
            let area = project(shape, offset).bounds();
            openings.push(area.pixels(r.w as u32 + padding, r.h as u32 + padding));
        }
    }
    openings.sort_unstable_by_key(|area| area.0);
    let paint = |target: &mut RgbaImage, shapes: &[Shape], offset: Pt| {
        let canvas = r.offset(offset);
        let source = layout.source_clip.unwrap_or(r).offset(offset);
        for shape in shapes {
            if matches!(shape.kind, Kind::Spotlight(_)) && !first_spot.is_some_and(|s| std::ptr::eq(shape, s)) {
                continue;
            }
            let shape = project(shape, offset);
            let bounds = if shape.crop_with_source { source } else { canvas };
            draw(target, &shape, doc.turns, doc.flip, PaintContext { scale, bounds, long_edge, openings: &openings });
        }
    };
    let mut shapes = doc.shapes.as_slice();
    let mut out = if framed {
        let (base, rest) = shapes.split_at(shapes.iter().take_while(|s| frame_content(s)).count());
        paint(&mut cropped, base, pt(-r.x, -r.y));
        // Filters crossing into padding or sampling a corner need both scenes,
        // even when there is no later layer.
        let before_rounding = |shape: &Shape| {
            let filter = samples_neighbors(shape);
            if !frame_content(shape) && !filter {
                return false;
            }
            if matches!(shape.kind, Kind::Redact(_, _, _, true)) {
                return true;
            }
            let mapped = project(shape, pt(0., 0.));
            let bounds = mapped.bounds();
            let crosses_edge = bounds.x < r.x || bounds.y < r.y
                || bounds.right() > r.right() || bounds.bottom() > r.bottom();
            if filter && crosses_edge {
                return true;
            }
            let margin = radius + if matches!(mapped.kind, Kind::Text(..)) {
                (mapped.font_size() * 0.25).ceil()
            } else {
                1. // Image origins and dimensions round independently.
            };
            (bounds.x < r.x + margin || bounds.right() > r.right() - margin)
                && (bounds.y < r.y + margin || bounds.bottom() > r.bottom() - margin)
        };
        let end = if radius > 0. { rest.iter().rposition(before_rounding).map_or(0, |i| i + 1) } else { 0 };
        let (mixed, top) = rest.split_at(end);
        shapes = top;
        frame::frame(&cropped, doc, layout.padding as u32, radius, |inside, outside| {
            paint(inside, mixed, offset);
            for shape in mixed.iter().filter(|s| !frame_content(s)) {
                paint(outside.to_mut(), std::slice::from_ref(shape), offset);
            }
        })
    } else {
        cropped
    };
    paint(&mut out, shapes, offset);
    out
}

/// The source flipped then turned, matching [`Orient::fwd`].
fn oriented(mut source: Cow<'_, RgbaImage>, turns: u8, flip: bool) -> RgbaImage {
    if flip {
        imageops::flip_horizontal_in_place(source.to_mut());
    }
    match turns % 4 {
        1 => imageops::rotate90(source.as_ref()),
        2 => {
            imageops::rotate180_in_place(source.to_mut());
            source.into_owned()
        }
        3 => imageops::rotate270(source.as_ref()),
        _ => source.into_owned(),
    }
}

/// Undoes [`oriented`]: the image that becomes `image` once flipped then turned.
pub fn unoriented(image: &RgbaImage, turns: u8, flip: bool) -> RgbaImage {
    let turned = match turns % 4 {
        1 => imageops::rotate270(image),
        2 => imageops::rotate180(image),
        3 => imageops::rotate90(image),
        _ => image.clone(),
    };
    if flip { imageops::flip_horizontal(&turned) } else { turned }
}

#[derive(Clone, Copy)]
struct PaintContext<'a> {
    scale: f32,
    bounds: Rect,
    long_edge: f32,
    openings: &'a [(u32, u32, u32, u32)],
}

fn line(image: &mut RgbaImage, from: Pt, to: Pt, half: f32, color: [u8; 3]) {
    let (width, height) = image.dimensions();
    // Restrict each scanline to the segment within one stroke radius of it. A single
    // segment never overlaps itself, so it can blend straight into the image.
    let ink = Rgba([color[0], color[1], color[2], 255]);
    let reach = half + 0.5;
    let (a, b) = if from.y < to.y { (from, to) } else { (to, from) };
    let x_at = |y: f32| a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y)).clamp(0., 1.);
    for y in (a.y - reach) as u32..((b.y + reach).ceil() as u32).min(height) {
        let cy = y as f32 + 0.5;
        let (l, r) = if a.y == b.y { (a.x, b.x) } else { (x_at(cy - reach), x_at(cy + reach)) };
        for x in (l.min(r) - reach) as u32..((l.max(r) + reach).ceil() as u32).min(width) {
            let distance = crate::edit::distance(pt(x as f32 + 0.5, cy), from, to);
            if distance < reach {
                over(&mut image[(x, y)], ink, (reach - distance).min(1.));
            }
        }
    }
}

fn circle(image: &mut RgbaImage, r: Rect, half: f32, color: [u8; 3], fill: Option<u32>) {
    let (width, height) = image.dimensions();
    let center = r.center();
    let radius = r.w / 2.;
    let reach = half + 0.5;
    let stroke = Rgba([color[0], color[1], color[2], 255]);
    let fill = fill.map(|value| {
        let [r, g, b] = rgb(value);
        Rgba([r, g, b, 255])
    });
    // Only the two arcs on each row need a distance calculation.
    let outer = radius + reach;
    let inner = (radius - reach).max(0.);
    for y in (center.y - outer) as u32..((center.y + outer).ceil() as u32).min(height) {
        let dy = y as f32 + 0.5 - center.y;
        let span = |r: f32| (r * r - dy * dy).max(0.).sqrt();
        let (outside, inside) = (span(outer), span(inner));
        let x0 = (center.x - outside) as u32;
        let x1 = ((center.x + outside).ceil() as u32).min(width);
        let left = ((center.x - inside).ceil() as u32).min(x1);
        let right = ((center.x + inside) as u32).max(left);
        if let Some(fill) = fill {
            for x in left..right.min(x1) {
                image[(x, y)] = fill;
            }
        }
        for x in (x0..left).chain(right..x1) {
            let edge = (x as f32 + 0.5 - center.x).hypot(dy) - radius;
            if edge < 0. && let Some(fill) = fill {
                image[(x, y)] = fill;
            }
            if edge.abs() < reach {
                over(&mut image[(x, y)], stroke, (reach - edge.abs()).min(1.));
            }
        }
    }
}

fn fill_rect(image: &mut RgbaImage, rect: Rect, color: u32, clip: (u32, u32, u32, u32)) {
    let [r, g, b] = rgb(color);
    let (left, top, right, bottom) = clip;
    let (x0, y0, x1, y1) = rect.pixels(right, bottom);
    for y in y0.max(top)..y1 {
        for x in x0.max(left)..x1 {
            image[(x, y)] = Rgba([r, g, b, 255]);
        }
    }
}

/// Keep pasted pixels and text inside the crop so adding a frame cannot reveal cropped content.
fn draw(image: &mut RgbaImage, shape: &Shape, turns: u8, flip: bool, content: PaintContext<'_>) {
    let (width, height) = image.dimensions();
    let clip = content.bounds.pixels(width, height);
    let color = shape.color;
    match &shape.kind {
        Kind::Pen(points) => {
            let mut mask = Mask::around(image, shape.bounds());
            let radius = shape.size / 2.;
            if points.len() == 1 {
                mask.capsule(points[0], points[0], radius);
            }
            for pair in points.windows(2) {
                mask.capsule(pair[0], pair[1], radius);
            }
            mask.paint(image, color);
        }
        Kind::Arrow(from, to) => {
            let mut mask = Mask::around(image, shape.bounds());
            arrow(&mut mask, *from, *to, shape.size, content.scale);
            mask.paint(image, color);
        }
        Kind::Line(from, to) => line(image, *from, *to, shape.size / 2., color),
        Kind::Circle(r, fill) => circle(image, *r, shape.size / 2., color, *fill),
        Kind::Rectangle(r, fill) => {
            if let Some(fill) = fill {
                // Paint up to the stroke center so its antialiased inner edge blends over the fill.
                fill_rect(image, *r, *fill, (0, 0, width, height));
            }
            let mut mask = Mask::around(image, shape.bounds());
            let half = shape.size / 2.;
            let outer = Rect {
                x: r.x - half,
                y: r.y - half,
                w: r.w + shape.size,
                h: r.h + shape.size,
            };
            let inner = Rect {
                x: r.x + half,
                y: r.y + half,
                w: r.w - shape.size,
                h: r.h - shape.size,
            };
            let hollow = inner.w > 0. && inner.h > 0.;
            mask.fill(outer, hollow.then_some(inner), |p| {
                outer.contains(p, 0.) && !(hollow && inner.contains(p, 0.))
            });
            mask.paint(image, color);
        }
        Kind::Highlight(r) => {
            let ink = Rgba([color[0], color[1], color[2], 255]);
            let (x0, y0, x1, y1) = r.pixels(image.width(), image.height());
            for y in y0..y1 {
                for x in x0..x1 {
                    over(image.get_pixel_mut(x, y), ink, HIGHLIGHT_ALPHA);
                }
            }
        }
        Kind::Spotlight(_) => {
            // Walk the gaps between sorted openings, merging overlaps as we go.
            for y in 0..height {
                let mut start = 0;
                let mut dim = |start, end| {
                    for x in start..end {
                        blend(image.get_pixel_mut(x, y), [0; 3], SPOTLIGHT_DIM);
                    }
                };
                for &(left, top, right, bottom) in content.openings {
                    if (top..bottom).contains(&y) {
                        dim(start, left);
                        start = start.max(right);
                    }
                }
                dim(start, width);
            }
        }
        Kind::Redact(r, style, strength, outside) => {
            redact(image, *r, *style, redaction_cell(*strength, content.long_edge), *outside);
        }
        Kind::Text(at, text, background) => {
            let font_size = shape.font_size();
            let bounds = shape.bounds();
            if let Some(color) = background {
                fill_rect(image, bounds, *color, clip);
            }
            // Extra mask margin keeps tall CJK/fallback glyphs from clipping at large sizes.
            let pad = (font_size * 0.25).ceil();
            let mask_bounds = Rect {
                x: bounds.x - pad,
                y: bounds.y - pad,
                w: bounds.w + 2. * pad,
                h: bounds.h + 2. * pad,
            };
            let mut mask = Mask::clipped(mask_bounds, clip);
            let color_glyphs = text_mask(&mut mask, *at, text, font_size);
            mask.paint(image, color);
            for (x0, y0, w, h, bgra) in color_glyphs {
                for gy in 0..h {
                    let py = y0 + gy as i32;
                    if !(mask.y0..mask.y0 + mask.height).contains(&py) {
                        continue;
                    }
                    for gx in 0..w {
                        let px = x0 + gx as i32;
                        if !(mask.x0..mask.x0 + mask.width).contains(&px) {
                            continue;
                        }
                        let off = (gy * w + gx) * 4;
                        let a = bgra[off + 3];
                        if a > 0 {
                            let src = Rgba([bgra[off + 2], bgra[off + 1], bgra[off], a]);
                            over(image.get_pixel_mut(px as u32, py as u32), src, 1.);
                        }
                    }
                }
            }
        }
        Kind::Step(at, number) => {
            let radius = shape.step_radius(content.scale);
            let mut disc = Mask::around(image, shape.bounds());
            disc.capsule(*at, *at, radius);
            disc.paint(image, color);
            // The number in white or near-black, whichever reads on the disc.
            let label = number.to_string();
            let font = radius * 1.15;
            let (w, h) = text_size(&label, font);
            let mut digits = Mask::around(image, shape.bounds());
            text_mask(&mut digits, pt(at.x - w / 2., at.y - h / 2.), &label, font);
            let ink = if crate::chrome::marker_on(color) == [0, 0, 0] { [28, 28, 30] } else { [255; 3] };
            digits.paint(image, ink);
        }
        Kind::Image(r, layer) => {
            let (w, h) = (r.w.round().max(1.) as u32, r.h.round().max(1.) as u32);
            let (x, y) = (r.x.round() as i64, r.y.round() as i64);
            let (left, top, right, bottom) = clip;
            let mut content = imageops::crop(image, left, top, right - left, bottom - top);
            with_layer(layer, (w, h), turns, flip, |pixels| {
                imageops::overlay(&mut *content, pixels, x - i64::from(left), y - i64::from(top));
            });
        }
    }
}

thread_local! {
    /// Image layers scaled and oriented for their boxes, most recently used first. Dragging
    /// anything repaints the image on every move, and rescaling a large picture each time
    /// would make that slow; only resizing a layer needs a new copy.
    static LAYERS: RefCell<Vec<(LayerKey, RgbaImage)>> = const { RefCell::new(Vec::new()) };
}

/// A layer (compared by its shared pixels, which the key keeps alive so the pointer can't be
/// reused), its box size, and the document's orientation.
type LayerKey = (Layer, (u32, u32), u8, bool);
const CACHED_LAYERS: usize = 4;

/// Runs `paint` with `layer` scaled to `size` (oriented pixels) and oriented like the document.
fn with_layer(layer: &Layer, size: (u32, u32), turns: u8, flip: bool, paint: impl FnOnce(&RgbaImage)) {
    let key = (layer.clone(), size, turns, flip);
    LAYERS.with_borrow_mut(|cache| {
        match cache.iter().position(|(cached, _)| *cached == key) {
            Some(i) => cache[..=i].rotate_right(1),
            None => {
                // Scale in source orientation (the box's axes swap on odd turns), then orient.
                let (w, h) = if turns % 2 == 1 { (size.1, size.0) } else { size };
                let source = &*layer.0;
                let scaled = if source.dimensions() == (w, h) {
                    oriented(Cow::Borrowed(source), turns, flip)
                } else {
                    oriented(Cow::Owned(resize_layer(source, w, h)), turns, flip)
                };
                cache.insert(0, (key, scaled));
                cache.truncate(CACHED_LAYERS);
            }
        }
        paint(&cache[0].1);
    });
}

/// `source` (straight RGBA) scaled to `w` x `h`, straight again for `overlay`. The filter mixes
/// neighbouring pixels, which `image` expects in premultiplied form: in straight RGBA the colour
/// of a transparent pixel (often black) would bleed into the visible pixels beside it and darken
/// the picture's edges. Weighting each colour by its alpha first keeps that colour out.
fn resize_layer(source: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let mut premultiplied = source.clone();
    for pixel in premultiplied.pixels_mut() {
        let a = u32::from(pixel[3]);
        for c in &mut pixel.0[..3] {
            *c = ((u32::from(*c) * a + 127) / 255) as u8;
        }
    }
    let mut scaled = imageops::resize(&premultiplied, w, h, imageops::FilterType::Triangle);
    for pixel in scaled.pixels_mut() {
        let a = u32::from(pixel[3]);
        if a > 0 {
            for c in &mut pixel.0[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    scaled
}

/// Arrow head (length, half width) for a stroke width, as in edit.here.
pub fn arrow_head(width: f32, scale: f32) -> (f32, f32) {
    let length = (width * 4.).max(10. * scale);
    (length, length * 0.6)
}

fn arrow(mask: &mut Mask, from: Pt, to: Pt, width: f32, scale: f32) {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length = dx.hypot(dy);
    if length == 0. {
        return;
    }
    let (head_length, corners) = arrow_head_corners(from, to, width, scale);
    let (cos, sin) = (dx / length, dy / length);
    // The shaft stops inside the head so its round cap doesn't poke through the tip.
    let shaft_end = pt(to.x - cos * head_length * 0.8, to.y - sin * head_length * 0.8);
    mask.capsule(from, shaft_end, width / 2.);
    let head_box = Rect::spanning(corners[0], corners[1]).union(Rect::spanning(corners[0], corners[2]));
    mask.fill(head_box, None, |p| in_triangle(p, corners));
    // Rounded tips: edit.here strokes the head at a third of the width.
    let edge = arrow_head_edge(width, scale);
    for i in 0..3 {
        mask.capsule(corners[i], corners[(i + 1) % 3], edge);
    }
}

fn arrow_head_edge(width: f32, scale: f32) -> f32 {
    (width / 6.).max(0.5 * scale)
}

/// Whether `p` touches the painted arrowhead triangle or its rounded border, within `tolerance`.
pub(crate) fn hit_arrow_head(p: Pt, from: Pt, to: Pt, width: f32, tolerance: f32) -> bool {
    if (to.x - from.x).hypot(to.y - from.y) == 0. {
        return false;
    }
    let (_, corners) = arrow_head_corners(from, to, width, 1.);
    let [a, b, c] = corners;
    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let head_box = Rect::spanning(a, b).union(Rect::spanning(a, c));
    // Degenerate f32 triangles have zero signed area, where in_triangle accepts the whole line.
    if area != 0. && head_box.contains(p, 0.) && in_triangle(p, corners) {
        return true;
    }
    let reach = arrow_head_edge(width, 1.) + tolerance;
    (0..3).any(|i| crate::edit::distance(p, corners[i], corners[(i + 1) % 3]) <= reach)
}

/// The head's length along the arrow and its corners (tip first) for an arrow of
/// non-zero length.
fn arrow_head_corners(from: Pt, to: Pt, width: f32, scale: f32) -> (f32, [Pt; 3]) {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length = dx.hypot(dy);
    let (head, half) = arrow_head(width, scale);
    let head_length = head.min(length * 0.6);
    let half = half * head_length / head;
    let (cos, sin) = (dx / length, dy / length);
    let base = pt(to.x - cos * head_length, to.y - sin * head_length);
    let corners = [
        to,
        pt(base.x - sin * half, base.y + cos * half),
        pt(base.x + sin * half, base.y - cos * half),
    ];
    (head_length, corners)
}

fn in_triangle(p: Pt, [a, b, c]: [Pt; 3]) -> bool {
    let side = |u: Pt, v: Pt| (v.x - u.x) * (p.y - u.y) - (v.y - u.y) * (p.x - u.x);
    let (d1, d2, d3) = (side(a, b), side(b, c), side(c, a));
    !((d1 < 0. || d2 < 0. || d3 < 0.) && (d1 > 0. || d2 > 0. || d3 > 0.))
}

fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

fn line_width_ab(font: &ab_glyph::PxScaleFont<&FontRef<'_>>, line: &str) -> f32 {
    let mut width = 0.;
    let mut previous = None;
    for ch in line.chars() {
        let id = font.glyph_id(ch);
        if let Some(previous) = previous {
            width += font.kern(previous, id);
        }
        width += font.h_advance(id);
        previous = Some(id);
    }
    width
}

fn line_x_for_offset_ab(
    font: &ab_glyph::PxScaleFont<&FontRef<'_>>,
    line: &str,
    offset: usize,
) -> f32 {
    let mut x = 0.;
    let mut previous = None;
    for (idx, ch) in line.char_indices() {
        let id = font.glyph_id(ch);
        if let Some(previous) = previous {
            x += font.kern(previous, id);
        }
        if idx >= offset {
            return x;
        }
        x += font.h_advance(id);
        previous = Some(id);
    }
    x
}

fn line_closest_offset_ab(
    font: &ab_glyph::PxScaleFont<&FontRef<'_>>,
    line: &str,
    target_x: f32,
) -> usize {
    let mut x = 0.;
    let mut previous = None;
    for (idx, ch) in line.char_indices() {
        let id = font.glyph_id(ch);
        if let Some(previous) = previous {
            x += font.kern(previous, id);
        }
        let adv = font.h_advance(id);
        if target_x < x + adv / 2. {
            return idx;
        }
        x += adv;
        previous = Some(id);
    }
    line.len()
}

fn line_width(font: &ab_glyph::PxScaleFont<&FontRef<'_>>, line: &str, font_size: f32) -> f32 {
    if let Some((_, layout)) = fallback_layout(line, font_size) {
        return f32::from(layout.width);
    }
    line_width_ab(font, line)
}

fn line_x_for_offset(
    font: &ab_glyph::PxScaleFont<&FontRef<'_>>,
    line: &str,
    offset: usize,
    font_size: f32,
) -> f32 {
    let offset = clamp_char_boundary(line, offset);
    if let Some((_, layout)) = fallback_layout(line, font_size) {
        return f32::from(layout.x_for_index(offset));
    }
    line_x_for_offset_ab(font, line, offset)
}

fn line_closest_offset(
    font: &ab_glyph::PxScaleFont<&FontRef<'_>>,
    line: &str,
    target_x: f32,
    font_size: f32,
) -> usize {
    if let Some((_, layout)) = fallback_layout(line, font_size) {
        return layout.closest_index_for_x(gpui::px(target_x.max(0.)));
    }
    line_closest_offset_ab(font, line, target_x)
}

/// Width and height of a text block at `font_size`.
pub fn text_size(text: &str, font_size: f32) -> (f32, f32) {
    let font = TEXT_FONT.as_scaled(PxScale::from(font_size));
    let width = text
        .split('\n')
        .map(|line| line_width(&font, line, font_size))
        .fold(0., f32::max);
    let lines = text.split('\n').count() as f32;
    (width, lines * font_size * LINE_HEIGHT)
}

/// `(x, y)` of the top of the line at UTF-8 `byte_offset` inside `text`, relative to the text
/// shape's origin.
pub fn text_offset(text: &str, byte_offset: usize, font_size: f32) -> (f32, f32) {
    let font = TEXT_FONT.as_scaled(PxScale::from(font_size));
    let target = clamp_char_boundary(text, byte_offset);
    let mut line_start = 0;
    for (row, line) in text.split('\n').enumerate() {
        let line_end = line_start + line.len();
        if target <= line_end {
            let x = line_x_for_offset(&font, line, target - line_start, font_size);
            return (x, row as f32 * font_size * LINE_HEIGHT);
        }
        line_start = line_end + 1;
    }
    (0., 0.)
}

/// Line-aligned rectangles covering UTF-8 `range` inside `text`, relative to the text shape's
/// origin. An empty range returns one zero-width rectangle at the caret position.
pub fn text_range_rects(text: &str, range: Range<usize>, font_size: f32) -> Vec<Rect> {
    let line_height = font_size * LINE_HEIGHT;
    let start = clamp_char_boundary(text, range.start);
    let end = clamp_char_boundary(text, range.end).max(start);
    if start == end {
        let (x, y) = text_offset(text, start, font_size);
        return vec![Rect { x, y, w: 0., h: line_height }];
    }
    let font = TEXT_FONT.as_scaled(PxScale::from(font_size));
    let mut rects = Vec::new();
    let mut line_start = 0;
    for (row, line) in text.split('\n').enumerate() {
        let line_end = line_start + line.len();
        if end > line_start && start <= line_end {
            let seg_start = start.saturating_sub(line_start);
            let seg_end = end.min(line_end) - line_start;
            if seg_end > seg_start {
                let x0 = line_x_for_offset(&font, line, seg_start, font_size);
                let x1 = line_x_for_offset(&font, line, seg_end, font_size);
                rects.push(Rect {
                    x: x0,
                    y: row as f32 * line_height,
                    w: (x1 - x0).max(0.),
                    h: line_height,
                });
            }
        }
        line_start = line_end + 1;
    }
    if rects.is_empty() {
        let (x, y) = text_offset(text, start, font_size);
        rects.push(Rect { x, y, w: 0., h: line_height });
    }
    rects
}

/// Closest UTF-8 byte offset inside `text` for point `(x, y)` relative to the text shape's origin.
pub fn text_index_at(text: &str, x: f32, y: f32, font_size: f32) -> usize {
    let font = TEXT_FONT.as_scaled(PxScale::from(font_size));
    let line_height = font_size * LINE_HEIGHT;
    let line_count = text.split('\n').count();
    let target_row = (y / line_height).floor().clamp(0., (line_count - 1) as f32) as usize;
    let mut line_start = 0;
    for (row, line) in text.split('\n').enumerate() {
        if row == target_row {
            return line_start + line_closest_offset(&font, line, x, font_size);
        }
        line_start += line.len() + 1;
    }
    text.len()
}

type ColorGlyph = (i32, i32, usize, usize, Vec<u8>);

fn text_mask(mask: &mut Mask, at: Pt, text: &str, font_size: f32) -> Vec<ColorGlyph> {
    let font = TEXT_FONT.as_scaled(PxScale::from(font_size));
    let line_height = font_size * LINE_HEIGHT;
    // CSS line boxes center the font's ascent+descent in the line height.
    let leading = (line_height - (font.ascent() - font.descent())) / 2.;
    let mut color_glyphs = Vec::new();
    for (row, line) in text.split('\n').enumerate() {
        // Every line keeps Inter's baseline, so letters stay put when a fallback glyph joins them.
        let baseline = at.y + row as f32 * line_height + leading + font.ascent();
        if let Some((system, layout)) = fallback_layout(line, font_size) {
            for run in &layout.runs {
                for glyph in &run.glyphs {
                    let Ok((bounds, size, bytes)) = system.rasterize_glyph_bitmap(
                        run.font_id,
                        glyph.id,
                        layout.font_size,
                        glyph.is_emoji,
                    ) else {
                        continue;
                    };
                    let (w, h) = (size.width.0.max(0) as usize, size.height.0.max(0) as usize);
                    if w == 0 || h == 0 {
                        continue;
                    }
                    let x0 = (at.x + f32::from(glyph.position.x)).floor() as i32 + bounds.origin.x.0;
                    let y0 = (baseline + f32::from(glyph.position.y)).floor() as i32 + bounds.origin.y.0;
                    if bytes.len() == w * h {
                        for gy in 0..h {
                            for gx in 0..w {
                                let coverage = bytes[gy * w + gx] as f32 / 255.;
                                if coverage > 0. {
                                    mask.add(x0 + gx as i32, y0 + gy as i32, coverage);
                                }
                            }
                        }
                    } else if bytes.len() == w * h * 4 {
                        color_glyphs.push((x0, y0, w, h, bytes));
                    }
                }
            }
            continue;
        }
        let mut x = at.x;
        let mut previous = None;
        for ch in line.chars() {
            let id = font.glyph_id(ch);
            if let Some(previous) = previous {
                x += font.kern(previous, id);
            }
            let glyph = id.with_scale_and_position(font_size, ab_glyph::point(x, baseline));
            x += font.h_advance(id);
            previous = Some(id);
            if let Some(outline) = TEXT_FONT.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                outline.draw(|gx, gy, coverage| {
                    mask.add(
                        bounds.min.x as i32 + gx as i32,
                        bounds.min.y as i32 + gy as i32,
                        coverage,
                    );
                });
            }
        }
    }
    color_glyphs
}

/// Redaction cell size, scaled to the image so preview and export match (edit.here's formula).
pub fn redaction_cell(strength: f32, long_edge: f32) -> u32 {
    (long_edge * (0.008 + 0.03 * strength.clamp(0., 1.)))
        .round()
        .max(2.) as u32
}

fn redact(image: &mut RgbaImage, r: Rect, style: RedactStyle, cell: u32, outside: bool) {
    let (w, h) = image.dimensions();
    let (left, top, right, bottom) = r.pixels(w, h);
    if outside && (left, top, right, bottom) == (0, 0, w, h) {
        return;
    }
    // Filter the full canvas once so cells and blur stay continuous around the clear box.
    let clear = (outside && left < right && top < bottom)
        .then(|| imageops::crop_imm(image, left, top, right - left, bottom - top).to_image());
    let (x0, y0, x1, y1) = if outside { (0, 0, w, h) } else { (left, top, right, bottom) };
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    match style {
        RedactStyle::Black => {
            for y in y0..y1 {
                for x in x0..x1 {
                    *image.get_pixel_mut(x, y) = Rgba([0, 0, 0, 255]);
                }
            }
        }
        RedactStyle::Pixelate => {
            // Averages each cell visually; only opaque Black guarantees irreversible redaction.
            for cy in (y0..y1).step_by(cell as usize) {
                for cx in (x0..x1).step_by(cell as usize) {
                    let (ex, ey) = ((cx + cell).min(x1), (cy + cell).min(y1));
                    let mut sum = [0u64; 4];
                    for y in cy..ey {
                        for x in cx..ex {
                            for (s, v) in sum.iter_mut().zip(image.get_pixel(x, y).0) {
                                *s += u64::from(v);
                            }
                        }
                    }
                    let count = u64::from((ex - cx) * (ey - cy));
                    let average = Rgba(sum.map(|s| (s / count) as u8));
                    for y in cy..ey {
                        for x in cx..ex {
                            *image.get_pixel_mut(x, y) = average;
                        }
                    }
                }
            }
        }
        RedactStyle::Blur => {
            // Downsample to one sample per cell, scale back up and soften for visual masking;
            // use opaque Black when redacting sensitive text.
            let (w, h) = (x1 - x0, y1 - y0);
            let region = imageops::crop_imm(image, x0, y0, w, h).to_image();
            let small = imageops::resize(
                &region,
                w.div_ceil(cell),
                h.div_ceil(cell),
                imageops::FilterType::Triangle,
            );
            let large = imageops::resize(&small, w, h, imageops::FilterType::Triangle);
            let soft = imageops::fast_blur(&large, (cell as f32 / 2.).max(1.));
            imageops::replace(image, &soft, x0.into(), y0.into());
        }
    }
    if let Some(clear) = clear {
        imageops::replace(image, &clear, left.into(), top.into());
    }
}

/// Coverage of a rounded rect at a pixel center, antialiased over one pixel at the corners.
fn rounded_coverage(r: Rect, radius: f32, x: f32, y: f32) -> f32 {
    if !r.contains(pt(x, y), 0.) {
        return 0.;
    }
    if radius == 0. || (r.x + radius..=r.right() - radius).contains(&x) || (r.y + radius..=r.bottom() - radius).contains(&y) {
        return 1.;
    }
    let cx = x.clamp(r.x + radius, r.right() - radius);
    let cy = y.clamp(r.y + radius, r.bottom() - radius);
    let distance = (x - cx).hypot(y - cy);
    (radius - distance + 0.5).clamp(0., 1.)
}

/// Source-over with straight alpha; `coverage` scales the source alpha.
fn over(dst: &mut Rgba<u8>, src: Rgba<u8>, coverage: f32) {
    let sa = src.0[3] as f32 / 255. * coverage;
    let da = dst.0[3] as f32 / 255.;
    let out_a = sa + da * (1. - sa);
    if out_a <= 0. {
        *dst = Rgba([0; 4]);
        return;
    }
    for i in 0..3 {
        let s = src.0[i] as f32;
        let d = dst.0[i] as f32;
        dst.0[i] = ((s * sa + d * da * (1. - sa)) / out_a).round() as u8;
    }
    dst.0[3] = (out_a * 255.).round() as u8;
}

/// Mixes `color` into an opaque-looking pixel, keeping its alpha.
fn blend(pixel: &mut Rgba<u8>, color: [u8; 3], alpha: f32) {
    for (channel, overlay) in pixel.0[..3].iter_mut().zip(color) {
        *channel = (*channel as f32 * (1. - alpha) + overlay as f32 * alpha).round() as u8;
    }
}

/// Antialiased coverage over a pixel box. Strokes add with `max`, so overlapping segments of
/// one shape never double their edges, and the shape blends once.
struct Mask {
    x0: i32,
    y0: i32,
    width: i32,
    height: i32,
    data: Vec<f32>,
}

impl Mask {
    fn around(image: &RgbaImage, bounds: Rect) -> Mask {
        Self::clipped(bounds, (0, 0, image.width(), image.height()))
    }

    fn clipped(bounds: Rect, (left, top, right, bottom): (u32, u32, u32, u32)) -> Mask {
        let x0 = (bounds.x.floor() as i32 - 2).clamp(left as i32, right as i32);
        let y0 = (bounds.y.floor() as i32 - 2).clamp(top as i32, bottom as i32);
        let x1 = (bounds.right().ceil() as i32 + 2).clamp(left as i32, right as i32);
        let y1 = (bounds.bottom().ceil() as i32 + 2).clamp(top as i32, bottom as i32);
        let (width, height) = (x1 - x0, y1 - y0);
        Mask {
            x0,
            y0,
            width,
            height,
            data: vec![0.; (width.max(0) * height.max(0)) as usize],
        }
    }

    fn add(&mut self, x: i32, y: i32, coverage: f32) {
        let (lx, ly) = (x - self.x0, y - self.y0);
        if lx >= 0 && ly >= 0 && lx < self.width && ly < self.height {
            let cell = &mut self.data[(ly * self.width + lx) as usize];
            *cell = cell.max(coverage.min(1.));
        }
    }

    /// A round-capped segment of radius `r`.
    fn capsule(&mut self, a: Pt, b: Pt, r: f32) {
        let pad = r.ceil() as i32 + 1;
        let (xa, xb) = (a.x.min(b.x).floor() as i32 - pad, a.x.max(b.x).ceil() as i32 + pad);
        let (ya, yb) = (a.y.min(b.y).floor() as i32 - pad, a.y.max(b.y).ceil() as i32 + pad);
        for y in ya.max(self.y0)..yb.min(self.y0 + self.height) {
            for x in xa.max(self.x0)..xb.min(self.x0 + self.width) {
                let d = crate::edit::distance(pt(x as f32 + 0.5, y as f32 + 0.5), a, b);
                let coverage = (r + 0.5 - d).clamp(0., 1.);
                if coverage > 0. {
                    self.add(x, y, coverage);
                }
            }
        }
    }

    /// Fills where `inside` holds, sampling 4x4 points per pixel for smooth edges. Only
    /// pixels touching `area` are sampled, minus those wholly inside `hole`: `inside` must
    /// not hold outside `area` or anywhere in `hole`. Dragging a shape repaints it on every
    /// move, so sampling the whole mask of a long arrow or a large rectangle made drawing slow.
    fn fill(&mut self, area: Rect, hole: Option<Rect>, inside: impl Fn(Pt) -> bool) {
        let x0 = (area.x.floor() as i32).max(self.x0);
        let y0 = (area.y.floor() as i32).max(self.y0);
        let x1 = (area.right().ceil() as i32).min(self.x0 + self.width);
        let y1 = (area.bottom().ceil() as i32).min(self.y0 + self.height);
        // Pixels whose whole square lies in the hole, as half-open ranges.
        let hole = hole.map(|h| {
            (h.x.ceil() as i32, h.y.ceil() as i32, h.right().floor() as i32, h.bottom().floor() as i32)
        });
        for y in y0..y1 {
            let mut x = x0;
            while x < x1 {
                if let Some((hx0, hy0, hx1, hy1)) = hole
                    && (hy0..hy1).contains(&y)
                    && (hx0..hx1).contains(&x)
                {
                    x = hx1;
                    continue;
                }
                let (fx, fy) = (x as f32, y as f32);
                let mut hits = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let p = pt(fx + (sx as f32 + 0.5) / 4., fy + (sy as f32 + 0.5) / 4.);
                        hits += usize::from(inside(p));
                    }
                }
                if hits > 0 {
                    self.add(x, y, hits as f32 / 16.);
                }
                x += 1;
            }
        }
    }

    fn paint(&self, image: &mut RgbaImage, color: [u8; 3]) {
        let ink = Rgba([color[0], color[1], color[2], 255]);
        for ly in 0..self.height {
            for lx in 0..self.width {
                let coverage = self.data[(ly * self.width + lx) as usize];
                if coverage > 0. {
                    let pixel = image.get_pixel_mut((self.x0 + lx) as u32, (self.y0 + ly) as u32);
                    over(pixel, ink, coverage);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Background;
    use crate::edit::{Editor, Frame};

    fn draw_single(image: &mut RgbaImage, shape: &Shape) {
        let (w, h) = image.dimensions();
        let bounds = Rect { x: 0., y: 0., w: w as f32, h: h as f32 };
        draw(image, shape, 0, false, PaintContext { scale: 1., bounds, long_edge: w.max(h) as f32, openings: &[] });
    }

    fn solid(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([200, 200, 200, 255]))
    }

    /// The restricted fill must match sampling every pixel of the mask.
    #[test]
    fn mask_fill_skips_only_pixels_the_shape_cannot_cover() {
        let image = solid(300, 200);
        let whole = |mask: &Mask| Rect {
            x: mask.x0 as f32,
            y: mask.y0 as f32,
            w: mask.width as f32,
            h: mask.height as f32,
        };
        for (i, from) in [pt(10.3, 20.7), pt(250., 180.), pt(150.5, 10.25), pt(40., 150.)].into_iter().enumerate() {
            for to in [pt(280.6, 30.1), pt(20.2, 190.9), pt(151.5, 11.), pt(160., 160.)] {
                for width in [1., 4., 11., 30.] {
                    // The head part of `arrow`, against sampling its whole mask.
                    let (_, corners) = arrow_head_corners(from, to, width, 1.);
                    let bounds = Shape { crop_with_source: false, kind: Kind::Arrow(from, to), color: [0; 3], size: width }.bounds();
                    let mut fast = Mask::around(&image, bounds);
                    let mut slow = Mask::around(&image, bounds);
                    let head_box = Rect::spanning(corners[0], corners[1]).union(Rect::spanning(corners[0], corners[2]));
                    fast.fill(head_box, None, |p| in_triangle(p, corners));
                    slow.fill(whole(&slow), None, |p| in_triangle(p, corners));
                    assert_eq!(fast.data, slow.data, "arrow {i} to {to:?} width {width}");

                    let r = Rect::spanning(from, to);
                    let half = width / 2.;
                    let outer = Rect { x: r.x - half, y: r.y - half, w: r.w + width, h: r.h + width };
                    let inner = Rect { x: r.x + half, y: r.y + half, w: r.w - width, h: r.h - width };
                    let hollow = inner.w > 0. && inner.h > 0.;
                    let inside = |p| outer.contains(p, 0.) && !(hollow && inner.contains(p, 0.));
                    let mut fast = Mask::around(&image, outer);
                    let mut slow = Mask::around(&image, outer);
                    fast.fill(outer, hollow.then_some(inner), inside);
                    slow.fill(whole(&slow), None, inside);
                    assert_eq!(fast.data, slow.data, "rectangle {r:?} width {width}");
                }
            }
        }
    }

    #[test]
    fn crop_and_rotation_set_output_size() {
        let mut editor = Editor::new(solid(40, 20));
        editor.edit().rotate((40., 20.));
        editor.commit();
        assert_eq!(editor.render(false).dimensions(), (20, 40));
        editor.edit().crop = Some(Rect { x: 2., y: 3., w: 10., h: 5. });
        editor.commit();
        assert_eq!(editor.render(false).dimensions(), (10, 5));
        assert_eq!(editor.render(true).dimensions(), (20, 40));
    }

    fn assert_preview_and_png(editor: &Editor, expected: &RgbaImage) {
        let preview = editor.display(false);
        let mut bgra = expected.clone();
        for pixel in bgra.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        assert_eq!(preview.as_bytes(0).unwrap(), bgra.as_raw());
        let mut png = Vec::new();
        write_png(&editor.render(false), &mut png).unwrap();
        assert_eq!(&image::load_from_memory(&png).unwrap().into_rgba8(), expected);
    }

    #[test]
    fn rectangle_fill_is_selectable_and_undoable_without_changing_the_stroke() {
        let mut editor = Editor::new(solid(40, 30));
        let rect = Rect::spanning(pt(5., 5.), pt(25., 25.));
        editor.edit().shapes.push(Shape {
            kind: Kind::Rectangle(rect, None),
            color: [255, 0, 0], size: 2., crop_with_source: false,
        });
        editor.commit();
        let outline = editor.render(false);
        let center = pt(15., 15.);
        assert_eq!(editor.hit(center, 0.), None);
        assert_eq!(outline[(15, 15)], Rgba([200, 200, 200, 255]));

        editor.edit().shapes[0].kind = Kind::Rectangle(rect, Some(0x003366));
        editor.commit();
        assert_eq!(editor.hit(center, 0.), Some(0));
        let mut filled = outline.clone();
        for y in 6..24 {
            for x in 6..24 {
                filled[(x, y)] = Rgba([0, 51, 102, 255]);
            }
        }
        assert_eq!(filled[(5, 15)], Rgba([255, 0, 0, 255]));
        assert_preview_and_png(&editor, &filled);
        editor.undo();
        assert_preview_and_png(&editor, &outline);
        editor.redo();
        assert_preview_and_png(&editor, &filled);
    }

    #[test]
    fn text_background_follows_multiline_text_and_respects_the_crop() {
        let mut editor = Editor::new(solid(100, 100));
        let at = pt(20., 15.);
        let text = "Hi\nA".to_owned();
        editor.edit().shapes.push(Shape {
            kind: Kind::Text(at, text.clone(), Some(0x000000)),
            color: [255; 3], size: 4., crop_with_source: false,
        });
        editor.commit();
        let image = editor.render(false);
        let black = Rgba([0, 0, 0, 255]);
        assert_eq!(image[(18, 15)], black);
        assert_eq!(image[(18, 64)], black);
        assert_eq!(image[(18, 75)], Rgba([200, 200, 200, 255]));
        assert!(image.pixels().any(|p| *p == Rgba([255; 4])));
        assert_eq!(editor.hit(pt(18., 15.), 0.), Some(0));
        assert_preview_and_png(&editor, &image);

        editor.edit().shapes[0].kind = Kind::Text(at, text, None);
        editor.commit();
        assert_eq!(editor.render(false)[(18, 15)], Rgba([200, 200, 200, 255]));
        editor.undo();
        editor.set_crop(Rect::spanning(pt(19., 20.), pt(75., 55.)));
        editor.commit();
        assert_preview_and_png(&editor, &imageops::crop_imm(&image, 19, 20, 56, 35).to_image());
    }

    #[test]
    fn circle_hits_and_pixels_follow_the_ring_and_keep_a_round_resize() {
        let mut editor = Editor::new(solid(80, 60));
        let rect = Rect::square(pt(10., 10.), pt(40., 50.));
        assert_eq!((rect.w, rect.h), (40., 40.));
        let mut circle = Shape {
            kind: Kind::Circle(rect, None),
            color: [255, 0, 0], size: 4., crop_with_source: false,
        };
        assert!(circle.hit(pt(30., 10.), 0.));
        assert!(!circle.hit(pt(10., 10.), 0.));
        assert!(!circle.hit(pt(30., 30.), 0.));
        editor.edit().shapes.push(circle.clone());
        editor.commit();
        let image = editor.render(false);
        for (x, y) in [(30, 10), (30, 50), (10, 30), (50, 30)] {
            assert_eq!(image[(x, y)], Rgba([255, 0, 0, 255]));
        }
        assert_eq!(image[(10, 10)], image[(0, 0)]);
        assert_eq!(image[(30, 30)], image[(0, 0)]);
        assert_preview_and_png(&editor, &image);

        circle.kind = Kind::Circle(rect, Some(0x0000ff));
        circle.drag_handle(0, pt(50., 50.), pt(10., 10.), pt(22., 30.), editor.orient());
        assert_eq!(circle.rect().unwrap(), Rect::spanning(pt(22., 22.), pt(50., 50.)));
        editor.edit().shapes[0] = circle;
        editor.edit().rotate((80., 60.));
        editor.commit();
        assert_eq!(editor.hit(pt(24., 36.), 0.), Some(0));
        assert_eq!(editor.render(false)[(24, 36)], Rgba([0, 0, 255, 255]));
    }

    #[test]
    fn clipped_shape_scanlines_match_full_pixel_coverage() {
        for (a, b) in [(pt(-8.2, 1.), pt(32., 24.7)), (pt(19.2, 28.), pt(18.5, -2.))] {
            for size in [1., 5., 12.] {
                let mut expected = solid(30, 25);
                let mut mask = Mask::around(&expected, Rect::spanning(pt(0., 0.), pt(30., 25.)));
                mask.capsule(a, b, size / 2.);
                mask.paint(&mut expected, [0; 3]);
                let mut actual = solid(30, 25);
                line(&mut actual, a, b, size / 2., [0; 3]);
                assert_eq!(actual, expected);

                let rect = Rect::square(a, b);
                let mut actual = solid(30, 25);
                circle(&mut actual, rect, size / 2., [0; 3], Some(0xffffff));
                for (x, y, pixel) in actual.enumerate_pixels() {
                    let delta = pt(x as f32 + 0.5, y as f32 + 0.5) - rect.center();
                    let edge = delta.x.hypot(delta.y) - rect.w / 2.;
                    let mut expected = if edge < 0. { Rgba([255; 4]) } else { Rgba([200, 200, 200, 255]) };
                    over(&mut expected, Rgba([0, 0, 0, 255]), (size / 2. + 0.5 - edge.abs()).clamp(0., 1.));
                    assert_eq!(*pixel, expected, "circle at ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn straight_lines_resize_by_their_endpoints_without_an_arrowhead() {
        let mut editor = Editor::new(solid(80, 60));
        let mut line = Shape {
            kind: Kind::Line(pt(10., 20.), pt(35., 20.)),
            color: [0; 3], size: 4., crop_with_source: false,
        };
        line.drag_handle(1, pt(10., 20.), pt(35., 20.), pt(70., 20.), editor.orient());
        assert_eq!(line.handles(), [pt(10., 20.), pt(70., 20.)]);
        assert!(line.is_visible());
        assert!(line.hit(pt(65., 20.), 0.));
        assert!(!line.hit(pt(65., 24.), 0.));
        editor.edit().shapes.push(line);
        editor.commit();
        let image = editor.render(false);
        assert_eq!(image[(65, 20)], Rgba([0, 0, 0, 255]));
        assert_eq!(image[(65, 24)], image[(0, 0)]);
    }

    #[test]
    fn crop_can_isolate_a_layer_outside_the_screenshot() {
        let layer = RgbaImage::from_pixel(20, 20, Rgba([255, 0, 0, 255]));
        for center in [pt(160., 50.), pt(-60., -40.)] {
            let mut editor = Editor::new(solid(100, 100));
            editor.add_layer(layer.clone(), center).unwrap();
            let rect = Rect::spanning(center - pt(10., 10.), center + pt(10., 10.));
            editor.set_crop(rect);
            editor.commit();
            assert_eq!(editor.layout(false).visible, rect);
            assert_preview_and_png(&editor, &layer);
        }
    }

    #[test]
    fn spotlights_share_one_dim_layer() {
        let mut editor = Editor::new(solid(40, 20));
        let spotlight = |x| Shape {
            kind: Kind::Spotlight(Rect { x, y: 4., w: 12., h: 10. }),
            color: [0; 3], size: 1., crop_with_source: false,
        };
        editor.edit().shapes.push(spotlight(2.));
        editor.commit();
        let single = editor.render(false);
        editor.edit().shapes.extend([spotlight(26.), spotlight(10.)]);
        editor.commit();
        let image = editor.render(false);
        for (x, y, pixel) in image.enumerate_pixels() {
            let clear = (4..14).contains(&y) && ((2..22).contains(&x) || (26..38).contains(&x));
            let expected = if clear { 200 } else { 140 };
            assert_eq!(pixel.0, [expected, expected, expected, 255], "at {x},{y}");
        }
        assert_preview_and_png(&editor, &image);
        editor.undo();
        assert_eq!(editor.render(false), single);
    }

    #[test]
    fn crop_keeps_source_redaction_scale_and_spotlight() {
        let source = RgbaImage::from_fn(4000, 20, |x, _| Rgba([x as u8, 255, 255, 255]));
        let crop = Rect { x: 100., y: 0., w: 100., h: 20. };
        let mut editor = Editor::new(source);
        editor.set_crop(crop);
        let shape = |kind| Shape { crop_with_source: false, kind, color: [0; 3], size: 4. };
        for style in [RedactStyle::Pixelate, RedactStyle::Blur] {
            editor.edit().shapes = vec![shape(Kind::Redact(crop, style, 1., false))];
            let image = editor.render(false);
            assert_eq!(image.get_pixel(0, 10), image.get_pixel(99, 10));
        }
        editor.edit().shapes = vec![shape(Kind::Spotlight(Rect { x: 0., ..crop }))];
        assert_eq!(editor.render(false).get_pixel(0, 0)[1], 178);
    }

    #[test]
    fn pasted_pixels_respect_rounded_frame_corners() {
        let mut editor = Editor::new(solid(40, 40));
        editor.edit().frame = Frame {
            enabled: true, padding: 5., radius: 12., shadow: false,
            background: Background::None,
        };
        editor.commit();
        let red = Rgba([255, 0, 0, 255]);
        editor.add_layer(RgbaImage::from_pixel(40, 40, red), pt(20., 20.)).unwrap();
        let expected = frame::frame(&RgbaImage::from_pixel(40, 40, red), editor.doc(), 5, 12., |_, _| {});
        assert_preview_and_png(&editor, &expected);

        let ink = Shape {
            crop_with_source: false, kind: Kind::Pen(vec![pt(-4., 20.), pt(20., 20.)]),
            color: [0, 255, 0], size: 4.,
        };
        editor.edit().shapes.insert(0, ink);
        let image = editor.render(false);
        assert_eq!(image.get_pixel(2, 25).0, [0, 255, 0, 255]);
        for (x, y, pixel) in expected.enumerate_pixels() {
            if !(22..=28).contains(&y) {
                assert_eq!(image.get_pixel(x, y), pixel, "layer edge at {x},{y}");
            }
        }
        assert_eq!(*image.get_pixel(25, 5), red);
        assert_eq!(*image.get_pixel(25, 25), red);
        assert_preview_and_png(&editor, &image);
    }

    #[test]
    fn text_respects_rounding_above_and_below_annotations() {
        let mut editor = Editor::new(solid(80, 80));
        editor.edit().frame = Frame {
            enabled: true, padding: 4., radius: 40., shadow: false,
            background: Background::None,
        };
        editor.edit().shapes.push(Shape {
            crop_with_source: false, kind: Kind::Text(pt(0., 0.), "HH".into(), None),
            color: [255, 0, 0], size: 5.,
        });
        let mut plain = Editor::new(solid(80, 80));
        plain.edit().shapes = editor.doc().shapes.clone();
        let expected = frame::frame(&plain.render(false), editor.doc(), 4, 40., |_, _| {});
        assert_preview_and_png(&editor, &expected);

        editor.edit().shapes.insert(0, Shape {
            crop_with_source: false, kind: Kind::Pen(vec![pt(-2., 40.)]),
            color: [0, 255, 0], size: 2.,
        });
        let image = editor.render(false);
        for (x, y, pixel) in expected.enumerate_pixels() {
            if y < 35 {
                assert_eq!(image.get_pixel(x, y), pixel, "text escaped at {x},{y}");
            }
        }
        assert!(image.pixels().any(|p| p.0 == [255, 0, 0, 255]));
    }

    #[test]
    fn disjoint_crop_keeps_the_last_overlapping_square() {
        let mut editor = Editor::new(solid(100, 100));
        let square = Rect::spanning(pt(95., 50.), pt(105., 60.));
        editor.set_crop(square);
        editor.set_crop(Rect::spanning(pt(150., 50.), pt(160., 60.)));
        assert_eq!(editor.doc().crop, Some(square));
        assert_eq!(editor.render(false).dimensions(), (10, 10));
    }

    #[test]
    fn corner_filters_keep_hidden_source_out_of_padding() {
        for style in [RedactStyle::Pixelate, RedactStyle::Blur] {
            let mut editor = Editor::new(solid(40, 40));
            editor.edit().frame = Frame {
                enabled: true, padding: 5., radius: 12., shadow: false,
                background: Background::None,
            };
            let corner = Rect::spanning(pt(-1., -1.), pt(2., 2.));
            editor.edit().shapes.push(Shape {
                crop_with_source: false, kind: Kind::Redact(corner, style, 0., false),
                color: [0; 3], size: 4.,
            });
            editor.commit();
            let image = editor.render(false);
            for y in 4..7 {
                for x in 4..7 {
                    assert_eq!(image.get_pixel(x, y).0, [0; 4], "{style:?} at {x},{y}");
                }
            }
            assert_preview_and_png(&editor, &image);
        }
    }

    #[test]
    fn opposite_corner_layer_keeps_filter_pixels_stable() {
        for style in [RedactStyle::Pixelate, RedactStyle::Blur] {
            let mut editor = Editor::new(solid(40, 40));
            editor.edit().frame = Frame {
                enabled: true, padding: 5., radius: 12., shadow: false,
                background: Background::None,
            };
            let corner = Rect::spanning(pt(0., 0.), pt(12., 12.));
            editor.edit().shapes.push(Shape {
                crop_with_source: false, kind: Kind::Redact(corner, style, 0., false),
                color: [0; 3], size: 4.,
            });
            editor.commit();
            let before = editor.render(false);
            editor.add_layer(RgbaImage::from_pixel(8, 8, Rgba([255, 0, 0, 255])), pt(36., 36.)).unwrap();
            let after = editor.render(false);
            for y in 5..17 {
                for x in 5..17 {
                    assert_eq!(before.get_pixel(x, y), after.get_pixel(x, y), "{style:?} at {x},{y}");
                }
            }
            assert_preview_and_png(&editor, &after);
        }
    }

    #[test]
    fn crop_at_bottom_right_keeps_the_last_pixel() {
        let mut source = solid(40, 20);
        source.put_pixel(39, 19, Rgba([12, 34, 56, 255]));
        let mut editor = Editor::new(source);
        editor.set_crop(Rect::spanning(pt(40., 20.), pt(40., 20.)));
        editor.commit();
        let out = editor.render(false);
        assert_eq!(out.dimensions(), (1, 1));
        assert_eq!(*out.get_pixel(0, 0), Rgba([12, 34, 56, 255]));
    }

    #[test]
    fn frame_adds_padding_and_keeps_transparent_corners() {
        let mut editor = Editor::new(solid(100, 60));
        editor.edit().frame = Frame {
            enabled: true,
            background: Background::None,
            padding: 10.,
            radius: 8.,
            shadow: false,
        };
        editor.commit();
        let out = editor.render(false);
        assert_eq!(out.dimensions(), (120, 80));
        assert_eq!(out.get_pixel(0, 0).0[3], 0);
        assert_eq!(out.get_pixel(10, 10).0[3], 0, "rounded corner is clear");
        assert_eq!(*out.get_pixel(60, 40), Rgba([200, 200, 200, 255]));
    }

    #[test]
    fn square_frame_keeps_the_source_opaque() {
        let mut editor = Editor::new(solid(10, 6));
        editor.edit().frame = Frame {
            enabled: true,
            background: Background::None,
            padding: 2.,
            radius: 0.,
            shadow: false,
        };
        let out = editor.render(false);
        assert_eq!(*out.get_pixel(1, 2), Rgba([0; 4]));
        assert_eq!(*out.get_pixel(2, 2), Rgba([200, 200, 200, 255]));
        assert_eq!(*out.get_pixel(6, 4), Rgba([200, 200, 200, 255]));
    }

    #[test]
    fn ink_and_highlight_draw_on_transparency() {
        let mut image = RgbaImage::new(20, 20);
        let color = [230, 40, 20];
        draw_single(
            &mut image,
            &Shape { crop_with_source: false, kind: Kind::Pen(vec![pt(4.5, 4.5)]), color, size: 4. },
        );
        draw_single(
            &mut image,
            &Shape {
                crop_with_source: false,
                kind: Kind::Highlight(Rect::spanning(pt(10., 10.), pt(15., 15.))),
                color,
                size: 4.,
            },
        );
        assert_eq!(*image.get_pixel(4, 4), Rgba([230, 40, 20, 255]));
        assert_eq!(*image.get_pixel(6, 4), Rgba([230, 40, 20, 128]));
        assert_eq!(*image.get_pixel(12, 12), Rgba([230, 40, 20, 63]));
        assert_eq!(*image.get_pixel(0, 0), Rgba([0; 4]));
    }

    #[test]
    fn expanding_crop_keeps_the_source_and_transparent_margins() {
        let mut editor = Editor::new(solid(4, 3));
        editor.set_crop(Rect::spanning(pt(-2., -1.), pt(7., 5.)));
        editor.commit();
        let image = editor.render(false);
        assert_eq!(image.dimensions(), (9, 6));
        for (x, y, pixel) in image.enumerate_pixels() {
            let inside = (2..6).contains(&x) && (1..4).contains(&y);
            assert_eq!(pixel.0, if inside { [200, 200, 200, 255] } else { [0; 4] });
        }
        editor.edit().rotate((4., 3.));
        editor.commit();
        assert_eq!(editor.render(false), imageops::rotate90(&image));
        editor.undo();
        editor.undo();
        assert_eq!(editor.render(false), solid(4, 3));
    }

    #[test]
    fn ink_crosses_from_the_frame_to_the_image() {
        let mut editor = Editor::new(solid(20, 20));
        editor.edit().frame = Frame {
            enabled: true, padding: 8., radius: 0., shadow: false,
            background: Background::Gradient([0xff0000, 0x0000ff], 90),
        };
        editor.edit().shapes.push(Shape {
            crop_with_source: false,
            kind: Kind::Pen(vec![pt(-6., 10.), pt(8., 10.)]),
            color: [0, 255, 0], size: 4.,
        });
        editor.commit();
        let image = editor.render(false);
        assert_eq!(image.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(35, 0).0, [0, 0, 255, 255]);
        for x in 3..15 {
            assert_eq!(image.get_pixel(x, 18).0, [0, 255, 0, 255]);
        }
    }

    #[test]
    fn adding_a_frame_does_not_restore_cropped_layer_pixels() {
        let mut editor = Editor::new(solid(80, 40));
        let layer = RgbaImage::from_pixel(50, 40, Rgba([255, 0, 0, 255]));
        editor.edit().shapes.push(Shape {
            crop_with_source: false,
            kind: Kind::Image(Rect::spanning(pt(10., 0.), pt(60., 40.)), Layer(Arc::new(layer))),
            color: [0; 3], size: 0.,
        });
        editor.set_crop(Rect::spanning(pt(50., 0.), pt(80., 40.)));
        editor.edit().frame = Frame {
            enabled: true, padding: 20., radius: 0., shadow: false,
            background: Background::None,
        };
        let image = editor.render(false);
        assert_eq!(image.get_pixel(19, 30).0, [0; 4]);
        assert_eq!(image.get_pixel(20, 30).0, [255, 0, 0, 255]);
    }

    #[test]
    fn inverse_redaction_preserves_the_selection_exactly() {
        let source = RgbaImage::from_fn(20, 20, |x, y| Rgba([((x + y) % 2 * 255) as u8, 24, 42, 255]));
        for style in [RedactStyle::Black, RedactStyle::Pixelate, RedactStyle::Blur] {
            let mut image = source.clone();
            redact(&mut image, Rect { x: 5., y: 4., w: 7., h: 9. }, style, redaction_cell(0.5, 20.), true);
            for (x, y, pixel) in source.enumerate_pixels() {
                assert_eq!(image.get_pixel(x, y) == pixel, (5..12).contains(&x) && (4..13).contains(&y));
            }
        }
    }

    #[test]
    fn black_redaction_covers_its_box_only() {
        let mut image = solid(20, 20);
        draw_single(
            &mut image,
            &Shape {
                crop_with_source: false,
                kind: Kind::Redact(Rect { x: 5., y: 5., w: 5., h: 5. }, RedactStyle::Black, 0.5, false),
                color: [0; 3],
                size: 4.,
            },
        );
        assert_eq!(*image.get_pixel(7, 7), Rgba([0, 0, 0, 255]));
        assert_eq!(*image.get_pixel(4, 7), Rgba([200, 200, 200, 255]));
    }

    #[test]
    fn text_has_ink_and_size() {
        let (w, h) = text_size("Hi\nthere", 20.);
        assert!(w > 30. && (h - 50.).abs() < 0.01);
        let mut image = solid(120, 80);
        draw_single(
            &mut image,
            &Shape {
                crop_with_source: false,
                kind: Kind::Text(pt(4., 4.), "Hi".into(), None),
                color: [255, 0, 0],
                size: 4.,
            },
        );
        assert!(image.pixels().any(|p| p.0[0] == 255 && p.0[1] < 50));
    }

    #[test]
    fn unoriented_undoes_every_orientation() {
        let mut image = RgbaImage::new(3, 2);
        for (i, pixel) in image.pixels_mut().enumerate() {
            *pixel = Rgba([i as u8, 0, 0, 255]);
        }
        for turns in 0..4 {
            for flip in [false, true] {
                assert_eq!(oriented(Cow::Owned(unoriented(&image, turns, flip)), turns, flip), image, "turns {turns} flip {flip}");
            }
        }
    }

    #[test]
    fn scaled_layers_keep_their_edge_colour() {
        // Opaque red beside transparent black: scaling blends the two into half-transparent
        // edge pixels, which must stay red rather than darken towards the black.
        let mut layer = RgbaImage::new(2, 1);
        layer.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        let scaled = resize_layer(&layer, 8, 4);
        let edges: Vec<_> = scaled.pixels().filter(|p| p[3] > 0 && p[3] < 255).collect();
        assert!(!edges.is_empty(), "the edge blends: {scaled:?}");
        for pixel in edges {
            assert_eq!(pixel.0[..3], [255, 0, 0], "edge pixel {pixel:?}");
        }
    }

    #[test]
    fn filters_under_a_pasted_layer_sample_the_full_frame() {
        let mut editor = Editor::new(solid(400, 400));
        editor.edit().frame = Frame {
            enabled: true, padding: 4., radius: 3., shadow: false,
            background: Background::Preset(2),
        };
        editor.commit();
        editor.add_layer(solid(400, 400), pt(200., 200.)).unwrap();
        let clear = Rect { x: 150., y: 150., w: 100., h: 100. };
        let full = frame::backdrop(408, 408, 4, 3., editor.doc().frame, None);
        for style in [RedactStyle::Pixelate, RedactStyle::Blur] {
            editor.edit().shapes.insert(0, Shape {
                crop_with_source: false, kind: Kind::Redact(clear, style, 1., true),
                color: [0; 3], size: 4.,
            });
            let expected = frame::paste(&full, &solid(400, 400), 4, 3., |_, outside| {
                redact(outside.to_mut(), clear.offset(pt(4., 4.)), style, redaction_cell(1., 400.), true);
            });
            let image = editor.render(false);
            assert_eq!(image.get_pixel(4, 4), expected.get_pixel(4, 4), "{style:?}");
            assert_preview_and_png(&editor, &image);
            editor.edit().shapes.remove(0);
        }
    }

    #[test]
    fn skipping_the_covered_backdrop_changes_nothing() {
        let mut editor = Editor::new(solid(300, 200));
        editor.edit().frame = Frame {
            enabled: true,
            background: Background::Preset(2),
            padding: 128.,
            radius: 24.,
            shadow: true,
        };
        editor.commit();
        let framed = editor.render(false);
        let doc = editor.doc();
        let full = frame::backdrop(556, 456, 128, 24., doc.frame, None);
        assert_eq!(framed, frame::paste(&full, &solid(300, 200), 128, 24., |_, _| {}));
    }

    #[test]
    fn save_new_creates_missing_folder_and_avoids_overwriting_across_formats() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("enquadre-savenew-{}-{nonce}", std::process::id()));
        let folder = root.join("nested").join("Enquadre");
        let first = RgbaImage::from_pixel(2, 2, Rgba([10, 20, 30, 255]));
        let second = RgbaImage::from_pixel(2, 2, Rgba([40, 50, 60, 255]));

        for format in Format::ALL {
            let p1 = save_new(&first, &folder, "shot", format, 92).unwrap();
            let p2 = save_new(&second, &folder, "shot", format, 92).unwrap();
            assert_eq!(p1, folder.join(format!("shot.{}", format.extension())));
            assert_eq!(p2, folder.join(format!("shot (2).{}", format.extension())));
            let loaded1 = image::open(&p1).unwrap().to_rgba8();
            let loaded2 = image::open(&p2).unwrap().to_rgba8();
            assert_eq!(loaded1.dimensions(), (2, 2));
            assert_eq!(loaded2.dimensions(), (2, 2));
            if format != Format::Jpeg {
                assert_eq!(loaded1, first);
                assert_eq!(loaded2, second);
            }
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn bundled_covers_distinguishes_latin_and_cjk() {
        assert!(bundled_covers("Hello, world! 123"));
        assert!(!bundled_covers("日本語"));
        assert!(!bundled_covers("Hello 日本語"));
        assert!(!bundled_covers("ひらがな"));
        assert!(!bundled_covers("カタカナ"));
    }

    #[test]
    fn text_geometry_handles_multiline_offsets_and_ranges() {
        let text = "Hello\nWorld";
        let font_size = 24.;
        let (x0, y0) = text_offset(text, 0, font_size);
        let (x1, y1) = text_offset(text, 5, font_size);
        let (x2, y2) = text_offset(text, 6, font_size);
        assert_eq!((x0, y0), (0., 0.));
        assert!(x1 > 0. && y1 == 0.);
        assert_eq!(x2, 0.);
        assert!((y2 - font_size * LINE_HEIGHT).abs() < 0.01);

        let empty = text_range_rects(text, 2..2, font_size);
        assert_eq!(empty.len(), 1);
        assert_eq!(empty[0].w, 0.);

        let span = text_range_rects(text, 2..9, font_size);
        assert_eq!(span.len(), 2);
        assert!(span[0].w > 0. && span[1].w > 0.);

        assert_eq!(text_index_at(text, 0., 0., font_size), 0);
        assert_eq!(text_index_at(text, 1000., 0., font_size), 5);
        assert_eq!(text_index_at(text, 0., font_size * LINE_HEIGHT + 1., font_size), 6);
        assert_eq!(text_index_at(text, 1000., font_size * LINE_HEIGHT + 1., font_size), text.len());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn cjk_text_shapes_and_renders_via_os_fallback() {
        gpui::Application::headless().run(|cx| {
            // Register the editor's fonts so Latin letters use Inter here too.
            cx.text_system().add_fonts(crate::fonts::editor_faces()).unwrap();
            set_text_system(cx.text_system().clone());

            let text = "Hello 日本語\nテスト";
            let font_size = 32.;

            let sample_size = 100.;
            let origin = pt(16., 16.);
            let render = |text: &str| {
                let mut image = RgbaImage::from_pixel(700, 160, Rgba([255; 4]));
                draw_single(&mut image, &Shape {
                    crop_with_source: false,
                    kind: Kind::Text(origin, text.into(), None),
                    color: [255, 0, 0],
                    size: sample_size / crate::edit::TEXT_SIZE_FACTOR,
                });
                image
            };
            let measure = |text: &str| {
                let image = render(text);
                let (width, _) = text_offset(text, "Hello".len(), sample_size);
                let inked = |&y: &u32| (0..(origin.x + width) as u32).any(|x| image.get_pixel(x, y)[1] < 128);
                (width, (0..image.height()).rev().find(inked).unwrap())
            };
            let (width, baseline) = measure("Hello");
            for text in ["Hello 日本語", "Hello 😀"] {
                let (mixed_width, mixed_baseline) = measure(text);
                assert!((mixed_width - width).abs() < 1., "{text}: {mixed_width} wide, not {width}");
                assert!(mixed_baseline.abs_diff(baseline) <= 1, "{text}: baseline {mixed_baseline}, not {baseline}");
            }

            // Fonts such as DejaVu Sans Bold have outline versions of some of these emoji.
            let (system, _) = fallback_text_system().unwrap();
            if system.all_font_names().iter().any(|name| name == "Noto Color Emoji") {
                // Red ink on white keeps R at 255. Even grayscale emoji artwork can lower it.
                let uses_emoji_ink = |text: &str| render(text).pixels().any(|p| p[0] < 255);
                for emoji in ["😀", "❤️", "👍🏽", "🇪🇸", "👨‍👩‍👧", "🖥️", "🅰️"] {
                    assert!(uses_emoji_ink(emoji), "{emoji} is not drawn in color");
                }
                // A bare text-default symbol should get the same fallback as explicit text.
                for symbol in ["A 🖥", "A 🅰"] {
                    assert_eq!(uses_emoji_ink(symbol), uses_emoji_ink(&format!("{symbol}\u{fe0e}")), "{symbol}");
                }
                for symbol in ["☀", "❤", "❤\u{fe0e}", "A"] {
                    assert!(!uses_emoji_ink(symbol), "{symbol} should keep the annotation color");
                }
            }

            let (w, h) = text_size(text, font_size);
            assert!(w > 0. && h > font_size * LINE_HEIGHT);

            let (x_before, y0) = text_offset(text, "Hello ".len(), font_size);
            let (x_after, y1) = text_offset(text, "Hello 日本".len(), font_size);
            assert_eq!(y0, 0.);
            assert_eq!(y1, 0.);
            assert!(x_after > x_before, "expected CJK advance ({x_after} > {x_before})");

            let rects = text_range_rects(text, "Hello ".len()..text.len(), font_size);
            assert_eq!(rects.len(), 2);
            assert!(rects[0].w > 0. && rects[1].w > 0.);

            // Clicking in the left half of the final CJK glyph must place the caret before it.
            let pair = "日本";
            let (first_end, _) = text_offset(pair, "日".len(), font_size);
            let (full_width, _) = text_size(pair, font_size);
            let last_glyph_w = full_width - first_end;
            assert!(last_glyph_w > 0.);
            assert_eq!(
                text_index_at(pair, first_end + last_glyph_w * 0.25, 0., font_size),
                "日".len()
            );
            assert_eq!(
                text_index_at(pair, first_end + last_glyph_w * 0.75, 0., font_size),
                pair.len()
            );

            let mut image = RgbaImage::from_pixel(320, 120, Rgba([255, 255, 255, 255]));
            let shape = Shape {
                crop_with_source: false,
                kind: Kind::Text(pt(16., 16.), "日本語テスト".into(), None),
                color: [220, 30, 30],
                size: 8.,
            };
            draw_single(&mut image, &shape);

            let has_cjk_glyph = fallback_layout("日本語", font_size).is_some_and(|(sys, layout)| {
                layout.runs.iter().any(|run| {
                    run.glyphs.iter().any(|g| {
                        sys.rasterize_glyph_bitmap(
                            run.font_id,
                            g.id,
                            layout.font_size,
                            g.is_emoji,
                        )
                        .is_ok()
                    })
                })
            });
            if has_cjk_glyph {
                let inked = image
                    .pixels()
                    .filter(|p| p.0[0] != 255 || p.0[1] != 255 || p.0[2] != 255)
                    .count();
                assert!(inked > 50, "expected Japanese glyphs to rasterize ink pixels, got {inked}");
            }

            // Linux's calloop event loop starts after on_finish_launching, so schedule quit on
            // the foreground executor so it fires on the first loop tick.
            cx.spawn(async |cx| {
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }
}

