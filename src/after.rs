//! "After capture": an optional command run after every copy or save, with the image as a file.
//!
//! Set it in the settings file as `after <command>`. `{file}` in the command becomes the image's
//! path (quoted); without it, the path is added at the end. It runs through the system shell
//! (`cmd /C` on Windows, `sh -c` elsewhere), so pipes and quoting work as usual. When the command
//! prints a link (the first http:// or https:// address in its output, JSON included), that
//! link is put on the clipboard instead of the image, which turns one `curl` line into an uploader for any server:
//!
//! ```text
//! after curl -s -F file=@{file} https://example.com/upload
//! ```

use image::RgbaImage;
use std::fs::{self, DirBuilder};
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// The configured command, if any.
pub fn command() -> Option<String> {
    crate::settings::load().after.filter(|c| !c.trim().is_empty())
}

/// Formats an after-capture failure with a concrete next step for desktop notifications.
pub fn failure_message(error: &str) -> String {
    let detail = error.trim().trim_end_matches('.');
    if detail.is_empty() {
        "After-capture command failed. Check the After capture command in Settings.".to_owned()
    } else {
        format!("After-capture command failed: {detail}. Check the After capture command in Settings.")
    }
}

/// Runs `command` on a copied image, keeping its own temporary PNG until the command exits.
pub fn run_on_image(command: &str, image: &RgbaImage) -> Result<Option<String>, String> {
    static NEXT_CAPTURE: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir();
    let pid = std::process::id();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = DirBuilder::new();
        builder.mode(0o700);
        builder
    };
    #[cfg(not(unix))]
    let builder = DirBuilder::new();
    // Reserve a directory atomically: a stale one may survive an earlier process with this PID.
    let dir = loop {
        let id = NEXT_CAPTURE.fetch_add(1, Ordering::Relaxed);
        let dir = root.join(format!("Enquadre-{pid}-{id}"));
        match builder.create(&dir) {
            Ok(()) => break dir,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    };
    let path = dir.join("Enquadre capture.png");
    let outcome = crate::render::save_png(image, &path)
        .map_err(|e| e.to_string())
        .and_then(|()| run(command, &path));
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir(&dir);
    outcome
}

/// Runs `command` on `file` and returns the link it printed, if any. An error is the first
/// line of the command's error output. Blocks until the command exits; call it off the UI
/// thread.
pub fn run(command: &str, file: &Path) -> Result<Option<String>, String> {
    #[cfg(windows)]
    let quoted = format!("\"{}\"", file.display());
    #[cfg(not(windows))]
    let quoted = format!("'{}'", file.to_string_lossy().replace('\'', "'\\''"));
    let line = if command.contains("{file}") {
        command.replace("{file}", &quoted)
    } else {
        format!("{command} {quoted}")
    };
    let span = crate::debug::span("after.run");
    let output = shell(&line).output().map_err(|e| e.to_string())?;
    let ok = output.status.success();
    span.finish_with(|| format!("ok={ok}"));
    if !ok {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(error.lines().next().unwrap_or("the command failed").trim().to_owned());
    }
    Ok(link_in(&String::from_utf8_lossy(&output.stdout)))
}

/// The first http(s) link in the command's output, which may be bare or inside JSON.
fn link_in(output: &str) -> Option<String> {
    // JSON may escape slashes as \/.
    let output = output.replace("\\/", "/");
    let start = ["http://", "https://"].into_iter().filter_map(|scheme| output.find(scheme)).min()?;
    Some(
        output[start..]
            .chars()
            .take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '<' | '>'))
            .collect(),
    )
}

/// The system shell running `line`.
fn shell(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("cmd");
        // CREATE_NO_WINDOW: no console flashes up. raw_arg keeps the user's quoting exactly as
        // typed for cmd.exe.
        command.arg("/C").raw_arg(line).creation_flags(0x0800_0000);
        command
    }
    #[cfg(not(windows))]
    {
        let mut command = Command::new("sh");
        command.arg("-c").arg(line);
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_links_bare_and_in_json() {
        assert_eq!(link_in("https://x.dev/a.png\n").as_deref(), Some("https://x.dev/a.png"));
        assert_eq!(
            link_in(r#"{"files":["https:\/\/img.example.com\/Ab3.png"],"ok":true}"#).as_deref(),
            Some("https://img.example.com/Ab3.png")
        );
        assert!(link_in("uploaded").is_none());
    }

    #[test]
    fn keeps_the_first_link_and_its_commas() {
        assert_eq!(
            link_in("http://example.com/a,b.png https://example.com/help").as_deref(),
            Some("http://example.com/a,b.png"),
        );
    }

    #[cfg(unix)]
    #[test]
    fn upload_template_passes_the_form_argument_as_one_word() {
        let outcome = run_on_image(
            r#"set -- file=@{file}; test "$#" -eq 1 && test -f "${1#file=@}" && echo https://example.com/x.png"#,
            &RgbaImage::new(2, 2),
        );
        assert_eq!(outcome, Ok(Some("https://example.com/x.png".to_owned())));
    }

    #[test]
    fn runs_with_the_file_and_reads_the_link() {
        let image = RgbaImage::new(2, 2);
        let check = if cfg!(windows) { "if exist {file} echo https://example.com/x.png" } else { "test -f {file} && echo https://example.com/x.png" };
        let outcome = run_on_image(check, &image);
        assert_eq!(outcome, Ok(Some("https://example.com/x.png".to_owned())));
        assert!(run("exit 3", Path::new("/nonexistent")).is_err());
    }

    #[test]
    fn failure_message_states_what_failed_and_what_to_check() {
        assert_eq!(
            failure_message("upload failed"),
            "After-capture command failed: upload failed. Check the After capture command in Settings."
        );
        assert_eq!(
            failure_message("curl timed out."),
            "After-capture command failed: curl timed out. Check the After capture command in Settings."
        );
        assert_eq!(
            failure_message("   "),
            "After-capture command failed. Check the After capture command in Settings."
        );
    }
}
