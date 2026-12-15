//! The automation editor's plot geometry and hit testing, from `AutomationEditor` in `src/ui/AutomationUi.cpp`: the
//! time / value mapping, snapping, the tension handle and point hit tests, the drag limits and the zoom anchor, plus
//! the LFO knob texts. The JUCE component and its painting stay host glue.

use lynx_core::song::automation::{automation_curve_at, AutomationLfo, AutomationPoint};
use lynx_core::song::meter::PPQ;
use lynx_platform::window_places::Rect;

/// The plot area's mapping: ticks across, value 0..1 up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub area: Rect,
    pub scroll: f64,
    pub pixels_per_tick: f64,
}

impl Geometry {
    pub fn new(area: Rect, scroll: f64, pixels_per_tick: f64) -> Self {
        Self { area, scroll, pixels_per_tick }
    }

    pub fn tick_to_x(&self, tick: f64) -> f64 {
        self.area.x as f64 + (tick - self.scroll) * self.pixels_per_tick
    }

    pub fn x_to_tick(&self, x: f64) -> f64 {
        ((x - self.area.x as f64) / self.pixels_per_tick + self.scroll).max(0.0)
    }

    pub fn value_to_y(&self, v: f32) -> f32 {
        (self.area.y + self.area.h) as f32 - v * self.area.h as f32
    }

    pub fn y_to_value(&self, y: i32) -> f32 {
        (((self.area.y + self.area.h) - y) as f32 / self.area.h.max(1) as f32).clamp(0.0, 1.0)
    }

    pub fn point_position(&self, p: &AutomationPoint) -> (f32, f32) {
        (self.tick_to_x(p.tick as f64) as f32, self.value_to_y(p.value))
    }

    /// The tension handle in the middle of segment `i` → `i + 1` (none on a segment narrower than 20 px).
    pub fn handle_position(&self, points: &[AutomationPoint], i: i32) -> Option<(f32, f32)> {
        if i < 0 || i as usize + 1 >= points.len() {
            return None;
        }
        let (x0, _) = self.point_position(&points[i as usize]);
        let (x1, _) = self.point_position(&points[i as usize + 1]);
        if x1 - x0 < 20.0 {
            return None;
        }
        let mid = 0.5 * (points[i as usize].tick + points[i as usize + 1].tick) as f64;
        Some((0.5 * (x0 + x1), self.value_to_y(automation_curve_at(points, mid))))
    }

    pub fn handle_at(&self, points: &[AutomationPoint], pos: (f32, f32)) -> i32 {
        for i in 0..points.len().saturating_sub(1) {
            if let Some(h) = self.handle_position(points, i as i32) {
                if distance(h, pos) < 7.0 {
                    return i as i32;
                }
            }
        }
        -1
    }

    /// The nearest point within 8 px, the last one winning (points are drawn in order).
    pub fn point_at(&self, points: &[AutomationPoint], pos: (f32, f32)) -> i32 {
        for i in (0..points.len()).rev() {
            if distance(self.point_position(&points[i]), pos) < 8.0 {
                return i as i32;
            }
        }
        -1
    }
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// The editor's layout facts (FL's: the "Automation editor | LFO" row, the caption, the LFO bar).
pub const TAB_ROW_HEIGHT: i32 = 24;
pub const EDITOR_CAPTION_WIDTH: i32 = 120;
pub const LFO_ARROW_ROW: i32 = 16;

/// The LFO bar's height: the knobs, MUL and the options row when the LFO is on.
pub fn lfo_bar_height(lfo_on: bool) -> i32 {
    if lfo_on { 44 + LFO_ARROW_ROW } else { 0 }
}

/// The plot area: the bounds below the tab row, above the LFO bar, with the editor's margins.
pub fn plot_area(bounds: Rect, lfo_on: bool) -> Rect {
    let top = TAB_ROW_HEIGHT + 18;
    let bottom = lfo_bar_height(lfo_on) + 4;
    Rect::new(bounds.x + 8, bounds.y + top + 4, bounds.w - 16, bounds.h - top - bottom - 8)
}

/// What the mouse cursor says a press would do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Normal,
    Move,
    Draw,
    UpDownResize, // drag up / down bends the segment
    Pan,
}

