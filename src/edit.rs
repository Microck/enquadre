//! The editable screenshot document: shapes kept as objects (so they can be selected, moved,
//! restyled and reordered), orientation, crop and frame, plus snapshot undo history.
//!
//! Coordinate spaces, all in image pixels:
//! - source: the captured bitmap. Shapes are stored here, so rotating or flipping keeps them on
//!   the content they mark.
//! - oriented: the source after flip then rotation. Crops live here, and every edit and hit test
//!   happens here, on shapes mapped with [`Orient::fwd`].
//! - output: the cropped oriented image, offset by the frame padding when the frame is on.
//!
//! The model follows edit.here's image document (MIT, Copyright (c) 2026 OpenCore): whole
//! document snapshots in history, crop/rotation/flip/frame as document fields, text upright.

use crate::render;
use image::RgbaImage;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

pub const fn pt(x: f32, y: f32) -> Pt {
    Pt { x, y }
}

impl std::ops::Add for Pt {
    type Output = Pt;
    fn add(self, o: Pt) -> Pt {
        pt(self.x + o.x, self.y + o.y)
    }
}

impl std::ops::Sub for Pt {
    type Output = Pt;
    fn sub(self, o: Pt) -> Pt {
        pt(self.x - o.x, self.y - o.y)
    }
}

