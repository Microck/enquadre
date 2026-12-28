//! What the capture screen does with the pointer and keyboard, shared by the native capture screens. Each of
//! those only draws `Selector`'s state and translates its own input events into calls here, so
//! a behavior change (a new key, a fix to dragging) is made once.
//!
//! Coordinates are pixels of the captured image, origin top-left. The platform hit-tests the
//! action bar itself (its geometry depends on how it draws it) and passes the button index.

use crate::chrome::{Action, cycle_focus};
use crate::protocol::Rect;
use crate::settings;

/// Keys the capture screen reacts to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Escape,
    Enter,
    Action(Action),
    Space,
    Tab,
    Left,
    Right,
    Up,
    Down,
    /// M: magnifier on or off.
    Magnifier,
    /// G: crosshair guides on or off.
    Guides,
    /// W: snapping on or off.
    Snap,
    /// P: whole windows, or the panes inside them again.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Panes,
    /// R: the last region again.
    Repeat,
    /// C: copy the hovered pixel's hex color and close.
    PickColor,
}

/// Maps an X11/Wayland keysym to a capture-screen `Key`. `ctrl_only` is true when Control is
/// held without Shift, Alt, or Super (for action shortcuts); `plain` is true when none of Control,
/// Alt, or Super are held (for bare C color pick).
#[cfg(target_os = "linux")]
pub fn from_keysym(sym: xkeysym::Keysym, ctrl_only: bool, plain: bool) -> Option<Key> {
    use xkeysym::Keysym;
    Some(match sym {
        Keysym::Escape => Key::Escape,
        Keysym::Return | Keysym::KP_Enter => Key::Enter,
        Keysym::c | Keysym::C if ctrl_only => Key::Action(Action::Copy),
        Keysym::s | Keysym::S if ctrl_only => Key::Action(Action::Save),
        Keysym::e | Keysym::E if ctrl_only => Key::Action(Action::Edit),
        Keysym::c | Keysym::C if plain => Key::PickColor,
        Keysym::space => Key::Space,
        Keysym::Tab | Keysym::ISO_Left_Tab => Key::Tab,
        Keysym::Left => Key::Left,
        Keysym::Up => Key::Up,
        Keysym::Right => Key::Right,
        Keysym::Down => Key::Down,
        Keysym::w | Keysym::W => Key::Snap,
        Keysym::g | Keysym::G if plain => Key::Guides,
        Keysym::m | Keysym::M => Key::Magnifier,
        Keysym::r | Keysym::R => Key::Repeat,
        _ => return None,
    })
}

/// Modifier keys held with a `Key`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mods {
    /// Tab: backwards. Arrows: resize from the bottom-right corner instead of moving.
    pub shift: bool,
    /// Arrows: 10 px steps.
    pub ctrl: bool,
}

/// What the platform should do after an event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Response {
    /// Nothing visible changed.
    Ignored,
    /// Only the pointer moved. Redraw the guides and magnifier.
    Cursor,
    /// The selection, highlight or bar changed: redraw.
    Redraw,
    /// A button was chosen: act on `rect()` and close.
    Done(Action),
    /// A selection was made under quick copy or quick save: run those on `rect()` and close.
    Quick,
    /// C while hovering: copy the hex color at this image pixel and close.
    PickColor((i32, i32)),
    /// Escape or right-click: close without a capture.
    Cancel,
}

#[derive(Clone, Copy, Default)]
pub struct Toggles {
    pub snap: bool,
    pub loupe: bool,
    pub guides: bool,
}

impl From<&settings::Settings> for Toggles {
    fn from(saved: &settings::Settings) -> Self {
        Self { snap: saved.snap, loupe: saved.magnifier, guides: saved.guides }
    }
}

/// Finds the panes of a window in the captured image.
type PaneFinder = Box<dyn Fn(Rect) -> Vec<Rect>>;

pub struct Selector {
    size: (i32, i32),
    /// Windows and monitors a click selects, front to back.
    targets: Vec<Rect>,
    /// Wayland offers the whole output even when window snapping is off.
    click_output: bool,
    /// The region R brings back, when it fits this screen.
    last: Option<Rect>,
    /// How far (image pixels) a press may move and still count as a click.
    slop: i32,
    pub toggles: Toggles,
    /// Quick copy or save: finishing a selection (a drag, a click on a window, R) runs them right
    /// away instead of showing the action bar. Set by the platform from how the capture started.
    pub instant: bool,
    /// X11 confines the pointer to the last pixel, so a drag cannot reach the screen edge as an
    /// exclusive coordinate. When set, a drag corner on the last row or column extends to the edge.
    pub last_pixel_is_edge: bool,
    /// Runs once per window, and only while panes are on.
    pane_finder: Option<PaneFinder>,
    /// Snap to panes instead of whole windows. P changes it for this capture only.
    panes_on: bool,
    /// The panes found so far, by window.
    panes: Vec<(Rect, Vec<Rect>)>,
    start: (i32, i32),
    end: (i32, i32),
    press: (i32, i32),
    pub dragging: bool,
    pub selected: bool,
    /// The snap target under the pointer, while snapping and before a selection exists.
    pub hover: Option<Rect>,
    /// Last pointer position in image pixels.
    pub cursor: (i32, i32),
    /// Holding Space moves both corners together.
    moving: bool,
    /// An axis clamped by Space follows raw pointer deltas. Even a zero offset can
    /// matter when a one-pixel selection puts the corner on X11's last pixel.
    resize_offset: (Option<i32>, Option<i32>),
    /// The action button under the pointer, and the one with keyboard focus.
    pub hot: Option<usize>,
    pub focus: Option<usize>,
    /// The button a press started on; it runs only if the release is on it too.
    pub pressed: Option<usize>,
    /// Right button held down while open; releasing it cancels the capture.
    pub right_pressed: bool,
}

