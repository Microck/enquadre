//! Verified in-place update installation, handoff between Settings and tray, and relaunch.
//!
//! Every direct install downloads the exact GitHub Release artifact already built by
//! `.github/workflows/release.yml`, checks its Ed25519 minisign signature and SHA-256 digest before
//! modifying any installed files, and swaps the binary or bundle atomically.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(not(windows))]
use std::time::{Duration, Instant};

use super::install::UpdatePackage;
use super::{
    Release, current_version, download_verified, embedded_public_key, is_stable_update,
    update_package, verify_signed_sums,
};

/// Environment variable set by the tray when spawning `--settings` so Settings knows a parent
/// tray is waiting on its exit code and can perform the clean shutdown and relaunch.
pub const TRAY_PID_ENV: &str = "ENQUADRE_TRAY_PID";

/// Process exit code used by `--settings` after staging/installing an update to instruct its
/// parent tray to read the handoff file, remove its tray icon, relaunch the new build, and exit.
pub const UPDATE_RELAUNCH_EXIT_CODE: i32 = 42;

/// Action the caller must run right before exiting so the updated version starts cleanly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallOutcome {
    /// New binary (Windows portable, Linux AppImage/tarball) or `.app` bundle (macOS) is already
    /// in place on disk; launch `program` with `--wait-pid <pid>` and exit.
    Relaunch { program: PathBuf },
    /// Verified Windows NSIS `Setup.exe` is staged on disk; launch it silently with `/RELAUNCH`
    /// and exit so it replaces `Enquadre.exe`, updates registry metadata, and relaunches.
    RunInstaller { installer: PathBuf, install_dir: PathBuf },
}

fn handoff_file() -> PathBuf {
    crate::settings::file().with_file_name("update-handoff")
}

fn updates_dir() -> PathBuf {
    crate::settings::file().with_file_name("updates")
}

/// Persists `outcome` atomically next to `settings.txt` so the parent tray can finish the
/// relaunch after `--settings` exits with `UPDATE_RELAUNCH_EXIT_CODE`.
pub fn write_handoff(outcome: &InstallOutcome) -> Result<(), String> {
    write_handoff_at(&handoff_file(), outcome)
}

fn write_handoff_at(path: &Path, outcome: &InstallOutcome) -> Result<(), String> {
    let payload = match outcome {
        InstallOutcome::Relaunch { program } => serde_json::json!({
            "kind": "relaunch",
            "program": program.to_string_lossy(),
        }),
        InstallOutcome::RunInstaller { installer, install_dir } => serde_json::json!({
            "kind": "installer",
            "installer": installer.to_string_lossy(),
            "install_dir": install_dir.to_string_lossy(),
        }),
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not prepare update handoff: {e}"))?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, payload.to_string()).map_err(|e| format!("Could not write update handoff: {e}"))?;
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Could not commit update handoff: {err}"));
    }
    Ok(())
}

/// Reads and immediately removes a pending update handoff written by `--settings`.
pub fn take_handoff() -> Option<InstallOutcome> {
    take_handoff_at(&handoff_file())
}

fn take_handoff_at(path: &Path) -> Option<InstallOutcome> {
    let text = fs::read_to_string(path).ok()?;
    let _ = fs::remove_file(path);
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let obj = value.as_object()?;
    match obj.get("kind")?.as_str()? {
        "relaunch" => Some(InstallOutcome::Relaunch {
            program: PathBuf::from(obj.get("program")?.as_str()?),
        }),
        "installer" => Some(InstallOutcome::RunInstaller {
            installer: PathBuf::from(obj.get("installer")?.as_str()?),
            install_dir: PathBuf::from(obj.get("install_dir")?.as_str()?),
        }),
        _ => None,
    }
}

/// Best-effort cleanup of leftover update artifacts on tray startup.
pub fn cleanup_after_update() {
    let _ = fs::remove_file(handoff_file());
    let dir = updates_dir();
    if dir.is_dir() {
        let _ = fs::remove_dir_all(&dir);
    }
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        let old = portable_backup_path(&exe);
        if old.is_file() {
            let _ = fs::remove_file(&old);
        }
    }
}

static WAITED_FOR_RELAUNCH: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// True when this process started via `--wait-pid` as part of an in-place update relaunch.
#[cfg_attr(windows, allow(dead_code))]
pub fn waited_for_relaunch() -> bool {
    WAITED_FOR_RELAUNCH.load(std::sync::atomic::Ordering::Relaxed)
}

