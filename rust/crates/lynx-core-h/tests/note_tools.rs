//! Ported from `tests/WorkflowP2Tests.inc` (`p2_note_levels_roundtrip`, `p2_scale_snap`),
//! `tests/Feat166dTests.inc` (`s166d_fold_to_scale_rows`), `tests/Rea168jTests.inc`
//! (`scaleForFlReference`), `tests/KeyRegions190nuTests.inc` (`flMenuScaleIndex`),
//! `tests/Issue14bugsTests.inc` (`issue14_snap_to_scale_moves_every_note_onto_the_scale`),
//! `tests/DrumRack190elTests.inc` (`keyRowsOf`) and `tests/Rea153Tests.inc`
//! (`generalMidiDrumName`, `setColour`).

use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;
use lynx_core_h::note_tools::*;

fn patterned(notes: Vec<Note>) -> Pattern {
    let mut p = Pattern::default();
    p.notes.edit().extend(notes);
    p
}

fn note(key: i32) -> Note {
    Note { key, ..Default::default() }
}

#[test]
fn note_levels_roundtrip() {
    // WorkflowP2Tests.inc p2_note_levels_roundtrip
    let mut n = Note::default();
    for l in 0..LEVEL_COUNT {
        let level = match l {
            0 => Level::Velocity,
            1 => Level::Pan,
            2 => Level::Release,
            3 => Level::FinePitch,
            4 => Level::ModX,
            _ => Level::ModY,
        };
        assert!((level_value(&n, level) - level_default(level)).abs() < 1e-6);
        set_level_value(&mut n, level, 0.25);
        assert!((level_value(&n, level) - 0.25).abs() < 1e-5, "{level:?}");
    }
    assert!((n.pan + 0.5).abs() < 1e-5 && (n.fine_pitch + 60.0).abs() < 1e-3);
    set_level_value(&mut n, Level::Velocity, 3.0);
    assert_eq!(n.velocity, 1.0, "clamped");
    assert!(level_is_bipolar(Level::Pan) && !level_is_bipolar(Level::Velocity));
    // graph lanes (Details190lx/http gui-c laws, from NoteTools.cpp)
    assert_eq!(step_level(0), Level::NotePitch);
    assert_eq!(step_level_name(2, 2), "Release velocity");
    assert_eq!(step_level_name(2, 1), "Release");
    assert_eq!(step_level_name(2, 0), "Rel");
    assert_eq!(graph_lane_name(GRAPH_SHIFT), "Shift");
    assert_eq!(graph_lane_name(999), "");
    assert_eq!(level_text(Level::NotePitch, 60.0 / 127.0), "C5");
    assert_eq!(level_text(Level::Shift, 0.25), "0.25");
    assert_eq!(level_text(Level::Repeat, 0.0), "No repeat");
    assert_eq!(level_text(Level::Velocity, 0.5), "");
}

#[test]
fn scale_snap_and_move_on_scale() {
    // WorkflowP2Tests.inc p2_scale_snap + Issue14bugsTests.inc
    assert!(in_scale(60, 0, 1) && !in_scale(61, 0, 1) && in_scale(61, 0, 0));
    assert_eq!(snap_to_scale(61, 0, 1), 60);
    assert_eq!(snap_to_scale(66, 0, 1), 65);
    assert_eq!(snap_to_scale(63, 0, 1), 62);
    assert_eq!(snap_to_scale(61, 0, 0), 61);
    assert_eq!(snap_to_scale(70, 9, 5), 69);
    assert_eq!(snap_to_scale(71, 9, 5), 72);

    let mut p = patterned(vec![note(61), note(66)]);
    snap_notes_to_scale(&mut p, &[0, 1], 0, 1);
    assert_eq!((p.notes[0].key, p.notes[1].key), (60, 65));

    let mut p = patterned(vec![note(60), note(64), note(67)]);
    let originals: Vec<Note> = p.notes.iter().cloned().collect();
    move_keys_on_scale(&mut p, &[0, 1, 2], &originals, 2, 0, 1);
    assert_eq!((p.notes[0].key, p.notes[1].key, p.notes[2].key), (62, 65, 69));
    for n in p.notes.iter() {
        assert!(in_scale(n.key, 0, 1));
    }
    move_keys_on_scale(&mut p, &[0, 1, 2], &originals, 0, 0, 1);
    assert_eq!(p.notes[0].key, 62, "no vertical move: left alone");
    assert_eq!(step_on_scale(64, 1, 0, 1), 65);
    assert_eq!(step_on_scale(65, -1, 0, 1), 64);
    assert_eq!(step_on_scale(60, 1, 0, 0), 61);
    assert_eq!(step_on_scale(127, 1, 0, 1), 127);
}

