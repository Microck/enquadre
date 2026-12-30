//! PII auto-redaction orchestrator combining Tier 0 pure-std deterministic detection with
//! the optional pure-Rust `enquadre-pii` helper (`newmean-ai/pii-small` Q4 NER + `rxing` QR
//! + `qppocr` per-character OCR quads when PaddleOCR models are installed).

pub mod detect;
pub mod pack;

pub use detect::PiiCategory;
pub use pack::package;

use crate::edit::{Kind, Layout, Orient, Rect, RedactStyle, Shape, map_detection_box};
use crate::ocr::{OcrBox, OcrResult};
use crate::settings::{OcrEngine, PiiMode};
use image::RgbaImage;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Safety margin (in detection-render pixels) added around each detected PII box so glyph
/// overhangs and anti-aliased edges stay fully covered.
pub const REDACTION_PAD_PX: f32 = 3.0;

/// Hover-intent delay before starting a silent `Auto PII` pre-warm so brushing across the button
/// toward the header never spawns an OCR/NER worker.
pub const PREWARM_HOVER_DELAY_MS: u64 = 70;

/// Cache key identifying the exact pixels produced by `Editor::render_for_detection()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DetectionKey {
    pub source_w: u32,
    pub source_h: u32,
    pub turns: u8,
    pub flip: bool,
    pub crop: Option<[u32; 4]>,
    pub source_clip: Option<[u32; 4]>,
}

fn f32_bits(v: f32) -> u32 {
    if v == 0.0 { 0 } else { v.to_bits() }
}

fn rect_bits(r: Rect) -> [u32; 4] {
    [f32_bits(r.x), f32_bits(r.y), f32_bits(r.w), f32_bits(r.h)]
}

impl DetectionKey {
    pub fn from_parts(orient: Orient, crop: Option<Rect>, source_clip: Option<Rect>) -> Self {
        Self {
            source_w: f32_bits(orient.width),
            source_h: f32_bits(orient.height),
            turns: orient.turns % 4,
            flip: orient.flip,
            crop: crop.map(rect_bits),
            source_clip: source_clip.map(rect_bits),
        }
    }

    pub fn for_editor(editor: &crate::edit::Editor) -> Self {
        let doc = editor.doc();
        Self::from_parts(editor.orient(), doc.crop, doc.source_clip)
    }
}

/// Shared structured OCR result cached per editor view across `Copy text` and `Auto PII`.
#[derive(Clone, Debug)]
pub struct CachedOcr {
    pub key: DetectionKey,
    pub engine: OcrEngine,
    pub result: Arc<OcrResult>,
}

/// Detection-space PII boxes cached before filtering against `existing_shapes`, so adding,
/// deleting, or undoing redactions still filters accurately without re-running OCR or NER.
#[derive(Clone, Debug)]
pub struct CachedPiiScan {
    pub key: DetectionKey,
    pub mode: PiiMode,
    pub ocr_engine: Option<OcrEngine>,
    pub boxes: Vec<detect::PiiBox>,
    pub used_ner: bool,
    pub qr_count: usize,
    pub ocr_unavailable: bool,
    /// False when the optional helper failed or OCR was unavailable so callers never cache a
    /// partial scan (missing NER or QR detections) across later clicks.
    pub complete: bool,
}

impl CachedPiiScan {
    pub fn to_outcome(
        &self,
        orient: Orient,
        layout: Layout,
        existing_shapes: &[Shape],
        ocr: Option<(OcrEngine, Arc<OcrResult>)>,
    ) -> ScanOutcome {
        let mut rects = Vec::with_capacity(self.boxes.len());
        let mut total_detected = 0usize;
        for item in &self.boxes {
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
        ScanOutcome {
            rects,
            total_detected,
            used_ner: self.used_ner,
            qr_count: self.qr_count,
            ocr_unavailable: self.ocr_unavailable,
            ocr,
        }
    }
}

/// Tracks an in-flight silent hover pre-warm so clicking `Auto PII` attaches to it seamlessly
/// rather than cancelling and restarting OCR/NER from scratch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrewarmFlight {
    pub request: usize,
    pub key: DetectionKey,
    pub mode: PiiMode,
    pub ocr_engine: Option<OcrEngine>,
    pub promoted: bool,
}

/// Tiny per-editor cache state shared between `Copy text`, `Auto PII`, and silent hover pre-warm.
#[derive(Default, Debug)]
pub struct PiiCache {
    ocr: Option<CachedOcr>,
    scan: Option<CachedPiiScan>,
    prewarm: Option<PrewarmFlight>,
    hover_seq: usize,
    hover_token: Option<usize>,
}

impl PiiCache {
    pub fn cached_ocr(&self, key: DetectionKey, engine: OcrEngine) -> Option<Arc<OcrResult>> {
        let entry = self.ocr.as_ref()?;
        (entry.key == key && entry.engine == engine).then(|| entry.result.clone())
    }

