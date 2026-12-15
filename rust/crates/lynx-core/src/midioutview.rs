//! How the MIDI Out editor draws one of its 3 x 3 knobs (round 167p, issue #17). Port of
//! `core/MidiOutView.h`.

use crate::midiout::Control;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub knob: Rect,
    pub gear: Rect,
    pub label: Rect,
}

pub const LABEL_HEIGHT: i32 = 18;
pub const GEAR_SIZE: i32 = 16;
pub const ROW_GAP: i32 = 8;
pub const MAX_KNOB: i32 = 64;

// The knob (a square), its cog (top-right, outside the knob's circle) and its name (under it) inside
// one grid cell; a gap of at least `ROW_GAP` px stays under the name for the next row.
pub fn layout(cell: Rect) -> Cell {
    let d = 16.max(MAX_KNOB.min(cell.h - LABEL_HEIGHT - ROW_GAP - 8).min(cell.w - 2 * GEAR_SIZE));
    let top = cell.y + 4.max((cell.h - d - LABEL_HEIGHT - ROW_GAP) / 2);
    let knob = Rect { x: cell.x + (cell.w - d) / 2, y: top, w: d, h: d };
    let gear = Rect { x: knob.right() - GEAR_SIZE / 4, y: knob.y - GEAR_SIZE / 4, w: GEAR_SIZE, h: GEAR_SIZE };
    let label = Rect { x: cell.x + 4, y: knob.bottom() + 3, w: cell.w - 8, h: LABEL_HEIGHT };
    Cell { knob, gear, label }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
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

// The value shown inside the knob ("" when unassigned: an unset knob has no value to show).
pub fn readout(c: &Control, value: i32) -> String {
    if c.assigned() { value.to_string() } else { String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    // polish167p_midiout_knob_cell
    #[test]
    fn midiout_knob_cell() {
        // the editor's cells (round 167p): 240 x 100
        for cell_box in [Rect { x: 0, y: 0, w: 240, h: 100 }, Rect { x: 0, y: 0, w: 180, h: 80 }, Rect { x: 10, y: 20, w: 300, h: 120 }] {
            let c = layout(cell_box);
            assert_eq!(c.knob.w, c.knob.h);
            assert!(c.knob.w >= 40);
            // the cog at the knob's top-right: right of its centre, above its centre, inside the cell
            assert!(c.gear.x > c.knob.x + c.knob.w / 2);
            assert!(c.gear.y + c.gear.h / 2 < c.knob.y + c.knob.h / 4);
            assert!(c.gear.right() <= cell_box.right() && c.gear.y >= cell_box.y);
            // the name under the knob, never on the cog, and a gap before the next row
            assert!(c.label.y >= c.knob.bottom());
            assert!(!c.label.intersects(&c.gear));
            assert!(c.label.bottom() + ROW_GAP <= cell_box.bottom());
        }
        let mut c = Control::default();
        assert_eq!(look(&c), Look::Unassigned);
        assert!(readout(&c, 0).is_empty()); // no "0" inside an unset knob
        c.number = 74;
        assert_eq!(look(&c), Look::Off);
        c.active = true;
        assert_eq!(look(&c), Look::Sending);
        assert_eq!(readout(&c, 64), "64");
    }
}
