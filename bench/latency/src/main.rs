//! Shortcut-to-capture-screen latency on Windows, measured from outside the tool under test.
//!
//!   enquadre-bench-latency <keys> <runs> [gap-ms] [processes]
//!   keys: "+"-joined names, for example ctrl+snapshot, win+shift+s, snapshot; or tray:<exe> to
//!   click that program's notification-area icon instead (for a tool that ignores synthetic keys);
//!   or physical:<key> to wait for a person to press that key on the real keyboard each run
//!
//!   enquadre-bench-latency editor ...: editor open time and memory instead (see `editor`)
//!   enquadre-bench-latency pattern ...: verified capture timing (see `pattern`)
//!   enquadre-bench-latency floor, the solid-cover negative control (see `floor`)
//!
//! The default diagnostic waits for the display to go quiet, presses the shortcut with SendInput,
//! and waits for the tool's capture screen: a visible top-level window covering at least half of the
//! primary display that was not visible before the press. Many tools show a frozen copy of the
//! screen, which can look identical to the desktop, so the window, not a pixel change, says the
//! capture screen is up. The time ends at the present time of the first frame DWM shows after that
//! window appears (DXGI desktop duplication), so it includes the tool's first paint; both clocks are
//! QueryPerformanceCounter. A frame that changes a quarter of the screen also counts, for a tool
//! whose window was already visible. Escape then closes it. One JSON line per run goes to stdout.
//!
//! processes (comma-joined executable names, optional): a frame change counts only while a window
//! of these is in front. XerahS grabs the screen first, which makes Windows redraw the whole screen
//! (its capture border) half a second before its overlay window is up; without the names that redraw
//! would count as its capture screen.
use std::time::Duration;
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::Foundation::WPARAM;
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SetForegroundWindow, WM_CLOSE, WM_KEYDOWN, WM_KEYUP};
use windows::core::PWSTR;
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx};
use windows::Win32::System::Threading::{PROCESS_VM_OPERATION, PROCESS_VM_READ};
use windows::Win32::UI::Controls::{TB_BUTTONCOUNT, TB_GETBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, SendMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP};
use windows::core::w;
use windows::core::{BOOL, Interface};

/// Lets the private desktop guard distinguish harness input from other input.
const HARNESS_INPUT: usize = 0x45514231;

fn key(name: &str) -> VIRTUAL_KEY {
    match name {
        "ctrl" => VK_LCONTROL,
        "shift" => VK_LSHIFT,
        "alt" => VK_LMENU,
        "win" => VK_LWIN,
        "snapshot" => VK_SNAPSHOT,
        "escape" => VK_ESCAPE,
        "delete" => VK_DELETE,
        // Function keys: Snipaste, PixPin and Snow Shot capture on F1 by default.
        f if f.len() > 1 && f.starts_with('f') && f[1..].parse::<u16>().is_ok_and(|n| (1..=12).contains(&n)) => VIRTUAL_KEY(VK_F1.0 + f[1..].parse::<u16>().unwrap() - 1),
        letter if letter.len() == 1 => VIRTUAL_KEY(letter.to_ascii_uppercase().as_bytes()[0] as u16),
        other => panic!("unknown key {other}"),
    }
}

/// Presses the keys in order and releases them in reverse, 80 ms later.
fn press(keys: &[VIRTUAL_KEY]) -> i64 {
    let event = |vk: VIRTUAL_KEY, up: bool| {
        let mut flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
        if matches!(vk, VK_SNAPSHOT | VK_LWIN | VK_DELETE) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        // The scan code a real keyboard sends too, for tools that read it rather than the virtual key.
        let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { dwExtraInfo: HARNESS_INPUT, wVk: vk, wScan: scan, dwFlags: flags, ..Default::default() } } }
    };
    // Held for a finger's length, not released in the same instant: a tool that polls key state
    // instead of waiting for key messages would never see a zero-length press.
    let down: Vec<INPUT> = keys.iter().map(|&k| event(k, false)).collect();
    let up: Vec<INPUT> = keys.iter().rev().map(|&k| event(k, true)).collect();
    let start = now();
    let sent = unsafe { SendInput(&down, size_of::<INPUT>() as i32) };
    std::thread::sleep(Duration::from_millis(80));
    let released = unsafe { SendInput(&up, size_of::<INPUT>() as i32) };
    assert!(sent as usize == down.len() && released as usize == up.len(), "shortcut injection failed");
    start
}

/// Visible top-level windows that cover at least half of the primary display.
fn large_windows(width: u32, height: u32) -> Vec<isize> {
    struct Search { width: i32, height: i32, min_area: i64, found: Vec<isize> }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        let search = unsafe { &mut *(data.0 as *mut Search) };
        let mut r = RECT::default();
        if unsafe { IsWindowVisible(hwnd) }.as_bool() && unsafe { GetWindowRect(hwnd, &mut r) }.is_ok() {
            // Only the part on the primary display, which starts at (0, 0).
            let w = (r.right.min(search.width) - r.left.max(0)).max(0) as i64;
            let h = (r.bottom.min(search.height) - r.top.max(0)).max(0) as i64;
            if w * h >= search.min_area {
                search.found.push(hwnd.0 as isize);
            }
        }
        true.into()
    }
    let mut search = Search { width: width as i32, height: height as i32, min_area: width as i64 * height as i64 / 2, found: Vec::new() };
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize)) };
    search.found
}

/// "process.exe/WindowClass" for a window, so a run's log shows what counted as the capture screen.
fn describe(hwnd: isize) -> String {
    let hwnd = HWND(hwnd as *mut _);
    let mut class = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let path = process_image_path(pid).unwrap_or_default();
    let name = path.rsplit('\\').next().unwrap_or("").to_string();
    format!("{name}/{}", String::from_utf16_lossy(&class[..n]))
}

fn process_image_path(pid: u32) -> Option<String> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    let result = unsafe {
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len)
    };
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(process) };
    result.ok().map(|_| String::from_utf16_lossy(&path[..len as usize]))
}

/// A window's title, for the editor runs' log (escaped for JSON).
fn title(hwnd: isize) -> String {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    let mut text = [0u16; 256];
    let n = unsafe { GetWindowTextW(HWND(hwnd as *mut _), &mut text) } as usize;
    String::from_utf16_lossy(&text[..n]).replace('\\', "\\\\").replace('"', "\\\"")
}

/// A notification-area icon: the window that owns it, its id and the message Explorer sends it.
#[derive(Clone, Copy)]
struct TrayIcon { hwnd: HWND, id: u32, message: u32 }

