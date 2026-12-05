//! Stage viewport geometry, pointer dragging, probes, and canvas overlays.

use super::*;
use crate::ui::BURGUNDY;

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
        let (w, h) = self.model.orient().size();
        let p = pt(p.x.clamp(0., w), p.y.clamp(0., h));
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
        let (w, h) = self.model.orient().size();
        let (cw, ch) = if w / h > ratio { (h * ratio, h) } else { (w, w / ratio) };
        let current = self.crop_rect();
        let center = pt(current.x + current.w / 2., current.y + current.h / 2.);
        let x = (center.x - cw / 2.).clamp(0., w - cw);
        let y = (center.y - ch / 2.).clamp(0., h - ch);
        self.model.set_crop(Rect { x, y, w: cw, h: ch });
        self.model.commit();
    }

    // ---- pointer ---------------------------------------------------------------------------

    pub(super) fn press(&mut self, event: &MouseDownEvent, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.input();
        self.focus.focus(window);
        self.format_menu = false;
        self.picker = None;
        let tolerance = GRAB / self.view_scale(bounds);
        let p = self.to_work(bounds, event.position);
        match self.tool {
            Tool::Crop => {
                let crop = self.crop_rect();
                let handle = HANDLE / self.view_scale(bounds);
                if let Some(i) = crop.corners().iter().position(|c| {
                    (c.x - p.x).abs() <= handle && (c.y - p.y).abs() <= handle
                }) {
                    self.drag = Drag::CropCorner(crop.corners()[(i + 2) % 4]);
                } else if crop.contains(p, 0.) {
                    self.drag = Drag::CropMove(p - pt(crop.x, crop.y));
                } else {
                    self.drag = Drag::CropCorner(p);
                }
            }
            Tool::Frame => {}
            _ => {
                let typing = self.typing;
                if typing.is_some() && typing != self.model.hit(p, tolerance) {
                    self.finish_text();
                }
                // A selected shape's handles win over drawing.
                if let Some(index) = self.selected {
                    let handle = HANDLE / self.view_scale(bounds);
                    let handles = self.model.oriented(index).handles();
                    if let Some(h) = handles.iter().position(|c| {
                        (c.x - p.x).abs() <= handle && (c.y - p.y).abs() <= handle
                    }) {
                        // Once a box corner crosses the opposite corner, its index changes.
                        let fixed = handles[(h + handles.len() / 2) % handles.len()];
                        self.drag = Drag::Handle(index, h, fixed);
                        return;
                    }
                }
                let hit = self.model.hit(p, tolerance);
                let is_text = |i: usize| matches!(self.model.doc().shapes[i].kind, Kind::Text(..));
                match (self.tool, hit) {
                    (Tool::Select, Some(i)) => {
                        self.selected = Some(i);
                        if event.click_count == 2 && is_text(i) {
                            self.typing = Some(i);
                            self.model.edit();
                        } else if self.typing != Some(i) {
                            self.drag = Drag::Move(i, p);
                        }
                    }
                    (Tool::Select, None) => self.selected = None,
                    (Tool::Text, Some(i)) if is_text(i) => {
                        self.selected = Some(i);
                        if self.typing != Some(i) {
                            self.typing = Some(i);
                            self.model.edit();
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
                        self.typing = Some(index);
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
        self.changed(window, cx);
    }

    pub(super) fn drag_to(&mut self, position: Point<Pixels>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.to_work(bounds, position);
        if !matches!(self.drag, Drag::None) {
            self.input();
        }
        match self.drag {
            Drag::None => return,
            Drag::Slider(probe) => {
                self.slide(probe, position, false);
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
                    Kind::Arrow(_, to) => *to = p,
                    Kind::Rectangle(r)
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
            Drag::Handle(index, handle, fixed) => {
                let mut shape = self.model.oriented(index);
                shape.drag_handle(handle, fixed, p, self.model.orient().size());
                self.model.set_oriented(index, &shape);
            }
            Drag::CropCorner(fixed) => {
                let corner = self.constrain(fixed, p);
                self.model.set_crop(Rect::spanning(fixed, corner));
            }
            Drag::CropMove(offset) => {
                let crop = self.crop_rect();
                let (w, h) = self.model.orient().size();
                let origin = p - offset;
                self.model.set_crop(Rect {
                    x: origin.x.clamp(0., w - crop.w),
                    y: origin.y.clamp(0., h - crop.h),
                    ..crop
                });
            }
        }
        self.changed(window, cx);
    }

    pub(super) fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::None => {}
            Drag::Create(_) => {
                let index = self.model.doc().shapes.len() - 1;
                if self.model.doc().shapes[index].is_visible() {
                    self.selected = Some(index);
                } else {
                    self.model.edit().shapes.pop();
                }
                self.model.commit();
            }
            Drag::Slider(_) => {
                self.model.commit();
                self.store_prefs();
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
        let text = self
            .selected_shape()
            .is_some_and(|s| matches!(s.kind, Kind::Text(..)))
            || (self.selected.is_none() && self.tool == Tool::Text);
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
                    Some(Kind::Redact(_, _, strength)) => *strength,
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
                    && let Kind::Redact(_, _, s) = &mut self.model.edit().shapes[index].kind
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
                self.picker = Some(hsv);
                self.pick(hsv_to_rgb(hsv), false);
            }
            _ => self.set_probe(probe, tx),
        }
    }

    /// Sets the drawing color, and the selected shape's color while `commit` is false keeps the
    /// change live for a picker drag.
    pub(super) fn pick(&mut self, color: u32, commit: bool) {
        if self.tool == Tool::Frame {
            self.model.edit().frame.background = Background::Solid(render::rgb(color));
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
    pub(super) fn overlays(&self, bounds: Bounds<Pixels>) -> Vec<AnyElement> {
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
        if self.tool == Tool::Crop {
            let crop = rect_view(self.crop_rect());
            let dim = rgba(0x171719b8);
            let whole = bounds;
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
            for c in [crop.origin, crop.top_right(), crop.bottom_right(), crop.bottom_left()] {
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
            if self.typing != Some(index) {
                for c in shape.handles() {
                    out.push(handle(self.to_view(bounds, c)));
                }
            }
            if self.typing == Some(index)
                && let Kind::Text(at, text) = &shape.kind
            {
                let (cx_, cy) = render::text_caret(text, shape.font_size());
                let top = self.to_view(bounds, pt(at.x + cx_, at.y + cy));
                out.push(
                    div()
                        .absolute()
                        .left(top.x + px(1.))
                        .top(top.y)
                        .w(px(2.))
                        .h(px(shape.font_size() * 1.25 * k))
                        .bg(rgb(ACCENT))
                        .into_any_element(),
                );
            }
        }
        out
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

