//! The editors' shared feel without JUCE: edge auto-scroll, view stacks and glides, zoom anchors,
//! selection history, kept labels, the overview strip, the zoom drags and the small gesture maths.
//! Port of `src/core/EditorFeel.h` and the view maths of `src/core/EditorGestures.h`.

use std::collections::VecDeque;

// --- edge auto-scroll -------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Law {
    /// The Pattern layout: FL Studio's measured law.
    #[default]
    Fl,
    /// The Clip-launch and Simple layouts: the Live / Logic-like law.
    Smooth,
}

/// FL Studio 2026: px past the editor's edge (negative: inside) → px per second.
pub const FL_TABLE: [(f64, f64); 11] = [
    (-2.0, 0.0),
    (0.0, 20.0),
    (1.0, 41.0),
    (3.0, 62.0),
    (8.0, 114.0),
    (20.0, 223.0),
    (40.0, 410.0),
    (80.0, 775.0),
    (150.0, 1319.0),
    (250.0, 1927.0),
    (400.0, 2167.0),
];

/// FL's speed `past` px beyond the edge: 0 from 2 px inside, the measured points joined by lines, and past
/// the last point the last segment's slope.
pub fn fl_speed(past: f64) -> f64 {
    let n = FL_TABLE.len();
    if past <= FL_TABLE[0].0 {
        return 0.0;
    }
    for i in 1..n {
        if past <= FL_TABLE[i].0 {
            let (ap, av) = FL_TABLE[i - 1];
            let (bp, bv) = FL_TABLE[i];
            return av + (bv - av) * (past - ap) / (bp - ap);
        }
    }
    let (ap, av) = FL_TABLE[n - 2];
    let (bp, bv) = FL_TABLE[n - 1];
    bv + (bv - av) * (past - bp) / (bp - ap)
}

pub const SMOOTH_ZONE: f64 = 24.0;
pub const SMOOTH_SLOWEST: f64 = 0.5;
pub const SMOOTH_FASTEST: f64 = 4.0;

/// The Live / Logic-like speed: 0 before the zone; 0.5 to 4 screens a second, eased, flat beyond.
pub fn smooth_speed(past: f64, view_px: f64, zone: f64) -> f64 {
    if zone <= 0.0 || view_px <= 0.0 || past <= -zone {
        return 0.0;
    }
    let depth = ((past + zone) / (3.0 * zone)).clamp(0.0, 1.0);
    view_px * (SMOOTH_SLOWEST + (SMOOTH_FASTEST - SMOOTH_SLOWEST) * depth * depth)
}

/// The signed speed along one axis (px/s) for the pointer at `pos` in a view spanning `[lo, hi)`.
pub fn axis_speed(law: Law, pos: f64, lo: f64, hi: f64) -> f64 {
    if hi <= lo {
        return 0.0;
    }
    let view = hi - lo;
    let past_high = pos - (hi - 1.0);
    let past_low = lo - pos;
    let speed = |past: f64| if law == Law::Fl { fl_speed(past) } else { smooth_speed(past, view, SMOOTH_ZONE) };
    let up = speed(past_high);
    let down = speed(past_low);
    if up > 0.0 && down > 0.0 {
        return if past_high >= past_low { up } else { -down };
    }
    if up > 0.0 {
        up
    } else if down > 0.0 {
        -down
    } else {
        0.0
    }
}

/// The smallest whole number of component px that is also whole at `scale`; at most 4.
pub fn whole_quantum(scale: f64) -> i32 {
    for q in 1..=4 {
        let p = q as f64 * scale;
        if (p - p.round()).abs() < 0.01 {
            return q;
        }
    }
    1
}

/// One drag's edge scroll, stepped frame by frame.
#[derive(Clone, Debug)]
pub struct Scroller {
    last_ms: f64,
    carry_x: f64,
    carry_y: f64,
    held: bool,
}

