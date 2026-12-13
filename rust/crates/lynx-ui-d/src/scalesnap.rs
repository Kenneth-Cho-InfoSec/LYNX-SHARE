//! Snap to scale (round 190an, LYNX's own option): drawn notes land on the scale, moved notes go by scale
//! steps so a chord keeps its shape, and off-scale notes are left alone until they move in pitch.
//! Port of `src/core/ScaleSnap.h`.

use crate::keys;
use lynx_core::song::pattern::Pattern;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scale {
    /// 0 = C … 11 = B.
    pub root: i32,
    /// Index into [`crate::keys::SCALES`]; 0 = none.
    pub scale: i32,
    /// The Snap to scale option.
    pub on: bool,
}

impl Scale {
    pub fn active(self) -> bool {
        self.on && self.scale > 0 && (self.scale as usize) < keys::scale_count()
    }
}

/// The key of a note drawn at `key`.
pub fn draw_key(s: Scale, key: i32) -> i32 {
    if s.active() {
        keys::snap_to_scale(key, s.root, s.scale)
    } else {
        key
    }
}

/// The scale steps from `from` up (+) or down (−) to `to`: the in-scale keys passed or reached on the way.
/// `from` never counts, so an off-scale key is one step from each in-scale neighbour.
pub fn steps_between(s: Scale, from: i32, to: i32) -> i32 {
    if !s.active() {
        return to - from;
    }
    let mut steps = 0;
    for k in (from.min(to) + 1)..=from.max(to) {
        let passed = if to > from { k } else { k - 1 };
        if (0..=127).contains(&passed) && keys::in_scale(passed, s.root, s.scale) {
            steps += 1;
        }
    }
    if to > from {
        steps
    } else {
        -steps
    }
}

/// `key` moved by `steps` scale steps, stopping at the last in-scale key of the keyboard. Returns the key
/// and the steps really made.
pub fn step_key(s: Scale, key: i32, steps: i32) -> (i32, i32) {
    let mut key = key;
    let mut made = 0;
    let direction = if steps > 0 { 1 } else { -1 };
    for _ in 0..steps.abs() {
        let next = keys::step_on_scale(key, direction, s.root, if s.active() { s.scale } else { 0 });
        if next == key {
            break;
        }
        key = next;
        made += direction;
    }
    (key, made)
}

/// A drag: the scale steps for the whole group when the note grabbed at `grabbed_key` is dragged to
/// `mouse_key`. 0 while the mouse is on the note's own row, and while the nearest scale key is its own.
pub fn drag_steps(s: Scale, grabbed_key: i32, mouse_key: i32) -> i32 {
    if mouse_key == grabbed_key {
        return 0;
    }
    if !s.active() {
        return mouse_key - grabbed_key;
    }
    let target = keys::snap_to_scale(mouse_key, s.root, s.scale);
    if target == grabbed_key {
        0
    } else {
        steps_between(s, grabbed_key, target)
    }
}

