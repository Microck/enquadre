//! Capture orchestration, snap targets, notifications, and direct/quick saving on Unix.

use super::clipboard::{Clip, copy_color, deliver_copy, on_copy};
use super::editor::chrono_name;
#[cfg(target_os = "macos")]
use super::tray::platform;
use super::*;

/// Waits out the capture delay: a countdown by the pointer (`--countdown`) on X11 and macOS, a
/// plain wait on Wayland, where apps can't put a window by the pointer.
pub(super) fn wait_delay(seconds: u8) {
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
pub(super) fn start_capture(trigger: settings::Trigger, delay_override: Option<u8>) {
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

/// Where `monitor` is and its size, in global screen points.
#[cfg(target_os = "macos")]
fn display_bounds(monitor: &xcap::Monitor) -> (i32, i32, i32, i32) {
    (
        monitor.x().unwrap_or(0),
        monitor.y().unwrap_or(0),
        monitor.width().unwrap_or(0) as i32,
        monitor.height().unwrap_or(0) as i32,
    )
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
fn layout(
    monitor: &xcap::Monitor,
    windows: Vec<(i32, i32, i32, i32)>,
    width: u32,
    trigger: settings::Trigger,
) -> Layout {
    let (mx, my) = (monitor.x().unwrap_or(0), monitor.y().unwrap_or(0));
    let mw = monitor.width().unwrap_or(width);
    // CoreGraphics images use pixels, while AppKit monitor sizes use points.
    let scale = width as f32 / mw.max(1) as f32;
    let name = monitor.name().unwrap_or_default();
    let targets = snap_targets(windows, display_bounds(monitor), scale);
    let last = state().lock().unwrap().last.get(&name).copied();
    let origin = (mx, my);
    Layout { origin, scale, targets, last, quick: settings::load().quick_actions(trigger), name }
}

/// Captures one X11 monitor and handles the result after releasing the overlay grabs. `guard`
/// holds the capture slot until the capture screen closes, so open editors never block the next
/// capture.
#[cfg(target_os = "linux")]
pub(super) fn capture(trigger: settings::Trigger, guard: StartingGuard) {
    let saved = settings::load();
    let quick = saved.quick_actions(trigger);
    let editor = std::cell::RefCell::new(None::<PreparedChild>);
    let tray = state().lock().unwrap().tray;
    let capture = crate::x11_overlay::capture(saved.cursor, quick, |monitor| {
        if tray {
            state().lock().unwrap().last.get(monitor).copied()
        } else {
            saved.region.filter(|(name, _)| name == monitor).map(|(_, region)| region)
        }
    }, || {
        if !quick.any() {
            *editor.borrow_mut() = PreparedChild::start("--capture-editor");
        }
    }, |image, region, anchor| {
        if let Some(editor) = editor.borrow_mut().as_mut() {
            editor.prepare(image, region, anchor);
        }
    });
    let editor = editor.into_inner();
    crate::trace("overlay-closed");
    let (outcome, anchor, name, input_time) = match capture {
        Ok(capture) => capture,
        Err(error) => return eprintln!("Could not open the X11 capture screen: {error}"),
    };
    // Publish the region before another capture can acquire capture.lock.
    if let Some(region) = outcome.region() {
        if tray {
            state().lock().unwrap().last.insert(name, region);
        } else if let Err(error) = settings::update(|saved| saved.region = Some((name, region))) {
            eprintln!("Could not remember the capture region: {error}");
        }
    }
    drop(guard);
    native_outcome(outcome, anchor, editor, input_time);
}

/// `image` if no notification was `shown` before or after it was taken, else what `redraw` makes
/// of it. `None`, for no capture, if either is unknown or the notification can't be left out.
#[cfg(any(target_os = "macos", test))]
fn without_notifications<T>(image: T, shown: [Option<bool>; 2], redraw: impl FnOnce(T) -> Option<T>) -> Option<T> {
    let [before, after] = shown;
    if before? | after? { redraw(image) } else { Some(image) }
}

#[test]
fn a_notification_never_reaches_the_capture() {
    let clean = |shown, redrawn: Option<&'static str>| without_notifications("original", shown, |_| redrawn);
    assert_eq!(clean([Some(false), Some(false)], None), Some("original"));
    // It may leave or arrive while the screenshot is taken.
    for shown in [[Some(true), Some(false)], [Some(false), Some(true)], [Some(true), Some(true)]] {
        assert_eq!(clean(shown, Some("redrawn")), Some("redrawn"));
        assert_eq!(clean(shown, None), None);
    }
    for shown in [[None, Some(false)], [Some(false), None], [None, Some(true)], [Some(true), None], [None, None]] {
        assert_eq!(clean(shown, Some("redrawn")), None);
    }
}

/// Puts the prepared capture screen away. The slot stays taken until then, so the next capture
/// can't prepare the same screen first and lose it.
#[cfg(target_os = "macos")]
fn cancel_prepared(guard: StartingGuard) {
    dispatch2::DispatchQueue::main().exec_async(move || {
        crate::mac_overlay::cancel_preparation();
        drop(guard);
    });
}

/// Takes a screenshot (on this thread) and opens the native capture screen on it (on the main
/// thread). `guard` holds the capture slot until the capture screen closes. The outcome is then
/// handled on a worker thread, because copies and saves can run a blocking after-capture command
/// that must not stall AppKit's main thread; `after` runs on the main thread once it is handled,
/// or at once when there is no screenshot.
#[cfg(target_os = "macos")]
pub(super) fn capture_native(trigger: settings::Trigger, position: (i32, i32), guard: StartingGuard, after: fn()) {
    use crate::mac_overlay::{self, Shot};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    let Some(monitor) = monitor_at(position) else {
        drop(guard);
        return dispatch2::DispatchQueue::main().exec_async(after);
    };
    let origin = (monitor.x().unwrap_or(0), monitor.y().unwrap_or(0));
    dispatch2::DispatchQueue::main().exec_async(move || mac_overlay::prepare(origin));
    let display = display_bounds(&monitor);
    let notifiers = platform::notifiers();
    // Windows are listed on both sides of the screenshot, so a notification that leaves or
    // arrives while it is taken is found too.
    let shown_before = platform::notification_shown(display, &notifiers);
    let shot_span = crate::debug::span("mac.screenshot");
    let Some(image) = monitor.id().ok().and_then(mac_overlay::screenshot) else {
        shot_span.finish_with(|| "failed".into());
        eprintln!("Could not capture the screen.");
        cancel_prepared(guard);
        return dispatch2::DispatchQueue::main().exec_async(after);
    };
    shot_span.finish_with(|| format!("w={}", image.width()));
    crate::trace("capture-done");
    let targets_span = crate::debug::span("mac.snap_targets");
    let windows = platform::windows(display, &notifiers);
    targets_span.finish_with(|| format!("targets={:?}", windows.as_ref().map(|w| w.targets.len())));
    crate::trace("snap-targets-done");
    let shown_after = windows.as_ref().map(|w| w.notification);
    let clean = without_notifications(image, [shown_before, shown_after], |image| {
        let _span = crate::debug::span("mac.without_notifications");
        let (x, y, w, h) = display;
        let bounds = CGRect::new(CGPoint::new(x.into(), y.into()), CGSize::new(w.into(), h.into()));
        image.redrawn_from(&windows.as_ref()?.ids, bounds)
    });
    let Some((image, windows)) = clean.zip(windows) else {
        cancel_prepared(guard);
        // This can wait for the notification daemon, so it stays off the main thread.
        notify("Could not keep notifications out of the capture. Dismiss them and capture again.");
        return dispatch2::DispatchQueue::main().exec_async(after);
    };
    let l = layout(&monitor, windows.targets, image.width(), trigger);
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
                if let Some(region) = outcome.region() {
                    state().lock().unwrap().last.insert(name, region);
                }
                drop(guard);
                std::thread::spawn(move || {
                    native_outcome(outcome, anchor, editor, 0);
                    dispatch2::DispatchQueue::main().exec_async(after);
                });
            }),
        );
    });
}

