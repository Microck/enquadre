//! Saved settings, shared by the tray and editor processes.
//!
//! One `name value...` line each in `settings.txt`, in the platform's per-user app folder.
//! Every change is a read-modify-write of the whole file (`update`), so the tray and an editor
//! process can each change their own lines without overwriting the other's. Missing or
//! unreadable lines keep their defaults.

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Windows capture shortcut as (modifiers, virtual key). `None` uses the default.
    pub shortcut: Option<(u32, u32)>,
    /// macOS and Linux capture shortcut as a `global-hotkey` accelerator ("shift+super+KeyS").
    pub hotkey: Option<String>,
    /// Snap to windows on the capture screen.
    pub snap: bool,
    /// Show the magnifier next to the pointer on the capture screen.
    pub magnifier: bool,
    pub guides: bool,
    /// Draw the mouse pointer into captures.
    pub cursor: bool,
    /// Capture-bar buttons show only their icons, without labels.
    pub icon_only: bool,
    /// JPEG quality, 1 to 100. WebP is always lossless and PNG has no quality.
    pub quality: u8,
    /// Default save folder, or the folder of the last dialog save when `ask_save` is on.
    pub folder: Option<PathBuf>,
    /// Ask where to save with a dialog; when false, Save writes directly to `save_folder()`.
    pub ask_save: bool,
    /// Ask before Escape discards unsaved edits. Configurable only in settings.txt.
    pub confirm_discard: bool,
    /// The editor's last tool, colors and sizes (`editor_ui::Prefs`), stored opaquely.
    pub editor: Option<String>,
    /// Which shortcut copies as soon as a selection is made, skipping the action bar.
    pub quick_copy: Quick,
    /// The quick-copy shortcut for `Quick::Own`, as a `global-hotkey` accelerator on every
    /// platform ("shift+Delete"). `None` adds a modifier to the main shortcut
    /// (`settings_ui::quick_accelerator`).
    pub copy_shortcut: Option<String>,
    /// Which shortcut saves as soon as a selection is made, to the save folder without a
    /// dialog. With quick copy also on the main shortcut, that shortcut does both.
    pub quick_save: Quick,
    /// The quick-save shortcut for `Quick::Own`, like `copy_shortcut`.
    pub save_shortcut: Option<String>,
    /// The last image saved, by any process, for Show last saved file.
    pub last_save: Option<PathBuf>,
    /// The first-launch window (`welcome`) has been shown.
    pub onboarded: bool,
    /// Seconds to wait between the shortcut and the screenshot, 0 to 10.
    pub delay: u8,
    /// A command run after every copy or save (`after::run`).
    pub after: Option<String>,
    /// Play a shutter sound on capture confirmation and a done sound after copy or save.
    pub sound: bool,
    /// Confirm copies and saves with a notification (Windows tray, Linux desktop). Errors always show.
    pub notifications: bool,
    /// macOS: show Enquadre in the Dock in addition to the menu bar.
    pub dock_icon: bool,
    /// Last region and output for R across Wayland and standalone X11 capture processes.
    pub region: Option<(String, [i32; 4])>,
    /// Copies and saves made from the editor, counted until the star reminder is answered
    /// (`editor_ui::star_wait`). Internal state, not an option.
    pub exports: u32,
    /// The editor's one-time GitHub star reminder was answered or dismissed; it never shows
    /// again. Internal state, not an option.
    pub star_answered: bool,
    /// Check GitHub Releases once a day for newer versions (direct installs only).
    pub check_updates: bool,
    pub ocr_engine: Option<OcrEngine>,
    pub pii_mode: Option<PiiMode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OcrEngine {
    System,
    Paddle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PiiMode {
    Basic,
    Model,
}

/// Where a quick action (copy or save on release) lives: off, on the main shortcut, or on a
/// shortcut of its own (the main one then keeps the Copy/Save/Edit bar).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Quick {
    #[default]
    Off,
    Main,
    Own,
}

/// What started a capture: the main shortcut (or the tray's Capture), or one of the quick
/// shortcuts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trigger {
    Main,
    Copy,
    Save,
}

/// What finishing a selection does at once, skipping the action bar. Neither: show the bar.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct QuickActions {
    pub copy: bool,
    pub save: bool,
}

