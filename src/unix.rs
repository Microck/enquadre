//! macOS and Linux shell. Same shape as Windows (`win.rs`): a light tray process with the
//! hotkey that owns no GPUI, and GPUI processes started on demand.
//!
//! - Tray: `tray-icon` on macOS (menu bar), `ksni` on Linux (StatusNotifierItem over D-Bus,
//!   which avoids GTK). Hotkey: `global-hotkey` (Carbon on macOS, X11 grabs on Linux; Wayland
//!   has no global hotkeys, so there the tray menu or a desktop shortcut running
//!   `Enquadre --capture` starts a capture). X11 captures with x11rb and macOS with CoreGraphics.
//!   Clipboard: `arboard`, held by the tray, because on Linux copied data lives only as long
//!   as the process that copied it.
//! - The tray draws the native capture screen on X11 and macOS.
//! - `--editor` / `<image>` / `--open`: the editor on a handoff, a file, or a file chosen in a
//!   dialog. `--settings` / `--welcome`: the settings and first-launch windows, which save
//!   shortcuts to the settings file; the tray releases its shortcuts while they are open.
//! Children report copies, regions and saves on a dedicated report pipe (`protocol::Report`)
//! when a tray or standalone `--capture` coordinator started them (`ENQUADRE_REPORT_FD`);
//! stdout stays untouched so library output cannot corrupt reports, and a standalone editor uses
//! GPUI's clipboard directly.