impl Default for Scroller {
    fn default() -> Self {
        Self { last_ms: -1.0, carry_x: 0.0, carry_y: 0.0, held: false }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollStep {
    /// Component px to scroll by this frame (multiples of the quantum).
    pub dx: f64,
    pub dy: f64,
    /// The pointer is in a scroll spot: keep the frames coming.
    pub running: bool,
}

impl Scroller {
    pub const MAX_STEP_MS: f64 = 50.0;

    pub fn update(
        &mut self,
        now_ms: f64,
        x: f64,
        y: f64,
        left: f64,
        top: f64,
        right: f64,
        bottom: f64,
        can_x: bool,
        can_y: bool,
        law: Law,
        quantum: f64,
    ) -> ScrollStep {
        let mut out = ScrollStep::default();
        let mut vx = if can_x { axis_speed(law, x, left, right) } else { 0.0 };
        let mut vy = if can_y { axis_speed(law, y, top, bottom) } else { 0.0 };
        if self.held {
            if vx == 0.0 && vy == 0.0 {
                self.held = false;
            }
            vx = 0.0;
            vy = 0.0;
        }
        if vx == 0.0 && vy == 0.0 {
            self.last_ms = -1.0;
            self.carry_x = 0.0;
            self.carry_y = 0.0;
            return out;
        }
        out.running = true;
        let dt = if self.last_ms < 0.0 { 0.0 } else { (now_ms - self.last_ms).clamp(0.0, Self::MAX_STEP_MS) / 1000.0 };
        self.last_ms = now_ms;
        let q = quantum.max(1.0);
        let mut whole = |carry: &mut f64, v: f64, seconds: f64| {
            *carry += v * seconds;
            let steps = if *carry >= 0.0 { (*carry / q).floor() } else { (*carry / q).ceil() };
            *carry -= steps * q;
            steps * q
        };
        out.dx = whole(&mut self.carry_x, vx, dt);
        out.dy = whole(&mut self.carry_y, vy, dt);
        if vx == 0.0 {
            self.carry_x = 0.0;
        }
        if vy == 0.0 {
            self.carry_y = 0.0;
        }
        out
    }

    pub fn stop(&mut self) {
        self.last_ms = -1.0;
        self.carry_x = 0.0;
        self.carry_y = 0.0;
        self.held = false;
    }

    /// Esc: no scroll until the pointer is back inside the view.
    pub fn hold(&mut self) {
        self.stop();
        self.held = true;
    }

    pub fn is_held(&self) -> bool {
        self.held
    }
    pub fn is_running(&self) -> bool {
        self.last_ms >= 0.0
    }
}

/// The pointer kept inside `[lo, hi)` for laying out the dragged item.
pub fn clamp_into(pos: f64, lo: f64, hi: f64) -> f64 {
    if hi <= lo {
        lo
    } else {
        pos.clamp(lo, hi - 1.0)
    }
}

// --- view stack -------------------------------------------------------------------------------

/// One editor view: horizontal scroll and zoom, and the vertical scroll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub scroll: f64,
    pub pixels_per_unit: f64,
    pub scroll_y: f64,
}

impl Default for View {
    fn default() -> Self {
        Self { scroll: 0.0, pixels_per_unit: 1.0, scroll_y: 0.0 }
    }
}

impl View {
    pub fn visible_end(&self, width_px: f64) -> f64 {
        self.scroll + width_px / self.pixels_per_unit
    }
}

pub fn same(a: View, b: View) -> bool {
    let approx = |x: f64, y: f64| (x - y).abs() <= 1e-6 * 1.0f64.max(x.abs()).max(y.abs());
    approx(a.scroll, b.scroll) && approx(a.pixels_per_unit, b.pixels_per_unit) && (a.scroll_y - b.scroll_y).abs() < 0.5
}

/// The "Zoom to selection" / "Previous view" stack.
#[derive(Clone, Debug, Default)]
pub struct ViewStack {
    entries: VecDeque<(View, View)>,
}

impl ViewStack {
    pub const MAX_DEPTH: usize = 16;

    /// Pressed again while the view is the one it zoomed to: back to the view before.
    pub fn toggle(&mut self, current: View, target: View) -> View {
        if let Some(&(before, after)) = self.entries.back() {
            if same(current, after) {
                self.entries.pop_back();
                return before;
            }
        }
        self.entries.push_back((current, target));
        if self.entries.len() > Self::MAX_DEPTH {
            self.entries.pop_front();
        }
        target
    }

    /// The target view, kept for "Previous view", without going back when pressed again.
    pub fn push(&mut self, current: View, target: View) -> View {
        if !same(current, target) {
            self.entries.push_back((current, target));
            if self.entries.len() > Self::MAX_DEPTH {
                self.entries.pop_front();
            }
        }
        target
    }