/// Waits up to 15 seconds for the previous tray process `pid` to exit and release its
/// single-instance lock before this updated instance initializes the tray.
pub fn wait_for_pid(pid: u32) {
    WAITED_FOR_RELAUNCH.store(true, std::sync::atomic::Ordering::Relaxed);
    if pid == 0 || pid == std::process::id() {
        return;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        if !handle.is_null() {
            unsafe {
                WaitForSingleObject(handle, 15_000);
                CloseHandle(handle);
            }
        }
    }
    #[cfg(not(windows))]
    {
        unsafe extern "C" {
            fn kill(pid: std::ffi::c_int, sig: std::ffi::c_int) -> std::ffi::c_int;
        }
        let Ok(raw_pid) = std::ffi::c_int::try_from(pid) else {
            return;
        };
        if raw_pid <= 0 {
            return;
        }
        const EPERM: i32 = 1;
        const ESRCH: i32 = 3;
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if unsafe { kill(raw_pid, 0) } != 0
                && matches!(std::io::Error::last_os_error().raw_os_error(), Some(ESRCH | EPERM))
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Spawns the updated application or verified silent installer right before the current process
/// exits.
pub fn spawn_after_exit(outcome: &InstallOutcome, wait_pid: u32) -> Result<(), String> {
    match outcome {
        InstallOutcome::Relaunch { program } => {
            #[cfg(target_os = "macos")]
            {
                Command::new("/usr/bin/open")
                    .arg("-n")
                    .arg(program)
                    .args(["--args", "--wait-pid", &wait_pid.to_string()])
                    .env_remove(TRAY_PID_ENV)
                    .spawn()
                    .map_err(|e| format!("Could not relaunch Enquadre: {e}"))?;
                Ok(())
            }
            #[cfg(target_os = "linux")]
            {
                // Strip AppImage mount variables so a relaunched AppImage mounts its new payload
                // cleanly instead of inheriting paths from the replaced instance.
                Command::new(program)
                    .args(["--wait-pid", &wait_pid.to_string()])
                    .env_remove("APPIMAGE")
                    .env_remove("APPDIR")
                    .env_remove("ARGV0")
                    .env_remove("OWD")
                    .env_remove("ENQUADRE_REPORT_FD")
                    .env_remove(TRAY_PID_ENV)
                    .spawn()
                    .map_err(|e| format!("Could not relaunch Enquadre: {e}"))?;
                Ok(())
            }
            #[cfg(windows)]
            {
                Command::new(program)
                    .args(["--wait-pid", &wait_pid.to_string()])
                    .env_remove(TRAY_PID_ENV)
                    .spawn()
                    .map_err(|e| format!("Could not relaunch Enquadre: {e}"))?;
                Ok(())
            }
        }
        InstallOutcome::RunInstaller { installer, install_dir } => {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;

                let dir_str = validate_nsis_install_dir(install_dir)?;
                // NSIS requires /D=<dir> to be the final argument and unquoted even when the path
                // contains spaces.
                Command::new(installer)
                    .arg("/S")
                    .arg("/RELAUNCH")
                    .raw_arg(format!("/D={dir_str}"))
                    .spawn()
                    .map_err(|e| format!("Could not start the update installer: {e}"))?;
                Ok(())
            }
            #[cfg(not(windows))]
            {
                let _ = (installer, install_dir, wait_pid);
                Err("Windows installer handoff is not supported on this platform.".to_owned())
            }
        }
    }
}

/// Verifies `release`'s Ed25519 signature, downloads the matching package for this installation,
/// verifies its SHA-256 digest, and stages or swaps the updated binary/bundle in place.
///
/// Blocks on network and filesystem I/O; always call from a background thread.
pub fn install_update(release: &Release) -> Result<InstallOutcome, String> {
    let span = crate::debug::span("update.install");
    let result = install_update_inner(release);
    span.finish_with(|| format!("ok={}", result.is_ok()));
    result
}

fn install_update_inner(release: &Release) -> Result<InstallOutcome, String> {
    if !is_stable_update(&current_version(), &release.version) {
        return Err("No newer stable release is available.".to_owned());
    }
    let pubkey = embedded_public_key()
        .ok_or_else(|| "This build does not have an update signing key. Download the release manually.".to_owned())?;
    let package = update_package()
        .ok_or_else(|| "Automatic updates are not available for this installation.".to_owned())?;
    let manifest = release
        .manifest
        .as_ref()
        .ok_or_else(|| "This release does not include a signed update manifest.".to_owned())?;
    let asset_name = package.asset_name(&release.version);
    let asset = manifest
        .asset(&asset_name)
        .ok_or_else(|| format!("Release does not include {asset_name}."))?;

    // Verify Ed25519 signature and version binding before making any download request.
    let expected_sha256 = verify_signed_sums(
        pubkey,
        &release.version,
        &manifest.sha256sums,
        &manifest.sha256sums_sig,
        &asset_name,
    )?;

    match package {
        UpdatePackage::WindowsInstaller { .. } => {
            #[cfg(windows)]
            {
                install_windows_installer(&release.version, &asset.url, asset.size, &expected_sha256)
            }
            #[cfg(not(windows))]
            {
                let _ = (asset, expected_sha256);
                Err("Windows installer updates only run on Windows.".to_owned())
            }
        }
        UpdatePackage::WindowsPortable { .. } => {
            #[cfg(windows)]
            {
                install_windows_portable(&asset.url, asset.size, &expected_sha256)
            }
            #[cfg(not(windows))]
            {
                let _ = (asset, expected_sha256);
                Err("Windows portable updates only run on Windows.".to_owned())
            }
        }
        UpdatePackage::MacOsDmg { .. } => {
            #[cfg(target_os = "macos")]
            {
                install_macos_dmg(&asset.url, asset.size, &expected_sha256)
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (asset, expected_sha256);
                Err("macOS DMG updates only run on macOS.".to_owned())
            }
        }
        UpdatePackage::LinuxAppImage { .. } => {
            #[cfg(target_os = "linux")]
            {
                install_linux_appimage(&asset.url, asset.size, &expected_sha256)
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = (asset, expected_sha256);
                Err("AppImage updates only run on Linux.".to_owned())
            }
        }
        UpdatePackage::LinuxTarball { arch } => {
            #[cfg(target_os = "linux")]
            {
                install_linux_tarball(&release.version, arch, &asset.url, asset.size, &expected_sha256)
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = (arch, asset, expected_sha256);
                Err("Linux tarball updates only run on Linux.".to_owned())
            }
        }
    }
}

// ---- shared pure helpers (compiled and tested on every platform) --------------------------------

#[cfg_attr(not(windows), allow(dead_code))]
fn portable_backup_path(exe: &Path) -> PathBuf {
    let mut name = exe
        .file_name()
        .map(std::ffi::OsStr::to_os_string)
        .unwrap_or_else(|| "Enquadre.exe".into());
    name.push(".old");
    exe.with_file_name(name)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn validate_nsis_install_dir(dir: &Path) -> Result<String, String> {
    let text = dir
        .to_str()
        .ok_or_else(|| "Install folder path is not valid UTF-8.".to_owned())?;
    if text.is_empty() || text.chars().any(|c| matches!(c, '\0' | '\r' | '\n' | '"')) {
        return Err("Install folder path contains unsupported characters.".to_owned());
    }
    Ok(text.to_owned())
}

/// Replaces `target` with `replacement` via a backup rename (`target.old`) so a running Windows
/// executable can be swapped safely on the same volume, rolling back if the second rename fails.
#[cfg_attr(not(windows), allow(dead_code))]
fn swap_portable_exe(target: &Path, replacement: &Path) -> Result<(), String> {
    let backup = portable_backup_path(target);
    if backup.exists() {
        let _ = fs::remove_file(&backup);
    }
    fs::rename(target, &backup)
        .map_err(|e| format!("Could not move current executable out of the way: {e}"))?;
    if let Err(err) = fs::rename(replacement, target) {
        let _ = fs::rename(&backup, target);
        return Err(format!("Could not put updated executable in place: {err}"));
    }
    Ok(())
}

/// Parses `Identifier=` and `TeamIdentifier=` from `codesign -dv --verbose=2` output.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_codesign_identity(output: &str) -> (Option<String>, Option<String>) {
    let mut identifier = None;
    let mut team = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(val) = trimmed.strip_prefix("Identifier=") {
            let val = val.trim();
            if !val.is_empty() {
                identifier = Some(val.to_owned());
            }
        } else if let Some(val) = trimmed.strip_prefix("TeamIdentifier=") {
            let val = val.trim();
            if !val.is_empty() && val != "not set" {
                team = Some(val.to_owned());
            }
        }
    }
    (identifier, team)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn sh_quote(path: &Path) -> Result<String, String> {
    let text = path
        .to_str()
        .ok_or_else(|| "Bundle path is not valid UTF-8.".to_owned())?;
    if text.contains('\0') {
        return Err("Bundle path contains a NUL byte.".to_owned());
    }
    Ok(format!("'{}'", text.replace('\'', r"'\''")))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn applescript_escape(script: &str) -> String {
    script.replace('\\', r"\\").replace('"', r#"\""#)
}

/// Builds a shell command that replaces `target` with `staged` using `backup` on the same volume
/// and restores `backup` if moving `staged` into place fails.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn privileged_macos_swap_shell(staged: &Path, target: &Path, backup: &Path) -> Result<String, String> {
    let staged = sh_quote(staged)?;
    let target = sh_quote(target)?;
    let backup = sh_quote(backup)?;
    Ok(format!(
        "mv -f {target} {backup} && {{ mv -f {staged} {target} || {{ mv -f {backup} {target}; exit 1; }}; }} && rm -rf {backup}"
    ))
}

#[cfg(unix)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn copy_executable_mode(existing: &Path, dest: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let mode = fs::metadata(existing)
        .map(|meta| meta.permissions().mode() | 0o700)
        .unwrap_or(0o755);
    fs::set_permissions(dest, fs::Permissions::from_mode(mode))
        .map_err(|e| format!("Could not set executable permissions on updated file: {e}"))
}

// ---- Windows installers -------------------------------------------------------------------------

#[cfg(windows)]
fn install_windows_installer(
    version: &super::Version,
    url: &str,
    expected_size: u64,
    expected_sha256: &str,
) -> Result<InstallOutcome, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Could not locate Enquadre.exe: {e}"))?;
    let install_dir = exe
        .parent()
        .ok_or_else(|| "Could not determine install directory.".to_owned())?
        .to_path_buf();
    validate_nsis_install_dir(&install_dir)?;

    let dir = updates_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create update folder: {e}"))?;
    let staging = tempfile::Builder::new()
        .prefix("setup-")
        .suffix(".tmp")
        .tempfile_in(&dir)
        .map_err(|e| format!("Could not create temporary update file: {e}"))?;
    let temp_path = staging.into_temp_path();

    download_verified(url, &temp_path, expected_size, expected_sha256)?;

    let installer = dir.join(format!("enquadre-{version}-Setup.exe"));
    let _ = fs::remove_file(&installer);
    temp_path
        .persist(&installer)
        .map_err(|e| format!("Could not stage update installer: {e}"))?;

    Ok(InstallOutcome::RunInstaller { installer, install_dir })
}