pub fn cursor_for(in_plot: bool, hover_point: bool, alt_down: bool, hover_handle: bool, panning: bool) -> Cursor {
    if panning {
        return Cursor::Pan;
    }
    if in_plot && !hover_point && (alt_down || hover_handle) {
        Cursor::UpDownResize
    } else if !in_plot {
        Cursor::Normal
    } else if hover_point {
        Cursor::Move
    } else {
        Cursor::Draw
    }
}

/// The point's radius (LFO mode keeps the amplitude points small: the wave is the main line) and the handle's.
pub fn point_radius(lfo_on: bool) -> f32 {
    if lfo_on { 3.5 } else { 4.5 }
}
pub const HANDLE_RADIUS: f32 = 4.5;

/// The curve stroke widths.
pub const CURVE_WIDTH: f32 = 2.0;
pub const LFO_CURVE_WIDTH: f32 = 1.5;
pub const AMP_CURVE_WIDTH: f32 = 1.0;


/// Snap a tick to the grid (`ticks_per_step` when on, else the tick), as the editor's `snap` does.
/// A grid of zero or less snaps to whole ticks (the editor's grid is always positive).
pub fn snap(tick: f64, on: bool, ticks_per_step: i64) -> i64 {
    let grid = if on && ticks_per_step > 0 { ticks_per_step as f64 } else { 1.0 };
    (tick / grid).round() as i64 * grid as i64
}

/// The tick a dragged point may take: it cannot pass its neighbours. An out-of-range index (the C++
/// drag guards against it) clamps to the lane's ends instead of panicking.
pub fn clamp_drag_tick(points: &[AutomationPoint], index: i32, tick: i64) -> i64 {
    let lo = if index > 0 && (index as usize) <= points.len() { points[index as usize - 1].tick } else { 0 };
    let hi = if index >= 0 {
        points.get(index as usize + 1).map(|p| p.tick).unwrap_or(i64::MAX)
    } else {
        points.first().map(|p| p.tick).unwrap_or(i64::MAX)
    };
    // JUCE jlimit order, so an unsorted lane (lo > hi) cannot panic like clamp would
    if tick < lo {
        lo
    } else if tick > hi {
        hi
    } else {
        tick
    }
}

/// Which way a positive tension change bends the segment (the handle follows the mouse up and down).
/// No such segment: the neutral sign.
pub fn tension_sign(points: &[AutomationPoint], segment: i32) -> f32 {
    let valid = segment >= 0 && (segment as usize) + 1 < points.len();
    if valid && points[segment as usize + 1].value >= points[segment as usize].value {
        -1.0
    } else {
        1.0
    }
}

/// The tension after dragging `dy` pixels up (Ctrl: finer), from the segment's start.
pub fn dragged_tension(start: f32, sign: f32, dy: f32, fine: bool) -> f32 {
    let up = -dy / if fine { 400.0 } else { 100.0 };
    (start + sign * up).clamp(-1.0, 1.0)
}

/// The editor's zoom limits at this tempo: 4 px per 4 beats to 600 px per 4 beats.
pub fn zoom_limits() -> (f64, f64) {
    (4.0 / (4.0 * PPQ as f64), 600.0 / (4.0 * PPQ as f64))
}

/// Keep the tick under `anchor_x` where it is while the scale changes.
pub fn zoom_anchored(scroll: f64, old_ppt: f64, new_ppt: f64, anchor_x: f64) -> f64 {
    (scroll + anchor_x / old_ppt - anchor_x / new_ppt).max(0.0)
}

/// Ctrl+wheel or a pinch: the scale changes by `factor` within the editor's limits, anchored at `anchor_x`.
/// Returns the new `(scroll, pixels per tick)`.
pub fn zoom_at(scroll: f64, pixels_per_tick: f64, factor: f64, anchor_x: f64) -> (f64, f64) {
    let (lo, hi) = zoom_limits();
    let zoomed = (pixels_per_tick * factor).clamp(lo, hi);
    (zoom_anchored(scroll, pixels_per_tick, zoomed, anchor_x), zoomed)
}

/// A plain wheel scrolls the view (delta Y and X both count); it never goes before the start.
pub fn wheel_scroll(scroll: f64, delta_y: f64, delta_x: f64, pixels_per_tick: f64) -> f64 {
    (scroll - (delta_y + delta_x) * 300.0 / pixels_per_tick).max(0.0)
}

/// A middle-drag pan: the view follows the mouse from where the drag started.
pub fn pan_scroll(pan_start: f64, distance_x: f64, pixels_per_tick: f64) -> f64 {
    (pan_start - distance_x / pixels_per_tick).max(0.0)
}

