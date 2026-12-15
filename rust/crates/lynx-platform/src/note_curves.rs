//! Port of `src/core/NoteCurves.h`: a note's own MPE expression curves.
//!
//! Pitch (cents added to the note's fine pitch), timbre (0..1, the Mod X law) and pressure (0..1),
//! each a list of breakpoints from the note's start, linear between them, held before the first and
//! after the last. An empty lane means the note's own value the whole time.
//!
//! `NoteCurvesRef` is the value-semantic handle a note holds: one pointer (none = no curves), a
//! deep copy, compared by content. Fully standalone (standard library only).

use std::ops::Deref;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NoteCurvePoint {
    /// From the note's start (ticks, 960 per quarter), >= 0.
    pub tick: f32,
    /// Pitch: cents; timbre / pressure: 0..1.
    pub value: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NoteCurveLane {
    Pitch = 0,
    Timbre = 1,
    Pressure = 2,
}

pub const NOTE_CURVE_LANE_COUNT: usize = 3;

impl NoteCurveLane {
    pub const ALL: [NoteCurveLane; NOTE_CURVE_LANE_COUNT] = [NoteCurveLane::Pitch, NoteCurveLane::Timbre, NoteCurveLane::Pressure];

    pub fn index(self) -> usize {
        self as usize
    }
}

pub mod notecurves {
    use super::*;

    /// +-48 semitones, the MPE per-note bend range (and Live's).
    pub const MAX_PITCH_CENTS: f32 = 4800.0;
    /// Per lane (a recorded take is thinned well below this).
    pub const MAX_POINTS: usize = 4096;

    pub fn clamp_value(lane: NoteCurveLane, v: f32) -> f32 {
        if !v.is_finite() {
            return match lane {
                NoteCurveLane::Pitch => 0.0,
                NoteCurveLane::Timbre => 0.5,
                NoteCurveLane::Pressure => 0.0,
            };
        }
        match lane {
            NoteCurveLane::Pitch => v.clamp(-MAX_PITCH_CENTS, MAX_PITCH_CENTS),
            _ => v.clamp(0.0, 1.0),
        }
    }

    /// The value a lane has without any point (what the note's own fields already give).
    pub fn neutral(lane: NoteCurveLane) -> f32 {
        if lane == NoteCurveLane::Timbre { 0.5 } else { 0.0 }
    }

    /// The note's curves for its part `[from, to)` (ticks from its start) when a note is cut there
    /// (split, chop, slice): the points inside, moved to start at `from`, with the values at both
    /// edges added so the piece sounds as before.
    pub fn slice(curves: &NoteCurvesRef, from: f64, to: f64) -> NoteCurvesRef {
        if !curves.has() || to <= from {
            return NoteCurvesRef::default();
        }
        let mut c = NoteCurves::default();
        for i in 0..NOTE_CURVE_LANE_COUNT {
            let l = NoteCurveLane::ALL[i];
            let p = curves.lane(l);
            if p.is_empty() {
                continue;
            }
            let q = c.lane_mut(l);
            q.push(NoteCurvePoint { tick: 0.0, value: curves.value_at(l, from, 0.0) });
            for point in p {
                if point.tick as f64 > from && (point.tick as f64) < to {
                    q.push(NoteCurvePoint { tick: (point.tick as f64 - from) as f32, value: point.value });
                }
            }
            if p.len() >= 2 {
                q.push(NoteCurvePoint { tick: (to - from) as f32, value: curves.value_at(l, to, 0.0) });
            }
        }
        NoteCurvesRef::from(c)
    }

    /// Times scaled by `factor` (a note stretched with its curves, as Live does).
    pub fn scale(curves: &mut NoteCurvesRef, factor: f64) {
        if !curves.has() || !(factor > 0.0) || !factor.is_finite() || factor == 1.0 {
            return;
        }
        {
            let c = curves.edit();
            for lane in &mut c.lanes {
                for point in lane {
                    point.tick = (point.tick as f64 * factor) as f32;
                }
            }
        }
        curves.tidy();
    }

    /// Ramer-Douglas-Peucker thinning of a recorded lane: the points needed to stay within
    /// `tolerance` of the take (pitch: cents, timbre / pressure: 0..1). The first and the last point
    /// stay.
    pub fn thin(input: &[NoteCurvePoint], tolerance: f32) -> Vec<NoteCurvePoint> {
        if input.len() <= 2 {
            return input.to_vec();
        }
        let mut keep = vec![false; input.len()];
        keep[0] = true;
        keep[input.len() - 1] = true;
        let mut stack = vec![(0usize, input.len() - 1)];
        while let Some((a, b)) = stack.pop() {
            if b <= a + 1 {
                continue;
            }
            let ta = input[a].tick as f64;
            let tb = input[b].tick as f64;
            let mut worst = 0.0;
            let mut at = a;
            for i in a + 1..b {
                let t = if tb > ta { (input[i].tick as f64 - ta) / (tb - ta) } else { 0.0 };
                let line = input[a].value as f64 + (input[b].value as f64 - input[a].value as f64) * t;
                let d = (input[i].value as f64 - line).abs();
                if d > worst {
                    worst = d;
                    at = i;
                }
            }
            if worst > tolerance as f64 {
                keep[at] = true;
                stack.push((a, at));
                stack.push((at, b));
            }
        }
        input.iter().zip(keep).filter_map(|(p, k)| k.then_some(*p)).collect()
    }

    pub fn thin_tolerance(lane: NoteCurveLane) -> f32 {
        if lane == NoteCurveLane::Pitch { 1.0 } else { 0.004 }
    }

    /// A lane drawn into for the first time starts from the note's own value at tick 0 (`base`: 0
    /// cents, its Mod X, its pressure), so a bend drawn in the note's second half leaves the first
    /// half as it was.
    pub fn start_lane(p: &mut Vec<NoteCurvePoint>, base: f32, tick: f64) {
        if p.is_empty() && tick > 0.0 {
            p.push(NoteCurvePoint { tick: 0.0, value: base });
        }
    }

    /// Adds (or replaces, on the same tick) a point; returns its index.
    pub fn add_point(curves: &mut NoteCurvesRef, lane: NoteCurveLane, tick: f64, value: f32, base: f32) -> i32 {
        let p = curves.edit().lane_mut(lane);
        let tick = tick.max(0.0);
        start_lane(p, base, tick);
        let at = p.partition_point(|q| (q.tick as f64) < tick);
        let point = NoteCurvePoint { tick: tick as f32, value: clamp_value(lane, value) };
        if at < p.len() && p[at].tick as f64 == point.tick as f64 {
            p[at] = point;
        } else {
            p.insert(at, point);
        }
        at as i32
    }

    /// Moves point `index` to (tick, value), kept between its neighbours (their ticks +- 1, so the
    /// order stays).
    pub fn move_point(curves: &mut NoteCurvesRef, lane: NoteCurveLane, index: i32, tick: f64, value: f32) {
        if !curves.has() {
            return;
        }
        let p = curves.edit().lane_mut(lane);
        if index < 0 || index as usize >= p.len() {
            return;
        }
        let i = index as usize;
        let lo = if i > 0 { p[i - 1].tick as f64 + 1.0 } else { 0.0 };
        let hi = if i + 1 < p.len() { p[i + 1].tick as f64 - 1.0 } else { 1.0e9 };
        p[i] = NoteCurvePoint { tick: tick.clamp(lo, lo.max(hi)) as f32, value: clamp_value(lane, value) };
    }

    pub fn remove_point(curves: &mut NoteCurvesRef, lane: NoteCurveLane, index: i32) {
        if !curves.has() {
            return;
        }
        {
            let p = curves.edit().lane_mut(lane);
            if index >= 0 && (index as usize) < p.len() {
                p.remove(index as usize);
            }
        }
        curves.tidy();
    }

    /// Freehand drawing from (t0, v0) to (t1, v1): the points between the two ticks are replaced by
    /// a line of points every `step_ticks` (both ends included).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_line(curves: &mut NoteCurvesRef, lane: NoteCurveLane, mut t0: f64, mut v0: f32, mut t1: f64, mut v1: f32, step_ticks: f64, base: f32) {
        if t1 < t0 {
            std::mem::swap(&mut t0, &mut t1);
            std::mem::swap(&mut v0, &mut v1);
        }
        t0 = t0.max(0.0);
        t1 = t0.max(t1);
        let p = curves.edit().lane_mut(lane);
        start_lane(p, base, t0);
        p.retain(|q| !(q.tick as f64 >= t0 && (q.tick as f64) <= t1));
        let steps = if t1 > t0 { 1.max(((t1 - t0) / step_ticks.max(1.0)).ceil() as i32) } else { 0 };
        for i in 0..=steps {
            let f = if steps > 0 { i as f64 / steps as f64 } else { 0.0 };
            p.push(NoteCurvePoint {
                tick: (t0 + (t1 - t0) * f) as f32,
                value: clamp_value(lane, (v0 as f64 + (v1 as f64 - v0 as f64) * f) as f32),
            });
        }
        curves.tidy();
    }

    /// Erases the points between two ticks (a lane left with none is gone: the note's own value
    /// again).
    pub fn erase(curves: &mut NoteCurvesRef, lane: NoteCurveLane, mut t0: f64, mut t1: f64) {
        if !curves.has() {
            return;
        }
        if t1 < t0 {
            std::mem::swap(&mut t0, &mut t1);
        }
        {
            let p = curves.edit().lane_mut(lane);
            p.retain(|q| !(q.tick as f64 >= t0 && (q.tick as f64) <= t1));
        }
        curves.tidy();
    }

    pub fn clear_lane(curves: &mut NoteCurvesRef, lane: NoteCurveLane) {
        if !curves.has() {
            return;
        }
        curves.edit().lane_mut(lane).clear();
        curves.tidy();
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteCurves {
    pub lanes: [Vec<NoteCurvePoint>; NOTE_CURVE_LANE_COUNT],
}

impl NoteCurves {
    pub fn lane(&self, lane: NoteCurveLane) -> &[NoteCurvePoint] {
        &self.lanes[lane.index()]
    }

    pub fn lane_mut(&mut self, lane: NoteCurveLane) -> &mut Vec<NoteCurvePoint> {
        &mut self.lanes[lane.index()]
    }

    pub fn is_empty(&self) -> bool {
        self.lanes.iter().all(|l| l.is_empty())
    }

    /// A lane that moves while the note sounds (two points or more): the scheduler sends its
    /// changes. One point = a constant, carried by the note's start alone.
    pub fn moves(&self, lane: NoteCurveLane) -> bool {
        self.lane(lane).len() >= 2
    }

    /// The lane's value `tick` ticks into the note (linear between points; the first before it, the
    /// last after it); `fallback` when the lane is empty. No allocation.
    pub fn value_at(&self, lane: NoteCurveLane, tick: f64, fallback: f32) -> f32 {
        let p = self.lane(lane);
        if p.is_empty() {
            return fallback;
        }
        if tick <= p[0].tick as f64 {
            return p[0].value;
        }
        if tick >= p[p.len() - 1].tick as f64 {
            return p[p.len() - 1].value;
        }
        let it = p.partition_point(|q| (q.tick as f64) < tick);
        let b = p[it];
        let a = p[it - 1];
        let span = b.tick as f64 - a.tick as f64;
        if span <= 0.0 {
            return b.value;
        }
        (a.value as f64 + (b.value as f64 - a.value as f64) * ((tick - a.tick as f64) / span)) as f32
    }

    /// Points sorted by tick, one per tick (the later wins), ticks >= 0, values in range, at most
    /// `MAX_POINTS` per lane.
    pub fn normalise(&mut self) {
        for i in 0..NOTE_CURVE_LANE_COUNT {
            let lane = NoteCurveLane::ALL[i];
            let p = &mut self.lanes[i];
            for q in p.iter_mut() {
                q.tick = if q.tick.is_finite() { q.tick.max(0.0) } else { 0.0 };
                q.value = notecurves::clamp_value(lane, q.value);
            }
            p.sort_by(|a, b| a.tick.partial_cmp(&b.tick).unwrap_or(std::cmp::Ordering::Equal));
            let mut kept: Vec<NoteCurvePoint> = Vec::with_capacity(p.len());
            for &q in p.iter() {
                if let Some(last) = kept.last_mut() {
                    if last.tick == q.tick {
                        *last = q;
                        continue;
                    }
                }
                kept.push(q);
            }
            if kept.len() > notecurves::MAX_POINTS {
                kept.truncate(notecurves::MAX_POINTS);
            }
            *p = kept;
        }
    }
}

/// A note's curves: a value-semantic handle (copy = deep copy, `==` compares the curves), none when
/// the note has none.
#[derive(Clone, Debug, Default)]
pub struct NoteCurvesRef {
    p: Option<Box<NoteCurves>>,
}

impl NoteCurvesRef {
    pub fn has(&self) -> bool {
        self.p.as_ref().is_some_and(|p| !p.is_empty())
    }

    pub fn get(&self) -> Option<&NoteCurves> {
        if self.has() { self.p.as_deref() } else { None }
    }

    /// For editing: the note's curves, made when it has none. Call [`Self::tidy`] afterwards to drop
    /// empty ones.
    pub fn edit(&mut self) -> &mut NoteCurves {
        self.p.get_or_insert_with(Box::default)
    }

    pub fn tidy(&mut self) {
        if let Some(p) = self.p.as_mut() {
            p.normalise();
            if p.is_empty() {
                self.p = None;
            }
        }
    }

    pub fn clear(&mut self) {
        self.p = None;
    }

    fn none() -> &'static NoteCurves {
        static NONE: OnceLock<NoteCurves> = OnceLock::new();
        NONE.get_or_init(NoteCurves::default)
    }
}

impl From<NoteCurves> for NoteCurvesRef {
    fn from(mut c: NoteCurves) -> Self {
        c.normalise();
        if c.is_empty() { NoteCurvesRef { p: None } } else { NoteCurvesRef { p: Some(Box::new(c)) } }
    }
}

impl PartialEq for NoteCurvesRef {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Deref for NoteCurvesRef {
    type Target = NoteCurves;

    fn deref(&self) -> &NoteCurves {
        match self.get() {
            Some(p) => p,
            None => NoteCurvesRef::none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notecurves::*;

    fn curves(pitch: Vec<NoteCurvePoint>, timbre: Vec<NoteCurvePoint>, pressure: Vec<NoteCurvePoint>) -> NoteCurves {
        let mut c = NoteCurves::default();
        c.lane_mut(NoteCurveLane::Pitch).extend(pitch);
        c.lane_mut(NoteCurveLane::Timbre).extend(timbre);
        c.lane_mut(NoteCurveLane::Pressure).extend(pressure);
        c
    }

    fn pt(tick: f32, value: f32) -> NoteCurvePoint {
        NoteCurvePoint { tick, value }
    }

    #[test]
    fn mpe190hy_curves_value_and_handle() {
        let c = curves(vec![pt(0.0, 0.0), pt(100.0, 200.0), pt(300.0, -100.0)], vec![], vec![]);
        let pitch = NoteCurveLane::Pitch;
        assert!(c.value_at(pitch, -5.0, 9.0) == 0.0 && c.value_at(pitch, 50.0, 9.0) == 100.0 && c.value_at(pitch, 200.0, 9.0) == 50.0);
        // (held after the last point)
        assert!(c.value_at(pitch, 999.0, 9.0) == -100.0);
        // (an empty lane: the fallback)
        assert!(c.value_at(NoteCurveLane::Timbre, 50.0, 0.25) == 0.25);
        assert!(c.moves(pitch) && !c.moves(NoteCurveLane::Pressure));

        // normalise: sorted, one point per tick (the later), values in range, no negative ticks
        let mut messy = curves(vec![pt(50.0, 9999.0), pt(-3.0, 1.0), pt(50.0, 7.0)], vec![pt(1.0, 2.0)], vec![pt(0.0, f32::NAN)]);
        messy.normalise();
        assert!(messy.lane(pitch).len() == 2 && messy.lane(pitch)[0].tick == 0.0 && messy.lane(pitch)[1].value == 7.0);
        assert!(messy.lane(NoteCurveLane::Timbre)[0].value == 1.0 && messy.lane(NoteCurveLane::Pressure)[0].value == 0.0);

        // the handle: none by default, a deep copy, compared by content, empty curves = none
        let mut a = NoteCurvesRef::default();
        assert!(!a.has() && a.is_empty() && a.get().is_none());
        a = NoteCurvesRef::from(c);
        let mut b = a.clone();
        assert!(a == b && b.has() && b.get().is_some());
        // (a deep copy: the pointers differ in C++; here the contents are independent)
        b.edit().lane_mut(pitch)[1].value = 201.0;
        assert!(a != b && a.lane(pitch)[1].value == 200.0);
        b = NoteCurvesRef::from(NoteCurves::default());
        assert!(!b.has() && b.get().is_none());
    }

    #[test]
    fn mpe190hy_curves_slice_scale_thin() {
        let mut r = NoteCurvesRef::from(curves(vec![pt(0.0, 0.0), pt(100.0, 100.0), pt(200.0, 0.0)], vec![pt(0.0, 0.7)], vec![]));
        // the second half of a note cut at 50 ticks: starts at the value there, keeps the points after
        // it, ends where it ended
        let tail = slice(&r, 50.0, 200.0);
        let p = tail.lane(NoteCurveLane::Pitch);
        assert!(p.len() == 3 && p[0].tick == 0.0 && p[0].value == 50.0 && p[1].tick == 50.0 && p[1].value == 100.0 && p[2].tick == 150.0);
        assert!(tail.lane(NoteCurveLane::Timbre).len() == 1 && tail.lane(NoteCurveLane::Timbre)[0].value == 0.7);
        let head = slice(&r, 0.0, 50.0);
        assert!(head.lane(NoteCurveLane::Pitch).last().unwrap().tick == 50.0 && head.lane(NoteCurveLane::Pitch).last().unwrap().value == 50.0);
        assert!(!slice(&NoteCurvesRef::default(), 0.0, 10.0).has());
        let mut scaled = r.clone();
        scale(&mut scaled, 2.0);
        assert!(scaled.lane(NoteCurveLane::Pitch)[2].tick == 400.0 && r.lane(NoteCurveLane::Pitch)[2].tick == 200.0);

        // thinning a straight ramp keeps its ends; a corner stays
        let mut ramp = Vec::new();
        for i in 0..=100 {
            ramp.push(pt(i as f32, i as f32 * 2.0));
        }
        assert_eq!(thin(&ramp, 1.0).len(), 2);
        for i in 101..=200 {
            ramp.push(pt(i as f32, 200.0 - (i as f32 - 100.0) * 2.0));
        }
        let thinned = thin(&ramp, 1.0);
        assert!(thinned.len() == 3 && thinned[1].tick == 100.0);
        r.clear();
    }

    #[test]
    fn mpe190hy_curve_editing() {
        let pitch = NoteCurveLane::Pitch;
        let mut r = NoteCurvesRef::default();
        // the first point on an empty lane starts it from the note's own value at the note's start
        assert_eq!(add_point(&mut r, pitch, 240.0, 700.0, 0.0), 1);
        assert!(r.lane(pitch).len() == 2 && r.lane(pitch)[0].tick == 0.0 && r.lane(pitch)[0].value == 0.0);
        assert!(add_point(&mut r, pitch, 120.0, 99999.0, 0.0) == 1 && r.lane(pitch)[1].value == MAX_PITCH_CENTS);
        // a point moves between its neighbours only
        move_point(&mut r, pitch, 1, 500.0, -300.0);
        assert!(r.lane(pitch)[1].tick == 239.0 && r.lane(pitch)[1].value == -300.0);
        remove_point(&mut r, pitch, 1);
        assert_eq!(r.lane(pitch).len(), 2);
        // drawing replaces what lies under the stroke
        draw_line(&mut r, pitch, 300.0, 100.0, 100.0, 300.0, 50.0, 0.0);
        let p = r.lane(pitch);
        assert!(p.len() == 6 && p[1].tick == 100.0 && p[1].value == 300.0 && p.last().unwrap().tick == 300.0 && p.last().unwrap().value == 100.0);
        erase(&mut r, pitch, 90.0, 210.0);
        assert_eq!(r.lane(pitch).len(), 3);
        clear_lane(&mut r, pitch);
        assert!(!r.has());
        // timbre / pressure in 0..1
        add_point(&mut r, NoteCurveLane::Pressure, 0.0, 3.0, 0.0);
        assert!(r.lane(NoteCurveLane::Pressure).len() == 1 && r.lane(NoteCurveLane::Pressure)[0].value == 1.0);
    }
}