#[cfg(windows)]
fn install_windows_portable(
    url: &str,
    expected_size: u64,
    expected_sha256: &str,
) -> Result<InstallOutcome, String> {
    use std::os::windows::process::CommandExt;

    let target = std::env::current_exe().map_err(|e| format!("Could not locate Enquadre.exe: {e}"))?;
    let parent = target
        .parent()
        .ok_or_else(|| "Could not determine Enquadre folder.".to_owned())?;

    // Staging inside `parent` proves write access and guarantees same-volume atomic renames.
    let stage = tempfile::Builder::new()
        .prefix(".enquadre-update-")
        .tempdir_in(parent)
        .map_err(|e| format!("Cannot write to {}: {e}. Open the release page instead.", parent.display()))?;

    let archive = stage.path().join("portable.zip");
    download_verified(url, &archive, expected_size, expected_sha256)?;

    let extract = stage.path().join("extract");
    fs::create_dir(&extract).map_err(|e| format!("Could not create extraction folder: {e}"))?;

    let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
        .join("System32")
        .join("tar.exe");
    let status = Command::new(&tar)
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(&extract)
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("Could not unpack update archive: {e}"))?;
    if !status.success() {
        return Err("Could not unpack update archive.".to_owned());
    }

    let new_exe = extract.join("Enquadre.exe");
    let meta = fs::symlink_metadata(&new_exe)
        .map_err(|_| "Update archive did not contain Enquadre.exe.".to_owned())?;
    if !meta.is_file() || meta.len() == 0 {
        return Err("Update archive did not contain a valid Enquadre.exe.".to_owned());
    }

    swap_portable_exe(&target, &new_exe)?;

    let new_license = extract.join("LICENSE.txt");
    let old_license = parent.join("LICENSE.txt");
    if new_license.is_file() && old_license.is_file() {
        let _ = fs::copy(&new_license, &old_license);
    }

    Ok(InstallOutcome::Relaunch { program: target })
}

