//! The settings window (`Enquadre --settings`), a small GPUI process the tray starts, like the
//! editor. Every change is written to the settings file at once, so there is no Save button and
//! nothing to lose; the tray and the next capture read the file when they need a value.
//!
//! The tray releases every shortcut while this window is open, so any of them can be pressed
//! here, and registers the saved ones when it closes. Start at login stays in the tray menu: it
//! talks to the platform (the Run key, LaunchAgents) rather than to the settings file.

use crate::editor_ui::{
    BG, EDGE, FOCUS, HOVER, MONO_FONT, PRESSED, QUIET, RAISED, SUBTLE, TEXT, UI_FONT, icon_svg,
};
use crate::settings::{self, OcrEngine, Quick, Settings, Trigger};
use gpui::prelude::*;
use gpui::{
    AnimationExt, App, Bounds, ClipboardEntry, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, SharedString,
    Window, div, px, rgb, rgba, size,
};

/// Two columns side by side: the shortcut and capture screen on the left, saving, after-capture
/// and updates on the right. A column is 420 px so the command field inside it stays 400 px (see
/// `render`).
const COLUMN: f32 = 420.;
const GUTTER: f32 = 24.;
const PAD: f32 = 14.;
const WIDTH: f32 = 2. * COLUMN + GUTTER + 2. * PAD;
// Fits both columns, including two Own quick-shortcut fields on the left and the PaddleOCR
// download/status row under Text recognition on the right.
const HEIGHT: f32 = 592.;

enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available(crate::update::Release),
    Error(String),
}

enum PaddleStatus {
    Idle,
    Downloading,
    Installed,
    Error(String),
}

fn system_ocr_label() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows native",
        "macos" => "macOS native",
        _ => "Tesseract",
    }
}

pub struct SettingsView {
    saved: Settings,
    capture_shortcut: Entity<CaptureShortcut>,
    /// The after-capture command being typed; written to the file on every change.
    command: String,
    command_focus: FocusHandle,
    command_problem: Option<&'static str>,
    /// The quick-copy and quick-save shortcut fields: focused while they wait for keys, and why
    /// the last keys pressed can't be a shortcut.
    copy_keys: FocusHandle,
    save_keys: FocusHandle,
    keys_problem: Option<String>,
    recording_own: Option<Trigger>,
    /// The switch changed last and a count of changes, so only that switch animates.
    flipped: Option<(&'static str, usize)>,
    flips: usize,
    install: crate::update::InstallMethod,
    update_status: UpdateStatus,
    paddle_status: PaddleStatus,
}

impl SettingsView {
    /// Changes the saved settings and keeps the view's copy in step.
    fn change(&mut self, edit: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let changed = settings::update(|saved| {
            let before_dock = saved.dock_icon;
            edit(saved);
            saved.dock_icon != before_dock
        });
        self.saved = settings::load();
        #[cfg(target_os = "macos")]
        if matches!(changed, Ok(true)) {
            crate::unix::notify_dock_icon_changed();
        }
        #[cfg(not(target_os = "macos"))]
        let _ = changed;
        cx.notify();
    }

    fn set_command(&mut self, command: String, cx: &mut Context<Self>) {
        self.command = command;
        let after = Some(self.command.trim().to_owned()).filter(|c| !c.is_empty());
        self.change(|saved| saved.after = after, cx);
    }

    /// A minimal one-line text field: typing appends, Backspace deletes the last character
    /// (Ctrl or Alt: the whole field), Ctrl/Cmd+V pastes. No caret movement or IME; a shell
    /// command doesn't need them, and GPUI has no stock text input to build on.
    fn command_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        let command_key = stroke.modifiers.control || stroke.modifiers.platform;
        let mut command = self.command.clone();
        match stroke.key.as_str() {
            "backspace" if command_key || stroke.modifiers.alt => command.clear(),
            "backspace" => {
                command.pop();
            }
            "v" if command_key => {
                let pasted = cx.read_from_clipboard().and_then(|item| {
                    item.entries().iter().find_map(|entry| match entry {
                        ClipboardEntry::String(text) => Some(text.text().to_owned()),
                        _ => None,
                    })
                });
                let Some(pasted) = pasted else { return };
                if pasted.contains(['\n', '\r']) {
                    cx.stop_propagation();
                    self.command_problem = Some("Paste a single-line command. The current command was not changed.");
                    cx.notify();
                    return;
                }
                command.push_str(&pasted);
            }
            "enter" | "escape" | "tab" => return window.blur(),
            _ if !command_key => match &stroke.key_char {
                Some(text) => command.push_str(text),
                None => return,
            },
            _ => return,
        }
        cx.stop_propagation();
        self.command_problem = None;
        self.set_command(command, cx);
    }

    /// Keys pressed while a quick shortcut field (`trigger`) waits: the first full combination
    /// becomes the shortcut; Escape gives up. The tray takes its shortcuts back, registering the
    /// new ones, when this window closes.
    fn shortcut_key(&mut self, trigger: Trigger, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        cx.stop_propagation();
        match stroke.key.as_str() {
            "escape" if !stroke.modifiers.modified() => {
                self.keys_problem = None;
                self.recording_own = None;
                window.blur();
            }
            "shift" | "control" | "alt" | "platform" | "function" => return,
            _ => match accelerator(event).and_then(|keys| self.set_own(trigger, Some(keys))) {
                Ok(()) => {
                    self.keys_problem = None;
                    self.recording_own = None;
                    window.blur();
                }
                Err(problem) => self.keys_problem = Some(problem),
            },
        }
        cx.notify();
    }

    /// Puts `trigger` on its own shortcut, `keys` if given, else the one it has or derives.
    /// The check against the other shortcuts runs inside the write, on the file as it is then:
    /// another Settings window may have changed them since this one read it.
    fn set_own(&mut self, trigger: Trigger, keys: Option<String>) -> Result<(), String> {
        let saved = settings::update(|s| {
            let mut candidate = s.clone();
            let (own, quick) = match trigger {
                Trigger::Save => (&mut candidate.save_shortcut, &mut candidate.quick_save),
                _ => (&mut candidate.copy_shortcut, &mut candidate.quick_copy),
            };
            if keys.is_some() {
                *own = keys;
            }
            *quick = Quick::Own;
            let problem = match quick_accelerator(&candidate, trigger) {
                Some(keys) => shortcut_conflict(&candidate, trigger, &keys),
                None => Some("Record a shortcut to turn on Own shortcut."),
            };
            match problem {
                Some(problem) => Err(problem.to_owned()),
                None => {
                    *s = candidate;
                    Ok(())
                }
            }
        });
        self.saved = settings::load();
        saved.map_err(|error| format!("Could not save the shortcut: {error}"))?
    }

