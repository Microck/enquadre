//! Clipboard delivery and Linux focus-independent selection holding (Wayland & X11).

use super::capture::after_capture;
use super::*;

/// Something copied: an image, or text (recognized words, or an after-capture link).
#[derive(Clone)]
pub(crate) enum Clip {
    Image(RgbaImage),
    Text(String),
}

fn image_data(image: &RgbaImage) -> arboard::ImageData<'_> {
    arboard::ImageData {
        width: image.width() as usize,
        height: image.height() as usize,
        bytes: image.as_raw().into(),
    }
}

/// Puts `clip` on the clipboard this process owns, remembering it for `hold_clipboard`.
pub(super) fn set_clip(mut clip: Clip) -> Result<(), arboard::Error> {
    if let Clip::Image(image) = &mut clip {
        crate::render::scrub_transparent_rgb_in_place(image);
    }
    let span = crate::debug::span("unix.clipboard_set");
    let mut state = state().lock().unwrap();
    let clipboard = state.clipboard.as_mut().ok_or(arboard::Error::ClipboardNotSupported)?;
    let result = match &clip {
        Clip::Image(image) => clipboard.set_image(image_data(image)),
        Clip::Text(text) => clipboard.set_text(text),
    };
    span.finish_with(|| match &clip {
        Clip::Image(image) => format!("image {}x{} ok={}", image.width(), image.height(), result.is_ok()),
        Clip::Text(text) => format!("text len={} ok={}", text.len(), result.is_ok()),
    });
    result?;
    state.held = Some(clip);
    Ok(())
}

pub(super) fn apply_clip(clip: Clip) -> bool {
    if let Err(error) = set_clip(clip) {
        notify(&format!("Could not copy to the clipboard. {error}"));
        return false;
    }
    true
}

/// The owner's copy: sets it, then runs the after-capture command on an image (a link it prints
/// replaces the image).
pub(super) fn on_copy(mut clip: Clip, quick: bool) -> bool {
    if let Clip::Image(image) = &mut clip {
        crate::render::scrub_transparent_rgb_in_place(image);
    }
    let image = match &clip {
        Clip::Image(image) => Some(image.clone()),
        Clip::Text(_) => None,
    };
    if let Err(error) = set_clip(clip) {
        notify(&format!("Could not copy to the clipboard. {error}"));
        return false;
    }
    if let Some(image) = image {
        crate::sound::play(crate::sound::Cue::Done);
        if quick {
            notify_done(&format!("Copied {} × {}", image.width(), image.height()));
        }
        after_capture(
            |command| crate::after::run_on_image(command, &image),
            |link| {
                apply_clip(Clip::Text(link.to_owned()));
            },
        );
    }
    true
}

/// Copies from a process about to exit (the Wayland capture screen, the save dialog): through
/// the tray when it started this process, else from here, then waits on Linux until another app
/// takes the clipboard.
pub(crate) fn copy_and_hold(clip: Clip) {
    deliver_copy(clip, false);
}

/// Copies a sampled `#RRGGBB` color from the capture screen, plays the done cue, confirms via
/// notification when enabled, and holds the Linux clipboard if this is a standalone process.
pub(crate) fn copy_color(hex: String) {
    if reports_to_tray() {
        if deliver_copy(Clip::Text(hex.clone()), false) {
            notify_done(&format!("Copied {hex}"));
        }
        return;
    }
    if apply_clip(Clip::Text(hex.clone())) {
        crate::sound::play(crate::sound::Cue::Done);
        notify_done(&format!("Copied {hex}"));
        if !state().lock().unwrap().tray {
            hold_clipboard();
        }
    }
}

pub(super) fn deliver_copy(clip: Clip, quick: bool) -> bool {
    if reports_to_tray() {
        let message = match clip {
            Clip::Image(image) if quick => Report::QuickCopy(image),
            Clip::Image(image) => Report::Copy(image),
            Clip::Text(text) => Report::Text(text),
        };
        if let Err(error) = send_report(message) {
            notify(&format!("Could not copy to the tray's clipboard. {error}"));
            return false;
        }
        return true;
    }
    let copied = on_copy(clip, quick);
    if !state().lock().unwrap().tray {
        hold_clipboard();
    }
    copied
}

/// Linux: keeps the last copy available until another app owns the clipboard. macOS keeps
/// copies after the copying process exits, so there it returns at once.
pub(super) fn hold_clipboard() {
    #[cfg(target_os = "linux")]
    {
        use arboard::SetExtLinux;
        let Some(clip) = state().lock().unwrap().held.take() else {
            return;
        };
        let Ok(mut clipboard) = arboard::Clipboard::new() else {
            return;
        };
        let _ = match clip {
            Clip::Image(image) => clipboard.set().wait().image(image_data(&image)),
            Clip::Text(text) => clipboard.set().wait().text(text),
        };
    }
}