/// The LFO speed knob's text: "4 beats", "1/2.0 beat".
pub fn lfo_speed_text(speed: i32) -> String {
    let mut beats = 1.0 / AutomationLfo::cycles_per_beat(speed);
    if (beats - beats.round()).abs() < 0.005 {
        beats = beats.round();
    }
    if beats >= 1.0 {
        format!("{beats} beats", beats = Beats(beats))
    } else {
        format!("1/{:.1} beat", 1.0 / beats)
    }
}

struct Beats(f64);

impl std::fmt::Display for Beats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 < 10.0 { write!(f, "{:.2}", self.0) } else { write!(f, "{:.1}", self.0) }
    }
}

/// A modulator's rate text: "2 bar(s)" or "1/4".
pub fn mod_rate_text(beats: f64) -> String {
    if beats >= 4.0 {
        let bars = beats / 4.0;
        if bars == bars.floor() { format!("{} bar(s)", bars as i64) } else { format!("{bars:.2} bar(s)") }
    } else {
        format!("1/{}", (4.0 / beats).round() as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(tick: i64, value: f32) -> AutomationPoint {
        AutomationPoint { tick, value, ..Default::default() }
    }

    #[test]
    fn the_mapping_round_trips() {
        let g = Geometry::new(Rect::new(10, 20, 400, 200), 0.0, 0.5);
        assert_eq!(g.tick_to_x(0.0), 10.0);
        assert_eq!(g.tick_to_x(100.0), 60.0);
        assert_eq!(g.x_to_tick(60.0), 100.0);
        assert_eq!(g.x_to_tick(0.0), 0.0); // clamped at the start
        assert_eq!(g.value_to_y(0.0), 220.0);
        assert_eq!(g.value_to_y(1.0), 20.0);
        assert_eq!(g.y_to_value(120), 0.5);
        assert_eq!(g.y_to_value(1000), 0.0);
    }

    #[test]
    fn snapping_and_drag_limits() {
        assert_eq!(snap(100.0, true, 24), 96);
        assert_eq!(snap(100.0, false, 24), 100);
        let points = [point(0, 0.0), point(100, 0.0), point(200, 0.0)];
        assert_eq!(clamp_drag_tick(&points, 1, 150), 150);
        assert_eq!(clamp_drag_tick(&points, 1, 250), 200);
        assert_eq!(clamp_drag_tick(&points, 1, -5), 0);
        assert_eq!(clamp_drag_tick(&points, 2, 999), i64::MAX.min(999));
    }

    #[test]
    fn hit_tests_and_handles() {
        let g = Geometry::new(Rect::new(0, 0, 400, 200), 0.0, 0.2);
        let points = [point(0, 0.5), point(1000, 0.5)];
        assert_eq!(g.point_at(&points, (0.0, 100.0)), 0);
        assert_eq!(g.point_at(&points, (200.0, 100.0)), 1);
        assert_eq!(g.point_at(&points, (200.0, 0.0)), -1);
        let h = g.handle_position(&points, 0).unwrap();
        assert_eq!(h.0, 100.0);
        assert_eq!(g.handle_at(&points, h), 0);
        assert_eq!(g.handle_at(&points, (100.0, 0.0)), -1);
        assert!(g.handle_position(&points, 1).is_none());
        // too narrow for a handle
        let g = Geometry::new(Rect::new(0, 0, 400, 200), 0.0, 0.001);
        assert!(g.handle_position(&points, 0).is_none());
    }

    #[test]
    fn tension_follows_the_mouse() {
        let points = [point(0, 0.0), point(100, 1.0)];
        assert_eq!(tension_sign(&points, 0), -1.0);
        let points = [point(0, 1.0), point(100, 0.0)];
        assert_eq!(tension_sign(&points, 0), 1.0);
        assert!((dragged_tension(0.0, 1.0, -50.0, false) - 0.5).abs() < 1e-6);
        assert!((dragged_tension(0.0, 1.0, -50.0, true) - 0.125).abs() < 1e-6);
        assert_eq!(dragged_tension(0.9, 1.0, -100.0, false), 1.0);
    }

    #[test]
    fn zoom_keeps_the_anchor_tick() {
        let (lo, hi) = zoom_limits();
        assert!(lo < hi);
        let anchor = 200.0;
        let old = 0.5;
        let new = 1.0;
        let scroll = 100.0;
        let tick = scroll + anchor / old;
        let moved = zoom_anchored(scroll, old, new, anchor);
        assert!((moved + anchor / new - tick).abs() < 1e-9);
        assert_eq!(zoom_anchored(0.0, 1.0, 2.0, 0.0), 0.0);
    }

    #[test]
    fn wheel_and_pinch_zoom_at_the_pointer_within_the_limits() {
        let (lo, hi) = zoom_limits();
        // the anchor's tick stays under the pointer
        let (scroll, ppt) = (120.0, 0.05);
        let anchor = 300.0;
        let tick = scroll + anchor / ppt;
        let (s, p) = zoom_at(scroll, ppt, 1.2, anchor);
        assert!((p - 0.06).abs() < 1e-12);
        assert!((s + anchor / p - tick).abs() < 1e-9);
        // the limits hold in both directions
        assert_eq!(zoom_at(0.0, hi, 4.0, 100.0).1, hi);
        assert_eq!(zoom_at(0.0, lo, 0.25, 100.0).1, lo);
        // never before the start
        assert_eq!(zoom_at(0.0, 0.1, 0.5, 100.0), (0.0, 0.05));
    }

    #[test]
    fn the_wheel_scrolls_and_the_middle_drag_pans() {
        assert_eq!(wheel_scroll(100.0, 0.5, 0.0, 1.0), 0.0);
        assert_eq!(wheel_scroll(1000.0, 0.0, 0.5, 1.0), 850.0);
        assert_eq!(wheel_scroll(1000.0, -0.5, 0.0, 1.0), 1150.0);
        assert_eq!(wheel_scroll(1000.0, 0.0, 0.0, 1.0), 1000.0);
        // dragging right moves the view back, dragging left forward; it stops at the start
        assert_eq!(pan_scroll(100.0, 50.0, 2.0), 75.0);
        assert_eq!(pan_scroll(100.0, -50.0, 2.0), 125.0);
        assert_eq!(pan_scroll(10.0, 50.0, 2.0), 0.0);
    }

    #[test]
    fn the_plot_area_and_the_lfo_bar() {
        let bounds = Rect::new(0, 0, 760, 330);
        assert_eq!(lfo_bar_height(false), 0);
        assert_eq!(lfo_bar_height(true), 60);
        assert_eq!(plot_area(bounds, false), Rect::new(8, 46, 744, 276));
        assert_eq!(plot_area(bounds, true), Rect::new(8, 46, 744, 216));
        assert_eq!(TAB_ROW_HEIGHT, 24);
        assert_eq!(EDITOR_CAPTION_WIDTH, 120);
    }

    #[test]
    fn the_cursor_follows_the_gesture() {
        assert_eq!(cursor_for(true, true, false, false, false), Cursor::Move);
        assert_eq!(cursor_for(true, false, false, false, false), Cursor::Draw);
        assert_eq!(cursor_for(true, false, true, false, false), Cursor::UpDownResize);
        assert_eq!(cursor_for(true, false, false, true, false), Cursor::UpDownResize);
        // a point wins over Alt
        assert_eq!(cursor_for(true, true, true, true, false), Cursor::Move);
        assert_eq!(cursor_for(false, false, true, false, false), Cursor::Normal);
        assert_eq!(cursor_for(true, false, false, false, true), Cursor::Pan);
        assert_eq!(point_radius(false), 4.5);
        assert_eq!(point_radius(true), 3.5);
        assert_eq!(HANDLE_RADIUS, 4.5);
        assert!(CURVE_WIDTH > LFO_CURVE_WIDTH && LFO_CURVE_WIDTH > AMP_CURVE_WIDTH);
    }

    #[test]
    fn lfo_and_modulator_texts() {
        assert_eq!(lfo_speed_text(45819), "1.00 beats");
        assert_eq!(lfo_speed_text(AutomationLfo::speed_for_beats(0.5)), "1/2.0 beat");
        assert_eq!(mod_rate_text(4.0), "1 bar(s)");
        assert_eq!(mod_rate_text(8.0), "2 bar(s)");
        assert_eq!(mod_rate_text(2.0), "1/2");
        assert_eq!(mod_rate_text(0.25), "1/16");
        assert_eq!(mod_rate_text(6.0), "1.50 bar(s)");
    }
}