// ---- macOS DMG updater --------------------------------------------------------------------------

#[cfg(target_os = "macos")]
struct DmgMount {
    mount_point: PathBuf,
}

#[cfg(target_os = "macos")]
impl Drop for DmgMount {
    fn drop(&mut self) {
        let ok = Command::new("/usr/bin/hdiutil")
            .args(["detach", "-quiet"])
            .arg(&self.mount_point)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            let _ = Command::new("/usr/bin/hdiutil")
                .args(["detach", "-force", "-quiet"])
                .arg(&self.mount_point)
                .status();
        }
    }
}

#[cfg(target_os = "macos")]
fn codesign_identity(bundle: &Path) -> Result<(Option<String>, Option<String>), String> {
    let output = Command::new("/usr/bin/codesign")
        .args(["-dv", "--verbose=2"])
        .arg(bundle)
        .output()
        .map_err(|e| format!("Could not inspect macOS code signature: {e}"))?;
    if !output.status.success() {
        return Err("Could not inspect macOS code signature.".to_owned());
    }
    // `codesign -dv` writes signature metadata to stderr.
    let mut combined = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.stdout.is_empty() {
        combined.push('\n');
        combined.push_str(&String::from_utf8_lossy(&output.stdout));
    }
    Ok(parse_codesign_identity(&combined))
}

