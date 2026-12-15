//! Ported from `tests/Typing168tTests.inc` (the note/layout checks; the `KeyMap` find/playsNote
//! checks need the remappable class, not ported here), `tests/TypingPlace190bmTests.inc` (scan
//! codes and keyboard places) and `tests/Issues190qoTests.inc` (chord layouts and user .scr files).

use lynx_core_h::typing_piano::*;
use lynx_platform::keys::letter_of_key_code;

#[test]
fn note_rows_octave_root_and_clamps() {
    // Typing168t2 (measured in FL 2026: Z = MIDI 48 at octave 4, R = F5, P = E6)
    assert_eq!(typing_piano_note('Z' as i32, 4, 0), 48);
    assert_eq!(typing_piano_note('M' as i32, 4, 0), 59);
    assert_eq!(typing_piano_note('Q' as i32, 4, 0), 60);
    assert_eq!(typing_piano_note('E' as i32, 4, 0), 64);
    assert_eq!(typing_piano_note('R' as i32, 4, 0), 65);
    assert_eq!(typing_piano_note('P' as i32, 4, 0), 76);
    assert_eq!(typing_piano_note('Z' as i32, 5, 0), 60);
    assert_eq!(typing_piano_note('Z' as i32, 2, 0), 24);
    assert_eq!(typing_piano_note('Z' as i32, 6, 0), 72);
    assert_eq!(typing_piano_note('Z' as i32, 4, 2), 50);
    assert_eq!(typing_piano_note('Q' as i32, 4, 11), 71);
    assert_eq!(typing_piano_note('Z' as i32, 9, 0), typing_piano_note('Z' as i32, 6, 0));
    assert_eq!(typing_piano_note('Z' as i32, 0, 0), typing_piano_note('Z' as i32, 2, 0));
    assert_eq!(typing_piano_note('P' as i32, 6, 11), 72 + 11 + 12 + 16);
    assert_eq!(typing_piano_note('K' as i32, 4, 0), -1);
    assert_eq!(typing_piano_note('A' as i32, 4, 0), -1);
    // lowercase folds to upper case, as in C++
    assert_eq!(typing_piano_note('z' as i32, 4, 0), 48);
}

#[test]
fn fl_layouts_list_and_major() {
    // Typing168t typing_fl_layouts_from_scr_files
    let fl = (0..layout_count()).filter(|&i| layout_source(i) == Source::Fl).count();
    assert_eq!(fl, 31); // FL's 31 files
    assert_eq!(layout_name(0), "Layout FPC (C4)");
    assert_eq!(layout_name(piano_layout()), "Layout Piano");
    assert!(layout_index("Major") >= 0);
    assert_eq!(layout_index("nope"), piano_layout());
    assert!(layout_name(999).is_empty());
    assert_eq!(layout_name(-1), "");
    assert_eq!(layout_source(-1), Source::Fl);

    // Piano: FL's Layout Piano.scr (K is LOCK there)
    let piano = piano_layout();
    assert_eq!(typing_piano_notes('Z' as i32, 4, 0, piano), vec![48]);
    assert!(typing_piano_notes('K' as i32, 4, 0, piano).is_empty());

    // Major.scr: Z row C4.., A row C5.., Q row C6.., number row C7..
    let major = layout_index("Major");
    assert_eq!(typing_piano_notes('Z' as i32, 4, 0, major), vec![48]);
    assert_eq!(typing_piano_notes('/' as i32, 4, 0, major), vec![64]);
    assert_eq!(typing_piano_notes('a' as i32, 4, 0, major), vec![60]);
    assert_eq!(typing_piano_notes('\'' as i32, 4, 0, major), vec![77]);
    assert_eq!(typing_piano_notes('Q' as i32, 4, 0, major), vec![72]);
    assert_eq!(typing_piano_notes('1' as i32, 4, 0, major), vec![84]);
    assert_eq!(typing_piano_notes('=' as i32, 4, 0, major), vec![103]);
    assert!(typing_piano_notes(' ' as i32, 4, 0, major).is_empty());
    // moved by Octave and Root note; notes past 127 are dropped
    assert_eq!(typing_piano_notes('Z' as i32, 5, 2, major), vec![62]);
    assert!(typing_piano_notes('=' as i32, 6, 11, major).is_empty());

    // a chord layout plays all the notes of the line; FREE / LOCK play none
    assert_eq!(typing_piano_notes('1' as i32, 4, 0, layout_index("Major + Chords")), vec![60, 64, 67]);
    assert!(typing_piano_notes('P' as i32, 4, 0, layout_index("Layout Slicex (C4)")).is_empty());
    assert_eq!(typing_piano_notes('1' as i32, 4, 0, layout_index("Layout Janko")), vec![57]);

    // every layout has a token for each of the 45 keys (the last one, '/', parses)
    for l in 0..layout_count() {
        if l != piano {
            assert!(
                !typing_piano_notes('/' as i32, 4, 0, l).is_empty()
                    || !typing_piano_notes('.' as i32, 4, 0, l).is_empty()
                    || layout_name(l).starts_with("Layout"),
                "{}",
                layout_name(l)
            );
        }
    }
}

