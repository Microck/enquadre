//! PII auto-redaction orchestrator combining Tier 0 pure-std deterministic detection with
//! the optional pure-Rust `enquadre-pii` helper (`newmean-ai/pii-small` Q4 NER + `rxing` QR
//! + `qppocr` per-character OCR quads when PaddleOCR models are installed).

pub mod detect;
pub mod pack;

pub use detect::PiiCategory;
pub use pack::package;

use crate::edit::{Kind, Layout, Orient, Rect, RedactStyle, Shape, map_detection_box};
use crate::ocr::OcrBox;
use crate::settings::{OcrEngine, PiiMode};
use image::RgbaImage;
use std::sync::atomic::{AtomicBool, Ordering};

/// Safety margin (in detection-render pixels) added around each detected PII box so glyph
/// overhangs and anti-aliased edges stay fully covered.
pub const REDACTION_PAD_PX: f32 = 3.0;

#[derive(Clone, Debug)]
pub struct ScanOutcome {
    /// Source-space rects ready to insert as opaque `Kind::Redact(..., RedactStyle::Black, ...)`.
    pub rects: Vec<Rect>,
    /// Total PII boxes detected before skipping boxes already covered by existing redactions.
    pub total_detected: usize,
    pub used_ner: bool,
    pub qr_count: usize,
    /// True when text OCR was unavailable and only QR detection ran through the helper.
    pub ocr_unavailable: bool,
}

/// Runs PII detection on a clean `render_for_detection()` image and returns source-space rects
/// filtered against `existing_shapes` so already-redacted areas are not duplicated.
pub struct ScanTarget<'a> {
    pub image: &'a RgbaImage,
    pub orient: Orient,
    pub layout: Layout,
    pub existing_shapes: &'a [Shape],
}

