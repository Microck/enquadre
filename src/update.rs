//! Release checks against the release manifest on the Enquadre site, respecting how Enquadre was
//! installed.
//!
//! Direct installs (Windows installer/portable zip, macOS DMG, Linux AppImage or tarball) fetch
//! `https://enquadre.micr.dev/latest.json` at most once every 24 hours in the background unless disabled in settings
//! (`check-updates off`), and open the release page in the browser when the user chooses to
//! update. The manifest holds the `tag_name` and `html_url` of GitHub's latest release; the site's
//! deploy workflow writes it after every release (`.github/workflows/pages.yml`). It replaces the
//! unauthenticated GitHub API, which allows 60 requests an hour per IP address, so users behind a
//! shared address (VPN, carrier NAT, office network) saw rate-limit errors. Installs managed by a package manager (Homebrew, Scoop, Flatpak, Snap, or a Linux
//! distro package) defer to that package manager and skip background checks completely.
//!
//! Transport uses the OS's own HTTPS stack (WinHTTP on Windows, `curl` on macOS and Linux) so no
//! HTTP or TLS crate is pulled into the release binary.

use std::cmp::Ordering;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const RELEASES_URL: &str = "https://github.com/Microck/enquadre/releases";
const RELEASES_PREFIX: &str = "https://github.com/Microck/enquadre/releases/";
/// Host and path of the release manifest. Keep in sync with the `latest.json` step in pages.yml.
#[cfg(windows)]
const MANIFEST_HOST: &str = "enquadre.micr.dev";
#[cfg(windows)]
const MANIFEST_PATH: &str = "/latest.json";
#[cfg(not(windows))]
const MANIFEST_URL: &str = "https://enquadre.micr.dev/latest.json";

/// Minimum time between automatic background checks (24 hours).
pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
/// Delay before the first startup check so tray and hotkey initialization stay instant.
const STARTUP_DELAY_SECS: u64 = 5;
/// Wake interval for long-lived tray sessions; only hits the network when `due_for_check` is true.
const POLL_INTERVAL_SECS: u64 = 6 * 60 * 60;
/// Upper bound on the GitHub release JSON response to guard against unexpected payloads.
const MAX_RESPONSE_BYTES: usize = 512 * 1024;

/// A SemVer 2.0.0 version (major.minor.patch with optional `-prerelease`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Option<String>,
}

impl Version {
    /// Parses a version tag such as `"0.1.2"`, `"v0.1.3"`, `"v1.0.0-rc.1"`, or `"0.2.0+meta"`.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let without_v = trimmed.strip_prefix('v').or_else(|| trimmed.strip_prefix('V')).unwrap_or(trimmed);
        let without_build = without_v.split('+').next()?;
        let (core, prerelease) = match without_build.split_once('-') {
            Some((core, pre)) => {
                if pre.is_empty() || pre.split('.').any(|part| part.is_empty()) {
                    return None;
                }
                (core, Some(pre.to_owned()))
            }
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let major = parse_numeric_part(parts.next()?)?;
        let minor = parse_numeric_part(parts.next()?)?;
        let patch = parse_numeric_part(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self { major, minor, patch, prerelease })
    }
}

fn parse_numeric_part(part: &str) -> Option<u64> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.prerelease, &other.prerelease) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_prerelease(a, b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.prerelease {
            write!(f, "-{pre}")?;
        }
        Ok(())
    }
}