#[test]
fn fl_layout_piano_free_lock_and_performance() {
    // Typing168t typing169f_fl_layout_piano_free_lock_and_performance (minus the perf MidiMapping check)
    assert_eq!(layout_name(2), "Layout Performance mode");
    assert_eq!(performance_layout(), 2);
    assert_eq!(piano_layout(), 3);
    assert_eq!(layout_index("Major") + 1, layout_index("Major + Chords"));
    let mut l = 1;
    while l < layout_count() && layout_source(l) == Source::Fl {
        assert!(layout_name(l - 1) < layout_name(l), "{} < {}", layout_name(l - 1), layout_name(l));
        l += 1;
    }

    // FL's Layout Piano: LYNX's two rows plus L ; , . / [ ] = ; 1 4 8 - F K ' are LOCK; A ` \ are FREE
    let piano = piano_layout();
    for (k, n) in [
        ('L' as i32, 61), (';' as i32, 63), (',' as i32, 60), ('.' as i32, 62),
        ('/' as i32, 64), ('[' as i32, 77), (']' as i32, 79), ('=' as i32, 78),
    ] {
        assert_eq!(typing_piano_notes(k, 4, 0, piano), vec![n], "{k}");
    }
    for k in ['Z', 'S', 'M', 'Q', '2', 'P', '9', '0'] {
        for o in [3, 4, 6] {
            assert_eq!(
                typing_piano_notes(k as i32, o, 5, piano),
                vec![typing_piano_note(k as i32, o, 5)],
                "{k} octave {o}"
            );
        }
    }
    for k in ['1', '4', '8', '-', 'F', 'K', '\''] {
        let tk = typing_piano_key(k as i32, 4, 0, piano);
        assert!(tk.taken && tk.notes.is_empty(), "{k}");
    }
    for k in ['A' as i32, '`' as i32, '\\' as i32, ' ' as i32, 0x10070] {
        assert!(!typing_piano_key(k, 4, 0, piano).taken, "{k}");
    }
    assert!(!typing_piano_key('a' as i32, 4, 0, piano).taken);
    assert!(typing_piano_key('l' as i32, 4, 0, piano).taken);

    // a note pushed past 127 plays nothing, but FL still takes the key (not FREE)
    let major = layout_index("Major");
    let tk = typing_piano_key('=' as i32, 6, 11, major);
    assert!(tk.taken && tk.notes.is_empty());

    // Root note and Octave move FPC and Slicex too
    assert_eq!(typing_piano_notes('1' as i32, 5, 2, layout_index("Layout FPC (C4)")), vec![49 + 12 + 2]);
    assert_eq!(typing_piano_notes('Z' as i32, 3, 0, layout_index("Layout Slicex (C4)")), vec![60 - 12]);

    // Performance mode: FL's playlist live mapping notes
    let perf = performance_layout();
    assert_eq!(typing_piano_notes('1' as i32, 4, 0, perf), vec![0]);
    assert_eq!(typing_piano_notes('6' as i32, 4, 0, perf), vec![48]);
    assert_eq!(typing_piano_notes('Q' as i32, 4, 0, perf), vec![12]);
    assert_eq!(typing_piano_notes('/' as i32, 4, 0, perf), vec![88]);
    let tk = typing_piano_key('-' as i32, 4, 0, perf);
    assert!(tk.taken && tk.notes.is_empty());

    // every layout has one token per key
    for l in 0..layout_count() {
        assert!(typing_piano_key('/' as i32, 4, 0, l).taken, "{}", layout_name(l));
    }
}

