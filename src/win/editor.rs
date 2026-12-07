//! The editor host: starting editor processes, handing them images, and placing their window.

use super::*;
use std::{cell::RefCell, io::{self, Read, Write}, rc::Rc};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc};

pub(super) enum EditorInput {
    Prepare(Handoff),
    Show,
}

impl EditorInput {
    pub(super) fn read(input: &mut impl Read) -> Option<Self> {
        let mut tag = [0];
        input.read_exact(&mut tag).ok()?;
        match tag[0] {
            b'P' => Handoff::read(input).map(Self::Prepare),
            b'S' => Some(Self::Show),
            _ => None,
        }
    }

    fn write(&self, output: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Prepare(handoff) => {
                output.write_all(b"P")?;
                handoff.write(output)
            }
            Self::Show => output.write_all(b"S"),
        }
    }
}

pub(super) struct PreparedEditor {
    sender: mpsc::Sender<EditorInput>,
    process: std::thread::JoinHandle<bool>,
    parked: Option<ParkedEditor>,
    pub(super) region: Option<Rect>,
}

struct ParkedEditor {
    ready: Arc<AtomicBool>,
    delivered: mpsc::Receiver<bool>,
}

impl PreparedEditor {
    fn start(reuse: bool) -> Self {
        let (sender, receiver) = mpsc::channel::<EditorInput>();
        let (parked, reporter) = if reuse {
            let (sent, delivered) = mpsc::sync_channel(1);
            let ready = Arc::new(AtomicBool::new(true));
            (Some(ParkedEditor { ready: ready.clone(), delivered }), Some((sent, ready)))
        } else {
            (None, None)
        };
        let process = std::thread::spawn(move || {
            let arg = if reuse { "--capture-editor" } else { "--editor" };
            let Some(mut child) = spawn_editor(arg.as_ref()) else {
                return false;
            };
            let Some(mut stdin) = child.stdin.take() else {
                return false;
            };
            let mut reports = child.stdout.take();
            for input in receiver {
                let showing = matches!(input, EditorInput::Show);
                if showing {
                    unsafe { AllowSetForegroundWindow(child.id()) };
                }
                let delivered = input.write(&mut stdin).is_ok();
                if !showing && !delivered {
                    return false;
                }
                if showing {
                    let Some((sent, ready)) = &reporter else { return delivered };
                    if sent.send(delivered).is_err() || !delivered {
                        return false;
                    }
                    let Some(output) = reports.as_mut() else { return false };
                    let mut tag = [0];
                    if output.read_exact(&mut tag).is_err() || tag[0] != b'R' {
                        return false;
                    }
                    ready.store(true, Ordering::Release);
                }
            }
            false
        });
        Self { sender, process, parked, region: None }
    }

    pub(super) fn prepare(&mut self, handoff: Handoff, region: Rect) {
        if self.sender.send(EditorInput::Prepare(handoff)).is_ok() {
            self.region = Some(region);
        }
    }

    fn dispatch_show(&self, handoff: Option<Handoff>) -> bool {
        if let Some(handoff) = handoff
            && self.sender.send(EditorInput::Prepare(handoff)).is_err()
        {
            return false;
        }
        self.sender.send(EditorInput::Show).is_ok()
    }

    fn show(self, handoff: Option<Handoff>) -> bool {
        self.dispatch_show(handoff) && self.process.join().unwrap_or(false)
    }
}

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
    Park {
        owner: HWND,
        window: gpui::WindowHandle<editor_ui::EditorView>,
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
    let mut command = std::process::Command::new(exe);
    command.arg(arg).stdin(std::process::Stdio::piped());
    if arg == "--capture-editor" {
        command.stdout(std::process::Stdio::piped());
    }
    let child = command.spawn().ok()?;
    if arg != "--editor" && arg != "--capture-editor" {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id());
        }
    }
    Some(child)
}

