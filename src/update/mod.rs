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
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod install;
pub use install::{InstallMethod, install_method};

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
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|err| format!("invalid release JSON: {err}"))?;
    let obj = value.as_object().ok_or_else(|| "expected JSON object".to_owned())?;
    if obj.get("draft").and_then(serde_json::Value::as_bool).unwrap_or(false)
        || obj.get("prerelease").and_then(serde_json::Value::as_bool).unwrap_or(false)
    {
        return Ok(None);
    }
    let tag = obj
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "release response has no tag_name".to_owned())?;
    let version = Version::parse(tag).ok_or_else(|| format!("unrecognized release tag: {tag}"))?;
    let fallback = format!("{RELEASES_PREFIX}tag/{tag}");
    let raw_url = obj.get("html_url").and_then(serde_json::Value::as_str).unwrap_or(&fallback);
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

    #[test]
    fn rejects_malformed_non_object_or_missing_tag_json() {
        assert!(parse_latest_release("not json").is_err());
        assert!(parse_latest_release("[1, 2, 3]").is_err());
        assert!(parse_latest_release(r#"{"html_url":"https://github.com/Microck/enquadre/releases"}"#).is_err());
        // Null or non-string html_url falls back to the tag URL.
        let release = parse_latest_release(r#"{"tag_name":"v0.2.0","html_url":null}"#)
            .unwrap()
            .unwrap();
        assert_eq!(release.version, Version::parse("0.2.0").unwrap());
        assert_eq!(release.url, "https://github.com/Microck/enquadre/releases/tag/v0.2.0");
    }
}