    /// A quick action's rows: where it lives, and its own shortcut when it has one.
    fn quick_rows(&self, trigger: Trigger, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, keys_label, quick, focus, ids) = match trigger {
            Trigger::Save => ("Quick save", "Quick-save shortcut", self.saved.quick_save, &self.save_keys, ["save-off", "save-main", "save-own", "save-keys"]),
            _ => ("Quick copy", "Quick-copy shortcut", self.saved.quick_copy, &self.copy_keys, ["copy-off", "copy-main", "copy-own", "copy-keys"]),
        };
        let set: fn(&mut Settings, Quick) = match trigger {
            Trigger::Save => |s, v| s.quick_save = v,
            _ => |s, v| s.quick_copy = v,
        };
        #[cfg(target_os = "linux")]
        if crate::wayland::is_session() {
            return div()
                .child(Self::row(label).child(self.segments(
                    if quick == Quick::Own { Quick::Off } else { quick },
                    [(ids[0], "Off", Quick::Off), (ids[1], "Main shortcut", Quick::Main)],
                    move |this, value, _, cx| this.change(|s| set(s, value), cx),
                    cx,
                )))
                .child(Self::command_hint(trigger, ids[3]));
        }
        let waiting = focus.is_focused(window);
        let keys: SharedString = if waiting {
            "Press keys…".into()
        } else {
            quick_accelerator(&self.saved, trigger).map_or_else(|| "Not set".into(), |keys| hotkey_label(&keys).into())
        };
        let focus = focus.clone();
        div()
            .flex()
            .flex_col()
            .child(Self::row(label).child(self.segments(
                quick,
                [(ids[0], "Off", Quick::Off), (ids[1], "Main shortcut", Quick::Main), (ids[2], "Own shortcut", Quick::Own)],
                move |this, value, window, cx| {
                    this.recording_own = None;
                    this.keys_problem = None;
                    window.blur();
                    if value == Quick::Own {
                        // Without usable keys, record some: the field shows why and waits.
                        if let Err(problem) = this.set_own(trigger, None) {
                            this.keys_problem = Some(problem);
                            this.recording_own = Some(trigger);
                            let focus = if trigger == Trigger::Save { &this.save_keys } else { &this.copy_keys };
                            focus.focus(window);
                        }
                        cx.notify();
                        return;
                    }
                    this.change(|s| set(s, value), cx);
                },
                cx,
            )))
            .when(quick == Quick::Own || self.recording_own == Some(trigger), |rows| {
                rows.child(
                    Self::row(keys_label).child(
                        div()
                            .id(ids[3])
                            .track_focus(&focus)
                            .flex()
                            .items_center()
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(7.))
                            .bg(rgb(if waiting { 0x3a1a26 } else { RAISED }))
                            .border_1()
                            .border_color(if waiting { rgb(crate::editor_ui::ACCENT).into() } else { rgba(EDGE) })
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(13.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.keys_problem = None;
                                if this.recording_own != Some(trigger) {
                                    this.recording_own = None;
                                }
                                focus.focus(window);
                                cx.notify();
                            }))
                            .on_key_down(cx.listener(move |this, event, window, cx| this.shortcut_key(trigger, event, window, cx)))
                            .child(keys),
                    ),
                )
            })
    }

    /// The capture shortcut: the field the welcome window uses too, or on Wayland, where apps
    /// get no global shortcuts, the command to bind in the desktop's settings.
    fn capture_row(&self) -> gpui::AnyElement {
        #[cfg(target_os = "linux")]
        if crate::wayland::is_session() {
            return div()
                .child(Self::row("Capture shortcut"))
                .child(Self::command_hint(Trigger::Main, "capture-command"))
                .into_any_element();
        }
        div().px(px(10.)).child(self.capture_shortcut.clone()).into_any_element()
    }

    /// Wayland: binding this installation's command for `trigger` in the desktop's settings
    /// stands in for a global shortcut. A hint, and a button that copies the command.
    #[cfg(target_os = "linux")]
    fn command_hint(trigger: Trigger, id: &'static str) -> gpui::Div {
        let flags = match trigger {
            Trigger::Main => "--capture",
            Trigger::Copy => "--capture --copy",
            Trigger::Save => "--capture --save",
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(10.))
            .child(div().text_size(px(12.)).text_color(rgb(QUIET)).child(format!("Bind {flags} in your desktop settings.")))
            .when_some(crate::desktop_capture_command(trigger), |row, command| {
                row.child(Self::small_button(id).text_size(px(12.)).child("Copy command").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(command.clone()));
                }))
            })
    }

    /// Choices in one pill, the chosen one raised.
    fn segments<T: Copy + PartialEq + 'static, const N: usize>(
        &self,
        current: T,
        choices: [(&'static str, &'static str, T); N],
        set: impl Fn(&mut Self, T, &mut Window, &mut Context<Self>) + Copy + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut pill = div().flex().p(px(2.)).gap(px(2.)).rounded(px(8.)).bg(rgb(RAISED));
        for (id, label, value) in choices {
            let on = value == current;
            pill = pill.child(
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .h(px(26.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .text_color(rgb(if on { TEXT } else { SUBTLE }))
                    .when(on, |s| s.bg(rgb(0x3b3b40)))
                    .when(!on, |s| s.hover(|s| s.bg(rgba(HOVER))))
                    .on_click(cx.listener(move |this, _, window, cx| set(this, value, window, cx)))
                    .child(label),
            );
        }
        pill
    }

    fn toggle(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        flip: fn(&mut Settings),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // A switch: the whole row is the hit area, not just the 32 px track.
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_between()
            .h(px(36.))
            .px(px(10.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(rgba(HOVER)))
            .active(|s| s.bg(rgba(PRESSED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.flips += 1;
                this.flipped = Some((id, this.flips));
                this.change(flip, cx)
            }))
            .child(label)
            .child(switch(id, on, self.flipped.filter(|(which, _)| *which == id).map(|(_, n)| n)))
    }

    fn row(label: &'static str) -> gpui::Div {
        div().flex().items_center().justify_between().h(px(36.)).px(px(10.)).child(label)
    }

    fn small_button(id: &'static str) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .h(px(28.))
            .min_w(px(28.))
            .px(px(8.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(rgba(HOVER)))
            .active(|s| s.bg(rgba(PRESSED)))
    }

    fn section(title: &'static str) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().px(px(10.)).pb(px(4.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(QUIET)).child(title))
    }

    fn select_ocr(&mut self, engine: OcrEngine, cx: &mut Context<Self>) {
        if !matches!(self.paddle_status, PaddleStatus::Downloading) {
            self.paddle_status = PaddleStatus::Idle;
        }
        self.change(|s| s.ocr_engine = Some(engine), cx);
    }

    fn download_paddle(&mut self, cx: &mut Context<Self>) {
        if matches!(self.paddle_status, PaddleStatus::Downloading) {
            return;
        }
        let Some(package) = crate::paddle::package() else {
            return;
        };
        self.paddle_status = PaddleStatus::Downloading;
        cx.notify();
        let (sender, receiver) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = sender.send_blocking(package.install());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(result) = receiver.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.paddle_status = match result {
                        Ok(()) => PaddleStatus::Installed,
                        Err(error) => PaddleStatus::Error(error),
                    };
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = answer.await
                && let Some(folder) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.change(|saved| saved.folder = Some(folder), cx));
            }
        })
        .detach();
    }

    fn check_updates(&mut self, cx: &mut Context<Self>) {
        if matches!(self.update_status, UpdateStatus::Checking) {
            return;
        }
        self.update_status = UpdateStatus::Checking;
        cx.notify();
        let (sender, receiver) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = sender.send_blocking(crate::update::check_latest());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(result) = receiver.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.saved = settings::load();
                    this.update_status = match result {
                        Ok(crate::update::CheckResult::UpToDate) => UpdateStatus::UpToDate,
                        Ok(crate::update::CheckResult::UpdateAvailable(release)) => UpdateStatus::Available(release),
                        Err(error) => UpdateStatus::Error(error),
                    };
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &self.saved;
        let quality = s.quality;
        // Without a chosen folder, direct saves go to Pictures on every platform; Windows lets
        // its dialog pick its own starting folder when Ask where to save is on.
        let folder: SharedString = s.folder.as_ref().map_or_else(
            || if cfg!(windows) && s.ask_save { "Windows default".into() } else { "Pictures".into() },
            |f| f.display().to_string().into(),
        );
        let typing = self.command_focus.is_focused(window);

        let delay = s.delay;
        let shortcuts = Self::section("Shortcut")
            .child(self.capture_row())
            .child(
                Self::row("Delay before capture").child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            Self::small_button("delay-down")
                                .child(icon_svg("minus.svg", 14., if delay > 0 { TEXT } else { QUIET }))
                                .on_click(cx.listener(|this, _, _, cx| this.change(|s| s.delay = s.delay.saturating_sub(1), cx))),
                        )
                        .child(div().w(px(36.)).text_center().font_family(MONO_FONT).child(format!("{delay} s")))
                        .child(
                            Self::small_button("delay-up")
                                .child(icon_svg("plus.svg", 14., if delay < 10 { TEXT } else { QUIET }))
                                .on_click(cx.listener(|this, _, _, cx| this.change(|s| s.delay = (s.delay + 1).min(10), cx))),
                        ),
                ),
            )
            .child(self.quick_rows(Trigger::Copy, window, cx))
            .child(self.quick_rows(Trigger::Save, window, cx))
            .child(
                div().px(px(10.)).text_size(px(12.)).text_color(rgb(if self.keys_problem.is_some() { 0xff8a8a } else { QUIET })).child(
                    self.keys_problem.clone().unwrap_or_else(|| {
                        let main = match (s.quick_copy == Quick::Main, s.quick_save == Quick::Main) {
                            (true, true) => "copies and saves the selection as soon as you let go",
                            (true, false) => "copies the selection as soon as you let go",
                            (false, true) => "saves the selection to the save folder as soon as you let go",
                            (false, false) => "shows Copy, Save and Edit under the selection",
                        };
                        format!("The main shortcut {main}.")
                    }),
                ),
            );

        let capture = Self::section("Capture screen")
            .child(self.toggle("snap", "Snap to windows", s.snap, |s| s.snap = !s.snap, cx))
            .child(self.toggle("magnifier", "Magnifier", s.magnifier, |s| s.magnifier = !s.magnifier, cx))
            .child(self.toggle("cursor", "Include cursor", s.cursor, |s| s.cursor = !s.cursor, cx))
            .child(self.toggle("icon-only", "Icon-only buttons", s.icon_only, |s| s.icon_only = !s.icon_only, cx));

        let saving = Self::section("Saving")
            .child(self.toggle("ask-save", "Ask where to save", s.ask_save, |s| s.ask_save = !s.ask_save, cx))
            .child(
                Self::row("Save folder").gap(px(12.)).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .min_w_0()
                        .child(div().min_w_0().truncate().text_color(rgb(SUBTLE)).text_size(px(13.)).child(folder))
                        .child(
                            Self::small_button("folder")
                                .flex_none()
                                .font_weight(FontWeight::MEDIUM)
                                .child("Change")
                                .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
                        ),
                ),
            )
            .child(
                Self::row("JPEG quality").child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            Self::small_button("quality-down")
                                .child(icon_svg("minus.svg", 14., if quality > 10 { TEXT } else { QUIET }))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.change(|s| s.quality = s.quality.saturating_sub(5).max(10), cx)
                                })),
                        )
                        .child(div().w(px(36.)).text_center().font_family(MONO_FONT).child(quality.to_string()))
                        .child(
                            Self::small_button("quality-up")
                                .child(icon_svg("plus.svg", 14., if quality < 100 { TEXT } else { QUIET }))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.change(|s| s.quality = (s.quality + 5).min(100), cx)
                                })),
                        ),
                ),
            );

        let notifications = s.notifications;
        let after = Self::section("After capture")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .px(px(10.))
                    .when(cfg!(windows), |d| d.pb(px(4.)))
                    .child(
                        div()
                            .id("command")
                            .track_focus(&self.command_focus)
                            .flex()
                            .items_center()
                            .h(px(36.))
                            .px(px(10.))
                            .rounded(px(8.))
                            .bg(rgb(RAISED))
                            .border_1()
                            .border_color(if typing { rgba(FOCUS) } else { rgba(EDGE) })
                            .cursor_text()
                            .overflow_hidden()
                            .font_family(MONO_FONT)
                            .text_size(px(12.))
                            .whitespace_nowrap()
                            .on_click(cx.listener(|this, _, window, _| this.command_focus.focus(window)))
                            .on_key_down(cx.listener(Self::command_key))
                            .child(if self.command.is_empty() && !typing {
                                div().text_color(rgb(QUIET)).child("curl -s -F file=@{file} https://…")
                            } else {
                                // The auto margin keeps short commands on the left. When the text
                                // overflows, end alignment keeps the typing end in view.
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_w_0()
                                    .justify_end()
                                    .child(
                                        div()
                                            .mr_auto()
                                            .flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .child(self.command.clone())
                                            .when(typing, |s| s.child(div().w(px(1.5)).h(px(16.)).ml(px(1.)).bg(rgb(TEXT)))),
                                    )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(if self.command_problem.is_some() { 0xff8a8a } else { QUIET }))
                            .child(self.command_problem.unwrap_or("Runs after every copy or save. {file} is the image; a link it prints is copied.")),
                    ),
            )
            .when(cfg!(windows), |section| {
                section.child(self.toggle(
                    "notifications",
                    "Tray notifications",
                    notifications,
                    |s| s.notifications = !s.notifications,
                    cx,
                ))
            });

        let updates = if self.install.is_managed() {
            let manager = self.install.manager_name().unwrap_or("your package manager");
            let mut section = Self::section("Updates").child(
                div()
                    .px(px(10.))
                    .text_size(px(12.))
                    .text_color(rgb(SUBTLE))
                    .child(format!("Updates are managed by {manager}.")),
            );
            if let Some(command) = self.install.upgrade_command() {
                section = section.child(
                    div()
                        .mx(px(10.))
                        .mt(px(4.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .bg(rgb(RAISED))
                        .border_1()
                        .border_color(rgba(EDGE))
                        .font_family(MONO_FONT)
                        .text_size(px(12.))
                        .text_color(rgb(TEXT))
                        .child(command),
                );
            }
            section
        } else {
            let transport_ok = crate::update::transport_available();
            let (status_text, status_color, download_url): (SharedString, u32, Option<String>) =
                match &self.update_status {
                    UpdateStatus::Idle if !transport_ok => {
                        ("Install curl to check for updates.".into(), 0xff8a8a, None)
                    }
                    UpdateStatus::Idle if s.check_updates => {
                        ("Checks GitHub releases once a day.".into(), QUIET, None)
                    }
                    UpdateStatus::Idle => ("Automatic checks are off.".into(), QUIET, None),
                    UpdateStatus::Checking => ("Checking for updates...".into(), SUBTLE, None),
                    UpdateStatus::UpToDate => (
                        concat!("Up to date (", env!("CARGO_PKG_VERSION"), ").").into(),
                        SUBTLE,
                        None,
                    ),
                    UpdateStatus::Available(release) => (
                        format!("Version {} is available.", release.version).into(),
                        TEXT,
                        Some(release.url.clone()),
                    ),
                    UpdateStatus::Error(error) => (error.clone().into(), 0xff8a8a, None),
                };
            let action = if let Some(url) = download_url {
                Self::small_button("download-update")
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .child("Download")
                    .on_click(move |_, _, cx| cx.open_url(&url))
            } else {
                let checking = matches!(self.update_status, UpdateStatus::Checking);
                Self::small_button("check-updates-now")
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(if checking { QUIET } else { TEXT }))
                    .child("Check now")
                    .on_click(cx.listener(|this, _, _, cx| this.check_updates(cx)))
            };
            Self::section("Updates")
                .child(self.toggle(
                    "check-updates",
                    "Check for updates",
                    s.check_updates,
                    |s| s.check_updates = !s.check_updates,
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .px(px(10.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(status_color))
                                .child(status_text),
                        )
                        .child(action),
                )
        };

        let column = || div().w(px(COLUMN)).flex_none().flex().flex_col().gap(px(16.));
        let right = column()
            .child(saving)
            .child(after)
            .when(cfg!(target_os = "macos"), |view| {
                view.child(self.toggle(
                    "dock-icon",
                    "Show Dock icon",
                    s.dock_icon,
                    |s| s.dock_icon = !s.dock_icon,
                    cx,
                ))
            })
            .when_some(crate::paddle::package(), |view, package| {
                let installed = package.installed();
                let mut ocr = div().flex().flex_col().gap(px(4.)).child(
                    Self::row("Text recognition").child(self.segments(
                        s.ocr_engine,
                        [
                            ("ocr-system", system_ocr_label(), Some(OcrEngine::System)),
                            ("ocr-paddle", "PaddleOCR", Some(OcrEngine::Paddle)),
                        ],
                        |this, engine, _, cx| {
                            if let Some(engine) = engine {
                                this.select_ocr(engine, cx);
                            }
                        },
                        cx,
                    )),
                );
                if s.ocr_engine == Some(OcrEngine::Paddle) {
                    let status: Option<(SharedString, u32, Option<&'static str>)> = match &self.paddle_status {
                        PaddleStatus::Downloading => Some(("Downloading PaddleOCR...".into(), SUBTLE, None)),
                        PaddleStatus::Installed => Some(("PaddleOCR is ready.".into(), SUBTLE, None)),
                        PaddleStatus::Error(error) if !installed => {
                            Some((error.clone().into(), 0xff8a8a, Some("Retry")))
                        }
                        _ if !installed => Some((
                            format!("Downloads {:.1} MB on first use.", package.download_size_mb()).into(),
                            QUIET,
                            Some("Download"),
                        )),
                        _ => None,
                    };
                    if let Some((text, color, action)) = status {
                        ocr = ocr.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(12.))
                                .px(px(10.))
                                .child(div().min_w_0().flex_1().text_size(px(12.)).text_color(rgb(color)).child(text))
                                .when_some(action, |row, label| {
                                    row.child(
                                        Self::small_button("download-paddle")
                                            .flex_none()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(label)
                                            .on_click(cx.listener(|this, _, _, cx| this.download_paddle(cx))),
                                    )
                                }),
                        );
                    }
                }
                view.child(ocr)
            })
            .child(updates);

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(PAD))
            .pt(px(18.))
            .bg(rgb(BG))
            .font_family(UI_FONT)
            .text_size(px(14.))
            .text_color(rgb(TEXT))
            .child(div().flex().gap(px(GUTTER)).child(column().child(shortcuts).child(capture)).child(right))
            .child(div().flex_1())
            .child(
                // The version, so bug reports can say which build they came from.
                div().flex().items_center().justify_between().child(
                    div().text_size(px(12.)).text_color(rgb(SUBTLE)).child(concat!("Enquadre ", env!("CARGO_PKG_VERSION"))),
                ).child(
                    Self::small_button("file")
                        .text_size(px(12.))
                        .text_color(rgb(SUBTLE))
                        .child("Open settings file")
                        .on_click(|_, _, _| settings::open_in_editor()),
                ),
            )
    }
}

