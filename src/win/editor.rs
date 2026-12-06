//! The editor host: starting editor processes, handing them images, and placing their window.

use super::*;

pub(super) enum EditorCommand {
    Output {
        owner: HWND,
        image: RgbaImage,
        output: editor_ui::Output,
    },
    Alert {
        owner: HWND,
        message: String,
    },
}

pub(super) fn queue_editor(command: EditorCommand) -> bool {
    APP.with(|app| {
        app.borrow()
            .editor_commands
            .as_ref()
            .is_some_and(|sender| sender.try_send(command).is_ok())
    })
}

/// Starts a child app. A waiting editor receives foreground permission at image handoff;
/// file and settings windows need permission immediately.
pub(super) fn spawn_editor(arg: &std::ffi::OsStr) -> Option<std::process::Child> {
    let exe = std::env::current_exe().ok()?;
    let child = std::process::Command::new(exe)
        .arg(arg)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    if arg != "--editor" {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id());
        }
    }
    Some(child)
}

/// Starts the editor in the background as a capture begins, so GPUI has initialized by the
/// time Edit is clicked. When the capture ends any other way, `close` drops it: its stdin
/// closes without an image and it exits.
pub(super) fn prestart_editor() {
    if APP.with(|app| app.borrow().editor.is_none()) {
        crate::debug::mark("win.prestart_editor");
        // Process creation can stall on a cold executable. Keep it off the overlay's message
        // thread. Dropping the handle discards the child once launch completes, closing its stdin.
        let launch = std::thread::spawn(|| spawn_editor("--editor".as_ref()));
        APP.with(|app| app.borrow_mut().editor = Some(launch));
    }
}

/// Hands `image` to the prestarted editor, or a new one.
pub(super) fn send_to_editor(image: RgbaImage, name: &str, anchor: POINT, previous: HWND) -> bool {
    let (w, h) = image.dimensions();
    let prestarted = APP
        .with(|app| app.borrow_mut().editor.take())
        .and_then(|pending| pending.join().ok().flatten());
    let was_prestarted = prestarted.is_some();
    let child = prestarted.or_else(|| spawn_editor("--editor".as_ref()));
    let Some(mut child) = child else {
        return false;
    };
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id());
    }
    let handoff = Handoff {
        image,
        name: name.to_owned(),
        anchor: (anchor.x, anchor.y),
        previous: previous as isize,
    };
    let span = crate::debug::span("win.handoff_write");
    // Dropping stdin after the write closes the pipe; the child keeps running on its own.
    let ok = child
        .stdin
        .take()
        .is_some_and(|mut stdin| handoff.write(&mut stdin).is_ok());
    span.finish_with(|| format!("{w}x{h} prestarted={was_prestarted} ok={ok}"));
    ok
}

pub(super) fn restore_editor_focus() -> HWND {
    let previous = APP
        .with(|app| app.borrow_mut().editor_previous.take())
        .unwrap_or(null_mut());
    unsafe {
        if IsWindow(previous) != 0 {
            SetForegroundWindow(previous);
        }
    }
    previous
}

pub(super) fn editor_hwnd(window: &gpui::Window) -> HWND {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get() as HWND,
        _ => null_mut(),
    }
}

/// Opens the GPUI editor centered on the capture's monitor. Returns the native window and the
/// physical bounds `show_editor` applies, because GPUI may create the window hidden.
pub(super) fn open_editor(image: RgbaImage, name: String, anchor: POINT, cx: &mut gpui::App) -> Result<(HWND, RECT), String> {
    use gpui::{AppContext, Bounds, point, px, size};
    let scale = unsafe {
        let mut x = 96;
        let mut y = 96;
        GetDpiForMonitor(
            MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST),
            MDT_EFFECTIVE_DPI,
            &mut x,
            &mut y,
        );
        x as f32 / 96.
    };
    let (width, height) = editor_ui::preferred_size(image.dimensions(), scale);
    let work = centered(anchor, (width * scale) as i32, (height * scale) as i32);
    let bounds = Bounds::new(
        point(px(work.left as f32 / scale), px(work.top as f32 / scale)),
        size(
            px((work.right - work.left) as f32 / scale),
            px((work.bottom - work.top) as f32 / scale),
        ),
    );
    let mut options = editor_ui::window_options(bounds);
    options.display_id = monitor_info(anchor).and_then(|info| {
        let monitor = info.rcMonitor;
        let origin = point(
            px(monitor.left as f32 / scale),
            px(monitor.top as f32 / scale),
        );
        cx.displays()
            .into_iter()
            .find(|display| display.bounds().origin == origin)
            .map(|display| display.id())
    });
    let on_output: editor_ui::OutputHandler = std::rc::Rc::new(|image, output, window, _| {
        let owner = editor_hwnd(window);
        if let editor_ui::Output::Save { format, ask: false } = output {
            return match save_to_folder_result(&image, format) {
                Ok(path) => {
                    crate::sound::play(crate::sound::Cue::Done);
                    after_capture(image, Some(path));
                    true
                }
                Err(message) => {
                    let _ = queue_editor(EditorCommand::Alert { owner, message });
                    false
                }
            };
        }
        let queued = queue_editor(EditorCommand::Output { owner, image, output });
        if !queued {
            alert(owner, "Could not export the image.");
        }
        queued
    });
    let mut native = null_mut();
    cx.open_window(options, |window, cx| {
        native = editor_hwnd(window);
        let owner = native;
        let hooks = editor_ui::Hooks {
            output: on_output,
            paste: std::rc::Rc::new(|_| pixels::paste(null_mut())),
            copy_text: std::rc::Rc::new(move |text, _| {
                let copied = pixels::copy_text(owner, &text);
                if copied {
                    crate::sound::play(crate::sound::Cue::Done);
                }
                copied
            }),
            store_prefs: std::rc::Rc::new(|line| {
                let _ = settings::update(|saved| saved.editor = Some(line));
            }),
            prefs: settings::load().editor,
        };
        cx.new(|cx| editor_ui::EditorView::new(image, name.into(), hooks, window, cx))
    })
    .map_err(|error| error.to_string())?;
    Ok((native, work))
}

