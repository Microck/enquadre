//! Global shortcut parsing, formatting, validation, and platform virtual-key conversion.
//!
//! Shortcuts are stored as `global-hotkey` accelerators (e.g. `"shift+super+KeyS"`). macOS and
//! Linux register them directly; Windows stores its main shortcut as `(modifiers, virtual_key)`
//! for `RegisterHotKey` and converts with `to_virtual_key` / `from_virtual_key`, so quick
//! shortcuts share one string representation across every platform.

use crate::settings::{self, Quick, Settings, Trigger};

/// Checks `keys` and saves it as the capture shortcut. The tray has released its keys, so
/// registering the candidate for a moment tells whether the system or another app holds it.
/// The check against the quick shortcuts runs inside the write, on the file as it is then:
/// another Settings window may have changed them since this one read it.
pub(crate) fn save_main_shortcut(keys: &str) -> Result<(), String> {
    let owner = if cfg!(windows) { "Windows" } else { "the system" };
    let taken = || format!("{} is taken by {owner} or another app.", hotkey_label(keys));
    #[cfg(windows)]
    let set_main = {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey};
        let key = to_virtual_key(keys).ok_or_else(taken)?;
        let hwnd = std::ptr::null_mut(); // With no window, the registration belongs to this thread.
        unsafe {
            if RegisterHotKey(hwnd, 1, key.0 | MOD_NOREPEAT, key.1) == 0 {
                return Err(taken());
            }
            UnregisterHotKey(hwnd, 1);
        }
        move |s: &mut Settings| s.shortcut = Some(key)
    };
    #[cfg(not(windows))]
    let set_main = {
        // global-hotkey can report success if its X11 worker could not connect and already exited.
        #[cfg(target_os = "linux")]
        x11rb::connect(None).map_err(|_| "Could not connect to X11 to check the shortcut.".to_owned())?;
        let hotkey: global_hotkey::hotkey::HotKey = keys.parse().map_err(|_| taken())?;
        let manager = global_hotkey::GlobalHotKeyManager::new()
            .map_err(|_| "Could not check the global shortcut.".to_owned())?;
        manager.register(hotkey).map_err(|_| taken())?;
        let _ = manager.unregister(hotkey);
        |s: &mut Settings| s.hotkey = Some(keys.to_owned())
    };
    let saved = settings::update(|s| {
        let mut candidate = s.clone();
        set_main(&mut candidate);
        match main_shortcut_problem(&candidate) {
            Some(problem) => Err(problem),
            None => {
                *s = candidate;
                Ok(())
            }
        }
    });
    saved.map_err(|error| format!("Could not save the shortcut: {error}"))?
}

/// Why `candidate`, the settings with a new main shortcut, can't be kept. The quick shortcuts
/// without keys of their own derive from the main one, so they are derived again here, as the
/// tray will when it registers them: each enabled Own one must still get keys (a main shortcut
/// with two or three modifiers leaves too few spare ones), and no two enabled shortcuts may be
/// the same.
pub(crate) fn main_shortcut_problem(candidate: &Settings) -> Option<String> {
    let mut taken = Vec::from_iter(main_accelerator(candidate));
    for (trigger, quick, name) in [
        (Trigger::Copy, candidate.quick_copy, "Quick copy"),
        (Trigger::Save, candidate.quick_save, "Quick save"),
    ] {
        if quick != Quick::Own {
            continue;
        }
        let Some(keys) = quick_accelerator(candidate, trigger) else {
            return Some(format!(
                "{name} would have no shortcut left. Give it its own keys first, or pick a main shortcut with fewer modifiers."
            ));
        };
        match taken.iter().position(|other| same_accelerator(other, &keys)) {
            Some(0) => return Some("That shortcut is already taken here.".into()),
            Some(_) => return Some(format!("Quick copy and quick save would both be {}.", hotkey_label(&keys))),
            None => taken.push(keys),
        }
    }
    None
}