/// Runs the settings window until it is closed.
pub fn run() {
    crate::editor_ui::run_windowed(|cx: &mut App| {
        #[cfg(target_os = "macos")]
        {
            crate::unix::apply_mac_activation_policy(settings::load().dock_icon);
            crate::unix::observe_dock_icon_changes(crate::unix::sync_mac_child_dock_policy);
        }
        let bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
        let options = gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions { title: Some("Enquadre settings".into()), ..Default::default() }),
            is_resizable: false,
            is_minimizable: !cfg!(target_os = "macos") || settings::load().dock_icon,
            ..Default::default()
        };
        let _ = cx.open_window(options, |window, cx| {
            #[cfg(windows)]
            crate::win::forward_print_screen(window, cx);
            #[cfg(not(windows))]
            let _ = window;
            cx.new(|cx| {
                let saved = settings::load();
                // The capture shortcut saves itself; reload after each change so the quick
                // shortcuts are checked against, and derived from, the new one.
                let capture_shortcut = cx.new(CaptureShortcut::new);
                cx.observe(&capture_shortcut, |this: &mut SettingsView, _, cx| {
                    this.saved = settings::load();
                    cx.notify();
                })
                .detach();
                SettingsView {
                    command: saved.after.clone().unwrap_or_default(),
                    saved,
                    capture_shortcut,
                    command_focus: cx.focus_handle(),
                    command_problem: None,
                    copy_keys: cx.focus_handle(),
                    save_keys: cx.focus_handle(),
                    keys_problem: None,
                    recording_own: None,
                    flipped: None,
                    flips: 0,
                    install: crate::update::install_method(),
                    update_status: UpdateStatus::Idle,
                    paddle_status: PaddleStatus::Idle,
                }
            })
        });
        cx.activate(true);
    });
}