#[test]
fn chord_layouts_follow_fl_rule() {
    // Issues190qo issues190qo_typing_chord_layouts_follow_fl_rule
    assert_eq!(chord_rule_check(), "OK");
    let notes_of = |layout: &str, key: i32| {
        let l = layout_index(layout);
        assert_eq!(layout_name(l), layout);
        typing_piano_key(key, DEFAULT_OCTAVE, 0, l).notes
    };
    // Minor Melodic + Chords: the number row plays the scale's triads in root position
    assert_eq!(notes_of("Minor Melodic + Chords", '1' as i32), vec![60, 63, 67]);
    assert_eq!(notes_of("Minor Melodic + Chords", '3' as i32), vec![63, 67, 71]);
    assert_eq!(notes_of("Minor Melodic + Chords", '4' as i32), vec![65, 69, 72]);
    assert_eq!(notes_of("Minor Melodic + Chords", '8' as i32), vec![72, 75, 79]);
    assert_eq!(notes_of("Minor Melodic + Chords", 'Q' as i32), notes_of("Minor Melodic", 'Q' as i32));
    assert_eq!(notes_of("Minor Melodic + Chords", 'Z' as i32), vec![48]);
    assert_eq!(notes_of("Minor Melodic + Chords", 'B' as i32), vec![55]);
    // Minor Melodic Chordmap: voice-led triads from the scale's 7th (B4 = 59)
    assert_eq!(notes_of("Minor Melodic Chordmap", 'Q' as i32), vec![60, 63, 67]);
    assert_eq!(notes_of("Minor Melodic Chordmap", 'W' as i32), vec![62, 65, 69]);
    assert_eq!(notes_of("Minor Melodic Chordmap", 'E' as i32), vec![59, 63, 67]);
    assert_eq!(notes_of("Minor Melodic Chordmap", '1' as i32), vec![63, 67, 72]);
    assert_eq!(notes_of("Minor Melodic Chordmap", 'A' as i32), vec![55, 60, 63]);
    assert_eq!(notes_of("Minor Melodic Chordmap", 'Z' as i32), vec![36]);
    // the root note moves them as FL's own layouts
    let l = layout_index("Minor Melodic + Chords");
    assert_eq!(typing_piano_key('1' as i32, 4, 9, l).notes, vec![69, 72, 76]);
    // only seven-note scales get them, and FL's own chord layouts are not doubled
    let lynx_count = (0..layout_count()).filter(|&i| layout_source(i) == Source::Lynx).count();
    assert!(lynx_count > 10);
    assert_eq!(layout_name(layout_index("Major Pentatonic + Chords")), "Layout Piano");
    assert_eq!(layout_name(layout_index("Layout Piano + Chords")), "Layout Piano");
    assert_eq!(lynx_count, 22); // 11 scales x (+ Chords, Chordmap)
    assert_eq!(layout_source(layout_index("Major Chordmap")), Source::Fl);
}

#[test]
fn user_scr_files() {
    // Issues190qo issues190qo_typing_user_scr_files
    let mut keys: [TypingKey; 47] = std::array::from_fn(|_| TypingKey::default());
    assert!(!parse_scr("FREE\nFREE\n", &mut keys));
    // line 1 = '1', 2 = '2', 3 = '3'; line 15 = 'Q' (after =, Backspace, Tab)
    let mut text = String::from("C5\r\nD#5,G5,A#5\r\nLOCK\r\n61\r\nbad\r\n");
    for _ in 5..14 {
        text += "FREE\n";
    }
    text += "db4\n";
    assert!(parse_scr(&text, &mut keys));
    let order = b"1234567890-=QWERTYUIOP[]ASDFGHJKL;'`\\ZXCVBNM,./";
    let at = |c: u8| &keys[order.iter().position(|&k| k == c).unwrap()];
    assert!(at(b'1').taken && at(b'1').notes == vec![60]);
    assert_eq!(at(b'2').notes, vec![63, 67, 70]);
    assert!(at(b'3').taken && at(b'3').notes.is_empty()); // LOCK
    assert_eq!(at(b'4').notes, vec![61]);
    assert!(!at(b'5').taken); // (unreadable: FREE)
    assert_eq!(at(b'Q').notes, vec![49]);
    assert!(!at(b'Z').taken); // (missing: FREE)

    let before = layout_count();
    set_user_layouts(vec![
        UserLayout { name: "My minor melodic".into(), folder: String::new(), text: text.clone() },
        UserLayout { name: "Major".into(), folder: String::new(), text: "C5\n".into() },
        UserLayout { name: "Deep".into(), folder: "Packs/A".into(), text: "C4\n".into() },
        UserLayout { name: "Empty".into(), folder: String::new(), text: "\n".into() },
    ]);
    assert_eq!(layout_count(), before + 2); // ("Major" is FL's own; "Empty" has no key)
    let mine = layout_index("My minor melodic");
    assert_eq!(layout_source(mine), Source::User);
    assert_eq!(typing_piano_key('2' as i32, 4, 2, mine).notes, vec![65, 69, 72]); // (root D: up a tone)
    assert_eq!(layout_folder(layout_index("Deep")), "Packs/A");
    set_user_layouts(vec![]);
    assert_eq!(layout_count(), before);
    assert_eq!(layout_index("My minor melodic"), piano_layout());
}

