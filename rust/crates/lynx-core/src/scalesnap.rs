//! Snap to scale (round 190an; LYNX's own option, off by default: FL's Piano roll only highlights the scale and its
//! free drawing stays the default). One place for what the option means, for every note editor front-end (the FL-style
//! Piano roll and the Clip View's note editor share it):
//!  - a drawn note lands on the in-scale key nearest to the mouse (a tie goes down);
//!  - moved notes (a drag, a clone dropped by a drag, a freshly stamped chord still held) move by scale steps: the
//!    grabbed note follows the mouse onto the scale, and every other note moves the same number of scale steps, so a
//!    triad stays a triad of the scale (Bitwig 6's Snap to Key and Live 12's scale-degree transpose);
//!  - the arrow keys' "one up / one down" is one scale step;
//!  - notes that are already off the scale are left alone until they are moved in pitch: a drag along the time axis,
//!    a resize, a paste or switching the option on never changes them (Bitwig keeps "Quantize to Key" a separate
//!    command; LYNX's is Piano roll menu › Move the notes onto the scale). An off-scale note that is moved in pitch
//!    reaches the scale with its first step.
//!
//! Port of `core/ScaleSnap.h`. The `notetools` primitives it calls (`inScale` / `snapToScale` / `stepOnScale`,
//! `core/NoteTools.cpp`) are ported below on `projectkey::scales()` — the same `notetools::scales()` table
//! (`core/ProjectKey.h`'s vendored copy) the C++ reads.

use crate::projectkey;
use crate::song::pattern::Pattern;

/// `notetools::inScale` (`core/NoteTools.cpp`): whether `key`'s degree is in the scale's intervals; an absent
/// scale (index ≤ 0 or past the table) contains every key.
pub fn in_scale(key: i32, root: i32, scale: i32) -> bool {
    let scales = projectkey::scales();
    if scale <= 0 || scale >= scales.len() as i32 {
        return true;
    }
    let degree = (key - root).rem_euclid(12);
    scales[scale as usize].intervals.contains(&degree)
}

/// `notetools::snapToScale` (`core/NoteTools.cpp`): the in-scale key nearest `key` (clamped to the keyboard),
/// a tie going down.
pub fn snap_to_scale(key: i32, root: i32, scale: i32) -> i32 {
    let key = key.clamp(0, 127);
    let scales = projectkey::scales();
    if scale <= 0 || scale >= scales.len() as i32 {
        return key;
    }
    for d in 0..12 {
        if key - d >= 0 && in_scale(key - d, root, scale) {
            return key - d;
        }
        if key + d <= 127 && in_scale(key + d, root, scale) {
            return key + d;
        }
    }
    key
}

