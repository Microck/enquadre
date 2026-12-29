//! Optional, CPU-only PP-OCRv6. Publish the verified engine and models together,
//! so closing the editor or installing from two editors cannot expose a partial install.
use image::RgbaImage;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

pub struct Package {
    target: &'static str,
    archive_bytes: usize,
    digest: &'static str,
}

pub fn package() -> Option<Package> {
    #[cfg(target_os = "linux")]
    if crate::update::install_method() == crate::update::InstallMethod::Flatpak {
        return None;
    }
    let (target, archive_bytes, digest) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => (
            "x86_64-pc-windows-msvc",
            883107,
            "a6154d6b263a7208ae422a6fa6b586d20b4ec1406eb23f438ab5a1b208dd3854",
        ),
        ("macos", "aarch64") => (
            "aarch64-apple-darwin",
            830007,
            "ccfdb116c4ee80f94d1030ab5a7b3bc53fd12da5c0e17bcb077a2c70f3c34cf8",
        ),
        ("macos", "x86_64") => (
            "x86_64-apple-darwin",
            917713,
            "83f4303e6b5562a26f946f093d659ea8ee1f2d4f43e8a73a128076680caf2852",
        ),
        ("linux", "aarch64") if cfg!(target_env = "gnu") => (
            "aarch64-unknown-linux-gnu",
            842287,
            "3104ddd4b3cfe5708682e10f4f94bb509dd099549fffbbd92aea321a84263e2d",
        ),
        ("linux", "x86_64") if cfg!(target_env = "gnu") => (
            "x86_64-unknown-linux-gnu",
            970828,
            "8728795748b777b518e56261071f561023de1956379754ff385fab90a62ba713",
        ),
        _ => return None,
    };
    Some(Package {
        target,
        archive_bytes,
        digest,
    })
}

const DET: usize = 9880512;
const REC: usize = 21159378;
const DICT: usize = 74947;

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

fn download(url: &str, path: &Path, bytes: usize, hash: &str) -> io::Result<()> {
    let status = command(system_tool("curl"))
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
            &bytes.to_string(),
            "--output",
        ])
        .arg(path)
        .arg(url)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(
            "Download failed. Check your connection and retry.",
        ));
    }
    let mut file = fs::File::open(path)?;
    let mut digest = Sha256::new();
    if io::copy(&mut file, &mut digest)? != bytes as u64
        || format!("{:x}", digest.finalize()) != hash
    {
        return Err(io::Error::other(
            "Downloaded file failed verification. Retry the download.",
        ));
    }
    Ok(())
}

const VERSION: &str = "0.5.0";

impl Package {
    fn stem(&self) -> String {
        format!("qppocr-{VERSION}-{}", self.target)
    }

    pub fn installed(&self) -> bool {
        self.folder().is_dir()
    }

    /// Path to the installed PP-OCRv6 model folder (`small/det.onnx`, `small/rec.onnx`,
    /// `dict.txt`) when present, so `enquadre-pii` can extract character boxes without a
    /// duplicate OCR download.
    pub fn models_dir(&self) -> Option<PathBuf> {
        let folder = self.folder();
        (folder.join("small/det.onnx").is_file()
            && folder.join("small/rec.onnx").is_file()
            && folder.join("dict.txt").is_file())
            .then_some(folder)
    }

    fn folder(&self) -> PathBuf {
        crate::settings::file().with_file_name(self.stem())
    }

    pub fn download_size_mb(&self) -> f64 {
        (self.archive_bytes + DET + REC + DICT) as f64 / 1e6
    }

    pub fn label(&self, installed: bool) -> String {
        if installed {
            return "Use PaddleOCR".into();
        }
        format!("Download PaddleOCR ({:.1} MB)", self.download_size_mb())
    }

    pub fn install(&self) -> Result<(), String> {
        self.executable(true).map(|_| ()).map_err(|e| e.to_string())
    }

    fn executable(&self, allow_download: bool) -> io::Result<PathBuf> {
        #[cfg(windows)]
        if !windows_system_dir().join("vcruntime140.dll").is_file() {
            return Err(io::Error::other(
                "Install the Microsoft Visual C++ x64 Redistributable to use PaddleOCR, or choose Windows text recognition.",
            ));
        }
        let folder = self.folder();
        let stem = self.stem();
        let executable = Path::new(&stem).join(format!("qppocr{}", std::env::consts::EXE_SUFFIX));
        if !folder.is_dir() {
            if !allow_download {
                return Err(io::Error::other(
                    "Download PaddleOCR to use it on this device.",
                ));
            }
            let parent = folder.parent().unwrap();
            fs::create_dir_all(parent)?;
            let stage = tempfile::tempdir_in(parent)?;
            let root = stage.path();
            fs::create_dir(root.join("small"))?;
            let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
            let archive = root.join(format!("engine.{ext}"));
            download(
                &format!(
                    "https://github.com/qinwenhui/qppocr/releases/download/v{VERSION}/{stem}.{ext}"
                ),
                &archive,
                self.archive_bytes,
                self.digest,
            )?;
            if !command(system_tool("tar"))
                .arg("-xf")
                .arg(&archive)
                .arg("-C")
                .arg(root)
                .status()?
                .success()
                || !root.join(&executable).is_file()
            {
                return Err(io::Error::other("Could not unpack PaddleOCR."));
            }
            fs::remove_file(archive)?;
            for (kind, size, hash) in [
                (
                    "det",
                    DET,
                    "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e",
                ),
                (
                    "rec",
                    REC,
                    "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634",
                ),
            ] {
                download(
                    &format!(
                        "https://raw.githubusercontent.com/ShareX/ShareX/706503d26ebbbfc9d3b5a1130693c9c2733eaad5/ShareX.OCR/Models/PP-OCRv6_small_{kind}/inference.onnx"
                    ),
                    &root.join(format!("small/{kind}.onnx")),
                    size,
                    hash,
                )?;
            }
            download(
                "https://raw.githubusercontent.com/PaddlePaddle/PaddleOCR/dab3fe35379033fdcb2d0e9572fac0b36c9a9ebf/ppocr/utils/dict/ppocrv6_dict.txt",
                &root.join("dict.txt"),
                DICT,
                "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d",
            )?;
            if let Err(error) = fs::rename(root, &folder) {
                if !folder.is_dir() {
                    return Err(error);
                }
            }
        }
        Ok(folder.join(executable))
    }

    pub fn recognize(&self, image: &RgbaImage, allow_download: bool) -> Result<String, String> {
        let span = crate::debug::span("ocr.paddle");
        let run = || -> Result<String, Box<dyn std::error::Error>> {
            let engine = self.executable(allow_download)?;
            let capture = tempfile::Builder::new()
                .suffix(".png")
                .tempfile()?
                .into_temp_path();
            crate::render::save_png(image, &capture)?;
            let output = command(engine)
                .arg(&capture)
                .arg("--models")
                .arg(self.folder())
                .arg("--json")
                .output()?;
            if !output.status.success() {
                return Err("PaddleOCR could not read the capture.".into());
            }
            let output: serde_json::Value = serde_json::from_slice(&output.stdout)?;
            let lines = output[0]["lines"].as_array().ok_or("Missing OCR lines")?;
            let text = lines
                .iter()
                .map(|line| line["text"].as_str().ok_or("Missing OCR text"))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(text.join("\n"))
        };
        let result = run().map_err(|e| e.to_string());
        span.finish_with(|| format!("{}x{} download={allow_download} ok={}", image.width(), image.height(), result.is_ok()));
        result
    }
}
