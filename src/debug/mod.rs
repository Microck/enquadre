//! Opt-in performance debug logger (`--debug`, `--debug=<path>`, or `ENQUADRE_DEBUG_LOG`).
//!
//! Disabled by default. When off, every instrumentation call reduces to one relaxed
//! `AtomicBool` load and returns without reading clocks, allocating, opening files, or spawning
//! threads.
//!
//! When enabled, one background writer thread drains a bounded channel into an append-only
//! JSONL file in whole-line chunks (<= 4 KiB when possible) so the tray and its child processes
//! (`--editor`, `--capture`, `--settings`, ...) share one timeline without blocking the UI
//! thread on disk I/O.

mod writer;
#[cfg(test)]
mod tests;

use std::{
    ffi::OsString,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use writer::Logger;

/// Environment variable that enables opt-in debug JSONL tracing when set to a non-empty path
/// (or `"1"` / `"true"` for the default path under the Enquadre config directory).
pub const ENV_LOG: &str = "ENQUADRE_DEBUG_LOG";

/// Default log filename inside the Enquadre config directory.
pub const DEFAULT_FILE_NAME: &str = "debug.jsonl";

/// Lock file next to `debug.jsonl` used to coordinate log rotation across concurrent processes.
const DEFAULT_LOCK_NAME: &str = "debug.lock";

/// Frame-time threshold (8 ms, roughly one 120 Hz frame) for emitting an immediate `slow` event.
pub const SLOW_FRAME_US: u64 = 8_000;

/// Settings/disk I/O threshold (2 ms) for surfacing unexpected filesystem stalls without noise.
pub const SLOW_IO_US: u64 = 2_000;

/// Rotate the default `debug.jsonl` to `debug.prev.jsonl` on a fresh root `--debug` launch
/// once it reaches 16 MiB so long-term daily use stays bounded.
pub(super) const ROTATE_BYTES: u64 = 16 * 1024 * 1024;

/// Bounded queue depth between producer threads and the background file writer. Overflow drops
/// events and increments `DROPPED` rather than stalling the UI thread.
pub(super) const CHANNEL_CAP: usize = 2048;

/// Maximum time buffered lines sit in memory before flushing during sparse activity.
pub(super) const FLUSH_INTERVAL: Duration = Duration::from_millis(250);

/// Target upper bound per `write_all` syscall. Keeping multi-line batches within one 4 KiB page
/// avoids torn lines when multiple Enquadre processes append concurrently (`O_APPEND` /
/// `FILE_APPEND_DATA`).
pub(super) const FLUSH_CHUNK_BYTES: usize = 4096;

/// Emit and reset hot-loop `FrameStats` summaries every N frames in addition to `Drop`, so
/// long-lived editor windows still record cadence even if force-closed.
const FRAME_SUMMARY_INTERVAL: u64 = 500;

pub(super) static ENABLED: AtomicBool = AtomicBool::new(false);
static RUNTIME: Mutex<Option<Logger>> = Mutex::new(None);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliDebug {
    Default,
    Path(PathBuf),
}

/// Strips `--debug` and `--debug=<path>` from CLI arguments, preserving the order of all other
/// arguments. Stops scanning after `--` so filenames starting with `--` remain intact.
///
/// `--debug` intentionally never consumes a space-separated following argument, so
/// `Enquadre --debug shot.png` opens `shot.png` instead of writing logs over the image.
pub fn extract_flag(args: impl IntoIterator<Item = OsString>) -> (Option<CliDebug>, Vec<OsString>) {
    let mut flag = None;
    let mut rest = Vec::new();
    let mut after_sep = false;

    for arg in args {
        if after_sep {
            rest.push(arg);
            continue;
        }
        if arg == "--" {
            rest.push(arg);
            after_sep = true;
            continue;
        }
        if arg == "--debug" {
            flag = Some(CliDebug::Default);
            continue;
        }
        let bytes = arg.as_encoded_bytes();
        if let Some(tail) = bytes.strip_prefix(b"--debug=") {
            if tail.is_empty() {
                flag = Some(CliDebug::Default);
            } else {
                // SAFETY: `b"--debug="` is pure ASCII, so splitting after it always lands on a
                // valid OsStr encoded boundary on every platform.
                let path = unsafe { OsString::from_encoded_bytes_unchecked(tail.to_vec()) };
                flag = Some(CliDebug::Path(PathBuf::from(path)));
            }
            continue;
        }
        rest.push(arg);
    }

    (flag, rest)
}

/// Fast-path check compiled down to one relaxed atomic load at every instrumentation site.
#[inline(always)]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// RAII handle held in `main` so normal returns flush and join the background writer.
pub struct Guard {
    active: bool,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.active {
            shutdown();
        }
    }
}

