//! Port of `src/core/RackGroup.h`: the Channel Rack's knobs and mute switch on a multi-selection.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// Volume or pan: a drag, or a reset click.
    Knob,
    /// A plain click on the mute switch.
    MuteSwitch,
}

/// Whether a gesture on channel `row` acts on every selected channel: `row` is one of two or more selected channels
/// (`selected` sorted) and the switches say so. `shift` = Shift held at the press (a knob only).
pub fn acts_with(selected: &[i32], row: i32, control: Control, shift: bool, shift_drag_on: bool, plain_on: bool) -> bool {
    if selected.len() < 2 || !selected.contains(&row) {
        return false;
    }
    if plain_on {
        return true;
    }
    control == Control::Knob && shift && shift_drag_on
}

/// `acts_with` and the saved switches (Shift+drag on, the plain gestures off).
pub fn acts(selected: &[i32], row: i32, control: Control, shift: bool) -> bool {
    acts_with(selected, row, control, shift, true, false)
}

/// The other selected channels' values when the drag starts: they follow the dragged knob by the same amount.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    /// (channel, value at the press)
    pub others: Vec<(i32, f64)>,
    /// The dragged knob's value at the press.
    pub grabbed: f64,
}

impl Group {
    pub fn empty(&self) -> bool {
        self.others.is_empty()
    }

    pub fn clear(&mut self) {
        self.others.clear();
    }

    /// Each channel's new value for the dragged knob at `value`, kept in [lo, hi].
    pub fn follow(&self, value: f64, lo: f64, hi: f64, mut set: impl FnMut(i32, f64)) {
        for &(channel, start) in &self.others {
            set(channel, (start + (value - self.grabbed)).clamp(lo, hi));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Round190utTests.inc
    #[test]
    fn round190ut_rack_selection_rules() {
        let selected = [0, 2];
        assert!(!acts_with(&selected, 0, Control::Knob, false, true, false));
        assert!(acts_with(&selected, 0, Control::Knob, true, true, false));
        assert!(!acts_with(&selected, 0, Control::Knob, true, false, false));
        assert!(!acts_with(&selected, 0, Control::MuteSwitch, true, true, false));
        assert!(acts_with(&selected, 0, Control::Knob, false, false, true));
        assert!(acts_with(&selected, 2, Control::MuteSwitch, false, false, true));
        assert!(!acts_with(&selected, 1, Control::Knob, true, true, true));
        assert!(!acts_with(&[3], 3, Control::Knob, true, true, true));
        assert!(acts(&selected, 0, Control::Knob, true) && !acts(&selected, 0, Control::MuteSwitch, false));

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