    pub fn store_ocr(&mut self, key: DetectionKey, engine: OcrEngine, result: Arc<OcrResult>) {
        self.ocr = Some(CachedOcr { key, engine, result });
    }

    pub fn cached_scan(
        &self,
        key: DetectionKey,
        mode: PiiMode,
        ocr_engine: Option<OcrEngine>,
    ) -> Option<&CachedPiiScan> {
        let entry = self.scan.as_ref()?;
        (entry.key == key && entry.mode == mode && entry.ocr_engine == ocr_engine).then_some(entry)
    }

    pub fn store_scan(&mut self, scan: CachedPiiScan) {
        self.scan = Some(scan);
    }

    /// Drops cached entries immediately when the detection key changes so stale `OcrResult`s
    /// never linger in memory after a rotate, flip, or crop.
    pub fn prune_for_key(&mut self, key: DetectionKey) {
        if self.ocr.as_ref().is_some_and(|c| c.key != key) {
            self.ocr = None;
        }
        if self.scan.as_ref().is_some_and(|c| c.key != key) {
            self.scan = None;
        }
    }

    pub fn should_start_prewarm(
        &self,
        key: DetectionKey,
        mode: PiiMode,
        ocr_engine: Option<OcrEngine>,
    ) -> bool {
        if self.cached_scan(key, mode, ocr_engine).is_some() {
            return false;
        }
        if self.prewarm.as_ref().is_some_and(|f| {
            f.key == key && f.mode == mode && f.ocr_engine == ocr_engine
        }) {
            return false;
        }
        true
    }

    pub fn begin_prewarm(
        &mut self,
        request: usize,
        key: DetectionKey,
        mode: PiiMode,
        ocr_engine: Option<OcrEngine>,
    ) {
        self.prewarm = Some(PrewarmFlight {
            request,
            key,
            mode,
            ocr_engine,
            promoted: false,
        });
    }

    /// If an in-flight pre-warm matches `(key, mode, ocr_engine)`, marks it promoted so the
    /// completing task applies redactions directly and returns its request id.
    pub fn promote_prewarm(
        &mut self,
        key: DetectionKey,
        mode: PiiMode,
        ocr_engine: Option<OcrEngine>,
    ) -> Option<usize> {
        let flight = self.prewarm.as_mut()?;
        if flight.key == key && flight.mode == mode && flight.ocr_engine == ocr_engine {
            flight.promoted = true;
            Some(flight.request)
        } else {
            None
        }
    }

    pub fn has_unpromoted_prewarm(&self) -> bool {
        self.prewarm.as_ref().is_some_and(|f| !f.promoted)
    }

    pub fn take_prewarm(&mut self, request: usize) -> Option<PrewarmFlight> {
        if self.prewarm.as_ref().is_some_and(|f| f.request == request) {
            self.prewarm.take()
        } else {
            None
        }
    }

    pub fn clear_prewarm(&mut self) {
        self.prewarm = None;
        self.hover_token = None;
    }

    /// Arms a hover-intent debounce token when a pre-warm is needed and none is already pending.
    /// Returns `Some(token)` when the caller should schedule the 70 ms timer.
    pub fn arm_hover_debounce(
        &mut self,
        key: DetectionKey,
        mode: PiiMode,
        ocr_engine: Option<OcrEngine>,
    ) -> Option<usize> {
        if self.hover_token.is_some() || !self.should_start_prewarm(key, mode, ocr_engine) {
            return None;
        }
        self.hover_seq = self.hover_seq.wrapping_add(1);
        let token = self.hover_seq;
        self.hover_token = Some(token);
        Some(token)
    }

    /// Cancels any pending hover-intent debounce before its timer fires.
    pub fn cancel_hover_debounce(&mut self) -> bool {
        self.hover_token.take().is_some()
    }

