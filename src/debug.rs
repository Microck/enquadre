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

use std::{
    collections::VecDeque,
    ffi::OsString,
    fmt::Write as _,
    fs::{File, OpenOptions},
    io::Write as _,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Environment variable set by a `--debug` root process so spawned Enquadre children append to
/// the same JSONL trace file.
pub const ENV_LOG: &str = "ENQUADRE_DEBUG_LOG";

/// Default file name under the platform settings folder (`settings::dir()`).
pub const DEFAULT_FILE_NAME: &str = "debug.jsonl";

/// Companion lock file beside the default `debug.jsonl` so rotation only runs when no other
/// Enquadre process is actively writing to it.
const DEFAULT_LOCK_NAME: &str = "debug.lock";

/// Frame-time threshold (8 ms, roughly one 120 Hz frame) for emitting an immediate `slow` event.
pub const SLOW_FRAME_US: u64 = 8_000;

/// Settings/disk I/O threshold (2 ms) for surfacing unexpected filesystem stalls without noise.
pub const SLOW_IO_US: u64 = 2_000;

/// Rotate the default `debug.jsonl` to `debug.prev.jsonl` on a fresh root `--debug` launch
/// once it reaches 16 MiB so long-term daily use stays bounded.
const ROTATE_BYTES: u64 = 16 * 1024 * 1024;

/// Bounded queue depth between producer threads and the background file writer. Overflow drops
/// events and increments `DROPPED` rather than stalling the UI thread.
const CHANNEL_CAP: usize = 2048;

/// Maximum time buffered lines sit in memory before flushing during sparse activity.
const FLUSH_INTERVAL: Duration = Duration::from_millis(250);

/// Target upper bound per `write_all` syscall. Keeping multi-line batches within one 4 KiB page
/// avoids torn lines when multiple Enquadre processes append concurrently (`O_APPEND` /
/// `FILE_APPEND_DATA`).
const FLUSH_CHUNK_BYTES: usize = 4096;

/// Emit and reset hot-loop `FrameStats` summaries every N frames in addition to `Drop`, so
/// long-lived editor windows still record cadence even if force-closed.
const FRAME_SUMMARY_INTERVAL: u64 = 500;

static ENABLED: AtomicBool = AtomicBool::new(false);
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
    count: u64,
    slow_count: u64,
    total_us: u64,
    max_us: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SummaryFields {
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
fn elapsed_us(start: Instant) -> u64 {
    start.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
}

fn wall_us() -> u128 {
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

/// Acquires a shared lock on `lock_path` for the lifetime of an active logger, and when
/// `allow_rotate` is true, rotates `path` to `debug.prev.jsonl` first only if an exclusive lock
/// proves no other Enquadre process is currently writing to it.
fn acquire_log_lock(path: &Path, lock_path: &Path, allow_rotate: bool, limit: u64) -> Option<File> {
    if let Some(parent) = lock_path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock_path)
        .ok()?;
    if allow_rotate && lock_file.try_lock().is_ok() {
        if std::fs::metadata(path).is_ok_and(|meta| meta.len() >= limit) {
            let prev = path.with_file_name("debug.prev.jsonl");
            // Windows refuses rename over an existing destination.
            let _ = std::fs::remove_file(&prev);
            let _ = std::fs::rename(path, &prev);
        }
        // Release exclusive lock before acquiring shared lock so other processes (like spawned
        // children) can join; Windows does not allow downgrading an exclusive lock in place.
        let _ = lock_file.unlock();
    }
    // Blocking shared lock waits only microseconds if another process is mid-rotation, ensuring
    // every active logger holds the shared lock before opening `path`.
    let _ = lock_file.lock_shared();
    Some(lock_file)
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

struct Event {
    ts_us: u128,
    mono_us: u64,
    kind: &'static str,
    name: &'static str,
    dur_us: Option<u64>,
    summary: Option<SummaryFields>,
    count: Option<u64>,
    detail: Option<String>,
}

struct WriterMeta {
    pid: u32,
    role: &'static str,
    origin: Instant,
}

struct QueueState {
    events: VecDeque<Event>,
    dropped: u64,
    closed: bool,
    capacity: usize,
}

struct SharedQueue {
    state: Mutex<QueueState>,
    wake: Condvar,
}

struct Logger {
    queue: Arc<SharedQueue>,
    handle: Option<JoinHandle<()>>,
    origin: Instant,
    /// Shared lock on `debug.lock` held until the writer thread finishes flushing and exits.
    _lock: Option<File>,
}

impl Logger {
    #[cfg(test)]
    fn open(path: &Path, role: &'static str) -> std::io::Result<Self> {
        Self::open_with_options(path, role, CHANNEL_CAP, None, false, ROTATE_BYTES, false)
    }

    fn open_managed(
        path: &Path,
        role: &'static str,
        lock_path: Option<&Path>,
        allow_rotate: bool,
    ) -> std::io::Result<Self> {
        Self::open_with_options(path, role, CHANNEL_CAP, lock_path, allow_rotate, ROTATE_BYTES, true)
    }

    #[cfg(test)]
    fn open_with_cap(path: &Path, role: &'static str, capacity: usize) -> std::io::Result<Self> {
        Self::open_with_options(path, role, capacity, None, false, ROTATE_BYTES, false)
    }

    fn open_with_options(
        path: &Path,
        role: &'static str,
        capacity: usize,
        lock_path: Option<&Path>,
        allow_rotate: bool,
        rotate_bytes: u64,
        disable_global_on_error: bool,
    ) -> std::io::Result<Self> {
        let lock = lock_path.and_then(|lp| acquire_log_lock(path, lp, allow_rotate, rotate_bytes));
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Self::from_file(file, path, role, capacity, lock, disable_global_on_error)
    }

    fn from_file(
        file: File,
        path: &Path,
        role: &'static str,
        capacity: usize,
        lock: Option<File>,
        disable_global_on_error: bool,
    ) -> std::io::Result<Self> {
        let origin = Instant::now();
        let pid = std::process::id();
        let queue = Arc::new(SharedQueue {
            state: Mutex::new(QueueState {
                events: VecDeque::with_capacity(capacity.min(256)),
                dropped: 0,
                closed: false,
                capacity,
            }),
            wake: Condvar::new(),
        });
        let meta = WriterMeta { pid, role, origin };
        let worker_queue = Arc::clone(&queue);
        let handle = thread::Builder::new()
            .name("enquadre-debug".into())
            .spawn(move || writer_loop(worker_queue, file, meta, disable_global_on_error))?;

        let logger = Self {
            queue,
            handle: Some(handle),
            origin,
            _lock: lock,
        };
        logger.record(
            "session",
            "start",
            None,
            None,
            Some(format!(
                "v={} os={} arch={} log={}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                path.display()
            )),
        );
        Ok(logger)
    }

    fn record(
        &self,
        kind: &'static str,
        name: &'static str,
        dur_us: Option<u64>,
        summary: Option<SummaryFields>,
        detail: Option<String>,
    ) {
        let Ok(mut state) = self.queue.state.lock() else {
            return;
        };
        if state.closed {
            return;
        }
        if state.events.len() >= state.capacity {
            state.dropped = state.dropped.saturating_add(1);
            return;
        }
        let was_empty = state.events.is_empty();
        state.events.push_back(Event {
            ts_us: wall_us(),
            mono_us: elapsed_us(self.origin),
            kind,
            name,
            dur_us,
            summary,
            count: None,
            detail,
        });
        if was_empty {
            self.queue.wake.notify_one();
        }
    }

    /// Marks the queue closed so the writer thread drains every queued event, records
    /// `session`/`end`, flushes disk buffers, and exits cleanly.
    fn close(mut self) {
        if let Ok(mut state) = self.queue.state.lock() {
            state.closed = true;
            self.queue.wake.notify_one();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        if let Some(lock) = self._lock.take() {
            let _ = lock.unlock();
        }
    }
}

fn writer_loop(
    queue: Arc<SharedQueue>,
    mut file: File,
    meta: WriterMeta,
    disable_global_on_error: bool,
) {
    let mut buf = Vec::with_capacity(FLUSH_CHUNK_BYTES);
    let mut line = String::with_capacity(256);
    let mut batch = VecDeque::new();
    let mut flush_deadline: Option<Instant> = None;

    let run = (|| -> std::io::Result<()> {
        loop {
            let (dropped, closed) = {
                let Ok(mut state) = queue.state.lock() else {
                    break;
                };
                while state.events.is_empty() && state.dropped == 0 && !state.closed {
                    if let Some(deadline) = flush_deadline {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            break;
                        }
                        let Ok((next, wait)) = queue.wake.wait_timeout(state, remaining) else {
                            return Ok(());
                        };
                        state = next;
                        if wait.timed_out() {
                            break;
                        }
                    } else {
                        // Nothing buffered: sleep with zero timer wakeups while the tray is idle.
                        let Ok(next) = queue.wake.wait(state) else {
                            return Ok(());
                        };
                        state = next;
                    }
                }
                std::mem::swap(&mut batch, &mut state.events);
                let dropped = std::mem::take(&mut state.dropped);
                (dropped, state.closed)
            };

            if dropped > 0 {
                emit_dropped(dropped, &meta, &mut line, &mut buf, &mut flush_deadline, &mut file)?;
            }
            while let Some(event) = batch.pop_front() {
                format_event(&event, &meta, &mut line);
                push_line(&mut buf, &mut flush_deadline, &mut file, line.as_bytes())?;
            }
            if flush_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                flush_buf(&mut buf, &mut flush_deadline, &mut file)?;
            }
            if closed {
                let uptime = elapsed_us(meta.origin);
                let end = Event {
                    ts_us: wall_us(),
                    mono_us: uptime,
                    kind: "session",
                    name: "end",
                    dur_us: Some(uptime),
                    summary: None,
                    count: None,
                    detail: None,
                };
                format_event(&end, &meta, &mut line);
                push_line(&mut buf, &mut flush_deadline, &mut file, line.as_bytes())?;
                flush_buf(&mut buf, &mut flush_deadline, &mut file)?;
                file.flush()?;
                break;
            }
        }
        Ok(())
    })();

    if let Err(error) = run {
        if disable_global_on_error {
            ENABLED.store(false, Ordering::Relaxed);
        }
        if let Ok(mut state) = queue.state.lock() {
            state.closed = true;
            state.events.clear();
        }
        eprintln!("Enquadre debug: stopping after write error: {error}");
    }
}

fn emit_dropped(
    count: u64,
    meta: &WriterMeta,
    line: &mut String,
    buf: &mut Vec<u8>,
    flush_deadline: &mut Option<Instant>,
    file: &mut File,
) -> std::io::Result<()> {
    let event = Event {
        ts_us: wall_us(),
        mono_us: elapsed_us(meta.origin),
        kind: "dropped",
        name: "channel_full",
        dur_us: None,
        summary: None,
        count: Some(count),
        detail: None,
    };
    format_event(&event, meta, line);
    push_line(buf, flush_deadline, file, line.as_bytes())
}

fn push_line(
    buf: &mut Vec<u8>,
    flush_deadline: &mut Option<Instant>,
    file: &mut File,
    line: &[u8],
) -> std::io::Result<()> {
    if !buf.is_empty() && buf.len() + line.len() > FLUSH_CHUNK_BYTES {
        flush_buf(buf, flush_deadline, file)?;
    }
    if buf.is_empty() {
        *flush_deadline = Some(Instant::now() + FLUSH_INTERVAL);
    }
    buf.extend_from_slice(line);
    if buf.len() >= FLUSH_CHUNK_BYTES {
        flush_buf(buf, flush_deadline, file)?;
    }
    Ok(())
}

fn flush_buf(
    buf: &mut Vec<u8>,
    flush_deadline: &mut Option<Instant>,
    file: &mut File,
) -> std::io::Result<()> {
    if !buf.is_empty() {
        file.write_all(buf)?;
        buf.clear();
    }
    *flush_deadline = None;
    Ok(())
}

fn format_event(event: &Event, meta: &WriterMeta, out: &mut String) {
    out.clear();
    let _ = write!(
        out,
        r#"{{"ts_us":{},"mono_us":{},"pid":{},"role":"#,
        event.ts_us, event.mono_us, meta.pid
    );
    push_json_str(out, meta.role);
    out.push_str(r#","kind":"#);
    push_json_str(out, event.kind);
    out.push_str(r#","name":"#);
    push_json_str(out, event.name);
    if let Some(dur_us) = event.dur_us {
        let _ = write!(out, r#","dur_us":{dur_us}"#);
    }
    if let Some(count) = event.count {
        let _ = write!(out, r#","count":{count}"#);
    }
    if let Some(summary) = event.summary {
        let _ = write!(
            out,
            r#","count":{},"slow_count":{},"total_us":{},"max_us":{}"#,
            summary.count, summary.slow_count, summary.total_us, summary.max_us
        );
    }
    if let Some(detail) = &event.detail {
        out.push_str(r#","detail":"#);
        push_json_str(out, detail);
    }
    out.push_str("}\n");
}

fn push_json_str(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str(r#"\""#),
            '\\' => out.push_str(r#"\\"#),
            '\n' => out.push_str(r#"\n"#),
            '\r' => out.push_str(r#"\r"#),
            '\t' => out.push_str(r#"\t"#),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nonce = wall_us();
        let dir = std::env::temp_dir().join(format!("enquadre-debug-{tag}-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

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
}