// ---- shortcuts ----------------------------------------------------------------------------------
//
// Shortcuts are `global-hotkey` accelerators ("shift+super+KeyS"). macOS and Linux register them
// directly; Windows stores its main shortcut as (modifiers, virtual key) for RegisterHotKey and
// converts with `to_virtual_key` / `from_virtual_key`, so the quick-copy shortcut can be one
// string on every platform.

/// A GPUI key-down event as a `global-hotkey` accelerator, or why it can't be one.
/// Uses `event.physical_key` when present so top-row digits keep their unshifted `Digit0`..`Digit9`
/// code and raw `Shift` state across layouts (GPUI otherwise folds Shift+1 into `!` or drops Shift
/// on AZERTY/Czech).
pub fn accelerator(event: &gpui::KeyDownEvent) -> Result<String, String> {
    let (code, m): (String, &gpui::Modifiers) = if let Some((code, modifiers)) = &event.physical_key {
        ((*code).into(), modifiers)
    } else {
        let code = match event.keystroke.key.as_str() {
            k if k.len() == 1 && k.chars().all(|c| c.is_ascii_alphabetic()) => format!("Key{}", k.to_ascii_uppercase()),
            k if k.len() == 1 && k.chars().all(|c| c.is_ascii_digit()) => format!("Digit{k}"),
            k if k.starts_with('f') && k[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) => k.to_ascii_uppercase(),
            "space" => "Space".into(),
            // With a modifier only (bare_ok below leaves it out); the old Windows shortcut dialog
            // allowed Ctrl+Backspace, so saved shortcuts can hold it.
            "backspace" => "Backspace".into(),
            "delete" => "Delete".into(),
            "insert" => "Insert".into(),
            "home" => "Home".into(),
            "end" => "End".into(),
            "pageup" => "PageUp".into(),
            "pagedown" => "PageDown".into(),
            "up" => "ArrowUp".into(),
            "down" => "ArrowDown".into(),
            "left" => "ArrowLeft".into(),
            "right" => "ArrowRight".into(),
            "printscreen" | "print" => "PrintScreen".into(),
            _ => return Err("That key can't be a global shortcut.".into()),
        };
        (code, &event.keystroke.modifiers)
    };
    let mut parts = Vec::new();
    for (on, name) in [(m.control, "ctrl"), (m.alt, "alt"), (m.shift, "shift"), (m.platform, "super")] {
        if on {
            parts.push(name);
        }
    }
    // Keys nothing types with. Windows also allows the navigation keys (people pick Delete);
    // macOS and Linux desktops use them too much.
    let bare_ok = code.starts_with('F')
        || code == "PrintScreen"
        || code == "Insert"
        || (cfg!(windows) && matches!(code.as_str(), "Delete" | "Home" | "End" | "PageUp" | "PageDown"));
    if parts.is_empty() && !bare_ok {
        return Err("Add a modifier key: that key is needed for typing.".into());
    }
    parts.push(&code);
    Ok(parts.join("+"))
}

fn canonical_part(part: &str) -> &str {
    let part = part.trim();
    match part.to_ascii_lowercase().as_str() {
        "control" => "ctrl",
        "option" => "alt",
        "cmd" | "command" | "meta" => "super",
        "cmdorctrl" | "cmdorcontrol" | "commandorctrl" | "commandorcontrol" => {
            if cfg!(target_os = "macos") { "super" } else { "ctrl" }
        }
        _ => part,
    }
}

/// A shortcut as shown in menus and the settings window: "Shift+Cmd+1" on macOS,
/// "Shift+Super+S" on Linux, "Shift+Win+S" on Windows.
pub fn hotkey_label(accelerator: &str) -> String {
    let parts: Vec<String> = accelerator
        .split('+')
        .map(|part| match canonical_part(part).to_ascii_lowercase().as_str() {
            "super" => if cfg!(target_os = "macos") {
                "Cmd"
            } else if cfg!(windows) {
                "Win"
            } else {
                "Super"
            }
            .into(),
            "ctrl" => "Ctrl".into(),
            "alt" => if cfg!(target_os = "macos") { "Option" } else { "Alt" }.into(),
            "shift" => "Shift".into(),
            key => key_label(key),
        })
        .collect();
    parts.join("+")
}

