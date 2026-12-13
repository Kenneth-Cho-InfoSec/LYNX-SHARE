//! Round 190iu (issues #186 and #191), the MIDI drops. Port of the two MidiDrop tests of
//! `tests/Workflow190iuTests.inc`.

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::clip::ClipKind;
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::playlistops::trackmodes;
use lynx_core::song::project::PlayMode;
use lynx_core::song::{Song, PPQ};
use lynx_core_h::clip_launcher::clip_at;
use lynx_core_h::midi_drop::{
    channel_under, drop_on_playlist, drop_on_slot, new_channel, playlist_drop, playlist_takes, set_playlist_drop,
};
use lynx_midi::midi_import::{ParsedMidi, RawEvent};

// a two-track MIDI file: "Bass" (C2, one bar long) and an unnamed track (E4 at beat 2, MIDI channel 10)
fn two_tracks() -> ParsedMidi {
    let mut m = ParsedMidi::default();
    m.track_names = vec!["Bass".into(), "".into()];
    m.events = vec![
        RawEvent { track: 0, tick: 0, status: 0x90, data1: 36, data2: 100 },
        RawEvent { track: 0, tick: 4 * PPQ, status: 0x80, data1: 36, data2: 0 },
        RawEvent { track: 1, tick: PPQ, status: 0x99, data1: 64, data2: 90 },
        RawEvent { track: 1, tick: 2 * PPQ, status: 0x89, data1: 64, data2: 0 },
    ];
    m
}

fn one_track() -> ParsedMidi {
    let mut m = ParsedMidi::default();
    m.track_names = vec!["".into()];
    m.events = vec![
        RawEvent { track: 0, tick: 0, status: 0x90, data1: 60, data2: 100 },
        RawEvent { track: 0, tick: PPQ / 2, status: 0x80, data1: 60, data2: 0 },
        RawEvent { track: 0, tick: PPQ, status: 0x90, data1: 62, data2: 100 },
        RawEvent { track: 0, tick: 3 * PPQ / 2, status: 0x80, data1: 62, data2: 0 },
    ];
    m
}

#[test]
fn midi_drop_on_the_playlist_pattern_layout() {
    // (on by default since 0.1.31.2, #287; off, only the Live-style arrangement takes them)
    assert!(playlist_drop() && playlist_takes(true) && playlist_takes(false));
    set_playlist_drop(false);
    assert!(playlist_takes(true) && !playlist_takes(false));
    set_playlist_drop(true);

    // an unassigned track: one pattern named after the file, a new channel per MIDI track, the clip at the drop
    {
        let mut s = Song::make_default();
        s.playlist.clear();
        let channels = s.channels.size();
        let patterns = s.patterns.len();
        let clips = s.playlist.size();
        let r = drop_on_playlist(&mut s, &two_tracks(), "groove", 2, 4 * PPQ, false);
        assert!(r.ok && r.patterns.len() == 1 && r.channels.len() == 2 && r.tracks == vec![2]);
        assert!(s.channels.size() == channels + 2 && s.patterns.len() == patterns + 1 && s.playlist.size() == clips + 1);
        assert_eq!(s.channels.as_slice()[r.channels[0] as usize].name, "Bass");
        assert_eq!(s.channels.as_slice()[r.channels[1] as usize].name, "groove 2");
        assert_eq!(s.channels.as_slice()[r.channels[0] as usize].instrument, InstrumentKind::Synth);
        let p = &s.patterns[r.patterns[0] as usize];
        assert!(p.name == "groove" && p.notes.size() == 2);
        assert!(p.notes.as_slice()[0].key == 36
            && p.notes.as_slice()[0].start == 0
            && p.notes.as_slice()[0].length == 4 * PPQ
            && p.notes.as_slice()[0].channel == r.channels[0]);
        assert!(p.notes.as_slice()[1].key == 64
            && p.notes.as_slice()[1].start == PPQ
            && p.notes.as_slice()[1].channel == r.channels[1]);
        let clip = s.playlist.back().unwrap();
        assert!(clip.kind == ClipKind::Pattern
            && clip.pattern == r.patterns[0]
            && clip.track == 2
            && clip.start == 4 * PPQ
            && clip.length >= 4 * PPQ);
        assert_eq!(s.mode, PlayMode::Song);
        // the track's mode stays (FL's Playlist: tracks and channels apart)
        assert!(s.playlist_tracks.len() <= 2 || s.playlist_tracks[2].mode == PlaylistTrackMode::Unassigned);
    }

    // an instrument track: every note to the track's channel, no new channel
    {
        let mut s = Song::make_default();
        s.playlist.clear();
        let channel = trackmodes::add_instrument_track(&mut s, new_channel("Keys"), 1);
        assert!(channel >= 0);
        let channels = s.channels.size();
        let r = drop_on_playlist(&mut s, &two_tracks(), "groove", 1, 0, false);
        assert!(r.ok && s.channels.size() == channels && r.channels == vec![channel]);
        let p = &s.patterns[r.patterns[0] as usize];
        assert!(p.notes.size() == 2 && p.notes.as_slice()[0].channel == channel && p.notes.as_slice()[1].channel == channel);
    }

    // a file without notes: refused, nothing changed
    {
        let mut s = Song::make_default();
        s.playlist.clear();
        let before = s.patterns.len();
        let empty = ParsedMidi::default();
        let r = drop_on_playlist(&mut s, &empty, "x", 0, 0, false);
        assert!(!r.ok && r.error == "no notes" && s.patterns.len() == before);
    }
}

