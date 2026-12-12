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

/// libwayshot copies the entire stride × height mapping into the image.
/// Strip any row padding before rotation, color picking or overlay conversion.
fn packed_frame(frame: image::DynamicImage) -> Option<RgbaImage> {
    let (w, h) = (frame.width(), frame.height());
    let row = w as usize * frame.color().bytes_per_pixel() as usize;
    let height = h as usize;
    if frame.as_bytes().len() == row * height {
        return Some(frame.into_rgba8());
    }
    let color = frame.color();
    let mut bytes = frame.into_bytes();
    let stride = bytes.len().checked_div(height)?;
    if stride < row || stride * height != bytes.len() {
        return None;
    }
    for y in 1..height {
        bytes.copy_within(y * stride..y * stride + row, y * row);
    }
    bytes.truncate(row * height);
    match color {
        image::ColorType::Rgba8 => RgbaImage::from_raw(w, h, bytes),
        image::ColorType::Rgb8 => Some(image::DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, bytes)?).into_rgba8()),
        _ => None,
    }
}

/// Premultiplied BGRA for wl_shm's ARGB8888 (little-endian): the capture dimmed to 65%, and
/// as is. Both come from one pass, split into bands across threads: a full output is millions
/// of pixels, and this runs before the capture screen can show.
pub(super) fn to_bgra(image: &RgbaImage) -> (Vec<u8>, Vec<u8>) {
    fn convert(src: &[u8], dimmed: &mut [u8], bright: &mut [u8]) {
        let level: [u8; 256] = std::array::from_fn(|c| (c * 166 / 255) as u8);
        for ((p, d), b) in src.chunks_exact(4).zip(dimmed.chunks_exact_mut(4)).zip(bright.chunks_exact_mut(4)) {
            b.copy_from_slice(&[p[2], p[1], p[0], 255]);
            d.copy_from_slice(&[level[p[2] as usize], level[p[1] as usize], level[p[0] as usize], 255]);
        }
    }

    // ImageBuffer can own more bytes than its pixels. The Wayland canvas cannot.
    let pixels = image.width() as usize * image.height() as usize;
    let src = &image.as_raw()[..pixels * 4];
    let (mut dimmed, mut bright) = (vec![0; src.len()], vec![0; src.len()]);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let band = pixels.div_ceil(threads).max(128 * 1024) * 4;
    // Keep one band on this thread. If the OS refuses another worker, finish
    // the remaining bands here once the successful workers have joined.
    let done = std::thread::scope(|scope| {
        let mut done = 0;
        for ((input, d), b) in src.chunks(band).zip(dimmed.chunks_mut(band)).zip(bright.chunks_mut(band)) {
            if src.len() - done <= band {
                convert(input, d, b);
            } else if std::thread::Builder::new().spawn_scoped(scope, move || convert(input, d, b)).is_err() {
                break;
            }
            done += input.len();
        }
        done
    });
    if done < src.len() {
        convert(&src[done..], &mut dimmed[done..], &mut bright[done..]);
    }
    (dimmed, bright)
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
                let image = packed_frame(wayshot.screenshot_single_output(output, cursor).ok()?)?;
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
    fn padded_screencopy_rows_are_packed_before_rotation() {
        let rgba = RgbaImage::from_raw(1, 2, vec![1, 2, 3, 255, 0, 0, 0, 0, 4, 5, 6, 255, 0, 0, 0, 0]).unwrap();
        let rgb = image::RgbImage::from_raw(1, 2, vec![1, 2, 3, 0, 4, 5, 6, 0]).unwrap();
        for frame in [image::DynamicImage::ImageRgba8(rgba), image::DynamicImage::ImageRgb8(rgb)] {
            let packed = packed_frame(frame).unwrap();
            assert_eq!(packed.as_raw(), &[1, 2, 3, 255, 4, 5, 6, 255]);
        }
    }

    #[test]
    fn bgra_conversion_ignores_storage_beyond_the_image() {
        // ImageBuffer permits extra bytes, but a wl_shm canvas is exactly stride * height.
        let image = RgbaImage::from_raw(1, 1, vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        let (dimmed, bright) = to_bgra(&image);
        assert_eq!(bright, [3, 2, 1, 255]);
        assert_eq!(dimmed, [1, 1, 0, 255]);
    }

    #[test]
    fn bgra_conversion_swaps_channels_and_dims() {
        let image = RgbaImage::from_raw(2, 1, vec![255, 128, 0, 7, 10, 20, 30, 255]).unwrap();
        let (dimmed, bright) = to_bgra(&image);
        assert_eq!(bright, [0, 128, 255, 255, 30, 20, 10, 255]);
        assert_eq!(dimmed, [0, 83, 166, 255, 19, 13, 6, 255]);
        // Exercise an uneven final band on multicore machines.
        let image = RgbaImage::from_fn(1025, 517, |x, y| image::Rgba([x as u8, y as u8, (x + y) as u8, 255]));
        let (dimmed, bright) = to_bgra(&image);
        for (i, p) in image.pixels().enumerate() {
            assert_eq!(bright[i * 4..i * 4 + 4], [p[2], p[1], p[0], 255]);
            let dim = |v: u8| (u16::from(v) * 166 / 255) as u8;
            assert_eq!(dimmed[i * 4..i * 4 + 4], [dim(p[2]), dim(p[1]), dim(p[0]), 255]);
        }
    }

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
