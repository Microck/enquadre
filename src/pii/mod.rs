//! PII auto-redaction orchestrator combining Tier 0 pure-std deterministic detection with
//! the optional pure-Rust `enquadre-pii» helper (`newmean-ai/pii-small» Q4 NER + `rxing»
//! QR/1D barcode detection + `qppocr» per-character OCR quads when PaddleOCR models are installed).

pub mod cache;
pub mod detect;
mod fusion;
mod geometry;
pub mod pack;
mod secrets;
mod validators;

pub use cache::{
    CachedPiiScan, ClickStart, DetectionKey, PREWARM_HOVER_DELAY_MS, PiiSession, ScanOutcome,
    ScanSpec, can_use_ocr_cache, prewarm_eligible, visible_plain_text,
};
pub use pack::package;

use crate::ocr::OcrResult;
use crate::settings::{OcrEngine, PiiMode};
use image::RgbaImage;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

fn local_helper_path(cancel: Option<&AtomicBool>) -> Option<PathBuf> {
    pack::package()
        .and_then(|p| p.helper_executable(false, cancel).ok())
        .or_else(|| pack::find_local_helper(None))
}

/// Returns the OCR engine `run_scan» will prefer given the user's setting and installed packs.
pub fn preferred_ocr_engine(ocr_engine: Option<OcrEngine>) -> OcrEngine {
    let helper_available = local_helper_path(None).is_some();
    let paddle_available = crate::paddle::package().and_then(|p| p.models_dir()).is_some();
    if helper_available && paddle_available && ocr_engine != Some(OcrEngine::System) {
        OcrEngine::Paddle
    } else {
        OcrEngine::System
    }
}

/// Runs structured PaddleOCR via the local `enquadre-pii» helper (without QR/barcode scanning)
/// when both helper and PaddleOCR `small/» models are installed, returning `Ok(None)» when
/// callers should fall back to `crate::paddle::Package::recognize».
pub fn recognize_paddle_structured(
    image: &RgbaImage,
    cancel: Option<&AtomicBool>,
) -> Result<Option<OcrResult>, String> {
    let Some(helper) = local_helper_path(cancel) else {
        return Ok(None);
    };
    let Some(paddle_dir) = crate::paddle::package().and_then(|p| p.models_dir()) else {
        return Ok(None);
    };
    let out = pack::run_helper(&helper, image, None, Some(&paddle_dir), None, false, cancel)?;
    Ok(out.ocr)
}

/// Output of one background PII scan, returned to the UI thread for projection against live shapes.
#[derive(Clone, Debug)]
pub struct ScanExecution {
    pub scan: CachedPiiScan,
    pub ocr: Option<(OcrEngine, Arc<OcrResult>)>,
}

/// Runs PII detection on a clean `Editor::render_for_detection()» image, optionally reusing a
/// cached `OcrResult» when engine and key match.
///
/// In `PiiMode::Basic», `enquadre-pii» is never spawned for NER or QR/barcode detection (and is
/// never spawned at all when System OCR is selected or PaddleOCR is not installed).
pub fn run_scan(
    image: &RgbaImage,
    spec: ScanSpec,
    cached_ocr: Option<(OcrEngine, Arc<OcrResult>)>,
    cancel: &AtomicBool,
) -> Result<ScanExecution, String> {
    let span = crate::debug::span("pii.scan");
    let result = run_scan_inner(image, spec, cached_ocr, cancel);
    span.finish_with(|| match &result {
        Ok(exec) => format!(
            "{}x{} boxes={} qr={} ner={}",
            image.width(),
            image.height(),
            exec.scan.boxes.len(),
            exec.scan.qr_count,
            exec.scan.used_ner
        ),
        Err(_) => format!("{}x{} ok=false", image.width(), image.height()),
    });
    result
}

