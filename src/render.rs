//! Pixel compositing shared by the editor preview, Copy and Save, so all three agree.
//!
//! Drawing follows edit.here's renderer (MIT, Copyright (c) 2026 OpenCore): arrow head
//! proportions, text at Inter SemiBold with 1.25 line height, redaction cell sizes scaled to the
//! image, and the mesh-gradient frame presets with ambient plus contact shadow.

use crate::edit::{Background, Document, Kind, Layer, Layout, Orient, Pt, Rect, RedactStyle, Shape, pt};
use std::borrow::Cow;
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{Rgba, RgbaImage, imageops};
use std::{cell::RefCell, sync::LazyLock};

static TEXT_FONT: LazyLock<FontRef<'static>> = LazyLock::new(|| {
    FontRef::try_from_slice(crate::fonts::semibold())
        .expect("bundled font parses")
});

const LINE_HEIGHT: f32 = 1.25;
/// Highlight box opacity (the ShareX default, 25%).
const HIGHLIGHT_ALPHA: f32 = 63. / 255.;
/// How much Spotlight darkens outside its box (the ShareX default, 30%).
const SPOTLIGHT_DIM: f32 = 77. / 255.;

/// Composes the document. `framed` adds the frame (background, padding, corners, shadow).
pub fn compose(
    source: RgbaImage,
    doc: &Document,
    orient: Orient,
    layout: Layout,
    framed: bool,
) -> RgbaImage {
    let span = crate::debug::slow_span("render.compose", crate::debug::SLOW_FRAME_US);
    let mut image = oriented(Cow::Owned(source), doc.turns, doc.flip);
    for shape in &doc.shapes {
        draw(&mut image, &shape.map(|p| orient.fwd(p)), doc.turns, doc.flip);
    }
    let (x0, y0, x1, y1) = layout.visible.pixels(image.width(), image.height());
    let cropped = if (x0, y0, x1, y1) == (0, 0, image.width(), image.height()) {
        image
    } else {
        imageops::crop_imm(&image, x0, y0, (x1 - x0).max(1), (y1 - y0).max(1)).to_image()
    };
    let out = if framed {
        frame(&cropped, doc, layout.padding as u32)
    } else {
        cropped
    };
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

/// Export formats, as in edit.here's export menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Webp,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Png, Format::Jpeg, Format::Webp];

    pub fn label(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::Webp => "WebP",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Webp => "webp",
        }
    }
}

/// A format-specific encoder keeps unrelated export codecs out of the release binary.
pub fn write_png(image: &RgbaImage, writer: impl std::io::Write) -> image::ImageResult<()> {
    let span = crate::debug::span("render.write_png");
    let result = image.write_with_encoder(image::codecs::png::PngEncoder::new(writer));
    span.finish_with(|| format!("{}x{} ok={}", image.width(), image.height(), result.is_ok()));
    result
}

pub fn save_png(image: &RgbaImage, path: &std::path::Path) -> image::ImageResult<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    write_png(image, file)
}

fn save_to_writer(
    image: &RgbaImage,
    writer: impl std::io::Write,
    format: Format,
    quality: u8,
) -> image::ImageResult<()> {
    match format {
        Format::Png => write_png(image, writer),
        Format::Webp => image.write_with_encoder(image::codecs::webp::WebPEncoder::new_lossless(writer)),
        Format::Jpeg => {
            let mut flat = RgbaImage::from_pixel(image.width(), image.height(), Rgba([255; 4]));
            imageops::overlay(&mut flat, image, 0, 0);
            let rgb = image::DynamicImage::ImageRgba8(flat).to_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(writer, quality.clamp(1, 100))
                .encode_image(&rgb)
        }
    }
}

/// Writes `image` as `format`, JPEG at `quality` (1 to 100). JPEG has no alpha, so transparent
/// pixels flatten onto white. WebP is lossless, the encoder the image crate ships.
pub fn save(
    image: &RgbaImage,
    path: &std::path::Path,
    format: Format,
    quality: u8,
) -> image::ImageResult<()> {
    let span = crate::debug::span("render.save");
    let result = (|| -> image::ImageResult<()> {
        let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
        save_to_writer(image, &mut file, format, quality)?;
        std::io::Write::flush(&mut file)?;
        Ok(())
    })();
    span.finish_with(|| format!("{} {}x{} ok={}", format.label(), image.width(), image.height(), result.is_ok()));
    result
}