/// Starts the editor in the background as a capture begins. Dropping its sender closes
/// the child pipe, so it exits if the capture finishes without opening the editor.
pub(super) fn prestart_editor() {
    APP.with(|app| {
        let mut app = app.borrow_mut();
        if app.editor.is_some() {
            return;
        }
        if app.parked_editor.as_ref().is_some_and(|editor| editor.process.is_finished()) {
            app.parked_editor = None;
        }
        if app.parked_editor.as_ref().and_then(|editor| editor.parked.as_ref())
            .is_some_and(|seat| seat.ready.load(Ordering::Acquire))
        {
            if let Some(mut editor) = app.parked_editor.take() {
                editor.region = None;
                app.editor = Some(editor);
            }
        } else {
            let reuse = cfg!(target_arch = "aarch64") && app.parked_editor.is_none();
            app.editor = Some(PreparedEditor::start(reuse));
        }
    });
}

pub(super) fn show_capture_editor(handoff: Option<Handoff>) -> bool {
    let editor = APP.with(|app| app.borrow_mut().editor.take())
        .unwrap_or_else(|| PreparedEditor::start(false));
    if let Some(parked) = &editor.parked {
        parked.ready.store(false, Ordering::Release);
        if !editor.dispatch_show(handoff) || !parked.delivered.recv().unwrap_or(false) {
            return false;
        }
        APP.with(|app| app.borrow_mut().parked_editor = Some(editor));
        true
    } else {
        editor.show(handoff)
    }
}

pub(super) fn send_to_editor(image: RgbaImage, name: &str, anchor: POINT, previous: HWND) -> bool {
    PreparedEditor::start(false).show(Some(Handoff {
        image, name: name.to_owned(), anchor: (anchor.x, anchor.y), previous: previous as isize,
    }))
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

fn editor_scale(anchor: POINT) -> f32 {
    let mut x = 96;
    let mut y = 96;
    unsafe {
        GetDpiForMonitor(
            MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST),
            MDT_EFFECTIVE_DPI,
            &mut x,
            &mut y,
        );
    }
    x as f32 / 96.
}

fn editor_bounds(image_size: (u32, u32), anchor: POINT, scale: f32) -> (gpui::Bounds<gpui::Pixels>, RECT) {
    use gpui::{Bounds, point, px, size};
    let (width, height) = editor_ui::preferred_size(image_size, scale);
    let work = centered(anchor, (width * scale) as i32, (height * scale) as i32);
    let bounds = Bounds::new(
        point(px(work.left as f32 / scale), px(work.top as f32 / scale)),
        size(
            px((work.right - work.left) as f32 / scale),
            px((work.bottom - work.top) as f32 / scale),
        ),
    );
    (bounds, work)
}

fn editor_hooks(
    owner: HWND,
    reusable: Option<gpui::WindowHandle<editor_ui::EditorView>>,
) -> editor_ui::Hooks {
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
    let close = reusable.map(|window| {
        let queued = std::cell::Cell::new(false);
        let close: std::rc::Rc<dyn Fn() -> bool> = std::rc::Rc::new(move || {
            if !queued.get() {
                queued.set(queue_editor(EditorCommand::Park { owner, window }));
            }
            queued.get()
        });
        close
    });
    editor_ui::Hooks {
        output: on_output,
        close,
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
    }
}

/// Initialize the hidden editor while the capture is being selected.
fn prepare_editor(cx: &mut gpui::App) -> gpui::Result<gpui::WindowHandle<editor_ui::EditorView>> {
    use gpui::{AppContext, point, px};
    let mut anchor = POINT::default();
    unsafe { GetCursorPos(&mut anchor) };
    let scale = editor_scale(anchor);
    let (bounds, _) = editor_bounds((1, 1), anchor, scale);
    let mut options = editor_ui::window_options(bounds);
    options.show = false;
    options.focus = false;
    options.display_id = monitor_info(anchor).and_then(|info| {
        let origin = point(px(info.rcMonitor.left as f32 / scale), px(info.rcMonitor.top as f32 / scale));
        cx.displays().into_iter().find(|display| display.bounds().origin == origin).map(|display| display.id())
    });
    let prepared = cx.open_window(options, |window, cx| {
        cx.new(|cx| empty_editor(window, cx))
    })?;
    prepared.update(cx, |_, window, _| window.present())?;
    Ok(prepared)
}