/// `--hold-clipboard` (Linux): reads UTF-8 text from stdin, publishes it once (Wayland
/// data-control, falling back to X11, both independent of window focus), signals readiness on
/// stdout after ownership is established, and serves that same selection until another app
/// replaces it.
#[cfg(target_os = "linux")]
pub(super) fn run_hold_clipboard() {
    use std::io::Read;

    let mut text = String::new();
    if std::io::stdin().read_to_string(&mut text).is_err() || text.is_empty() {
        return;
    }
    if hold_wayland_clipboard(text.as_bytes()) {
        return;
    }
    hold_x11_clipboard(text.as_bytes());
}

#[cfg(target_os = "linux")]
pub(super) fn encode_latin1(text: &[u8]) -> Option<Vec<u8>> {
    // Per ICCCM 2.7.1, STRING is ISO Latin-1 printable characters plus TAB and NEWLINE.
    std::str::from_utf8(text)
        .ok()?
        .chars()
        .map(|ch| {
            matches!(ch, '\t' | '\n' | ' '..='~' | '\u{00A0}'..='\u{00FF}').then_some(ch as u8)
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn hold_wayland_clipboard(text: &[u8]) -> bool {
    use std::io::Write;
    use wayland_client::protocol::wl_registry::{self, WlRegistry};
    use wayland_client::protocol::wl_seat::WlSeat;
    use wayland_client::{Connection, Dispatch, QueueHandle, event_created_child};
    use wayland_protocols::ext::data_control::v1::client::{
        ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
        ext_data_control_manager_v1::ExtDataControlManagerV1,
        ext_data_control_offer_v1::ExtDataControlOfferV1,
        ext_data_control_source_v1::{self, ExtDataControlSourceV1},
    };
    use wayland_protocols_wlr::data_control::v1::client::{
        zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
        zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
        zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
        zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
    };

    const UTF8_MIME_TYPES: &[&str] = &[
        "text/plain;charset=utf-8",
        "text/plain",
        "UTF8_STRING",
        "TEXT",
    ];
    const F_SETFL: c_int = 4;
    const SYNC_WRITE_LIMIT: usize = 32 * 1024;

    struct WaylandHold {
        text: Arc<[u8]>,
        latin1: Option<Arc<[u8]>>,
        seats: Vec<WlSeat>,
        ext_manager: Option<ExtDataControlManagerV1>,
        wlr_manager: Option<ZwlrDataControlManagerV1>,
        active: Vec<bool>,
    }

    fn send_to_fd(text: &Arc<[u8]>, fd: std::os::fd::OwnedFd) {
        let write_pipe = |data: &[u8], fd: std::os::fd::OwnedFd| {
            // Clear O_NONBLOCK so write_all completes on non-blocking compositor pipes.
            unsafe { fcntl(fd.as_raw_fd(), F_SETFL, 0) };
            let mut file = std::fs::File::from(fd);
            let _ = file.write_all(data);
        };
        if text.len() <= SYNC_WRITE_LIMIT {
            write_pipe(text, fd);
        } else {
            let data = Arc::clone(text);
            std::thread::spawn(move || write_pipe(&data, fd));
        }
    }

    impl WaylandHold {
        fn send_mime(&self, mime_type: &str, fd: std::os::fd::OwnedFd) {
            if mime_type == "STRING" {
                if let Some(latin1) = &self.latin1 {
                    send_to_fd(latin1, fd);
                }
            } else if UTF8_MIME_TYPES.contains(&mime_type) {
                send_to_fd(&self.text, fd);
            }
        }

        fn deactivate(&mut self, index: usize) {
            if let Some(slot) = self.active.get_mut(index) {
                *slot = false;
            }
        }
    }

    impl Dispatch<WlRegistry, ()> for WaylandHold {
        fn event(
            state: &mut Self,
            registry: &WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global { name, interface, .. } = event {
                match interface.as_str() {
                    "wl_seat" => state.seats.push(registry.bind::<WlSeat, _, _>(name, 1, qh, ())),
                    "ext_data_control_manager_v1" if state.ext_manager.is_none() => {
                        state.ext_manager =
                            Some(registry.bind::<ExtDataControlManagerV1, _, _>(name, 1, qh, ()));
                    }
                    "zwlr_data_control_manager_v1" if state.wlr_manager.is_none() => {
                        state.wlr_manager =
                            Some(registry.bind::<ZwlrDataControlManagerV1, _, _>(name, 1, qh, ()));
                    }
                    _ => {}
                }
            }
        }
    }

    macro_rules! impl_noop_dispatch {
        ($($proxy:ty),+ $(,)?) => {
            $(
                impl Dispatch<$proxy, ()> for WaylandHold {
                    fn event(
                        _: &mut Self,
                        _: &$proxy,
                        _: <$proxy as wayland_client::Proxy>::Event,
                        _: &(),
                        _: &Connection,
                        _: &QueueHandle<Self>,
                    ) {}
                }
            )+
        };
    }

    macro_rules! impl_data_control_dispatch {
        ($dev_mod:ident :: $dev:ty, $offer:ty, $src_mod:ident :: $src:ty) => {
            impl Dispatch<$dev, usize> for WaylandHold {
                fn event(
                    state: &mut Self,
                    proxy: &$dev,
                    event: $dev_mod::Event,
                    index: &usize,
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                    match event {
                        $dev_mod::Event::DataOffer { id } => id.destroy(),
                        $dev_mod::Event::Finished => {
                            state.deactivate(*index);
                            proxy.destroy();
                        }
                        _ => {}
                    }
                }

                event_created_child!(WaylandHold, $dev, [
                    $dev_mod::EVT_DATA_OFFER_OPCODE => ($offer, ()),
                ]);
            }

            impl Dispatch<$src, usize> for WaylandHold {
                fn event(
                    state: &mut Self,
                    proxy: &$src,
                    event: $src_mod::Event,
                    index: &usize,
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                    match event {
                        $src_mod::Event::Send { mime_type, fd } => state.send_mime(&mime_type, fd),
                        $src_mod::Event::Cancelled => {
                            state.deactivate(*index);
                            proxy.destroy();
                        }
                        _ => {}
                    }
                }
            }
        };
    }

    impl_noop_dispatch!(
        WlSeat,
        ExtDataControlManagerV1,
        ZwlrDataControlManagerV1,
        ExtDataControlOfferV1,
        ZwlrDataControlOfferV1,
    );
    impl_data_control_dispatch!(
        ext_data_control_device_v1::ExtDataControlDeviceV1,
        ExtDataControlOfferV1,
        ext_data_control_source_v1::ExtDataControlSourceV1
    );
    impl_data_control_dispatch!(
        zwlr_data_control_device_v1::ZwlrDataControlDeviceV1,
        ZwlrDataControlOfferV1,
        zwlr_data_control_source_v1::ZwlrDataControlSourceV1
    );

    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return false;
    }
    let Ok(conn) = Connection::connect_to_env() else {
        return false;
    };
    let mut queue = conn.new_event_queue::<WaylandHold>();
    let qh = queue.handle();
    let _registry = conn.display().get_registry(&qh, ());
    let mut state = WaylandHold {
        text: Arc::from(text),
        latin1: encode_latin1(text).map(Arc::from),
        seats: Vec::new(),
        ext_manager: None,
        wlr_manager: None,
        active: Vec::new(),
    };
    if queue.roundtrip(&mut state).is_err() || state.seats.is_empty() {
        return false;
    }

    macro_rules! claim_seats {
        ($manager:expr) => {{
            let mut handles = Vec::with_capacity(state.seats.len());
            for (index, seat) in state.seats.iter().enumerate() {
                let device = $manager.get_data_device(seat, &qh, index);
                let source = $manager.create_data_source(&qh, index);
                for mime in UTF8_MIME_TYPES {
                    source.offer((*mime).to_owned());
                }
                if state.latin1.is_some() {
                    source.offer("STRING".to_owned());
                }
                device.set_selection(Some(&source));
                state.active.push(true);
                handles.push((device, source));
            }
            handles
        }};
    }

    let _ext_handles;
    let _wlr_handles;
    if let Some(manager) = state.ext_manager.clone() {
        _ext_handles = Some(claim_seats!(manager));
        _wlr_handles = None;
    } else if let Some(manager) = state.wlr_manager.clone() {
        _ext_handles = None;
        _wlr_handles = Some(claim_seats!(manager));
    } else {
        return false;
    }

    // Round-trip so the compositor processes set_selection before acknowledging readiness.
    if queue.roundtrip(&mut state).is_err() {
        return false;
    }

    let _ = std::io::stdout().write_all(b"1");
    let _ = std::io::stdout().flush();

    while state.active.iter().any(|&active| active) {
        if queue.blocking_dispatch(&mut state).is_err() {
            break;
        }
    }
    true
}

#[cfg(target_os = "linux")]
fn hold_x11_clipboard(text: &[u8]) -> bool {
    use std::io::Write;
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{
        AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
        SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, WindowClass,
    };
    use x11rb::wrapper::ConnectionExt as _;

    let Ok((conn, screen_num)) = x11rb::connect(None) else {
        return false;
    };
    let Some(screen) = conn.setup().roots.get(screen_num) else {
        return false;
    };
    let intern = |name: &[u8]| -> Option<u32> {
        conn.intern_atom(false, name).ok()?.reply().ok().map(|r| r.atom)
    };
    let (
        Some(clipboard),
        Some(targets_atom),
        Some(utf8_string),
        Some(utf8_mime),
        Some(utf8_mime_upper),
        Some(text_plain),
        Some(text_atom),
    ) = (
        intern(b"CLIPBOARD"),
        intern(b"TARGETS"),
        intern(b"UTF8_STRING"),
        intern(b"text/plain;charset=utf-8"),
        intern(b"text/plain;charset=UTF-8"),
        intern(b"text/plain"),
        intern(b"TEXT"),
    ) else {
        return false;
    };
    let string_atom: u32 = AtomEnum::STRING.into();
    let Ok(win) = conn.generate_id() else {
        return false;
    };
    if conn
        .create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            win,
            screen.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new(),
        )
        .is_err()
    {
        return false;
    }
    if conn.set_selection_owner(win, clipboard, x11rb::CURRENT_TIME).is_err() {
        return false;
    }
    let owner = conn
        .get_selection_owner(clipboard)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .map(|reply| reply.owner);
    if owner != Some(win) {
        return false;
    }

    let _ = std::io::stdout().write_all(b"1");
    let _ = std::io::stdout().flush();

    let latin1 = encode_latin1(text);
    let utf8_targets = [utf8_string, utf8_mime, utf8_mime_upper, text_plain];
    let mut advertised = vec![targets_atom, utf8_string, utf8_mime, utf8_mime_upper, text_plain, text_atom];
    if latin1.is_some() {
        advertised.push(string_atom);
    }

    while let Ok(event) = conn.wait_for_event() {
        match event {
            Event::SelectionClear(clear) if clear.selection == clipboard => break,
            Event::DestroyNotify(destroy) if destroy.window == win => break,
            Event::SelectionRequest(req) if req.selection == clipboard => {
                // Per ICCCM 2.2, an obsolete requestor may pass property = NONE; use target.
                let dest = if req.property == x11rb::NONE { req.target } else { req.property };
                let ok = if req.target == targets_atom {
                    conn.change_property32(
                        PropMode::REPLACE,
                        req.requestor,
                        dest,
                        AtomEnum::ATOM,
                        &advertised,
                    )
                    .is_ok()
                } else if utf8_targets.contains(&req.target) {
                    conn.change_property8(
                        PropMode::REPLACE,
                        req.requestor,
                        dest,
                        req.target,
                        text,
                    )
                    .is_ok()
                } else if req.target == text_atom {
                    // Per ICCCM, TEXT replies carry the concrete encoding atom as the property type.
                    conn.change_property8(
                        PropMode::REPLACE,
                        req.requestor,
                        dest,
                        utf8_string,
                        text,
                    )
                    .is_ok()
                } else if req.target == string_atom {
                    latin1.as_deref().is_some_and(|bytes| {
                        conn.change_property8(
                            PropMode::REPLACE,
                            req.requestor,
                            dest,
                            string_atom,
                            bytes,
                        )
                        .is_ok()
                    })
                } else {
                    false
                };
                let notify = SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT,
                    sequence: req.sequence,
                    time: req.time,
                    requestor: req.requestor,
                    selection: req.selection,
                    target: req.target,
                    property: if ok { dest } else { x11rb::NONE },
                };
                let _ = conn.send_event(false, req.requestor, EventMask::NO_EVENT, notify);
                let _ = conn.flush();
            }
            _ => {}
        }
    }
    true
}

