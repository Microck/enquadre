//! Optional PII NER model pack (`newmean-ai/pii-small` Q4, Apache-2.0) and pure-Rust
//! `enquadre-pii` helper management, backed by `crate::pack_io`.

use crate::ocr::{OcrBox, OcrChar, OcrLine, OcrResult, OcrWord};
use crate::pack_io::{command, commit_staged_dir, download_file, download_verified, run_child_cancellable, unpack_tar};
use crate::pii::detect::{PiiBox, PiiCategory, PiiSpan};
use image::RgbaImage;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const HF_COMMIT: &str = "8bc82e6df72c0066f959ebac8e61512500cb69cb";
const MODEL_DIR_NAME: &str = "pii-newmean-small-q4";
const HELPER_DIR_PREFIX: &str = "enquadre-pii-";
/// Approximate compressed `enquadre-pii` release archive size (stripped `opt-level = 3`)
/// included in `download_size_mb()` when no sibling helper is installed next to Enquadre.
const ESTIMATED_HELPER_ARCHIVE_BYTES: usize = 3_000_000;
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

fn helper_dirs_in(parent: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| name.starts_with(HELPER_DIR_PREFIX))
        })
        .collect()
}

impl Package {
    fn helper_stem(&self) -> String {
        format!("{HELPER_DIR_PREFIX}{}-{}", env!("CARGO_PKG_VERSION"), self.target)
    }

    fn helper_folder(&self) -> PathBuf {
        crate::settings::file().with_file_name(self.helper_stem())
    }

    pub fn installed(&self) -> bool {
        model_installed() && find_local_helper(Some(&self.helper_folder())).is_some()
    }

    pub fn has_files(&self) -> bool {
        let model = model_folder();
        if model.exists() || self.helper_folder().exists() {
            return true;
        }
        model
            .parent()
            .is_some_and(|parent| !helper_dirs_in(parent).is_empty())
    }

    /// Downloads and verifies the pinned model pack and, when no sibling binary is present beside
    /// Enquadre, the `enquadre-pii` helper verified with `SHA256SUMS.txt.minisig`.
    pub fn install(&self, cancel: Option<&AtomicBool>) -> Result<(), String> {
        let _lock = PackLock::acquire()?;
        self.install_model(cancel)?;
        self.helper_executable(true, cancel)?;
        Ok(())
    }

