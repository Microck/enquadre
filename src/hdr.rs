//! scRGB FP16 HDR-to-SDR tone mapping for Windows desktop captures.
//!
//! When Windows HDR is enabled, DWM composes the desktop in linear scRGB
//! (`DXGI_FORMAT_R16G16B16A16_FLOAT`, Rec.709 primaries, `1.0 = 80 nits`), scaling SDR windows by
//! the display's `DISPLAYCONFIG_SDR_WHITE_LEVEL` slider while HDR content rises above it. GDI
//! `BitBlt` clamps that buffer at `1.0` without dividing out the SDR white level, blowing out both
//! SDR UI and HDR highlights. This module normalizes by the monitor's SDR white level, preserves
//! pure SDR frames 1:1, and compresses true HDR highlights with ITU-R BT.2390 EETF in PQ space.

use std::sync::OnceLock;

/// Reference luminance of scRGB `1.0` in nits (cd/m^2).
const SCRGB_WHITE_NITS: f32 = 80.0;
const PQ_MAX_NITS: f32 = 10_000.0;

// SMPTE ST 2084 (PQ) transfer constants.
const PQ_M1: f32 = 2610.0 / 16384.0;
const PQ_M2: f32 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f32 = 3424.0 / 4096.0;
const PQ_C2: f32 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f32 = 2392.0 / 4096.0 * 32.0;

const SRGB_LUT_LEN: usize = 4096;
const EETF_LUT_LEN: usize = 1024;
const HIST_BINS: usize = 128;

/// How DXGI reports the output's scanout orientation relative to upright desktop coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    Identity,
    Rotate90,
    Rotate180,
    Rotate270,
}

/// Virtual-desktop and monitor placement for writing one tone-mapped HDR output into the DIB.
#[derive(Clone, Copy, Debug)]
pub struct TargetRegion {
    pub desktop_left: i32,
    pub desktop_top: i32,
    pub desktop_width: u32,
    pub desktop_height: u32,
    pub monitor_left: i32,
    pub monitor_top: i32,
    pub monitor_width: u32,
    pub monitor_height: u32,
}

/// Resolves the rotation to apply to an acquired DXGI texture of `(tex_w, tex_h)` targeting an
/// upright monitor rectangle of `(desk_w, desk_h)`. Some Windows 10 drivers deliver already-upright
/// textures on 90/270-degree outputs while others deliver unrotated scanout dimensions.
pub fn effective_rotation(
    tex_w: u32,
    tex_h: u32,
    desk_w: u32,
    desk_h: u32,
    reported: Rotation,
) -> Option<Rotation> {
    if tex_w == 0 || tex_h == 0 || desk_w == 0 || desk_h == 0 {
        return None;
    }
    match reported {
        Rotation::Identity | Rotation::Rotate180 => {
            (tex_w == desk_w && tex_h == desk_h).then_some(reported)
        }
        Rotation::Rotate90 | Rotation::Rotate270 => {
            if tex_w == desk_h && tex_h == desk_w {
                Some(reported)
            } else if tex_w == desk_w && tex_h == desk_h {
                Some(Rotation::Identity)
            } else {
                None
            }
        }
    }
}

/// Decodes an IEEE 754 binary16 half-precision float into `f32`.
#[inline]
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exp = u32::from((bits >> 10) & 0x1f);
    let mant = u32::from(bits & 0x03ff);
    if exp == 0 {
        if mant == 0 {
            return f32::from_bits(sign);
        }
        let shift = mant.leading_zeros() - 21;
        let e = 113 - shift;
        let m = (mant << shift) & 0x03ff;
        return f32::from_bits(sign | (e << 23) | (m << 13));
    }
    if exp == 31 {
        return f32::from_bits(sign | 0x7f80_0000 | (mant << 13));
    }
    f32::from_bits(sign | ((exp + 112) << 23) | (mant << 13))
}

#[inline]
fn sanitize_scrgb(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-100.0, PQ_MAX_NITS / SCRGB_WHITE_NITS)
    } else if v.is_infinite() && v.is_sign_positive() {
        PQ_MAX_NITS / SCRGB_WHITE_NITS
    } else {
        0.0
    }
}

