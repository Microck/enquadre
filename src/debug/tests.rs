use super::*;
use super::writer::Logger;
use std::{fs::File, thread};

#[test]
fn extract_flag_handles_all_positions_and_preserves_image_args() {
    let os = |items: &[&str]| items.iter().map(OsString::from).collect::<Vec<_>>();

    assert_eq!(extract_flag(os(&[])), (None, os(&[])));
    assert_eq!(extract_flag(os(&["--debug"])), (Some(CliDebug::Default), os(&[])));
    assert_eq!(
        extract_flag(os(&["--debug", "shot.png"])),
        (Some(CliDebug::Default), os(&["shot.png"]))
    );
    assert_eq!(
        extract_flag(os(&["--debug=/tmp/out.jsonl", "shot.png"])),
        (Some(CliDebug::Path(PathBuf::from("/tmp/out.jsonl"))), os(&["shot.png"]))
    );
    assert_eq!(
        extract_flag(os(&["--debug="])),
        (Some(CliDebug::Default), os(&[]))
    );
    assert_eq!(
        extract_flag(os(&["--capture", "--copy", "--debug"])),
        (Some(CliDebug::Default), os(&["--capture", "--copy"]))
    );
    assert_eq!(
        extract_flag(os(&["--", "--debug"])),
        (None, os(&["--", "--debug"]))
    );
    assert_eq!(
        extract_flag(os(&["--debug", "--", "--settings"])),
        (Some(CliDebug::Default), os(&["--", "--settings"]))
    );
}

#[test]
fn off_path_never_evaluates_closures_or_creates_files() {
    // In the default test process, debug mode is off.
    assert!(!enabled());
    let mut called = false;
    mark("noop");
    span("noop").finish_with(|| {
        called = true;
        "boom".into()
    });
    slow_span("noop", 1).finish_with(|| {
        called = true;
        "boom".into()
    });
    let mut stats = FrameStats::new("noop");
    let timer = start_frame();
    assert!(timer.0.is_none());
    stats.record_with(timer, || {
        called = true;
        "boom".into()
    });
    assert!(!called);
}