#[test]
fn midi_drop_live_style_arrangement_and_slots() {
    // the Clip-launch arrangement: an empty track becomes an instrument track of a new channel; each further MIDI track
    // of the file on its own track below (Live)
    {
        let mut s = Song::make_default();
        s.playlist.clear();
        let r = drop_on_playlist(&mut s, &two_tracks(), "groove", 0, 0, true);
        assert!(r.ok && r.tracks.len() == 2 && r.tracks[0] == 0 && r.tracks[1] == 1 && r.patterns.len() == 2);
        assert!(channel_under(&s, 0, true) == r.channels[0] && channel_under(&s, 1, true) == r.channels[1]);
        assert!(s.playlist_tracks[0].mode == PlaylistTrackMode::Instrument
            && s.channels.as_slice()[r.channels[0] as usize].name == "Bass");
        // a second file on the same track: the track's instrument, no new channel
        let channels = s.channels.size();
        let again = drop_on_playlist(&mut s, &one_track(), "lead", 0, 8 * PPQ, true);
        assert!(again.ok && s.channels.size() == channels && again.channels[0] == r.channels[0]);
        assert!(s.patterns[again.patterns[0] as usize].name == "lead" && s.playlist.back().unwrap().start == 8 * PPQ);
    }

    // an audio track takes no MIDI
    {
        let mut s = Song::make_default();
        s.playlist.clear();
        assert!(trackmodes::make_audio_track(&mut s, 0));
        let patterns = s.patterns.len();
        let r = drop_on_playlist(&mut s, &one_track(), "x", 0, 0, true);
        assert!(!r.ok && r.error == "audio track" && s.patterns.len() == patterns);
        assert!(!drop_on_slot(&mut s, &one_track(), "x", 0, 0).ok);
    }

    // a slot: one clip with every MIDI track merged on the track's (new) instrument
    {
        let mut s = Song::make_default();
        s.playlist.clear();
        let r = drop_on_slot(&mut s, &two_tracks(), "groove", 3, 2);
        assert!(r.ok && r.channels.len() == 1 && r.tracks == vec![3]);
        assert!(s.clip_grid.is_some());
        let clip = s.clip_grid.as_ref().and_then(|g| clip_at(g, 3, 2));
        assert!(clip.is_some_and(|c| c.kind == ClipKind::Pattern && c.pattern == r.patterns[0]));
        let p = &s.patterns[r.patterns[0] as usize];
        assert!(p.notes.size() == 2
            && p.notes.as_slice()[0].channel == r.channels[0]
            && p.notes.as_slice()[1].channel == r.channels[0]);
        assert!(s.playlist_tracks[3].mode == PlaylistTrackMode::Instrument
            && s.channels.as_slice()[r.channels[0] as usize].name == "groove");
        // the next file into the next slot of the same track: the same instrument
        let next = drop_on_slot(&mut s, &one_track(), "lead", 3, 3);
        assert!(next.ok && next.channels[0] == r.channels[0]);
    }
}

#[test]
fn out_of_range_tracks_are_refused() {
    let mut s = Song::default();
    assert_eq!(drop_on_playlist(&mut s, &one_track(), "x", -1, 0, false).error, "no track");
    assert_eq!(drop_on_playlist(&mut s, &one_track(), "x", 500, 0, false).error, "no track");
    assert_eq!(drop_on_slot(&mut s, &one_track(), "x", 0, -1).error, "no track");
}
