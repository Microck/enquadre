//! Per-editor PII/OCR cache, flight state machine, and redaction-aware text filtering.

use super::detect::{PiiBox, PiiCategory};
use super::pack;
use crate::edit::{Editor, Kind, Layout, Orient, Rect, RedactStyle, Shape, map_detection_box};
use crate::ocr::{OcrBox, OcrResult};
use crate::settings::{OcrEngine, PiiMode};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Safety margin (in detection-render pixels) added around each detected PII box so glyph
/// overhangs and anti-aliased edges stay fully covered.
pub const REDACTION_PAD_PX: f32 = 3.0;

/// Hover-intent delay before starting a silent `Auto PII» pre-warm so brushing across the button
/// toward the header never spawns an OCR/NER worker.
pub const PREWARM_HOVER_DELAY_MS: u64 = 70;

/// Cache key identifying the exact pixels produced by `Editor::render_for_detection()».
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

    pub fn for_editor(editor: &Editor) -> Self {
        let doc = editor.doc();
        Self::from_parts(editor.orient(), doc.crop, doc.source_clip)
    }
}

/// Complete identity of one PII scan request (image geometry + detection mode + OCR engine).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanSpec {
    pub key: DetectionKey,
    pub mode: PiiMode,
    pub engine: Option<OcrEngine>,
}

/// Shared structured OCR result cached per editor view across `Copy text» and `Auto PII».
#[derive(Clone, Debug)]
pub struct CachedOcr {
    pub key: DetectionKey,
    pub engine: OcrEngine,
    pub result: Arc<OcrResult>,
}

#[derive(Clone, Debug)]
pub struct ScanOutcome {
    /// Source-space rects ready to insert as opaque `Kind::Redact(..., RedactStyle::Black, ...)».
    pub rects: Vec<Rect>,
    /// Total PII boxes detected before skipping boxes already covered by existing redactions.
    pub total_detected: usize,
    pub used_ner: bool,
    /// True when text OCR was unavailable and only QR/barcode detection ran through the helper.
    pub ocr_unavailable: bool,
}

/// Detection-space PII boxes cached before filtering against live `existing_shapes», so adding,
/// deleting, or undoing redactions still filters accurately without re-running OCR or NER.
#[derive(Clone, Debug)]
pub struct CachedPiiScan {
    pub spec: ScanSpec,
    pub boxes: Vec<PiiBox>,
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
    ) -> ScanOutcome {
        let mut rects = Vec::with_capacity(self.boxes.len());
        let mut total_detected = 0usize;
        for item in &self.boxes {
            let b: OcrBox = item.bbox;
            let pad = if item.category == PiiCategory::Qr { 2.0 } else { REDACTION_PAD_PX };
            let out_rect = b.to_rect();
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
            ocr_unavailable: self.ocr_unavailable,
        }
    }
}

/// Exclusive in-flight state for `Auto PII» (hover debounce, silent pre-warm, or active click).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PiiFlight {
    Idle,
    Debouncing {
        token: usize,
        spec: ScanSpec,
    },
    Running {
        request: usize,
        spec: ScanSpec,
        /// False during a silent hover pre-warm; true when started by or promoted to a click.
        apply_on_finish: bool,
    },
}

/// Result of starting an explicit `Auto PII» click against `PiiSession».
#[derive(Debug)]
pub enum ClickStart {
    /// An identical in-flight hover pre-warm was promoted to apply redactions on completion.
    Promoted,
    /// Launch a fresh background scan with this request id and cancellation token.
    Start {
        request: usize,
        cancel: Arc<AtomicBool>,
    },
}

/// Owns per-editor OCR/PII caches, the exclusive scan flight state, user-visible status label,
/// and child-process cancellation handle. Cancels any running scan automatically on `Drop».
#[derive(Debug)]
pub struct PiiSession {
    ocr: Option<CachedOcr>,
    scan: Option<CachedPiiScan>,
    flight: PiiFlight,
    cancel: Option<Arc<AtomicBool>>,
    status: Option<String>,
    next_seq: usize,
    last_revision: u64,
}

impl Default for PiiSession {
    fn default() -> Self {
        Self::new(0)
    }
}

