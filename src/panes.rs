//! Finds the panes inside a captured window (a sidebar, the main view, a side panel) from its
//! pixels, so it needs no Accessibility permission and covers apps that don't publish their
//! layout. It runs once per window, when the pointer reaches it.
//!
//! A divider is a straight edge along nearly a whole region: a thin line, or two backgrounds
//! meeting. Text and icons never line up for that long. The window is cut at its dividers and
//! every piece is searched again, down to pieces without any. A side panel can also float as a
//! card that stops anywhere, so a tall outline closed on all four sides counts too.

use std::ops::Range;

/// Image pixels: left, top, right, bottom. The same type as `protocol::Rect`.
type Rect = [i32; 4];

/// The smallest luma step that counts as an edge. Screenshots are lossless, so flat backgrounds
/// differ by exactly nothing, while a smooth gradient steps by one.
const CONTRAST: i16 = 2;
/// What a sample without the edge costs a run. At 3, more than three quarters must have it.
const MISS: i32 = 3;

// Sizes in points.
/// Edges are located to the pixel but followed in samples this far apart, to keep the search quick.
const STRIDE: f32 = 2.;
/// Lines this close to each other are one divider, and this close to a side they are its border.
const GUTTER: f32 = 16.;
/// How much of its region a divider may miss in total, for rounded corners.
const CORNER: f32 = 24.;
/// How far from the top or bottom a column divider may stop, for a header or status bar.
const HEADER: f32 = 120.;
/// Lines closer together than this on both sides are rows of a list or table. Regions thinner
/// than this, such as a tab bar, are not cut across.
const PANE: f32 = 100.;

struct Image<'a> {
    rgba: &'a [u8],
    width: usize,
    scale: f32,
}

impl Image<'_> {
    fn px(&self, points: f32) -> i32 {
        (points * self.scale).round() as i32
    }

    /// The pixels of row `y` from `x0` to `x1`.
    fn row(&self, y: i32, x0: i32, x1: i32) -> std::slice::ChunksExact<'_, u8> {
        let start = y as usize * self.width;
        self.rgba[(start + x0 as usize) * 4..(start + x1 as usize) * 4].chunks_exact(4)
    }
}

/// The best stretch along one pixel column or row where the edge has the same direction.
#[derive(Clone, Copy, Default)]
struct Run {
    score: i32,
    start: i32,
    best: i32,
    from: i32,
    to: i32,
}

impl Run {
    fn step(&mut self, hit: bool, at: i32) {
        if hit {
            if self.score == 0 {
                self.start = at;
            }
            self.score += 1;
            if self.score > self.best {
                (self.best, self.from, self.to) = (self.score, self.start, at + 1);
            }
        } else if self.score > 0 {
            self.score = (self.score - MISS).max(0);
        }
    }
}

/// One pixel column or row: a run that gets lighter across it and one that gets darker.
type Edge = [Run; 2];

fn luma(pixel: &[u8]) -> i16 {
    (i16::from(pixel[0]) + 2 * i16::from(pixel[1]) + i16::from(pixel[2])) / 4
}

fn step(edge: &mut Edge, change: i16, at: i32) {
    edge[0].step(change >= CONTRAST, at);
    edge[1].step(change <= -CONTRAST, at);
}

/// A divider across `start..end`, empty where two backgrounds meet, and its extent along it.
#[derive(Clone, Copy)]
struct Divider {
    start: i32,
    end: i32,
    from: i32,
    to: i32,
}

/// The panes of a window in `rgba` (`width` pixels per row, `scale` image pixels per point),
/// top-left origin, not overlapping. They leave out dividers and the space above and below a
/// floating card. Empty when the window is a single pane.
pub fn find(rgba: &[u8], width: usize, scale: f32) -> Vec<Rect> {
    let height = (rgba.len() / 4).checked_div(width).unwrap_or(0);
    if height == 0 {
        return Vec::new();
    }
    let image = Image { rgba, width, scale };
    let mut panes = Vec::new();
    cut(&image, [0, 0, width as i32, height as i32], &[], &mut panes);
    if panes.len() < 2 {
        panes.clear();
    }
    panes
}