/// SemVer 2.0.0 prerelease comparison: dot-separated identifiers, numeric < alphanumeric.
fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let mut a_parts = a.split('.');
    let mut b_parts = b.split('.');
    loop {
        match (a_parts.next(), b_parts.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let ord = match (parse_numeric_part(x), parse_numeric_part(y)) {
                    (Some(nx), Some(ny)) => nx.cmp(&ny),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => x.cmp(y),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

/// The version compiled into this binary.
pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("CARGO_PKG_VERSION is valid semver")
}

/// True when `candidate` is a newer stable release than `current`.
pub fn is_stable_update(current: &Version, candidate: &Version) -> bool {
    candidate.prerelease.is_none() && candidate > current
}

/// How this copy of Enquadre was installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallMethod {
    /// Direct download: Windows Setup/portable zip, macOS DMG, Linux tarball, or a local build.
    Direct,
    /// Linux AppImage (`APPIMAGE` environment variable set).
    AppImage,
    /// Homebrew Cask (`/Applications/Enquadre.app` managed by `brew install --cask`).
    HomebrewCask,
    /// Homebrew Formula (macOS Cellar or Linuxbrew).
    HomebrewFormula,
    /// Windows Scoop package.
    Scoop,
    /// Linux Flatpak sandbox (`FLATPAK_ID` or `/.flatpak-info`).
    Flatpak,
    /// Linux Snap package (`SNAP`).
    Snap,
    /// System package manager (APT, DNF, Pacman, Nix, MacPorts, etc.).
    DistroPackage,
}

impl InstallMethod {
    /// Managed installs defer updates to their package manager and never run update checks.
    pub fn is_managed(self) -> bool {
        !matches!(self, Self::Direct | Self::AppImage)
    }

    /// Display name of the package manager for managed installs.
    pub fn manager_name(self) -> Option<&'static str> {
        match self {
            Self::HomebrewCask | Self::HomebrewFormula => Some("Homebrew"),
            Self::Scoop => Some("Scoop"),
            Self::Flatpak => Some("Flatpak"),
            Self::Snap => Some("Snap"),
            Self::DistroPackage => Some("your system package manager"),
            Self::Direct | Self::AppImage => None,
        }
    }

    /// Upgrade command shown in Settings for package managers with a single known command.
    pub fn upgrade_command(self) -> Option<&'static str> {
        match self {
            Self::HomebrewCask => Some("brew upgrade --cask enquadre"),
            Self::HomebrewFormula => Some("brew upgrade enquadre"),
            Self::Scoop => Some("scoop update enquadre"),
            Self::Flatpak => Some("flatpak update dev.micr.enquadre"),
            Self::Snap => Some("snap refresh enquadre"),
            Self::DistroPackage | Self::Direct | Self::AppImage => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Inputs read from the environment and filesystem for install-method detection.
#[derive(Default, Clone, Debug)]
pub struct InstallContext {
    pub flatpak_id: Option<String>,
    pub flatpak_info_exists: bool,
    pub snap: Option<String>,
    pub appimage: Option<String>,
    pub scoop: Option<String>,
    pub scoop_global: Option<String>,
    pub home: Option<PathBuf>,
    /// True when a Homebrew `Caskroom/enquadre/<current_version>` directory exists for the
    /// running version with `Enquadre.app` moved out into Applications.
    pub homebrew_cask_present: bool,
}

/// Returns the cached install method for the running executable.
pub fn install_method() -> InstallMethod {
    static METHOD: OnceLock<InstallMethod> = OnceLock::new();
    *METHOD.get_or_init(|| {
        let exe = std::env::current_exe()
            .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
            .unwrap_or_default();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let homebrew_cask_present = if cfg!(target_os = "macos") {
            let mut roots = Vec::with_capacity(3);
            if let Some(prefix) = std::env::var_os("HOMEBREW_PREFIX") {
                roots.push(PathBuf::from(prefix));
            }
            roots.push(PathBuf::from("/opt/homebrew"));
            roots.push(PathBuf::from("/usr/local"));
            has_homebrew_cask_version(&roots, env!("CARGO_PKG_VERSION"))
        } else {
            false
        };
        let ctx = InstallContext {
            flatpak_id: env_non_empty("FLATPAK_ID"),
            flatpak_info_exists: cfg!(target_os = "linux") && Path::new("/.flatpak-info").exists(),
            snap: env_non_empty("SNAP"),
            appimage: env_non_empty("APPIMAGE"),
            scoop: env_non_empty("SCOOP"),
            scoop_global: env_non_empty("SCOOP_GLOBAL"),
            home,
            homebrew_cask_present,
        };
        detect_install_method(Platform::current(), &exe, &ctx)
    })
}

fn env_non_empty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Checks whether any Homebrew prefix holds a `Caskroom/enquadre/<version>` entry whose
/// `Enquadre.app` bundle was moved out into Applications (not a stale different-version dir or an
/// unmoved archive).
pub fn has_homebrew_cask_version(roots: &[PathBuf], version: &str) -> bool {
    roots.iter().any(|root| {
        let version_dir = root.join("Caskroom").join("enquadre").join(version);
        version_dir.is_dir() && !version_dir.join("Enquadre.app").exists()
    })
}

fn normalize_path(path: &Path) -> String {
    let norm = path.to_string_lossy().replace('\\', "/");
    if let Some(stripped) = norm.strip_prefix("//?/UNC/").or_else(|| norm.strip_prefix("//?/unc/")) {
        format!("//{stripped}")
    } else if let Some(stripped) = norm.strip_prefix("//?/") {
        stripped.to_owned()
    } else {
        norm
    }
}

fn is_macos_app_bundle_install(norm_exe: &str, home: Option<&Path>) -> bool {
    if norm_exe.starts_with("/Applications/Enquadre.app/") {
        return true;
    }
    if let Some(home) = home {
        let home_norm = normalize_path(home);
        let user_app = format!("{}/Applications/Enquadre.app/", home_norm.trim_end_matches('/'));
        if norm_exe.starts_with(&user_app) {
            return true;
        }
    }
    false
}

/// Pure install-method classification from platform, executable path, and environment context.
pub fn detect_install_method(platform: Platform, exe: &Path, ctx: &InstallContext) -> InstallMethod {
    let norm = normalize_path(exe);
    match platform {
        Platform::Linux => {
            if ctx.flatpak_id.as_deref().is_some_and(|s| !s.is_empty())
                || ctx.flatpak_info_exists
                || norm.starts_with("/app/")
            {
                return InstallMethod::Flatpak;
            }
            if ctx.snap.as_deref().is_some_and(|s| !s.is_empty()) || norm.starts_with("/snap/") {
                return InstallMethod::Snap;
            }
            if ctx.appimage.as_deref().is_some_and(|s| !s.is_empty()) {
                return InstallMethod::AppImage;
            }
            if norm.contains("/linuxbrew/") || norm.contains("/Cellar/") {
                return InstallMethod::HomebrewFormula;
            }
            if (norm.starts_with("/usr/") && !norm.starts_with("/usr/local/"))
                || norm.starts_with("/bin/")
                || norm.starts_with("/sbin/")
                || norm.starts_with("/nix/store/")
                || norm.starts_with("/gnu/store/")
                || norm.starts_with("/run/current-system/")
            {
                return InstallMethod::DistroPackage;
            }
            InstallMethod::Direct
        }
        Platform::MacOs => {
            if norm.contains("/Cellar/") {
                return InstallMethod::HomebrewFormula;
            }
            if norm.contains("/Caskroom/") {
                return InstallMethod::HomebrewCask;
            }
            if ctx.homebrew_cask_present && is_macos_app_bundle_install(&norm, ctx.home.as_deref()) {
                return InstallMethod::HomebrewCask;
            }
            if norm.starts_with("/nix/store/") || norm.starts_with("/opt/local/") {
                return InstallMethod::DistroPackage;
            }
            InstallMethod::Direct
        }
        Platform::Windows => {
            let lower = norm.to_ascii_lowercase();
            for root in [ctx.scoop.as_deref(), ctx.scoop_global.as_deref()].into_iter().flatten() {
                let base = root.replace('\\', "/").to_ascii_lowercase();
                let base = base.trim_end_matches('/');
                if !base.is_empty()
                    && (lower.starts_with(&format!("{base}/apps/")) || lower.starts_with(&format!("{base}/shims/")))
                {
                    return InstallMethod::Scoop;
                }
            }
            if lower.contains("/scoop/apps/enquadre/") || lower.contains("/scoop/shims/") {
                return InstallMethod::Scoop;
            }
            InstallMethod::Direct
        }
    }
}

/// Information about a newer release on GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckResult {
    UpToDate,
    UpdateAvailable(Release),
}

/// True when no check has been recorded yet or at least `CHECK_INTERVAL_SECS` have elapsed.
pub fn due_for_check(now_secs: u64, last_check_secs: u64) -> bool {
    last_check_secs == 0 || now_secs.saturating_sub(last_check_secs) >= CHECK_INTERVAL_SECS
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Restricts URLs opened from release metadata to Enquadre's own GitHub releases namespace,
/// rejecting traversal segments or encoded path separators that browsers normalize away.
pub fn safe_release_url(url: &str) -> &str {
    if url == RELEASES_URL {
        return url;
    }
    let Some(rest) = url.strip_prefix(RELEASES_PREFIX) else {
        return RELEASES_URL;
    };
    if rest.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return RELEASES_URL;
    }
    let path_part = rest.split(['?', '#']).next().unwrap_or("");
    let lower_path = path_part.to_ascii_lowercase();
    if lower_path.contains("%2e") || lower_path.contains("%2f") || lower_path.contains("%5c") {
        return RELEASES_URL;
    }
    if path_part.split('/').any(|seg| seg == "." || seg == "..") {
        return RELEASES_URL;
    }
    url
}

/// Parses the release manifest (GitHub's `/releases/latest` fields) and compares it against `current`.
pub fn evaluate_release(current: &Version, json: &str) -> Result<CheckResult, String> {
    let Some(release) = parse_latest_release(json)? else {
        return Ok(CheckResult::UpToDate);
    };
    if is_stable_update(current, &release.version) {
        Ok(CheckResult::UpdateAvailable(release))
    } else {
        Ok(CheckResult::UpToDate)
    }
}

/// Parses top-level fields from the release manifest, a subset of a GitHub release object.
pub fn parse_latest_release(json: &str) -> Result<Option<Release>, String> {
    let mut reader = JsonReader::new(json);
    let fields = reader.parse_top_level_object()?;
    if fields.draft || fields.prerelease {
        return Ok(None);
    }
    let tag = fields.tag_name.ok_or_else(|| "release response has no tag_name".to_owned())?;
    let version = Version::parse(&tag).ok_or_else(|| format!("unrecognized release tag: {tag}"))?;
    let fallback = format!("{RELEASES_PREFIX}tag/{tag}");
    let raw_url = fields.html_url.as_deref().unwrap_or(&fallback);
    let url = safe_release_url(raw_url).to_owned();
    Ok(Some(Release { version, url }))
}

/// Dedicated state file next to `settings.txt` storing the Unix timestamp (seconds) of the last
/// update-check attempt. Kept separate from `settings.txt` so the tray worker never races with
/// concurrent preference writes from `Enquadre --settings`.
fn update_state_file() -> PathBuf {
    crate::settings::file().with_file_name("update-check")
}

fn read_last_attempt(path: &Path) -> u64 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

fn write_last_attempt(path: &Path, now_secs: u64) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp.{}.{seq}", std::process::id()));
    std::fs::write(&tmp, format!("{now_secs}\n"))?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

/// Fetches the release manifest and reports whether a newer stable version is available.
/// Manual checks are never throttled by the 24-hour automatic cooldown; on success they also
/// refresh the cooldown state file best-effort. Blocks on the network; run off the UI thread.
pub fn check_latest() -> Result<CheckResult, String> {
    let span = crate::debug::span("update.check");
    let result = (|| {
        let body = fetch_latest_release_json()?;
        let outcome = evaluate_release(&current_version(), &body)?;
        let _ = write_last_attempt(&update_state_file(), unix_now());
        Ok(outcome)
    })();
    span.finish_with(|| format!("ok={}", result.is_ok()));
    result
}

/// True when the platform's update-check transport is available (always true on Windows,
/// `/usr/bin/curl` on macOS, `curl` on `PATH` on Linux).
pub fn transport_available() -> bool {
    #[cfg(windows)]
    {
        true
    }
    #[cfg(target_os = "macos")]
    {
        Path::new("/usr/bin/curl").is_file()
    }
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("PATH").is_some_and(|path| has_executable_in_path("curl", &path))
    }
}