/// Saves `image` into `folder` as `<stem>.<ext>` (or `<stem> (2).<ext>`, ...) without
/// overwriting an existing file. Creates `folder` if it does not exist yet.
pub fn save_new(
    image: &RgbaImage,
    folder: &std::path::Path,
    stem: &str,
    format: Format,
    quality: u8,
) -> image::ImageResult<std::path::PathBuf> {
    use std::io::{BufWriter, ErrorKind, Write};
    let span = crate::debug::span("render.save_new");
    let result = (|| -> image::ImageResult<std::path::PathBuf> {
        std::fs::create_dir_all(folder)?;
        // The candidate is only a hint; another save can claim it before create_new.
        let (path, file) = loop {
            let path = crate::protocol::free_path_with_ext(folder, stem, format.extension());
            match std::fs::File::create_new(&path) {
                Ok(file) => break (path, file),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        };
        let mut writer = BufWriter::new(file);
        let encoded = save_to_writer(image, &mut writer, format, quality)
            .and_then(|()| writer.flush().map_err(Into::into));
        drop(writer);
        if let Err(error) = encoded {
            let _ = std::fs::remove_file(&path);
            return Err(error);
        }
        Ok(path)
    })();
    span.finish_with(|| format!("{} {}x{} ok={}", format.label(), image.width(), image.height(), result.is_ok()));
    result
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

/// Draws one shape given in oriented space. `turns` and `flip` are the document's orientation,
/// which image layers apply to their pixels.
pub fn draw(image: &mut RgbaImage, shape: &Shape, turns: u8, flip: bool) {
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
            mask.paint(image, color, 1.);
        }
        Kind::Arrow(from, to) => {
            let mut mask = Mask::around(image, shape.bounds());
            arrow(&mut mask, *from, *to, shape.size);
            mask.paint(image, color, 1.);
        }
        Kind::Rectangle(r) => {
            let mut mask = Mask::around(image, shape.bounds());
            let half = shape.size / 2.;
            mask.fill(|p| {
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
                outer.contains(p, 0.) && !(inner.w > 0. && inner.h > 0. && inner.contains(p, 0.))
            });
            mask.paint(image, color, 1.);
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
        Kind::Spotlight(r) => {
            let (x0, y0, x1, y1) = r.pixels(image.width(), image.height());
            if x0 < x1 && y0 < y1 {
                for (x, y, pixel) in image.enumerate_pixels_mut() {
                    if x < x0 || x >= x1 || y < y0 || y >= y1 {
                        blend(pixel, [0; 3], SPOTLIGHT_DIM);
                    }
                }
            }
        }
        Kind::Redact(r, style, strength) => redact(image, *r, *style, *strength),
        Kind::Text(at, text) => {
            let mut mask = Mask::around(image, shape.bounds());
            text_mask(&mut mask, *at, text, shape.font_size());
            mask.paint(image, color, 1.);
        }
        Kind::Step(at, number) => {
            let radius = shape.step_radius();
            let mut disc = Mask::around(image, shape.bounds());
            disc.capsule(*at, *at, radius);
            disc.paint(image, color, 1.);
            // The number in white or near-black, whichever reads on the disc.
            let label = number.to_string();
            let font = radius * 1.15;
            let (w, h) = text_size(&label, font);
            let mut digits = Mask::around(image, shape.bounds());
            text_mask(&mut digits, pt(at.x - w / 2., at.y - h / 2.), &label, font);
            let ink = if crate::chrome::marker_on(color) == [0, 0, 0] { [28, 28, 30] } else { [255; 3] };
            digits.paint(image, ink, 1.);
        }
        Kind::Image(r, layer) => {
            let (w, h) = (r.w.round().max(1.) as u32, r.h.round().max(1.) as u32);
            let (x, y) = (r.x.round() as i64, r.y.round() as i64);
            with_layer(layer, (w, h), turns, flip, |pixels| imageops::overlay(image, pixels, x, y));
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
pub fn arrow_head(width: f32) -> (f32, f32) {
    let length = (width * 4.).max(10.);
    (length, length * 0.6)
}

fn arrow(mask: &mut Mask, from: Pt, to: Pt, width: f32) {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length = dx.hypot(dy);
    if length == 0. {
        return;
    }
    let (head, half) = arrow_head(width);
    let head_length = head.min(length * 0.6);
    let half = half * head_length / head;
    let (cos, sin) = (dx / length, dy / length);
    // The shaft stops inside the head so its round cap doesn't poke through the tip.
    let shaft_end = pt(to.x - cos * head_length * 0.8, to.y - sin * head_length * 0.8);
    mask.capsule(from, shaft_end, width / 2.);
    let base = pt(to.x - cos * head_length, to.y - sin * head_length);
    let corners = [
        to,
        pt(base.x - sin * half, base.y + cos * half),
        pt(base.x + sin * half, base.y - cos * half),
    ];
    mask.fill(|p| in_triangle(p, corners));
    // Rounded tips: edit.here strokes the head at a third of the width.
    let edge = (width / 6.).max(0.5);
    for i in 0..3 {
        mask.capsule(corners[i], corners[(i + 1) % 3], edge);
    }
}

fn in_triangle(p: Pt, [a, b, c]: [Pt; 3]) -> bool {
    let side = |u: Pt, v: Pt| (v.x - u.x) * (p.y - u.y) - (v.y - u.y) * (p.x - u.x);
    let (d1, d2, d3) = (side(a, b), side(b, c), side(c, a));
    !((d1 < 0. || d2 < 0. || d3 < 0.) && (d1 > 0. || d2 > 0. || d3 > 0.))
}

/// Width and height of a text block at `font_size`.
pub fn text_size(text: &str, font_size: f32) -> (f32, f32) {
    let font = TEXT_FONT.as_scaled(PxScale::from(font_size));
    let width = text
        .split('\n')
        .map(|line| line_width(&font, line))
        .fold(0., f32::max);
    let lines = text.split('\n').count() as f32;
    (width, lines * font_size * LINE_HEIGHT)
}

fn line_width(font: &ab_glyph::PxScaleFont<&FontRef<'_>>, line: &str) -> f32 {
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

/// End of the last line, for the text caret.
pub fn text_caret(text: &str, font_size: f32) -> (f32, f32) {
    let font = TEXT_FONT.as_scaled(PxScale::from(font_size));
    let last = text.rsplit('\n').next().unwrap_or("");
    let line = text.split('\n').count().saturating_sub(1) as f32;
    (line_width(&font, last), line * font_size * LINE_HEIGHT)
}

fn text_mask(mask: &mut Mask, at: Pt, text: &str, font_size: f32) {
    let font = TEXT_FONT.as_scaled(PxScale::from(font_size));
    // CSS line boxes center the font's ascent+descent in the line height.
    let leading = (font_size * LINE_HEIGHT - (font.ascent() - font.descent())) / 2.;
    for (row, line) in text.split('\n').enumerate() {
        let baseline = at.y + row as f32 * font_size * LINE_HEIGHT + leading + font.ascent();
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
}

/// Redaction cell size, scaled to the image so preview and export match (edit.here's formula).
pub fn redaction_cell(strength: f32, long_edge: f32) -> u32 {
    (long_edge * (0.008 + 0.03 * strength.clamp(0., 1.)))
        .round()
        .max(2.) as u32
}

fn redact(image: &mut RgbaImage, r: Rect, style: RedactStyle, strength: f32) {
    let (x0, y0, x1, y1) = r.pixels(image.width(), image.height());
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let cell = redaction_cell(strength, image.width().max(image.height()) as f32);
    match style {
        RedactStyle::Black => {
            for y in y0..y1 {
                for x in x0..x1 {
                    *image.get_pixel_mut(x, y) = Rgba([0, 0, 0, 255]);
                }
            }
        }
        RedactStyle::Pixelate => {
            // One averaged color per cell, so the detail is gone for good.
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
            // Downsample to one sample per cell, scale back up and soften: like edit.here, the
            // downsample discards detail before the blur makes it look smooth.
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
}

/// One mesh blob: center and radii as fractions of the canvas, color, opacity.
type Blob = (f32, f32, f32, f32, u32, f32);

/// edit.here's frame backgrounds: (label, base color, blobs).
pub const PRESETS: [(&str, u32, &[Blob]); 10] = [
    ("Dusk", 0x212759, &[
        (0.06, 0.06, 0.88, 0.74, 0x5c78ee, 0.88),
        (0.94, 0.16, 0.86, 0.78, 0xc95ca4, 0.84),
        (0.96, 0.9, 0.82, 0.74, 0xf5a382, 0.84),
        (0.06, 0.94, 0.76, 0.68, 0x3f358f, 0.74),
    ]),
    ("Azure", 0x1a4280, &[
        (0.06, 0.1, 0.9, 0.74, 0x4da3f5, 0.9),
        (0.12, 0.96, 0.84, 0.7, 0x5cd2e8, 0.8),
        (0.94, 0.06, 0.78, 0.68, 0xb4ccff, 0.78),
        (0.94, 0.94, 0.76, 0.72, 0x1d3878, 0.72),
    ]),
    ("Lagoon", 0x0f3a44, &[
        (0.06, 0.08, 0.86, 0.72, 0x2e82bc, 0.82),
        (0.94, 0.12, 0.88, 0.76, 0x2bc4b2, 0.86),
        (0.1, 0.94, 0.84, 0.7, 0x65d9b0, 0.8),
        (0.94, 0.94, 0.72, 0.7, 0x0c2f3b, 0.72),
    ]),
    ("Canopy", 0x173c30, &[
        (0.06, 0.12, 0.88, 0.76, 0x5ca678, 0.88),
        (0.96, 0.06, 0.86, 0.7, 0xdbe094, 0.76),
        (0.92, 0.92, 0.82, 0.74, 0x1f6f65, 0.82),
        (0.1, 0.94, 0.78, 0.66, 0x438a5e, 0.76),
    ]),
    ("Solstice", 0x54213d, &[
        (0.06, 0.94, 0.84, 0.74, 0x7b2d68, 0.84),
        (0.96, 0.74, 0.88, 0.8, 0xe85d75, 0.86),
        (0.06, 0.08, 0.88, 0.76, 0xf79552, 0.9),
        (0.62, 0.04, 0.78, 0.6, 0xffcf94, 0.72),
    ]),
    ("Orchid", 0x2c1238, &[
        (0.06, 0.1, 0.86, 0.76, 0x823ec4, 0.86),
        (0.94, 0.18, 0.88, 0.78, 0xdf4f8e, 0.88),
        (0.96, 0.9, 0.82, 0.72, 0xf59ebc, 0.8),
        (0.08, 0.94, 0.78, 0.7, 0x4f1e6b, 0.8),
    ]),
    ("Midnight", 0x0a0f20, &[
        (0.1, 0.08, 0.88, 0.74, 0x233e7a, 0.88),
        (0.92, 0.88, 0.82, 0.74, 0x372c6b, 0.82),
        (0.9, 0.1, 0.72, 0.6, 0x3d5c99, 0.58),
    ]),
    ("Graphite", 0x111318, &[
        (0.22, 0.04, 0.9, 0.68, 0x37404f, 0.84),
        (0.92, 0.92, 0.8, 0.72, 0x282e3b, 0.8),
        (0.86, 0.1, 0.68, 0.58, 0x465063, 0.48),
    ]),
    ("Mist", 0xd6e0ee, &[
        (0.08, 0.92, 0.86, 0.74, 0xb3ccf0, 0.86),
        (0.94, 0.16, 0.84, 0.74, 0xcfcfeb, 0.82),
        (0.1, 0.06, 0.78, 0.64, 0xeff4fa, 0.78),
        (0.92, 0.94, 0.74, 0.68, 0xbbc8de, 0.72),
    ]),
    ("Linen", 0xe0d7ca, &[
        (0.08, 0.92, 0.86, 0.74, 0xe3c4b8, 0.84),
        (0.94, 0.12, 0.84, 0.72, 0xeed0b2, 0.84),
        (0.1, 0.08, 0.76, 0.64, 0xf4ede2, 0.8),
        (0.92, 0.94, 0.74, 0.68, 0xccbba6, 0.72),
    ]),
];

pub fn rgb(hex: u32) -> [u8; 3] {
    let [_, r, g, b] = hex.to_be_bytes();
    [r, g, b]
}

thread_local! {
    /// The frame backdrop (background plus shadow) for the last size and settings. Dragging a
    /// shape repaints the image every move, but the backdrop only changes with the frame.
    static BACKDROP: RefCell<Option<(BackdropKey, RgbaImage)>> = const { RefCell::new(None) };
}

type BackdropKey = (u32, u32, u32, u32, crate::edit::Frame, bool);

/// A rectangle of output pixels as (x0, y0, x1, y1), end exclusive.
type Area = (u32, u32, u32, u32);

fn frame(image: &RgbaImage, doc: &Document, padding: u32) -> RgbaImage {
    let frame = doc.frame;
    let (w, h) = image.dimensions();
    let (out_w, out_h) = (w + 2 * padding, h + 2 * padding);
    let radius = frame.radius.min(w.min(h) as f32 / 2.).max(0.);
    // Under an opaque image the backdrop is never seen except at the rounded corners, so it
    // isn't drawn there. Screenshots are always opaque; edited images may not be.
    let corner = (radius.ceil() as u32 + 1).min(w / 2).min(h / 2);
    let opaque = image.pixels().all(|p| p.0[3] == 255);
    let hidden = opaque.then_some((padding + corner, padding + corner, padding + w - corner, padding + h - corner));
    let key = (out_w, out_h, w, h, frame, opaque);
    BACKDROP.with_borrow_mut(|cache| {
        if !cache.as_ref().is_some_and(|(cached, _)| *cached == key) {
            *cache = Some((key, backdrop(out_w, out_h, padding, radius, frame, hidden)));
        }
        let (_, backdrop) = cache.as_ref().expect("backdrop was just built");
        paste(backdrop, image, padding, radius)
    })
}

/// The backdrop with `image` laid over it at `padding`, corners rounded to `radius`. This runs
/// on every repaint while a frame is on, so it works in whole rows: opaque image rows and the
/// padding around them are plain copies, and only the corner squares need coverage math.
fn paste(backdrop: &RgbaImage, image: &RgbaImage, padding: u32, radius: f32) -> RgbaImage {
    let (w, h) = image.dimensions();
    let mut out = backdrop.clone();
    let (stride, row_len, left) = (out.width() as usize * 4, w as usize * 4, padding as usize * 4);
    let source = image.as_raw();
    for (y, row) in source.chunks_exact(row_len).enumerate() {
        let start = (y + padding as usize) * stride + left;
        let raw: &mut [u8] = &mut out;
        let target = &mut raw[start..start + row_len];
        if row.chunks_exact(4).all(|p| p[3] == 255) {
            target.copy_from_slice(row);
        } else {
            for (dst, src) in target.chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                let mut pixel = Rgba([dst[0], dst[1], dst[2], dst[3]]);
                over(&mut pixel, Rgba([src[0], src[1], src[2], src[3]]), 1.);
                dst.copy_from_slice(&pixel.0);
            }
        }
    }
    // Rounded corners: start from the backdrop again and blend by coverage.
    let corner = (radius.ceil() as u32 + 1).min(w).min(h);
    let image_rect = Rect { x: padding as f32, y: padding as f32, w: w as f32, h: h as f32 };
    for y in (0..corner).chain(h - corner..h) {
        for x in (0..corner).chain(w - corner..w) {
            let (ox, oy) = (x + padding, y + padding);
            let mut pixel = *backdrop.get_pixel(ox, oy);
            let coverage = rounded_coverage(image_rect, radius, ox as f32 + 0.5, oy as f32 + 0.5);
            if coverage > 0. {
                over(&mut pixel, *image.get_pixel(x, y), coverage);
            }
            out.put_pixel(ox, oy, pixel);
        }
    }
    out
}

/// The backdrop is smooth (soft gradients and blurred shadows), so it is drawn at up to a
/// quarter of the output size and scaled up. Every padding, radius or background change in
/// the frame tray rebuilds it, so full size would take most of a second on a large capture.
/// `hidden` is left blank: the image covers it.
fn backdrop(width: u32, height: u32, padding: u32, radius: f32, frame: crate::edit::Frame, hidden: Option<Area>) -> RgbaImage {
    // The contact shadow is the sharpest part: its blur is about 0.04 * padding standard
    // deviations, so one low-resolution pixel per padding / 32 keeps it well sampled.
    let scale = (padding / 32).clamp(1, 4);
    if scale == 1 {
        return backdrop_at(width, height, padding as f32, radius, frame, hidden);
    }
    let k = scale as f32;
    // One low-resolution pixel of margin, since bilinear samples reach one pixel inward.
    let low_hidden = hidden.map(|(x0, y0, x1, y1)| (x0 / scale + 1, y0 / scale + 1, (x1 / scale).saturating_sub(1), (y1 / scale).saturating_sub(1)));
    let low = backdrop_at(width.div_ceil(scale), height.div_ceil(scale), padding as f32 / k, radius / k, frame, low_hidden);
    upscale(&low, width, height, k, hidden)
}

/// Bilinear upscale of `low` to `width` x `height`, `k` output pixels per input pixel. Weights
/// are 8-bit fixed point: this touches every output pixel each time a frame setting changes.
fn upscale(low: &RgbaImage, width: u32, height: u32, k: f32, hidden: Option<Area>) -> RgbaImage {
    let (lw, lh) = low.dimensions();
    // Source index pair and weight (0..=256) of each output column or row, computed once.
    let axis = |n: u32, len: u32| -> Vec<(usize, usize, u32)> {
        (0..n)
            .map(|i| {
                let s = ((i as f32 + 0.5) / k - 0.5).clamp(0., (len - 1) as f32);
                let a = s.floor() as usize;
                (a, (a + 1).min(len as usize - 1), ((s - a as f32) * 256.).round() as u32)
            })
            .collect()
    };
    let (cols, rows) = (axis(width, lw), axis(height, lh));
    let src = low.as_raw();
    let stride = lw as usize * 4;
    let mut out = RgbaImage::new(width, height);
    let raw: &mut [u8] = &mut out;
    let (hx0, hy0, hx1, hy1) = hidden.unwrap_or_default();
    for (y, (row, &(y0, y1, ty))) in raw.chunks_exact_mut(width as usize * 4).zip(&rows).enumerate() {
        let (top, bottom) = (&src[y0 * stride..][..stride], &src[y1 * stride..][..stride]);
        let in_band = (hy0..hy1).contains(&(y as u32));
        for (x, (dst, &(x0, x1, tx))) in row.chunks_exact_mut(4).zip(&cols).enumerate() {
            if in_band && (hx0..hx1).contains(&(x as u32)) {
                continue;
            }
            for i in 0..4 {
                let lerp = |a: u8, b: u8, t: u32| a as u32 * (256 - t) + b as u32 * t;
                let upper = lerp(top[x0 * 4 + i], top[x1 * 4 + i], tx);
                let lower = lerp(bottom[x0 * 4 + i], bottom[x1 * 4 + i], tx);
                dst[i] = ((upper * (256 - ty) + lower * ty + (1 << 15)) >> 16) as u8;
            }
        }
    }
    out
}

fn backdrop_at(width: u32, height: u32, padding: f32, radius: f32, frame: crate::edit::Frame, hidden: Option<Area>) -> RgbaImage {
    let (hx0, hy0, hx1, hy1) = hidden.unwrap_or_default();
    let mut out = RgbaImage::new(width, height);
    match frame.background {
        Background::None => {}
        Background::Solid(color) => {
            for pixel in out.pixels_mut() {
                *pixel = Rgba([color[0], color[1], color[2], 255]);
            }
        }
        Background::Preset(index) => {
            let (_, base, blobs) = PRESETS[index.min(PRESETS.len() - 1)];
            let base = rgb(base);
            let (fw, fh) = (width as f32, height as f32);
            for (x, y, pixel) in out.enumerate_pixels_mut() {
                if (hx0..hx1).contains(&x) && (hy0..hy1).contains(&y) {
                    continue;
                }
                *pixel = Rgba([base[0], base[1], base[2], 255]);
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                for &(bx, by, rx, ry, color, opacity) in blobs {
                    let nx = (px - bx * fw) / (rx * fw);
                    let ny = (py - by * fh) / (ry * fh);
                    let t = nx.hypot(ny);
                    if t < 1. {
                        // One minus smoothstep, edit.here's blob falloff.
                        let alpha = (1. - t * t * (3. - 2. * t)) * opacity;
                        blend(pixel, rgb(color), alpha);
                    }
                }
            }
        }
    }
    if frame.shadow && padding > 0. {
        let p = padding;
        let rect = Rect {
            x: p,
            y: p,
            w: width as f32 - 2. * p,
            h: height as f32 - 2. * p,
        };
        // Ambient lift, then a tight contact shadow (edit.here's two layers).
        for (blur, offset, opacity) in [
            ((p * 0.6).round().max(1.), (p * 0.2).round(), 0.3),
            ((p * 0.08).round().max(1.), (p * 0.03).round().max(1.), 0.2),
        ] {
            let mut mask = image::GrayImage::new(width, height);
            let shifted = rect.offset(pt(0., offset));
            for (x, y, value) in mask.enumerate_pixels_mut() {
                let c = rounded_coverage(shifted, radius, x as f32 + 0.5, y as f32 + 0.5);
                value.0[0] = (c * 255.) as u8;
            }
            // CSS blur radii are about two standard deviations.
            let mask = imageops::fast_blur(&mask, blur / 2.);
            for (pixel, value) in out.pixels_mut().zip(mask.pixels()) {
                let alpha = value.0[0] as f32 / 255. * opacity;
                if alpha > 0. {
                    over(pixel, Rgba([0, 0, 0, 255]), alpha);
                }
            }
        }
    }
    out
}

/// Coverage of a rounded rect at a pixel center, antialiased over one pixel at the corners.
fn rounded_coverage(r: Rect, radius: f32, x: f32, y: f32) -> f32 {
    if !r.contains(pt(x, y), 0.) {
        return 0.;
    }
    if radius == 0. {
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
        let x0 = (bounds.x.floor() as i32 - 2).clamp(0, image.width() as i32);
        let y0 = (bounds.y.floor() as i32 - 2).clamp(0, image.height() as i32);
        let x1 = (bounds.right().ceil() as i32 + 2).clamp(0, image.width() as i32);
        let y1 = (bounds.bottom().ceil() as i32 + 2).clamp(0, image.height() as i32);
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

    /// Fills where `inside` holds, sampling 4x4 points per pixel for smooth edges.
    fn fill(&mut self, inside: impl Fn(Pt) -> bool) {
        for ly in 0..self.height {
            for lx in 0..self.width {
                let (x, y) = ((self.x0 + lx) as f32, (self.y0 + ly) as f32);
                let mut hits = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let p = pt(x + (sx as f32 + 0.5) / 4., y + (sy as f32 + 0.5) / 4.);
                        hits += usize::from(inside(p));
                    }
                }
                if hits > 0 {
                    self.add(self.x0 + lx, self.y0 + ly, hits as f32 / 16.);
                }
            }
        }
    }

    fn paint(&self, image: &mut RgbaImage, color: [u8; 3], opacity: f32) {
        let ink = Rgba([color[0], color[1], color[2], 255]);
        for ly in 0..self.height {
            for lx in 0..self.width {
                let coverage = self.data[(ly * self.width + lx) as usize];
                if coverage > 0. {
                    let pixel = image.get_pixel_mut((self.x0 + lx) as u32, (self.y0 + ly) as u32);
                    over(pixel, ink, coverage * opacity);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{Editor, Frame};

    fn solid(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([200, 200, 200, 255]))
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
        draw(
            &mut image,
            &Shape { kind: Kind::Pen(vec![pt(4.5, 4.5)]), color, size: 4. },
            0,
            false,
        );
        draw(
            &mut image,
            &Shape {
                kind: Kind::Highlight(Rect::spanning(pt(10., 10.), pt(15., 15.))),
                color,
                size: 4.,
            },
            0,
            false,
        );
        assert_eq!(*image.get_pixel(4, 4), Rgba([230, 40, 20, 255]));
        assert_eq!(*image.get_pixel(6, 4), Rgba([230, 40, 20, 128]));
        assert_eq!(*image.get_pixel(12, 12), Rgba([230, 40, 20, 63]));
        assert_eq!(*image.get_pixel(0, 0), Rgba([0; 4]));
    }

    #[test]
    fn black_redaction_covers_its_box_only() {
        let mut image = solid(20, 20);
        draw(
            &mut image,
            &Shape {
                kind: Kind::Redact(Rect { x: 5., y: 5., w: 5., h: 5. }, RedactStyle::Black, 0.5),
                color: [0; 3],
                size: 4.,
            },
            0,
            false,
        );
        assert_eq!(*image.get_pixel(7, 7), Rgba([0, 0, 0, 255]));
        assert_eq!(*image.get_pixel(4, 7), Rgba([200, 200, 200, 255]));
    }

    #[test]
    fn text_has_ink_and_size() {
        let (w, h) = text_size("Hi\nthere", 20.);
        assert!(w > 30. && (h - 50.).abs() < 0.01);
        let mut image = solid(120, 80);
        draw(
            &mut image,
            &Shape {
                kind: Kind::Text(pt(4., 4.), "Hi".into()),
                color: [255, 0, 0],
                size: 4.,
            },
            0,
            false,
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
        let full = backdrop(556, 456, 128, 24., doc.frame, None);
        assert_eq!(framed, paste(&full, &solid(300, 200), 128, 24.));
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
}
