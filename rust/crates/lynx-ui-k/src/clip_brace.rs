//! The Clip View's warp time line: Live's loop brace and its Start / End markers, in content ticks.
//!
//! Port of `src/core/ClipBrace.h`, plus the brace's pure view parts from `src/ui/AudioEditor.cpp` (its hit test and
//! snap grid). The grid clip already holds those values: with Loop on, the clip's offset / length are the loop and
//! the slot's start marker sits inside it; with Loop off, offset / length are the Start / End markers. Everything
//! here is in content ticks (`Clip::offset`'s units). JUCE-free.

use lynx_core::song::project::ClipGridSlot;
use lynx_core::song::Clip;

/// Where the markers are, in content ticks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub r#loop: bool,
    /// The loop brace (with Loop off: the same span as Start / End, as Live draws it).
    pub loop_start: i64,
    pub loop_end: i64,
    /// The Start marker.
    pub start: i64,
    /// The End marker (Loop off only: with Loop on the loop's end).
    pub end: i64,
}

impl Marks {
    /// `clipbrace::of`: the markers of a clip and its grid slot.
    pub fn of(c: &Clip, slot: &ClipGridSlot) -> Self {
        let mut m = Marks::default();
        m.r#loop = slot.r#loop;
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
}

/// Which part of the brace a drag holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    None,
    /// The brace's left end.
    LoopStart,
    /// Its right end.
    LoopEnd,
    /// The brace itself (moves it, its length kept).
    LoopBody,
    /// The Start marker.
    Start,
    /// The End marker (Loop off).
    End,
}

/// `std::clamp` with the bounds crossed (`lo > hi`): the C++ intent is the lower bound, so the result never goes
/// below `lo` even when the upper bound cannot be kept.
fn clamp_to(v: i64, lo: i64, hi: i64) -> i64 {
    if lo > hi { lo } else { v.clamp(lo, hi) }
}

/// The clip's fades stay inside it.
pub fn keep_fades(c: &mut Clip) {
    c.fade_in = c.fade_in.min(c.length);
    c.fade_out = c.fade_out.min(c.length - c.fade_in);
}

/// Part `part` dragged to content tick `tick` (already snapped by the caller; for the body, the brace's new start).
/// The clip keeps at least `min_length` ticks. False when nothing changed.
pub fn move_part(c: &mut Clip, slot: &mut ClipGridSlot, part: Part, tick: i64, min_length: i64) -> bool {
    let before = c.clone();
    let before_marker = slot.start_marker;
    let min_length = min_length.max(1);
    let loop_end = c.offset + c.length;
    // (the Start marker stays where it is when the loop moves under it)
    let abs_start = c.offset + slot.start_marker;
    let keep_start_in = |c: &mut Clip, slot: &mut ClipGridSlot| {
        slot.start_marker = if abs_start >= c.offset && abs_start < c.offset + c.length {
            abs_start - c.offset
        } else {
            0
        };
    };
    match part {
        Part::None => return false,
        Part::LoopStart => {
            if slot.r#loop {
                c.offset = clamp_to(tick, 0, loop_end - min_length);
                c.offset_fraction = 0.0;
                c.length = loop_end - c.offset;
                keep_start_in(c, slot);
            } else {
                // (Loop off: the brace is the clip's span, its left end the Start marker)
                return move_part(c, slot, Part::Start, tick, min_length);
            }
        }
        Part::LoopEnd => {
            c.length = min_length.max(tick - c.offset);
            if slot.start_marker >= c.length {
                slot.start_marker = 0;
            }
        }
        Part::LoopBody => {
            c.offset = tick.max(0);
            c.offset_fraction = 0.0;
            if slot.r#loop {
                keep_start_in(c, slot);
            }
        }
        Part::Start => {
            if slot.r#loop {
                slot.start_marker = (tick - c.offset).clamp(0, (c.length - 1).max(0));
            } else {
                c.offset = clamp_to(tick, 0, loop_end - min_length);
                c.offset_fraction = 0.0;
                c.length = loop_end - c.offset;
            }
        }
        Part::End => {
            c.length = min_length.max(tick - c.offset);
        }
    }
    keep_fades(c);
    !(*c == before) || slot.start_marker != before_marker
}