#[inline]
fn read_scrgb_pixel(row: &[u8], x: usize) -> (f32, f32, f32) {
    let o = x * 8;
    let r = u16::from_le_bytes([row[o], row[o + 1]]);
    let g = u16::from_le_bytes([row[o + 2], row[o + 3]]);
    let b = u16::from_le_bytes([row[o + 4], row[o + 5]]);
    (sanitize_scrgb(f16_to_f32(r)), sanitize_scrgb(f16_to_f32(g)), sanitize_scrgb(f16_to_f32(b)))
}

/// Linear luminance in nits -> SMPTE ST 2084 PQ signal in `[0, 1]`.
fn pq_inv(nits: f32) -> f32 {
    let y = (nits.max(0.0) / PQ_MAX_NITS).min(1.0);
    if y <= 0.0 {
        return 0.0;
    }
    let ym = y.powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * ym) / (1.0 + PQ_C3 * ym)).powf(PQ_M2)
}

/// SMPTE ST 2084 PQ signal in `[0, 1]` -> linear luminance in nits.
fn pq_eotf(e: f32) -> f32 {
    let e = e.clamp(0.0, 1.0);
    if e <= 0.0 {
        return 0.0;
    }
    let ep = e.powf(1.0 / PQ_M2);
    let num = (ep - PQ_C1).max(0.0);
    let den = (PQ_C2 - PQ_C3 * ep).max(1e-6);
    PQ_MAX_NITS * (num / den).powf(1.0 / PQ_M1)
}

/// ITU-R BT.2390 EETF in the PQ domain without black lift: leaves values below the knee untouched
/// and rolls off `[knee, source_peak]` smoothly to `sdr_nits`. Returns output luminance in nits.
fn bt2390_eetf_nits(nits: f32, sdr_nits: f32, source_peak: f32) -> f32 {
    if source_peak <= sdr_nits * 1.005 {
        return nits.min(sdr_nits);
    }
    let src_max = pq_inv(source_peak);
    if src_max <= 0.0 {
        return nits.min(sdr_nits);
    }
    let max_lum = (pq_inv(sdr_nits) / src_max).min(1.0);
    let ks = 1.5 * max_lum - 0.5;
    if ks >= 1.0 {
        return nits.min(sdr_nits);
    }
    let e1 = (pq_inv(nits) / src_max).clamp(0.0, 1.0);
    if e1 <= ks {
        return nits.min(sdr_nits);
    }
    let t = (e1 - ks) / (1.0 - ks);
    let t2 = t * t;
    let t3 = t2 * t;
    let e2 = (2.0 * t3 - 3.0 * t2 + 1.0) * ks
        + (t3 - 2.0 * t2 + t) * (1.0 - ks)
        + (-2.0 * t3 + 3.0 * t2) * max_lum;
    pq_eotf(e2 * src_max)
}

/// Exact sRGB transfer function for linear light in `[0, 1]`.
fn srgb_encode_exact(l: f32) -> f32 {
    let l = l.clamp(0.0, 1.0);
    if l <= 0.003_130_8 { 12.92 * l } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 }
}

/// 4 KiB sqrt-indexed linear-to-sRGB table: preserves all 256 8-bit sRGB levels bit-exactly after
/// FP16 scRGB round-trips without per-pixel `powf`.
fn srgb_lut() -> &'static [u8; SRGB_LUT_LEN] {
    static LUT: OnceLock<[u8; SRGB_LUT_LEN]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut table = [0u8; SRGB_LUT_LEN];
        let denom = (SRGB_LUT_LEN - 1) as f32;
        for (i, slot) in table.iter_mut().enumerate() {
            let root = i as f32 / denom;
            *slot = (srgb_encode_exact(root * root) * 255.0 + 0.5) as u8;
        }
        table
    })
}

#[inline]
fn srgb_encode_u8(linear: f32, lut: &[u8; SRGB_LUT_LEN]) -> u8 {
    if linear <= 0.0 {
        return 0;
    }
    if linear >= 1.0 {
        return 255;
    }
    let idx = (linear.sqrt() * (SRGB_LUT_LEN - 1) as f32 + 0.5) as usize;
    lut[idx.min(SRGB_LUT_LEN - 1)]
}