/// Finds the notification-area icon owned by `exe` by reading Explorer's tray toolbars (the
/// promoted area and the overflow), whose buttons each carry the icon's registration data.
fn tray_icon(exe: &str) -> Option<TrayIcon> {
    unsafe {
        let tray = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        let notify = FindWindowExW(Some(tray), None, w!("TrayNotifyWnd"), None).ok()?;
        let pager = FindWindowExW(Some(notify), None, w!("SysPager"), None).ok()?;
        let promoted = FindWindowExW(Some(pager), None, w!("ToolbarWindow32"), None).ok();
        let overflow = FindWindowW(w!("NotifyIconOverflowWindow"), None).ok()
            .and_then(|o| FindWindowExW(Some(o), None, w!("ToolbarWindow32"), None).ok());
        for toolbar in [promoted, overflow].into_iter().flatten() {
            let mut pid = 0;
            GetWindowThreadProcessId(toolbar, Some(&mut pid));
            if std::env::var_os("TRAY_LIST").is_some() { eprintln!("toolbar pid {pid} buttons {}", SendMessageW(toolbar, TB_BUTTONCOUNT, None, None).0); }
            let explorer = OpenProcess(PROCESS_VM_OPERATION | PROCESS_VM_READ, false, pid).ok()?;
            // TBBUTTON on 64-bit Explorer is 32 bytes; dwData (offset 16) points to the icon's
            // TRAYDATA: the owner window (8 bytes), its id and its callback message (4 bytes each).
            let remote = VirtualAllocEx(explorer, None, 32, MEM_COMMIT, PAGE_READWRITE);
            let count = SendMessageW(toolbar, TB_BUTTONCOUNT, None, None).0 as usize;
            let mut found = None;
            for i in 0..count {
                SendMessageW(toolbar, TB_GETBUTTON, Some(WPARAM(i)), Some(LPARAM(remote as isize)));
                let mut button = [0u8; 32];
                let mut data = [0u8; 16];
                let read = |at: usize, into: &mut [u8]| ReadProcessMemory(explorer, at as *const _, into.as_mut_ptr() as *mut _, into.len(), None).is_ok();
                if !read(remote as usize, &mut button) { continue }
                let tray_data = u64::from_le_bytes(button[16..24].try_into().unwrap()) as usize;
                if tray_data == 0 || !read(tray_data, &mut data) { continue }
                let hwnd = HWND(u64::from_le_bytes(data[0..8].try_into().unwrap()) as *mut _);
                if std::env::var_os("TRAY_LIST").is_some() {
                    let mut owner = 0;
                    GetWindowThreadProcessId(hwnd, Some(&mut owner));
                    eprintln!("tray {i}: {} pid={owner} hwnd={:x}", describe(hwnd.0 as isize), hwnd.0 as usize);
                }
                if describe(hwnd.0 as isize).split('/').next().is_some_and(|n| n.eq_ignore_ascii_case(exe)) {
                    found = Some(TrayIcon {
                        hwnd,
                        id: u32::from_le_bytes(data[8..12].try_into().unwrap()),
                        message: u32::from_le_bytes(data[12..16].try_into().unwrap()),
                    });
                    break;
                }
            }
            let _ = VirtualFreeEx(explorer, remote, 0, MEM_RELEASE);
            if found.is_some() { return found }
        }
        None
    }
}

/// Sends the icon the left click Explorer would forward (the classic notification format:
/// wParam the icon id, lParam the mouse message).
fn click(icon: TrayIcon) {
    for message in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
        let _ = unsafe { PostMessageW(Some(icon.hwnd), icon.message, WPARAM(icon.id as usize), LPARAM(message as isize)) };
    }
}

/// The QueryPerformanceCounter time of the last physical (not injected) press of PHYSICAL_KEY,
/// recorded by a low-level keyboard hook the moment Windows delivers the key.
static PHYSICAL_PRESS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
static PHYSICAL_KEY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, KBDLLHOOKSTRUCT, LLKHF_INJECTED, WM_SYSKEYDOWN};
    if code >= 0 && (wparam.0 as u32 == WM_KEYDOWN || wparam.0 as u32 == WM_SYSKEYDOWN) {
        let event = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if event.vkCode == PHYSICAL_KEY.load(std::sync::atomic::Ordering::Relaxed) && (event.flags.0 & LLKHF_INJECTED.0) == 0 {
            PHYSICAL_PRESS.store(now(), std::sync::atomic::Ordering::SeqCst);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Installs the hook on its own thread, which pumps the messages the hook needs.
fn watch_physical(vk: VIRTUAL_KEY) {
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, SetWindowsHookExW, WH_KEYBOARD_LL};
    PHYSICAL_KEY.store(vk.0 as u32, std::sync::atomic::Ordering::Relaxed);
    std::thread::spawn(|| unsafe {
        let _hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), None, 0).expect("keyboard hook");
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    });
}

/// Puts the harness's own console in front and reports whether it got there. A key such as Delete
/// reaches the focused window when the tool under test lets it through; it must land here, never in
/// a document or a file list.
fn focus_own_console() -> bool {
    use windows::Win32::System::Console::GetConsoleWindow;
    let console = unsafe { GetConsoleWindow() };
    !console.0.is_null() && focus(console)
}

/// Brings one of the harness's own windows to the front and reports whether it got there.
fn focus(window: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    unsafe {
        // Windows lets a process take the foreground after it receives input; a tap of Alt counts.
        let alt = |up: bool| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { dwExtraInfo: HARNESS_INPUT, wVk: VK_MENU, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } } };
        SendInput(&[alt(false), alt(true)], size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(window);
        std::thread::sleep(Duration::from_millis(50));
        GetForegroundWindow() == window
    }
}

fn now() -> i64 {
    let mut t = 0;
    unsafe { QueryPerformanceCounter(&mut t).unwrap() };
    t
}

/// Waits for the next frame and returns (present time, changed area in pixels); None on timeout.
/// Pointer-only updates have a present time of 0 and count as no change.
fn next_frame(dup: &IDXGIOutputDuplication, timeout_ms: u32) -> Option<(i64, u64)> {
    let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
    let mut resource = None;
    unsafe { dup.AcquireNextFrame(timeout_ms, &mut info, &mut resource) }.ok()?;
    let mut area = 0u64;
    if info.LastPresentTime != 0 && info.TotalMetadataBufferSize > 0 {
        let mut rects = vec![RECT::default(); info.TotalMetadataBufferSize as usize / size_of::<RECT>() + 1];
        let mut used = 0u32;
        let bytes = (rects.len() * size_of::<RECT>()) as u32;
        if unsafe { dup.GetFrameDirtyRects(bytes, rects.as_mut_ptr(), &mut used) }.is_ok() {
            for r in &rects[..used as usize / size_of::<RECT>()] {
                area += ((r.right - r.left).max(0) as u64) * ((r.bottom - r.top).max(0) as u64);
            }
        }
    }
    let _ = unsafe { dup.ReleaseFrame() };
    Some((info.LastPresentTime, area))
}

const EDITOR_FIXTURE_GRID: u32 = 9;
const EDITOR_FIXTURE_POINTS: u32 = EDITOR_FIXTURE_GRID * EDITOR_FIXTURE_GRID;