fn place_editor(native: HWND, bounds: RECT) {
    use windows_sys::Win32::Graphics::Dwm::*;
    unsafe {
        // Move to the capture monitor before measuring the invisible frame. Keep the
        // previous size hidden so a cross-monitor move cannot briefly show stale chrome.
        SetWindowPos(native, null_mut(), bounds.left, bounds.top, 0, 0,
            SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE);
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
            && visible.left < visible.right && visible.top < visible.bottom
        {
            target.left -= visible.left - outer.left;
            target.top -= visible.top - outer.top;
            target.right += outer.right - visible.right;
            target.bottom += outer.bottom - visible.bottom;
        }
        SetWindowPos(native, null_mut(), target.left, target.top,
            target.right - target.left, target.bottom - target.top, SWP_NOZORDER | SWP_NOACTIVATE);
        let dark = 1i32;
        DwmSetWindowAttribute(
            native,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark as *const i32).cast(),
            size_of_val(&dark) as u32,
        );
    }
}

fn reveal_editor(
    native: HWND,
    cx: &mut gpui::AsyncApp,
    reusable: bool,
) -> Option<gpui::Task<bool>> {
    {
        let visible = crate::debug::span("win.editor_visibility");
        unsafe {
            if cfg!(target_arch = "aarch64") {
                // Paint the prepared software frame before the foreground handoff.
                ShowWindow(native, SW_SHOWNOACTIVATE);
                InvalidateRect(native, null(), 0);
                UpdateWindow(native);
            } else {
                ShowWindow(native, SW_SHOW);
            }
        }
        visible.finish_with(|| format!("hwnd={}", native as usize));
    }
    if !reusable {
        let focus = crate::debug::span("win.editor_activation");
        unsafe { activate(native) };
        focus.finish_with(|| format!("foreground={}", unsafe { GetForegroundWindow() == native }));
        return None;
    }

    let target = native as usize;
    // Keep the editor's message pump free while Windows processes the focus request.
    let foreground = cx.background_executor().spawn(async move {
        let hwnd = target as HWND;
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return false;
        }
        let focus = crate::debug::span("win.editor_activation");
        let requested = unsafe { SetForegroundWindow(hwnd) } != 0;
        focus.finish_with(|| format!("requested={requested}"));
        requested
    });
    Some(cx.spawn(async move |_| {
        if foreground.await {
            return true;
        }

        let hwnd = target as HWND;
        if unsafe { IsWindowVisible(hwnd) } != 0 {
            unsafe { activate(hwnd) };
        }
        false
    }))
}

async fn settle_editor_activation(
    native: HWND,
    pending: gpui::Task<bool>,
    cx: &mut gpui::AsyncApp,
) -> bool {
    if !pending.await {
        return true;
    }

    let target = native as usize;
    cx.background_executor().spawn(async move {
        // This no-op is processed after the cross-thread activation notification.
        let mut reply = 0;
        let acknowledged = unsafe {
            SendMessageTimeoutW(target as HWND, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 1000, &mut reply)
        };
        acknowledged != 0
    }).await
}