#[cfg(target_os = "macos")]
fn same_volume_staging_dir(target_bundle: &Path) -> Result<tempfile::TempDir, String> {
    use std::os::unix::fs::MetadataExt;

    let target_dev = fs::metadata(target_bundle)
        .map_err(|e| format!("Could not inspect {}: {e}", target_bundle.display()))?
        .dev();

    let mut candidates = Vec::new();
    if let Some(parent) = target_bundle.parent() {
        candidates.push(parent.to_path_buf());
    }
    if let Some(home) = std::env::var_os("HOME") {
        let caches = PathBuf::from(home).join("Library/Caches/Enquadre");
        let _ = fs::create_dir_all(&caches);
        candidates.push(caches);
    }
    candidates.push(std::env::temp_dir());

    for dir in candidates {
        if fs::metadata(&dir).is_ok_and(|m| m.dev() == target_dev)
            && let Ok(temp) = tempfile::Builder::new().prefix(".enquadre-update-").tempdir_in(&dir)
        {
            return Ok(temp);
        }
    }
    Err("Could not create a staging folder on the same volume as Enquadre.app.".to_owned())
}

#[cfg(target_os = "macos")]
fn atomic_swap_macos_bundles(staged: &Path, target: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    unsafe extern "C" {
        fn renamex_np(
            from: *const std::ffi::c_char,
            to: *const std::ffi::c_char,
            flags: std::ffi::c_uint,
        ) -> std::ffi::c_int;
    }
    const RENAME_SWAP: std::ffi::c_uint = 0x0000_0002;

    let from = CString::new(staged.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL byte in path"))?;
    let to = CString::new(target.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL byte in path"))?;
    if unsafe { renamex_np(from.as_ptr(), to.as_ptr(), RENAME_SWAP) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(target_os = "macos")]
fn install_macos_dmg(
    url: &str,
    expected_size: u64,
    expected_sha256: &str,
) -> Result<InstallOutcome, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Could not locate Enquadre: {e}"))?;
    let current_app = super::install::macos_app_bundle(&exe)
        .ok_or_else(|| "Enquadre must run from an Enquadre.app bundle to update in place.".to_owned())?;
    if super::install::is_app_translocated(&current_app) {
        return Err("Move Enquadre.app to Applications before updating.".to_owned());
    }

    let (_, current_team) = codesign_identity(&current_app).unwrap_or((None, None));
    let stage = same_volume_staging_dir(&current_app)?;
    let dmg_path = stage.path().join("Enquadre.dmg");
    download_verified(url, &dmg_path, expected_size, expected_sha256)?;

    let mount_point = stage.path().join("mount");
    fs::create_dir(&mount_point).map_err(|e| format!("Could not prepare disk image mount: {e}"))?;
    let attach = Command::new("/usr/bin/hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
        .arg(&mount_point)
        .arg(&dmg_path)
        .output()
        .map_err(|e| format!("Could not mount update disk image: {e}"))?;
    if !attach.status.success() {
        return Err("Could not mount update disk image.".to_owned());
    }
    let mount = DmgMount { mount_point: mount_point.clone() };

    let mounted_app = mount_point.join("Enquadre.app");
    let app_meta = fs::symlink_metadata(&mounted_app)
        .map_err(|_| "Update disk image did not contain Enquadre.app.".to_owned())?;
    if !app_meta.is_dir() {
        return Err("Update disk image did not contain a valid Enquadre.app bundle.".to_owned());
    }

    // Verify Apple code signature, bundle identifier, and Team ID (when Developer ID signed).
    let verify_sig = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(&mounted_app)
        .status()
        .map_err(|e| format!("Could not verify macOS code signature: {e}"))?;
    if !verify_sig.success() {
        return Err("Updated Enquadre.app failed macOS code signature verification.".to_owned());
    }
    let (new_id, new_team) = codesign_identity(&mounted_app)?;
    if new_id.as_deref() != Some("dev.micr.enquadre") {
        return Err("Updated app bundle identifier does not match Enquadre.".to_owned());
    }
    if let Some(expected_team) = current_team
        && new_team.as_deref() != Some(expected_team.as_str())
    {
        return Err("Updated app signing team does not match the installed app.".to_owned());
    }

    let staged_app = stage.path().join("Enquadre.app");
    let ditto = Command::new("/usr/bin/ditto")
        .arg(&mounted_app)
        .arg(&staged_app)
        .status()
        .map_err(|e| format!("Could not copy updated Enquadre.app: {e}"))?;
    if !ditto.success() {
        return Err("Could not copy updated Enquadre.app.".to_owned());
    }
    // Detach the disk image before swapping bundles so cleanup can delete the staging directory.
    drop(mount);

    let _ = Command::new("/usr/bin/xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(&staged_app)
        .status();

    match atomic_swap_macos_bundles(&staged_app, &current_app) {
        Ok(()) => {
            // `staged_app` now holds the replaced bundle; removing it cleans up the old version.
            let _ = fs::remove_dir_all(&staged_app);
        }
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            let backup = stage.path().join("Enquadre.old.app");
            let shell = privileged_macos_swap_shell(&staged_app, &current_app, &backup)?;
            let script = format!(
                "do shell script \"{}\" with administrator privileges",
                applescript_escape(&shell)
            );
            let status = Command::new("/usr/bin/osascript")
                .args(["-e", &script])
                .status()
                .map_err(|e| format!("Could not request administrator permission to update: {e}"))?;
            if !status.success() {
                return Err("Administrator permission is required to replace Enquadre.app.".to_owned());
            }
        }
        Err(err) => {
            return Err(format!("Could not replace Enquadre.app: {err}"));
        }
    }

    // Touching the bundle tells LaunchServices and Finder to refresh its version metadata.
    let _ = Command::new("/usr/bin/touch").arg(&current_app).status();
    Ok(InstallOutcome::Relaunch { program: current_app })
}

// ---- Linux AppImage and tarball updaters --------------------------------------------------------

#[cfg(target_os = "linux")]
fn install_linux_appimage(
    url: &str,
    expected_size: u64,
    expected_sha256: &str,
) -> Result<InstallOutcome, String> {
    let appimage = std::env::var_os("APPIMAGE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "APPIMAGE path is not set.".to_owned())?;
    let parent = appimage
        .parent()
        .ok_or_else(|| "Could not determine AppImage folder.".to_owned())?;

    // Writing the temporary file in `parent` checks writability and ensures atomic same-fs rename.
    let temp = tempfile::Builder::new()
        .prefix(".enquadre-update-")
        .tempfile_in(parent)
        .map_err(|e| format!("Cannot write to {}: {e}. Open the release page instead.", parent.display()))?;
    let temp_path = temp.into_temp_path();

    download_verified(url, &temp_path, expected_size, expected_sha256)?;
    copy_executable_mode(&appimage, &temp_path)?;
    temp_path
        .persist(&appimage)
        .map_err(|e| format!("Could not replace AppImage: {e}"))?;

    Ok(InstallOutcome::Relaunch { program: appimage })
}

#[cfg(target_os = "linux")]
fn install_linux_tarball(
    version: &super::Version,
    arch: &str,
    url: &str,
    expected_size: u64,
    expected_sha256: &str,
) -> Result<InstallOutcome, String> {
    let target = std::env::current_exe().map_err(|e| format!("Could not locate Enquadre binary: {e}"))?;
    let parent = target
        .parent()
        .ok_or_else(|| "Could not determine install folder.".to_owned())?;

    // Staging inside `parent` verifies write permissions and guarantees atomic same-fs rename.
    let stage = tempfile::Builder::new()
        .prefix(".enquadre-update-")
        .tempdir_in(parent)
        .map_err(|e| format!("Cannot write to {}: {e}. Open the release page instead.", parent.display()))?;

    let archive = stage.path().join("release.tar.xz");
    download_verified(url, &archive, expected_size, expected_sha256)?;

    let extract = stage.path().join("extract");
    fs::create_dir(&extract).map_err(|e| format!("Could not create extraction folder: {e}"))?;

    let status = Command::new("tar")
        .args(["-xJf"])
        .arg(&archive)
        .args(["--no-same-owner", "--no-same-permissions", "-C"])
        .arg(&extract)
        .status()
        .map_err(|e| format!("Could not extract update archive: {e}"))?;
    if !status.success() {
        return Err("Could not extract update archive.".to_owned());
    }

    let expected_dir = extract.join(format!("enquadre-{version}-linux-{arch}"));
    let candidate = [expected_dir.join("Enquadre"), extract.join("Enquadre")]
        .into_iter()
        .find(|path| fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() > 0))
        .ok_or_else(|| "Update archive did not contain the Enquadre binary.".to_owned())?;

    copy_executable_mode(&target, &candidate)?;
    fs::rename(&candidate, &target)
        .map_err(|e| format!("Could not replace Enquadre binary: {e}"))?;

    let new_license = expected_dir.join("LICENSE");
    let old_license = parent.join("LICENSE");
    if new_license.is_file() && old_license.is_file() {
        let _ = fs::copy(&new_license, &old_license);
    }

    Ok(InstallOutcome::Relaunch { program: target })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::install::{InstallMethod, Platform, detect_update_package};

    #[test]
    fn selects_matching_update_package_across_all_platforms() {
        let v = crate::update::Version::parse("0.2.0").unwrap();

        let win_setup = detect_update_package(
            Platform::Windows,
            "x86_64",
            InstallMethod::Direct,
            Path::new(r"C:\Users\me\AppData\Local\Programs\Enquadre\Enquadre.exe"),
            true,
        )
        .unwrap();
        assert_eq!(win_setup.asset_name(&v), "enquadre-0.2.0-windows-x64-Setup.exe");

        let win_portable = detect_update_package(
            Platform::Windows,
            "aarch64",
            InstallMethod::Direct,
            Path::new(r"D:\tools\Enquadre.exe"),
            false,
        )
        .unwrap();
        assert_eq!(win_portable.asset_name(&v), "enquadre-0.2.0-windows-arm64-portable.zip");

        let mac_app = detect_update_package(
            Platform::MacOs,
            "aarch64",
            InstallMethod::Direct,
            Path::new("/Applications/Enquadre.app/Contents/MacOS/Enquadre"),
            false,
        )
        .unwrap();
        assert_eq!(mac_app.asset_name(&v), "enquadre-0.2.0-macos-arm64.dmg");

        // Translocated or loose macOS executables must not attempt in-place DMG swaps.
        assert!(detect_update_package(
            Platform::MacOs,
            "aarch64",
            InstallMethod::Direct,
            Path::new("/private/var/folders/aa/bb/T/AppTranslocation/123/d/Enquadre.app/Contents/MacOS/Enquadre"),
            false,
        )
        .is_none());
        assert!(detect_update_package(
            Platform::MacOs,
            "aarch64",
            InstallMethod::Direct,
            Path::new("/Users/me/src/enquadre/target/release/Enquadre"),
            false,
        )
        .is_none());

        let linux_appimage = detect_update_package(
            Platform::Linux,
            "x86_64",
            InstallMethod::AppImage,
            Path::new("/tmp/.mount_Enquadre/Enquadre"),
            false,
        )
        .unwrap();
        assert_eq!(linux_appimage.asset_name(&v), "enquadre-0.2.0-linux-amd64.AppImage");

        let linux_tar = detect_update_package(
            Platform::Linux,
            "aarch64",
            InstallMethod::Direct,
            Path::new("/home/me/.local/bin/Enquadre"),
            false,
        )
        .unwrap();
        assert_eq!(linux_tar.asset_name(&v), "enquadre-0.2.0-linux-arm64.tar.xz");

        // Package-manager installs never self-update.
        for managed in [
            InstallMethod::HomebrewCask,
            InstallMethod::HomebrewFormula,
            InstallMethod::Scoop,
            InstallMethod::Flatpak,
            InstallMethod::Snap,
            InstallMethod::DistroPackage,
        ] {
            assert!(detect_update_package(
                Platform::Linux,
                "x86_64",
                managed,
                Path::new("/usr/bin/Enquadre"),
                false,
            )
            .is_none());
        }
    }

    #[test]
    fn swaps_portable_exe_and_rolls_back_on_missing_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("Enquadre.exe");
        let replacement = dir.path().join("Enquadre.new.exe");
        fs::write(&target, b"old-binary").unwrap();
        fs::write(&replacement, b"new-binary").unwrap();

        swap_portable_exe(&target, &replacement).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new-binary");
        assert_eq!(fs::read(portable_backup_path(&target)).unwrap(), b"old-binary");

        // If the replacement is missing, the original executable must be restored intact.
        let missing = dir.path().join("missing.exe");
        assert!(swap_portable_exe(&target, &missing).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"new-binary");
    }

    #[test]
    fn parses_macos_codesign_identity_and_escapes_privileged_swap() {
        let signed = concat!(
            "Executable=/Applications/Enquadre.app/Contents/MacOS/Enquadre\n",
            "Identifier=dev.micr.enquadre\n",
            "Format=app bundle with Mach-O thin (arm64)\n",
            "TeamIdentifier=ABCDE12345\n",
        );
        assert_eq!(
            parse_codesign_identity(signed),
            (Some("dev.micr.enquadre".into()), Some("ABCDE12345".into()))
        );

        let adhoc = "Identifier=dev.micr.enquadre\nTeamIdentifier=not set\n";
        assert_eq!(parse_codesign_identity(adhoc), (Some("dev.micr.enquadre".into()), None));

        let cmd = privileged_macos_swap_shell(
            Path::new("/tmp/it's staged/Enquadre.app"),
            Path::new("/Applications/Enquadre.app"),
            Path::new("/tmp/backup \"1\"/Enquadre.old.app"),
        )
        .unwrap();
        assert!(cmd.contains("'/tmp/it'\\''s staged/Enquadre.app'"));
        let escaped = applescript_escape(&cmd);
        assert!(escaped.contains(r#"\"1\""#));
    }

    #[test]
    fn handoff_round_trips_and_deletes_after_take() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("update-handoff");

        let relaunch = InstallOutcome::Relaunch {
            program: PathBuf::from("/Applications/Enquadre.app"),
        };
        write_handoff_at(&path, &relaunch).unwrap();
        assert_eq!(take_handoff_at(&path), Some(relaunch));
        assert!(!path.exists());
        assert_eq!(take_handoff_at(&path), None);

        let installer = InstallOutcome::RunInstaller {
            installer: PathBuf::from(r"C:\Temp\Setup.exe"),
            install_dir: PathBuf::from(r"C:\Users\My Name\AppData\Local\Programs\Enquadre"),
        };
        write_handoff_at(&path, &installer).unwrap();
        assert_eq!(take_handoff_at(&path), Some(installer));
        assert!(validate_nsis_install_dir(Path::new(r"C:\Users\My Name\Programs")).is_ok());
        assert!(validate_nsis_install_dir(Path::new("C:\\bad\"quote")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn copy_executable_mode_preserves_and_sets_user_exec_bits() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old");
        let new = dir.path().join("new");
        fs::write(&old, b"old").unwrap();
        fs::write(&new, b"new").unwrap();
        fs::set_permissions(&old, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&new, fs::Permissions::from_mode(0o600)).unwrap();

        copy_executable_mode(&old, &new).unwrap();
        let mode = fs::metadata(&new).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
    }
}
