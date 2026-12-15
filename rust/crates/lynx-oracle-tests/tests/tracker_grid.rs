//! `Tracker190nwTests.inc`, the editor-model cases of the built-in tracker
//! (`core/TrackerGrid.{h,cpp}`), now that `lynx-core`'s `song::trackergrid` is ported. The module
//! import cases need the module importers and are not translated here.

use lynx_core::cowvector::CowVector;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::trackergrid::{
    build, cell_at, clear_cell, clipboard_text, copy, delete_row, digit_of, erase, field_value, insert_row,
    interpolate_volume, key_text, number_text, parse_clipboard_text, paste, row_at, selected_notes, set_field,
    set_fx_letter, shown_fx, transpose, type_note, type_off, BuildOptions, CellKind, Cursor, Field, Fx, Layout,
    Selection, ValueEntry,
};
use lynx_core::song::{ChannelDef, Note, Song, PPQ, TICKS_PER_STEP};

fn note(channel: i32, key: i32, start: i64, length: i64) -> Note {
    Note { channel, key, start, length, ..Note::default() }
}

fn song(channels: usize) -> Song {
    let mut s = Song::default();
    for c in 0..channels {
        let mut ch = ChannelDef::default();
        ch.name = format!("Ch {}", c + 1);
        s.channels.push(ch);
    }
    let mut p = Pattern::default();
    p.name = "P".to_string();
    p.length_ticks = 4 * PPQ * 4; // 4 bars
    s.patterns.push(p);
    s
}

fn layout_of(s: &Song, rpb: i32, also_show: Vec<i32>) -> Layout {
    let mut o = BuildOptions::new();
    o.rows_per_beat = rpb;
    o.also_show = also_show;
    build(s, 0, &o)
}

fn note_at(s: &Song, pattern: usize, start: i64, key: i32) -> Option<&Note> {
    s.patterns[pattern].notes.iter().find(|n| n.start == start && (key < 0 || n.key == key))
}

// every note placed once, its start and end exact from the rows and delays, no two notes on one cell
fn lossless(s: &Song, l: &Layout) -> bool {
    let notes = &s.patterns[0].notes;
    let mut seen = vec![0; notes.size()];
    for p in &l.placed {
        if p.note < 0 || p.note as usize >= notes.size() {
            return false;
        }
        seen[p.note as usize] += 1;
        let n = &notes[p.note as usize];
        if p.start_row * l.row_ticks + p.start_delay as i64 != n.start {
            return false;
        }
        if p.off_row * l.row_ticks + p.off_delay as i64 != n.start + n.length {
            return false;
        }
        if p.short_note != (p.off_row == p.start_row) {
            return false;
        }
    }
    if seen.iter().any(|&v| v != 1) {
        return false;
    }
    for t in 0..l.tracks.len() as i32 {
        for c in 0..l.tracks[t as usize].note_columns {
            let mut used = std::collections::BTreeMap::new();
            for &pi in &l.columns[t as usize][c as usize] {
                let p = &l.placed[pi as usize];
                if used.insert(p.start_row, 1).is_some() {
                    return false;
                }
                let last = if p.short_note { p.start_row } else if p.off_shown { p.off_row } else { p.occupied_end - 1 };
                for r in p.start_row + 1..=last.min(l.rows - 1) {
                    if l.placed_at(t, c, r).is_none() && used.insert(r, 1).is_some() {
                        return false;
                    }
                }
            }
        }
    }
    true
}