    pub fn back(&mut self) -> Option<View> {
        self.entries.pop_back().map(|(before, _)| before)
    }

    pub fn depth(&self) -> usize {
        self.entries.len()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

// --- glide ------------------------------------------------------------------------------------

pub const ZOOM_MS: f64 = 150.0;

/// Ease-out cubic: fast start, gentle landing.
pub fn ease_out(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let u = 1.0 - t;
    1.0 - u * u * u
}

/// The view `e` (0..1) of the way from `a` to `b` in a view `width_px` wide.
pub fn between(a: View, b: View, e: f64, width_px: f64) -> View {
    let e = e.clamp(0.0, 1.0);
    if width_px <= 0.0 {
        return if e < 1.0 { a } else { b };
    }
    let start = a.scroll + (b.scroll - a.scroll) * e;
    let end = a.visible_end(width_px) + (b.visible_end(width_px) - a.visible_end(width_px)) * e;
    View {
        scroll: start,
        pixels_per_unit: if end > start { width_px / (end - start) } else { b.pixels_per_unit },
        scroll_y: a.scroll_y + (b.scroll_y - a.scroll_y) * e,
    }
}

/// A running view glide.
#[derive(Clone, Copy, Debug, Default)]
pub struct Glide {
    pub from: View,
    pub to: View,
    pub start_ms: f64,
    pub duration_ms: f64,
    pub width_px: f64,
    pub running: bool,
}

impl Glide {
    pub fn start(&mut self, a: View, b: View, now_ms: f64, width: f64, ms: f64) {
        self.from = a;
        self.to = b;
        self.start_ms = now_ms;
        self.width_px = width;
        self.duration_ms = ms;
        self.running = !same(a, b) && ms > 0.0;
    }

    pub fn at(&self, now_ms: f64) -> View {
        if !self.running {
            return self.to;
        }
        between(self.from, self.to, ease_out((now_ms - self.start_ms) / self.duration_ms), self.width_px)
    }

    pub fn done(&self, now_ms: f64) -> bool {
        !self.running || now_ms - self.start_ms >= self.duration_ms
    }
}

// --- zoom anchor ------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnchorSource {
    #[default]
    Pointer,
    Keys,
}

/// The anchor of a zoom step, in px from the view's left edge.
pub fn anchor_px(
    source: AnchorSource,
    pointer_px: f64,
    view_width_px: f64,
    playing: bool,
    playhead_px: Option<f64>,
    selection_centre_px: Option<f64>,
) -> f64 {
    let on_screen = |x: Option<f64>| x.map(|v| (0.0..=view_width_px).contains(&v)).unwrap_or(false);
    if source == AnchorSource::Pointer {
        return pointer_px;
    }
    if playing && on_screen(playhead_px) {
        return playhead_px.unwrap();
    }
    if on_screen(selection_centre_px) {
        return selection_centre_px.unwrap();
    }
    view_width_px * 0.5
}

/// FL 2026's zoom-key anchor: the pointer over the view, else the left edge.
pub fn fl_key_anchor_px(pointer_px: Option<f64>, view_width_px: f64) -> f64 {
    match pointer_px {
        Some(p) if (0.0..=view_width_px).contains(&p) => p,
        _ => 0.0,
    }
}

/// The new scroll after zooming from `old_ppu` to `new_ppu` around `anchor` px.
pub fn scroll_for(scroll: f64, old_ppu: f64, new_ppu: f64, anchor: f64) -> f64 {
    let unit = scroll + anchor / old_ppu;
    (unit - anchor / new_ppu).max(0.0)
}

// --- selection history ------------------------------------------------------------------------

/// The last selections a click replaced or cleared.
#[derive(Clone, Debug, Default)]
pub struct SelectionHistory {
    past: VecDeque<Vec<usize>>,
    pub restoring: bool,
}

impl SelectionHistory {
    pub const KEEP: usize = 8;

    pub fn changed(&mut self, before: &[usize], after: &[usize]) {
        if before.is_empty() || before == after || self.restoring {
            return;
        }
        if self.past.back().map(|b| b.as_slice()) == Some(before) {
            return;
        }
        self.past.push_back(before.to_vec());
        if self.past.len() > Self::KEEP {
            self.past.pop_front();
        }
    }