fn key_label(code: &str) -> String {
    let code = code.trim_start_matches("key").trim_start_matches("Key");
    let code = code.strip_prefix("Digit").or_else(|| code.strip_prefix("digit")).unwrap_or(code);
    let mut chars = code.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The main capture shortcut as an accelerator.
pub fn main_accelerator(saved: &Settings) -> Option<String> {
    #[cfg(windows)]
    return from_virtual_key(saved.shortcut.unwrap_or(crate::win::DEFAULT_KEY));
    #[cfg(not(windows))]
    Some(saved.hotkey.clone().unwrap_or_else(|| crate::unix::DEFAULT_HOTKEY.to_owned()))
}

/// The main capture shortcut as the settings window shows it. On Windows a saved key that
/// `from_virtual_key` has no name for (set in the settings file by hand) shows under Windows'
/// own name for it, as in the tray menu, so the key caps are never blank.
pub(crate) fn main_label(saved: &Settings) -> String {
    let named = main_accelerator(saved).map(|keys| hotkey_label(&keys));
    #[cfg(windows)]
    return named.unwrap_or_else(|| crate::win::shortcut_name(saved.shortcut.unwrap_or(crate::win::DEFAULT_KEY)));
    #[cfg(not(windows))]
    named.unwrap_or_default()
}

pub(crate) fn same_accelerator(left: &str, right: &str) -> bool {
    #[cfg(windows)]
    return to_virtual_key(left).is_some_and(|key| Some(key) == to_virtual_key(right));
    #[cfg(not(windows))]
    {
        use global_hotkey::hotkey::HotKey;
        left.parse::<HotKey>().ok().is_some_and(|key| right.parse::<HotKey>().ok() == Some(key))
    }
}

/// Why `keys` can't be the shortcut for quick `trigger`: it is the main shortcut, or the other
/// quick shortcut while that one has keys of its own. (A new main shortcut is checked by
/// `main_shortcut_problem`, which also re-derives the quick ones.)
pub(crate) fn shortcut_conflict(saved: &Settings, trigger: Trigger, keys: &str) -> Option<&'static str> {
    if main_accelerator(saved).is_some_and(|main| same_accelerator(keys, &main)) {
        return Some("That's the main capture shortcut.");
    }
    let taken = [(Trigger::Copy, saved.quick_copy), (Trigger::Save, saved.quick_save)]
        .into_iter()
        .filter(|&(other, mode)| other != trigger && mode == Quick::Own)
        .any(|(other, _)| quick_accelerator(saved, other).is_some_and(|other| same_accelerator(keys, &other)));
    taken.then_some("That shortcut is already taken here.")
}

#[cfg(test)]
#[test]
fn reordered_quick_shortcuts_conflict_only_when_enabled() {
    let mut saved = Settings {
        shortcut: Some((2, 0x77)),
        hotkey: Some("ctrl+F8".into()),
        quick_copy: Quick::Own,
        ..Settings::default()
    };
    assert_eq!(quick_accelerator(&saved, Trigger::Copy).as_deref(), Some("shift+ctrl+F8"));
    assert!(shortcut_conflict(&saved, Trigger::Save, "ctrl+shift+f8").is_some());
    assert!(shortcut_conflict(&saved, Trigger::Save, "ctrl+shift+F9").is_none());
    assert!(shortcut_conflict(&saved, Trigger::Save, "ctrl+F8").is_some());
    saved.quick_copy = Quick::Off;
    assert!(shortcut_conflict(&saved, Trigger::Save, "ctrl+shift+f8").is_none());
}

/// Test settings whose main shortcut is `keys`, given both ways (Windows reads the virtual key,
/// macOS and Linux the accelerator), so the tests run on every platform.
#[cfg(test)]
fn with_main(saved: &Settings, vk: (u32, u32), keys: &str) -> Settings {
    Settings { shortcut: Some(vk), hotkey: Some(keys.into()), ..saved.clone() }
}