/// Activates debug logging when `cli` was passed or `ENQUADRE_DEBUG_LOG` is set.
///
/// Call once on the main thread before spawning worker threads: when activated by a CLI flag,
/// this exports `ENQUADRE_DEBUG_LOG` so spawned Enquadre child processes append to the same file.
pub fn init(cli: Option<CliDebug>, role: &'static str) -> Guard {
    let (path, from_cli, is_default) = match cli {
        Some(CliDebug::Default) => (crate::settings::dir().join(DEFAULT_FILE_NAME), true, true),
        Some(CliDebug::Path(path)) => (absolutize(path), true, false),
        None => match std::env::var_os(ENV_LOG).filter(|value| !value.is_empty()) {
            Some(path) => (absolutize(PathBuf::from(path)), false, false),
            None => return Guard { active: false },
        },
    };

    let default_path = crate::settings::dir().join(DEFAULT_FILE_NAME);
    let lock_path = (is_default || path == default_path).then(|| default_path.with_file_name(DEFAULT_LOCK_NAME));
    let logger = match Logger::open_managed(&path, role, lock_path.as_deref(), is_default) {
        Ok(logger) => logger,
        Err(error) => {
            eprintln!("Enquadre debug: could not open {}: {error}", path.display());
            return Guard { active: false };
        }
    };

    if from_cli {
        // Called once at single-threaded process entry before worker threads start.
        unsafe { std::env::set_var(ENV_LOG, &path) };
        eprintln!("Enquadre debug log: {}", path.display());
    }

    let previous = RUNTIME.lock().ok().and_then(|mut slot| slot.replace(logger));
    if let Some(previous) = previous {
        previous.close();
    }
    ENABLED.store(true, Ordering::Relaxed);
    Guard { active: true }
}

/// Stops accepting new events, drains the channel, writes a `session`/`end` record, and joins
/// the background writer thread. Safe to call multiple times (for example before `process::exit`
/// and again on `Guard::drop`).
pub fn shutdown() {
    ENABLED.store(false, Ordering::Relaxed);
    let logger = RUNTIME.lock().ok().and_then(|mut slot| slot.take());
    if let Some(logger) = logger {
        logger.close();
    }
}

/// Records an instantaneous milestone. Zero work when debug mode is off.
#[inline(always)]
pub fn mark(name: &'static str) {
    if enabled() {
        emit_global("mark", name, None, None, None);
    }
}

/// Starts a timed span that always logs when finished or dropped. Does not read the clock when
/// debug mode is off.
#[inline(always)]
pub fn span(name: &'static str) -> Span {
    Span {
        name,
        start: enabled().then(Instant::now),
        threshold_us: 0,
    }
}

/// Starts a timed span that logs a `slow` event only if its duration reaches `threshold_us`.
/// Does not read the clock when debug mode is off.
#[inline(always)]
pub fn slow_span(name: &'static str, threshold_us: u64) -> Span {
    Span {
        name,
        start: enabled().then(Instant::now),
        threshold_us: threshold_us.max(1),
    }
}

pub struct Span {
    name: &'static str,
    start: Option<Instant>,
    threshold_us: u64,
}

impl Span {
    /// Finishes the span and attaches a lazily formatted detail string. The closure runs only
    /// when debug mode is enabled and (for `slow_span`) the duration met the threshold.
    #[inline(always)]
    pub fn finish_with(mut self, detail: impl FnOnce() -> String) {
        if let Some(start) = self.start.take()
            && let Some((dur_us, is_slow)) = check_span(start, self.threshold_us)
        {
            emit_span(self.name, dur_us, is_slow, Some(detail()));
        }
    }
}

impl Drop for Span {
    #[inline(always)]
    fn drop(&mut self) {
        if let Some(start) = self.start.take() {
            finish_span_plain(self.name, start, self.threshold_us);
        }
    }
}

#[cold]
#[inline(never)]
fn check_span(start: Instant, threshold_us: u64) -> Option<(u64, bool)> {
    let dur_us = elapsed_us(start);
    if threshold_us == 0 {
        Some((dur_us, false))
    } else if dur_us >= threshold_us {
        Some((dur_us, true))
    } else {
        None
    }
}