impl Drop for PiiSession {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

impl PiiSession {
    pub fn new(revision: u64) -> Self {
        Self {
            ocr: None,
            scan: None,
            flight: PiiFlight::Idle,
            cancel: None,
            status: None,
            next_seq: 0,
            last_revision: revision,
        }
    }

    pub fn cached_ocr(&self, key: DetectionKey, engine: OcrEngine) -> Option<Arc<OcrResult>> {
        let entry = self.ocr.as_ref()?;
        (entry.key == key && entry.engine == engine).then(|| entry.result.clone())
    }

    pub fn store_ocr(&mut self, key: DetectionKey, engine: OcrEngine, result: Arc<OcrResult>) {
        self.ocr = Some(CachedOcr { key, engine, result });
    }

    pub fn cached_scan(&self, spec: ScanSpec) -> Option<&CachedPiiScan> {
        let entry = self.scan.as_ref()?;
        (entry.spec == spec).then_some(entry)
    }

    pub fn store_scan(&mut self, scan: CachedPiiScan) {
        self.scan = Some(scan);
    }

    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    pub fn set_status(&mut self, status: Option<String>) {
        self.status = status;
    }

    pub fn is_busy_for_user(&self) -> bool {
        self.status.is_some()
            || matches!(self.flight, PiiFlight::Running { apply_on_finish: true, .. })
    }

    pub fn is_running_request(&self, request: usize) -> bool {
        matches!(self.flight, PiiFlight::Running { request: r, .. } if r == request)
    }

    #[cfg(test)]
    pub fn flight(&self) -> &PiiFlight {
        &self.flight
    }

    /// Synchronizes cached OCR/PII state and any in-flight task with the editor's current revision,
    /// geometry key, and active tool. Returns true when an active user-facing status was cleared.
    pub fn sync(&mut self, revision: u64, key: DetectionKey, redact_tool_active: bool) -> bool {
        if self.ocr.as_ref().is_some_and(|c| c.key != key) {
            self.ocr = None;
        }
        if self.scan.as_ref().is_some_and(|c| c.spec.key != key) {
            self.scan = None;
        }

        let geometry_changed = match self.flight {
            PiiFlight::Idle => false,
            PiiFlight::Debouncing { spec, .. } | PiiFlight::Running { spec, .. } => {
                spec.key != key
            }
        };
        if geometry_changed {
            let had_status = self.status.is_some();
            self.cancel_all();
            self.last_revision = revision;
            return had_status;
        }

        if revision != self.last_revision {
            let had_status = self.status.is_some();
            self.last_revision = revision;
            self.cancel_all();
            return had_status;
        }
        if !redact_tool_active {
            self.cancel_prewarm();
        }
        false
    }

    /// Cancels a pending hover debounce or silent unpromoted pre-warm without touching an explicit
    /// user-triggered scan.
    pub fn cancel_prewarm(&mut self) {
        match self.flight {
            PiiFlight::Idle | PiiFlight::Running { apply_on_finish: true, .. } => {}
            PiiFlight::Debouncing { .. } => {
                self.flight = PiiFlight::Idle;
            }
            PiiFlight::Running { apply_on_finish: false, .. } => {
                if let Some(cancel) = self.cancel.take() {
                    cancel.store(true, Ordering::Relaxed);
                }
                self.flight = PiiFlight::Idle;
            }
        }
    }

    /// Cancels any pending debounce or running scan (pre-warm or user-triggered) and clears status.
    pub fn cancel_all(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.flight = PiiFlight::Idle;
        self.status = None;
    }

    /// Arms a hover-intent debounce timer when idle and no cached scan exists for `spec».
    pub fn arm_debounce(&mut self, spec: ScanSpec) -> Option<usize> {
        if !matches!(self.flight, PiiFlight::Idle) || self.cached_scan(spec).is_some() {
            return None;
        }
        self.next_seq = self.next_seq.wrapping_add(1);
        let token = self.next_seq;
        self.flight = PiiFlight::Debouncing { token, spec };
        Some(token)
    }

    /// Cancels an unelapsed hover debounce when the pointer leaves `Auto PII».
    pub fn cancel_debounce(&mut self) -> bool {
        if matches!(self.flight, PiiFlight::Debouncing { .. }) {
            self.flight = PiiFlight::Idle;
            true
        } else {
            false
        }
    }