impl QuickActions {
    pub fn any(self) -> bool {
        self.copy || self.save
    }
}

impl Settings {
    /// The quick actions a capture started by `trigger` runs.
    pub fn quick_actions(&self, trigger: Trigger) -> QuickActions {
        match trigger {
            Trigger::Main => QuickActions { copy: self.quick_copy == Quick::Main, save: self.quick_save == Quick::Main },
            Trigger::Copy => QuickActions { copy: true, save: false },
            Trigger::Save => QuickActions { copy: false, save: true },
        }
    }

    /// Configured save folder with a leading `~` expanded, if one is set.
    pub fn configured_folder(&self) -> Option<PathBuf> {
        self.folder.as_deref().map(|folder| expand_tilde(folder, &home_dir()))
    }

    /// Where saves without a dialog go: the configured folder (with `~` expanded), else Pictures.
    pub fn save_folder(&self) -> PathBuf {
        self.configured_folder().unwrap_or_else(|| home_dir().join("Pictures"))
    }
}

fn home_dir() -> PathBuf {
    PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default())
}

fn expand_tilde(path: &std::path::Path, home: &std::path::Path) -> PathBuf {
    let Some(raw) = path.to_str() else {
        return path.to_path_buf();
    };
    if raw == "~" {
        return home.to_path_buf();
    }
    let rest = raw.strip_prefix("~/").or_else(|| {
        #[cfg(windows)]
        {
            raw.strip_prefix("~\\")
        }
        #[cfg(not(windows))]
        {
            None
        }
    });
    if let Some(rest) = rest {
        let rest = rest.trim_start_matches(std::path::is_separator);
        return if rest.is_empty() {
            home.to_path_buf()
        } else {
            home.join(rest)
        };
    }
    path.to_path_buf()
}

fn record_saved(saved: &mut Settings, path: &std::path::Path) {
    // Only dialog saves remember the last folder used; when ask_save is off, folder is the
    // fixed default save location and a one-off Save As dialog should not overwrite it.
    if saved.ask_save {
        saved.folder = path.parent().map(|folder| folder.to_owned());
    }
    saved.last_save = Some(path.to_owned());
}

/// Records a finished save: its folder for the next save dialog (when `ask_save` is on), and
/// the file for Show last saved file. A failure here isn't worth bothering the user about.
pub fn saved(path: &std::path::Path) {
    let _ = update(|saved| record_saved(saved, path));
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shortcut: None,
            hotkey: None,
            snap: true,
            magnifier: true,
            guides: false,
            cursor: false,
            icon_only: false,
            quality: 92,
            folder: None,
            ask_save: true,
            confirm_discard: true,
            editor: None,
            region: None,
            after: None,
            sound: false,
            notifications: false,
            dock_icon: false,
            quick_copy: Quick::Off,
            copy_shortcut: None,
            quick_save: Quick::Off,
            save_shortcut: None,
            last_save: None,
            onboarded: false,
            delay: 0,
            exports: 0,
            star_answered: false,
            check_updates: true,
            ocr_engine: None,
            pii_mode: None,
        }
    }
}

/// Per-user app folder holding `settings.txt`, lock files, and opt-in `debug.jsonl`.
/// `ENQUADRE_SETTINGS_DIR` overrides the folder, for tests.
pub fn dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("ENQUADRE_SETTINGS_DIR") {
        return PathBuf::from(dir);
    }
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("Enquadre")
}

/// `ENQUADRE_SETTINGS_DIR` overrides the folder, for tests.
pub fn file() -> PathBuf {
    dir().join("settings.txt")
}

pub fn load() -> Settings {
    let _span = crate::debug::slow_span("settings.load", crate::debug::SLOW_IO_US);
    load_file(&file()).unwrap_or_default()
}

fn load_file(path: &std::path::Path) -> std::io::Result<Settings> {
    // Windows can reject a replacement while another process has the destination open.
    #[cfg(windows)]
    let lock = settings_lock(path)?;
    #[cfg(windows)]
    lock.lock_shared()?;
    Ok(parse(&std::fs::read_to_string(path)?))
}

// Lock a stable sibling because replacing settings.txt changes its file identity.
fn settings_lock(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true)
        .open(path.with_extension("lock"))
}

