//! Event editor operations on a pattern's parameter events. Port of `core/EventEdit.{h,cpp}`
//! (`applyLfo` needs the Piano roll LFO, which lives in lynx-platform).

use super::automation::{AutomationPoint, AutomationTarget, AutomationTargetKind, PatternEvent, PatternEvents};
use super::pattern::Pattern;

fn sort_lane(lane: &mut PatternEvents) {
    lane.events.sort_by_key(|e| e.tick);
}

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

pub fn find_lane<'a>(pattern: &'a Pattern, target: &AutomationTarget) -> Option<&'a PatternEvents> {
    pattern.events.iter().find(|l| &l.target == target)
}
pub fn find_lane_mut<'a>(pattern: &'a mut Pattern, target: &AutomationTarget) -> Option<&'a mut PatternEvents> {
    pattern.events.iter_mut().find(|l| &l.target == target)
}

// The lane of `target`, created when missing.
pub fn lane_for<'a>(pattern: &'a mut Pattern, target: &AutomationTarget) -> &'a mut PatternEvents {
    if let Some(i) = pattern.events.iter().position(|l| &l.target == target) {
        return &mut pattern.events[i];
    }
    pattern.events.push(PatternEvents { target: *target, events: Vec::new() });
    pattern.events.last_mut().unwrap()
}

// Drops lanes without events or without a target.
pub fn remove_empty_lanes(pattern: &mut Pattern) {
    pattern.events.retain(|l| !l.events.is_empty() && l.target.kind != AutomationTargetKind::None);
}

// Sets the event at `tick` (replacing one at the same tick).
pub fn set_event(lane: &mut PatternEvents, tick: i64, value: f32) {
    let tick = tick.max(0);
    let at = lane.events.partition_point(|e| e.tick < tick);
    if at < lane.events.len() && lane.events[at].tick == tick {
        lane.events[at].value = clamp01(value);
    } else {
        lane.events.insert(at, PatternEvent { tick, value: clamp01(value) });
    }
}

// Removes the events in [from, to).
pub fn erase(lane: &mut PatternEvents, from: i64, to: i64) {
    lane.events.retain(|e| !(e.tick >= from && e.tick < to));
}

// One event per `step` over [from, to), all at `value`.
pub fn fill(lane: &mut PatternEvents, from: i64, to: i64, value: f32, step: i64) {
    line(lane, from, to, value, value, step);
}

// A straight line from `v0` at `from` to `v1` at `to`: one event per `step`.
pub fn line(lane: &mut PatternEvents, from: i64, to: i64, v0: f32, v1: f32, step: i64) {
    let step = step.max(1);
    let from = from.max(0);
    let to = if to <= from { from + step } else { to };
    erase(lane, from, to);
    let span = (to - from - step).max(1) as f64;
    let mut t = from;
    while t < to {
        let f = if to - from > step { (t - from) as f64 / span } else { 0.0 };
        lane.events.push(PatternEvent { tick: t, value: clamp01((v0 + (v1 - v0) * (f.min(1.0) as f32)) as f32) });
        t += step;
    }
    sort_lane(lane);
}

// value -> centre + (value - centre) * factor + offset for the events in [from, to).
pub fn scale(lane: &mut PatternEvents, from: i64, to: i64, factor: f32, offset: f32, bipolar: bool) {
    let centre = if bipolar { 0.5 } else { 0.0 };
    for e in lane.events.iter_mut() {
        if e.tick >= from && e.tick < to {
            e.value = clamp01(centre + (e.value - centre) * factor + offset);
        }
    }
}

// std::mt19937, as libstdc++'s uniform_real_distribution<float>(-1, 1) draws from it.
struct Mt19937 {
    state: [u32; 624],
    index: usize,
}

impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            state[i] = 1812433253u32.wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30)).wrapping_add(i as u32);
        }
        Self { state, index: 624 }
    }
    fn next_u32(&mut self) -> u32 {
        if self.index >= 624 {
            for i in 0..624 {
                let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7fff_ffff);
                let mut next = self.state[(i + 397) % 624] ^ (y >> 1);
                if y & 1 != 0 {
                    next ^= 2567483615;
                }
                self.state[i] = next;
            }
            self.index = 0;
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 2636928640;
        y ^= (y << 15) & 4022730752;
        y ^= y >> 18;
        y
    }
    fn uniform_signed(&mut self) -> f32 {
        (self.next_u32() as f32 / 4294967296.0) * 2.0 - 1.0
    }
}

