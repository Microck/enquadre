//! The first-launch window (`Enquadre --welcome`): the capture shortcut, Start at login, where
//! Enquadre lives, and on macOS the Screen Recording permission. The tray opens it once, when
//! the settings file says it hasn't been shown, and releases its shortcuts while it is open so
//! the current key can be pressed here too. Every change is saved at once; closing the window
//! in any way keeps the defaults.

use crate::editor_ui::{ACCENT, BG, BUTTON_BOTTOM, BUTTON_HOVER, BUTTON_PRESSED, BUTTON_TOP, EDGE, HOVER, PRESSED, QUIET, TEXT, UI_FONT, icon_svg};
#[cfg(target_os = "linux")]
use crate::editor_ui::{MONO_FONT, RAISED};
use crate::settings_ui::{CaptureShortcut, switch};
use crate::settings;
use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Entity, FontWeight, Window, div, linear_color_stop, linear_gradient, px, rgb, rgba, size,
};

const WIDTH: f32 = 400.;

/// What the shortcut row offers on this desktop.
#[derive(Clone, Copy, PartialEq)]
enum Shortcuts {
    /// A key the tray registers (Windows, macOS, X11).
    Global,
    /// Wayland gives apps no global shortcuts: the desktop runs this installation with `--capture`.
    #[cfg(target_os = "linux")]
    Command,
}

struct Welcome {
    shortcuts: Shortcuts,
    /// The field the settings window uses too.
    shortcut: Entity<CaptureShortcut>,
    login: bool,
    /// Count of switch changes, so only a changed switch animates.
    flips: usize,
    #[cfg(target_os = "linux")]
    copied: bool,
}

fn start_at_login() -> bool {
    #[cfg(windows)]
    return crate::win::starts_with_windows();
    #[cfg(not(windows))]
    crate::unix::starts_at_login()
}

fn set_start_at_login(on: bool) {
    #[cfg(windows)]
    crate::win::set_start_with_windows(on);
    #[cfg(not(windows))]
    crate::unix::set_start_at_login(on);
}

/// macOS Screen Recording permission: without it, captures show only the wallpaper.
#[cfg(target_os = "macos")]
mod permission {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
    }

    pub fn granted() -> bool {
        unsafe { CGPreflightScreenCaptureAccess() }
    }

    /// Shows the system prompt the first time; after a refusal macOS only allows changing it
    /// in System Settings, so that pane opens instead.
    pub fn request() {
        if !unsafe { CGRequestScreenCaptureAccess() } {
            let _ = std::process::Command::new("open")
                .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
                .spawn();
        }
    }
}

fn button(id: &'static str, primary: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .h(px(32.))
        .px(px(16.))
        .rounded(px(8.))
        .border_1()
        .border_color(rgba(EDGE))
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(13.))
        .cursor_pointer()
        .when(primary, |b| {
            b.bg(linear_gradient(180., linear_color_stop(rgb(BUTTON_TOP), 0.), linear_color_stop(rgb(BUTTON_BOTTOM), 1.)))
                .hover(|s| s.bg(rgb(BUTTON_HOVER)))
                .active(|s| s.bg(rgb(BUTTON_PRESSED)))
        })
        .when(!primary, |b| b.hover(|s| s.bg(rgba(HOVER))).active(|s| s.bg(rgba(PRESSED))))
}

