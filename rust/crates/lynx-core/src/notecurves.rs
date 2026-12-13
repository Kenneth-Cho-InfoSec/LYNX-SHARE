//! A note's own expression curves (pitch, timbre, pressure), as breakpoints.
//! Port of `src/core/NoteCurves.h`.

use std::ops::Deref;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NoteCurvePoint {
    pub tick: f32,  // from the note's start (ticks, 960 per quarter), ≥ 0
    pub value: f32, // pitch: cents; timbre / pressure: 0..1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NoteCurveLane {
    Pitch = 0,
    Timbre = 1,
    Pressure = 2,
}

pub const NOTE_CURVE_LANE_COUNT: usize = 3;

pub const MAX_PITCH_CENTS: f32 = 4800.0; // ±48 semitones, the MPE per-note bend range
pub const MAX_POINTS: usize = 4096; // per lane

impl NoteCurveLane {
    fn index(self) -> usize {
        self as usize
    }
}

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

// the value a lane has without any point (what the note's own fields already give)
pub fn neutral(lane: NoteCurveLane) -> f32 {
    if lane == NoteCurveLane::Timbre {
        0.5
    } else {
        0.0
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteCurves {
    pub lanes: [Vec<NoteCurvePoint>; NOTE_CURVE_LANE_COUNT],
}

impl NoteCurves {
    pub fn lane(&self, l: NoteCurveLane) -> &Vec<NoteCurvePoint> {
        &self.lanes[l.index()]
    }

    pub fn lane_mut(&mut self, l: NoteCurveLane) -> &mut Vec<NoteCurvePoint> {
        &mut self.lanes[l.index()]
    }

    pub fn empty(&self) -> bool {
        self.lanes.iter().all(|l| l.is_empty())
    }

    // A lane that moves while the note sounds (two points or more).
    pub fn moves(&self, l: NoteCurveLane) -> bool {
        self.lane(l).len() >= 2
    }

    // The lane's value `tick` ticks into the note; `fallback` when the lane is empty.
    pub fn value_at(&self, l: NoteCurveLane, tick: f64, fallback: f32) -> f32 {
        let p = self.lane(l);
        if p.is_empty() {
            return fallback;
        }
        if tick <= p[0].tick as f64 {
            return p[0].value;
        }
        if tick >= p[p.len() - 1].tick as f64 {
            return p[p.len() - 1].value;
        }
        let it = p.partition_point(|q| (q.tick as f64) <= tick);
        let b = p[it];
        let a = p[it - 1];
        let span = b.tick as f64 - a.tick as f64;
        if span <= 0.0 {
            return b.value;
        }
        (a.value as f64 + (b.value as f64 - a.value as f64) * ((tick - a.tick as f64) / span)) as f32
    }

    // Points sorted by tick, one per tick (the later wins), ticks ≥ 0, values in range, at most MAX_POINTS.
    pub fn normalise(&mut self) {
        for i in 0..NOTE_CURVE_LANE_COUNT {
            let lane = match i {
                0 => NoteCurveLane::Pitch,
                1 => NoteCurveLane::Timbre,
                _ => NoteCurveLane::Pressure,
            };
            let p = &mut self.lanes[i];
            for q in p.iter_mut() {
                q.tick = if q.tick.is_finite() { q.tick.max(0.0) } else { 0.0 };
                q.value = clamp_value(lane, q.value);
            }
            p.sort_by(|a, b| a.tick.partial_cmp(&b.tick).unwrap_or(std::cmp::Ordering::Equal));
            let mut kept: Vec<NoteCurvePoint> = Vec::with_capacity(p.len());
            for q in p.iter() {
                if let Some(last) = kept.last_mut() {
                    if last.tick == q.tick {
                        *last = *q;
                        continue;
                    }
                }
                kept.push(*q);
            }
            if kept.len() > MAX_POINTS {
                kept.truncate(MAX_POINTS);
            }
            *p = kept;
        }
    }
}

// Note::curves: a value-semantic handle (copy = deep copy, == compares the curves), null when the
// note has none.
#[derive(Debug, Default)]
pub struct NoteCurvesRef {
    p: Option<Box<NoteCurves>>,
}

impl Clone for NoteCurvesRef {
    fn clone(&self) -> Self {
        Self { p: self.p.clone() }
    }
}

impl PartialEq for NoteCurvesRef {
    fn eq(&self, o: &Self) -> bool {
        self.get().unwrap_or(&EMPTY_CURVES.get_or_init(NoteCurves::default))
            == o.get().unwrap_or(&EMPTY_CURVES.get_or_init(NoteCurves::default))
    }
}

static EMPTY_CURVES: OnceLock<NoteCurves> = OnceLock::new();

impl NoteCurvesRef {
    pub fn new() -> Self {
        Self { p: None }
    }

    // operator=(NoteCurves): normalise, then keep it only when it holds something.
    pub fn set(&mut self, mut c: NoteCurves) {
        c.normalise();
        self.p = if c.empty() { None } else { Some(Box::new(c)) };
    }

    pub fn has(&self) -> bool {
        self.p.as_ref().map(|p| !p.empty()).unwrap_or(false)
    }

    pub fn get(&self) -> Option<&NoteCurves> {
        if self.has() {
            self.p.as_deref()
        } else {
            None
        }
    }

    // For editing: the note's curves, made when it has none. Call tidy() afterwards to drop empty ones.
    pub fn edit(&mut self) -> &mut NoteCurves {
        if self.p.is_none() {
            self.p = Some(Box::new(NoteCurves::default()));
        }
        self.p.as_mut().unwrap()
    }

    pub fn tidy(&mut self) {
        let mut drop = false;
        if let Some(p) = self.p.as_mut() {
            p.normalise();
            drop = p.empty();
        }
        if drop {
            self.p = None;
        }
    }

    pub fn clear(&mut self) {
        self.p = None;
    }
}

impl Deref for NoteCurvesRef {
    type Target = NoteCurves;
    fn deref(&self) -> &NoteCurves {
        self.get().unwrap_or_else(|| EMPTY_CURVES.get_or_init(NoteCurves::default))
    }
}

// The note's curves for its part [from, to) when a note is cut there (split, chop, slice).
pub fn slice(curves: &NoteCurvesRef, from: f64, to: f64) -> NoteCurvesRef {
    let mut out = NoteCurvesRef::new();
    if !curves.has() || to <= from {
        return out;
    }
    let mut c = NoteCurves::default();
    for i in 0..NOTE_CURVE_LANE_COUNT {
        let l = match i {
            0 => NoteCurveLane::Pitch,
            1 => NoteCurveLane::Timbre,
            _ => NoteCurveLane::Pressure,
        };
        let p = curves.lane(l);
        if p.is_empty() {
            continue;
        }
        let q = c.lane_mut(l);
        q.push(NoteCurvePoint { tick: 0.0, value: curves.value_at(l, from, 0.0) });
        for point in p {
            if (point.tick as f64) > from && (point.tick as f64) < to {
                q.push(NoteCurvePoint { tick: (point.tick as f64 - from) as f32, value: point.value });
            }
        }
        if p.len() >= 2 {
            q.push(NoteCurvePoint { tick: (to - from) as f32, value: curves.value_at(l, to, 0.0) });
        }
    }
    out.set(c);
    out
}

// Times scaled by `factor` (a note stretched with its curves).
pub fn scale(curves: &mut NoteCurvesRef, factor: f64) {
    if !curves.has() || !(factor > 0.0) || !factor.is_finite() || factor == 1.0 {
        return;
    }
    {
        let c = curves.edit();
        for lane in c.lanes.iter_mut() {
            for point in lane.iter_mut() {
                point.tick = (point.tick as f64 * factor) as f32;
            }
        }
    }
    curves.tidy();
}

// Ramer–Douglas–Peucker thinning of a recorded lane: the points needed to stay within `tolerance`.
pub fn thin(input: &[NoteCurvePoint], tolerance: f32) -> Vec<NoteCurvePoint> {
    if input.len() <= 2 {
        return input.to_vec();
    }
    let mut keep = vec![false; input.len()];
    keep[0] = true;
    keep[input.len() - 1] = true;
    let mut stack: Vec<(usize, usize)> = vec![(0, input.len() - 1)];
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
    input.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

pub fn thin_tolerance(lane: NoteCurveLane) -> f32 {
    if lane == NoteCurveLane::Pitch {
        1.0
    } else {
        0.004
    }
}

// ---- editing (the Piano roll's MPE lanes; ticks from the note's start) ----

// A lane drawn into for the first time starts from the note's own value at tick 0.
pub fn start_lane(p: &mut Vec<NoteCurvePoint>, base: f32, tick: f64) {
    if p.is_empty() && tick > 0.0 {
        p.push(NoteCurvePoint { tick: 0.0, value: base });
    }
}

// Adds (or replaces, on the same tick) a point; returns its index.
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

// Moves point `index` to (tick, value), kept between its neighbours.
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

// Freehand drawing from (t0, v0) to (t1, v1): a line of points every `step_ticks` (both ends included).
pub fn draw_line(
    curves: &mut NoteCurvesRef,
    lane: NoteCurveLane,
    mut t0: f64,
    mut v0: f32,
    mut t1: f64,
    mut v1: f32,
    step_ticks: f64,
    base: f32,
) {
    if t1 < t0 {
        std::mem::swap(&mut t0, &mut t1);
        std::mem::swap(&mut v0, &mut v1);
    }
    t0 = t0.max(0.0);
    t1 = t1.max(t0);
    {
        let p = curves.edit().lane_mut(lane);
        start_lane(p, base, t0);
        p.retain(|q| !((q.tick as f64) >= t0 && (q.tick as f64) <= t1));
        let steps = if t1 > t0 { (1.0f64).max(((t1 - t0) / step_ticks.max(1.0)).ceil()) as i32 } else { 0 };
        for i in 0..=steps {
            let f = if steps > 0 { i as f64 / steps as f64 } else { 0.0 };
            p.push(NoteCurvePoint {
                tick: (t0 + (t1 - t0) * f) as f32,
                value: clamp_value(lane, (v0 as f64 + (v1 as f64 - v0 as f64) * f) as f32),
            });
        }
    }
    curves.tidy();
}

// Erases the points between two ticks (a lane left with none is gone).
pub fn erase(curves: &mut NoteCurvesRef, lane: NoteCurveLane, mut t0: f64, mut t1: f64) {
    if !curves.has() {
        return;
    }
    if t1 < t0 {
        std::mem::swap(&mut t0, &mut t1);
    }
    curves.edit().lane_mut(lane).retain(|q| !((q.tick as f64) >= t0 && (q.tick as f64) <= t1));
    curves.tidy();
}

pub fn clear_lane(curves: &mut NoteCurvesRef, lane: NoteCurveLane) {
    if !curves.has() {
        return;
    }
    curves.edit().lane_mut(lane).clear();
    curves.tidy();
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn near(a: f32, b: f32, tolerance: f32) -> bool {
        (a - b).abs() <= tolerance
    }

    #[test]
    fn mpe190hy_curves_value_and_handle() {
        let c = curves(vec![pt(0.0, 0.0), pt(100.0, 200.0), pt(300.0, -100.0)], vec![], vec![]);
        let pitch = NoteCurveLane::Pitch;
        assert_eq!(c.value_at(pitch, -5.0, 9.0), 0.0);
        assert_eq!(c.value_at(pitch, 50.0, 9.0), 100.0);
        assert_eq!(c.value_at(pitch, 200.0, 9.0), 50.0);
        assert_eq!(c.value_at(pitch, 999.0, 9.0), -100.0); // (held after the last point)
        assert_eq!(c.value_at(NoteCurveLane::Timbre, 50.0, 0.25), 0.25); // (an empty lane: the fallback)
        assert!(c.moves(pitch) && !c.moves(NoteCurveLane::Pressure));
        // normalise: sorted, one point per tick (the later), values in range, no negative ticks
        let mut messy = curves(
            vec![pt(50.0, 9999.0), pt(-3.0, 1.0), pt(50.0, 7.0)],
            vec![pt(1.0, 2.0)],
            vec![pt(0.0, f32::NAN)],
        );
        messy.normalise();
        assert_eq!(messy.lane(pitch).len(), 2);
        assert_eq!(messy.lane(pitch)[0].tick, 0.0);
        assert_eq!(messy.lane(pitch)[1].value, 7.0);
        assert_eq!(messy.lane(NoteCurveLane::Timbre)[0].value, 1.0);
        assert_eq!(messy.lane(NoteCurveLane::Pressure)[0].value, 0.0);

        // the handle: none by default, a deep copy, compared by content, empty curves = none
        let mut a = NoteCurvesRef::new();
        assert!(!a.has() && a.empty() && a.get().is_none());
        a.set(c);
        let mut b = a.clone();
        assert!(a == b && b.has() && b.get().unwrap() as *const _ != a.get().unwrap() as *const _);
        b.edit().lane_mut(pitch)[1].value = 201.0;
        assert!(a != b && a.lane(pitch)[1].value == 200.0);
        b.set(NoteCurves::default());
        assert!(!b.has() && b.get().is_none());
    }

    #[test]
    fn mpe190hy_curves_slice_scale_thin() {
        let mut r = NoteCurvesRef::new();
        r.set(curves(vec![pt(0.0, 0.0), pt(100.0, 100.0), pt(200.0, 0.0)], vec![pt(0.0, 0.7)], vec![]));
        // the second half of a note cut at 50 ticks
        let tail = slice(&r, 50.0, 200.0);
        let p = tail.lane(NoteCurveLane::Pitch);
        assert_eq!(p.len(), 3);
        assert_eq!((p[0].tick, p[0].value, p[1].tick, p[1].value, p[2].tick), (0.0, 50.0, 50.0, 100.0, 150.0));
        assert_eq!(tail.lane(NoteCurveLane::Timbre).len(), 1);
        assert_eq!(tail.lane(NoteCurveLane::Timbre)[0].value, 0.7);
        let head = slice(&r, 0.0, 50.0);
        assert_eq!(head.lane(NoteCurveLane::Pitch).last().unwrap().tick, 50.0);
        assert_eq!(head.lane(NoteCurveLane::Pitch).last().unwrap().value, 50.0);
        assert!(!slice(&NoteCurvesRef::new(), 0.0, 10.0).has());
        let mut scaled = r.clone();
        scale(&mut scaled, 2.0);
        assert_eq!(scaled.lane(NoteCurveLane::Pitch)[2].tick, 400.0);
        assert_eq!(r.lane(NoteCurveLane::Pitch)[2].tick, 200.0);
        // thinning a straight ramp keeps its ends; a corner stays
        let mut ramp: Vec<NoteCurvePoint> = (0..=100).map(|i| pt(i as f32, i as f32 * 2.0)).collect();
        assert_eq!(thin(&ramp, 1.0).len(), 2);
        for i in 101..=200 {
            ramp.push(pt(i as f32, 200.0 - (i - 100) as f32 * 2.0));
        }
        let thinned = thin(&ramp, 1.0);
        assert_eq!(thinned.len(), 3);
        assert_eq!(thinned[1].tick, 100.0);
    }

    #[test]
    fn mpe190hy_curve_editing() {
        let pitch = NoteCurveLane::Pitch;
        let mut r = NoteCurvesRef::new();
        // the first point on an empty lane starts it from the note's own value at the note's start
        assert_eq!(add_point(&mut r, pitch, 240.0, 700.0, 0.0), 1);
        assert_eq!(r.lane(pitch).len(), 2);
        assert_eq!((r.lane(pitch)[0].tick, r.lane(pitch)[0].value), (0.0, 0.0));
        assert_eq!(add_point(&mut r, pitch, 120.0, 99999.0, 0.0), 1);
        assert_eq!(r.lane(pitch)[1].value, MAX_PITCH_CENTS);
        // a point moves between its neighbours only
        move_point(&mut r, pitch, 1, 500.0, -300.0);
        assert_eq!((r.lane(pitch)[1].tick, r.lane(pitch)[1].value), (239.0, -300.0));
        remove_point(&mut r, pitch, 1);
        assert_eq!(r.lane(pitch).len(), 2);
        // drawing replaces what lies under the stroke
        draw_line(&mut r, pitch, 300.0, 100.0, 100.0, 300.0, 50.0, 0.0);
        let p = r.lane(pitch);
        assert_eq!(p.len(), 6);
        assert_eq!((p[1].tick, p[1].value, p.last().unwrap().tick, p.last().unwrap().value), (100.0, 300.0, 300.0, 100.0));
        erase(&mut r, pitch, 90.0, 210.0);
        assert_eq!(r.lane(pitch).len(), 3);
        clear_lane(&mut r, pitch);
        assert!(!r.has());
        // timbre / pressure in 0..1
        add_point(&mut r, NoteCurveLane::Pressure, 0.0, 3.0, 0.0);
        assert_eq!(r.lane(NoteCurveLane::Pressure).len(), 1);
        assert_eq!(r.lane(NoteCurveLane::Pressure)[0].value, 1.0);
        let _ = near(0.0, 0.0, 0.0);
    }
}