    pub fn restore(&mut self, current: &[usize]) -> Option<Vec<usize>> {
        while self.past.back().map(|b| b.as_slice()) == Some(current) {
            self.past.pop_back();
        }
        self.past.pop_back()
    }

    pub fn size(&self) -> usize {
        self.past.len()
    }

    pub fn clear(&mut self) {
        self.past.clear();
    }
}

// --- kept labels ------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LabelPlace {
    pub left: f64,
    pub width: f64,
    pub held: bool,
}

pub const LABEL_INSET: f64 = 3.0;

/// The label of a clip spanning `[clip_left, clip_right)` px in a view whose clips start at `view_left`.
pub fn label_place(clip_left: f64, clip_right: f64, view_left: f64, keep: bool) -> LabelPlace {
    let held = keep && clip_left < view_left && clip_right > view_left;
    let left = if held { view_left } else { clip_left };
    LabelPlace { left, width: (clip_right - left).max(0.0), held }
}

// --- overview strip ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverviewGrab {
    #[default]
    None,
    Move,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverviewWindow {
    pub start: f64,
    pub length: f64,
}

impl Default for OverviewWindow {
    fn default() -> Self {
        Self { start: 0.0, length: 1.0 }
    }
}

/// What a press at `x` grabs: an edge (zooms), the window (scrolls) or nothing (jumps).
pub fn overview_grab_at(x: f64, width: f64, total: f64, w: OverviewWindow, edge_pixels: f64) -> OverviewGrab {
    if total <= 0.0 || width <= 0.0 {
        return OverviewGrab::None;
    }
    let x0 = w.start / total * width;
    let x1 = (w.start + w.length) / total * width;
    let edge = edge_pixels.min(((x1 - x0) / 3.0).max(1.0));
    if (x - x0).abs() <= edge {
        return OverviewGrab::Left;
    }
    if (x - x1).abs() <= edge {
        return OverviewGrab::Right;
    }
    if x > x0 && x < x1 {
        return OverviewGrab::Move;
    }
    OverviewGrab::None
}

/// The window after dragging `grab` by `dx` pixels from `from`.
pub fn overview_drag(grab: OverviewGrab, from: OverviewWindow, dx: f64, width: f64, total: f64, min_length: f64) -> OverviewWindow {
    if width <= 0.0 || total <= 0.0 {
        return from;
    }
    let d = dx / width * total;
    let mut w = from;
    match grab {
        OverviewGrab::None | OverviewGrab::Move => {
            w.start = (from.start + d).clamp(0.0, (total - from.length).max(0.0));
        }
        OverviewGrab::Left => {
            let end = from.start + from.length;
            w.start = (from.start + d).clamp(0.0, (end - min_length).max(0.0));
            w.length = end - w.start;
        }
        OverviewGrab::Right => {
            w.length = (from.length + d).clamp(min_length, (total - from.start).max(min_length));
        }
    }
    w
}

/// The window centred on content position `at`.
pub fn overview_centred_on(at: f64, w: OverviewWindow, total: f64) -> OverviewWindow {
    OverviewWindow { start: (at - w.length / 2.0).clamp(0.0, (total - w.length).max(0.0)), length: w.length }
}

/// A press outside the window moves nothing until the mouse travelled the slop.
pub fn overview_press_becomes_drag(dx: f64, dy: f64, slop_pixels: f64) -> bool {
    dx * dx + dy * dy >= slop_pixels * slop_pixels
}

// --- zoom drags -------------------------------------------------------------------------------

pub const MIN_KEY_HEIGHT: i32 = 6;
pub const MAX_KEY_HEIGHT: i32 = 116;

/// The vertical zoom drag (Ctrl+middle-drag on the notes, middle-drag on the keyboard).
#[derive(Clone, Copy, Debug, Default)]
pub struct HeightZoomDrag {
    pub travel: f64,
    pub last_y: i32,
}

impl HeightZoomDrag {
    pub fn begin(&mut self, y: i32) {
        self.travel = 0.0;
        self.last_y = y;
    }
    pub fn move_by(&mut self, y: i32, fine: bool) {
        self.travel += (self.last_y - y) as f64 * if fine { 1.0 } else { 4.0 };
        self.last_y = y;
    }
    pub fn levels(&self) -> i32 {
        (self.travel / 16.0).round() as i32
    }
    pub fn height(&self, start_height: i32, lo: i32, hi: i32) -> i32 {
        (start_height + 2 * self.levels()).clamp(lo, hi)
    }
}

/// The horizontal zoom drag of FL's time scroll bar.
#[derive(Clone, Copy, Debug, Default)]
pub struct SpanZoomDrag {
    pub start_span: f64,
    pub span: f64,
    pub centre: f64,
    pub up: f64,
    pub last_x: i32,
    pub last_y: i32,
}

impl SpanZoomDrag {
    pub fn begin(&mut self, visible_span: f64, view_centre: f64, x: i32, y: i32) {
        self.start_span = visible_span.max(1.0e-9);
        self.span = self.start_span;
        self.centre = view_centre;
        self.up = 0.0;
        self.last_x = x;
        self.last_y = y;
    }
    pub fn move_by(&mut self, x: i32, y: i32, ctrl: bool) {
        self.up += ((self.last_y - y) as f64).clamp(-32.0, 32.0);
        self.span = self.start_span * 2.0f64.powf(-self.up * 0.01);
        if !ctrl {
            self.centre += (x - self.last_x) as f64 * self.span * 0.5 * 0.01;
        }
        self.centre = self.centre.max(0.0);
        self.last_x = x;
        self.last_y = y;
    }
}

// --- small gesture maths ----------------------------------------------------------------------

/// Value on the straight line from `(x0, v0)` to `(x1, v1)` at `x`, clamped to 0..1.
pub fn line_value(x0: f64, v0: f64, x1: f64, v1: f64, x: f64) -> f64 {
    if x1 == x0 {
        return v1.clamp(0.0, 1.0);
    }
    let t = (x - x0) / (x1 - x0);
    (v0 + (v1 - v0) * t).clamp(0.0, 1.0)
}

/// FL's Piano roll keyboard: soft at the key's base, full at its tip, 1/127 at least.
pub fn key_click_velocity(along: f64, length: f64) -> f32 {
    if length <= 0.0 {
        return 0.8;
    }
    ((along + 1.0) / length).clamp(1.0 / 127.0, 1.0) as f32
}

/// Whether the Piano roll sounds a note the mouse places, drags, resizes or edits.
pub fn previews_edited_note(playing: bool, preview_while_playing: bool) -> bool {
    !playing || preview_while_playing
}

/// A press on an existing note sounds it only for a grab of an unselected note (a move).
pub fn previews_grabbed_note(resize_edge: bool, was_selected: bool) -> bool {
    !resize_edge && !was_selected
}

/// Alt+wheel over a note: the property moves by 4/127 per notch (Ctrl+Alt: 1/127), clamped to 0..1.
pub fn wheel_step_value(value: f64, delta_y: f64, fine: bool) -> f64 {
    if delta_y == 0.0 {
        return value;
    }
    let step = if fine { 1.0 } else { 4.0 } / 127.0;
    (value + if delta_y > 0.0 { step } else { -step }).clamp(0.0, 1.0)
}

/// Font height for the keyboard and note labels.
pub fn label_height(row_height: i32) -> f32 {
    ((row_height as f32) * 0.72).clamp(9.0, 13.0)
}

/// Whether a note label fits: the row tall enough and the note wide enough for "C#5".
pub fn note_label_fits(width_pixels: f64, row_height: i32) -> bool {
    row_height >= 9 && width_pixels >= 3.0 * label_height(row_height) as f64
}

/// FL 2026: a double click within 500 ms and 6 px.
pub fn is_double_click(last_ms: u32, now_ms: u32, distance_pixels: f64, window_ms: u32, max_pixels: f64) -> bool {
    last_ms != 0 && now_ms.wrapping_sub(last_ms) < window_ms && distance_pixels < max_pixels
}

/// A double right-click sweep: the first clip crossed decides the state, each is touched once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MuteSweep {
    pub decided: bool,
    pub target: bool,
}