#[test]
fn fold_to_scale_rows() {
    // Feat166dTests.inc s166d_fold_to_scale_rows (Major is scales()[1])
    let all = key_rows(0, 1, false);
    assert_eq!(all.count, 128);
    assert_eq!(all.key_of_row[0], 127);
    assert_eq!(all.row_of_key[60], 67);
    let none = key_rows(0, 0, true);
    assert_eq!(none.count, 128);

    let c = key_rows(0, 1, true);
    assert_eq!(c.count, 75);
    for r in 1..c.count as usize {
        assert!(c.key_of_row[r] < c.key_of_row[r - 1]);
    }
    for k in 0..128 {
        assert_eq!(c.shown(k), in_scale(k, 0, 1));
    }
    assert_eq!(c.key_of_row[c.row_of_key[64] as usize], 64);
    assert_eq!(c.step(64, 1), 65);
    assert_eq!(c.step(65, 1), 67);
    assert_eq!(c.step(71, 1), 72);
    assert_eq!(c.step(72, -1), 71);
    assert_eq!(c.step(60, 7), 72);
    assert_eq!(c.step(60, -7), 48);
    assert_eq!(c.step(61, 1), 62);
    assert_eq!(c.step(61, -1), 60);
    assert_eq!(c.step(61, 0), 62);
    assert_eq!(c.step(127, 3), 127);
    assert_eq!(c.step(0, -3), 0);
    assert_eq!(c.step(127, -1), 125);

    let a = key_rows(9, 1, true);
    assert!(a.shown(68) && !a.shown(67) && a.shown(69));

    // DrumRack190elTests.inc keyRowsOf
    let rows = key_rows_of(&[36, 42, 38]);
    assert_eq!(rows.count, 3);
    assert_eq!(rows.key_of_row[0], 42);
    assert_eq!(rows.key_of_row[2], 36);
    assert_eq!(rows.row_of_key[38], 1);
    assert!(!rows.shown(40) && rows.shown(36));
    assert_eq!(key_rows_of(&[]).count, 128);
}

#[test]
fn fl_reference_scale_mapping() {
    // Rea168jTests.inc scaleForFlReference + KeyRegions190nuTests.inc flMenuScaleIndex
    assert_eq!(SCALES[scale_for_fl_reference(0) as usize].1, FL_REFERENCE_SCALES[0].1);
    assert_eq!(SCALES[scale_for_fl_reference(10) as usize].0, "Natural minor");
    assert_eq!(SCALES[scale_for_fl_reference(7) as usize].0, "Harmonic minor");
    assert_eq!(SCALES[scale_for_fl_reference(12) as usize].0, "Minor pentatonic");
    assert_eq!(scale_for_fl_reference(-2), 0);
    assert_eq!(scale_for_fl_reference(-1), 0);
    assert_eq!(scale_for_fl_reference(37), 0);
    assert_eq!(scale_for_fl_reference(2), 0);

    let fl: [(i32, &str); 9] = [
        (17, "Other Blues"),
        (18, "Other Blues Nonatonic"),
        (27, "Other Locrian"),
        (28, "Other Locrian Super"),
        (32, "Other Phrygian"),
        (33, "Other Phrygian Dominant"),
        (7, "Minor Harmonic"),
        (4, "Major Pentatonic"),
        (20, "Other Dorian"),
    ];
    for (index, name) in fl {
        assert_eq!(FL_REFERENCE_SCALES[fl_menu_scale_index(index) as usize].0, name);
    }
    for i in -3..FL_REFERENCE_SCALES.len() as i32 {
        assert_eq!(fl_menu_scale_index(fl_menu_scale_index(i)), i);
    }
}

#[test]
fn drum_names_and_colour() {
    // Rea153Tests.inc
    assert_eq!(general_midi_drum_name(34), None);
    assert_eq!(general_midi_drum_name(82), None);
    assert_eq!(general_midi_drum_name(36), Some("Bass Drum 1"));
    assert_eq!(general_midi_drum_name(38), Some("Acoustic Snare"));
    assert_eq!(general_midi_drum_name(42), Some("Closed Hi-Hat"));
    assert_eq!(general_midi_drum_name(49), Some("Crash Cymbal 1"));
    assert_eq!(general_midi_drum_name(81), Some("Open Triangle"));

    let mut p = patterned(vec![note(60), note(60), note(60), note(60), note(60), note(60)]);
    set_colour(&mut p, &[3, 4], 9);
    assert_eq!(p.notes[3].colour, 9);
    assert_eq!(p.notes[4].colour, 9);
    assert_eq!(p.notes[5].colour, 0);
    set_colour(&mut p, &[0], 40);
    assert_eq!(p.notes[0].colour, 15);
}