#[cfg(target_os = "linux")]
fn has_executable_in_path(name: &str, path_env: &std::ffi::OsStr) -> bool {
    use std::os::unix::fs::PermissionsExt;

    std::env::split_paths(path_env).any(|dir| {
        let candidate = dir.join(name);
        std::fs::metadata(candidate).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    })
}

/// Spawns one low-overhead background thread that checks for updates at most once every 24 hours
/// when automatic checks are enabled. Managed installs return immediately without spawning a thread.
///
/// The attempt timestamp is recorded in memory and in the dedicated `update-check` state file
/// before each network request so failed attempts and read-only config directories both respect
/// the 24-hour cooldown without ever writing to `settings.txt`. If `curl` is missing on Linux,
/// the worker stays asleep and resumes automatically once `curl` becomes available.
pub fn spawn_background_check(on_update: impl Fn(Release) + Send + 'static) {
    if install_method().is_managed() {
        return;
    }
    let _ = std::thread::Builder::new().name("enquadre-update".into()).spawn(move || {
        std::thread::sleep(Duration::from_secs(STARTUP_DELAY_SECS));
        let state_path = update_state_file();
        let mut last_attempt = read_last_attempt(&state_path);
        let mut notified: Option<Version> = None;
        let mut logged_missing_transport = false;
        loop {
            if !transport_available() {
                if !logged_missing_transport {
                    eprintln!("Update checks require curl; waiting until curl is available.");
                    logged_missing_transport = true;
                }
                std::thread::sleep(Duration::from_secs(POLL_INTERVAL_SECS));
                continue;
            }
            logged_missing_transport = false;

            let saved = crate::settings::load();
            last_attempt = last_attempt.max(read_last_attempt(&state_path));
            let now = unix_now();
            if saved.check_updates && due_for_check(now, last_attempt) {
                last_attempt = now;
                let _ = write_last_attempt(&state_path, now);
                if let Ok(CheckResult::UpdateAvailable(release)) = check_latest()
                    && notified.as_ref() != Some(&release.version)
                {
                    notified = Some(release.version.clone());
                    on_update(release);
                }
            }
            std::thread::sleep(Duration::from_secs(POLL_INTERVAL_SECS));
        }
    });
}

