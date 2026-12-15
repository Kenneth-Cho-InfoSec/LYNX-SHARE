//! Port of `src/core/StepEdit.h`: FL's "Step edit" writer (notes played on the keyboard go into the
//! current pattern one snap step long; the position moves on when every key is released) and the
//! step length from the main snap.
//!
//! Matching C++ tests: `tests/Toolbar170eTests.inc`
//! (`toolbar170e3_step_edit_writes_steps_and_chords`, `toolbar170e5_step_edit_step_is_the_main_snap`).

use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;

/// One played note, as the UI feeds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Played {
    pub channel: i32,
    pub key: i32,
    pub velocity: f32,
    pub on: bool,
}

impl Default for Played {
    fn default() -> Self {
        Self { channel: 0, key: 60, velocity: 0.78, on: true }
    }
}

/// The step-edit writer: the position and the keys held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Writer {
    position: i64,
    held: i32,
}

impl Writer {
    /// A new position (seek, or step edit turned on): forgets the keys held so far.
    pub fn reset(&mut self, at: i64) {
        self.position = at.max(0);
        self.held = 0;
    }

    pub fn position(&self) -> i64 {
        self.position
    }

    pub fn held_keys(&self) -> i32 {
        self.held
    }

    /// Applies one played note to `pattern`; returns true when the position moved on (every key
    /// released).
    pub fn play(&mut self, p: Played, pattern: &mut Pattern, step: i64) -> bool {
        let step = step.max(1);
        if p.on {
            let n = Note {
                start: self.position,
                length: step,
                channel: p.channel,
                key: p.key.clamp(0, 127),
                velocity: p.velocity.clamp(0.0, 1.0),
                ..Default::default()
            };
            // the same key again on this step replaces the note instead of stacking a second one
            let notes = pattern.notes.edit();
            notes.retain(|o| !(o.channel == n.channel && o.key == n.key && o.start == n.start));
            let at = notes.partition_point(|o| o.start <= n.start);
            notes.insert(at, n);
            self.held += 1;
            return false;
        }
        if self.held <= 0 {
            return false; // a key that was held before step edit started
        }
        self.held -= 1;
        if self.held > 0 {
            return false;
        }
        self.position += step;
        true
    }
}

/// How far a step moves: the main snap's size when it has one; else the editor's grid, and one step
/// when that is free too (single ticks would stack every note on one spot).
pub fn step_length(main_snap_ticks: i64, editor_grid_ticks: i64) -> i64 {
    if main_snap_ticks > 0 {
        return main_snap_ticks;
    }
    if editor_grid_ticks > 1 {
        editor_grid_ticks
    } else {
        lynx_core::song::meter::TICKS_PER_STEP
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::{PPQ, TICKS_PER_STEP};

    // Port of tests/Toolbar170eTests.inc `toolbar170e3_step_edit_writes_steps_and_chords`.
    #[test]
    fn toolbar170e3_step_edit_writes_steps_and_chords() {
        let mut p = Pattern::default();
        let mut w = Writer::default();
        let step = TICKS_PER_STEP;
        w.reset(0);
        // a chord: three keys down, then up: one step, then the position moves on once
        assert!(!w.play(Played { channel: 0, key: 60, velocity: 0.8, on: true }, &mut p, step));
        assert!(!w.play(Played { channel: 0, key: 64, velocity: 0.8, on: true }, &mut p, step));
        assert!(!w.play(Played { channel: 0, key: 67, velocity: 0.8, on: true }, &mut p, step));
        assert!(!w.play(Played { channel: 0, key: 60, velocity: 0.0, on: false }, &mut p, step));
        assert!(!w.play(Played { channel: 0, key: 64, velocity: 0.0, on: false }, &mut p, step));
        assert!(w.play(Played { channel: 0, key: 67, velocity: 0.0, on: false }, &mut p, step));
        assert_eq!(w.position(), step);
        assert_eq!(p.notes.size(), 3);
        for n in p.notes.iter() {
            assert_eq!((n.start, n.length), (0, step));
        }
        // the next note goes on the next step, with its velocity
        w.play(Played { channel: 0, key: 62, velocity: 0.5, on: true }, &mut p, step);
        w.play(Played { channel: 0, key: 62, velocity: 0.0, on: false }, &mut p, step);
        assert_eq!(p.notes.size(), 4);
        let last = &p.notes[p.notes.size() - 1];
        assert_eq!((last.start, last.key, last.velocity), (step, 62, 0.5));
        assert_eq!(w.position(), 2 * step);
        // the same key on the same step replaces instead of stacking; notes stay sorted by start
        w.reset(step);
        w.play(Played { channel: 0, key: 62, velocity: 0.9, on: true }, &mut p, step);
        assert_eq!(p.notes.size(), 4);
        w.play(Played { channel: 0, key: 62, velocity: 0.0, on: false }, &mut p, step);
        assert!(p.notes.iter().map(|n| n.start).collect::<Vec<_>>().windows(2).all(|x| x[0] <= x[1]));
        // a key released that was held before step edit started moves nothing
        let mut fresh = Writer::default();
        fresh.reset(4 * step);
        assert!(!fresh.play(Played { channel: 0, key: 70, velocity: 0.0, on: false }, &mut p, step));
        assert_eq!(fresh.position(), 4 * step);
    }

    // Port of tests/Toolbar170eTests.inc `toolbar170e5_step_edit_step_is_the_main_snap`.
    #[test]
    fn toolbar170e5_step_edit_step_is_the_main_snap() {
        assert_eq!(step_length(PPQ, 120), PPQ); // main snap "Beat": a beat, whatever the editor's
        assert_eq!(step_length(TICKS_PER_STEP / 2, 960), TICKS_PER_STEP / 2);
        assert_eq!(step_length(0, 120), 120); // main "Line" / "Events": the Piano roll's grid
        assert_eq!(step_length(0, 1), TICKS_PER_STEP); // free on both: a step, not single ticks
        assert_eq!(step_length(0, 0), TICKS_PER_STEP);
    }
}