impl Selector {
    /// Start with the saved capture toggles. W, M and G persist changes across captures.
    #[cfg(not(windows))]
    pub fn new(size: (i32, i32), targets: Vec<Rect>, last: Option<Rect>, slop: i32) -> Self {
        Self::with(size, targets, last, slop, (&settings::load()).into())
    }

    pub(crate) fn with(size: (i32, i32), targets: Vec<Rect>, last: Option<Rect>, slop: i32, toggles: Toggles) -> Self {
        Self {
            size,
            targets,
            click_output: false,
            last,
            slop,
            toggles,
            instant: false,
            last_pixel_is_edge: false,
            pane_finder: None,
            panes_on: false,
            panes: Vec::new(),
            start: (0, 0),
            end: (0, 0),
            press: (0, 0),
            dragging: false,
            selected: false,
            hover: None,
            cursor: (-1000, -1000),
            moving: false,
            resize_offset: (None, None),
            hot: None,
            focus: None,
            pressed: None,
            right_pressed: false,
        }
    }

    /// Snaps to the panes `find` returns, starting with the window under the pointer. P goes
    /// back to whole windows. The last target must be the screen.
    #[cfg(any(target_os = "macos", test))]
    pub fn snap_to_panes(&mut self, find: PaneFinder) {
        self.pane_finder = Some(find);
        self.panes_on = true;
        if self.toggles.snap && !self.selected && !self.dragging {
            self.hover = self.target_at(self.cursor);
        }
    }

    #[cfg(target_os = "linux")]
    pub fn bounds(&self) -> Rect {
        [0, 0, self.size.0, self.size.1]
    }

    /// Moves to another Wayland output, dropping the selection but keeping the toggles and
    /// pointer. Its output target stays clickable without window snapping.
    #[cfg(target_os = "linux")]
    pub fn retarget(&mut self, size: (i32, i32), targets: Vec<Rect>, last: Option<Rect>, slop: i32) {
        let (cursor, instant, right_pressed) = (self.cursor, self.instant, self.right_pressed);
        *self = Self::with(size, targets, last, slop, self.toggles);
        (self.cursor, self.instant, self.right_pressed) = (cursor, instant, right_pressed);
        self.click_output = true;
    }

    /// The selection (or the drag in progress), normalized.
    pub fn rect(&self) -> Rect {
        [
            self.start.0.min(self.end.0),
            self.start.1.min(self.end.1),
            self.start.0.max(self.end.0),
            self.start.1.max(self.end.1),
        ]
    }

    /// The rectangle to highlight: the selection or drag, else the hovered snap target.
    pub fn live(&self) -> Option<Rect> {
        if self.dragging || self.selected { Some(self.rect()) } else { self.hover }
    }

    /// Keep the guides on the last pixel when a drag reaches an exclusive edge.
    pub fn guides(&self) -> Option<[Rect; 2]> {
        let (w, h) = self.size;
        let (x, y) = self.cursor;
        if !self.toggles.guides || self.selected || x < 0 || y < 0 {
            return None;
        }
        let (x, y) = (x.min(w - 1), y.min(h - 1));
        Some([[0, y, w, y + 1], [x, 0, x + 1, h]])
    }

    fn select(&mut self, r: Rect) {
        self.start = (r[0], r[1]);
        self.end = (r[2], r[3]);
        self.dragging = false;
        self.hover = None;
        self.selected = r[2] > r[0] && r[3] > r[1];
    }

    fn clamp(&self, (x, y): (i32, i32)) -> (i32, i32) {
        (x.clamp(0, self.size.0), y.clamp(0, self.size.1))
    }

    fn drag_point(&self, (x, y): (i32, i32)) -> (i32, i32) {
        let edge = |p, size| if self.last_pixel_is_edge && p == size - 1 { size } else { p };
        (edge(x, self.size.0), edge(y, self.size.1))
    }

