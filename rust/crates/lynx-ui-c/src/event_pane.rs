//! Port of `src/core/EventPaneSplit.h` and the event-pane / stacked-lane layout of `src/ui/PianoRollComponent.cpp`:
//! the divider's place as a fraction of its travel with FL's snap-and-46-px rule, the alternate / default places, the
//! settings text, and the lane rectangles of the stacked controller lanes.

use crate::render::Rect;
use lynx_platform::stacked_lanes;

/// The divider bar's height (FL: Splitter.Height = 10).
pub const BAR_THICKNESS: i32 = 10;
/// The least a pane keeps while it shows (FL: round (46 * scale)).
pub const MIN_PANE: i32 = 46;
/// Closer than this to an end: the pane folds away (FL: 23).
pub const SNAP_ZONE: i32 = MIN_PANE / 2;
/// FL's SplitterAspect default for the Piano roll.
pub const DEFAULT_ASPECT: f32 = 0.8;
/// FL's SplitterSpareAspect default: the alternate size hides the event editor.
pub const DEFAULT_SPARE: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    /// the bar's place in its travel, 0..1
    pub aspect: f32,
    /// the alternate place (negative: none, the default place is used)
    pub spare: f32,
}

impl Default for State {
    fn default() -> Self {
        Self { aspect: DEFAULT_ASPECT, spare: DEFAULT_SPARE }
    }
}

pub fn clamp_aspect(a: f32) -> f32 {
    if a.is_finite() {
        a.clamp(0.0, 1.0)
    } else {
        DEFAULT_ASPECT
    }
}

/// The bar's top for a wanted one, with FL's SplitterChanging rule.
pub fn clamp_bar(wanted: i32, top: i32, bottom: i32) -> i32 {
    if bottom <= top {
        return top;
    }
    if wanted < top + SNAP_ZONE {
        return top;
    }
    let wanted = wanted.max(top + MIN_PANE);
    if wanted > bottom - SNAP_ZONE {
        return bottom;
    }
    wanted.clamp(top, bottom - MIN_PANE)
}

/// The fraction a bar top stands for (0.5 when there is no travel).
pub fn aspect_of(bar_top: i32, top: i32, bottom: i32) -> f32 {
    if bottom <= top {
        return 0.5;
    }
    clamp_aspect((bar_top - top) as f32 / (bottom - top) as f32)
}

/// The bar top of a fraction (rounded, then the SplitterChanging rule).
pub fn bar_top_of(aspect: f32, top: i32, bottom: i32) -> i32 {
    if bottom <= top {
        return top;
    }
    clamp_bar(top + (clamp_aspect(aspect) * (bottom - top) as f32).round() as i32, top, bottom)
}

/// Right-click / double-click / Shift+Enter: swaps the place with the alternate one.
pub fn toggle_alternate(s: &mut State, current: f32) {
    if s.spare < 0.0 {
        s.aspect = DEFAULT_ASPECT;
        return;
    }
    let spare = s.spare;
    s.spare = clamp_aspect(current);
    s.aspect = clamp_aspect(spare);
}

/// Middle-click: the default place; the alternate place stays.
pub fn reset_to_default(s: &mut State) {
    s.aspect = DEFAULT_ASPECT;
}

/// The percentage the hint bar shows while the bar moves.
pub fn percent_of(aspect: f32) -> i32 {
    (clamp_aspect(aspect) * 100.0).round() as i32
}

pub fn to_text(s: &State) -> String {
    let spare = if s.spare < 0.0 { -1.0 } else { clamp_aspect(s.spare) };
    format!("aspect={}\nspare={}\n", clamp_aspect(s.aspect), spare)
}

pub fn from_text(text: &str) -> State {
    let mut s = State::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let Ok(value) = value.trim().parse::<f32>() else { continue };
        if !value.is_finite() {
            continue;
        }
        if key == "aspect" {
            s.aspect = clamp_aspect(value);
        } else if key == "spare" {
            s.spare = if value < 0.0 { -1.0 } else { clamp_aspect(value) };
        }
    }
    s
}