    pub fn download_size_mb(&self) -> f64 {
        let mut bytes: usize = MODEL_FILES.iter().map(|f| f.bytes).sum();
        if find_local_helper(Some(&self.helper_folder())).is_none() {
            bytes += ESTIMATED_HELPER_ARCHIVE_BYTES;
        }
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
        let parent = folder
            .parent()
            .ok_or("Settings directory is unavailable. Check ENQUADRE_SETTINGS_DIR and retry.")?;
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

    /// Removes the installed PII model pack and all versioned `enquadre-pii-*` helper folders.
    pub fn remove(&self) -> Result<(), String> {
        let _lock = PackLock::acquire()?;
        let folder = model_folder();
        if folder.exists() {
            fs::remove_dir_all(&folder)
                .map_err(|e| format!("Could not remove the PII model folder ({e}). Close other Enquadre windows and retry."))?;
        }
        if let Some(parent) = folder.parent() {
            remove_helper_dirs(parent)?;
        }
        Ok(())
    }

    /// Resolves `enquadre-pii` beside `Enquadre`, via `ENQUADRE_PII_BIN`, in the settings
    /// folder, or (when `allow_download` is true on a release build) downloads and verifies it.
    pub fn helper_executable(&self, allow_download: bool, cancel: Option<&AtomicBool>) -> Result<PathBuf, String> {
        if let Some(found) = find_local_helper(Some(&self.helper_folder())) {
            return Ok(found);
        }
        if !allow_download {
            return Err("PII helper is not installed. Download the PII model in Settings or use Basic scan.".into());
        }
        self.download_helper(cancel).map_err(|e| e.to_string())
    }

    fn download_helper(&self, cancel: Option<&AtomicBool>) -> io::Result<PathBuf> {
        let config = crate::update::UPDATER.config();
        if config.public_keys.is_empty() {
            return Err(io::Error::other(
                "PII helper is missing beside Enquadre and this build has no release signing key. Place enquadre-pii next to Enquadre or switch to Basic scan.",
            ));
        }
        let version = &config.current_version;
        let folder = self.helper_folder();
        let bin_name = format!("enquadre-pii{}", std::env::consts::EXE_SUFFIX);
        let installed_bin = folder.join(&bin_name);
        if installed_bin.is_file() {
            return Ok(installed_bin);
        }
        let parent = folder
            .parent()
            .ok_or_else(|| io::Error::other("Missing settings folder. Check ENQUADRE_SETTINGS_DIR and retry."))?;
        fs::create_dir_all(parent)?;
        let stage = tempfile::tempdir_in(parent)?;
        let root = stage.path().to_path_buf();

        let base = format!("https://github.com/Microck/enquadre/releases/download/v{version}");
        let sums_path = root.join("SHA256SUMS.txt");
        let sig_path = root.join("SHA256SUMS.txt.minisig");
        download_file(&format!("{base}/SHA256SUMS.txt"), &sums_path, MAX_SUMS_BYTES, cancel)?;
        download_file(&format!("{base}/SHA256SUMS.txt.minisig"), &sig_path, MAX_SUMS_BYTES, cancel)?;
        let sums_text = fs::read_to_string(&sums_path)?;
        let sig_text = fs::read_to_string(&sig_path)?;

        let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
        let asset = format!("{}.{ext}", self.helper_stem());
        let expected_sha = dappi::verify_signed_sums(
            &config.public_keys,
            &config.signature_policy,
            version,
            &sums_text,
            &sig_text,
            &asset,
            dappi::unix_now(),
        ).map_err(io::Error::other)?;

        let archive = root.join(&asset);
        download_verified(
            &format!("{base}/{asset}"),
            &archive,
            None,
            MAX_HELPER_ARCHIVE_BYTES,
            &expected_sha,
            cancel,
        )?;
        if !unpack_tar(&archive, &root)? || !root.join(&bin_name).is_file() {
            return Err(io::Error::other(
                "Could not unpack the PII helper. Check free disk space and retry the download.",
            ));
        }
        let _ = fs::remove_file(&archive);
        let _ = fs::remove_file(&sums_path);
        let _ = fs::remove_file(&sig_path);
        commit_staged_dir(stage, &folder, || installed_bin.is_file())?;
        Ok(installed_bin)
    }
}

fn remove_helper_dirs(parent: &Path) -> Result<(), String> {
    for dir in helper_dirs_in(parent) {
        fs::remove_dir_all(&dir).map_err(|e| {
            format!("Could not remove the PII helper folder ({e}). Close other Enquadre windows and retry.")
        })?;
    }
    Ok(())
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
    detect_qr: bool,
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
    let model_dir = model_dir
        .map(|p| p.to_str().ok_or_else(|| "PII model path is not valid UTF-8.".to_owned()))
        .transpose()?;
    let paddle_models = paddle_models
        .map(|p| p.to_str().ok_or_else(|| "PaddleOCR model path is not valid UTF-8.".to_owned()))
        .transpose()?;
    let header = serde_json::json!({
        "version": 1,
        "model_dir": model_dir,
        "paddle_models": paddle_models,
        "text": text,
        "png_bytes": png.len(),
        "detect_qr": detect_qr,
    });
    let mut payload = serde_json::to_vec(&header).map_err(|e| e.to_string())?;
    payload.push(b'\n');
    payload.extend_from_slice(&png);

    let out = run_child_cancellable(command(helper), Some(payload), true, true, 10, cancel)
        .map_err(|e| {
            if e.kind() == io::ErrorKind::Interrupted {
                "Scan cancelled.".to_owned()
            } else {
                format!("Could not start the PII helper ({e}). Re-download the PII model in Settings or use Basic scan.")
            }
        })?;

    if !out.status.success() {
        let raw_err = String::from_utf8_lossy(&out.stderr);
        let trimmed = raw_err.trim();
        if !trimmed.is_empty() && crate::debug::enabled() {
            eprintln!("[enquadre] pii.helper_error: {trimmed}");
        }
        return Err(
            "PII helper could not analyze the capture. Retry, re-download the model in Settings, or use Basic scan."
                .into(),
        );
    }

    parse_helper_response(&out.stdout)
}

fn parse_box(v: &serde_json::Value) -> Option<OcrBox> {
    let arr = v.as_array()?;
    if arr.len() != 4 {
        return None;
    }
    let x0 = arr[0].as_f64()? as f32;
    let y0 = arr[1].as_f64()? as f32;
    let x1 = arr[2].as_f64()? as f32;
    let y1 = arr[3].as_f64()? as f32;
    if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
        return None;
    }
    let b = OcrBox { x0, y0, x1, y1 };
    b.is_valid().then_some(b)
}