use crate::{
    editor_ui,
    protocol::{Handoff, Rect, Report},
    render::{self, Format},
    settings,
};
use global_hotkey::{GlobalHotKeyManager, hotkey::HotKey};
use gpui::{AppContext, Bounds, point, px, size};
use image::RgbaImage;
use std::{
    collections::HashMap,
    ffi::c_int,
    fs::{File, OpenOptions, TryLockError},
    io::PipeReader,
    os::fd::{AsRawFd, FromRawFd, RawFd},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

pub enum Launch {
    Tray,
    /// `--capture`, or with `--copy` / `--save` for the quick shortcuts (Wayland binds these in
    /// the desktop's keyboard settings).
    Capture(settings::Trigger),
    Save,
    Editor,
    Open,
    File(PathBuf),
    #[cfg(target_os = "linux")]
    HoldClipboard,
}

/// Cinnamon reserves Super shortcuts. Ctrl+Shift+F9 avoids its desklets binding.
pub const DEFAULT_HOTKEY: &str = if cfg!(target_os = "macos") {
    "super+shift+Digit1"
} else {
    "control+shift+F9"
};

pub fn run(launch: Launch) {
    init_report_writer();
    match launch {
        Launch::Tray => tray::run(),
        // For desktops without global hotkeys (Wayland): bind a shortcut to `Enquadre
        // --capture`. This process owns the clipboard like the tray would, so it waits for the
        // capture screen and then for the copy to be replaced before exiting.
        #[cfg(target_os = "linux")]
        Launch::Capture(trigger) if crate::wayland::is_session() => {
            // When started by the tray, the tray already holds the capture lock.
            let _guard = if reports_to_tray() {
                None
            } else {
                let Some(guard) = begin_capture() else {
                    return;
                };
                Some(guard)
            };
            let saved = settings::load();
            let delay = std::env::var("ENQUADRE_CAPTURE_DELAY").ok().and_then(|delay| delay.parse().ok());
            wait_delay(delay.unwrap_or(saved.delay));
            if let Err(error) = crate::wayland::run(saved.quick_actions(trigger)) {
                eprintln!("Capture failed: {error}");
            }
        }
        #[cfg(target_os = "linux")]
        Launch::Capture(trigger) => {
            let Some(guard) = begin_capture() else {
                return;
            };
            wait_delay(settings::load().delay);
            capture(trigger, guard);
            hold_clipboard();
        }
        // The capture screen needs an AppKit run loop; it quits once the capture is handled.
        #[cfg(target_os = "macos")]
        Launch::Capture(trigger) => {
            use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
            let Some(guard) = begin_capture() else {
                return;
            };
            wait_delay(settings::load().delay);
            let mtm = objc2::MainThreadMarker::new().expect("--capture runs on the main thread");
            let app = NSApplication::sharedApplication(mtm);
            app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            let position = cursor();
            std::thread::spawn(move || {
                capture_native(trigger, position, guard, || {
                    crate::debug::shutdown();
                    if let Some(mtm) = objc2::MainThreadMarker::new() {
                        NSApplication::sharedApplication(mtm).terminate(None);
                    }
                })
            });
            app.run();
        }
        Launch::Save => run_save(),
        Launch::Editor => {
            let (sender, receiver) = async_channel::bounded(1);
            std::thread::spawn(move || {
                let span = crate::debug::span("editor.handoff_read");
                if let Some(handoff) = Handoff::read(&mut std::io::stdin().lock()) {
                    let (w, h) = handoff.image.dimensions();
                    span.finish_with(|| format!("{w}x{h}"));
                    let _ = sender.send_blocking(handoff);
                } else {
                    span.finish_with(|| "empty".into());
                }
            });
            run_editor(receiver, false);
        }
        Launch::Open => run_editor(async_channel::bounded(1).1, true),
        Launch::File(path) => match image::open(&path) {
            Ok(image) => {
                let (sender, receiver) = async_channel::bounded(1);
                let _ = sender.try_send(Handoff {
                    image: image.into_rgba8(),
                    name: crate::protocol::file_name(&path),
                    anchor: cursor(),
                    previous: 0,
                });
                run_editor(receiver, false);
            }
            Err(error) => eprintln!("Could not open {}: {error}", path.display()),
        },
        #[cfg(target_os = "linux")]
        Launch::HoldClipboard => run_hold_clipboard(),
    }
}

// ---- shared state -------------------------------------------------------------------------------

struct State {
    /// `None` where global hotkeys don't exist (Wayland).
    hotkeys: Option<GlobalHotKeyManager>,
    hotkey: Option<HotKey>,
    /// The quick-copy and quick-save shortcuts, when they have keys of their own.
    copy_hotkey: Option<HotKey>,
    save_hotkey: Option<HotKey>,
    /// Children that edit shortcut settings. Only the last exit restores registration.
    shortcut_editors: usize,
    /// This process is the tray, which owns the global shortcuts. A standalone `--capture`
    /// listens to its children too, but must not register shortcuts.
    tray: bool,
    clipboard: Option<arboard::Clipboard>,
    /// The last thing this process copied, for `hold_clipboard`.
    held: Option<Clip>,
    /// Reserved throughout the delay, screenshot, and selection.
    capturing: CaptureSlot,
    /// Last region per monitor (by name), for R.
    last: HashMap<String, Rect>,
    /// Newer release found by the background or manual update check.
    available_update: Option<crate::update::Release>,
    /// True while a manual update check is in flight.
    checking_updates: bool,
}

/// Dedicated report pipe fd inherited by children that report back to a coordinator.
const REPORT_FD_ENV: &str = "ENQUADRE_REPORT_FD";
const F_GETFD: c_int = 1;
const F_SETFD: c_int = 2;
const FD_CLOEXEC: c_int = 1;

unsafe extern "C" {
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
}

fn set_cloexec(fd: RawFd) -> std::io::Result<()> {
    if unsafe { fcntl(fd, F_SETFD, FD_CLOEXEC) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn clear_cloexec(fd: RawFd) -> std::io::Result<()> {
    if unsafe { fcntl(fd, F_SETFD, 0) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Passes `fd` across `exec` for one child process; the parent keeps `FD_CLOEXEC` set.
unsafe fn inherit_report_fd(command: &mut Command, fd: RawFd) {
    command.env(REPORT_FD_ENV, fd.to_string());
    unsafe {
        command.pre_exec(move || clear_cloexec(fd));
    }
}

static REPORT_WRITER: OnceLock<Mutex<File>> = OnceLock::new();

/// Adopts the inherited report pipe at startup and marks it `FD_CLOEXEC` so helper commands
/// (`notify-send`, `date`, after-capture shells) never inherit or corrupt it.
fn init_report_writer() {
    let Some(raw) = std::env::var_os(REPORT_FD_ENV) else {
        return;
    };
    // Called once at the single-threaded entry of `unix::run`.
    unsafe { std::env::remove_var(REPORT_FD_ENV) };
    let Ok(fd) = raw.to_string_lossy().parse::<RawFd>() else {
        return;
    };
    if fd < 3 || unsafe { fcntl(fd, F_GETFD) } == -1 {
        return;
    }
    if set_cloexec(fd).is_ok() {
        let _ = REPORT_WRITER.set(Mutex::new(unsafe { File::from_raw_fd(fd) }));
    }
}

// macOS captures stay in the tray process, so only Wayland's `--capture` child moves the slot
// to `Selecting` and finishes it from another process.
#[cfg_attr(target_os = "macos", allow(dead_code))]
enum Capture {
    Starting { lock: Option<CaptureLock> },
    Selecting { id: u32, _lock: Option<CaptureLock> },
}

struct CaptureLock(File);

impl Drop for CaptureLock {
    fn drop(&mut self) {
        // A concurrently forked child can retain this open file description until exec.
        let _ = self.0.unlock();
    }
}

enum LockOutcome {
    Acquired(CaptureLock),
    Busy,
    Unavailable,
}

fn try_lock_capture(path: &Path) -> LockOutcome {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let Ok(file) = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path) else {
        return LockOutcome::Unavailable;
    };
    match file.try_lock() {
        Ok(()) => LockOutcome::Acquired(CaptureLock(file)),
        Err(TryLockError::WouldBlock) => LockOutcome::Busy,
        Err(TryLockError::Error(_)) => LockOutcome::Unavailable,
    }
}

/// Guards the capture phase (delay, screenshot, selection) both in-process and across processes
/// via `capture.lock`. Released as soon as the capture screen closes so open editors never block
/// the next capture.
#[derive(Default)]
struct CaptureSlot {
    phase: Option<Capture>,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
impl CaptureSlot {
    fn begin(&mut self, lock_path: Option<&Path>) -> bool {
        if self.phase.is_some() {
            return false;
        }
        let lock = match lock_path.map(try_lock_capture) {
            Some(LockOutcome::Acquired(lock)) => Some(lock),
            Some(LockOutcome::Busy) => return false,
            Some(LockOutcome::Unavailable) | None => None,
        };
        self.phase = Some(Capture::Starting { lock });
        true
    }

    fn attach(&mut self, id: u32) {
        let lock = match self.phase.take() {
            Some(Capture::Starting { lock }) => lock,
            other => {
                self.phase = other;
                return;
            }
        };
        self.phase = Some(Capture::Selecting { id, _lock: lock });
    }

    fn abort_starting(&mut self) {
        if matches!(self.phase, Some(Capture::Starting { .. })) {
            self.phase = None;
        }
    }

    fn finish_selection(&mut self, id: u32) -> bool {
        if matches!(self.phase, Some(Capture::Selecting { id: active, .. }) if active == id) {
            self.phase = None;
            true
        } else {
            false
        }
    }

    fn finish_standalone(&mut self) -> bool {
        if matches!(self.phase, Some(Capture::Starting { .. })) {
            self.phase = None;
            true
        } else {
            false
        }
    }
}

/// Releases `Capture::Starting` (and its `capture.lock`) if startup exits early or panics before
/// `track_capture` attaches a child.
struct StartingGuard {
    armed: bool,
}

impl StartingGuard {
    /// Only Wayland's `--capture` child hands the slot to `track_capture`.
    #[cfg(target_os = "linux")]
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StartingGuard {
    fn drop(&mut self) {
        if self.armed {
            state().lock().unwrap().capturing.abort_starting();
        }
    }
}

fn capture_lock_path() -> PathBuf {
    settings::file().with_file_name("capture.lock")
}

fn begin_capture_at(lock_path: Option<&Path>) -> Option<StartingGuard> {
    // Release the state lock before constructing `StartingGuard` (and never construct a guard on
    // failure, because its `Drop` locks `state()` again).
    let acquired = state().lock().unwrap().capturing.begin(lock_path);
    acquired.then(|| StartingGuard { armed: true })
}

fn begin_capture() -> Option<StartingGuard> {
    let path = capture_lock_path();
    begin_capture_at(Some(&path))
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn state() -> &'static Mutex<State> {
    STATE.get_or_init(|| {
        Mutex::new(State {
            hotkeys: None,
            hotkey: None,
            copy_hotkey: None,
            save_hotkey: None,
            shortcut_editors: 0,
            tray: false,
            clipboard: arboard::Clipboard::new().ok(),
            held: None,
            capturing: CaptureSlot::default(),
            last: HashMap::new(),
            available_update: None,
            checking_updates: false,
        })
    })
}

/// Whether this process was started by a tray or `--capture` coordinator that reads its reports.
pub(crate) fn reports_to_tray() -> bool {
    REPORT_WRITER.get().is_some()
}

pub(crate) fn report(message: Report) {
    let _ = send_report(message);
}

fn send_report(message: Report) -> std::io::Result<()> {
    let Some(writer) = REPORT_WRITER.get() else {
        return Err(std::io::Error::new(std::io::ErrorKind::NotConnected, "no report pipe"));
    };
    message.write(&mut *writer.lock().unwrap())
}

/// Registers `accelerator` as the capture shortcut, replacing the current one.
fn set_hotkey(accelerator: &str) -> Result<(), String> {
    register_main(&mut state().lock().unwrap(), accelerator)
}

fn register_main(state: &mut State, accelerator: &str) -> Result<(), String> {
    let hotkey: HotKey = accelerator.parse().map_err(|e| format!("{e}"))?;
    let manager = state.hotkeys.as_ref().ok_or("no global hotkeys in this session")?;
    if let Some(old) = state.hotkey.take() {
        let _ = manager.unregister(old);
    }
    manager.register(hotkey).map_err(|e| format!("{e}"))?;
    state.hotkey = Some(hotkey);
    Ok(())
}

pub fn hotkey_id() -> Option<u32> {
    state().lock().unwrap().hotkey.map(|h| h.id())
}

// ---- capture ------------------------------------------------------------------------------------

/// The pointer in screen coordinates (points on macOS, pixels on Linux).
pub(crate) fn cursor() -> (i32, i32) {
    platform::cursor().unwrap_or((0, 0))
}

/// Waits out the capture delay: a countdown by the pointer (`--countdown`) on X11 and macOS, a
/// plain wait on Wayland, where apps can't put a window by the pointer.
fn wait_delay(seconds: u8) {
    if seconds == 0 {
        return;
    }
    #[cfg(target_os = "linux")]
    if crate::wayland::is_session() {
        return std::thread::sleep(std::time::Duration::from_secs(seconds.into()));
    }
    match spawn_plain(&["--countdown", &seconds.to_string()]) {
        Some(mut child) => {
            let _ = child.wait();
        }
        None => std::thread::sleep(std::time::Duration::from_secs(seconds.into())),
    }
    // About five frames for the compositor to drop the countdown from the screen.
    std::thread::sleep(std::time::Duration::from_millis(80));
}

/// All tray entry points reserve the same slot before counting down or taking the screenshot.
fn start_capture(trigger: settings::Trigger, delay_override: Option<u8>) {
    let Some(guard) = begin_capture() else {
        return;
    };
    std::thread::spawn(move || {
        #[cfg(target_os = "linux")]
        if crate::wayland::is_session() {
            let args: &[&str] = match trigger {
                settings::Trigger::Main => &["--capture"],
                settings::Trigger::Copy => &["--capture", "--copy"],
                settings::Trigger::Save => &["--capture", "--save"],
            };
            if let Some((child, reports)) = spawn_with_delay(args, delay_override) {
                track_capture(guard, child, reports, None);
            }
            return;
        }
        wait_delay(delay_override.unwrap_or_else(|| settings::load().delay));
        #[cfg(target_os = "macos")]
        let position = {
            // AppKit needs the main thread to read the screen coordinates.
            let (send, receive) = std::sync::mpsc::sync_channel(1);
            dispatch2::DispatchQueue::main().exec_async(move || {
                let _ = send.send(cursor());
            });
            receive.recv().expect("main queue dropped cursor query")
        };
        #[cfg(target_os = "macos")]
        capture_native(trigger, position, guard, || {});
        #[cfg(target_os = "linux")]
        capture(trigger, guard);
    });
}

#[cfg(target_os = "linux")]
fn track_capture(
    mut guard: StartingGuard,
    child: Child,
    reports: PipeReader,
    monitor: Option<String>,
) -> std::thread::JoinHandle<()> {
    {
        let mut state = state().lock().unwrap();
        state.capturing.attach(child.id());
        guard.disarm();
    }
    listen(child, Some(reports), monitor, false)
}

/// The macOS monitor under the pointer, in screen points.
#[cfg(target_os = "macos")]
fn monitor_at((x, y): (i32, i32)) -> Option<xcap::Monitor> {
    xcap::Monitor::from_point(x, y)
        .or_else(|_| xcap::Monitor::all().and_then(|all| all.into_iter().next().ok_or_else(|| xcap::XCapError::new("no monitor"))))
        .map_err(|_| eprintln!("No monitor to capture."))
        .ok()
}

/// Everything a capture screen over `monitor` needs besides the screenshot (`width` pixels
/// wide): where it is, its scale, snap targets, the last region there and the quick actions.
#[cfg(target_os = "macos")]
struct Layout {
    origin: (i32, i32),
    scale: f32,
    targets: Vec<Rect>,
    last: Option<Rect>,
    quick: settings::QuickActions,
    /// The monitor's name, the key for `last`.
    name: String,
}

#[cfg(target_os = "macos")]
fn layout(monitor: &xcap::Monitor, width: u32, trigger: settings::Trigger) -> Layout {
    let (mx, my) = (monitor.x().unwrap_or(0), monitor.y().unwrap_or(0));
    let mw = monitor.width().unwrap_or(width);
    // CoreGraphics images use pixels, while AppKit monitor sizes use points.
    let scale = width as f32 / mw.max(1) as f32;
    let name = monitor.name().unwrap_or_default();
    let targets_span = crate::debug::span("mac.snap_targets");
    let targets = snap_targets(monitor, scale);
    targets_span.finish_with(|| format!("targets={}", targets.len()));
    crate::trace("snap-targets-done");
    let last = state().lock().unwrap().last.get(&name).copied();
    let origin = (mx, my);
    Layout { origin, scale, targets, last, quick: settings::load().quick_actions(trigger), name }
}

/// Captures one X11 monitor and handles the result after releasing the overlay grabs. `guard`
/// holds the capture slot until the capture screen closes, so open editors never block the next
/// capture.
#[cfg(target_os = "linux")]
fn capture(trigger: settings::Trigger, guard: StartingGuard) {
    let saved = settings::load();
    let quick = saved.quick_actions(trigger);
    let mut editor = None;
    let capture = crate::x11_overlay::capture(saved.cursor, quick, |monitor| {
        state().lock().unwrap().last.get(monitor).copied()
    }, || {
        if !quick.any() {
            editor = PreparedChild::start("--editor");
        }
    });
    crate::trace("overlay-closed");
    drop(guard);
    match capture {
        Ok((outcome, anchor, name)) => native_outcome(outcome, anchor, &name, editor),
        Err(error) => eprintln!("Could not open the X11 capture screen: {error}"),
    }
}

/// Takes a screenshot (on this thread) and opens the native capture screen on it (on the main
/// thread). `guard` holds the capture slot until the capture screen closes. The outcome is then
/// handled on a worker thread, because copies and saves can run a blocking after-capture command
/// that must not stall AppKit's main thread; `after` runs on the main thread once it is handled,
/// or at once when there is no screenshot.
#[cfg(target_os = "macos")]
fn capture_native(trigger: settings::Trigger, position: (i32, i32), guard: StartingGuard, after: fn()) {
    use crate::mac_overlay::{self, Shot};
    let Some(monitor) = monitor_at(position) else {
        drop(guard);
        return dispatch2::DispatchQueue::main().exec_async(after);
    };
    let origin = (monitor.x().unwrap_or(0), monitor.y().unwrap_or(0));
    dispatch2::DispatchQueue::main().exec_async(move || mac_overlay::prepare(origin));
    let shot_span = crate::debug::span("mac.screenshot");
    let Some(image) = monitor.id().ok().and_then(mac_overlay::screenshot) else {
        shot_span.finish_with(|| "failed".into());
        eprintln!("Could not capture the screen.");
        drop(guard);
        return dispatch2::DispatchQueue::main().exec_async(move || {
            mac_overlay::cancel_preparation();
            after();
        });
    };
    shot_span.finish_with(|| format!("w={}", image.width()));
    crate::trace("capture-done");
    let l = layout(&monitor, image.width(), trigger);
    let cursor = settings::load().cursor;
    let shot = Shot { image, origin: l.origin, scale: l.scale, targets: l.targets, last: l.last, quick: l.quick, cursor };
    let name = l.name;
    let prepare_editor = !shot.quick.any();
    dispatch2::DispatchQueue::main().exec_async(move || {
        let editor = std::rc::Rc::new(std::cell::RefCell::new(None));
        let pending = editor.clone();
        mac_overlay::open(
            shot,
            move || {
                if prepare_editor {
                    *pending.borrow_mut() = PreparedChild::start("--editor");
                }
            },
            Box::new(move |outcome, anchor| {
                let editor = editor.borrow_mut().take();
                drop(guard);
                std::thread::spawn(move || {
                    native_outcome(outcome, anchor, &name, editor);
                    dispatch2::DispatchQueue::main().exec_async(after);
                });
            }),
        );
    });
}

/// Handles native captures after the overlay has released its window and input grabs.
fn native_outcome(outcome: crate::protocol::Outcome, anchor: (i32, i32), monitor: &str, mut editor: Option<PreparedChild>) {
    use crate::protocol::Outcome;
    if let Some(r) = outcome.region() {
        state().lock().unwrap().last.insert(monitor.to_owned(), r);
    }
    if !matches!(outcome, Outcome::Edit(..)) {
        drop(editor.take());
    }
    match outcome {
        Outcome::Cancel => {}
        Outcome::Copy(image, _) => on_copy(Clip::Image(image), false),
        Outcome::Quick(image, _, quick) => quick_finish(image, quick),
        Outcome::Save(image, _) => {
            if settings::load().ask_save {
                hand_to("--save", image, anchor);
            } else {
                direct_save(image);
            }
        }
        Outcome::Edit(image, _) => {
            if let Some(editor) = editor {
                editor.send(image, anchor);
            }
        }
    }
}

/// Visible windows on `monitor`, front to back, in image pixels relative to it.
#[cfg(target_os = "macos")]
fn snap_targets(monitor: &xcap::Monitor, k: f32) -> Vec<Rect> {
    let (mx, my) = (monitor.x().unwrap_or(0), monitor.y().unwrap_or(0));
    let (mw, mh) = (monitor.width().unwrap_or(0) as i32, monitor.height().unwrap_or(0) as i32);
    let mut targets: Vec<Rect> = platform::windows()
        .into_iter()
        .filter_map(|(x, y, ww, wh)| {
            let (x, y) = (x - mx, y - my);
            let r = [x.max(0), y.max(0), (x + ww).min(mw), (y + wh).min(mh)];
            (r[2] - r[0] > 8 && r[3] - r[1] > 8).then(|| r.map(|v| (v as f32 * k) as i32))
        })
        .collect();
    targets.push([0, 0, (mw as f32 * k) as i32, (mh as f32 * k) as i32]);
    targets
}

/// Starts `Enquadre <args>` with stdin piped and a dedicated report pipe to this process.
fn spawn(args: &[&str]) -> Option<(Child, PipeReader)> {
    spawn_with_delay(args, None)
}

fn spawn_with_delay(args: &[&str], delay: Option<u8>) -> Option<(Child, PipeReader)> {
    let exe = std::env::current_exe().ok()?;
    let (reader, writer) = std::io::pipe()
        .map_err(|error| eprintln!("Could not open report pipe for {}: {error}", args.join(" ")))
        .ok()?;
    let report_fd = writer.as_raw_fd();
    let mut command = Command::new(exe);
    command.args(args).stdin(Stdio::piped());
    unsafe { inherit_report_fd(&mut command, report_fd) };
    if let Some(delay) = delay {
        command.env("ENQUADRE_CAPTURE_DELAY", delay.to_string());
    } else {
        command.env_remove("ENQUADRE_CAPTURE_DELAY");
    }
    let child = command
        .spawn()
        .map_err(|error| eprintln!("Could not start {}: {error}", args.join(" ")))
        .ok()?;
    // Closing the parent's copy of the write end lets `reader` hit EOF once children exit.
    drop(writer);
    Some((child, reader))
}

/// Starts `Enquadre <args>` without a report pipe (countdown, settings, welcome).
fn spawn_plain(args: &[&str]) -> Option<Child> {
    let exe = std::env::current_exe().ok()?;
    Command::new(exe)
        .args(args)
        .env_remove(REPORT_FD_ENV)
        .env_remove("ENQUADRE_CAPTURE_DELAY")
        .spawn()
        .map_err(|error| eprintln!("Could not start {}: {error}", args.join(" ")))
        .ok()
}

/// Reads a child's reports until it exits: copies go to the clipboard and regions are remembered
/// for `monitor`. When the child `edits_shortcuts`, its exit registers the saved shortcuts.
fn listen(
    mut child: Child,
    reports: Option<PipeReader>,
    monitor: Option<String>,
    edits_shortcuts: bool,
) -> std::thread::JoinHandle<()> {
    let id = child.id();
    tray::window_child(true);
    // Its own thread, so the tray takes its Dock icon back the moment the child exits, even
    // while a report below (an after-capture command) is still running.
    let exited = std::thread::spawn(move || {
        let _ = child.wait();
        tray::window_child(false);
    });
    std::thread::spawn(move || {
        if let Some(mut reports) = reports {
            while let Some(message) = Report::read(&mut reports) {
                match message {
                    Report::SelectionFinished => release_capture(id),
                    Report::Copy(image) => on_copy(Clip::Image(image), false),
                    Report::QuickCopy(image) => on_copy(Clip::Image(image), true),
                    Report::Text(text) => apply_clip(Clip::Text(text)),
                    Report::Saved(path) => after_capture(
                        |command| crate::after::run(command, Path::new(&path)),
                        |link| apply_clip(Clip::Text(link.to_owned())),
                    ),
                    Report::Region(rect) => {
                        if let Some(name) = &monitor {
                            state().lock().unwrap().last.insert(name.clone(), rect);
                        }
                    }
                }
            }
        }
        let _ = exited.join();
        release_capture(id);
        if edits_shortcuts {
            shortcut_editor_closed();
        }
        // A child may have changed settings the menu shows, or the quick-copy shortcut (the
        // settings window does).
        tray::refresh();
    })
}

fn release_capture(id: u32) {
    state().lock().unwrap().capturing.finish_selection(id);
}

/// The capture window is gone, but this process may still have clipboard or save reports.
#[cfg(target_os = "linux")]
pub(crate) fn selection_finished() {
    if reports_to_tray() {
        report(Report::SelectionFinished);
    } else {
        state().lock().unwrap().capturing.finish_standalone();
    }
}

/// Runs the after-capture command, if one is set, and hands a link it prints to `deliver`
/// (the clipboard this process holds). The listener runs this after the selector releases its
/// capture slot; a standalone `--capture` still waits for the command before exiting.
fn after_capture(
    run: impl FnOnce(&str) -> Result<Option<String>, String>,
    deliver: impl FnOnce(&str),
) {
    let Some(command) = crate::after::command() else {
        return;
    };
    match run(&command) {
        Ok(Some(link)) => deliver(&link),
        Ok(None) => {}
        Err(error) => notify(&crate::after::failure_message(&error)),
    }
}

/// A short system notification: Notification Center on macOS, the desktop's notification
/// daemon (notify-send) on Linux. Best effort: without one, the message goes to stderr only.
pub(crate) fn notify(message: &str) {
    eprintln!("{message}");
    #[cfg(target_os = "macos")]
    platform::notify(message);
    #[cfg(target_os = "linux")]
    let _ = Command::new("notify-send").args(["--app-name=Enquadre", "--expire-time=3000", "Enquadre", message]).spawn();
}

/// Shows `path` selected in Finder, or in the file manager on Linux (through the freedesktop
/// FileManager1 interface that Nautilus, Dolphin, Nemo and others offer; the folder alone
/// when none does).
fn reveal(path: &Path) {
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(target_os = "linux")]
    {
        let uri = format!("file://{}", percent_encoding::utf8_percent_encode(&path.to_string_lossy(), percent_encoding::NON_ALPHANUMERIC).to_string().replace("%2F", "/"));
        let shown = Command::new("dbus-send")
            .args(["--session", "--print-reply", "--dest=org.freedesktop.FileManager1", "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems"])
            .arg(format!("array:string:{uri}"))
            .arg("string:")
            .output()
            .is_ok_and(|out| out.status.success());
        if !shown && let Some(folder) = path.parent() {
            let _ = Command::new("xdg-open").arg(folder).spawn();
        }
    }
}

/// Saves `image` as a timestamped file in the configured save folder, without a dialog.
fn save_to_folder(image: &RgbaImage, format: Format) -> Result<PathBuf, String> {
    let saved = settings::load();
    let folder = saved.save_folder();
    let path = render::save_new(
        image,
        &folder,
        &format!("Enquadre {}", chrono_name()),
        format,
        saved.quality,
    )
    .map_err(|e| format!("{}: {e}. Choose a writable Save folder in Settings.", folder.display()))?;
    settings::saved(&path);
    Ok(path)
}

/// Saves `image` as a timestamped PNG in the save folder, without a dialog (quick save).
fn quick_save(image: &RgbaImage) -> Result<PathBuf, String> {
    save_to_folder(image, Format::Png)
}

/// Saves a capture directly to the configured save folder without opening a dialog, notifying
/// and running any after-capture command.
pub(crate) fn direct_save(image: RgbaImage) {
    match save_to_folder(&image, Format::Png) {
        Ok(path) => {
            notify(&format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()));
            if reports_to_tray() {
                report(Report::Saved(path.to_string_lossy().into_owned()));
            } else {
                after_capture(
                    |command| crate::after::run(command, &path),
                    |link| copy_and_hold(Clip::Text(link.to_owned())),
                );
            }
        }
        Err(error) => notify(&format!("Could not save the capture. {error}")),
    }
}

#[cfg(test)]
fn save_new_png(image: &RgbaImage, folder: &Path, stem: &str) -> Result<PathBuf, String> {
    render::save_new(image, folder, stem, Format::Png, 92).map_err(|e| e.to_string())
}

#[cfg(test)]
#[test]
fn quick_saves_with_the_same_name_preserve_both_images() {
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let folder = std::env::temp_dir().join(format!("enquadre-save-{}-{nonce}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let first = RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]));
    let second = RgbaImage::from_pixel(1, 1, image::Rgba([4, 5, 6, 255]));
    let stem = "Enquadre 2026-11-27 13.42.15";
    let first_path = save_new_png(&first, &folder, stem).unwrap();
    let second_path = save_new_png(&second, &folder, stem).unwrap();
    let first_saved = image::open(&first_path);
    let second_saved = image::open(&second_path);
    std::fs::remove_file(&first_path).unwrap();
    if second_path != first_path {
        std::fs::remove_file(&second_path).unwrap();
    }
    std::fs::remove_dir(&folder).unwrap();
    assert_ne!(first_path, second_path);
    assert_eq!(first_saved.unwrap().to_rgba8(), first);
    assert_eq!(second_saved.unwrap().to_rgba8(), second);
}

/// Quick copy and/or save from a capture screen process. The after-capture command runs
/// once: on the copy, else on the saved file.
pub(crate) fn quick_finish(image: RgbaImage, quick: settings::QuickActions) {
    let saved = if quick.save {
        quick_save(&image).map_err(|error| notify(&format!("Could not save the capture. {error}"))).ok()
    } else {
        None
    };
    if let Some(path) = &saved {
        notify(&format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()));
    }
    if quick.copy {
        return deliver_copy(Clip::Image(image), true);
    }
    if let Some(path) = saved {
        if reports_to_tray() {
            report(Report::Saved(path.to_string_lossy().into_owned()));
        } else {
            after_capture(|command| crate::after::run(command, &path), |link| copy_and_hold(Clip::Text(link.to_owned())));
        }
    }
}

// ---- clipboard ----------------------------------------------------------------------------------
//
// One process owns the clipboard: the tray, or a standalone `--capture` (a Wayland shortcut).
// Its children send copies to it as reports, because on Linux copied data lives only as long as
// the process that copied it. A standalone editor uses GPUI's clipboard (`copy_from_child`).

/// Something copied: an image, or text (recognized words, or an after-capture link).
#[derive(Clone)]
pub(crate) enum Clip {
    Image(RgbaImage),
    Text(String),
}

fn image_data(image: &RgbaImage) -> arboard::ImageData<'_> {
    arboard::ImageData {
        width: image.width() as usize,
        height: image.height() as usize,
        bytes: image.as_raw().into(),
    }
}

/// Puts `clip` on the clipboard this process owns, remembering it for `hold_clipboard`.
fn set_clip(clip: Clip) -> Result<(), arboard::Error> {
    let span = crate::debug::span("unix.clipboard_set");
    let mut state = state().lock().unwrap();
    let clipboard = state.clipboard.as_mut().ok_or(arboard::Error::ClipboardNotSupported)?;
    let result = match &clip {
        Clip::Image(image) => clipboard.set_image(image_data(image)),
        Clip::Text(text) => clipboard.set_text(text),
    };
    span.finish_with(|| match &clip {
        Clip::Image(image) => format!("image {}x{} ok={}", image.width(), image.height(), result.is_ok()),
        Clip::Text(text) => format!("text len={} ok={}", text.len(), result.is_ok()),
    });
    result?;
    state.held = Some(clip);
    Ok(())
}

fn apply_clip(clip: Clip) {
    if let Err(error) = set_clip(clip) {
        notify(&format!("Could not copy to the clipboard. {error}"));
    }
}

/// The owner's copy: sets it, then runs the after-capture command on an image (a link it prints
/// replaces the image).
fn on_copy(clip: Clip, quick: bool) {
    let image = match &clip {
        Clip::Image(image) => Some(image.clone()),
        Clip::Text(_) => None,
    };
    if let Err(error) = set_clip(clip) {
        notify(&format!("Could not copy to the clipboard. {error}"));
        return;
    }
    if let Some(image) = image {
        if quick {
            notify(&format!("Copied {} × {}", image.width(), image.height()));
        }
        after_capture(
            |command| crate::after::run_on_image(command, &image),
            |link| apply_clip(Clip::Text(link.to_owned())),
        );
    }
}

/// Copies from a process about to exit (the Wayland capture screen, the save dialog): through
/// the tray when it started this process, else from here, then waits on Linux until another app
/// takes the clipboard.
pub(crate) fn copy_and_hold(clip: Clip) {
    deliver_copy(clip, false);
}

fn deliver_copy(clip: Clip, quick: bool) {
    if reports_to_tray() {
        let message = match clip {
            Clip::Image(image) if quick => Report::QuickCopy(image),
            Clip::Image(image) => Report::Copy(image),
            Clip::Text(text) => Report::Text(text),
        };
        if let Err(error) = send_report(message) {
            notify(&format!("Could not copy to the tray's clipboard. {error}"));
        }
        return;
    }
    on_copy(clip, quick);
    if !state().lock().unwrap().tray {
        hold_clipboard();
    }
}

/// Linux: keeps the last copy available until another app owns the clipboard. macOS keeps
/// copies after the copying process exits, so there it returns at once.
fn hold_clipboard() {
    #[cfg(target_os = "linux")]
    {
        use arboard::SetExtLinux;
        let Some(clip) = state().lock().unwrap().held.take() else {
            return;
        };
        let Ok(mut clipboard) = arboard::Clipboard::new() else {
            return;
        };
        let _ = match clip {
            Clip::Image(image) => clipboard.set().wait().image(image_data(&image)),
            Clip::Text(text) => clipboard.set().wait().text(text),
        };
    }
}

/// A child waiting for its image. Closing an unused input ends the child, and the
/// waiter reaps it without blocking the capture thread or AppKit.
pub(crate) struct PreparedChild {
    process: Option<(Child, Option<PipeReader>)>,
}

impl PreparedChild {
    pub(crate) fn start(arg: &str) -> Option<Self> {
        let process = if STATE.get().is_some_and(|state| state.lock().unwrap().tray) {
            let (child, reports) = spawn(&[arg])?;
            (child, Some(reports))
        } else {
            let mut command = Command::new(std::env::current_exe().ok()?);
            command.arg(arg).stdin(Stdio::piped());
            // A standalone capture forwards its coordinator's report pipe.
            let spawned = if let Some(writer) = REPORT_WRITER.get() {
                let guard = writer.lock().unwrap();
                unsafe { inherit_report_fd(&mut command, guard.as_raw_fd()) };
                command.spawn()
            } else {
                command.env_remove(REPORT_FD_ENV).spawn()
            };
            let child = spawned.map_err(|error| eprintln!("Could not start {arg}: {error}")).ok()?;
            (child, None)
        };
        crate::trace("child-prepared");
        Some(Self { process: Some(process) })
    }

    pub(crate) fn send(mut self, image: RgbaImage, anchor: (i32, i32)) {
        let (mut child, reports) = self.process.take().unwrap();
        let (w, h) = image.dimensions();
        let handoff = Handoff { image, name: crate::protocol::CAPTURE.to_owned(), anchor, previous: 0 };
        let span = crate::debug::span("unix.handoff_write");
        let mut ok = false;
        if let Some(mut stdin) = child.stdin.take() {
            match handoff.write(&mut stdin) {
                Ok(()) => ok = true,
                Err(error) => eprintln!("Could not send the capture to its window: {error}"),
            }
        }
        span.finish_with(|| format!("{w}x{h} ok={ok}"));
        crate::trace("handoff-sent");
        if reports.is_some() {
            listen(child, reports, None, false);
        } else {
            std::thread::spawn(move || { let _ = child.wait(); });
        }
    }
}

impl Drop for PreparedChild {
    fn drop(&mut self) {
        if let Some((mut child, reports)) = self.process.take() {
            drop(child.stdin.take());
            drop(reports);
            std::thread::spawn(move || { let _ = child.wait(); });
        }
    }
}

/// Starts a save dialog or editor and sends it the capture.
pub(crate) fn hand_to(arg: &str, image: RgbaImage, anchor: (i32, i32)) {
    if let Some(child) = PreparedChild::start(arg) {
        child.send(image, anchor);
    }
}

/// Opens the clipboard's image in an editor.
fn edit_clipboard() {
    let image = state()
        .lock()
        .unwrap()
        .clipboard
        .as_mut()
        .and_then(|c| c.get_image().ok())
        .and_then(|data| RgbaImage::from_raw(data.width as u32, data.height as u32, data.bytes.into_owned()));
    let Some(image) = image else {
        return;
    };
    if let Some((mut child, reports)) = spawn(&["--editor"]) {
        let handoff = Handoff { image, name: crate::protocol::CLIPBOARD.to_owned(), anchor: cursor(), previous: 0 };
        if child.stdin.take().is_some_and(|mut stdin| handoff.write(&mut stdin).is_ok()) {
            listen(child, Some(reports), None, false);
        }
    }
}

fn open_image() {
    if let Some((child, reports)) = spawn(&["--open"]) {
        listen(child, Some(reports), None, false);
    }
}

fn open_shortcut_editor(arg: &str) {
    suspend_shortcuts();
    match spawn_plain(&[arg]) {
        Some(child) => {
            listen(child, None, None, true);
        }
        None => shortcut_editor_closed(),
    }
}

fn shortcut_editor_closed() {
    // Carbon hotkey registration belongs to the tray's main thread.
    #[cfg(target_os = "macos")]
    dispatch2::DispatchQueue::main().exec_async(finish_shortcut_editor);
    #[cfg(not(target_os = "macos"))]
    finish_shortcut_editor();
}

fn finish_shortcut_editor() {
    let mut state = state().lock().unwrap();
    state.shortcut_editors -= 1;
    if state.shortcut_editors == 0 {
        register_shortcuts(&mut state, settings::load());
    }
}

// ---- start at login --------------------------------------------------------------------------------

/// The command that starts this copy: the AppImage when running from one, else this exe.
fn launch_path() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
}

fn login_item() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(if cfg!(target_os = "macos") {
        home.join("Library/LaunchAgents/dev.micr.enquadre.plist")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
            .join("autostart/enquadre.desktop")
    })
}

/// On when the login item exists and starts this copy (moving the app turns it off).
pub fn starts_at_login() -> bool {
    let (Some(item), Some(exe)) = (login_item(), launch_path()) else {
        return false;
    };
    #[cfg(target_os = "macos")]
    {
        Command::new("/usr/bin/plutil")
            .args(["-extract", "ProgramArguments.0", "raw", "-expect", "string", "-n", "-o", "-"])
            .arg(item)
            .output()
            .is_ok_and(|out| out.status.success() && out.stdout == exe.as_os_str().as_encoded_bytes())
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::fs::read_to_string(item).is_ok_and(|text| text.contains(&autostart_exec(&exe)))
    }
}

/// The autostart entry's Exec value. Inside a Flatpak the binary's path only exists in the
/// sandbox, so the entry starts the app through `flatpak run` instead.
#[cfg(not(target_os = "macos"))]
fn autostart_exec(exe: &std::path::Path) -> String {
    match std::env::var("FLATPAK_ID") {
        Ok(id) => format!("flatpak run {id}"),
        Err(_) => format!("\"{}\"", exe.to_string_lossy()),
    }
}

/// Turns Start at login on or off (the welcome window's switch).
pub(crate) fn set_start_at_login(on: bool) {
    if starts_at_login() != on {
        toggle_login();
    }
}

fn toggle_login() {
    let (Some(item), Some(exe)) = (login_item(), launch_path()) else {
        return;
    };
    if starts_at_login() {
        let _ = std::fs::remove_file(item);
        return;
    }
    let exe = exe.to_string_lossy();
    let text = if cfg!(target_os = "macos") {
        let exe = exe
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('\r', "&#13;");
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>dev.micr.enquadre</string>
<key>ProgramArguments</key><array><string>{exe}</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#
        )
    } else {
        #[cfg(not(target_os = "macos"))]
        let exe = autostart_exec(std::path::Path::new(&*exe));
        format!("[Desktop Entry]\nType=Application\nName=Enquadre\nExec={exe}\nX-GNOME-Autostart-enabled=true\n")
    };
    if let Some(dir) = item.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(item, text);
}

fn toggle_snap() {
    let _ = settings::update(|saved| saved.snap = !saved.snap);
}

// ---- tray ---------------------------------------------------------------------------------------------

/// The tray menu's entries, shared by both tray implementations.
#[derive(Clone, Copy)]
enum Item {
    Capture,
    Open,
    Paste,
    /// Capture after this many seconds.
    Delay(u8),
    Cursor,
    Snap,
    Magnifier,
    IconOnly,
    #[cfg(target_os = "macos")]
    DockIcon,
    Login,
    Settings,
    Update,
    /// Show last saved file.
    Reveal,
    Quit,
}

fn update_label(macos: bool) -> String {
    match &state().lock().unwrap().available_update {
        Some(release) if macos => format!("Update Available (v{})…", release.version),
        Some(release) => format!("Update available (v{})...", release.version),
        None if macos => "Check for Updates".into(),
        None => "Check for updates".into(),
    }
}

fn activate(item: Item) {
    match item {
        Item::Capture => start_capture(settings::Trigger::Main, None),
        Item::Reveal => match settings::load().last_save.filter(|path| path.exists()) {
            Some(path) => reveal(&path),
            None => notify("Nothing saved yet."),
        },
        Item::Open => open_image(),
        Item::Paste => edit_clipboard(),
        Item::Delay(seconds) => start_capture(settings::Trigger::Main, Some(seconds)),
        Item::Cursor => {
            let _ = settings::update(|saved| saved.cursor = !saved.cursor);
        }
        Item::Snap => toggle_snap(),
        Item::Magnifier => {
            let _ = settings::update(|saved| saved.magnifier = !saved.magnifier);
        }
        Item::IconOnly => {
            let _ = settings::update(|saved| saved.icon_only = !saved.icon_only);
        }
        #[cfg(target_os = "macos")]
        Item::DockIcon => {
            let _ = settings::update(|saved| saved.dock_icon = !saved.dock_icon);
            notify_dock_icon_changed();
        }
        Item::Login => toggle_login(),
        // The tray refreshes its checkmarks when the window closes (see `listen`).
        Item::Settings => open_shortcut_editor("--settings"),
        Item::Update => {
            let existing = state().lock().unwrap().available_update.clone();
            if let Some(release) = existing {
                crate::update::open_release_page(&release.url);
            } else {
                let mut guard = state().lock().unwrap();
                if !guard.checking_updates {
                    guard.checking_updates = true;
                    drop(guard);
                    std::thread::spawn(|| {
                        let outcome = crate::update::check_latest();
                        {
                            let mut guard = state().lock().unwrap();
                            guard.checking_updates = false;
                            if let Ok(crate::update::CheckResult::UpdateAvailable(ref release)) = outcome {
                                guard.available_update = Some(release.clone());
                            }
                        }
                        match outcome {
                            Ok(crate::update::CheckResult::UpdateAvailable(release)) => {
                                tray::refresh();
                                notify(&format!(
                                    "Enquadre v{} is available. Choose Update available in the tray menu to download.",
                                    release.version
                                ));
                            }
                            Ok(crate::update::CheckResult::UpToDate) => {
                                notify(&format!("Enquadre {} is up to date.", env!("CARGO_PKG_VERSION")));
                            }
                            Err(error) => notify(&format!("Could not check for updates: {error}")),
                        }
                    });
                }
            }
        }
        Item::Quit => {
            crate::debug::shutdown();
            std::process::exit(0);
        }
    }
    tray::refresh();
}

fn on_hotkey(event: global_hotkey::GlobalHotKeyEvent) {
    if event.state != global_hotkey::HotKeyState::Pressed {
        return;
    }
    let ids = {
        let state = state().lock().unwrap();
        [state.hotkey, state.copy_hotkey, state.save_hotkey].map(|h| h.map(|h| h.id()))
    };
    let trigger = match ids.iter().position(|id| *id == Some(event.id)) {
        Some(0) => settings::Trigger::Main,
        Some(1) => settings::Trigger::Copy,
        Some(2) => settings::Trigger::Save,
        _ => return,
    };
    #[cfg(target_os = "macos")]
    if crate::tracing() {
        unsafe extern "C" {
            fn mach_absolute_time() -> u64;
        }
        eprintln!("hotkey-ticks {}", unsafe { mach_absolute_time() });
    }
    crate::trace("hotkey-received");
    start_capture(trigger, None);
}

/// Restores the main shortcut and reloads the quick shortcuts after settings changes.
fn register_shortcuts(state: &mut State, saved: settings::Settings) {
    if !state.tray || state.hotkeys.is_none() {
        return;
    }
    if state.hotkey.is_none() {
        let main = saved.hotkey.clone().unwrap_or_else(|| DEFAULT_HOTKEY.to_owned());
        if register_main(state, &main).is_err() {
            // The default stands in until Settings gets a shortcut that works. Startup opens
            // Settings when the saved one is taken, so closing it without a fix ends up here too.
            let label = crate::settings_ui::hotkey_label;
            let message = if main != DEFAULT_HOTKEY && register_main(state, DEFAULT_HOTKEY).is_ok() {
                format!("The capture shortcut {} is taken, so {} captures for now. Choose another in Settings.", label(&main), label(DEFAULT_HOTKEY))
            } else {
                format!("The capture shortcut {} is taken now. Choose another in Settings.", label(&main))
            };
            notify(&message);
        }
    }
    let Some(manager) = state.hotkeys.as_ref() else { return };
    for (slot, trigger, quick) in [
        (&mut state.copy_hotkey, settings::Trigger::Copy, saved.quick_copy),
        (&mut state.save_hotkey, settings::Trigger::Save, saved.quick_save),
    ] {
        if let Some(old) = slot.take() {
            let _ = manager.unregister(old);
        }
        if quick != settings::Quick::Own {
            continue;
        }
        let Some(keys) = crate::settings_ui::quick_accelerator(&saved, trigger) else { continue };
        match keys.parse::<HotKey>().map_err(|e| e.to_string()).and_then(|h| manager.register(h).map(|()| h).map_err(|e| e.to_string())) {
            Ok(hotkey) => *slot = Some(hotkey),
            Err(error) => eprintln!("The quick shortcut {keys} is unavailable: {error}"),
        }
    }
}

/// Releases shortcuts until every shortcut editor has closed.
fn suspend_shortcuts() {
    let mut state = state().lock().unwrap();
    let state = &mut *state;
    state.shortcut_editors += 1;
    let Some(manager) = state.hotkeys.as_ref() else { return };
    for hotkey in [state.hotkey.take(), state.copy_hotkey.take(), state.save_hotkey.take()].into_iter().flatten() {
        let _ = manager.unregister(hotkey);
    }
}

/// One tray per user: a second copy would fight the first over the shortcut. The lock is held
/// for the life of the process.
fn single_instance() -> Option<std::fs::File> {
    let path = settings::file().with_file_name("tray.lock");
    let _ = std::fs::create_dir_all(path.parent()?);
    let file = std::fs::File::create(path).ok()?;
    file.try_lock().ok()?;
    Some(file)
}

fn start_tray() -> Option<std::fs::File> {
    let Some(lock) = single_instance() else {
        crate::debug::mark("tray.already_running");
        return None;
    };
    {
        let mut state = state().lock().unwrap();
        state.tray = true;
        state.hotkeys = GlobalHotKeyManager::new().ok();
    }
    let saved = settings::load().hotkey.unwrap_or_else(|| DEFAULT_HOTKEY.to_owned());
    // Wayland has no global shortcuts, so there nothing can be taken.
    let global = state().lock().unwrap().hotkeys.is_some();
    // A taken saved shortcut opens Settings even though the default can stand in for it:
    // `register_shortcuts` registers the default (and says so) now, and again when Settings
    // closes without a fix.
    let taken = global && set_hotkey(&saved).is_err();
    register_shortcuts(&mut state().lock().unwrap(), settings::load());
    // First launch: the welcome window sets the shortcut; its exit (`listen`) registers it.
    if !settings::load().onboarded {
        open_shortcut_editor("--welcome");
    } else if taken {
        open_shortcut_editor("--settings");
    }
    crate::update::spawn_background_check(|release| {
        state().lock().unwrap().available_update = Some(release.clone());
        tray::refresh();
        notify(&format!(
            "Enquadre v{} is available. Choose Update available in the tray menu to download.",
            release.version
        ));
    });
    Some(lock)
}

fn capture_label() -> String {
    let accelerator = settings::load().hotkey.unwrap_or_else(|| DEFAULT_HOTKEY.to_owned());
    match hotkey_id() {
        Some(_) => format!("Capture ({})", crate::settings_ui::hotkey_label(&accelerator)),
        // On Wayland the desktop binds the key (to `Enquadre --capture`), not Enquadre.
        None => "Capture".to_owned(),
    }
}

/// The tray icon pixels: the Crop mark, square, `px` wide.
fn icon_pixels(px: u32, color_light: bool) -> crate::chrome::Sprite {
    crate::chrome::logo_colored(px, if color_light { "#e07a95" } else { "#000000" })
}

#[cfg(target_os = "linux")]
mod tray {
    //! Linux tray: a StatusNotifierItem through `ksni`, with no GTK.
    use super::*;
    use ksni::blocking::TrayMethods;

    struct Tray;

    static HANDLE: OnceLock<ksni::blocking::Handle<Tray>> = OnceLock::new();

    impl ksni::Tray for Tray {
        fn id(&self) -> String {
            "enquadre".into()
        }
        fn title(&self) -> String {
            "Enquadre".into()
        }
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            [22, 32, 48]
                .into_iter()
                .map(|px| {
                    let sprite = icon_pixels(px, true);
                    // ARGB32 in network byte order; the sprite is premultiplied RGBA.
                    let data = sprite
                        .rgba
                        .chunks_exact(4)
                        .flat_map(|p| {
                            let a = u32::from(p[3]);
                            let un = |c: u8| if a == 0 { 0 } else { (u32::from(c) * 255 / a).min(255) as u8 };
                            [p[3], un(p[0]), un(p[1]), un(p[2])]
                        })
                        .collect();
                    ksni::Icon { width: px as i32, height: px as i32, data }
                })
                .collect()
        }
        fn activate(&mut self, _x: i32, _y: i32) {
            std::thread::spawn(|| activate(Item::Capture));
        }
        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            use ksni::menu::*;
            let saved = settings::load();
            let item = |label: String, which: Item| -> ksni::MenuItem<Self> {
                StandardItem {
                    label,
                    activate: Box::new(move |_: &mut Self| {
                        std::thread::spawn(move || activate(which));
                    }),
                    ..Default::default()
                }
                .into()
            };
            let check = |label: &str, checked: bool, which: Item| -> ksni::MenuItem<Self> {
                CheckmarkItem {
                    label: label.into(),
                    checked,
                    activate: Box::new(move |_: &mut Self| {
                        std::thread::spawn(move || activate(which));
                    }),
                    ..Default::default()
                }
                .into()
            };
            let mut entries = vec![
                item(capture_label(), Item::Capture),
                SubMenu {
                    label: "Delayed capture".into(),
                    submenu: [3, 5, 10]
                        .into_iter()
                        .map(|s| item(format!("In {s} seconds"), Item::Delay(s)))
                        .collect(),
                    ..Default::default()
                }
                .into(),
                item("Open image...".into(), Item::Open),
                item("Show last saved file".into(), Item::Reveal),
                item("Edit clipboard image".into(), Item::Paste),
                MenuItem::Separator,
                check("Snap to windows", saved.snap, Item::Snap),
                check("Magnifier", saved.magnifier, Item::Magnifier),
                check("Icon-only buttons", saved.icon_only, Item::IconOnly),
                check("Include cursor", saved.cursor, Item::Cursor),
                check("Start at login", starts_at_login(), Item::Login),
                item("Settings...".into(), Item::Settings),
            ];
            if !crate::update::install_method().is_managed() {
                entries.push(item(update_label(false), Item::Update));
            }
            entries.push(MenuItem::Separator);
            entries.push(item("Quit".into(), Item::Quit));
            entries
        }
    }

    /// Only the macOS tray has a Dock icon to hand over; see the macOS `window_child`.
    pub fn window_child(_open: bool) {}

    pub fn refresh() {
        if let Some(handle) = HANDLE.get() {
            handle.update(|_| {});
        }
    }

    pub fn run() {
        let Some(_lock) = start_tray() else {
            return;
        };
        match Tray.spawn() {
            Ok(handle) => {
                let _ = HANDLE.set(handle);
            }
            Err(error) => eprintln!("No system tray ({error}); use the shortcut to capture."),
        }
        let receiver = global_hotkey::GlobalHotKeyEvent::receiver();
        while let Ok(event) = receiver.recv() {
            on_hotkey(event);
        }
    }
}