const US_KEYS: &[u8] = b"1234567890-=QWERTYUIOP[]ASDFGHJKL;'`\\ZXCVBNM,./";

fn qwertz() -> Vec<i32> {
    vec![
        '1' as i32, '2' as i32, '3' as i32, '4' as i32, '5' as i32, '6' as i32, '7' as i32, '8' as i32, '9' as i32, '0' as i32, 0xdf, 0xb4,
        'Q' as i32, 'W' as i32, 'E' as i32, 'R' as i32, 'T' as i32, 'Z' as i32, 'U' as i32, 'I' as i32, 'O' as i32, 'P' as i32, 0xfc, '+' as i32,
        'A' as i32, 'S' as i32, 'D' as i32, 'F' as i32, 'G' as i32, 'H' as i32, 'J' as i32, 'K' as i32, 'L' as i32, 0xf6, 0xe4, '^' as i32, '#' as i32,
        'Y' as i32, 'X' as i32, 'C' as i32, 'V' as i32, 'B' as i32, 'N' as i32, 'M' as i32, ',' as i32, '.' as i32, '-' as i32,
    ]
}

fn azerty() -> Vec<i32> {
    vec![
        '&' as i32, 0xe9, '"' as i32, '\'' as i32, '(' as i32, '-' as i32, 0xe8, '_' as i32, 0xe7, 0xe0, ')' as i32, '=' as i32,
        'A' as i32, 'Z' as i32, 'E' as i32, 'R' as i32, 'T' as i32, 'Y' as i32, 'U' as i32, 'I' as i32, 'O' as i32, 'P' as i32, '^' as i32, '$' as i32,
        'Q' as i32, 'S' as i32, 'D' as i32, 'F' as i32, 'G' as i32, 'H' as i32, 'J' as i32, 'K' as i32, 'L' as i32, 'M' as i32, 0xf9, 0xb2, '*' as i32,
        'W' as i32, 'X' as i32, 'C' as i32, 'V' as i32, 'B' as i32, 'N' as i32, ',' as i32, ';' as i32, ':' as i32, '!' as i32,
    ]
}

fn dvorak() -> Vec<i32> {
    vec![
        '1' as i32, '2' as i32, '3' as i32, '4' as i32, '5' as i32, '6' as i32, '7' as i32, '8' as i32, '9' as i32, '0' as i32, '[' as i32, ']' as i32,
        '\'' as i32, ',' as i32, '.' as i32, 'P' as i32, 'Y' as i32, 'F' as i32, 'G' as i32, 'C' as i32, 'R' as i32, 'L' as i32, '/' as i32, '=' as i32,
        'A' as i32, 'O' as i32, 'E' as i32, 'U' as i32, 'I' as i32, 'D' as i32, 'H' as i32, 'T' as i32, 'N' as i32, 'S' as i32, '-' as i32, '`' as i32, '\\' as i32, ';' as i32,
        'Q' as i32, 'J' as i32, 'K' as i32, 'X' as i32, 'B' as i32, 'M' as i32, 'W' as i32, 'V' as i32, 'Z' as i32,
    ]
}

fn lookup_of(layout: &[i32]) -> impl Fn(i32) -> i32 + '_ {
    move |key_code: i32| {
        let fold = |c: i32| if c >= 'a' as i32 && c <= 'z' as i32 { c - 'a' as i32 + 'A' as i32 } else { c };
        for (i, &k) in layout.iter().enumerate() {
            if fold(k) == fold(key_code) {
                return scan_code_of_us_key(US_KEYS[i] as i32);
            }
        }
        0
    }
}

