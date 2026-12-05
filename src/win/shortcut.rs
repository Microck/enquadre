//! The capture shortcuts: registering and naming them. The settings and welcome windows change
//! them; the tray releases them while one of those is open (`begin_shortcut_edit`).

use super::*;

/// Ctrl+Print Screen, ShareX's region-capture key. Bare Print Screen is the classic choice
/// (Greenshot, Lightshot), but since Windows 11 23H2 it opens the Snipping Tool by default and a
/// registered hotkey on it silently never fires; Ctrl+Print Screen always reaches us.
pub(crate) const DEFAULT_KEY: (u32, u32) = (MOD_CONTROL, VK_SNAPSHOT as u32);
pub(super) const MAIN_HOTKEY: i32 = 1;
/// Hotkey ids of the quick shortcuts.
pub(super) const COPY_HOTKEY: i32 = 10;
pub(super) const SAVE_HOTKEY: i32 = 11;

/// The capture a hotkey id starts.
pub(super) fn trigger_of(id: i32) -> settings::Trigger {
    match id {
        COPY_HOTKEY => settings::Trigger::Copy,
        SAVE_HOTKEY => settings::Trigger::Save,
        _ => settings::Trigger::Main,
    }
}

/// Registers the quick shortcuts the settings give a key of their own, replacing earlier
/// registrations. Returns why one couldn't be registered, if one couldn't.
fn register_quick(main: (u32, u32)) -> Option<String> {
    let tray = APP.with(|app| app.borrow().tray);
    let mut saved = settings::load();
    saved.shortcut = Some(main);
    let mut problem = None;
    for (id, trigger, quick, name) in [
        (COPY_HOTKEY, settings::Trigger::Copy, saved.quick_copy, "quick-copy"),
        (SAVE_HOTKEY, settings::Trigger::Save, saved.quick_save, "quick-save"),
    ] {
        unsafe { UnregisterHotKey(tray, id) };
        if quick != settings::Quick::Own {
            continue;
        }
        let Some(keys) = crate::shortcuts::quick_accelerator(&saved, trigger) else { continue };
        let label = crate::shortcuts::hotkey_label(&keys);
        let registered = crate::shortcuts::to_virtual_key(&keys)
            .is_some_and(|(mods, key)| unsafe { RegisterHotKey(tray, id, mods | MOD_NOREPEAT, key) } != 0);
        if !registered {
            problem = Some(format!("The {name} shortcut {label} is taken by Windows or another app."));
        }
    }
    problem
}

/// Releases every shortcut on the first shortcut-editing window, so existing keys can be chosen.
pub(super) fn begin_shortcut_edit() {
    let Some(tray) = APP.with(|app| {
        let mut app = app.borrow_mut();
        app.shortcut_windows += 1;
        (app.shortcut_windows == 1).then(|| {
            app.shortcut = None;
            app.tray
        })
    }) else {
        return;
    };
    unsafe {
        UnregisterHotKey(tray, MAIN_HOTKEY);
        UnregisterHotKey(tray, COPY_HOTKEY);
        UnregisterHotKey(tray, SAVE_HOTKEY);
    }
}

/// Takes the shortcuts back after the last shortcut-editing window closes, using the saved keys.
pub(super) fn end_shortcut_edit() {
    let last = APP.with(|app| {
        let mut app = app.borrow_mut();
        if app.shortcut_windows == 0 {
            return false;
        }
        app.shortcut_windows -= 1;
        app.shortcut_windows == 0
    });
    if !last {
        return;
    }
    let key = settings::load().shortcut.unwrap_or(DEFAULT_KEY);
    // `register` also registers the quick shortcuts, which derive from the main one.
    if !register(key) {
        // The default stands in until Settings gets a shortcut that works. Startup opens
        // Settings when the saved one is taken, so closing it without a fix ends up here too.
        let message = if key != DEFAULT_KEY && register(DEFAULT_KEY) {
            format!(
                "The capture shortcut {} is taken, so {} captures for now. Choose another in Settings.",
                shortcut_name(key),
                shortcut_name(DEFAULT_KEY)
            )
        } else {
            format!("The capture shortcut {} is taken. Choose another in Settings.", shortcut_name(key))
        };
        notify_error(&message);
    }
}

