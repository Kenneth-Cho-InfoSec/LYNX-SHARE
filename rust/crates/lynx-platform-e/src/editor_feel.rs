//! Port of `src/core/EditorFeel.h` (round 190qe): the editors' drag and view helpers. No JUCE; the
//! Playlist, the Piano roll, the event editor and the Clip-launch grid keep their widgets.
//!
//! Tests from `tests/Feel190qeTests.inc`. The cross-check against `gesture::zoomAnchored` lives in
//! `lynx-ui-j` (that module is not a dependency of this crate).

pub mod edgescroll {
    use std::sync::atomic::{AtomicBool, Ordering};
    /// Which law the edge scroll follows.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Law {
        /// The Pattern layout: FL Studio's measured law.
        Fl,
        /// The Clip-launch and Simple layouts: the Live / Logic-like law.
        Smooth,
    }

    /// FL Studio 2026's measured points: px past the editor's edge (negative: inside) -> px per second.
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

    /// FL's speed `past` px beyond the edge: 0 from 2 px inside, the measured points joined by lines,
    /// and past the last point the last segment's slope (FL showed no hard cap).
    pub fn fl_speed(past: f64) -> f64 {
        let n = FL_TABLE.len();
        if !(past > FL_TABLE[0].0) {
            return 0.0;
        }
        for i in 1..n {
            if past <= FL_TABLE[i].0 {
                let (ax, ay) = FL_TABLE[i - 1];
                let (bx, by) = FL_TABLE[i];
                return ay + (by - ay) * (past - ax) / (bx - ax);
            }
        }
        let (ax, ay) = FL_TABLE[n - 2];
        let (bx, by) = FL_TABLE[n - 1];
        by + (by - ay) * (past - bx) / (bx - ax)
    }

    /// px inside the edge (component px: x the UI scale).
    pub const SMOOTH_ZONE: f64 = 24.0;
    /// Screens a second.
    pub const SMOOTH_SLOWEST: f64 = 0.5;
    pub const SMOOTH_FASTEST: f64 = 4.0;

    /// The Live / Logic-like speed with the standard 24 px zone.
    pub fn smooth_speed(past: f64, view_px: f64) -> f64 {
        smooth_speed_zoned(past, view_px, SMOOTH_ZONE)
    }

    /// The Live / Logic-like speed: 0 before the zone; from 0.5 screen/s where it starts to 4 screens/s
    /// at two zones past the edge, eased (slow near the edge, where one aims), flat beyond.
    pub fn smooth_speed_zoned(past: f64, view_px: f64, zone: f64) -> f64 {
        if zone <= 0.0 || view_px <= 0.0 || past <= -zone {
            return 0.0;
        }
        let depth = ((past + zone) / (3.0 * zone)).clamp(0.0, 1.0);
        view_px * (SMOOTH_SLOWEST + (SMOOTH_FASTEST - SMOOTH_SLOWEST) * depth * depth)
    }

    /// The signed speed along one axis (px/s; negative: the view goes back, towards `lo`) for the
    /// pointer at `pos` in a view that spans `[lo, hi)`.
    pub fn axis_speed(law: Law, pos: f64, lo: f64, hi: f64) -> f64 {
        if hi <= lo {
            return 0.0;
        }
        let view = hi - lo;
        // (FL measures "1 px inside" from the last pixel of the view: hi - 1)
        let past_high = pos - (hi - 1.0);
        let past_low = lo - pos;
        let speed = |past: f64| if law == Law::Fl { fl_speed(past) } else { smooth_speed_zoned(past, view, SMOOTH_ZONE) };
        let up = speed(past_high);
        let down = speed(past_low);
        if up > 0.0 && down > 0.0 {
            // (a view smaller than two zones: the nearer edge)
            return if past_high >= past_low { up } else { -down };
        }
        if up > 0.0 { up } else if down > 0.0 { -down } else { 0.0 }
    }

    /// The smallest whole number of component px that is also a whole number of physical px at
    /// `scale` (1 at 100 / 200 %, 2 at 150 %, 4 at 125 / 175 %); at most 4.
    pub fn whole_quantum(scale: f64) -> i32 {
        for q in 1..=4 {
            let p = q as f64 * scale;
            if (p - p.round()).abs() < 0.01 {
                return q;
            }
        }
        1
    }

    /// One drag's edge scroll.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Step {
        /// Component px to scroll by this frame (multiples of the quantum).
        pub dx: f64,
        pub dy: f64,
        /// The pointer is in a scroll spot: keep the frames coming.
        pub running: bool,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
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

    impl Scroller {
        /// `area`: the view's scrolling part, in component px; `can_x` / `can_y`: which ways this drag
        /// scrolls.
        #[allow(clippy::too_many_arguments)]
        pub fn update(
            &mut self, now_ms: f64, x: f64, y: f64, left: f64, top: f64, right: f64, bottom: f64, can_x: bool, can_y: bool,
            law: Law, quantum: f64,
        ) -> Step {
            let mut out = Step::default();
            let mut vx = if can_x { axis_speed(law, x, left, right) } else { 0.0 };
            let mut vy = if can_y { axis_speed(law, y, top, bottom) } else { 0.0 };
            if self.held {
                if vx == 0.0 && vy == 0.0 {
                    // (back out of every scroll spot: the next visit scrolls again)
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
            // the first frame in the spot only starts the clock (UX-A11: it moves from the next frame)
            let dt = if self.last_ms < 0.0 { 0.0 } else { (now_ms - self.last_ms).clamp(0.0, Self::MAX_STEP_MS) / 1000.0 };
            self.last_ms = now_ms;
            let q = quantum.max(1.0);
            let whole = |carry: &mut f64, v: f64, seconds: f64| {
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

        /// The release (or a drag of another kind): no scroll until the next drag.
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

        /// (A frame late by more counts as this: no jump after a stall.)
        pub const MAX_STEP_MS: f64 = 50.0;
    }

    static BUTTON_HELD_FOR_TESTS: AtomicBool = AtomicBool::new(false);

    /// Off-screen checks call the editors' mouse handlers directly, with no button really held.
    pub fn button_held_for_tests() -> bool {
        BUTTON_HELD_FOR_TESTS.load(Ordering::Relaxed)
    }

    pub fn set_button_held_for_tests(on: bool) {
        BUTTON_HELD_FOR_TESTS.store(on, Ordering::Relaxed);
    }

    /// The pointer kept inside `[lo, hi)` for laying out the dragged item: FL keeps a clip dragged
    /// past the edge at the edge while the view runs.
    pub fn clamp_into(pos: f64, lo: f64, hi: f64) -> f64 {
        if hi <= lo { lo } else { pos.clamp(lo, hi - 1.0) }
    }
}

pub mod viewstack {
    use std::collections::VecDeque;

    /// One editor view: the horizontal scroll and zoom (the first visible unit, units per px) and
    /// the vertical scroll (px or rows).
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

    pub fn same(a: &View, b: &View) -> bool {
        let approx = |x: f64, y: f64| (x - y).abs() <= 1e-6 * 1.0f64.max(x.abs()).max(y.abs());
        approx(a.scroll, b.scroll) && approx(a.pixels_per_unit, b.pixels_per_unit) && (a.scroll_y - b.scroll_y).abs() < 0.5
    }

    #[derive(Clone, Debug, Default)]
    pub struct Stack {
        /// (The view left, the view zoomed to.)
        entries: VecDeque<(View, View)>,
    }

    impl Stack {
        pub const MAX_DEPTH: usize = 16;

        /// "Zoom to the selection": the view to show. `current` the view now, `target` the selection's
        /// view. Pressed again while the view is still the one it zoomed to: back to the view before.
        pub fn toggle(&mut self, current: View, target: View) -> View {
            if let Some(&(before, last)) = self.entries.back() {
                if same(&current, &last) {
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

        /// The target view, kept on the stack for "Previous view", without going back when pressed
        /// again (FL 2026: a second Shift+5 leaves the view as it is).
        pub fn push(&mut self, current: View, target: View) -> View {
            if !same(&current, &target) {
                self.entries.push_back((current, target));
                if self.entries.len() > Self::MAX_DEPTH {
                    self.entries.pop_front();
                }
            }
            target
        }

        /// "Previous view": the view before the last zoom to a selection, whatever the view is now.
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
}

pub mod glide {
    use super::viewstack;
    use std::sync::atomic::{AtomicBool, Ordering};

    pub const ZOOM_MS: f64 = 150.0;
    static IN_TESTS: AtomicBool = AtomicBool::new(false);

    /// LYNX_TEST_MODE runs jump to the new view as before unless a check turns this on.
    pub fn in_tests() -> bool {
        IN_TESTS.load(Ordering::Relaxed)
    }

    pub fn set_in_tests(on: bool) {
        IN_TESTS.store(on, Ordering::Relaxed);
    }

    /// Ease-out cubic: fast start, gentle landing.
    pub fn ease_out(t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        let u = 1.0 - t;
        1.0 - u * u * u
    }

    /// The view `e` (0..1) of the way from `a` to `b` in a view `width_px` wide: the visible range's
    /// two ends move in a straight line (a zoom glides without overshooting), the vertical scroll too.
    pub fn between(a: &viewstack::View, b: &viewstack::View, e: f64, width_px: f64) -> viewstack::View {
        let e = e.clamp(0.0, 1.0);
        if width_px <= 0.0 {
            return if e < 1.0 { *a } else { *b };
        }
        let start = a.scroll + (b.scroll - a.scroll) * e;
        let end = a.visible_end(width_px) + (b.visible_end(width_px) - a.visible_end(width_px)) * e;
        viewstack::View {
            scroll: start,
            pixels_per_unit: if end > start { width_px / (end - start) } else { b.pixels_per_unit },
            scroll_y: a.scroll_y + (b.scroll_y - a.scroll_y) * e,
        }
    }

    /// A running glide; `at()` gives the view of a frame, `done()` once it has landed.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Glide {
        pub from: viewstack::View,
        pub to: viewstack::View,
        pub start_ms: f64,
        pub duration_ms: f64,
        pub width_px: f64,
        pub running: bool,
    }

    impl Glide {
        pub fn start(&mut self, a: viewstack::View, b: viewstack::View, now_ms: f64, width: f64, ms: f64) {
            self.from = a;
            self.to = b;
            self.start_ms = now_ms;
            self.width_px = width;
            self.duration_ms = ms;
            self.running = !viewstack::same(&a, &b) && ms > 0.0;
        }

        pub fn at(&self, now_ms: f64) -> viewstack::View {
            if !self.running {
                return self.to;
            }
            between(&self.from, &self.to, ease_out((now_ms - self.start_ms) / self.duration_ms), self.width_px)
        }

        pub fn done(&self, now_ms: f64) -> bool {
            !self.running || now_ms - self.start_ms >= self.duration_ms
        }
    }
}

pub mod zoomanchor {
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Source {
        /// The wheel and pinch.
        Pointer,
        /// The zoom keys and the Zoom menu.
        Keys,
    }

    /// The anchor of a zoom step, in px from the view's left edge (a point of the song that stays where
    /// it is). `playhead_px` / `selection_centre_px`: where they are now, if any.
    pub fn anchor_px(
        source: Source, pointer_px: f64, view_width_px: f64, playing: bool, playhead_px: Option<f64>,
        selection_centre_px: Option<f64>,
    ) -> f64 {
        let on_screen = |x: &Option<f64>| x.is_some_and(|x| (0.0..=view_width_px).contains(&x));
        if source == Source::Pointer {
            return pointer_px;
        }
        if playing && on_screen(&playhead_px) {
            return playhead_px.unwrap();
        }
        if on_screen(&selection_centre_px) {
            return selection_centre_px.unwrap();
        }
        view_width_px * 0.5
    }

    static LYNX_KEYS: AtomicBool = AtomicBool::new(false);

    /// Round 190ro: round 190qe's zoom keys are a LYNX extra, off by default, always on outside the
    /// Pattern layout. (The C++ returns `bool&`; Rust uses the getter / setter.)
    pub fn lynx_keys() -> bool {
        LYNX_KEYS.load(Ordering::Relaxed)
    }

    pub fn set_lynx_keys(on: bool) {
        LYNX_KEYS.store(on, Ordering::Relaxed);
    }

    pub fn lynx_keys_now(pattern_layout: bool) -> bool {
        lynx_keys() || !pattern_layout
    }

    /// FL 2026's zoom-key anchor, in px from the view's left edge: the pointer over the view, else the
    /// left edge.
    pub fn fl_key_anchor_px(pointer_px: Option<f64>, view_width_px: f64) -> f64 {
        match pointer_px {
            Some(x) if (0.0..=view_width_px).contains(&x) => x,
            _ => 0.0,
        }
    }

    /// The new scroll (first visible unit) after zooming from `old_ppu` to `new_ppu` px per unit around
    /// `anchor` px (the unit under the anchor stays under it; never before the song's start).
    pub fn scroll_for(scroll: f64, old_ppu: f64, new_ppu: f64, anchor: f64) -> f64 {
        let unit = scroll + anchor / old_ppu;
        0.0f64.max(unit - anchor / new_ppu)
    }
}

pub mod selhistory {
    use std::collections::VecDeque;

    /// The last selections (sorted keys of what was selected, the newest last) that a click replaced or
    /// cleared.
    #[derive(Clone, Debug)]
    pub struct History<Key> {
        pub restoring: bool,
        past: VecDeque<Vec<Key>>,
    }

    impl<Key: Clone + PartialEq> Default for History<Key> {
        fn default() -> Self {
            Self { restoring: false, past: VecDeque::new() }
        }
    }

    impl<Key: Clone + PartialEq> History<Key> {
        pub const KEEP: usize = 8;

        /// A selection changed from `before` to `after` (by a click or a box, not by Restore itself).
        pub fn changed(&mut self, before: &[Key], after: &[Key]) {
            if before.is_empty() || before == after || self.restoring {
                return;
            }
            if self.past.back().is_some_and(|p| p.as_slice() == before) {
                return;
            }
            self.past.push_back(before.to_vec());
            if self.past.len() > Self::KEEP {
                self.past.pop_front();
            }
        }

        /// "Restore selection": the newest remembered selection (not `current`), taken off the list.
        pub fn restore(&mut self, current: &[Key]) -> Option<Vec<Key>> {
            while self.past.back().is_some_and(|p| p.as_slice() == current) {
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
}

pub mod keeplabels {
    use std::sync::atomic::{AtomicBool, Ordering};

    static ON: AtomicBool = AtomicBool::new(true);

    /// Playlist > View > "Keep labels on screen" (FL's default: on).
    pub fn on() -> bool {
        ON.load(Ordering::Relaxed)
    }

    pub fn set_on(on: bool) {
        ON.store(on, Ordering::Relaxed);
    }

    /// px from the clip's (or the view's) left edge to the label's glyph, as FL draws it.
    pub const INSET: f64 = 3.0;

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Place {
        /// Where the label's box starts (its glyph `INSET` px further).
        pub left: f64,
        /// The box's width up to the clip's end (the label is shortened to it).
        pub width: f64,
        /// Drawn at the view's edge, not at the clip's start.
        pub held: bool,
    }

    /// The label of a clip spanning `[clip_left, clip_right)` px in a view whose clips start at
    /// `view_left`.
    pub fn place(clip_left: f64, clip_right: f64, view_left: f64, keep: bool) -> Place {
        let held = keep && clip_left < view_left && clip_right > view_left;
        let left = if held { view_left } else { clip_left };
        Place { left, width: 0.0f64.max(clip_right - left), held }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use viewstack::View;

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn feel190qe_fl_edge_law() {
        use edgescroll::*;
        assert_eq!(fl_speed(-3.0), 0.0);
        assert_eq!(fl_speed(-2.0), 0.0);
        assert!(fl_speed(-1.0) > 5.0 && fl_speed(-1.0) < 21.0);
        assert!(near(fl_speed(0.0), 20.0, 0.01));
        assert!(near(fl_speed(20.0), 223.0, 0.01));
        assert!(near(fl_speed(80.0), 775.0, 0.01));
        assert!(near(fl_speed(250.0), 1927.0, 0.01));
        // about 10 px/s per px past the edge up to 80 px (FL's fit)
        let mut d = 5.0;
        while d <= 80.0 {
            assert!(fl_speed(d) / (d + 2.0) > 8.5 && fl_speed(d) / (d + 2.0) < 13.5);
            d += 5.0;
        }
        // the curve only grows, and goes on past the last measured point (FL showed no cap)
        let mut d = -2.0;
        while d < 600.0 {
            assert!(fl_speed(d + 0.5) >= fl_speed(d));
            d += 0.5;
        }
        assert!(fl_speed(500.0) > fl_speed(400.0));
        // both edges alike, signed; "1 px inside" counts from the view's last pixel
        assert!(axis_speed(Law::Fl, 100.0, 100.0, 1100.0) < 0.0);
        assert!(near(axis_speed(Law::Fl, 1099.0, 100.0, 1100.0), 20.0, 0.01));
        assert_eq!(axis_speed(Law::Fl, 1096.0, 100.0, 1100.0), 0.0);
        assert_eq!(axis_speed(Law::Fl, 600.0, 100.0, 1100.0), 0.0);
        assert!(near(axis_speed(Law::Fl, 1119.0, 100.0, 1100.0), 223.0, 0.01));
        assert!(near(axis_speed(Law::Fl, 80.0, 100.0, 1100.0), -223.0, 0.01));
        // in screen pixels: the speed does not depend on the view's width (or the zoom)
        assert_eq!(axis_speed(Law::Fl, 1119.0, 100.0, 1100.0), axis_speed(Law::Fl, 419.0, 100.0, 400.0));
    }

    #[test]
    fn feel190qe_smooth_edge_law() {
        use edgescroll::*;
        let view = 1000.0;
        assert_eq!(smooth_speed_zoned(-30.0, view, SMOOTH_ZONE), 0.0);
        assert_eq!(smooth_speed_zoned(-24.0, view, SMOOTH_ZONE), 0.0);
        assert!(near(smooth_speed_zoned(-23.9, view, SMOOTH_ZONE), 500.0, 1.0));
        assert!(smooth_speed_zoned(0.0, view, SMOOTH_ZONE) > 500.0 && smooth_speed_zoned(0.0, view, SMOOTH_ZONE) < 4000.0);
        assert!(near(smooth_speed_zoned(48.0, view, SMOOTH_ZONE), 4000.0, 0.01));
        assert!(near(smooth_speed_zoned(400.0, view, SMOOTH_ZONE), 4000.0, 0.01));
        let mut d = -23.0;
        while d < 60.0 {
            assert!(smooth_speed_zoned(d + 1.0, view, SMOOTH_ZONE) >= smooth_speed_zoned(d, view, SMOOTH_ZONE));
            d += 1.0;
        }
        // in screens: a view twice as wide runs twice as many px
        assert!(near(smooth_speed_zoned(10.0, 2.0 * view, SMOOTH_ZONE), 2.0 * smooth_speed_zoned(10.0, view, SMOOTH_ZONE), 1e-9));
        // the zone is inside the view: 10 px inside the right edge already scrolls (FL's law would not)
        assert!(axis_speed(Law::Smooth, 1089.0, 100.0, 1100.0) > 0.0);
        assert_eq!(axis_speed(Law::Fl, 1089.0, 100.0, 1100.0), 0.0);
        // a view narrower than two zones: the nearer edge
        assert!(axis_speed(Law::Smooth, 105.0, 100.0, 130.0) < 0.0);
        assert!(axis_speed(Law::Smooth, 128.0, 100.0, 130.0) > 0.0);
    }

    #[test]
    fn feel190qe_scroller() {
        use edgescroll::*;
        let mut s = Scroller::default();
        // inside: nothing, not running
        let st = s.update(0.0, 500.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0);
        assert!(!st.running && st.dx == 0.0 && st.dy == 0.0);
        // 20 px past the right edge: the first frame starts the clock, then about 223 px/s
        let st = s.update(1000.0, 1119.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0);
        assert!(st.running && st.dx == 0.0);
        let mut moved = 0.0;
        for f in 1..=144 {
            let st = s.update(1000.0 + f as f64 * 1000.0 / 144.0, 1119.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0);
            assert_eq!(st.dx, st.dx.floor()); // whole px
            moved += st.dx;
        }
        assert!(near(moved, 223.0, 1.5));
        let mut second = 0.0;
        for f in 145..=288 {
            second += s
                .update(1000.0 + f as f64 * 1000.0 / 144.0, 1119.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0)
                .dx;
        }
        assert!(near(second, moved, 1.5));
        // a stall: one late frame counts as 50 ms at most
        let st = s.update(1000.0 + 288.0 * 1000.0 / 144.0 + 2000.0, 1119.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0);
        assert!(st.dx <= 223.0 * 0.05 + 1.0);
        // a quantum of 2 (150 %): even steps only
        let mut q = Scroller::default();
        q.update(0.0, 1119.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, false, Law::Fl, 2.0);
        let mut sum = 0.0;
        for f in 1..=60 {
            let d = q.update(f as f64 * 1000.0 / 60.0, 1119.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, false, Law::Fl, 2.0).dx;
            assert_eq!(d % 2.0, 0.0);
            sum += d;
        }
        assert!(near(sum, 223.0, 2.5));
        // vertical only where the drag allows it
        let mut v = Scroller::default();
        v.update(0.0, 500.0, 700.0, 100.0, 50.0, 1100.0, 650.0, true, false, Law::Fl, 1.0);
        assert!(!v.update(100.0, 500.0, 700.0, 100.0, 50.0, 1100.0, 650.0, true, false, Law::Fl, 1.0).running);
        v.update(200.0, 500.0, 700.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0);
        assert!(v.update(300.0, 500.0, 700.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0).dy > 0.0);
        // Esc holds it until the pointer is back inside; then it runs again on the next visit
        let mut e = Scroller::default();
        e.update(0.0, 60.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0);
        assert!(e.update(100.0, 60.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0).dx < 0.0);
        e.hold();
        assert!(!e.update(200.0, 60.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0).running);
        assert!(!e.update(300.0, 30.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0).running);
        assert!(!e.update(400.0, 500.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0).running && !e.is_held());
        e.update(500.0, 60.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0);
        assert!(e.update(600.0, 60.0, 300.0, 100.0, 50.0, 1100.0, 650.0, true, true, Law::Fl, 1.0).dx < 0.0);
        // the release
        e.stop();
        assert!(!e.is_running());
        // the whole-px quantum of a UI scale
        assert_eq!(
            (whole_quantum(1.0), whole_quantum(2.0), whole_quantum(1.5), whole_quantum(1.25), whole_quantum(1.75)),
            (1, 1, 2, 4, 4)
        );
        // the dragged item stays at the view's edge
        assert_eq!(clamp_into(40.0, 100.0, 1100.0), 100.0);
        assert_eq!(clamp_into(1500.0, 100.0, 1100.0), 1099.0);
        assert_eq!(clamp_into(500.0, 100.0, 1100.0), 500.0);
    }

    #[test]
    fn feel190qe_view_stack() {
        use viewstack::*;
        let mut s = Stack::default();
        let wide = View { scroll: 0.0, pixels_per_unit: 0.05, scroll_y: 0.0 };
        let sel = View { scroll: 3840.0, pixels_per_unit: 0.4, scroll_y: 120.0 };
        let other = View { scroll: 1000.0, pixels_per_unit: 0.1, scroll_y: 0.0 };
        assert!(same(&s.toggle(wide, sel), &sel) && s.depth() == 1);
        assert!(same(&s.toggle(sel, sel), &wide) && s.depth() == 0);
        s.toggle(wide, sel);
        assert!(same(&s.toggle(other, sel), &sel) && s.depth() == 2);
        assert!(same(&s.back().unwrap(), &other) && same(&s.back().unwrap(), &wide) && s.back().is_none());
        for i in 0..40 {
            s.toggle(View { scroll: i as f64, pixels_per_unit: 1.0, scroll_y: 0.0 }, sel);
        }
        assert_eq!(s.depth(), Stack::MAX_DEPTH);
    }

    #[test]
    fn feel190qe_glide() {
        use glide::*;
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(2.0), 1.0);
        assert!(ease_out(0.25) > 0.25 && ease_out(0.5) > 0.5);
        let mut t = 0.0;
        while t < 1.0 {
            assert!(ease_out(t + 0.05) >= ease_out(t));
            t += 0.05;
        }
        assert_eq!(ZOOM_MS, 150.0);
        let w = 1000.0;
        let a = View { scroll: 1000.0, pixels_per_unit: 0.5, scroll_y: 0.0 };
        let b = View { scroll: 1500.0, pixels_per_unit: 1.0, scroll_y: 40.0 };
        let mut g = Glide::default();
        g.start(a, b, 0.0, w, ZOOM_MS);
        assert!(g.running && !g.done(100.0) && g.done(150.0));
        let mut t = 0.0;
        while t <= 150.0 {
            let v = g.at(t);
            assert!(near(v.scroll + 0.5 * w / v.pixels_per_unit, 2000.0, 1e-6));
            assert!(v.pixels_per_unit >= 0.5 - 1e-9 && v.pixels_per_unit <= 1.0 + 1e-9);
            t += 10.0;
        }
        assert!(viewstack::same(&g.at(150.0), &b) && viewstack::same(&g.at(0.0), &a));
        assert!(near(g.at(75.0).scroll_y, 40.0 * ease_out(0.5), 1e-9));
        g.start(b, b, 0.0, w, ZOOM_MS);
        assert!(!g.running && g.done(0.0));
    }

    #[test]
    fn feel190qe_zoom_anchor() {
        use zoomanchor::Source;
        let w = 1200.0;
        assert_eq!(zoomanchor::anchor_px(Source::Pointer, 333.0, w, true, Some(100.0), Some(700.0)), 333.0);
        assert_eq!(zoomanchor::anchor_px(Source::Keys, 333.0, w, true, Some(100.0), Some(700.0)), 100.0);
        assert_eq!(zoomanchor::anchor_px(Source::Keys, 333.0, w, false, Some(100.0), Some(700.0)), 700.0);
        assert_eq!(zoomanchor::anchor_px(Source::Keys, 333.0, w, true, Some(-50.0), Some(700.0)), 700.0);
        assert_eq!(zoomanchor::anchor_px(Source::Keys, 333.0, w, true, Some(1500.0), None), 600.0);
        assert_eq!(zoomanchor::anchor_px(Source::Keys, 333.0, w, false, None, None), 600.0);
        assert_eq!(zoomanchor::anchor_px(Source::Keys, 333.0, w, false, None, Some(-400.0)), 600.0);
        // the anchor moves < 1 px across a zoom step (in and out, every anchor)
        for anchor in [0.0, 100.0, 600.0, 1199.0] {
            for factor in [1.25, 1.0 / 1.25, 2.0, 0.5] {
                let scroll = 96000.0;
                let ppu = 0.05;
                let unit = scroll + anchor / ppu;
                let new_ppu = ppu * factor;
                let s2 = zoomanchor::scroll_for(scroll, ppu, new_ppu, anchor);
                assert!(((unit - s2) * new_ppu - anchor).abs() < 1.0);
            }
        }
        // never before the song's start
        assert_eq!(zoomanchor::scroll_for(10.0, 1.0, 0.1, 600.0), 0.0);
    }

    #[test]
    fn feel190qe_selection_history() {
        use selhistory::History;
        let mut h: History<i32> = History::default();
        h.changed(&[], &[1, 2]);
        assert_eq!(h.size(), 0);
        h.changed(&[1, 2], &[1, 2]);
        assert_eq!(h.size(), 0);
        h.changed(&[1, 2], &[]);
        h.changed(&[5], &[7]);
        assert_eq!(h.size(), 2);
        assert_eq!(h.restore(&[7]), Some(vec![5]));
        assert_eq!(h.restore(&[5]), Some(vec![1, 2]));
        assert_eq!(h.restore(&[1, 2]), None);
        for i in 0..20 {
            h.changed(&[i], &[i + 100]);
        }
        assert_eq!(h.size(), History::<i32>::KEEP);
        assert_eq!(h.restore(&[]), Some(vec![19]));
        h.restoring = true;
        h.changed(&[42], &[43]);
        h.restoring = false;
        assert_eq!(h.size(), History::<i32>::KEEP - 1);
    }

    #[test]
    fn feel190qe_keep_labels() {
        use keeplabels::*;
        let saved = on();
        assert!(on());
        let mut p = place(300.0, 600.0, 120.0, on());
        assert!(!p.held && p.left == 300.0 && p.width == 300.0);
        p = place(40.0, 600.0, 120.0, on());
        assert!(p.held && p.left == 120.0 && p.width == 480.0);
        p = place(-900.0, 150.0, 120.0, on());
        assert!(p.held && p.width == 30.0);
        p = place(-900.0, 110.0, 120.0, on());
        assert!(!p.held);
        p = place(40.0, 600.0, 120.0, false);
        assert!(!p.held && p.left == 40.0);
        assert_eq!(INSET, 3.0);
        set_on(saved);
    }
}
