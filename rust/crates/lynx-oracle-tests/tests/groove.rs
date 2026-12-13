//! Translation of `tests/Groove190fmTests.inc`, `groove190fm_classic_swing_grooves_follow_the_published_steps`.
//! The other C++ cases in that file need the scheduler, the ALS importer or the clip grid; only the pure
//! Groove helpers are translated here.

use lynx_core::song::groove::{
    add, apply, classic_swing_steps, commit_playlist_clip, extract_from_clip, factory_bank, set_playlist_clip_groove,
};
use lynx_core::song::project::GrooveBase;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::{Clip, ClipKind, Note, Song};

fn bar() -> i64 {
    4 * lynx_core::song::meter::PPQ as i64
}

// One channel, pattern 0 = four 16ths from tick 0 (keys 60…63, velocity 0.8) in a one-bar pattern;
// two Playlist clips of it: bar 1 (track 0) and bar 3 (track 1).
fn song() -> Song {
    let mut s = Song::default();
    s.bpm = 120.0;
    s.channels.resize(1, Default::default());
    s.playlist_tracks.resize(3, Default::default());
    let mut p = Pattern::default();
    p.name = "Hats".into();
    for i in 0..4 {
        p.notes.push(Note { key: 60 + i, start: i as i64 * 240, length: 100, velocity: 0.8, ..Default::default() });
    }
    p.length_ticks = bar();
    s.patterns.push(p);
    for (track, at) in [(0, 0), (1, 2 * bar())] {
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track, start: at, length: bar(), ..Default::default() });
    }
    s
}

// Every off-beat 16th `late` ticks late and at `soft` of the loudest.
fn offbeat(late: i64, soft: f32) -> lynx_core::song::project::Groove {
    use lynx_core::song::project::{Groove, GroovePoint};
    let mut g = Groove { name: "Off-beat".into(), base: GrooveBase::Sixteenth, length: bar(), ..Default::default() };
    for i in 0..16 {
        g.points.push(GroovePoint { tick: i * 240 + if i % 2 == 1 { late } else { 0 }, velocity: if i % 2 == 1 { soft } else { 1.0 } });
    }
    g
}

#[test]
fn groove190fm_classic_swing_grooves_follow_the_published_steps() {
    let steps = classic_swing_steps();
    assert_eq!(steps, &[50, 54, 58, 62, 63, 66, 67, 71, 75]);
    let bank = factory_bank();
    let classic: Vec<_> = bank.iter().filter(|e| e.folder == "Classic swing").collect();
    assert_eq!(classic.len(), 3 * steps.len());
    for e in &classic {
        let g = &e.groove;
        assert!(g.name.len() > 2 && g.name.ends_with(" %"), "{}", g.name);
        assert_eq!((g.quantize, g.timing, g.velocity, g.random), (1.0, 1.0, 0.0, 0.0));
        // LYNX's own names: no machine or maker in them
        for mark in ["MPC", "SP", "Akai", "E-mu", "Emu", "Linn", "Roland", "TR-", "Logic", "Notator"] {
            assert!(!g.name.contains(mark), "{} contains {mark}", g.name);
        }
    }
    let named = |n: &str| classic.iter().find(|e| e.groove.name == n).map(|e| &e.groove);
    // the second 16th of every pair `percent` % through the pair (480 ticks): 58 % -> 278, 71 % -> 341;
    // notes are put on the grid first, so a late or early hit lands on the swung place too
    let s58 = named("Swing 16ths 58 %").expect("Swing 16ths 58 %");
    let s71 = named("Swing 16ths 71 %").expect("Swing 16ths 71 %");
    let s50 = named("Swing 8ths 50 %").expect("Swing 8ths 50 %");
    let s54 = named("Swing 8ths 54 %").expect("Swing 8ths 54 %");
    let s75 = named("Swing 32nds 75 %").expect("Swing 32nds 75 %");
    assert_eq!(apply(s58, 1.0, 240, 0.8, 0).start, 278);
    assert_eq!(apply(s58, 1.0, 250, 0.8, 0).start, 278); // (quantised first)
    assert_eq!(apply(s58, 1.0, 480, 0.8, 0).start, 480);
    assert_eq!(apply(s71, 1.0, 720, 0.8, 0).start, 480 + 341);
    assert_eq!(apply(s50, 1.0, 500, 0.8, 0).start, 480); // 50 %: the plain grid
    assert_eq!(apply(s54, 1.0, 480, 0.8, 0).start, 518); // 960 x 0.54
    assert_eq!(apply(s75, 1.0, 120, 0.8, 0).start, 180); // 240 x 0.75
    assert_eq!(s58.base, GrooveBase::Sixteenth);
    assert_eq!(s54.base, GrooveBase::Eighth);
    assert_eq!(s75.base, GrooveBase::ThirtySecond);
}

#[test]
fn groove190fm_commit_and_extract_on_playlist_clips() {
    // The C++ case also compares what the scheduler hears before and after the commit; that part is
    // skipped here (the scheduler is another module). The written pattern and the extraction are checked.
    let mut s = song();
    let mut g = offbeat(60, 0.5);
    g.velocity = 1.0;
    let id = add(&mut s.grooves, g);
    assert!(!commit_playlist_clip(&mut s, 0)); // no groove yet
    assert!(set_playlist_clip_groove(&mut s, &[0], id));
    let patterns = s.patterns.len();
    assert!(commit_playlist_clip(&mut s, 0));
    // the pattern is shared with the second clip: the first got its own copy, the second plays as before
    assert_eq!(s.patterns.len(), patterns + 1);
    assert_eq!(s.playlist[0].pattern, patterns as i32);
    assert_eq!(s.playlist[1].pattern, 0);
    assert_eq!(s.playlist[0].groove, 0);
    for n in s.patterns[patterns].notes.as_slice() {
        let odd = n.key % 2 == 1;
        assert_eq!(n.start, (n.key - 60) as i64 * 240 + if odd { 60 } else { 0 }, "key {}", n.key);
        assert!((n.velocity - if odd { 0.4 } else { 0.8 }).abs() < 1.0e-6);
    }
    // a pattern only this clip plays is written in place
    assert!(set_playlist_clip_groove(&mut s, &[0], id));
    assert!(commit_playlist_clip(&mut s, 0));
    assert_eq!(s.patterns.len(), patterns + 1);
    assert!(!commit_playlist_clip(&mut s, 9));

    // Extract from what the clip plays: from its offset on, over its length
    let mut t = song();
    t.patterns[0].notes.edit()[1].start = 300; // the second 16th 60 late
    t.playlist.edit()[1].offset = 240; // the second clip starts at the second 16th
    t.playlist.edit()[1].length = bar() - 240;
    let whole = extract_from_clip(&t, &t.playlist[0].clone(), GrooveBase::Sixteenth, "Mine");
    assert_eq!(whole.name, "Mine");
    assert_eq!(whole.points.len(), 4);
    assert_eq!(whole.length, bar());
    assert_eq!(apply(&whole, 1.0, 240, 0.8, 0).start, 300);
    let cut = extract_from_clip(&t, &t.playlist[1].clone(), GrooveBase::Sixteenth, "Cut");
    assert_eq!(cut.points.len(), 3);
    assert!(!cut.points.is_empty());
    assert_eq!(cut.points[0].tick, 60); // (the note at 300 is 60 into the clip)
    let audio = Clip { kind: ClipKind::Audio, ..Default::default() };
    assert!(extract_from_clip(&t, &audio, GrooveBase::Sixteenth, "x").points.is_empty());
}
