//! Round 190o: Live 12's MIDI Transformations. Port of the MidiTools parts of
//! `tests/MidiTools190oTests.inc`, including the LiveScales / project-key mapping of
//! `mt190o_live_scales_and_the_project_key_in_als` (its .als XML round trip needs
//! ScaleInformation support in `lynx-formats`' ALS writer/reader, which does not exist yet).
//!
//! The Span, Strum, Recombine, Arpeggiate, Connect, Chop and Quantize checks of the same file
//! are covered with Live's exact notes by `midi_tools_190aa.rs`; this file keeps the tests
//! that only exist here: Ornament and the Pattern helpers.

mod common;

use common::{GRID, input, note, same};
use lynx_core::song::pattern::Pattern;
use lynx_core_h::live_scales::{index_for, key_for, scales};
use lynx_core_h::midi_tools::{
    chop, notes_at, ornament, replace_notes, span, OrnamentOptions, SpanOptions,
};

#[test]
fn ornament_flam_and_grace_notes_as_live() {
    let flam = OrnamentOptions::default(); // Live's defaults: Flam -20 %, 50 %
    // clip 03: a flam 0.05 beats before each note at half its velocity; Live also writes flams at -0.05 for the chord
    // at 0, which a LYNX pattern can't hold
    let before = ornament(input(), &flam, GRID);
    assert!(same(
        &before,
        &[
            (0.0, 60, 1.0, 100.0), (0.0, 64, 1.0, 100.0), (0.0, 67, 1.0, 100.0), (0.95, 62, 0.05, 40.0), (1.0, 62, 0.5, 80.0),
            (1.95, 65, 0.05, 45.0), (2.0, 65, 0.5, 90.0), (2.45, 69, 0.05, 35.0), (2.5, 69, 0.25, 70.0), (2.95, 72, 0.05, 55.0),
            (3.0, 72, 1.0, 110.0)
        ]
    ));
    assert!((before[3].release * 127.0 - 32.0).abs() < 0.01); // Live: OffVelocity 32

    // clip 06 (after Legato): Flam +20 % takes the note's start, the note keeps its end
    let mut flam = flam;
    flam.flam_position = 0.2;
    let legato = span(input(), &SpanOptions { mode: SpanOptions::MODE_LEGATO, ..Default::default() }, GRID);
    assert!(same(
        &ornament(legato, &flam, GRID),
        &[
            (0.0, 60, 0.05, 50.0), (0.0, 64, 0.05, 50.0), (0.0, 67, 0.05, 50.0), (0.05, 60, 0.95, 100.0), (0.05, 64, 0.95, 100.0),
            (0.05, 67, 0.95, 100.0), (1.0, 62, 0.05, 40.0), (1.05, 62, 0.95, 80.0), (2.0, 65, 0.05, 45.0), (2.05, 65, 0.45, 90.0),
            (2.5, 69, 0.05, 35.0), (2.55, 69, 0.45, 70.0), (3.0, 72, 0.05, 55.0), (3.05, 72, 0.95, 110.0)
        ]
    ));

    // clip 09: Grace notes, High, 3, -20 %, 50 %: three equal notes in the 0.05 beats before the note: above, same, above
    let mut grace = OrnamentOptions::default();
    grace.flam = false;
    grace.grace = true;
    grace.grace_pitch = OrnamentOptions::HIGH;
    let two = vec![note(1.0, 62, 0.5, 25), note(3.0, 72, 1.0, 127)];
    let third = 0.05 / 3.0;
    assert!(same(
        &ornament(two, &grace, GRID),
        &[
            (0.95, 63, third, 12.5), (0.95 + third, 62, third, 12.5), (0.95 + 2.0 * third, 63, third, 12.5), (1.0, 62, 0.5, 25.0),
            (2.95, 73, third, 63.5), (2.95 + third, 72, third, 63.5), (2.95 + 2.0 * third, 73, third, 63.5), (3.0, 72, 1.0, 127.0)
        ]
    ));
    // [MAN] with a scale the step is a scale degree: C major, a grace note above E is F, above F is G
    grace.scale = 1; // C major in note_tools::SCALES
    assert_eq!(ornament(vec![note(1.0, 65, 0.5, 80)], &grace, GRID)[0].key, 67);
    // a velocity never falls under 1
    assert!(same(
        &ornament(vec![note(2.0, 65, 0.5, 1)], &OrnamentOptions::default(), GRID),
        &[(1.95, 65, 0.05, 1.0), (2.0, 65, 0.5, 1.0)]
    ));
}

