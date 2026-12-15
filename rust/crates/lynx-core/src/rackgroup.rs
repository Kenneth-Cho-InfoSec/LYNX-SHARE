//! Issue #390 (round 190ut): the Channel rack's knobs and mute switch on a multi-selection.
//! Port of `core/RackGroup.h`.

use std::sync::atomic::{AtomicBool, Ordering};

static SHIFT_DRAG: AtomicBool = AtomicBool::new(true);
static PLAIN_GESTURES: AtomicBool = AtomicBool::new(false);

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
    Knob,      // volume or pan: a drag, or a reset click
    MuteSwitch, // a plain click on the mute switch
}

// Whether a gesture on channel `row` acts on every selected channel: `row` is one of two or more
// selected channels (`selected` sorted) and the switches say so. `shift` = Shift held at the press
// (a knob only).
pub fn acts(selected: &[i32], row: i32, control: Control, shift: bool, shift_drag_on: bool, plain_on: bool) -> bool {
    if selected.len() < 2 || selected.binary_search(&row).is_err() {
        return false;
    }
    if plain_on {
        return true;
    }
    control == Control::Knob && shift && shift_drag_on
}

pub fn acts_now(selected: &[i32], row: i32, control: Control, shift: bool) -> bool {
    acts(selected, row, control, shift, shift_drag(), plain_gestures())
}

// The other selected channels' values when the drag starts: they follow the dragged knob by the
// same amount.
#[derive(Clone, Debug, Default)]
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
    pub fn follow(&self, value: f64, lo: f64, hi: f64, mut set: impl FnMut(i32, f64)) {
        for &(channel, start) in &self.others {
            set(channel, (start + (value - self.grabbed)).clamp(lo, hi));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // round190ut_rack_selection_rules
    #[test]
    fn rack_selection_rules() {
        let selected = [0, 2];
        // FL (raw/c04-c10): one channel only; the LYNX extras: Shift+drag (on), the plain gestures (off)
        assert!(!acts(&selected, 0, Control::Knob, false, true, false));
        assert!(acts(&selected, 0, Control::Knob, true, true, false));
        assert!(!acts(&selected, 0, Control::Knob, true, false, false));
        assert!(!acts(&selected, 0, Control::MuteSwitch, true, true, false)); // (Shift+click on the switch is FL's lock)
        assert!(acts(&selected, 0, Control::Knob, false, false, true));
        assert!(acts(&selected, 2, Control::MuteSwitch, false, false, true));
        // a channel outside the selection, or a selection of one: only that channel
        assert!(!acts(&selected, 1, Control::Knob, true, true, true));
        assert!(!acts(&[3], 3, Control::Knob, true, true, true));
        // the defaults: Shift+drag on, the plain gestures off
        assert!(shift_drag() && !plain_gestures());
        use crate::extrasdefaults::{default_on, fl_exact_on};
        assert!(default_on("rack.shiftDragSelection") && !fl_exact_on("rack.shiftDragSelection"));
        assert!(!default_on("rack.selectionControls") && !fl_exact_on("rack.selectionControls"));
        // the others follow by the same amount, kept in range
        let mut g = Group::default();
        g.grabbed = 0.5;
        g.others = vec![(2, 0.9), (4, 0.2)];
        let mut out: Vec<(i32, f64)> = Vec::new();
        g.follow(0.7, 0.0, 1.0, |c, v| out.push((c, v)));
        assert!(out.len() == 2 && out[0].0 == 2 && (out[0].1 - 1.0).abs() < 1e-9 && out[1].0 == 4 && (out[1].1 - 0.4).abs() < 1e-9);
    }
}