    /// Consumes a matching hover debounce token after the delay elapses and immediately starts
    /// the silent pre-warm flight if `spec» is still uncached.
    pub fn consume_debounce_and_begin_prewarm(
        &mut self,
        token: usize,
        spec: ScanSpec,
    ) -> Option<(usize, Arc<AtomicBool>)> {
        match self.flight {
            PiiFlight::Debouncing { token: t, spec: s } if t == token && s == spec => {
                self.flight = PiiFlight::Idle;
            }
            _ => return None,
        }
        self.begin_prewarm(spec)
    }

    pub fn begin_prewarm(&mut self, spec: ScanSpec) -> Option<(usize, Arc<AtomicBool>)> {
        if !matches!(self.flight, PiiFlight::Idle) || self.cached_scan(spec).is_some() {
            return None;
        }
        self.next_seq = self.next_seq.wrapping_add(1);
        let request = self.next_seq;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        self.flight = PiiFlight::Running {
            request,
            spec,
            apply_on_finish: false,
        };
        Some((request, cancel))
    }

    /// Promotes a matching in-flight hover pre-warm into an active user click, or cancels any
    /// mismatched flight/debounce and starts a fresh user-triggered scan.
    pub fn promote_or_begin_click(&mut self, spec: ScanSpec, status: String) -> ClickStart {
        if let PiiFlight::Running { spec: s, apply_on_finish, .. } = &mut self.flight
            && *s == spec
        {
            *apply_on_finish = true;
            self.status = Some(status);
            return ClickStart::Promoted;
        }
        self.cancel_all();
        self.next_seq = self.next_seq.wrapping_add(1);
        let request = self.next_seq;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        self.status = Some(status);
        self.flight = PiiFlight::Running {
            request,
            spec,
            apply_on_finish: true,
        };
        ClickStart::Start { request, cancel }
    }

