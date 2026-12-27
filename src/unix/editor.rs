//! GPUI editor and save-dialog child processes on macOS and Linux.

use super::capture::{notify, save_to_folder};
use super::clipboard::{Clip, deliver_copy};
#[cfg(target_os = "linux")]
use super::clipboard::hold_clipboard_text;
#[cfg(target_os = "macos")]
use super::tray::platform;
use super::tray::{register_shortcuts, suspend_shortcuts};
use super::*;

/// Opens the clipboard's image in an editor.
pub(super) fn edit_clipboard() {
    let image = state()
        .lock()
        .unwrap()
        .clipboard
        .as_mut()
        .and_then(|c| c.get_image().ok())
        .and_then(|data| RgbaImage::from_raw(data.width as u32, data.height as u32, data.bytes.into_owned()));
    let Some(image) = image else {
        return;
    };
    if let Some((mut child, reports)) = spawn(&["--editor"]) {
        let handoff = Handoff { image, name: crate::protocol::CLIPBOARD.to_owned(), anchor: cursor(), previous: 0 };
        if child.stdin.take().is_some_and(|mut stdin| handoff.write(&mut stdin).is_ok()) {
            listen(child, Some(reports), None, false);
        }
    }
}

pub(super) fn open_image() {
    if let Some((child, reports)) = spawn(&["--open"]) {
        listen(child, Some(reports), None, false);
    }
}

pub(super) fn open_shortcut_editor(arg: &str) {
    suspend_shortcuts();
    match spawn_plain(&[arg]) {
        Some(child) => {
            listen(child, None, None, true);
        }
        None => shortcut_editor_closed(),
    }
}

pub(super) fn shortcut_editor_closed() {
    // Carbon hotkey registration belongs to the tray's main thread.
    #[cfg(target_os = "macos")]
    dispatch2::DispatchQueue::main().exec_async(finish_shortcut_editor);
    #[cfg(not(target_os = "macos"))]
    finish_shortcut_editor();
}

fn finish_shortcut_editor() {
    let mut state = state().lock().unwrap();
    state.shortcut_editors -= 1;
    if state.shortcut_editors == 0 {
        register_shortcuts(&mut state, settings::load());
    }
}


/// Publishes an after-capture link from a standalone editor. On Linux, GPUI's Wayland clipboard
/// ignores writes once the editor loses focus or closes and any in-process selection dies on exit,
/// so a detached helper owns the selection via Wayland data-control or X11 until another app
/// replaces it (falling back to GPUI's clipboard if neither is available). On macOS, GPUI writes
/// to `NSPasteboard`, which requires no focus and persists after exit.
fn deliver_standalone_link(link: String, cx: &mut gpui::App) {
    #[cfg(target_os = "linux")]
    if hold_clipboard_text(&link) {
        return;
    }
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(link));
}

/// Runs the after-capture command off the UI thread for a standalone editor and publishes any
/// link it prints to the clipboard. Copy passes the generation it already claimed; Save passes
/// `None` so it claims a generation only when a command is configured.
fn standalone_after_capture(
    cx: &mut gpui::App,
    generation: Option<u64>,
    run: impl FnOnce(&str) -> Result<Option<String>, String> + Send + 'static,
) {
    let Some(command) = crate::after::command() else {
        return;
    };
    let (generation, pending_link, done_rx) = STANDALONE_AFTER.spawn(command, generation, run, |error| {
        notify(&crate::after::failure_message(&error));
    });
    cx.spawn(async move |cx| {
        if done_rx.recv().await.is_err() {
            return;
        }
        let _ = cx.update(|cx| {
            if let Some(link) = STANDALONE_AFTER.take_if_current(generation, &pending_link) {
                deliver_standalone_link(link, cx);
            }
        });
    })
    .detach();
}