impl MuteSweep {
    pub fn touch(&mut self, clip_muted: bool) -> bool {
        if !self.decided {
            self.target = !clip_muted;
            self.decided = true;
        }
        self.target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_speed_tables() {
        assert_eq!(fl_speed(-2.0), 0.0);
        assert_eq!(fl_speed(0.0), 20.0);
        assert!((fl_speed(0.5) - 30.5).abs() < 1e-9);
        assert!(fl_speed(500.0) > fl_speed(400.0));
        assert_eq!(smooth_speed(-30.0, 800.0, SMOOTH_ZONE), 0.0);
        assert!(smooth_speed(-10.0, 800.0, SMOOTH_ZONE) > 0.0);
        assert!(smooth_speed(50.0, 800.0, SMOOTH_ZONE) > smooth_speed(0.0, 800.0, SMOOTH_ZONE));
    }

    #[test]
    fn axis_speed_directions() {
        assert_eq!(axis_speed(Law::Fl, 50.0, 0.0, 100.0), 0.0);
        assert!(axis_speed(Law::Fl, 120.0, 0.0, 100.0) > 0.0);
        assert!(axis_speed(Law::Fl, -20.0, 0.0, 100.0) < 0.0);
        assert_eq!(axis_speed(Law::Fl, 50.0, 10.0, 10.0), 0.0);
    }

    #[test]
    fn scroller_quantises_and_starts_on_the_second_frame() {
        let mut s = Scroller::default();
        let first = s.update(1000.0, 200.0, 50.0, 0.0, 0.0, 100.0, 100.0, true, true, Law::Fl, 4.0);
        assert!(first.running && first.dx == 0.0 && first.dy == 0.0); // only starts the clock
        let second = s.update(1016.0, 200.0, 50.0, 0.0, 0.0, 100.0, 100.0, true, true, Law::Fl, 4.0);
        assert!(second.dx > 0.0 && second.dx % 4.0 == 0.0);
        let inside = s.update(1032.0, 50.0, 50.0, 0.0, 0.0, 100.0, 100.0, true, true, Law::Fl, 4.0);
        assert!(!inside.running);
        assert_eq!(clamp_into(120.0, 0.0, 100.0), 99.0);
    }

    #[test]
    fn view_stack_toggles_and_goes_back() {
        let a = View { scroll: 0.0, pixels_per_unit: 1.0, scroll_y: 0.0 };
        let b = View { scroll: 100.0, pixels_per_unit: 2.0, scroll_y: 10.0 };
        let mut stack = ViewStack::default();
        assert_eq!(stack.toggle(a, b), b);
        assert_eq!(stack.depth(), 1);
        assert_eq!(stack.toggle(b, View { scroll: 300.0, ..b }), a); // pressed again: back
        assert_eq!(stack.depth(), 0);
        stack.push(a, b);
        assert_eq!(stack.back(), Some(a));
        assert_eq!(stack.back(), None);
    }

    #[test]
    fn glide_lands_on_the_target() {
        let a = View::default();
        let b = View { scroll: 400.0, pixels_per_unit: 2.0, scroll_y: 20.0 };
        let mut g = Glide::default();
        g.start(a, b, 0.0, 800.0, 150.0);
        assert!(g.running);
        assert_eq!(g.at(150.0), b);
        assert!(g.done(150.0));
        assert!(between(a, b, 0.5, 800.0).scroll > 0.0);
    }

    #[test]
    fn zoom_anchor_and_scroll() {
        assert_eq!(anchor_px(AnchorSource::Pointer, 42.0, 800.0, false, None, None), 42.0);
        assert_eq!(anchor_px(AnchorSource::Keys, 42.0, 800.0, false, None, None), 400.0);
        assert_eq!(anchor_px(AnchorSource::Keys, 42.0, 800.0, true, Some(100.0), None), 100.0);
        assert_eq!(fl_key_anchor_px(Some(42.0), 800.0), 42.0);
        assert_eq!(fl_key_anchor_px(Some(-1.0), 800.0), 0.0);
        // the unit under the anchor stays there
        let old = 1.0;
        let new = 2.0;
        let scroll = scroll_for(100.0, old, new, 200.0);
        assert!((scroll + 200.0 / new - (100.0 + 200.0 / old)).abs() < 1e-9);
    }

    #[test]
    fn selection_history_keeps_eight() {
        let mut h = SelectionHistory::default();
        h.changed(&[1], &[2]);
        assert_eq!(h.restore(&[2]), Some(vec![1]));
        assert_eq!(h.restore(&[2]), None);
        for i in 0..10 {
            h.changed(&[i], &[i + 1]);
        }
        assert_eq!(h.size(), SelectionHistory::KEEP);
        h.restoring = true;
        h.changed(&[99], &[100]);
        assert_eq!(h.size(), SelectionHistory::KEEP);
    }

    #[test]
    fn overview_grabs_and_drags() {
        let w = OverviewWindow { start: 100.0, length: 200.0 };
        assert_eq!(overview_grab_at(80.0, 800.0, 1000.0, w, 5.0), OverviewGrab::Left);
        assert_eq!(overview_grab_at(240.0, 800.0, 1000.0, w, 5.0), OverviewGrab::Right);
        assert_eq!(overview_grab_at(160.0, 800.0, 1000.0, w, 5.0), OverviewGrab::Move);
        assert_eq!(overview_grab_at(500.0, 800.0, 1000.0, w, 5.0), OverviewGrab::None);
        let moved = overview_drag(OverviewGrab::Move, w, 80.0, 800.0, 1000.0, 10.0);
        assert_eq!(moved.start, 200.0);
        assert!(overview_press_becomes_drag(5.0, 0.0, 4.0));
        assert!(!overview_press_becomes_drag(2.0, 2.0, 4.0));
        assert_eq!(overview_centred_on(500.0, w, 1000.0).start, 400.0);
    }

    #[test]
    fn zoom_drags() {
        let mut h = HeightZoomDrag::default();
        h.begin(100);
        h.move_by(84, false); // 16 px up = 4 levels = 8 px
        assert_eq!(h.levels(), 4);
        assert_eq!(h.height(18, MIN_KEY_HEIGHT, MAX_KEY_HEIGHT), 26);
        let mut s = SpanZoomDrag::default();
        s.begin(400.0, 200.0, 10, 10);
        s.move_by(10, -30, true); // 40 px up in one move, clamped to 32 (EditorGestures.h): span × 2^(-0.32)
        assert!((s.span - 400.0 * 2.0f64.powf(-0.32)).abs() < 1e-9);
        s.move_by(10, -38, true); // 8 more px up: -0.4 in all
        assert!((s.span - 400.0 * 2.0f64.powf(-0.4)).abs() < 1e-9);
        assert_eq!(s.centre, 200.0);
    }

    #[test]
    fn labels_and_values() {
        assert_eq!(line_value(0.0, 0.0, 10.0, 1.0, 5.0), 0.5);
        assert_eq!(line_value(0.0, 0.0, 0.0, 2.0, 5.0), 1.0);
        assert!((key_click_velocity(0.0, 10.0) - 0.1).abs() < 1e-6);
        assert_eq!(key_click_velocity(20.0, 10.0), 1.0);
        assert!(previews_edited_note(false, false));
        assert!(!previews_edited_note(true, false));
        assert!(previews_edited_note(true, true));
        assert!(previews_grabbed_note(false, false));
        assert!(!previews_grabbed_note(true, false));
        assert!(!previews_grabbed_note(false, true));
        assert!((wheel_step_value(0.5, 1.0, false) - (0.5 + 4.0 / 127.0)).abs() < 1e-9);
        assert!((label_height(18) - 12.96).abs() < 1e-4);
        assert!(note_label_fits(50.0, 18));
        assert!(!note_label_fits(10.0, 18));
        assert_eq!(label_place(10.0, 100.0, 50.0, true).left, 50.0);
        assert!(label_place(10.0, 100.0, 50.0, true).held);
    }

    #[test]
    fn double_click_and_mute_sweep() {
        assert!(is_double_click(1000, 1200, 2.0, 500, 6.0));
        assert!(!is_double_click(1000, 1600, 2.0, 500, 6.0));
        assert!(!is_double_click(0, 10, 2.0, 500, 6.0));
        let mut m = MuteSweep::default();
        assert!(m.touch(false)); // the first unmuted clip: mute
        assert!(m.touch(true));
        let mut u = MuteSweep::default();
        assert!(!u.touch(true)); // the first muted clip: unmute
        assert!(!u.touch(false));
    }
}
