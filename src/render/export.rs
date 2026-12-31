//! Image encoding and saving (PNG, lossless WebP, flattened JPEG).

use image::{Rgba, RgbaImage, imageops};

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

/// Zeroes RGB channels on fully transparent pixels in place so clipboard encoders and
/// after-capture commands never see hidden pixel data under alpha == 0.
pub(crate) fn scrub_transparent_rgb_in_place(image: &mut RgbaImage) {
    for px in image.pixels_mut() {
        if px.0[3] == 0 {
            px.0 = [0, 0, 0, 0];
        }
    }
}

/// Zeroes RGB channels on fully transparent pixels so PNG and lossless WebP never leak
/// hidden pixel data under alpha == 0. Borrows without copying when already clean.
fn scrub_transparent_rgb(image: &RgbaImage) -> std::borrow::Cow<'_, RgbaImage> {
    let dirty = image
        .pixels()
        .any(|px| px.0[3] == 0 && px.0[..3] != [0, 0, 0]);
    if !dirty {
        return std::borrow::Cow::Borrowed(image);
    }
    let mut clean = image.clone();
    scrub_transparent_rgb_in_place(&mut clean);
    std::borrow::Cow::Owned(clean)
}

/// A format-specific encoder keeps unrelated export codecs out of the release binary.
pub fn write_png(image: &RgbaImage, writer: impl std::io::Write) -> image::ImageResult<()> {
    let span = crate::debug::span("render.write_png");
    let clean = scrub_transparent_rgb(image);
    let result = clean.write_with_encoder(image::codecs::png::PngEncoder::new(writer));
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
        Format::Webp => {
            let clean = scrub_transparent_rgb(image);
            clean.write_with_encoder(image::codecs::webp::WebPEncoder::new_lossless(writer))
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_and_webp_scrub_hidden_rgb_under_zero_alpha() {
        let mut image = RgbaImage::new(3, 1);
        image.put_pixel(0, 0, Rgba([10, 20, 30, 0]));
        image.put_pixel(1, 0, Rgba([40, 50, 60, 128]));
        image.put_pixel(2, 0, Rgba([70, 80, 90, 255]));

        for format in [Format::Png, Format::Webp] {
            let mut bytes = Vec::new();
            save_to_writer(&image, &mut bytes, format, 92).unwrap();
            let decoded = image::load_from_memory(&bytes).unwrap().into_rgba8();
            assert_eq!(decoded.get_pixel(0, 0).0, [0, 0, 0, 0], "{format:?} leaked RGB under alpha=0");
            assert_eq!(decoded.get_pixel(1, 0).0, [40, 50, 60, 128], "{format:?} altered semi-transparent pixel");
            assert_eq!(decoded.get_pixel(2, 0).0, [70, 80, 90, 255], "{format:?} altered opaque pixel");
        }
    }
}

