//! Ported from `tests/Notes358_190tjTests.inc` (the `core/ItemNotes.h` checks; the window, the
//! .lynx round trip and the copy for 0.1.32 stay in C++).

use std::collections::{HashMap, HashSet};

use lynx_core::song::{Clip, ClipKind, Marker, Song};

mod common;
use common::Lcg;
use lynx_core_h::item_notes::{
    any_item_note, carry, clip_note, compact, get, kind_from_id, kind_id, marker_at, set,
    set_clip_note, uses, valid, Kind, Target,
};

fn notes_song() -> Song {
    let mut song = Song::default();
    let bar = song.meter().bar();
    song.playlist_tracks.resize(4, Default::default());
    song.playlist_tracks[1].name = "Bass".to_string();
    song.mixer.resize(4, Default::default());
    for i in 0..3 {
        let mut c = Clip::default();
        c.kind = ClipKind::Pattern;
        c.pattern = 0;
        c.track = i;
        c.start = i as i64 * bar;
        c.length = bar;
        song.playlist.push(c);
    }
    let verse = Marker { tick: 0, name: "Verse".to_string(), ..Marker::default() };
    song.add_marker(verse);
    let sig = Marker { tick: 2 * bar, numerator: 3, denominator: 4, ..Marker::default() };
    song.add_marker(sig);
    let chorus = Marker { tick: 4 * bar, name: "Chorus".to_string(), ..Marker::default() };
    song.add_marker(chorus);
    song
}

#[test]
fn get_and_set_every_kind() {
    let mut song = notes_song();
    set(&mut song, Target::new(Kind::Project, 0), "Mix at -14 LUFS");
    set(&mut song, Target::new(Kind::Track, 1), "Keep the sub mono");
    set(&mut song, Target::new(Kind::Insert, 2), "Sidechain from the kick");
    set(&mut song, Target::new(Kind::Marker, 0), "Verse: half the drums");
    set(&mut song, Target::new(Kind::Clip, 2), "Try a fill here");
    assert_eq!(song.info.comments, "Mix at -14 LUFS"); // (the project notes ARE FL's Comments)
    assert_eq!(get(&song, Target::new(Kind::Project, 0)), "Mix at -14 LUFS");
    assert_eq!(song.playlist_tracks[1].notes, "Keep the sub mono");
    assert_eq!(song.mixer[2].notes, "Sidechain from the kick");
    assert_eq!(song.markers_ref()[0].notes, "Verse: half the drums");
    assert_eq!(clip_note(&song, &song.playlist[2]), "Try a fill here");
    assert_eq!(get(&song, Target::new(Kind::Clip, 2)), "Try a fill here");
    assert!(get(&song, Target::new(Kind::Clip, 1)).is_empty());
    assert!(any_item_note(&song));
    // nothing for an item that is not there (and nothing written)
    set(&mut song, Target::new(Kind::Track, 900), "x");
    set(&mut song, Target::new(Kind::Clip, -1), "x");
    assert!(get(&song, Target::new(Kind::Insert, 9999)).is_empty());
    assert!(!valid(&song, Target::new(Kind::Marker, 1))); // (a time signature change is not a marker here)
    assert_eq!(kind_from_id(kind_id(Kind::Insert)), Kind::Insert);
    assert_eq!(kind_from_id("nonsense"), Kind::Project);
    assert!(!any_item_note(&Song::default()));
}

#[test]
fn marker_at_the_playhead() {
    let song = notes_song();
    let bar = song.meter().bar();
    assert_eq!(marker_at(&song, 0), 0);
    assert_eq!(marker_at(&song, 3 * bar), 0); // (bar 3 is the 3/4 change: still the Verse)
    assert_eq!(marker_at(&song, 4 * bar), 2);
    assert_eq!(marker_at(&song, 400 * bar), 2);
    assert_eq!(marker_at(&Song::default(), 100), -1);
}

#[test]
fn clip_copies_share_until_edited() {
    let mut song = notes_song();
    set_clip_note(&mut song, 0, "Original");
    let mut copy = song.playlist[0].clone();
    copy.start += 8 * song.meter().bar();
    song.playlist.push(copy);
    let c = song.playlist.len() - 1;
    assert_eq!(uses(&song, song.playlist[0].note), 2);
    assert_eq!(clip_note(&song, &song.playlist[c]), "Original");
    set_clip_note(&mut song, c as i32, "The copy's own");
    assert_eq!(clip_note(&song, &song.playlist[0]), "Original");
    assert_eq!(clip_note(&song, &song.playlist[c]), "The copy's own");
    assert_ne!(song.playlist[0].note, song.playlist[c].note);
    // an edit of a note only one clip uses changes it in place
    let entries = song.clip_notes.len();
    set_clip_note(&mut song, 0, "Original, edited");
    assert_eq!(song.clip_notes.len(), entries);
    assert_eq!(clip_note(&song, &song.playlist[0]), "Original, edited");
    set_clip_note(&mut song, 0, "");
    assert_eq!(song.playlist[0].note, 0);
    compact(&mut song);
    assert_eq!(song.clip_notes.len(), 1);
    assert_eq!(clip_note(&song, &song.playlist[c]), "The copy's own");
    assert!(clip_note(&song, &song.playlist[1]).is_empty());
}

#[test]
fn cross_project_paste_carries_clip_notes() {
    let mut from = notes_song();
    set_clip_note(&mut from, 1, "Carried along");
    let mut to = Song::default();
    to.clip_notes.push("Already here".to_string());
    let mut map: HashMap<u16, u16> = HashMap::new();
    let a = carry(&from, &mut to, from.playlist[1].note, &mut map);
    let b = carry(&from, &mut to, from.playlist[1].note, &mut map);
    assert!(a == 2 && b == 2 && to.clip_notes.len() == 2 && to.clip_notes[1] == "Carried along");
    assert_eq!(carry(&from, &mut to, 0, &mut map), 0);
    assert_eq!(carry(&from, &mut to, 77, &mut map), 0);
}