impl Render for Welcome {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shortcut = match self.shortcuts {
            Shortcuts::Global => self.shortcut.clone().into_any_element(),
            #[cfg(target_os = "linux")]
            Shortcuts::Command => {
                let row = match crate::desktop_capture_command(settings::Trigger::Main) {
                    Some(command) => div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .p(px(4.))
                        .pl(px(10.))
                        .rounded(px(8.))
                        .bg(rgb(RAISED))
                        .border_1()
                        .border_color(rgba(EDGE))
                        .child(div().flex_1().min_w_0().truncate().font_family(MONO_FONT).text_size(px(12.)).child(command.clone()))
                        .child(
                            button("copy", false)
                                .h(px(26.))
                                .px(px(10.))
                                .child(if self.copied { "Copied" } else { "Copy" })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(command.clone()));
                                    this.copied = true;
                                    cx.notify();
                                })),
                        ),
                    None => div().text_size(px(12.)).text_color(rgb(0xff8a8a)).child("Could not get the path to Enquadre."),
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .pb(px(6.))
                    .child("Capture shortcut")
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(QUIET))
                            .child("Add a shortcut in your desktop's keyboard settings with this command:"),
                    )
                    .child(row)
                    .into_any_element()
            }
        };

        let login_label = if cfg!(target_os = "macos") { "Open at login" } else { "Start at login" };
        let login = div()
            .id("login")
            .flex()
            .items_center()
            .justify_between()
            .min_h(px(40.))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.login = !this.login;
                this.flips += 1;
                set_start_at_login(this.login);
                cx.notify();
            }))
            .child(login_label)
            .child(switch("login", self.login, (self.flips > 0).then_some(self.flips)));

        #[cfg(target_os = "macos")]
        let permission = {
            let granted = permission::granted();
            Some(
                div()
                    .flex()
                    .flex_col()
                    .child(div().h(px(1.)).my(px(10.)).bg(rgba(0x80808a26)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .min_h(px(40.))
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child("Screen recording")
                                    .child(div().text_size(px(12.)).text_color(rgb(QUIET)).child("macOS asks once so Enquadre can see the screen.")),
                            )
                            .child(
                                button("allow", false)
                                    .when(granted, |b| b.cursor_default().text_color(rgb(QUIET)))
                                    .child(if granted { "Allowed" } else { "Allow…" })
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        permission::request();
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
        };
        #[cfg(not(target_os = "macos"))]
        let permission: Option<gpui::Div> = None;

        let place = if cfg!(target_os = "macos") { "menu bar ↗" } else { "tray ↘" };
        div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(24.))
            .pt(px(24.))
            .pb(px(20.))
            .bg(rgb(BG))
            .font_family(UI_FONT)
            .text_size(px(14.))
            .text_color(rgb(TEXT))
            .child(div().mb(px(16.)).child(icon_svg("logo.svg", 24., ACCENT)))
            .child(shortcut)
            .child(login)
            .children(permission)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(12.)).text_color(rgb(QUIET)).child(format!("Enquadre lives in your {place}")))
                    .child(
                        button("done", true)
                            .child("Done")
                            .on_click(|_, window, _| window.remove_window()),
                    ),
            )
    }
}

/// Runs the welcome window until it is closed. It marks itself shown at once, so a crash or a
/// closed window never brings it back on every launch.
pub fn run() {
    let _ = settings::update(|s| s.onboarded = true);
    // The switch starts on: a tray app that is gone after a restart looks broken.
    set_start_at_login(true);
    #[cfg(target_os = "linux")]
    let shortcuts = if crate::wayland::is_session() { Shortcuts::Command } else { Shortcuts::Global };
    #[cfg(not(target_os = "linux"))]
    let shortcuts = Shortcuts::Global;
    // Room for the shortcut field's second line (a problem, or Reset to the default).
    let height = 232.;
    #[cfg(target_os = "linux")]
    let height = if shortcuts == Shortcuts::Command { height + 70. } else { height };
    #[cfg(target_os = "macos")]
    let height = height + 70.;
    crate::editor_ui::run_windowed(move |cx: &mut App| {
        #[cfg(target_os = "macos")]
        {
            crate::unix::apply_mac_activation_policy(crate::settings::load().dock_icon);
            crate::unix::observe_dock_icon_changes(crate::unix::sync_mac_child_dock_policy);
        }
        let bounds = Bounds::centered(None, size(px(WIDTH), px(height)), cx);
        let options = gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions { title: Some("Enquadre".into()), ..Default::default() }),
            is_resizable: false,
            is_minimizable: !cfg!(target_os = "macos") || crate::settings::load().dock_icon,
            ..Default::default()
        };
        let _ = cx.open_window(options, |window, cx| {
            #[cfg(windows)]
            crate::win::forward_print_screen(window, cx);
            #[cfg(not(windows))]
            let _ = window;
            cx.new(|cx| Welcome {
                shortcuts,
                shortcut: cx.new(CaptureShortcut::new),
                login: start_at_login(),
                flips: 0,
                #[cfg(target_os = "linux")]
                copied: false,
            })
        });
        cx.activate(true);
    });
}
