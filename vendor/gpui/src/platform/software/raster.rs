use super::Texture;
use crate::{
    Background, BackgroundTag, BorderStyle, Bounds, ColorSpace, Corners, Hsla, MonochromeSprite,
    Path, PolychromeSprite, Quad, ScaledPixels, Shadow, Underline,
};
use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI};

type Color = [f32; 4];
type Rect = [f32; 4];

// Nonnegative channels can round by adding half. Widen first to avoid
// rounding twice just below a half-byte boundary.
fn round_byte(v: f32) -> u32 {
    (f64::from(v) + 0.5) as u32
}

pub(super) fn mix(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn rgba(hsla: Hsla) -> Color {
    let c = hsla.to_rgb();
    [c.r, c.g, c.b, c.a]
}

fn rect(b: Bounds<ScaledPixels>) -> Rect {
    [b.origin.x.0, b.origin.y.0, b.size.width.0, b.size.height.0]
}

fn radii(c: Corners<ScaledPixels>) -> [f32; 4] {
    [
        c.top_left.0,
        c.top_right.0,
        c.bottom_right.0,
        c.bottom_left.0,
    ]
}

fn radius(x: f32, y: f32, r: [f32; 4]) -> f32 {
    if x < 0.0 {
        if y < 0.0 { r[0] } else { r[3] }
    } else if y < 0.0 {
        r[1]
    } else {
        r[2]
    }
}

fn sdf(x: f32, y: f32, r: f32) -> f32 {
    if r == 0.0 {
        x.max(y)
    } else {
        x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - r
    }
}

fn round_distance(x: f32, y: f32, b: Rect, corners: [f32; 4]) -> f32 {
    let dx = x - b[0] - b[2] * 0.5;
    let dy = y - b[1] - b[3] * 0.5;
    let r = radius(dx, dy, corners);
    sdf(dx.abs() - b[2] * 0.5 + r, dy.abs() - b[3] * 0.5 + r, r)
}

fn over(below: Color, above: Color) -> Color {
    let a = above[3] + below[3] * (1.0 - above[3]);
    if a == 0.0 {
        return [0.0; 4];
    }
    let mut color =
        std::array::from_fn(|i| (above[i] * above[3] + below[i] * below[3] * (1.0 - above[3])) / a);
    color[3] = a;
    color
}

fn linear(v: f32) -> f32 {
    if v < 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb(v: f32) -> f32 {
    if v < 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn oklab(c: Color) -> Color {
    let l = (0.41222147 * c[0] + 0.53633255 * c[1] + 0.051445995 * c[2]).cbrt();
    let m = (0.2119035 * c[0] + 0.6806995 * c[1] + 0.10739696 * c[2]).cbrt();
    let s = (0.08830246 * c[0] + 0.28171885 * c[1] + 0.6299787 * c[2]).cbrt();
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
        c[3],
    ]
}

fn from_oklab(c: Color) -> Color {
    let l = (c[0] + 0.39633778 * c[1] + 0.21580376 * c[2]).powi(3);
    let m = (c[0] - 0.105561346 * c[1] - 0.06385417 * c[2]).powi(3);
    let s = (c[0] - 0.08948418 * c[1] - 1.2914855 * c[2]).powi(3);
    [
        4.0767417 * l - 3.3077116 * m + 0.23096994 * s,
        -1.268438 * l + 2.6097574 * m - 0.3413194 * s,
        -0.0041960863 * l - 0.7034186 * m + 1.7076147 * s,
        c[3],
    ]
}

struct Paint {
    background: Background,
    bounds: Rect,
    solid: Color,
    stops: [Color; 2],
    gradient_axis: [f32; 3],
}

impl Paint {
    fn new(background: Background, bounds: Rect) -> Self {
        // Gradient direction and length are constant across every pixel of the quad.
        let gradient_axis = if matches!(background.tag, BackgroundTag::LinearGradient) {
            let [_, _, width, height] = bounds;
            let angle = (background.gradient_angle_or_pattern_height % 360.0 - 90.0).to_radians();
            let (mut dy, mut dx) = angle.sin_cos();
            if width > height {
                dy *= height / width;
            } else {
                dx *= width / height;
            }
            [dx, dy, dx.hypot(dy)]
        } else {
            [0.0; 3]
        };
        let stops = background.colors.map(|stop| {
            let mut c = rgba(stop.color);
            match background.color_space {
                ColorSpace::Srgb => {
                    for v in &mut c[..3] {
                        *v = srgb(*v)
                    }
                }
                ColorSpace::Oklab => c = oklab(c),
            }
            c
        });
        Self {
            background,
            bounds,
            solid: rgba(background.solid),
            stops,
            gradient_axis,
        }
    }

    fn color(&self, x: f32, y: f32) -> Color {
        let b = self.background;
        let [left, top, width, height] = self.bounds;
        match b.tag {
            BackgroundTag::Solid => self.solid,
            BackgroundTag::PatternSlash => {
                let width = b.gradient_angle_or_pattern_height / 65535.0 / 255.0;
                let interval = (b.gradient_angle_or_pattern_height % 65535.0) / 255.0;
                let period = (width + interval) * FRAC_1_SQRT_2;
                let pattern = ((x - left + y - top) * FRAC_1_SQRT_2) % period;
                let distance = pattern.min(period - pattern) - width * FRAC_1_SQRT_2 * 0.5;
                let mut color = self.solid;
                color[3] *= (0.5 - distance).clamp(0.0, 1.0);
                color
            }
            BackgroundTag::LinearGradient => {
                let [dx, dy, length] = self.gradient_axis;
                let mut t =
                    ((x - left - width * 0.5) * dx + (y - top - height * 0.5) * dy) / length;
                t = if dx.abs() > dy.abs() {
                    (t + width * 0.5) / width
                } else {
                    (t + height * 0.5) / height
                };
                t = ((t - b.colors[0].percentage)
                    / (b.colors[1].percentage - b.colors[0].percentage))
                    .clamp(0.0, 1.0);
                let mut color = mix(self.stops[0], self.stops[1], t);
                match b.color_space {
                    ColorSpace::Srgb => {
                        for v in &mut color[..3] {
                            *v = linear(*v)
                        }
                    }
                    ColorSpace::Oklab => color = from_oklab(color),
                }
                color
            }
        }
    }
}

/// Rows `top..bottom` of the window; `pixels` holds only those rows. Primitives
/// outside them are clipped, so bands of one frame can be painted in parallel.
pub(super) struct Frame<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
    pub top: usize,
    pub bottom: usize,
}

impl Frame<'_> {
    fn covered_pixels(
        &self,
        bounds: Rect,
        mask: Rect,
    ) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let x0 = (bounds[0].max(mask[0]) - 0.5).ceil().max(0.0) as usize;
        let y0 = (bounds[1].max(mask[1]) - 0.5).ceil().max(0.0) as usize;
        let x1 = ((bounds[0] + bounds[2]).min(mask[0] + mask[2]) - 0.5)
            .ceil()
            .max(0.0) as usize;
        let y1 = ((bounds[1] + bounds[3]).min(mask[1] + mask[3]) - 0.5)
            .ceil()
            .max(0.0) as usize;
        (x0..x1.min(self.width), y0.max(self.top)..y1.min(self.bottom))
    }

    /// Shade only covered pixel centers. Storage is native premultiplied ARGB8888.
    fn shade(&mut self, bounds: Rect, mask: Rect, mut color: impl FnMut(f32, f32) -> Color) {
        let (columns, rows) = self.covered_pixels(bounds, mask);
        for y in rows {
            for x in columns.clone() {
                let c = color(x as f32 + 0.5, y as f32 + 0.5);
                let a = c[3].clamp(0.0, 1.0);
                if a == 0.0 {
                    continue;
                }
                let index = (y - self.top) * self.width + x;
                let old = self.pixels[index];
                let channel = |i: usize, shift: u32| {
                    round_byte(c[i].clamp(0.0, 1.0) * a * 255.0 + ((old >> shift) & 255) as f32 * (1.0 - a))
                        .min(255)
                };
                let alpha = round_byte(a * 255.0 + (old >> 24) as f32 * (1.0 - a));
                self.pixels[index] =
                    alpha << 24 | channel(0, 16) << 16 | channel(1, 8) << 8 | channel(2, 0);
            }
        }
    }

    pub fn quad(&mut self, q: &Quad) {
        let b = rect(q.bounds);
        let corners = radii(q.corner_radii);
        let border_color = rgba(q.border_color);
        let widths = [
            q.border_widths.top.0,
            q.border_widths.right.0,
            q.border_widths.bottom.0,
            q.border_widths.left.0,
        ];
        let mask = rect(q.content_mask.bounds);
        // Square opaque fills need blending only when a sampled center lands on
        // an edge. Test the outermost covered centers before filling whole rows.
        if matches!(q.background.tag, BackgroundTag::Solid)
            && q.background.solid.a == 1.0
            && corners == [0.0; 4]
            && widths == [0.0; 4]
        {
            let (columns, rows) = self.covered_pixels(b, mask);
            if columns.is_empty() || rows.is_empty() {
                return;
            }
            let inside = |pixel: usize, origin: f32, extent: f32| {
                let half = extent * 0.5;
                let distance = (pixel as f32 + 0.5 - origin - half).abs() - half;
                distance - 0.5 < -0.5
            };
            if inside(columns.start, b[0], b[2])
                && inside(columns.end - 1, b[0], b[2])
                && inside(rows.start, b[1], b[3])
                && inside(rows.end - 1, b[1], b[3])
            {
                let [r, g, b, _] = rgba(q.background.solid)
                    .map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u32);
                let pixel = 0xff000000 | r << 16 | g << 8 | b;
                for y in rows {
                    let row = (y - self.top) * self.width;
                    self.pixels[row + columns.start..row + columns.end].fill(pixel);
                }
                return;
            }
        }
        let paint = Paint::new(q.background, b);
        let sample = |x: f32, y: f32| {
            let background = paint.color(x, y);
            let cx = x - b[0] - b[2] * 0.5;
            let cy = y - b[1] - b[3] * 0.5;
            let r = radius(cx, cy, corners);
            let bx = if cx < 0.0 { widths[3] } else { widths[1] };
            let by = if cy < 0.0 { widths[0] } else { widths[2] };
            let bx = if bx == 0.0 { -0.5 } else { bx };
            let by = if by == 0.0 { -0.5 } else { by };
            let px = cx.abs() - b[2] * 0.5;
            let py = cy.abs() - b[3] * 0.5;
            let rx = px + r;
            let ry = py + r;
            let sx = px + bx;
            let sy = py + by;
            if sx < -0.5 && sy < -0.5 && !(rx >= 0.0 && ry >= 0.0) {
                return background;
            }
            let outer = sdf(rx, ry, r);
            let inner = if rx <= 0.0 || ry <= 0.0 {
                -sx.max(sy)
            } else if sx > 0.0 || sy > 0.0 {
                -1.0
            } else if bx == by {
                -(outer + bx)
            } else {
                let ex = (r - bx).max(0.0);
                let ey = (r - by).max(0.0);
                ((rx / ex).hypot(ry / ey) - 1.0) * (ex + ey) * -0.5
            };
            let mut color = background;
            if inner.max(outer) < 0.5 {
                let mut border = border_color;
                if q.border_style == BorderStyle::Dashed {
                    border[3] *= dash_coverage(x - b[0], y - b[1], b[2], b[3], corners, widths);
                }
                color = mix(
                    background,
                    over(background, border),
                    (0.5 - inner).clamp(0.0, 1.0),
                );
            }
            color[3] *= (0.5 - outer).clamp(0.0, 1.0);
            color
        };
        // A border around the canvas can enclose millions of transparent pixels.
        // Keep a pixel of antialiasing and shade only the four disjoint edges.
        if matches!(q.background.tag, BackgroundTag::Solid) && paint.solid[3] == 0. {
            let edge = widths.into_iter().chain(corners).fold(0., f32::max).ceil() + 1.;
            // Split on pixel boundaries so fractional origins never double-paint a seam.
            let x = (b[0] - 0.5).ceil();
            let y = (b[1] - 0.5).ceil();
            let w = (b[0] + b[2] - 0.5).ceil() - x;
            let h = (b[1] + b[3] - 0.5).ceil() - y;
            if w > 2. * edge && h > 2. * edge {
                self.shade([x, y, w, edge], mask, sample);
                self.shade([x, y + h - edge, w, edge], mask, sample);
                self.shade([x, y + edge, edge, h - 2. * edge], mask, sample);
                self.shade([x + w - edge, y + edge, edge, h - 2. * edge], mask, sample);
                return;
            }
        }
        self.shade(b, mask, sample);
    }

    pub fn shadow(&mut self, shadow: &Shadow) {
        let b = rect(shadow.bounds);
        let sigma = shadow.blur_radius.0;
        let corners = radii(shadow.corner_radii);
        let color = rgba(shadow.color);
        let margin = 3.0 * sigma;
        let bounds = [
            b[0] - margin,
            b[1] - margin,
            b[2] + 2.0 * margin,
            b[3] + 2.0 * margin,
        ];
        let mask = rect(shadow.content_mask.bounds);
        if sigma > 0.0 {
            self.blur_shadow_rows(bounds, mask, b, corners, color, sigma);
            return;
        }
        self.shade(bounds, mask, |x, y| {
            let mut pixel = color;
            pixel[3] *= (0.5 - round_distance(x, y, b, corners)).clamp(0.0, 1.0);
            pixel
        });
    }

    fn blur_shadow_rows(
        &mut self,
        bounds: Rect,
        mask: Rect,
        b: Rect,
        corners: [f32; 4],
        color: Color,
        sigma: f32,
    ) {
        let half_width = b[2] * 0.5;
        let half_height = b[3] * 0.5;
        let margin = 3.0 * sigma;
        let normalizer = (2.0 * PI).sqrt() * sigma;
        let horizontal_blur = |cx: f32, span: f32| {
            0.5 * (erf((cx + span) * FRAC_1_SQRT_2 / sigma)
                - erf((cx - span) * FRAC_1_SQRT_2 / sigma))
        };

        // Away from the rounded corners, each horizontal Gaussian integral
        // has the same span for every row and every integration sample.
        let (columns, rows) = self.covered_pixels(bounds, mask);
        if columns.is_empty() || rows.is_empty() {
            return;
        }
        let full_width_blur: Vec<_> = columns.clone().map(|x| {
            horizontal_blur(x as f32 + 0.5 - b[0] - half_width, half_width)
        }).collect();

        let mut current_row = f32::NAN;
        let mut step = 0.0;
        let mut weights = [0.0; 4];
        let mut spans = [[0.0; 4]; 2];
        self.shade(bounds, mask, |x, y| {
            if current_row != y {
                current_row = y;
                let cy = y - b[1] - half_height;
                let low = cy - half_height;
                let high = cy + half_height;
                let start = (-margin).clamp(low, high);
                let end = margin.clamp(low, high);
                step = (end - start) * 0.25;
                let corner_radii = [radius(-1.0, cy, corners), radius(1.0, cy, corners)];
                for i in 0..4 {
                    let sample_y = start + step * (i as f32 + 0.5);
                    weights[i] = (-sample_y * sample_y / (2.0 * sigma * sigma)).exp();
                    for (side, r) in corner_radii.into_iter().enumerate() {
                        let delta = (half_height - r - (cy - sample_y).abs()).min(0.0);
                        spans[side][i] = half_width - r + (r * r - delta * delta).max(0.0).sqrt();
                    }
                }
            }

            let cx = x - b[0] - half_width;
            let column = x as usize - columns.start;
            let side = usize::from(cx >= 0.0);
            let mut alpha = 0.0;
            for (span, weight) in spans[side].into_iter().zip(weights) {
                let blur = if span == half_width {
                    full_width_blur[column]
                } else {
                    horizontal_blur(cx, span)
                };
                alpha += blur * weight / normalizer * step;
            }
            let mut pixel = color;
            pixel[3] *= alpha;
            pixel
        });
    }

    pub fn underline(&mut self, line: &Underline) {
        let b = rect(line.bounds);
        let color = rgba(line.color);
        self.shade(b, rect(line.content_mask.bounds), |x, y| {
            let mut c = color;
            let alpha = if line.wavy & 255 == 0 {
                1.0
            } else {
                let sx = (x - b[0]) / b[3];
                let sy = (y - b[1]) / b[3] - 0.5;
                let frequency = PI * 2.0 * line.thickness.0 / b[3];
                let amplitude = line.thickness.0 * 0.8 / b[3];
                let sine = (sx * frequency).sin() * amplitude;
                let derivative = (sx * frequency).cos() * amplitude * frequency;
                let distance = (sy - sine) / (1.0 + derivative * derivative).sqrt() * b[3];
                (0.5 - (distance.abs() - line.thickness.0 * 0.5)).clamp(0.0, 1.0)
            };
            c[3] *= alpha * color[3];
            c
        });
    }

    pub fn poly_sprite(&mut self, sprite: &PolychromeSprite, texture: &Texture) {
        let b = rect(sprite.bounds);
        let corners = radii(sprite.corner_radii);
        let mask = rect(sprite.content_mask.bounds);
        if texture.opaque
            && sprite.opacity == 1.0
            && !sprite.grayscale
            && corners == [0.0; 4]
            && b[0].fract() == 0.0
            && b[1].fract() == 0.0
            && b[2] == texture.width as f32
            && b[3] == texture.height as f32
        {
            // At 1:1, the destination centers fall exactly on source pixels.
            let (columns, rows) = self.covered_pixels(b, mask);
            if !columns.is_empty() {
                let source_x = (columns.start as f32 - b[0]) as usize;
                let source_width = columns.len() * 4;
                for y in rows {
                    let source_y = (y as f32 - b[1]) as usize;
                    let source = (source_y * texture.width + source_x) * 4;
                    let destination = (y - self.top) * self.width + columns.start;
                    let pixels = &mut self.pixels[destination..destination + columns.len()];
                    let bytes = &texture.bytes[source..source + source_width];
                    for (pixel, bytes) in pixels.iter_mut().zip(bytes.chunks_exact(4)) {
                        *pixel = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    }
                }
            }
            return;
        }
        let sample = |x: f32, y: f32| {
            let mut color = texture.sample(
                (x - b[0]) / b[2] * texture.width as f32,
                (y - b[1]) / b[3] * texture.height as f32,
            );
            if sprite.grayscale {
                let gray = color[0] * 0.2126 + color[1] * 0.7152 + color[2] * 0.0722;
                color[..3].fill(gray);
            }
            color[3] *= sprite.opacity * (0.5 - round_distance(x, y, b, corners)).clamp(0.0, 1.0);
            color
        };
        if !texture.opaque || sprite.opacity != 1.0 || sprite.grayscale || b[2] < 32. {
            self.shade(b, mask, sample);
            return;
        }

        // Only the perimeter needs coverage and blending. Reuse horizontal
        // bilinear coordinates across all interior rows of this band.
        let (columns, rows) = self.covered_pixels(b, mask);
        if columns.is_empty() || rows.is_empty() {
            return;
        }
        let axis = |i: usize, origin: f32, extent: f32, len: usize| {
            let v = ((i as f32 + 0.5 - origin) / extent * len as f32 - 0.5)
                .clamp(0., (len - 1) as f32);
            (v as usize, (v as usize + 1).min(len - 1), v.fract())
        };
        let taps: Vec<_> = columns.clone().map(|x| axis(x, b[0], b[2], texture.width)).collect();
        let radius = corners.into_iter().fold(0., f32::max);
        for y in rows {
            let dy = (y as f32 - b[1]).min(b[1] + b[3] - y as f32 - 1.);
            let inset = if dy < 0. { b[2] } else if dy < radius { radius } else { 0. };
            let left = columns.start.max((b[0] + inset).ceil() as usize);
            let right = columns.end.min((b[0] + b[2] - inset).floor() as usize);
            let row = |start: usize, end: usize| [start as f32, y as f32, (end - start) as f32, 1.];
            if left >= right {
                self.shade(b, row(columns.start, columns.end), sample);
                continue;
            }
            if left > columns.start {
                self.shade(b, row(columns.start, left), sample);
            }
            if right < columns.end {
                self.shade(b, row(right, columns.end), sample);
            }
            let (y0, y1, ty) = axis(y, b[1], b[3], texture.height);
            let read = |x: usize, y: usize| {
                let i = (y * texture.width + x) * 4;
                let p = &texture.bytes[i..i + 4];
                [p[0] as f32 / 255., p[1] as f32 / 255., p[2] as f32 / 255., 1.]
            };
            let offset = (y - self.top) * self.width;
            let pixels = &mut self.pixels[offset + left..offset + right];
            for (out, &(x0, x1, tx)) in pixels.iter_mut().zip(&taps[left - columns.start..]) {
                let color = mix(
                    mix(read(x0, y0), read(x1, y0), tx),
                    mix(read(x0, y1), read(x1, y1), tx),
                    ty,
                );
                let byte = |v: f32| round_byte(v * 255.);
                *out = 0xff000000 | byte(color[2]) << 16 | byte(color[1]) << 8 | byte(color[0]);
            }
        }
    }

    pub fn mono_sprite(
        &mut self,
        sprite: &MonochromeSprite,
        texture: &Texture,
        correction: &GlyphCorrection,
    ) {
        let b = rect(sprite.bounds);
        let m = sprite.transformation.rotation_scale;
        let t = sprite.transformation.translation;
        let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
        if det == 0.0 {
            return;
        }
        let mut edges = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for x in [b[0], b[0] + b[2]] {
            for y in [b[1], b[1] + b[3]] {
                let tx = m[0][0] * x + m[0][1] * y + t[0];
                let ty = m[1][0] * x + m[1][1] * y + t[1];
                edges[0] = edges[0].min(tx);
                edges[1] = edges[1].min(ty);
                edges[2] = edges[2].max(tx);
                edges[3] = edges[3].max(ty);
            }
        }
        let color = rgba(sprite.color);
        self.shade(
            [edges[0], edges[1], edges[2] - edges[0], edges[3] - edges[1]],
            rect(sprite.content_mask.bounds),
            |x, y| {
                let dx = x - t[0];
                let dy = y - t[1];
                let sx = (m[1][1] * dx - m[0][1] * dy) / det;
                let sy = (-m[1][0] * dx + m[0][0] * dy) / det;
                if sx < b[0] || sy < b[1] || sx >= b[0] + b[2] || sy >= b[1] + b[3] {
                    return [0.0; 4];
                }
                let coverage = texture.sample(
                    (sx - b[0]) / b[2] * texture.width as f32,
                    (sy - b[1]) / b[3] * texture.height as f32,
                )[3];
                let mut c = color;
                c[3] *= correction.alpha(coverage, color);
                c
            },
        );
    }

    pub fn path(&mut self, path: &Path<ScaledPixels>) {
        let b = rect(path.bounds);
        let mask = rect(path.content_mask.bounds);
        let left = b[0].max(mask[0]).floor().max(0.0) as usize;
        let top = (b[1].max(mask[1]).floor().max(0.0) as usize).max(self.top);
        let right = (b[0] + b[2]).min(mask[0] + mask[2]).ceil().max(0.0) as usize;
        let bottom = (b[1] + b[3]).min(mask[1] + mask[3]).ceil().max(0.0) as usize;
        let right = right.min(self.width);
        let bottom = bottom.min(self.bottom);
        if right <= left || bottom <= top {
            return;
        }
        let width = right - left;
        // Resolve coverage after all triangles. Blending resolved triangles
        // separately would leave a translucent seam along shared edges.
        let mut coverage = vec![[0.0_f32; 4]; width * (bottom - top)];
        let paint = Paint::new(path.color, b);
        const SAMPLES: [(f32, f32); 4] = [
            (0.375, 0.125),
            (0.875, 0.375),
            (0.125, 0.625),
            (0.625, 0.875),
        ];
        for vertices in path.vertices.chunks_exact(3) {
            let mut xy: [(f32, f32); 3] =
                std::array::from_fn(|i| (vertices[i].xy_position.x.0, vertices[i].xy_position.y.0));
            let mut st: [(f32, f32); 3] =
                std::array::from_fn(|i| (vertices[i].st_position.x, vertices[i].st_position.y));
            let mut area = edge(xy[0], xy[1], xy[2]);
            if area == 0.0 {
                continue;
            }
            if area < 0.0 {
                xy.swap(1, 2);
                st.swap(1, 2);
                area = -area;
            }
            let ds_dx = ((st[1].0 - st[0].0) * (xy[2].1 - xy[0].1)
                - (st[2].0 - st[0].0) * (xy[1].1 - xy[0].1))
                / area;
            let ds_dy = ((xy[1].0 - xy[0].0) * (st[2].0 - st[0].0)
                - (xy[2].0 - xy[0].0) * (st[1].0 - st[0].0))
                / area;
            let dt_dx = ((st[1].1 - st[0].1) * (xy[2].1 - xy[0].1)
                - (st[2].1 - st[0].1) * (xy[1].1 - xy[0].1))
                / area;
            let dt_dy = ((xy[1].0 - xy[0].0) * (st[2].1 - st[0].1)
                - (xy[2].0 - xy[0].0) * (st[1].1 - st[0].1))
                / area;
            let x0 = (xy
                .iter()
                .map(|p| p.0)
                .fold(f32::INFINITY, f32::min)
                .floor()
                .max(0.0) as usize)
                .max(left);
            let y0 = (xy
                .iter()
                .map(|p| p.1)
                .fold(f32::INFINITY, f32::min)
                .floor()
                .max(0.0) as usize)
                .max(top);
            let x1 = (xy
                .iter()
                .map(|p| p.0)
                .fold(f32::NEG_INFINITY, f32::max)
                .ceil()
                .max(0.0) as usize)
                .min(right);
            let y1 = (xy
                .iter()
                .map(|p| p.1)
                .fold(f32::NEG_INFINITY, f32::max)
                .ceil()
                .max(0.0) as usize)
                .min(bottom);
            let inclusive = [(xy[1], xy[2]), (xy[2], xy[0]), (xy[0], xy[1])]
                .map(|(a, b)| b.1 < a.1 || (b.1 == a.1 && b.0 > a.0));
            for y in y0..y1 {
                for x in x0..x1 {
                    let color_alpha = paint.color(x as f32 + 0.5, y as f32 + 0.5)[3];
                    for (sample, (ox, oy)) in SAMPLES.into_iter().enumerate() {
                        let p = (x as f32 + ox, y as f32 + oy);
                        if p.0 < mask[0]
                            || p.1 < mask[1]
                            || p.0 >= mask[0] + mask[2]
                            || p.1 >= mask[1] + mask[3]
                        {
                            continue;
                        }
                        let edges = [
                            edge(xy[1], xy[2], p),
                            edge(xy[2], xy[0], p),
                            edge(xy[0], xy[1], p),
                        ];
                        if edges
                            .iter()
                            .zip(inclusive)
                            .any(|(&e, inclusive)| e < 0.0 || (e == 0.0 && !inclusive))
                        {
                            continue;
                        }
                        let weights = edges.map(|e| e / area);
                        let s = st[0].0 * weights[0] + st[1].0 * weights[1] + st[2].0 * weights[2];
                        let t = st[0].1 * weights[0] + st[1].1 * weights[1] + st[2].1 * weights[2];
                        let alpha = if ds_dx.hypot(ds_dy) < 0.001 {
                            1.0
                        } else {
                            (0.5 - (s * s - t)
                                / (2.0 * s * ds_dx - dt_dx).hypot(2.0 * s * ds_dy - dt_dy))
                            .clamp(0.0, 1.0)
                        } * color_alpha;
                        let value = &mut coverage[(y - top) * width + x - left][sample];
                        *value = alpha + *value * (1.0 - alpha);
                    }
                }
            }
        }
        self.shade(
            [left as f32, top as f32, width as f32, (bottom - top) as f32],
            mask,
            |x, y| {
                let mut color = paint.color(x, y);
                color[3] = coverage[(y as usize - top) * width + x as usize - left]
                    .iter()
                    .sum::<f32>()
                    * 0.25;
                color
            },
        );
    }
}