    fn target_at(&mut self, (x, y): (i32, i32)) -> Option<Rect> {
        let index = self.targets.iter().position(|r| x >= r[0] && x < r[2] && y >= r[1] && y < r[3])?;
        let window = self.targets[index];
        // The last target is the screen, behind every window. There are no panes on the desktop.
        if !self.panes_on || index + 1 == self.targets.len() {
            return Some(window);
        }
        let find = self.pane_finder.as_ref()?;
        let known = self.panes.iter().position(|(of, _)| *of == window).unwrap_or_else(|| {
            self.panes.push((window, find(window)));
            self.panes.len() - 1
        });
        // Crossing a divider goes straight to the next pane. Away from every pane, take the window.
        let distance = |r: &Rect| (r[0] - x).max(x + 1 - r[2]).max(r[1] - y).max(y + 1 - r[3]).max(0);
        let nearest = self.panes[known].1.iter().copied().min_by_key(distance);
        Some(nearest.filter(|r| distance(r) <= self.slop).unwrap_or(window))
    }

    fn corner_offset(&self) -> (Option<i32>, Option<i32>) {
        let (x, y) = self.drag_point(self.cursor);
        (
            (self.end.0 != x).then_some(self.end.0 - self.cursor.0),
            (self.end.1 != y).then_some(self.end.1 - self.cursor.1),
        )
    }

    fn drag_to(&mut self, p: (i32, i32)) {
        let (dx, dy) = if self.moving { self.corner_offset() } else { self.resize_offset };
        let (x, y) = self.drag_point(p);
        let corner = (dx.map_or(x, |d| p.0 + d), dy.map_or(y, |d| p.1 + d));
        if self.moving {
            let r = self.rect();
            let dx = (corner.0 - self.end.0).clamp(-r[0], self.size.0 - r[2]);
            let dy = (corner.1 - self.end.1).clamp(-r[1], self.size.1 - r[3]);
            self.start = (self.start.0 + dx, self.start.1 + dy);
            self.end = (self.end.0 + dx, self.end.1 + dy);
        } else {
            self.end = self.clamp(corner);
        }
        self.cursor = p;
    }

    /// Left button down at `p`; `button` is the action button under it, if the bar shows.
    pub fn pointer_down(&mut self, p: (i32, i32), button: Option<usize>) -> Response {
        if self.right_pressed {
            return Response::Ignored;
        }
        if self.selected {
            if button.is_some() {
                self.pressed = button;
                self.focus = button;
                return Response::Redraw;
            }
            self.selected = false;
            self.hot = None;
        }
        let p = self.clamp(p);
        let drag = self.drag_point(p);
        (self.start, self.end, self.cursor, self.press) = (drag, drag, p, p);
        self.pressed = None;
        self.moving = false;
        self.resize_offset = (None, None);
        self.dragging = true;
        self.focus = None;
        Response::Redraw
    }

    /// The pointer moved to `p`; `button` as for `pointer_down`.
    pub fn pointer_move(&mut self, p: (i32, i32), button: Option<usize>) -> Response {
        if self.right_pressed {
            return Response::Ignored;
        }
        if self.selected {
            if self.pressed.is_none() && self.hot != button {
                self.hot = button;
                return Response::Redraw;
            }
            return Response::Ignored;
        }
        let p = self.clamp(p);
        if self.dragging {
            self.drag_to(p);
            return Response::Redraw;
        }
        let before = self.cursor;
        self.cursor = p;
        let hover = if self.toggles.snap { self.target_at(p) } else { None };
        if hover != self.hover {
            self.hover = hover;
            Response::Redraw
        } else if before != p {
            Response::Cursor
        } else {
            Response::Ignored
        }
    }

    /// Left button up at `p`; `button` as for `pointer_down`.
    pub fn pointer_up(&mut self, p: (i32, i32), button: Option<usize>) -> Response {
        if let Some(pressed) = self.pressed.take() {
            self.hot = button;
            return if button == Some(pressed) { Response::Done(Action::ALL[pressed]) } else { Response::Redraw };
        }
        if !self.dragging {
            return Response::Ignored;
        }
        let p = self.clamp(p);
        self.drag_to(p);
        let moved = (self.press.0 - p.0).abs().max((self.press.1 - p.1).abs());
        let region = self.rect();
        let extent = (region[2] - region[0]).max(region[3] - region[1]);
        // Extending an edge doesn't consume click tolerance. A translated selection
        // can be much larger than the distance between the press and release.
        let follows_pointer = self.start == self.drag_point(self.press) && self.end == self.drag_point(p);
        let click_within_slop = moved <= self.slop && (extent <= self.slop || follows_pointer);
        // Resolve a click from where it started, even if there was no hover event.
        let target = if click_within_slop && (self.toggles.snap || self.click_output) {
            self.target_at(self.press)
        } else {
            None
        };
        self.select(target.unwrap_or(region));
        self.selected_response()
    }

    /// Right button down: arms cancel on release and aborts any drag or button press in progress
    /// so releasing the left button first cannot finish a selection or run an action.
    pub fn right_down(&mut self) -> Response {
        self.right_pressed = true;
        if self.dragging || self.pressed.is_some() {
            self.dragging = false;
            self.moving = false;
            self.pressed = None;
            self.hover = None;
            return Response::Redraw;
        }
        Response::Ignored
    }