// --- the layout -------------------------------------------------------------------------------------------------------

/// The event pane's rect: under the grid, after the divider bar, `velocity_height` tall.
pub fn event_pane_area(grid: Rect, bar_height: i32, velocity_height: i32) -> Rect {
    Rect::new(grid.x, grid.bottom() + bar_height, grid.w, velocity_height)
}

/// The lane rectangles: the stacked lanes' weights and the bottom lane, from the platform's height rule.
pub fn lane_areas(pane: Rect, weights: &[f32]) -> Vec<Rect> {
    if weights.is_empty() {
        return vec![pane];
    }
    let heights = stacked_lanes::heights(weights, pane.h, 0);
    let mut out = Vec::new();
    let mut y = pane.y;
    for h in heights {
        out.push(Rect::new(pane.x, y, pane.w, h));
        y += h;
    }
    out
}

/// The stacked lane a point is in (-1: none; the last lane is the bottom one).
pub fn stacked_lane_at(areas: &[Rect], x: i32, y: i32) -> i32 {
    if areas.len() <= 1 {
        return -1;
    }
    for i in 0..areas.len() - 1 {
        let a = areas[i];
        if a.contains(x, y) {
            return i as i32;
        }
    }
    -1
}

/// The divider between two stacked lanes a point is on (within 2 px), or -1.
pub fn lane_boundary_at(areas: &[Rect], x: i32, y: i32, keyboard_width: i32) -> i32 {
    if areas.len() <= 1 || x < keyboard_width {
        return -1;
    }
    for i in 0..areas.len() - 1 {
        if (y - areas[i].bottom()).abs() <= 2 && areas[i].right() > x {
            return i as i32;
        }
    }
    -1
}

/// The bar's travel: from under the ruler (the grid folded away) to the window's bottom (the event editor folded away).
pub fn bar_travel(header_height: i32, window_height: i32) -> (i32, i32) {
    (header_height, window_height.max(header_height) - BAR_THICKNESS)
}

/// The bar top and velocity height for a state (the `layoutEventPane` maths).
pub fn layout_event_pane(state: &State, header_height: i32, window_height: i32, live_footer: i32) -> (i32, i32) {
    let (top, bottom) = bar_travel(header_height, window_height);
    let bar_top = bar_top_of(state.aspect, top, bottom);
    (bar_top, (window_height - bar_top - BAR_THICKNESS).max(0) - live_footer)
}