/// Estimates the frame's HDR peak luminance in nits (99.95th percentile of sampled pixels).
/// Returns `sdr_nits` when the frame has no meaningful HDR highlights so pure SDR desktops keep
/// exact 1:1 output.
pub fn estimate_peak_nits(
    src: &[u8],
    src_row_pitch: usize,
    tex_w: u32,
    tex_h: u32,
    sdr_scale: f32,
) -> f32 {
    let sdr_nits = (sdr_scale * SCRGB_WHITE_NITS).clamp(40.0, PQ_MAX_NITS);
    let threshold = sdr_scale * 1.01;
    let pq_sdr = pq_inv(sdr_nits);
    let pq_span = (1.0 - pq_sdr).max(1e-6);

    let step_x = if tex_w >= 64 { 4 } else { 1 };
    let step_y = if tex_h >= 64 { 4 } else { 1 };
    let mut hist = [0u32; HIST_BINS];
    let mut total_samples: u32 = 0;
    let mut above_count: u32 = 0;

    let mut y = 0usize;
    while y < tex_h as usize {
        let row_start = y * src_row_pitch;
        let row = &src[row_start..row_start + tex_w as usize * 8];
        let mut x = 0usize;
        while x < tex_w as usize {
            let (r, g, b) = read_scrgb_pixel(row, x);
            let peak_c = r.max(g).max(b);
            total_samples += 1;
            if peak_c > threshold {
                let nits = (peak_c * SCRGB_WHITE_NITS).min(PQ_MAX_NITS);
                let frac = ((pq_inv(nits) - pq_sdr) / pq_span).clamp(0.0, 1.0);
                let bin = ((frac * (HIST_BINS - 1) as f32) as usize).min(HIST_BINS - 1);
                hist[bin] += 1;
                above_count += 1;
            }
            x += step_x;
        }
        y += step_y;
    }

    let min_samples = (total_samples / 2000).clamp(1, 16);
    if above_count < min_samples {
        return sdr_nits;
    }

    // 99.95th percentile from the top ignores isolated single-pixel specular spikes.
    let drop_top = (total_samples / 2000).min(above_count.saturating_sub(1));
    let mut seen_top = 0u32;
    for bin in (0..HIST_BINS).rev() {
        seen_top += hist[bin];
        if seen_top > drop_top {
            let pq = pq_sdr + ((bin + 1) as f32 / HIST_BINS as f32) * pq_span;
            return pq_eotf(pq).clamp(sdr_nits, PQ_MAX_NITS);
        }
    }
    sdr_nits
}

/// Precomputed per-frame tone-mapping curve mapping scRGB peak channel -> normalized multiplier.
struct ToneCurve {
    inv_sdr_scale: f32,
    knee_scrgb: f32,
    peak_scrgb: f32,
    /// When `Some`, holds `mapped_norm / peak_c` indexed by `sqrt((peak_c - knee) / (peak - knee))`.
    scale_lut: Option<[f32; EETF_LUT_LEN]>,
}

impl ToneCurve {
    fn new(sdr_scale: f32, peak_nits: f32) -> Self {
        let sdr_scale = sdr_scale.max(0.1);
        let inv_sdr_scale = 1.0 / sdr_scale;
        let sdr_nits = sdr_scale * SCRGB_WHITE_NITS;
        if peak_nits <= sdr_nits * 1.005 {
            return Self {
                inv_sdr_scale,
                knee_scrgb: sdr_scale,
                peak_scrgb: sdr_scale,
                scale_lut: None,
            };
        }
        let src_max = pq_inv(peak_nits);
        let max_lum = (pq_inv(sdr_nits) / src_max).min(1.0);
        let ks = (1.5 * max_lum - 0.5).clamp(0.0, 1.0);
        let knee_nits = pq_eotf(ks * src_max).min(sdr_nits);
        let knee_scrgb = knee_nits / SCRGB_WHITE_NITS;
        let peak_scrgb = (peak_nits / SCRGB_WHITE_NITS).max(knee_scrgb + 1e-4);
        let span = peak_scrgb - knee_scrgb;

        let mut lut = [inv_sdr_scale; EETF_LUT_LEN];
        let denom = (EETF_LUT_LEN - 1) as f32;
        for (i, slot) in lut.iter_mut().enumerate() {
            let root = i as f32 / denom;
            let scrgb = knee_scrgb + root * root * span;
            let mapped_nits = bt2390_eetf_nits(scrgb * SCRGB_WHITE_NITS, sdr_nits, peak_nits);
            let mapped_norm = mapped_nits / sdr_nits;
            *slot = if scrgb > 0.0 { mapped_norm / scrgb } else { inv_sdr_scale };
        }

        Self { inv_sdr_scale, knee_scrgb, peak_scrgb, scale_lut: Some(lut) }
    }

