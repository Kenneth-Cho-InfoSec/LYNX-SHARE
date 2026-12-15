//! The Clip View's warp time line (round gaps190kf): Live's loop brace and Start / End markers dragged in content
//! ticks. Port of `core/ClipBrace.h`.

use super::clip::Clip;
use super::project::ClipGridSlot;

/// Where the markers are, in content ticks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub loop_: bool,
    pub loop_start: i64,
    pub loop_end: i64,
    pub start: i64,
    pub end: i64,
}

pub fn of(c: &Clip, slot: &ClipGridSlot) -> Marks {
    let mut m = Marks::default();
    m.loop_ = slot.r#loop;
    m.loop_start = c.offset;
    m.loop_end = c.offset + c.length.max(1);
    m.start = if slot.r#loop {
        c.offset + slot.start_marker.clamp(0, (c.length - 1).max(0))
    } else {
        c.offset
    };
    m.end = m.loop_end;
    m
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    None,
    LoopStart,
    LoopEnd,
    LoopBody,
    Start,
    End,
}

/// The clip's fades stay inside it.
pub fn keep_fades(c: &mut Clip) {
    c.fade_in = c.fade_in.min(c.length);
    c.fade_out = c.fade_out.min(c.length - c.fade_in);
}

/// Part `part` dragged to content tick `tick` (already snapped by the caller; for LoopBody the brace's new start).
/// The clip keeps at least `min_length` ticks. Returns false when nothing changed.
pub fn move_part(c: &mut Clip, slot: &mut ClipGridSlot, part: Part, tick: i64, min_length: i64) -> bool {
    let before = c.clone();
    let before_marker = slot.start_marker;
    let min_length = min_length.max(1);
    let loop_end = c.offset + c.length;
    let abs_start = c.offset + slot.start_marker;
    match part {
        Part::None => return false,
        Part::LoopStart => {
            if slot.r#loop {
                c.offset = tick.clamp(0, loop_end - min_length);
                c.offset_fraction = 0.0;
                c.length = loop_end - c.offset;
                keep_start_in(c, slot, abs_start);
            } else {
                // (Loop off: the brace is the clip's span, its left end the Start marker)
                return move_part(c, slot, Part::Start, tick, min_length);
            }
        }
        Part::LoopEnd => {
            c.length = (tick - c.offset).max(min_length);
            if slot.start_marker >= c.length {
                slot.start_marker = 0;
            }
        }
        Part::LoopBody => {
            c.offset = tick.max(0);
            c.offset_fraction = 0.0;
            if slot.r#loop {
                keep_start_in(c, slot, abs_start);
            }
        }
        Part::Start => {
            if slot.r#loop {
                slot.start_marker = (tick - c.offset).clamp(0, (c.length - 1).max(0));
            } else {
                c.offset = tick.clamp(0, loop_end - min_length);
                c.offset_fraction = 0.0;
                c.length = loop_end - c.offset;
            }
        }
        Part::End => {
            c.length = (tick - c.offset).max(min_length);
        }
    }
    keep_fades(c);
    *c != before || slot.start_marker != before_marker
}

fn keep_start_in(c: &Clip, slot: &mut ClipGridSlot, abs_start: i64) {
    slot.start_marker = if abs_start >= c.offset && abs_start < c.offset + c.length {
        abs_start - c.offset
    } else {
        0
    };
}

/// The keys of a selected brace: Left / Right nudge it by one grid step, Up / Down shift it by its length.
/// `steps` = ±1.
pub fn nudge(c: &mut Clip, slot: &mut ClipGridSlot, grid_ticks: i64, steps: i32, by_length: bool) -> bool {
    let by = if by_length { c.length } else { grid_ticks.max(1) };
    move_part(c, slot, Part::LoopBody, c.offset + by * steps as i64, 1)
}