#[cfg(target_os = "macos")]
const DOCK_ICON_NOTIFICATION: &str = "dev.micr.enquadre.dock-icon";

/// Applies the macOS Dock visibility policy on the main thread: Regular shows the Dock icon,
/// Accessory hides it while still allowing windows to activate and receive keyboard input.
#[cfg(target_os = "macos")]
pub(crate) fn apply_mac_activation_policy(show_dock: bool) {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        let policy = if show_dock {
            NSApplicationActivationPolicy::Regular
        } else {
            NSApplicationActivationPolicy::Accessory
        };
        if app.activationPolicy() != policy {
            app.setActivationPolicy(policy);
        }
    }
}

/// Broadcasts a `dock-icon` preference change across Enquadre processes on macOS so the tray
/// and any open child windows (editor, settings, welcome, save) update immediately.
#[cfg(target_os = "macos")]
pub(crate) fn notify_dock_icon_changed() {
    use objc2_core_foundation::{CFNotificationCenter, CFString};
    let Some(center) = CFNotificationCenter::darwin_notify_center() else {
        return;
    };
    let name = CFString::from_static_str(DOCK_ICON_NOTIFICATION);
    unsafe {
        center.post_notification(Some(&name), std::ptr::null(), None, true);
    }
}

/// Registers a one-time Darwin notification observer on macOS that invokes `on_change` on the
/// main queue whenever any Enquadre process toggles `dock-icon`.
#[cfg(target_os = "macos")]
pub(crate) fn observe_dock_icon_changes(on_change: fn()) {
    use objc2_core_foundation::{
        CFDictionary, CFNotificationCenter, CFNotificationName, CFNotificationSuspensionBehavior,
        CFString,
    };
    use std::ffi::c_void;
    use std::sync::Once;

    static CALLBACK: OnceLock<fn()> = OnceLock::new();
    static REGISTERED: Once = Once::new();
    let _ = CALLBACK.set(on_change);
    REGISTERED.call_once(|| {
        unsafe extern "C-unwind" fn handle(
            _center: *mut CFNotificationCenter,
            _observer: *mut c_void,
            _name: *const CFNotificationName,
            _object: *const c_void,
            _user_info: *const CFDictionary,
        ) {
            if let Some(&callback) = CALLBACK.get() {
                dispatch2::DispatchQueue::main().exec_async(callback);
            }
        }
        let Some(center) = CFNotificationCenter::darwin_notify_center() else {
            return;
        };
        let name = CFString::from_static_str(DOCK_ICON_NOTIFICATION);
        unsafe {
            center.add_observer(
                &CALLBACK as *const _ as *const c_void,
                Some(handle),
                Some(&name),
                std::ptr::null(),
                CFNotificationSuspensionBehavior::DeliverImmediately,
            );
        }
    });
}

