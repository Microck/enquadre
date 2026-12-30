//! Text recognition with the operating system's own engine, so nothing heavy ships with
//! Enquadre: Windows.Media.Ocr on Windows, Vision on macOS, and the `tesseract` command on
//! Linux (installed separately; Linux has no system OCR).
//!
//! `recognize` and `recognize_structured` block for a few hundred milliseconds; call them off
//! the UI thread.

use image::RgbaImage;
use std::sync::atomic::{AtomicBool, Ordering};

/// Axis-aligned bounding box in pixel coordinates (top-left origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OcrBox {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl OcrBox {
    pub fn from_xywh(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            x0: x,
            y0: y,
            x1: x + w.max(0.),
            y1: y + h.max(0.),
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    pub fn scale(self, sx: f32, sy: f32, max_w: f32, max_h: f32) -> Self {
        Self {
            x0: (self.x0 * sx).clamp(0., max_w),
            y0: (self.y0 * sy).clamp(0., max_h),
            x1: (self.x1 * sx).clamp(0., max_w),
            y1: (self.y1 * sy).clamp(0., max_h),
        }
    }

    #[cfg(any(target_os = "macos", test))]
    pub fn pad(self, px: f32, max_w: f32, max_h: f32) -> Self {
        Self {
            x0: (self.x0 - px).clamp(0., max_w),
            y0: (self.y0 - px).clamp(0., max_h),
            x1: (self.x1 + px).clamp(0., max_w),
            y1: (self.y1 + px).clamp(0., max_h),
        }
    }

    pub fn is_valid(self) -> bool {
        self.x1 > self.x0 && self.y1 > self.y0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OcrChar {
    pub ch: char,
    pub bbox: OcrBox,
    pub confidence: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OcrWord {
    pub text: String,
    pub bbox: OcrBox,
    pub confidence: Option<f32>,
    pub chars: Vec<OcrChar>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OcrLine {
    pub text: String,
    pub bbox: OcrBox,
    pub confidence: Option<f32>,
    pub words: Vec<OcrWord>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OcrResult {
    pub width: u32,
    pub height: u32,
    pub lines: Vec<OcrLine>,
}

impl OcrResult {
    pub fn plain_text(&self) -> String {
        self.lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_owned()
    }

    pub fn scale(&mut self, target_w: u32, target_h: u32) {
        if self.width == 0 || self.height == 0 || (self.width == target_w && self.height == target_h) {
            self.width = target_w;
            self.height = target_h;
            return;
        }
        let sx = target_w as f32 / self.width as f32;
        let sy = target_h as f32 / self.height as f32;
        let (mw, mh) = (target_w as f32, target_h as f32);
        for line in &mut self.lines {
            line.bbox = line.bbox.scale(sx, sy, mw, mh);
            for word in &mut line.words {
                word.bbox = word.bbox.scale(sx, sy, mw, mh);
                for ch in &mut word.chars {
                    ch.bbox = ch.bbox.scale(sx, sy, mw, mh);
                }
            }
        }
        self.width = target_w;
        self.height = target_h;
    }
}

/// The text in `image`, one line per recognized line. Small captures are enlarged first: every
/// engine reads screen-sized text far better at twice the size.
pub fn recognize(image: &RgbaImage) -> Result<String, String> {
    recognize_structured(image).map(|result| result.plain_text())
}

/// Structured lines and word boxes in the coordinate space of `image`.
pub fn recognize_structured(image: &RgbaImage) -> Result<OcrResult, String> {
    recognize_structured_cancellable(image, None)
}

/// Structured lines and word boxes in the coordinate space of `image`, checking `cancel` before
/// heavy work and killing the Linux `tesseract` child immediately when cancelled.
pub fn recognize_structured_cancellable(
    image: &RgbaImage,
    cancel: Option<&AtomicBool>,
) -> Result<OcrResult, String> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err("Scan cancelled.".into());
    }
    let span = crate::debug::span("ocr.system");
    let (src_w, src_h) = image.dimensions();
    let enlarged;
    let did_enlarge = src_w < 1200 && src_h < 1200;
    let input = if did_enlarge {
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
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        span.finish_with(|| format!("{src_w}x{src_h} cancelled=true"));
        return Err("Scan cancelled.".into());
    }
    let mut result = platform::recognize(input, cancel);
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        result = Err("Scan cancelled.".into());
    }
    if let Ok(ocr) = &mut result
        && did_enlarge
    {
        ocr.scale(src_w, src_h);
    }
    span.finish_with(|| format!("{src_w}x{src_h} enlarged={did_enlarge} ok={}", result.is_ok()));
    result
}

/// Rotates `bbox` clockwise by `angle_deg` around the center of a `width` x `height` image,
/// returning the enclosing axis-aligned box clamped to image bounds.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn rotate_box_about_center(bbox: OcrBox, angle_deg: f64, width: f32, height: f32) -> OcrBox {
    if angle_deg.abs() < 1e-4 {
        return bbox;
    }
    let rad = angle_deg.to_radians();
    let (sin, cos) = (rad.sin() as f32, rad.cos() as f32);
    let (cx, cy) = (width * 0.5, height * 0.5);
    let corners = [
        (bbox.x0, bbox.y0),
        (bbox.x1, bbox.y0),
        (bbox.x1, bbox.y1),
        (bbox.x0, bbox.y1),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (x, y) in corners {
        let dx = x - cx;
        let dy = y - cy;
        let rx = cx + dx * cos - dy * sin;
        let ry = cy + dx * sin + dy * cos;
        min_x = min_x.min(rx);
        min_y = min_y.min(ry);
        max_x = max_x.max(rx);
        max_y = max_y.max(ry);
    }
    OcrBox {
        x0: min_x.clamp(0., width),
        y0: min_y.clamp(0., height),
        x1: max_x.clamp(0., width),
        y1: max_y.clamp(0., height),
    }
}

/// Splits `text` into non-whitespace words paired with their UTF-16 `(location, length)` ranges
/// for macOS Vision's `boundingBoxForRange:error:`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn utf16_word_ranges(text: &str) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut utf16 = 0usize;
    let mut word_start_byte: Option<usize> = None;
    let mut word_start_u16 = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        let len16 = ch.len_utf16();
        if ch.is_whitespace() {
            if let Some(start) = word_start_byte.take() {
                out.push((text[start..byte_idx].to_owned(), word_start_u16, utf16 - word_start_u16));
            }
        } else if word_start_byte.is_none() {
            word_start_byte = Some(byte_idx);
            word_start_u16 = utf16;
        }
        utf16 += len16;
    }
    if let Some(start) = word_start_byte {
        out.push((text[start..].to_owned(), word_start_u16, utf16 - word_start_u16));
    }
    out
}