// The C++ test draws with std::mt19937 (seed 190); this keeps the same kinds of patterns with a
// small deterministic generator instead of reproducing the Mersenne Twister.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn range(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[test]
fn tracker190nw_layout_is_lossless_for_random_patterns() {
    let mut rng = Lcg(190);
    for rpb in [1, 3, 4, 6, 16] {
        for _ in 0..40 {
            let mut s = song(3);
            let count = 1 + rng.range(40) as usize;
            for _ in 0..count {
                let mut start = rng.range(16 * PPQ as u64) as i64;
                if rng.range(2) == 0 {
                    start -= start % TICKS_PER_STEP;
                }
                let mut length = 1 + rng.range(2 * PPQ as u64) as i64;
                if rng.range(4) == 0 {
                    length = 1 + rng.range(30) as i64;
                }
                let mut n = note(rng.range(3) as i32, 36 + rng.range(48) as i32, start, length);
                n.muted = rng.range(7) == 0;
                n.chance = if rng.range(5) == 0 { 0.25 } else { 1.0 };
                let follower = if rng.range(5) == 0 { Some(note(n.channel, n.key + 2, start + length, 1 + rng.range(PPQ as u64) as i64)) } else { None };
                s.patterns[0].notes.edit().push(n);
                if let Some(f) = follower {
                    s.patterns[0].notes.edit().push(f);
                }
            }
            s.patterns[0].sort_notes();
            let before = s.patterns[0].clone();
            let l = layout_of(&s, rpb, vec![]);
            assert!(lossless(&s, &l), "rpb {rpb}");
            assert_eq!(s.patterns[0], before, "a view: building it changes nothing");
        }
    }
}

#[test]
fn tracker190nw_columns_for_chords_legato_and_short_notes() {
    let mut s = song(1);
    s.patterns[0].notes = CowVector::from_vec(vec![
        note(0, 60, 0, PPQ),
        note(0, 64, 0, PPQ),
        note(0, 67, 0, PPQ),
        note(0, 62, 2 * PPQ, PPQ / 2),
        note(0, 64, 2 * PPQ + PPQ / 2, PPQ / 2),
        note(0, 70, 4 * PPQ + 10, 50),
    ]);
    s.patterns[0].sort_notes();
    let l = layout_of(&s, 4, vec![]);
    assert_eq!(l.tracks.len(), 1);
    assert_eq!(l.tracks[0].note_columns, 3);
    assert_eq!((l.row_ticks, l.rows_per_bar), (240, 16));
    // the legato pair shares column 0, the first one's OFF hidden by the second's start
    let a = l.placed_at(0, 0, 8);
    let b = l.placed_at(0, 0, 10);
    assert!(a.is_some() && b.is_some());
    assert!(!a.unwrap().off_shown);
    assert_eq!(cell_at(&l, 0, 0, 9).kind, CellKind::Sustain);
    // the chord: OFFs on row 4 in all three columns
    for c in 0..3 {
        assert_eq!(cell_at(&l, 0, c, 4).kind, CellKind::Off);
    }
    // the short note: Cxx = its length, its delay 10
    let sh = *l.placed_at(0, 0, 16).unwrap();
    assert!(sh.short_note);
    assert_eq!(sh.start_delay, 10);
    let n = &s.patterns[0].notes[sh.note as usize];
    assert_eq!(shown_fx(&sh, n), vec![Fx::Cut]);
    assert_eq!(field_value(&s, &l, &sh, Field::FxValue, 0), 50);
    assert_eq!(field_value(&s, &l, &sh, Field::Dly, 0), 10);
    assert!(lossless(&s, &l));
    // a preferred column keeps a note where the user typed it
    let mut o = BuildOptions::new();
    o.preferred_column = Some(|x: &Note| if x.key == 62 { 2 } else { -1 });
    let l2 = build(&s, 0, &o);
    assert!(l2.placed_at(0, 2, 8).is_some());
    assert!(lossless(&s, &l2));
}