    #[inline]
    fn map_pixel(&self, r: f32, g: f32, b: f32, srgb: &[u8; SRGB_LUT_LEN]) -> [u8; 4] {
        let peak_c = r.max(g).max(b);
        if peak_c <= 0.0 {
            return [0, 0, 0, 255];
        }

        let mult = match &self.scale_lut {
            None => self.inv_sdr_scale,
            Some(_) if peak_c <= self.knee_scrgb => self.inv_sdr_scale,
            Some(_) if peak_c >= self.peak_scrgb => 1.0 / peak_c,
            Some(lut) => {
                let u = ((peak_c - self.knee_scrgb) / (self.peak_scrgb - self.knee_scrgb))
                    .clamp(0.0, 1.0)
                    .sqrt()
                    * (EETF_LUT_LEN - 1) as f32;
                let i = (u as usize).min(EETF_LUT_LEN - 2);
                let frac = u - i as f32;
                lut[i] + (lut[i + 1] - lut[i]) * frac
            }
        };

        let (mut r, mut g, mut b) = (r * mult, g * mult, b * mult);

        // Wide-gamut scRGB colors (P3 / Rec.2020) can carry negative Rec.709 components; pull them
        // into gamut toward their luminance rather than hard-clipping, which shifts hue.
        let min_c = r.min(g).min(b);
        if min_c < 0.0 {
            let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            if lum > 0.0 {
                let t = lum / (lum - min_c);
                r = lum + (r - lum) * t;
                g = lum + (g - lum) * t;
                b = lum + (b - lum) * t;
            } else {
                r = 0.0;
                g = 0.0;
                b = 0.0;
            }
        }

        [srgb_encode_u8(b, srgb), srgb_encode_u8(g, srgb), srgb_encode_u8(r, srgb), 255]
    }
}