// Witness for the shared checkerboard editor fixture. The sample comes
// from the composed output and uses that frame's DXGI presentation timestamp.
fn editor_fixture_frame(
    dup: &IDXGIOutputDuplication,
    context: &ID3D11DeviceContext,
    staging: &ID3D11Texture2D,
    editor: HWND,
    capture: HWND,
    width: u32,
    height: u32,
) -> Option<i64> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

    if unsafe { IsWindowVisible(capture) }.as_bool() && is_composited_window(capture) {
        std::thread::sleep(Duration::from_millis(1));
        return None;
    }
    let mut bounds = RECT::default();
    let mut origin = POINT::default();
    unsafe { GetClientRect(editor, &mut bounds) }.ok()?;
    if !unsafe { ClientToScreen(editor, &mut origin) }.as_bool()
        || origin.x < 0 || origin.y < 0
        || bounds.right <= 0 || bounds.bottom <= 0
        || origin.x + bounds.right > width as i32 || origin.y + bounds.bottom > height as i32
    {
        return None;
    }
    let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
    let mut resource = None;
    unsafe { dup.AcquireNextFrame(1, &mut info, &mut resource) }.ok()?;
    let result = (|| {
        if info.LastPresentTime == 0 {
            return None;
        }
        let frame: ID3D11Texture2D = resource?.cast().ok()?;
        for column in 0..EDITOR_FIXTURE_POINTS {
            let x = origin.x as u32 + bounds.right as u32 * (1 + column % EDITOR_FIXTURE_GRID) / 10;
            let y = origin.y as u32 + bounds.bottom as u32 * (1 + column / EDITOR_FIXTURE_GRID) / 10;
            let cell = D3D11_BOX { left: x, top: y, front: 0, right: x + 1, bottom: y + 1, back: 1 };
            unsafe { context.CopySubresourceRegion(staging, 0, column, 0, 0, &frame, 0, Some(&cell)) };
        }
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe { context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }.ok()?;
        let mut image_colors = [false; 2];
        let mut top_chrome = 0;
        let raw = unsafe {
            std::slice::from_raw_parts(mapped.pData.cast::<u8>(), EDITOR_FIXTURE_POINTS as usize * 4)
        };
        for (index, pixel) in raw.chunks_exact(4).enumerate() {
            match [pixel[2], pixel[1], pixel[0]] {
                [56, 98, 152] => image_colors[0] = true,
                [229, 235, 244] => image_colors[1] = true,
                // Both fixture colors prove the captured image. Chrome at the
                // top distinguishes the editor from the uncovered fixture.
                _ if index < EDITOR_FIXTURE_GRID as usize => top_chrome += 1,
                _ => {}
            }
        }
        unsafe { context.Unmap(staging, 0) };
        (image_colors.into_iter().all(|seen| seen) && top_chrome >= 3)
            .then_some(info.LastPresentTime)
    })();
    let _ = unsafe { dup.ReleaseFrame() };
    result
}

/// Desktop duplication of the primary display (the output whose desktop rectangle starts at
/// (0, 0)), with its size in pixels and the Direct3D device it runs on (the editor observer reads
/// the checkerboard through it).
fn duplicate_primary() -> windows::core::Result<(IDXGIOutputDuplication, ID3D11Device, ID3D11DeviceContext, u32, u32)> {
    unsafe {
        // The primary display: the output whose desktop rectangle starts at (0, 0).
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut found = None;
        'adapters: for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else { break };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else { break };
                let desc = output.GetDesc()?;
                if desc.AttachedToDesktop.as_bool() && desc.DesktopCoordinates.left == 0 && desc.DesktopCoordinates.top == 0 {
                    found = Some((adapter, output));
                    break 'adapters;
                }
            }
        }
        let (adapter, output) = found.expect("a primary display");
        let mut device = None;
        let mut context = None;
        D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
        let device = device.unwrap();
        let dup = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
        let mode = dup.GetDesc().ModeDesc;
        Ok((dup, device, context.unwrap(), mode.Width, mode.Height))
    }
}

/// Waits until the screen is quiet: no large change for 400 ms (small ones, such as a clock or a
/// caret, don't count), so the window of the last run is gone; gives up after 5 s.
fn wait_quiet(dup: &IDXGIOutputDuplication, frequency: i64, threshold: u64) {
    let start = now();
    let mut calm = now();
    while (now() - calm) * 1000 / frequency < 400 && (now() - start) * 1000 / frequency < 5000 {
        if let Some((present, area)) = next_frame(dup, 50)
            && present != 0
            && area >= threshold
        {
            calm = now();
        }
    }
}


/// Ids of the running processes whose executable has one of these names (case-insensitive).
fn processes(names: &[&str]) -> Vec<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    static ROOT: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let root = ROOT.get_or_init(|| {
        std::env::var("ENQUADRE_BENCH_PROCESS_DIRECTORY").ok().map(|path| {
            assert!(std::path::Path::new(&path).is_absolute(), "process directory must be absolute");
            format!(r"{}\", path.trim_end_matches('\\'))
        })
    });
    let mut ids = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return ids };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let exe = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if names.iter().any(|name| exe.eq_ignore_ascii_case(name))
                && root.as_ref().is_none_or(|root| {
                    process_image_path(entry.th32ProcessID).is_some_and(|path| {
                        path.get(..root.len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case(root))
                    })
                })
            {
                ids.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = windows::Win32::Foundation::CloseHandle(snapshot);
    }
    ids
}

/// Measures the private working set of every selected process, including elevated helpers
/// accessible with query-only process handles.
fn private_mb(names: &[&str]) -> windows::core::Result<f64> {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};
    let mut bytes = 0usize;
    for pid in processes(names) {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)? };
        let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
            ..Default::default()
        };
        let result = unsafe {
            GetProcessMemoryInfo(handle, std::ptr::from_mut(&mut counters).cast(), counters.cb)
        };
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
        result?;
        bytes += counters.PrivateWorkingSetSize;
    }
    Ok(bytes as f64 / 1_048_576.0)
}

/// Visible top-level windows of these processes that are at least 500 by 350 pixels and do not
/// cover a whole monitor: an editor, not a notification (XerahS shows a 400 by 300 "capture saved"
/// toast as its editor opens) nor a capture screen (XerahS puts one on each monitor, and the ones
/// on the other monitors can come up after the region is chosen).
fn tool_windows(pids: &[u32]) -> Vec<isize> {
    struct Search<'a> { pids: &'a [u32], found: Vec<isize> }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        let search = unsafe { &mut *(data.0 as *mut Search) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let mut r = RECT::default();
        if search.pids.contains(&pid)
            && unsafe { IsWindowVisible(hwnd) }.as_bool()
            && is_composited_window(hwnd)
            && unsafe { GetWindowRect(hwnd, &mut r) }.is_ok()
            && r.right - r.left >= 500
            && r.bottom - r.top >= 350
            && !covers_monitor(hwnd, &r)
        {
            search.found.push(hwnd.0 as isize);
        }
        true.into()
    }
    let mut search = Search { pids, found: Vec::new() };
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize)) };
    search.found
}

