//! Stage viewport geometry, pointer dragging, probes, and canvas overlays.

use super::*;
use crate::ui::BURGUNDY;

fn diagonal(corner: usize) -> CursorStyle {
    if corner == 0 || corner == 2 {
        CursorStyle::ResizeUpLeftDownRight
    } else {
        CursorStyle::ResizeUpRightDownLeft
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum CropEdge {
    Vertical { fixed: Pt, height: f32, offset: f32 },
    Horizontal { fixed: Pt, width: f32, offset: f32 },
}

impl CropEdge {
    fn resize(self, p: Pt, ratio: Option<f32>) -> Rect {
        // Anchor the opposite midpoint. A locked aspect grows equally on either side.
        match self {
            Self::Vertical { fixed, height, offset } => {
                let x = p.x - offset;
                let h = ratio.map_or(height, |r| (x - fixed.x).abs() / r);
                Rect::spanning(pt(fixed.x, fixed.y - h / 2.), pt(x, fixed.y + h / 2.))
            }
            Self::Horizontal { fixed, width, offset } => {
                let y = p.y - offset;
                let w = ratio.map_or(width, |r| (y - fixed.y).abs() * r);
                Rect::spanning(pt(fixed.x - w / 2., fixed.y), pt(fixed.x + w / 2., y))
            }
        }
    }
}

fn crop_drag(crop: Rect, p: Pt, handle: f32) -> Drag {
    if !crop.contains(p, handle) {
        return Drag::CropCorner { fixed: p, offset: Pt::default(), cursor: CursorStyle::Crosshair };
    }
    let center = crop.center();
    // Keep a move target in the middle even on small crops.
    let opposite = |v: f32, lo: f32, hi: f32| {
        let reach = handle.min((hi - lo) / 3.);
        if v <= lo + reach { Some((hi, v - lo)) } else if v >= hi - reach { Some((lo, v - hi)) } else { None }
    };
    match (opposite(p.x, crop.x, crop.right()), opposite(p.y, crop.y, crop.bottom())) {
        (Some((x, dx)), Some((y, dy))) => {
            let cursor = if (x == crop.x) == (y == crop.y) {
                CursorStyle::ResizeUpLeftDownRight
            } else {
                CursorStyle::ResizeUpRightDownLeft
            };
            Drag::CropCorner { fixed: pt(x, y), offset: pt(dx, dy), cursor }
        }
        (Some((x, offset)), None) => Drag::CropEdge(CropEdge::Vertical { fixed: pt(x, center.y), height: crop.h, offset }),
        (None, Some((y, offset))) => Drag::CropEdge(CropEdge::Horizontal { fixed: pt(center.x, y), width: crop.w, offset }),
        (None, None) => Drag::CropMove(p - pt(crop.x, crop.y)),
    }
}

impl Drag {
    pub(super) fn cursor(self) -> Option<CursorStyle> {
        Some(match self {
            Drag::None | Drag::Sample => return None,
            Drag::Move(..) | Drag::CropMove(_) => CursorStyle::ClosedHand,
            Drag::Handle(_, _, _, _, cursor) | Drag::CropCorner { cursor, .. } => cursor,
            Drag::Slider(Probe::Shade) | Drag::Create(_) => CursorStyle::Crosshair,
            Drag::Slider(_) | Drag::CropEdge(CropEdge::Vertical { .. }) => CursorStyle::ResizeLeftRight,
            Drag::CropEdge(CropEdge::Horizontal { .. }) => CursorStyle::ResizeUpDown,
        })
    }
}

impl EditorView {
    /// Image placement on the stage and the zoom it uses.
    pub(super) fn layout(&self, viewport: gpui::Size<Pixels>, scale: f32) -> (Bounds<Pixels>, f32) {
        let (w, h) = (self.frame_size.0 as f32, self.frame_size.1 as f32);
        let top = HEADER + STAGE_TOP;
        let available_w = (f32::from(viewport.width) - 2. * STAGE_PAD).max(1.);
        let available_h = (f32::from(viewport.height) - top - STAGE_PAD).max(1.);
        // Fitting never enlarges past 100%: small captures stay crisp.
        let fit = (available_w / w).min(available_h / h).min(1. / scale);
        let zoom = self.zoom.unwrap_or(fit);
        let snap = |v: f32| (v * scale).round() / scale;
        let (dw, dh) = (snap(w * zoom).max(1. / scale), snap(h * zoom).max(1. / scale));
        let x = snap(STAGE_PAD + (available_w - dw) / 2. + f32::from(self.pan.x));
        let y = snap(top + (available_h - dh) / 2. + f32::from(self.pan.y));
        (Bounds::new(point(px(x), px(y)), size(px(dw), px(dh))), zoom)
    }

    /// View position to oriented image space, and back.
    pub(super) fn to_work(&self, bounds: Bounds<Pixels>, p: Point<Pixels>) -> Pt {
        let k = f32::from(bounds.size.width) / self.frame_size.0 as f32;
        let out = pt(
            f32::from(p.x - bounds.origin.x) / k,
            f32::from(p.y - bounds.origin.y) / k,
        );
        self.model.layout(self.tool == Tool::Crop).from_output(out)
    }

    pub(super) fn to_view(&self, bounds: Bounds<Pixels>, p: Pt) -> Point<Pixels> {
        let k = f32::from(bounds.size.width) / self.frame_size.0 as f32;
        let out = self.model.layout(self.tool == Tool::Crop).to_output(p);
        point(
            bounds.origin.x + px(out.x * k),
            bounds.origin.y + px(out.y * k),
        )
    }

    pub(super) fn view_scale(&self, bounds: Bounds<Pixels>) -> f32 {
        f32::from(bounds.size.width) / self.frame_size.0 as f32
    }

    pub(super) fn crop_rect(&self) -> Rect {
        let (w, h) = self.model.orient().size();
        self.model
            .doc()
            .crop
            .unwrap_or(Rect { x: 0., y: 0., w, h })
    }

    /// The crop corner `p` constrained by the aspect preset around the fixed corner.
    fn constrain(&self, fixed: Pt, p: Pt) -> Pt {
        let Some(ratio) = ASPECTS[self.aspect].1 else {
            return p;
        };
        let (mut dw, mut dh) = ((p.x - fixed.x).abs(), (p.y - fixed.y).abs());
        if dw / dh.max(1.) > ratio {
            dw = dh * ratio;
        } else {
            dh = dw / ratio;
        }
        pt(
            fixed.x + dw.copysign(p.x - fixed.x),
            fixed.y + dh.copysign(p.y - fixed.y),
        )
    }

    /// Largest crop of the preset's aspect, centered on the current crop.
    pub(super) fn apply_aspect(&mut self) {
        let Some(ratio) = ASPECTS[self.aspect].1 else {
            return;
        };
        let area = self.model.layout(true).visible;
        let (w, h) = (area.w, area.h);
        let (cw, ch) = if w / h > ratio { (h * ratio, h) } else { (w, w / ratio) };
        let center = self.crop_rect().center();
        let x = (center.x - cw / 2.).clamp(area.x, area.right() - cw);
        let y = (center.y - ch / 2.).clamp(area.y, area.bottom() - ch);
        self.model.set_crop(Rect { x, y, w: cw, h: ch });
        self.model.commit();
    }

    // ---- pointer ---------------------------------------------------------------------------

    /// Output pixel coordinates and RGB color under window `pos`, read directly from the
    /// rendered frame buffer. Returns `None` outside the image bounds.
    pub(super) fn sample_at(&self, pos: Point<Pixels>, bounds: Bounds<Pixels>) -> Option<((u32, u32), u32)> {
        let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if bw <= 0. || bh <= 0. {
            return None;
        }
        let (w, h) = self.frame_size;
        let fx = f32::from(pos.x - bounds.origin.x) / bw * w as f32;
        let fy = f32::from(pos.y - bounds.origin.y) / bh * h as f32;
        if fx < 0. || fy < 0. || fx >= w as f32 || fy >= h as f32 {
            return None;
        }
        let (x, y) = (fx as u32, fy as u32);
        let bytes = self.frame.as_ref()?.as_bytes(0)?;
        let [r, g, b] = pixel_rgb(bytes, w, h, x as i32, y as i32)?;
        Some(((x, y), u32::from_be_bytes([0, r, g, b])))
    }

    pub(super) fn hover_color(&mut self, pos: Point<Pixels>, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let next = (f32::from(pos.y) > HEADER)
            .then(|| self.sample_at(pos, bounds))
            .flatten()
            .map(|(xy, rgb)| (pos, xy, rgb));
        if next != self.hover_sample {
            self.hover_sample = next;
            cx.notify();
        }
    }

    fn handle_drag(&self, p: Pt, reach: f32) -> Option<Drag> {
        let index = self.selected?;
        let shape = self.selected_shape()?;
        if shape.rect().is_none() && !matches!(shape.kind, Kind::Arrow(..) | Kind::Line(..)) {
            return None;
        }
        let handles = self.model.oriented(index).handles();
        let h = handles.iter().position(|c| (c.x - p.x).abs() <= reach && (c.y - p.y).abs() <= reach)?;
        let fixed = handles[(h + handles.len() / 2) % handles.len()];
        let cursor = if handles.len() == 2 { CursorStyle::Crosshair } else { diagonal(h) };
        Some(Drag::Handle(index, h, fixed, handles[h], cursor))
    }

    pub(super) fn stage_cursor(&self, pos: Point<Pixels>, bounds: Bounds<Pixels>) -> CursorStyle {
        if f32::from(pos.y) <= HEADER || self.tool == Tool::Frame {
            return CursorStyle::Arrow;
        }
        if self.tool == Tool::ColorPicker {
            return if self.hover_sample.is_some_and(|(at, ..)| at == pos) { CursorStyle::None } else { CursorStyle::Crosshair };
        }
        let p = self.to_work(bounds, pos);
        let scale = self.view_scale(bounds);
        if self.tool == Tool::Crop {
            return match crop_drag(self.crop_rect(), p, HANDLE / scale) {
                Drag::CropMove(_) => CursorStyle::OpenHand,
                drag => drag.cursor().unwrap_or_default(),
            };
        }
        if let Some(handle) = self.handle_drag(p, HANDLE / scale) {
            return handle.cursor().unwrap_or_default();
        }
        match self.tool {
            Tool::Select => match self.model.hit(p, GRAB / scale) {
                Some(i) if self.typing_index() == Some(i) => CursorStyle::IBeam,
                Some(_) => CursorStyle::OpenHand,
                None => CursorStyle::Arrow,
            },
            Tool::Text => CursorStyle::IBeam,
            _ => CursorStyle::Crosshair,
        }
    }

    pub(super) fn press(&mut self, event: &MouseDownEvent, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.input();
        self.focus.focus(window);
        self.format_menu = false;
        self.picker = None;
        self.hex_select_all = false;
        if self.tool == Tool::ColorPicker {
            if let Some((xy, rgb)) = self.sample_at(event.position, bounds) {
                self.hover_sample = Some((event.position, xy, rgb));
                self.drag = Drag::Sample;
                cx.notify();
            }
            return;
        }
        self.cancel_pii_scan();
        let tolerance = GRAB / self.view_scale(bounds);
        let p = self.to_work(bounds, event.position);
        match self.tool {
            Tool::Crop => self.drag = crop_drag(self.crop_rect(), p, HANDLE / self.view_scale(bounds)),
            Tool::Frame => {}
            _ => {
                let typing = self.typing_index();
                if typing.is_some() && typing != self.model.hit(p, tolerance) {
                    self.finish_text(window);
                }
                // A selected shape's handles win over drawing.
                if let Some(drag) = self.handle_drag(p, HANDLE / self.view_scale(bounds)) {
                    self.drag = drag;
                    cx.notify();
                    return;
                }
                let hit = self.model.hit(p, tolerance);
                let is_text = |i: usize| matches!(self.model.doc().shapes[i].kind, Kind::Text(..));
                match (self.tool, hit) {
                    (Tool::Select, Some(i)) => {
                        self.editing_fill = false;
                        self.selected = Some(i);
                        if event.click_count == 2 && is_text(i) {
                            self.begin_typing(i, window);
                        } else if self.typing_index() != Some(i) {
                            self.drag = Drag::Move(i, p);
                        }
                    }
                    (Tool::Select, None) => self.selected = None,
                    (Tool::Text, Some(i)) if is_text(i) => {
                        self.selected = Some(i);
                        if self.typing_index() != Some(i) {
                            self.begin_typing(i, window);
                        } else {
                            self.commit_composition(window);
                            let shape = self.model.oriented(i);
                            if let Kind::Text(at, text, _) = &shape.kind {
                                let caret = render::text_index_at(
                                    text,
                                    p.x - at.x,
                                    p.y - at.y,
                                    shape.font_size(),
                                );
                                if let Some(edit) = &mut self.typing {
                                    edit.selected = caret..caret;
                                }
                            }
                        }
                    }
                    (Tool::Text, _) => {
                        // Text sits with its first line centered on the click.
                        let font = self.size * crate::edit::TEXT_SIZE_FACTOR;
                        let orient = self.model.orient();
                        let shape = self.new_shape(pt(p.x, p.y - font * 0.625)).map(|q| orient.inv(q));
                        let shapes = &mut self.model.edit().shapes;
                        shapes.push(shape);
                        let index = shapes.len() - 1;
                        self.typing = Some(TextEdit::at_end(index, ""));
                        self.selected = Some(index);
                    }
                    _ => {
                        let orient = self.model.orient();
                        let shape = self.new_shape(p).map(|q| orient.inv(q));
                        self.model.edit().shapes.push(shape);
                        self.selected = None;
                        self.drag = Drag::Create(p);
                    }
                }
            }
        }
        if self.typing.is_some() {
            window.invalidate_character_coordinates();
        }
        self.changed(window, cx);
    }

    pub(super) fn drag_to(&mut self, position: Point<Pixels>, shift: bool, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.to_work(bounds, position);
        if !matches!(self.drag, Drag::None) {
            self.input();
        }
        match self.drag {
            Drag::None => return,
            Drag::Slider(probe) => {
                let values = |view: &Self| (view.model.doc().frame, view.size, view.strength, view.color, view.highlight, view.current_fill());
                let before = values(self);
                self.slide(probe, position, false);
                if values(self) != before {
                    self.preview_slider(window, cx);
                } else {
                    cx.notify();
                }
                return;
            }
            Drag::Sample => {
                if let Some((xy, rgb)) = self.sample_at(position, bounds) {
                    self.hover_sample = Some((position, xy, rgb));
                }
                cx.notify();
                return;
            }
            Drag::Create(start) => {
                let index = self.model.doc().shapes.len() - 1;
                let mut shape = self.model.oriented(index);
                match &mut shape.kind {
                    Kind::Pen(points) => {
                        if points.last() != Some(&p) {
                            points.push(p);
                        }
                    }
                    Kind::Arrow(_, to) | Kind::Line(_, to) => *to = p,
                    Kind::Circle(r, _) => *r = Rect::square(start, p),
                    Kind::Rectangle(r, _) if shift => *r = Rect::square(start, p),
                    Kind::Rectangle(r, _)
                    | Kind::Highlight(r)
                    | Kind::Redact(r, ..)
                    | Kind::Spotlight(r) => *r = Rect::spanning(start, p),
                    Kind::Text(..) | Kind::Step(..) | Kind::Image(..) => {}
                }
                self.model.set_oriented(index, &shape);
            }
            Drag::Move(index, last) => {
                let delta = p - last;
                let shape = self.model.oriented(index).map(|q| q + delta);
                self.model.set_oriented(index, &shape);
                self.drag = Drag::Move(index, p);
            }
            Drag::Handle(index, handle, fixed, from, _) => {
                let mut shape = self.model.oriented(index);
                shape.drag_handle(handle, fixed, from, p, self.model.orient());
                self.model.set_oriented(index, &shape);
            }
            Drag::CropEdge(edge) => self.model.set_crop(edge.resize(p, ASPECTS[self.aspect].1)),
            Drag::CropCorner { fixed, offset, .. } => {
                let corner = self.constrain(fixed, p - offset);
                self.model.set_crop(Rect::spanning(fixed, corner));
            }
            Drag::CropMove(offset) => {
                let crop = self.crop_rect();
                let area = self.model.layout(true).visible;
                let origin = p - offset;
                self.model.set_crop(Rect {
                    x: origin.x.clamp(area.x + 1. - crop.w, area.right() - 1.),
                    y: origin.y.clamp(area.y + 1. - crop.h, area.bottom() - 1.),
                    ..crop
                });
            }
        }
        if matches!(self.drag, Drag::CropEdge(_) | Drag::CropCorner { .. } | Drag::CropMove(_)) {
            // Only the overlay changes until the crop is committed.
            cx.notify();
        } else {
            self.changed(window, cx);
        }
    }

    pub(super) fn release(&mut self, position: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::None => return,
            Drag::Create(_) => {
                let index = self.model.doc().shapes.len() - 1;
                if self.model.doc().shapes[index].is_visible() {
                    self.selected = Some(index);
                } else {
                    self.model.edit().shapes.pop();
                }
                self.model.commit();
            }
            Drag::Slider(probe) => {
                if let Some(position) = position {
                    self.slide(probe, position, false);
                }
                if self.typing.is_none() {
                    self.model.commit();
                } else {
                    self.focus.focus(window);
                    window.invalidate_character_coordinates();
                }
                self.store_prefs();
                if self.selected.is_none() && self.tool != Tool::Frame {
                    cx.notify();
                    return;
                }
            }
            Drag::Sample => {
                if let Some((_, _, color)) = self.hover_sample {
                    if let Some(return_tool) = self.sampling_return.take() {
                        self.tool = return_tool;
                        self.hover_sample = None;
                        self.pick(color, true);
                        self.store_prefs();
                        self.changed(window, cx);
                    } else {
                        self.picked_color = Some(color);
                        self.color = color;
                        self.copy_hex(color, cx);
                        self.store_prefs();
                        cx.notify();
                    }
                }
                return;
            }
            Drag::Move(index, _) | Drag::Handle(index, ..) => {
                self.model.commit_placement(index);
            }
            _ => self.model.commit(),
        }
        self.changed(window, cx);
    }

    // ---- sliders and picker ------------------------------------------------------------------

    /// Slider position 0..1 and its label.
    pub(super) fn probe_value(&self, probe: Probe) -> (f32, String) {
        let frame = self.model.doc().frame;
        let size = self.selected_shape().map_or(self.size, |s| s.size);
        let text = self.styling_text();
        match probe {
            Probe::Size => (
                (size - 1.) / 23.,
                if text {
                    format!("{} px", (size * crate::edit::TEXT_SIZE_FACTOR).round())
                } else {
                    format!("{size} px")
                },
            ),
            Probe::Strength => {
                let strength = match self.selected_shape().map(|s| &s.kind) {
                    Some(Kind::Redact(_, _, strength, _)) => *strength,
                    _ => self.strength,
                };
                (strength, format!("{}%", (strength * 100.).round()))
            }
            Probe::Padding => (frame.padding / self.max_padding(), format!("{}", frame.padding)),
            Probe::Radius => (frame.radius / 120., format!("{}", frame.radius)),
            Probe::Hue | Probe::Shade => (0., String::new()),
        }
    }

    pub(super) fn max_padding(&self) -> f32 {
        let (w, h) = self.model.orient().size();
        (w.max(h) * 0.25).clamp(64., 400.).round()
    }

    pub(super) fn set_probe(&mut self, probe: Probe, t: f32) {
        let t = t.clamp(0., 1.);
        match probe {
            Probe::Size => {
                let size = (1. + t * 23.).round();
                self.size = size;
                if let Some(index) = self.selected {
                    self.model.edit().shapes[index].size = size;
                }
            }
            Probe::Strength => {
                let strength = (t * 20.).round() / 20.;
                self.strength = strength;
                if let Some(index) = self.selected
                    && let Kind::Redact(_, _, s, _) = &mut self.model.edit().shapes[index].kind
                {
                    *s = strength;
                }
            }
            Probe::Padding => self.model.edit().frame.padding = (t * self.max_padding()).round(),
            Probe::Radius => self.model.edit().frame.radius = (t * 120.).round(),
            Probe::Hue | Probe::Shade => {}
        }
    }

    /// Moves a slider or the color picker to the pointer. `start` begins the gesture.
    pub(super) fn slide(&mut self, probe: Probe, position: Point<Pixels>, start: bool) {
        let b = self.probes[probe as usize].get();
        let tx = (f32::from(position.x - b.origin.x) / f32::from(b.size.width)).clamp(0., 1.);
        let ty = (f32::from(position.y - b.origin.y) / f32::from(b.size.height)).clamp(0., 1.);
        if start {
            self.drag = Drag::Slider(probe);
        }
        match probe {
            Probe::Hue | Probe::Shade => {
                let (h, s, v) = self.picker.unwrap_or((0., 1., 1.));
                let hsv = if probe == Probe::Hue { (tx, s, v) } else { (h, tx, 1. - ty) };
                let color = hsv_to_rgb(hsv);
                self.picker = Some(hsv);
                self.hex_input = crate::chrome::format_hex(render::rgb(color));
                self.hex_select_all = false;
                self.pick(color, false);
            }
            _ => self.set_probe(probe, tx),
        }
    }

    pub(super) fn set_fill(&mut self, fill: Option<u32>, commit: bool) {
        if self.styling_text() {
            self.text_background = fill;
        } else {
            self.fill = fill;
        }
        if let Some(index) = self.selected {
            match &mut self.model.edit().shapes[index].kind {
                Kind::Rectangle(_, value) | Kind::Circle(_, value) | Kind::Text(_, _, value) => *value = fill,
                _ => unreachable!(),
            }
            if commit && self.typing.is_none() {
                self.model.commit();
            }
        }
    }

    /// Keep a picker drag live until release so it produces a single undo step.
    pub(super) fn pick(&mut self, color: u32, commit: bool) {
        if self.editing_fill {
            return self.set_fill(Some(color), commit);
        }
        if self.tool == Tool::Frame {
            let frame = &mut self.model.edit().frame;
            frame.enabled = true;
            match &mut frame.background {
                Background::Gradient(colors, _) => colors[self.gradient_stop] = color,
                _ => frame.background = Background::Solid(render::rgb(color)),
            }
            if commit {
                self.model.commit();
            }
            return;
        }
        let highlight = self.tool == Tool::Highlight
            || self
                .selected_shape()
                .is_some_and(|s| matches!(s.kind, Kind::Highlight(_)));
        if highlight {
            self.highlight = color;
        } else {
            self.color = color;
        }
        if let Some(index) = self.selected {
            self.model.edit().shapes[index].color = render::rgb(color);
            if commit && self.typing.is_none() {
                self.model.commit();
            }
        }
    }

    // ---- actions -------------------------------------------------------------------------------

    /// Selection outline and handles, crop frame, and the text caret, drawn over the image.
    pub(super) fn overlays(&self, bounds: Bounds<Pixels>, show_picker: bool) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let k = self.view_scale(bounds);
        let rect_view = |r: Rect| {
            let a = self.to_view(bounds, pt(r.x, r.y));
            let b = self.to_view(bounds, pt(r.right(), r.bottom()));
            Bounds::from_corners(a, b)
        };
        let handle = |c: Point<Pixels>| {
            div()
                .absolute()
                .left(c.x - px(HANDLE / 2.))
                .top(c.y - px(HANDLE / 2.))
                .size(px(HANDLE))
                .rounded(px(2.))
                .bg(rgb(TEXT))
                .border_1()
                .border_color(rgb(BURGUNDY))
                .into_any_element()
        };
        if self.tool == Tool::ColorPicker {
            if show_picker && let Some((pos, _, color)) = self.hover_sample {
                let [r, g, b] = crate::chrome::marker_on(render::rgb(color));
                out.push(crate::ui::icon_svg("eyedropper.svg", 24., u32::from_be_bytes([0, r, g, b]))
                    .absolute().left(pos.x - px(3.)).top(pos.y - px(21.)).into_any_element());
            }
            return out;
        }
        if self.tool == Tool::Crop {
            let crop = rect_view(self.crop_rect());
            let dim = rgba(0x171719b8);
            let whole = bounds.union(&crop);
            // Dim around the crop, then outline it with thirds.
            for b in [
                Bounds::from_corners(whole.origin, point(whole.right(), crop.top())),
                Bounds::from_corners(point(whole.left(), crop.bottom()), whole.bottom_right()),
                Bounds::from_corners(point(whole.left(), crop.top()), point(crop.left(), crop.bottom())),
                Bounds::from_corners(point(crop.right(), crop.top()), point(whole.right(), crop.bottom())),
            ] {
                out.push(boxed(b).bg(dim).into_any_element());
            }
            out.push(boxed(crop).border_1().border_color(rgb(TEXT)).into_any_element());
            for i in 1..3 {
                let f = i as f32 / 3.;
                out.push(boxed(Bounds::new(point(crop.left() + crop.size.width * f, crop.top()), size(px(1.), crop.size.height))).bg(rgba(0xfafafa40)).into_any_element());
                out.push(boxed(Bounds::new(point(crop.left(), crop.top() + crop.size.height * f), size(crop.size.width, px(1.)))).bg(rgba(0xfafafa40)).into_any_element());
            }
            let center = crop.center();
            for c in [
                crop.origin, crop.top_right(), crop.bottom_right(), crop.bottom_left(),
                point(center.x, crop.top()), point(center.x, crop.bottom()),
                point(crop.left(), center.y), point(crop.right(), center.y),
            ] {
                out.push(handle(c));
            }
            return out;
        }
        if let Some(index) = self.selected
            && index < self.model.doc().shapes.len()
        {
            let shape = self.model.oriented(index);
            let b = rect_view(shape.bounds());
            out.push(
                boxed(Bounds::from_corners(b.origin - point(px(3.), px(3.)), b.bottom_right() + point(px(3.), px(3.))))
                    .border_1()
                    .border_color(rgba(0xe07a95cc))
                    .rounded(px(3.))
                    .into_any_element(),
            );
            let typing_edit = self.typing.as_ref().filter(|edit| edit.index == index);
            if typing_edit.is_none() {
                for c in shape.handles() {
                    out.push(handle(self.to_view(bounds, c)));
                }
            }
            if let Some(edit) = typing_edit
                && let Kind::Text(at, text, _) = &shape.kind
            {
                let text_color = u32::from_be_bytes([0, shape.color[0], shape.color[1], shape.color[2]]);
                if let Some(marked) = &edit.marked {
                    for seg in render::text_range_rects(text, marked.clone(), shape.font_size()) {
                        let a = self.to_view(bounds, pt(at.x + seg.x, at.y + seg.y));
                        let b = self.to_view(bounds, pt(at.x + seg.right(), at.y + seg.bottom()));
                        let underline_y = b.y - px(2. * k.max(0.5)).min(px(3.));
                        out.push(
                            div()
                                .absolute()
                                .left(a.x)
                                .top(underline_y)
                                .w((b.x - a.x).max(px(1.)))
                                .h(px(1.5))
                                .bg(rgb(text_color))
                                .opacity(0.65)
                                .into_any_element(),
                        );
                    }
                    // Highlight the active IME conversion clause when the OS selects a sub-range.
                    if edit.selected.start < edit.selected.end {
                        let clause_start = edit.selected.start.max(marked.start);
                        let clause_end = edit.selected.end.min(marked.end);
                        if clause_start < clause_end {
                            for seg in render::text_range_rects(
                                text,
                                clause_start..clause_end,
                                shape.font_size(),
                            ) {
                                let a = self.to_view(bounds, pt(at.x + seg.x, at.y + seg.y));
                                let b = self.to_view(bounds, pt(at.x + seg.right(), at.y + seg.bottom()));
                                let underline_y = b.y - px(2.5 * k.max(0.5)).min(px(3.5));
                                out.push(
                                    div()
                                        .absolute()
                                        .left(a.x)
                                        .top(underline_y)
                                        .w((b.x - a.x).max(px(1.)))
                                        .h(px(2.5))
                                        .bg(rgb(text_color))
                                        .into_any_element(),
                                );
                            }
                        }
                    }
                }
                let (cx_, cy) = render::text_offset(text, edit.selected.end, shape.font_size());
                let top = self.to_view(bounds, pt(at.x + cx_, at.y + cy));
                out.push(
                    div()
                        .absolute()
                        .left(top.x + px(1.))
                        .top(top.y)
                        .w(px(2.))
                        .h(px(shape.font_size() * render::LINE_HEIGHT * k))
                        .bg(rgb(ACCENT))
                        .into_any_element(),
                );
            }
        }
        out
    }

    /// Floating zoomed pixel loupe next to the pointer while the Color picker tool is active.
    pub(super) fn loupe_overlay(&self, viewport: gpui::Size<Pixels>) -> Option<AnyElement> {
        if self.tool != Tool::ColorPicker {
            return None;
        }
        let (pos, (cx, cy), color) = self.hover_sample?;
        let frame = self.frame.clone()?;
        let (w, h) = self.frame_size;
        const SPAN: i32 = 11;
        const CELL: f32 = 10.;
        let side = SPAN as f32 * CELL;
        let pill_h = 26.;
        let gap = 18.;
        let total_h = side + 4. + pill_h;
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);
        let px_x = f32::from(pos.x);
        let px_y = f32::from(pos.y);
        let x = if px_x + gap + side + 8. <= vw {
            px_x + gap
        } else {
            (px_x - gap - side).max(8.)
        };
        let y = if px_y + gap + total_h + 8. <= vh {
            px_y + gap
        } else {
            (px_y - gap - total_h).max(HEADER + 8.)
        };
        let marker = crate::chrome::marker_on(render::rgb(color));
        let marker_u32 = u32::from_be_bytes([0, marker[0], marker[1], marker[2]]);
        let grid = canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, _, window, _| {
                let Some(bytes) = frame.as_bytes(0) else { return };
                window.paint_layer(bounds.dilate(px(1.)), |window| {
                    for row in 0..SPAN {
                        for col in 0..SPAN {
                            let sx = cx as i32 + col - SPAN / 2;
                            let sy = cy as i32 + row - SPAN / 2;
                            let cell_rgb = pixel_rgb(bytes, w, h, sx, sy)
                                .map(|[r, g, b]| u32::from_be_bytes([0, r, g, b]))
                                .unwrap_or(BG);
                            let cell = Bounds::new(
                                point(
                                    bounds.origin.x + px(col as f32 * CELL),
                                    bounds.origin.y + px(row as f32 * CELL),
                                ),
                                size(px(CELL), px(CELL)),
                            );
                            window.paint_quad(fill(cell, rgb(cell_rgb)));
                        }
                    }
                    let center = Bounds::new(
                        point(
                            bounds.origin.x + px((SPAN / 2) as f32 * CELL),
                            bounds.origin.y + px((SPAN / 2) as f32 * CELL),
                        ),
                        size(px(CELL), px(CELL)),
                    );
                    window.paint_quad(
                        gpui::outline(center, rgb(marker_u32), gpui::BorderStyle::Solid)
                            .border_widths(px(1.5)),
                    );
                });
            },
        )
        .size(px(side));

        let hex = crate::chrome::format_hex(render::rgb(color));
        Some(
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .size(px(side + 4.))
                        .p(px(1.))
                        .bg(rgb(0x202023))
                        .border_1()
                        .border_color(rgb(ACCENT))
                        .rounded(px(4.))
                        .shadow(vec![BoxShadow {
                            color: Hsla::black().opacity(0.4),
                            offset: point(px(0.), px(4.)),
                            blur_radius: px(12.),
                            spread_radius: px(0.),
                        }])
                        .child(grid),
                )
                .child(
                    crate::ui::panel()
                        .w(px(side + 4.))
                        .h(px(pill_h))
                        .px(px(8.))
                        .gap(px(6.))
                        .rounded(px(7.))
                        .child(
                            div()
                                .size(px(12.))
                                .flex_none()
                                .rounded(px(3.))
                                .bg(rgb(color))
                                .border_1()
                                .border_color(rgba(0xfafafa33)),
                        )
                        .child(
                            div()
                                .font_family(crate::ui::MONO_FONT)
                                .text_size(px(12.))
                                .text_color(rgb(TEXT))
                                .child(hex),
                        ),
                )
                .into_any_element(),
        )
    }

}