/// Spawns a detached `--hold-clipboard` helper on Linux so an after-capture link is published
/// even after the standalone editor loses focus or closes, without keeping the GPUI process alive.
#[cfg(target_os = "linux")]
pub(super) fn hold_clipboard_text(text: &str) -> bool {
    use std::io::{Read, Write};

    static HOLDERS: Mutex<Vec<Child>> = Mutex::new(Vec::new());

    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let span = crate::debug::span("linux.hold_clipboard_spawn");
    let Ok(mut child) = Command::new(exe)
        .arg("--hold-clipboard")
        .env_remove(REPORT_FD_ENV)
        .env_remove("ENQUADRE_CAPTURE_DELAY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        span.finish_with(|| "spawn_failed".into());
        return false;
    };
    let wrote = child
        .stdin
        .take()
        .is_some_and(|mut stdin| stdin.write_all(text.as_bytes()).is_ok());
    if !wrote {
        let _ = child.kill();
        let _ = child.wait();
        span.finish_with(|| "write_failed".into());
        return false;
    }
    let ready = child
        .stdout
        .take()
        .is_some_and(|mut stdout| stdout.read_exact(&mut [0u8; 1]).is_ok());
    if !ready {
        let _ = child.wait();
        span.finish_with(|| "handshake_failed".into());
        return false;
    }
    span.finish_with(|| format!("ok len={}", text.len()));
    let mut holders = HOLDERS.lock().unwrap();
    holders.retain_mut(|holder| matches!(holder.try_wait(), Ok(None)));
    holders.push(child);
    true
}