#[test]
fn tracker190nw_key_entry_notes_offs_and_values() {
    let mut s = song(2);
    let mut l = layout_of(&s, 4, vec![0]);
    assert_eq!(l.tracks.len(), 1);
    assert_eq!(l.rows, 64);
    // Z at octave 4 plays C4 (MIDI 48), as FL's typing keyboard
    let key = lynx_core::keymap::typing_piano_note('Z' as i32, 4, 0);
    assert_eq!(key, 48);
    let mut c = Cursor::default();
    c.row = 0;
    // a note on an empty column lasts to the pattern's end
    assert_eq!(type_note(&mut s.patterns[0], &l, &c, key, 0, 0.78), 0);
    assert_eq!(s.patterns[0].notes.size(), 1);
    assert_eq!(s.patterns[0].notes[0].length, 64 * 240);
    l = layout_of(&s, 4, vec![0]);
    // a note four rows down ends the first one there
    c.row = 4;
    type_note(&mut s.patterns[0], &l, &c, 52, 0, 0.5);
    assert_eq!(s.patterns[0].notes.size(), 2);
    assert_eq!(s.patterns[0].notes[0].length, 4 * 240);
    assert_eq!(s.patterns[0].notes[1].start, 960);
    assert_eq!(s.patterns[0].notes[1].length, 60 * 240);
    l = layout_of(&s, 4, vec![0]);
    // a note typed between them lasts to the next one (legato), and the one before ends at it
    c.row = 2;
    type_note(&mut s.patterns[0], &l, &c, 50, 0, 0.5);
    assert_eq!(s.patterns[0].notes.size(), 3);
    assert_eq!(s.patterns[0].notes[0].length, 480);
    assert_eq!(s.patterns[0].notes[1].start, 480);
    assert_eq!(s.patterns[0].notes[1].length, 480);
    l = layout_of(&s, 4, vec![0]);
    assert_eq!(l.tracks[0].note_columns, 1);
    // OFF on row 8: the second note (row 4) ends there
    c.row = 8;
    assert!(type_off(&mut s.patterns[0], &l, &c));
    assert_eq!(s.patterns[0].notes[2].length, 4 * 240);
    l = layout_of(&s, 4, vec![0]);
    assert_eq!(cell_at(&l, 0, 0, 8).kind, CellKind::Off);
    // the OFF's Dly: the end moves inside the row
    c.field = Field::Dly;
    assert!(set_field(&mut s.patterns[0], &l, &c, 0x30, 2));
    assert_eq!(s.patterns[0].notes[2].length, 4 * 240 + 0x30);
    l = layout_of(&s, 4, vec![0]);
    // Del on the OFF's note field: the note lasts to the pattern's end again
    c.field = Field::Note;
    assert!(clear_cell(&mut s.patterns[0], &l, &c));
    assert_eq!(s.patterns[0].notes[2].start + s.patterns[0].notes[2].length, 64 * 240);
    l = layout_of(&s, 4, vec![0]);
    // values on the note of row 2: Vol 40, Pan 7F, Fx Y80 then its value, the rest of the note untouched
    s.patterns[0].notes[1].mod_x = 0.3;
    s.patterns[0].notes[1].colour = 5;
    c.row = 2;
    c.field = Field::Vol;
    assert!(set_field(&mut s.patterns[0], &l, &c, 0x40, 2));
    assert!((s.patterns[0].notes[1].velocity - 64.0 / 127.0).abs() < 1e-6);
    c.field = Field::Pan;
    assert!(set_field(&mut s.patterns[0], &l, &c, 0x80, 2));
    assert_eq!(s.patterns[0].notes[1].pan, 1.0);
    c.field = Field::FxLetter;
    assert!(set_fx_letter(&mut s.patterns[0], &l, &c, Fx::Chance));
    assert!((s.patterns[0].notes[1].chance - 128.0 / 255.0).abs() < 1e-6);
    l = layout_of(&s, 4, vec![0]);
    c.field = Field::FxValue;
    assert!(set_field(&mut s.patterns[0], &l, &c, 0x40, 2));
    assert!((s.patterns[0].notes[1].chance - 64.0 / 255.0).abs() < 1e-6);
    let end = s.patterns[0].notes[1].start + s.patterns[0].notes[1].length;
    c.field = Field::Dly;
    assert!(set_field(&mut s.patterns[0], &l, &c, 0x10, 2));
    let moved = note_at(&s, 0, 480 + 0x10, -1).unwrap();
    assert_eq!(moved.start + moved.length, end);
    assert_eq!((moved.mod_x, moved.colour), (0.3, 5));
    // Del on Vol: back to 0.78
    l = layout_of(&s, 4, vec![0]);
    c.field = Field::Vol;
    assert!(clear_cell(&mut s.patterns[0], &l, &c));
    assert_eq!(note_at(&s, 0, 480 + 0x10, -1).unwrap().velocity, 0.78);
    // a key typed on a note's start cell changes only the key
    l = layout_of(&s, 4, vec![0]);
    c.field = Field::Note;
    let before = note_at(&s, 0, 480 + 0x10, -1).unwrap().clone();
    type_note(&mut s.patterns[0], &l, &c, 70, 1, 1.0);
    let after = note_at(&s, 0, 480 + 0x10, -1).unwrap();
    assert_eq!(after.key, 70);
    assert_eq!(after.channel, before.channel);
    assert_eq!(after.velocity, before.velocity);
    assert_eq!(after.chance, before.chance);
}