/// Horizontal position of the OCR popup, aligned with the OCR button's left edge and clamped
/// inside the viewport so it never clips on narrow windows.
pub(super) fn ocr_panel_left(viewport_width: f32, right_inset: Option<f32>, panel_width: f32) -> f32 {
    let fallback_inset = if cfg!(windows) { 502. } else { 380. };
    let anchor = viewport_width - right_inset.unwrap_or(fallback_inset);
    let max_left = (viewport_width - panel_width - OCR_PANEL_MARGIN).max(OCR_PANEL_MARGIN);
    anchor.clamp(OCR_PANEL_MARGIN, max_left)
}

/// Reads the RGB pixel at `(x, y)` from a straight-BGRA frame buffer of `w` x `h`,
/// compositing semi-transparent pixels over the editor stage background `BG`.
pub(super) fn pixel_rgb(bytes: &[u8], w: u32, h: u32, x: i32, y: i32) -> Option<[u8; 3]> {
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
        return None;
    }
    let i = ((y as u32 * w + x as u32) * 4) as usize;
    let [b, g, r, a] = *bytes.get(i..i + 4)?.first_chunk::<4>()?;
    if a == 255 {
        return Some([r, g, b]);
    }
    let [_, br, bg, bb] = BG.to_be_bytes();
    let mix = |fg: u8, bg: u8| -> u8 {
        ((u16::from(fg) * u16::from(a) + u16::from(bg) * (255 - u16::from(a)) + 127) / 255) as u8
    };
    Some([mix(r, br), mix(g, bg), mix(b, bb)])
}