/// Parses `tesseract - - --psm 6 tsv` output into level-5 word boxes grouped by line.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn parse_tesseract_tsv(tsv: &str, width: u32, height: u32) -> OcrResult {
    let mut line_keys: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut line_words: Vec<Vec<OcrWord>> = Vec::new();

    for row in tsv.lines().skip(1) {
        let mut cols = row.split('\t');
        let Some(level) = cols.next().and_then(|s| s.parse::<i32>().ok()) else { continue };
        if level != 5 {
            continue;
        }
        let Some(page) = cols.next().and_then(|s| s.parse::<i32>().ok()) else { continue };
        let Some(block) = cols.next().and_then(|s| s.parse::<i32>().ok()) else { continue };
        let Some(par) = cols.next().and_then(|s| s.parse::<i32>().ok()) else { continue };
        let Some(line) = cols.next().and_then(|s| s.parse::<i32>().ok()) else { continue };
        let _word_num = cols.next();
        let Some(left) = cols.next().and_then(|s| s.parse::<f32>().ok()) else { continue };
        let Some(top) = cols.next().and_then(|s| s.parse::<f32>().ok()) else { continue };
        let Some(w) = cols.next().and_then(|s| s.parse::<f32>().ok()) else { continue };
        let Some(h) = cols.next().and_then(|s| s.parse::<f32>().ok()) else { continue };
        let conf = cols
            .next()
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|c| *c >= 0.)
            .map(|c| (c / 100.).clamp(0., 1.));
        // Text is the final column; preserve any stray tabs inside it just in case.
        let text = cols.collect::<Vec<_>>().join("\t");
        let text = text.trim();
        if text.is_empty() || w <= 0. || h <= 0. {
            continue;
        }
        let bbox = OcrBox::from_xywh(left, top, w, h).scale(1., 1., width as f32, height as f32);
        if !bbox.is_valid() {
            continue;
        }
        let word = OcrWord {
            text: text.to_owned(),
            bbox,
            confidence: conf,
            chars: Vec::new(),
        };
        let key = (page, block, par, line);
        if let Some(pos) = line_keys.iter().position(|k| *k == key) {
            line_words[pos].push(word);
        } else {
            line_keys.push(key);
            line_words.push(vec![word]);
        }
    }

    let lines = line_words
        .into_iter()
        .filter(|words| !words.is_empty())
        .map(|words| {
            let mut bbox = words[0].bbox;
            let mut conf_sum = 0.0f32;
            let mut conf_count = 0u32;
            for w in &words {
                bbox = bbox.union(w.bbox);
                if let Some(c) = w.confidence {
                    conf_sum += c;
                    conf_count += 1;
                }
            }
            let text = words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
            OcrLine {
                text,
                bbox,
                confidence: (conf_count > 0).then(|| conf_sum / conf_count as f32),
                words,
            }
        })
        .collect();

    OcrResult {
        width,
        height,
        lines,
    }
}