/// Applies `change` to the settings on disk, writes them back and returns what `change`
/// returned. A change that must be checked against other settings (a shortcut against the
/// others) checks the ones it is given, read from the file just now, rather than a copy another
/// window may have made stale; to refuse, it leaves them as they are.
pub fn update<T>(change: impl FnOnce(&mut Settings) -> T) -> std::io::Result<T> {
    let _span = crate::debug::slow_span("settings.update", crate::debug::SLOW_IO_US);
    update_file(&file(), change)
}

fn update_file<T>(path: &std::path::Path, change: impl FnOnce(&mut Settings) -> T) -> std::io::Result<T> {
    use std::io::Write;

    let dir = path.parent().expect("settings file has a folder");
    std::fs::create_dir_all(dir)?;
    let lock = settings_lock(path)?;
    lock.lock()?;
    let mut settings = match std::fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
        Err(e) => return Err(e),
    };
    let answer = change(&mut settings);
    if let Some((name, _)) = &settings.region
        && name.contains(['\n', '\r'])
    {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "monitor name contains a line break"));
    }
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(format(&settings).as_bytes())?;
    temp.persist(path)?;
    Ok(answer)
}

fn parse(text: &str) -> Settings {
    let mut settings = Settings::default();
    for line in text.lines() {
        let (name, value) = line.split_once(' ').unwrap_or((line, ""));
        match name {
            "shortcut" => {
                if let Some((mods, key)) = value.split_once(' ')
                    && let (Ok(mods), Ok(key)) = (mods.parse(), key.parse())
                {
                    settings.shortcut = Some((mods, key));
                }
            }
            "hotkey" if !value.is_empty() => settings.hotkey = Some(value.to_owned()),
            "snap" => settings.snap = value == "on",
            "guides" => settings.guides = value == "on",
            "magnifier" => settings.magnifier = value == "on",
            "cursor" => settings.cursor = value == "on",
            "icon-only" => settings.icon_only = value == "on",
            "sound" => settings.sound = value == "on",
            "notifications" => settings.notifications = value == "on",
            "dock-icon" => settings.dock_icon = value == "on",
            "quality" => {
                if let Ok(q) = value.parse::<u8>() {
                    settings.quality = q.clamp(1, 100);
                }
            }
            "folder" if !value.is_empty() => settings.folder = Some(value.into()),
            "ask-save" => settings.ask_save = value == "on",
            "confirm-discard" => settings.confirm_discard = value != "off",
            "editor" if !value.is_empty() => settings.editor = Some(value.to_owned()),
            "quick-copy" => settings.quick_copy = parse_quick(value),
            "quick-save" => settings.quick_save = parse_quick(value),
            "copy-shortcut" if !value.is_empty() => settings.copy_shortcut = Some(value.to_owned()),
            "save-shortcut" if !value.is_empty() => settings.save_shortcut = Some(value.to_owned()),
            "last-save" if !value.is_empty() => settings.last_save = Some(value.into()),
            "onboarded" => settings.onboarded = value == "on",
            "delay" => {
                if let Ok(d) = value.parse::<u8>() {
                    settings.delay = d.min(10);
                }
            }
            "after" if !value.trim().is_empty() => settings.after = Some(value.trim().to_owned()),
            "exports" => settings.exports = value.parse().unwrap_or(0),
            "star-answered" => settings.star_answered = value == "on",
            "ocr-engine" => settings.ocr_engine = match value {
                "system" => Some(OcrEngine::System),
                "paddle" => Some(OcrEngine::Paddle),
                _ => None,
            },
            "pii-mode" => settings.pii_mode = match value {
                "basic" => Some(PiiMode::Basic),
                "model" => Some(PiiMode::Model),
                _ => None,
            },
            "check-updates" => settings.check_updates = value == "on",
            "region" => {
                if let Some(region) = parse_region(value) {
                    settings.region = Some(region);
                }
            }
            _ => {}
        }
    }
    settings
}

fn parse_region(value: &str) -> Option<(String, [i32; 4])> {
    // RandR monitor names can contain spaces. Only the last four fields are coordinates.
    let mut fields = value.rsplitn(5, ' ');
    let mut rect = [0; 4];
    for coordinate in rect.iter_mut().rev() {
        *coordinate = fields.next()?.parse().ok()?;
    }
    let name = fields.next()?;
    (!name.contains('\r')).then(|| (name.to_owned(), rect))
}

