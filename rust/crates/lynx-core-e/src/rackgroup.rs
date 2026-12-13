//! The Channel rack's knobs and mute switch on a multi-selection. Port of `core/RackGroup.h`
//! (issue #390, round 190ut). The two switches are LYNX extras: Shift+drag on by default, the plain
//! gestures off.

use std::sync::atomic::{AtomicBool, Ordering};

static SHIFT_DRAG: AtomicBool = AtomicBool::new(true);
static PLAIN_GESTURES: AtomicBool = AtomicBool::new(false);

// The switches (message thread): "rackShiftDragSelection" / "rackSelectionControls".
pub fn shift_drag() -> bool {
    SHIFT_DRAG.load(Ordering::Relaxed)
}
pub fn set_shift_drag(on: bool) {
    SHIFT_DRAG.store(on, Ordering::Relaxed);
}
pub fn plain_gestures() -> bool {
    PLAIN_GESTURES.load(Ordering::Relaxed)
}
pub fn set_plain_gestures(on: bool) {
    PLAIN_GESTURES.store(on, Ordering::Relaxed);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    // volume or pan: a drag, or a reset click
    Knob,
    // a plain click on the mute switch
    MuteSwitch,
}

// Whether a gesture on channel `row` acts on every selected channel: `row` is one of two or more
// selected channels (`selected` sorted) and the switches say so. `shift` = Shift held at the press
// (a knob only).
pub fn acts_with(selected: &[i32], row: i32, control: Control, shift: bool, shift_drag_on: bool, plain_on: bool) -> bool {
    if selected.len() < 2 || selected.binary_search(&row).is_err() {
        return false;
    }
    if plain_on {
        return true;
    }
    control == Control::Knob && shift && shift_drag_on
}
pub fn acts(selected: &[i32], row: i32, control: Control, shift: bool) -> bool {
    acts_with(selected, row, control, shift, shift_drag(), plain_gestures())
}

// The other selected channels' values when the drag starts: they follow the dragged knob by the
// same amount.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub others: Vec<(i32, f64)>, // (channel, value at the press)
    pub grabbed: f64,           // the dragged knob's value at the press
}

impl Group {
    pub fn empty(&self) -> bool {
        self.others.is_empty()
    }
    pub fn clear(&mut self) {
        self.others.clear();
    }
    // Each channel's new value for the dragged knob at `value`, kept in [lo, hi].
    pub fn follow<F: FnMut(i32, f64)>(&self, value: f64, lo: f64, hi: f64, mut set: F) {
        for &(channel, start) in &self.others {
            set(channel, (start + (value - self.grabbed)).clamp(lo, hi));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Round190utTests.inc: round190ut_rack_selection_rules (the rackgroup half)
    #[test]
    fn round190ut_rack_selection_rules() {
        let selected = [0, 2];
        // FL: one channel only; the LYNX extras: Shift+drag (on), the plain gestures (off)
        assert!(!acts_with(&selected, 0, Control::Knob, false, true, false));
        assert!(acts_with(&selected, 0, Control::Knob, true, true, false));
        assert!(!acts_with(&selected, 0, Control::Knob, true, false, false));
        assert!(!acts_with(&selected, 0, Control::MuteSwitch, true, true, false)); // (Shift+click is FL's lock)
        assert!(acts_with(&selected, 0, Control::Knob, false, false, true));
        assert!(acts_with(&selected, 2, Control::MuteSwitch, false, false, true));
        // a channel outside the selection, or a selection of one: only that channel
        assert!(!acts_with(&selected, 1, Control::Knob, true, true, true));
        assert!(!acts_with(&[3], 3, Control::Knob, true, true, true));
        // the defaults: Shift+drag on, the plain gestures off
        assert!(shift_drag() && !plain_gestures());

        // the others follow by the same amount, kept in range
        let g = Group { grabbed: 0.5, others: vec![(2, 0.9), (4, 0.2)] };
        let mut out = Vec::new();
        g.follow(0.7, 0.0, 1.0, |c, v| out.push((c, v)));
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, 2);
        assert!((out[0].1 - 1.0).abs() < 1e-9);
        assert_eq!(out[1].0, 4);
        assert!((out[1].1 - 0.4).abs() < 1e-9);
    }
}