/// Handles native captures after the overlay has released its window and input grabs.
fn native_outcome(outcome: crate::protocol::Outcome, anchor: (i32, i32), mut editor: Option<PreparedChild>, input_time: u32) {
    use crate::protocol::Outcome;
    if !matches!(outcome, Outcome::Edit(..)) {
        drop(editor.take());
    }
    if !matches!(outcome, Outcome::Cancel | Outcome::Color(_)) {
        crate::sound::play(crate::sound::Cue::Shutter);
    }
    match outcome {
        Outcome::Cancel => {}
        Outcome::Color(hex) => copy_color(hex),
        Outcome::Copy(image, _) => {
            on_copy(Clip::Image(image), false);
        }
        Outcome::Quick(image, _, quick) => quick_finish(image, quick),
        Outcome::Save(image, _) => {
            if settings::load().ask_save {
                hand_to("--save", image, anchor);
            } else {
                direct_save(image);
            }
        }
        Outcome::Edit(image, region) => {
            if let Some(editor) = editor {
                editor.show(image, region, anchor, input_time);
            }
        }
    }
}

/// The parts of `windows` on a display, front to back, in image pixels relative to it.
#[cfg(target_os = "macos")]
fn snap_targets(windows: Vec<(i32, i32, i32, i32)>, (mx, my, mw, mh): (i32, i32, i32, i32), k: f32) -> Vec<Rect> {
    let mut targets: Vec<Rect> = windows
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
pub(super) fn after_capture(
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

/// A notification confirming a copy or save. On Linux it follows the notifications setting, as
/// the tray balloons do on Windows; errors go through `notify` and always show.
pub(crate) fn notify_done(message: &str) {
    if confirms(&settings::load()) {
        notify(message);
    }
}

/// Whether copies and saves are confirmed with a notification. macOS keeps them on, since it has
/// no setting for them.
fn confirms(settings: &settings::Settings) -> bool {
    !cfg!(target_os = "linux") || settings.notifications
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
pub(super) fn reveal(path: &Path) {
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
pub(super) fn save_to_folder(image: &RgbaImage, format: Format) -> Result<PathBuf, String> {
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
            notify_done(&format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()));
            report_saved(&path);
            if !reports_to_tray() {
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
#[test]
fn copy_and_save_confirmations_follow_the_notifications_setting_on_linux() {
    let off = settings::Settings { notifications: false, ..settings::Settings::default() };
    let on = settings::Settings { notifications: true, ..settings::Settings::default() };
    assert!(confirms(&on));
    assert_eq!(confirms(&off), !cfg!(target_os = "linux"));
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
        notify_done(&format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()));
    }
    if quick.copy {
        deliver_copy(Clip::Image(image), true);
        return;
    }
    if let Some(path) = saved {
        report_saved(&path);
        if !reports_to_tray() {
            after_capture(|command| crate::after::run(command, &path), |link| copy_and_hold(Clip::Text(link.to_owned())));
        }
    }
}

// ---- clipboard ----------------------------------------------------------------------------------
//
// One process owns the clipboard: the tray, or a standalone `--capture` (a Wayland shortcut).
// Its children send copies to it as reports, because on Linux copied data lives only as long as
// the process that copied it. A standalone editor uses GPUI's clipboard (`copy_from_child`).

