//! Optional PII NER model pack (`newmean-ai/pii-small` Q4, Apache-2.0) and pure-Rust
//! `enquadre-pii` helper management. Mirrors `src/paddle.rs` with HTTPS-only `curl`,
//! exact byte-count + SHA-256 verification, tempdir staging, and atomic directory publish.

use crate::ocr::{OcrBox, OcrChar, OcrLine, OcrResult, OcrWord};
use crate::pii::detect::{PiiBox, PiiCategory, PiiSpan};
use image::RgbaImage;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const HF_COMMIT: &str = "8bc82e6df72c0066f959ebac8e61512500cb69cb";
const MODEL_DIR_NAME: &str = "pii-newmean-small-q4";
const MAX_HELPER_ARCHIVE_BYTES: usize = 16 * 1024 * 1024;
const MAX_SUMS_BYTES: usize = 64 * 1024;

struct ModelFile {
    remote_path: &'static str,
    local_name: &'static str,
    bytes: usize,
    sha256: &'static str,
}

const MODEL_FILES: &[ModelFile] = &[
    ModelFile {
        remote_path: "onnx/model_q4.onnx",
        local_name: "model_q4.onnx",
        bytes: 7_112_241,
        sha256: "1cbd7e8e4d840db3d919838fc9dc4496a324af40016508faf71ba2d001ad9e4d",
    },
    ModelFile {
        remote_path: "tokenizer.json",
        local_name: "tokenizer.json",
        bytes: 2_554_906,
        sha256: "547c77a3f8f9ef1373006affb044bc8d487868a11e3cd199e72e6ba2266969fa",
    },
    ModelFile {
        remote_path: "config.json",
        local_name: "config.json",
        bytes: 1_345,
        sha256: "2edd6c489a50d444a7362f17252e0ade2a71786279fa267dec85b58aa2e2b391",
    },
    ModelFile {
        remote_path: "LICENSE",
        local_name: "LICENSE",
        bytes: 11_358,
        sha256: "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
    },
    ModelFile {
        remote_path: "NOTICE",
        local_name: "NOTICE",
        bytes: 4_013,
        sha256: "53b56986ca2a82e84b5a389df228e942d5c0dee1c6b30dee82c51988a9b99e19",
    },
];

#[derive(Clone, Copy, Debug)]
pub struct Package {
    target: &'static str,
}

/// Returns the downloadable PII pack descriptor for this platform, or `None` on Flatpak
/// (which has no network permission) and unsupported architectures.
pub fn package() -> Option<Package> {
    #[cfg(target_os = "linux")]
    if crate::update::install_method() == crate::update::InstallMethod::Flatpak {
        return None;
    }
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "windows-x64",
        ("windows", "aarch64") => "windows-arm64",
        ("macos", "aarch64") => "macos-arm64",
        ("macos", "x86_64") => "macos-x64",
        ("linux", "aarch64") if cfg!(target_env = "gnu") => "linux-arm64",
        ("linux", "x86_64") if cfg!(target_env = "gnu") => "linux-amd64",
        _ => return None,
    };
    Some(Package { target })
}

pub fn model_folder() -> PathBuf {
    crate::settings::file().with_file_name(MODEL_DIR_NAME)
}

pub fn model_installed() -> bool {
    let dir = model_folder();
    MODEL_FILES.iter().all(|f| dir.join(f.local_name).is_file())
}

fn command(path: impl AsRef<Path>) -> Command {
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
fn windows_system_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
        .join("System32")
}

fn system_tool(name: &str) -> PathBuf {
    #[cfg(windows)]
    return windows_system_dir().join(format!("{name}.exe"));
    #[cfg(target_os = "macos")]
    return Path::new("/usr/bin").join(name);
    #[cfg(target_os = "linux")]
    PathBuf::from(name)
}

