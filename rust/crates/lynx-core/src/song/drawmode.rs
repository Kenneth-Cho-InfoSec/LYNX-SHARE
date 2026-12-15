//! Draw Mode (round 190ef, the Clip-launch layout's B key): with it on, a drag in an automation
//! lane draws instead of moving points, at the grid width or freehand. Port of `core/DrawMode.h`
//! and `core/DrawMode.cpp`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Mutex;

use super::automation::{automation_curve_at, AutomationPoint};

static ON: AtomicBool = AtomicBool::new(false);
static NEXT_ID: AtomicI32 = AtomicI32::new(1);

type Listener = Box<dyn FnMut(bool) + Send>;
static LISTENERS: Mutex<BTreeMap<i32, Listener>> = Mutex::new(BTreeMap::new());

// --- the switch (a preference of the session, not of a project) ---------------------------

pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set(on: bool) {
    if on == is_on() {
        return;
    }
    ON.store(on, Ordering::Relaxed);
    // (a listener may remove itself)
    if let Ok(mut all) = LISTENERS.lock() {
        for f in all.values_mut() {
            f(on);
        }
    }
}

pub fn toggle() {
    set(!is_on());
}

pub fn add_listener<F: FnMut(bool) + Send + 'static>(listener: F) -> i32 {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut all) = LISTENERS.lock() {
        all.insert(id, Box::new(listener));
    }
    id
}

pub fn remove_listener(id: i32) {
    if let Ok(mut all) = LISTENERS.lock() {
        all.remove(&id);
    }
}

// --- the grid -----------------------------------------------------------------------------

// One cell of the grid: [from, to).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub from: i64,
    pub to: i64,
}

// The cells of a grid of `grid` ticks (counted from tick 0) a drag from `t0` to `t1` passes over,
// left to right (`t1` may be before `t0`). Ticks below 0 count as 0. `grid <= 0`: none.
pub fn cells_between(t0: i64, t1: i64, grid: i64) -> Vec<Cell> {
    let mut out = Vec::new();
    if grid <= 0 {
        return out;
    }
    let lo = 0.max(t0.min(t1));
    let hi = 0.max(t0.max(t1));
    const MAX_CELLS: i64 = 100_000; // (a sweep over hours of song at a one-tick grid)
    let k0 = lo / grid;
    let k1 = (hi / grid).min(k0 + MAX_CELLS - 1);
    out.reserve((k1 - k0 + 1) as usize);
    for k in k0..=k1 {
        out.push(Cell { from: k * grid, to: (k + 1) * grid });
    }
    out
}

// A step to draw: a cell and its value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Step {
    pub cell: Cell,
    pub value: f32,
}

// The steps of one mouse move from (t0, v0) to (t1, v1): each cell passed takes the value the mouse
// had over the cell's middle, on the straight line between the two positions (clamped to the
// move's ends, then to 0..1); a move that stays in one cell gives that cell the value v1.
pub fn steps_along(t0: i64, v0: f32, t1: i64, v1: f32, grid: i64) -> Vec<Step> {
    let cells = cells_between(t0, t1, grid);
    let many = cells.len() > 1;
    let mut out = Vec::with_capacity(cells.len());
    for c in cells {
        let mut v = v1;
        if many && t1 != t0 {
            let mid = 0.5 * (c.from as f64 + c.to as f64);
            let f = ((mid - t0 as f64) / (t1 as f64 - t0 as f64)).clamp(0.0, 1.0);
            v = (v0 as f64 + (v1 as f64 - v0 as f64) * f) as f32;
        }
        out.push(Step { cell: c, value: clamp01(v) });
    }
    out
}

// --- drawing into a point list ------------------------------------------------------------

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

// (the old curve just left of an edge is read 1e-6 tick early: equal within this is the same value)
fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1.0e-5
}

