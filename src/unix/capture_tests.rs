use super::*;
#[cfg(target_os = "linux")]
use super::clipboard::encode_latin1;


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
        play_shutter();
        assert!(clipboard::deliver_copy(Clip::Text("ok".into()), false));
        report_saved(Path::new("/tmp/shot.png"));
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
    assert!(matches!(Report::read(&mut reader), Some(Report::Shutter)));
    assert!(matches!(Report::read(&mut reader), Some(Report::Text(ref t)) if t == "ok"));
    assert!(matches!(Report::read(&mut reader), Some(Report::Saved(ref p)) if p == "/tmp/shot.png"));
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

#[test]
fn deliver_copy_returns_false_when_report_pipe_is_closed() {
    if std::env::var_os("ENQUADRE_TEST_BROKEN_REPORT_PIPE").is_some() {
        init_report_writer();
        assert!(reports_to_tray());
        assert!(!clipboard::deliver_copy(Clip::Text("ocr".into()), false));
        return;
    }
    let (reader, writer) = std::io::pipe().unwrap();
    // Close the read end before the child writes so send_report fails with EPIPE.
    drop(reader);
    let report_fd = writer.as_raw_fd();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "unix::capture_tests::deliver_copy_returns_false_when_report_pipe_is_closed",
        ])
        .env("ENQUADRE_TEST_BROKEN_REPORT_PIPE", "1");
    unsafe { inherit_report_fd(&mut command, report_fd) };
    let mut child = command.spawn().unwrap();
    drop(writer);
    assert!(child.wait().unwrap().success());
}

#[cfg(target_os = "linux")]
#[test]
fn encode_latin1_converts_latin1_and_rejects_non_latin1() {
    assert_eq!(encode_latin1("https://example.com/café".as_bytes()), Some(b"https://example.com/caf\xE9".to_vec()));
    assert_eq!(encode_latin1("https://example.com/日本語".as_bytes()), None);
    assert_eq!(encode_latin1("https://example.com/€".as_bytes()), None);
}