// ---- capture shortcut ---------------------------------------------------------------------------

/// The capture-shortcut field the settings and welcome windows share: the saved shortcut as key
/// caps. Clicking them records, and the first full combination pressed is checked and saved at
/// once, like the quick-shortcut fields; Enter or a click elsewhere stops recording, Escape
/// cancels it. Both windows run while the tray has released its keys, so the current shortcut
/// can be pressed too, and the tray registers the saved one when the window closes.
pub struct CaptureShortcut {
    keys: FocusHandle,
    problem: Option<String>,
}

impl CaptureShortcut {
    pub fn new(cx: &mut Context<Self>) -> Self {
        CaptureShortcut { keys: cx.focus_handle(), problem: None }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        cx.stop_propagation();
        match stroke.key.as_str() {
            // Nothing waits to be saved: a combination is saved as soon as it is pressed.
            "escape" | "enter" if !stroke.modifiers.modified() => {
                self.problem = None;
                window.blur();
            }
            "shift" | "control" | "alt" | "platform" | "function" => return,
            _ => self.save(accelerator(event), window),
        }
        cx.notify();
    }

    fn save(&mut self, keys: Result<String, String>, window: &mut Window) {
        match keys.and_then(|keys| save_main_shortcut(&keys)) {
            Ok(()) => {
                self.problem = None;
                window.blur();
            }
            Err(problem) => self.problem = Some(problem),
        }
    }
}