// The curve over [from, to] becomes a straight piece from vFrom to vTo; before `from` and from
// `to` on it stays as it was (an edge where the old curve has another value becomes a jump: two
// points on that tick). The points stay sorted; points that only repeat a flat run inside
// [from, to] are merged. Values are clamped to 0..1.
pub fn draw_piece(points: &mut Vec<AutomationPoint>, from: i64, to: i64, v_from: f32, v_to: f32) {
    let from = from.max(0);
    if to <= from {
        return;
    }
    let v_from = clamp01(v_from);
    let v_to = clamp01(v_to);

    // the old curve at the edges: the value just left of `from` (a jump there keeps its left side)
    // and the value at `to`
    let left = automation_curve_at(points, from as f64 - 1.0e-6);
    let right = automation_curve_at(points, to as f64);
    let any_before = points.iter().any(|p| p.tick < from);

    // the point that starts the curve after `to`: the last one on `to` itself if there is one (it
    // keeps its segment's mode and bend); otherwise a new one, cut from the segment that crosses
    // `to` (its mode and bend)
    let mut last_at_to: i32 = -1;
    let mut crossing: i32 = -1;
    for (i, p) in points.iter().enumerate() {
        if p.tick == to {
            last_at_to = i as i32;
        }
        if p.tick < to {
            crossing = i as i32;
        }
    }
    let mut after = AutomationPoint { tick: to, value: right, tension: 0.0, mode: 0 };
    let keep_after = last_at_to >= 0;
    let any_after = points.iter().any(|p| p.tick > to);
    if !keep_after && crossing >= 0 && any_after {
        after.mode = points[crossing as usize].mode;
        after.tension = points[crossing as usize].tension;
    }

    // out with what was in [from, to) and the earlier points on `to`
    let mut kept: Vec<AutomationPoint> = Vec::with_capacity(points.len() + 4);
    for (i, p) in points.iter().enumerate() {
        let t = p.tick;
        if (t >= from && t < to) || (t == to && i as i32 != last_at_to) {
            continue;
        }
        kept.push(*p);
    }

    let mut piece = Vec::new();
    if any_before || from > 0 {
        piece.push(AutomationPoint { tick: from, value: left, tension: 0.0, mode: 0 });
    }
    piece.push(AutomationPoint { tick: from, value: v_from, tension: 0.0, mode: 0 });
    piece.push(AutomationPoint { tick: to, value: v_to, tension: 0.0, mode: 0 });
    if !keep_after {
        piece.push(after);
    }

    let at = kept.iter().position(|p| p.tick >= from).unwrap_or(kept.len());
    kept.splice(at..at, piece);

    // tidy the drawn range: a point that repeats the next one (same tick and value) goes; so does
    // the middle of three points with one value (a flat run stays flat whatever the segments' modes)
    let inside = |p: &AutomationPoint| p.tick >= from && p.tick <= to;
    let mut i = 0;
    while i + 1 < kept.len() {
        if inside(&kept[i]) && kept[i].tick == kept[i + 1].tick && same(kept[i].value, kept[i + 1].value) {
            kept.remove(i);
        } else {
            i += 1;
        }
    }
    let mut i = 1;
    while i + 1 < kept.len() {
        if inside(&kept[i]) && same(kept[i - 1].value, kept[i].value) && same(kept[i].value, kept[i + 1].value) {
            kept.remove(i);
        } else {
            i += 1;
        }
    }

    *points = kept;
}

// A step: [from, to) flat at `value`.
pub fn draw_step(points: &mut Vec<AutomationPoint>, from: i64, to: i64, value: f32) {
    draw_piece(points, from, to, value, value);
}