#[cfg(test)]
#[test]
fn a_new_main_shortcut_is_checked_with_the_quick_shortcuts_it_derives() {
    // Main Ctrl+F8, quick copy derived from it, quick save on Shift+Alt+F9 of its own.
    let saved = Settings {
        quick_copy: Quick::Own,
        quick_save: Quick::Own,
        save_shortcut: Some("shift+alt+F9".into()),
        ..with_main(&Settings::default(), (2, 0x77), "ctrl+F8")
    };
    assert!(main_shortcut_problem(&saved).is_none());
    // Alt+F9 as main would derive Shift+Alt+F9 for quick copy: quick save's keys.
    let problem = main_shortcut_problem(&with_main(&saved, (1, 0x78), "alt+F9"));
    // macOS names the Alt key Option
    let alt = if cfg!(target_os = "macos") { "Option" } else { "Alt" };
    assert_eq!(problem.as_deref(), Some(format!("Quick copy and quick save would both be Shift+{alt}+F9.").as_str()));
    // The main shortcut can't take a quick shortcut's own keys.
    let problem = main_shortcut_problem(&with_main(&saved, (5, 0x78), "alt+shift+F9"));
    assert_eq!(problem.as_deref(), Some("That shortcut is already taken here."));
    // Quick copy's old derived keys can become main: it derives new ones that are free.
    let promoted = with_main(&saved, (6, 0x77), "ctrl+shift+F8");
    assert!(main_shortcut_problem(&promoted).is_none());
    assert_eq!(quick_accelerator(&promoted, Trigger::Copy).as_deref(), Some("alt+ctrl+shift+F8"));
}

#[cfg(test)]
#[test]
fn a_new_main_shortcut_must_leave_keys_for_own_quick_shortcuts() {
    // Quick save derives the second spare modifier, so a main shortcut with two leaves it none.
    let saved = Settings { quick_save: Quick::Own, ..with_main(&Settings::default(), (2, 0x77), "ctrl+F8") };
    assert!(main_shortcut_problem(&saved).is_none());
    let problem = main_shortcut_problem(&with_main(&saved, (3, 0x78), "ctrl+alt+F9"));
    assert!(problem.is_some_and(|p| p.starts_with("Quick save would have no shortcut left.")));
    // Keys of its own keep it working, and quick copy only runs out with all three taken.
    let own = Settings { save_shortcut: Some("ctrl+alt+F10".into()), quick_copy: Quick::Own, ..saved };
    assert!(main_shortcut_problem(&with_main(&own, (3, 0x78), "ctrl+alt+F9")).is_none());
    let problem = main_shortcut_problem(&with_main(&own, (7, 0x78), "ctrl+alt+shift+F9"));
    assert!(problem.is_some_and(|p| p.starts_with("Quick copy would have no shortcut left.")));
}

#[cfg(test)]
#[test]
fn modified_backspace_can_be_a_shortcut() {
    let event = |control| gpui::KeyDownEvent {
        keystroke: gpui::Keystroke {
            modifiers: gpui::Modifiers { control, ..Default::default() },
            key: "backspace".into(),
            key_char: None,
        },
        is_held: false,
        physical_key: None,
    };
    assert_eq!(accelerator(&event(true)).as_deref(), Ok("ctrl+Backspace"));
    assert!(accelerator(&event(false)).is_err());
    assert_eq!(hotkey_label("ctrl+Backspace"), "Ctrl+Backspace");
    #[cfg(windows)]
    {
        assert_eq!(to_virtual_key("ctrl+Backspace"), Some((2, 0x08)));
        assert_eq!(from_virtual_key((2, 0x08)).as_deref(), Some("ctrl+Backspace"));
    }
}

