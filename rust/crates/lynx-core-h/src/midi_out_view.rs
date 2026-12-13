//! How the MIDI Out editor draws one of its 3 × 3 knobs. Port of `core/MidiOutView.h`.
//! Pure logic: the knob (a square), its cog and its name inside one grid cell, and the look
//! of the three states. FL draws the cog at the knob's top-right and the name under it;
//! LYNX keeps the cog there for every knob and makes unassigned, off and sending differ.

use lynx_core::midiout::Control;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.right() && py < self.bottom()
    }
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Cell {
    pub knob: Rect,
    pub gear: Rect,
    pub label: Rect,
}

pub const LABEL_HEIGHT: i32 = 18;
pub const GEAR_SIZE: i32 = 16;
pub const ROW_GAP: i32 = 8;
pub const MAX_KNOB: i32 = 64;

// The knob (a square), its cog (top-right, outside the knob's circle) and its name (under it)
// inside one grid cell; a gap of at least `ROW_GAP` px stays under the name for the next row.
pub fn layout(cell: Rect) -> Cell {
    let d = 16.max(
        (cell.h - LABEL_HEIGHT - ROW_GAP - 8)
            .min(cell.w - 2 * GEAR_SIZE)
            .min(MAX_KNOB),
    );
    let top = cell.y + 4.max((cell.h - d - LABEL_HEIGHT - ROW_GAP) / 2);
    let knob = Rect { x: cell.x + (cell.w - d) / 2, y: top, w: d, h: d };
    let gear = Rect { x: knob.right() - GEAR_SIZE / 4, y: knob.y - GEAR_SIZE / 4, w: GEAR_SIZE, h: GEAR_SIZE };
    let label = Rect { x: cell.x + 4, y: knob.bottom() + 3, w: cell.w - 8, h: LABEL_HEIGHT };
    Cell { knob, gear, label }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Look {
    #[default]
    Unassigned, // dimmed knob, no arc, no value, no name
    Off,        // assigned but deactivated: grey arc, value and name greyed
    Sending,    // value arc in the accent colour, bold name
}

pub fn look(c: &Control) -> Look {
    if !c.assigned() {
        Look::Unassigned
    } else if c.active {
        Look::Sending
    } else {
        Look::Off
    }
}

// The value shown inside the knob ("" when unassigned: an unset knob has no value to show)
pub fn readout(c: &Control, value: i32) -> String {
    if c.assigned() { value.to_string() } else { String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_keeps_the_knob_square_and_the_label_under_it() {
        let cell = Rect { x: 10, y: 20, w: 100, h: 80 };
        let c = layout(cell);
        assert_eq!(c.knob.w, c.knob.h);
        assert!(c.knob.w <= MAX_KNOB && c.knob.w >= 16);
        assert!(c.knob.x >= cell.x && c.knob.right() <= cell.right());
        assert_eq!(c.label.y, c.knob.bottom() + 3);
        assert_eq!(c.gear.w, GEAR_SIZE);
        assert!(c.gear.intersects(&c.knob));
        // a short cell still gets the minimum knob
        let small = layout(Rect { x: 0, y: 0, w: 20, h: 10 });
        assert_eq!(small.knob.w, 16);
    }

    #[test]
    fn the_three_looks_and_the_readout() {
        let unset = Control::default();
        assert_eq!(look(&unset), Look::Unassigned);
        assert_eq!(readout(&unset, 64), "");
        let off = Control { number: 1, active: false, ..Default::default() };
        assert_eq!(look(&off), Look::Off);
        assert_eq!(readout(&off, 64), "64");
        let sending = Control { number: 1, active: true, ..Default::default() };
        assert_eq!(look(&sending), Look::Sending);
    }
}