    /// Consumes a pending hover-intent debounce token when its timer elapses. Returns `true` only
    /// if the same hover remained uninterrupted for the full delay.
    pub fn consume_hover_debounce(&mut self, token: usize) -> bool {
        if self.hover_token == Some(token) {
            self.hover_token = None;
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    pub fn has_pending_hover_debounce(&self) -> bool {
        self.hover_token.is_some()
    }
}

/// Returns `Some(mode)` only when `pii_mode` is already configured AND all local files required
/// for that mode are already on disk, guaranteeing hover pre-warm never triggers downloads or
/// opens setup prompts.
pub fn prewarm_eligible(mode: Option<PiiMode>) -> Option<PiiMode> {
    let model_ready = pack::package().is_some_and(|p| p.installed());
    prewarm_eligible_with(mode, model_ready)
}

pub fn prewarm_eligible_with(mode: Option<PiiMode>, model_installed: bool) -> Option<PiiMode> {
    match mode? {
        PiiMode::Basic => Some(PiiMode::Basic),
        PiiMode::Model => model_installed.then_some(PiiMode::Model),
    }
}

/// True when `Copy text` can safely read from the clean detection `OcrResult` cache (filtering
/// any opaque `Black` redactions) without missing newly added text, pasted images, filled shapes,
/// or blur/pixelate/inverted redactions.
pub fn can_use_ocr_cache(shapes: &[Shape]) -> bool {
    !shapes.iter().any(|shape| match shape.kind {
        Kind::Image(..) | Kind::Text(..) | Kind::Step(..) => true,
        Kind::Rectangle(_, Some(_)) | Kind::Circle(_, Some(_)) => true,
        Kind::Redact(_, style, _, outside) => style != RedactStyle::Black || outside,
        _ => false,
    })
}

fn rect_intersection_area(a: Rect, b: Rect) -> f32 {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    (x1 - x0).max(0.) * (y1 - y0).max(0.)
}

/// Fail-closed check: returns true when any positive-area portion of `box_px` overlaps an opaque
/// `Black` redaction (or fails to map back into source coordinates), ensuring partial redactions
/// over charless System OCR words or individual characters never restore hidden source text.
fn intersects_black_redaction(
    box_px: OcrBox,
    orient: Orient,
    layout: Layout,
    blacks: &[Rect],
) -> bool {
    let out_rect = Rect {
        x: box_px.x0,
        y: box_px.y0,
        w: box_px.x1 - box_px.x0,
        h: box_px.y1 - box_px.y0,
    };
    let Some(src) = map_detection_box(out_rect, orient, layout, 0.) else {
        return true;
    };
    blacks.iter().any(|&b| rect_intersection_area(src, b) > 0.)
}

/// Extracts plain text from a cached clean `OcrResult` while excluding any words or characters
/// intersecting active opaque `Black` redaction shapes so `Auto PII` -> `Copy text` is instant
/// and never leaks fully or partially redacted secrets.
pub fn visible_plain_text(
    ocr: &OcrResult,
    orient: Orient,
    layout: Layout,
    shapes: &[Shape],
) -> String {
    let blacks: Vec<Rect> = shapes
        .iter()
        .filter_map(|s| match s.kind {
            Kind::Redact(r, RedactStyle::Black, _, false) => Some(r),
            _ => None,
        })
        .collect();
    if blacks.is_empty() {
        return ocr.plain_text();
    }

    let mut visible_lines = Vec::with_capacity(ocr.lines.len());
    for line in &ocr.lines {
        if line.words.is_empty() {
            if !intersects_black_redaction(line.bbox, orient, layout, &blacks) {
                visible_lines.push(line.text.clone());
            }
            continue;
        }
        let mut kept_words = Vec::with_capacity(line.words.len());
        for word in &line.words {
            if !word.chars.is_empty() {
                let kept: String = word
                    .chars
                    .iter()
                    .filter(|ch| !intersects_black_redaction(ch.bbox, orient, layout, &blacks))
                    .map(|ch| ch.ch)
                    .collect();
                let trimmed = kept.trim();
                if !trimmed.is_empty() {
                    kept_words.push(trimmed.to_owned());
                }
            } else if !intersects_black_redaction(word.bbox, orient, layout, &blacks) {
                kept_words.push(word.text.clone());
            }
        }
        if !kept_words.is_empty() {
            visible_lines.push(kept_words.join(" "));
        }
    }
    visible_lines.join("\n").trim().to_owned()
}

fn local_helper_path(cancel: Option<&AtomicBool>) -> Option<PathBuf> {
    pack::package()
        .and_then(|p| p.helper_executable(false, cancel).ok())
        .or_else(|| pack::find_local_helper(None))
}

/// Returns the OCR engine `scan_image` will prefer given the user's setting and installed packs.
pub fn preferred_ocr_engine(ocr_engine: Option<OcrEngine>) -> OcrEngine {
    let helper_available = local_helper_path(None).is_some();
    let paddle_available = crate::paddle::package().and_then(|p| p.models_dir()).is_some();
    if helper_available && paddle_available && ocr_engine != Some(OcrEngine::System) {
        OcrEngine::Paddle
    } else {
        OcrEngine::System
    }
}

/// Runs structured PaddleOCR via the local `enquadre-pii` helper when both helper and PaddleOCR
/// `small/` models are installed, returning `Ok(None)` when callers should fall back to
/// `crate::paddle::Package::recognize`.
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
    let out = pack::run_helper(&helper, image, None, Some(&paddle_dir), None, cancel)?;
    Ok(out.ocr)
}

/// Runs only the structured OCR stage (without NER), matching `scan_image`'s engine preference.
#[allow(dead_code)]
pub fn prewarm_ocr_only(
    image: &RgbaImage,
    ocr_engine: Option<OcrEngine>,
    cancel: &AtomicBool,
) -> Result<(OcrEngine, Arc<OcrResult>), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Scan cancelled.".into());
    }
    if preferred_ocr_engine(ocr_engine) == OcrEngine::Paddle
        && let Ok(Some(ocr)) = recognize_paddle_structured(image, Some(cancel))
    {
        return Ok((OcrEngine::Paddle, Arc::new(ocr)));
    }
    let ocr = crate::ocr::recognize_structured_cancellable(image, Some(cancel))?;
    Ok((OcrEngine::System, Arc::new(ocr)))
}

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
    /// Structured OCR produced or reused by this scan so `Copy text` can reuse it without re-OCR.
    pub ocr: Option<(OcrEngine, Arc<OcrResult>)>,
}

