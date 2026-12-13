//! Port of `src/core/StackedLanes.h`: stacked controller lanes under the Piano roll.

pub const MAX_ADDED: usize = 4; // lanes above the bottom one (five in all)
pub const MIN_HEIGHT: i32 = 24; // a lane never gets shorter
pub const MIN_WEIGHT: f32 = 0.2;
pub const MAX_WEIGHT: f32 = 5.0;

/// A target of an automation lane (core/Song.h AutomationTarget).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AutomationTarget {
    pub kind: i32,
    pub index: i32,
    pub slot: i32,
    pub param: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    /// a note property when `target` is None
    pub property: i32,
    /// a pattern event lane
    pub target: Option<AutomationTarget>,
    /// its share of the event editor's height
    pub weight: f32,
}

impl Default for Lane {
    fn default() -> Self {
        Self { property: 1, target: None, weight: 1.0 }
    }
}

/// Whether the "+" is offered: always in the Clip-launch layout, in the others when the extra is on.
pub fn enabled(clip_launch: bool, extra_on: bool) -> bool {
    clip_launch || extra_on
}

/// The heights of `weights.len()` lanes sharing `total` pixels with `gap` pixels between two lanes: in proportion to
/// the weights, each at least `MIN_HEIGHT` while the room allows; they always add up to `total` minus the gaps.
pub fn heights(weights: &[f32], total: i32, gap: i32) -> Vec<i32> {
    let mut out = vec![0; weights.len()];
    if weights.is_empty() {
        return out;
    }
    let room = (total - gap * (weights.len() as i32 - 1)).max(0);
    let mut sum = 0.0;
    for w in weights {
        sum += (*w as f64).clamp(MIN_WEIGHT as f64, MAX_WEIGHT as f64);
    }
    let floor_each = if room >= MIN_HEIGHT * weights.len() as i32 { MIN_HEIGHT } else { room / weights.len() as i32 };
    let spare = room - floor_each * weights.len() as i32;
    let mut used = 0;
    for (i, w) in weights.iter().enumerate() {
        let share = (*w as f64).clamp(MIN_WEIGHT as f64, MAX_WEIGHT as f64) / sum;
        out[i] = floor_each + (spare as f64 * share).round() as i32;
        used += out[i];
    }
    *out.last_mut().unwrap() += room - used;
    out
}

/// The line between lane `k` and lane `k + 1` dragged by `dy` pixels in a pane `total` pixels tall (no gaps).
pub fn drag_boundary(weights: &mut [f32], total: i32, k: i32, dy: i32) {
    if k < 0 || k as usize + 1 >= weights.len() {
        return;
    }
    let n = weights.len() as i32;
    for w in weights.iter_mut() {
        *w = w.clamp(MIN_WEIGHT, MAX_WEIGHT);
    }
    let current = heights(weights, total, 0);
    let floor_each = if total >= MIN_HEIGHT * n { MIN_HEIGHT } else { total / n };
    let spare = total - floor_each * n;
    if spare <= 0 {
        return;
    }
    let sum: f64 = weights.iter().map(|w| *w as f64).sum();
    let a = current[k as usize];
    let b = current[k as usize + 1];
    let new_a = (a + dy).clamp(MIN_HEIGHT, (a + b - MIN_HEIGHT).max(MIN_HEIGHT));
    let pair = weights[k as usize] + weights[k as usize + 1]; // (the sum stays: the other lanes keep their heights)
    let want_a = (new_a - floor_each) as f64 * sum / spare as f64;
    weights[k as usize] = (want_a as f32).clamp(MIN_WEIGHT, MAX_WEIGHT.min(pair - MIN_WEIGHT));
    weights[k as usize + 1] = pair - weights[k as usize];
}

fn weight_text(w: f32) -> String {
    format!("{}", (w * 100.0).round() / 100.0)
}

/// ui-options.txt's line: "p1:1.00 e3.2.0.5:0.80" — p<property> or e<kind>.<index>.<slot>.<param>, then the weight;
/// the bottom lane's weight last as "b:<weight>".
pub fn to_text(added: &[Lane], bottom_weight: f32) -> String {
    let mut out = String::new();
    for l in added {
        if let Some(t) = l.target {
            out += &format!("e{}.{}.{}.{}", t.kind, t.index, t.slot, t.param);
        } else {
            out += &format!("p{}", l.property);
        }
        out += &format!(":{} ", weight_text(l.weight));
    }
    out += &format!("b:{}", weight_text(bottom_weight));
    out
}