impl Render for CaptureShortcut {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let waiting = self.keys.is_focused(window);
        let saved = settings::load();
        let main = main_accelerator(&saved);
        let keys: Vec<SharedString> = if waiting {
            vec!["Press keys…".into()]
        } else {
            main_label(&saved).split('+').map(|k| SharedString::from(k.to_owned())).collect()
        };
        let mut caps = div()
            .id("capture-keys")
            .track_focus(&self.keys)
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .rounded(px(8.))
            .on_click(cx.listener(|this, _, window, cx| {
                this.problem = None;
                this.keys.focus(window);
                cx.notify();
            }))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                if this.keys.is_focused(window) {
                    this.problem = None;
                    window.blur();
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(Self::key));
        for (i, key) in keys.into_iter().enumerate() {
            if i > 0 {
                caps = caps.child(div().text_size(px(12.)).text_color(rgb(QUIET)).child("+"));
            }
            caps = caps.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(30.))
                    .min_w(px(32.))
                    .px(px(10.))
                    .justify_center()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(if waiting { rgb(crate::editor_ui::ACCENT).into() } else { rgba(EDGE) })
                    .bg(rgb(if waiting { 0x3a1a26 } else { RAISED }))
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(13.))
                    .child(key),
            );
        }
        // The way back to the default, offered once the shortcut is another. It sits on the
        // line below, with any problem, because the welcome window has no room beside the caps.
        let reset = main_accelerator(&Settings::default())
            .filter(|default| !waiting && !main.as_deref().is_some_and(|main| same_accelerator(main, default)));
        div()
            .flex()
            .flex_col()
            .child(div().flex().items_center().justify_between().min_h(px(40.)).child("Capture shortcut").child(caps))
            .when(self.problem.is_some() || reset.is_some(), |column| {
                column.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .pb(px(4.))
                        .text_size(px(12.))
                        .child(div().text_color(rgb(0xff8a8a)).children(self.problem.clone()))
                        .children(reset.map(|default| {
                            div()
                                .id("capture-reset")
                                .flex_none()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(6.))
                                .text_color(rgb(SUBTLE))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgba(HOVER)))
                                .active(|s| s.bg(rgba(PRESSED)))
                                .child(format!("Reset to {}", hotkey_label(&default)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.save(Ok(default.clone()), window);
                                    cx.notify();
                                }))
                        })),
                )
            })
    }
}

/// Checks `keys` and saves it as the capture shortcut. The tray has released its keys, so
/// registering the candidate for a moment tells whether the system or another app holds it.
/// The check against the quick shortcuts runs inside the write, on the file as it is then:
/// another Settings window may have changed them since this one read it.
fn save_main_shortcut(keys: &str) -> Result<(), String> {
    let owner = if cfg!(windows) { "Windows" } else { "the system" };
    let taken = || format!("{} is taken by {owner} or another app.", hotkey_label(keys));
    #[cfg(windows)]
    let set_main = {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey};
        let key = to_virtual_key(keys).ok_or_else(taken)?;
        let hwnd = std::ptr::null_mut(); // With no window, the registration belongs to this thread.
        unsafe {
            if RegisterHotKey(hwnd, 1, key.0 | MOD_NOREPEAT, key.1) == 0 {
                return Err(taken());
            }
            UnregisterHotKey(hwnd, 1);
        }
        move |s: &mut Settings| s.shortcut = Some(key)
    };
    #[cfg(not(windows))]
    let set_main = {
        // global-hotkey can report success if its X11 worker could not connect and already exited.
        #[cfg(target_os = "linux")]
        x11rb::connect(None).map_err(|_| "Could not connect to X11 to check the shortcut.".to_owned())?;
        let hotkey: global_hotkey::hotkey::HotKey = keys.parse().map_err(|_| taken())?;
        let manager = global_hotkey::GlobalHotKeyManager::new()
            .map_err(|_| "Could not check the global shortcut.".to_owned())?;
        manager.register(hotkey).map_err(|_| taken())?;
        let _ = manager.unregister(hotkey);
        |s: &mut Settings| s.hotkey = Some(keys.to_owned())
    };
    let saved = settings::update(|s| {
        let mut candidate = s.clone();
        set_main(&mut candidate);
        match main_shortcut_problem(&candidate) {
            Some(problem) => Err(problem),
            None => {
                *s = candidate;
                Ok(())
            }
        }
    });
    saved.map_err(|error| format!("Could not save the shortcut: {error}"))?
}

/// Why `candidate`, the settings with a new main shortcut, can't be kept. The quick shortcuts
/// without keys of their own derive from the main one, so they are derived again here, as the
/// tray will when it registers them: each enabled Own one must still get keys (a main shortcut
/// with two or three modifiers leaves too few spare ones), and no two enabled shortcuts may be
/// the same.
fn main_shortcut_problem(candidate: &Settings) -> Option<String> {
    let mut taken = Vec::from_iter(main_accelerator(candidate));
    for (trigger, quick, name) in [
        (Trigger::Copy, candidate.quick_copy, "Quick copy"),
        (Trigger::Save, candidate.quick_save, "Quick save"),
    ] {
        if quick != Quick::Own {
            continue;
        }
        let Some(keys) = quick_accelerator(candidate, trigger) else {
            return Some(format!(
                "{name} would have no shortcut left. Give it its own keys first, or pick a main shortcut with fewer modifiers."
            ));
        };
        match taken.iter().position(|other| same_accelerator(other, &keys)) {
            Some(0) => return Some("That shortcut is already taken here.".into()),
            Some(_) => return Some(format!("Quick copy and quick save would both be {}.", hotkey_label(&keys))),
            None => taken.push(keys),
        }
    }
    None
}