#[test]
fn tracker190nw_value_entry_and_rows() {
    let mut e = ValueEntry::default();
    let mut done = false;
    assert_eq!(e.add(digit_of('7', true), true, 2, &mut done), 7);
    assert!(!done);
    assert_eq!(e.add(digit_of('F', true), true, 2, &mut done), 0x7F);
    assert!(done);
    e.reset();
    assert_eq!(e.add(1, false, 3, &mut done), 1);
    assert_eq!(e.add(2, false, 3, &mut done), 12);
    assert_eq!(e.add(7, false, 3, &mut done), 127);
    assert!(done);
    assert_eq!((digit_of('G', true), digit_of('a', true), digit_of('a', false)), (-1, 10, -1));
    assert_eq!(number_text(0x7F, 2, true), "7F");
    assert_eq!(number_text(127, 3, false), "127");
    assert_eq!(number_text(-1, 2, true), "..");
    assert_eq!(key_text(60), "C-5");
    assert_eq!(key_text(61), "C#5");
    // Insert / Backspace on one track: the other track stays
    let mut s = song(2);
    s.patterns[0].notes = CowVector::from_vec(vec![note(0, 60, 0, 480), note(0, 62, 480, 480), note(1, 64, 480, 240)]);
    let mut l = layout_of(&s, 4, vec![]);
    assert!(insert_row(&mut s.patterns[0], &l, 0, 1));
    assert_eq!(s.patterns[0].notes[0].length, 720);
    assert!(note_at(&s, 0, 720, 62).is_some());
    assert!(note_at(&s, 0, 480, 64).is_some());
    l = layout_of(&s, 4, vec![]);
    assert!(delete_row(&mut s.patterns[0], &l, 0, 1));
    assert_eq!(note_at(&s, 0, 0, 60).unwrap().length, 480);
    assert!(note_at(&s, 0, 480, 62).is_some());
    assert!(note_at(&s, 0, 480, 64).is_some());
    l = layout_of(&s, 4, vec![]);
    assert!(delete_row(&mut s.patterns[0], &l, 0, 2)); // the row of the second note: it goes
    assert!(note_at(&s, 0, 480, 62).is_none());
    assert_eq!(s.patterns[0].notes.size(), 2);
    // the playhead's row
    assert_eq!(row_at(&l, 0.0), 0);
    assert_eq!(row_at(&l, 479.0), 1);
    assert_eq!(row_at(&l, -1.0), -1);
}