/// Adds the panes in `region`. `ends` holds where the column dividers beside it start and stop:
/// a panel's border begins at its header.
fn cut(image: &Image, region: Rect, ends: &[i32], panes: &mut Vec<Rect>) {
    let [x0, y0, x1, y1] = region;
    let (w, h) = (x1 - x0, y1 - y0);
    let (corner, header, pane) = (image.px(CORNER), image.px(HEADER), image.px(PANE));
    if w < pane && h < pane {
        return panes.push(region);
    }
    let (columns, rows) = edges(image, region);

    if w >= pane {
        // In a narrow panel a line across is usually a separator between items, so only one
        // where the panel's own border starts or stops counts.
        let wide = w * 2 >= image.width as i32;
        let found = dividers(image, &rows, y0..y1, |at, run| {
            run.from - x0 + x1 - run.to <= corner && (wide || ends.iter().any(|end| (at - end).abs() <= corner))
        });
        if !found.is_empty() {
            for (top, bottom, _) in pieces(&found, y0..y1) {
                cut(image, [x0, top, x1, bottom], ends, panes);
            }
            return;
        }
    }
    if h >= pane {
        let mut found = dividers(image, &columns, x0..x1, |_, run| run.from - y0 + y1 - run.to <= corner);
        if found.is_empty() {
            if let Some(card) = card(image, region, &columns, &rows) {
                panes.push(card);
                let beside = if card[0] - x0 < x1 - card[2] { [card[2], y0, x1, y1] } else { [x0, y0, card[0], y1] };
                return cut(image, beside, ends, panes);
            }
            found = dividers(image, &columns, x0..x1, |_, run| {
                run.from - y0 <= header && y1 - run.to <= header && (run.to - run.from) * 3 >= h * 2
            });
        }
        if !found.is_empty() {
            for (left, right, beside) in pieces(&found, x0..x1) {
                let ends: Vec<i32> =
                    ends.iter().copied().chain(beside.iter().flat_map(|d| [d.from, d.to])).collect();
                cut(image, [left, y0, right, y1], &ends, panes);
            }
            return;
        }
    }
    panes.push(region);
}

/// The edge entering every pixel column and row of `region`.
fn edges(image: &Image, [x0, y0, x1, y1]: Rect) -> (Vec<Edge>, Vec<Edge>) {
    let stride = image.px(STRIDE).max(1) as usize;
    let mut columns = vec![Edge::default(); (x1 - x0) as usize];
    for y in (y0..y1).step_by(stride) {
        let mut before = None;
        for (column, pixel) in columns.iter_mut().zip(image.row(y, x0, x1)) {
            let after = luma(pixel);
            step(column, after - before.unwrap_or(after), y);
            before = Some(after);
        }
    }
    let mut rows = vec![Edge::default(); (y1 - y0) as usize];
    for (row, y) in rows[1..].iter_mut().zip(y0 + 1..) {
        let (above, below) = (image.row(y - 1, x0, x1), image.row(y, x0, x1));
        for (x, (above, below)) in (x0..x1).zip(above.zip(below)).step_by(stride) {
            step(row, luma(below) - luma(above), x);
        }
    }
    (columns, rows)
}