// ---- shortcuts ----------------------------------------------------------------------------------
//
// Shortcuts are `global-hotkey` accelerators ("shift+super+KeyS"). macOS and Linux register them
// directly; Windows stores its main shortcut as (modifiers, virtual key) for RegisterHotKey and
// converts with `to_virtual_key` / `from_virtual_key`, so the quick-copy shortcut can be one
// string on every platform.

/// A GPUI key-down event as a `global-hotkey` accelerator, or why it can't be one.
/// Uses `event.physical_key` when present so top-row digits keep their unshifted `Digit0`..`Digit9`
/// code and raw `Shift` state across layouts (GPUI otherwise folds Shift+1 into `!` or drops Shift
/// on AZERTY/Czech).
pub fn accelerator(event: &gpui::KeyDownEvent) -> Result<String, String> {
    let (code, m): (String, &gpui::Modifiers) = if let Some((code, modifiers)) = &event.physical_key {
        ((*code).into(), modifiers)
    } else {
        let code = match event.keystroke.key.as_str() {
            k if k.len() == 1 && k.chars().all(|c| c.is_ascii_alphabetic()) => format!("Key{}", k.to_ascii_uppercase()),
            k if k.len() == 1 && k.chars().all(|c| c.is_ascii_digit()) => format!("Digit{k}"),
            k if k.starts_with('f') && k[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) => k.to_ascii_uppercase(),
            "space" => "Space".into(),
            // With a modifier only (bare_ok below leaves it out); the old Windows shortcut dialog
            // allowed Ctrl+Backspace, so saved shortcuts can hold it.
            "backspace" => "Backspace".into(),
            "delete" => "Delete".into(),
            "insert" => "Insert".into(),
            "home" => "Home".into(),
            "end" => "End".into(),
            "pageup" => "PageUp".into(),
            "pagedown" => "PageDown".into(),
            "up" => "ArrowUp".into(),
            "down" => "ArrowDown".into(),
            "left" => "ArrowLeft".into(),
            "right" => "ArrowRight".into(),
            "printscreen" | "print" => "PrintScreen".into(),
            _ => return Err("That key can't be a global shortcut.".into()),
        };
        (code, &event.keystroke.modifiers)
    };
    let mut parts = Vec::new();
    for (on, name) in [(m.control, "ctrl"), (m.alt, "alt"), (m.shift, "shift"), (m.platform, "super")] {
        if on {
            parts.push(name);
        }
    }
    // Keys nothing types with. Windows also allows the navigation keys (people pick Delete);
    // macOS and Linux desktops use them too much.
    let bare_ok = code.starts_with('F')
        || code == "PrintScreen"
        || code == "Insert"
        || (cfg!(windows) && matches!(code.as_str(), "Delete" | "Home" | "End" | "PageUp" | "PageDown"));
    if parts.is_empty() && !bare_ok {
        return Err("Add a modifier key: that key is needed for typing.".into());
    }
    parts.push(&code);
    Ok(parts.join("+"))
}

/// A shortcut as shown in menus and the settings window: "Shift+Cmd+1" on macOS,
/// "Shift+Super+S" on Linux, "Shift+Win+S" on Windows.
pub fn hotkey_label(accelerator: &str) -> String {
    let parts: Vec<String> = accelerator
        .split('+')
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "super" | "cmd" | "command" => if cfg!(target_os = "macos") {
                "Cmd"
            } else if cfg!(windows) {
                "Win"
            } else {
                "Super"
            }
            .into(),
            "ctrl" | "control" => "Ctrl".into(),
            "alt" | "option" => if cfg!(target_os = "macos") { "Option" } else { "Alt" }.into(),
            "shift" => "Shift".into(),
            key => key_label(key),
        })
        .collect();
    parts.join("+")
}

fn key_label(code: &str) -> String {
    let code = code.trim_start_matches("key").trim_start_matches("Key");
    let code = code.strip_prefix("Digit").or_else(|| code.strip_prefix("digit")).unwrap_or(code);
    let mut chars = code.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The main capture shortcut as an accelerator.
pub fn main_accelerator(saved: &Settings) -> Option<String> {
    #[cfg(windows)]
    return from_virtual_key(saved.shortcut.unwrap_or(crate::win::DEFAULT_KEY));
    #[cfg(not(windows))]
    Some(saved.hotkey.clone().unwrap_or_else(|| crate::unix::DEFAULT_HOTKEY.to_owned()))
}

/// The main capture shortcut as the settings window shows it. On Windows a saved key that
/// `from_virtual_key` has no name for (set in the settings file by hand) shows under Windows'
/// own name for it, as in the tray menu, so the key caps are never blank.
fn main_label(saved: &Settings) -> String {
    let named = main_accelerator(saved).map(|keys| hotkey_label(&keys));
    #[cfg(windows)]
    return named.unwrap_or_else(|| crate::win::shortcut_name(saved.shortcut.unwrap_or(crate::win::DEFAULT_KEY)));
    #[cfg(not(windows))]
    named.unwrap_or_default()
}

fn same_accelerator(left: &str, right: &str) -> bool {
    #[cfg(windows)]
    return to_virtual_key(left).is_some_and(|key| Some(key) == to_virtual_key(right));
    #[cfg(not(windows))]
    {
        use global_hotkey::hotkey::HotKey;
        left.parse::<HotKey>().ok().is_some_and(|key| right.parse::<HotKey>().ok() == Some(key))
    }
}

/// Why `keys` can't be the shortcut for quick `trigger`: it is the main shortcut, or the other
/// quick shortcut while that one has keys of its own. (A new main shortcut is checked by
/// `main_shortcut_problem`, which also re-derives the quick ones.)
fn shortcut_conflict(saved: &Settings, trigger: Trigger, keys: &str) -> Option<&'static str> {
    if main_accelerator(saved).is_some_and(|main| same_accelerator(keys, &main)) {
        return Some("That's the main capture shortcut.");
    }
    let taken = [(Trigger::Copy, saved.quick_copy), (Trigger::Save, saved.quick_save)]
        .into_iter()
        .filter(|&(other, mode)| other != trigger && mode == Quick::Own)
        .any(|(other, _)| quick_accelerator(saved, other).is_some_and(|other| same_accelerator(keys, &other)));
    taken.then_some("That shortcut is already taken here.")
}

#[cfg(test)]
#[test]
fn reordered_quick_shortcuts_conflict_only_when_enabled() {
    let mut saved = Settings {
        shortcut: Some((2, 0x77)),
        hotkey: Some("ctrl+F8".into()),
        quick_copy: Quick::Own,
        ..Settings::default()
    };
    assert_eq!(quick_accelerator(&saved, Trigger::Copy).as_deref(), Some("shift+ctrl+F8"));
    assert!(shortcut_conflict(&saved, Trigger::Save, "ctrl+shift+f8").is_some());
    assert!(shortcut_conflict(&saved, Trigger::Save, "ctrl+shift+F9").is_none());
    assert!(shortcut_conflict(&saved, Trigger::Save, "ctrl+F8").is_some());
    saved.quick_copy = Quick::Off;
    assert!(shortcut_conflict(&saved, Trigger::Save, "ctrl+shift+f8").is_none());
}