fn run_curl(url: &str, path: &Path, max_bytes: usize, cancel: Option<&AtomicBool>) -> io::Result<()> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "Download cancelled."));
    }
    let mut child = command(system_tool("curl"))
        .args([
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
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::Interrupted, "Download cancelled."));
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(io::Error::other(
                    "Download failed. Check your connection and retry.",
                ));
            }
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn download_verified(
    url: &str,
    path: &Path,
    exact_bytes: Option<usize>,
    max_bytes: usize,
    expected_sha256: &str,
    cancel: Option<&AtomicBool>,
) -> io::Result<()> {
    run_curl(url, path, max_bytes, cancel)?;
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

impl Package {
    fn helper_stem(&self) -> String {
        format!("enquadre-pii-{}-{}", env!("CARGO_PKG_VERSION"), self.target)
    }

    fn helper_folder(&self) -> PathBuf {
        crate::settings::file().with_file_name(self.helper_stem())
    }

    pub fn installed(&self) -> bool {
        model_installed() && find_local_helper(Some(&self.helper_folder())).is_some()
    }

    pub fn has_files(&self) -> bool {
        model_folder().exists() || self.helper_folder().exists()
    }

    /// Downloads and verifies the model pack and, if not already bundled beside Enquadre,
    /// the signed `enquadre-pii` helper binary.
    pub fn install(&self, cancel: Option<&AtomicBool>) -> Result<(), String> {
        let _lock = PackLock::acquire()?;
        self.install_model(cancel)?;
        self.helper_executable(true, cancel)?;
        Ok(())
    }

    pub fn download_size_mb(&self) -> f64 {
        let bytes: usize = MODEL_FILES.iter().map(|f| f.bytes).sum();
        bytes as f64 / 1e6
    }

    pub fn label(&self, installed: bool) -> String {
        if installed {
            return "Use PII model".into();
        }
        format!("Download PII model ({:.1} MB)", self.download_size_mb())
    }

    /// Downloads and verifies the pinned `newmean-ai/pii-small` Q4 model pack atomically.
    pub fn install_model(&self, cancel: Option<&AtomicBool>) -> Result<PathBuf, String> {
        let folder = model_folder();
        if model_installed() {
            return Ok(folder);
        }
        let parent = folder.parent().ok_or("Settings directory is unavailable.")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let stage = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
        let root = stage.path().to_path_buf();
        for file in MODEL_FILES {
            let url = format!(
                "https://huggingface.co/newmean-ai/pii-small/resolve/{HF_COMMIT}/{}",
                file.remote_path
            );
            download_verified(
                &url,
                &root.join(file.local_name),
                Some(file.bytes),
                file.bytes,
                file.sha256,
                cancel,
            )
            .map_err(|e| e.to_string())?;
        }
        commit_staged_dir(stage, &folder, model_installed).map_err(|e| e.to_string())?;
        Ok(folder)
    }

    /// Removes the installed PII model pack and any downloaded helper folder.
    pub fn remove(&self) -> Result<(), String> {
        let _lock = PackLock::acquire()?;
        let folder = model_folder();
        if folder.exists() {
            fs::remove_dir_all(&folder).map_err(|e| e.to_string())?;
        }
        let helper_dir = self.helper_folder();
        if helper_dir.exists() {
            fs::remove_dir_all(&helper_dir).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Resolves `enquadre-pii` beside `Enquadre`, via `ENQUADRE_PII_BIN`, in the settings
    /// folder, or (when `allow_download` is true on a signed release) downloads it.
    pub fn helper_executable(&self, allow_download: bool, cancel: Option<&AtomicBool>) -> Result<PathBuf, String> {
        if let Some(found) = find_local_helper(Some(&self.helper_folder())) {
            return Ok(found);
        }
        if !allow_download {
            return Err("PII helper is not installed.".into());
        }
        self.download_helper(cancel).map_err(|e| e.to_string())
    }

    fn download_helper(&self, cancel: Option<&AtomicBool>) -> io::Result<PathBuf> {
        let pubkey = crate::update::embedded_public_key().ok_or_else(|| {
            io::Error::other("PII helper is missing next to Enquadre and no release signing key is embedded.")
        })?;
        let version = crate::update::Version::parse(env!("CARGO_PKG_VERSION"))
            .ok_or_else(|| io::Error::other("Invalid Enquadre version."))?;
        let folder = self.helper_folder();
        let bin_name = format!("enquadre-pii{}", std::env::consts::EXE_SUFFIX);
        let installed_bin = folder.join(&bin_name);
        if installed_bin.is_file() {
            return Ok(installed_bin);
        }
        let parent = folder.parent().ok_or_else(|| io::Error::other("Missing settings folder."))?;
        fs::create_dir_all(parent)?;
        let stage = tempfile::tempdir_in(parent)?;
        let root = stage.path().to_path_buf();

        let base = format!("https://github.com/Microck/enquadre/releases/download/v{version}");
        let sums_path = root.join("SHA256SUMS.txt");
        let sig_path = root.join("SHA256SUMS.txt.minisig");
        run_curl(&format!("{base}/SHA256SUMS.txt"), &sums_path, MAX_SUMS_BYTES, cancel)?;
        run_curl(&format!("{base}/SHA256SUMS.txt.minisig"), &sig_path, MAX_SUMS_BYTES, cancel)?;
        let sums_text = fs::read_to_string(&sums_path)?;
        let sig_text = fs::read_to_string(&sig_path)?;

        let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
        let asset = format!("{}.{ext}", self.helper_stem());
        let expected_sha = crate::update::verify_signed_sums(pubkey, &version, &sums_text, &sig_text, &asset)
            .map_err(io::Error::other)?;

        let archive = root.join(&asset);
        download_verified(&format!("{base}/{asset}"), &archive, None, MAX_HELPER_ARCHIVE_BYTES, &expected_sha, cancel)?;
        if !command(system_tool("tar"))
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&root)
            .status()?
            .success()
            || !root.join(&bin_name).is_file()
        {
            return Err(io::Error::other("Could not unpack the PII helper."));
        }
        let _ = fs::remove_file(&archive);
        let _ = fs::remove_file(&sums_path);
        let _ = fs::remove_file(&sig_path);
        commit_staged_dir(stage, &folder, || installed_bin.is_file())?;
        Ok(installed_bin)
    }
}

fn commit_staged_dir(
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

/// Looks for an already-available `enquadre-pii` executable without network access:
/// `ENQUADRE_PII_BIN`, sibling of `current_exe()`, or optional `installed_dir`.
pub fn find_local_helper(installed_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(env_bin) = std::env::var_os("ENQUADRE_PII_BIN") {
        let p = PathBuf::from(env_bin);
        if p.is_file() {
            return Some(p);
        }
    }
    let bin_name = format!("enquadre-pii{}", std::env::consts::EXE_SUFFIX);
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(&bin_name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    if let Some(dir) = installed_dir {
        let path = dir.join(&bin_name);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

pub struct HelperOutput {
    pub ocr: Option<OcrResult>,
    pub ner_spans: Vec<PiiSpan>,
    pub qr_boxes: Vec<PiiBox>,
}

/// Invokes `enquadre-pii` with a JSON header line + raw PNG bytes over stdin (no unredacted
/// temp PNG is written to disk).
pub fn run_helper(
    helper: &Path,
    image: &RgbaImage,
    model_dir: Option<&Path>,
    paddle_models: Option<&Path>,
    text: Option<&str>,
    cancel: Option<&AtomicBool>,
) -> Result<HelperOutput, String> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err("Scan cancelled.".into());
    }
    let mut png = Vec::new();
    crate::render::write_png(image, &mut png).map_err(|e| e.to_string())?;
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err("Scan cancelled.".into());
    }
    let header = serde_json::json!({
        "version": 1,
        "model_dir": model_dir.and_then(|p| p.to_str()),
        "paddle_models": paddle_models.and_then(|p| p.to_str()),
        "text": text,
        "png_bytes": png.len(),
    });
    let mut header_line = serde_json::to_string(&header).map_err(|e| e.to_string())?;
    header_line.push('\n');

    let mut child = command(helper)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start PII helper: {e}"))?;

    let mut stdin = child.stdin.take().ok_or("PII helper stdin unavailable.")?;
    let write_thread = std::thread::spawn(move || -> io::Result<()> {
        stdin.write_all(header_line.as_bytes())?;
        stdin.write_all(&png)?;
        stdin.flush()?;
        Ok(())
    });

    // Read stdout/stderr in parallel so large JSON responses never deadlock on pipe buffers.
    let mut stdout_pipe = child.stdout.take().ok_or("PII helper stdout unavailable.")?;
    let mut stderr_pipe = child.stderr.take().ok_or("PII helper stderr unavailable.")?;
    let stdout_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        buf
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        buf
    });

    let status = loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = write_thread.join();
            let _ = stdout_thread.join();
            let _ = stderr_thread.join();
            return Err("Scan cancelled.".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => return Err(format!("PII helper failed: {e}")),
        }
    };

    let _ = write_thread.join();
    let stdout = stdout_thread.join().unwrap_or_default();
    let stderr = stderr_thread.join().unwrap_or_default();
    if !status.success() {
        let msg = String::from_utf8_lossy(&stderr);
        let msg = msg.trim();
        return Err(if msg.is_empty() {
            "PII helper failed to analyze the capture.".into()
        } else {
            msg.to_owned()
        });
    }

    parse_helper_response(&stdout)
}