fn is_composited_window(hwnd: HWND) -> bool {
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use windows::Win32::UI::WindowsAndMessaging::IsIconic;

    let mut cloaked = 0u32;
    !unsafe { IsIconic(hwnd) }.as_bool()
        && unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast(),
                size_of::<u32>() as u32,
            )
        }
        .is_ok()
        && cloaked == 0
}

/// Whether the window's rectangle covers the whole of the monitor it is on.
fn covers_monitor(hwnd: HWND, r: &RECT) -> bool {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() { return false }
    let m = info.rcMonitor;
    r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
}

/// Moves the pointer with SendInput (absolute, primary display) and optionally presses or releases
/// the left button there.
fn mouse(x: i32, y: i32, width: u32, height: u32, button: Option<bool>) {
    let mut flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE;
    match button {
        Some(true) => flags |= MOUSEEVENTF_LEFTDOWN,
        Some(false) => flags |= MOUSEEVENTF_LEFTUP,
        None => {}
    }
    let mi = MOUSEINPUT { dwExtraInfo: HARNESS_INPUT, dx: x * 65535 / (width as i32 - 1), dy: y * 65535 / (height as i32 - 1), dwFlags: flags, ..Default::default() };
    let input = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } };
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}

/// Editor open time and memory:
///
///   enquadre-bench-latency editor <keys> <runs> <processes> <then> [on-close] [editor=<processes>]
///   processes: comma-joined executable names that make up the tool (ShareX.exe, Greenshot.exe)
///   then: "release" when the tool opens its editor as the drag ends, or the comma-joined steps that
///   ask for the editor on the capture screen, the last of which starts the clock: keys
///   (tab,tab,tab,space) or click@x/y, a left click at that screen point, made only if a window of
///   the tool is there (Snagit's Capture Image button, in the toolbar it shows under the region);
///   or "overlay" for a tool that draws on its capture screen (memory only)
///   on-close: comma-joined keys that answer a question the tool asks when its editor is closed
///   (PicPick asks to save the image: tab,return picks "Don't save"), pressed only while a window of
///   the tool other than the editor is in front
///   editor=: only these executables can satisfy editor visibility; all measured app processes still count for memory
///
/// Each run presses the shortcut, waits for the capture screen, and drags a region over the middle
/// of the screen. The clock starts when the tool is asked for its editor (the button released, or
/// the last step) and stops at the first frame after a new window of the tool, at least 500 by 350,
/// is visible. After 3 s the tool's memory is read with the editor open; the editor is then closed
/// with WM_CLOSE and the memory read again 3 s later.
fn editor(args: &[String]) -> windows::core::Result<()> {
    let keys: Vec<VIRTUAL_KEY> = args[2].split('+').map(key).collect();
    let runs: usize = args[3].parse().expect("runs");
    let names: Vec<&str> = args[4].split(',').collect();
    // "overlay": the tool draws on its capture screen and has no editor window; only the memory
    // with a region selected (ready to draw) is read, and Escape closes it.
    let overlay = args[5] == "overlay";
    let step_key = |k: &str| match k { "tab" => VK_TAB, "space" => VK_SPACE, "return" => VK_RETURN, k => key(k) };
    // A step on the capture screen: Ok(key) or Err((x, y)) for a click there.
    let then: Vec<Result<VIRTUAL_KEY, (i32, i32)>> = if args[5] == "release" || overlay { Vec::new() } else {
        args[5].split(',').map(|k| match k.strip_prefix("click@") {
            Some(at) => { let (x, y) = at.split_once('/').expect("click@x/y"); Err((x.parse().expect("x"), y.parse().expect("y"))) }
            None => Ok(step_key(k)),
        }).collect()
    };
    const EDITOR_OPTION_PREFIX: &str = "editor=";
    let on_close: Vec<VIRTUAL_KEY> = args
        .get(6)
        .filter(|arg| !arg.starts_with(EDITOR_OPTION_PREFIX) && !arg.starts_with("editor-class="))
        .map_or_else(Vec::new, |arg| arg.split(',').map(step_key).collect());
    let editor_override = args
        .get(6..)
        .unwrap_or_default()
        .iter()
        .find_map(|arg| arg.strip_prefix(EDITOR_OPTION_PREFIX))
        .map(|arg| {
            let targets: Vec<&str> = arg.split(',').collect();
            assert!(
                targets.iter().all(|editor| names.iter().any(|app| app.eq_ignore_ascii_case(editor))),
                "editor processes must be included in the measured app group",
            );
            targets
        });
    let editor_names = editor_override.as_deref().unwrap_or(&names);
    let editor_class = args.get(6..).unwrap_or_default().iter().find_map(|arg| arg.strip_prefix("editor-class="));
    let check_fixture = std::env::var_os("ENQUADRE_BENCH_COMPOSED_EDITOR_PIXELS").is_some();
    if check_fixture {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)? };
    }
    let (dup, device, context, width, height) = duplicate_primary()?;
    let fixture_staging = if check_fixture {
        use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
        let desc = D3D11_TEXTURE2D_DESC {
            Width: EDITOR_FIXTURE_POINTS, Height: 1, MipLevels: 1, ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0,
        };
        let mut staging = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut staging))? };
        Some(staging.expect("Diagnostic fixture readback texture"))
    } else {
        None
    };
    let mut frequency = 0;
    unsafe { QueryPerformanceFrequency(&mut frequency)? };
    let threshold = width as u64 * height as u64 / 4;
    let ms = |from: i64, to: i64| (to - from) as f64 * 1000.0 / frequency as f64;
    println!("{{\"idle_mb\":{:.1}}}", private_mb(&names)?);
    for run in 0..runs {
        mouse(width as i32 / 2, height as i32 / 2, width, height, None);
        wait_quiet(&dup, frequency, threshold);
        let before_large = large_windows(width, height);
        let pids = processes(&names);
        let before = tool_windows(&pids);
        // Delete reaches the focused window if the tool lets it through: it must land here.
        if keys.contains(&VK_DELETE) && !focus_own_console() {
            println!("{{\"run\":{run},\"miss\":\"console not in front\"}}");
            continue;
        }
        press(&keys);
        // The capture screen: a new window covering half the display, or (for a tool that reuses
        // a window it keeps open, such as Flameshot) a frame that changes a quarter of the screen,
        // with the tool's window in front. A capture-border redraw alone is not an overlay.
        let pressed = now();
        let mut capture = None;
        while capture.is_none() && ms(pressed, now()) < 5000.0 {
            let pids = processes(&names);
            capture = large_windows(width, height).into_iter().find(|w| {
                if before_large.contains(w) { return false; }
                let mut pid = 0;
                unsafe { GetWindowThreadProcessId(HWND(*w as *mut _), Some(&mut pid)) };
                pids.contains(&pid)
            });
            if capture.is_none()
                && let Some((present, area)) = next_frame(&dup, 5)
                && present > pressed + frequency * 15 / 1000
                && area >= threshold
            {
                // The window in front, when it belongs to the tool, is its capture screen.
                let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
                let mut pid = 0;
                unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
                if pids.contains(&pid) { capture = Some(front.0 as isize); }
            }
        }
        let Some(capture) = capture else {
            println!("{{\"run\":{run},\"miss\":\"no capture screen\"}}");
            continue;
        };
        std::thread::sleep(Duration::from_millis(500));
        // A drag from 30% to 60% of the screen, in steps a hand would make.
        let (x0, y0, x1, y1) = (width as i32 * 3 / 10, height as i32 * 3 / 10, width as i32 * 6 / 10, height as i32 * 6 / 10);
        mouse(x0, y0, width, height, None);
        std::thread::sleep(Duration::from_millis(50));
        mouse(x0, y0, width, height, Some(true));
        for step in 1..=10 {
            std::thread::sleep(Duration::from_millis(15));
            mouse(x0 + (x1 - x0) * step / 10, y0 + (y1 - y0) * step / 10, width, height, None);
        }
        std::thread::sleep(Duration::from_millis(30));
        // Every window of the tool already up when the editor is asked for (the capture screen on
        // each monitor, for XerahS and Snagit) is not the editor.
        let mut up = tool_windows(&processes(&names));
        let mut asked = now();
        mouse(x1, y1, width, height, Some(false));
        if overlay {
            std::thread::sleep(Duration::from_millis(3000));
            let open_mb = private_mb(&names)?;
            press(&[VK_ESCAPE]);
            let mut closed = false;
            let mut confirmed = false;
            for attempt in 0..50 {
                std::thread::sleep(Duration::from_millis(100));
                if capture == 0 || !unsafe { IsWindowVisible(HWND(capture as *mut _)) }.as_bool() { closed = true; break }
                // Snipaste and PixPin ask "abort snipping?" when Escape leaves a selection: a new
                // window of the tool comes to the front. Enter takes its default answer (yes), as a
                // user would; only when that dialog, not some other program, has the focus.
                if attempt == 3 {
                    let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
                    let mut pid = 0;
                    unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
                    if front.0 as isize != capture && processes(&names).contains(&pid) {
                        press(&[VK_RETURN]);
                        confirmed = true;
                    }
                }
                if attempt == 10 {
                    let _ = unsafe { PostMessageW(Some(HWND(capture as *mut _)), WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0)) };
                    let _ = unsafe { PostMessageW(Some(HWND(capture as *mut _)), WM_KEYUP, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0)) };
                }
                if attempt == 20 {
                    let _ = unsafe { PostMessageW(Some(HWND(capture as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                }
            }
            std::thread::sleep(Duration::from_millis(3000));
            let after_mb = private_mb(&names)?;
            let label = if capture == 0 { "frame change".to_string() } else { describe(capture) };
            println!("{{\"run\":{run},\"window\":\"{label}\",\"editor_mb\":{open_mb:.1},\"after_mb\":{after_mb:.1},\"closed\":{closed},\"confirmed\":{confirmed}}}");
            continue;
        }
        if let Some((last, prep)) = then.split_last() {
            std::thread::sleep(Duration::from_millis(400));
            // A click lands only on the tool's own window, never on another program.
            let tool_at = |x: i32, y: i32| {
                let w = unsafe { windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(windows::Win32::Foundation::POINT { x, y }) };
                let mut pid = 0;
                unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
                processes(&names).contains(&pid)
            };
            let mut missed = false;
            for (i, step) in prep.iter().chain(std::iter::once(last)).enumerate() {
                let is_last = i == prep.len();
                match *step {
                    Ok(k) => { if is_last { up = tool_windows(&processes(&names)); asked = now() } press(&[k]); }
                    Err((x, y)) => {
                        mouse(x, y, width, height, None);
                        std::thread::sleep(Duration::from_millis(50));
                        if !tool_at(x, y) { missed = true; break }
                        mouse(x, y, width, height, Some(true));
                        std::thread::sleep(Duration::from_millis(30));
                        if is_last { up = tool_windows(&processes(&names)); asked = now() }
                        mouse(x, y, width, height, Some(false));
                    }
                }
                if !is_last { std::thread::sleep(Duration::from_millis(150)) }
            }
            if missed {
                println!("{{\"run\":{run},\"miss\":\"no tool window under the click\"}}");
                press(&[VK_ESCAPE]);
                std::thread::sleep(Duration::from_millis(2000));
                continue;
            }
        }
        // The editor: a new window of the tool that is not the capture screen.
        let mut result = None;
        let mut shown: Option<(i64, isize)> = None;
        while ms(asked, now()) < 10000.0 {
            if shown.is_none() {
                let pids = processes(editor_names);
                if let Some(w) = tool_windows(&pids).into_iter().find(|&w| {
                    w != capture && !before.contains(&w) && !up.contains(&w)
                        && editor_class.is_none_or(|expected| {
                            let mut class = [0; 128];
                            let len = unsafe { GetClassNameW(HWND(w as *mut _), &mut class) } as usize;
                            class[..len].iter().copied().eq(expected.encode_utf16())
                        })
                }) {
                    shown = Some((now(), w));
                }
            }
            if let Some(texture) = fixture_staging.as_ref() {
                if let Some((seen, window)) = shown {
                    if let Some(present) = editor_fixture_frame(
                        &dup, &context, texture, HWND(window as *mut _),
                        HWND(capture as *mut _), width, height,
                    ).filter(|&present| present >= asked) {
                        eprintln!(
                            "editor fixture run={run} composed_ms={:.1} observed_hwnd_ms={:.1}",
                            ms(asked, present), ms(asked, seen),
                        );
                        result = Some(ms(asked, present));
                        break;
                    }
                } else {
                    let _ = next_frame(&dup, 1);
                }
                continue;
            }
            match (next_frame(&dup, 1), shown) {
                (Some((present, _)), Some((s, _))) if present >= s => { result = Some(ms(asked, present)); break }
                (_, Some((s, _))) if ms(s, now()) > 250.0 => { result = Some(ms(asked, s)); break }
                _ => {}
            }
        }
        let (Some((_, window)), Some(result)) = (shown, result) else {
            println!("{{\"run\":{run},\"miss\":\"no proven editor frame\"}}");
            press(&[VK_ESCAPE]);
            std::thread::sleep(Duration::from_millis(2000));
            continue;
        };
        std::thread::sleep(Duration::from_millis(3000));
        let open_mb = private_mb(&names)?;
        let label = describe(window);
        let name = title(window);
        let hwnd = HWND(window as *mut _);
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        let mut closed = false;
        let mut answered = false;
        for attempt in 0..(if on_close.is_empty() { 50 } else { 150 }) {
            std::thread::sleep(Duration::from_millis(100));
            if !unsafe { IsWindowVisible(hwnd) }.as_bool() { closed = true; break }
            // PicPick keeps earlier captures open in tabs while its window is hidden and asks once
            // per unsaved tab, so the answer is repeated (every 0.5 s) while a question is in front.
            if attempt % 5 == 4 && !on_close.is_empty() {
                let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
                let mut pid = 0;
                unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
                if front != hwnd && processes(&names).contains(&pid) {
                    for &k in &on_close {
                        press(&[k]);
                        std::thread::sleep(Duration::from_millis(150));
                    }
                    answered = true;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(3000));
        let after_mb = private_mb(&names)?;
        let delta_us = (now() - asked) as u128 * 1_000_000 / frequency as u128;
        let asked_utc_us = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_micros().saturating_sub(delta_us);
        let content_checked = fixture_staging.is_some();
        println!("{{\"run\":{run},\"ms\":{result:.1},\"window\":\"{label}\",\"title\":\"{name}\",\"editor_mb\":{open_mb:.1},\"after_mb\":{after_mb:.1},\"closed\":{closed},\"answered\":{answered},\"content_checked\":{content_checked},\"asked_utc_us\":{asked_utc_us}}}");
    }
    Ok(())
}

mod capture;
use capture::Probe;

const DRAW_MARKER: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP;

fn probe_points(rect: RECT) -> [POINT; 2] {
    let y = (rect.bottom + 1) / 2;
    [POINT { x: rect.right / 4, y }, POINT { x: rect.right * 3 / 4, y }]
}

unsafe extern "system" fn pattern_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::DefWindowProcW;
    // Nothing but the harness's exit closes the pattern: a tool's stray WM_CLOSE or Alt+F4 must not.
    if message == WM_CLOSE { return windows::Win32::Foundation::LRESULT(0) }
    if message == DRAW_MARKER {
        let mut rect = RECT::default();
        let painted = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect) }.is_ok()
            && draw_marker(hwnd, probe_points(rect)[0], wparam.0 as u32);
        return windows::Win32::Foundation::LRESULT(painted as isize);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// Opens a plain topmost window filled with `color` (0xBBGGRR) over `rect`, on a thread of its own
/// that pumps its messages (a window that stops answering is replaced by a ghost after 5 s), and
/// returns it. With `show` false it stays hidden until its owner shows it.
fn open_window(class: windows::core::PCWSTR, color: u32, rect: RECT, show: bool) -> HWND {
    use windows::Win32::Graphics::Gdi::CreateSolidBrush;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let (sender, receiver) = std::sync::mpsc::channel();
    let class_name = class.0 as usize;
    std::thread::spawn(move || unsafe {
        let class = windows::core::PCWSTR(class_name as *const u16);
        let instance = GetModuleHandleW(None).expect("module handle");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(pattern_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            hbrBackground: CreateSolidBrush(windows::Win32::Foundation::COLORREF(color)),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        // Topmost, so it covers the taskbar and every ordinary window; a tool's capture screen is a
        // topmost window created or shown later, which Windows stacks above it. A tool window (no
        // taskbar button, not in Alt+Tab).
        let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, class, class, WS_POPUP, rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top, None, None, Some(instance.into()), None).expect("window");
        if show { let _ = ShowWindow(hwnd, SW_SHOW); }
        sender.send(hwnd.0 as isize).unwrap();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    });
    HWND(receiver.recv().unwrap() as *mut _)
}

const CELL_WIDTH: i32 = 4;
const MARKER_WIDTH: i32 = capture::CELLS as i32 * CELL_WIDTH;

fn bitmap(width: i32) -> windows::Win32::Graphics::Gdi::BITMAPINFO {
    use windows::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER};
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width,
            biHeight: -1, biPlanes: 1, biBitCount: 32, ..Default::default()
        },
        ..Default::default()
    }
}