// The Piano roll LFO curve the event editor writes its lane from (`prtools::lfoCurve` lives in
// lynx-platform). `curve(length)` returns one 0..1 value per tick, at least `length` of them.
pub trait Lfo {
    fn curve(&self, length: i64) -> Vec<f32>;
}

// Writes the LFO curve over [from, to), one event per `step`.
pub fn apply_lfo(lane: &mut PatternEvents, from: i64, to: i64, lfo: &dyn Lfo, step: i64) {
    let step = step.max(1);
    let from = from.max(0);
    if to <= from {
        return;
    }
    let curve = lfo.curve(to - from);
    erase(lane, from, to);
    let mut t = from;
    while t < to {
        lane.events.push(PatternEvent { tick: t, value: curve[(t - from) as usize] });
        t += step;
    }
    sort_lane(lane);
}

// Moves each event in [from, to) by up to ±amount (seeded, deterministic).
pub fn randomize(lane: &mut PatternEvents, from: i64, to: i64, amount: f32, seed: u32) {
    let mut random = Mt19937::new(seed);
    for e in lane.events.iter_mut() {
        if e.tick >= from && e.tick < to {
            e.value = clamp01(e.value + random.uniform_signed() * amount);
        }
    }
}

// The lane's events as automation points, holding each value until the next one and dropping the points a
// straight line explains. sensitivity 0.4..1.
pub fn to_automation_points(lane: &PatternEvents, sensitivity: f32) -> Vec<AutomationPoint> {
    let mut pts: Vec<AutomationPoint> = Vec::new();
    let ev = &lane.events;
    if ev.is_empty() {
        return pts;
    }
    // full sensitivity: a step per event; lower: a point per event joined by lines
    let exact = sensitivity >= 0.999;
    for i in 0..ev.len() {
        if i == 0 {
            pts.push(AutomationPoint { tick: ev[i].tick, value: ev[i].value, ..Default::default() });
        } else if (ev[i].value - ev[i - 1].value).abs() > 1e-6 {
            if exact {
                pts.push(AutomationPoint { tick: ev[i].tick, value: ev[i - 1].value, ..Default::default() });
            }
            pts.push(AutomationPoint { tick: ev[i].tick, value: ev[i].value, ..Default::default() });
        }
    }
    if pts.last().unwrap().tick != ev.last().unwrap().tick {
        let last = ev.last().unwrap();
        pts.push(AutomationPoint { tick: last.tick, value: last.value, ..Default::default() });
    }
    // simplification (Ramer-Douglas-Peucker on value)
    let eps = (1.0 - (sensitivity as f64).clamp(0.4, 1.0)) / 0.6 * 0.08;
    if eps <= 0.0 || pts.len() < 3 {
        return pts;
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let mut worst = -1.0f64;
        let mut at = a;
        for k in (a + 1)..b {
            let span = (pts[b].tick - pts[a].tick) as f64;
            let t = if span > 0.0 { (pts[k].tick - pts[a].tick) as f64 / span } else { 0.5 };
            let line = pts[a].value as f64 + (pts[b].value - pts[a].value) as f64 * t;
            let d = (pts[k].value as f64 - line).abs();
            if d > worst {
                worst = d;
                at = k;
            }
        }
        if worst > eps {
            keep[at] = true;
            stack.push((a, at));
            stack.push((at, b));
        }
    }
    (0..pts.len()).filter(|&k| keep[k]).map(|k| pts[k]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> AutomationTarget {
        AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, ..Default::default() }
    }

    #[test]
    fn lanes_and_events() {
        let mut p = Pattern::default();
        assert!(find_lane(&p, &target()).is_none());
        lane_for(&mut p, &target()).events.push(PatternEvent { tick: 0, value: 0.5 });
        assert!(find_lane(&p, &target()).is_some());
        assert!(find_lane_mut(&mut p, &target()).is_some());
        let lane = find_lane_mut(&mut p, &target()).unwrap();
        set_event(lane, 10, 0.25);
        set_event(lane, 10, 0.75);
        set_event(lane, -5, 1.5);
        assert_eq!(lane.events.len(), 2);
        assert_eq!(lane.events[0], PatternEvent { tick: 0, value: 1.0 });
        assert_eq!(lane.events[1], PatternEvent { tick: 10, value: 0.75 });
        erase(lane, 5, 20);
        assert_eq!(lane.events.len(), 1);
        // empty lanes go
        erase(lane, 0, 100);
        remove_empty_lanes(&mut p);
        assert!(p.events.is_empty());
    }

    #[test]
    fn lines_and_scaling() {
        let mut lane = PatternEvents::default();
        line(&mut lane, 0, 100, 0.0, 1.0, 10);
        assert_eq!(lane.events.len(), 10);
        assert_eq!(lane.events[0], PatternEvent { tick: 0, value: 0.0 });
        assert_eq!(lane.events[9].tick, 90);
        assert!(lane.events[9].value > 0.9);
        // one event per step, erased first
        fill(&mut lane, 0, 50, 0.5, 25);
        assert_eq!(lane.events.iter().filter(|e| e.tick < 50).count(), 2);
        scale(&mut lane, 0, 50, 2.0, 0.0, false);
        assert!(lane.events.iter().filter(|e| e.tick < 50).all(|e| e.value == 1.0));
        // a bipolar target scales around 0.5
        let mut bipolar = PatternEvents::default();
        set_event(&mut bipolar, 0, 0.75);
        scale(&mut bipolar, 0, 10, 0.0, 0.0, true);
        assert_eq!(bipolar.events[0].value, 0.5);
    }

    #[test]
    fn an_lfo_fills_the_lane() {
        struct Ramp;
        impl Lfo for Ramp {
            fn curve(&self, length: i64) -> Vec<f32> {
                (0..length).map(|t| t as f32 / length as f32).collect()
            }
        }
        let mut lane = PatternEvents::default();
        set_event(&mut lane, 15, 0.9); // (inside the range: replaced)
        set_event(&mut lane, 50, 0.9); // (outside: kept)
        apply_lfo(&mut lane, 10, 30, &Ramp, 10);
        assert_eq!(lane.events.len(), 3);
        assert_eq!(lane.events[0], PatternEvent { tick: 10, value: 0.0 });
        assert_eq!(lane.events[1], PatternEvent { tick: 20, value: 0.5 });
        assert_eq!(lane.events[2].tick, 50);
    }

    #[test]
    fn randomize_is_seeded() {
        let mut a = PatternEvents::default();
        let mut b = PatternEvents::default();
        for t in 0..10 {
            a.events.push(PatternEvent { tick: t, value: 0.5 });
            b.events.push(PatternEvent { tick: t, value: 0.5 });
        }
        randomize(&mut a, 0, 100, 0.25, 7);
        randomize(&mut b, 0, 100, 0.25, 7);
        assert_eq!(a, b);
        assert!(a.events.iter().any(|e| e.value != 0.5));
        assert!(a.events.iter().all(|e| (0.0..=1.0).contains(&e.value)));
        let mut c = PatternEvents::default();
        c.events.push(PatternEvent { tick: 0, value: 0.5 });
        randomize(&mut c, 0, 100, 0.25, 7);
        assert_eq!(c.events[0], a.events[0]);
    }

    #[test]
    fn points_hold_their_value_and_simplify() {
        let mut lane = PatternEvents::default();
        for (t, v) in [(0, 0.0), (10, 0.5), (20, 1.0)] {
            lane.events.push(PatternEvent { tick: t, value: v });
        }
        let exact = to_automation_points(&lane, 1.0);
        assert_eq!(exact.len(), 5); // (a step at each change)
        let simplified = to_automation_points(&lane, 0.4);
        assert_eq!(simplified.len(), 2); // (a straight line keeps its ends)
        assert_eq!(to_automation_points(&PatternEvents::default(), 1.0).len(), 0);
    }
}