#[test]
fn tracker190nw_selection_copy_paste_transpose_interpolate() {
    let mut s = song(2);
    let mut a = note(0, 60, 0, 240);
    a.mod_x = 0.1;
    a.mod_y = 0.9;
    a.colour = 3;
    a.release = 0.2;
    a.fine_pitch = 12.0;
    a.slide = true;
    s.patterns[0].notes = CowVector::from_vec(vec![a.clone(), note(0, 62, 240, 240), note(0, 64, 480, 240), note(1, 40, 0, 960)]);
    s.patterns[0].notes[1].velocity = 0.2;
    s.patterns[0].notes[2].velocity = 1.0;
    let mut l = layout_of(&s, 4, vec![]);
    let from = Cursor { row: 0, ..Cursor::default() };
    let to = Cursor { row: 3, track: 0, ..Cursor::default() };
    let sel = Selection::of(&from, &to);
    assert_eq!(selected_notes(&l, &sel).len(), 3);
    let clip = copy(&s.patterns[0], &l, &sel);
    assert_eq!((clip.notes.len(), clip.rows), (3, 4));
    // paste at row 8: lossless copies (every field), on the same channel
    let mut at = Cursor { row: 8, ..Cursor::default() };
    let pasted = paste(&mut s.patterns[0], &l, &at, &clip);
    assert_eq!(pasted.len(), 3);
    let copy_a = note_at(&s, 0, 8 * 240, 60).unwrap();
    let mut expect = a.clone();
    expect.start = 8 * 240;
    assert_eq!(*copy_a, expect);
    // the copy on the other track takes that track's channel
    l = layout_of(&s, 4, vec![]);
    at.track = 1;
    at.row = 16;
    paste(&mut s.patterns[0], &l, &at, &clip);
    assert!(note_at(&s, 0, 16 * 240, 60).is_some());
    assert_eq!(note_at(&s, 0, 16 * 240, 60).unwrap().channel, 1);
    // transpose the first block up an octave, then interpolate its volumes
    l = layout_of(&s, 4, vec![]);
    assert!(transpose(&mut s.patterns[0], &l, &sel, 12));
    assert!(note_at(&s, 0, 0, 72).is_some());
    assert!(note_at(&s, 0, 240, 74).is_some());
    assert!(note_at(&s, 0, 0, 40).is_some());
    l = layout_of(&s, 4, vec![]);
    s.patterns[0].notes[0].velocity = 0.0;
    assert!(interpolate_volume(&mut s.patterns[0], &l, &sel));
    assert!((note_at(&s, 0, 240, 74).unwrap().velocity - 0.5).abs() < 1e-5);
    // erase
    l = layout_of(&s, 4, vec![]);
    assert!(erase(&mut s.patterns[0], &l, &sel));
    assert!(note_at(&s, 0, 0, 72).is_none());
    assert!(note_at(&s, 0, 8 * 240, 60).is_some());
}

#[test]
fn tracker190nw_text_clipboard_round_trip() {
    let mut s = song(1);
    let mut a = note(0, 61, 10, 470);
    a.velocity = 100.0 / 127.0;
    a.chance = 0x40 as f32 / 255.0;
    s.patterns[0].notes = CowVector::from_vec(vec![a, note(0, 66, 960, 1200), note(0, 67, 960 + 240 * 6, 37)]);
    let l = layout_of(&s, 4, vec![]);
    let from = Cursor::default();
    let to = Cursor { row: 15, ..Cursor::default() };
    let text = clipboard_text(&s, &l, &Selection::of(&from, &to), true);
    assert!(text.starts_with("LYNX tracker 1"));
    assert!(text.contains("C#5 001 64 40 0A Y40"), "{text}");
    let clip = parse_clipboard_text(&text, l.row_ticks).unwrap();
    assert_eq!((clip.notes.len(), clip.rows), (3, 16));
    let mut t = song(1);
    let lt = layout_of(&t, 4, vec![0]);
    paste(&mut t.patterns[0], &lt, &Cursor::default(), &clip);
    assert_eq!(t.patterns[0].notes.size(), 3);
    for i in 0..3 {
        let x = &s.patterns[0].notes[i];
        let y = &t.patterns[0].notes[i];
        assert_eq!((x.key, x.start, x.length), (y.key, y.start, y.length));
        assert_eq!((x.velocity * 127.0).round(), (y.velocity * 127.0).round());
        assert_eq!((x.chance * 255.0).round(), (y.chance * 255.0).round());
    }
    assert!(parse_clipboard_text("hello", 240).is_none());
}