/// Tone-maps a mapped `DXGI_FORMAT_R16G16B16A16_FLOAT` texture into the monitor's rectangle inside
/// the top-down BGRA virtual desktop buffer. Returns `false` if buffer sizes or dimensions do not
/// match.
pub fn tonemap_scrgb_into_bgra(
    src: &[u8],
    src_row_pitch: usize,
    tex_w: u32,
    tex_h: u32,
    reported_rotation: Rotation,
    sdr_scale: f32,
    region: TargetRegion,
    dst: &mut [u8],
) -> bool {
    let Some(rotation) = effective_rotation(
        tex_w,
        tex_h,
        region.monitor_width,
        region.monitor_height,
        reported_rotation,
    ) else {
        return false;
    };
    let row_bytes = tex_w as usize * 8;
    let needed_src = (tex_h as usize - 1)
        .checked_mul(src_row_pitch)
        .and_then(|v| v.checked_add(row_bytes));
    if src_row_pitch < row_bytes || needed_src.is_none_or(|n| src.len() < n) {
        return false;
    }
    let dst_stride = region.desktop_width as usize * 4;
    if dst.len() < dst_stride.saturating_mul(region.desktop_height as usize) {
        return false;
    }

    let x0 = (region.desktop_left - region.monitor_left).max(0) as u32;
    let y0 = (region.desktop_top - region.monitor_top).max(0) as u32;
    let x1 = (region.desktop_left + region.desktop_width as i32 - region.monitor_left)
        .clamp(0, region.monitor_width as i32) as u32;
    let y1 = (region.desktop_top + region.desktop_height as i32 - region.monitor_top)
        .clamp(0, region.monitor_height as i32) as u32;
    if x0 >= x1 || y0 >= y1 {
        return true;
    }

    let peak_nits = estimate_peak_nits(src, src_row_pitch, tex_w, tex_h, sdr_scale);
    let curve = ToneCurve::new(sdr_scale, peak_nits);
    let srgb = srgb_lut();

    let offset_x = region.monitor_left - region.desktop_left;
    let offset_y = region.monitor_top - region.desktop_top;

    if rotation == Rotation::Identity {
        for my in y0..y1 {
            let src_row_start = my as usize * src_row_pitch;
            let src_row = &src[src_row_start..src_row_start + row_bytes];
            let dy = (offset_y + my as i32) as usize;
            let dx0 = (offset_x + x0 as i32) as usize;
            let dst_start = dy * dst_stride + dx0 * 4;
            let dst_row = &mut dst[dst_start..dst_start + (x1 - x0) as usize * 4];
            for (dst_px, mx) in dst_row.chunks_exact_mut(4).zip(x0 as usize..x1 as usize) {
                let (r, g, b) = read_scrgb_pixel(src_row, mx);
                dst_px.copy_from_slice(&curve.map_pixel(r, g, b, srgb));
            }
        }
        return true;
    }

    let tw = tex_w as usize;
    let th = tex_h as usize;
    for my in y0..y1 {
        let dy = (offset_y + my as i32) as usize;
        let dx0 = (offset_x + x0 as i32) as usize;
        let dst_start = dy * dst_stride + dx0 * 4;
        let dst_row = &mut dst[dst_start..dst_start + (x1 - x0) as usize * 4];
        for (dst_px, mx) in dst_row.chunks_exact_mut(4).zip(x0 as usize..x1 as usize) {
            let (sx, sy) = match rotation {
                Rotation::Identity => (mx, my as usize),
                Rotation::Rotate90 => (my as usize, th - 1 - mx),
                Rotation::Rotate180 => (tw - 1 - mx, th - 1 - my as usize),
                Rotation::Rotate270 => (tw - 1 - my as usize, mx),
            };
            let src_row_start = sy * src_row_pitch;
            let src_row = &src[src_row_start..src_row_start + row_bytes];
            let (r, g, b) = read_scrgb_pixel(src_row, sx);
            dst_px.copy_from_slice(&curve.map_pixel(r, g, b, srgb));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f32_to_f16(v: f32) -> u16 {
        let bits = v.to_bits();
        let sign = ((bits >> 16) & 0x8000) as u16;
        let exp = ((bits >> 23) & 0xff) as i32;
        let mant = bits & 0x007f_ffff;
        if exp == 255 {
            return sign | 0x7c00 | if mant != 0 { 0x0200 } else { 0 };
        }
        let unbiased = exp - 127;
        if unbiased < -24 {
            return sign;
        }
        if unbiased < -14 {
            let full = mant | 0x0080_0000;
            let shift = (-14 - unbiased) as u32 + 13;
            let rounded = (full + (1 << (shift - 1))) >> shift;
            return sign | (rounded as u16);
        }
        if unbiased > 15 {
            return sign | 0x7c00;
        }
        let h_exp = ((unbiased + 15) as u16) << 10;
        let h_mant = ((mant + 0x1000) >> 13) as u16;
        sign | h_exp.wrapping_add(h_mant)
    }

    fn srgb_decode(v: u8) -> f32 {
        let s = f32::from(v) / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    }

    fn pack_pixel(r: f32, g: f32, b: f32) -> [u8; 8] {
        let [r0, r1] = f32_to_f16(r).to_le_bytes();
        let [g0, g1] = f32_to_f16(g).to_le_bytes();
        let [b0, b1] = f32_to_f16(b).to_le_bytes();
        let [a0, a1] = f32_to_f16(1.0).to_le_bytes();
        [r0, r1, g0, g1, b0, b1, a0, a1]
    }

    #[test]
    fn f16_decodes_normals_subnormals_and_specials() {
        assert_eq!(f16_to_f32(0x0000), 0.0);
        assert!(f16_to_f32(0x8000).is_sign_negative() && f16_to_f32(0x8000) == 0.0);
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0xbc00), -1.0);
        assert_eq!(f16_to_f32(0x7bff), 65504.0);
        assert_eq!(f16_to_f32(0x0001), 2f32.powi(-24));
        assert_eq!(f16_to_f32(0x03ff), 1023.0 * 2f32.powi(-24));
        assert!(f16_to_f32(0x7c00).is_infinite() && f16_to_f32(0x7c00).is_sign_positive());
        assert!(f16_to_f32(0x7e00).is_nan());
    }

    #[test]
    fn sdr_content_on_hdr_display_round_trips_all_256_levels_exactly() {
        // Reproduces issue #55: SDR content scaled by Windows SDR white level (1x..6x) must
        // round-trip back to its exact 8-bit sRGB values rather than blowing out.
        for sdr_scale in [1.0f32, 2.0, 3.0, 4.5, 6.0] {
            let mut src = Vec::with_capacity(256 * 8);
            for v in 0u8..=255 {
                let lin = srgb_decode(v) * sdr_scale;
                src.extend_from_slice(&pack_pixel(lin, lin, lin));
            }
            let mut dst = vec![0u8; 256 * 4];
            let region = TargetRegion {
                desktop_left: 0,
                desktop_top: 0,
                desktop_width: 256,
                desktop_height: 1,
                monitor_left: 0,
                monitor_top: 0,
                monitor_width: 256,
                monitor_height: 1,
            };
            assert!(tonemap_scrgb_into_bgra(
                &src,
                256 * 8,
                256,
                1,
                Rotation::Identity,
                sdr_scale,
                region,
                &mut dst,
            ));
            for v in 0u8..=255 {
                let px = &dst[v as usize * 4..v as usize * 4 + 4];
                assert_eq!(px, &[v, v, v, 255], "scale={sdr_scale}, level={v}");
            }
        }
    }

    #[test]
    fn hdr_highlights_roll_off_smoothly_without_clipping_and_preserve_sdr_midtones() {
        let sdr_scale = 3.0; // 240 nits SDR slider
        // Build a 16x1 frame: SDR dark gray (47, 51, 54), SDR mid gray (128), SDR white (255),
        // and escalating HDR highlights (1.5x, 2x, 3x, 4x SDR white = up to 960 nits).
        let samples = [
            (srgb_decode(47) * sdr_scale, srgb_decode(51) * sdr_scale, srgb_decode(54) * sdr_scale),
            (srgb_decode(128) * sdr_scale, srgb_decode(128) * sdr_scale, srgb_decode(128) * sdr_scale),
            (1.0 * sdr_scale, 1.0 * sdr_scale, 1.0 * sdr_scale),
            (1.5 * sdr_scale, 1.5 * sdr_scale, 1.5 * sdr_scale),
            (2.0 * sdr_scale, 2.0 * sdr_scale, 2.0 * sdr_scale),
            (3.0 * sdr_scale, 3.0 * sdr_scale, 3.0 * sdr_scale),
            (4.0 * sdr_scale, 4.0 * sdr_scale, 4.0 * sdr_scale),
            (4.0 * sdr_scale, 2.0 * sdr_scale, 0.5 * sdr_scale), // saturated warm HDR highlight
        ];
        let mut src = Vec::new();
        for &(r, g, b) in samples.iter().cycle().take(16) {
            src.extend_from_slice(&pack_pixel(r, g, b));
        }
        let mut dst = vec![0u8; 16 * 4];
        let region = TargetRegion {
            desktop_left: 0,
            desktop_top: 0,
            desktop_width: 16,
            desktop_height: 1,
            monitor_left: 0,
            monitor_top: 0,
            monitor_width: 16,
            monitor_height: 1,
        };
        assert!(tonemap_scrgb_into_bgra(
            &src,
            16 * 8,
            16,
            1,
            Rotation::Identity,
            sdr_scale,
            region,
            &mut dst,
        ));
        let px = |i: usize| [dst[i * 4 + 2], dst[i * 4 + 1], dst[i * 4]]; // RGB
        // Dark and mid SDR tones stay untouched below the BT.2390 knee.
        assert_eq!(px(0), [47, 51, 54]);
        assert_eq!(px(1), [128, 128, 128]);
        // SDR white and HDR highlights increase monotonically instead of all clipping to 255.
        assert!(px(2)[0] < px(3)[0] && px(3)[0] < px(4)[0] && px(4)[0] < px(5)[0]);
        assert!(px(5)[0] <= px(6)[0]);
        // Saturated HDR highlight keeps its channel ordering (R > G > B) instead of shifting white.
        let warm = px(7);
        assert!(warm[0] > warm[1] && warm[1] > warm[2]);
    }

    #[test]
    fn wide_gamut_negative_scrgb_desaturates_without_hue_collapse_or_underflow() {
        let curve = ToneCurve::new(1.0, 80.0);
        let srgb = srgb_lut();
        // Out-of-sRGB green with negative red channel (e.g. Rec.2020 pure green).
        let bgra = curve.map_pixel(-0.2, 0.8, 0.05, srgb);
        // R must be pulled up to 0, G remains dominant, alpha stays opaque.
        assert_eq!(bgra[2], 0);
        assert!(bgra[1] > 180);
        assert_eq!(bgra[3], 255);
    }

    #[test]
    fn rotations_place_corner_pixels_at_expected_desktop_coordinates() {
        // 3x2 native scanout image:
        //   (0,0)=R  (1,0)=G  (2,0)=B
        //   (0,1)=C  (1,1)=M  (2,1)=Y
        let colors = [
            [(1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0)],
            [(0.0, 1.0, 1.0), (1.0, 0.0, 1.0), (1.0, 1.0, 0.0)],
        ];
        let mut src = Vec::new();
        for row in colors {
            for (r, g, b) in row {
                src.extend_from_slice(&pack_pixel(r, g, b));
            }
        }
        // Rotate90: desktop is 2x3; top-left (0,0) comes from src (0,1)=C, top-right (1,0) from src (0,0)=R.
        let mut dst90 = vec![0u8; 2 * 3 * 4];
        let r90 = TargetRegion {
            desktop_left: 0,
            desktop_top: 0,
            desktop_width: 2,
            desktop_height: 3,
            monitor_left: 0,
            monitor_top: 0,
            monitor_width: 2,
            monitor_height: 3,
        };
        assert!(tonemap_scrgb_into_bgra(&src, 3 * 8, 3, 2, Rotation::Rotate90, 1.0, r90, &mut dst90));
        assert_eq!(&dst90[0..4], &[255, 255, 0, 255]); // (0,0) = Cyan (BGRA)
        assert_eq!(&dst90[4..8], &[0, 0, 255, 255]); // (1,0) = Red (BGRA)

        // Rotate270: desktop is 2x3; top-left (0,0) comes from src (2,0)=B, top-right (1,0) from src (2,1)=Y.
        let mut dst270 = vec![0u8; 2 * 3 * 4];
        assert!(tonemap_scrgb_into_bgra(&src, 3 * 8, 3, 2, Rotation::Rotate270, 1.0, r90, &mut dst270));
        assert_eq!(&dst270[0..4], &[255, 0, 0, 255]); // (0,0) = Blue (BGRA)
        assert_eq!(&dst270[4..8], &[0, 255, 255, 255]); // (1,0) = Yellow (BGRA)

        // Rotate180: desktop is 3x2; top-left (0,0) comes from src (2,1)=Y.
        let mut dst180 = vec![0u8; 3 * 2 * 4];
        let r180 = TargetRegion {
            desktop_left: 0,
            desktop_top: 0,
            desktop_width: 3,
            desktop_height: 2,
            monitor_left: 0,
            monitor_top: 0,
            monitor_width: 3,
            monitor_height: 2,
        };
        assert!(tonemap_scrgb_into_bgra(&src, 3 * 8, 3, 2, Rotation::Rotate180, 1.0, r180, &mut dst180));
        assert_eq!(&dst180[0..4], &[0, 255, 255, 255]); // (0,0) = Yellow (BGRA)
        assert_eq!(&dst180[5 * 4..6 * 4], &[0, 0, 255, 255]); // (2,1) = Red (BGRA)
    }

    #[test]
    fn effective_rotation_accepts_already_upright_rotated_frames() {
        assert_eq!(effective_rotation(1920, 1080, 1080, 1920, Rotation::Rotate90), Some(Rotation::Rotate90));
        assert_eq!(effective_rotation(1080, 1920, 1080, 1920, Rotation::Rotate90), Some(Rotation::Identity));
        assert_eq!(effective_rotation(800, 600, 1080, 1920, Rotation::Rotate90), None);
    }

    #[test]
    fn mixed_monitor_offset_writes_only_into_target_slice() {
        // Two 2x2 monitors side by side: left SDR at (-2, 0), right HDR at (0, 0).
        let mut dst = vec![42u8; 4 * 2 * 4];
        let mut src = Vec::new();
        for _ in 0..4 {
            src.extend_from_slice(&pack_pixel(1.0, 0.0, 0.0));
        }
        let region = TargetRegion {
            desktop_left: -2,
            desktop_top: 0,
            desktop_width: 4,
            desktop_height: 2,
            monitor_left: 0,
            monitor_top: 0,
            monitor_width: 2,
            monitor_height: 2,
        };
        assert!(tonemap_scrgb_into_bgra(&src, 2 * 8, 2, 2, Rotation::Identity, 1.0, region, &mut dst));
        // Left SDR monitor pixels stay untouched (42).
        assert_eq!(&dst[0..8], &[42; 8]);
        assert_eq!(&dst[16..24], &[42; 8]);
        // Right HDR monitor pixels are updated to Red (BGRA = [0, 0, 255, 255]).
        assert_eq!(&dst[8..16], &[0, 0, 255, 255, 0, 0, 255, 255]);
        assert_eq!(&dst[24..32], &[0, 0, 255, 255, 0, 0, 255, 255]);
    }
}