#[test]
fn replace_notes_in_a_pattern() {
    let mut p = Pattern::default();
    for n in input() {
        p.notes.push(n);
    }
    p.notes.push(note(3.5, 40, 0.25, 90)); // not selected
    p.sort_notes();
    let mut selection: Vec<i32> = Vec::new();
    for i in 0..p.notes.size() {
        if p.notes.as_slice()[i].key != 40 {
            selection.push(i as i32);
        }
    }
    let picked = notes_at(&p, &selection);
    assert_eq!(picked.len(), 7);
    let now = replace_notes(&mut p, &selection, &chop(picked, &Default::default()));
    assert!(p.notes.size() == 29 && now.len() == 28);
    assert!(now.iter().all(|&i| p.notes.as_slice()[i as usize].key != 40));
    assert!(p.notes.as_slice().windows(2).all(|w| w[0].start <= w[1].start));
}

#[test]
fn live_scales_and_the_project_key() {
    // [LIVE 12.4 save] C Bhairav = Root 0, Name 22; the chooser's order around it (the list itself is
    // also checked in live_scales.rs's unit test)
    let list = scales();
    assert_eq!(list[22].name, "Bhairav");

    // every Live scale FL's list also has maps to a project key with the same degrees, and back
    let mut both = 0;
    for (i, s) in list.iter().enumerate() {
        if let Some(key) = key_for(9, i as i32) {
            both += 1;
            assert_eq!(key.root, 9);
            assert_eq!(lynx_core_h::live_scales::intervals(&key), s.intervals);
            assert_eq!(index_for(&key), i as i32);
        }
    }
    assert!(both >= 20); // FL's list has most of Live's scales
    assert!(key_for(0, 0).is_some() && key_for(0, 1).is_some());
    assert!(key_for(0, 99).is_none() && key_for(0, -1).is_none());
    assert_eq!(index_for(&lynx_core_h::live_scales::Key { root: 0, fl_scale: -2 }), -1);

    // D Bhairav (Root 2, Name 22 in a Live 12 set): the key the .als round trip carries.
    // FL index 15 ("Other Arabic") is Bhairav's degrees — proving the vendored table row for row
    // is the python diff in PORTING.md; these indices pin the rows the mapping lands on.
    let bhairav = key_for(2, 22).expect("FL's list has Bhairav's degrees");
    assert_eq!(bhairav, lynx_core_h::live_scales::Key { root: 2, fl_scale: 15 });
    assert_eq!(index_for(&bhairav), 22);
    assert_eq!(key_for(0, 0).unwrap().fl_scale, 0); // Major (Ionian)
    assert_eq!(key_for(0, 1).unwrap().fl_scale, 10); // Minor Natural (Aeolian)
}

