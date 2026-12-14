// Port of the MIDI Out knob layout/look checks from tests/Polish167pTests.inc
// (polish167p_midiout_knob_cell). The MenuPlacement part of that .inc is not
// MidiOutView and is not in this crate.
use lynx_core::midiout::Control;
use lynx_core_h::midi_out_view::{self, Look, Rect, ROW_GAP};

#[test]
fn polish167p_midiout_knob_cell() {
    // the editor's cells (round 167p): 240 x 100
    for cell_box in [
        Rect { x: 0, y: 0, w: 240, h: 100 },
        Rect { x: 0, y: 0, w: 180, h: 80 },
        Rect { x: 10, y: 20, w: 300, h: 120 },
    ] {
        let c = midi_out_view::layout(cell_box);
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
    assert_eq!(midi_out_view::look(&c), Look::Unassigned);
    assert_eq!(midi_out_view::readout(&c, 0), ""); // no "0" inside an unset knob
    c.number = 74;
    assert_eq!(midi_out_view::look(&c), Look::Off);
    c.active = true;
    assert_eq!(midi_out_view::look(&c), Look::Sending);
    assert_eq!(midi_out_view::readout(&c, 64), "64");
}