/// A panel floating at the left or right of `region`, at least half as tall, with its border.
/// Whatever it holds stays in one piece.
fn card(image: &Image, [x0, y0, x1, y1]: Rect, columns: &[Edge], rows: &[Edge]) -> Option<Rect> {
    // A zoomed app can have large corner radii and margins even on a 1x display.
    let corner = image.px(CORNER).max((x1 - x0).min(y1 - y0) / 50);
    let pane = image.px(PANE);
    let sides: Vec<(i32, Run)> = (x0..)
        .zip(columns)
        .flat_map(|(at, edge)| edge.iter().map(move |run| (at, *run)))
        .filter(|(_, run)| (run.to - run.from) * 2 >= y1 - y0)
        .collect();
    // This many lines are a grid, and trying every pair would take long.
    if sides.len() > 64 {
        return None;
    }
    // Reuse the horizontal runs. Rescanning the pixels for every candidate pair would
    // stall the overlay on striped backgrounds. Allow for rounded corners at both ends.
    let across = |left: i32, right: i32, y: i32, last: bool| {
        let top = (y - corner).max(y0);
        let bottom = (y + corner).min(y1);
        let band = &rows[(top - y0) as usize..(bottom - y0) as usize];
        let spans = |edge: &Edge| {
            edge.iter().any(|run| run.best > 0 && (run.from - left).abs() <= corner && (right - run.to).abs() <= corner)
        };
        let row = if last { band.iter().rposition(spans) } else { band.iter().position(spans) };
        row.map(|row| top + row as i32)
    };
    for &(left, a) in &sides {
        for &(right, b) in sides.iter().rev() {
            let (at_left, at_right) = (left - x0 <= corner, x1 - right <= corner);
            let beside = if at_left { x1 - right } else { left - x0 };
            if at_left == at_right
                || right - left < pane
                || beside < pane
                || (a.from - b.from).abs() > corner
                || (a.to - b.to).abs() > corner
            {
                continue;
            }
            if let (Some(top), Some(bottom)) = (across(left, right, a.from, false), across(left, right, a.to, true)) {
                return Some([left, top, right, bottom]);
            }
        }
    }
    None
}

/// The dividers among `edges`, which cover `span`. `accept` gets an edge's position and run.
fn dividers(image: &Image, edges: &[Edge], span: Range<i32>, accept: impl Fn(i32, &Run) -> bool) -> Vec<Divider> {
    let gutter = image.px(GUTTER);
    let mut found: Vec<Divider> = Vec::new();
    for (at, edge) in span.clone().zip(edges) {
        if at - span.start < gutter || span.end - at < gutter {
            continue;
        }
        for run in edge.iter().filter(|run| run.best > 0 && accept(at, run)) {
            match found.last_mut() {
                Some(last) if at - last.end <= gutter => {
                    (last.end, last.from, last.to) = (at, last.from.min(run.from), last.to.max(run.to));
                }
                _ => found.push(Divider { start: at, end: at, from: run.from, to: run.to }),
            }
        }
    }
    let pane = image.px(PANE);
    let roomy = |i: usize| {
        let before = if i == 0 { span.start } else { found[i - 1].end };
        let after = found.get(i + 1).map_or(span.end, |next| next.start);
        (found[i].start - before).max(after - found[i].end) >= pane
    };
    (0..found.len()).filter(|&i| roomy(i)).map(|i| found[i]).collect()
}