fn edge(a: (f32, f32), b: (f32, f32), p: (f32, f32)) -> f32 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

fn erf(v: f32) -> f32 {
    let a = v.abs();
    let r = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    v.signum() * (1.0 - 1.0 / r.powi(4))
}

fn dash_coverage(x: f32, y: f32, width: f32, height: f32, r: [f32; 4], w: [f32; 4]) -> f32 {
    let cx = x - width * 0.5;
    let cy = y - height * 0.5;
    let radius = radius(cx, cy, r);
    let rx = cx.abs() - width * 0.5 + radius;
    let ry = cy.abs() - height * 0.5 + radius;
    let unrounded = r.iter().all(|&r| r == 0.0);
    let (t, mut total, velocity) = if unrounded {
        let horizontal = rx < ry;
        let velocity = 1.0
            / (3.0
                * if horizontal {
                    w[0].max(w[2])
                } else {
                    w[1].max(w[3])
                });
        (
            if horizontal { x } else { y } * velocity,
            if horizontal { width } else { height } * velocity,
            velocity,
        )
    } else {
        let v = w.map(|w| if w > 0.0 { 1.0 / (3.0 * w) } else { 0.0 });
        let cv = |a: f32, b: f32| {
            if a == 0.0 {
                b
            } else if b == 0.0 {
                a
            } else {
                a.min(b)
            }
        };
        let corner = [
            cv(v[0], v[3]),
            cv(v[0], v[1]),
            cv(v[2], v[1]),
            cv(v[2], v[3]),
        ];
        let tr = (width - r[0] - r[1]) * v[0];
        let right = tr + r[1] * FRAC_PI_2 * corner[1];
        let br = right + (height - r[1] - r[2]) * v[1];
        let bottom = br + r[2] * FRAC_PI_2 * corner[2];
        let bl = bottom + (width - r[2] - r[3]) * v[2];
        let left = bl + r[3] * FRAC_PI_2 * corner[3];
        let tl = left + (height - r[3] - r[0]) * v[3];
        let total = tl + r[0] * FRAC_PI_2 * corner[0];
        let (t, velocity) = if rx >= 0.0 && ry >= 0.0 {
            let ct = ry.atan2(rx) * radius;
            if cx >= 0.0 {
                if cy < 0.0 {
                    (right - ct * corner[1], corner[1])
                } else {
                    (br + ct * corner[2], corner[2])
                }
            } else if cy >= 0.0 {
                (left - ct * corner[3], corner[3])
            } else {
                (tl + ct * corner[0], corner[0])
            }
        } else if rx < ry {
            if cy < 0.0 {
                ((x - r[0]) * v[0], v[0])
            } else {
                (bl - (x - r[3]) * v[2], v[2])
            }
        } else if cx < 0.0 {
            (tl - (y - r[0]) * v[3], v[3])
        } else {
            (right + (y - r[1]) * v[1], v[1])
        };
        (t, total, velocity)
    };
    let length = 2.0 / 3.0;
    if unrounded {
        total -= length
    }
    let period = if total >= 1.0 {
        total / total.floor()
    } else if unrounded && total > length {
        total
    } else {
        return 1.0;
    };
    let centered = (t + period * 0.5 - length * 0.5) % period - period * 0.5;
    (0.5 - (centered.abs() - length * 0.5) / velocity).clamp(0.0, 1.0)
}