/// Editor hooks for macOS and Linux. Copies go to the tray when it started this process (so
/// they outlive it); otherwise to GPUI's clipboard with the after-capture command run here.
/// Saving asks with the platform dialog.
fn hooks() -> editor_ui::Hooks {
    editor_ui::Hooks {
        output: Rc::new(|image, output, _, cx| match output {
            editor_ui::Output::Copy => copy_from_child(Clip::Image(image), cx),
            editor_ui::Output::Save { format, ask: true } => {
                save_with_dialog(image, format, cx, |saved, cx| {
                    if let Some(path) = saved
                        && !reports_to_tray()
                    {
                        let _ = cx.update(|cx| {
                            standalone_after_capture(cx, None, move |command| {
                                crate::after::run(command, &path)
                            });
                        });
                    }
                });
                true
            }
            editor_ui::Output::Save { format, ask: false } => match save_to_folder(&image, format) {
                Ok(path) => {
                    report_saved(&path);
                    if !reports_to_tray() {
                        standalone_after_capture(cx, None, move |command| {
                            crate::after::run(command, &path)
                        });
                    }
                    true
                }
                Err(error) => {
                    notify(&format!("Could not save the image. {error}"));
                    false
                }
            },
        }),
        // Unix clipboard failures are announced by the tray (or by `deliver_copy`) themselves.
        copy_text: Rc::new(|text, cx| copy_from_child(Clip::Text(text), cx)),
        paste: Rc::new(|cx| {
            let item = cx.read_from_clipboard()?;
            item.entries().iter().find_map(|entry| match entry {
                gpui::ClipboardEntry::Image(image) => image::load_from_memory(&image.bytes).ok().map(image::DynamicImage::into_rgba8),
                _ => None,
            })
        }),
        store_prefs: Rc::new(|line| {
            let _ = settings::update(|saved| saved.editor = Some(line));
        }),
        prefs: settings::load().editor,
    }
}

/// A GPUI process's copy: to the tray when it started this process (so the copy outlives it),
/// else to GPUI's clipboard and, for images, running the after-capture command off the UI thread.
fn copy_from_child(clip: Clip, cx: &mut gpui::App) -> bool {
    if reports_to_tray() {
        // Both image copies and OCR text copies emit Done on the tray only after the clipboard
        // write succeeds, so a broken report pipe or failed clipboard write stays silent.
        return deliver_copy(clip, false);
    }
    let (item, image) = match clip {
        Clip::Text(text) => (gpui::ClipboardItem::new_string(text), None),
        Clip::Image(image) => {
            let mut png = Vec::new();
            if crate::render::write_png(&image, &mut png).is_err() {
                return false;
            }
            let item = gpui::ClipboardItem::new_image(&gpui::Image::from_bytes(gpui::ImageFormat::Png, png));
            (item, Some(image))
        }
    };
    let generation = STANDALONE_AFTER.next_generation();
    cx.write_to_clipboard(item);
    crate::sound::play(crate::sound::Cue::Done);
    if let Some(image) = image {
        standalone_after_capture(cx, Some(generation), move |command| {
            crate::after::run_on_image(command, &image)
        });
    }
    true
}

/// Asks where to save (a timestamped name in the last folder), saves, then calls `done` with
/// whether it worked.
fn save_with_dialog(
    image: RgbaImage,
    format: Format,
    cx: &mut gpui::App,
    done: impl FnOnce(Option<PathBuf>, &mut gpui::AsyncApp) + 'static,
) {
    let folder = settings::load().save_folder();
    let now = chrono_name();
    let name = format!("Enquadre {now}.{}", format.extension());
    let answer = cx.prompt_for_new_path(&folder, Some(&name));
    cx.spawn(async move |cx| {
        let saved = match answer.await {
            Ok(Ok(Some(path))) => match render::save(&image, &path, format, settings::load().quality) {
                Ok(()) => {
                    settings::saved(&path);
                    report_saved(&path);
                    Some(path)
                }
                Err(error) => {
                    eprintln!("Could not save {}: {error}", path.display());
                    None
                }
            },
            _ => None,
        };
        done(saved, cx);
    })
    .detach();
}

/// Local time as "2026-11-27 13.42.15", from `date` to avoid a time-zone dependency.
pub(super) fn chrono_name() -> String {
    Command::new("date")
        .arg("+%Y-%m-%d %H.%M.%S")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "capture".to_owned())
}

