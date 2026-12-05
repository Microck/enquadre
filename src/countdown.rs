//! The capture-delay countdown window on macOS and X11 (`Enquadre --countdown <seconds>`).
//! Windows draws its countdown in the tray (`win/overlay.rs`).

use crate::editor_ui::{MONO_FONT, TEXT, panel};
use gpui::prelude::*;
use gpui::{Bounds, Context, Window, div, point, px, rgb, size};

/// The capture-delay countdown (`Enquadre --countdown <seconds>`): the seconds left in a small
/// panel by the pointer, on top of everything. The tray waits for this process to exit before
/// taking the screenshot, so the countdown is never in it.
struct Countdown {
    left: u8,
}

impl Render for Countdown {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p(px(4.)).child(
            panel()
                .size_full()
                .justify_center()
                .font_family(MONO_FONT)
                .text_size(px(18.))
                .text_color(rgb(TEXT))
                .child(self.left.to_string()),
        )
    }
}

pub fn run_countdown(seconds: u8) {
    let (x, y) = crate::unix::cursor();
    crate::editor_ui::run(move |cx| {
        #[cfg(target_os = "macos")]
        crate::unix::apply_mac_activation_policy(false);
        // Below-right of the pointer, like the Windows countdown.
        let bounds = Bounds::new(point(px(x as f32 + 20.), px(y as f32 + 20.)), size(px(48.), px(48.)));
        let options = gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: gpui::WindowKind::PopUp,
            focus: false,
            is_movable: false,
            is_resizable: false,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            window_decorations: Some(gpui::WindowDecorations::Client),
            ..Default::default()
        };
        let Ok(window) = cx.open_window(options, |_, cx| cx.new(|_| Countdown { left: seconds })) else {
            return cx.quit();
        };
        cx.spawn(async move |cx| {
            for left in (0..seconds).rev() {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                if left == 0 {
                    break;
                }
                let _ = window.update(cx, |view, _, cx| {
                    view.left = left;
                    cx.notify();
                });
            }
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