// One blit publishes the whole marker. It occupies the middle of the left probe,
// away from the crosshair, cursor and toolbar. Each bit spans several pixels.
fn draw_marker(window: HWND, POINT { x, y }: POINT, frame: u32) -> bool {
    use windows::Win32::Graphics::Gdi::*;
    let cells = capture::encode(frame);
    unsafe {
        let dc = GetDC(Some(window));
        let copied = StretchDIBits(dc, x - MARKER_WIDTH / 2, y - 4, MARKER_WIDTH, 8, 0, 0,
            cells.len() as i32, 1, Some(cells.as_ptr().cast()), &bitmap(cells.len() as i32),
            DIB_RGB_COLORS, SRCCOPY);
        let flushed = GdiFlush().as_bool();
        ReleaseDC(Some(window), dc);
        copied > 0 && flushed
    }
}

fn cover_at(points: [POINT; 2]) -> isize {
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, WindowFromPoint};
    let [left, right] = points.map(|p| unsafe { GetAncestor(WindowFromPoint(p), GA_ROOT) });
    if left == right { left.0 as isize } else { 0 }
}

// Read the composed desktop even when nothing changes. DXGI duplication alone
// cannot tell an unchanged screenshot from a producer that stopped presenting.
fn read_probes(log: std::sync::Arc<std::sync::Mutex<Vec<Probe>>>, fixture: isize,
               points: [POINT; 2], millis: impl Fn() -> f64) -> windows::core::Result<()> {
    use windows::Win32::Graphics::Gdi::*;
    let window = HWND(fixture as *mut _);
    let POINT { x, y } = points[0];
    let sample = unsafe { CreateCompatibleDC(None) };
    let mut bits = std::ptr::null_mut();
    let strip = unsafe { CreateDIBSection(Some(sample), &bitmap(MARKER_WIDTH), DIB_RGB_COLORS, &mut bits, None, 0)? };
    let previous = unsafe { SelectObject(sample, strip.into()) };
    assert!(!previous.is_invalid(), "could not select capture probe bitmap");
    let mut drawn = now() as u32;
    loop {
        // Keep the frame ID independent of the app, press number and wall clock.
        drawn = drawn.wrapping_add(1);
        let started = millis();
        // Paint on the owning thread, including after the window becomes visible again.
        unsafe {
            let painted = SendMessageW(window, DRAW_MARKER, Some(WPARAM(drawn as usize)), None);
            if painted.0 == 0 {
                return Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL,
                    "could not advance the capture marker"));
            }
        }
        let owner = cover_at(points);
        unsafe {
            let screen = GetDC(None);
            let copied = BitBlt(sample, 0, 0, MARKER_WIDTH, 1, Some(screen), x - MARKER_WIDTH / 2, y, SRCCOPY | CAPTUREBLT);
            ReleaseDC(None, screen);
            copied?;
            GdiFlush().ok()?;
        }
        let owner = if cover_at(points) == owner { owner } else { 0 };
        let read = millis();
        // BGRA green, sampled at the centre of each scaled cell.
        let cells = std::array::from_fn(|i| unsafe {
            *bits.cast::<u8>().add((i * CELL_WIDTH as usize + 2) * 4 + 1)
        });
        log.lock().unwrap().push(Probe { started, read, drawn, seen: capture::decode(cells), owner });
        // The desktop blit can already block for several refreshes. Waiting for
        // another DWM present before each read can hide the onset of a capture.
        let remaining = 1000.0 / 64.0 - (millis() - started);
        if remaining > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(remaining / 1000.0));
        }
    }
}

