//! Asynchronous JSONL debug log writer with file-locked rotation and bounded backpressure.

use super::{CHANNEL_CAP, ENABLED, FLUSH_CHUNK_BYTES, FLUSH_INTERVAL, ROTATE_BYTES, SummaryFields, elapsed_us, wall_us};
use std::{
    collections::VecDeque,
    fmt::Write as FmtWrite,
    fs::{File, OpenOptions},
    io::Write,
    path::Path,
    sync::{Arc, Condvar, Mutex, atomic::Ordering},
    thread::{self, JoinHandle},
    time::Instant,
};

/// Acquires a shared lock on `lock_path` for the lifetime of an active logger, and when
/// `allow_rotate` is true, rotates `path` to `debug.prev.jsonl` first only if an exclusive lock
/// proves no other Enquadre process is currently writing to it.
pub(super) fn acquire_log_lock(path: &Path, lock_path: &Path, allow_rotate: bool, limit: u64) -> Option<File> {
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

pub(super) struct QueueState {
    events: VecDeque<Event>,
    dropped: u64,
    pub(super) closed: bool,
    capacity: usize,
}

pub(super) struct SharedQueue {
    pub(super) state: Mutex<QueueState>,
    wake: Condvar,
}

pub(super) struct Logger {
    pub(super) queue: Arc<SharedQueue>,
    handle: Option<JoinHandle<()>>,
    origin: Instant,
    /// Shared lock on `debug.lock` held until the writer thread finishes flushing and exits.
    _lock: Option<File>,
}

impl Logger {
    #[cfg(test)]
    pub(super) fn open(path: &Path, role: &'static str) -> std::io::Result<Self> {
        Self::open_with_options(path, role, CHANNEL_CAP, None, false, ROTATE_BYTES, false)
    }

    pub(super) fn open_managed(
        path: &Path,
        role: &'static str,
        lock_path: Option<&Path>,
        allow_rotate: bool,
    ) -> std::io::Result<Self> {
        Self::open_with_options(path, role, CHANNEL_CAP, lock_path, allow_rotate, ROTATE_BYTES, true)
    }

    #[cfg(test)]
    pub(super) fn open_with_cap(path: &Path, role: &'static str, capacity: usize) -> std::io::Result<Self> {
        Self::open_with_options(path, role, capacity, None, false, ROTATE_BYTES, false)
    }

    pub(super) fn open_with_options(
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

    pub(super) fn from_file(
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

    pub(super) fn record(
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
    pub(super) fn close(mut self) {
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


