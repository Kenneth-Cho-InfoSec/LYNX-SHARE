//! Draw Mode: the grid cells a drag covers, the steps it draws, and drawing into an
//! automation point list. Port of `src/core/DrawMode.h` / `DrawMode.cpp`. No JUCE.

use lynx_core::song::{automation_curve_at, AutomationPoint};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

// ---- the switch (a preference of the session, not of a project) ----

static ON: AtomicBool = AtomicBool::new(false);
static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

thread_local! {
    static LISTENERS: RefCell<BTreeMap<usize, Rc<dyn Fn(bool)>>> = RefCell::new(BTreeMap::new());
}

pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set(on: bool) {
    if on == is_on() {
        return;
    }
    ON.store(on, Ordering::Relaxed);
    // (a listener may remove itself: call a copy of the list)
    let copy: Vec<Rc<dyn Fn(bool)>> = LISTENERS.with(|all| all.borrow().values().cloned().collect());
    for fn_ in copy {
        fn_(on);
    }
}

pub fn toggle() {
    set(!is_on());
}

/// Returns an id for [`remove_listener`].
pub fn add_listener<F: Fn(bool) + 'static>(listener: F) -> usize {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    LISTENERS.with(|all| all.borrow_mut().insert(id, Rc::new(listener)));
    id
}

pub fn remove_listener(id: usize) {
    LISTENERS.with(|all| {
        all.borrow_mut().remove(&id);
    });
}

// ---- the grid ----

/// One cell of the grid: `[from, to)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub from: i64,
    pub to: i64,
}

/// The cells of a grid of `grid` ticks (counted from tick 0) a drag from `t0` to `t1`
/// passes over, left to right (`t1` may be before `t0`). Ticks below 0 count as 0.
/// `grid <= 0`: none.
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

/// A step to draw: a cell and its value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Step {
    pub cell: Cell,
    pub value: f32,
}

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// The steps of one mouse move from `(t0, v0)` to `(t1, v1)`: each cell passed takes the
/// value the mouse had over the cell's middle, on the straight line between the two
/// positions (clamped to the move's ends, then to 0..1); a move that stays in one cell
/// gives that cell the value `v1`.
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

fn same(a: f32, b: f32) -> bool {
    // (the old curve just left of an edge is read 1e-6 tick early: equal within this is the same value)
    (a - b).abs() <= 1.0e-5
}