/// What `dividers` leave of `span`: each piece's start and end, with the dividers beside it.
fn pieces(dividers: &[Divider], span: Range<i32>) -> impl Iterator<Item = (i32, i32, &[Divider])> {
    (0..=dividers.len()).map(move |i| {
        let start = if i == 0 { span.start } else { dividers[i - 1].end };
        let end = dividers.get(i).map_or(span.end, |next| next.start);
        (start, end, &dividers[i.saturating_sub(1)..(i + 1).min(dividers.len())])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: [u8; 3] = [10, 11, 12];
    const LINE: [u8; 3] = [32, 34, 37];
    const TEXT: [u8; 3] = [220, 222, 225];

    struct Canvas {
        rgba: Vec<u8>,
        width: i32,
        seed: u32,
    }

    impl Canvas {
        fn new(width: i32, height: i32, color: [u8; 3]) -> Self {
            let mut canvas = Self { rgba: vec![255; (width * height * 4) as usize], width, seed: 1 };
            canvas.fill([0, 0, width, height], color);
            canvas
        }

        fn paint(&mut self, r: Rect, mut color: impl FnMut(i32, i32) -> [u8; 3]) {
            for y in r[1]..r[3] {
                for x in r[0]..r[2] {
                    let at = ((y * self.width + x) * 4) as usize;
                    self.rgba[at..at + 3].copy_from_slice(&color(x, y));
                }
            }
        }

        fn fill(&mut self, r: Rect, color: [u8; 3]) {
            self.paint(r, |_, _| color);
        }

        fn random(&mut self, below: i32) -> i32 {
            self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            ((self.seed >> 16) % below as u32) as i32
        }

        /// Left-aligned lines of strokes the size of letters. The first is always a tall stem,
        /// the most a line of text can add to a vertical edge.
        fn text(&mut self, r: Rect) {
            for top in (r[1]..r[3] - 14).step_by(24) {
                let right = r[2] - self.random((r[2] - r[0]) / 2);
                self.fill([r[0], top, r[0] + 2, top + 14], TEXT);
                let mut x = r[0] + 7;
                while x + 6 < right {
                    let (height, bar) = (7 + self.random(8), self.random(10));
                    self.fill([x, top + 14 - height, x + 2, top + 14], TEXT);
                    self.fill([x, top + bar, x + 6, top + bar + 2], TEXT);
                    x += 8 + self.random(6);
                }
            }
        }

        /// The outline of a card with its corners cut by `radius`.
        fn card(&mut self, [x0, y0, x1, y1]: Rect, radius: i32, color: [u8; 3]) {
            self.fill([x0 + radius, y0, x1 - radius, y0 + 1], color);
            self.fill([x0 + radius, y1 - 1, x1 - radius, y1], color);
            self.fill([x0, y0 + radius, x0 + 1, y1 - radius], color);
            self.fill([x1 - 1, y0 + radius, x1, y1 - radius], color);
        }

        fn doubled(&self) -> Self {
            let height = self.rgba.len() as i32 / 4 / self.width;
            let mut canvas = Self::new(self.width * 2, height * 2, DARK);
            canvas.paint([0, 0, self.width * 2, height * 2], |x, y| {
                let at = ((y / 2 * self.width + x / 2) * 4) as usize;
                [self.rgba[at], self.rgba[at + 1], self.rgba[at + 2]]
            });
            canvas
        }

        fn panes(&self, scale: f32) -> Vec<Rect> {
            find(&self.rgba, self.width as usize, scale)
        }
    }

    /// A dark chat window: a sidebar behind a one-pixel divider and a conversation.
    fn chat() -> Canvas {
        let mut canvas = Canvas::new(2000, 1133, DARK);
        canvas.fill([0, 0, 466, 1133], [13, 14, 16]);
        canvas.fill([466, 0, 467, 1133], LINE);
        canvas.fill([12, 300, 454, 340], [30, 31, 34]);
        canvas.text([40, 100, 440, 1100]);
        canvas.text([500, 30, 900, 60]);
        canvas.text([560, 120, 1500, 860]);
        canvas.card([540, 900, 1530, 1080], 20, LINE);
        canvas.text([570, 930, 1400, 1000]);
        canvas
    }

    /// The same window with a rounded card at its right, on nearly the same background, that
    /// ends well above the bottom and has separators across its whole width.
    fn chat_with_card() -> Canvas {
        let mut canvas = chat();
        canvas.fill([1604, 104, 1983, 889], [11, 12, 13]);
        canvas.card([1603, 87, 1984, 906], 17, LINE);
        for y in [140, 308, 855] {
            canvas.fill([1604, y, 1983, y + 1], LINE);
            canvas.fill([1620, y + 10, 1650, y + 40], TEXT);
        }
        canvas.text([1660, 320, 1960, 840]);
        canvas
    }

    #[test]
    fn finds_a_floating_card_whole_beside_the_columns() {
        let panes = [[0, 0, 466, 1133], [1603, 87, 1984, 906], [467, 0, 1603, 1133]];
        assert_eq!(chat_with_card().panes(1.), panes);
        let large = chat_with_card().doubled();
        for scale in [1., 2.] {
            assert_eq!(large.panes(scale), panes.map(|r| r.map(|v| v * 2)));
        }
    }

    #[test]
    fn finds_a_card_at_either_side_that_nearly_reaches_the_bottom() {
        let mut canvas = Canvas::new(1400, 900, DARK);
        canvas.card([10, 60, 310, 890], 12, LINE);
        canvas.card([1090, 60, 1390, 890], 12, LINE);
        assert_eq!(canvas.panes(1.), [[10, 60, 310, 890], [1090, 60, 1390, 890], [310, 0, 1090, 900]]);
    }

    #[test]
    fn finds_a_panel_under_a_header_without_a_line() {
        let mut canvas = chat();
        canvas.fill([1603, 99, 1604, 1133], LINE);
        canvas.fill([1615, 87, 2000, 88], LINE);
        for y in [240, 420, 600, 780] {
            canvas.fill([1604, y, 2000, y + 1], LINE);
        }
        assert_eq!(
            canvas.panes(1.),
            [[0, 0, 466, 1133], [467, 0, 1603, 1133], [1604, 0, 2000, 87], [1604, 88, 2000, 1133]]
        );
    }

    #[test]
    fn backgrounds_that_meet_without_a_line_are_a_divider() {
        let mut canvas = Canvas::new(1200, 800, [250, 250, 250]);
        canvas.fill([0, 0, 260, 800], [246, 246, 247]);
        // A selected row reaches the divider and reverses its contrast.
        canvas.fill([0, 300, 260, 330], [255, 255, 255]);
        assert_eq!(canvas.panes(1.), [[0, 0, 260, 800], [260, 0, 1200, 800]]);
    }

    #[test]
    fn cuts_nested_panes() {
        // An editor: title bar, files, two editors above a terminal, status bar.
        let mut canvas = Canvas::new(1600, 1000, DARK);
        canvas.fill([0, 40, 1600, 41], LINE);
        canvas.fill([0, 975, 1600, 976], LINE);
        canvas.fill([300, 41, 301, 975], LINE);
        canvas.fill([301, 700, 1600, 701], LINE);
        canvas.fill([950, 41, 951, 700], LINE);
        canvas.text([320, 60, 900, 680]);
        assert_eq!(
            canvas.panes(1.),
            [
                [0, 0, 1600, 40],
                [0, 41, 300, 975],
                [301, 41, 950, 700],
                [951, 41, 1600, 700],
                [301, 701, 1600, 975],
                [0, 976, 1600, 1000],
            ]
        );
    }

    #[test]
    fn text_cards_and_list_rows_are_not_panes() {
        let mut canvas = Canvas::new(1200, 800, DARK);
        canvas.text([20, 20, 1180, 780]);
        assert!(canvas.panes(1.).is_empty());

        // Cards in the content, a short one at the side, and a tall one missing its bottom.
        for card in [[200, 150, 1000, 650], [20, 100, 1180, 600], [880, 100, 1184, 420], [880, 100, 1184, 810]] {
            let mut canvas = Canvas::new(1200, 820, DARK);
            canvas.card(card, 12, LINE);
            canvas.fill([0, 660, 1200, 820], DARK);
            assert!(canvas.panes(1.).is_empty(), "{card:?}");
        }

        let mut canvas = Canvas::new(1200, 800, DARK);
        for y in (0..800).step_by(44) {
            canvas.fill([0, y, 1200, y + 1], LINE);
        }
        assert!(canvas.panes(1.).is_empty());
    }

    #[test]
    fn gradients_and_noise_are_not_panes() {
        let mut canvas = Canvas::new(1200, 800, DARK);
        canvas.paint([0, 0, 1200, 800], |x, y| [(x / 5) as u8, (y / 4) as u8, ((x + y) / 8) as u8]);
        assert!(canvas.panes(1.).is_empty());

        let noise: Vec<u8> = (0..1200 * 800).map(|_| canvas.random(256) as u8).collect();
        canvas.paint([0, 0, 1200, 800], |x, y| [noise[(y * 1200 + x) as usize]; 3]);
        assert!(canvas.panes(1.).is_empty());
    }

    #[test]
    fn tiny_and_empty_windows_have_no_panes() {
        assert!(find(&[], 0, 2.).is_empty());
        assert!(find(&[], 300, 1.).is_empty());
        assert!(find(&[255; 12], 300, 1.).is_empty());
        assert!(Canvas::new(1, 1, DARK).panes(2.).is_empty());
        assert!(Canvas::new(400, 1, DARK).panes(2.).is_empty());
    }
}