#[test]
fn scan_codes_are_the_us_keyboard() {
    // TypingPlace190bm typingplace190bm_scan_codes_are_the_us_keyboard
    assert_eq!(us_key_of_scan_code(0x02), '1' as i32);
    assert_eq!(us_key_of_scan_code(0x0D), '=' as i32);
    assert_eq!(us_key_of_scan_code(0x10), 'Q' as i32);
    assert_eq!(us_key_of_scan_code(0x1B), ']' as i32);
    assert_eq!(us_key_of_scan_code(0x1E), 'A' as i32);
    assert_eq!(us_key_of_scan_code(0x28), '\'' as i32);
    assert_eq!(us_key_of_scan_code(0x29), '`' as i32);
    assert_eq!(us_key_of_scan_code(0x2B), '\\' as i32);
    assert_eq!(us_key_of_scan_code(0x2C), 'Z' as i32);
    assert_eq!(us_key_of_scan_code(0x15), 'Y' as i32);
    assert_eq!(us_key_of_scan_code(0x35), '/' as i32);
    for scan in [0, 1, 0x0E, 0x0F, 0x1C, 0x1D, 0x2A, 0x36, 0x39, 0x56, -3, 400] {
        assert_eq!(us_key_of_scan_code(scan), 0, "{scan:#x}");
    }
    let mut seen = std::collections::HashSet::new();
    for &k in US_KEYS {
        let scan = scan_code_of_us_key(k as i32);
        assert!((0x02..=0x35).contains(&scan) && us_key_of_scan_code(scan) == k as i32);
        seen.insert(scan);
    }
    assert_eq!(seen.len(), 47);
    assert_eq!(scan_code_of_us_key('z' as i32), 0x2C);
    assert_eq!(scan_code_of_us_key(0), 0);
    assert_eq!(scan_code_of_us_key(' ' as i32), 0);
}

#[test]
fn every_layout_plays_as_the_us_keyboard() {
    // TypingPlace190bm typingplace190bm_every_layout_plays_as_the_us_keyboard
    let layouts: [Vec<i32>; 4] = [US_KEYS.iter().map(|&k| k as i32).collect(), qwertz(), azerty(), dvorak()];
    for layout in &layouts {
        assert_eq!(layout.len(), 47);
        let lookup = lookup_of(layout);
        for (i, &key_code) in layout.iter().enumerate() {
            let place = physical_key(key_code, Some(&lookup));
            assert_eq!(place, US_KEYS[i] as i32);
            for l in 0..layout_count() {
                let got = typing_piano_key(letter_of_key_code(place), 4, 0, l);
                let want = typing_piano_key(US_KEYS[i] as i32, 4, 0, l);
                assert_eq!(got, want, "place {i} layout {}", layout_name(l));
            }
        }
    }
}

#[test]
fn german_keyboard_z_row_starts_left_of_x() {
    // TypingPlace190bm typingplace190bm_german_keyboard_z_row_starts_left_of_x
    let piano = piano_layout();
    let play = |key_code: i32, lookup: &dyn Fn(i32) -> i32| {
        typing_piano_key(letter_of_key_code(physical_key(key_code, Some(lookup))), 4, 0, piano)
    };
    let qwertz_layout = qwertz();
    let german = lookup_of(&qwertz_layout);
    assert_eq!(play('Y' as i32, &german).notes, vec![48]);
    assert_eq!(play('Z' as i32, &german).notes, vec![69]);
    assert_eq!(play('y' as i32, &german).notes, vec![48]); // (Linux hands the lower-case character)
    assert_eq!(typing_piano_note('Y' as i32, 4, 0), 69);
    assert_eq!(typing_piano_note('Z' as i32, 4, 0), 48);
    let azerty_layout = azerty();
    let french = lookup_of(&azerty_layout);
    assert_eq!(play('A' as i32, &french).notes, vec![60]);
    assert_eq!(play('W' as i32, &french).notes, vec![48]);
    assert_eq!(play(0xe9, &french).notes, vec![61]);
    assert_eq!(play(',' as i32, &french).notes, typing_piano_key('M' as i32, 4, 0, piano).notes);
    let dvorak_layout = dvorak();
    assert_eq!(play(';' as i32, &lookup_of(&dvorak_layout)).notes, vec![48]);

    // a key whose place the OS can't tell stays by character; so does everything without a lookup
    assert_eq!(physical_key('Z' as i32, Some(&|_| 0)), 'Z' as i32);
    assert_eq!(physical_key('Z' as i32, None), 'Z' as i32);
    // a key at a place outside the block (the ISO key left of Z, scan 0x56) is no typing key
    assert_eq!(physical_key('Z' as i32, Some(&|_| 0x56)), 0);
    assert!(!play('<' as i32, &|_| 0x56).taken);
}