/// The curve over `[from, to]` becomes a straight piece from `v_from` to `v_to`; before
/// `from` and from `to` on it stays as it was. Points stay sorted; points that only repeat
/// a flat run inside `[from, to]` are merged. Values are clamped to 0..1.
pub fn draw_piece(points: &mut Vec<AutomationPoint>, from: i64, to: i64, v_from: f32, v_to: f32) {
    let from = from.max(0);
    if to <= from {
        return;
    }
    let v_from = clamp01(v_from);
    let v_to = clamp01(v_to);

    // the old curve at the edges: the value just left of `from` (a jump there keeps its
    // left side) and the value at `to`
    let left = automation_curve_at(points, from as f64 - 1.0e-6);
    let right = automation_curve_at(points, to as f64);
    let any_before = points.iter().any(|p| p.tick < from);

    // the point that starts the curve after `to`: the last one on `to` itself if there is
    // one (it keeps its segment's mode and bend); otherwise a new one, cut from the segment
    // that crosses `to` (its mode and bend)
    let mut last_at_to: Option<usize> = None;
    let mut crossing: Option<usize> = None;
    for (i, p) in points.iter().enumerate() {
        if p.tick == to {
            last_at_to = Some(i);
        }
        if p.tick < to {
            crossing = Some(i);
        }
    }
    let mut after = AutomationPoint { tick: to, value: right, tension: 0.0, mode: 0 };
    let keep_after = last_at_to.is_some();
    let any_after = points.iter().any(|p| p.tick > to);
    if !keep_after {
        if let Some(c) = crossing {
            if any_after {
                after.mode = points[c].mode;
                after.tension = points[c].tension;
            }
        }
    }

    // out with what was in [from, to) and the earlier points on `to`
    let mut kept = Vec::with_capacity(points.len() + 4);
    for (i, p) in points.iter().enumerate() {
        let t = p.tick;
        if (t >= from && t < to) || (t == to && Some(i) != last_at_to) {
            continue;
        }
        kept.push(*p);
    }

    let mut piece = Vec::with_capacity(4);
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

    // tidy the drawn range: a point that repeats the next one (same tick and value) goes;
    // so does the middle of three points with one value (a flat run stays flat whatever
    // the segments' modes)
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

/// A step: `[from, to)` flat at `value`.
pub fn draw_step(points: &mut Vec<AutomationPoint>, from: i64, to: i64, value: f32) {
    draw_piece(points, from, to, value, value);
}

/// Freehand: the mouse went from `(t0, v0)` to `(t1, v1)` (either way round).
pub fn draw_line(points: &mut Vec<AutomationPoint>, mut t0: i64, mut v0: f32, mut t1: i64, mut v1: f32) {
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
    use lynx_core::song::meter::PPQ;

    const PPQ_I: i64 = PPQ as i64;

    fn pt(tick: i64, value: f32, tension: f32, mode: u8) -> AutomationPoint {
        AutomationPoint { tick, value, tension, mode }
    }

    fn ramp() -> Vec<AutomationPoint> {
        let bar = 4 * PPQ_I;
        vec![pt(0, 0.2, 0.0, 0), pt(4 * bar, 0.8, 0.0, 0), pt(8 * bar, 0.4, 0.0, 0)]
    }

    fn sorted(p: &[AutomationPoint]) -> bool {
        p.windows(2).all(|w| w[0].tick <= w[1].tick)
    }

    fn same_outside(before: &[AutomationPoint], after: &[AutomationPoint], from: i64, to: i64, end: i64) -> bool {
        let every = 7;
        let mut t = 0;
        while t <= end {
            if !(t >= from && t <= to) && (automation_curve_at(before, t as f64) - automation_curve_at(after, t as f64)).abs() > 1.0e-4 {
                return false;
            }
            t += every;
        }
        if from > 0 && (automation_curve_at(before, from as f64 - 0.5) - automation_curve_at(after, from as f64 - 0.5)).abs() > 1.0e-4 {
            return false;
        }
        (automation_curve_at(before, to as f64) - automation_curve_at(after, to as f64)).abs() <= 1.0e-4
    }

    fn flat_at(p: &[AutomationPoint], from: i64, to: i64, v: f32) -> bool {
        let step = 1.max((to - from) / 17);
        let mut t = from;
        while t < to {
            if (automation_curve_at(p, t as f64) - v).abs() > 1.0e-5 {
                return false;
            }
            t += step;
        }
        (automation_curve_at(p, to as f64 - 0.25) - v).abs() <= 1.0e-5
    }

    #[test]
    fn draw_cells_cover_the_drag_at_the_grid_width() {
        let q = PPQ_I;
        let s16 = q / 4;
        let bar = 4 * q;
        let t8 = q / 3;
        let mut cells = cells_between(s16 + 5, 3 * s16 + 1, s16);
        assert_eq!(cells.len(), 3);
        assert_eq!(cells[0], Cell { from: s16, to: 2 * s16 });
        assert_eq!(cells[2], Cell { from: 3 * s16, to: 4 * s16 });
        assert_eq!(cells_between(3 * s16 + 1, s16 + 5, s16), cells);
        assert_eq!(cells_between(bar + 10, bar + 900, bar), vec![Cell { from: bar, to: 2 * bar }]);
        cells = cells_between(0, q - 1, t8);
        assert_eq!(cells.len(), 3);
        assert_eq!(cells[2].to, q);
        for c in &cells {
            assert_eq!(c.to - c.from, t8);
        }
        assert_eq!(cells_between(-500, 10, s16)[0].from, 0);
        assert!(cells_between(0, 1000, 0).is_empty());
    }

    #[test]
    fn draw_steps_along_a_move_take_the_mouse_value_over_each_cell() {
        let g = PPQ_I;
        let steps = steps_along(10, 0.1, 20, 0.9, g);
        assert_eq!(steps.len(), 1);
        assert!((steps[0].value - 0.9).abs() < 1.0e-6);
        let steps = steps_along(0, 0.0, 4 * g, 1.0, g);
        assert_eq!(steps.len(), 5);
        assert!((steps[0].value - 0.125).abs() < 1.0e-5);
        assert!((steps[1].value - 0.375).abs() < 1.0e-5);
        assert!((steps[4].value - 1.0).abs() < 1.0e-5);
        let back = steps_along(4 * g, 1.0, 0, 0.0, g);
        assert_eq!(back.len(), 5);
        assert!((back[1].value - 0.375).abs() < 1.0e-5);
        let steps = steps_along(0, 2.0, 0, 2.0, g);
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].value, 1.0);
        assert_eq!(steps_along(0, -1.0, 5, -3.0, g)[0].value, 0.0);
    }

    #[test]
    fn draw_a_step_is_flat_and_leaves_the_curve_outside_alone() {
        let bar = 4 * PPQ_I;
        let g = PPQ_I / 4;
        let before = ramp();
        for from in [0, 3 * g, bar, 4 * bar - g, 4 * bar, 6 * bar + 3 * g, 8 * bar, 9 * bar] {
            let mut p = before.clone();
            draw_step(&mut p, from, from + g, 0.65);
            assert!(sorted(&p));
            assert!(flat_at(&p, from, from + g, 0.65));
            assert!(same_outside(&before, &p, from, from + g, 10 * bar));
        }
    }

    #[test]
    fn draw_adjacent_steps_and_a_redrawn_cell() {
        let bar = 4 * PPQ_I;
        let g = PPQ_I / 4;
        let before = ramp();
        let mut p = before.clone();
        let values = [0.1f32, 0.9, 0.9, 0.3];
        for (i, v) in values.iter().enumerate() {
            let i = i as i64;
            draw_step(&mut p, bar + i * g, bar + (i + 1) * g, *v);
        }
        assert!(sorted(&p));
        for (i, v) in values.iter().enumerate() {
            let i = i as i64;
            assert!(flat_at(&p, bar + i * g, bar + (i + 1) * g, *v));
        }
        assert!(same_outside(&before, &p, bar, bar + 4 * g, 10 * bar));
        let mid = bar + 2 * g;
        assert!(!p.iter().any(|x| x.tick == mid));
        let count = p.len();
        draw_step(&mut p, bar + 3 * g, bar + 4 * g, 0.5);
        assert!(flat_at(&p, bar + 3 * g, bar + 4 * g, 0.5));
        assert!(flat_at(&p, bar + 2 * g, bar + 3 * g, 0.9));
        assert_eq!(p.len(), count);
        assert!(sorted(&p));
        let mut flat = vec![pt(0, 0.5, 0.0, 0), pt(bar, 0.5, 0.0, 0)];
        draw_step(&mut flat, g, 2 * g, 0.5);
        assert_eq!(flat.len(), 2);
    }

    #[test]
    fn draw_a_bent_segment_cut_by_a_step_keeps_its_ends() {
        let bar = 4 * PPQ_I;
        let before = vec![pt(0, 0.0, 0.6, 0), pt(2 * bar, 1.0, 0.0, 0), pt(3 * bar, 0.2, 0.0, 0)];
        let mut p = before.clone();
        draw_step(&mut p, bar, bar + PPQ_I, 0.3);
        assert!(sorted(&p));
        assert!((automation_curve_at(&p, bar as f64 - 1.0e-3) - automation_curve_at(&before, bar as f64)).abs() < 1.0e-3);
        assert!(
            (automation_curve_at(&p, (bar + PPQ_I) as f64) - automation_curve_at(&before, (bar + PPQ_I) as f64)).abs() < 1.0e-5
        );
        assert!((automation_curve_at(&p, 2.5 * bar as f64) - automation_curve_at(&before, 2.5 * bar as f64)).abs() < 1.0e-5);
    }

    #[test]
    fn draw_freehand_replaces_the_points_it_passes() {
        let bar = 4 * PPQ_I;
        let before = ramp();
        let mut p = before.clone();
        draw_line(&mut p, bar, 0.1, bar + 200, 0.4);
        draw_line(&mut p, bar + 200, 0.4, bar + 500, 0.2);
        assert!(sorted(&p));
        assert!((automation_curve_at(&p, bar as f64 + 100.0) - 0.25).abs() < 1.0e-4);
        assert!((automation_curve_at(&p, bar as f64 + 350.0) - 0.3).abs() < 1.0e-4);
        assert!(same_outside(&before, &p, bar, bar + 500, 10 * bar));
        let mut q = before.clone();
        draw_line(&mut q, 5 * bar, 0.5, 3 * bar, 0.5);
        assert!(!q.iter().any(|x| x.tick == 4 * bar));
        assert!(flat_at(&q, 3 * bar, 5 * bar, 0.5));
        assert!(same_outside(&before, &q, 3 * bar, 5 * bar, 10 * bar));
        let mut r = before.clone();
        draw_line(&mut r, 2 * bar, 3.0, 2 * bar, 3.0);
        assert!(sorted(&r));
        assert_eq!(automation_curve_at(&r, 2.0 * bar as f64), 1.0);
        assert!(same_outside(&before, &r, 2 * bar, 2 * bar + 1, 10 * bar));
    }

    #[test]
    fn draw_into_an_empty_or_one_point_lane() {
        let mut one = vec![pt(0, 0.7, 0.0, 0)];
        let before = one.clone();
        draw_step(&mut one, 960, 1920, 0.2);
        assert!(sorted(&one));
        assert!(flat_at(&one, 960, 1920, 0.2));
        assert!(same_outside(&before, &one, 960, 1920, 8000));
        let mut start = vec![pt(0, 0.7, 0.0, 0)];
        draw_step(&mut start, 0, 240, 0.1);
        assert_eq!(start[0].tick, 0);
        assert_eq!(start[0].value, 0.1);
        assert!(flat_at(&start, 0, 240, 0.1));
        assert!((automation_curve_at(&start, 300.0) - 0.7).abs() < 1.0e-6);
        let mut unchanged = before.clone();
        draw_step(&mut unchanged, 500, 500, 0.3);
        assert_eq!(unchanged, before);
    }

    #[test]
    fn draw_mode_switch_and_listeners() {
        set(false);
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let last = std::rc::Rc::new(std::cell::Cell::new(false));
        let (c, l) = (calls.clone(), last.clone());
        let id = add_listener(move |on| {
            c.set(c.get() + 1);
            l.set(on);
        });
        toggle();
        assert!(is_on() && calls.get() == 1 && last.get());
        set(true);
        assert_eq!(calls.get(), 1);
        toggle();
        assert!(!is_on() && calls.get() == 2 && !last.get());
        remove_listener(id);
        toggle();
        assert_eq!(calls.get(), 2);
        set(false);
    }
}