/// Syncs a live macOS child window process's Dock icon and window minimizability with the
/// saved `dock_icon` setting. Disabling minimization (and restoring any minimized window)
/// prevents windows from being stranded when no Dock icon exists to restore them.
#[cfg(target_os = "macos")]
pub(crate) fn sync_mac_child_dock_policy() {
    use objc2_app_kit::{NSApplication, NSWindowStyleMask};
    let show = settings::load().dock_icon;
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let was_active = app.isActive();
    let windows = app.windows();
    for i in 0..windows.count() {
        let window = windows.objectAtIndex(i);
        let mask = window.styleMask();
        let updated = if show {
            if mask.0 & NSWindowStyleMask::Titled.0 != 0 {
                NSWindowStyleMask(mask.0 | NSWindowStyleMask::Miniaturizable.0)
            } else {
                mask
            }
        } else {
            if window.isMiniaturized() {
                window.deminiaturize(None);
            }
            NSWindowStyleMask(mask.0 & !NSWindowStyleMask::Miniaturizable.0)
        };
        if updated != mask {
            window.setStyleMask(updated);
        }
    }
    apply_mac_activation_policy(show);
    if was_active {
        app.activateIgnoringOtherApps(true);
    }
}

#[cfg(target_os = "macos")]
mod tray {
    //! macOS tray: a menu bar item through `tray-icon`, plus an opt-in Dock icon (hidden by
    //! default) whose click captures and whose right-click menu mirrors the tray menu.
    //! Menu and hotkey handlers run on the main thread, so the menu items (which AppKit only
    //! allows there) live in a thread-local.
    use super::*;
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
    use objc2_app_kit::{NSApplication, NSApplicationDelegate, NSMenu};
    use std::cell::{Cell, RefCell};
    use tray_icon::{
        TrayIconBuilder,
        menu::{CheckMenuItem, ContextMenu, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    };

    struct Items {
        capture: MenuItem,
        snap: CheckMenuItem,
        magnifier: CheckMenuItem,
        icon_only: CheckMenuItem,
        cursor: CheckMenuItem,
        dock_icon: CheckMenuItem,
        login: CheckMenuItem,
        update: Option<MenuItem>,
        ids: Vec<(tray_icon::menu::MenuId, Item)>,
    }

    /// Set once this process is the tray, which owns the opt-in Dock icon.
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    thread_local! {
        static ITEMS: RefCell<Option<Items>> = const { RefCell::new(None) };
        static ICON: RefCell<Option<tray_icon::TrayIcon>> = const { RefCell::new(None) };
        /// The Dock icon's menu: the tray menu's items without Quit, which the Dock adds itself.
        static DOCK_MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
        /// Number of open child processes that own an interactive window (editor, settings, welcome, save).
        static OPEN: Cell<usize> = const { Cell::new(0) };
    }

    fn sync_dock_policy() {
        let show = settings::load().dock_icon && OPEN.with(Cell::get) == 0;
        apply_mac_activation_policy(show);
    }

    define_class!(
        /// The application delegate, for the Dock icon's click and menu.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "EnquadreAppDelegate"]
        struct AppDelegate;

        unsafe impl NSObjectProtocol for AppDelegate {}

        unsafe impl NSApplicationDelegate for AppDelegate {
            /// A click on the Dock icon while running starts a capture, like a left click on
            /// the Windows tray icon.
            #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
            fn should_handle_reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
                activate(Item::Capture);
                false
            }

            #[unsafe(method_id(applicationDockMenu:))]
            fn dock_menu(&self, _app: &NSApplication) -> Option<Retained<NSMenu>> {
                DOCK_MENU.with_borrow(|menu| {
                    let menu = menu.as_ref()?;
                    // SAFETY: muda's NSMenu lives as long as `menu`, which the thread-local keeps.
                    unsafe { Retained::retain(menu.ns_menu() as *mut NSMenu) }
                })
            }
        }
    );