/// enquadre-bench-latency pattern <keys>|selftest <runs> [gap-ms]
/// See docs/performance/windows-capture.md for the scoring contract.
fn pattern(args: &[String]) -> windows::core::Result<()> {
    use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, HWND_TOPMOST, SM_CXSCREEN, SM_CYSCREEN, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos};
    let selftest = args[2] == "selftest";
    let keys: Vec<VIRTUAL_KEY> = if selftest { Vec::new() } else { args[2].split('+').map(key).collect() };
    let runs: usize = args[3].parse().expect("runs");
    let gap = Duration::from_millis(args.get(4).map_or(1500, |g| g.parse().expect("gap-ms")));
    let mut frequency = 0;
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
        QueryPerformanceFrequency(&mut frequency)?;
    }
    let epoch = now();
    let ms = move |tick: i64| (tick - epoch) as f64 * 1000.0 / frequency as f64;
    let millis = move || ms(now());
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    assert!(width >= MARKER_WIDTH * 2 && height >= 16, "display too small for capture marker");
    // One row short of full screen so focus assist does not suppress hotkeys.
    let rect = RECT { left: 0, top: 0, right: width, bottom: height - 1 };
    let points = probe_points(rect);
    let window = open_window(w!("enquadre-bench pattern"), 0x808080, rect, true);
    let fixture = window.0 as isize;
    let control = selftest.then(|| open_window(w!("enquadre-bench copy"), 0x808080, rect, false));
    let frames = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = frames.clone();
    std::thread::spawn(move || {
        if let Err(e) = read_probes(log, fixture, points, millis) {
            eprintln!("capture probe failed: {e}");
            std::process::exit(2);
        }
    });
    let wait_live = |limit_ms: f64| {
        let deadline = millis() + limit_ms;
        while millis() < deadline {
            if let Some(marker) = capture::live_marker(&frames.lock().unwrap(), fixture, millis()) {
                return Some(marker);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let all = frames.lock().unwrap();
        for probe in all.iter().rev().take(12) {
            eprintln!("pattern not live (fixture {fixture}, age {:.1} ms): {probe:?}", millis() - probe.read);
        }
        None
    };
    let (width, height) = (width as u32, height as u32);
    mouse(points[0].x * 2, height as i32 * 85 / 100, width, height, None);
    std::thread::sleep(Duration::from_millis(1000));
    for run in 0..runs {
        let before = large_windows(width, height);
        if !selftest && !focus(window) {
            println!(r#"{{"run":{run},"miss":"pattern does not have keyboard focus"}}"#);
            continue;
        }
        let Some(marker) = wait_live(5000.0) else {
            println!(r#"{{"run":{run},"miss":"pattern not live"}}"#);
            continue;
        };
        let (pressed, earliest) = if let Some(copy) = control {
            // Hold a real frame back while the fixture keeps moving. The observer
            // must never score the time at which this old frame was drawn.
            let pressed = millis();
            std::thread::sleep(Duration::from_millis(200));
            let earliest = millis() - pressed;
            unsafe { SetWindowPos(copy, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)? };
            unsafe { SendMessageW(copy, DRAW_MARKER, Some(WPARAM(marker as usize)), None); }
            (pressed, earliest)
        } else {
            (ms(press(&keys)), 0.0)
        };
        let remaining = (pressed + capture::WINDOW_MS - millis()).max(0.0);
        std::thread::sleep(Duration::from_secs_f64(remaining / 1000.0));
        let cover = cover_at(points);
        let all = std::mem::take(&mut *frames.lock().unwrap());
        let trial = &all[all.partition_point(|p| p.read < pressed - capture::LIVE_MS)..];
        if std::env::var_os("ENQUADRE_BENCH_TRACE").is_some() {
            for p in trial {
                eprintln!("run {run} {:.3} ms drawn {} seen {:?} owner {}", p.read - pressed, p.drawn, p.seen, p.owner);
            }
        }
        let measured = capture::judge(trial, pressed, fixture, cover);
        if let Some(copy) = control {
            unsafe { SetWindowPos(copy, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_HIDEWINDOW)?; }
            let frozen = measured.filter(|c| cover == copy.0 as isize && c.first_read >= earliest)
                .map_or("null".to_owned(), |c| format!("{:.3}", c.frozen));
            println!(r#"{{"run":{run},"selftest_frozen":{frozen},"shown_after_ms":{earliest:.3}}}"#);
        } else {
            let top = describe(cover);
            let closed = close_capture(&before, width, height);
            if let Some(c) = measured.filter(|_| wait_live(3000.0).is_some()) {
                println!(r#"{{"run":{run},"protocol":"marker-v1","frozen":{:.3},"source_frame_ms":{:.3},"first_read_ms":{:.3},"confirmed_ms":{:.3},"stable_samples":{},"max_gap_ms":{:.3},"top":"{top}","closed":"{closed}"}}"#,
                    c.frozen, c.source, c.first_read, c.confirmed, c.samples, c.max_gap);
            } else {
                println!(r#"{{"run":{run},"miss":"no verified frozen capture","top":"{top}","closed":"{closed}"}}"#);
            }
        }
        // Spread presses over a refresh interval, identically for every tool.
        if run + 1 < runs {
            std::thread::sleep(gap + Duration::from_millis((run as u64 * 7) % 17));
        }
    }
    Ok(())
}

/// A solid black overlay on Ctrl+Shift+F11. The pattern observer must reject it:
/// it covers the desktop but contains no readable screenshot. Escape hides it.
fn floor() -> windows::core::Result<()> {
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, HWND_TOPMOST, MSG, SW_HIDE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow, WM_HOTKEY};
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let (_, _, _, width, height) = duplicate_primary()?;
    let window = open_window(w!("enquadre-bench floor"), 0, RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 }, false);
    unsafe {
        RegisterHotKey(None, 1, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, VK_F11.0 as u32)?;
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY && msg.wParam.0 == 1 {
                // Shown on top of the topmost band, as a capture tool shows its capture screen.
                SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW)?;
                let _ = SetForegroundWindow(window);
                let _ = RegisterHotKey(None, 2, MOD_NOREPEAT, VK_ESCAPE.0 as u32);
            } else if msg.message == WM_HOTKEY && msg.wParam.0 == 2 {
                let _ = ShowWindow(window, SW_HIDE);
                let _ = UnregisterHotKey(None, 2);
            }
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

/// Presses Escape and makes sure the capture screen is really gone before the next run: an overlay
/// left open keeps redrawing and would answer the next press at once. Escape goes to the focused
/// window, which is not always the overlay, so it is sent to the overlay itself, which is then asked
/// to close. `before` holds the large windows that were up before the press. Returns how it closed.
fn close_capture(before: &[isize], width: u32, height: u32) -> &'static str {
    press(&[VK_ESCAPE]);
    let mut closed = "escape";
    for attempt in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        let left: Vec<isize> = large_windows(width, height).into_iter().filter(|w| !before.contains(w)).collect();
        if left.is_empty() {
            break;
        }
        // Snipaste and PixPin ask "abort snipping?" on Escape: a small window of the same
        // process as the capture screen still open takes the focus. Enter gives its default
        // answer (yes), as a user would.
        if attempt == 3 {
            let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
            let pid_of = |w: HWND| { let mut pid = 0; unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) }; pid };
            let front_pid = pid_of(front);
            if !left.contains(&(front.0 as isize)) && left.iter().any(|&w| pid_of(HWND(w as *mut _)) == front_pid) {
                press(&[VK_RETURN]);
                closed = "confirmed";
                continue;
            }
        }
        for w in left {
            let hwnd = HWND(w as *mut _);
            unsafe {
                if attempt == 5 {
                    closed = "posted-escape";
                    let _ = SetForegroundWindow(hwnd);
                    let _ = PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
                    let _ = PostMessageW(Some(hwnd), WM_KEYUP, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
                } else if attempt == 15 {
                    closed = "wm-close";
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                } else if attempt == 29 {
                    closed = "still-open";
                }
            }
        }
    }
    closed
}

fn main() -> windows::core::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args[1].as_str() {
        "editor" => return editor(&args),
        "pattern" => return pattern(&args),
        "floor" => return floor(),
        _ => {}
    }
    let tray = if let Some(raw) = args[1].strip_prefix("trayraw:") {
        // trayraw:<hwnd>:<id>:<message>, all hex: an icon found with TRAY_LIST=1.
        let v: Vec<usize> = raw.split(':').map(|x| usize::from_str_radix(x, 16).expect("hex")).collect();
        Some(TrayIcon { hwnd: HWND(v[0] as *mut _), id: v[1] as u32, message: v[2] as u32 })
    } else {
        args[1].strip_prefix("tray:").map(|exe| tray_icon(exe).expect("that program's tray icon"))
    };
    // run:<exe>: launch the program again (a running single-instance tool takes that as "capture").
    let launch = args[1].strip_prefix("run:").map(str::to_string);
    let physical = args[1].strip_prefix("physical:").map(key);
    if let Some(vk) = physical {
        watch_physical(vk);
        eprintln!("press the key now, once per run; the harness presses Escape after each");
    }
    let keys: Vec<VIRTUAL_KEY> = if tray.is_some() || launch.is_some() || physical.is_some() { Vec::new() } else { args[1].split('+').map(key).collect() };
    let runs: usize = args[2].parse().expect("runs");
    let gap = Duration::from_millis(args.get(3).map_or(1500, |g| g.parse().expect("gap-ms")));
    let owners: Vec<&str> = args.get(4).map_or(Vec::new(), |p| p.split(',').collect());
    let front_is_tool = || {
        if owners.is_empty() { return true }
        let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
        processes(&owners).contains(&pid)
    };

    let (dup, _, _, width, height) = duplicate_primary()?;
    let mut frequency = 0;
    unsafe { QueryPerformanceFrequency(&mut frequency)? };
    // The pointer rests mid-screen, as a person's would; tools that snap to windows see the desktop.
    mouse(width as i32 / 2, height as i32 / 2, width, height, None);
    let threshold = width as u64 * height as u64 / 4;
    let trace = std::env::var_os("FRAME_TRACE").is_some();

    for run in 0..runs {
        wait_quiet(&dup, frequency, threshold);
        let before = large_windows(width, height);
        if keys.contains(&VK_DELETE) && !focus_own_console() {
            println!("{{\"run\":{run},\"skipped\":\"console not in front\"}}");
            continue;
        }
        let mut pressed = now();
        if physical.is_some() {
            // Wait (up to 2 minutes) for the person's next press; time from when it arrived.
            PHYSICAL_PRESS.store(0, std::sync::atomic::Ordering::SeqCst);
            let waited = now();
            while PHYSICAL_PRESS.load(std::sync::atomic::Ordering::SeqCst) == 0 && (now() - waited) / frequency < 120 {
                std::thread::sleep(Duration::from_millis(1));
            }
            pressed = PHYSICAL_PRESS.load(std::sync::atomic::Ordering::SeqCst);
            if pressed == 0 { break }
        }
        match (&tray, &launch) {
            (Some(icon), _) => click(*icon),
            (_, Some(exe)) => { let _ = std::process::Command::new(exe).spawn(); }
            _ if physical.is_some() => {}
            _ => { press(&keys); }
        }
        let mut result = None;
        let mut shown: Option<i64> = None;
        let mut window = String::new();
        while (now() - pressed) * 1000 / frequency < 5000 {
            if shown.is_none() && let Some(w) = large_windows(width, height).into_iter().find(|w| !before.contains(w)) {
                shown = Some(now());
                window = describe(w);
            }
            let frame = next_frame(&dup, 1);
            // FRAME_TRACE=1 lists every frame after the press (time, changed area, the window in
            // front), to see what a run was timed on.
            if trace && let Some((present, area)) = frame && present > pressed {
                let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
                eprintln!("  {:.1} ms area {:.0}% front {} shown {}", (present - pressed) as f64 * 1000.0 / frequency as f64, area as f64 * 100.0 / (width as f64 * height as f64), describe(front.0 as isize), shown.is_some());
            }
            match frame {
                // Nothing reacts to a key in under 15 ms: an earlier frame is left over from before the press.
                Some((present, area)) if present > pressed + frequency * 15 / 1000 && ((area >= threshold && front_is_tool()) || shown.is_some_and(|s| present >= s)) => {
                    result = Some((present - pressed) as f64 * 1000.0 / frequency as f64);
                    if shown.is_none() { window = "frame change".into() }
                    break;
                }
                // The window is up but DWM shows no new frame (its pixels match the desktop): the
                // capture screen is on screen as soon as it is shown.
                _ if shown.is_some_and(|s| (now() - s) * 1000 / frequency > 250) => {
                    result = Some((shown.unwrap() - pressed) as f64 * 1000.0 / frequency as f64);
                    break;
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(400));
        let closed = close_capture(&before, width, height);
        match result {
            Some(ms) => println!("{{\"run\":{run},\"ms\":{ms:.1},\"window\":\"{window}\",\"closed\":\"{closed}\"}}"),
            None => println!("{{\"run\":{run},\"miss\":true,\"window\":\"{window}\",\"closed\":\"{closed}\"}}"),
        }
        std::thread::sleep(gap);
    }
    Ok(())
}