#[cfg(windows)]
mod platform {
    use super::{OcrBox, OcrLine, OcrResult, OcrWord, rotate_box_about_center};
    use image::RgbaImage;
    use windows::{
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::OcrEngine,
        Storage::Streams::DataWriter,
        Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize},
    };

    pub fn recognize(
        image: &RgbaImage,
        _cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<OcrResult, String> {
        let error = |e: windows::core::Error| e.message().to_string();
        // Runs on a worker thread, which needs the Windows Runtime before using it.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| {
            "Windows has no text recognition for your languages. Add one under Settings > Time & language > Language.".to_owned()
        })?;
        let (pre_w, pre_h) = image.dimensions();
        let max = OcrEngine::MaxImageDimension().map_err(error)?;
        let fitted;
        let input = if pre_w > max || pre_h > max {
            let k = max as f32 / pre_w.max(pre_h) as f32;
            fitted = image::imageops::resize(
                image,
                (pre_w as f32 * k).max(1.) as u32,
                (pre_h as f32 * k).max(1.) as u32,
                image::imageops::FilterType::Triangle,
            );
            &fitted
        } else {
            image
        };
        let (fit_w, fit_h) = input.dimensions();
        let mut bgra = input.as_raw().clone();
        for pixel in bgra.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let writer = DataWriter::new().map_err(error)?;
        writer.WriteBytes(&bgra).map_err(error)?;
        let buffer = writer.DetachBuffer().map_err(error)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            fit_w as i32,
            fit_h as i32,
        )
        .map_err(error)?;
        let result = engine.RecognizeAsync(&bitmap).map_err(error)?.get().map_err(error)?;
        let angle = result
            .TextAngle()
            .ok()
            .and_then(|value| value.Value().ok())
            .unwrap_or(0.0);
        let mut lines = Vec::new();
        for line in result.Lines().map_err(error)? {
            let line_text = line.Text().map_err(error)?.to_string();
            let mut words = Vec::new();
            let mut line_box: Option<OcrBox> = None;
            for word in line.Words().map_err(error)? {
                let text = word.Text().map_err(error)?.to_string();
                let r = word.BoundingRect().map_err(error)?;
                let bbox = rotate_box_about_center(
                    OcrBox::from_xywh(r.X, r.Y, r.Width, r.Height),
                    angle,
                    fit_w as f32,
                    fit_h as f32,
                );
                if bbox.is_valid() {
                    line_box = Some(match line_box {
                        Some(acc) => acc.union(bbox),
                        None => bbox,
                    });
                    words.push(OcrWord {
                        text,
                        bbox,
                        confidence: None,
                        chars: Vec::new(),
                    });
                }
            }
            if let Some(bbox) = line_box {
                lines.push(OcrLine {
                    text: line_text,
                    bbox,
                    confidence: None,
                    words,
                });
            }
        }
        let mut out = OcrResult {
            width: fit_w,
            height: fit_h,
            lines,
        };
        if fit_w != pre_w || fit_h != pre_h {
            out.scale(pre_w, pre_h);
        }
        Ok(out)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{OcrBox, OcrLine, OcrResult, OcrWord, utf16_word_ranges};
    use image::RgbaImage;
    use objc2::{AnyThread, rc::Retained};
    use objc2_foundation::{NSArray, NSData, NSDictionary, NSRange};
    use objc2_vision::{
        VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
    };

    fn vision_box(rect: objc2_core_foundation::CGRect, w: f32, h: f32) -> OcrBox {
        let x0 = (rect.origin.x as f32) * w;
        let y0 = (1.0 - rect.origin.y as f32 - rect.size.height as f32) * h;
        let bw = (rect.size.width as f32) * w;
        let bh = (rect.size.height as f32) * h;
        OcrBox::from_xywh(x0, y0, bw, bh).pad(1.5, w, h)
    }

    pub fn recognize(
        image: &RgbaImage,
        _cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<OcrResult, String> {
        let (w, h) = image.dimensions();
        let (wf, hf) = (w as f32, h as f32);
        let mut png = Vec::new();
        crate::render::write_png(image, &mut png).map_err(|e| e.to_string())?;
        let data = NSData::with_bytes(&png);
        let handler = VNImageRequestHandler::initWithData_options(
            VNImageRequestHandler::alloc(),
            &data,
            &NSDictionary::new(),
        );
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setUsesLanguageCorrection(true);
        // Default 1/32 misses small ~14-16 px UI text on 1080p captures.
        request.setMinimumTextHeight(0.0);
        let requests: Retained<NSArray<VNRequest>> =
            NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(request.clone()))]);
        handler
            .performRequests_error(&requests)
            .map_err(|e| e.localizedDescription().to_string())?;
        let mut lines = Vec::new();
        if let Some(results) = request.results() {
            for observation in results.iter() {
                let Some(best) = observation.topCandidates(1).firstObject() else { continue };
                let text = best.string().to_string();
                let confidence = Some(best.confidence());
                let obs_box = vision_box(unsafe { observation.boundingBox() }, wf, hf);
                let mut words = Vec::new();
                let mut line_box: Option<OcrBox> = None;
                for (word_text, loc, len) in utf16_word_ranges(&text) {
                    let range = NSRange::new(loc, len);
                    let bbox = unsafe { best.boundingBoxForRange_error(range) }
                        .ok()
                        .map(|rect_obs| vision_box(unsafe { rect_obs.boundingBox() }, wf, hf))
                        .unwrap_or(obs_box);
                    if bbox.is_valid() {
                        line_box = Some(match line_box {
                            Some(acc) => acc.union(bbox),
                            None => bbox,
                        });
                        words.push(OcrWord {
                            text: word_text,
                            bbox,
                            confidence,
                            chars: Vec::new(),
                        });
                    }
                }
                let bbox = line_box.unwrap_or(obs_box);
                if !text.trim().is_empty() && bbox.is_valid() {
                    lines.push(OcrLine {
                        text,
                        bbox,
                        confidence,
                        words,
                    });
                }
            }
        }
        Ok(OcrResult {
            width: w,
            height: h,
            lines,
        })
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{OcrResult, parse_tesseract_tsv};
    use image::RgbaImage;
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    pub fn recognize(image: &RgbaImage, cancel: Option<&AtomicBool>) -> Result<OcrResult, String> {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err("Scan cancelled.".into());
        }
        let mut png = Vec::new();
        crate::render::write_png(image, &mut png).map_err(|e| e.to_string())?;
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err("Scan cancelled.".into());
        }
        let mut child = Command::new("tesseract")
            .args(["-", "-", "--psm", "6", "tsv"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Text recognition needs Tesseract: install the tesseract-ocr package.".to_owned())?;
        let mut stdin = child.stdin.take().ok_or("tesseract has no input")?;
        let write_thread = std::thread::spawn(move || stdin.write_all(&png));
        let mut stdout_pipe = child.stdout.take().ok_or("tesseract has no output")?;
        let stdout_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stdout_pipe.read_to_end(&mut buf);
            buf
        });

        let status = loop {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = write_thread.join();
                let _ = stdout_thread.join();
                return Err("Scan cancelled.".into());
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = write_thread.join();
                    let _ = stdout_thread.join();
                    return Err(e.to_string());
                }
            }
        };

        let _ = write_thread.join();
        let stdout = stdout_thread.join().unwrap_or_default();
        if !status.success() {
            return Err("tesseract could not read the image".into());
        }
        let tsv = String::from_utf8_lossy(&stdout);
        Ok(parse_tesseract_tsv(&tsv, image.width(), image.height()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tesseract_tsv_level_5_words_into_lines() {
        let tsv = "level	page_num	block_num	par_num	line_num	word_num	left	top	width	height	conf	text
1	1	0	0	0	0	0	0	400	200	-1	
4	1	1	1	1	0	20	30	200	20	-1	
5	1	1	1	1	1	20	30	60	20	96.5	Marcos
5	1	1	1	1	2	90	30	70	20	94.0	García
5	1	1	1	2	1	20	60	180	20	91.0	marcos@example.es
5	1	1	1	2	2	210	60	0	20	-1	   
";
        let mut parsed = parse_tesseract_tsv(tsv, 400, 200);
        assert_eq!(parsed.plain_text(), "Marcos García\nmarcos@example.es");
        assert_eq!(parsed.lines.len(), 2);
        assert_eq!(parsed.lines[0].words.len(), 2);
        assert_eq!(parsed.lines[0].bbox, OcrBox { x0: 20., y0: 30., x1: 160., y1: 50. });
        assert_eq!(parsed.lines[1].words[0].bbox, OcrBox { x0: 20., y0: 60., x1: 200., y1: 80. });
        assert!((parsed.lines[0].words[0].confidence.unwrap() - 0.965).abs() < 1e-4);

        // Scaling back from a 2x enlarged OCR image restores exact original coordinates.
        parsed.scale(200, 100);
        assert_eq!(parsed.lines[0].bbox, OcrBox { x0: 10., y0: 15., x1: 80., y1: 25. });
        assert_eq!(parsed.lines[1].words[0].bbox, OcrBox { x0: 10., y0: 30., x1: 100., y1: 40. });
    }

    #[test]
    fn utf16_word_ranges_handle_accents_and_surrogate_pairs() {
        let ranges = utf16_word_ranges("Hola 😀 García  123");
        assert_eq!(
            ranges,
            vec![
                ("Hola".to_owned(), 0, 4),
                ("😀".to_owned(), 5, 2),
                ("García".to_owned(), 8, 6),
                ("123".to_owned(), 16, 3),
            ]
        );
    }

    #[test]
    fn ocr_box_pad_expands_and_clamps_to_bounds() {
        let mid = OcrBox::from_xywh(10., 20., 40., 15.).pad(1.5, 100., 80.);
        assert_eq!(mid, OcrBox { x0: 8.5, y0: 18.5, x1: 51.5, y1: 36.5 });
        let edge = OcrBox::from_xywh(0.5, 1.0, 99.0, 78.5).pad(1.5, 100., 80.);
        assert_eq!(edge, OcrBox { x0: 0., y0: 0., x1: 100., y1: 80. });
    }

    #[test]
    fn rotate_box_about_center_maps_90_degree_turn_accurately() {
        // Point (10..30, 10..20) in a 100x100 image rotated 90 deg clockwise around (50, 50)
        // maps (dx, dy) -> (-dy, dx): (-40..-20, -40..-30) -> (30..40, -40..-20) => x: 80..90, y: 10..30.
        let r = rotate_box_about_center(OcrBox { x0: 10., y0: 10., x1: 30., y1: 20. }, 90.0, 100., 100.);
        assert!((r.x0 - 80.).abs() < 1e-3 && (r.x1 - 90.).abs() < 1e-3, "{r:?}");
        assert!((r.y0 - 10.).abs() < 1e-3 && (r.y1 - 30.).abs() < 1e-3, "{r:?}");
    }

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