fn temp_dir(tag: &str) -> PathBuf {
    let nonce = wall_us();
    let dir = std::env::temp_dir().join(format!("enquadre-debug-{tag}-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn logger_writes_valid_escaped_jsonl_and_flushes_on_close() {
    let dir = temp_dir("jsonl");
    let path = dir.join("nested").join("trace.jsonl");
    let logger = Logger::open(&path, "editor").unwrap();
    logger.record(
        "span",
        "render.compose",
        Some(12_345),
        None,
        Some("path=C:\\shots\\\"a\tb\n\x07.png".into()),
    );
    logger.record(
        "summary",
        "editor.gpui_render",
        None,
        Some(SummaryFields {
            count: 42,
            slow_count: 3,
            total_us: 120_000,
            max_us: 19_500,
        }),
        None,
    );
    logger.close();

    let text = std::fs::read_to_string(&path).unwrap();
    let rows: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("valid jsonl line"))
        .collect();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["kind"], "session");
    assert_eq!(rows[0]["name"], "start");
    assert_eq!(rows[0]["role"], "editor");
    assert_eq!(rows[1]["kind"], "span");
    assert_eq!(rows[1]["name"], "render.compose");
    assert_eq!(rows[1]["dur_us"], 12_345);
    assert_eq!(rows[1]["detail"], "path=C:\\shots\\\"a\tb\n\x07.png");
    assert_eq!(rows[2]["kind"], "summary");
    assert_eq!(rows[2]["count"], 42);
    assert_eq!(rows[2]["slow_count"], 3);
    assert_eq!(rows[2]["total_us"], 120_000);
    assert_eq!(rows[2]["max_us"], 19_500);
    assert_eq!(rows[3]["kind"], "session");
    assert_eq!(rows[3]["name"], "end");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frame_stats_tracks_slow_frames_and_periodic_summaries() {
    let mut stats = FrameStats::with_threshold("win.paint", 8_000);
    assert_eq!(stats.ingest(1_000), (false, None));
    assert_eq!(stats.ingest(7_999), (false, None));
    assert_eq!(stats.ingest(8_000), (true, None));
    assert_eq!(stats.ingest(22_500), (true, None));

    for _ in 4..FRAME_SUMMARY_INTERVAL - 1 {
        assert_eq!(stats.ingest(500), (false, None));
    }
    let (slow, summary) = stats.ingest(500);
    assert!(!slow);
    let summary = summary.expect("periodic summary on interval");
    assert_eq!(summary.count, FRAME_SUMMARY_INTERVAL);
    assert_eq!(summary.slow_count, 2);
    assert_eq!(summary.max_us, 22_500);
    // Counters reset after summary emission so Drop won't double-emit.
    assert_eq!(stats.count, 0);
    assert_eq!(stats.max_us, 0);
}

#[test]
fn steady_stream_flushes_within_flush_interval_without_closing() {
    let dir = temp_dir("steady-flush");
    let path = dir.join("steady.jsonl");
    let logger = Logger::open(&path, "tray").unwrap();
    // Send one small event every 60 ms across > 350 ms; without a fixed flush deadline,
    // each wake would reset wait_timeout(250 ms) and keep the small buffer in memory.
    for _ in 0..7 {
        logger.record("mark", "tick", None, None, None);
        thread::sleep(Duration::from_millis(60));
    }
    let on_disk = std::fs::read_to_string(&path).unwrap();
    assert!(
        on_disk.contains(r#""name":"tick""#),
        "expected buffered ticks to flush within FLUSH_INTERVAL, got: {on_disk:?}"
    );
    logger.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn default_log_rotates_only_when_no_active_logger_holds_lock() {
    let dir = temp_dir("rotate");
    let log = dir.join(DEFAULT_FILE_NAME);
    let lock = dir.join(DEFAULT_LOCK_NAME);
    let prev = dir.join("debug.prev.jsonl");
    std::fs::write(&log, vec![b'x'; 128]).unwrap();

    // Active logger holds the shared lock: a second root launch must not rotate underneath it.
    let active = Logger::open_with_options(&log, "tray", CHANNEL_CAP, Some(&lock), false, 64, false).unwrap();
    let second = Logger::open_with_options(&log, "tray", CHANNEL_CAP, Some(&lock), true, 64, false).unwrap();
    assert!(!prev.exists(), "rotation must skip while another logger holds debug.lock");
    second.close();
    active.close();

    // Once all loggers close and release debug.lock, a fresh root launch rotates cleanly.
    let fresh = Logger::open_with_options(&log, "tray", CHANNEL_CAP, Some(&lock), true, 64, false).unwrap();
    assert!(prev.exists(), "expected oversized debug.jsonl to rotate when unlocked");
    assert!(std::fs::read(&prev).unwrap().len() >= 128);
    fresh.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn write_error_closes_queue_and_stops_writer_thread() {
    let dir = temp_dir("write-err");
    let path = dir.join("readonly.jsonl");
    std::fs::write(&path, b"").unwrap();
    // Open read-only so write_all fails deterministically on every platform.
    let ro_file = File::open(&path).unwrap();
    let logger = Logger::from_file(ro_file, &path, "tray", CHANNEL_CAP, None, false).unwrap();
    // Push > 4 KiB to force an immediate flush attempt without waiting for FLUSH_INTERVAL.
    let payload = "x".repeat(512);
    for _ in 0..16 {
        logger.record("mark", "fail", None, None, Some(payload.clone()));
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while !logger.queue.state.lock().unwrap().closed && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        logger.queue.state.lock().unwrap().closed,
        "writer should mark queue closed and exit on write failure"
    );
    logger.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn overflow_never_blocks_and_reports_dropped_events() {
    let dir = temp_dir("overflow");
    let path = dir.join("overflow.jsonl");
    let logger = Logger::open_with_cap(&path, "tray", 1).unwrap();
    // Saturate the 1-slot channel from the caller thread; at least some calls drop or all drain,
    // and either way the call must return without blocking and produce valid JSONL.
    for i in 0..5_000u32 {
        logger.record("mark", "burst", Some(u64::from(i)), None, None);
    }
    logger.close();

    let text = std::fs::read_to_string(&path).unwrap();
    let rows: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("valid jsonl line"))
        .collect();
    let burst_written = rows.iter().filter(|r| r["name"] == "burst").count() as u64;
    let dropped_total: u64 = rows
        .iter()
        .filter(|r| r["kind"] == "dropped")
        .filter_map(|r| r["count"].as_u64())
        .sum();
    assert_eq!(burst_written + dropped_total, 5_000);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn init_propagates_debug_log_to_child_processes() {
    const PARENT_ENV: &str = "ENQUADRE_TEST_DEBUG_PARENT";
    const CHILD_ENV: &str = "ENQUADRE_TEST_DEBUG_CHILD";

    if std::env::var_os(CHILD_ENV).is_some() {
        let _guard = init(None, "editor");
        assert!(enabled());
        span("child.work").finish_with(|| "from-child".into());
        crate::trace("child-trace");
        return;
    }
    if let Some(log_path) = std::env::var_os(PARENT_ENV) {
        let _guard = init(Some(CliDebug::Path(PathBuf::from(&log_path))), "tray");
        assert!(enabled());
        assert_eq!(std::env::var_os(ENV_LOG).as_deref(), Some(log_path.as_os_str()));
        mark("parent.ready");

        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "debug::tests::init_propagates_debug_log_to_child_processes"])
            .env_remove(PARENT_ENV)
            .env(CHILD_ENV, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    let dir = temp_dir("subproc");
    let log_path = dir.join("shared.jsonl");
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "debug::tests::init_propagates_debug_log_to_child_processes",
            "--nocapture",
        ])
        .env_remove(ENV_LOG)
        .env(PARENT_ENV, &log_path)
        .output()
        .unwrap();
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Enquadre debug log:"),
        "expected CLI banner on parent stderr"
    );

    let text = std::fs::read_to_string(&log_path).unwrap();
    let rows: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("valid jsonl line"))
        .collect();
    assert!(rows.iter().any(|r| r["role"] == "tray" && r["name"] == "parent.ready"));
    assert!(rows.iter().any(|r| r["role"] == "editor" && r["name"] == "child.work" && r["detail"] == "from-child"));
    assert!(rows.iter().any(|r| r["role"] == "editor" && r["name"] == "child-trace"));
    assert_eq!(rows.iter().filter(|r| r["kind"] == "session" && r["name"] == "end").count(), 2);

    let _ = std::fs::remove_dir_all(&dir);
}