pub(super) fn register(key: (u32, u32)) -> bool {
    let tray = APP.with(|app| app.borrow().tray);
    if unsafe { RegisterHotKey(tray, MAIN_HOTKEY, key.0 | MOD_NOREPEAT, key.1) } == 0 {
        return false;
    }
    APP.with(|app| app.borrow_mut().shortcut = Some(key));
    // Derive quick shortcuts from the key that was just registered.
    if let Some(problem) = register_quick(key) {
        notify_error(&problem);
    }
    true
}

/// A shortcut as the tray menu shows it: modifiers in Windows' usual order, then the key.
pub(crate) fn shortcut_name((mods, key): (u32, u32)) -> String {
    let mut parts: Vec<String> = [
        (MOD_CONTROL, "Ctrl"),
        (MOD_ALT, "Alt"),
        (MOD_SHIFT, "Shift"),
        (MOD_WIN, "Win"),
    ]
    .into_iter()
    .filter(|(flag, _)| mods & flag != 0)
    .map(|(_, name)| name.to_owned())
    .collect();
    let scan = unsafe { MapVirtualKeyW(key, MAPVK_VK_TO_VSC_EX) };
    let mut name = [0u16; 40];
    let length = unsafe {
        GetKeyNameTextW(
            ((scan & 0xff) << 16 | u32::from(scan > 255) << 24) as i32,
            name.as_mut_ptr(),
            40,
        )
    };
    parts.push(if length > 0 {
        String::from_utf16_lossy(&name[..length as usize])
    } else if key == VK_SNAPSHOT as u32 {
        // GetKeyNameText has no name for Print Screen on some layouts.
        "Print Screen".to_owned()
    } else {
        format!("Key {key}")
    });
    parts.join("+")
}

thread_local! {
    /// The window procedure `forward_print_screen` replaced, and where it sends Print Screen.
    static PRINT_SCREEN: RefCell<Option<(isize, async_channel::Sender<gpui::Keystroke>)>> = const { RefCell::new(None) };
}

/// GPUI drops keys it has no name for, and Print Screen is one; Windows also sends it only as
/// a key-up. So the settings and welcome windows, whose shortcut fields must be able to record
/// it, call this once on their only window: it subclasses the window and dispatches each Print
/// Screen key-up, with the modifiers held, as a "printscreen" key-down that
/// `shortcuts::accelerator` understands.
pub(crate) fn forward_print_screen(window: &gpui::Window, cx: &gpui::App) {
    let (sender, receiver) = async_channel::unbounded();
    let hwnd = editor_hwnd(window);
    let previous = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, print_screen_procedure as *const () as isize) };
    PRINT_SCREEN.with(|slot| *slot.borrow_mut() = Some((previous, sender)));
    window
        .spawn(cx, async move |cx| {
            while let Ok(keystroke) = receiver.recv().await {
                let _ = cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx));
            }
        })
        .detach();
}

unsafe extern "system" fn print_screen_procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let previous = PRINT_SCREEN.with(|slot| {
        let slot = slot.borrow();
        let (previous, sender) = slot.as_ref().expect("set before the window procedure is replaced");
        if matches!(msg, WM_KEYUP | WM_SYSKEYUP) && wp == VK_SNAPSHOT as usize {
            let modifiers = gpui::Modifiers {
                control: held(VK_CONTROL),
                alt: held(VK_MENU),
                shift: held(VK_SHIFT),
                platform: held(VK_LWIN) || held(VK_RWIN),
                function: false,
            };
            // An empty key_char: with none, GPUI would make the key's name the typed text, and
            // the settings window's command field would insert "printscreen".
            let key_char = Some(String::new());
            let _ = sender.try_send(gpui::Keystroke { modifiers, key: "printscreen".into(), key_char });
        }
        *previous
    });
    // WNDPROC is an optional function pointer, the same size as the isize GWLP_WNDPROC returned.
    unsafe { CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(previous), hwnd, msg, wp, lp) }
}
