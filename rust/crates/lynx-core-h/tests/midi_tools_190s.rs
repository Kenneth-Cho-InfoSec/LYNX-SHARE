//! Round 190s: the Quantize tool of the MIDI Tools panel. Port of `tests/MidiTools190sTests.inc`.

use lynx_core::song::note::Note;
use lynx_core_h::midi_tools::{quantize, Notes, QuantizeOptions, PPQ};

fn at(start: i64, length: i64) -> Note {
    Note { start, length, ..Default::default() }
}

#[test]
fn quantize_moves_starts_and_keeps_lengths() {
    let grid = PPQ / 4; // 1/16 = 240
    let mut o = QuantizeOptions::default(); // the defaults: Grid, Start, 100 %
    assert!(o.step == 0 && o.start && !o.end && !o.triplets && o.amount == 1.0);
    let mut out = quantize(vec![at(10, 200), at(130, 300), at(119, 50), at(120, 50)], &o, grid);
    assert_eq!(out.len(), 4);
    assert!(out[0].start == 0 && out[0].length == 200);
    assert!(out[1].start == 240 && out[1].length == 300);
    assert!(out[2].start == 0); // just under half a step: back
    assert!(out[3].start == 240); // half a step: forward

    // 50 %: half of the way
    o.amount = 0.5;
    out = quantize(vec![at(100, 200)], &o, grid);
    assert!(out[0].start == 50 && out[0].length == 200);

    // a fixed 1/4 instead of the grid, then its triplet (two thirds: 640 ticks)
    o = QuantizeOptions::default();
    o.step = PPQ;
    out = quantize(vec![at(500, 100)], &o, grid);
    assert!(out[0].start == 960);
    o.triplets = true;
    out = quantize(vec![at(500, 100), at(1000, 100)], &o, grid);
    assert!(out[0].start == 640 && out[1].start == 1280);
}

#[test]
fn quantize_note_ends() {
    let grid = PPQ / 4;
    let mut o = QuantizeOptions::default();
    o.start = false;
    o.end = true;
    let mut out = quantize(vec![at(10, 200), at(240, 100)], &o, grid);
    assert!(out[0].start == 10 && out[0].length == 230); // the end 210 goes to 240
    assert!(out[1].start == 240 && out[1].length == 1); // the end 340 goes to 240, the note's own start: one tick stays

    // both: the note moves, then its end goes to a line
    o.start = true;
    out = quantize(vec![at(10, 200)], &o, grid);
    assert!(out[0].start == 0 && out[0].length == 240);
    // an end that would land on the start keeps one tick
    out = quantize(vec![at(230, 20)], &o, grid);
    assert!(out[0].start == 240 && out[0].length >= 1);

    // nothing chosen, or no step: unchanged
    o.start = false;
    o.end = false;
    out = quantize(vec![at(10, 200)], &o, grid);
    assert!(out[0].start == 10 && out[0].length == 200);
    out = quantize(vec![at(10, 200)], &QuantizeOptions::default(), 0);
    assert!(out[0].start == 10);
    let _: Notes = out;
}
