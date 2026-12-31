//! Editor header, dock, format menu, swatches, sliders, and active-tool tray.

use super::actions::Action;
use super::canvas::is_light;
use super::*;
use crate::ui::{
    ACCENT, ACCENT_TEXT, BG, EDGE, FOCUS, HOVER, MONO_FONT, MUTED, PRESSED, QUIET, RAISED, SUBTLE, TEXT, TRACK, Tip,
    divider, divider_h, icon_svg, panel, platform_keys, primary_fill, quiet, raised,
};

impl EditorView {
    // ---- controls -------------------------------------------------------------------------

    /// A focusable control with click, Enter and Space activation, a tooltip, and edit.here's
    /// accent focus ring. Callers add size and look.
    pub(super) fn control(
        &self,
        id: Control,
        action: Action,
        tip: Option<(SharedString, Option<SharedString>)>,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let slot = id.index();
        let focus = self.controls[slot].clone();
        div()
            .id(("control", slot))
            .track_focus(&focus)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            // On Windows the header is a drag area, and GPUI's hit test returns the first window
            // control area under the pointer. Occluding keeps the header's drag area out of the
            // hit test over buttons, so a click is a click and not a window move.
            .occlude()
            .focus(|s| s.border_color(rgba(FOCUS)))
            .active(|s| s.bg(rgba(PRESSED)))
            .when_some(tip, |this, (label, keys)| {
                this.tooltip(move |_, cx| {
                    let (label, keys) = (label.clone(), keys.clone());
                    cx.new(|_| Tip { label, keys }).into()
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                focus.focus(window);
                this.apply(action, window, cx);
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.apply(action, window, cx);
                    cx.stop_propagation();
                }
            }))
    }

    pub(super) fn icon_button(
        &self,
        id: Control,
        icon: &'static str,
        action: Action,
        tip: (&'static str, Option<&'static str>),
        enabled: bool,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        self.control(id, action, Some((tip.0.into(), tip.1.map(Into::into))), cx)
            .size(px(32.))
            .hover(|s| s.bg(rgba(HOVER)))
            .child(icon_svg(icon, 16., if enabled { TEXT } else { MUTED }))
    }

    fn tool_button(&self, i: usize, cx: &Context<Self>) -> impl IntoElement {
        let (tool, icon, label, number, letter) = TOOLS[i];
        let active = self.tool == tool;
        let keys = if number.is_empty() {
            letter.to_string()
        } else {
            format!("{number} or {letter}")
        };
        self.control(Control::Tool(i), Action::Tool(tool), Some((label.into(), Some(keys.into()))), cx)
            .relative()
            .size(px(32.))
            .when(active, raised)
            .when(!active, |s| s.hover(|s| s.bg(rgba(HOVER))))
            .child(icon_svg(icon, 16., TEXT))
            .when(!number.is_empty(), |s| {
                s.child(
                    div()
                        .absolute()
                        .right(px(2.))
                        .bottom(px(1.))
                        .font_family(MONO_FONT)
                        .text_size(px(10.))
                        .line_height(px(10.))
                        .text_color(rgb(SUBTLE))
                        .child(number),
                )
            })
    }

    /// Text button used for segments and tray actions.
    pub(super) fn text_button(
        &self,
        id: Control,
        action: Action,
        label: &'static str,
        icon: Option<&'static str>,
        active: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        self.control(id, action, None, cx)
            .h(px(26.))
            .px(px(8.))
            .gap(px(6.))
            .rounded(px(6.))
            .text_color(rgb(if active { TEXT } else { SUBTLE }))
            .when(active, |s| s.bg(rgb(RAISED)))
            .when(!active, |s| s.hover(|s| s.bg(rgba(HOVER))))
            .when_some(icon, |s, icon| s.child(icon_svg(icon, 14., if active { TEXT } else { SUBTLE })))
            .child(label)
    }