/// Opens a validated Enquadre release URL in the user's default browser.
pub fn open_release_page(url: &str) {
    let target = safe_release_url(url);
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        let verb: Vec<u16> = "open\0".encode_utf16().collect();
        let wide: Vec<u16> = target.encode_utf16().chain([0]).collect();
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                wide.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("/usr/bin/open").arg(target).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(target).spawn();
    }
}

fn user_agent() -> String {
    format!("Enquadre/{}", env!("CARGO_PKG_VERSION"))
}

fn status_error(status: u32) -> String {
    format!("Update server returned HTTP {status}.")
}

#[cfg(windows)]
fn fetch_latest_release_json() -> Result<String, String> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Networking::WinHttp::*;
    use windows_sys::w;

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let agent = wide(&user_agent());
    let session = Handle(unsafe {
        WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0)
    });
    if session.0.is_null() {
        return Err("Could not initialize WinHTTP.".to_owned());
    }
    unsafe { WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 15_000) };

    let host = wide(MANIFEST_HOST);
    let connect = Handle(unsafe { WinHttpConnect(session.0, host.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0) });
    if connect.0.is_null() {
        return Err("Could not connect to the update server.".to_owned());
    }
    let path = wide(MANIFEST_PATH);

    let request = Handle(unsafe {
        WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        )
    });
    if request.0.is_null() {
        return Err("Could not open release check request.".to_owned());
    }

    let sent = unsafe { WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) };
    if sent == 0 || unsafe { WinHttpReceiveResponse(request.0, null_mut()) } == 0 {
        return Err("Could not reach the update server.".to_owned());
    }

    let mut status: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    let queried = unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut status_len,
            null_mut(),
        )
    };
    if queried == 0 {
        return Err("Could not read HTTP status.".to_owned());
    }
    if status != 200 {
        return Err(status_error(status));
    }

    let mut body = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let mut read = 0u32;
        if unsafe { WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read) } == 0 {
            return Err("Could not read response from the update server.".to_owned());
        }
        if read == 0 {
            break;
        }
        if body.len() + read as usize > MAX_RESPONSE_BYTES {
            return Err("Release response exceeded size limit.".to_owned());
        }
        body.extend_from_slice(&chunk[..read as usize]);
    }
    String::from_utf8(body).map_err(|_| "Release response was not valid UTF-8.".to_owned())
}

#[cfg(not(windows))]
fn curl_args(agent: &str) -> [&str; 13] {
    [
        // `-q` must be the first argument so ~/.curlrc cannot alter output or headers.
        "-q",
        "--silent",
        "--show-error",
        "--location",
        "--max-time",
        "15",
        "--proto",
        "=https",
        "--user-agent",
        agent,
        "--write-out",
        "\n%{http_code}",
        MANIFEST_URL,
    ]
}