fn capture_editor_bounds(dimensions: (u32, u32), area: Option<Bounds<gpui::Pixels>>, scale: f32) -> Bounds<gpui::Pixels> {
    let (w, h) = editor_ui::preferred_size(dimensions, scale);
    let (w, h) = area.map_or((w, h), |a| (w.min(f32::from(a.size.width) * 0.9), h.min(f32::from(a.size.height) * 0.9)));
    match area {
        Some(a) => Bounds::centered_at(a.center(), size(px(w), px(h))),
        None => Bounds::new(point(px(80.), px(80.)), size(px(w), px(h))),
    }
}

#[cfg(target_os = "linux")]
fn paint_prepared_capture(
    prepared: gpui::WindowHandle<editor_ui::EditorView>, image: RgbaImage, name: String, cx: &mut gpui::App,
) -> gpui::Result<()> {
    prepared.update(cx, |_, window, cx| {
        window.replace_root(cx, |window, cx| editor_ui::EditorView::new(image, name.into(), hooks(), window, cx));
        // Paint while hidden so the compositor reveals the capture, not the blank scene.
        window.draw(cx).clear();
        window.present();
    })
}

#[cfg(target_os = "linux")]
fn finish_linux_editor_open(
    opened: gpui::Result<()>, span: crate::debug::Span, dimensions: (u32, u32), prepared: bool, cx: &mut gpui::App,
) {
    let (width, height) = dimensions;
    if let Err(error) = opened {
        span.finish_with(|| format!("{width}x{height} prepared={prepared} ok=false"));
        eprintln!("Could not open the editor: {error}");
        cx.quit();
        return;
    }
    cx.activate(true);
    span.finish_with(|| format!("{width}x{height} prepared={prepared} ok=true"));
    crate::trace("editor-window-open");
}

enum SelectedCapture {
    Pending(Handoff),
    #[cfg(target_os = "linux")]
    Painted(gpui::WindowHandle<editor_ui::EditorView>, Bounds<gpui::Pixels>, (u32, u32)),
}