/// Runs PII detection on a clean `render_for_detection()` image and returns source-space rects
/// filtered against `existing_shapes` so already-redacted areas are not duplicated.
pub struct ScanTarget<'a> {
    pub image: &'a RgbaImage,
    pub orient: Orient,
    pub layout: Layout,
    pub existing_shapes: &'a [Shape],
}

#[allow(dead_code)]
pub fn scan_image(
    target: ScanTarget<'_>,
    mode: PiiMode,
    ocr_engine: Option<OcrEngine>,
    cancel: &AtomicBool,
) -> Result<ScanOutcome, String> {
    let key = DetectionKey::from_parts(target.orient, None, target.layout.source_clip);
    scan_image_with_cache(target, key, mode, ocr_engine, None, cancel).map(|(out, _)| out)
}

/// Runs PII detection, optionally reusing a cached `OcrResult` when engine and key match, and
/// returns both the filtered `ScanOutcome` and a `CachedPiiScan` reusable across shape edits.
pub fn scan_image_with_cache(
    target: ScanTarget<'_>,
    key: DetectionKey,
    mode: PiiMode,
    ocr_engine: Option<OcrEngine>,
    cached_ocr: Option<(OcrEngine, Arc<OcrResult>)>,
    cancel: &AtomicBool,
) -> Result<(ScanOutcome, CachedPiiScan), String> {
    let ScanTarget { image, orient, layout, existing_shapes } = target;
    let span = crate::debug::span("pii.scan");
    let run = || -> Result<(ScanOutcome, CachedPiiScan), String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Scan cancelled.".into());
        }

        let helper_path = local_helper_path(Some(cancel));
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
        let want_engine = if use_paddle_helper {
            OcrEngine::Paddle
        } else {
            OcrEngine::System
        };

        let mut ocr_result: Option<(OcrEngine, Arc<OcrResult>)> = None;
        let mut ner_spans = Vec::new();
        let mut qr_boxes = Vec::new();
        let mut ocr_error: Option<String> = None;
        let mut used_ner = false;
        let mut helper_failed = false;

        // Fast path: reuse a matching cached OcrResult (e.g. from Copy text or OCR-only pre-warm)
        // so OCR is skipped completely and only NER + QR run if the helper is installed.
        if let Some((eng, ocr)) = cached_ocr
            && eng == want_engine
        {
            if let Some(helper) = helper_path.as_deref() {
                let (indexed_text, _) = detect::build_indexed_text(&ocr);
                let text_arg = model_dir.as_ref().map(|_| indexed_text.as_str());
                match pack::run_helper(
                    helper,
                    image,
                    model_dir.as_deref(),
                    None,
                    text_arg,
                    Some(cancel),
                ) {
                    Ok(out) => {
                        used_ner = model_dir.is_some();
                        ner_spans = out.ner_spans;
                        qr_boxes = out.qr_boxes;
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
                Some(cancel),
            ) {
                Ok(out) => {
                    used_ner = model_dir.is_some();
                    ocr_result = out.ocr.map(|o| (OcrEngine::Paddle, Arc::new(o)));
                    ner_spans = out.ner_spans;
                    qr_boxes = out.qr_boxes;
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
                    let (indexed_text, _) = detect::build_indexed_text(&ocr);
                    if let Some(helper) = helper_path.as_deref() {
                        let text_arg = model_dir.as_ref().map(|_| indexed_text.as_str());
                        match pack::run_helper(
                            helper,
                            image,
                            model_dir.as_deref(),
                            None,
                            text_arg,
                            Some(cancel),
                        ) {
                            Ok(out) => {
                                used_ner = model_dir.is_some();
                                ner_spans = out.ner_spans;
                                qr_boxes = out.qr_boxes;
                            }
                            Err(_) => helper_failed = true,
                        }
                    }
                    ocr_result = Some((OcrEngine::System, Arc::new(ocr)));
                }
                Err(err) => {
                    // System OCR failed (for example Linux without Tesseract). Fall back to
                    // PaddleOCR via the helper if not already attempted, or still run QR-only
                    // detection when the helper is installed.
                    if !cancel.load(Ordering::Relaxed)
                        && let Some(helper) = helper_path.as_deref()
                    {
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
                                ocr_result = out.ocr.map(|o| (OcrEngine::Paddle, Arc::new(o)));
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
        if let Some((_, ocr)) = &ocr_result {
            let (text, word_index) = detect::build_indexed_text(ocr);
            let det_spans = detect::scan_deterministic(&text);
            let fused = detect::merge_hybrid(&text, det_spans, ner_spans);

            all_boxes.extend(detect::project_spans_to_boxes(ocr, &word_index, &fused));
            all_boxes.extend(detect::scan_ocr_2d(ocr));
        }
        let qr_count = qr_boxes.len();
        all_boxes.extend(qr_boxes);
        let merged = detect::merge_boxes(all_boxes);

        let cached_scan = CachedPiiScan {
            key,
            mode,
            ocr_engine,
            boxes: merged,
            used_ner,
            qr_count,
            ocr_unavailable,
            complete: !helper_failed && !ocr_unavailable,
        };
        let outcome = cached_scan.to_outcome(orient, layout, existing_shapes, ocr_result);
        Ok((outcome, cached_scan))
    };
    let result = run();
    span.finish_with(|| match &result {
        Ok((out, _)) => format!(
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
    use crate::edit::{Editor, Layer, pt};
    use crate::ocr::{OcrChar, OcrLine, OcrWord};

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

    fn sample_ocr_words() -> OcrResult {
        OcrResult {
            width: 400,
            height: 200,
            lines: vec![
                OcrLine {
                    text: "Email: marcos@example.es".into(),
                    bbox: OcrBox::from_xywh(10., 20., 260., 20.),
                    confidence: Some(0.99),
                    words: vec![
                        OcrWord {
                            text: "Email:".into(),
                            bbox: OcrBox::from_xywh(10., 20., 60., 20.),
                            confidence: Some(0.99),
                            chars: vec![],
                        },
                        OcrWord {
                            text: "marcos@example.es".into(),
                            bbox: OcrBox::from_xywh(80., 20., 190., 20.),
                            confidence: Some(0.99),
                            chars: vec![],
                        },
                    ],
                },
                OcrLine {
                    text: "Ticket 4821".into(),
                    bbox: OcrBox::from_xywh(10., 60., 110., 20.),
                    confidence: Some(0.99),
                    words: vec![
                        OcrWord {
                            text: "Ticket".into(),
                            bbox: OcrBox::from_xywh(10., 60., 55., 20.),
                            confidence: Some(0.99),
                            chars: vec![],
                        },
                        OcrWord {
                            text: "4821".into(),
                            bbox: OcrBox::from_xywh(70., 60., 50., 20.),
                            confidence: Some(0.99),
                            chars: vec![],
                        },
                    ],
                },
            ],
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

    #[test]
    fn detection_key_invalidates_cache_across_rotate_flip_and_crop() {
        let mut editor = Editor::new(RgbaImage::new(400, 200));
        let k0 = DetectionKey::for_editor(&editor);

        let mut cache = PiiCache::default();
        let ocr = Arc::new(sample_ocr_words());
        cache.store_ocr(k0, OcrEngine::System, ocr.clone());
        cache.store_scan(CachedPiiScan {
            key: k0,
            mode: PiiMode::Basic,
            ocr_engine: Some(OcrEngine::System),
            boxes: vec![],
            used_ner: false,
            qr_count: 0,
            ocr_unavailable: false,
            complete: true,
        });

        // Exact hit on matching key + engine; miss on mismatched engine.
        assert!(cache.cached_ocr(k0, OcrEngine::System).is_some());
        assert!(cache.cached_ocr(k0, OcrEngine::Paddle).is_none());
        assert!(cache.cached_scan(k0, PiiMode::Basic, Some(OcrEngine::System)).is_some());
        assert!(cache.cached_scan(k0, PiiMode::Model, Some(OcrEngine::System)).is_none());

        // Rotate changes key and invalidates both caches.
        let oriented = editor.orient().size();
        editor.edit().rotate(oriented);
        editor.commit();
        let k_rot = DetectionKey::for_editor(&editor);
        assert_ne!(k_rot, k0);
        assert!(cache.cached_ocr(k_rot, OcrEngine::System).is_none());
        assert!(cache.cached_scan(k_rot, PiiMode::Basic, Some(OcrEngine::System)).is_none());

        // Flip changes key.
        editor.undo();
        let oriented = editor.orient().size();
        editor.edit().flip(oriented);
        editor.commit();
        let k_flip = DetectionKey::for_editor(&editor);
        assert_ne!(k_flip, k0);
        assert!(cache.cached_ocr(k_flip, OcrEngine::System).is_none());

        // Crop changes key and prune_for_key drops stale entries immediately.
        editor.undo();
        editor.set_crop(Rect { x: 20., y: 10., w: 300., h: 150. });
        editor.commit();
        let k_crop = DetectionKey::for_editor(&editor);
        assert_ne!(k_crop, k0);
        cache.prune_for_key(k_crop);
        assert!(cache.cached_ocr(k0, OcrEngine::System).is_none());
        assert!(cache.cached_scan(k0, PiiMode::Basic, Some(OcrEngine::System)).is_none());

        // Expanding a cropped canvas back to full dimensions via a pasted image layer and deleting
        // that layer leaves crop=None with a smaller source_clip. Reset clears source_clip and
        // reveals outer source pixels, so DetectionKey must change and prune both caches.
        editor.edit().shapes.push(image_shape(Rect { x: 0., y: 0., w: 400., h: 200. }));
        editor.commit_placement(0).expect("placement expands canvas");
        editor.edit().shapes.pop();
        editor.commit();
        assert!(editor.doc().crop.is_none());
        assert!(editor.doc().source_clip.is_some());
        let k_clipped = DetectionKey::for_editor(&editor);
        assert_ne!(k_clipped, k0);
        cache.store_ocr(k_clipped, OcrEngine::System, ocr);
        cache.store_scan(CachedPiiScan {
            key: k_clipped,
            mode: PiiMode::Basic,
            ocr_engine: Some(OcrEngine::System),
            boxes: vec![],
            used_ner: false,
            qr_count: 0,
            ocr_unavailable: false,
            complete: true,
        });

        {
            let doc = editor.edit();
            doc.turns = 0;
            doc.flip = false;
            doc.crop = None;
            doc.source_clip = None;
        }
        editor.commit();
        let k_reset = DetectionKey::for_editor(&editor);
        assert_ne!(k_reset, k_clipped);
        assert_eq!(k_reset, k0);
        cache.prune_for_key(k_reset);
        assert!(cache.cached_ocr(k_clipped, OcrEngine::System).is_none());
        assert!(cache.cached_scan(k_clipped, PiiMode::Basic, Some(OcrEngine::System)).is_none());
    }

    #[test]
    fn copy_text_cache_reuse_never_leaks_black_redacted_secrets() {
        let editor = Editor::new(RgbaImage::new(400, 200));
        let orient = editor.orient();
        let mut layout = editor.layout(false);
        layout.padding = 0.;
        let ocr = sample_ocr_words();

        // Clean image returns full text.
        assert_eq!(
            visible_plain_text(&ocr, orient, layout, &[]),
            "Email: marcos@example.es\nTicket 4821"
        );

        // Opaque Black redaction over the email (including 3px Auto PII pad) drops ONLY the email,
        // keeping the adjacent "Email:" label and the second line intact.
        let redactions = [redact_shape(
            Rect { x: 77., y: 17., w: 196., h: 26. },
            RedactStyle::Black,
            false,
        )];
        assert!(can_use_ocr_cache(&redactions));
        let visible = visible_plain_text(&ocr, orient, layout, &redactions);
        assert_eq!(visible, "Email:\nTicket 4821");
        assert!(!visible.contains("marcos@example.es"));

        // Per-character quads (PaddleOCR path) strip only the redacted token slice inside "KEY=sk_123".
        let chars: Vec<OcrChar> = "KEY=sk_123"
            .chars()
            .enumerate()
            .map(|(i, ch)| OcrChar {
                ch,
                bbox: OcrBox::from_xywh(10. + (i as f32) * 10., 20., 10., 16.),
                confidence: Some(0.99),
            })
            .collect();
        let char_ocr = OcrResult {
            width: 400,
            height: 200,
            lines: vec![OcrLine {
                text: "KEY=sk_123".into(),
                bbox: OcrBox::from_xywh(10., 20., 100., 16.),
                confidence: Some(0.99),
                words: vec![OcrWord {
                    text: "KEY=sk_123".into(),
                    bbox: OcrBox::from_xywh(10., 20., 100., 16.),
                    confidence: Some(0.99),
                    chars,
                }],
            }],
        };
        // Partial black redaction covering only the leading 20% of a charless System OCR word
        // (center NOT covered) must still exclude the entire word so hidden prefixes never leak.
        let partial_prefix = [redact_shape(
            Rect { x: 80., y: 20., w: 38., h: 20. },
            RedactStyle::Black,
            false,
        )];
        let visible_partial = visible_plain_text(&ocr, orient, layout, &partial_prefix);
        assert_eq!(visible_partial, "Email:\nTicket 4821");
        assert!(!visible_partial.contains("marcos"));

        // Per-character quads drop any intersecting character (even a 1px overlap on '=') while
        // preserving disjoint prefix characters cleanly.
        let exact_secret_box = [redact_shape(
            Rect { x: 50., y: 17., w: 63., h: 22. },
            RedactStyle::Black,
            false,
        )];
        assert_eq!(visible_plain_text(&char_ocr, orient, layout, &exact_secret_box), "KEY=");

        let overlapping_secret_box = [redact_shape(
            Rect { x: 49., y: 17., w: 64., h: 22. },
            RedactStyle::Black,
            false,
        )];
        assert_eq!(visible_plain_text(&char_ocr, orient, layout, &overlapping_secret_box), "KEY");

        // Text-altering shapes (Text, Image, Blur, filled Rectangle) disable cache reuse.
        assert!(!can_use_ocr_cache(&[image_shape(Rect { x: 0., y: 0., w: 10., h: 10. })]));
        assert!(!can_use_ocr_cache(&[redact_shape(
            Rect { x: 0., y: 0., w: 10., h: 10. },
            RedactStyle::Blur,
            false,
        )]));
        assert!(!can_use_ocr_cache(&[Shape {
            crop_with_source: false,
            kind: Kind::Text(pt(10., 10.), "Added".into(), None),
            color: [0; 3],
            size: 16.,
        }]));
        assert!(!can_use_ocr_cache(&[Shape {
            crop_with_source: false,
            kind: Kind::Rectangle(Rect { x: 0., y: 0., w: 20., h: 20. }, Some(0xffffff)),
            color: [0; 3],
            size: 2.,
        }]));
        // Non-occluding shapes (Arrow, unfilled Rectangle, Highlight) stay cache-safe.
        assert!(can_use_ocr_cache(&[
            Shape {
                crop_with_source: false,
                kind: Kind::Arrow(pt(0., 0.), pt(40., 40.)),
                color: [255, 0, 0],
                size: 4.,
            },
            Shape {
                crop_with_source: false,
                kind: Kind::Rectangle(Rect { x: 0., y: 0., w: 20., h: 20. }, None),
                color: [255, 0, 0],
                size: 2.,
            },
        ]));
    }

    #[test]
    fn hover_prewarm_gating_promotion_and_cancel_state_machine() {
        // Unconfigured pii_mode NEVER pre-warms (no prompt, no download).
        assert_eq!(prewarm_eligible_with(None, false), None);
        assert_eq!(prewarm_eligible_with(None, true), None);
        // Model mode with missing local files NEVER pre-warms (no download on hover).
        assert_eq!(prewarm_eligible_with(Some(PiiMode::Model), false), None);
        // Model mode with local files present IS eligible.
        assert_eq!(prewarm_eligible_with(Some(PiiMode::Model), true), Some(PiiMode::Model));
        // Basic mode is always local-only.
        assert_eq!(prewarm_eligible_with(Some(PiiMode::Basic), false), Some(PiiMode::Basic));

        let editor = Editor::new(RgbaImage::new(400, 200));
        let key = DetectionKey::for_editor(&editor);
        let mut cache = PiiCache::default();

        // First hover starts pre-warm; duplicate hover while in-flight is a no-op.
        assert!(cache.should_start_prewarm(key, PiiMode::Model, Some(OcrEngine::System)));
        cache.begin_prewarm(1, key, PiiMode::Model, Some(OcrEngine::System));
        assert!(cache.has_unpromoted_prewarm());
        assert!(!cache.should_start_prewarm(key, PiiMode::Model, Some(OcrEngine::System)));

        // Clicking Auto PII while pre-warm is in-flight promotes/attaches cleanly without restart.
        assert_eq!(cache.promote_prewarm(key, PiiMode::Model, Some(OcrEngine::System)), Some(1));
        assert!(!cache.has_unpromoted_prewarm());
        let done = cache.take_prewarm(1).expect("promoted flight");
        assert!(done.promoted);

        // Cancelling (e.g. manual drag or switching tool away from Redact) clears unpromoted pre-warm.
        cache.begin_prewarm(2, key, PiiMode::Model, Some(OcrEngine::System));
        assert!(cache.has_unpromoted_prewarm());
        cache.clear_prewarm();
        assert!(!cache.has_unpromoted_prewarm());
        assert!(cache.promote_prewarm(key, PiiMode::Model, Some(OcrEngine::System)).is_none());
    }

    #[test]
    fn cached_scan_reprojects_against_live_shapes_after_undo_or_delete() {
        let editor = Editor::new(RgbaImage::new(400, 200));
        let orient = editor.orient();
        let mut layout = editor.layout(false);
        layout.padding = 0.;
        let key = DetectionKey::for_editor(&editor);

        let scan = CachedPiiScan {
            key,
            mode: PiiMode::Basic,
            ocr_engine: Some(OcrEngine::System),
            boxes: vec![detect::PiiBox {
                bbox: OcrBox::from_xywh(80., 20., 190., 20.),
                category: PiiCategory::Email,
            }],
            used_ner: false,
            qr_count: 0,
            ocr_unavailable: false,
            complete: true,
        };

        // First click: 1 new box inserted.
        let first = scan.to_outcome(orient, layout, &[], None);
        assert_eq!(first.rects.len(), 1);
        assert_eq!(first.total_detected, 1);

        // Second click with that redaction present: suppressed ("Already redacted").
        let shapes = [redact_shape(first.rects[0], RedactStyle::Black, false)];
        let second = scan.to_outcome(orient, layout, &shapes, None);
        assert_eq!(second.rects.len(), 0);
        assert_eq!(second.total_detected, 1);

        // After Undo / Delete: same cached scan re-emits the box without re-running OCR/NER.
        let after_undo = scan.to_outcome(orient, layout, &[], None);
        assert_eq!(after_undo.rects.len(), 1);
    }

    #[test]
    fn hover_debounce_brush_by_leave_before_delay_spawns_nothing() {
        let editor = Editor::new(RgbaImage::new(400, 200));
        let key = DetectionKey::for_editor(&editor);
        let mut cache = PiiCache::default();

        // Pointer enters Auto PII: arms debounce token without starting pre-warm yet.
        let tok1 = cache
            .arm_hover_debounce(key, PiiMode::Model, Some(OcrEngine::System))
            .expect("first hover arms debounce");
        assert!(cache.has_pending_hover_debounce());
        assert!(!cache.has_unpromoted_prewarm());
        // Duplicate hover-enter while pending does not arm a second timer.
        assert_eq!(
            cache.arm_hover_debounce(key, PiiMode::Model, Some(OcrEngine::System)),
            None
        );

        // Pointer leaves before 70 ms: cancels debounce cleanly; when timer fires it spawns nothing.
        assert!(cache.cancel_hover_debounce());
        assert!(!cache.has_pending_hover_debounce());
        assert!(!cache.consume_hover_debounce(tok1));
        assert!(!cache.has_unpromoted_prewarm());

        // Drag / tool-switch / edit / close before 70 ms (via clear_prewarm) also cancels debounce.
        let tok2 = cache
            .arm_hover_debounce(key, PiiMode::Model, Some(OcrEngine::System))
            .expect("second hover arms debounce");
        cache.clear_prewarm();
        assert!(!cache.has_pending_hover_debounce());
        assert!(!cache.consume_hover_debounce(tok2));

        // Staying hovered for the full 70 ms consumes the token once and allows pre-warm launch.
        let tok3 = cache
            .arm_hover_debounce(key, PiiMode::Model, Some(OcrEngine::System))
            .expect("third hover arms debounce");
        assert!(cache.consume_hover_debounce(tok3));
        assert!(!cache.consume_hover_debounce(tok3));
        assert!(cache.should_start_prewarm(key, PiiMode::Model, Some(OcrEngine::System)));
    }

    #[test]
    fn click_during_pending_hover_debounce_cancels_debounce_and_starts_immediately() {
        let editor = Editor::new(RgbaImage::new(400, 200));
        let key = DetectionKey::for_editor(&editor);
        let mut cache = PiiCache::default();

        // Pointer hovers Auto PII -> 70 ms debounce armed.
        let tok = cache
            .arm_hover_debounce(key, PiiMode::Model, Some(OcrEngine::Paddle))
            .expect("hover arms debounce");
        assert!(cache.has_pending_hover_debounce());

        // User clicks Auto PII (or presses Ctrl+Shift+R) before 70 ms elapses:
        // no pre-warm flight exists to promote, debounce is cancelled immediately, and scan starts.
        assert_eq!(
            cache.promote_prewarm(key, PiiMode::Model, Some(OcrEngine::Paddle)),
            None
        );
        assert!(cache.cancel_hover_debounce());
        assert!(!cache.has_pending_hover_debounce());

        // When the stale 70 ms timer wakes later, it must NOT launch a duplicate pre-warm.
        assert!(!cache.consume_hover_debounce(tok));

        // Once the click's scan completes and caches the result, subsequent hovers do not re-arm.
        cache.store_scan(CachedPiiScan {
            key,
            mode: PiiMode::Model,
            ocr_engine: Some(OcrEngine::Paddle),
            boxes: vec![],
            used_ner: true,
            qr_count: 0,
            ocr_unavailable: false,
            complete: true,
        });
        assert_eq!(
            cache.arm_hover_debounce(key, PiiMode::Model, Some(OcrEngine::Paddle)),
            None
        );
    }
}
