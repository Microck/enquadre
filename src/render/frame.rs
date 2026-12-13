//! Frame backdrop rendering: mesh gradient presets, drop shadows, and rounded-corner compositing.

use super::{blend, over, rounded_coverage, samples_neighbors};
use crate::edit::{Background, Document, Rect, pt};
use image::{Rgba, RgbaImage, imageops};
use std::borrow::Cow;
use std::cell::RefCell;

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

pub(super) fn frame(
    image: &RgbaImage,
    doc: &Document,
    padding: u32,
    radius: f32,
    paint: impl FnOnce(&mut RgbaImage, &mut Cow<'_, RgbaImage>),
) -> RgbaImage {
    let frame = doc.frame;
    let (w, h) = image.dimensions();
    let (out_w, out_h) = (w + 2 * padding, h + 2 * padding);
    // Blur and pixelation can sample covered pixels when painting the outside of a rounded edge.
    let samples_backdrop = radius > 0. && doc.shapes.iter().any(samples_neighbors);
    let corner = (radius.ceil() as u32 + 1).min(w / 2).min(h / 2);
    let skip_center = !samples_backdrop && image.pixels().all(|p| p.0[3] == 255);
    let hidden = skip_center.then_some((padding + corner, padding + corner, padding + w - corner, padding + h - corner));
    let key = (out_w, out_h, padding, radius.to_bits(), frame, skip_center);
    BACKDROP.with_borrow_mut(|cache| {
        if !cache.as_ref().is_some_and(|(cached, _)| *cached == key) {
            *cache = Some((key, backdrop(out_w, out_h, padding, radius, frame, hidden)));
        }
        let (_, backdrop) = cache.as_ref().expect("backdrop was just built");
        paste(backdrop, image, padding, radius, paint)
    })
}

/// The backdrop with `image` laid over it at `padding`, corners rounded to `radius`. This runs
/// on every repaint while a frame is on, so it works in whole rows: opaque image rows and the
/// padding around them are plain copies, and only the corner squares need coverage math.
pub(super) fn paste(
    backdrop: &RgbaImage,
    image: &RgbaImage,
    padding: u32,
    radius: f32,
    paint: impl FnOnce(&mut RgbaImage, &mut Cow<'_, RgbaImage>),
) -> RgbaImage {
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
    let mut outside = Cow::Borrowed(backdrop);
    paint(&mut out, &mut outside);
    // Padding has zero image coverage. Use the painted backdrop there too, since
    // filtering the rectangular image can spread hidden corner colors past its edges.
    if padding > 0 && matches!(outside, Cow::Owned(_)) {
        let raw: &mut [u8] = &mut out;
        let rows = raw.chunks_exact_mut(stride).zip(outside.as_raw().chunks_exact(stride));
        for (y, (dst, src)) in rows.enumerate() {
            if (padding..padding + h).contains(&(y as u32)) {
                dst[..left].copy_from_slice(&src[..left]);
                dst[left + row_len..].copy_from_slice(&src[left + row_len..]);
            } else {
                dst.copy_from_slice(src);
            }
        }
    }
    // Each edge pixel straddles two scenes. Mix their premultiplied colors exactly once.
    let corner = radius.ceil() as u32;
    let edges = |n: u32| (0..corner.min(n / 2)).chain((n - corner).max(n / 2)..n);
    let image_rect = Rect { x: padding as f32, y: padding as f32, w: w as f32, h: h as f32 };
    for y in edges(h) {
        for x in edges(w) {
            let (ox, oy) = (x + padding, y + padding);
            let coverage = rounded_coverage(image_rect, radius, ox as f32 + 0.5, oy as f32 + 0.5);
            if coverage == 1. {
                continue;
            }
            let dst = out.get_pixel_mut(ox, oy);
            let bg = outside.get_pixel(ox, oy);
            let a = dst[3] as f32 * coverage;
            let b = bg[3] as f32 * (1. - coverage);
            let alpha = a + b;
            if alpha == 0. {
                *dst = Rgba([0; 4]);
                continue;
            }
            for i in 0..3 {
                dst[i] = ((a * dst[i] as f32 + b * bg[i] as f32) / alpha).round() as u8;
            }
            dst[3] = alpha.round() as u8;
        }
    }
    out
}

#[test]
fn drag_shadow_uses_the_same_output_geometry_as_the_finished_frame() {
    let scale = 160. / 2560.;
    assert_eq!(shadow_layers(32, scale), [(19. * scale, 6. * scale, 0.3), (3. * scale, scale, 0.2)]);
    for padding in [1, 32, 63, 64, 96, 154, 400] {
        let step = backdrop_step(padding) as f32;
        let full = shadow_layers(padding, 1. / step);
        assert_eq!(shadow_layers(padding, scale), full.map(|(blur, y, a)| (blur * step * scale, y * step * scale, a)));
    }
}

fn backdrop_step(padding: u32) -> u32 {
    // Sample the contact shadow at about one pixel per 32 pixels of padding.
    (padding / 32).clamp(1, 4)
}

// Round on the finished backdrop's grid before converting to texture pixels.
fn shadow_layers(padding: u32, scale: f32) -> [(f32, f32, f32); 2] {
    let step = backdrop_step(padding) as f32;
    let p = padding as f32 / step;
    let unit = step * scale;
    [
        ((p * 0.6).round().max(1.) * unit, (p * 0.2).round() * unit, 0.3),
        ((p * 0.08).round().max(1.) * unit, (p * 0.03).round().max(1.) * unit, 0.2),
    ]
}

/// The backdrop is smooth (soft gradients and blurred shadows), so it is drawn at up to a
/// quarter of the output size and scaled up. Every padding, radius or background change in
/// the frame tray rebuilds it, so full size would take most of a second on a large capture.
/// `hidden` is left blank: the image covers it.
pub(super) fn backdrop(width: u32, height: u32, padding: u32, radius: f32, frame: crate::edit::Frame, hidden: Option<Area>) -> RgbaImage {
    let scale = backdrop_step(padding);
    if scale == 1 {
        return backdrop_at(width, height, padding, radius, 1., frame, hidden);
    }
    let k = scale as f32;
    // One low-resolution pixel of margin, since bilinear samples reach one pixel inward.
    let low_hidden = hidden.map(|(x0, y0, x1, y1)| (x0 / scale + 1, y0 / scale + 1, (x1 / scale).saturating_sub(1), (y1 / scale).saturating_sub(1)));
    let low = backdrop_at(width.div_ceil(scale), height.div_ceil(scale), padding, radius, 1. / k, frame, low_hidden);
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

/// A separate texture for frame drags. Only the soft backdrop needs resampling.
pub(crate) fn preview_backdrop(w: u32, h: u32, frame: crate::edit::Frame) -> RgbaImage {
    let scale = (160. / w.max(h) as f32).min(1.);
    let padding = frame.padding.round();
    let radius = frame.radius.min(w.min(h) as f32 * 0.5 - padding);
    backdrop_at(
        (w as f32 * scale).ceil() as u32, (h as f32 * scale).ceil() as u32,
        padding as u32, radius, scale, frame, None,
    )
}

fn backdrop_at(width: u32, height: u32, padding: u32, radius: f32, scale: f32, frame: crate::edit::Frame, hidden: Option<Area>) -> RgbaImage {
    let (hx0, hy0, hx1, hy1) = hidden.unwrap_or_default();
    let mut out = RgbaImage::new(width, height);
    match frame.background {
        Background::None => {}
        Background::Solid(color) => {
            for pixel in out.pixels_mut() {
                *pixel = Rgba([color[0], color[1], color[2], 255]);
            }
        }
        Background::Gradient(colors, angle) => {
            let [from, to] = colors.map(rgb);
            let (dx, dy) = (angle as f32).to_radians().sin_cos();
            let (w, h) = ((width - 1) as f32, (height - 1) as f32);
            let span = (w * dx.abs() + h * dy.abs()).max(f32::EPSILON);
            for (x, y, pixel) in out.enumerate_pixels_mut() {
                if (hx0..hx1).contains(&x) && (hy0..hy1).contains(&y) {
                    continue;
                }
                let t = 0.5 + ((x as f32 - w / 2.) * dx - (y as f32 - h / 2.) * dy) / span;
                let channel = |i: usize| (from[i] as f32 * (1. - t) + to[i] as f32 * t).round() as u8;
                *pixel = Rgba([channel(0), channel(1), channel(2), 255]);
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
    if frame.shadow && padding > 0 {
        let p = padding as f32 * scale;
        let radius = radius * scale;
        let rect = Rect {
            x: p,
            y: p,
            w: width as f32 - 2. * p,
            h: height as f32 - 2. * p,
        };
        // Ambient lift, then a tight contact shadow (edit.here's two layers).
        for (blur, offset, opacity) in shadow_layers(padding, scale) {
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

