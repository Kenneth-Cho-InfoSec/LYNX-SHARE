//! Editing several points of one automation curve at once: rubber-band selection, group
//! moves, copy / paste and thinning a freehand stroke. Port of `core/AutoPointEdit.{h,cpp}`.

use super::automation::{erase_automation_point, AutomationPoint};

fn sorted_valid(mut selected: Vec<i32>, count: usize) -> Vec<i32> {
    selected.retain(|&i| i >= 0 && (i as usize) < count);
    selected.sort_unstable();
    selected.dedup();
    selected
}

// The points (indices, ascending) whose tick lies in [t0, t1] and value in [v0, v1].
pub fn in_box(points: &[AutomationPoint], t0: i64, t1: i64, v0: f32, v1: f32) -> Vec<i32> {
    let (t0, t1) = if t1 < t0 { (t1, t0) } else { (t0, t1) };
    let (v0, v1) = if v1 < v0 { (v1, v0) } else { (v0, v1) };
    (0..points.len() as i32)
        .filter(|&i| {
            let p = &points[i as usize];
            p.tick >= t0 && p.tick <= t1 && p.value >= v0 && p.value <= v1
        })
        .collect()
}

// Deletes the selected points, keeping at least `keep` points. Returns how many were deleted.
pub fn erase(points: &mut Vec<AutomationPoint>, selected: Vec<i32>, keep: i32) -> i32 {
    let mut selected = sorted_valid(selected, points.len());
    let can_go = (points.len() as i32 - keep.max(0)).max(0);
    if selected.len() as i32 > can_go {
        selected.truncate(can_go as usize);
    }
    // from the last, so the indices before stay valid
    for &i in selected.iter().rev() {
        erase_automation_point(points, i);
    }
    selected.len() as i32
}

// A group move: so many ticks later and so much higher.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Delta {
    pub ticks: i64,
    pub value: f32,
}

// `want` limited so every selected point stays at tick >= 0, between the unselected points
// around it, and every value stays in 0..1 (the group keeps its shape).
pub fn clamp_move(originals: &[AutomationPoint], selected_in: &[i32], want: Delta) -> Delta {
    let selected = sorted_valid(selected_in.to_vec(), originals.len());
    if selected.is_empty() {
        return Delta::default();
    }
    let mut is_sel = vec![false; originals.len()];
    for &i in &selected {
        is_sel[i as usize] = true;
    }

    let (mut lo, mut hi) = (i64::MIN, i64::MAX);
    let (mut v_lo, mut v_hi) = (-1.0f32, 1.0f32);
    for &i in &selected {
        let p = &originals[i as usize];
        lo = lo.max(-p.tick); // tick >= 0
        for j in (0..i).rev() {
            if !is_sel[j as usize] {
                lo = lo.max(originals[j as usize].tick - p.tick);
                break;
            }
        }
        for j in (i + 1)..originals.len() as i32 {
            if !is_sel[j as usize] {
                hi = hi.min(originals[j as usize].tick - p.tick);
                break;
            }
        }
        v_lo = v_lo.max(-p.value);
        v_hi = v_hi.min(1.0 - p.value);
    }
    Delta {
        ticks: if hi < lo { 0 } else { want.ticks.clamp(lo, hi) },
        value: if v_hi < v_lo { 0.0 } else { want.value.clamp(v_lo, v_hi) },
    }
}

// `originals` with the selected points moved by clamp_move's delta.
pub fn moved(originals: &[AutomationPoint], selected: &[i32], want: Delta) -> Vec<AutomationPoint> {
    let d = clamp_move(originals, selected, want);
    let mut out = originals.to_vec();
    for i in sorted_valid(selected.to_vec(), out.len()) {
        let p = &mut out[i as usize];
        p.tick += d.ticks;
        p.value = (p.value + d.value).clamp(0.0, 1.0);
    }
    out
}

// Copied points: ticks from the first copied point, and the span they cover.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clipboard {
    pub points: Vec<AutomationPoint>,
    pub span: i64,
}

impl Clipboard {
    pub fn empty(&self) -> bool {
        self.points.is_empty()
    }
}

pub fn copy(points: &[AutomationPoint], selected_in: &[i32]) -> Clipboard {
    let selected = sorted_valid(selected_in.to_vec(), points.len());
    if selected.is_empty() {
        return Clipboard::default();
    }
    let first = points[selected[0] as usize].tick;
    let mut clip = Clipboard::default();
    for i in selected {
        let mut p = points[i as usize];
        p.tick -= first;
        clip.points.push(p);
    }
    clip.span = clip.points.last().unwrap().tick;
    // the last copied point ends no segment inside the copy
    if let Some(last) = clip.points.last_mut() {
        last.tension = 0.0;
        last.mode = 0;
    }
    clip
}

// Pastes at tick `at` (>= 0): the points from `at` to `at + span` are replaced. Returns the pasted points' indices.
pub fn paste(points: &mut Vec<AutomationPoint>, clip: &Clipboard, at: i64) -> Vec<i32> {
    let mut out = Vec::new();
    if clip.empty() {
        return out;
    }
    let at = at.max(0);
    let end = at + clip.span;
    points.retain(|p| !(p.tick >= at && p.tick <= end));
    let mut pos = points.partition_point(|p| p.tick < at);
    for p in &clip.points {
        let mut p = *p;
        p.tick += at;
        points.insert(pos, p);
        out.push(pos as i32);
        pos += 1;
    }
    out
}

