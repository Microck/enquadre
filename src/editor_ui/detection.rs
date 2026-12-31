//! OCR (`Copy text») and PII auto-redaction (`Auto PII») orchestration for `EditorView».

use super::*;
use crate::pii::{ClickStart, DetectionKey, PREWARM_HOVER_DELAY_MS, ScanOutcome, ScanSpec};
use crate::settings::{OcrEngine, PiiMode};
use std::sync::atomic::{AtomicBool, Ordering};

impl EditorView {
    /// Synchronizes `PiiSession» caches and flights with the editor's current revision, geometry
    /// key, and active tool.
    pub(super) fn sync_pii(&mut self) {
        let key = DetectionKey::for_editor(&self.model);
        self.pii
            .sync(self.model.revision(), key, self.tool == Tool::Redact);
    }

    pub(super) fn open_copy_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ocr_status.is_some() {
            return;
        }
        self.finish_text(window);
        let Some(package) = crate::paddle::package() else {
            return self.read_text(OcrEngine::System, true, window, cx);
        };
        if let Some(engine) = crate::settings::load().ocr_engine {
            return self.read_text(engine, true, window, cx);
        }
        self.format_menu = false;
        self.prompt = Some(ChoicePrompt {
            kind: ChoiceKind::Ocr(OcrEngine::System),
            installed: package.installed(),
            error: None,
        });
        self.focus.focus(window);
        cx.notify();
    }

    pub(super) fn read_text(
        &mut self,
        engine: OcrEngine,
        allow_structured: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ocr_status.is_some() {
            return;
        }
        if matches!(self.prompt, Some(ChoicePrompt { kind: ChoiceKind::Ocr(_), .. })) {
            self.prompt = None;
            let _ = crate::settings::update(|s| s.ocr_engine = Some(engine));
        }

        let det_key = DetectionKey::for_editor(&self.model);
        let cache_safe = crate::pii::can_use_ocr_cache(&self.model.doc().shapes);
        if allow_structured
            && cache_safe
            && let Some(cached) = self.pii.cached_ocr(det_key, engine)
        {
            self.copy_request += 1;
            let text = crate::pii::visible_plain_text(
                &cached,
                self.model.orient(),
                self.model.detection_layout(),
                &self.model.doc().shapes,
            );
            let label = if text.is_empty() {
                "No text found"
            } else if (self.hooks.copy_text)(text, cx) {
                "Copied text"
            } else {
                "Could not copy text"
            };
            self.confirm(label, cx);
            return;
        }

        let download = engine == OcrEngine::Paddle
            && crate::paddle::package().is_some_and(|package| !package.installed());
        self.ocr_status = Some(if download {
            "Downloading PaddleOCR…"
        } else {
            "Reading text…"
        });
        self.copy_request += 1;
        let request = self.copy_request;
        let structured_cache = allow_structured
            && cache_safe
            && !download
            && (engine == OcrEngine::System
                || crate::pii::preferred_ocr_engine(Some(OcrEngine::Paddle)) == OcrEngine::Paddle);
        let image = if structured_cache {
            self.model.render_for_detection().0
        } else {
            self.model.render(false)
        };
        let copy_text = self.hooks.copy_text.clone();
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            enum OcrPayload {
                Structured(crate::ocr::OcrResult),
                Plain(String),
            }

            let res = cx
                .background_executor()
                .spawn(async move {
                    if structured_cache {
                        let ocr = match engine {
                            OcrEngine::System => crate::ocr::recognize_structured(&image)?,
                            OcrEngine::Paddle => crate::pii::recognize_paddle_structured(&image, None)?
                                .ok_or_else(|| "PaddleOCR helper unavailable.".to_owned())?,
                        };
                        Ok::<_, String>(OcrPayload::Structured(ocr))
                    } else {
                        let text = match engine {
                            OcrEngine::System => crate::ocr::recognize(&image)?,
                            OcrEngine::Paddle => crate::paddle::package()
                                .ok_or("Unsupported device")?
                                .recognize(&image, download)?,
                        };
                        Ok(OcrPayload::Plain(text))
                    }
                })
                .await;

            let _ = this.update_in(cx, |this, window, cx| {
                this.ocr_status = None;
                cx.notify();
                if this.copy_request != request {
                    return;
                }
                let payload = match res {
                    Ok(payload) => payload,
                    Err(error) => {
                        if let Some(package) = crate::paddle::package() {
                            let fallback = match engine {
                                OcrEngine::System => OcrEngine::Paddle,
                                OcrEngine::Paddle => OcrEngine::System,
                            };
                            this.prompt = Some(ChoicePrompt {
                                kind: ChoiceKind::Ocr(fallback),
                                installed: package.installed(),
                                error: Some(error),
                            });
                            this.focus.focus(window);
                        } else {
                            this.confirm("No text recognition", cx);
                        }
                        return;
                    }
                };

                let text = match payload {
                    OcrPayload::Plain(text) => text,
                    OcrPayload::Structured(ocr) => {
                        let ocr = Arc::new(ocr);
                        let same_key = DetectionKey::for_editor(&this.model) == det_key;
                        if same_key {
                            this.pii.store_ocr(det_key, engine, ocr.clone());
                        }
                        // Validate cache safety and compute visible text on the UI thread against
                        // live shapes so edits made while OCR was running never leak hidden text.
                        if !same_key || !crate::pii::can_use_ocr_cache(&this.model.doc().shapes) {
                            this.read_text(engine, false, window, cx);
                            return;
                        }
                        crate::pii::visible_plain_text(
                            &ocr,
                            this.model.orient(),
                            this.model.detection_layout(),
                            &this.model.doc().shapes,
                        )
                    }
                };

                let label = if text.is_empty() {
                    "No text found"
                } else if copy_text(text, cx) {
                    "Copied text"
                } else {
                    "Could not copy text"
                };
                this.confirm(label, cx);
            });
        })
        .detach();
    }

    pub(super) fn open_auto_pii(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pii.is_busy_for_user() || !matches!(self.drag, Drag::None) {
            return;
        }
        self.finish_text(window);
        self.sync_pii();
        self.format_menu = false;
        let Some(package) = crate::pii::package() else {
            return self.run_auto_pii(PiiMode::Basic, window, cx);
        };
        if let Some(mode) = crate::settings::load().pii_mode {
            return self.run_auto_pii(mode, window, cx);
        }
        self.prompt = Some(ChoicePrompt {
            kind: ChoiceKind::Pii(PiiMode::Model),
            installed: package.installed(),
            error: None,
        });
        self.focus.focus(window);
        cx.notify();
    }

    pub(super) fn run_auto_pii(
        &mut self,
        mode: PiiMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pii.cancel_debounce();
        if self.pii.is_busy_for_user() || !matches!(self.drag, Drag::None) {
            return;
        }
        if matches!(self.prompt, Some(ChoicePrompt { kind: ChoiceKind::Pii(_), .. })) {
            self.prompt = None;
            let _ = crate::settings::update(|s| s.pii_mode = Some(mode));
        }
        self.sync_pii();

        let need_download = mode == PiiMode::Model
            && crate::pii::package().is_some_and(|p| !p.installed());
        let spec = ScanSpec {
            key: DetectionKey::for_editor(&self.model),
            mode,
            engine: crate::settings::load().ocr_engine,
        };

        // Fast path 1: full scan already completed (from hover pre-warm or repeat click).
        if !need_download
            && let Some(cached_scan) = self.pii.cached_scan(spec).cloned()
        {
            let outcome = cached_scan.to_outcome(
                self.model.orient(),
                self.model.detection_layout(),
                &self.model.doc().shapes,
            );
            self.apply_pii_outcome(mode, outcome, window, cx);
            return;
        }

        // Fast path 2: promote a matching in-flight hover pre-warm without restarting OCR or NER,
        // or start a fresh user-triggered scan.
        let status = if need_download {
            "Downloading PII model…"
        } else {
            "Scanning for PII…"
        }
        .to_owned();
        if need_download {
            self.pii.cancel_all();
        }
        match self.pii.promote_or_begin_click(spec, status) {
            ClickStart::Promoted => cx.notify(),
            ClickStart::Start { request, cancel } => {
                cx.notify();
                self.spawn_pii_scan(request, spec, need_download, cancel, window, cx);
            }
        }
    }

    /// Arms the 70 ms hover-intent debounce on `Auto PII» so brushing across the button never
    /// spawns a background OCR/NER worker.
    pub(super) fn arm_pii_prewarm_hover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tool != Tool::Redact
            || !matches!(self.drag, Drag::None)
            || self.pii.is_busy_for_user()
            || self.prompt.is_some()
        {
            return;
        }
        let saved = crate::settings::load();
        let Some(mode) = crate::pii::prewarm_eligible(saved.pii_mode) else {
            return;
        };
        self.sync_pii();
        let spec = ScanSpec {
            key: DetectionKey::for_editor(&self.model),
            mode,
            engine: saved.ocr_engine,
        };
        let Some(token) = self.pii.arm_debounce(spec) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(PREWARM_HOVER_DELAY_MS))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.tool != Tool::Redact
                    || !matches!(this.drag, Drag::None)
                    || this.pii.is_busy_for_user()
                    || this.prompt.is_some()
                {
                    this.pii.cancel_debounce();
                    return;
                }
                let saved = crate::settings::load();
                let Some(mode) = crate::pii::prewarm_eligible(saved.pii_mode) else {
                    this.pii.cancel_debounce();
                    return;
                };
                let live_spec = ScanSpec {
                    key: DetectionKey::for_editor(&this.model),
                    mode,
                    engine: saved.ocr_engine,
                };
                let Some((request, cancel)) =
                    this.pii.consume_debounce_and_begin_prewarm(token, live_spec)
                else {
                    return;
                };
                this.spawn_pii_scan(request, live_spec, false, cancel, window, cx);
            });
        })
        .detach();
    }

    pub(super) fn cancel_pii_hover_debounce(&mut self) {
        self.pii.cancel_debounce();
    }

    fn spawn_pii_scan(
        &mut self,
        request: usize,
        spec: ScanSpec,
        need_download: bool,
        cancel: Arc<AtomicBool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (det_image, _, _) = self.model.render_for_detection();
        let want_engine = crate::pii::preferred_ocr_engine(spec.engine);
        let cached_ocr = (!need_download)
            .then(|| {
                self.pii
                    .cached_ocr(spec.key, want_engine)
                    .map(|ocr| (want_engine, ocr))
            })
            .flatten();

        cx.spawn_in(window, async move |this, cx| {
            if need_download {
                let cancel_dl = cancel.clone();
                let dl = cx
                    .background_executor()
                    .spawn(async move {
                        crate::pii::package()
                            .ok_or_else(|| "Unsupported device.".to_owned())?
                            .install(Some(&cancel_dl))
                    })
                    .await;
                if let Err(error) = dl {
                    let _ = this.update_in(cx, |this, window, cx| {
                        if let Some((done_spec, apply)) = this.pii.finish_run(request)
                            && apply
                            && !cancel.load(Ordering::Relaxed)
                        {
                            this.handle_pii_error(done_spec.mode, error, window, cx);
                        }
                    });
                    return;
                }
                let still_live = this
                    .update(cx, |this, cx| {
                        if !this.pii.is_running_request(request) || cancel.load(Ordering::Relaxed) {
                            return false;
                        }
                        this.pii.set_status(Some("Scanning for PII…".to_owned()));
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !still_live {
                    return;
                }
            }

            let cancel_scan = cancel.clone();
            let result = cx
                .background_executor()
                .spawn(async move { crate::pii::run_scan(&det_image, spec, cached_ocr, &cancel_scan) })
                .await;

            let _ = this.update_in(cx, |this, window, cx| {
                let Some((done_spec, apply)) = this.pii.finish_run(request) else {
                    return;
                };
                if cancel.load(Ordering::Relaxed) {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(exec) => {
                        let same_key = DetectionKey::for_editor(&this.model) == done_spec.key;
                        if same_key {
                            if let Some((eng, ocr)) = exec.ocr {
                                this.pii.store_ocr(done_spec.key, eng, ocr);
                            }
                            if exec.scan.complete {
                                this.pii.store_scan(exec.scan.clone());
                            }
                        }
                        if apply {
                            if !same_key || !matches!(this.drag, Drag::None) {
                                cx.notify();
                                return;
                            }
                            let outcome = exec.scan.to_outcome(
                                this.model.orient(),
                                this.model.detection_layout(),
                                &this.model.doc().shapes,
                            );
                            this.apply_pii_outcome(done_spec.mode, outcome, window, cx);
                        }
                    }
                    Err(error) => {
                        if apply {
                            this.handle_pii_error(done_spec.mode, error, window, cx);
                        }
                    }
                }
            });
        })
        .detach();
    }

    fn apply_pii_outcome(
        &mut self,
        mode: PiiMode,
        outcome: ScanOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let added = self.model.add_auto_redactions(&outcome.rects);
        if added > 0 {
            self.selected = None;
            self.discard_frame(window);
        }
        self.sync_pii();
        let note = if outcome.ocr_unavailable {
            " (QR only; text OCR unavailable)"
        } else if mode == PiiMode::Model && !outcome.used_ner {
            " (basic scan)"
        } else {
            ""
        };
        let label: SharedString = if added == 0 && outcome.total_detected > 0 {
            format!("Already redacted{note}").into()
        } else if added == 0 {
            format!("No PII found{note}").into()
        } else if added == 1 {
            format!("Redacted 1 item{note}").into()
        } else {
            format!("Redacted {added} items{note}").into()
        };
        self.confirm(label, cx);
    }

    fn handle_pii_error(
        &mut self,
        mode: PiiMode,
        error: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(package) = crate::pii::package() {
            let fallback = match mode {
                PiiMode::Model => PiiMode::Basic,
                PiiMode::Basic => PiiMode::Model,
            };
            self.prompt = Some(ChoicePrompt {
                kind: ChoiceKind::Pii(fallback),
                installed: package.installed(),
                error: Some(error),
            });
            self.focus.focus(window);
            cx.notify();
        } else {
            self.confirm(error, cx);
        }
    }
}