#[test]
fn mt190o_span_strum_recombine_arp_connect_extras() {
    use lynx_core_h::midi_tools::{
        arpeggiate, arpeggiate_style_name, connect, recombine, strum, strum_curve,
        ArpeggiateOptions, ConnectOptions, RecombineOptions,
        StrumOptions, PPQ,
    };

    // Span offset + min-1-tick clamp
    let longer = SpanOptions { mode: SpanOptions::MODE_TENUTO, offset: 0.5, ..Default::default() };
    assert_eq!(span(input(), &longer, GRID)[3].length, PPQ / 2 + GRID / 2);
    let shorter = SpanOptions { mode: SpanOptions::MODE_STACCATO, offset: -1.0, ..Default::default() };
    assert_eq!(span(input(), &shorter, GRID)[0].length, 1);

    // Strum curve & 5-note / single-note checks
    let share = |beats: f64| beats / 0.249999;
    assert!((strum_curve(0.25, 0.5) - share(0.154383)).abs() < 5e-6);
    assert!((strum_curve(0.5, 0.5) - share(0.207359)).abs() < 5e-6);
    assert!((strum_curve(0.75, 0.5) - share(0.234163)).abs() < 5e-6);
    assert!((strum_curve(0.5, 0.25) - share(0.170417)).abs() < 5e-6);
    assert!((strum_curve(0.5, 1.0) - share(0.247805)).abs() < 5e-6);
    assert!((strum_curve(1.0 / 6.0, -0.5) - share(0.0097028)).abs() < 5e-6);
    assert!((strum_curve(5.0 / 6.0, -0.5) - share(0.126719)).abs() < 5e-6);
    assert_eq!(strum_curve(0.3, 0.0), 0.3);
    assert!(same(
        &strum(vec![note(1.0, 62, 0.5, 80)], &StrumOptions { low: 1.0, high: 1.0, tension: 0.5 }, GRID),
        &[(1.0, 62, 0.5, 80.0)]
    ));

    // Recombine: rotate 5 = once round; mirror velocity & pitch; deterministic shuffle
    let mut o = RecombineOptions { rotate: 5, ..Default::default() };
    assert!(same(
        &recombine(input(), &o, GRID),
        &[
            (0.0, 60, 1.0, 100.0), (0.0, 64, 1.0, 100.0), (0.0, 67, 1.0, 100.0),
            (1.0, 62, 0.5, 80.0), (2.0, 65, 0.5, 90.0), (2.5, 69, 0.25, 70.0), (3.0, 72, 1.0, 110.0),
        ]
    ));
    o = RecombineOptions { mirror: true, dimension: RecombineOptions::VELOCITY, ..Default::default() };
    let mirrored = recombine(input(), &o, GRID);
    assert!((mirrored[0].velocity * 127.0 - 110.0).abs() < 0.01 && (mirrored[6].velocity * 127.0 - 100.0).abs() < 0.01);
    o.dimension = RecombineOptions::PITCH;
    let pitches = recombine(input(), &o, GRID);
    assert_eq!((pitches[0].key, pitches[1].key, pitches[2].key, pitches[3].key, pitches[6].key), (65, 69, 72, 62, 60));
    o = RecombineOptions { shuffle: true, ..Default::default() };
    let a = recombine(input(), &o, GRID);
    let b = recombine(input(), &o, GRID);
    assert_eq!(a, b);
    let mut starts: Vec<i64> = a.iter().map(|n| n.start).collect();
    starts.sort();
    starts.dedup();
    assert_eq!(starts, vec![0, 960, 1920, 2400, 2880]);

    // Arpeggiate: all styles have names, gate > 100% and key > 127 clamping
    for style in 0..ArpeggiateOptions::STYLE_COUNT {
        assert!(!arpeggiate_style_name(style).is_empty());
    }
    let longer_arp = ArpeggiateOptions { gate: 1.5, distance: 60, ..Default::default() };
    let arp_out = arpeggiate(vec![note(0.0, 72, 1.0, 100)], &longer_arp);
    assert_eq!(arp_out.len(), 3);
    assert_eq!(arp_out[0].length, PPQ * 3 / 16);

    // Connect: tie = 1.0, density = 0.0
    let tied = ConnectOptions { tie: 1.0, ..Default::default() };
    let t = connect(input(), &tied, GRID);
    assert_eq!(t.len(), 9);
    assert_eq!((t[4].start, t[4].length), (PPQ * 3 / 2, PPQ / 2));
    let none = ConnectOptions { density: 0.0, ..Default::default() };
    assert_eq!(connect(input(), &none, GRID).len(), 7);
}
