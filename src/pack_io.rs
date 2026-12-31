//! Shared subprocess, HTTPS download, SHA-256 verification, and atomic staging utilities
//! used by `paddle`, `pii::pack`, and Linux `ocr`.

use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub fn command(path: impl AsRef<Path>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(path.as_ref());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(windows)]
pub fn windows_system_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
        .join("System32")
}

pub fn system_tool(name: &str) -> PathBuf {
    #[cfg(windows)]
    return windows_system_dir().join(format!("{name}.exe"));
    #[cfg(target_os = "macos")]
    return Path::new("/usr/bin").join(name);
    #[cfg(target_os = "linux")]
    PathBuf::from(name)
}

pub struct ChildOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs a subprocess with optional stdin bytes and pipe readers while polling `cancel` every
/// `poll_ms` ms. Always kills/waits the child and joins all I/O threads on cancellation or error.
pub fn run_child_cancellable(
    mut cmd: Command,
    stdin_bytes: Option<Vec<u8>>,
    capture_stdout: bool,
    capture_stderr: bool,
    poll_ms: u64,
    cancel: Option<&AtomicBool>,
) -> io::Result<ChildOutput> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "Cancelled."));
    }
    cmd.stdin(if stdin_bytes.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(if capture_stdout { Stdio::piped() } else { Stdio::null() })
        .stderr(if capture_stderr { Stdio::piped() } else { Stdio::null() });

    let mut child = cmd.spawn()?;

    let write_thread = stdin_bytes.map(|bytes| {
        let mut stdin = child.stdin.take();
        std::thread::spawn(move || {
            if let Some(mut s) = stdin.take() {
                let _ = s.write_all(&bytes);
                let _ = s.flush();
            }
        })
    });

    let stdout_thread = if capture_stdout {
        let mut pipe = child.stdout.take();
        Some(std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe.take() {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        }))
    } else {
        None
    };

    let stderr_thread = if capture_stderr {
        let mut pipe = child.stderr.take();
        Some(std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe.take() {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        }))
    } else {
        None
    };

    let cleanup = |child: &mut std::process::Child,
                   wt: Option<std::thread::JoinHandle<()>>,
                   ot: Option<std::thread::JoinHandle<Vec<u8>>>,
                   et: Option<std::thread::JoinHandle<Vec<u8>>>| {
        let _ = child.kill();
        let _ = child.wait();
        if let Some(t) = wt {
            let _ = t.join();
        }
        if let Some(t) = ot {
            let _ = t.join();
        }
        if let Some(t) = et {
            let _ = t.join();
        }
    };

    let status = loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            cleanup(&mut child, write_thread, stdout_thread, stderr_thread);
            return Err(io::Error::new(io::ErrorKind::Interrupted, "Cancelled."));
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(poll_ms)),
            Err(e) => {
                cleanup(&mut child, write_thread, stdout_thread, stderr_thread);
                return Err(e);
            }
        }
    };

    if let Some(t) = write_thread {
        let _ = t.join();
    }
    let stdout = stdout_thread
        .and_then(|t| t.join().ok())
        .unwrap_or_default();
    let stderr = stderr_thread
        .and_then(|t| t.join().ok())
        .unwrap_or_default();

    Ok(ChildOutput {
        status,
        stdout,
        stderr,
    })
}

pub fn download_file(
    url: &str,
    path: &Path,
    max_bytes: usize,
    cancel: Option<&AtomicBool>,
) -> io::Result<()> {
    let mut cmd = command(system_tool("curl"));
    cmd.args([
        "-q",
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        "180",
        "--max-filesize",
        &max_bytes.to_string(),
        "--output",
    ])
    .arg(path)
    .arg(url);

    let out = run_child_cancellable(cmd, None, false, false, 50, cancel).map_err(|e| {
        if e.kind() == io::ErrorKind::Interrupted {
            io::Error::new(io::ErrorKind::Interrupted, "Download cancelled.")
        } else {
            e
        }
    })?;
    if !out.status.success() {
        return Err(io::Error::other(
            "Download failed. Check your connection and retry.",
        ));
    }
    Ok(())
}

pub fn download_verified(
    url: &str,
    path: &Path,
    exact_bytes: Option<usize>,
    max_bytes: usize,
    expected_sha256: &str,
    cancel: Option<&AtomicBool>,
) -> io::Result<()> {
    download_file(url, path, max_bytes, cancel)?;
    let mut file = fs::File::open(path)?;
    let mut digest = Sha256::new();
    let copied = io::copy(&mut file, &mut digest)?;
    if exact_bytes.is_some_and(|b| copied != b as u64) {
        return Err(io::Error::other(
            "Downloaded file size did not match. Retry the download.",
        ));
    }
    if format!("{:x}", digest.finalize()) != expected_sha256 {
        return Err(io::Error::other(
            "Downloaded file failed verification. Retry the download.",
        ));
    }
    Ok(())
}

pub fn unpack_tar(archive: &Path, dest: &Path) -> io::Result<bool> {
    Ok(command(system_tool("tar"))
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(dest)
        .status()?
        .success())
}

pub fn commit_staged_dir(
    stage: tempfile::TempDir,
    dest: &Path,
    ready: impl Fn() -> bool,
) -> io::Result<()> {
    if dest.exists() && !ready() {
        let _ = fs::remove_dir_all(dest);
    }
    match fs::rename(stage.path(), dest) {
        Ok(()) => {
            let _ = stage.keep();
            Ok(())
        }
        Err(_) if ready() => Ok(()),
        Err(error) => Err(error),
    }
}