fn parse_helper_response(bytes: &[u8]) -> Result<HelperOutput, String> {
    let val: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| {
        if crate::debug::enabled() {
            eprintln!("[enquadre] pii.helper_json_error: {e}");
        }
        "PII helper returned an unreadable response. Re-download the PII model in Settings or use Basic scan.".to_owned()
    })?;

    let ocr = val.get("ocr").and_then(|o| {
        let width = o.get("width")?.as_u64()? as u32;
        let height = o.get("height")?.as_u64()? as u32;
        let mut lines = Vec::new();
        for line in o.get("lines")?.as_array()? {
            let Some(text) = line.get("text").and_then(|t| t.as_str()) else { continue };
            let Some(bbox) = line.get("bbox").and_then(parse_box) else { continue };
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
                text: text.to_owned(),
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
                Err("Another PII model install or removal is already in progress. Wait for it to finish and retry.".to_owned())
            }
            Err(fs::TryLockError::Error(err)) => {
                Err(format!("Could not lock PII package state ({err}). Retry after closing other Enquadre windows."))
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

    #[test]
    fn remove_helper_dirs_prunes_stale_versioned_folders_and_keeps_unrelated_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let old_ver = dir.path().join("enquadre-pii-0.1.20-linux-amd64");
        let cur_ver = dir.path().join("enquadre-pii-0.1.23-linux-amd64");
        let unrelated = dir.path().join("qppocr-0.5.0-x86_64-unknown-linux-gnu");
        fs::create_dir_all(&old_ver).unwrap();
        fs::create_dir_all(&cur_ver).unwrap();
        fs::create_dir_all(&unrelated).unwrap();
        remove_helper_dirs(dir.path()).expect("prune succeeds");
        assert!(!old_ver.exists());
        assert!(!cur_ver.exists());
        assert!(unrelated.exists());
    }

    #[test]
    fn parse_helper_response_skips_single_bad_line_without_aborting_valid_ocr() {
        let payload = serde_json::json!({
            "ocr": {
                "width": 200,
                "height": 100,
                "lines": [
                    { "text": "bad", "bbox": [10.0, 10.0, 10.0, 20.0], "words": [] },
                    { "text": "good", "bbox": [10.0, 30.0, 60.0, 50.0], "words": [
                        { "text": "good", "bbox": [10.0, 30.0, 60.0, 50.0], "chars": [] }
                    ]}
                ]
            },
            "ner_spans": [],
            "qr_boxes": []
        });
        let out = parse_helper_response(&serde_json::to_vec(&payload).unwrap()).unwrap();
        let ocr = out.ocr.expect("valid lines preserved");
        assert_eq!(ocr.lines.len(), 1);
        assert_eq!(ocr.lines[0].text, "good");
    }
}