    /// Completes a running scan if `request» is still the active flight, clearing status and
    /// cancel handle and returning `(spec, apply_on_finish)».
    pub fn finish_run(&mut self, request: usize) -> Option<(ScanSpec, bool)> {
        let PiiFlight::Running { request: r, spec, apply_on_finish } = self.flight else {
            return None;
        };
        if r != request {
            return None;
        }
        self.flight = PiiFlight::Idle;
        self.cancel = None;
        if apply_on_finish {
            self.status = None;
        }
        Some((spec, apply_on_finish))
    }
}

/// Returns `Some(mode)» only when `pii_mode» is already configured AND all local files required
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
/// any opaque `Black` redactions). Only non-inverted black redactions and translucent highlights
/// preserve the clean-source correspondence; any shape that can add text or paint opaque pixels
/// over source text (pen, lines, arrows, outlines, filled shapes, steps, pasted images, spotlights,
/// or blur/pixelate/inverted redactions) falls back to OCR of the rendered composed image.
pub fn can_use_ocr_cache(shapes: &[Shape]) -> bool {
    shapes.iter().all(|shape| {
        matches!(
            shape.kind,
            Kind::Redact(_, RedactStyle::Black, _, false) | Kind::Highlight(_)
        )
    })
}

fn rect_intersection_area(a: Rect, b: Rect) -> f32 {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    (x1 - x0).max(0.) * (y1 - y0).max(0.)
}

/// Fail-closed check: returns true when any positive-area portion of `box_px» overlaps an opaque
/// `Black» redaction (or fails to map back into source coordinates), ensuring partial redactions
/// over charless System OCR words or individual characters never restore hidden source text.
fn intersects_black_redaction(
    box_px: OcrBox,
    orient: Orient,
    layout: Layout,
    blacks: &[Rect],
) -> bool {
    let Some(src) = map_detection_box(box_px.to_rect(), orient, layout, 0.) else {
        return true;
    };
    blacks.iter().any(|&b| rect_intersection_area(src, b) > 0.)
}

/// Extracts plain text from a cached clean `OcrResult» while excluding any words or characters
/// intersecting active opaque `Black» redaction shapes so `Auto PII» -> `Copy text» is instant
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

/// Returns true only when an existing opaque `Black» redaction completely contains `candidate»
/// and no later pasted image layer or neighbor-sampling filter paints over it.
pub(crate) fn already_covered(candidate: Rect, shapes: &[Shape]) -> bool {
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
    use crate::edit::{Layer, pt};
    use crate::ocr::{OcrChar, OcrLine, OcrWord};
    use image::RgbaImage;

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

        let non_opaque = vec![
            redact_shape(target, RedactStyle::Blur, false),
            redact_shape(target, RedactStyle::Pixelate, false),
            redact_shape(target, RedactStyle::Black, true),
        ];
        assert!(!already_covered(target, &non_opaque));

        let partial = [redact_shape(
            Rect { x: 10., y: 20., w: 80., h: 20. },
            RedactStyle::Black,
            false,
        )];
        assert!(!already_covered(target, &partial));

        let exact = [redact_shape(target, RedactStyle::Black, false)];
        assert!(already_covered(target, &exact));

        let enclosing = [redact_shape(
            Rect { x: 5., y: 15., w: 120., h: 30. },
            RedactStyle::Black,
            false,
        )];
        assert!(already_covered(target, &enclosing));

        let uncovered_by_image = [
            redact_shape(target, RedactStyle::Black, false),
            image_shape(Rect { x: 50., y: 15., w: 80., h: 30. }),
        ];
        assert!(!already_covered(target, &uncovered_by_image));

        let disjoint_image = [
            redact_shape(target, RedactStyle::Black, false),
            image_shape(Rect { x: 200., y: 200., w: 40., h: 40. }),
        ];
        assert!(already_covered(target, &disjoint_image));

        let re_covered = [
            redact_shape(target, RedactStyle::Black, false),
            image_shape(Rect { x: 50., y: 15., w: 80., h: 30. }),
            redact_shape(target, RedactStyle::Black, false),
        ];
        assert!(already_covered(target, &re_covered));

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
        let spec0 = ScanSpec { key: k0, mode: PiiMode::Basic, engine: Some(OcrEngine::System) };

        let mut session = PiiSession::new(0);
        let ocr = Arc::new(sample_ocr_words());
        session.store_ocr(k0, OcrEngine::System, ocr.clone());
        session.store_scan(CachedPiiScan {
            spec: spec0,
            boxes: vec![],
            used_ner: false,
            qr_count: 0,
            ocr_unavailable: false,
            complete: true,
        });

        assert!(session.cached_ocr(k0, OcrEngine::System).is_some());
        assert!(session.cached_ocr(k0, OcrEngine::Paddle).is_none());
        assert!(session.cached_scan(spec0).is_some());
        assert!(session.cached_scan(ScanSpec { mode: PiiMode::Model, ..spec0 }).is_none());

        let oriented = editor.orient().size();
        editor.edit().rotate(oriented);
        editor.commit();
        let k_rot = DetectionKey::for_editor(&editor);
        assert_ne!(k_rot, k0);
        assert!(session.cached_ocr(k_rot, OcrEngine::System).is_none());
        assert!(session.cached_scan(ScanSpec { key: k_rot, ..spec0 }).is_none());

        editor.undo();
        let oriented = editor.orient().size();
        editor.edit().flip(oriented);
        editor.commit();
        let k_flip = DetectionKey::for_editor(&editor);
        assert_ne!(k_flip, k0);
        assert!(session.cached_ocr(k_flip, OcrEngine::System).is_none());

        editor.undo();
        editor.set_crop(Rect { x: 20., y: 10., w: 300., h: 150. });
        editor.commit();
        let k_crop = DetectionKey::for_editor(&editor);
        assert_ne!(k_crop, k0);
        session.sync(1, k_crop, true);
        assert!(session.cached_ocr(k0, OcrEngine::System).is_none());
        assert!(session.cached_scan(spec0).is_none());

        editor.edit().shapes.push(image_shape(Rect { x: 0., y: 0., w: 400., h: 200. }));
        editor.commit_placement(0).expect("placement expands canvas");
        editor.edit().shapes.pop();
        editor.commit();
        assert!(editor.doc().crop.is_none());
        assert!(editor.doc().source_clip.is_some());
        let k_clipped = DetectionKey::for_editor(&editor);
        assert_ne!(k_clipped, k0);
        let spec_clipped = ScanSpec { key: k_clipped, ..spec0 };
        session.store_ocr(k_clipped, OcrEngine::System, ocr);
        session.store_scan(CachedPiiScan {
            spec: spec_clipped,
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
        session.sync(2, k_reset, true);
        assert!(session.cached_ocr(k_clipped, OcrEngine::System).is_none());
        assert!(session.cached_scan(spec_clipped).is_none());
    }

    #[test]
    fn copy_text_cache_reuse_never_leaks_black_redacted_secrets() {
        let editor = Editor::new(RgbaImage::new(400, 200));
        let orient = editor.orient();
        let mut layout = editor.layout(false);
        layout.padding = 0.;
        let ocr = sample_ocr_words();

        assert_eq!(
            visible_plain_text(&ocr, orient, layout, &[]),
            "Email: marcos@example.es\nTicket 4821"
        );

        let redactions = [redact_shape(
            Rect { x: 77., y: 17., w: 196., h: 26. },
            RedactStyle::Black,
            false,
        )];
        assert!(can_use_ocr_cache(&redactions));
        let visible = visible_plain_text(&ocr, orient, layout, &redactions);
        assert_eq!(visible, "Email:\nTicket 4821");
        assert!(!visible.contains("marcos@example.es"));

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

        let partial_prefix = [redact_shape(
            Rect { x: 80., y: 20., w: 38., h: 20. },
            RedactStyle::Black,
            false,
        )];
        let visible_partial = visible_plain_text(&ocr, orient, layout, &partial_prefix);
        assert_eq!(visible_partial, "Email:\nTicket 4821");
        assert!(!visible_partial.contains("marcos"));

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
        assert!(!can_use_ocr_cache(&[Shape {
            crop_with_source: false,
            kind: Kind::Pen(vec![pt(0., 0.), pt(40., 40.)]),
            color: [0; 3],
            size: 12.,
        }]));
        assert!(!can_use_ocr_cache(&[Shape {
            crop_with_source: false,
            kind: Kind::Line(pt(0., 0.), pt(40., 40.)),
            color: [0; 3],
            size: 12.,
        }]));
        assert!(!can_use_ocr_cache(&[Shape {
            crop_with_source: false,
            kind: Kind::Arrow(pt(0., 0.), pt(40., 40.)),
            color: [255, 0, 0],
            size: 4.,
        }]));
        assert!(!can_use_ocr_cache(&[Shape {
            crop_with_source: false,
            kind: Kind::Rectangle(Rect { x: 0., y: 0., w: 20., h: 20. }, None),
            color: [255, 0, 0],
            size: 2.,
        }]));
        assert!(can_use_ocr_cache(&[Shape {
            crop_with_source: false,
            kind: Kind::Highlight(Rect { x: 0., y: 0., w: 40., h: 20. }),
            color: [255, 255, 0],
            size: 1.,
        }]));
    }

    #[test]
    fn hover_prewarm_gating_promotion_sync_and_drop_cancel() {
        assert_eq!(prewarm_eligible_with(None, false), None);
        assert_eq!(prewarm_eligible_with(None, true), None);
        assert_eq!(prewarm_eligible_with(Some(PiiMode::Model), false), None);
        assert_eq!(prewarm_eligible_with(Some(PiiMode::Model), true), Some(PiiMode::Model));
        assert_eq!(prewarm_eligible_with(Some(PiiMode::Basic), false), Some(PiiMode::Basic));

        let editor = Editor::new(RgbaImage::new(400, 200));
        let key = DetectionKey::for_editor(&editor);
        let spec = ScanSpec { key, mode: PiiMode::Model, engine: Some(OcrEngine::System) };
        let mut session = PiiSession::new(0);

        let (req1, cancel1) = session.begin_prewarm(spec).expect("first prewarm starts");
        assert!(session.begin_prewarm(spec).is_none());
        assert!(!cancel1.load(Ordering::Relaxed));

        // Clicking Auto PII promotes the matching in-flight pre-warm without restarting.
        assert!(matches!(
            session.promote_or_begin_click(spec, "Scanning...".into()),
            ClickStart::Promoted
        ));
        assert!(session.is_busy_for_user());
        let (done_spec, apply) = session.finish_run(req1).expect("promoted flight finishes");
        assert_eq!(done_spec, spec);
        assert!(apply);
        assert!(!session.is_busy_for_user());

        // Leaving Tool::Redact cancels an unpromoted pre-warm.
        let (_req2, cancel2) = session.begin_prewarm(spec).expect("second prewarm starts");
        session.sync(0, key, false);
        assert!(cancel2.load(Ordering::Relaxed));
        assert_eq!(*session.flight(), PiiFlight::Idle);

        // Bumping the editor revision cancels even an active user-triggered scan and clears status.
        let ClickStart::Start { cancel: cancel_edit, .. } =
            session.promote_or_begin_click(spec, "Scanning...".into())
        else {
            panic!("expected fresh click start");
        };
        assert!(session.sync(1, key, true));
        assert!(cancel_edit.load(Ordering::Relaxed));
        assert!(!session.is_busy_for_user());
        assert_eq!(*session.flight(), PiiFlight::Idle);

        // Dropping PiiSession cancels any running scan automatically.
        let cancel3 = {
            let mut dropped = PiiSession::new(0);
            let (_req, c) = dropped.begin_prewarm(spec).expect("prewarm before drop");
            c
        };
        assert!(cancel3.load(Ordering::Relaxed));
    }

    #[test]
    fn cached_scan_reprojects_against_live_shapes_after_undo_or_delete() {
        let editor = Editor::new(RgbaImage::new(400, 200));
        let orient = editor.orient();
        let mut layout = editor.layout(false);
        layout.padding = 0.;
        let key = DetectionKey::for_editor(&editor);

        let scan = CachedPiiScan {
            spec: ScanSpec { key, mode: PiiMode::Basic, engine: Some(OcrEngine::System) },
            boxes: vec![PiiBox {
                bbox: OcrBox::from_xywh(80., 20., 190., 20.),
                category: PiiCategory::Email,
            }],
            used_ner: false,
            qr_count: 0,
            ocr_unavailable: false,
            complete: true,
        };

        let first = scan.to_outcome(orient, layout, &[]);
        assert_eq!(first.rects.len(), 1);
        assert_eq!(first.total_detected, 1);

        let shapes = [redact_shape(first.rects[0], RedactStyle::Black, false)];
        let second = scan.to_outcome(orient, layout, &shapes);
        assert_eq!(second.rects.len(), 0);
        assert_eq!(second.total_detected, 1);

        let after_undo = scan.to_outcome(orient, layout, &[]);
        assert_eq!(after_undo.rects.len(), 1);
    }

    #[test]
    fn hover_debounce_brush_by_and_click_interruption() {
        let editor = Editor::new(RgbaImage::new(400, 200));
        let key = DetectionKey::for_editor(&editor);
        let spec = ScanSpec { key, mode: PiiMode::Model, engine: Some(OcrEngine::Paddle) };
        let mut session = PiiSession::new(0);

        let tok1 = session.arm_debounce(spec).expect("first hover arms debounce");
        assert!(session.arm_debounce(spec).is_none());
        assert!(session.cancel_debounce());
        assert!(session.consume_debounce_and_begin_prewarm(tok1, spec).is_none());

        // Revision bump cancels pending debounce.
        let tok2 = session.arm_debounce(spec).expect("second hover arms debounce");
        session.sync(1, key, true);
        assert!(session.consume_debounce_and_begin_prewarm(tok2, spec).is_none());

        // Click during pending debounce cancels debounce and launches an active click flight.
        let tok3 = session.arm_debounce(spec).expect("third hover arms debounce");
        let ClickStart::Start { request, .. } =
            session.promote_or_begin_click(spec, "Scanning...".into())
        else {
            panic!("expected fresh click start during debounce");
        };
        assert!(session.consume_debounce_and_begin_prewarm(tok3, spec).is_none());
        assert!(session.finish_run(request).is_some());

        // Caching the scan prevents further hover debounces for the same spec.
        session.store_scan(CachedPiiScan {
            spec,
            boxes: vec![],
            used_ner: true,
            qr_count: 0,
            ocr_unavailable: false,
            complete: true,
        });
        assert!(session.arm_debounce(spec).is_none());
    }
}