/// The keys of a selected brace: Left / Right nudge it by one grid step, Up / Down shift it by its length
/// (Up = later). `steps` = ±1.
pub fn nudge(c: &mut Clip, slot: &mut ClipGridSlot, grid_ticks: i64, steps: i32, by_length: bool) -> bool {
    let by = if by_length { c.length } else { grid_ticks.max(1) };
    move_part(c, slot, Part::LoopBody, c.offset + by * steps as i64, 1)
}

/// The nearest multiple of `grid` ticks (no snap for grid ≤ 0).
pub fn snap(tick: f64, grid: i64) -> i64 {
    if grid <= 0 {
        tick.round() as i64
    } else {
        (tick / grid as f64).round() as i64 * grid
    }
}

/// `bracePartAt`: the part of the brace a point grabs. `x` / `y`: the point; `mid`: the y where the brace lane ends
/// and the markers' half begins; `x_of`: a content tick in pixels. The ends are hit within 5 px, the Start marker
/// 2 px left … 7 px right of its place (the End marker the other way, Loop off).
pub fn part_at(m: &Marks, x: f32, y: f32, mid: f32, x_of: impl Fn(i64) -> f32) -> Part {
    let xa = x_of(m.loop_start);
    let xb = x_of(m.loop_end);
    if y >= mid {
        let xs = x_of(m.start);
        if x >= xs - 2.0 && x <= xs + 7.0 {
            return Part::Start;
        }
        if !m.r#loop {
            let xe = x_of(m.end);
            if x >= xe - 7.0 && x <= xe + 2.0 {
                return Part::End;
            }
        }
        return Part::None;
    }
    if (x - xa).abs() <= 5.0 {
        return Part::LoopStart;
    }
    if (x - xb).abs() <= 5.0 {
        return Part::LoopEnd;
    }
    if x > xa && x < xb { Part::LoopBody } else { Part::None }
}

/// `braceGridTicks` in the beat-time view: the ruler's `step` (in beats, from `warp_view::ruler_step`) and the
/// pixels a beat to the snap grid in ticks (at least 1). A step finer than a beat is used only when it leaves 6 px.
pub fn grid_ticks(step: f64, pixels_per_beat: f64, beats_per_bar: i32, ppq: i64) -> i64 {
    let per_bar = beats_per_bar.max(1) as f64;
    let tick = if step <= 1.0 {
        0.25
    } else if step <= per_bar {
        1.0
    } else {
        per_bar
    };
    let used = if tick * pixels_per_beat >= 6.0 { tick } else { step };
    ((used * ppq as f64).round() as i64).max(1)
}