// Freehand: the mouse went from (t0, v0) to (t1, v1) (either way round).
pub fn draw_line(points: &mut Vec<AutomationPoint>, t0: i64, v0: f32, t1: i64, v1: f32) {
    let (mut t0, mut v0, mut t1, mut v1) = (t0, v0, t1, v1);
    if t1 < t0 {
        std::mem::swap(&mut t0, &mut t1);
        std::mem::swap(&mut v0, &mut v1);
    }
    if t1 == t0 {
        t1 = t0 + 1;
    }
    draw_piece(points, t0, t1, v0, v1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::meter::PPQ as PQ;

    const PPQ: i64 = PQ as i64;

    fn pt(tick: i64, value: f32, tension: f32, mode: u8) -> AutomationPoint {
        AutomationPoint { tick, value, tension, mode }
    }

    // a ramp 0.2 -> 0.8 over four bars, then down to 0.4 at bar 8
    fn ramp() -> Vec<AutomationPoint> {
        let bar = 4 * PPQ;
        vec![pt(0, 0.2, 0.0, 0), pt(4 * bar, 0.8, 0.0, 0), pt(8 * bar, 0.4, 0.0, 0)]
    }

    fn sorted(p: &[AutomationPoint]) -> bool {
        p.windows(2).all(|w| w[1].tick >= w[0].tick)
    }

    // the old and new curves agree outside [from, to] (sampled every `every` ticks up to `end`)
    fn same_outside(before: &[AutomationPoint], after: &[AutomationPoint], from: i64, to: i64, end: i64, every: i64) -> bool {
        let mut t = 0;
        while t <= end {
            if !(t >= from && t <= to)
                && (automation_curve_at(before, t as f64) - automation_curve_at(after, t as f64)).abs() > 1.0e-4
            {
                return false;
            }
            t += every;
        }
        if from > 0
            && (automation_curve_at(before, from as f64 - 0.5) - automation_curve_at(after, from as f64 - 0.5)).abs() > 1.0e-4
        {
            return false;
        }
        (automation_curve_at(before, to as f64) - automation_curve_at(after, to as f64)).abs() <= 1.0e-4
    }

    fn flat_at(p: &[AutomationPoint], from: i64, to: i64, v: f32) -> bool {
        let mut t = from;
        while t < to {
            if (automation_curve_at(p, t as f64) - v).abs() > 1.0e-5 {
                return false;
            }
            t += 1.max((to - from) / 17);
        }
        (automation_curve_at(p, to as f64 - 0.25) - v).abs() <= 1.0e-5
    }

    // live190ef_draw_cells_cover_the_drag_at_the_grid_width
    #[test]
    fn cells_cover_the_drag_at_the_grid_width() {
        let q = PPQ;
        let s16 = q / 4;
        let bar = 4 * q;
        let t8 = q / 3; // an eighth triplet
        let mut cells = cells_between(s16 + 5, 3 * s16 + 1, s16);
        assert_eq!(cells.len(), 3);
        assert_eq!((cells.first().copied(), cells.last().copied()), (Some(Cell { from: s16, to: 2 * s16 }), Some(Cell { from: 3 * s16, to: 4 * s16 })));
        // the same cells right to left, still in time order
        assert_eq!(cells_between(3 * s16 + 1, s16 + 5, s16), cells);
        // a move inside one cell: that cell
        assert_eq!(cells_between(bar + 10, bar + 900, bar), vec![Cell { from: bar, to: 2 * bar }]);
        // triplet widths: 0..q covered by three eighth-triplet cells
        cells = cells_between(0, q - 1, t8);
        assert_eq!(cells.len(), 3);
        assert_eq!(cells[2].to, q);
        for c in &cells {
            assert_eq!(c.to - c.from, t8);
        }
        // before the song: counted from 0; no grid: nothing
        assert_eq!(cells_between(-500, 10, s16).first().unwrap().from, 0);
        assert!(cells_between(0, 1000, 0).is_empty());
    }

    // live190ef_draw_steps_along_a_move_take_the_mouse_value_over_each_cell
    #[test]
    fn steps_along_a_move_take_the_mouse_value_over_each_cell() {
        let g = PPQ;
        // one cell: the value the mouse has now
        let steps = steps_along(10, 0.1, 20, 0.9, g);
        assert_eq!(steps.len(), 1);
        assert!((steps[0].value - 0.9).abs() < 1.0e-6);
        // across four cells the values follow the line through the cells' middles
        let steps = steps_along(0, 0.0, 4 * g, 1.0, g);
        assert_eq!(steps.len(), 5);
        assert!((steps[0].value - 0.125).abs() < 1.0e-5 && (steps[1].value - 0.375).abs() < 1.0e-5);
        assert!((steps[4].value - 1.0).abs() < 1.0e-5); // (its middle is past the mouse: the end value)
        // right to left the same line
        let back = steps_along(4 * g, 1.0, 0, 0.0, g);
        assert!(back.len() == 5 && (back[1].value - 0.375).abs() < 1.0e-5);
        // values are clamped
        let steps = steps_along(0, 2.0, 0, 2.0, g);
        assert!(steps.len() == 1 && steps[0].value == 1.0);
        assert_eq!(steps_along(0, -1.0, 5, -3.0, g)[0].value, 0.0);
    }

    // live190ef_draw_a_step_is_flat_and_leaves_the_curve_outside_alone
    #[test]
    fn a_step_is_flat_and_leaves_the_curve_outside_alone() {
        let bar = 4 * PPQ;
        let g = PPQ / 4;
        let before = ramp();
        for from in [0, 3 * g, bar, 4 * bar - g, 4 * bar, 6 * bar + 3 * g, 8 * bar, 9 * bar] {
            let mut p = before.clone();
            draw_step(&mut p, from, from + g, 0.65);
            assert!(sorted(&p));
            assert!(flat_at(&p, from, from + g, 0.65));
            assert!(same_outside(&before, &p, from, from + g, 10 * bar, 7));
        }
    }

    // live190ef_draw_adjacent_steps_and_a_redrawn_cell
    #[test]
    fn adjacent_steps_and_a_redrawn_cell() {
        let bar = 4 * PPQ;
        let g = PPQ / 4;
        let before = ramp();
        let mut p = before.clone();
        let values = [0.1, 0.9, 0.9, 0.3];
        for (i, v) in values.iter().enumerate() {
            let i = i as i64;
            draw_step(&mut p, bar + i * g, bar + (i + 1) * g, *v);
        }
        assert!(sorted(&p));
        for (i, v) in values.iter().enumerate() {
            let i = i as i64;
            assert!(flat_at(&p, bar + i * g, bar + (i + 1) * g, *v));
        }
        assert!(same_outside(&before, &p, bar, bar + 4 * g, 10 * bar, 7));
        // the two equal neighbours are one flat run: no point is left in its middle
        let mid = bar + 2 * g;
        assert!(p.iter().all(|x| x.tick != mid));
        // drawing the same cell again replaces it
        let count = p.len();
        draw_step(&mut p, bar + 3 * g, bar + 4 * g, 0.5);
        assert!(flat_at(&p, bar + 3 * g, bar + 4 * g, 0.5) && flat_at(&p, bar + 2 * g, bar + 3 * g, 0.9));
        assert!(p.len() == count && sorted(&p));
        // drawing a cell at the value the curve already has adds no jump
        let mut flat = vec![pt(0, 0.5, 0.0, 0), pt(bar, 0.5, 0.0, 0)];
        draw_step(&mut flat, g, 2 * g, 0.5);
        assert_eq!(flat.len(), 2);
    }

    // live190ef_draw_a_bent_segment_cut_by_a_step_keeps_its_ends
    #[test]
    fn a_bent_segment_cut_by_a_step_keeps_its_ends() {
        let bar = 4 * PPQ;
        let before = vec![pt(0, 0.0, 0.6, 0), pt(2 * bar, 1.0, 0.0, 0), pt(3 * bar, 0.2, 0.0, 0)];
        let mut p = before.clone();
        draw_step(&mut p, bar, bar + PPQ, 0.3);
        assert!(sorted(&p));
        // the values at the edges are the old ones (the cut piece's bend is approximate, as documented)
        assert!((automation_curve_at(&p, bar as f64 - 1.0e-3) - automation_curve_at(&before, bar as f64)).abs() < 1.0e-3);
        assert!((automation_curve_at(&p, (bar + PPQ) as f64) - automation_curve_at(&before, (bar + PPQ) as f64)).abs() < 1.0e-5);
        assert!((automation_curve_at(&p, 2.5 * bar as f64) - automation_curve_at(&before, 2.5 * bar as f64)).abs() < 1.0e-5);
    }

    // live190ef_draw_freehand_replaces_the_points_it_passes
    #[test]
    fn freehand_replaces_the_points_it_passes() {
        let bar = 4 * PPQ;
        let before = ramp();
        let mut p = before.clone();
        // a stroke of three moves, the middle one right to left would be odd: draw left to right, then one backwards
        draw_line(&mut p, bar, 0.1, bar + 200, 0.4);
        draw_line(&mut p, bar + 200, 0.4, bar + 500, 0.2);
        assert!(sorted(&p));
        assert!((automation_curve_at(&p, bar as f64 + 100.0) - 0.25).abs() < 1.0e-4);
        assert!((automation_curve_at(&p, bar as f64 + 350.0) - 0.3).abs() < 1.0e-4);
        assert!(same_outside(&before, &p, bar, bar + 500, 10 * bar, 7));
        // the old point at 4 bars is gone when a stroke crosses it, and the curve after the stroke is the old one
        let mut q = before.clone();
        draw_line(&mut q, 5 * bar, 0.5, 3 * bar, 0.5); // (right to left)
        assert!(q.iter().all(|x| x.tick != 4 * bar));
        assert!(flat_at(&q, 3 * bar, 5 * bar, 0.5));
        assert!(same_outside(&before, &q, 3 * bar, 5 * bar, 10 * bar, 7));
        // a click without a move draws one tick; values are clamped
        let mut r = before;
        draw_line(&mut r, 2 * bar, 3.0, 2 * bar, 3.0);
        assert!(sorted(&r) && automation_curve_at(&r, 2.0 * bar as f64) == 1.0);
        assert!(same_outside(&r, &r, 2 * bar, 2 * bar + 1, 10 * bar, 7));
    }

    // live190ef_draw_into_an_empty_or_one_point_lane
    #[test]
    fn into_an_empty_or_one_point_lane() {
        let mut one = vec![pt(0, 0.7, 0.0, 0)];
        let before = one.clone();
        draw_step(&mut one, 960, 1920, 0.2);
        assert!(sorted(&one) && flat_at(&one, 960, 1920, 0.2) && same_outside(&before, &one, 960, 1920, 8000, 7));
        // a step at the very start of the song needs no left edge
        let mut start = vec![pt(0, 0.7, 0.0, 0)];
        draw_step(&mut start, 0, 240, 0.1);
        assert!(start[0].tick == 0 && start[0].value == 0.1 && flat_at(&start, 0, 240, 0.1));
        assert!((automation_curve_at(&start, 300.0) - 0.7).abs() < 1.0e-6);
        // nothing to draw
        let mut same = before;
        draw_step(&mut same, 500, 500, 0.3);
        assert_eq!(same, vec![pt(0, 0.7, 0.0, 0)]);
    }

    // live190ef_draw_mode_switch_and_listeners
    #[test]
    fn switch_and_listeners() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;
        set(false);
        let calls = Arc::new(AtomicUsize::new(0));
        let last = Arc::new(AtomicBool::new(false));
        let (seen_calls, seen_last) = (Arc::clone(&calls), Arc::clone(&last));
        let id = add_listener(move |on| {
            seen_calls.fetch_add(1, Ordering::Relaxed);
            seen_last.store(on, Ordering::Relaxed);
        });
        toggle();
        assert!(is_on() && calls.load(Ordering::Relaxed) == 1 && last.load(Ordering::Relaxed));
        set(true); // no change: no call
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        toggle();
        assert!(!is_on() && calls.load(Ordering::Relaxed) == 2 && !last.load(Ordering::Relaxed));
        remove_listener(id);
        toggle();
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        set(false);
    }
}