pub fn scan_image(
    target: ScanTarget<'_>,
    mode: PiiMode,
    ocr_engine: Option<OcrEngine>,
    cancel: &AtomicBool,
) -> Result<ScanOutcome, String> {
    let ScanTarget { image, orient, layout, existing_shapes } = target;
    let span = crate::debug::span("pii.scan");
    let run = || -> Result<ScanOutcome, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Scan cancelled.".into());
        }

        let pkg = pack::package();
        let helper_path = pkg
            .and_then(|p| p.helper_executable(false, Some(cancel)).ok())
            .or_else(|| pack::find_local_helper(None));
        let model_dir = match mode {
            PiiMode::Model => pack::model_installed().then(pack::model_folder),
            PiiMode::Basic => None,
        };

        if cancel.load(Ordering::Relaxed) {
            return Err("Scan cancelled.".into());
        }

        // Reuse installed PP-OCRv6 models via qppocr inside enquadre-pii for char-level quads
        // when PaddleOCR is installed (or selected). Otherwise use native OS OCR word boxes.
        let paddle_dir = crate::paddle::package().and_then(|p| p.models_dir());
        let use_paddle_helper = helper_path.is_some()
            && paddle_dir.is_some()
            && ocr_engine != Some(OcrEngine::System);

        let mut ocr_result = None;
        let mut ner_spans = Vec::new();
        let mut qr_boxes = Vec::new();
        let mut ocr_error: Option<String> = None;
        let mut used_ner = false;

        if use_paddle_helper && let Some(helper) = helper_path.as_deref() {
            match pack::run_helper(
                helper,
                image,
                model_dir.as_deref(),
                paddle_dir.as_deref(),
                None,
                Some(cancel),
            ) {
                Ok(out) => {
                    used_ner = model_dir.is_some();
                    ocr_result = out.ocr;
                    ner_spans = out.ner_spans;
                    qr_boxes = out.qr_boxes;
                }
                Err(err) => ocr_error = Some(err),
            }
        }

        // Native OS OCR path (Windows.Media.Ocr / macOS Vision / Linux Tesseract TSV).
        if ocr_result.is_none() {
            match crate::ocr::recognize_structured(image) {
                Ok(ocr) => {
                    let (indexed_text, _) = detect::build_indexed_text(&ocr);
                    if let Some(helper) = helper_path.as_deref() {
                        let text_arg = model_dir.as_ref().map(|_| indexed_text.as_str());
                        if let Ok(out) = pack::run_helper(
                            helper,
                            image,
                            model_dir.as_deref(),
                            None,
                            text_arg,
                            Some(cancel),
                        ) {
                            used_ner = model_dir.is_some();
                            ner_spans = out.ner_spans;
                            qr_boxes = out.qr_boxes;
                        }
                    }
                    ocr_result = Some(ocr);
                }
                Err(err) => {
                    // System OCR failed (for example Linux without Tesseract). Fall back to
                    // PaddleOCR via the helper if not already attempted, or still run QR-only
                    // detection when the helper is installed.
                    if let Some(helper) = helper_path.as_deref() {
                        let fallback_paddle = if use_paddle_helper { None } else { paddle_dir.as_deref() };
                        let fallback_model = fallback_paddle.and(model_dir.as_deref());
                        if let Ok(out) = pack::run_helper(
                            helper,
                            image,
                            fallback_model,
                            fallback_paddle,
                            None,
                            Some(cancel),
                        ) {
                            if fallback_paddle.is_some() {
                                used_ner = fallback_model.is_some();
                                ocr_result = out.ocr;
                                ner_spans = out.ner_spans;
                            }
                            qr_boxes = out.qr_boxes;
                        }
                    }
                    if ocr_result.is_none() {
                        ocr_error = Some(err);
                    }
                }
            }
        }

        if cancel.load(Ordering::Relaxed) {
            return Err("Scan cancelled.".into());
        }

        if ocr_result.is_none() && qr_boxes.is_empty() {
            return Err(ocr_error.unwrap_or_else(|| "Text recognition is unavailable on this device.".into()));
        }

        let ocr_unavailable = ocr_result.is_none();
        let mut all_boxes = Vec::new();
        if let Some(ocr) = ocr_result {
            let (text, word_index) = detect::build_indexed_text(&ocr);
            let det_spans = detect::scan_deterministic(&text);
            let fused = detect::merge_hybrid(&text, det_spans, ner_spans);

            all_boxes.extend(detect::project_spans_to_boxes(&ocr, &word_index, &fused));
            all_boxes.extend(detect::scan_ocr_2d(&ocr));
        }
        let qr_count = qr_boxes.len();
        all_boxes.extend(qr_boxes);
        let merged = detect::merge_boxes(all_boxes);

        let mut rects = Vec::with_capacity(merged.len());
        let mut total_detected = 0usize;
        for item in merged {
            let b: OcrBox = item.bbox;
            let pad = if item.category == PiiCategory::Qr { 2.0 } else { REDACTION_PAD_PX };
            let out_rect = Rect {
                x: b.x0,
                y: b.y0,
                w: b.x1 - b.x0,
                h: b.y1 - b.y0,
            };
            let Some(source_rect) = map_detection_box(out_rect, orient, layout, pad) else {
                continue;
            };
            total_detected += 1;
            if already_covered(source_rect, existing_shapes) {
                continue;
            }
            rects.push(source_rect);
        }

        Ok(ScanOutcome {
            rects,
            total_detected,
            used_ner,
            qr_count,
            ocr_unavailable,
        })
    };
    let result = run();
    span.finish_with(|| match &result {
        Ok(out) => format!(
            "{}x{} hits={} qr={} ner={}",
            image.width(),
            image.height(),
            out.rects.len(),
            out.qr_count,
            out.used_ner
        ),
        Err(_) => format!("{}x{} ok=false", image.width(), image.height()),
    });
    result
}

fn rect_contains(outer: Rect, inner: Rect) -> bool {
    const EPS: f32 = 0.01;
    outer.x <= inner.x + EPS
        && outer.y <= inner.y + EPS
        && outer.right() + EPS >= inner.right()
        && outer.bottom() + EPS >= inner.bottom()
}

fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

/// Returns true only when an existing opaque `Black` redaction completely contains `candidate`
/// and no later pasted image layer or neighbor-sampling filter paints over it.
fn already_covered(candidate: Rect, shapes: &[Shape]) -> bool {
    for shape in shapes.iter().rev() {
        match shape.kind {
            Kind::Redact(r, RedactStyle::Black, _, false) if rect_contains(r, candidate) => {
                return true;
            }
            Kind::Image(r, _) if rects_overlap(r, candidate) => {
                return false;
            }
            Kind::Redact(r, style, _, false)
                if style != RedactStyle::Black && rects_overlap(r, candidate) =>
            {
                return false;
            }
            Kind::Redact(r, style, _, true)
                if style != RedactStyle::Black && !rect_contains(r, candidate) =>
            {
                return false;
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Layer;
    use std::sync::Arc;

    fn redact_shape(rect: Rect, style: RedactStyle, outside: bool) -> Shape {
        Shape {
            crop_with_source: false,
            kind: Kind::Redact(rect, style, 0.5, outside),
            color: [0; 3],
            size: 0.,
        }
    }

    fn image_shape(rect: Rect) -> Shape {
        Shape {
            crop_with_source: false,
            kind: Kind::Image(rect, Layer(Arc::new(RgbaImage::new(4, 4)))),
            color: [0; 3],
            size: 0.,
        }
    }

    #[test]
    fn only_complete_unobscured_opaque_black_coverage_suppresses_redaction() {
        let target = Rect { x: 10., y: 20., w: 100., h: 20. };

        // Blur, Pixelate, and inverted ("outside") black shapes never count as opaque coverage.
        let non_opaque = vec![
            redact_shape(target, RedactStyle::Blur, false),
            redact_shape(target, RedactStyle::Pixelate, false),
            redact_shape(target, RedactStyle::Black, true),
        ];
        assert!(!already_covered(target, &non_opaque));

        // Partial opaque black coverage (80% width) must not suppress the full target.
        let partial = [redact_shape(
            Rect { x: 10., y: 20., w: 80., h: 20. },
            RedactStyle::Black,
            false,
        )];
        assert!(!already_covered(target, &partial));

        // Exact or strictly enclosing opaque black coverage suppresses duplicates.
        let exact = [redact_shape(target, RedactStyle::Black, false)];
        assert!(already_covered(target, &exact));

        let enclosing = [redact_shape(
            Rect { x: 5., y: 15., w: 120., h: 30. },
            RedactStyle::Black,
            false,
        )];
        assert!(already_covered(target, &enclosing));

        // A later pasted image layer overlapping the black box invalidates earlier coverage.
        let uncovered_by_image = [
            redact_shape(target, RedactStyle::Black, false),
            image_shape(Rect { x: 50., y: 15., w: 80., h: 30. }),
        ];
        assert!(!already_covered(target, &uncovered_by_image));

        // A non-overlapping image layer elsewhere leaves coverage intact.
        let disjoint_image = [
            redact_shape(target, RedactStyle::Black, false),
            image_shape(Rect { x: 200., y: 200., w: 40., h: 40. }),
        ];
        assert!(already_covered(target, &disjoint_image));

        // A topmost black redaction added above the image layer restores coverage.
        let re_covered = [
            redact_shape(target, RedactStyle::Black, false),
            image_shape(Rect { x: 50., y: 15., w: 80., h: 30. }),
            redact_shape(target, RedactStyle::Black, false),
        ];
        assert!(already_covered(target, &re_covered));

        // A later Blur painted over an earlier Black redaction invalidates coverage.
        let blurred_over = [
            redact_shape(target, RedactStyle::Black, false),
            redact_shape(Rect { x: 0., y: 10., w: 120., h: 40. }, RedactStyle::Blur, false),
        ];
        assert!(!already_covered(target, &blurred_over));
    }
}