fn run_scan_inner(
    image: &RgbaImage,
    spec: ScanSpec,
    cached_ocr: Option<(OcrEngine, Arc<OcrResult>)>,
    cancel: &AtomicBool,
) -> Result<ScanExecution, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Scan cancelled.".into());
    }

    let want_enrichment = spec.mode == PiiMode::Model;
    let helper_path = local_helper_path(Some(cancel));
    let model_dir = match spec.mode {
        PiiMode::Model => pack::model_installed().then(pack::model_folder),
        PiiMode::Basic => None,
    };

    if cancel.load(Ordering::Relaxed) {
        return Err("Scan cancelled.".into());
    }

    // Reuse installed PP-OCRv6 models via qppocr inside enquadre-pii for char-level quads
    // when PaddleOCR is installed and not overridden to System OCR.
    let paddle_dir = crate::paddle::package().and_then(|p| p.models_dir());
    let use_paddle_helper = helper_path.is_some()
        && paddle_dir.is_some()
        && spec.engine != Some(OcrEngine::System);
    let want_engine = if use_paddle_helper {
        OcrEngine::Paddle
    } else {
        OcrEngine::System
    };

    let mut ocr_result: Option<(OcrEngine, Arc<OcrResult>)> = None;
    let mut indexed: Option<(String, Vec<detect::IndexedUnit>)> = None;
    let mut ner_spans = Vec::new();
    let mut qr_boxes = Vec::new();
    let mut ocr_error: Option<String> = None;
    let mut used_ner = false;
    let mut helper_failed = false;

    // Fast path: reuse a matching cached OcrResult from Copy text or an earlier scan.
    if let Some((eng, ocr)) = cached_ocr
        && eng == want_engine
    {
        if want_enrichment && let Some(helper) = helper_path.as_deref() {
            let (text, _) = indexed.get_or_insert_with(|| detect::build_indexed_text(&ocr));
            let text_arg = model_dir.as_ref().map(|_| text.as_str());
            match pack::run_helper(
                helper,
                image,
                model_dir.as_deref(),
                None,
                text_arg,
                true,
                Some(cancel),
            ) {
                Ok(out) => {
                    used_ner = model_dir.is_some();
                    ner_spans = out.ner_spans;
                    qr_boxes = out.qr_boxes;
                    helper_failed = false;
                }
                Err(_) => helper_failed = true,
            }
        }
        ocr_result = Some((eng, ocr));
    }

    if ocr_result.is_none()
        && use_paddle_helper
        && let Some(helper) = helper_path.as_deref()
    {
        match pack::run_helper(
            helper,
            image,
            model_dir.as_deref(),
            paddle_dir.as_deref(),
            None,
            want_enrichment,
            Some(cancel),
        ) {
            Ok(out) => {
                used_ner = model_dir.is_some();
                ocr_result = out.ocr.map(|o| (OcrEngine::Paddle, Arc::new(o)));
                ner_spans = out.ner_spans;
                qr_boxes = out.qr_boxes;
                helper_failed = false;
            }
            Err(err) => {
                helper_failed = true;
                ocr_error = Some(err);
            }
        }
    }

    // Native OS OCR path (Windows.Media.Ocr / macOS Vision / Linux Tesseract TSV).
    if ocr_result.is_none() && !cancel.load(Ordering::Relaxed) {
        match crate::ocr::recognize_structured_cancellable(image, Some(cancel)) {
            Ok(ocr) => {
                if want_enrichment && let Some(helper) = helper_path.as_deref() {
                    let (text, _) = indexed.get_or_insert_with(|| detect::build_indexed_text(&ocr));
                    let text_arg = model_dir.as_ref().map(|_| text.as_str());
                    match pack::run_helper(
                        helper,
                        image,
                        model_dir.as_deref(),
                        None,
                        text_arg,
                        true,
                        Some(cancel),
                    ) {
                        Ok(out) => {
                            used_ner = model_dir.is_some();
                            ner_spans = out.ner_spans;
                            qr_boxes = out.qr_boxes;
                            helper_failed = false;
                        }
                        Err(_) => helper_failed = true,
                    }
                } else {
                    // No helper enrichment requested (Basic mode or helper absent); clear any
                    // earlier PaddleOCR helper error because System OCR succeeded cleanly.
                    helper_failed = false;
                }
                ocr_result = Some((OcrEngine::System, Arc::new(ocr)));
            }
            Err(err) => {
                // System OCR failed (for example Linux without Tesseract). Fall back to
                // PaddleOCR via the helper if not already attempted, or run QR/barcode-only
                // detection in Model mode when the helper is installed.
                if !cancel.load(Ordering::Relaxed)
                    && let Some(helper) = helper_path.as_deref()
                {
                    let fallback_paddle = if use_paddle_helper { None } else { paddle_dir.as_deref() };
                    if fallback_paddle.is_some() || want_enrichment {
                        let fallback_model = fallback_paddle.and(model_dir.as_deref());
                        if let Ok(out) = pack::run_helper(
                            helper,
                            image,
                            fallback_model,
                            fallback_paddle,
                            None,
                            want_enrichment,
                            Some(cancel),
                        ) {
                            if fallback_paddle.is_some() {
                                used_ner = fallback_model.is_some();
                                ocr_result = out.ocr.map(|o| (OcrEngine::Paddle, Arc::new(o)));
                                ner_spans = out.ner_spans;
                            }
                            qr_boxes = out.qr_boxes;
                            helper_failed = false;
                        }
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
        return Err(ocr_error.unwrap_or_else(|| {
            "Text recognition is unavailable on this device. Install PaddleOCR in Settings or try again.".into()
        }));
    }

    let ocr_unavailable = ocr_result.is_none();
    let mut all_boxes = Vec::new();
    if let Some((_, ocr)) = &ocr_result {
        let (text, units) = indexed.unwrap_or_else(|| detect::build_indexed_text(ocr));
        let det_spans = detect::scan_deterministic(&text);
        let fused = detect::merge_hybrid(&text, det_spans, ner_spans);

        all_boxes.extend(detect::project_spans_to_boxes(ocr, &units, &fused));
        all_boxes.extend(detect::scan_ocr_2d(ocr));
    }
    let qr_count = qr_boxes.len();
    all_boxes.extend(qr_boxes);
    let merged = detect::merge_boxes(all_boxes);

    let scan = CachedPiiScan {
        spec,
        boxes: merged,
        used_ner,
        qr_count,
        ocr_unavailable,
        complete: !helper_failed && !ocr_unavailable,
    };
    Ok(ScanExecution {
        scan,
        ocr: ocr_result,
    })
}