/// Dragging the bar to `y`.
pub fn move_bar(state: &mut State, y: i32, header_height: i32, window_height: i32) -> (i32, i32) {
    let (top, bottom) = bar_travel(header_height, window_height);
    state.aspect = aspect_of(clamp_bar(y, top, bottom), top, bottom);
    layout_event_pane(state, header_height, window_height, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fl_defaults() {
        assert_eq!(BAR_THICKNESS, 10);
        assert_eq!(MIN_PANE, 46);
        assert_eq!(SNAP_ZONE, 23);
        let s = State::default();
        assert_eq!(s.aspect, 0.8);
        assert_eq!(s.spare, 1.0);
    }

    #[test]
    fn clamping_snaps_and_keeps_46_px() {
        let (top, bottom) = (70, 690);
        assert_eq!(clamp_bar(top, top, bottom), top);
        assert_eq!(clamp_bar(top + 22, top, bottom), top);
        assert_eq!(clamp_bar(top + 23, top, bottom), top + 46);
        assert_eq!(clamp_bar(top + 40, top, bottom), top + 46);
        assert_eq!(clamp_bar(400, top, bottom), 400);
        assert_eq!(clamp_bar(bottom - 24, top, bottom), bottom - 46);
        assert_eq!(clamp_bar(bottom - 5, top, bottom), bottom);
        assert_eq!(clamp_bar(999, top, bottom), bottom);
        assert_eq!(clamp_bar(5, top, top), top, "no travel");
    }

    #[test]
    fn the_place_is_a_fraction_of_the_travel() {
        let (top, bottom) = (70, 690);
        assert_eq!(aspect_of(top, top, bottom), 0.0);
        assert_eq!(aspect_of(bottom, top, bottom), 1.0);
        assert_eq!(aspect_of(bottom + 100, top, bottom), 1.0);
        assert_eq!(aspect_of(10, 10, 10), 0.5);
        assert_eq!(bar_top_of(0.8, top, bottom), top + 496);
        assert_eq!(bar_top_of(0.0, top, bottom), top);
        assert_eq!(bar_top_of(1.0, top, bottom), bottom);
        assert_eq!(clamp_aspect(f32::NAN), DEFAULT_ASPECT);
    }

    #[test]
    fn alternate_size_and_default() {
        let mut s = State::default();
        toggle_alternate(&mut s, 0.8);
        assert_eq!((s.aspect, s.spare), (1.0, 0.8));
        toggle_alternate(&mut s, 1.0);
        assert_eq!((s.aspect, s.spare), (0.8, 1.0));
        s.aspect = 0.45;
        toggle_alternate(&mut s, 0.45);
        assert_eq!(s.aspect, 1.0);
        assert_eq!(s.spare, 0.45, "the dragged place is remembered");
        reset_to_default(&mut s);
        assert_eq!(s.aspect, 0.8);
        assert_eq!(s.spare, 0.45, "the spare stays");
        let mut none = State { aspect: 0.3, spare: -1.0 };
        toggle_alternate(&mut none, 0.3);
        assert_eq!(none.aspect, DEFAULT_ASPECT, "no spare: the default place");
    }

    #[test]
    fn settings_text_round_trips_every_place() {
        assert_eq!(to_text(&State::default()), "aspect=0.8\nspare=1\n");
        assert_eq!(from_text(""), State::default());
        for y in 0..=620 {
            let s = State { aspect: aspect_of(70 + y, 70, 690), spare: 1.0 };
            assert_eq!(from_text(&to_text(&s)), s, "y {y}");
        }
        assert_eq!(from_text("aspect=oops\nspare=-1\n"), State { aspect: 0.8, spare: -1.0 });
        assert_eq!(from_text("aspect=2\nspare=0.5\n"), State { aspect: 1.0, spare: 0.5 });
        assert_eq!(from_text("junk\naspect=0.5\n"), State { aspect: 0.5, spare: 1.0 });
        assert_eq!(percent_of(0.8), 80);
    }

    #[test]
    fn event_pane_layout() {
        let grid = Rect::new(72, 70, 900, 400);
        assert_eq!(event_pane_area(grid, 10, 72), Rect::new(72, 480, 900, 72));
        let (bar, velocity) = layout_event_pane(&State::default(), 70, 700, 0);
        assert_eq!(bar, 70 + 496);
        assert_eq!(velocity, 700 - 566 - 10);
        let mut s = State::default();
        let (bar2, _) = move_bar(&mut s, 400, 70, 700);
        assert_eq!(bar2, 400);
        assert_eq!(s.aspect, aspect_of(400, 70, 690));
    }

    #[test]
    fn lanes_split_the_pane() {
        let pane = Rect::new(72, 480, 900, 100);
        assert_eq!(lane_areas(pane, &[]), vec![pane]);
        let areas = lane_areas(pane, &[1.0, 1.0]);
        assert_eq!(areas.len(), 2);
        assert_eq!(areas[0].h + areas[1].h, 100);
        assert_eq!(areas[0].y, 480);
        assert_eq!(stacked_lane_at(&areas, 100, 500), 0);
        assert_eq!(stacked_lane_at(&areas, 100, 570), -1, "the bottom lane is not a stacked one");
        assert_eq!(lane_boundary_at(&areas, 100, areas[0].bottom(), 72), 0);
        assert_eq!(lane_boundary_at(&areas, 10, areas[0].bottom(), 72), -1, "not over the key column");
        assert_eq!(lane_boundary_at(&areas, 100, areas[0].bottom() + 10, 72), -1);
    }
}