#[cfg(not(windows))]
fn fetch_latest_release_json() -> Result<String, String> {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let program = if cfg!(target_os = "macos") { "/usr/bin/curl" } else { "curl" };
    let agent = user_agent();
    let mut child = Command::new(program)
        .args(curl_args(&agent))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Install curl to check for updates.".to_owned())?;

    let mut raw = Vec::new();
    let max_bytes = MAX_RESPONSE_BYTES + 16;
    if let Some(stdout) = child.stdout.take() {
        stdout
            .take((max_bytes + 1) as u64)
            .read_to_end(&mut raw)
            .map_err(|e| format!("Could not read curl output: {e}"))?;
    }
    if raw.len() > max_bytes {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Release response exceeded size limit.".to_owned());
    }
    let output = child.wait_with_output().map_err(|e| format!("curl failed: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let first = err.lines().next().unwrap_or("Could not reach the update server.").trim();
        return Err(first.to_owned());
    }
    let text = String::from_utf8(raw).map_err(|_| "Release response was not valid UTF-8.".to_owned())?;
    let (body, code_str) = text.rsplit_once('\n').ok_or_else(|| "Unexpected response from curl.".to_owned())?;
    let status: u32 = code_str.trim().parse().map_err(|_| "Could not read HTTP status.".to_owned())?;
    if status != 200 {
        return Err(status_error(status));
    }
    Ok(body.to_owned())
}

// ---- minimal JSON object reader -----------------------------------------------------------------
//
// Reads only top-level fields (`tag_name`, `html_url`, `draft`, `prerelease`) of a JSON object,
// properly skipping nested objects and arrays (such as `author.html_url` and `assets[...]`).

#[derive(Default)]
struct ReleaseFields {
    tag_name: Option<String>,
    html_url: Option<String>,
    draft: bool,
    prerelease: bool,
}

struct JsonReader<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonReader<'a> {
    fn new(input: &'a str) -> Self {
        Self { src: input, bytes: input.as_bytes(), pos: 0 }
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_top_level_object(&mut self) -> Result<ReleaseFields, String> {
        self.skip_ws();
        if self.peek() != Some(b'{') {
            return Err("expected JSON object".to_owned());
        }
        self.pos += 1;
        let mut fields = ReleaseFields::default();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(fields);
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err("expected ':' in JSON object".to_owned());
            }
            self.pos += 1;
            self.skip_ws();
            match key.as_str() {
                "tag_name" => fields.tag_name = self.parse_optional_string()?,
                "html_url" => fields.html_url = self.parse_optional_string()?,
                "draft" => fields.draft = self.parse_bool_or_skip()?,
                "prerelease" => fields.prerelease = self.parse_bool_or_skip()?,
                _ => self.skip_value(0)?,
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(fields);
                }
                _ => return Err("malformed JSON object".to_owned()),
            }
        }
    }

    fn parse_optional_string(&mut self) -> Result<Option<String>, String> {
        if self.peek() == Some(b'"') {
            Ok(Some(self.parse_string()?))
        } else {
            self.skip_value(0)?;
            Ok(None)
        }
    }

    fn parse_bool_or_skip(&mut self) -> Result<bool, String> {
        if self.bytes[self.pos..].starts_with(b"true") {
            self.pos += 4;
            Ok(true)
        } else if self.bytes[self.pos..].starts_with(b"false") {
            self.pos += 5;
            Ok(false)
        } else {
            self.skip_value(0)?;
            Ok(false)
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err("expected JSON string".to_owned());
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let start = self.pos;
            while self.pos < self.bytes.len() {
                let b = self.bytes[self.pos];
                if b == b'"' || b == b'\\' {
                    break;
                }
                self.pos += 1;
            }
            if self.pos > start {
                // Both `start` and `self.pos` stop only on ASCII `"` or `\`, so they are always
                // valid UTF-8 boundaries inside `self.src` without re-validating the remainder.
                out.push_str(&self.src[start..self.pos]);
            }
            let Some(&b) = self.bytes.get(self.pos) else {
                break;
            };
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            self.pos += 1;
            let esc = *self.bytes.get(self.pos).ok_or("unterminated JSON escape")?;
            self.pos += 1;
            match esc {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'b' => out.push('\u{0008}'),
                b'f' => out.push('\u{000C}'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'u' => {
                    let code = self.parse_hex4()?;
                    if (0xD800..=0xDBFF).contains(&code)
                        && self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u")
                    {
                        self.pos += 2;
                        let low = self.parse_hex4()?;
                        if (0xDC00..=0xDFFF).contains(&low) {
                            let scalar = 0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            if let Some(ch) = char::from_u32(scalar) {
                                out.push(ch);
                            }
                        }
                    } else if let Some(ch) = char::from_u32(code as u32) {
                        out.push(ch);
                    }
                }
                _ => return Err("invalid JSON escape".to_owned()),
            }
        }
        Err("unterminated JSON string".to_owned())
    }

    /// Scans past a JSON string in O(n) without allocating, for ignored fields like `body`.
    fn skip_string(&mut self) -> Result<(), String> {
        if self.peek() != Some(b'"') {
            return Err("expected JSON string".to_owned());
        }
        self.pos += 1;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(());
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self.bytes.get(self.pos).ok_or("unterminated JSON escape")?;
                self.pos += 1;
                match esc {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                    b'u' => {
                        let _ = self.parse_hex4()?;
                    }
                    _ => return Err("invalid JSON escape".to_owned()),
                }
            } else {
                self.pos += 1;
            }
        }
        Err("unterminated JSON string".to_owned())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let slice = self.bytes.get(self.pos..self.pos + 4).ok_or("short \\u escape")?;
        let text = std::str::from_utf8(slice).map_err(|_| "invalid \\u escape")?;
        let val = u16::from_str_radix(text, 16).map_err(|_| "invalid \\u hex")?;
        self.pos += 4;
        Ok(val)
    }

    fn skip_value(&mut self, depth: usize) -> Result<(), String> {
        if depth > 64 {
            return Err("JSON nesting too deep".to_owned());
        }
        self.skip_ws();
        match self.peek() {
            Some(b'"') => self.skip_string(),
            Some(b'{') => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.skip_ws();
                    self.skip_string()?;
                    self.skip_ws();
                    if self.peek() != Some(b':') {
                        return Err("expected ':' in nested object".to_owned());
                    }
                    self.pos += 1;
                    self.skip_value(depth + 1)?;
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => return Err("malformed nested object".to_owned()),
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.skip_value(depth + 1)?;
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => return Err("malformed JSON array".to_owned()),
                    }
                }
            }
            Some(b't') if self.bytes[self.pos..].starts_with(b"true") => {
                self.pos += 4;
                Ok(())
            }
            Some(b'f') if self.bytes[self.pos..].starts_with(b"false") => {
                self.pos += 5;
                Ok(())
            }
            Some(b'n') if self.bytes[self.pos..].starts_with(b"null") => {
                self.pos += 4;
                Ok(())
            }
            Some(b'-' | b'0'..=b'9') => {
                while let Some(&b) = self.bytes.get(self.pos) {
                    if matches!(b, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                Ok(())
            }
            _ => Err("unexpected JSON token".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_orders_versions() {
        let v012 = Version::parse("0.1.2").unwrap();
        let v013 = Version::parse("v0.1.3").unwrap();
        let v0110 = Version::parse("V0.1.10+build.5").unwrap();
        let v020_rc1 = Version::parse("v0.2.0-rc.1").unwrap();
        let v020_rc2 = Version::parse("v0.2.0-rc.2").unwrap();
        let v020_rc10 = Version::parse("v0.2.0-rc.10").unwrap();
        let v020 = Version::parse("0.2.0").unwrap();

        assert!(v012 < v013);
        assert!(v013 < v0110);
        assert!(v0110 < v020_rc1);
        assert!(v020_rc1 < v020_rc2);
        assert!(v020_rc2 < v020_rc10);
        assert!(v020_rc10 < v020);
        assert_eq!(v0110.to_string(), "0.1.10");
        assert_eq!(v020_rc1.to_string(), "0.2.0-rc.1");

        assert!(Version::parse("").is_none());
        assert!(Version::parse("0.1").is_none());
        assert!(Version::parse("0.1.2.3").is_none());
        assert!(Version::parse("v0.1.2-").is_none());
        assert!(Version::parse("v0.1.-2").is_none());
        assert!(Version::parse("latest").is_none());
    }

    #[test]
    fn stable_update_ignores_older_equal_and_prereleases() {
        let current = Version::parse("0.1.2").unwrap();
        assert!(is_stable_update(&current, &Version::parse("0.1.3").unwrap()));
        assert!(is_stable_update(&current, &Version::parse("0.1.10").unwrap()));
        assert!(!is_stable_update(&current, &Version::parse("0.1.2").unwrap()));
        assert!(!is_stable_update(&current, &Version::parse("0.1.1").unwrap()));
        assert!(!is_stable_update(&current, &Version::parse("0.2.0-rc.1").unwrap()));

        // A user on a prerelease should be offered the matching final release.
        let pre = Version::parse("0.2.0-rc.1").unwrap();
        assert!(is_stable_update(&pre, &Version::parse("0.2.0").unwrap()));
    }

    #[test]
    fn detects_linux_install_methods() {
        let plain = InstallContext::default();
        assert_eq!(
            detect_install_method(Platform::Linux, Path::new("/home/me/.local/bin/Enquadre"), &plain),
            InstallMethod::Direct
        );
        assert_eq!(
            detect_install_method(Platform::Linux, Path::new("/usr/local/bin/Enquadre"), &plain),
            InstallMethod::Direct
        );
        assert_eq!(
            detect_install_method(Platform::Linux, Path::new("/usr/bin/Enquadre"), &plain),
            InstallMethod::DistroPackage
        );
        assert_eq!(
            detect_install_method(Platform::Linux, Path::new("/nix/store/abc-enquadre/bin/Enquadre"), &plain),
            InstallMethod::DistroPackage
        );
        assert_eq!(
            detect_install_method(Platform::Linux, Path::new("/app/bin/Enquadre"), &plain),
            InstallMethod::Flatpak
        );

        let flatpak_env = InstallContext { flatpak_id: Some("dev.micr.enquadre".into()), ..Default::default() };
        assert_eq!(
            detect_install_method(Platform::Linux, Path::new("/tmp/Enquadre"), &flatpak_env),
            InstallMethod::Flatpak
        );

        let flatpak_file = InstallContext { flatpak_info_exists: true, ..Default::default() };
        assert_eq!(
            detect_install_method(Platform::Linux, Path::new("/tmp/Enquadre"), &flatpak_file),
            InstallMethod::Flatpak
        );

        let snap_env = InstallContext { snap: Some("/snap/enquadre/1".into()), ..Default::default() };
        assert_eq!(
            detect_install_method(Platform::Linux, Path::new("/tmp/Enquadre"), &snap_env),
            InstallMethod::Snap
        );

        let appimage_env = InstallContext {
            appimage: Some("/home/me/Applications/Enquadre.AppImage".into()),
            ..Default::default()
        };
        assert_eq!(
            detect_install_method(Platform::Linux, Path::new("/tmp/.mount_Enquadre/Enquadre"), &appimage_env),
            InstallMethod::AppImage
        );
        assert!(!InstallMethod::AppImage.is_managed());
        assert!(InstallMethod::Flatpak.is_managed());
        assert!(InstallMethod::DistroPackage.is_managed());
    }

    #[test]
    fn detects_macos_install_methods_with_real_caskroom_dir() {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let temp_prefix = std::env::temp_dir().join(format!("enquadre-brew-{}-{nonce}", std::process::id()));
        let old_cask_dir = temp_prefix.join("Caskroom").join("enquadre").join("0.1.1");
        std::fs::create_dir_all(&old_cask_dir).unwrap();

        // A stale Caskroom directory for an older version must not claim the running 0.1.2 copy.
        assert!(!has_homebrew_cask_version(std::slice::from_ref(&temp_prefix), "0.1.2"));

        // Matching version directory with Enquadre.app still unmoved inside Caskroom does not claim /Applications.
        let matching_dir = temp_prefix.join("Caskroom").join("enquadre").join("0.1.2");
        let unmoved_app = matching_dir.join("Enquadre.app");
        std::fs::create_dir_all(&unmoved_app).unwrap();
        assert!(!has_homebrew_cask_version(std::slice::from_ref(&temp_prefix), "0.1.2"));

        // Once Homebrew moves Enquadre.app out into /Applications, the version dir matches.
        std::fs::remove_dir_all(&unmoved_app).unwrap();
        assert!(has_homebrew_cask_version(std::slice::from_ref(&temp_prefix), "0.1.2"));

        let brew_ctx = InstallContext {
            home: Some(PathBuf::from("/Users/alice")),
            homebrew_cask_present: has_homebrew_cask_version(std::slice::from_ref(&temp_prefix), "0.1.2"),
            ..Default::default()
        };
        assert_eq!(
            detect_install_method(
                Platform::MacOs,
                Path::new("/Applications/Enquadre.app/Contents/MacOS/Enquadre"),
                &brew_ctx,
            ),
            InstallMethod::HomebrewCask
        );
        assert_eq!(InstallMethod::HomebrewCask.upgrade_command(), Some("brew upgrade --cask enquadre"));
        // A local dev binary on a machine that also has Homebrew Cask installed stays Direct.
        assert_eq!(
            detect_install_method(
                Platform::MacOs,
                Path::new("/Users/alice/src/enquadre/target/debug/Enquadre"),
                &brew_ctx,
            ),
            InstallMethod::Direct
        );

        std::fs::remove_dir_all(&temp_prefix).unwrap();
        assert!(!has_homebrew_cask_version(&[temp_prefix], "0.1.2"));

        // Plain DMG drag-install to /Applications with no Caskroom entry is Direct.
        let dmg_ctx = InstallContext {
            home: Some(PathBuf::from("/Users/alice")),
            homebrew_cask_present: false,
            ..Default::default()
        };
        assert_eq!(
            detect_install_method(
                Platform::MacOs,
                Path::new("/Applications/Enquadre.app/Contents/MacOS/Enquadre"),
                &dmg_ctx,
            ),
            InstallMethod::Direct
        );
        // Caskroom executable is HomebrewCask; Cellar executable is HomebrewFormula.
        assert_eq!(
            detect_install_method(
                Platform::MacOs,
                Path::new("/opt/homebrew/Caskroom/enquadre/0.1.2/Enquadre.app/Contents/MacOS/Enquadre"),
                &dmg_ctx,
            ),
            InstallMethod::HomebrewCask
        );
        assert_eq!(
            detect_install_method(
                Platform::MacOs,
                Path::new("/opt/homebrew/Cellar/enquadre/0.1.2/bin/Enquadre"),
                &dmg_ctx,
            ),
            InstallMethod::HomebrewFormula
        );
        assert_eq!(InstallMethod::HomebrewFormula.upgrade_command(), Some("brew upgrade enquadre"));
    }

    #[test]
    fn detects_windows_install_methods() {
        let plain = InstallContext::default();
        assert_eq!(
            detect_install_method(
                Platform::Windows,
                Path::new(r"C:\Users\me\AppData\Local\Programs\Enquadre\Enquadre.exe"),
                &plain,
            ),
            InstallMethod::Direct
        );
        assert_eq!(
            detect_install_method(Platform::Windows, Path::new(r"D:\Portable\Enquadre\Enquadre.exe"), &plain),
            InstallMethod::Direct
        );
        // Default Scoop location without SCOOP env var set.
        assert_eq!(
            detect_install_method(
                Platform::Windows,
                Path::new(r"C:\Users\me\scoop\apps\enquadre\0.1.2\Enquadre.exe"),
                &plain,
            ),
            InstallMethod::Scoop
        );
        // Custom SCOOP root via env var, including Windows verbatim \\?\ paths from canonicalize().
        let custom_scoop = InstallContext { scoop: Some(r"D:\Tools\MyScoop".into()), ..Default::default() };
        assert_eq!(
            detect_install_method(
                Platform::Windows,
                Path::new(r"d:\tools\myscoop\apps\enquadre\current\Enquadre.exe"),
                &custom_scoop,
            ),
            InstallMethod::Scoop
        );
        assert_eq!(
            detect_install_method(
                Platform::Windows,
                Path::new(r"\\?\D:\Tools\MyScoop\apps\enquadre\0.1.2\Enquadre.exe"),
                &custom_scoop,
            ),
            InstallMethod::Scoop
        );
        assert!(InstallMethod::Scoop.is_managed());
    }

    #[test]
    fn parses_github_release_json_ignoring_nested_fields() {
        // Real GitHub Releases API shape: nested `author.html_url` appears alongside top-level `html_url`,
        // and `body` contains escaped quotes and braces.
        let payload = r#"{
            "author": {
                "login": "github-actions[bot]",
                "html_url": "https://github.com/apps/github-actions"
            },
            "body": "notes with \"quotes\" and {braces} and [brackets]",
            "draft": false,
            "prerelease": false,
            "assets": [
                {"name": "Enquadre.exe", "html_url": "https://evil.example/nope"}
            ],
            "tag_name": "v0.1.3",
            "html_url": "https:\/\/github.com\/Microck\/enquadre\/releases\/tag\/v0.1.3"
        }"#;
        let current = Version::parse("0.1.2").unwrap();
        let outcome = evaluate_release(&current, payload).unwrap();
        assert_eq!(
            outcome,
            CheckResult::UpdateAvailable(Release {
                version: Version::parse("0.1.3").unwrap(),
                url: "https://github.com/Microck/enquadre/releases/tag/v0.1.3".into(),
            })
        );
    }

    #[test]
    fn rejects_draft_prerelease_and_untrusted_urls() {
        let current = Version::parse("0.1.2").unwrap();

        let prerelease = r#"{"tag_name":"v0.2.0","prerelease":true,"draft":false}"#;
        assert_eq!(evaluate_release(&current, prerelease).unwrap(), CheckResult::UpToDate);

        let draft = r#"{"tag_name":"v0.2.0","prerelease":false,"draft":true}"#;
        assert_eq!(evaluate_release(&current, draft).unwrap(), CheckResult::UpToDate);

        let bad_url = r#"{"tag_name":"v0.2.0","html_url":"https://evil.example/phish","draft":false}"#;
        assert_eq!(
            evaluate_release(&current, bad_url).unwrap(),
            CheckResult::UpdateAvailable(Release {
                version: Version::parse("0.2.0").unwrap(),
                url: RELEASES_URL.into(),
            })
        );

        // Traversal segments, encoded separators, and backslashes must fall back to RELEASES_URL.
        assert_eq!(
            safe_release_url("https://github.com/Microck/enquadre/releases/tag/../../other/repo"),
            RELEASES_URL
        );
        assert_eq!(
            safe_release_url("https://github.com/Microck/enquadre/releases/%2e%2e/issues"),
            RELEASES_URL
        );
        assert_eq!(
            safe_release_url("https://github.com/Microck/enquadre/releases/tag/v0.2.0%2f.."),
            RELEASES_URL
        );
        assert_eq!(
            safe_release_url("https://github.com/Microck/enquadre/releases/tag\\..\\evil"),
            RELEASES_URL
        );
        assert_eq!(
            safe_release_url("https://github.com/Microck/enquadre/releases/tag/v0.2.0"),
            "https://github.com/Microck/enquadre/releases/tag/v0.2.0"
        );
    }

    #[test]
    fn skips_large_release_body_linearly_and_persists_attempt_state() {
        let big_body = "note ✨ ".repeat(20_000);
        let payload = format!(
            r#"{{"body":"{big_body}","tag_name":"v0.3.0","html_url":"https://github.com/Microck/enquadre/releases/tag/v0.3.0","draft":false,"prerelease":false}}"#
        );
        let current = Version::parse("0.1.2").unwrap();
        assert_eq!(
            evaluate_release(&current, &payload).unwrap(),
            CheckResult::UpdateAvailable(Release {
                version: Version::parse("0.3.0").unwrap(),
                url: "https://github.com/Microck/enquadre/releases/tag/v0.3.0".into(),
            })
        );

        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("enquadre-state-{}-{nonce}", std::process::id()));
        let state = dir.join("update-check");
        assert_eq!(read_last_attempt(&state), 0);
        write_last_attempt(&state, 1_700_000_123).unwrap();
        assert_eq!(read_last_attempt(&state), 1_700_000_123);
        write_last_attempt(&state, 1_700_090_000).unwrap();
        assert_eq!(read_last_attempt(&state), 1_700_090_000);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn respects_check_interval() {
        assert!(due_for_check(1_700_000_000, 0));
        assert!(!due_for_check(1_700_000_000, 1_700_000_000 - CHECK_INTERVAL_SECS + 1));
        assert!(due_for_check(1_700_000_000, 1_700_000_000 - CHECK_INTERVAL_SECS));
        // Clock moved backwards slightly: do not hammer the API.
        assert!(!due_for_check(1_700_000_000, 1_700_000_500));
    }

    #[cfg(not(windows))]
    #[test]
    fn curl_disables_user_config_first() {
        let args = curl_args("Enquadre/0.1.2");
        assert_eq!(args[0], "-q");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn finds_executable_in_path_ignoring_non_executables() {
        use std::os::unix::fs::PermissionsExt;

        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("enquadre-path-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let candidate = dir.join("curl");
        std::fs::write(&candidate, "#!/bin/sh\n").unwrap();

        std::fs::set_permissions(&candidate, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!has_executable_in_path("curl", dir.as_os_str()));

        std::fs::set_permissions(&candidate, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(has_executable_in_path("curl", dir.as_os_str()));

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