/// Moves the notes by `steps` scale steps (semitones without an active scale). When a note would leave the
/// keyboard the whole group stops one step earlier, so it keeps its shape. Returns the steps made.
pub fn move_by_steps(pattern: &mut Pattern, indices: &[usize], steps: i32, s: Scale) -> i32 {
    if steps == 0 {
        return 0;
    }
    let mut possible = steps;
    for &i in indices {
        if let Some(n) = pattern.notes.get(i) {
            let (_, done) = step_key(s, n.key, steps);
            if done.abs() < possible.abs() {
                possible = done;
            }
        }
    }
    if possible != 0 {
        for &i in indices {
            if let Some(n) = pattern.notes.edit().get_mut(i) {
                n.key = step_key(s, n.key, possible).0;
            }
        }
    }
    possible
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::Note;

    fn major() -> i32 {
        keys::scale_named("Major")
    }

    fn pattern_of(keys: &[i32]) -> Pattern {
        let mut p = Pattern::default();
        for &key in keys {
            p.notes.push(Note { key, ..Default::default() });
        }
        p
    }

    #[test]
    fn nothing_snaps_without_the_option_or_a_scale() {
        let none = Scale::default();
        assert!(!none.active());
        assert!(!Scale { root: 0, scale: major(), on: false }.active());
        assert!(!Scale { root: 0, scale: 0, on: true }.active());
        assert_eq!(draw_key(none, 61), 61);
        assert_eq!(drag_steps(none, 60, 61), 1);
        assert_eq!(drag_steps(none, 60, 49), -11);
        let mut p = pattern_of(&[60, 61, 64]);
        assert_eq!(move_by_steps(&mut p, &[0, 1, 2], 1, none), 1);
        assert_eq!((p.notes[0].key, p.notes[1].key, p.notes[2].key), (61, 62, 65));
    }

    #[test]
    fn drawn_notes_land_on_the_scale() {
        let c = Scale { root: 0, scale: major(), on: true };
        for key in 0..=127 {
            let drawn = draw_key(c, key);
            assert!(keys::in_scale(drawn, 0, c.scale));
            assert!((drawn - key).abs() <= 1);
            if keys::in_scale(key, 0, c.scale) {
                assert_eq!(drawn, key);
            }
        }
        assert_eq!(draw_key(c, 61), 60);
        let d = Scale { root: 2, ..c };
        assert_eq!(draw_key(d, 65), 64);
        assert_eq!(draw_key(d, 66), 66);
    }

    #[test]
    fn steps_between_and_back() {
        let c = Scale { root: 0, scale: major(), on: true };
        assert_eq!(steps_between(c, 60, 60), 0);
        assert_eq!(steps_between(c, 60, 62), 1);
        assert_eq!(steps_between(c, 62, 60), -1);
        assert_eq!(steps_between(c, 60, 72), 7);
        assert_eq!(steps_between(c, 72, 60), -7);
        assert_eq!(steps_between(c, 64, 65), 1);
        assert_eq!(steps_between(c, 61, 62), 1);
        assert_eq!(steps_between(c, 61, 60), -1);
        assert_eq!(steps_between(c, 61, 64), 2);
        assert_eq!(steps_between(c, 61, 59), -2);
        for steps in -9..=9 {
            assert_eq!(steps_between(c, 60, step_key(c, 60, steps).0), steps);
        }
        assert_eq!(step_key(c, 125, 3), (127, 1));
        assert_eq!(step_key(c, 0, -2), (0, 0));
    }

    #[test]
    fn a_drag_moves_the_group_by_scale_steps() {
        let c = Scale { root: 0, scale: major(), on: true };
        assert_eq!(drag_steps(c, 60, 61), 0);
        assert_eq!(drag_steps(c, 60, 62), 1);
        assert_eq!(drag_steps(c, 60, 63), 1);
        assert_eq!(drag_steps(c, 60, 64), 2);
        assert_eq!(drag_steps(c, 60, 59), -1);
        assert_eq!(drag_steps(c, 60, 48), -7);

        let mut p = pattern_of(&[60, 64, 67]);
        assert_eq!(move_by_steps(&mut p, &[0, 1, 2], drag_steps(c, 60, 62), c), 1);
        assert_eq!((p.notes[0].key, p.notes[1].key, p.notes[2].key), (62, 65, 69));
        assert_eq!(move_by_steps(&mut p, &[0, 1, 2], 3, c), 3);
        assert_eq!((p.notes[0].key, p.notes[1].key, p.notes[2].key), (67, 71, 74));
        assert_eq!(move_by_steps(&mut p, &[0, 1, 2], -4, c), -4);
        assert_eq!((p.notes[0].key, p.notes[1].key, p.notes[2].key), (60, 64, 67));
    }

    #[test]
    fn the_group_keeps_its_shape_at_the_ends() {
        let c = Scale { root: 0, scale: major(), on: true };
        let mut p = pattern_of(&[120, 124, 127]);
        assert_eq!(move_by_steps(&mut p, &[0, 1, 2], 2, c), 0);
        assert_eq!((p.notes[0].key, p.notes[1].key, p.notes[2].key), (120, 124, 127));
        let mut low = pattern_of(&[2, 5, 9]);
        assert_eq!(move_by_steps(&mut low, &[0, 1, 2], -5, c), -1);
        assert_eq!((low.notes[0].key, low.notes[1].key, low.notes[2].key), (0, 4, 7));
    }
}
