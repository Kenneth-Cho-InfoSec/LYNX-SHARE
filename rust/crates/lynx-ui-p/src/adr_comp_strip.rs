//! The ADR comp strip's mouse state. Port of `CompStrip::mouseDown` / `mouseDrag` / `mouseUp`
//! and its playhead / empty-state decisions in `src/ui/AdrWindow.cpp`: drag on a take's lane to
//! choose where that take plays. The drawing stays in the host.

use lynx_core::adr::AdrCue;

use crate::adr_panel::{comp_lane_height, comp_seconds_at, comp_x_of};

// The strip's label column (the C++'s `labelWidth`).
pub const LABEL_WIDTH: i32 = 54;

// A drag in progress: the take's lane, and the range from the press to the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompDrag {
    pub lane: i32,
    pub from: f64,
    pub to: f64,
    pub dragging: bool,
}

impl Default for CompDrag {
    fn default() -> Self {
        Self { lane: 0, from: 0.0, to: 0.0, dragging: false }
    }
}

// The strip shows its hint instead of the lanes: no takes, or an empty cue.
pub fn comp_empty(cue: &AdrCue) -> bool {
    cue.takes.is_empty() || cue.out <= cue.r#in
}

// A mouse-down at (x, y): None over the labels, with no takes, or with an empty cue. The lane is
// clamped to a take.
pub fn begin_drag(cue: &AdrCue, width: i32, height: i32, x: i32, y: i32) -> Option<CompDrag> {
    if comp_empty(cue) || x < LABEL_WIDTH {
        return None;
    }
    let lane = (y / comp_lane_height(height, cue.takes.len())).clamp(0, cue.takes.len() as i32 - 1);
    let t = comp_seconds_at(cue, width, x);
    Some(CompDrag { lane, from: t, to: t, dragging: true })
}

// A mouse-drag: the range's other end. Does nothing when no drag is in progress.
pub fn drag(d: &mut CompDrag, cue: &AdrCue, width: i32, x: i32) {
    if !d.dragging {
        return;
    }
    d.to = comp_seconds_at(cue, width, x);
}

// A mouse-up: the chosen range (from, to, take number) when it is wider than 0.01 s and the
// handler accepts it; the drag ends either way.
pub fn finish_drag(d: &mut CompDrag, cue: &AdrCue, on_range: bool) -> Option<(f64, f64, i32)> {
    let mut chosen = None;
    if d.dragging
        && on_range
        && (d.to - d.from).abs() > 0.01
        && d.lane >= 0
        && (d.lane as usize) < cue.takes.len()
    {
        chosen = Some((d.from.min(d.to), d.from.max(d.to), cue.takes[d.lane as usize].number));
    }
    d.dragging = false;
    chosen
}

// The playhead line's x: only over the lanes (not the label column, not past the strip).
pub fn playhead_x(cue: &AdrCue, width: i32, now: f64) -> Option<i32> {
    let x = comp_x_of(cue, width, now);
    if x >= LABEL_WIDTH && x < width {
        Some(x)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::adr::AdrTake;

    fn cue(in_: f64, out: f64, takes: &[i32]) -> AdrCue {
        AdrCue {
            r#in: in_,
            out,
            takes: takes.iter().map(|&n| AdrTake { number: n, ..Default::default() }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_drag_on_a_lane_chooses_that_take() {
        let c = cue(10.0, 14.0, &[1, 2]);
        let width = 254; // 200 px of cue
        // label column: nothing
        assert_eq!(begin_drag(&c, width, 100, 53, 10), None);
        // lane 1 (y 60 of 2 lanes of 50), x 154 = cue time 12
        let mut d = begin_drag(&c, width, 100, 154, 60).unwrap();
        assert_eq!(d, CompDrag { lane: 1, from: 12.0, to: 12.0, dragging: true });
        drag(&mut d, &c, width, 204);
        assert!((d.to - 13.0).abs() < 1e-9);
        assert_eq!(finish_drag(&mut d, &c, true), Some((12.0, 13.0, 2)));
        assert_eq!(d, CompDrag { dragging: false, ..d });
    }

    #[test]
    fn the_range_is_ordered_and_short_drags_are_ignored() {
        let c = cue(10.0, 14.0, &[1]);
        let width = 254;
        let mut d = begin_drag(&c, width, 100, 204, 5).unwrap();
        drag(&mut d, &c, width, 104);
        assert_eq!(finish_drag(&mut d, &c, true), Some((11.0, 13.0, 1)));
        // under 0.01 s: no range, and the drag still ends (1 px of 2000 is 0.002 s here)
        let wide = 2000;
        let mut d = begin_drag(&c, wide, 100, 154, 5).unwrap();
        drag(&mut d, &c, wide, 155);
        assert_eq!(finish_drag(&mut d, &c, true), None);
        assert!(!d.dragging);
        // no handler: no range
        let mut d = begin_drag(&c, width, 100, 154, 5).unwrap();
        drag(&mut d, &c, width, 204);
        assert_eq!(finish_drag(&mut d, &c, false), None);
    }

    #[test]
    fn no_takes_no_empty_cue_and_a_shrunk_list() {
        let width = 254;
        let none = cue(10.0, 14.0, &[]);
        assert_eq!(begin_drag(&none, width, 100, 154, 5), None);
        let empty = cue(14.0, 14.0, &[1]);
        assert!(comp_empty(&empty));
        assert_eq!(begin_drag(&empty, width, 100, 154, 5), None);

        // the takes are gone before the mouse-up: the lane no longer names one
        let mut c = cue(10.0, 14.0, &[1]);
        let mut d = begin_drag(&c, width, 100, 154, 90).unwrap();
        assert_eq!(d.lane, 0);
        drag(&mut d, &c, width, 204);
        c.takes.clear();
        assert_eq!(finish_drag(&mut d, &c, true), None);
    }

    #[test]
    fn the_playhead_only_over_the_lanes() {
        let c = cue(10.0, 14.0, &[1]);
        let width = 254;
        assert_eq!(playhead_x(&c, width, 10.0), Some(54)); // the label edge is included
        assert_eq!(playhead_x(&c, width, 11.0), Some(104));
        assert_eq!(playhead_x(&c, width, 14.0), None); // the right edge is not
        assert_eq!(playhead_x(&c, width, 13.9), Some(249));
        // clamped into the cue by comp_x_of, but still outside the lanes
        assert_eq!(playhead_x(&c, width, 9.0), None);
    }

    #[test]
    fn lane_clamps_at_the_last_take() {
        let c = cue(0.0, 10.0, &[1, 2, 3]);
        // 3 lanes of max(12, 30/3=10)=12; y 100 is past them
        let d = begin_drag(&c, 254, 30, 100, 100).unwrap();
        assert_eq!(d.lane, 2);
        // negative y
        let d = begin_drag(&c, 254, 30, 100, -5).unwrap();
        assert_eq!(d.lane, 0);
    }
}