pub(super) struct GlyphCorrection {
    ratios: [f32; 4],
    contrast: f32,
}

impl GlyphCorrection {
    pub fn from_env() -> Self {
        let gamma = std::env::var("ZED_FONTS_GAMMA")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.8_f32)
            .clamp(1.0, 2.2);
        let contrast = std::env::var("ZED_FONTS_GRAYSCALE_ENHANCED_CONTRAST")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0_f32)
            .max(0.0);
        Self {
            ratios: Self::get_gamma_ratios(gamma),
            contrast,
        }
    }

    fn alpha(&self, sample: f32, color: Color) -> f32 {
        let brightness = color[0] * 0.30 + color[1] * 0.59 + color[2] * 0.11;
        let k = self.contrast * (4.0 * (0.75 - brightness)).clamp(0.0, 1.0);
        let a = sample * (k + 1.0) / (sample * k + 1.0);
        let g = self.ratios;
        a + a * (1.0 - a) * ((g[0] * brightness + g[1]) * a + g[2] * brightness + g[3])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AtlasTextureId, AtlasTextureKind, AtlasTile, ContentMask, DevicePixels, Edges, TileId,
        point, px, size,
    };

    fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<ScaledPixels> {
        Bounds::new(
            point(ScaledPixels(x), ScaledPixels(y)),
            size(ScaledPixels(w), ScaledPixels(h)),
        )
    }

    #[test]
    fn prepared_gradient_axis_matches_per_pixel_geometry() {
        // Keep the original per-pixel equations independent of the prepared axis.
        fn reference(paint: &Paint, x: f32, y: f32) -> Color {
            let b = paint.background;
            let [left, top, width, height] = paint.bounds;
            let angle = (b.gradient_angle_or_pattern_height % 360.0 - 90.0).to_radians();
            let (mut dy, mut dx) = angle.sin_cos();
            if width > height {
                dy *= height / width;
            } else {
                dx *= width / height;
            }
            let mut t =
                ((x - left - width * 0.5) * dx + (y - top - height * 0.5) * dy) / dx.hypot(dy);
            t = if dx.abs() > dy.abs() {
                (t + width * 0.5) / width
            } else {
                (t + height * 0.5) / height
            };
            t = ((t - b.colors[0].percentage) / (b.colors[1].percentage - b.colors[0].percentage))
                .clamp(0.0, 1.0);
            let mut color = mix(paint.stops[0], paint.stops[1], t);
            match b.color_space {
                ColorSpace::Srgb => {
                    for channel in &mut color[..3] {
                        *channel = linear(*channel);
                    }
                }
                ColorSpace::Oklab => color = from_oklab(color),
            }
            color
        }

        for color_space in [ColorSpace::Srgb, ColorSpace::Oklab] {
            for bounds in [
                [7.25, -3.75, 100.5, 20.25],
                [-20., 13.3, 20., 100.],
                [0., 0., 47., 47.],
            ] {
                for angle in [-720., -30., 0., 45., 90., 135., 180., 270., 360., 450.] {
                    let mut background = crate::linear_gradient(
                        angle,
                        crate::linear_color_stop(crate::hsla(0.1, 0.7, 0.3, 0.2), 0.17),
                        crate::linear_color_stop(crate::hsla(0.7, 0.4, 0.8, 0.9), 0.83),
                    );
                    background.color_space = color_space;
                    let paint = Paint::new(background, bounds);
                    for x in [-0.5, 0., 0.5, 20., 99.5] {
                        for y in [-0.5, 0., 0.5, 20., 99.5] {
                            let (x, y) = (bounds[0] + x, bounds[1] + y);
                            assert_eq!(
                                paint.color(x, y),
                                reference(&paint, x, y),
                                "angle={angle}, bounds={bounds:?}, sample=({x}, {y})",
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn translucent_quads_keep_premultiplied_color_and_clip() {
        let mut pixels = vec![0; 16];
        let mut frame = Frame {
            pixels: &mut pixels,
            width: 4,
            top: 0,
            bottom: 4,
        };
        let mut quad = Quad {
            bounds: bounds(0., 0., 4., 4.),
            content_mask: ContentMask {
                bounds: bounds(1., 1., 2., 2.),
            },
            background: crate::hsla(2. / 3., 1., 0.5, 0.5).into(),
            ..Default::default()
        };
        frame.quad(&quad);
        quad.background = crate::hsla(0., 1., 0.5, 0.5).into();
        frame.quad(&quad);
        assert_eq!(
            pixels,
            vec![
                0, 0, 0, 0, 0, 0xc0800040, 0xc0800040, 0, 0, 0xc0800040, 0xc0800040, 0, 0, 0, 0, 0
            ]
        );
    }

    #[test]
    fn image_pixels_keep_bgra_order_and_native_resolution() {
        let texture = Texture {
            width: 2,
            height: 2,
            kind: AtlasTextureKind::Polychrome,
            opaque: true,
            bytes: vec![
                180, 130, 80, 255, 0, 0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 255,
            ],
        };
        let mut pixels = vec![0; 4];
        let mut frame = Frame {
            pixels: &mut pixels,
            width: 2,
            top: 0,
            bottom: 2,
        };
        let sprite = PolychromeSprite {
            order: 0,
            pad: 0,
            grayscale: false,
            opacity: 1.,
            bounds: bounds(0., 0., 2., 2.),
            content_mask: ContentMask {
                bounds: bounds(0., 0., 2., 2.),
            },
            corner_radii: Default::default(),
            tile: AtlasTile {
                texture_id: AtlasTextureId {
                    index: 0,
                    kind: AtlasTextureKind::Polychrome,
                },
                tile_id: TileId(0),
                padding: 0,
                bounds: Bounds::new(Default::default(), size(DevicePixels(2), DevicePixels(2))),
            },
        };
        frame.poly_sprite(&sprite, &texture);
        assert_eq!(pixels, vec![0xff5082b4, 0xffff0000, 0xff00ff00, 0xff0000ff]);

        let mut sprite = sprite;
        sprite.bounds = bounds(-3.25, 0.25, 41.5, 23.75);
        sprite.content_mask.bounds = bounds(2., 1., 36., 24.);
        sprite.corner_radii = sprite.corner_radii.map(|_| ScaledPixels(4.));
        let mut texture = texture;
        let paint = |texture: &Texture| {
            let mut pixels = vec![0xff604020; 40 * 25];
            Frame { pixels: &mut pixels, width: 40, top: 0, bottom: 25 }
                .poly_sprite(&sprite, texture);
            pixels
        };
        let scaled = paint(&texture);
        texture.opaque = false;
        assert_eq!(scaled, paint(&texture));
    }

    #[test]
    fn cached_shadow_rows_match_per_pixel_integration() {
        for corners in [[0.; 4], [3.; 4], [1., 4., 2., 3.]] {
            for sigma in [0.5, 2., 6.] {
                let b = [-2.25, 1.5, 17.5, 12.25];
                let mask = [0.5, 0.25, 24., 22.];
                let color = rgba(crate::hsla(0.7, 0.6, 0.3, 0.65));
                let margin = 3. * sigma;
                let shadow_bounds = [b[0] - margin, b[1] - margin,
                    b[2] + 2. * margin, b[3] + 2. * margin];
                let mut expected = vec![0xff171719; 32 * 24];
                Frame { pixels: &mut expected, width: 32, top: 0, bottom: 24 }
                    .shade(shadow_bounds, mask, |x, y| {
                        let cx = x - b[0] - b[2] * 0.5;
                        let cy = y - b[1] - b[3] * 0.5;
                        let r = radius(cx, cy, corners);
                        let low = cy - b[3] * 0.5;
                        let high = cy + b[3] * 0.5;
                        let start = (-margin).clamp(low, high);
                        let end = margin.clamp(low, high);
                        let step = (end - start) * 0.25;
                        let mut alpha = 0.;
                        for i in 0..4 {
                            let sample_y = start + step * (i as f32 + 0.5);
                            let delta = (b[3] * 0.5 - r - (cy - sample_y).abs()).min(0.);
                            let curved = b[2] * 0.5 - r + (r * r - delta * delta).max(0.).sqrt();
                            let blur = 0.5 * (erf((cx + curved) * FRAC_1_SQRT_2 / sigma)
                                - erf((cx - curved) * FRAC_1_SQRT_2 / sigma));
                            alpha += blur * (-sample_y * sample_y / (2. * sigma * sigma)).exp()
                                / ((2. * PI).sqrt() * sigma) * step;
                        }
                        let mut pixel = color;
                        pixel[3] *= alpha;
                        pixel
                    });
                let mut actual = vec![0xff171719; 32 * 24];
                Frame { pixels: &mut actual, width: 32, top: 0, bottom: 24 }
                    .blur_shadow_rows(shadow_bounds, mask, b, corners, color, sigma);
                assert_eq!(actual, expected, "sigma={sigma} corners={corners:?}");
            }
        }
    }

    #[test]
    fn adjacent_path_triangles_have_no_translucent_seam() {
        let mut path = Path::new(point(px(0.), px(0.)));
        path.line_to(point(px(6.), px(0.)));
        path.line_to(point(px(6.), px(6.)));
        path.line_to(point(px(0.), px(6.)));
        let mut path = path.scale(1.);
        path.color = crate::hsla(0., 1., 0.5, 0.5).into();
        path.content_mask = ContentMask {
            bounds: bounds(0., 0., 6., 6.),
        };
        let mut pixels = vec![0; 36];
        Frame {
            pixels: &mut pixels,
            width: 6,
            top: 0,
            bottom: 6,
        }
        .path(&path);
        assert_eq!(pixels, vec![0x80800000; 36]);
    }

    /// Painting a frame in bands must give the same pixels as one pass.
    #[test]
    fn bands_match_a_single_pass() {
        let (width, height) = (40, 30);
        let quad = Quad {
            bounds: bounds(3.5, 2.25, 30., 21.),
            content_mask: ContentMask {
                bounds: bounds(0., 0., 40., 30.),
            },
            corner_radii: Corners {
                top_left: ScaledPixels(5.),
                top_right: ScaledPixels(2.),
                bottom_left: ScaledPixels(0.),
                bottom_right: ScaledPixels(7.),
            },
            background: crate::hsla(0.6, 0.8, 0.4, 0.7).into(),
            border_widths: Edges::all(ScaledPixels(1.5)),
            border_color: crate::hsla(0.1, 1., 0.5, 1.),
            ..Default::default()
        };
        let solid = Quad {
            bounds: bounds(10., 7., 12., 9.),
            content_mask: quad.content_mask.clone(),
            background: crate::hsla(0.3, 1., 0.5, 1.).into(),
            ..Default::default()
        };
        let shadow = Shadow {
            order: 0,
            blur_radius: ScaledPixels(4.),
            bounds: bounds(8., 6., 20., 14.),
            corner_radii: Corners::all(ScaledPixels(3.)),
            content_mask: quad.content_mask.clone(),
            color: crate::hsla(0., 0., 0., 0.4),
        };
        let mut path = Path::new(point(px(2.), px(28.)));
        path.line_to(point(px(37.), px(4.)));
        path.line_to(point(px(30.), px(27.)));
        let mut path = path.scale(1.);
        path.color = crate::hsla(0.9, 1., 0.5, 0.6).into();
        path.content_mask = quad.content_mask.clone();
        let paint = |frame: &mut Frame| {
            frame.shadow(&shadow);
            frame.quad(&quad);
            frame.quad(&solid);
            frame.path(&path);
        };

        let mut whole = vec![0xff000000; width * height];
        paint(&mut Frame {
            pixels: &mut whole,
            width,
            top: 0,
            bottom: height,
        });
        for rows in [1, 4, 7, 13] {
            let mut banded = vec![0xff000000; width * height];
            for (index, band) in banded.chunks_mut(rows * width).enumerate() {
                let top = index * rows;
                paint(&mut Frame {
                    width,
                    top,
                    bottom: (top + rows).min(height),
                    pixels: band,
                });
            }
            assert_eq!(banded, whole, "bands of {rows} rows");
        }
    }

    #[test]
    fn rounded_corner_preserves_surface_transparency() {
        let r = ScaledPixels(4.);
        let quad = Quad {
            bounds: bounds(0., 0., 12., 12.),
            content_mask: ContentMask {
                bounds: bounds(0., 0., 12., 12.),
            },
            corner_radii: Corners {
                top_left: r,
                top_right: r,
                bottom_left: r,
                bottom_right: r,
            },
            background: crate::hsla(0., 0., 1., 1.).into(),
            ..Default::default()
        };
        let mut pixels = vec![0; 144];
        Frame {
            pixels: &mut pixels,
            width: 12,
            top: 0,
            bottom: 12,
        }
        .quad(&quad);
        assert_eq!(pixels[0], 0);
        assert_eq!(pixels[11], 0);
        assert_eq!(pixels[6 * 12 + 6], 0xffffffff);
        assert_eq!(pixels[2], pixels[9]);
    }
}

impl GlyphCorrection {
    fn get_gamma_ratios(gamma: f32) -> [f32; 4] {
        const GAMMA_INCORRECT_TARGET_RATIOS: [[f32; 4]; 13] = [
            [0.0000 / 4.0, 0.0000 / 4.0, 0.0000 / 4.0, 0.0000 / 4.0], // gamma = 1.0
            [0.0166 / 4.0, -0.0807 / 4.0, 0.2227 / 4.0, -0.0751 / 4.0], // gamma = 1.1
            [0.0350 / 4.0, -0.1760 / 4.0, 0.4325 / 4.0, -0.1370 / 4.0], // gamma = 1.2
            [0.0543 / 4.0, -0.2821 / 4.0, 0.6302 / 4.0, -0.1876 / 4.0], // gamma = 1.3
            [0.0739 / 4.0, -0.3963 / 4.0, 0.8167 / 4.0, -0.2287 / 4.0], // gamma = 1.4
            [0.0933 / 4.0, -0.5161 / 4.0, 0.9926 / 4.0, -0.2616 / 4.0], // gamma = 1.5
            [0.1121 / 4.0, -0.6395 / 4.0, 1.1588 / 4.0, -0.2877 / 4.0], // gamma = 1.6
            [0.1300 / 4.0, -0.7649 / 4.0, 1.3159 / 4.0, -0.3080 / 4.0], // gamma = 1.7
            [0.1469 / 4.0, -0.8911 / 4.0, 1.4644 / 4.0, -0.3234 / 4.0], // gamma = 1.8
            [0.1627 / 4.0, -1.0170 / 4.0, 1.6051 / 4.0, -0.3347 / 4.0], // gamma = 1.9
            [0.1773 / 4.0, -1.1420 / 4.0, 1.7385 / 4.0, -0.3426 / 4.0], // gamma = 2.0
            [0.1908 / 4.0, -1.2652 / 4.0, 1.8650 / 4.0, -0.3476 / 4.0], // gamma = 2.1
            [0.2031 / 4.0, -1.3864 / 4.0, 1.9851 / 4.0, -0.3501 / 4.0], // gamma = 2.2
        ];

        const NORM13: f32 = ((0x10000 as f64) / (255.0 * 255.0) * 4.0) as f32;
        const NORM24: f32 = ((0x100 as f64) / (255.0) * 4.0) as f32;

        let index = ((gamma * 10.0).round() as usize).clamp(10, 22) - 10;
        let ratios = GAMMA_INCORRECT_TARGET_RATIOS[index];

        [
            ratios[0] * NORM13,
            ratios[1] * NORM24,
            ratios[2] * NORM13,
            ratios[3] * NORM24,
        ]
    }
}