pub(super) fn show_editor(native: HWND, bounds: RECT) {
    use windows_sys::Win32::Graphics::Dwm::*;
    unsafe {
        // Moving to the capture monitor first gives DWM its DPI. Resizing only after
        // measuring the invisible frame avoids allocating two sets of editor render targets.
        SetWindowPos(native, null_mut(), bounds.left, bounds.top, 0, 0,
            SWP_NOZORDER | SWP_NOSIZE | SWP_SHOWWINDOW);
        let mut target = bounds;
        let mut outer = RECT::default();
        let mut visible = RECT::default();
        if GetWindowRect(native, &mut outer) != 0
            && DwmGetWindowAttribute(
                native,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&mut visible as *mut RECT).cast(),
                size_of::<RECT>() as u32,
            ) == 0
        {
            target.left -= visible.left - outer.left;
            target.top -= visible.top - outer.top;
            target.right += outer.right - visible.right;
            target.bottom += outer.bottom - visible.bottom;
        }
        SetWindowPos(native, null_mut(), target.left, target.top,
            target.right - target.left, target.bottom - target.top, SWP_NOZORDER);
        let dark = 1i32;
        DwmSetWindowAttribute(
            native,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark as *const i32).cast(),
            size_of_val(&dark) as u32,
        );
        activate(native);
    }
}

/// An editor process: opens one editor window for the image `handoff` delivers and exits when
/// it closes, or right away if no image comes.
pub(super) fn run_editor(handoff: async_channel::Receiver<Handoff>) {
    crate::ui::run(|cx| {
        let (sender, receiver) = async_channel::unbounded();
        APP.with(|app| app.borrow_mut().editor_commands = Some(sender));
        cx.on_window_closed(|cx| {
            restore_editor_focus();
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            let Ok(Handoff {
                image,
                name,
                anchor,
                previous,
            }) = handoff.recv().await
            else {
                let _ = cx.update(|cx| cx.quit());
                return;
            };
            APP.with(|app| app.borrow_mut().editor_previous = Some(previous as HWND));
            let anchor = POINT {
                x: anchor.0,
                y: anchor.1,
            };
            let (img_w, img_h) = image.dimensions();
            let open_span = crate::debug::span("win.open_editor");
            let opened = cx.update(|cx| open_editor(image, name, anchor, cx));
            open_span.finish_with(|| format!("{img_w}x{img_h} ok={}", matches!(opened, Ok(Ok(_)))));
            match opened {
                Ok(Ok((native, bounds))) => {
                    let _show_span = crate::debug::span("win.show_editor");
                    show_editor(native, bounds);
                }
                Ok(Err(error)) => {
                    let previous = restore_editor_focus();
                    alert(previous, &format!("Could not open the editor. {error}"));
                    let _ = cx.update(|cx| cx.quit());
                }
                Err(_) => {}
            }
        })
        .detach();
        // Copy and Save run their Win32 dialogs and clipboard calls outside GPUI's event
        // dispatch, from this queue.
        cx.spawn(async move |_| {
            while let Ok(command) = receiver.recv().await {
                match command {
                    EditorCommand::Output { owner, image, output } => {
                        if unsafe { IsWindow(owner) } != 0 {
                            let done = match output {
                                editor_ui::Output::Save { format, ask: true } => {
                                    save(owner, &image, format).map(Some)
                                }
                                editor_ui::Output::Save { format, ask: false } => {
                                    save_to_folder(owner, &image, format).map(Some)
                                }
                                editor_ui::Output::Copy => copy(owner, &image).then_some(None),
                            };
                            if let Some(saved) = done {
                                crate::sound::play(crate::sound::Cue::Done);
                                after_capture(image, saved);
                            }
                        }
                    }
                    EditorCommand::Alert { owner, message } => {
                        if unsafe { IsWindow(owner) } != 0 {
                            alert(owner, &message);
                        }
                    }
                }
            }
        })
        .detach();
    });
    for worker in std::mem::take(&mut *AFTER.lock().unwrap()) {
        let _ = worker.join();
    }
}
