//! Translation of two cases of `tests/TrackClips190neTests.inc`:
//! `trackclips190ne_switch_default_per_layout` and `trackclips190ne_new_clip_and_the_pattern_selector`,
//! against the public TrackClips / TrackModes / RackOps API.
//! Skipped: the cases that need the engine, ProjectFile or the ALS/FLP exporters.

use lynx_core::cowvector::CowVector;
use lynx_core::layoutstyle::{self, Style};
use lynx_core::song::pattern::Pattern;
use lynx_core::song::playlistops::trackmodes;
use lynx_core::song::rackops::{find_next_empty_pattern, goto_first_empty_pattern, step_creates_pattern, step_pattern};
use lynx_core::song::trackclips;
use lynx_core::song::{ChannelDef, Note, Song};

fn note_of(channel: i32, key: i32, start: i64) -> Note {
    Note { channel, key, start, length: lynx_core::song::meter::PPQ as i64 / 2, ..Default::default() }
}

// Patterns 0 ("Drums", ordinary) and 1 ("Chords", ordinary); channel 0 "Lead" on instrument track 1 with
// its clips owning their notes; no clip yet
fn song() -> Song {
    let mut s = Song::default();
    s.mixer = CowVector::from_vec(Song::default_mixer(8));
    s.patterns.resize(2, Pattern::default());
    s.patterns[0].name = "Drums".into();
    s.patterns[1].name = "Chords".into();
    s.channels.push(ChannelDef { name: "Lead".into(), colour: 0xFFE5383B, ..Default::default() });
    trackmodes::make_instrument_track(&mut s, 1, 0);
    trackclips::set_own_clips(&mut s, 1, true);
    s
}

#[test]
fn trackclips190ne_switch_default_per_layout() {
    let before = layoutstyle::current();
    let mut s = Song::default();
    s.mixer = CowVector::from_vec(Song::default_mixer(8));
    for c in 0..4 {
        s.channels.push(ChannelDef { name: format!("Synth {}", c + 1), ..Default::default() });
    }
    layoutstyle::set_current(Style::Pattern);
    assert!(trackmodes::make_instrument_track(&mut s, 0, 0));
    assert!(!s.playlist_tracks[0].own_clips && !trackclips::owns(&s, 0));
    layoutstyle::set_current(Style::ClipLaunch);
    assert!(trackmodes::make_instrument_track(&mut s, 1, 1));
    assert!(s.playlist_tracks[1].own_clips && trackclips::owns(&s, 1));
    layoutstyle::set_current(Style::Simple);
    assert!(trackmodes::make_instrument_track(&mut s, 2, 2));
    assert!(trackclips::owns(&s, 2));
    // another channel on an instrument track: the track keeps its switch (Pattern layout or not)
    layoutstyle::set_current(Style::Pattern);
    assert!(trackmodes::make_instrument_track(&mut s, 2, 3));
    assert!(trackclips::owns(&s, 2));
    // only an instrument track owns clips: unassigned, the switch means nothing
    trackmodes::unassign(&mut s, 2);
    assert!(!trackclips::owns(&s, 2));
    layoutstyle::set_current(before);
}

#[test]
fn trackclips190ne_new_clip_and_the_pattern_selector() {
    let mut s = song();
    let bar = s.bar_ticks();
    let a = trackclips::new_clip(&mut s, 1, 2 * bar);
    let b = trackclips::new_clip(&mut s, 1, bar);
    assert_eq!((a, b), (2, 3));
    assert_eq!(s.patterns[2].name, "Lead · clip 1");
    assert_eq!(s.patterns[3].name, "Lead · clip 2");
    assert!(s.patterns[2].track_clip);
    assert_eq!(s.patterns[2].colour, 0xFFE5383B);
    assert_eq!(s.patterns[2].length_ticks, 2 * bar);
    assert!(s.patterns[2].notes.is_empty() && s.patterns[2].uid == 0);
    assert_eq!(trackclips::count(&s), 2);
    assert!(trackclips::is_track_clip(&s, 3) && !trackclips::is_track_clip(&s, 1) && !trackclips::is_track_clip(&s, 9));
    // a track with its own name names its clips
    s.playlist_tracks[1].name = "Hook".into();
    assert_eq!(trackclips::new_clip_name(&s, 1), "Hook · clip 1");
    assert_eq!(trackclips::track_label(&s, 5), "Track 6");

    // the selector lists the ordinary patterns only, unless "shown"
    assert!(trackclips::listed_in_selector(&s, 0) && trackclips::listed_in_selector(&s, 1) && !trackclips::listed_in_selector(&s, 2));
    s.current_pattern = 1;
    assert_eq!(step_pattern(&s, 1), 1);
    assert_eq!(step_pattern(&s, -1), 0);
    trackclips::set_shown_in_selector(true);
    assert!(trackclips::listed_in_selector(&s, 2));
    assert_eq!(step_pattern(&s, 1), 2);
    assert_eq!(step_pattern(&s, 2), 3);
    trackclips::set_shown_in_selector(false);
    // a track clip in the middle of the list is stepped over
    s.patterns.push(Pattern::default());
    s.patterns.last_mut().unwrap().name = "Bass".into();
    s.current_pattern = 1;
    assert_eq!(step_pattern(&s, 1), 4);
    s.current_pattern = 4;
    assert_eq!(step_pattern(&s, -1), 1);
    // the selector's step past the last listed pattern: a new one only when "Bass" has notes (track clips don't count)
    assert!(!step_creates_pattern(&s, 1)); // ("Bass" is empty: it stays)
    s.patterns[4].notes.push(note_of(0, 60, 0));
    assert!(step_creates_pattern(&s, 1));
    // F4 / Shift+F4: empty patterns, never a track's clip
    s.current_pattern = 4;
    assert_eq!(find_next_empty_pattern(&s, 4), 0);
    s.patterns[0].notes.push(note_of(0, 36, 0));
    s.patterns[1].notes.push(note_of(0, 48, 0));
    assert_eq!(find_next_empty_pattern(&s, 4), -1);
    let patterns = s.patterns.len();
    assert_eq!(goto_first_empty_pattern(&mut s), patterns as i32);
    assert_eq!(s.patterns.last().unwrap().name, "Pattern 1");
    assert!(!s.patterns.last().unwrap().track_clip);
}