/// The nearest multiple of `grid` ticks (no snap for grid <= 0).
pub fn snap(tick: f64, grid: i64) -> i64 {
    if grid <= 0 {
        return tick.round() as i64;
    }
    (tick / grid as f64).round() as i64 * grid
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::clip::ClipKind;
    use crate::song::meter::PPQ;

    fn audio_clip(offset: i64, length: i64) -> Clip {
        Clip { kind: ClipKind::Audio, offset, length, ..Default::default() }
    }

    // gaps190kf_clip_brace_marks_follow_loop_on_and_off
    #[test]
    fn marks_follow_loop_on_and_off() {
        let c = audio_clip(2 * PPQ, 8 * PPQ);
        let mut slot = ClipGridSlot::default();
        slot.r#loop = true;
        slot.start_marker = PPQ;
        let m = of(&c, &slot);
        assert!(m.loop_ && m.loop_start == 2 * PPQ && m.loop_end == 10 * PPQ && m.start == 3 * PPQ && m.end == 10 * PPQ);
        slot.r#loop = false;
        let m = of(&c, &slot);
        assert!(!m.loop_ && m.loop_start == 2 * PPQ && m.start == 2 * PPQ && m.end == 10 * PPQ);
    }

    // gaps190kf_clip_brace_drags_as_live
    #[test]
    fn drags_as_live() {
        let mut c = audio_clip(4 * PPQ, 8 * PPQ);
        c.fade_in = 4 * PPQ;
        c.fade_out = 4 * PPQ;
        let mut slot = ClipGridSlot::default();
        slot.r#loop = true;
        slot.start_marker = 2 * PPQ;
        // the loop's start moves later; the Start marker stays (still inside the loop)
        assert!(move_part(&mut c, &mut slot, Part::LoopStart, 5 * PPQ, PPQ));
        assert_eq!((c.offset, c.length, slot.start_marker), (5 * PPQ, 7 * PPQ, PPQ));
        assert!(c.fade_in + c.fade_out <= c.length);
        // past the Start marker: it goes back to the loop's start
        assert!(move_part(&mut c, &mut slot, Part::LoopStart, 7 * PPQ, PPQ));
        assert_eq!((c.offset, slot.start_marker), (7 * PPQ, 0));
        // the loop's end, never shorter than the minimum
        assert!(move_part(&mut c, &mut slot, Part::LoopEnd, 7 * PPQ + 10, PPQ));
        assert_eq!(c.length, PPQ);
        assert!(move_part(&mut c, &mut slot, Part::LoopEnd, 15 * PPQ, PPQ));
        assert_eq!(c.length, 8 * PPQ);
        // the body: moved, its length kept; the Start marker inside the loop keeps its place
        assert!(move_part(&mut c, &mut slot, Part::Start, 9 * PPQ, PPQ));
        assert_eq!(slot.start_marker, 2 * PPQ);
        assert!(move_part(&mut c, &mut slot, Part::LoopBody, 6 * PPQ, PPQ));
        assert_eq!((c.offset, c.length, slot.start_marker), (6 * PPQ, 8 * PPQ, 3 * PPQ));
        assert!(!move_part(&mut c, &mut slot, Part::LoopBody, 6 * PPQ, PPQ));
        assert!(move_part(&mut c, &mut slot, Part::LoopBody, -3 * PPQ, PPQ));
        assert_eq!(c.offset, 0);
        // keys: a grid step, then its length
        assert!(nudge(&mut c, &mut slot, PPQ / 4, 1, false) && c.offset == PPQ / 4);
        assert!(nudge(&mut c, &mut slot, PPQ / 4, 1, true) && c.offset == PPQ / 4 + 8 * PPQ);
        assert!(nudge(&mut c, &mut slot, PPQ / 4, -1, true) && c.offset == PPQ / 4);
        // Loop off: Start and End markers are the clip's own
        slot.r#loop = false;
        assert!(move_part(&mut c, &mut slot, Part::Start, 2 * PPQ, PPQ));
        assert_eq!((c.offset, c.length), (2 * PPQ, PPQ / 4 + 6 * PPQ));
        assert!(move_part(&mut c, &mut slot, Part::End, 12 * PPQ, PPQ));
        assert_eq!((c.offset, c.length), (2 * PPQ, 10 * PPQ));
        assert!(move_part(&mut c, &mut slot, Part::Start, 20 * PPQ, PPQ));
        assert_eq!((c.length, c.offset), (PPQ, 11 * PPQ));
        assert_eq!(snap(1000.4, 240), 960);
        assert_eq!(snap(1100.0, 240), 1200);
        assert_eq!(snap(1100.4, 0), 1100);
        // no part: nothing changes
        let before = c.clone();
        assert!(!move_part(&mut c, &mut slot, Part::None, 0, PPQ));
        assert_eq!(c, before);
    }
}