fn parse_box(v: &serde_json::Value) -> Option<OcrBox> {
    let arr = v.as_array()?;
    if arr.len() != 4 {
        return None;
    }
    let b = OcrBox {
        x0: arr[0].as_f64()? as f32,
        y0: arr[1].as_f64()? as f32,
        x1: arr[2].as_f64()? as f32,
        y1: arr[3].as_f64()? as f32,
    };
    b.is_valid().then_some(b)
}

fn parse_helper_response(bytes: &[u8]) -> Result<HelperOutput, String> {
    let val: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("Invalid PII helper response: {e}"))?;

    let ocr = val.get("ocr").and_then(|o| {
        let width = o.get("width")?.as_u64()? as u32;
        let height = o.get("height")?.as_u64()? as u32;
        let mut lines = Vec::new();
        for line in o.get("lines")?.as_array()? {
            let text = line.get("text")?.as_str()?.to_owned();
            let bbox = parse_box(line.get("bbox")?)?;
            let confidence = line.get("confidence").and_then(|c| c.as_f64()).map(|c| c as f32);
            let mut words = Vec::new();
            if let Some(w_arr) = line.get("words").and_then(|w| w.as_array()) {
                for w in w_arr {
                    let Some(wtext) = w.get("text").and_then(|t| t.as_str()) else { continue };
                    let Some(wbbox) = w.get("bbox").and_then(parse_box) else { continue };
                    let wconf = w.get("confidence").and_then(|c| c.as_f64()).map(|c| c as f32);
                    let mut chars = Vec::new();
                    if let Some(c_arr) = w.get("chars").and_then(|c| c.as_array()) {
                        for c in c_arr {
                            if let (Some(ch), Some(cb)) = (
                                c.get("ch").and_then(|t| t.as_str()).and_then(|s| s.chars().next()),
                                c.get("bbox").and_then(parse_box),
                            ) {
                                chars.push(OcrChar {
                                    ch,
                                    bbox: cb,
                                    confidence: wconf,
                                });
                            }
                        }
                    }
                    words.push(OcrWord {
                        text: wtext.to_owned(),
                        bbox: wbbox,
                        confidence: wconf,
                        chars,
                    });
                }
            }
            lines.push(OcrLine {
                text,
                bbox,
                confidence,
                words,
            });
        }
        Some(OcrResult { width, height, lines })
    });

    let mut ner_spans = Vec::new();
    if let Some(arr) = val.get("ner_spans").and_then(|s| s.as_array()) {
        for sp in arr {
            if let (Some(start), Some(end), Some(label)) = (
                sp.get("start").and_then(|v| v.as_u64()).map(|v| v as usize),
                sp.get("end").and_then(|v| v.as_u64()).map(|v| v as usize),
                sp.get("label").and_then(|v| v.as_str()),
            ) && let Some(category) = PiiCategory::from_ner_label(label)
            {
                ner_spans.push(PiiSpan {
                    start,
                    end,
                    category,
                    deterministic: false,
                });
            }
        }
    }

    let mut qr_boxes = Vec::new();
    if let Some(arr) = val.get("qr_boxes").and_then(|q| q.as_array()) {
        for b in arr {
            if let Some(bbox) = parse_box(b) {
                qr_boxes.push(PiiBox {
                    bbox,
                    category: PiiCategory::Qr,
                });
            }
        }
    }

    Ok(HelperOutput {
        ocr,
        ner_spans,
        qr_boxes,
    })
}

/// Exclusive cross-process lock held across PII package installs and removals so an editor
/// download and a Settings removal cannot race on model or helper directories.
struct PackLock {
    _file: fs::File,
}

impl PackLock {
    fn acquire() -> Result<Self, String> {
        Self::acquire_at(&crate::settings::file().with_file_name("pii-pack.lock"))
    }

    fn acquire_at(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Could not prepare PII package lock: {e}"))?;
        }
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| format!("Could not open PII package lock: {e}"))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(fs::TryLockError::WouldBlock) => {
                Err("Another PII model install or removal is already in progress.".to_owned())
            }
            Err(fs::TryLockError::Error(err)) => {
                Err(format!("Could not lock PII package state: {err}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_lock_rejects_concurrent_operations_and_releases_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join("pii-pack.lock");
        let first = PackLock::acquire_at(&lock_path).expect("first lock succeeds");
        assert!(PackLock::acquire_at(&lock_path).is_err(), "second lock must fail while held");
        drop(first);
        PackLock::acquire_at(&lock_path).expect("lock succeeds after release");
    }
}
