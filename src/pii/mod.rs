//! PII auto-redaction orchestrator combining Tier 0 pure-std deterministic detection with
//! the optional pure-Rust `enquadre-pii` helper (`newmean-ai/pii-small` Q4 NER + `rxing` QR
//! + `qppocr` per-character OCR quads when PaddleOCR models are installed).

pub mod detect;
pub mod pack;

pub use detect::PiiCategory;
pub use pack::package;

use crate::edit::{Kind, Layout, Orient, Rect, Shape, map_detection_box};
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
        let (model_dir, helper_path) = match mode {
            PiiMode::Model => {
                let model_dir = pack::model_installed().then(pack::model_folder);
                let helper = pkg
                    .and_then(|p| p.helper_executable(false, Some(cancel)).ok())
                    .or_else(|| pack::find_local_helper(None));
                (model_dir, helper)
            }
            PiiMode::Basic => (None, pack::find_local_helper(None)),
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
                    // If system OCR is missing (e.g., Linux without Tesseract), still check QR
                    // if helper is present, or surface the honest OCR error.
                    if let Some(helper) = helper_path.as_deref()
                        && let Some(pdir) = paddle_dir.as_deref()
                        && let Ok(out) = pack::run_helper(
                            helper,
                            image,
                            model_dir.as_deref(),
                            Some(pdir),
                            None,
                            Some(cancel),
                        )
                    {
                        used_ner = model_dir.is_some();
                        ocr_result = out.ocr;
                        ner_spans = out.ner_spans;
                        qr_boxes = out.qr_boxes;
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

        let Some(ocr) = ocr_result else {
            return Err(ocr_error.unwrap_or_else(|| "Text recognition is unavailable on this device.".into()));
        };

        let (text, word_index) = detect::build_indexed_text(&ocr);
        let det_spans = detect::scan_deterministic(&text);
        let fused = detect::merge_hybrid(&text, det_spans, ner_spans);

        let mut all_boxes = detect::project_spans_to_boxes(&ocr, &word_index, &fused);
        all_boxes.extend(detect::scan_ocr_2d(&ocr));
        let qr_count = qr_boxes.len();
        all_boxes.extend(qr_boxes);
        let merged = detect::merge_boxes(all_boxes);

        let existing_redacts: Vec<Rect> = existing_shapes
            .iter()
            .filter_map(|s| match s.kind {
                Kind::Redact(r, _, _, false) => Some(r),
                _ => None,
            })
            .collect();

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
            if already_covered(source_rect, &existing_redacts) {
                continue;
            }
            rects.push(source_rect);
        }

        Ok(ScanOutcome {
            rects,
            total_detected,
            used_ner,
            qr_count,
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

fn already_covered(candidate: Rect, existing: &[Rect]) -> bool {
    let cand_area = (candidate.w * candidate.h).max(1.);
    existing.iter().any(|r| {
        let ix0 = candidate.x.max(r.x);
        let iy0 = candidate.y.max(r.y);
        let ix1 = candidate.right().min(r.right());
        let iy1 = candidate.bottom().min(r.bottom());
        if ix1 <= ix0 || iy1 <= iy0 {
            return false;
        }
        ((ix1 - ix0) * (iy1 - iy0)) / cand_area >= 0.75
    })
}