/// Render the pending image behind the capture screen. Only Show can reveal the window.
pub(super) fn run_editor(input: async_channel::Receiver<EditorInput>, reusable: bool) {
    crate::ui::run(move |cx| {
        let (sender, receiver) = async_channel::unbounded();
        APP.with(|app| app.borrow_mut().editor_commands = Some(sender));
        cx.on_window_closed(|cx| {
            restore_editor_focus();
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let prepared = {
            let _span = crate::debug::span("win.prepare_editor");
            prepare_editor(cx)
        };
        let activation = Rc::new(RefCell::new(None));
        let pending_activation = activation.clone();
        cx.spawn(async move |cx| {
            let mut staged = None;
            while let Ok(message) = input.recv().await {
                match message {
                    EditorInput::Prepare(handoff) => {
                        let previous = handoff.previous;
                        let result = prepared.as_ref().map_err(ToString::to_string)
                            .and_then(|window| prepare_document(*window, handoff, cx, reusable));
                        staged = Some((previous, result));
                    }
                    EditorInput::Show => {
                        let (previous, result) = staged.take()
                            .unwrap_or_else(|| (0, Err("No capture was prepared.".to_owned())));
                        APP.with(|app| app.borrow_mut().editor_previous = Some(previous as HWND));
                        match result {
                            Ok(native) => {
                                let _show_span = crate::debug::span("win.show_editor");
                                *pending_activation.borrow_mut() = reveal_editor(native, cx, reusable);
                                if !reusable {
                                    return;
                                }
                            }
                            Err(error) => {
                                let previous = restore_editor_focus();
                                alert(previous, &format!("Could not open the editor. {error}"));
                                break;
                            }
                        }
                    }
                }
            }
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
        // Copy and Save run their Win32 dialogs and clipboard calls outside GPUI's event
        // dispatch, from this queue.
        cx.spawn(async move |cx| {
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
                    EditorCommand::Park { owner, window } => {
                        // Settle this presentation's focus request before restoring the
                        // previous window and making this HWND available for another capture.
                        let pending = activation.borrow_mut().take();
                        if let Some(pending) = pending
                            && !settle_editor_activation(owner, pending, cx).await
                        {
                            restore_editor_focus();
                            let _ = cx.update(|cx| cx.quit());
                            return;
                        }
                        if !park_editor(owner, window, cx) {
                            let _ = cx.update(|cx| cx.quit());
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

fn prepare_document(
    prepared: gpui::WindowHandle<editor_ui::EditorView>,
    handoff: Handoff,
    cx: &mut gpui::AsyncApp,
    reusable: bool,
) -> Result<HWND, String> {
    let Handoff { image, name, anchor, .. } = handoff;
    let anchor = POINT { x: anchor.0, y: anchor.1 };
    let (_, bounds) = editor_bounds(image.dimensions(), anchor, editor_scale(anchor));
    let native = prepared.update(cx, |_, window, _| editor_hwnd(window))
        .map_err(|error| error.to_string())?;
    {
        let _bounds = crate::debug::span("win.editor_placement");
        place_editor(native, bounds);
    }
    prepared.update(cx, |_, window, cx| {
        window.replace_root(cx, |window, cx| {
            let hooks = editor_hooks(native, reusable.then_some(prepared));
            editor_ui::EditorView::new(image, name.into(), hooks, window, cx)
        });
        {
            let _layout = crate::debug::span("win.editor_layout");
            window.draw(cx).clear();
        }
        {
            let _present = crate::debug::span("win.editor_present");
            window.present();
        }
        native
    }).map_err(|error| error.to_string())
}


fn empty_editor(
    window: &mut gpui::Window,
    cx: &mut gpui::Context<editor_ui::EditorView>,
) -> editor_ui::EditorView {
    let hooks = editor_hooks(editor_hwnd(window), None);
    editor_ui::EditorView::new(RgbaImage::new(1, 1), "".into(), hooks, window, cx)
}

fn park_editor(
    native: HWND,
    editor: gpui::WindowHandle<editor_ui::EditorView>,
    cx: &mut gpui::AsyncApp,
) -> bool {
    unsafe {
        let mut outer = RECT::default();
        let mut client = RECT::default();
        let sized = GetWindowRect(native, &mut outer) != 0
            && GetClientRect(native, &mut client) != 0;
        ShowWindow(native, SW_HIDE);
        if sized {
            // Keep the frame geometry intact while releasing the software viewport.
            let width = outer.right - outer.left - client.right + 1;
            let height = outer.bottom - outer.top - client.bottom + 1;
            SetWindowPos(native, null_mut(), 0, 0, width, height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING);
        }
    }
    restore_editor_focus();
    if editor.update(cx, |view, window, cx| {
        view.discard_frame(window);
        window.replace_root(cx, empty_editor);
    }).is_err() {
        return false;
    }
    let mut output = io::stdout().lock();
    output.write_all(b"R").and_then(|_| output.flush()).is_ok()
}
