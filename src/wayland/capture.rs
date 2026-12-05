//! Wayland output capture via wlr-screencopy and the xdg-desktop-portal fallback.

use crate::settings;
use image::RgbaImage;
use wayland_client::protocol::wl_output;

/// One output's capture: its name, logical layout and native-resolution pixels.
pub(super) struct Shot {
    pub(super) name: String,
    /// Logical position and size, as the compositor lays outputs out.
    pub(super) logical: (i32, i32, i32, i32),
    pub(super) image: RgbaImage,
}

pub(super) struct OutputLayout {
    pub(super) name: String,
    pub(super) logical: (i32, i32, i32, i32),
    pub(super) native: (u32, u32),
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
pub(super) fn capture(layout: &[OutputLayout]) -> Result<Vec<Shot>, String> {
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

}