fn boxed(b: Bounds<Pixels>) -> gpui::Div {
    div().absolute().left(b.left()).top(b.top()).w(b.size.width).h(b.size.height)
}

pub(super) fn is_light(color: u32) -> bool {
    let [_, r, g, b] = color.to_be_bytes();
    (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000 > 160
}

pub(super) fn hsv_to_rgb((h, s, v): (f32, f32, f32)) -> u32 {
    let i = (h * 6.).floor();
    let f = h * 6. - i;
    let (p, q, t) = (v * (1. - s), v * (1. - f * s), v * (1. - (1. - f) * s));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let byte = |c: f32| (c * 255.).round() as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

pub(super) fn rgb_to_hsv(color: u32) -> (f32, f32, f32) {
    let [_, r, g, b] = color.to_be_bytes().map(|c| c as f32 / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0. {
        0.
    } else if max == r {
        ((g - b) / d).rem_euclid(6.) / 6.
    } else if max == g {
        ((b - r) / d + 2.) / 6.
    } else {
        ((r - g) / d + 4.) / 6.
    };
    (h, if max == 0. { 0. } else { d / max }, max)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_targets_match_their_cursors_and_fixed_edges() {
        let crop = Rect::spanning(pt(10., 20.), pt(110., 80.));
        for (i, corner) in crop.corners().into_iter().enumerate() {
            let drag = crop_drag(crop, corner, 9.);
            assert_eq!(drag.cursor(), Some(diagonal(i)));
            assert!(matches!(drag, Drag::CropCorner { fixed, .. } if fixed == crop.corners()[(i + 2) % 4]));
        }
        for (p, end, expected) in [
            (pt(10., 50.), pt(-20., 60.), Rect::spanning(pt(-20., 20.), pt(110., 80.))),
            (pt(110., 50.), pt(140., 70.), Rect::spanning(pt(10., 20.), pt(140., 80.))),
            (pt(60., 20.), pt(70., 30.), Rect::spanning(pt(10., 30.), pt(110., 80.))),
            (pt(60., 80.), pt(90., 100.), Rect::spanning(pt(10., 20.), pt(110., 100.))),
        ] {
            let drag = crop_drag(crop, p, 9.);
            let Drag::CropEdge(edge) = drag else { panic!("missed midpoint") };
            assert_eq!(edge.resize(end, None), expected);
            let cursor = if p.x == 60. { CursorStyle::ResizeUpDown } else { CursorStyle::ResizeLeftRight };
            assert_eq!(drag.cursor(), Some(cursor));
        }
        assert!(matches!(crop_drag(crop, pt(60., 50.), 9.), Drag::CropMove(_)));
        assert_eq!(crop_drag(crop, pt(200., 50.), 9.).cursor(), Some(CursorStyle::Crosshair));
    }

    #[test]
    fn locked_edges_keep_the_opposite_midpoint_fixed() {
        let crop = Rect::spanning(pt(0., 0.), pt(100., 100.));
        let Drag::CropEdge(right) = crop_drag(crop, pt(94., 50.), 9.) else { panic!() };
        assert_eq!(right.resize(pt(94., 75.), None), crop);
        assert_eq!(right.resize(pt(154., 34.), Some(2.)), Rect::spanning(pt(0., 10.), pt(160., 90.)));
        let Drag::CropEdge(top) = crop_drag(crop, pt(50., 0.), 9.) else { panic!() };
        assert_eq!(top.resize(pt(12., -20.), Some(1.)), Rect::spanning(pt(-10., -20.), pt(110., 100.)));
    }
}