/// Test settings whose main shortcut is `keys`, given both ways (Windows reads the virtual key,
/// macOS and Linux the accelerator), so the tests run on every platform.
#[cfg(test)]
fn with_main(saved: &Settings, vk: (u32, u32), keys: &str) -> Settings {
    Settings { shortcut: Some(vk), hotkey: Some(keys.into()), ..saved.clone() }
}

#[cfg(test)]
#[test]
fn a_new_main_shortcut_is_checked_with_the_quick_shortcuts_it_derives() {
    // Main Ctrl+F8, quick copy derived from it, quick save on Shift+Alt+F9 of its own.
    let saved = Settings {
        quick_copy: Quick::Own,
        quick_save: Quick::Own,
        save_shortcut: Some("shift+alt+F9".into()),
        ..with_main(&Settings::default(), (2, 0x77), "ctrl+F8")
    };
    assert!(main_shortcut_problem(&saved).is_none());
    // Alt+F9 as main would derive Shift+Alt+F9 for quick copy: quick save's keys.
    let problem = main_shortcut_problem(&with_main(&saved, (1, 0x78), "alt+F9"));
    // macOS names the Alt key Option
    let alt = if cfg!(target_os = "macos") { "Option" } else { "Alt" };
    assert_eq!(problem.as_deref(), Some(format!("Quick copy and quick save would both be Shift+{alt}+F9.").as_str()));
    // The main shortcut can't take a quick shortcut's own keys.
    let problem = main_shortcut_problem(&with_main(&saved, (5, 0x78), "alt+shift+F9"));
    assert_eq!(problem.as_deref(), Some("That shortcut is already taken here."));
    // Quick copy's old derived keys can become main: it derives new ones that are free.
    let promoted = with_main(&saved, (6, 0x77), "ctrl+shift+F8");
    assert!(main_shortcut_problem(&promoted).is_none());
    assert_eq!(quick_accelerator(&promoted, Trigger::Copy).as_deref(), Some("alt+ctrl+shift+F8"));
}

#[cfg(test)]
#[test]
fn a_new_main_shortcut_must_leave_keys_for_own_quick_shortcuts() {
    // Quick save derives the second spare modifier, so a main shortcut with two leaves it none.
    let saved = Settings { quick_save: Quick::Own, ..with_main(&Settings::default(), (2, 0x77), "ctrl+F8") };
    assert!(main_shortcut_problem(&saved).is_none());
    let problem = main_shortcut_problem(&with_main(&saved, (3, 0x78), "ctrl+alt+F9"));
    assert!(problem.is_some_and(|p| p.starts_with("Quick save would have no shortcut left.")));
    // Keys of its own keep it working, and quick copy only runs out with all three taken.
    let own = Settings { save_shortcut: Some("ctrl+alt+F10".into()), quick_copy: Quick::Own, ..saved };
    assert!(main_shortcut_problem(&with_main(&own, (3, 0x78), "ctrl+alt+F9")).is_none());
    let problem = main_shortcut_problem(&with_main(&own, (7, 0x78), "ctrl+alt+shift+F9"));
    assert!(problem.is_some_and(|p| p.starts_with("Quick copy would have no shortcut left.")));
}

#[cfg(test)]
#[test]
fn modified_backspace_can_be_a_shortcut() {
    let event = |control| gpui::KeyDownEvent {
        keystroke: gpui::Keystroke {
            modifiers: gpui::Modifiers { control, ..Default::default() },
            key: "backspace".into(),
            key_char: None,
        },
        is_held: false,
        physical_key: None,
    };
    assert_eq!(accelerator(&event(true)).as_deref(), Ok("ctrl+Backspace"));
    assert!(accelerator(&event(false)).is_err());
    assert_eq!(hotkey_label("ctrl+Backspace"), "Ctrl+Backspace");
    #[cfg(windows)]
    {
        assert_eq!(to_virtual_key("ctrl+Backspace"), Some((2, 0x08)));
        assert_eq!(from_virtual_key((2, 0x08)).as_deref(), Some("ctrl+Backspace"));
    }
}

#[cfg(test)]
#[test]
fn shifted_digits_record_as_global_shortcuts_across_layouts() {
    let key_down = |folded_key: &str, folded_mods: gpui::Modifiers, physical_key| gpui::KeyDownEvent {
        keystroke: gpui::Keystroke { modifiers: folded_mods, key: folded_key.into(), key_char: None },
        is_held: false,
        physical_key,
    };
    let cmd = gpui::Modifiers { platform: true, ..Default::default() };
    let cmd_shift = gpui::Modifiers { platform: true, shift: true, ..Default::default() };
    let ctrl_shift = gpui::Modifiers { control: true, shift: true, ..Default::default() };

    // macOS US Cmd+Shift+0..9: GPUI strips shift and reports shifted symbols (!, @, #, ...).
    for (symbol, digit) in [
        (")", "Digit0"), ("!", "Digit1"), ("@", "Digit2"), ("#", "Digit3"), ("$", "Digit4"),
        ("%", "Digit5"), ("^", "Digit6"), ("&", "Digit7"), ("*", "Digit8"), ("(", "Digit9"),
    ] {
        let event = key_down(symbol, cmd, Some((digit, cmd_shift)));
        let expected = format!("shift+super+{digit}");
        assert_eq!(accelerator(&event).as_deref(), Ok(expected.as_str()));
        #[cfg(not(windows))]
        assert!(expected.parse::<global_hotkey::hotkey::HotKey>().is_ok());
        #[cfg(windows)]
        assert!(to_virtual_key(&expected).is_some());
    }
    assert!(same_accelerator("shift+super+Digit1", "super+shift+Digit1"));

    // Non-US layouts (Spanish ·, German §, Norwegian /) and AZERTY where Shift+1 produces "1"
    // with shift stripped and unshifted 1 produces "&".
    assert_eq!(accelerator(&key_down("·", cmd, Some(("Digit3", cmd_shift)))).as_deref(), Ok("shift+super+Digit3"));
    assert_eq!(accelerator(&key_down("§", cmd, Some(("Digit3", cmd_shift)))).as_deref(), Ok("shift+super+Digit3"));
    assert_eq!(accelerator(&key_down("/", cmd, Some(("Digit7", cmd_shift)))).as_deref(), Ok("shift+super+Digit7"));
    assert_eq!(accelerator(&key_down("1", cmd, Some(("Digit1", cmd_shift)))).as_deref(), Ok("shift+super+Digit1"));
    assert_eq!(accelerator(&key_down("&", cmd, Some(("Digit1", cmd)))).as_deref(), Ok("super+Digit1"));

    // Windows / Linux Ctrl+Shift+1..9 follow the same path.
    let ctrl = gpui::Modifiers { control: true, ..Default::default() };
    assert_eq!(accelerator(&key_down("!", ctrl, Some(("Digit1", ctrl_shift)))).as_deref(), Ok("ctrl+shift+Digit1"));

    // Bare digits still require a modifier, and non-digit symbols without a physical digit stay rejected.
    let none = gpui::Modifiers::default();
    assert_eq!(
        accelerator(&key_down("1", none, Some(("Digit1", none)))).unwrap_err(),
        "Add a modifier key: that key is needed for typing.",
    );
    assert_eq!(
        accelerator(&key_down("!", cmd, None)).unwrap_err(),
        "That key can't be a global shortcut.",
    );
}