    /// Right button up: cancels the capture if the press started on the capture screen.
    /// Closing on release rather than press keeps the button-up from reaching the window behind
    /// the overlay and opening a stray context menu.
    pub fn right_up(&mut self) -> Response {
        if std::mem::take(&mut self.right_pressed) {
            Response::Cancel
        } else {
            Response::Ignored
        }
    }

    /// What finishing a selection does: the quick actions when they are on, else show the bar.
    fn selected_response(&self) -> Response {
        if self.instant && self.selected { Response::Quick } else { Response::Redraw }
    }

    pub fn key(&mut self, key: Key, mods: Mods) -> Response {
        if self.right_pressed && key != Key::Escape {
            return Response::Ignored;
        }
        let step = if mods.ctrl { 10 } else { 1 };
        match key {
            Key::Escape => return Response::Cancel,
            Key::Guides => {
                self.toggles.guides = !self.toggles.guides;
                let _ = settings::update(|saved| saved.guides = self.toggles.guides);
            }
            Key::Magnifier => {
                self.toggles.loupe = !self.toggles.loupe;
                let _ = settings::update(|saved| saved.magnifier = self.toggles.loupe);
            }
            Key::Snap => {
                self.toggles.snap = !self.toggles.snap;
                let _ = settings::update(|saved| saved.snap = self.toggles.snap);
                if !self.dragging && !self.selected {
                    self.hover = if self.toggles.snap { self.target_at(self.cursor) } else { None };
                }
            }
            Key::Panes if self.pane_finder.is_some() && self.toggles.snap && !self.selected && !self.dragging => {
                self.panes_on = !self.panes_on;
                self.hover = self.target_at(self.cursor);
            }
            Key::Repeat if !self.selected && !self.dragging => match self.last {
                Some(last @ [x0, y0, x1, y1])
                    if x0 >= 0 && y0 >= 0 && x0 < x1 && y0 < y1
                        && x1 <= self.size.0 && y1 <= self.size.1 =>
                {
                    self.select(last);
                    return self.selected_response();
                }
                _ => return Response::Ignored,
            },
            Key::PickColor
                if !self.selected
                    && !self.dragging
                    && self.cursor.0 >= 0
                    && self.cursor.1 >= 0
                    && self.cursor.0 < self.size.0
                    && self.cursor.1 < self.size.1 =>
            {
                return Response::PickColor(self.cursor);
            }
            Key::Space if self.dragging => {
                self.moving = true;
                return Response::Ignored;
            }
            Key::Action(action) if self.selected => return Response::Done(action),
            Key::Enter if self.selected => return Response::Done(Action::ALL[self.focus.unwrap_or(0)]),
            Key::Space if self.selected => match self.focus {
                Some(focus) => return Response::Done(Action::ALL[focus]),
                None => return Response::Ignored,
            },
            Key::Tab if self.selected => {
                self.focus = Some(cycle_focus(self.focus, Action::ALL.len(), mods.shift));
            }
            Key::Left | Key::Right | Key::Up | Key::Down if self.selected => {
                let (dx, dy) = match key {
                    Key::Left => (-step, 0),
                    Key::Right => (step, 0),
                    Key::Up => (0, -step),
                    _ => (0, step),
                };
                let r = self.rect();
                let (w, h) = self.size;
                let moved = if mods.shift {
                    [r[0], r[1], (r[2] + dx).clamp(r[0] + 1, w), (r[3] + dy).clamp(r[1] + 1, h)]
                } else {
                    let x = (r[0] + dx).clamp(0, w - (r[2] - r[0]));
                    let y = (r[1] + dy).clamp(0, h - (r[3] - r[1]));
                    [x, y, x + r[2] - r[0], y + r[3] - r[1]]
                };
                let focus = self.focus;
                self.select(moved);
                self.focus = focus;
            }
            _ => return Response::Ignored,
        }
        Response::Redraw
    }

    /// The platform took the pointer away mid-press (Windows `WM_CAPTURECHANGED`): drop the
    /// drag or button press without acting on it.
    #[cfg(windows)]
    pub fn lost_capture(&mut self) {
        self.dragging = false;
        self.moving = false;
        self.pressed = None;
        self.right_pressed = false;
    }