#[cold]
#[inline(never)]
fn emit_span(name: &'static str, dur_us: u64, is_slow: bool, detail: Option<String>) {
    emit_global(if is_slow { "slow" } else { "span" }, name, Some(dur_us), None, detail);
}

#[cold]
#[inline(never)]
fn finish_span_plain(name: &'static str, start: Instant, threshold_us: u64) {
    if let Some((dur_us, is_slow)) = check_span(start, threshold_us) {
        emit_span(name, dur_us, is_slow, None);
    }
}

/// Lightweight frame timer paired with [`FrameStats`]. Holds `None` when debug mode is off so
/// hot paint loops avoid `Instant::now`.
pub struct FrameTimer(Option<Instant>);

#[inline(always)]
pub fn start_frame() -> FrameTimer {
    FrameTimer(enabled().then(Instant::now))
}

/// Aggregates high-frequency paint/render timings so 1000 Hz pointer drags never spam disk.
/// Individual frames at or above `threshold_us` emit a `slow` event immediately; overall counts,
/// total time, and worst frame emit as a `summary` every [`FRAME_SUMMARY_INTERVAL`] frames and
/// on `Drop`.
pub struct FrameStats {
    name: &'static str,
    threshold_us: u64,
    pub(super) count: u64,
    pub(super) slow_count: u64,
    total_us: u64,
    pub(super) max_us: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SummaryFields {
    count: u64,
    slow_count: u64,
    total_us: u64,
    max_us: u64,
}

impl FrameStats {
    pub const fn new(name: &'static str) -> Self {
        Self::with_threshold(name, SLOW_FRAME_US)
    }

    pub const fn with_threshold(name: &'static str, threshold_us: u64) -> Self {
        Self {
            name,
            threshold_us,
            count: 0,
            slow_count: 0,
            total_us: 0,
            max_us: 0,
        }
    }

    #[inline(always)]
    pub fn record_with(&mut self, timer: FrameTimer, detail: impl FnOnce() -> String) {
        if let Some(start) = timer.0
            && let Some(dur_us) = self.record_sample_check(start)
        {
            emit_span(self.name, dur_us, true, Some(detail()));
        }
    }

    #[cold]
    #[inline(never)]
    fn record_sample_check(&mut self, start: Instant) -> Option<u64> {
        let dur_us = elapsed_us(start);
        let (is_slow, summary) = self.ingest(dur_us);
        if let Some(summary) = summary {
            emit_global("summary", self.name, None, Some(summary), None);
        }
        is_slow.then_some(dur_us)
    }

    fn ingest(&mut self, dur_us: u64) -> (bool, Option<SummaryFields>) {
        self.count += 1;
        self.total_us = self.total_us.saturating_add(dur_us);
        if dur_us > self.max_us {
            self.max_us = dur_us;
        }
        let is_slow = dur_us >= self.threshold_us;
        if is_slow {
            self.slow_count += 1;
        }
        let summary = (self.count >= FRAME_SUMMARY_INTERVAL).then(|| self.take_summary());
        (is_slow, summary)
    }

    fn take_summary(&mut self) -> SummaryFields {
        let summary = SummaryFields {
            count: self.count,
            slow_count: self.slow_count,
            total_us: self.total_us,
            max_us: self.max_us,
        };
        self.count = 0;
        self.slow_count = 0;
        self.total_us = 0;
        self.max_us = 0;
        summary
    }

    #[cold]
    #[inline(never)]
    pub fn flush(&mut self) {
        if self.count == 0 {
            return;
        }
        let summary = self.take_summary();
        emit_global("summary", self.name, None, Some(summary), None);
    }
}

impl Drop for FrameStats {
    #[inline(always)]
    fn drop(&mut self) {
        if self.count > 0 {
            self.flush();
        }
    }
}

#[inline(always)]
pub(super) fn elapsed_us(start: Instant) -> u64 {
    start.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
}

pub(super) fn wall_us() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros()
}

fn absolutize(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        return path;
    }
    std::env::current_dir().map_or(path.clone(), |cwd| cwd.join(&path))
}


#[cold]
#[inline(never)]
fn emit_global(
    kind: &'static str,
    name: &'static str,
    dur_us: Option<u64>,
    summary: Option<SummaryFields>,
    detail: Option<String>,
) {
    if let Ok(guard) = RUNTIME.lock()
        && let Some(logger) = guard.as_ref()
    {
        logger.record(kind, name, dur_us, summary, detail);
    }
}