pub fn from_text(text: &str, bottom_weight: &mut f32, last_property: i32) -> Vec<Lane> {
    let mut out = Vec::new();
    for token in text.split_whitespace() {
        let Some(colon) = token.find(':') else { continue };
        if colon == 0 {
            continue;
        }
        let weight = atof(&token[colon + 1..]).clamp(MIN_WEIGHT as f64, MAX_WEIGHT as f64) as f32;
        let head = &token[..colon];
        if head == "b" {
            *bottom_weight = weight;
            continue;
        }
        let mut l = Lane { weight, ..Lane::default() };
        match head.as_bytes()[0] {
            b'p' => {
                l.property = atoi(&head[1..]);
                if l.property < 1 || l.property > last_property {
                    continue;
                }
            }
            b'e' => {
                let mut v = [0i32; 4];
                let mut n = 0;
                for part in head[1..].split('.') {
                    if n >= 4 {
                        break;
                    }
                    v[n] = atoi(part);
                    n += 1;
                }
                if n != 4 || v[0] <= 0 {
                    continue;
                }
                l.target = Some(AutomationTarget { kind: v[0], index: v[1], slot: v[2], param: v[3] });
            }
            _ => continue,
        }
        if out.len() < MAX_ADDED {
            out.push(l);
        }
    }
    out
}

fn atoi(s: &str) -> i32 {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut end = 0;
    if end < b.len() && (b[end] == b'+' || b[end] == b'-') {
        end += 1;
    }
    let digits = end;
    while end < b.len() && b[end].is_ascii_digit() {
        end += 1;
    }
    if end == digits {
        return 0;
    }
    t[..end].parse().unwrap_or(0)
}

fn atof(s: &str) -> f64 {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut end = 0;
    if end < b.len() && (b[end] == b'+' || b[end] == b'-') {
        end += 1;
    }
    let mut digits = false;
    while end < b.len() && b[end].is_ascii_digit() {
        end += 1;
        digits = true;
    }
    if end < b.len() && b[end] == b'.' {
        end += 1;
        while end < b.len() && b[end].is_ascii_digit() {
            end += 1;
            digits = true;
        }
    }
    if digits && end < b.len() && (b[end] == b'e' || b[end] == b'E') {
        let mut e = end + 1;
        if e < b.len() && (b[e] == b'+' || b[e] == b'-') {
            e += 1;
        }
        let start = e;
        while e < b.len() && b[e].is_ascii_digit() {
            e += 1;
        }
        if e > start {
            end = e;
        }
    }
    if !digits { 0.0 } else { t[..end].parse().unwrap_or(0.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Research190onTests.inc: research190on_p10_stacked_lanes (the pure parts)
    #[test]
    fn stacked_lanes() {
        assert!(!enabled(false, false)); // Pattern layout: a LYNX extra, off
        assert!(enabled(false, true) && enabled(true, false)); // on, or the Clip-launch layout
        // heights: in proportion, at least minHeight, adding up
        let mut h = heights(&[1.0, 1.0, 1.0, 1.0], 200, 0);
        assert_eq!(h, vec![50, 50, 50, 50]);
        h = heights(&[2.0, 1.0, 1.0], 160, 0);
        assert!(h[0] + h[1] + h[2] == 160 && h[0] > h[1] && h[1] >= MIN_HEIGHT);
        h = heights(&[5.0, 0.2], 100, 0);
        assert!(h[1] >= MIN_HEIGHT && h[0] + h[1] == 100);
        h = heights(&[1.0, 1.0, 1.0], 30, 0); // too little room: shared, never negative
        assert!(h[0] >= 0 && h[0] + h[1] + h[2] == 30);
        // dragging the line between lanes 0 and 1 by 20 px
        let mut w = vec![1.0f32, 1.0, 1.0];
        let before = heights(&w, 300, 0);
        drag_boundary(&mut w, 300, 0, 20);
        let after = heights(&w, 300, 0);
        assert!((after[0] - (before[0] + 20)).abs() <= 1 && (after[1] - (before[1] - 20)).abs() <= 1 && after[2] == before[2]);
        drag_boundary(&mut w, 300, 0, -1000); // never under minHeight
        assert!(heights(&w, 300, 0)[0] >= MIN_HEIGHT);
        // ui-options.txt round trip
        let lanes = vec![
            Lane { property: 2, target: None, weight: 1.5 },
            Lane { property: 1, target: Some(AutomationTarget { kind: 3, index: 1, slot: 2, param: 3 }), weight: 1.0 },
            Lane { property: 5, target: None, weight: 1.0 },
        ];
        let text = to_text(&lanes, 0.75);
        let mut bottom = 0.0f32;
        let back = from_text(&text, &mut bottom, 8);
        assert_eq!(back, lanes);
        assert!((bottom - 0.75).abs() < 1e-6);
        assert_eq!(from_text("p99:1 x:2 junk p3:1", &mut 1.0, 8).len(), 1);
        assert_eq!(from_text("p1:1 p2:1 p3:1 p4:1 p5:1 p6:1", &mut 1.0, 8).len(), MAX_ADDED);
    }
}
