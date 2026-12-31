//! QR code and 1D barcode detection via `rxing`.

use image::RgbaImage;
use rxing::multi::{GenericMultipleBarcodeReader, MultipleBarcodeReader};
use rxing::oned::MultiFormatOneDReader;
use rxing::{BarcodeFormat, BinaryBitmap, DecodeHints, Luma8LuminanceSource, common::HybridBinarizer};
use std::collections::HashSet;

/// Detects QR codes and high-signal 1D barcodes (Code 128, Code 39, EAN-13/8, UPC-A/E, ITF)
/// and returns image-space bounding boxes covering each full code plus quiet margin.
pub fn detect_barcode_boxes(rgba: &RgbaImage) -> Vec<[f32; 4]> {
    let (w, h) = rgba.dimensions();
    if w < 16 || h < 16 {
        return Vec::new();
    }
    let mut luma = Vec::with_capacity((w as usize) * (h as usize));
    for px in rgba.pixels() {
        // BT.601 luma over white background if transparent.
        let a = f32::from(px.0[3]) / 255.;
        let r = f32::from(px.0[0]) * a + 255. * (1. - a);
        let g = f32::from(px.0[1]) * a + 255. * (1. - a);
        let b = f32::from(px.0[2]) * a + 255. * (1. - a);
        luma.push((0.299 * r + 0.587 * g + 0.114 * b).round().clamp(0., 255.) as u8);
    }

    let (wf, hf) = (w as f32, h as f32);
    let mut boxes = Vec::new();

    if let Ok(source) = Luma8LuminanceSource::new(luma.clone(), w, h) {
        let mut bitmap = BinaryBitmap::new(HybridBinarizer::new(source));
        let mut qr_reader = rxing::multi::qrcode::QRCodeMultiReader::default();
        let qr_hints = DecodeHints {
            TryHarder: Some(true),
            ..DecodeHints::default()
        };
        if let Ok(results) = qr_reader.decode_multiple_with_hints(&mut bitmap, &qr_hints) {
            for res in results {
                if let Some(bbox) = qr_bounds_from_points(res.getPoints(), wf, hf) {
                    boxes.push(bbox);
                }
            }
        }
    }

    // 1D barcodes: restrict to structured commercial/shipping symbologies to avoid false
    // positives on dense UI borders and text lines.
    if let Ok(source) = Luma8LuminanceSource::new(luma.clone(), w, h) {
        let mut bitmap = BinaryBitmap::new(HybridBinarizer::new(source));
        // Exclude ITF (no check digit, high false-positive rate on UI tables and borders).
        let formats: HashSet<BarcodeFormat> = [
            BarcodeFormat::CODE_128,
            BarcodeFormat::CODE_39,
            BarcodeFormat::EAN_13,
            BarcodeFormat::EAN_8,
            BarcodeFormat::UPC_A,
            BarcodeFormat::UPC_E,
        ]
        .into_iter()
        .collect();
        let oned_hints = DecodeHints {
            PossibleFormats: Some(formats),
            ..DecodeHints::default()
        };
        let mut oned_reader = GenericMultipleBarcodeReader::new(MultiFormatOneDReader::new(&oned_hints));
        if let Ok(results) = oned_reader.decode_multiple_with_hints(&mut bitmap, &oned_hints) {
            for res in results {
                if let Some(bbox) = oned_bounds_from_points(res.getPoints(), &luma, w, h) {
                    // Skip 1D hits that already sit inside a detected QR code.
                    let already_in_qr = boxes.iter().any(|&qb| {
                        bbox[0] >= qb[0] && bbox[1] >= qb[1] && bbox[2] <= qb[2] && bbox[3] <= qb[3]
                    });
                    if !already_in_qr {
                        boxes.push(bbox);
                    }
                }
            }
        }
    }

    boxes
}