    /// When the opt-in Dock icon is enabled, child processes with a window (editor, settings,
    /// welcome, save) show their own Dock icon. While any is open the tray hides its own, so the
    /// Dock shows one Enquadre icon at a time. When `dock_icon` is off (the default), both the
    /// tray and its window children stay Accessory with no Dock icon.
    pub fn window_child(open: bool) {
        if !RUNNING.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        // Counted and applied together on the main queue, so changes from different listener
        // threads take effect in the order they are counted.
        dispatch2::DispatchQueue::main().exec_async(move || {
            let before = OPEN.with(Cell::get);
            OPEN.with(|count| count.set(if open { before + 1 } else { before.saturating_sub(1) }));
            sync_dock_policy();
        });
    }

    /// Menu state can only change on the main thread; reports arrive on reader threads, which
    /// hop over through GCD.
    pub fn refresh() {
        if MainThreadMarker::new().is_none() {
            dispatch2::DispatchQueue::main().exec_async(refresh);
            return;
        }
        let saved = settings::load();
        ITEMS.with_borrow(|items| {
            if let Some(items) = items {
                items.capture.set_text(capture_label());
                items.snap.set_checked(saved.snap);
                items.magnifier.set_checked(saved.magnifier);
                items.icon_only.set_checked(saved.icon_only);
                items.cursor.set_checked(saved.cursor);
                items.dock_icon.set_checked(saved.dock_icon);
                items.login.set_checked(starts_at_login());
                if let Some(update) = &items.update {
                    update.set_text(update_label(true));
                }
            }
        });
        sync_dock_policy();
    }

    pub fn run() {
        // Before `start_tray`, which may already open the welcome window.
        RUNNING.store(true, std::sync::atomic::Ordering::SeqCst);
        let Some(_lock) = start_tray() else {
            return;
        };
        let mtm = MainThreadMarker::new().expect("the tray runs on the main thread");
        let app = NSApplication::sharedApplication(mtm);
        // Any window child opened by `start_tray` has already queued its `OPEN` increment on the
        // main queue, which runs once the run loop starts, right after this.
        sync_dock_policy();
        observe_dock_icon_changes(refresh);
        // NSApplication holds its delegate weakly; this one lives as long as the process.
        let delegate: Retained<AppDelegate> = unsafe { msg_send![AppDelegate::alloc(mtm), init] };
        app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        std::mem::forget(delegate);

        let menu = Menu::new();
        let capture = MenuItem::new(capture_label(), true, None);
        let open = MenuItem::new("Open Image…", true, None);
        let reveal = MenuItem::new(if cfg!(target_os = "macos") { "Show Last Saved File in Finder" } else { "Show Last Saved File" }, true, None);
        let paste = MenuItem::new("Edit Clipboard Image", true, None);
        let delays: Vec<MenuItem> = [3, 5, 10]
            .into_iter()
            .map(|s| MenuItem::new(format!("In {s} Seconds"), true, None))
            .collect();
        let delayed = tray_icon::menu::Submenu::with_items(
            "Delayed Capture",
            true,
            &delays.iter().map(|i| i as &dyn tray_icon::menu::IsMenuItem).collect::<Vec<_>>(),
        )
        .expect("submenu");
        let saved = settings::load();
        let cursor = CheckMenuItem::new("Include Cursor", true, saved.cursor, None);
        let snap = CheckMenuItem::new("Snap to windows", true, saved.snap, None);
        let magnifier = CheckMenuItem::new("Magnifier", true, saved.magnifier, None);
        let icon_only = CheckMenuItem::new("Icon-Only Buttons", true, saved.icon_only, None);
        let dock_icon = CheckMenuItem::new("Show Dock icon", true, saved.dock_icon, None);
        let login = CheckMenuItem::new("Start at Login", true, starts_at_login(), None);
        let settings_file = MenuItem::new("Settings…", true, None);
        let update = (!crate::update::install_method().is_managed())
            .then(|| MenuItem::new(update_label(true), true, None));
        let quit = MenuItem::new("Quit Enquadre", true, None);
        let _ = menu.append_items(&[
            &capture,
            &delayed,
            &open,
            &reveal,
            &paste,
            &PredefinedMenuItem::separator(),
            &snap,
            &magnifier,
            &icon_only,
            &cursor,
            &dock_icon,
            &login,
            &settings_file,
        ]);
        if let Some(ref update_item) = update {
            let _ = menu.append_items(&[update_item as &dyn tray_icon::menu::IsMenuItem]);
        }
        let _ = menu.append_items(&[&PredefinedMenuItem::separator(), &quit]);
        // The same items in the Dock menu (muda keeps one NSMenuItem per menu, all reporting
        // the same id), without the separator and Quit at the end.
        let dock = Menu::new();
        let _ = dock.append_items(&[
            &capture,
            &delayed,
            &open,
            &reveal,
            &paste,
            &PredefinedMenuItem::separator(),
            &snap,
            &magnifier,
            &icon_only,
            &cursor,
            &dock_icon,
            &login,
            &settings_file,
        ]);
        if let Some(ref update_item) = update {
            let _ = dock.append_items(&[update_item as &dyn tray_icon::menu::IsMenuItem]);
        }
        DOCK_MENU.set(Some(dock));
        let mut ids = vec![
            (capture.id().clone(), Item::Capture),
            (open.id().clone(), Item::Open),
            (reveal.id().clone(), Item::Reveal),
            (paste.id().clone(), Item::Paste),
            (snap.id().clone(), Item::Snap),
            (cursor.id().clone(), Item::Cursor),
            (delays[0].id().clone(), Item::Delay(3)),
            (delays[1].id().clone(), Item::Delay(5)),
            (delays[2].id().clone(), Item::Delay(10)),
            (magnifier.id().clone(), Item::Magnifier),
            (icon_only.id().clone(), Item::IconOnly),
            (dock_icon.id().clone(), Item::DockIcon),
            (login.id().clone(), Item::Login),
            (settings_file.id().clone(), Item::Settings),
            (quit.id().clone(), Item::Quit),
        ];
        if let Some(ref update_item) = update {
            ids.push((update_item.id().clone(), Item::Update));
        }
        ITEMS.set(Some(Items { capture, snap, magnifier, icon_only, cursor, dock_icon, login, update, ids }));

        // A template image: macOS tints it to match the menu bar.
        let sprite = icon_pixels(44, false);
        let icon = tray_icon::Icon::from_rgba(sprite.rgba, sprite.width, sprite.height).ok();
        let tray = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("Enquadre");
        let tray = match icon {
            Some(icon) => tray.with_icon_templated(icon),
            None => tray,
        };
        ICON.set(tray.build().ok());

        MenuEvent::set_event_handler(Some(std::sync::Arc::new(|event: MenuEvent| {
            let which = ITEMS.with_borrow(|items| {
                items
                    .as_ref()
                    .and_then(|items| items.ids.iter().find(|(id, _)| *id == event.id).map(|(_, w)| *w))
            });
            if let Some(which) = which {
                activate(which);
            }
        })));
        global_hotkey::GlobalHotKeyEvent::set_event_handler(Some(on_hotkey));
        crate::mac_overlay::prewarm(mtm);
        app.run();
    }
}

#[cfg(target_os = "linux")]
mod platform {
    /// The pointer on X11; Wayland doesn't share it, so captures there use the first monitor.
    pub fn cursor() -> Option<(i32, i32)> {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::ConnectionExt;
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let reply = conn.query_pointer(root).ok()?.reply().ok()?;
        Some((reply.root_x.into(), reply.root_y.into()))
    }

}

#[cfg(target_os = "macos")]
mod platform {
    use objc2_app_kit::{NSEvent, NSScreen};
    use objc2::MainThreadMarker;

    pub fn notify(message: &str) {
        use block2::RcBlock;
        use objc2::runtime::Bool;
        use objc2_foundation::{NSBundle, NSError, NSString, NSUUID, ns_string};
        use objc2_user_notifications::{
            UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest, UNUserNotificationCenter,
        };

        // UserNotifications requires an app bundle. A standalone executable reports to stderr.
        if NSBundle::mainBundle().bundleIdentifier().is_none() {
            return;
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(ns_string!("Enquadre"));
        content.setBody(&NSString::from_str(message));
        let id = NSUUID::UUID().UUIDString();
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&id, &content, None);
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let (sent, delivered) = std::sync::mpsc::channel();
        // Provisional delivery goes to Notification Center quietly until the user chooses banners.
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Provisional,
            &RcBlock::new(move |granted: Bool, _: *mut NSError| {
                if !granted.as_bool() {
                    let _ = sent.send(());
                    return;
                }
                let sent = sent.clone();
                UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(
                    &request,
                    Some(&RcBlock::new(move |_: *mut NSError| { let _ = sent.send(()); })),
                );
            }),
        );
        // A standalone capture exits when its worker returns. Give the notification daemon a
        // chance to accept the request before that happens, without blocking AppKit's main loop.
        if MainThreadMarker::new().is_none() {
            let _ = delivered.recv_timeout(std::time::Duration::from_secs(2));
        }
    }

    /// Visible windows of other processes, front to back, as (x, y, width, height) in points
    /// with a top-left origin. One window-list call: `xcap`'s windows look the whole list up
    /// again for every property, which took about 100 ms per capture.
    pub fn windows() -> Vec<(i32, i32, i32, i32)> {
        use objc2::runtime::AnyObject;
        use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption};
        use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, ns_string};
        let options = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
        let Some(list) = CGWindowListCopyWindowInfo(options, 0) else {
            return Vec::new();
        };
        // CFArray and CFDictionary are toll-free bridged to their Foundation counterparts.
        let list: &NSArray<NSDictionary<NSString, AnyObject>> =
            unsafe { &*(objc2_core_foundation::CFRetained::as_ptr(&list).as_ptr() as *const _) };
        let number = |d: &NSDictionary<NSString, AnyObject>, key: &NSString| {
            d.objectForKey(key).and_then(|v| v.downcast::<NSNumber>().ok()).map(|n| n.doubleValue())
        };
        let own = f64::from(std::process::id());
        list.iter()
            .filter_map(|w| {
                // Windows hidden from capture (sharing state 0) and the menu bar's status
                // indicator are not what the pointer is over.
                if number(&w, ns_string!("kCGWindowOwnerPID"))? == own
                    || number(&w, ns_string!("kCGWindowSharingState"))? == 0.
                    || number(&w, ns_string!("kCGWindowAlpha")).unwrap_or(1.) == 0.
                {
                    return None;
                }
                let name = w.objectForKey(ns_string!("kCGWindowName")).and_then(|v| v.downcast::<NSString>().ok());
                if name.is_some_and(|n| n.to_string() == "StatusIndicator") {
                    return None;
                }
                let bounds = w.objectForKey(ns_string!("kCGWindowBounds"))?.downcast::<NSDictionary>().ok()?;
                let bounds: &NSDictionary<NSString, AnyObject> = unsafe { &*(&*bounds as *const NSDictionary as *const _) };
                Some((
                    number(bounds, ns_string!("X"))? as i32,
                    number(bounds, ns_string!("Y"))? as i32,
                    number(bounds, ns_string!("Width"))? as i32,
                    number(bounds, ns_string!("Height"))? as i32,
                ))
            })
            .collect()
    }

    /// Native screen origins are global; GPUI's Mac display bounds are screen-local.
    pub fn screen_geometry(anchor: (i32, i32)) -> Option<(gpui::Bounds<gpui::Pixels>, f32)> {
        use gpui::{Bounds, point, px, size};
        let screens = NSScreen::screens(MainThreadMarker::new()?);
        let height = screens.firstObject()?.frame().size.height;
        let bounds = |screen: &NSScreen| {
            let frame = screen.frame();
            Bounds::new(
                point(px(frame.origin.x as f32), px((height - frame.origin.y - frame.size.height) as f32)),
                size(px(frame.size.width as f32), px(frame.size.height as f32)),
            )
        };
        let geometry = |screen: &NSScreen| (bounds(screen), screen.backingScaleFactor() as f32);
        screens.iter().map(|s| geometry(&s))
            .find(|(b, _)| b.contains(&point(px(anchor.0 as f32), px(anchor.1 as f32))))
            .or_else(|| screens.firstObject().map(|s| geometry(&s)))
    }

    /// The pointer in points with a top-left origin, matching `xcap`'s monitor coordinates
    /// (AppKit measures from the bottom-left of the primary screen).
    pub fn cursor() -> Option<(i32, i32)> {
        let location = NSEvent::mouseLocation();
        let mtm = MainThreadMarker::new()?;
        let height = NSScreen::screens(mtm).firstObject()?.frame().size.height;
        Some((location.x as i32, (height - location.y) as i32))
    }
}