/// Opens an editor window near `anchor` (screen coordinates) and quits when it closes.
fn open_editor_window(
    image: RgbaImage, name: String, anchor: (i32, i32), cx: &mut gpui::App,
    prepared: Option<gpui::WindowHandle<editor_ui::EditorView>>, _input_time: u32,
) {
    crate::trace("editor-window-start");
    #[cfg(target_os = "linux")]
    let display = if prepared.is_some() {
        // X11 coordinates belong to the DISPLAY connection's root. Other X screen
        // roots also start at (0, 0), so an anchor cannot distinguish them.
        cx.primary_display()
    } else {
        cx.displays().into_iter()
            .find(|d| d.bounds().contains(&point(px(anchor.0 as f32), px(anchor.1 as f32))))
            .or_else(|| cx.primary_display())
    };
    #[cfg(target_os = "linux")]
    let area = display.as_ref().map(|d| d.bounds());
    #[cfg(target_os = "linux")]
    let scale = 1.;
    #[cfg(target_os = "macos")]
    let (area, scale) = platform::screen_geometry(anchor)
        .map_or((None, 1.), |(bounds, scale)| (Some(bounds), scale));
    let bounds = capture_editor_bounds(image.dimensions(), area, scale);
    #[cfg(target_os = "macos")]
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let (img_w, img_h) = image.dimensions();
    #[cfg(target_os = "macos")]
    cx.spawn(async move |cx| {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use objc2_app_kit::{NSScreen, NSView, NSWindowAnimationBehavior};
        use objc2_foundation::{NSPoint, NSSize};
        let open_span = crate::debug::span("unix.open_editor");
        let prepared = prepared.expect("prepared Mac editor");
        let opened = (|| -> gpui::Result<()> {
            let native = prepared.update(cx, |_, window, _| {
                let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).expect("native editor window").as_raw() else {
                    unreachable!("macOS editor uses an AppKit window")
                };
                let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
                view.window().expect("editor view belongs to its window")
            })?;
            // AppKit can synchronously call GPUI's resize/move handlers. Keep native
            // geometry changes outside the App borrow so those handlers can update it.
            native.setAnimationBehavior(NSWindowAnimationBehavior::None);
            if let Some(minimum) = editor_ui::window_options(bounds).window_min_size {
                native.setContentMinSize(NSSize::new(f64::from(f32::from(minimum.width)), f64::from(f32::from(minimum.height))));
            }
            let mtm = objc2::MainThreadMarker::new().unwrap();
            let primary = NSScreen::screens(mtm).firstObject().unwrap().frame().size.height;
            native.setContentSize(NSSize::new(f64::from(w), f64::from(h)));
            crate::trace("editor-content-sized");
            native.setFrameTopLeftPoint(NSPoint::new(f64::from(f32::from(bounds.origin.x)), primary - f64::from(f32::from(bounds.origin.y))));
            crate::trace("editor-positioned");
            prepared.update(cx, |_, window, cx| {
                window.replace_root(cx, |window, cx| editor_ui::EditorView::new(image, name.into(), hooks(), window, cx));
            })?;
            crate::trace("editor-root-ready");
            sync_mac_child_dock_policy();
            observe_dock_icon_changes(sync_mac_child_dock_policy);
            native.makeKeyAndOrderFront(None);
            crate::trace("editor-ordered");
            objc2_quartz_core::CATransaction::flush();
            crate::trace("editor-flushed");
            cx.update(|cx| cx.activate(true))?;
            crate::trace("editor-window-open");
            Ok(())
        })();
        open_span.finish_with(|| format!("{img_w}x{img_h} ok={}", opened.is_ok()));
        if let Err(error) = opened {
            eprintln!("Could not open the editor: {error}");
            let _ = cx.update(|cx| cx.quit());
        }
    }).detach();
    #[cfg(target_os = "linux")]
    {
        let open_span = crate::debug::span("unix.open_editor");
        let had_prepared = prepared.is_some();
        let opened = if let Some(prepared) = prepared {
            paint_prepared_capture(prepared, image, name, cx).and_then(|()| {
                prepared.update(cx, |_, window, _| window.show_at(bounds, _input_time))?
            })
        } else {
            let mut options = editor_ui::window_options(bounds);
            options.display_id = display.map(|d| d.id());
            cx.open_window(options, |window, cx| {
                window.activate_window();
                cx.new(|cx| editor_ui::EditorView::new(image, name.into(), hooks(), window, cx))
            }).map(|_| ())
        };
        finish_linux_editor_open(opened, open_span, (img_w, img_h), had_prepared, cx);
    }
}