/// Computes an image-space bounding box covering a QR code at any rotation, including the
/// reconstructed 4th corner for Version-1 codes (which report only 3 finder-pattern centers).
pub(crate) fn qr_bounds_from_points(pts: &[rxing::Point], wf: f32, hf: f32) -> Option<[f32; 4]> {
    if pts.len() < 3 {
        return None;
    }
    let corners = [(pts[0].x, pts[0].y), (pts[1].x, pts[1].y), (pts[2].x, pts[2].y)];
    let mut best_origin = 1usize;
    let mut best_abs_cos = f32::INFINITY;
    for i in 0..3 {
        let o = corners[i];
        let a = corners[(i + 1) % 3];
        let b = corners[(i + 2) % 3];
        let ux = a.0 - o.0;
        let uy = a.1 - o.1;
        let vx = b.0 - o.0;
        let vy = b.1 - o.1;
        let denom = (ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt();
        if denom > 1e-3 {
            let abs_cos = ((ux * vx + uy * vy) / denom).abs();
            if abs_cos < best_abs_cos {
                best_abs_cos = abs_cos;
                best_origin = i;
            }
        }
    }
    let o = corners[best_origin];
    let a = corners[(best_origin + 1) % 3];
    let b = corners[(best_origin + 2) % 3];
    let u = (a.0 - o.0, a.1 - o.1);
    let v = (b.0 - o.0, b.1 - o.1);
    // Finder centers sit 3.5 modules inside the outer border; for Version 1 (21 modules),
    // the center-to-center side length is 14 modules (3.5/14 = 0.25). Expanding 0.28 along
    // both reconstructed axes covers all four outer corners at arbitrary rotations.
    const AXIS_EXT: f32 = 0.28;
    let ue = (u.0 * AXIS_EXT, u.1 * AXIS_EXT);
    let ve = (v.0 * AXIS_EXT, v.1 * AXIS_EXT);
    let poly = [
        (o.0 - ue.0 - ve.0, o.1 - ue.1 - ve.1),
        (o.0 + u.0 + ue.0 - ve.0, o.1 + u.1 + ue.1 - ve.1),
        (o.0 + v.0 - ue.0 + ve.0, o.1 + v.1 - ue.1 + ve.1),
        (o.0 + u.0 + v.0 + ue.0 + ve.0, o.1 + u.1 + v.1 + ue.1 + ve.1),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (x, y) in poly {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    for p in pts {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    let pad = 3.0;
    let x0 = (min_x - pad).clamp(0., wf);
    let y0 = (min_y - pad).clamp(0., hf);
    let x1 = (max_x + pad).clamp(0., wf);
    let y1 = (max_y + pad).clamp(0., hf);
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
}

/// Expands a 1D barcode's scanline endpoints vertically across its dark bars using the luma
/// plane so the resulting box covers the full bar height instead of a 0-height line.
fn oned_bounds_from_points(pts: &[rxing::Point], luma: &[u8], w: u32, h: u32) -> Option<[f32; 4]> {
    if pts.len() < 2 {
        return None;
    }
    let (wf, hf) = (w as f32, h as f32);
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in pts {
        if !p.x.is_finite() || !p.y.is_finite() {
            return None;
        }
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }

    let x_start = (min_x.floor().max(0.) as u32).min(w.saturating_sub(1));
    let x_end = (max_x.ceil().max(0.) as u32).min(w.saturating_sub(1));
    if x_end <= x_start + 4 {
        return None;
    }
    let scan_y = (((min_y + max_y) * 0.5).round().max(0.) as u32).min(h.saturating_sub(1));
    let scan_row = &luma[(scan_y as usize * w as usize + x_start as usize)
        ..=(scan_y as usize * w as usize + x_end as usize)];
    let mut lo = 255u8;
    let mut hi = 0u8;
    for &v in scan_row {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if hi.saturating_sub(lo) < 32 {
        return None;
    }
    let thresh = lo + (hi - lo) / 2;
    let scan_dark = scan_row.iter().filter(|&&v| v <= thresh).count();
    let min_dark = (scan_dark / 3).max(2);
    let row_matches_bars = |y: u32| -> bool {
        let base = y as usize * w as usize;
        let row = &luma[(base + x_start as usize)..=(base + x_end as usize)];
        // Check both sufficient dark pixels and column correlation with the decoded scanline.
        let mut dark = 0usize;
        let mut matched = 0usize;
        for (&v, &sv) in row.iter().zip(scan_row.iter()) {
            let is_d = v <= thresh;
            if is_d {
                dark += 1;
                if sv <= thresh {
                    matched += 1;
                }
            }
        }
        dark >= min_dark && matched * 2 >= min_dark
    };

    let mut top = scan_y;
    while top > 0 && row_matches_bars(top - 1) {
        top -= 1;
    }
    let mut bottom = scan_y;
    while bottom + 1 < h && row_matches_bars(bottom + 1) {
        bottom += 1;
    }

    // 1D readers report start/stop guard centers rather than outer bar edges; walk outward along
    // the scanline across dark bars separated by narrow internal spaces until the quiet zone.
    let bar_h = (bottom - top + 1) as usize;
    let col_is_bar = |x: u32| -> bool {
        let mut dark = 0usize;
        for y in top..=bottom {
            if luma[y as usize * w as usize + x as usize] <= thresh {
                dark += 1;
            }
        }
        dark * 2 >= bar_h
    };
    // Measure the widest internal white space inside the decoded span so walking outward crosses
    // wide internal spaces (including recovering the right half when rxing's Code39Reader reports
    // (lastStart + lastPatternSize) / 2) and stops cleanly at the much wider quiet zone.
    let mut max_seed_gap = 0u32;
    let mut cur_gap = 0u32;
    let mut seen_bar = false;
    for x in x_start..=x_end {
        if col_is_bar(x) {
            if seen_bar {
                max_seed_gap = max_seed_gap.max(cur_gap);
            }
            seen_bar = true;
            cur_gap = 0;
        } else if seen_bar {
            cur_gap += 1;
        }
    }
    let max_internal_gap = (max_seed_gap.saturating_mul(3) / 2).clamp(8, 32);
    let mut left = x_start;
    let mut gap = 0u32;
    let mut probe = x_start;
    while probe > 0 && gap <= max_internal_gap {
        probe -= 1;
        if col_is_bar(probe) {
            left = probe;
            gap = 0;
        } else {
            gap += 1;
        }
    }
    let mut right = x_end;
    gap = 0;
    probe = x_end;
    while probe + 1 < w && gap <= max_internal_gap {
        probe += 1;
        if col_is_bar(probe) {
            right = probe;
            gap = 0;
        } else {
            gap += 1;
        }
    }

    let pad_x = 6.0;
    let pad_y = 4.0;
    let x0 = (left as f32 - pad_x).clamp(0., wf);
    let y0 = (top as f32 - pad_y).clamp(0., hf);
    let x1 = ((right + 1) as f32 + pad_x).clamp(0., wf);
    let y1 = ((bottom + 1) as f32 + pad_y).clamp(0., hf);
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn detects_real_qr_code_and_black_box_eliminates_decode() {
        // Real ISO 18004 Version 1-M QR code encoding "otpauth://totp" rendered on a 400x300 image.
        const QR_ROWS: &[&str] = &[
            "#######...###.#######",
            "#.....#.####..#.....#",
            "#.###.#..#....#.###.#",
            "#.###.#..##...#.###.#",
            "#.###.#.#.#.#.#.###.#",
            "#.....#...##..#.....#",
            "#######.#.#.#.#######",
            ".........#.#.........",
            "#.#.#.#..##.#...#..#.",
            ".#####.#.#..###.#...#",
            "...#.########...#.###",
            "#.####.##..#.#.#....#",
            "##.######..##....#.#.",
            "........##..#.####.##",
            "#######....###.##.###",
            "#.....#.....##.#...##",
            "#.###.#.#.##...##..#.",
            "#.###.#....##.#.##.#.",
            "#.###.#.######.####.#",
            "#.....#..###.......#.",
            "#######.######.###.##",
        ];
        let mw = QR_ROWS[0].len() as u32;
        let mh = QR_ROWS.len() as u32;
        let scale = 6u32;
        let mut img = RgbaImage::from_pixel(400, 300, Rgba([245, 245, 245, 255]));
        let ox = 110u32;
        let oy = 60u32;
        for (y, row) in QR_ROWS.iter().enumerate() {
            for (x, ch) in row.bytes().enumerate() {
                if ch == b'#' {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            img.put_pixel(
                                ox + (x as u32) * scale + dx,
                                oy + (y as u32) * scale + dy,
                                Rgba([0, 0, 0, 255]),
                            );
                        }
                    }
                }
            }
        }

        let boxes = detect_barcode_boxes(&img);
        assert_eq!(boxes.len(), 1, "expected 1 QR code, got {boxes:?}");
        let b = boxes[0];
        assert!(b[0] <= ox as f32 + 2. && b[1] <= oy as f32 + 2., "top-left too tight: {b:?}");
        assert!(
            b[2] >= (ox + mw * scale) as f32 - 2. && b[3] >= (oy + mh * scale) as f32 - 2.,
            "bottom-right too tight: {b:?}"
        );

        for y in (b[1].floor() as u32)..(b[3].ceil() as u32).min(img.height()) {
            for x in (b[0].floor() as u32)..(b[2].ceil() as u32).min(img.width()) {
                img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            }
        }
        assert!(detect_barcode_boxes(&img).is_empty(), "QR code remained readable after redaction");
    }

    #[test]
    fn detects_real_code39_1d_barcode_and_black_box_eliminates_decode() {
        // Exact ISO/IEC 16388 Code 39 widths (9 elements B S B S B S B S B, bit 8..0, 3 wide):
        // '*'=0x094, 'A'=0x109, 'B'=0x049, 'C'=0x148, '1'=0x121, '2'=0x061, '3'=0x160, '0'=0x034
        let seq: &[u16] = &[0x094, 0x109, 0x049, 0x148, 0x121, 0x061, 0x160, 0x034, 0x094]; // *ABC1230*
        let mut modules = Vec::new();
        for (idx, &bits) in seq.iter().enumerate() {
            if idx > 0 {
                modules.push(false); // 1-module inter-character quiet space
            }
            for bit in (0..9).rev() {
                let is_bar = (8 - bit) % 2 == 0;
                let width = if (bits >> bit) & 1 != 0 { 3 } else { 1 };
                for _ in 0..width {
                    modules.push(is_bar);
                }
            }
        }
        let scale = 3u32;
        let bar_h = 72u32;
        let ox = 60u32;
        let oy = 64u32;
        let total_w = modules.len() as u32 * scale;
        let mut img = RgbaImage::from_pixel(total_w + ox * 2, 200, Rgba([255, 255, 255, 255]));
        for (mx, &is_bar) in modules.iter().enumerate() {
            if is_bar {
                for dy in 0..bar_h {
                    for dx in 0..scale {
                        img.put_pixel(ox + mx as u32 * scale + dx, oy + dy, Rgba([0, 0, 0, 255]));
                    }
                }
            }
        }

        let boxes = detect_barcode_boxes(&img);
        assert_eq!(boxes.len(), 1, "expected 1 Code39 1D barcode, got {boxes:?}");
        let b = boxes[0];
        assert!(b[1] <= oy as f32 + 1., "top edge too low: {b:?}");
        assert!(b[3] >= (oy + bar_h) as f32 - 1., "bottom edge too high: {b:?}");
        assert!(b[2] - b[0] >= total_w as f32 * 0.85, "barcode width too narrow: {b:?}");

        for y in (b[1].floor() as u32)..(b[3].ceil() as u32).min(img.height()) {
            for x in (b[0].floor() as u32)..(b[2].ceil() as u32).min(img.width()) {
                img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            }
        }
        assert!(
            detect_barcode_boxes(&img).is_empty(),
            "Code128 barcode remained readable after redaction"
        );
    }

    #[test]
    fn rotated_version1_qr_bounds_cover_reconstructed_fourth_corner() {
        // 45-degree rotated Version-1 QR code: 3 finder centers with inferred 4th at (100, 240).
        let pts = [
            rxing::Point::new(30., 170.),
            rxing::Point::new(100., 100.),
            rxing::Point::new(170., 170.),
        ];
        let b = qr_bounds_from_points(&pts, 400., 400.).expect("valid bounds");
        assert!(b[0] <= 10., "left edge too tight: {b:?}");
        assert!(b[1] <= 60., "top edge too tight: {b:?}");
        assert!(b[2] >= 190., "right edge too tight: {b:?}");
        assert!(b[3] >= 275., "reconstructed bottom corner uncovered: {b:?}");
    }
}