/// Axis-aligned rectangle with non-negative size.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn spanning(a: Pt, b: Pt) -> Rect {
        Rect {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            w: (a.x - b.x).abs(),
            h: (a.y - b.y).abs(),
        }
    }

    pub fn square(fixed: Pt, pointer: Pt) -> Rect {
        let delta = pointer - fixed;
        let side = delta.x.abs().max(delta.y.abs());
        Rect::spanning(fixed, fixed + pt(side.copysign(delta.x), side.copysign(delta.y)))
    }

    pub fn center(&self) -> Pt {
        pt(self.x + self.w / 2., self.y + self.h / 2.)
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// Top-left, top-right, bottom-right, bottom-left.
    pub fn corners(&self) -> [Pt; 4] {
        [
            pt(self.x, self.y),
            pt(self.right(), self.y),
            pt(self.right(), self.bottom()),
            pt(self.x, self.bottom()),
        ]
    }

    pub fn contains(&self, p: Pt, pad: f32) -> bool {
        p.x >= self.x - pad
            && p.x <= self.right() + pad
            && p.y >= self.y - pad
            && p.y <= self.bottom() + pad
    }

    pub fn offset(self, d: Pt) -> Rect {
        Rect {
            x: self.x + d.x,
            y: self.y + d.y,
            ..self
        }
    }

    pub fn union(self, o: Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect {
            x,
            y,
            w: self.right().max(o.right()) - x,
            h: self.bottom().max(o.bottom()) - y,
        }
    }

    /// Whole-pixel rect clamped to `width` x `height`: (x0, y0, x1, y1).
    pub fn pixels(&self, width: u32, height: u32) -> (u32, u32, u32, u32) {
        let clamp = |v: f32, max: u32| v.round().clamp(0., max as f32) as u32;
        (
            clamp(self.x, width),
            clamp(self.y, height),
            clamp(self.right(), width),
            clamp(self.bottom(), height),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RedactStyle {
    Pixelate,
    Blur,
    Black,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Pen(Vec<Pt>),
    Arrow(Pt, Pt),
    Line(Pt, Pt),
    /// An outline with an optional solid RGB fill.
    Rectangle(Rect, Option<u32>),
    Circle(Rect, Option<u32>),
    /// Translucent box that keeps text readable (the ShareX highlight).
    Highlight(Rect),
    /// Text with its top-left corner at the point. Text stays upright when the image rotates.
    Text(Pt, String, Option<u32>),
    /// Redaction box, style, strength (0..1), and whether to redact outside the box.
    Redact(Rect, RedactStyle, f32, bool),
    /// Dims everything outside the box.
    Spotlight(Rect),
    /// A numbered step marker: a filled disc with its number, centered on the point.
    Step(Pt, u32),
    /// A pasted or dropped picture stretched over the box. Its pixels are stored in source
    /// orientation, like the capture, so the layer turns and flips with the image.
    Image(Rect, Layer),
}

/// An image layer's pixels, shared by every undo step and duplicate that shows them. Two layers
/// are equal when they share the same pixels, which keeps [`Editor::commit`]'s comparison cheap.
#[derive(Clone)]
pub struct Layer(pub Arc<RgbaImage>);

impl PartialEq for Layer {
    fn eq(&self, other: &Layer) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for Layer {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Layer({}x{})", self.0.width(), self.0.height())
    }
}

/// Bound the scaled layer allocation even for very thin pictures.
pub const LAYER_MAX: f32 = 2.;

/// Keep the drop point and native pixels, subject to the same size limit as resizing.
fn layer_rect(size: (u32, u32), image: (f32, f32), center: Pt) -> Rect {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let scale = (LAYER_MAX * image.0 / w).min(LAYER_MAX * image.1 / h).min(1.);
    let (w, h) = ((w * scale).round().max(1.), (h * scale).round().max(1.));
    Rect { x: (center.x - w / 2.).round(), y: (center.y - h / 2.).round(), w, h }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub kind: Kind,
    /// A manual crop clips existing text and pictures until they are repositioned.
    pub crop_with_source: bool,
    pub color: [u8; 3],
    /// Stroke width in pixels. Text uses `size * TEXT_SIZE_FACTOR` as its font size.
    pub size: f32,
}

/// Text height relative to the stroke size, as in edit.here.
pub const TEXT_SIZE_FACTOR: f32 = 5.;

impl Shape {
    /// The same shape with every point passed through `f`. Rects map by two opposite corners,
    /// which is exact for the quarter turns and flips used here.
    pub fn map(&self, f: impl Fn(Pt) -> Pt) -> Shape {
        let rect = |r: &Rect| Rect::spanning(f(pt(r.x, r.y)), f(pt(r.right(), r.bottom())));
        let kind = match &self.kind {
            Kind::Pen(points) => Kind::Pen(points.iter().map(|&p| f(p)).collect()),
            Kind::Arrow(a, b) => Kind::Arrow(f(*a), f(*b)),
            Kind::Line(a, b) => Kind::Line(f(*a), f(*b)),
            Kind::Rectangle(r, fill) => Kind::Rectangle(rect(r), *fill),
            Kind::Circle(r, fill) => Kind::Circle(rect(r), *fill),
            Kind::Highlight(r) => Kind::Highlight(rect(r)),
            Kind::Text(at, text, bg) => Kind::Text(f(*at), text.clone(), *bg),
            Kind::Redact(r, style, strength, outside) => Kind::Redact(rect(r), *style, *strength, *outside),
            Kind::Spotlight(r) => Kind::Spotlight(rect(r)),
            Kind::Step(at, n) => Kind::Step(f(*at), *n),
            Kind::Image(r, layer) => Kind::Image(rect(r), layer.clone()),
        };
        Shape { kind, ..self.clone() }
    }

    pub fn font_size(&self) -> f32 {
        self.size * TEXT_SIZE_FACTOR
    }

    /// A step marker's radius: it grows with the stroke size so markers match the arrows.
    pub fn step_radius(&self, scale: f32) -> f32 {
        7. * scale + self.size * 2.
    }

    /// The box this shape resizes by: rect shapes and image layers. Arrows and lines resize by their ends.
    pub fn rect(&self) -> Option<Rect> {
        match &self.kind {
            Kind::Rectangle(r, _)
            | Kind::Circle(r, _)
            | Kind::Highlight(r)
            | Kind::Redact(r, ..)
            | Kind::Spotlight(r)
            | Kind::Image(r, _) => Some(*r),
            _ => None,
        }
    }

    /// Bounds including stroke width, in the shape's own space.
    pub fn bounds(&self) -> Rect {
        let pad = self.size / 2.;
        let grow = |r: Rect| Rect {
            x: r.x - pad,
            y: r.y - pad,
            w: r.w + 2. * pad,
            h: r.h + 2. * pad,
        };
        match &self.kind {
            Kind::Pen(points) => grow(
                points
                    .iter()
                    .fold(Rect::spanning(points[0], points[0]), |r, &p| {
                        r.union(Rect::spanning(p, p))
                    }),
            ),
            Kind::Arrow(a, b) => {
                let head = render::arrow_head(self.size, 1.).1;
                let r = Rect::spanning(*a, *b);
                Rect {
                    x: r.x - head,
                    y: r.y - head,
                    w: r.w + 2. * head,
                    h: r.h + 2. * head,
                }
            }
            Kind::Text(at, text, bg) => {
                let (w, h) = render::text_size(text, self.font_size());
                // The line box already includes vertical leading. Pad the sides without moving the caret.
                let pad = if bg.is_some() { self.font_size() * 0.2 } else { 0. };
                Rect {
                    x: at.x - pad,
                    y: at.y,
                    w: w.max(self.font_size() * 0.3) + 2. * pad,
                    h,
                }
            }
            Kind::Line(a, b) => grow(Rect::spanning(*a, *b)),
            Kind::Rectangle(r, _) | Kind::Circle(r, _) => grow(*r),
            Kind::Highlight(r) | Kind::Redact(r, ..) | Kind::Spotlight(r) | Kind::Image(r, _) => *r,
            Kind::Step(at, _) => {
                let r = self.step_radius(1.);
                Rect { x: at.x - r, y: at.y - r, w: 2. * r, h: 2. * r }
            }
        }
    }

    /// Whether `p` touches the shape, within `tolerance` pixels.
    pub fn hit(&self, p: Pt, tolerance: f32) -> bool {
        let reach = self.size / 2. + tolerance;
        match &self.kind {
            Kind::Pen(points) => {
                points.len() == 1 && distance(p, points[0], points[0]) <= reach
                    || points.windows(2).any(|s| distance(p, s[0], s[1]) <= reach)
            }
            Kind::Arrow(a, b) => {
                distance(p, *a, *b) <= reach || render::hit_arrow_head(p, *a, *b, self.size, tolerance)
            }
            Kind::Line(a, b) => distance(p, *a, *b) <= reach,
            Kind::Circle(r, fill) => {
                let delta = p - r.center();
                let edge = delta.x.hypot(delta.y) - r.w / 2.;
                edge <= reach && (fill.is_some() || edge >= -reach)
            }
            Kind::Rectangle(r, fill) => {
                r.contains(p, reach) && (fill.is_some() || !inset(*r, reach).contains(p, 0.))
            }
            Kind::Text(..) => self.bounds().contains(p, tolerance),
            Kind::Step(at, _) => distance(p, *at, *at) <= self.step_radius(1.) + tolerance,
            Kind::Highlight(r) | Kind::Redact(r, ..) | Kind::Spotlight(r) | Kind::Image(r, _) => {
                r.contains(p, tolerance)
            }
        }
    }

    /// Whether a just-drawn shape is big enough to keep.
    pub fn is_visible(&self) -> bool {
        match &self.kind {
            Kind::Pen(_) => true,
            Kind::Arrow(a, b) | Kind::Line(a, b) => (*a - *b).x.hypot((*a - *b).y) >= 2.,
            Kind::Text(_, text, _) => !text.trim().is_empty(),
            Kind::Step(..) => true,
            _ => self.rect().is_some_and(|r| r.w >= 2. && r.h >= 2.),
        }
    }

    /// Resize handles: the box corners, or the two ends of a line or arrow. Text and pen strokes only move.
    pub fn handles(&self) -> Vec<Pt> {
        match &self.kind {
            Kind::Arrow(a, b) | Kind::Line(a, b) => vec![*a, *b],
            _ => self.rect().map(|r| r.corners().to_vec()).unwrap_or_default(),
        }
    }

    /// Moves handle `index` (from [`Shape::handles`]) from its drag-start corner `from` to `p`,
    /// keeping a box's opposite corner `fixed`. Image layers keep their bitmap aspect ratio, so a
    /// picture never stretches, and stay within [`LAYER_MAX`] times `orient.size()`.
    pub fn drag_handle(&mut self, index: usize, fixed: Pt, from: Pt, p: Pt, orient: Orient) {
        match &mut self.kind {
            Kind::Arrow(a, b) | Kind::Line(a, b) => *(if index == 0 { a } else { b }) = p,
            Kind::Circle(r, _) => *r = Rect::square(fixed, p),
            Kind::Rectangle(r, _) | Kind::Highlight(r) | Kind::Redact(r, ..) | Kind::Spotlight(r) => {
                *r = Rect::spanning(fixed, p);
            }
            Kind::Image(r, layer) => {
                // Derive the ratio from the source bitmap (swapped on odd quarter turns) so
                // whole-pixel snapping on commit cannot drift the aspect ratio across resizes.
                // Scale relative to the grabbed corner's starting box so a dimension clamped to
                // 1 px on commit cannot cause a jump on the next drag; the 4 px floor keeps the
                // ratio from collapsing at zero size, and the cap comes last so neither side can
                // pass LAYER_MAX times the image.
                let (lw, lh) = layer.0.dimensions();
                let (lw, lh) = if orient.turns % 2 == 1 { (lh, lw) } else { (lw, lh) };
                let aspect = lw.max(1) as f32 / lh.max(1) as f32;
                let image = orient.size();
                let (dx, dy) = (p.x - fixed.x, p.y - fixed.y);
                let (start_w, start_h) = ((from.x - fixed.x).abs(), (from.y - fixed.y).abs());
                let raw_w = if start_w > 0. && start_h > 0. {
                    let base_w = start_w.min(start_h * aspect);
                    base_w * (dx.abs() / start_w).max(dy.abs() / start_h)
                } else {
                    dx.abs().max(dy.abs() * aspect)
                };
                let widest = (LAYER_MAX * image.0).min(LAYER_MAX * image.1 * aspect);
                let w = raw_w.max(4.).min(widest);
                let h = w / aspect;
                *r = Rect::spanning(fixed, pt(fixed.x + w.copysign(dx), fixed.y + h.copysign(dy)));
            }
            Kind::Pen(_) | Kind::Text(..) | Kind::Step(..) => {}
        }
    }
}

fn inset(r: Rect, by: f32) -> Rect {
    Rect {
        x: r.x + by,
        y: r.y + by,
        w: (r.w - 2. * by).max(0.),
        h: (r.h - 2. * by).max(0.),
    }
}

/// Distance from `p` to the segment `a`-`b`.
pub fn distance(p: Pt, a: Pt, b: Pt) -> f32 {
    let (d, v) = (b - a, p - a);
    let length = d.x * d.x + d.y * d.y;
    let t = if length == 0. {
        0.
    } else {
        ((v.x * d.x + v.y * d.y) / length).clamp(0., 1.)
    };
    (v.x - t * d.x).hypot(v.y - t * d.y)
}

/// Frame background: none (transparent), one of [`render::PRESETS`], or a custom fill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Background {
    None,
    Preset(usize),
    Solid([u8; 3]),
    /// Two RGB stops and a clockwise angle in degrees from the top.
    Gradient([u32; 2], u16),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub enabled: bool,
    pub background: Background,
    /// Output pixels around the image.
    pub padding: f32,
    /// Corner radius of the image, in output pixels.
    pub radius: f32,
    pub shadow: bool,
}

impl Frame {
    /// edit.here's defaults: Dusk, with padding and radius sized to the image.
    fn for_size(width: u32, height: u32) -> Frame {
        let longest = width.max(height) as f32;
        Frame {
            enabled: false,
            background: Background::Preset(0),
            padding: (longest * 0.06).clamp(24., 400.).round(),
            radius: (longest * 0.015).clamp(8., 120.).round(),
            shadow: true,
        }
    }
}

/// Maps between source and oriented space: flip horizontally, then turn clockwise.
#[derive(Clone, Copy, Debug)]
pub struct Orient {
    pub turns: u8,
    pub flip: bool,
    /// Source size.
    pub width: f32,
    pub height: f32,
}

impl Orient {
    pub fn size(&self) -> (f32, f32) {
        if self.turns % 2 == 1 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    pub fn fwd(&self, p: Pt) -> Pt {
        let (mut w, mut h) = (self.width, self.height);
        let mut p = if self.flip { pt(w - p.x, p.y) } else { p };
        for _ in 0..self.turns {
            p = pt(h - p.y, p.x);
            std::mem::swap(&mut w, &mut h);
        }
        p
    }

    pub fn inv(&self, p: Pt) -> Pt {
        let (mut w, mut h) = self.size();
        let mut p = p;
        for _ in 0..self.turns {
            // Undo one clockwise turn: (x, y) in (w, h) came from (y, w - x).
            p = pt(p.y, w - p.x);
            std::mem::swap(&mut w, &mut h);
        }
        if self.flip { pt(self.width - p.x, p.y) } else { p }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    /// Paint order: later shapes draw on top.
    pub shapes: Vec<Shape>,
    /// Clockwise quarter turns, 0..4.
    pub turns: u8,
    pub flip: bool,
    /// Crop in oriented space, whole pixels. `None` keeps the whole image.
    pub crop: Option<Rect>,
    /// Source pixels visible before an image layer extended the canvas beyond a manual crop.
    pub source_clip: Option<Rect>,
    pub frame: Frame,
}

impl Document {
    /// Rotates 90° clockwise, carrying the crop along.
    pub fn rotate(&mut self, oriented: (f32, f32)) {
        let h = oriented.1;
        for c in [&mut self.crop, &mut self.source_clip].into_iter().flatten() {
            *c = Rect::spanning(pt(h - c.y, c.x), pt(h - c.bottom(), c.right()));
        }
        self.turns = (self.turns + 1) % 4;
    }

    /// Flips the oriented image horizontally, carrying the crop along.
    pub fn flip(&mut self, oriented: (f32, f32)) {
        // A visual horizontal flip after `turns` clockwise turns is a source flip combined with
        // the same turns only when the turn count is even; odd turns flip the source vertically,
        // which is a horizontal flip plus a half turn.
        self.flip = !self.flip;
        if self.turns % 2 == 1 {
            self.turns = (self.turns + 2) % 4;
        }
        let w = oriented.0;
        for c in [&mut self.crop, &mut self.source_clip].into_iter().flatten() {
            c.x = w - c.right();
        }
    }
}

/// Where the output image sits: the visible oriented rect and the frame padding around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// Visible part of the oriented image.
    pub visible: Rect,
    pub source_clip: Option<Rect>,
    pub padding: f32,
}

impl Layout {
    pub fn to_output(&self, p: Pt) -> Pt {
        pt(
            p.x - self.visible.x + self.padding,
            p.y - self.visible.y + self.padding,
        )
    }

    pub fn from_output(&self, p: Pt) -> Pt {
        pt(
            p.x + self.visible.x - self.padding,
            p.y + self.visible.y - self.padding,
        )
    }
}

/// Maps a bounding box from rendered output coordinates back to source-space `Kind::Redact`
/// coordinates through `Layout::from_output` and `Orient::inv`, expanding by `pad` pixels and
/// clipping to the visible crop. Returns `None` if the box lies outside the visible crop.
pub fn map_detection_box(rect: Rect, orient: Orient, layout: Layout, pad: f32) -> Option<Rect> {
    if rect.w <= 0. || rect.h <= 0. {
        return None;
    }
    let pad = pad.max(0.);
    let a = layout.from_output(pt(rect.x - pad, rect.y - pad));
    let b = layout.from_output(pt(rect.right() + pad, rect.bottom() + pad));
    let vis = layout.visible;
    let ox0 = a.x.min(b.x).max(vis.x);
    let oy0 = a.y.min(b.y).max(vis.y);
    let ox1 = a.x.max(b.x).min(vis.right());
    let oy1 = a.y.max(b.y).min(vis.bottom());
    if ox1 <= ox0 || oy1 <= oy0 {
        return None;
    }
    let s0 = orient.inv(pt(ox0, oy0));
    let s1 = orient.inv(pt(ox1, oy1));
    let raw = Rect::spanning(s0, s1);
    let x0 = raw.x.floor();
    let y0 = raw.y.floor();
    let x1 = raw.right().ceil();
    let y1 = raw.bottom().ceil();
    (x1 > x0 && y1 > y0).then(|| Rect::spanning(pt(x0, y0), pt(x1, y1)))
}

fn swap_red_blue(pixels: &mut [u8]) {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
}

pub(crate) fn display_frame(mut image: RgbaImage) -> Arc<gpui::RenderImage> {
    swap_red_blue(image.as_mut());
    Arc::new(gpui::RenderImage::new([image::Frame::new(image)]))
}

/// The source bitmap and the document history. `live` holds the document while a gesture is in
/// progress; it becomes one undo step on [`Editor::commit`].
pub struct Editor {
    // The unedited screenshot is also the display frame. Annotations and exports get
    // a writable RGBA copy only when the compositor needs one.
    source: Arc<gpui::RenderImage>,
    history: Vec<Document>,
    index: usize,
    live: Option<Document>,
    saved: Document,
    revision: u64,
}

impl Editor {
    pub fn new(source: RgbaImage) -> Self {
        let (w, h) = source.dimensions();
        let document = Document {
            shapes: Vec::new(),
            turns: 0,
            flip: false,
            crop: None,
            source_clip: None,
            frame: Frame::for_size(w, h),
        };
        Self {
            source: display_frame(source),
            saved: document.clone(),
            history: vec![document],
            index: 0,
            live: None,
            revision: 0,
        }
    }

    /// Monotonically increasing edit generation bumped on every mutation, commit, cancel, undo, or redo.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The document as currently shown, including a gesture in progress.
    pub fn doc(&self) -> &Document {
        self.live.as_ref().unwrap_or(&self.history[self.index])
    }

    pub fn has_unsaved_edits(&self) -> bool {
        self.doc() != &self.saved
    }

    /// An undo followed by an edit can replace the saved step at the same history index.
    pub fn mark_saved(&mut self, snapshot: Document) {
        self.saved = snapshot;
    }

    /// Starts or continues a gesture and returns the document to change.
    pub fn edit(&mut self) -> &mut Document {
        self.revision = self.revision.wrapping_add(1);
        self.live
            .get_or_insert_with(|| self.history[self.index].clone())
    }

    /// Ends the gesture; records an undo step when the document changed.
    pub fn commit(&mut self) {
        if let Some(live) = self.live.take()
            && live != self.history[self.index]
        {
            self.history.truncate(self.index + 1);
            self.history.push(live);
            self.index += 1;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn cancel(&mut self) {
        if self.live.take().is_some() {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn can_undo(&self) -> bool {
        self.index > 0
    }

    pub fn can_redo(&self) -> bool {
        self.index + 1 < self.history.len()
    }

    pub fn undo(&mut self) {
        let had_live = self.live.take().is_some();
        let prev = self.index;
        self.index = self.index.saturating_sub(1);
        if had_live || self.index != prev {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn redo(&mut self) {
        let had_live = self.live.take().is_some();
        let prev = self.index;
        if self.can_redo() {
            self.index += 1;
        }
        if had_live || self.index != prev {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn orient(&self) -> Orient {
        let doc = self.doc();
        Orient {
            turns: doc.turns,
            flip: doc.flip,
            width: self.source.size(0).width.0 as f32,
            height: self.source.size(0).height.0 as f32,
        }
    }

    /// Keep at least one pixel of overlap with the canvas shown by the crop tool.
    pub fn set_crop(&mut self, rect: Rect) {
        let area = self.layout(true).visible;
        // A click on the far edge selects the last pixel. Never stretch a disjoint
        // drag to reach the canvas, since that breaks the selected aspect ratio.
        let axis = |start: f32, end: f32, low: f32, high: f32| {
            let (start, end) = (start.round(), end.round());
            if start == end && start == high {
                return Some((high - 1., high));
            }
            let end = end.max(start + 1.);
            (start < high && end > low).then_some((start, end))
        };
        let Some((x0, x1)) = axis(rect.x, rect.right(), area.x, area.right()) else { return };
        let Some((y0, y1)) = axis(rect.y, rect.bottom(), area.y, area.bottom()) else { return };
        let rect = Rect::spanning(pt(x0, y0), pt(x1, y1));
        if self.set_canvas(rect) {
            let doc = self.edit();
            doc.source_clip = doc.crop;
            for shape in &mut doc.shapes {
                shape.crop_with_source = doc.crop.is_some() && matches!(shape.kind, Kind::Image(..) | Kind::Text(..));
            }
        }
    }

    fn set_canvas(&mut self, rect: Rect) -> bool {
        let (w, h) = self.orient().size();
        // At low zoom a short pointer movement can otherwise allocate gigabytes.
        let canvas = rect.union(Rect { x: 0., y: 0., w, h });
        if canvas.w * canvas.h > (w * h).max(64_000_000.) || canvas.w.max(canvas.h) > w.max(h).max(16384.) {
            return false;
        }
        self.edit().crop = (rect != Rect { x: 0., y: 0., w, h }).then_some(rect);
        true
    }

    /// Output placement. `uncropped` shows the whole oriented image without the frame, for the
    /// crop tool.
    pub fn layout(&self, uncropped: bool) -> Layout {
        let doc = self.doc();
        let (w, h) = self.orient().size();
        let whole = Rect { x: 0., y: 0., w, h };
        if uncropped {
            return Layout {
                // Keep the viewport fixed during a drag, then fit the expanded canvas on release.
                source_clip: None,
                visible: self.history[self.index].crop.map_or(whole, |crop| whole.union(crop)),
                padding: 0.,
            };
        }
        Layout {
            source_clip: doc.source_clip,
            visible: doc.crop.unwrap_or(whole),
            padding: if doc.frame.enabled {
                doc.frame.padding.round()
            } else {
                0.
            },
        }
    }

    /// Shape `index` in oriented space.
    pub fn oriented(&self, index: usize) -> Shape {
        let orient = self.orient();
        self.doc().shapes[index].map(|p| orient.fwd(p))
    }

    /// Replaces shape `index` with `shape`, given in oriented space.
    pub fn set_oriented(&mut self, index: usize, shape: &Shape) {
        let orient = self.orient();
        let mut placed = shape.map(|p| orient.inv(p));
        placed.crop_with_source = false;
        self.edit().shapes[index] = placed;
    }

    /// Topmost shape under `p` (oriented space).
    pub fn hit(&self, p: Pt, tolerance: f32) -> Option<usize> {
        // Hover runs on every pointer move. Transform the pointer once instead of cloning
        // each stroke. Text stays upright, so only its origin moves with the image.
        let orient = self.orient();
        let source = orient.inv(p);
        let doc = self.doc();
        doc.shapes.iter().rposition(|shape| {
            if shape.crop_with_source && doc.source_clip.is_some_and(|clip| !clip.contains(p, 0.)) {
                return false;
            }
            let local = match &shape.kind {
                Kind::Text(at, ..) => p - orient.fwd(*at) + *at,
                _ => source,
            };
            shape.hit(local, tolerance)
        })
    }

    /// Fit once on release so resizing the viewport cannot move the pointer's anchor mid-drag.
    /// Image layers also snap to whole output pixels so subsequent flips and rotations match
    /// the rendered pixels instead of re-rounding half-pixel edges in the opposite direction.
    pub fn commit_placement(&mut self, index: usize) -> Option<usize> {
        if let Some(doc) = &self.live
            && matches!(doc.shapes[index].kind, Kind::Image(..))
            && let Some(rect) = self.oriented(index).rect()
        {
            let layer = Rect {
                x: rect.x.round(), y: rect.y.round(),
                w: rect.w.round().max(1.), h: rect.h.round().max(1.),
            };
            let visible = self.layout(false).visible;
            let expanded = visible.union(layer);
            if expanded != visible && !self.set_canvas(expanded) {
                self.cancel();
                return None;
            }
            if layer != rect {
                let orient = self.orient();
                let mut shape = self.oriented(index);
                if let Kind::Image(r, _) = &mut shape.kind {
                    *r = layer;
                }
                self.edit().shapes[index] = shape.map(|p| orient.inv(p));
            }
        }
        self.commit();
        Some(index)
    }

    /// Adding the layer and any extra canvas takes one undo step.
    pub fn add_layer(&mut self, pixels: RgbaImage, center: Pt) -> Option<usize> {
        let rect = layer_rect(pixels.dimensions(), self.orient().size(), center);
        let (orient, doc) = (self.orient(), self.doc());
        // Stored like the capture: turned back to source orientation, so the layer shows
        // upright now and follows later turns and flips.
        let layer = Layer(Arc::new(render::unoriented(&pixels, doc.turns, doc.flip)));
        let shape = Shape { crop_with_source: false, kind: Kind::Image(rect, layer), color: [0; 3], size: 0. };
        self.edit().shapes.push(shape.map(|p| orient.inv(p)));
        let index = self.doc().shapes.len() - 1;
        self.commit_placement(index)
    }

    /// Sample only the visible source during a drag. Keep all edits and output coordinates
    /// in document pixels so the preview never changes hit testing, Copy or Save.
    pub fn drag_preview(&self) -> impl FnOnce() -> Arc<gpui::RenderImage> + Send + 'static {
        self.preview(self.doc().frame.enabled)
    }

    fn preview(&self, framed: bool) -> impl FnOnce() -> Arc<gpui::RenderImage> + Send + 'static {
        let source = self.source.clone();
        let doc = self.doc().clone();
        let orient = self.orient();
        let mut layout = self.layout(false);
        if !framed {
            layout.padding = 0.;
        }
        move || {
            let r = layout.visible;
            let scale = (896. / (r.w.max(r.h) + 2. * layout.padding)).min(1.0);
            let width = (r.w * scale).round().max(1.) as u32;
            let height = (r.h * scale).round().max(1.) as u32;
            let bytes = source.as_bytes(0).expect("screenshot frame");
            let (w, h) = orient.size();
            let (left, top, right, bottom) = layout.source_clip.unwrap_or(r).pixels(w as u32, h as u32);
            let canvas = RgbaImage::from_fn(width, height, |x, y| {
                let x = r.x + ((x as f32 + 0.5) * r.w / width as f32).floor();
                let y = r.y + ((y as f32 + 0.5) * r.h / height as f32).floor();
                if x < left as f32 || y < top as f32 || x >= right as f32 || y >= bottom as f32 {
                    return image::Rgba([0; 4]);
                }
                let p = orient.inv(pt(x + 0.5, y + 0.5));
                let i = (p.y as usize * orient.width as usize + p.x as usize) * 4;
                image::Rgba([bytes[i + 2], bytes[i + 1], bytes[i], bytes[i + 3]])
            });
            layout.visible = Rect {
                x: r.x * scale, y: r.y * scale, w: width as f32, h: height as f32,
            };
            // Padding counts twice, so rounding it up can exceed the preview limit.
            layout.padding = (layout.padding * scale).floor();
            layout.source_clip = layout.source_clip.map(|c| Rect {
                x: c.x * scale, y: c.y * scale, w: c.w * scale, h: c.h * scale,
            });
            display_frame(render::compose_canvas(canvas, &doc, orient, layout, framed, scale))
        }
    }

    /// Copies the source display frame into a writable RGBA image.
    pub fn source_rgba(&self) -> RgbaImage {
        let size = self.source.size(0);
        let mut pixels = self.source.as_bytes(0).expect("screenshot frame").to_vec();
        swap_red_blue(&mut pixels);
        RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels)
            .expect("screenshot dimensions")
    }

    /// Unframed output layout used for OCR and PII detection coordinate mapping.
    pub fn detection_layout(&self) -> Layout {
        let mut layout = self.layout(false);
        layout.padding = 0.;
        layout
    }

    /// Composes the document into the output image used by the preview, Copy and Save.
    pub fn render(&self, uncropped: bool) -> RgbaImage {
        let framed = !uncropped && self.doc().frame.enabled;
        render::compose(self.source_rgba(), self.doc(), self.orient(), self.layout(uncropped), framed)
    }

    /// Inserts a batch of source-space PII redaction rectangles as opaque `RedactStyle::Black`
    /// shapes in a single undo step, returning how many boxes were added.
    pub fn add_auto_redactions(&mut self, rects: &[Rect]) -> usize {
        if rects.is_empty() {
            return 0;
        }
        let shapes = &mut self.edit().shapes;
        for &rect in rects {
            shapes.push(Shape {
                crop_with_source: false,
                kind: Kind::Redact(rect, RedactStyle::Black, 0.5, false),
                color: [0; 3],
                size: 0.,
            });
        }
        self.commit();
        rects.len()
    }

    /// Clean, shape-free, unframed visible capture for PII detection so existing annotations and
    /// decorative frame padding never obscure or distort detected text boxes.
    pub fn render_for_detection(&self) -> (RgbaImage, Orient, Layout) {
        let orient = self.orient();
        let layout = self.detection_layout();
        let mut clean_doc = self.doc().clone();
        clean_doc.shapes.clear();
        clean_doc.frame.enabled = false;
        let rendered = render::compose(self.source_rgba(), &clean_doc, orient, layout, false);
        (rendered, orient, layout)
    }

    pub fn display(&self, uncropped: bool) -> Arc<gpui::RenderImage> {
        if (uncropped || !self.doc().frame.enabled) && self.shows_source(self.layout(uncropped)) {
            return self.source.clone();
        }
        display_frame(self.render(uncropped))
    }

    pub fn frame_content(&self) -> Arc<gpui::RenderImage> {
        if self.shows_source(self.layout(false)) {
            return self.source.clone();
        }
        self.preview(false)()
    }

    fn shows_source(&self, layout: Layout) -> bool {
        let doc = self.doc();
        let (w, h) = self.orient().size();
        doc.shapes.is_empty() && doc.turns == 0 && !doc.flip
            && layout.source_clip.is_none()
            && layout.visible == (Rect { x: 0., y: 0., w, h })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsaved_edits_follow_the_saved_document_across_undo_and_new_edits() {
        let mut editor = Editor::new(RgbaImage::new(40, 30));
        assert!(!editor.has_unsaved_edits());
        editor.edit().flip = true;
        editor.commit();
        assert!(editor.has_unsaved_edits());
        editor.undo();
        assert!(!editor.has_unsaved_edits());

        editor.redo();
        let saving = editor.doc().clone();
        editor.edit().frame.enabled = true;
        editor.commit();
        // The save dialog finishes after another edit.
        editor.mark_saved(saving);
        assert!(editor.has_unsaved_edits());
        editor.undo();
        assert!(!editor.has_unsaved_edits());
        editor.undo();
        assert!(editor.has_unsaved_edits());
        editor.redo();
        assert!(!editor.has_unsaved_edits());

        // Replace the saved step with a different edit at the same undo index.
        editor.undo();
        editor.set_crop(Rect::spanning(pt(1., 1.), pt(20., 20.)));
        editor.commit();
        assert!(editor.has_unsaved_edits());
    }

    #[test]
    fn drag_preview_captures_one_revision_without_cloning_history() {
        let mut editor = Editor::new(RgbaImage::from_pixel(100, 60, image::Rgba([90, 60, 30, 255])));
        editor.edit().frame.enabled = true;
        editor.edit().frame.padding = 8.;
        let expected = editor.display(false);
        let preview = editor.drag_preview();
        editor.edit().frame.padding = 20.;
        let rendered = preview();
        assert_eq!(rendered.as_bytes(0), expected.as_bytes(0));
        assert_eq!(editor.render(false).dimensions(), (140, 100));
        editor.commit();
        editor.undo();
        assert_eq!(editor.render(false).dimensions(), (100, 60));
    }

    #[test]
    fn frame_drag_reuses_pixels_and_preserves_crop_without_baking_in_padding() {
        let mut editor = Editor::new(RgbaImage::from_fn(100, 60, |x, y| image::Rgba([x as u8, y as u8, 0, 255])));
        let source = editor.display(false);
        editor.edit().frame.enabled = true;
        editor.edit().frame.padding = 20.;
        assert!(Arc::ptr_eq(&source, &editor.frame_content()));
        editor.set_crop(Rect { x: 10., y: 5., w: 40., h: 30. });
        let content = editor.frame_content();
        assert_eq!(content.as_bytes(0).unwrap().len(), 40 * 30 * 4);
        assert_eq!(&content.as_bytes(0).unwrap()[..4], &[0, 5, 10, 255]);
        assert_eq!(editor.render(false).dimensions(), (80, 70));
    }

    #[test]
    fn drag_preview_bounds_the_entire_padded_crop() {
        let mut editor = Editor::new(RgbaImage::new(2560, 1440));
        editor.edit().frame.enabled = true;
        editor.edit().frame.padding = 400.;
        for width in [800., 802.] {
            editor.set_crop(Rect { x: 0., y: 0., w: width, h: 600. });
            let size = editor.drag_preview()().size(0);
            assert!(size.width.0 <= 896 && size.height.0 <= 896, "{size:?}");
            assert_eq!(editor.render(false).dimensions(), (width as u32 + 800, 1400));
        }
    }

    #[test]
    fn cropped_preview_refreshes_rounded_corners_at_the_same_output_size() {
        let mut editor = Editor::new(RgbaImage::from_pixel(3329, 1872, image::Rgba([200, 100, 50, 255])));
        let frame = &mut editor.edit().frame;
        frame.enabled = true;
        frame.padding = 0.;
        frame.radius = 52.;
        frame.background = Background::Preset(0);
        editor.drag_preview()();
        editor.set_crop(Rect { x: 0., y: 0., w: 896., h: 504. });
        let preview = editor.drag_preview()();
        let corner = (15 * 896 + 15) * 4;
        assert_eq!(preview.as_bytes(0).unwrap()[corner + 3], 255);
    }

    #[test]
    fn scaled_preview_samples_the_rotated_crop_and_transparent_extension() {
        let mut editor = Editor::new(RgbaImage::from_fn(1792, 8, |x, y| {
            image::Rgba([x as u8, y as u8, 40, 255])
        }));
        editor.edit().rotate((1792., 8.));
        editor.set_crop(Rect { x: -4., y: 0., w: 10., h: 1792. });
        let full = editor.display(false);
        let preview = editor.drag_preview()();
        let pixels = full.as_bytes(0).unwrap();
        let sampled: Vec<_> = pixels.chunks_exact(40).skip(1).step_by(2)
            .flat_map(|row| row.chunks_exact(4).skip(1).step_by(2).flatten().copied())
            .collect();
        assert_eq!(preview.as_bytes(0).unwrap(), sampled.as_slice());
    }

    #[test]
    fn original_pixels_back_the_display_frame_and_export_in_rgba() {
        let image = RgbaImage::from_raw(2, 1, vec![10, 20, 30, 40, 50, 60, 70, 80]).unwrap();
        let editor = Editor::new(image.clone());
        let preview = editor.display(false);
        assert!(Arc::ptr_eq(&preview, &editor.display(true)));
        assert_eq!(preview.as_bytes(0).unwrap(), &[30, 20, 10, 40, 70, 60, 50, 80]);
        assert_eq!(editor.render(false), image);
    }

    #[test]
    fn orientation_round_trips() {
        for turns in 0..4 {
            for flip in [false, true] {
                let o = Orient {
                    turns,
                    flip,
                    width: 40.,
                    height: 30.,
                };
                let p = pt(7., 11.);
                assert_eq!(o.inv(o.fwd(p)), p, "turns {turns} flip {flip}");
            }
        }
    }

    #[test]
    fn quarter_turn_maps_top_left_to_top_right() {
        let o = Orient {
            turns: 1,
            flip: false,
            width: 40.,
            height: 30.,
        };
        assert_eq!(o.size(), (30., 40.));
        assert_eq!(o.fwd(pt(0., 0.)), pt(30., 0.));
    }

    #[test]
    fn history_records_one_step_per_gesture() {
        let mut editor = Editor::new(RgbaImage::new(10, 10));
        let shape = Shape {
            crop_with_source: false,
            kind: Kind::Arrow(pt(1., 1.), pt(2., 2.)),
            color: [255, 0, 0],
            size: 4.,
        };
        editor.edit().shapes.push(shape.clone());
        editor.edit().shapes[0].kind = Kind::Arrow(pt(1., 1.), pt(8., 8.));
        editor.commit();
        assert!(editor.can_undo());
        editor.undo();
        assert!(editor.doc().shapes.is_empty());
        editor.redo();
        assert_eq!(editor.doc().shapes[0].kind, Kind::Arrow(pt(1., 1.), pt(8., 8.)));
        // A gesture that changes nothing adds no step.
        editor.edit();
        editor.commit();
        editor.undo();
        assert!(!editor.can_undo());
    }

    #[test]
    fn image_placement_grows_the_canvas_in_one_undo_step() {
        let source = RgbaImage::from_pixel(20, 10, image::Rgba([255; 4]));
        let mut editor = Editor::new(source.clone());
        let red = image::Rgba([255, 0, 0, 255]);
        let index = editor.add_layer(RgbaImage::from_pixel(30, 4, red), pt(10., 5.)).unwrap();
        let pasted = editor.render(false);
        assert_eq!(pasted.dimensions(), (30, 10));
        assert_eq!(pasted.get_pixel(0, 0).0, [0; 4]);
        assert_eq!(*pasted.get_pixel(29, 4), red);

        let moved = editor.oriented(index).map(|p| p + pt(-7., -6.));
        editor.set_oriented(index, &moved);
        editor.commit_placement(index).unwrap();
        let shifted = editor.render(false);
        assert_eq!(shifted.dimensions(), (37, 13));
        assert_eq!(*shifted.get_pixel(0, 0), red);
        assert_eq!(shifted.get_pixel(36, 12).0, [0; 4]);
        editor.undo();
        assert_eq!(editor.render(false), pasted);
        editor.undo();
        assert_eq!(editor.render(false), source);
        editor.redo();
        assert_eq!(editor.render(false), pasted);
    }

    #[test]
    fn expanding_a_layer_does_not_uncover_the_cropped_source() {
        let mut editor = Editor::new(RgbaImage::from_pixel(40, 30, image::Rgba([255; 4])));
        editor.set_crop(Rect::spanning(pt(10., 10.), pt(30., 20.)));
        editor.commit();
        let red = image::Rgba([255, 0, 0, 255]);
        let index = editor.add_layer(RgbaImage::from_pixel(6, 6, red), pt(30., 20.)).unwrap();
        let mut shape = editor.oriented(index);
        shape.drag_handle(2, pt(27., 17.), pt(33., 23.), pt(39., 29.), editor.orient());
        editor.set_oriented(index, &shape);
        editor.commit_placement(index).unwrap();
        let expanded = editor.render(false);
        assert_eq!(expanded.dimensions(), (29, 19));
        assert_eq!(expanded.get_pixel(28, 0).0, [0; 4]);
        assert_eq!(*expanded.get_pixel(28, 18), red);
        editor.edit().rotate((40., 30.));
        editor.commit();
        assert_eq!(editor.render(false), image::imageops::rotate90(&expanded));
        editor.undo();
        editor.undo();
        assert_eq!(editor.render(false).dimensions(), (23, 13));
    }

    #[test]
    fn expansion_respects_prior_crops_and_rejects_unrepresentable_drops() {
        let mut editor = Editor::new(RgbaImage::from_pixel(40, 30, image::Rgba([255; 4])));
        let red = RgbaImage::from_pixel(10, 10, image::Rgba([255, 0, 0, 255]));
        editor.add_layer(red.clone(), pt(5., 5.)).unwrap();
        editor.set_crop(Rect::spanning(pt(10., 0.), pt(40., 30.)));
        editor.commit();
        editor.add_layer(red.clone(), pt(5., 25.)).unwrap();
        assert_eq!(editor.render(false).get_pixel(0, 0).0, [0; 4]);
        editor.edit().shapes.clear();
        editor.commit();
        assert_eq!(editor.display(false).as_bytes(0).unwrap()[3], 0);
        assert!(editor.add_layer(red, pt(20000., 0.)).is_none());
        assert!(editor.doc().shapes.is_empty());
    }

    #[test]
    fn image_layer_resizes_without_stretching() {
        let pixels = Layer(Arc::new(RgbaImage::new(4, 2)));
        let mut shape = Shape {
            crop_with_source: false,
            kind: Kind::Image(Rect { x: 0., y: 0., w: 40., h: 20. }, pixels),
            color: [0; 3],
            size: 0.,
        };
        let orient = Orient { turns: 0, flip: false, width: 1000., height: 1000. };
        let handles = shape.handles();
        let (fixed, from) = (handles[0], handles[2]);
        shape.drag_handle(2, fixed, from, pt(100., 30.), orient);
        assert_eq!(shape.rect(), Some(Rect { x: 0., y: 0., w: 100., h: 50. }));
        // Pulled up and left past the anchor, the box flips over it at the same ratio.
        shape.drag_handle(2, fixed, from, pt(-10., -60.), orient);
        assert_eq!(shape.rect(), Some(Rect { x: -120., y: -60., w: 120., h: 60. }));
    }

    #[test]
    fn image_layer_stays_within_twice_the_image() {
        // A 1 x 1000 picture pasted into a 1000 x 1000 image, then pulled 1000 px wide: the
        // width would make it 1000000 px tall, so the height stops at twice the image instead.
        let orient = Orient { turns: 0, flip: false, width: 1000., height: 1000. };
        let pixels = Layer(Arc::new(RgbaImage::new(1, 1000)));
        let mut shape = Shape { crop_with_source: false, kind: Kind::Image(layer_rect((1, 1000), (1000., 1000.), pt(500., 500.)), pixels), color: [0; 3], size: 0. };
        let r = shape.rect().unwrap();
        assert!(r.w <= 1000. && r.h <= 1000., "a new layer fits the image: {r:?}");
        let aspect = r.w / r.h;
        let handles = shape.handles();
        shape.drag_handle(2, handles[0], handles[2], pt(handles[0].x + 1000., handles[0].y + 10.), orient);
        let r = shape.rect().unwrap();
        assert!((r.h - LAYER_MAX * 1000.).abs() < 0.01, "held at twice the image: {r:?}");
        assert!((r.w / r.h - aspect).abs() < 1e-6, "the ratio holds: {r:?}");
        // A wide picture is held by the width the same way.
        let pixels = Layer(Arc::new(RgbaImage::new(40, 20)));
        let mut shape = Shape { crop_with_source: false, kind: Kind::Image(Rect { x: 0., y: 0., w: 40., h: 20. }, pixels), color: [0; 3], size: 0. };
        shape.drag_handle(2, pt(0., 0.), pt(40., 20.), pt(1e6, 1e6), orient);
        assert_eq!(shape.rect(), Some(Rect { x: 0., y: 0., w: 2000., h: 1000. }));
    }

    #[test]
    fn image_layer_shows_upright_and_turns_with_the_image() {
        let mut editor = Editor::new(RgbaImage::from_pixel(40, 20, image::Rgba([90, 90, 90, 255])));
        editor.edit().rotate((40., 20.));
        editor.commit();
        // A 2 x 1 picture, red then blue, added after the turn.
        let mut pixels = RgbaImage::new(2, 1);
        pixels.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        pixels.put_pixel(1, 0, image::Rgba([0, 0, 255, 255]));
        let index = editor.add_layer(pixels, pt(10., 20.)).unwrap();
        let out = editor.render(false);
        assert_eq!(out.dimensions(), (20, 40));
        assert_eq!(*out.get_pixel(9, 20), image::Rgba([255, 0, 0, 255]));
        assert_eq!(*out.get_pixel(10, 20), image::Rgba([0, 0, 255, 255]));
        // A duplicate shares the pixels; the undo history never copies them.
        let copy = editor.doc().shapes[index].clone();
        assert_eq!(copy, editor.doc().shapes[index]);
        // Another quarter turn carries the layer along: red now sits above blue.
        editor.edit().rotate((20., 40.));
        editor.commit();
        let out = editor.render(false);
        assert_eq!(*out.get_pixel(19, 9), image::Rgba([255, 0, 0, 255]));
        assert_eq!(*out.get_pixel(19, 10), image::Rgba([0, 0, 255, 255]));
        editor.undo();
        editor.undo();
        assert!(editor.doc().shapes.is_empty());
    }

    #[test]
    fn box_handle_keeps_its_anchor_across_successive_moves() {
        let mut shape = Shape {
            crop_with_source: false,
            kind: Kind::Rectangle(Rect::spanning(pt(20., 20.), pt(100., 100.)), None),
            color: [255, 0, 0],
            size: 4.,
        };
        let orient = Orient { turns: 0, flip: false, width: 1000., height: 1000. };
        let handles = shape.handles();
        let (from, fixed) = (handles[0], handles[2]);
        shape.drag_handle(0, fixed, from, pt(110., 110.), orient);
        shape.drag_handle(0, fixed, from, pt(140., 140.), orient);
        assert_eq!(shape.rect(), Some(Rect::spanning(fixed, pt(140., 140.))));
    }

    #[test]
    fn painted_arrow_head_pixels_hit_the_arrow() {
        for (from, to) in [
            (pt(20., 60.), pt(175., 60.)),
            (pt(20., 20.), pt(150., 100.)),
            (pt(40., 60.), pt(52., 60.)),
        ] {
            for width in [1., 4., 12., 24.] {
                for (turns, flip) in [(0, false), (1, false), (2, true)] {
                    let mut editor = Editor::new(RgbaImage::new(200, 200));
                    for _ in 0..turns {
                        let size = editor.orient().size();
                        editor.edit().rotate(size);
                    }
                    if flip {
                        let size = editor.orient().size();
                        editor.edit().flip(size);
                    }
                    let orient = editor.orient();
                    let arrow = Shape {
                        crop_with_source: false,
                        kind: Kind::Arrow(from, to),
                        color: [255, 0, 255],
                        size: width,
                    };
                    editor.edit().shapes.push(arrow.map(|p| orient.inv(p)));
                    editor.commit();
                    let out = editor.render(false);
                    let mut solid = 0;
                    for (x, y, p) in out.enumerate_pixels() {
                        if p.0 == [255, 0, 255, 255] {
                            solid += 1;
                            assert_eq!(
                                editor.hit(pt(x as f32 + 0.5, y as f32 + 0.5), 0.),
                                Some(0),
                                "missed solid arrow pixel ({x}, {y}) width={width} turns={turns} flip={flip}"
                            );
                        }
                    }
                    assert!(solid > 0);
                }
            }
        }
        // Points well outside the arrowhead and shaft still miss.
        let arrow = Shape {
            crop_with_source: false,
            kind: Kind::Arrow(pt(20., 60.), pt(175., 60.)),
            color: [255, 0, 255],
            size: 12.,
        };
        assert!(!arrow.hit(pt(130., 10.), 6.));
        assert!(!arrow.hit(pt(195., 60.), 6.));
        // Zero-length and f32-collapsed arrows hit only near their endpoints, never distant collinear points.
        for (a, b) in [
            (pt(50., 50.), pt(50., 50.)),
            (pt(999.99994, 999.99994), pt(1000., 1000.)),
        ] {
            let degenerate = Shape {
                crop_with_source: false,
                kind: Kind::Arrow(a, b),
                color: [255, 0, 255],
                size: 4.,
            };
            assert!(degenerate.hit(b, 0.));
            assert!(!degenerate.hit(pt(b.x + 100., b.y + 100.), 6.));
            assert!(!degenerate.hit(pt(b.x - 100., b.y - 100.), 6.));
        }
    }

    #[test]
    fn half_pixel_layer_move_and_resize_survive_flip_and_rotate() {
        let mut editor = Editor::new(RgbaImage::from_fn(200, 120, |x, y| {
            image::Rgba([x as u8, y as u8, 0, 255])
        }));
        let layer = RgbaImage::from_pixel(24, 20, image::Rgba([250, 0, 250, 255]));
        let index = editor.add_layer(layer, pt(70., 60.)).unwrap();
        let moved = editor.oriented(index).map(|p| p + pt(0.5, 0.5));
        editor.set_oriented(index, &moved);
        editor.commit_placement(index).unwrap();

        let before_flip = editor.render(false);
        let size = editor.orient().size();
        editor.edit().flip(size);
        editor.commit();
        assert_eq!(editor.render(false), image::imageops::flip_horizontal(&before_flip));

        let before_turn = editor.render(false);
        let size = editor.orient().size();
        editor.edit().rotate(size);
        editor.commit();
        assert_eq!(editor.render(false), image::imageops::rotate90(&before_turn));

        // Fractional resize commits to whole pixels without drifting aspect ratio on later resizes.
        let mut shape = editor.oriented(index);
        let handles = shape.handles();
        let (fixed, from) = (handles[0], handles[2]);
        let orient = editor.orient();
        shape.drag_handle(2, fixed, from, pt(fixed.x + 5., fixed.y + 6.5), orient);
        editor.set_oriented(index, &shape);
        editor.commit_placement(index).unwrap();
        let before_second_flip = editor.render(false);
        let size = editor.orient().size();
        editor.edit().flip(size);
        editor.commit();
        assert_eq!(editor.render(false), image::imageops::flip_horizontal(&before_second_flip));

        // Rotating 90° swapped the 24x20 layer to 20x24; resizing back up restores 20:24 exactly.
        let mut shape = editor.oriented(index);
        let handles = shape.handles();
        let (fixed, from) = (handles[0], handles[2]);
        let orient = editor.orient();
        shape.drag_handle(2, fixed, from, pt(fixed.x + 40., fixed.y + 10.), orient);
        let r = shape.rect().unwrap();
        assert!((r.w - 40.).abs() < 1e-4 && (r.h - 48.).abs() < 1e-4, "{r:?}");

        // A 1000x1 strip resized to 100x0.1 commits as 100x1; a 1 px drag must not jump to 1000.
        let mut wide = Editor::new(RgbaImage::new(1000, 1000));
        let strip = wide.add_layer(RgbaImage::new(1000, 1), pt(500., 500.)).unwrap();
        let mut shape = wide.oriented(strip);
        let handles = shape.handles();
        shape.drag_handle(2, handles[0], handles[2], pt(handles[0].x + 100., handles[0].y), wide.orient());
        wide.set_oriented(strip, &shape);
        wide.commit_placement(strip).unwrap();
        let committed = wide.oriented(strip).rect().unwrap();
        assert_eq!((committed.w, committed.h), (100., 1.));

        let mut shape = wide.oriented(strip);
        let handles = shape.handles();
        let (fixed, from) = (handles[0], handles[2]);
        shape.drag_handle(2, fixed, from, pt(from.x + 1., from.y), wide.orient());
        let first = shape.rect().unwrap();
        shape.drag_handle(2, fixed, from, pt(from.x + 2., from.y), wide.orient());
        let second = shape.rect().unwrap();
        assert!((first.w - 101.).abs() < 1e-3 && (first.h - 0.101).abs() < 1e-4, "{first:?}");
        assert!((second.w - 102.).abs() < 1e-3 && (second.h - 0.102).abs() < 1e-4, "{second:?}");
    }

    #[test]
    fn detection_box_inverse_maps_under_rotate_flip_crop_frame_and_ocr_upscale() {
        // Place a bright magenta marker patch in source space at (70..110, 40..60).
        let mut src = RgbaImage::from_pixel(200, 140, image::Rgba([240, 240, 240, 255]));
        for y in 40..60 {
            for x in 70..110 {
                src.put_pixel(x, y, image::Rgba([255, 0, 255, 255]));
            }
        }
        for turns in 0..4u8 {
            for flip in [false, true] {
                for cropped in [false, true] {
                    for framed in [false, true] {
                        let mut editor = Editor::new(src.clone());
                        if flip {
                            let s = editor.orient().size();
                            editor.edit().flip(s);
                            editor.commit();
                        }
                        for _ in 0..turns {
                            let s = editor.orient().size();
                            editor.edit().rotate(s);
                            editor.commit();
                        }
                        if cropped {
                            let (ow, oh) = editor.orient().size();
                            // Keep an inner crop that still contains the magenta patch.
                            editor.set_crop(Rect { x: 10., y: 10., w: ow - 20., h: oh - 20. });
                            editor.commit();
                        }
                        if framed {
                            let doc = editor.edit();
                            doc.frame.enabled = true;
                            doc.frame.padding = 24.;
                            editor.commit();
                        }
                        // Add a pre-existing annotation on top to prove render_for_detection ignores it.
                        editor.edit().shapes.push(Shape {
                            crop_with_source: false,
                            kind: Kind::Rectangle(Rect { x: 65., y: 35., w: 50., h: 30. }, Some(0x00ff00)),
                            color: [0, 255, 0],
                            size: 2.,
                        });
                        editor.commit();

                        let (det_img, orient, det_layout) = editor.render_for_detection();
                        // Find exact magenta pixels in the clean detection render.
                        let (mut min_x, mut min_y, mut max_x, mut max_y) = (u32::MAX, u32::MAX, 0u32, 0u32);
                        for (x, y, p) in det_img.enumerate_pixels() {
                            if p.0 == [255, 0, 255, 255] {
                                min_x = min_x.min(x);
                                min_y = min_y.min(y);
                                max_x = max_x.max(x + 1);
                                max_y = max_y.max(y + 1);
                            }
                        }
                        assert!(min_x < max_x && min_y < max_y, "marker missing in detection render");

                        // Simulate <1200 px 2x OCR upscale and inverse scale back to det_img space.
                        let mut ocr = crate::ocr::OcrResult {
                            width: det_img.width() * 2,
                            height: det_img.height() * 2,
                            lines: vec![crate::ocr::OcrLine {
                                text: "SECRET".into(),
                                bbox: crate::ocr::OcrBox {
                                    x0: (min_x * 2) as f32,
                                    y0: (min_y * 2) as f32,
                                    x1: (max_x * 2) as f32,
                                    y1: (max_y * 2) as f32,
                                },
                                confidence: Some(0.99),
                                words: Vec::new(),
                            }],
                        };
                        ocr.scale(det_img.width(), det_img.height());
                        let b = ocr.lines[0].bbox;
                        let mapped = map_detection_box(
                            Rect { x: b.x0, y: b.y0, w: b.x1 - b.x0, h: b.y1 - b.y0 },
                            orient,
                            det_layout,
                            0.,
                        )
                        .expect("box maps inside crop");
                        assert_eq!((mapped.x, mapped.y, mapped.w, mapped.h), (70., 40., 40., 20.),
                            "mismatch for turns={turns} flip={flip} cropped={cropped} framed={framed}");

                        // Remove the green test rect, apply the mapped Black redaction, and verify zero magenta remains.
                        editor.edit().shapes.clear();
                        editor.edit().shapes.push(Shape {
                            crop_with_source: false,
                            kind: Kind::Redact(mapped, RedactStyle::Black, 0., false),
                            color: [0; 3],
                            size: 0.,
                        });
                        editor.commit();
                        let final_img = editor.render(false);
                        assert!(
                            final_img.pixels().all(|p| p.0 != [255, 0, 255, 255]),
                            "magenta leaked after Black redaction (turns={turns} flip={flip} cropped={cropped} framed={framed})"
                        );
                    }
                }
            }
        }

        // A box purely inside decorative frame padding is dropped.
        let mut framed_editor = Editor::new(src);
        framed_editor.edit().frame.enabled = true;
        framed_editor.edit().frame.padding = 30.;
        framed_editor.commit();
        let outside = map_detection_box(
            Rect { x: 2., y: 2., w: 15., h: 15. },
            framed_editor.orient(),
            framed_editor.layout(false),
            0.,
        );
        assert!(outside.is_none());
    }

    #[test]
    fn add_auto_redactions_commits_batch_as_one_undo_step() {
        let mut editor = Editor::new(RgbaImage::new(200, 120));
        assert_eq!(editor.add_auto_redactions(&[]), 0);
        assert!(!editor.can_undo());

        let batch = [
            Rect { x: 10., y: 10., w: 50., h: 16. },
            Rect { x: 10., y: 40., w: 80., h: 16. },
            Rect { x: 110., y: 40., w: 40., h: 40. },
        ];
        assert_eq!(editor.add_auto_redactions(&batch), 3);
        assert_eq!(editor.doc().shapes.len(), 3);
        assert!(editor.doc().shapes.iter().all(|s| matches!(s.kind, Kind::Redact(_, RedactStyle::Black, _, false))));

        // A single Ctrl+Z reverts the entire auto-redaction batch atomically.
        editor.undo();
        assert!(editor.doc().shapes.is_empty());
        editor.redo();
        assert_eq!(editor.doc().shapes.len(), 3);
    }
}