#[cfg(test)]
#[test]
fn shifted_digits_record_as_global_shortcuts_across_layouts() {
    let key_down = |folded_key: &str, folded_mods: gpui::Modifiers, physical_key| gpui::KeyDownEvent {
        keystroke: gpui::Keystroke { modifiers: folded_mods, key: folded_key.into(), key_char: None },
        is_held: false,
        physical_key,
    };
    let cmd = gpui::Modifiers { platform: true, ..Default::default() };
    let cmd_shift = gpui::Modifiers { platform: true, shift: true, ..Default::default() };
    let ctrl_shift = gpui::Modifiers { control: true, shift: true, ..Default::default() };

    // macOS US Cmd+Shift+0..9: GPUI strips shift and reports shifted symbols (!, @, #, ...).
    for (symbol, digit) in [
        (")", "Digit0"), ("!", "Digit1"), ("@", "Digit2"), ("#", "Digit3"), ("$", "Digit4"),
        ("%", "Digit5"), ("^", "Digit6"), ("&", "Digit7"), ("*", "Digit8"), ("(", "Digit9"),
    ] {
        let event = key_down(symbol, cmd, Some((digit, cmd_shift)));
        let expected = format!("shift+super+{digit}");
        assert_eq!(accelerator(&event).as_deref(), Ok(expected.as_str()));
        #[cfg(not(windows))]
        assert!(expected.parse::<global_hotkey::hotkey::HotKey>().is_ok());
        #[cfg(windows)]
        assert!(to_virtual_key(&expected).is_some());
    }
    assert!(same_accelerator("shift+super+Digit1", "super+shift+Digit1"));

    // Non-US layouts (Spanish ·, German §, Norwegian /) and AZERTY where Shift+1 produces "1"
    // with shift stripped and unshifted 1 produces "&".
    assert_eq!(accelerator(&key_down("·", cmd, Some(("Digit3", cmd_shift)))).as_deref(), Ok("shift+super+Digit3"));
    assert_eq!(accelerator(&key_down("§", cmd, Some(("Digit3", cmd_shift)))).as_deref(), Ok("shift+super+Digit3"));
    assert_eq!(accelerator(&key_down("/", cmd, Some(("Digit7", cmd_shift)))).as_deref(), Ok("shift+super+Digit7"));
    assert_eq!(accelerator(&key_down("1", cmd, Some(("Digit1", cmd_shift)))).as_deref(), Ok("shift+super+Digit1"));
    assert_eq!(accelerator(&key_down("&", cmd, Some(("Digit1", cmd)))).as_deref(), Ok("super+Digit1"));

    // Windows / Linux Ctrl+Shift+1..9 follow the same path.
    let ctrl = gpui::Modifiers { control: true, ..Default::default() };
    assert_eq!(accelerator(&key_down("!", ctrl, Some(("Digit1", ctrl_shift)))).as_deref(), Ok("ctrl+shift+Digit1"));

    // Bare digits still require a modifier, and non-digit symbols without a physical digit stay rejected.
    let none = gpui::Modifiers::default();
    assert_eq!(
        accelerator(&key_down("1", none, Some(("Digit1", none)))).unwrap_err(),
        "Add a modifier key: that key is needed for typing.",
    );
    assert_eq!(
        accelerator(&key_down("!", cmd, None)).unwrap_err(),
        "That key can't be a global shortcut.",
    );
}

#[cfg(test)]
#[test]
fn quick_shortcuts_respect_modifier_aliases() {
    assert_eq!(quick_default("Option+KeyS", 1).as_deref(), Some("ctrl+Option+KeyS"));
    assert_eq!(quick_default("shift+Control+KeyS", 0).as_deref(), Some("alt+shift+Control+KeyS"));
    assert!(quick_default("shift+option+control+KeyS", 0).is_none());
    assert_eq!(quick_default("shift+alt+CmdOrCtrl+KeyS", 0).is_some(), cfg!(target_os = "macos"));
    assert!(same_accelerator("control+option+KeyS", "ctrl+alt+KeyS"));
}