/// `braceGridTicks` outside the beat-time view: the time ruler's `step` in seconds to the snap grid in ticks (at
/// least 1).
pub fn grid_ticks_time(step_seconds: f64, bpm: f64, ppq: i64) -> i64 {
    ((step_seconds * bpm.max(1.0) / 60.0 * ppq as f64).round() as i64).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::PPQ as ppq;
    use lynx_core::song::ClipKind;

    fn audio_clip(offset: i64, length: i64) -> Clip {
        Clip { kind: ClipKind::Audio, offset, length, ..Clip::default() }
    }

    // from tests/Gaps190kfTests.inc: the marks follow Loop on and off
    #[test]
    fn marks_follow_loop_on_and_off() {
        let c = audio_clip(2 * ppq, 8 * ppq);
        let mut slot = ClipGridSlot { r#loop: true, start_marker: ppq, ..ClipGridSlot::default() };
        let m = Marks::of(&c, &slot);
        assert!(m.r#loop && m.loop_start == 2 * ppq && m.loop_end == 10 * ppq && m.start == 3 * ppq && m.end == 10 * ppq);
        // (Loop off: the brace spans Start…End, the Start marker on the clip's start)
        slot.r#loop = false;
        let m = Marks::of(&c, &slot);
        assert!(!m.r#loop && m.loop_start == 2 * ppq && m.start == 2 * ppq && m.end == 10 * ppq);
    }

    // from tests/Gaps190kfTests.inc: the brace and markers drag as Live
    #[test]
    fn drags_as_live() {
        let mut c = audio_clip(4 * ppq, 8 * ppq);
        c.fade_in = 4 * ppq;
        c.fade_out = 4 * ppq;
        let mut slot = ClipGridSlot { r#loop: true, start_marker: 2 * ppq, ..ClipGridSlot::default() }; // (Start at beat 6)
        // the loop's start moves later; the Start marker stays at beat 6 (still inside the loop)
        assert!(move_part(&mut c, &mut slot, Part::LoopStart, 5 * ppq, ppq));
        assert!(c.offset == 5 * ppq && c.length == 7 * ppq && slot.start_marker == ppq);
        assert!(c.fade_in + c.fade_out <= c.length);
        // past the Start marker: it goes back to the loop's start
        assert!(move_part(&mut c, &mut slot, Part::LoopStart, 7 * ppq, ppq));
        assert!(c.offset == 7 * ppq && slot.start_marker == 0);
        // the loop's end, never shorter than the minimum
        assert!(move_part(&mut c, &mut slot, Part::LoopEnd, 7 * ppq + 10, ppq));
        assert_eq!(c.length, ppq);
        assert!(move_part(&mut c, &mut slot, Part::LoopEnd, 15 * ppq, ppq));
        assert_eq!(c.length, 8 * ppq);
        // the body: moved, its length kept; the Start marker placed inside the loop keeps its place when it can
        assert!(move_part(&mut c, &mut slot, Part::Start, 9 * ppq, ppq));
        assert_eq!(slot.start_marker, 2 * ppq);
        assert!(move_part(&mut c, &mut slot, Part::LoopBody, 6 * ppq, ppq));
        assert!(c.offset == 6 * ppq && c.length == 8 * ppq && slot.start_marker == 3 * ppq);
        assert!(!move_part(&mut c, &mut slot, Part::LoopBody, 6 * ppq, ppq)); // (no change)
        assert!(move_part(&mut c, &mut slot, Part::LoopBody, -3 * ppq, ppq));
        assert_eq!(c.offset, 0);
        // keys: a grid step, then its length
        assert!(nudge(&mut c, &mut slot, ppq / 4, 1, false) && c.offset == ppq / 4);
        assert!(nudge(&mut c, &mut slot, ppq / 4, 1, true) && c.offset == ppq / 4 + 8 * ppq);
        assert!(nudge(&mut c, &mut slot, ppq / 4, -1, true) && c.offset == ppq / 4);
        // Loop off: Start and End markers are the clip's own
        slot.r#loop = false;
        assert!(move_part(&mut c, &mut slot, Part::Start, 2 * ppq, ppq));
        assert!(c.offset == 2 * ppq && c.length == ppq / 4 + 6 * ppq);
        assert!(move_part(&mut c, &mut slot, Part::End, 12 * ppq, ppq));
        assert!(c.offset == 2 * ppq && c.length == 10 * ppq);
        assert!(move_part(&mut c, &mut slot, Part::Start, 20 * ppq, ppq)); // (never past the End marker)
        assert!(c.length == ppq && c.offset == 11 * ppq);
        assert!(snap(1000.4, 240) == 960 && snap(1100.0, 240) == 1200 && snap(1100.4, 0) == 1100);
    }

    // bracePartAt: the brace's ends, its body, and the Start / End markers (a marker's half of the lane)
    #[test]
    fn the_point_grabs_the_part_under_it() {
        let m = Marks { r#loop: true, loop_start: 100, loop_end: 300, start: 150, end: 300 };
        let x = |t: i64| t as f32;
        let (mid, low, high) = (50.0, 10.0, 60.0);
        assert_eq!(part_at(&m, 100.0, low, mid, x), Part::LoopStart);
        assert_eq!(part_at(&m, 305.0, low, mid, x), Part::LoopEnd, "5 px of the end");
        assert_eq!(part_at(&m, 200.0, low, mid, x), Part::LoopBody);
        assert_eq!(part_at(&m, 90.0, low, mid, x), Part::None);
        // the markers live below `mid`: Start 2 px left … 7 px right of its place
        assert_eq!(part_at(&m, 150.0, high, mid, x), Part::Start);
        assert_eq!(part_at(&m, 148.0, high, mid, x), Part::Start);
        assert_eq!(part_at(&m, 157.0, high, mid, x), Part::Start);
        assert_eq!(part_at(&m, 158.0, high, mid, x), Part::None);
        assert_eq!(part_at(&m, 50.0, mid, mid, x), Part::None, "the boundary belongs to the markers");
        // the End marker only with Loop off (7 px left … 2 px right)
        let mut off = m;
        off.r#loop = false;
        assert_eq!(part_at(&off, 300.0, high, mid, x), Part::End);
        assert_eq!(part_at(&off, 293.0, high, mid, x), Part::End);
        assert_eq!(part_at(&off, 303.0, high, mid, x), Part::None);
    }

    // braceGridTicks: the ruler's step to the snap grid; a sub-beat step only when it leaves 6 px
    #[test]
    fn the_grid_step_follows_the_ruler() {
        assert_eq!(grid_ticks(0.25, 300.0, 4, ppq), ppq / 4, "a quarter beat at 75 px");
        assert_eq!(grid_ticks(0.25, 10.0, 4, ppq), ppq / 4, "the step is used when the tick is too thin");
        assert_eq!(grid_ticks(1.0, 100.0, 4, ppq), ppq / 4, "a quarter beat at 25 px");
        assert_eq!(grid_ticks(1.0, 10.0, 4, ppq), ppq, "2.5 px a quarter: the whole step");
        assert_eq!(grid_ticks(2.0, 100.0, 4, ppq), ppq, "a doubled step snaps to one beat");
        assert_eq!(grid_ticks(2.0, 4.0, 4, ppq), 2 * ppq, "4 px a beat: the whole step");
        assert_eq!(grid_ticks(8.0, 1.0, 4, ppq), 8 * ppq, "a bar's step, 4 px");
        // outside the beat-time view: the time ruler's seconds at the song tempo
        assert_eq!(grid_ticks_time(0.5, 120.0, ppq), ppq);
        assert_eq!(grid_ticks_time(0.0, 120.0, ppq), 1);
    }

    // std::clamp (tick, 0, loopEnd - minLength) with loopEnd < minLength: the bounds cross, the intent is the lower
    // bound, so the offset never goes negative (the loop cannot reach the minimum, its end is kept)
    #[test]
    fn a_loop_shorter_than_the_minimum_keeps_a_zero_offset() {
        let mut c = audio_clip(4 * ppq, 2);
        let mut slot = ClipGridSlot { r#loop: true, ..ClipGridSlot::default() };
        assert!(move_part(&mut c, &mut slot, Part::LoopStart, 9 * ppq, 8 * ppq));
        assert_eq!(c.offset, 0);
        assert_eq!(c.length, 4 * ppq + 2);
        // the Start marker with Loop off takes the same clamp
        slot.r#loop = false;
        c.offset = 4 * ppq;
        c.length = 2;
        assert!(move_part(&mut c, &mut slot, Part::Start, 9 * ppq, 8 * ppq));
        assert_eq!(c.offset, 0);
        assert_eq!(c.length, 4 * ppq + 2);
    }
}
