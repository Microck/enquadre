//! Text recognition with the operating system's own engine, so nothing heavy ships with
//! Enquadre: Windows.Media.Ocr on Windows, Vision on macOS, and the `tesseract` command on
//! Linux (installed separately; Linux has no system OCR).
//!
//! `recognize` blocks for a few hundred milliseconds; call it off the UI thread.

use image::RgbaImage;

/// The text in `image`, one line per recognized line. Small captures are enlarged first: every
/// engine reads screen-sized text far better at twice the size.
pub fn recognize(image: &RgbaImage) -> Result<String, String> {
    let span = crate::debug::span("ocr.system");
    let (src_w, src_h) = image.dimensions();
    let enlarged;
    let did_enlarge = src_w < 1200 && src_h < 1200;
    let image = if did_enlarge {
        enlarged = image::imageops::resize(
            image,
            src_w * 2,
            src_h * 2,
            image::imageops::FilterType::CatmullRom,
        );
        &enlarged
    } else {
        image
    };
    let result = platform::recognize(image).map(|text| text.trim().to_owned());
    span.finish_with(|| format!("{src_w}x{src_h} enlarged={did_enlarge} ok={}", result.is_ok()));
    result
}

#[cfg(windows)]
mod platform {
    use image::RgbaImage;
    use windows::{
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::OcrEngine,
        Storage::Streams::DataWriter,
        Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize},
    };

    pub fn recognize(image: &RgbaImage) -> Result<String, String> {
        let error = |e: windows::core::Error| e.message().to_string();
        // Runs on a worker thread, which needs the Windows Runtime before using it.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| {
            "Windows has no text recognition for your languages. Add one under Settings > Time & language > Language.".to_owned()
        })?;
        let max = OcrEngine::MaxImageDimension().map_err(error)?;
        let fitted;
        let image = if image.width() > max || image.height() > max {
            let k = max as f32 / image.width().max(image.height()) as f32;
            fitted = image::imageops::resize(
                image,
                (image.width() as f32 * k) as u32,
                (image.height() as f32 * k) as u32,
                image::imageops::FilterType::Triangle,
            );
            &fitted
        } else {
            image
        };
        let mut bgra = image.as_raw().clone();
        for pixel in bgra.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let writer = DataWriter::new().map_err(error)?;
        writer.WriteBytes(&bgra).map_err(error)?;
        let buffer = writer.DetachBuffer().map_err(error)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            image.width() as i32,
            image.height() as i32,
        )
        .map_err(error)?;
        let result = engine.RecognizeAsync(&bitmap).map_err(error)?.get().map_err(error)?;
        let mut lines = Vec::new();
        for line in result.Lines().map_err(error)? {
            lines.push(line.Text().map_err(error)?.to_string());
        }
        Ok(lines.join("\n"))
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use image::RgbaImage;
    use objc2::{AnyThread, rc::Retained};
    use objc2_foundation::{NSArray, NSData, NSDictionary};
    use objc2_vision::{
        VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
    };

    pub fn recognize(image: &RgbaImage) -> Result<String, String> {
        let mut png = Vec::new();
        crate::render::write_png(image, &mut png)
            .map_err(|e| e.to_string())?;
        let data = NSData::with_bytes(&png);
        let handler = VNImageRequestHandler::initWithData_options(
            VNImageRequestHandler::alloc(),
            &data,
            &NSDictionary::new(),
        );
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setUsesLanguageCorrection(true);
        let requests: Retained<NSArray<VNRequest>> =
            NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(request.clone()))]);
        handler
            .performRequests_error(&requests)
            .map_err(|e| e.localizedDescription().to_string())?;
        let mut lines = Vec::new();
        if let Some(results) = request.results() {
            for observation in results.iter() {
                if let Some(best) = observation.topCandidates(1).firstObject() {
                    lines.push(best.string().to_string());
                }
            }
        }
        Ok(lines.join("\n"))
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use image::RgbaImage;
    use std::io::Write;
    use std::process::{Command, Stdio};

    pub fn recognize(image: &RgbaImage) -> Result<String, String> {
        let mut png = Vec::new();
        crate::render::write_png(image, &mut png)
            .map_err(|e| e.to_string())?;
        let mut child = Command::new("tesseract")
            .args(["-", "-", "--psm", "6"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Text recognition needs Tesseract: install the tesseract-ocr package.".to_owned())?;
        child
            .stdin
            .take()
            .ok_or("tesseract has no input")?
            .write_all(&png)
            .map_err(|e| e.to_string())?;
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err("tesseract could not read the image".into());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

#[cfg(test)]
mod tests {
    /// Recognizes text in an image on disk: `ENQUADRE_OCR_IMAGE=path cargo test ocr -- --nocapture`.
    /// Skipped without the variable, since it needs the platform engine.
    #[test]
    fn recognizes_a_sample() {
        let Ok(path) = std::env::var("ENQUADRE_OCR_IMAGE") else {
            return;
        };
        let image = image::open(path).unwrap().to_rgba8();
        let text = super::recognize(&image).unwrap();
        println!("OCR:\n{text}");
        assert!(!text.is_empty());
    }
}