pub(super) fn run_editor(handoff: async_channel::Receiver<EditorInput>, ask: bool) {
    crate::ui::run_windowed(move |cx| {
        #[cfg(target_os = "macos")]
        apply_mac_activation_policy(false);
        crate::trace("editor-platform-ready");
        #[cfg(target_os = "macos")]
        let prepare_window = true;
        #[cfg(target_os = "linux")]
        // Mapping a hidden editor lets tiling window managers rearrange other windows.
        // Keep the process warm, but create its window only when editing is requested.
        let prepare_window = false;
        let prepared = if prepare_window {
            // Draw the editor chrome while selecting, so its fonts and render resources
            // are ready. The blank document stays hidden until the capture replaces it.
            #[cfg(target_os = "macos")]
            let prepare_size = size(px(1.), px(1.));
            #[cfg(target_os = "linux")]
            let prepare_size = {
                let (width, height) = editor_ui::preferred_size((1, 1), 1.);
                size(px(width), px(height))
            };
            let mut options = editor_ui::window_options(Bounds::new(point(px(0.), px(0.)), prepare_size));
            options.show = false;
            options.focus = false;
            #[cfg(target_os = "macos")]
            { options.window_min_size = None; }
            let opened = cx.open_window(options, |window, cx| {
                cx.new(|cx| editor_ui::EditorView::new(RgbaImage::new(1, 1), "".into(), hooks(), window, cx))
            });
            #[cfg(target_os = "linux")]
            let opened = opened.and_then(|window| {
                window.update(cx, |_, window, _| window.present())?;
                Ok(window)
            });
            match opened {
                Ok(window) => Some(window),
                Err(error) => {
                    eprintln!("Could not prepare the editor: {error}");
                    cx.quit();
                    return;
                }
            }
        } else { None };
        if !reports_to_tray() {
            cx.on_app_quit(|cx| {
                if let Some(link) = STANDALONE_AFTER.finish_all() {
                    deliver_standalone_link(link, cx);
                }
                async {}
            })
            .detach();
        }
        if ask {
            #[cfg(target_os = "macos")]
            {
                apply_mac_activation_policy(settings::load().dock_icon);
                observe_dock_icon_changes(sync_mac_child_dock_policy);
            }
            cx.activate(true);
            let answer = cx.prompt_for_paths(gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Open".into()),
            });
            cx.spawn(async move |cx| {
                let image = match answer.await {
                    Ok(Ok(Some(paths))) => paths.first().and_then(|p| Some((image::open(p).ok()?, crate::protocol::file_name(p)))),
                    _ => None,
                };
                let _ = cx.update(|cx| match image {
                    Some((image, name)) => open_editor_window(image.into_rgba8(), name, cursor(), cx, prepared, 0),
                    None => cx.quit(),
                });
            })
            .detach();
            return;
        }
        cx.spawn(async move |cx| {
            let mut selected = None;
            while let Ok(input) = handoff.recv().await {
                match input {
                    EditorInput::Prepare(handoff) => {
                        #[cfg(target_os = "linux")]
                        if let Some(window) = prepared {
                            let painted = cx.update(|cx| -> gpui::Result<SelectedCapture> {
                                let area = cx.primary_display().map(|display| display.bounds());
                                let dimensions = handoff.image.dimensions();
                                let bounds = capture_editor_bounds(dimensions, area, 1.);
                                paint_prepared_capture(window, handoff.image, handoff.name, cx)?;
                                Ok(SelectedCapture::Painted(window, bounds, dimensions))
                            });
                            match painted {
                                Ok(Ok(capture)) => selected = Some(capture),
                                Ok(Err(error)) => {
                                    eprintln!("Could not open the editor: {error}");
                                    break;
                                }
                                Err(_) => break,
                            }
                            continue;
                        }
                        selected = Some(SelectedCapture::Pending(handoff));
                    }
                    EditorInput::Show(input_time) => {
                        let Some(capture) = selected.take() else { break };
                        let shown = cx.update(|cx| match capture {
                            SelectedCapture::Pending(Handoff { image, name, anchor, .. }) => {
                                open_editor_window(image, name, anchor, cx, prepared, input_time);
                            }
                            #[cfg(target_os = "linux")]
                            SelectedCapture::Painted(window, bounds, dimensions) => {
                                crate::trace("editor-window-start");
                                let span = crate::debug::span("unix.open_editor");
                                let opened = window.update(cx, |_, window, _| window.show_at(bounds, input_time)).and_then(|result| result);
                                finish_linux_editor_open(opened, span, dimensions, true, cx);
                            }
                        });
                        if shown.is_ok() { return; }
                        break;
                    }
                }
            }
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

/// `--save`: the save dialog for a handoff's image, then exit.
pub(super) fn run_save() {
    let Some(handoff) = Handoff::read(&mut std::io::stdin().lock()) else {
        return;
    };
    // No window ever opens here, so nothing would quit the app: exit once the dialog is done.
    crate::ui::run_windowed(move |cx| {
        #[cfg(target_os = "macos")]
        {
            apply_mac_activation_policy(settings::load().dock_icon);
            observe_dock_icon_changes(sync_mac_child_dock_policy);
        }
        cx.activate(true);
        save_with_dialog(handoff.image, Format::Png, cx, |saved, _| {
            // Without a tray (a Wayland shortcut's `--capture`), this process runs the
            // after-capture command itself; nothing else is drawing, so blocking is fine.
            if let Some(path) = saved
                && !reports_to_tray()
            {
                after_capture(
                    |command| crate::after::run(command, &path),
                    |link| copy_and_hold(Clip::Text(link.to_owned())),
                );
            }
            crate::sound::flush();
            crate::debug::shutdown();
            std::process::exit(0)
        });
    });
}