// ---- GPUI processes ---------------------------------------------------------------------------------

/// Tracks standalone editor clipboard writes and off-UI-thread after-capture workers so a slow
/// command cannot overwrite a newer copy or OCR result, and app quit waits for in-flight workers
/// instead of killing an upload or leaking its temporary PNG.
struct StandaloneAfter {
    generation: AtomicU64,
    workers: Mutex<Vec<StandaloneAfterWorker>>,
}

struct StandaloneAfterWorker {
    generation: u64,
    handle: std::thread::JoinHandle<()>,
    /// Printed link awaiting clipboard delivery by either the live task or quit hook.
    pending_link: Arc<Mutex<Option<String>>>,
}

impl StandaloneAfter {
    const fn new() -> Self {
        Self { generation: AtomicU64::new(0), workers: Mutex::new(Vec::new()) }
    }

    fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn is_current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::Relaxed) == generation
    }

    /// Runs `run` with `command` on a worker thread. Any printed link is stored in the returned
    /// slot and signaled on `done_rx`; failures go to `on_error` on the worker thread.
    fn spawn(
        &self,
        command: String,
        generation: Option<u64>,
        run: impl FnOnce(&str) -> Result<Option<String>, String> + Send + 'static,
        on_error: impl FnOnce(String) + Send + 'static,
    ) -> (u64, Arc<Mutex<Option<String>>>, async_channel::Receiver<()>) {
        let generation = generation.unwrap_or_else(|| self.next_generation());
        let pending_link: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let worker_link = Arc::clone(&pending_link);
        let (done_tx, done_rx) = async_channel::bounded::<()>(1);
        let handle = std::thread::spawn(move || match run(&command) {
            Ok(Some(link)) => {
                *worker_link.lock().unwrap() = Some(link);
                let _ = done_tx.try_send(());
            }
            Ok(None) => {}
            Err(error) => on_error(error),
        });
        let mut workers = self.workers.lock().unwrap();
        workers.retain(|worker| !worker.handle.is_finished());
        workers.push(StandaloneAfterWorker {
            generation,
            handle,
            pending_link: Arc::clone(&pending_link),
        });
        (generation, pending_link, done_rx)
    }

    /// Claims the link from `pending_link` only if `generation` is still the latest clipboard write.
    fn take_if_current(&self, generation: u64, pending_link: &Mutex<Option<String>>) -> Option<String> {
        let link = pending_link.lock().unwrap().take()?;
        self.is_current(generation).then_some(link)
    }

    /// Joins all tracked workers and returns the newest undelivered link if still current.
    fn finish_all(&self) -> Option<String> {
        let workers = std::mem::take(&mut *self.workers.lock().unwrap());
        let mut latest: Option<(u64, String)> = None;
        for worker in workers {
            let _ = worker.handle.join();
            if let Some(link) = worker.pending_link.lock().unwrap().take()
                && latest.as_ref().is_none_or(|(latest_gen, _)| worker.generation > *latest_gen)
            {
                latest = Some((worker.generation, link));
            }
        }
        latest.and_then(|(generation, link)| self.is_current(generation).then_some(link))
    }
}

static STANDALONE_AFTER: StandaloneAfter = StandaloneAfter::new();

/// `--hold-clipboard` (Linux): reads UTF-8 text from stdin, publishes it once (Wayland
/// data-control, falling back to X11, both independent of window focus), signals readiness on
/// stdout after ownership is established, and serves that same selection until another app
/// replaces it.
#[cfg(target_os = "linux")]
fn run_hold_clipboard() {
    use std::io::Read;

    let mut text = String::new();
    if std::io::stdin().read_to_string(&mut text).is_err() || text.is_empty() {
        return;
    }
    if hold_wayland_clipboard(text.as_bytes()) {
        return;
    }
    hold_x11_clipboard(text.as_bytes());
}

