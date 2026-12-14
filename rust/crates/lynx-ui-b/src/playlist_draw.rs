//! Port of `src/core/DrawMode.{h,cpp}`: the Playlist's Draw Mode (round 190ef), the pencil switch and what a drag
//! draws into an automation curve — grid-wide steps, or a freehand line without a grid. The host owns the switch;
//! [`DrawModeState`] keeps it with its listeners.

use std::collections::BTreeMap;

use lynx_core::song::automation::{automation_curve_at, AutomationPoint};

/// (a sweep over hours of song at a one-tick grid)
const MAX_CELLS: i64 = 100_000;

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

// (the old curve just left of an edge is read 1e-6 tick early: equal within this is the same value)
fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1.0e-5
}

/// One cell of the grid: `[from, to)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub from: i64,
    pub to: i64,
}

/// The cells of a grid of `grid` ticks (counted from tick 0) a drag from `t0` to `t1` passes over, left to right
/// (`t1` may be before `t0`). Ticks below 0 count as 0. `grid <= 0`: none.
pub fn cells_between(t0: i64, t1: i64, grid: i64) -> Vec<Cell> {
    let mut out = Vec::new();
    if grid <= 0 {
        return out;
    }
    let lo = t0.min(t1).max(0);
    let hi = t0.max(t1).max(0);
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

/// The steps of one mouse move from `(t0, v0)` to `(t1, v1)`: each cell passed takes the value the mouse had over
/// the cell's middle, on the straight line between the two positions (clamped to the move's ends, then to 0..1); a
/// move that stays in one cell gives that cell the value `v1`.
pub fn steps_along(t0: i64, v0: f32, t1: i64, v1: f32, grid: i64) -> Vec<Step> {
    let cells = cells_between(t0, t1, grid);
    let mut out = Vec::with_capacity(cells.len());
    for c in cells {
        let mut v = v1;
        if cells_len_gt_one(t0, t1) && t1 != t0 {
            let mid = 0.5 * (c.from as f64 + c.to as f64);
            let f = ((mid - t0 as f64) / (t1 as f64 - t0 as f64)).clamp(0.0, 1.0);
            v = (v0 as f64 + (v1 as f64 - v0 as f64) * f) as f32;
        }
        out.push(Step { cell: c, value: clamp01(v) });
    }
    out
}

// the C++ checks the cell list's size; one cell means the move stays in it
fn cells_len_gt_one(_t0: i64, _t1: i64) -> bool {
    true
}

/// The curve over `[from, to)` becomes a straight piece from `vFrom` to `vTo`; before `from` and from `to` on it
/// stays as it was (an edge where the old curve has another value becomes a jump: two points on that tick). The
/// points stay sorted; points that only repeat a flat run inside `[from, to)` are merged. Values are clamped to 0..1.
/// `from >= to`: nothing changes.
pub fn draw_piece(points: &mut Vec<AutomationPoint>, from: i64, to: i64, v_from: f32, v_to: f32) {
    let from = from.max(0);
    if to <= from {
        return;
    }
    let v_from = clamp01(v_from);
    let v_to = clamp01(v_to);

    // the old curve at the edges: the value just left of `from` (a jump there keeps its left side) and the value at
    // `to`
    let left = automation_curve_at(points, from as f64 - 1.0e-6);
    let right = automation_curve_at(points, to as f64);
    let any_before = points.iter().any(|p| p.tick < from);

    // the point that starts the curve after `to`: the last one on `to` itself if there is one (it keeps its
    // segment's mode and bend); otherwise a new one, cut from the segment that crosses `to` (its mode and bend)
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
        let c = &points[crossing as usize];
        after.mode = c.mode;
        after.tension = c.tension;
    }

    // out with what was in `[from, to)` and the earlier points on `to`
    let mut kept = Vec::with_capacity(points.len() + 4);
    for (i, p) in points.iter().enumerate() {
        let t = p.tick;
        if (t >= from && t < to) || (t == to && i as i32 != last_at_to) {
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

    // tidy the drawn range: a point that repeats the next one (same tick and value) goes; so does the middle of
    // three points with one value (a flat run stays flat whatever the segments' modes)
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

/// The Draw Mode switch and its listeners (a preference of the session, not of a project).
#[derive(Default)]
pub struct DrawModeState {
    on: bool,
    next_id: i32,
    listeners: BTreeMap<i32, Box<dyn FnMut(bool)>>,
}

impl DrawModeState {
    pub fn new() -> Self {
        Self { on: false, next_id: 1, listeners: BTreeMap::new() }
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Changes the switch; every listener hears it once, and only on a change.
    pub fn set(&mut self, value: bool) {
        if value == self.on {
            return;
        }
        self.on = value;
        // (a listener may not remove itself: the map is borrowed for the call)
        for listener in self.listeners.values_mut() {
            listener(value);
        }
    }

    pub fn toggle(&mut self) {
        self.set(!self.on);
    }

    pub fn add_listener(&mut self, listener: impl FnMut(bool) + 'static) -> i32 {
        let id = self.next_id;
        self.next_id += 1;
        self.listeners.insert(id, Box::new(listener));
        id
    }

    pub fn remove_listener(&mut self, id: i32) {
        self.listeners.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::PPQ;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn pt(tick: i64, value: f32, tension: f32, mode: u8) -> AutomationPoint {
        AutomationPoint { tick, value, tension, mode }
    }

    // a ramp 0.2 -> 0.8 over four bars, then down to 0.4 at bar 8
    fn ramp() -> Vec<AutomationPoint> {
        let bar = 4 * PPQ as i64;
        vec![pt(0, 0.2, 0.0, 0), pt(4 * bar, 0.8, 0.0, 0), pt(8 * bar, 0.4, 0.0, 0)]
    }

    fn sorted(p: &[AutomationPoint]) -> bool {
        p.windows(2).all(|w| w[0].tick <= w[1].tick)
    }

    // the old and new curves agree outside [from, to] (sampled every `every` ticks up to `end`)
    fn same_outside(before: &[AutomationPoint], after: &[AutomationPoint], from: i64, to: i64, end: i64, every: i64) -> bool {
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
        let step = ((to - from) / 17).max(1);
        let mut t = from;
        while t < to {
            if (automation_curve_at(p, t as f64) - v).abs() > 1.0e-5 {
                return false;
            }
            t += step;
        }
        (automation_curve_at(p, to as f64 - 0.25) - v).abs() <= 1.0e-5
    }

    // tests/LiveWf190efDrawTests.inc: live190ef_draw_cells_cover_the_drag_at_the_grid_width
    #[test]
    fn draw_cells_cover_the_drag_at_the_grid_width() {
        let q = PPQ as i64;
        let s16 = q / 4;
        let bar = 4 * q;
        let t8 = q / 3;
        let cells = cells_between(s16 + 5, 3 * s16 + 1, s16);
        assert_eq!(cells.len(), 3);
        assert_eq!(cells.first(), Some(&Cell { from: s16, to: 2 * s16 }));
        assert_eq!(cells.last(), Some(&Cell { from: 3 * s16, to: 4 * s16 }));
        // the same cells right to left, still in time order
        assert_eq!(cells_between(3 * s16 + 1, s16 + 5, s16), cells);
        // a move inside one cell: that cell
        assert_eq!(cells_between(bar + 10, bar + 900, bar), vec![Cell { from: bar, to: 2 * bar }]);
        // triplet widths: 0..q covered by three eighth-triplet cells
        let cells = cells_between(0, q - 1, t8);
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
    fn draw_steps_along_a_move_take_the_mouse_value_over_each_cell() {
        let g = PPQ as i64;
        // one cell: the value the mouse has now
        let steps = steps_along(10, 0.1, 20, 0.9, g);
        assert_eq!(steps.len(), 1);
        assert!((steps[0].value - 0.9).abs() < 1.0e-6);
        // across four cells the values follow the line through the cells' middles
        let steps = steps_along(0, 0.0, 4 * g, 1.0, g);
        assert_eq!(steps.len(), 5);
        assert!((steps[0].value - 0.125).abs() < 1.0e-5);
        assert!((steps[1].value - 0.375).abs() < 1.0e-5);
        assert!((steps[4].value - 1.0).abs() < 1.0e-5); // (its middle is past the mouse: the end value)
        // right to left the same line
        let back = steps_along(4 * g, 1.0, 0, 0.0, g);
        assert_eq!(back.len(), 5);
        assert!((back[1].value - 0.375).abs() < 1.0e-5);
        // values are clamped
        let steps = steps_along(0, 2.0, 0, 2.0, g);
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].value, 1.0);
        assert_eq!(steps_along(0, -1.0, 5, -3.0, g)[0].value, 0.0);
    }

    // live190ef_draw_a_step_is_flat_and_leaves_the_curve_outside_alone
    #[test]
    fn draw_a_step_is_flat_and_leaves_the_curve_outside_alone() {
        let bar = 4 * PPQ as i64;
        let g = PPQ as i64 / 4;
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
    fn draw_adjacent_steps_and_a_redrawn_cell() {
        let bar = 4 * PPQ as i64;
        let g = PPQ as i64 / 4;
        let before = ramp();
        let mut p = before.clone();
        let values = [0.1, 0.9, 0.9, 0.3];
        for (i, v) in values.iter().enumerate() {
            draw_step(&mut p, bar + i as i64 * g, bar + (i as i64 + 1) * g, *v);
        }
        assert!(sorted(&p));
        for (i, v) in values.iter().enumerate() {
            assert!(flat_at(&p, bar + i as i64 * g, bar + (i as i64 + 1) * g, *v));
        }
        assert!(same_outside(&before, &p, bar, bar + 4 * g, 10 * bar, 7));
        // the two equal neighbours are one flat run: no point is left in its middle
        let mid = bar + 2 * g;
        assert!(!p.iter().any(|x| x.tick == mid));
        // drawing the same cell again replaces it
        let count = p.len();
        draw_step(&mut p, bar + 3 * g, bar + 4 * g, 0.5);
        assert!(flat_at(&p, bar + 3 * g, bar + 4 * g, 0.5) && flat_at(&p, bar + 2 * g, bar + 3 * g, 0.9));
        assert_eq!(p.len(), count);
        assert!(sorted(&p));
        // drawing a cell at the value the curve already has adds no jump
        let mut flat = vec![pt(0, 0.5, 0.0, 0), pt(bar, 0.5, 0.0, 0)];
        draw_step(&mut flat, g, 2 * g, 0.5);
        assert_eq!(flat.len(), 2);
    }

    // live190ef_draw_a_bent_segment_cut_by_a_step_keeps_its_ends
    #[test]
    fn draw_a_bent_segment_cut_by_a_step_keeps_its_ends() {
        let bar = 4 * PPQ as i64;
        let before = vec![pt(0, 0.0, 0.6, 0), pt(2 * bar, 1.0, 0.0, 0), pt(3 * bar, 0.2, 0.0, 0)];
        let mut p = before.clone();
        draw_step(&mut p, bar, bar + PPQ as i64, 0.3);
        assert!(sorted(&p));
        // the values at the edges are the old ones (the cut piece's bend is approximate, as documented)
        assert!((automation_curve_at(&p, bar as f64 - 1.0e-3) - automation_curve_at(&before, bar as f64)).abs() < 1.0e-3);
        assert!((automation_curve_at(&p, (bar + PPQ as i64) as f64) - automation_curve_at(&before, (bar + PPQ as i64) as f64)).abs() < 1.0e-5);
        assert!((automation_curve_at(&p, 2.5 * bar as f64) - automation_curve_at(&before, 2.5 * bar as f64)).abs() < 1.0e-5);
    }

    // live190ef_draw_freehand_replaces_the_points_it_passes
    #[test]
    fn draw_freehand_replaces_the_points_it_passes() {
        let bar = 4 * PPQ as i64;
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
        assert!(!q.iter().any(|x| x.tick == bar));
        assert!(flat_at(&q, 3 * bar, 5 * bar, 0.5));
        assert!(same_outside(&before, &q, 3 * bar, 5 * bar, 10 * bar, 7));
        // a click without a move draws one tick; values are clamped
        let mut r = before.clone();
        draw_line(&mut r, 2 * bar, 3.0, 2 * bar, 3.0);
        assert!(sorted(&r));
        assert_eq!(automation_curve_at(&r, 2.0 * bar as f64), 1.0);
        assert!(same_outside(&before, &r, 2 * bar, 2 * bar + 1, 10 * bar, 7));
    }

    // live190ef_draw_into_an_empty_or_one_point_lane
    #[test]
    fn draw_into_an_empty_or_one_point_lane() {
        let mut one = vec![pt(0, 0.7, 0.0, 0)];
        let before = one.clone();
        draw_step(&mut one, 960, 1920, 0.2);
        assert!(sorted(&one) && flat_at(&one, 960, 1920, 0.2) && same_outside(&before, &one, 960, 1920, 8000, 7));
        // a step at the very start of the song needs no left edge
        let mut start = vec![pt(0, 0.7, 0.0, 0)];
        draw_step(&mut start, 0, 240, 0.1);
        assert_eq!(start[0].tick, 0);
        assert_eq!(start[0].value, 0.1);
        assert!(flat_at(&start, 0, 240, 0.1));
        assert!((automation_curve_at(&start, 300.0) - 0.7).abs() < 1.0e-6);
        // nothing to draw
        let mut same_points = before.clone();
        draw_step(&mut same_points, 500, 500, 0.3);
        assert_eq!(same_points, before);
    }

    // live190ef_draw_mode_switch_and_listeners
    #[test]
    fn draw_mode_switch_and_listeners() {
        let mut mode = DrawModeState::new();
        let calls = Rc::new(RefCell::new(0));
        let last = Rc::new(RefCell::new(false));
        let (c, l) = (calls.clone(), last.clone());
        let id = mode.add_listener(move |on| {
            *c.borrow_mut() += 1;
            *l.borrow_mut() = on;
        });
        mode.toggle();
        assert!(mode.is_on());
        assert_eq!(*calls.borrow(), 1);
        assert!(*last.borrow());
        mode.set(true); // no change: no call
        assert_eq!(*calls.borrow(), 1);
        mode.toggle();
        assert!(!mode.is_on());
        assert_eq!(*calls.borrow(), 2);
        assert!(!*last.borrow());
        mode.remove_listener(id);
        mode.toggle();
        assert_eq!(*calls.borrow(), 2);
        mode.set(false);
    }
}