/// `notetools::stepOnScale` (`core/NoteTools.cpp`): the next in-scale key in `direction`, or `key` at the end
/// of the keyboard (and for a zero direction).
pub fn step_on_scale(key: i32, direction: i32, root: i32, scale: i32) -> i32 {
    if direction == 0 {
        return key;
    }
    let step = if direction > 0 { 1 } else { -1 };
    let mut k = key + step;
    while (0..=127).contains(&k) {
        if scale <= 0 || in_scale(k, root, scale) {
            return k;
        }
        k += step;
    }
    key
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scale {
    pub root: i32,  // 0 = C … 11 = B
    pub scale: i32, // index into `projectkey::scales()`; 0 = none
    pub on: bool,   // the Snap to scale option
}

impl Scale {
    pub fn active(&self) -> bool {
        self.on && self.scale > 0 && self.scale < projectkey::scales().len() as i32
    }
}

/// The key of a note drawn at `key`.
pub fn draw_key(s: &Scale, key: i32) -> i32 {
    if s.active() {
        snap_to_scale(key, s.root, s.scale)
    } else {
        key
    }
}

/// The scale steps from `from` up (+) or down (−) to `to`: the in-scale keys passed or reached on the way. `from`
/// itself never counts, so an off-scale key is one step away from each of its in-scale neighbours.
pub fn steps_between(s: &Scale, from: i32, to: i32) -> i32 {
    if !s.active() {
        return to - from;
    }
    let mut steps = 0;
    for k in from.min(to) + 1..=to.max(from) {
        let passed = if to > from { k } else { k - 1 }; // going down: the keys from − 1 … to
        if (0..=127).contains(&passed) && in_scale(passed, s.root, s.scale) {
            steps += 1;
        }
    }
    if to > from { steps } else { -steps }
}

/// `key` moved by `steps` scale steps; stops at the last in-scale key of the keyboard. Returns the key and the
/// steps really made (the C++ `done` out-parameter).
pub fn step_key(s: &Scale, key: i32, steps: i32) -> (i32, i32) {
    let mut made = 0;
    let direction = if steps > 0 { 1 } else { -1 };
    let mut key = key;
    for _ in 0..steps.abs() {
        let next = step_on_scale(key, direction, s.root, if s.active() { s.scale } else { 0 });
        if next == key {
            break;
        }
        key = next;
        made += direction;
    }
    (key, made)
}

/// A drag: the scale steps for the whole group when the note grabbed at `grabbed_key` is dragged to the row
/// `mouse_key`. 0 while the mouse is on the note's own row (a move along the time axis leaves the pitch alone,
/// also off the scale) and while the nearest in-scale key is the grabbed note's own.
pub fn drag_steps(s: &Scale, grabbed_key: i32, mouse_key: i32) -> i32 {
    if mouse_key == grabbed_key {
        return 0;
    }
    if !s.active() {
        return mouse_key - grabbed_key;
    }
    let target = snap_to_scale(mouse_key, s.root, s.scale);
    if target == grabbed_key {
        0
    } else {
        steps_between(s, grabbed_key, target)
    }
}

/// Moves the notes `indices` by `steps` scale steps (semitones without an active scale). When a note would leave
/// the keyboard the whole group stops one step earlier, so it keeps its shape. Returns the steps made.
pub fn move_by_steps(pattern: &mut Pattern, indices: &[i32], steps: i32, s: &Scale) -> i32 {
    if steps == 0 {
        return 0;
    }
    let mut possible = steps;
    for &i in indices {
        if i >= 0 && (i as usize) < pattern.notes.len() {
            let (_, done) = step_key(s, pattern.notes[i as usize].key, steps);
            if done.abs() < possible.abs() {
                possible = done;
            }
        }
    }
    if possible != 0 {
        for &i in indices {
            if i >= 0 && (i as usize) < pattern.notes.len() {
                let (key, _) = step_key(s, pattern.notes[i as usize].key, possible);
                pattern.notes[i as usize].key = key;
            }
        }
    }
    possible
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::note::Note;
    use crate::song::noteedit;

    fn major_scale() -> i32 {
        projectkey::scales()
            .iter()
            .position(|s| s.name == "Major")
            .map(|i| i as i32)
            .unwrap_or(0)
    }

    fn pattern_of(keys: &[i32]) -> Pattern {
        let mut p = Pattern::default();
        for &key in keys {
            let mut n = Note::default();
            n.key = key;
            p.notes.push(n);
        }
        p
    }

    fn keys_of(p: &Pattern) -> Vec<i32> {
        p.notes.iter().map(|n| n.key).collect()
    }

    // scalesnap190an_off_by_default_and_without_a_scale_nothing_snaps (tests/ScaleSnap190anTests.inc)
    #[test]
    fn off_by_default_and_without_a_scale_nothing_snaps() {
        let none = Scale::default();
        assert!(!none.active());
        assert!(!Scale { root: 0, scale: major_scale(), on: false }.active()); // a scale highlighted, the option off
        assert!(!Scale { root: 0, scale: 0, on: true }.active()); // the option on, no scale
        assert!(!Scale { root: 0, scale: 100000, on: true }.active());
        // FL's free drawing and semitone moves
        assert_eq!(draw_key(&none, 61), 61);
        assert_eq!(drag_steps(&none, 60, 61), 1);
        assert_eq!(drag_steps(&none, 60, 49), -11);
        let mut p = pattern_of(&[60, 61, 64]);
        assert_eq!(move_by_steps(&mut p, &[0, 1, 2], 1, &none), 1);
        assert_eq!(keys_of(&p), vec![61, 62, 65]);
        // the notetools primitives with no scale are the identity / one semitone
        assert!(in_scale(61, 0, 0));
        assert_eq!(snap_to_scale(61, 0, 0), 61);
        assert_eq!(step_on_scale(61, 1, 0, 0), 62);
        assert_eq!(step_on_scale(61, -1, 0, 0), 60);
        assert_eq!(step_on_scale(61, 0, 0, major_scale()), 61);
    }

    // scalesnap190an_drawn_notes_land_on_the_scale
    #[test]
    fn drawn_notes_land_on_the_scale() {
        let c_major = Scale { root: 0, scale: major_scale(), on: true };
        assert!(c_major.active());
        for key in 0..=127 {
            let drawn = draw_key(&c_major, key);
            assert!(in_scale(drawn, 0, c_major.scale));
            assert!((drawn - key).abs() <= 1);
            if in_scale(key, 0, c_major.scale) {
                assert_eq!(drawn, key);
            }
        }
        assert_eq!(draw_key(&c_major, 61), 60); // a tie goes down
        let d_major = Scale { root: 2, ..c_major };
        assert_eq!(draw_key(&d_major, 65), 64); // F → E
        assert_eq!(draw_key(&d_major, 66), 66); // F# stays
    }

    // scalesnap190an_scale_steps_between_keys
    #[test]
    fn scale_steps_between_keys() {
        let c_major = Scale { root: 0, scale: major_scale(), on: true };
        assert_eq!(steps_between(&c_major, 60, 60), 0);
        assert_eq!(steps_between(&c_major, 60, 62), 1);
        assert_eq!(steps_between(&c_major, 62, 60), -1);
        assert_eq!(steps_between(&c_major, 60, 72), 7);
        assert_eq!(steps_between(&c_major, 72, 60), -7);
        assert_eq!(steps_between(&c_major, 64, 65), 1); // E → F: a semitone, one step
        // an off-scale key is one step from each in-scale neighbour
        assert_eq!(steps_between(&c_major, 61, 62), 1);
        assert_eq!(steps_between(&c_major, 61, 60), -1);
        assert_eq!(steps_between(&c_major, 61, 64), 2);
        assert_eq!(steps_between(&c_major, 61, 59), -2);
        // stepKey is its inverse on the scale
        for steps in -9..=9 {
            assert_eq!(steps_between(&c_major, 60, step_key(&c_major, 60, steps).0), steps);
        }
        assert_eq!(step_key(&c_major, 125, 3), (127, 1)); // 125 (F) → 127 (G), then the keyboard ends
        assert_eq!(step_key(&c_major, 0, -2), (0, 0));
    }

    // scalesnap190an_a_drag_moves_the_group_by_scale_steps
    #[test]
    fn a_drag_moves_the_group_by_scale_steps() {
        let c_major = Scale { root: 0, scale: major_scale(), on: true };
        // the grabbed C under a mouse one row up (C#): the nearest scale key is still C, nothing moves
        assert_eq!(drag_steps(&c_major, 60, 61), 0);
        assert_eq!(drag_steps(&c_major, 60, 62), 1);
        assert_eq!(drag_steps(&c_major, 60, 63), 1);
        assert_eq!(drag_steps(&c_major, 60, 64), 2);
        assert_eq!(drag_steps(&c_major, 60, 59), -1);
        assert_eq!(drag_steps(&c_major, 60, 48), -7);

        let mut p = pattern_of(&[60, 64, 67]); // C E G
        assert_eq!(move_by_steps(&mut p, &[0, 1, 2], drag_steps(&c_major, 60, 62), &c_major), 1);
        assert_eq!(keys_of(&p), vec![62, 65, 69]); // D F A: the triad one step up
        assert_eq!(move_by_steps(&mut p, &[0, 1, 2], 3, &c_major), 3);
        assert_eq!(keys_of(&p), vec![67, 71, 74]); // G B D
        assert_eq!(move_by_steps(&mut p, &[0, 1, 2], -4, &c_major), -4);
        assert_eq!(keys_of(&p), vec![60, 64, 67]);
        // only the listed notes move; a bad index is skipped
        assert_eq!(move_by_steps(&mut p, &[1, 99, -1], 1, &c_major), 1);
        assert_eq!(keys_of(&p), vec![60, 65, 67]);
    }

    // scalesnap190an_off_scale_notes_are_left_alone_until_moved_in_pitch
    #[test]
    fn off_scale_notes_are_left_alone_until_moved_in_pitch() {
        let c_major = Scale { root: 0, scale: major_scale(), on: true };
        // an off-scale note (C#) dragged along the time axis: the mouse stays on its row, no pitch change
        assert_eq!(drag_steps(&c_major, 61, 61), 0);
        let mut p = pattern_of(&[61, 66, 64]); // C# F# off the scale, E on it
        assert_eq!(move_by_steps(&mut p, &[0, 1, 2], 0, &c_major), 0);
        assert_eq!(keys_of(&p), vec![61, 66, 64]);
        // dragged one row up or down it reaches the scale with that step
        assert_eq!(drag_steps(&c_major, 61, 62), 1);
        assert_eq!(drag_steps(&c_major, 61, 60), -1);
        assert_eq!(move_by_steps(&mut p, &[0, 1, 2], 1, &c_major), 1);
        assert_eq!(keys_of(&p), vec![62, 67, 65]); // D G F
        for n in p.notes.iter() {
            assert!(in_scale(n.key, 0, c_major.scale));
        }
        // an octave (FL's Ctrl+Up/Down, 12 semitones through noteedit::move) keeps every note where it is on the scale
        let mut q = pattern_of(&[61, 64]);
        noteedit::move_notes(&mut q, &[0, 1], 0, 12);
        assert_eq!(keys_of(&q), vec![73, 76]);
        assert!(!in_scale(q.notes[0].key, 0, c_major.scale) && in_scale(q.notes[1].key, 0, c_major.scale));
    }

    // scalesnap190an_the_group_keeps_its_shape_at_the_ends_of_the_keyboard
    #[test]
    fn the_group_keeps_its_shape_at_the_ends_of_the_keyboard() {
        let c_major = Scale { root: 0, scale: major_scale(), on: true };
        let mut p = pattern_of(&[120, 124, 127]); // C E G at the top
        assert_eq!(move_by_steps(&mut p, &[0, 1, 2], 2, &c_major), 0); // G has no step left: nobody moves
        assert_eq!(keys_of(&p), vec![120, 124, 127]);
        let mut low = pattern_of(&[2, 5, 9]); // D F A
        assert_eq!(move_by_steps(&mut low, &[0, 1, 2], -5, &c_major), -1); // D reaches C (0), then stops
        assert_eq!(keys_of(&low), vec![0, 4, 7]);
    }
}