#[cfg(test)]
#[test]
fn quick_save_needs_a_custom_key_when_only_one_default_is_available() {
    let mut saved = Settings {
        shortcut: Some((3, 0x77)),
        hotkey: Some("ctrl+alt+F8".into()),
        ..Settings::default()
    };
    assert_eq!(quick_accelerator(&saved, Trigger::Copy).as_deref(), Some("shift+ctrl+alt+F8"));
    assert!(quick_accelerator(&saved, Trigger::Save).is_none());
    saved.save_shortcut = Some("ctrl+alt+F9".into());
    assert_eq!(quick_accelerator(&saved, Trigger::Save).as_deref(), Some("ctrl+alt+F9"));
}

/// A quick shortcut: the saved one, or the main shortcut plus a modifier it doesn't already use
/// (the macOS and Linux defaults already hold Shift): the first of Shift, Alt and Ctrl for quick
/// copy, the second for quick save, so the two defaults never collide.
pub fn quick_accelerator(saved: &Settings, trigger: Trigger) -> Option<String> {
    let (own, nth) = match trigger {
        Trigger::Save => (&saved.save_shortcut, 1),
        _ => (&saved.copy_shortcut, 0),
    };
    if let Some(keys) = own {
        return Some(keys.clone());
    }
    quick_default(&main_accelerator(saved)?, nth)
}

fn quick_default(main: &str, nth: usize) -> Option<String> {
    let uses = |modifier: &str| main.split('+').any(|part| canonical_part(part).eq_ignore_ascii_case(modifier));
    let extra = ["shift", "alt", "ctrl"].into_iter().filter(|m| !uses(m)).nth(nth)?;
    Some(format!("{extra}+{main}"))
}

/// Virtual-key codes for the keys `accelerator` accepts, by accelerator name.
#[cfg(windows)]
fn virtual_keys() -> impl Iterator<Item = (String, u32)> {
    let named = [
        ("Backspace", 0x08), ("Space", 0x20), ("PageUp", 0x21), ("PageDown", 0x22), ("End", 0x23), ("Home", 0x24),
        ("ArrowLeft", 0x25), ("ArrowUp", 0x26), ("ArrowRight", 0x27), ("ArrowDown", 0x28),
        ("PrintScreen", 0x2c), ("Insert", 0x2d), ("Delete", 0x2e),
    ];
    named
        .into_iter()
        .map(|(name, vk)| (name.to_owned(), vk))
        .chain((b'A'..=b'Z').map(|c| (format!("Key{}", c as char), u32::from(c))))
        .chain((b'0'..=b'9').map(|c| (format!("Digit{}", c as char), u32::from(c))))
        .chain((1..=24).map(|n| (format!("F{n}"), 0x6f + n)))
}

/// Windows RegisterHotKey modifier flags, in accelerator order.
#[cfg(windows)]
const MODIFIERS: [(&str, u32); 4] = [("ctrl", 0x2), ("alt", 0x1), ("shift", 0x4), ("super", 0x8)];

/// An accelerator as RegisterHotKey's (modifiers, virtual key).
#[cfg(windows)]
pub fn to_virtual_key(accelerator: &str) -> Option<(u32, u32)> {
    let mut mods = 0;
    let mut key = None;
    for part in accelerator.split('+').map(canonical_part) {
        match MODIFIERS.iter().find(|(name, _)| part.eq_ignore_ascii_case(name)) {
            Some((_, flag)) => mods |= flag,
            None => key = virtual_keys().find(|(name, _)| name.eq_ignore_ascii_case(part)).map(|(_, vk)| vk),
        }
    }
    Some((mods, key?))
}

/// RegisterHotKey's (modifiers, virtual key) as an accelerator, if the key is one it names.
#[cfg(windows)]
pub fn from_virtual_key((mods, vk): (u32, u32)) -> Option<String> {
    let key = virtual_keys().find(|(_, code)| *code == vk)?.0;
    let mut parts: Vec<String> = MODIFIERS.iter().filter(|(_, flag)| mods & flag != 0).map(|(name, _)| (*name).to_owned()).collect();
    parts.push(key);
    Some(parts.join("+"))
}