    pub(super) fn header(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let custom_controls = cfg!(windows) || (cfg!(target_os = "linux")
            && matches!(window.window_decorations(), gpui::Decorations::Client { .. }));
        let (w, h) = self.frame_size;
        // The Copy button only ever says Copy or Copied, at a fixed width, so the header never
        // shifts; other notices (text recognition) show beside the image size instead.
        let copied = self.copied.as_ref().is_some_and(|(_, label)| label.as_ref() == "Copied");
        let notice: Option<SharedString> = self
            .pii
            .status()
            .map(|s| SharedString::from(s.to_owned()))
            .or_else(|| self.ocr_status.map(SharedString::from))
            .or_else(|| self.copied.as_ref().map(|(_, label)| label.clone()).filter(|label| label.as_ref() != "Copied"));
        let brand = div()
            .flex()
            .items_center()
            .gap_2()
            // Clear macOS's traffic lights, which sit over the header's left end.
            .pl(px(if cfg!(target_os = "macos") { 84. } else { 20. }))
            .child(
                // The Crop mark: a round world, and the square piece the frame keeps.
                icon_svg("logo.svg", 22., ACCENT),
            )
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Enquadre"),
            );
        let file = div()
            .flex()
            .items_center()
            .gap_2()
            .ml(px(20.))
            .child(icon_svg("image.svg", 16., 0xcdcdd3))
            .child(div().font_weight(FontWeight::MEDIUM).child(self.name.clone()))
            .child(
                div()
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .text_color(rgb(QUIET))
                    .child(format!("{w} × {h}")),
            )
            .when_some(notice, |file, notice| {
                file.child(
                    div()
                        .ml(px(8.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(px(12.))
                        .text_color(rgb(SUBTLE))
                        .when(notice.starts_with("Copied") || notice.starts_with("Redacted") || notice.as_ref() == "Saved", |s| {
                            s.child(icon_svg("tick.svg", 14., ACCENT))
                        })
                        .child(notice),
                )
            });
        let copy = self
            .control(Control::Copy, Action::Copy, Some(("Copy image".into(), Some("Ctrl+C".into()))), cx)
            .h(px(32.))
            .w(px(96.))
            .gap_2()
            .font_weight(FontWeight::MEDIUM)
            .map(raised)
            .hover(|s| s.bg(rgb(0x232326)))
            .child(icon_svg(if copied { "tick.svg" } else { "copy.svg" }, 16., TEXT))
            .child(if copied { "Copied" } else { "Copy" });
        let accent = |el: gpui::Stateful<gpui::Div>| {
            primary_fill(el)
                .h(px(32.))
                .border_color(rgba(EDGE))
                .text_color(rgb(TEXT))
                .font_weight(FontWeight::MEDIUM)
                .focus(|s| s.border_color(rgba(FOCUS)))
        };
        let save = accent(self.control(
            Control::Save,
            Action::Save,
            Some((format!("Save {}", self.format.label()).into(), Some("Ctrl+S".into()))),
            cx,
        ))
        .px(px(16.))
        .gap_2()
        .rounded_r(px(0.))
        .child(icon_svg("download.svg", 16., TEXT))
        .child(format!("Save {}", self.format.label()));
        let format = accent(self.control(
            Control::Format,
            Action::FormatMenu,
            Some(("Export format".into(), None)),
            cx,
        ))
        .w(px(28.))
        .rounded_l(px(0.))
        .border_l_1()
        .border_color(rgba(0x20202333))
        .child(icon_svg("chevron.svg", 14., TEXT));
        let window_button = |id: &'static str, icon: &'static str, area, close: bool| {
            div()
                .id(id)
                .window_control_area(area)
                // See `control`: hide the header's drag area behind this button from hit tests.
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .w(px(46.))
                .h_full()
                .when(close, |s| s.hover(|s| s.bg(rgb(0xc42b1c))))
                .when(!close, |s| s.hover(|s| s.bg(rgba(HOVER))))
                .child(icon_svg(icon, 14., SUBTLE))
                // Windows handles these areas through hit testing; clicks reach this listener
                // only on other platforms.
                .on_click(cx.listener(move |this, _, window, _| match area {
                    WindowControlArea::Close => this.close(window),
                    WindowControlArea::Max => window.zoom_window(),
                    _ => window.minimize_window(),
                }))
        };
        div()
            .id("header")
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(HEADER))
            .flex()
            .items_center()
            .bg(rgb(BG))
            .occlude()
            .window_control_area(WindowControlArea::Drag)
            .when(cfg!(target_os = "linux") && custom_controls, |header| {
                // Buttons occlude the header hitbox, so these gestures reach only its empty areas.
                header.on_mouse_down(MouseButton::Left, |event, window, cx| {
                    if event.click_count == 2 {
                        if window.window_controls().maximize {
                            window.zoom_window();
                        }
                    } else {
                        window.start_window_move();
                    }
                    cx.stop_propagation();
                })
            })
            .child(brand)
            .child(file)
            .child(div().flex_1())
            .child(self.icon_button(Control::Repository, "github.svg", Action::Repository, ("enquadre on GitHub", None), true, cx))
            .child(self.icon_button(Control::Keys, "keyboard.svg", Action::Shortcuts, ("Keyboard shortcuts", Some("?")), true, cx))
            .child({
                let ocr_inset = self.ocr_button_inset.clone();
                self.icon_button(Control::CopyText, "scan-text.svg", Action::CopyText, ("Copy text (OCR)", Some("Ctrl+Shift+C")), true, cx)
                    .relative()
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                ocr_inset.set(Some(f32::from(window.viewport_size().width - bounds.origin.x)));
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
            })
            .child(self.icon_button(Control::Undo, "undo.svg", Action::Undo, ("Undo", Some("Ctrl+Z")),
                self.model.can_undo() || self.typing.is_some() && self.selected_shape().is_some_and(Shape::is_visible), cx))
            .child(self.icon_button(Control::Redo, "redo.svg", Action::Redo, ("Redo", Some("Ctrl+Y")), self.model.can_redo(), cx))
            .child(div().w(px(8.)))
            .child(copy)
            .child(div().w(px(8.)))
            .child(div().flex().child(save).child(format))
            .child(div().w(px(12.)))
            // macOS keeps its traffic lights; Linux follows the decoration mode the desktop grants.
            .when(custom_controls, |header| {
                header
                    .when(window.window_controls().minimize, |header| {
                        header.child(window_button("minimize", "minus.svg", WindowControlArea::Min, false))
                    })
                    .when(window.window_controls().maximize, |header| {
                        header.child(window_button("maximize", "maximize.svg", WindowControlArea::Max, false))
                    })
                    .child(window_button("close", "close.svg", WindowControlArea::Close, true))
            })
            .when(!custom_controls, |header| header.pr(px(16.)))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn resize_handles(window: &Window) -> Vec<AnyElement> {
        use gpui::{CursorStyle, ResizeEdge};
        if !matches!(window.window_decorations(), gpui::Decorations::Client { .. })
            || window.is_maximized() || window.is_fullscreen()
        {
            return Vec::new();
        }
        // Keep resize hitboxes inside the client surface without adding a painted border.
        [ResizeEdge::Top, ResizeEdge::Bottom, ResizeEdge::Left, ResizeEdge::Right,
            ResizeEdge::TopLeft, ResizeEdge::TopRight, ResizeEdge::BottomLeft, ResizeEdge::BottomRight]
            .into_iter().map(|edge| {
                let handle = div().absolute().occlude();
                let (handle, cursor) = match edge {
                    ResizeEdge::Top => (handle.top_0().left(px(8.)).right(px(8.)).h(px(4.)), CursorStyle::ResizeUpDown),
                    ResizeEdge::Bottom => (handle.bottom_0().left(px(8.)).right(px(8.)).h(px(4.)), CursorStyle::ResizeUpDown),
                    ResizeEdge::Left => (handle.left_0().top(px(8.)).bottom(px(8.)).w(px(4.)), CursorStyle::ResizeLeftRight),
                    ResizeEdge::Right => (handle.right_0().top(px(8.)).bottom(px(8.)).w(px(4.)), CursorStyle::ResizeLeftRight),
                    ResizeEdge::TopLeft => (handle.top_0().left_0().size(px(8.)), CursorStyle::ResizeUpLeftDownRight),
                    ResizeEdge::TopRight => (handle.top_0().right_0().size(px(8.)), CursorStyle::ResizeUpRightDownLeft),
                    ResizeEdge::BottomLeft => (handle.bottom_0().left_0().size(px(8.)), CursorStyle::ResizeUpRightDownLeft),
                    ResizeEdge::BottomRight => (handle.bottom_0().right_0().size(px(8.)), CursorStyle::ResizeUpLeftDownRight),
                };
                handle.cursor(cursor).on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    window.start_window_resize(edge);
                    cx.stop_propagation();
                }).into_any_element()
            }).collect()
    }

    pub(super) fn format_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut menu = panel().id("formats").flex_col().items_start().p(px(4.)).w(px(180.));
        for (i, format) in Format::ALL.into_iter().enumerate() {
            let active = format == self.format;
            menu = menu.child(
                self.control(Control::FormatOption(i), Action::SetFormat(format), None, cx)
                    .w_full()
                    .h(px(30.))
                    .px(px(8.))
                    .justify_between()
                    .rounded(px(8.))
                    .hover(|s| s.bg(rgba(HOVER)))
                    .child(format!("{} image", format.label()))
                    .when(active, |s| s.child(icon_svg("tick.svg", 14., TEXT))),
            );
        }
        // JPEG is the only lossy format; its quality lives here, next to the choice.
        let quality = crate::settings::load().quality;
        menu.child(divider_h()).child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .h(px(30.))
                .pl(px(8.))
                .text_size(px(12.))
                .text_color(rgb(SUBTLE))
                .child("JPEG quality")
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(self.icon_button(Control::QualityDown, "minus.svg", Action::Quality(-5), ("Lower quality", None), quality > 10, cx).size(px(28.)))
                        .child(div().w(px(28.)).text_center().font_family(MONO_FONT).text_color(rgb(TEXT)).child(quality.to_string()))
                        .child(self.icon_button(Control::QualityUp, "plus.svg", Action::Quality(5), ("Higher quality", None), quality < 100, cx).size(px(28.))),
                ),
        )
        .child(divider_h())
        .child(
            self.control(Control::SaveAs, Action::SaveAs, None, cx)
                .w_full()
                .h(px(30.))
                .px(px(8.))
                .justify_between()
                .rounded(px(8.))
                .hover(|s| s.bg(rgba(HOVER)))
                .child("Save as…")
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(11.))
                        .text_color(rgb(QUIET))
                        .child(platform_keys("Ctrl+Shift+S")),
                ),
        )
    }

    pub(super) fn dock(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut dock = panel().id("dock").gap(px(2.)).p(px(4.));
        for i in 0..TOOLS.len() {
            if i == 6 {
                dock = dock.child(divider());
            }
            dock = dock.child(self.tool_button(i, cx));
        }
        dock.child(divider())
            .child(self.icon_button(Control::Rotate, "rotate.svg", Action::Rotate, ("Rotate 90°", Some("]")), true, cx))
            .child(self.icon_button(Control::Flip, "flip.svg", Action::Flip, ("Flip horizontally", Some("F")), true, cx))
            .child(self.icon_button(Control::Reset, "reset.svg", Action::Reset, ("Reset crop, rotation and flip", Some("0")), true, cx))
    }

    fn swatches(&self, cx: &Context<Self>) -> impl IntoElement {
        let current = self.current_color();
        // 28 px targets that touch: the 18 px dots keep their 10 px spacing.
        let mut row = div().flex().items_center();
        let clear = self.editing_fill && self.current_fill().is_none();
        if self.editing_fill {
            let tip = if self.styling_text() { "No background" } else { "No fill" };
            row = row.child(
                self.icon_button(Control::Swatch(COLORS.len() + 1), "transparency.svg", Action::ClearFill, (tip, None), true, cx)
                    .size(px(28.))
                    .rounded_full()
                    .when(clear, |s| s.bg(rgb(RAISED)).border_color(rgb(TEXT))),
            );
        }
        for (i, color) in COLORS.into_iter().enumerate() {
            row = row.child(self.swatch(Control::Swatch(i), Action::Color(color), color, !clear && color == current, cx));
        }
        let custom = !clear && !COLORS.contains(&current);
        row.child(
            self.control(Control::Swatch(COLORS.len()), Action::Picker, Some(("Custom color".into(), None)), cx)
                .size(px(28.))
                .rounded_full()
                .hover(|s| s.bg(rgba(HOVER)))
                .child(
                    div()
                        .size(px(18.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(0xfafafa26))
                        .bg(if custom {
                            rgb(current).into()
                        } else {
                            linear_gradient(
                                135.,
                                linear_color_stop(rgb(0xff3b30), 0.),
                                linear_color_stop(rgb(0x0a84ff), 1.),
                            )
                        })
                        .when(custom, |s| {
                            s.flex().items_center().justify_center().child(icon_svg(
                                "tick.svg",
                                12.,
                                if is_light(current) { ACCENT_TEXT } else { TEXT },
                            ))
                        }),
                ),
        )
    }

    fn swatch(&self, id: Control, action: Action, color: u32, selected: bool, cx: &Context<Self>) -> impl IntoElement {
        self.control(id, action, None, cx)
            .size(px(28.))
            .rounded_full()
            .hover(|s| s.bg(rgba(HOVER)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(18.))
                    .rounded_full()
                    .bg(rgb(color))
                    .border_1()
                    .border_color(rgba(0xfafafa26))
                    .when(selected, |s| {
                        s.child(icon_svg("tick.svg", 12., if is_light(color) { ACCENT_TEXT } else { TEXT }))
                    }),
            )
    }

    fn slider(&self, slot: usize, probe: Probe, label: &'static str, cx: &Context<Self>) -> impl IntoElement {
        let (t, value) = self.probe_value(probe);
        let t = t.clamp(0., 1.);
        let probes = self.probes.clone();
        let width = 88.;
        let track = div()
            .id(("control", Control::Slider(slot).index()))
            .track_focus(&self.controls[Control::Slider(slot).index()])
            .relative()
            .w(px(width))
            .h(px(28.))
            .cursor(CursorStyle::ResizeLeftRight)
            .rounded(px(14.))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus(|s| s.border_color(rgba(FOCUS)))
            .child(
                canvas(move |bounds, _, _| probes[probe as usize].set(bounds), |_, _, _, _| {})
                    .absolute()
                    .left(px(6.)).right(px(6.)).h_full(),
            )
            .child(div().absolute().left(px(6.)).right(px(6.)).top(px(11.)).h(px(4.)).rounded_full().bg(rgb(TRACK)))
            .child(
                div()
                    .absolute()
                    .left(px(6.))
                    .top(px(11.))
                    .h(px(4.))
                    .w(px((width - 12.) * t))
                    .rounded_full()
                    .bg(rgb(ACCENT)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(6.))
                    .left(px((width - 14.) * t - 1.))
                    .size(px(14.))
                    .rounded_full()
                    .bg(rgb(0x202023))
                    .border_2()
                    .border_color(rgb(ACCENT)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.pii.cancel_all();
                    this.controls[Control::Slider(slot).index()].focus(window);
                    this.slide(probe, event.position, true);
                    cx.stop_propagation();
                    this.preview_slider(window, cx);
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let delta = match event.keystroke.key.as_str() {
                    "left" | "down" => -1,
                    "right" | "up" => 1,
                    _ => return,
                };
                this.apply(Action::Adjust(probe, delta), window, cx);
                cx.stop_propagation();
            }));
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(quiet(label))
            .child(track)
            .child(
                div()
                    .min_w(px(40.))
                    .text_right()
                    .font_family(MONO_FONT)
                    .text_color(rgb(SUBTLE))
                    .child(value),
            )
    }

    pub(super) fn tray(&self, cx: &Context<Self>) -> impl IntoElement {
        let selected = self
            .selected_shape()
            .filter(|_| !matches!(self.tool, Tool::Crop | Tool::ColorPicker));
        let label = match selected {
            Some(_) => "Selection",
            // Short names, like edit.here's tray labels.
            None if self.tool == Tool::Frame => "Frame",
            None if self.tool == Tool::Select => "Select",
            None => TOOLS.iter().find(|t| t.0 == self.tool).map_or("", |t| t.2),
        };
        let mut tray = panel()
            .id("tray")
            .h(px(36.))
            .pl(px(6.))
            .pr(px(10.))
            .gap(px(10.))
            .text_size(px(12.));
        if self.tool == Tool::Shapes {
            let mut shapes = div().flex().items_center();
            for (i, (shape, icon, name)) in SHAPES.into_iter().enumerate() {
                let active = self.shape_tool == shape;
                shapes = shapes.child(
                    self.control(Control::Segment(2 + i), Action::Shape(shape), Some((name.into(), None)), cx)
                        .size(px(28.))
                        .when(active, raised)
                        .when(!active, |s| s.hover(|s| s.bg(rgba(HOVER))))
                        .child(icon_svg(icon, 16., if active { TEXT } else { SUBTLE })),
                );
            }
            tray = tray.child(shapes);
        } else if !self.styling_text() {
            tray = tray.child(
                div()
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(6.))
                    .bg(rgb(RAISED))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            );
        }
        let kind = selected.map(|s| &s.kind);
        let mut items: Vec<AnyElement> = Vec::new();
        let colored = match kind {
            Some(Kind::Redact(..) | Kind::Spotlight(_) | Kind::Image(..)) => false,
            Some(_) => true,
            None => matches!(
                self.tool,
                Tool::Pen | Tool::Arrow | Tool::Shapes | Tool::Text | Tool::Highlight | Tool::Step
            ),
        };
        let sized = colored && !kind.map_or(self.tool == Tool::Highlight, |k| matches!(k, Kind::Highlight(_)));
        let redact = match kind {
            Some(Kind::Redact(_, style, _, outside)) => Some((*style, *outside)),
            Some(_) => None,
            None => (self.tool == Tool::Redact).then_some((self.redact, self.outside)),
        };
        if colored {
            let closed = kind.map_or(
                self.tool == Tool::Shapes && self.shape_tool != ShapeTool::Line,
                |k| matches!(k, Kind::Rectangle(..) | Kind::Circle(..)),
            );
            if closed || self.styling_text() {
                let (ink, fill) = if closed { ("Stroke", "Fill") } else { ("Text", "Background") };
                items.push(div().flex()
                    .child(self.text_button(Control::Segment(0), Action::EditFill(false), ink, None, !self.editing_fill, cx))
                    .child(self.text_button(Control::Segment(1), Action::EditFill(true), fill, None, self.editing_fill, cx))
                    .into_any_element());
            } else {
                items.push(quiet("Color").into_any_element());
            }
            items.push(self.swatches(cx).into_any_element());
        }
        if sized {
            if colored {
                items.push(divider().into_any_element());
            }
            items.push(self.slider(0, Probe::Size, "Size", cx).into_any_element());
        }
        if let Some((style, outside)) = redact {
            let mut segments = div().flex().items_center().gap(px(2.));
            for (i, (s, icon, name)) in REDACT_STYLES.into_iter().enumerate() {
                segments = segments.child(self.text_button(Control::Segment(i), Action::Style(s), name, Some(icon), s == style, cx));
            }
            items.push(segments.into_any_element());
            items.push(self.text_button(Control::Segment(3), Action::Outside(!outside), "Outside", None, outside, cx).into_any_element());
            if style != RedactStyle::Black {
                items.push(divider().into_any_element());
                items.push(self.slider(0, Probe::Strength, "Strength", cx).into_any_element());
            }
            if selected.is_none() {
                let active = self.prompt.as_ref().is_some_and(ChoicePrompt::is_pii)
                    || self.pii.is_busy_for_user();
                let label = if self.pii.is_busy_for_user() { "Scanning…" } else { "Auto PII" };
                items.push(divider().into_any_element());
                items.push(
                    self.control(
                        Control::AutoPii,
                        Action::AutoPii,
                        Some(("Auto-redact PII".into(), Some("Ctrl+Shift+R".into()))),
                        cx,
                    )
                    .h(px(26.))
                    .px(px(8.))
                    .gap(px(6.))
                    .rounded(px(6.))
                    .text_color(rgb(if active { TEXT } else { SUBTLE }))
                    .when(active, |s| s.bg(rgb(RAISED)))
                    .when(!active, |s| s.hover(|s| s.bg(rgba(HOVER))))
                    .on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                        if *hovered {
                            this.arm_pii_prewarm_hover(window, cx);
                        } else {
                            this.cancel_pii_hover_debounce();
                        }
                    }))
                    .child(icon_svg("scan-text.svg", 14., if active { TEXT } else { SUBTLE }))
                    .child(label)
                    .into_any_element(),
                );
            }
        }
        if selected.is_some() {
            items.push(divider().into_any_element());
            for (i, (icon, action, tip, key)) in [
                ("forward.svg", Action::Forward, "Bring forward", "Ctrl+]"),
                ("backward.svg", Action::Backward, "Send backward", "Ctrl+["),
                ("copy.svg", Action::Duplicate, "Duplicate", "Ctrl+D"),
                ("delete.svg", Action::Delete, "Delete", "Del"),
            ]
            .into_iter()
            .enumerate()
            {
                items.push(
                    self.icon_button(Control::TrayAction(i), icon, action, (tip, Some(key)), true, cx)
                        .size(px(28.))
                        .into_any_element(),
                );
            }
        } else {
            match self.tool {
                Tool::Crop => {
                    let mut segments = div().flex().items_center().gap(px(2.));
                    for (i, (name, _)) in ASPECTS.into_iter().enumerate() {
                        segments = segments.child(self.text_button(Control::Segment(i), Action::Aspect(i), name, None, i == self.aspect, cx));
                    }
                    let crop = self.crop_rect();
                    items.push(segments.into_any_element());
                    items.push(divider().into_any_element());
                    items.push(
                        div()
                            .font_family(MONO_FONT)
                            .text_color(rgb(SUBTLE))
                            .child(format!("{} × {}", crop.w, crop.h))
                            .into_any_element(),
                    );
                    items.push(
                        self.text_button(Control::TrayAction(0), Action::CropDone, "Done", Some("tick.svg"), true, cx)
                            .into_any_element(),
                    );
                }
                Tool::Frame => {
                    let frame = self.model.doc().frame;
                    items.push(self.text_button(Control::TrayAction(0), Action::FrameOn, if frame.enabled { "On" } else { "Off" }, None, frame.enabled, cx).into_any_element());
                    let mut row = div().flex().items_center().gap(px(4.));
                    row = row.child(
                        self.control(Control::Swatch(0), Action::Background(Background::None), Some(("No background".into(), None)), cx)
                            .size(px(24.))
                            .rounded_full()
                            .hover(|s| s.bg(rgba(HOVER)))
                            .when(frame.background == Background::None, |s| s.border_color(rgb(TEXT)))
                            .child(icon_svg("transparency.svg", 16., SUBTLE)),
                    );
                    for (i, (name, base, blobs)) in PRESETS.into_iter().enumerate() {
                        let active = frame.background == Background::Preset(i);
                        row = row.child(
                            self.control(Control::Swatch(1 + i), Action::Background(Background::Preset(i)), Some((name.into(), None)), cx)
                                .size(px(24.))
                                .rounded_full()
                                .hover(|s| s.bg(rgba(HOVER)))
                                .when(active, |s| s.border_color(rgb(TEXT)))
                                .child(
                                    div().size(px(18.)).rounded_full().bg(linear_gradient(
                                        135.,
                                        linear_color_stop(rgb(blobs[0].4), 0.),
                                        linear_color_stop(rgb(blobs.get(1).map_or(base, |b| b.4)), 1.),
                                    )),
                                ),
                        );
                    }
                    let custom = matches!(frame.background, Background::Solid(_) | Background::Gradient(..));
                    row = row.child(
                        self.control(Control::Swatch(1 + PRESETS.len()), Action::Picker, Some(("Custom color".into(), None)), cx)
                            .size(px(24.))
                            .rounded_full()
                            .hover(|s| s.bg(rgba(HOVER)))
                            .when(custom, |s| s.border_color(rgb(TEXT)))
                            .child(div().size(px(18.)).rounded_full().bg(match frame.background {
                                Background::Gradient([a, b], angle) => linear_gradient(angle as f32, linear_color_stop(rgb(a), 0.), linear_color_stop(rgb(b), 1.)),
                                Background::Solid(_) => rgb(self.current_color()).into(),
                                _ => linear_gradient(135., linear_color_stop(rgb(0xff3b30), 0.), linear_color_stop(rgb(0x0a84ff), 1.)),
                            })),
                    );
                    items.push(row.into_any_element());
                    items.push(divider().into_any_element());
                    items.push(self.slider(0, Probe::Padding, "Padding", cx).into_any_element());
                    items.push(self.slider(1, Probe::Radius, "Radius", cx).into_any_element());
                    items.push(self.text_button(Control::TrayAction(1), Action::Shadow, "Shadow", None, frame.shadow, cx).into_any_element());
                }
                Tool::Select => items.push(quiet("Click a drawing to select it, then drag to move it").into_any_element()),
                Tool::Highlight => {
                    items.push(divider().into_any_element());
                    items.push(quiet("Drag across the image").into_any_element());
                }
                Tool::Redact => {}
                Tool::Text => {
                    items.push(divider().into_any_element());
                    items.push(quiet("Click to type").into_any_element());
                }
                Tool::Spotlight => items.push(quiet("Drag around the area to keep bright").into_any_element()),
                Tool::Step => {
                    items.push(divider().into_any_element());
                    items.push(quiet("Click to place the next number").into_any_element());
                }
                Tool::ColorPicker => {
                    let display = self
                        .hover_sample
                        .map(|(_, _, c)| c)
                        .or(self.picked_color)
                        .unwrap_or(self.color);
                    let [r, g, b] = render::rgb(display);
                    items.push(
                        div()
                            .size(px(18.))
                            .rounded_full()
                            .bg(rgb(display))
                            .border_1()
                            .border_color(rgba(0xfafafa26))
                            .into_any_element(),
                    );
                    items.push(
                        div()
                            .font_family(MONO_FONT)
                            .text_color(rgb(TEXT))
                            .child(crate::chrome::format_hex([r, g, b]))
                            .into_any_element(),
                    );
                    items.push(
                        div()
                            .font_family(MONO_FONT)
                            .text_color(rgb(QUIET))
                            .child(format!("rgb({r}, {g}, {b})"))
                            .into_any_element(),
                    );
                    items.push(divider().into_any_element());
                    if self.sampling_return.is_some() {
                        items.push(quiet("Click a pixel to pick its color").into_any_element());
                    } else {
                        items.push(
                            self.text_button(
                                Control::TrayAction(0),
                                Action::CopyColor(display),
                                "Copy hex",
                                Some("copy.svg"),
                                false,
                                cx,
                            )
                            .into_any_element(),
                        );
                        items.push(divider().into_any_element());
                        items.push(quiet("Click the image to pick and copy").into_any_element());
                    }
                }
                _ => {}
            }
        }
        for item in items {
            tray = tray.child(item);
        }
        tray
    }

}