fn parse_quick(value: &str) -> Quick {
    match value {
        "main" => Quick::Main,
        "own" => Quick::Own,
        _ => Quick::Off,
    }
}

fn quick_name(quick: Quick) -> &'static str {
    match quick {
        Quick::Off => "off",
        Quick::Main => "main",
        Quick::Own => "own",
    }
}

fn format(settings: &Settings) -> String {
    let mut text = String::new();
    if let Some((mods, key)) = settings.shortcut {
        text += &format!("shortcut {mods} {key}\n");
    }
    if let Some(hotkey) = &settings.hotkey {
        text += &format!("hotkey {hotkey}\n");
    }
    text += &format!("snap {}\n", if settings.snap { "on" } else { "off" });
    text += &format!("guides {}\n", if settings.guides { "on" } else { "off" });
    text += &format!("magnifier {}\n", if settings.magnifier { "on" } else { "off" });
    text += &format!("cursor {}\n", if settings.cursor { "on" } else { "off" });
    text += &format!("icon-only {}\n", if settings.icon_only { "on" } else { "off" });
    text += &format!("sound {}\n", if settings.sound { "on" } else { "off" });
    text += &format!("notifications {}\n", if settings.notifications { "on" } else { "off" });
    text += &format!("dock-icon {}\n", if settings.dock_icon { "on" } else { "off" });
    text += &format!("quality {}\n", settings.quality);
    text += &format!("quick-copy {}\n", quick_name(settings.quick_copy));
    if let Some(keys) = &settings.copy_shortcut {
        text += &format!("copy-shortcut {keys}\n");
    }
    text += &format!("quick-save {}\n", quick_name(settings.quick_save));
    if let Some(keys) = &settings.save_shortcut {
        text += &format!("save-shortcut {keys}\n");
    }
    if let Some(path) = &settings.last_save {
        text += &format!("last-save {}\n", path.display());
    }
    if settings.onboarded {
        text += "onboarded on\n";
    }
    text += &format!("delay {}\n", settings.delay);
    if let Some(folder) = &settings.folder {
        text += &format!("folder {}\n", folder.display());
    }
    text += &format!("ask-save {}\n", if settings.ask_save { "on" } else { "off" });
    text += &format!("confirm-discard {}\n", if settings.confirm_discard { "on" } else { "off" });
    if let Some(after) = &settings.after {
        text += &format!("after {after}\n");
    }
    if let Some(editor) = &settings.editor {
        text += &format!("editor {editor}\n");
    }
    if let Some((name, r)) = &settings.region {
        text += &format!("region {name} {} {} {} {}\n", r[0], r[1], r[2], r[3]);
    }
    if settings.exports > 0 {
        text += &format!("exports {}\n", settings.exports);
    }
    if settings.star_answered {
        text += "star-answered on\n";
    }
    if let Some(engine) = settings.ocr_engine {
        text += match engine { OcrEngine::System => "ocr-engine system\n", OcrEngine::Paddle => "ocr-engine paddle\n" };
    }
    if let Some(mode) = settings.pii_mode {
        text += match mode { PiiMode::Basic => "pii-mode basic\n", PiiMode::Model => "pii-mode model\n" };
    }
    text += &format!("check-updates {}\n", if settings.check_updates { "on" } else { "off" });
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_region_keeps_the_monitor_name_and_coordinates_between_processes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.txt");
        let region = ("HDMI 1".to_owned(), [56, 48, 64, 56]);
        update_file(&path, |s| s.region = Some(region.clone())).unwrap();
        update_file(&path, |s| s.snap = false).unwrap();
        let saved = load_file(&path).unwrap();
        assert_eq!(saved.region, Some(region));
        assert!(!saved.snap);
    }

    #[test]
    fn pii_mode_round_trips_through_settings_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.txt");
        update_file(&path, |s| s.pii_mode = Some(PiiMode::Model)).unwrap();
        assert_eq!(load_file(&path).unwrap().pii_mode, Some(PiiMode::Model));
        update_file(&path, |s| s.pii_mode = Some(PiiMode::Basic)).unwrap();
        assert_eq!(load_file(&path).unwrap().pii_mode, Some(PiiMode::Basic));
    }

    #[test]
    fn a_malformed_region_does_not_clear_an_unnamed_output() {
        let saved = parse("region  1 2 3 4\nregion screen 5 6 broken 8\nregion bad\rname 5 6 7 8\n");
        assert_eq!(saved.region, Some((String::new(), [1, 2, 3, 4])));
    }

    #[test]
    fn monitor_names_cannot_add_settings_lines_or_erase_the_last_region() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.txt");
        let previous = ("screen".to_owned(), [1, 2, 3, 4]);
        update_file(&path, |s| s.region = Some(previous.clone())).unwrap();
        for name in ["screen\nafter echo", "screen\r"] {
            let error = update_file(&path, |s| s.region = Some((name.into(), [5, 6, 7, 8]))).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        }
        let saved = load_file(&path).unwrap();
        assert_eq!(saved.after, None);
        assert_eq!(saved.region, Some(previous));
    }

    #[test]
    fn concurrent_updates_keep_every_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.txt");
        update_file(&path, |s| s.onboarded = true).unwrap();
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    start.wait();
                    for _ in 0..10 {
                        update_file(&path, |s| s.exports += 1).unwrap();
                        assert!(load_file(&path).unwrap().onboarded);
                    }
                });
            }
        });
        assert_eq!(load_file(&path).unwrap().exports, 40);
    }

    #[test]
    fn round_trips_every_field() {
        let settings = Settings {
            shortcut: Some((2, 46)),
            hotkey: Some("shift+super+KeyS".into()),
            snap: false,
            magnifier: false,
            guides: true,
            cursor: true,
            icon_only: true,
            quality: 80,
            folder: Some(r"C:\Users\me\Pictures\Shots and more".into()),
            ask_save: false,
            confirm_discard: false,
            editor: Some("tool=4 color=ff3b30".into()),
            region: Some(("DP-1".into(), [1, 2, 300, 400])),
            after: Some("curl -F file=@{file} https://example.com".into()),
            sound: true,
            notifications: true,
            dock_icon: true,
            quick_copy: Quick::Own,
            copy_shortcut: Some("shift+KeyC".into()),
            quick_save: Quick::Main,
            save_shortcut: Some("alt+KeyS".into()),
            last_save: Some(r"C:\Users\me\Pictures\Enquadre 1.png".into()),
            onboarded: true,
            delay: 3,
            exports: 7,
            star_answered: true,
            check_updates: false,
            ocr_engine: Some(OcrEngine::Paddle),
            pii_mode: Some(PiiMode::Model),
        };
        assert_eq!(parse(&format(&settings)), settings);
        assert_eq!(parse("garbage\nsnap on"), Settings::default());
    }

    #[test]
    fn sound_defaults_to_off_when_missing() {
        assert!(!Settings::default().sound);
        assert!(!parse("").sound);
        assert!(!parse("snap on\nquick-copy off\n").sound);
        assert!(format(&Settings::default()).contains("sound off\n"));
    }

    #[test]
    fn sound_parses_on_and_off() {
        assert!(parse("sound on").sound);
        assert!(!parse("sound off").sound);
        assert!(!parse("sound on\nsound off").sound);
        assert!(!parse("sound yes").sound);

        let enabled = Settings { sound: true, ..Settings::default() };
        let formatted = format(&enabled);
        assert!(formatted.contains("sound on\n"));
        assert!(parse(&formatted).sound);
    }

    #[test]
    fn notifications_defaults_to_off_when_missing() {
        assert!(!Settings::default().notifications);
        assert!(!parse("").notifications);
        assert!(!parse("snap on\nquick-copy off\n").notifications);
        assert!(format(&Settings::default()).contains("notifications off\n"));
    }

    #[test]
    fn notifications_parses_on_and_off() {
        assert!(parse("notifications on").notifications);
        assert!(!parse("notifications off").notifications);
        assert!(!parse("notifications on\nnotifications off").notifications);
        assert!(!parse("notifications yes").notifications);

        let enabled = Settings { notifications: true, ..Settings::default() };
        let formatted = format(&enabled);
        assert!(formatted.contains("notifications on\n"));
        assert!(parse(&formatted).notifications);
    }

    #[test]
    fn dock_icon_defaults_to_off_when_missing() {
        assert!(!Settings::default().dock_icon);
        assert!(!parse("").dock_icon);
        assert!(!parse("snap on\nquick-copy off\n").dock_icon);
        assert!(format(&Settings::default()).contains("dock-icon off\n"));
    }

    #[test]
    fn dock_icon_parses_on_and_off() {
        assert!(parse("dock-icon on").dock_icon);
        assert!(!parse("dock-icon off").dock_icon);
        assert!(!parse("dock-icon on\ndock-icon off").dock_icon);
        assert!(!parse("dock-icon yes").dock_icon);

        let enabled = Settings { dock_icon: true, ..Settings::default() };
        let formatted = format(&enabled);
        assert!(formatted.contains("dock-icon on\n"));
        assert!(parse(&formatted).dock_icon);
    }

    #[test]
    fn only_explicitly_turning_off_confirm_discard_skips_the_prompt() {
        assert!(parse("").confirm_discard);
        assert!(parse("confirm-discard invalid").confirm_discard);
        assert!(!parse("confirm-discard off").confirm_discard);
        assert!(parse("confirm-discard off\nconfirm-discard on").confirm_discard);
    }

    #[test]
    fn ask_save_defaults_to_on_when_missing() {
        assert!(Settings::default().ask_save);
        assert!(parse("").ask_save);
        assert!(parse("snap on\nquick-copy off\n").ask_save);
        assert!(format(&Settings::default()).contains("ask-save on\n"));
    }

    #[test]
    fn ask_save_parses_on_and_off() {
        assert!(parse("ask-save on").ask_save);
        assert!(!parse("ask-save off").ask_save);
        assert!(parse("ask-save off\nask-save on").ask_save);
        assert!(!parse("ask-save yes").ask_save);

        let disabled = Settings { ask_save: false, ..Settings::default() };
        let formatted = format(&disabled);
        assert!(formatted.contains("ask-save off\n"));
        assert!(!parse(&formatted).ask_save);
    }

    #[test]
    fn expand_tilde_resolves_home_prefix() {
        let home = std::path::Path::new("/home/vlad");
        assert_eq!(expand_tilde(std::path::Path::new("~"), home), PathBuf::from("/home/vlad"));
        assert_eq!(expand_tilde(std::path::Path::new("~/"), home), PathBuf::from("/home/vlad"));
        assert_eq!(expand_tilde(std::path::Path::new("~///"), home), PathBuf::from("/home/vlad"));
        assert_eq!(
            expand_tilde(std::path::Path::new("~/Pictures/Enquadre"), home),
            PathBuf::from("/home/vlad/Pictures/Enquadre")
        );
        assert_eq!(
            expand_tilde(std::path::Path::new("~//Pictures/Enquadre"), home),
            PathBuf::from("/home/vlad/Pictures/Enquadre")
        );
        assert_eq!(
            expand_tilde(std::path::Path::new("/tmp/shots"), home),
            PathBuf::from("/tmp/shots")
        );
    }

    #[test]
    fn record_saved_keeps_fixed_default_folder_when_ask_save_is_off() {
        let mut settings = Settings {
            folder: Some(PathBuf::from("/home/vlad/Pictures/Enquadre")),
            ask_save: false,
            ..Settings::default()
        };
        let other = PathBuf::from("/tmp/one-off.png");
        record_saved(&mut settings, &other);
        assert_eq!(settings.folder, Some(PathBuf::from("/home/vlad/Pictures/Enquadre")));
        assert_eq!(settings.last_save, Some(other));

        settings.ask_save = true;
        let dialog_pick = PathBuf::from("/tmp/picked/shot.png");
        record_saved(&mut settings, &dialog_pick);
        assert_eq!(settings.folder, Some(PathBuf::from("/tmp/picked")));
        assert_eq!(settings.last_save, Some(dialog_pick));
    }
}

/// Opens the settings file in the system's default editor, creating it with the current values
/// first so every option is there to edit.
pub fn open_in_editor() {
    let path = file();
    if !path.exists() {
        let _ = update(|_| {});
    }
    #[cfg(windows)]
    let _ = std::process::Command::new("notepad").arg(&path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg("-t").arg(&path).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
}