#[cfg(test)]
#[test]
fn quick_save_needs_a_custom_key_when_only_one_default_is_available() {
    let mut saved = Settings {
        shortcut: Some((3, 0x77)),
        hotkey: Some("ctrl+alt+F8".into()),
        ..Settings::default()
    };
    assert_eq!(quick_accelerator(&saved, Trigger::Copy).as_deref(), Some("shift+ctrl+alt+F8"));
    assert!(quick_accelerator(&saved, Trigger::Save).is_none());
    saved.save_shortcut = Some("ctrl+alt+F9".into());
    assert_eq!(quick_accelerator(&saved, Trigger::Save).as_deref(), Some("ctrl+alt+F9"));
}

/// A quick shortcut: the saved one, or the main shortcut plus a modifier it doesn't already use
/// (the macOS and Linux defaults already hold Shift): the first of Shift, Alt and Ctrl for quick
/// copy, the second for quick save, so the two defaults never collide.
pub fn quick_accelerator(saved: &Settings, trigger: Trigger) -> Option<String> {
    let (own, nth) = match trigger {
        Trigger::Save => (&saved.save_shortcut, 1),
        _ => (&saved.copy_shortcut, 0),
    };
    if let Some(keys) = own {
        return Some(keys.clone());
    }
    let main = main_accelerator(saved)?;
    let uses = |modifier: &str| main.split('+').any(|part| part.eq_ignore_ascii_case(modifier));
    let extra = ["shift", "alt", "ctrl"].into_iter().filter(|m| !uses(m)).nth(nth)?;
    Some(format!("{extra}+{main}"))
}

/// Virtual-key codes for the keys `accelerator` accepts, by accelerator name.
#[cfg(windows)]
fn virtual_keys() -> impl Iterator<Item = (String, u32)> {
    let named = [
        ("Backspace", 0x08), ("Space", 0x20), ("PageUp", 0x21), ("PageDown", 0x22), ("End", 0x23), ("Home", 0x24),
        ("ArrowLeft", 0x25), ("ArrowUp", 0x26), ("ArrowRight", 0x27), ("ArrowDown", 0x28),
        ("PrintScreen", 0x2c), ("Insert", 0x2d), ("Delete", 0x2e),
    ];
    named
        .into_iter()
        .map(|(name, vk)| (name.to_owned(), vk))
        .chain((b'A'..=b'Z').map(|c| (format!("Key{}", c as char), u32::from(c))))
        .chain((b'0'..=b'9').map(|c| (format!("Digit{}", c as char), u32::from(c))))
        .chain((1..=24).map(|n| (format!("F{n}"), 0x6f + n)))
}

/// Windows RegisterHotKey modifier flags, in accelerator order.
#[cfg(windows)]
const MODIFIERS: [(&str, u32); 4] = [("ctrl", 0x2), ("alt", 0x1), ("shift", 0x4), ("super", 0x8)];

/// An accelerator as RegisterHotKey's (modifiers, virtual key).
#[cfg(windows)]
pub fn to_virtual_key(accelerator: &str) -> Option<(u32, u32)> {
    let mut mods = 0;
    let mut key = None;
    for part in accelerator.split('+') {
        match MODIFIERS.iter().find(|(name, _)| part.eq_ignore_ascii_case(name)) {
            Some((_, flag)) => mods |= flag,
            None => key = virtual_keys().find(|(name, _)| name.eq_ignore_ascii_case(part)).map(|(_, vk)| vk),
        }
    }
    Some((mods, key?))
}

/// RegisterHotKey's (modifiers, virtual key) as an accelerator, if the key is one it names.
#[cfg(windows)]
pub fn from_virtual_key((mods, vk): (u32, u32)) -> Option<String> {
    let key = virtual_keys().find(|(_, code)| *code == vk)?.0;
    let mut parts: Vec<String> = MODIFIERS.iter().filter(|(_, flag)| mods & flag != 0).map(|(name, _)| (*name).to_owned()).collect();
    parts.push(key);
    Some(parts.join("+"))
}

// ---- switch -------------------------------------------------------------------------------------

/// The app's motion curve: a quick ease-out that overshoots a little and settles, the CSS
/// `cubic-bezier(0.175, 0.885, 0.32, 1.1)`. Solves the curve's x for `x` with Newton steps.
fn ease(x: f32) -> f32 {
    let (x1, y1, x2, y2) = (0.175, 0.885, 0.32, 1.1);
    let curve = |a: f32, b: f32, t: f32| 3. * a * (1. - t) * (1. - t) * t + 3. * b * (1. - t) * t * t + t * t * t;
    let mut t = x;
    for _ in 0..8 {
        let slope = 3. * x1 * (1. - t) * (1. - t) + 6. * (x2 - x1) * (1. - t) * t + 3. * (1. - x2) * t * t;
        if slope.abs() < 1e-6 {
            break;
        }
        t = (t - (curve(x1, x2, t) - x) / slope).clamp(0., 1.);
    }
    curve(y1, y2, t)
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0., 1.);
    let channel = |shift: u32| {
        let (a, b) = ((a >> shift & 0xff) as f32, (b >> shift & 0xff) as f32);
        ((a + (b - a) * t).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// A switch track at `t` (0 off, 1 on; a little past either end while it overshoots).
fn track(t: f32) -> gpui::Div {
    div()
        .relative()
        .flex_none()
        .w(px(32.))
        .h(px(18.))
        .rounded_full()
        .bg(rgb(mix(0x3b3b40, crate::editor_ui::ACCENT, t)))
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(px(2. + 14. * t))
                .size(px(14.))
                .rounded_full()
                .bg(rgb(mix(SUBTLE, 0x202023, t))),
        )
}

/// A switch, showing `on`. `flip` is set when this switch has just been changed (a number that
/// is new for each change): the knob then slides over in 150 ms instead of jumping. Switches
/// drawn for the first time, or redrawn for other reasons, just show their state.
pub(crate) fn switch(id: &'static str, on: bool, flip: Option<usize>) -> gpui::AnyElement {
    let to = if on { 1. } else { 0. };
    match flip {
        Some(n) => track(1. - to)
            .with_animation(
                gpui::ElementId::NamedInteger(id.into(), n as u64),
                // The curve is applied here, not with `with_easing`: it overshoots past 1, and
                // gpui asserts (in debug builds) that an eased value stays within 0..=1.
                gpui::Animation::new(std::time::Duration::from_millis(150)),
                move |_, t| track((1. - to) + (2. * to - 1.) * ease(t)),
            )
            .into_any_element(),
        None => track(to).into_any_element(),
    }
}