    /// Space released: dragging goes back to moving the corner.
    pub fn space_up(&mut self) {
        if std::mem::take(&mut self.moving) {
            self.resize_offset = self.corner_offset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selector() -> Selector {
        Selector::with((100, 80), vec![[10, 10, 50, 40], [0, 0, 100, 80]], Some([1, 2, 3, 4]), 3, Toggles::from(&settings::Settings::default()))
    }

    #[test]
    fn guides_follow_the_pointer_until_release_without_changing_the_crop() {
        let mut s = selector();
        assert!(!settings::Settings::default().guides);
        s.toggles.guides = true;
        s.toggles.loupe = false;
        assert_eq!(s.guides(), None);
        s.pointer_move((12, 14), None);
        assert_eq!(s.guides(), Some([[0, 14, 100, 15], [12, 0, 13, 80]]));
        s.pointer_down((12, 14), None);
        s.pointer_move((100, 80), None);
        assert_eq!(s.guides(), Some([[0, 79, 100, 80], [99, 0, 100, 80]]));
        s.pointer_up((100, 80), None);
        assert_eq!(s.guides(), None);
        assert_eq!(s.rect(), [12, 14, 100, 80]);
    }

    #[test]
    fn drag_selects_and_click_takes_the_snapped_window() {
        let mut s = selector();
        s.pointer_move((20, 20), None);
        assert_eq!(s.hover, Some([10, 10, 50, 40]));
        s.pointer_down((20, 20), None);
        s.pointer_move((22, 21), None);
        s.pointer_up((22, 21), None);
        assert!(s.selected);
        assert_eq!(s.rect(), [10, 10, 50, 40]);

        let mut s = selector();
        s.pointer_move((60, 60), None);
        s.pointer_down((60, 60), None);
        s.pointer_move((90, 70), None);
        s.pointer_up((95, 75), None);
        assert_eq!(s.rect(), [60, 60, 95, 75]);
    }

    #[test]
    fn clicks_snap_without_a_hover_event() {
        let mut s = selector();
        s.pointer_down((20, 20), None);
        s.pointer_up((20, 20), None);
        assert_eq!(s.live(), Some([10, 10, 50, 40]));

        s.pointer_down((70, 60), None);
        s.pointer_up((70, 60), None);
        assert_eq!(s.live(), Some([0, 0, 100, 80]));
    }

    /// A small window in front of a two-pane window, over the desktop. Counts pane searches.
    fn with_panes() -> (Selector, std::rc::Rc<std::cell::Cell<usize>>) {
        let targets = vec![[40, 10, 60, 30], [0, 0, 100, 60], [0, 0, 100, 80]];
        let mut s = Selector::with((100, 80), targets, None, 3, Toggles { snap: true, ..Default::default() });
        let searches = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = searches.clone();
        s.snap_to_panes(Box::new(move |window| {
            count.set(count.get() + 1);
            if window == [0, 0, 100, 60] { vec![[0, 0, 30, 60], [32, 0, 100, 40]] } else { Vec::new() }
        }));
        (s, searches)
    }

    #[test]
    fn panes_snap_at_once_and_p_switches_to_whole_windows_and_back() {
        let (mut s, searches) = with_panes();
        assert_eq!(searches.get(), 0);
        s.pointer_move((10, 10), None);
        assert_eq!(s.hover, Some([0, 0, 30, 60]));
        assert_eq!(s.key(Key::Panes, Mods::default()), Response::Redraw);
        assert_eq!(s.hover, Some([0, 0, 100, 60]));
        assert_eq!(s.key(Key::Panes, Mods::default()), Response::Redraw);
        assert_eq!(s.hover, Some([0, 0, 30, 60]));
        s.pointer_move((80, 10), None);
        assert_eq!(s.hover, Some([32, 0, 100, 40]));
        s.pointer_move((30, 40), None);
        assert_eq!(s.hover, Some([0, 0, 30, 60]));
        s.pointer_move((80, 55), None);
        assert_eq!(s.hover, Some([0, 0, 100, 60]));
        // The desktop is taken whole without looking at its pixels.
        s.pointer_move((10, 70), None);
        assert_eq!(s.hover, Some([0, 0, 100, 80]));
        assert_eq!(searches.get(), 1);
        // Windows in front keep priority, and one without panes is highlighted whole.
        s.pointer_move((50, 20), None);
        assert_eq!(s.hover, Some([40, 10, 60, 30]));
        s.key(Key::Panes, Mods::default());
        s.pointer_move((80, 10), None);
        assert_eq!((s.hover, searches.get()), (Some([0, 0, 100, 60]), 2));
    }

    #[test]
    fn a_click_takes_the_pane_and_a_drag_still_takes_the_region() {
        // No hover event comes before either click.
        for (whole_windows, expected) in [(false, [32, 0, 100, 40]), (true, [0, 0, 100, 60])] {
            let (mut s, _) = with_panes();
            s.instant = true;
            if whole_windows {
                s.key(Key::Panes, Mods::default());
            }
            s.pointer_down((80, 30), None);
            assert_eq!(s.pointer_up((81, 30), None), Response::Quick);
            assert_eq!(s.rect(), expected);
        }

        let (mut s, _) = with_panes();
        s.pointer_down((10, 10), None);
        assert_eq!(s.key(Key::Panes, Mods::default()), Response::Ignored);
        s.pointer_up((70, 50), None);
        assert_eq!(s.rect(), [10, 10, 70, 50]);
    }

    #[test]
    fn panes_need_snapping_and_a_finder() {
        let mut s = selector();
        assert_eq!(s.key(Key::Panes, Mods::default()), Response::Ignored);
        let (mut s, searches) = with_panes();
        s.toggles.snap = false;
        assert_eq!(s.key(Key::Panes, Mods::default()), Response::Ignored);
        s.pointer_move((10, 10), None);
        assert_eq!((s.hover, searches.get()), (None, 0));
    }

    #[test]
    fn space_translated_selection_keeps_extent_slop_guard() {
        for release_space in [false, true] {
            let mut s = Selector::with((320, 240), vec![[0, 0, 320, 240]], None, 3, Toggles { snap: true, ..Default::default() });
            s.pointer_down((10, 10), None);
            s.pointer_move((100, 100), None);
            s.key(Key::Space, Mods::default());
            s.pointer_move((12, 12), None);
            if release_space {
                s.space_up();
            }
            s.pointer_up((12, 12), None);
            assert_eq!(s.rect(), [0, 0, 90, 90]);
            assert!(s.selected);
        }
    }

    #[test]
    fn unclamped_space_translation_keeps_extent_slop_guard_after_space_release() {
        let target = [0, 0, 320, 240];
        let mut s = Selector::with((320, 240), vec![target], None, 3, Toggles { snap: true, ..Default::default() });
        s.pointer_down((100, 100), None);
        s.pointer_move((150, 150), None);
        s.key(Key::Space, Mods::default());
        s.pointer_move((102, 102), None);
        s.space_up();
        assert_eq!(s.resize_offset, (None, None));
        s.pointer_up((102, 102), None);
        assert_eq!(s.rect(), [52, 52, 102, 102]);
        assert!(s.selected);

        // A fresh drag within the click tolerance still snaps.
        s.pointer_down((100, 100), None);
        s.pointer_move((102, 102), None);
        s.pointer_up((102, 102), None);
        assert_eq!(s.rect(), target);
    }

    #[test]
    fn drags_without_last_pixel_is_edge_keep_the_last_pixel_exclusive() {
        let mut s = Selector::with((320, 240), Vec::new(), None, 3, Toggles::default());
        s.pointer_down((0, 0), None);
        s.pointer_move((319, 239), None);
        s.pointer_up((319, 239), None);
        assert_eq!(s.rect(), [0, 0, 319, 239]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_click_replaces_the_selection_on_a_wayland_output() {
        let mut s = selector();
        s.pointer_down((10, 10), None);
        s.pointer_up((30, 30), None);
        s.retarget((120, 90), vec![[0, 0, 120, 90]], None, 3);
        s.pointer_down((20, 20), None);
        s.pointer_up((20, 20), None);
        assert_eq!(s.live(), Some([0, 0, 120, 90]));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wayland_click_selects_the_output_with_snapping_off() {
        let mut s = selector();
        s.toggles.snap = false;
        s.instant = true;
        s.retarget((120, 90), vec![[0, 0, 120, 90]], None, 3);
        s.pointer_down((20, 20), None);
        assert_eq!(s.pointer_up((20, 20), None), Response::Quick);
        assert_eq!(s.rect(), [0, 0, 120, 90]);
    }

    #[test]
    fn buttons_run_on_release_over_the_same_button() {
        let mut s = selector();
        s.key(Key::Repeat, Mods::default());
        assert_eq!(s.rect(), [1, 2, 3, 4]);
        assert_eq!(s.pointer_down((0, 0), Some(1)), Response::Redraw);
        assert_eq!(s.pointer_up((0, 0), Some(2)), Response::Redraw);
        assert_eq!(s.hot, Some(2));
        s.pointer_down((0, 0), Some(2));
        s.pointer_up((0, 0), None);
        assert_eq!(s.hot, None);
        s.pointer_down((0, 0), Some(1));
        assert_eq!(s.pointer_up((0, 0), Some(1)), Response::Done(Action::Save));
        assert_eq!(s.key(Key::Enter, Mods::default()), Response::Done(Action::Save));
    }

    #[test]
    fn a_new_drag_supersedes_a_missed_button_release() {
        let mut s = selector();
        s.key(Key::Repeat, Mods::default());
        s.pointer_down((0, 0), Some(0));
        s.pointer_down((10, 10), None);
        s.pointer_up((50, 50), None);
        assert!(s.selected && !s.dragging && s.pressed.is_none());
    }

    #[test]
    fn action_shortcuts_require_a_selection_and_ignore_button_focus() {
        for action in Action::ALL {
            let mut s = selector();
            assert_eq!(s.key(Key::Action(action), Mods::default()), Response::Ignored);
            s.key(Key::Repeat, Mods::default());
            s.key(Key::Tab, Mods::default());
            assert_eq!(s.key(Key::Action(action), Mods::default()), Response::Done(action));
        }
    }

    #[test]
    fn quick_actions_run_when_the_selection_is_made() {
        let mut s = selector();
        s.instant = true;
        s.pointer_down((10, 10), None);
        assert_eq!(s.pointer_up((30, 20), None), Response::Quick);
        let mut s = selector();
        s.instant = true;
        assert_eq!(s.key(Key::Repeat, Mods::default()), Response::Quick);
        // A bare click on nothing selects nothing, so there is nothing to copy yet.
        let mut s = selector();
        (s.instant, s.toggles.snap) = (true, false);
        s.pointer_down((10, 10), None);
        assert_eq!(s.pointer_up((10, 10), None), Response::Redraw);
    }

    #[test]
    fn keys_nudge_resize_and_cycle_focus() {
        let mut s = selector();
        s.pointer_down((10, 10), None);
        s.pointer_up((30, 20), None);
        s.key(Key::Right, Mods { ctrl: true, ..Mods::default() });
        assert_eq!(s.rect(), [20, 10, 40, 20]);
        s.key(Key::Down, Mods { shift: true, ..Mods::default() });
        assert_eq!(s.rect(), [20, 10, 40, 21]);
        s.key(Key::Tab, Mods { shift: true, ..Mods::default() });
        assert_eq!(s.key(Key::Space, Mods::default()), Response::Done(Action::Edit));
    }

    #[test]
    fn space_moves_the_drag_without_leaving_the_screen() {
        let mut s = selector();
        s.pointer_down((10, 10), None);
        s.pointer_move((30, 30), None);
        s.key(Key::Space, Mods::default());
        s.pointer_move((200, 30), None);
        assert_eq!(s.rect(), [80, 10, 100, 30]);
        s.space_up();
        s.pointer_up((90, 35), None);
        assert_eq!(s.rect(), [80, 10, 90, 35]);
    }

    #[test]
    fn space_drag_applies_final_pointer_position_on_release() {
        for (release, expected) in [
            ((80, 90), [30, 40, 80, 90]),
            ((400, 10), [270, 0, 320, 50]),
        ] {
            let mut direct = Selector::with((320, 200), Vec::new(), None, 3, Toggles::default());
            direct.instant = true;
            direct.pointer_down((50, 50), None);
            direct.pointer_move((100, 100), None);
            direct.key(Key::Space, Mods::default());
            assert_eq!(direct.pointer_up(release, None), Response::Quick);
            assert_eq!(direct.rect(), expected);

            let mut with_motion = Selector::with((320, 200), Vec::new(), None, 3, Toggles::default());
            with_motion.instant = true;
            with_motion.pointer_down((50, 50), None);
            with_motion.pointer_move((100, 100), None);
            with_motion.key(Key::Space, Mods::default());
            with_motion.pointer_move(release, None);
            assert_eq!(with_motion.pointer_up(release, None), Response::Quick);
            assert_eq!(direct.rect(), with_motion.rect());
        }
    }

    #[test]
    fn a_second_space_press_rebases_after_resizing_against_the_opposite_edge() {
        let mut s = selector();
        s.pointer_down((70, 40), None);
        s.pointer_move((30, 20), None);
        s.key(Key::Space, Mods::default());
        s.pointer_move((100, 80), None);
        s.space_up();
        s.pointer_move((20, 10), None);
        assert_eq!(s.rect(), [0, 0, 100, 80]);
        s.key(Key::Space, Mods::default());
        s.space_up();
        s.pointer_up((21, 11), None);
        assert_eq!(s.rect(), [1, 1, 100, 80]);
    }

    #[test]
    fn releasing_space_preserves_a_reverse_drag_at_the_edge() {
        for (release, expected) in [
            ((100, 20), [60, 20, 100, 40]),
            ((95, 20), [55, 20, 100, 40]),
        ] {
            let mut s = selector();
            s.toggles.snap = false;
            s.pointer_down((70, 40), None);
            s.pointer_move((30, 20), None);
            s.key(Key::Space, Mods::default());
            s.pointer_move((100, 20), None);
            s.space_up();
            s.pointer_up(release, None);
            assert_eq!(s.live(), Some(expected));
        }
    }

    #[test]
    fn repeat_rejects_invalid_regions_before_quick_actions() {
        for last in [[10, 10, 110, 40], [110, 10, 120, 40], [10, 10, 10, 40]] {
            let mut s = Selector::with((100, 80), Vec::new(), Some(last), 3, Toggles::from(&settings::Settings::default()));
            s.instant = true;
            assert_eq!(s.key(Key::Repeat, Mods::default()), Response::Ignored);
            assert_eq!(s.key(Key::Right, Mods::default()), Response::Ignored);
            assert_eq!(s.live(), None);
        }
    }

    #[test]
    fn right_click_cancels_on_release_when_idle_or_selected() {
        // A stray release without a matching press on the capture screen does not cancel.
        let mut s = selector();
        assert_eq!(s.right_up(), Response::Ignored);

        // Idle hover: press arms cancel without redrawing, release cancels.
        s.pointer_move((20, 20), None);
        assert_eq!(s.right_down(), Response::Ignored);
        assert_eq!(s.pointer_move((30, 30), None), Response::Ignored);
        assert_eq!(s.pointer_down((30, 30), None), Response::Ignored);
        assert_eq!(s.right_up(), Response::Cancel);
        assert!(!s.right_pressed);

        // Active selection: press arms cancel, non-Escape keys are ignored, release cancels.
        let mut s = selector();
        s.pointer_down((10, 10), None);
        s.pointer_up((30, 20), None);
        assert!(s.selected);
        assert_eq!(s.right_down(), Response::Ignored);
        assert_eq!(s.key(Key::Enter, Mods::default()), Response::Ignored);
        assert_eq!(s.key(Key::Action(Action::Copy), Mods::default()), Response::Ignored);
        assert_eq!(s.right_up(), Response::Cancel);

        // Escape still cancels immediately while right button is held.
        let mut s = selector();
        assert_eq!(s.right_down(), Response::Ignored);
        assert_eq!(s.key(Key::Escape, Mods::default()), Response::Cancel);
    }

    #[test]
    fn right_click_aborts_in_progress_drag_and_action_press() {
        // Mid-drag with quick actions on: right-down drops the drag so left-up cannot quick-capture.
        let mut s = selector();
        s.instant = true;
        s.pointer_move((20, 20), None);
        s.pointer_down((20, 20), None);
        s.pointer_move((60, 50), None);
        assert!(s.dragging);
        assert_eq!(s.right_down(), Response::Redraw);
        assert!(!s.dragging);
        assert_eq!(s.live(), None);
        assert_eq!(s.pointer_up((60, 50), None), Response::Ignored);
        assert!(!s.selected);
        assert_eq!(s.right_up(), Response::Cancel);

        // Pressing an action bar button: right-down clears the button press so left-up cannot act.
        let mut s = selector();
        s.key(Key::Repeat, Mods::default());
        assert_eq!(s.pointer_down((0, 0), Some(0)), Response::Redraw);
        assert_eq!(s.pressed, Some(0));
        assert_eq!(s.right_down(), Response::Redraw);
        assert_eq!(s.pressed, None);
        assert_eq!(s.pointer_up((0, 0), Some(0)), Response::Ignored);
        assert_eq!(s.right_up(), Response::Cancel);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn retarget_preserves_right_press_across_outputs() {
        let mut s = selector();
        assert_eq!(s.right_down(), Response::Ignored);
        s.retarget((120, 90), vec![[0, 0, 120, 90]], None, 3);
        assert!(s.right_pressed);
        assert_eq!(s.right_up(), Response::Cancel);
    }
    #[cfg(windows)]
    #[test]
    fn lost_capture_clears_right_press() {
        let mut s = selector();
        assert_eq!(s.right_down(), Response::Ignored);
        s.lost_capture();
        assert!(!s.right_pressed);
        assert_eq!(s.right_up(), Response::Ignored);
    }

    #[test]
    fn pick_color_samples_hovered_pixel_only_before_selection() {
        let mut s = selector();
        // Before any pointer move, cursor is off-screen so C is ignored.
        assert_eq!(s.key(Key::PickColor, Mods::default()), Response::Ignored);
        s.pointer_move((25, 30), None);
        assert_eq!(s.key(Key::PickColor, Mods::default()), Response::PickColor((25, 30)));
        // While dragging or once selected, C does not interrupt the selection.
        s.pointer_down((10, 10), None);
        assert_eq!(s.key(Key::PickColor, Mods::default()), Response::Ignored);
        s.pointer_up((40, 30), None);
        assert!(s.selected);
        assert_eq!(s.key(Key::PickColor, Mods::default()), Response::Ignored);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn maps_linux_keysyms_consistently() {
        use xkeysym::Keysym;
        assert_eq!(from_keysym(Keysym::Escape, false, true), Some(Key::Escape));
        assert_eq!(from_keysym(Keysym::KP_Enter, false, true), Some(Key::Enter));
        assert_eq!(from_keysym(Keysym::ISO_Left_Tab, false, true), Some(Key::Tab));
        for (lower, upper, action) in [
            (Keysym::c, Keysym::C, Action::Copy),
            (Keysym::s, Keysym::S, Action::Save),
            (Keysym::e, Keysym::E, Action::Edit),
        ] {
            for sym in [lower, upper] {
                assert_eq!(from_keysym(sym, true, false), Some(Key::Action(action)));
                assert_eq!(from_keysym(sym, false, false), None);
            }
        }
        assert_eq!(from_keysym(Keysym::s, false, true), None);
        assert_eq!(from_keysym(Keysym::e, false, true), None);
        assert_eq!(from_keysym(Keysym::c, false, true), Some(Key::PickColor));
        assert_eq!(from_keysym(Keysym::C, false, true), Some(Key::PickColor));
        assert_eq!(from_keysym(Keysym::g, false, true), Some(Key::Guides));
        assert_eq!(from_keysym(Keysym::G, true, false), None);
        assert_eq!(from_keysym(Keysym::W, false, true), Some(Key::Snap));
        assert_eq!(from_keysym(Keysym::m, false, true), Some(Key::Magnifier));
        assert_eq!(from_keysym(Keysym::r, false, true), Some(Key::Repeat));
        assert_eq!(from_keysym(Keysym::a, false, true), None);
    }
}