#[cfg(target_os = "linux")]
fn encode_latin1(text: &[u8]) -> Option<Vec<u8>> {
    // Per ICCCM 2.7.1, STRING is ISO Latin-1 printable characters plus TAB and NEWLINE.
    std::str::from_utf8(text)
        .ok()?
        .chars()
        .map(|ch| {
            matches!(ch, '\t' | '\n' | ' '..='~' | '\u{00A0}'..='\u{00FF}').then_some(ch as u8)
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn hold_wayland_clipboard(text: &[u8]) -> bool {
    use std::io::Write;
    use wayland_client::protocol::wl_registry::{self, WlRegistry};
    use wayland_client::protocol::wl_seat::WlSeat;
    use wayland_client::{Connection, Dispatch, QueueHandle, event_created_child};
    use wayland_protocols::ext::data_control::v1::client::{
        ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
        ext_data_control_manager_v1::ExtDataControlManagerV1,
        ext_data_control_offer_v1::ExtDataControlOfferV1,
        ext_data_control_source_v1::{self, ExtDataControlSourceV1},
    };
    use wayland_protocols_wlr::data_control::v1::client::{
        zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
        zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
        zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
        zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
    };

    const UTF8_MIME_TYPES: &[&str] = &[
        "text/plain;charset=utf-8",
        "text/plain",
        "UTF8_STRING",
        "TEXT",
    ];
    const F_SETFL: c_int = 4;
    const SYNC_WRITE_LIMIT: usize = 32 * 1024;

    struct WaylandHold {
        text: Arc<[u8]>,
        latin1: Option<Arc<[u8]>>,
        seats: Vec<WlSeat>,
        ext_manager: Option<ExtDataControlManagerV1>,
        wlr_manager: Option<ZwlrDataControlManagerV1>,
        active: Vec<bool>,
    }

    fn send_to_fd(text: &Arc<[u8]>, fd: std::os::fd::OwnedFd) {
        let write_pipe = |data: &[u8], fd: std::os::fd::OwnedFd| {
            // Clear O_NONBLOCK so write_all completes on non-blocking compositor pipes.
            unsafe { fcntl(fd.as_raw_fd(), F_SETFL, 0) };
            let mut file = std::fs::File::from(fd);
            let _ = file.write_all(data);
        };
        if text.len() <= SYNC_WRITE_LIMIT {
            write_pipe(text, fd);
        } else {
            let data = Arc::clone(text);
            std::thread::spawn(move || write_pipe(&data, fd));
        }
    }

    impl Dispatch<WlRegistry, ()> for WaylandHold {
        fn event(
            state: &mut Self,
            registry: &WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global { name, interface, .. } = event {
                match interface.as_str() {
                    "wl_seat" => state.seats.push(registry.bind::<WlSeat, _, _>(name, 1, qh, ())),
                    "ext_data_control_manager_v1" if state.ext_manager.is_none() => {
                        state.ext_manager =
                            Some(registry.bind::<ExtDataControlManagerV1, _, _>(name, 1, qh, ()));
                    }
                    "zwlr_data_control_manager_v1" if state.wlr_manager.is_none() => {
                        state.wlr_manager =
                            Some(registry.bind::<ZwlrDataControlManagerV1, _, _>(name, 1, qh, ()));
                    }
                    _ => {}
                }
            }
        }
    }

    impl Dispatch<WlSeat, ()> for WaylandHold {
        fn event(
            _: &mut Self,
            _: &WlSeat,
            _: <WlSeat as wayland_client::Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ExtDataControlManagerV1, ()> for WaylandHold {
        fn event(
            _: &mut Self,
            _: &ExtDataControlManagerV1,
            _: <ExtDataControlManagerV1 as wayland_client::Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ZwlrDataControlManagerV1, ()> for WaylandHold {
        fn event(
            _: &mut Self,
            _: &ZwlrDataControlManagerV1,
            _: <ZwlrDataControlManagerV1 as wayland_client::Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ExtDataControlOfferV1, ()> for WaylandHold {
        fn event(
            _: &mut Self,
            _: &ExtDataControlOfferV1,
            _: <ExtDataControlOfferV1 as wayland_client::Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ZwlrDataControlOfferV1, ()> for WaylandHold {
        fn event(
            _: &mut Self,
            _: &ZwlrDataControlOfferV1,
            _: <ZwlrDataControlOfferV1 as wayland_client::Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ExtDataControlDeviceV1, usize> for WaylandHold {
        fn event(
            state: &mut Self,
            proxy: &ExtDataControlDeviceV1,
            event: ext_data_control_device_v1::Event,
            index: &usize,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                ext_data_control_device_v1::Event::DataOffer { id } => id.destroy(),
                ext_data_control_device_v1::Event::Finished => {
                    if let Some(slot) = state.active.get_mut(*index) {
                        *slot = false;
                    }
                    proxy.destroy();
                }
                _ => {}
            }
        }

        event_created_child!(WaylandHold, ExtDataControlDeviceV1, [
            ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
        ]);
    }

    impl Dispatch<ZwlrDataControlDeviceV1, usize> for WaylandHold {
        fn event(
            state: &mut Self,
            proxy: &ZwlrDataControlDeviceV1,
            event: zwlr_data_control_device_v1::Event,
            index: &usize,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                zwlr_data_control_device_v1::Event::DataOffer { id } => id.destroy(),
                zwlr_data_control_device_v1::Event::Finished => {
                    if let Some(slot) = state.active.get_mut(*index) {
                        *slot = false;
                    }
                    proxy.destroy();
                }
                _ => {}
            }
        }

        event_created_child!(WaylandHold, ZwlrDataControlDeviceV1, [
            zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
        ]);
    }

    impl Dispatch<ExtDataControlSourceV1, usize> for WaylandHold {
        fn event(
            state: &mut Self,
            proxy: &ExtDataControlSourceV1,
            event: ext_data_control_source_v1::Event,
            index: &usize,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                ext_data_control_source_v1::Event::Send { mime_type, fd } => {
                    if mime_type == "STRING" {
                        if let Some(latin1) = &state.latin1 {
                            send_to_fd(latin1, fd);
                        }
                    } else if UTF8_MIME_TYPES.contains(&mime_type.as_str()) {
                        send_to_fd(&state.text, fd);
                    }
                }
                ext_data_control_source_v1::Event::Cancelled => {
                    if let Some(slot) = state.active.get_mut(*index) {
                        *slot = false;
                    }
                    proxy.destroy();
                }
                _ => {}
            }
        }
    }

    impl Dispatch<ZwlrDataControlSourceV1, usize> for WaylandHold {
        fn event(
            state: &mut Self,
            proxy: &ZwlrDataControlSourceV1,
            event: zwlr_data_control_source_v1::Event,
            index: &usize,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                zwlr_data_control_source_v1::Event::Send { mime_type, fd } => {
                    if mime_type == "STRING" {
                        if let Some(latin1) = &state.latin1 {
                            send_to_fd(latin1, fd);
                        }
                    } else if UTF8_MIME_TYPES.contains(&mime_type.as_str()) {
                        send_to_fd(&state.text, fd);
                    }
                }
                zwlr_data_control_source_v1::Event::Cancelled => {
                    if let Some(slot) = state.active.get_mut(*index) {
                        *slot = false;
                    }
                    proxy.destroy();
                }
                _ => {}
            }
        }
    }

    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return false;
    }
    let Ok(conn) = Connection::connect_to_env() else {
        return false;
    };
    let mut queue = conn.new_event_queue::<WaylandHold>();
    let qh = queue.handle();
    let _registry = conn.display().get_registry(&qh, ());
    let mut state = WaylandHold {
        text: Arc::from(text),
        latin1: encode_latin1(text).map(Arc::from),
        seats: Vec::new(),
        ext_manager: None,
        wlr_manager: None,
        active: Vec::new(),
    };
    if queue.roundtrip(&mut state).is_err() || state.seats.is_empty() {
        return false;
    }

    let _ext_handles;
    let _wlr_handles;
    if let Some(manager) = state.ext_manager.clone() {
        let mut handles = Vec::with_capacity(state.seats.len());
        for (index, seat) in state.seats.iter().enumerate() {
            let device = manager.get_data_device(seat, &qh, index);
            let source = manager.create_data_source(&qh, index);
            for mime in UTF8_MIME_TYPES {
                source.offer((*mime).to_owned());
            }
            if state.latin1.is_some() {
                source.offer("STRING".to_owned());
            }
            device.set_selection(Some(&source));
            state.active.push(true);
            handles.push((device, source));
        }
        _ext_handles = Some(handles);
        _wlr_handles = None;
    } else if let Some(manager) = state.wlr_manager.clone() {
        let mut handles = Vec::with_capacity(state.seats.len());
        for (index, seat) in state.seats.iter().enumerate() {
            let device = manager.get_data_device(seat, &qh, index);
            let source = manager.create_data_source(&qh, index);
            for mime in UTF8_MIME_TYPES {
                source.offer((*mime).to_owned());
            }
            if state.latin1.is_some() {
                source.offer("STRING".to_owned());
            }
            device.set_selection(Some(&source));
            state.active.push(true);
            handles.push((device, source));
        }
        _ext_handles = None;
        _wlr_handles = Some(handles);
    } else {
        return false;
    }

    // Round-trip so the compositor processes set_selection before acknowledging readiness.
    if queue.roundtrip(&mut state).is_err() {
        return false;
    }

    let _ = std::io::stdout().write_all(b"1");
    let _ = std::io::stdout().flush();

    while state.active.iter().any(|&active| active) {
        if queue.blocking_dispatch(&mut state).is_err() {
            break;
        }
    }
    true
}

#[cfg(target_os = "linux")]
fn hold_x11_clipboard(text: &[u8]) -> bool {
    use std::io::Write;
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{
        AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
        SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, WindowClass,
    };
    use x11rb::wrapper::ConnectionExt as _;

    let Ok((conn, screen_num)) = x11rb::connect(None) else {
        return false;
    };
    let Some(screen) = conn.setup().roots.get(screen_num) else {
        return false;
    };
    let intern = |name: &[u8]| -> Option<u32> {
        conn.intern_atom(false, name).ok()?.reply().ok().map(|r| r.atom)
    };
    let (
        Some(clipboard),
        Some(targets_atom),
        Some(utf8_string),
        Some(utf8_mime),
        Some(utf8_mime_upper),
        Some(text_plain),
        Some(text_atom),
    ) = (
        intern(b"CLIPBOARD"),
        intern(b"TARGETS"),
        intern(b"UTF8_STRING"),
        intern(b"text/plain;charset=utf-8"),
        intern(b"text/plain;charset=UTF-8"),
        intern(b"text/plain"),
        intern(b"TEXT"),
    ) else {
        return false;
    };
    let string_atom: u32 = AtomEnum::STRING.into();
    let Ok(win) = conn.generate_id() else {
        return false;
    };
    if conn
        .create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            win,
            screen.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new(),
        )
        .is_err()
    {
        return false;
    }
    if conn.set_selection_owner(win, clipboard, x11rb::CURRENT_TIME).is_err() {
        return false;
    }
    let owner = conn
        .get_selection_owner(clipboard)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .map(|reply| reply.owner);
    if owner != Some(win) {
        return false;
    }

    let _ = std::io::stdout().write_all(b"1");
    let _ = std::io::stdout().flush();

    let latin1 = encode_latin1(text);
    let utf8_targets = [utf8_string, utf8_mime, utf8_mime_upper, text_plain];
    let mut advertised = vec![targets_atom, utf8_string, utf8_mime, utf8_mime_upper, text_plain, text_atom];
    if latin1.is_some() {
        advertised.push(string_atom);
    }

    while let Ok(event) = conn.wait_for_event() {
        match event {
            Event::SelectionClear(clear) if clear.selection == clipboard => break,
            Event::DestroyNotify(destroy) if destroy.window == win => break,
            Event::SelectionRequest(req) if req.selection == clipboard => {
                // Per ICCCM 2.2, an obsolete requestor may pass property = NONE; use target.
                let dest = if req.property == x11rb::NONE { req.target } else { req.property };
                let ok = if req.target == targets_atom {
                    conn.change_property32(
                        PropMode::REPLACE,
                        req.requestor,
                        dest,
                        AtomEnum::ATOM,
                        &advertised,
                    )
                    .is_ok()
                } else if utf8_targets.contains(&req.target) {
                    conn.change_property8(
                        PropMode::REPLACE,
                        req.requestor,
                        dest,
                        req.target,
                        text,
                    )
                    .is_ok()
                } else if req.target == text_atom {
                    // Per ICCCM, TEXT replies carry the concrete encoding atom as the property type.
                    conn.change_property8(
                        PropMode::REPLACE,
                        req.requestor,
                        dest,
                        utf8_string,
                        text,
                    )
                    .is_ok()
                } else if req.target == string_atom {
                    latin1.as_deref().is_some_and(|bytes| {
                        conn.change_property8(
                            PropMode::REPLACE,
                            req.requestor,
                            dest,
                            string_atom,
                            bytes,
                        )
                        .is_ok()
                    })
                } else {
                    false
                };
                let notify = SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT,
                    sequence: req.sequence,
                    time: req.time,
                    requestor: req.requestor,
                    selection: req.selection,
                    target: req.target,
                    property: if ok { dest } else { x11rb::NONE },
                };
                let _ = conn.send_event(false, req.requestor, EventMask::NO_EVENT, notify);
                let _ = conn.flush();
            }
            _ => {}
        }
    }
    true
}

/// Spawns a detached `--hold-clipboard` helper on Linux so an after-capture link is published
/// even after the standalone editor loses focus or closes, without keeping the GPUI process alive.
#[cfg(target_os = "linux")]
fn hold_clipboard_text(text: &str) -> bool {
    use std::io::{Read, Write};

    static HOLDERS: Mutex<Vec<Child>> = Mutex::new(Vec::new());

    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let span = crate::debug::span("linux.hold_clipboard_spawn");
    let Ok(mut child) = Command::new(exe)
        .arg("--hold-clipboard")
        .env_remove(REPORT_FD_ENV)
        .env_remove("ENQUADRE_CAPTURE_DELAY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        span.finish_with(|| "spawn_failed".into());
        return false;
    };
    let wrote = child
        .stdin
        .take()
        .is_some_and(|mut stdin| stdin.write_all(text.as_bytes()).is_ok());
    if !wrote {
        let _ = child.kill();
        let _ = child.wait();
        span.finish_with(|| "write_failed".into());
        return false;
    }
    let ready = child
        .stdout
        .take()
        .is_some_and(|mut stdout| stdout.read_exact(&mut [0u8; 1]).is_ok());
    if !ready {
        let _ = child.wait();
        span.finish_with(|| "handshake_failed".into());
        return false;
    }
    span.finish_with(|| format!("ok len={}", text.len()));
    let mut holders = HOLDERS.lock().unwrap();
    holders.retain_mut(|holder| matches!(holder.try_wait(), Ok(None)));
    holders.push(child);
    true
}

/// Publishes an after-capture link from a standalone editor. On Linux, GPUI's Wayland clipboard
/// ignores writes once the editor loses focus or closes and any in-process selection dies on exit,
/// so a detached helper owns the selection via Wayland data-control or X11 until another app
/// replaces it (falling back to GPUI's clipboard if neither is available). On macOS, GPUI writes
/// to `NSPasteboard`, which requires no focus and persists after exit.
fn deliver_standalone_link(link: String, cx: &mut gpui::App) {
    #[cfg(target_os = "linux")]
    if hold_clipboard_text(&link) {
        return;
    }
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(link));
}

/// Runs the after-capture command off the UI thread for a standalone editor and publishes any
/// link it prints to the clipboard. Copy passes the generation it already claimed; Save passes
/// `None` so it claims a generation only when a command is configured.
fn standalone_after_capture(
    cx: &mut gpui::App,
    generation: Option<u64>,
    run: impl FnOnce(&str) -> Result<Option<String>, String> + Send + 'static,
) {
    let Some(command) = crate::after::command() else {
        return;
    };
    let (generation, pending_link, done_rx) = STANDALONE_AFTER.spawn(command, generation, run, |error| {
        notify(&crate::after::failure_message(&error));
    });
    cx.spawn(async move |cx| {
        if done_rx.recv().await.is_err() {
            return;
        }
        let _ = cx.update(|cx| {
            if let Some(link) = STANDALONE_AFTER.take_if_current(generation, &pending_link) {
                deliver_standalone_link(link, cx);
            }
        });
    })
    .detach();
}

/// Editor hooks for macOS and Linux. Copies go to the tray when it started this process (so
/// they outlive it); otherwise to GPUI's clipboard with the after-capture command run here.
/// Saving asks with the platform dialog.
fn hooks() -> editor_ui::Hooks {
    editor_ui::Hooks {
        output: Rc::new(|image, output, _, cx| match output {
            editor_ui::Output::Copy => copy_from_child(Clip::Image(image), cx),
            editor_ui::Output::Save { format, ask: true } => {
                save_with_dialog(image, format, cx, |saved, cx| {
                    if let Some(path) = saved
                        && !reports_to_tray()
                    {
                        let _ = cx.update(|cx| {
                            standalone_after_capture(cx, None, move |command| {
                                crate::after::run(command, &path)
                            });
                        });
                    }
                });
                true
            }
            editor_ui::Output::Save { format, ask: false } => match save_to_folder(&image, format) {
                Ok(path) => {
                    if reports_to_tray() {
                        report(Report::Saved(path.to_string_lossy().into_owned()));
                    } else {
                        standalone_after_capture(cx, None, move |command| {
                            crate::after::run(command, &path)
                        });
                    }
                    true
                }
                Err(error) => {
                    notify(&format!("Could not save the image. {error}"));
                    false
                }
            },
        }),
        // Unix clipboard failures are announced by the tray (or by `deliver_copy`) themselves.
        copy_text: Rc::new(|text, cx| copy_from_child(Clip::Text(text), cx)),
        paste: Rc::new(|cx| {
            let item = cx.read_from_clipboard()?;
            item.entries().iter().find_map(|entry| match entry {
                gpui::ClipboardEntry::Image(image) => image::load_from_memory(&image.bytes).ok().map(image::DynamicImage::into_rgba8),
                _ => None,
            })
        }),
        store_prefs: Rc::new(|line| {
            let _ = settings::update(|saved| saved.editor = Some(line));
        }),
        prefs: settings::load().editor,
    }
}

/// A GPUI process's copy: to the tray when it started this process (so the copy outlives it),
/// else to GPUI's clipboard and, for images, running the after-capture command off the UI thread.
fn copy_from_child(clip: Clip, cx: &mut gpui::App) -> bool {
    if reports_to_tray() {
        copy_and_hold(clip);
        return true;
    }
    let (item, image) = match clip {
        Clip::Text(text) => (gpui::ClipboardItem::new_string(text), None),
        Clip::Image(image) => {
            let mut png = Vec::new();
            if crate::render::write_png(&image, &mut png).is_err() {
                return false;
            }
            let item = gpui::ClipboardItem::new_image(&gpui::Image::from_bytes(gpui::ImageFormat::Png, png));
            (item, Some(image))
        }
    };
    let generation = STANDALONE_AFTER.next_generation();
    cx.write_to_clipboard(item);
    if let Some(image) = image {
        standalone_after_capture(cx, Some(generation), move |command| {
            crate::after::run_on_image(command, &image)
        });
    }
    true
}

/// Asks where to save (a timestamped name in the last folder), saves, then calls `done` with
/// whether it worked.
fn save_with_dialog(
    image: RgbaImage,
    format: Format,
    cx: &mut gpui::App,
    done: impl FnOnce(Option<PathBuf>, &mut gpui::AsyncApp) + 'static,
) {
    let folder = settings::load().save_folder();
    let now = chrono_name();
    let name = format!("Enquadre {now}.{}", format.extension());
    let answer = cx.prompt_for_new_path(&folder, Some(&name));
    cx.spawn(async move |cx| {
        let saved = match answer.await {
            Ok(Ok(Some(path))) => match render::save(&image, &path, format, settings::load().quality) {
                Ok(()) => {
                    settings::saved(&path);
                    if reports_to_tray() {
                        report(Report::Saved(path.to_string_lossy().into_owned()));
                    }
                    Some(path)
                }
                Err(error) => {
                    eprintln!("Could not save {}: {error}", path.display());
                    None
                }
            },
            _ => None,
        };
        done(saved, cx);
    })
    .detach();
}

/// Local time as "2026-11-27 13.42.15", from `date` to avoid a time-zone dependency.
fn chrono_name() -> String {
    Command::new("date")
        .arg("+%Y-%m-%d %H.%M.%S")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "capture".to_owned())
}

/// Opens an editor window near `anchor` (screen coordinates) and quits when it closes.
fn open_editor_window(
    image: RgbaImage, name: String, anchor: (i32, i32), cx: &mut gpui::App,
    prepared: Option<gpui::WindowHandle<editor_ui::EditorView>>,
) {
    crate::trace("editor-window-start");
    #[cfg(target_os = "linux")]
    let display = if prepared.is_some() {
        // X11 coordinates belong to the DISPLAY connection's root. Other X screen
        // roots also start at (0, 0), so an anchor cannot distinguish them.
        cx.primary_display()
    } else {
        cx.displays().into_iter()
            .find(|d| d.bounds().contains(&point(px(anchor.0 as f32), px(anchor.1 as f32))))
            .or_else(|| cx.primary_display())
    };
    #[cfg(target_os = "linux")]
    let area = display.as_ref().map(|d| d.bounds());
    #[cfg(target_os = "linux")]
    let scale = 1.;
    #[cfg(target_os = "macos")]
    let (area, scale) = platform::screen_geometry(anchor)
        .map_or((None, 1.), |(bounds, scale)| (Some(bounds), scale));
    let (w, h) = editor_ui::preferred_size(image.dimensions(), scale);
    let (w, h) = area.map_or((w, h), |a| (w.min(f32::from(a.size.width) * 0.9), h.min(f32::from(a.size.height) * 0.9)));
    let bounds = match area {
        Some(a) => Bounds::centered_at(a.center(), size(px(w), px(h))),
        None => Bounds::new(point(px(80.), px(80.)), size(px(w), px(h))),
    };
    let (img_w, img_h) = image.dimensions();
    #[cfg(target_os = "macos")]
    cx.spawn(async move |cx| {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use objc2_app_kit::{NSScreen, NSView, NSWindowAnimationBehavior};
        use objc2_foundation::{NSPoint, NSSize};
        let open_span = crate::debug::span("unix.open_editor");
        let prepared = prepared.expect("prepared Mac editor");
        let opened = (|| -> gpui::Result<()> {
            let native = prepared.update(cx, |_, window, _| {
                let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).expect("native editor window").as_raw() else {
                    unreachable!("macOS editor uses an AppKit window")
                };
                let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
                view.window().expect("editor view belongs to its window")
            })?;
            // AppKit can synchronously call GPUI's resize/move handlers. Keep native
            // geometry changes outside the App borrow so those handlers can update it.
            native.setAnimationBehavior(NSWindowAnimationBehavior::None);
            if let Some(minimum) = editor_ui::window_options(bounds).window_min_size {
                native.setContentMinSize(NSSize::new(f64::from(f32::from(minimum.width)), f64::from(f32::from(minimum.height))));
            }
            let mtm = objc2::MainThreadMarker::new().unwrap();
            let primary = NSScreen::screens(mtm).firstObject().unwrap().frame().size.height;
            native.setContentSize(NSSize::new(f64::from(w), f64::from(h)));
            crate::trace("editor-content-sized");
            native.setFrameTopLeftPoint(NSPoint::new(f64::from(f32::from(bounds.origin.x)), primary - f64::from(f32::from(bounds.origin.y))));
            crate::trace("editor-positioned");
            prepared.update(cx, |_, window, cx| {
                window.replace_root(cx, |window, cx| editor_ui::EditorView::new(image, name.into(), hooks(), window, cx));
            })?;
            crate::trace("editor-root-ready");
            sync_mac_child_dock_policy();
            observe_dock_icon_changes(sync_mac_child_dock_policy);
            native.makeKeyAndOrderFront(None);
            crate::trace("editor-ordered");
            objc2_quartz_core::CATransaction::flush();
            crate::trace("editor-flushed");
            cx.update(|cx| cx.activate(true))?;
            crate::trace("editor-window-open");
            Ok(())
        })();
        open_span.finish_with(|| format!("{img_w}x{img_h} ok={}", opened.is_ok()));
        if let Err(error) = opened {
            eprintln!("Could not open the editor: {error}");
            let _ = cx.update(|cx| cx.quit());
        }
    }).detach();
    #[cfg(target_os = "linux")]
    {
        let open_span = crate::debug::span("unix.open_editor");
        let had_prepared = prepared.is_some();
        let opened = if let Some(prepared) = prepared {
            prepared.update(cx, |_, window, cx| -> gpui::Result<()> {
                window.replace_root(cx, |window, cx| editor_ui::EditorView::new(image, name.into(), hooks(), window, cx));
                window.show_at(bounds)?;
                window.activate_window();
                Ok(())
            }).and_then(|result| result)
        } else {
            let mut options = editor_ui::window_options(bounds);
            options.display_id = display.map(|d| d.id());
            cx.open_window(options, |window, cx| {
                window.activate_window();
                cx.new(|cx| editor_ui::EditorView::new(image, name.into(), hooks(), window, cx))
            }).map(|_| ())
        };
        if let Err(error) = opened {
            open_span.finish_with(|| format!("{img_w}x{img_h} prepared={had_prepared} ok=false"));
            eprintln!("Could not open the editor: {error}");
            cx.quit();
            return;
        }
        cx.activate(true);
        open_span.finish_with(|| format!("{img_w}x{img_h} prepared={had_prepared} ok=true"));
        crate::trace("editor-window-open");
    }
}

fn run_editor(handoff: async_channel::Receiver<Handoff>, ask: bool) {
    editor_ui::run_windowed(move |cx| {
        #[cfg(target_os = "macos")]
        apply_mac_activation_policy(false);
        crate::trace("editor-platform-ready");
        #[cfg(target_os = "macos")]
        let prepare_window = true;
        #[cfg(target_os = "linux")]
        let prepare_window = gpui::guess_compositor() == "X11";
        let prepared = if prepare_window {
            // Draw the editor chrome while selecting, so its fonts and render resources
            // are ready. The blank document stays hidden until the capture replaces it.
            #[cfg(target_os = "macos")]
            let prepare_size = size(px(1.), px(1.));
            #[cfg(target_os = "linux")]
            let prepare_size = {
                let (width, height) = editor_ui::preferred_size((1, 1), 1.);
                size(px(width), px(height))
            };
            let mut options = editor_ui::window_options(Bounds::new(point(px(0.), px(0.)), prepare_size));
            options.show = false;
            options.focus = false;
            #[cfg(target_os = "macos")]
            { options.window_min_size = None; }
            match cx.open_window(options, |window, cx| {
                cx.new(|cx| editor_ui::EditorView::new(RgbaImage::new(1, 1), "".into(), hooks(), window, cx))
            }) {
                Ok(window) => Some(window),
                Err(error) => {
                    eprintln!("Could not prepare the editor: {error}");
                    cx.quit();
                    return;
                }
            }
        } else { None };
        if !reports_to_tray() {
            cx.on_app_quit(|cx| {
                if let Some(link) = STANDALONE_AFTER.finish_all() {
                    deliver_standalone_link(link, cx);
                }
                async {}
            })
            .detach();
        }
        if ask {
            #[cfg(target_os = "macos")]
            {
                apply_mac_activation_policy(settings::load().dock_icon);
                observe_dock_icon_changes(sync_mac_child_dock_policy);
            }
            cx.activate(true);
            let answer = cx.prompt_for_paths(gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Open".into()),
            });
            cx.spawn(async move |cx| {
                let image = match answer.await {
                    Ok(Ok(Some(paths))) => paths.first().and_then(|p| Some((image::open(p).ok()?, crate::protocol::file_name(p)))),
                    _ => None,
                };
                let _ = cx.update(|cx| match image {
                    Some((image, name)) => open_editor_window(image.into_rgba8(), name, cursor(), cx, prepared),
                    None => cx.quit(),
                });
            })
            .detach();
            return;
        }
        cx.spawn(async move |cx| {
            let opened = match handoff.recv().await {
                Ok(Handoff { image, name, anchor, .. }) => cx.update(|cx| open_editor_window(image, name, anchor, cx, prepared)).is_ok(),
                Err(_) => false,
            };
            if !opened {
                let _ = cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}

/// `--save`: the save dialog for a handoff's image, then exit.
fn run_save() {
    let Some(handoff) = Handoff::read(&mut std::io::stdin().lock()) else {
        return;
    };
    // No window ever opens here, so nothing would quit the app: exit once the dialog is done.
    editor_ui::run_windowed(move |cx| {
        #[cfg(target_os = "macos")]
        {
            apply_mac_activation_policy(settings::load().dock_icon);
            observe_dock_icon_changes(sync_mac_child_dock_policy);
        }
        cx.activate(true);
        save_with_dialog(handoff.image, Format::Png, cx, |saved, _| {
            // Without a tray (a Wayland shortcut's `--capture`), this process runs the
            // after-capture command itself; nothing else is drawing, so blocking is fine.
            if let Some(path) = saved
                && !reports_to_tray()
            {
                after_capture(
                    |command| crate::after::run(command, &path),
                    |link| copy_and_hold(Clip::Text(link.to_owned())),
                );
            }
            crate::debug::shutdown();
            std::process::exit(0)
        });
    });
}

#[cfg(test)]
mod capture_tests {
    use super::*;

    fn temp_lock_path(name: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("enquadre-{name}-{}-{nonce}.lock", std::process::id()))
    }

    #[test]
    fn capture_lock_releases_while_a_duplicate_descriptor_remains_open() {
        let path = temp_lock_path("duplicate");
        let LockOutcome::Acquired(lock) = try_lock_capture(&path) else {
            panic!("initial capture lock unavailable");
        };
        let duplicate = lock.0.try_clone().unwrap();
        assert!(matches!(try_lock_capture(&path), LockOutcome::Busy));
        drop(lock);
        let LockOutcome::Acquired(next) = try_lock_capture(&path) else {
            panic!("capture lock remained held after selection closed");
        };
        drop(next);
        drop(duplicate);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn capture_slot_blocks_overlap_and_releases_when_editor_opens() {
        let lock = temp_lock_path("slot");
        let mut first = CaptureSlot::default();
        let mut second = CaptureSlot::default();

        assert!(first.begin(Some(&lock)));
        assert!(!first.begin(Some(&lock)));
        assert!(!second.begin(Some(&lock)));

        first.attach(101);
        assert!(!first.begin(Some(&lock)));
        assert!(!second.begin(Some(&lock)));

        // Capture screen closes to open editor #1: slot and cross-process lock release immediately.
        assert!(first.finish_selection(101));
        assert!(second.begin(Some(&lock)));
        second.attach(202);

        // Editor #1 closing later must not release capture #2.
        assert!(!second.finish_selection(101));
        assert!(!first.begin(Some(&lock)));

        assert!(second.finish_selection(202));
        assert!(first.begin(Some(&lock)));
        first.abort_starting();
        let _ = std::fs::remove_file(&lock);
    }

    #[test]
    fn capture_slot_abort_starting_only_clears_starting_phase() {
        let lock = temp_lock_path("abort");
        let mut slot = CaptureSlot::default();
        let mut peer = CaptureSlot::default();

        assert!(slot.begin(Some(&lock)));
        slot.abort_starting();
        assert!(peer.begin(Some(&lock)));
        peer.abort_starting();

        assert!(slot.begin(Some(&lock)));
        slot.attach(303);
        slot.abort_starting();
        assert!(!peer.begin(Some(&lock)));
        assert!(slot.finish_selection(303));
        let _ = std::fs::remove_file(&lock);
    }

    #[test]
    fn standalone_selection_finish_releases_capture_lock_for_next_capture() {
        let lock = temp_lock_path("standalone");
        let mut capture_one = CaptureSlot::default();
        let mut capture_two = CaptureSlot::default();

        assert!(capture_one.begin(Some(&lock)));
        assert!(!capture_two.begin(Some(&lock)));

        assert!(capture_one.finish_standalone());
        assert!(capture_two.begin(Some(&lock)));
        assert!(capture_two.finish_standalone());
        let _ = std::fs::remove_file(&lock);
    }

    #[test]
    fn dedicated_report_pipe_ignores_child_stdout_output() {
        if std::env::var_os("ENQUADRE_TEST_REPORT_CHILD").is_some() {
            println!("unknown appearance: HighContrast");
            init_report_writer();
            assert!(reports_to_tray());
            report(Report::SelectionFinished);
            report(Report::Text("ok".into()));
            return;
        }
        let (mut reader, writer) = std::io::pipe().unwrap();
        let report_fd = writer.as_raw_fd();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "unix::capture_tests::dedicated_report_pipe_ignores_child_stdout_output",
                "--nocapture",
            ])
            .env("ENQUADRE_TEST_REPORT_CHILD", "1")
            .stdout(Stdio::piped());
        unsafe { inherit_report_fd(&mut command, report_fd) };
        let child = command.spawn().unwrap();
        drop(writer);

        assert!(matches!(Report::read(&mut reader), Some(Report::SelectionFinished)));
        assert!(matches!(Report::read(&mut reader), Some(Report::Text(ref t)) if t == "ok"));
        assert!(Report::read(&mut reader).is_none());
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("unknown appearance: HighContrast"));
    }

    #[test]
    fn cloexec_report_fd_is_not_inherited_by_helper_subprocesses() {
        if let Some(raw) = std::env::var_os("ENQUADRE_TEST_CLOEXEC_FD") {
            let fd: RawFd = raw.to_string_lossy().parse().unwrap();
            assert_eq!(unsafe { fcntl(fd, F_GETFD) }, -1);
            return;
        }
        let (mut reader, writer) = std::io::pipe().unwrap();
        let report_fd = writer.as_raw_fd();
        set_cloexec(report_fd).unwrap();

        let mut helper = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "unix::capture_tests::cloexec_report_fd_is_not_inherited_by_helper_subprocesses",
            ])
            .env("ENQUADRE_TEST_CLOEXEC_FD", report_fd.to_string())
            .spawn()
            .unwrap();
        drop(writer);

        // Because FD_CLOEXEC closed the write end in the helper, the reader sees clean EOF immediately.
        assert!(Report::read(&mut reader).is_none());
        assert!(helper.wait().unwrap().success());
    }

    #[test]
    fn begin_capture_rejects_second_press_without_deadlocking() {
        let lock = temp_lock_path("reenter");
        let first = begin_capture_at(Some(&lock));
        assert!(first.is_some());
        // Regression test: dropping a rejected guard must never re-enter the state mutex.
        assert!(begin_capture_at(Some(&lock)).is_none());
        drop(first);
        let second = begin_capture_at(Some(&lock));
        assert!(second.is_some());
        drop(second);
        let _ = std::fs::remove_file(&lock);
    }

    #[test]
    fn standalone_after_copy_runs_on_image_off_thread_and_delivers_link_once() {
        let after = StandaloneAfter::new();
        let caller = std::thread::current().id();
        let worker_thread = Arc::new(Mutex::new(None));
        let seen_thread = Arc::clone(&worker_thread);
        let image = RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]));
        let generation = after.next_generation();

        let (claimed, pending_link, done_rx) = after.spawn(
            "test -f {file} && echo https://example.com/copied.png".into(),
            Some(generation),
            move |command| {
                *seen_thread.lock().unwrap() = Some(std::thread::current().id());
                crate::after::run_on_image(command, &image)
            },
            |error| panic!("unexpected after-capture error: {error}"),
        );

        assert_eq!(claimed, generation);
        done_rx.recv_blocking().expect("worker should signal printed link");
        assert_ne!(*worker_thread.lock().unwrap(), Some(caller));
        assert_eq!(
            after.take_if_current(claimed, &pending_link).as_deref(),
            Some("https://example.com/copied.png"),
        );
        // Once delivered on the UI thread, neither a second read nor app quit writes it again.
        assert_eq!(after.take_if_current(claimed, &pending_link), None);
        assert_eq!(after.finish_all(), None);
    }

    #[test]
    fn standalone_after_save_runs_with_saved_path_and_delivers_link() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("enquadre-standalone-save-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let saved_path = dir.join("saved shot.png");
        let marker = dir.join("seen-path.txt");
        let image = RgbaImage::from_pixel(2, 2, image::Rgba([40, 50, 60, 255]));
        crate::render::save_png(&image, &saved_path).unwrap();

        let after = StandaloneAfter::new();
        let path_for_worker = saved_path.clone();
        let command = format!(
            "printf '%s' {{file}} > '{}' && echo https://example.com/saved.png",
            marker.to_string_lossy().replace('\'', "'\\''"),
        );

        let (generation, pending_link, done_rx) = after.spawn(
            command,
            None,
            move |command| crate::after::run(command, &path_for_worker),
            |error| panic!("unexpected after-capture error: {error}"),
        );

        done_rx.recv_blocking().expect("worker should signal printed link");
        assert_eq!(
            after.take_if_current(generation, &pending_link).as_deref(),
            Some("https://example.com/saved.png"),
        );
        assert_eq!(after.finish_all(), None);
        assert_eq!(std::fs::read_to_string(&marker).unwrap(), saved_path.to_string_lossy());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn standalone_after_drops_stale_link_when_newer_clipboard_write_occurs() {
        let after = StandaloneAfter::new();
        let image = RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]));
        let first_gen = after.next_generation();
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel::<()>(1);

        let (claimed, pending_link, done_rx) = after.spawn(
            "echo https://example.com/stale.png".into(),
            Some(first_gen),
            move |command| {
                let _ = release_rx.recv();
                crate::after::run_on_image(command, &image)
            },
            |error| panic!("unexpected after-capture error: {error}"),
        );

        // Simulate a newer copy or OCR text copy before the first command finishes.
        let newer_gen = after.next_generation();
        assert!(newer_gen > first_gen);
        release_tx.send(()).unwrap();

        done_rx.recv_blocking().expect("stale worker still runs to completion");
        assert_eq!(after.take_if_current(claimed, &pending_link), None);
        assert_eq!(after.finish_all(), None);
    }

    #[test]
    fn standalone_after_finish_all_waits_for_inflight_worker_and_returns_newest_link() {
        let after = StandaloneAfter::new();
        let first_image = RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]));
        let second_image = RgbaImage::from_pixel(1, 1, image::Rgba([4, 5, 6, 255]));

        let first_gen = after.next_generation();
        let _ = after.spawn(
            "sleep 0.05 && echo https://example.com/first.png".into(),
            Some(first_gen),
            move |command| crate::after::run_on_image(command, &first_image),
            |error| panic!("unexpected error: {error}"),
        );

        let second_gen = after.next_generation();
        let _ = after.spawn(
            "sleep 0.1 && echo https://example.com/second.png".into(),
            Some(second_gen),
            move |command| crate::after::run_on_image(command, &second_image),
            |error| panic!("unexpected error: {error}"),
        );

        // App quits before either UI task polls done_rx: finish_all joins both and picks the newest.
        assert_eq!(after.finish_all().as_deref(), Some("https://example.com/second.png"));
    }

    #[test]
    fn standalone_after_reports_command_error_without_delivering_link() {
        let after = StandaloneAfter::new();
        let errors = Arc::new(Mutex::new(Vec::new()));
        let seen_errors = Arc::clone(&errors);

        let (generation, pending_link, done_rx) = after.spawn(
            "echo upload failed >&2; exit 3".into(),
            None,
            |command| crate::after::run(command, Path::new("/nonexistent")),
            move |error| seen_errors.lock().unwrap().push(error),
        );

        assert!(done_rx.recv_blocking().is_err());
        assert_eq!(after.take_if_current(generation, &pending_link), None);
        assert_eq!(after.finish_all(), None);
        assert_eq!(*errors.lock().unwrap(), vec!["upload failed".to_owned()]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn encode_latin1_converts_latin1_and_rejects_non_latin1() {
        assert_eq!(encode_latin1("https://example.com/café".as_bytes()), Some(b"https://example.com/caf\xE9".to_vec()));
        assert_eq!(encode_latin1("https://example.com/日本語".as_bytes()), None);
        assert_eq!(encode_latin1("https://example.com/€".as_bytes()), None);
    }
}