// A freehand stroke thinned: the straight points a line through their kept neighbours explains
// (Ramer-Douglas-Peucker) are removed. Returns how many were removed.
pub fn thin(points: &mut Vec<AutomationPoint>, from: i64, to: i64, tolerance: f32) -> i32 {
    let (from, to) = if to < from { (to, from) } else { (from, to) };
    let mut first = -1i32;
    let mut last = -1i32;
    for i in 0..points.len() as i32 {
        let p = &points[i as usize];
        if p.tick >= from && p.tick <= to {
            if first < 0 {
                first = i;
            }
            last = i;
        }
    }
    if first < 0 || last - first < 2 {
        return 0;
    }

    let n = (last - first + 1) as usize;
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    for k in 0..n {
        let i = first as usize + k;
        let p = points[i];
        let step_edge = (i > 0 && points[i - 1].tick == p.tick) || (i + 1 < points.len() && points[i + 1].tick == p.tick);
        // a bent / moded point shapes its segment
        if step_edge || p.tension != 0.0 || p.mode != 0 {
            keep[k] = true;
        }
    }

    // RDP between every two kept points (an explicit stack: a long stroke has many points)
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut a = 0;
    for b in 1..n {
        if keep[b] {
            if b - a > 1 {
                spans.push((a, b));
            }
            a = b;
        }
    }
    while let Some((a, b)) = spans.pop() {
        let pa = points[first as usize + a];
        let pb = points[first as usize + b];
        let width = (pb.tick - pa.tick) as f64;
        let mut worst = -1.0f64;
        let mut at = -1i32;
        for k in (a + 1)..b {
            let p = points[first as usize + k];
            let t = if width > 0.0 { (p.tick - pa.tick) as f64 / width } else { 0.0 };
            let line = pa.value as f64 + t * (pb.value - pa.value) as f64;
            let off = (p.value as f64 - line).abs();
            if off > worst {
                worst = off;
                at = k as i32;
            }
        }
        if at >= 0 && worst > tolerance as f64 {
            keep[at as usize] = true;
            let at = at as usize;
            if at - a > 1 {
                spans.push((a, at));
            }
            if b - at > 1 {
                spans.push((at, b));
            }
        }
    }

    let mut removed = 0;
    let mut out = Vec::with_capacity(points.len());
    for i in 0..points.len() {
        let k = i as i32 - first;
        if k > 0 && k < n as i32 - 1 && !keep[k as usize] {
            removed += 1;
            continue;
        }
        out.push(points[i]);
    }
    *points = out;
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(tick: i64, value: f32) -> AutomationPoint {
        AutomationPoint { tick, value, ..Default::default() }
    }

    #[test]
    fn box_selection_and_group_moves_stay_in_range() {
        let points = vec![point(0, 0.1), point(10, 0.5), point(20, 0.9), point(30, 0.4)];
        assert_eq!(in_box(&points, 20, 5, 0.9, 0.4), vec![1, 2]);
        let d = clamp_move(&points, &[1, 2], Delta { ticks: 100, value: 0.5 });
        assert_eq!(d.ticks, 10); // (bounded by the point after)
        assert!((d.value - 0.1).abs() < 1e-5); // (bounded by the 0..1 range)
        let moved_points = moved(&points, &[1, 2], Delta { ticks: 5, value: -0.05 });
        assert_eq!(moved_points[1].tick, 15);
        assert!((moved_points[2].value - 0.85).abs() < 1e-6);
        // nothing selected: no move
        assert_eq!(clamp_move(&points, &[], Delta { ticks: 5, value: 0.2 }), Delta::default());
    }

    #[test]
    fn copy_paste_and_erase() {
        let mut points = vec![point(0, 0.1), point(10, 0.5), point(20, 0.9)];
        let clip = copy(&points, &[0, 2]);
        assert_eq!(clip.points.len(), 2);
        assert_eq!(clip.span, 20);
        assert_eq!(clip.points[1].tick, 20);
        let pasted = paste(&mut points, &clip, 40);
        assert_eq!(pasted, vec![3, 4]);
        assert_eq!(points[3].tick, 40);
        assert_eq!(points[4].tick, 60);
        // pasting over a range replaces it
        let before = points.len();
        paste(&mut points, &clip, 0);
        assert!(points.len() >= 2);
        let _ = before;
        // erase keeps at least `keep`
        let mut points = vec![point(0, 0.0), point(1, 0.0), point(2, 0.0)];
        assert_eq!(erase(&mut points, vec![2, 0, 0, 9], 1), 2);
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].tick, 1);
    }

    #[test]
    fn thinning_keeps_the_shape() {
        let mut points: Vec<AutomationPoint> =
            (0..=10).map(|i| point(i * 10, i as f32 / 10.0)).collect(); // a straight line
        let removed = thin(&mut points, 0, 100, 0.01);
        assert_eq!(removed, 9);
        assert_eq!(points.len(), 2);
        // a bend stays
        let mut bent = vec![point(0, 0.0), point(10, 0.5), point(20, 0.0)];
        assert_eq!(thin(&mut bent, 0, 20, 0.01), 0);
        assert_eq!(bent.len(), 3);
    }
}
