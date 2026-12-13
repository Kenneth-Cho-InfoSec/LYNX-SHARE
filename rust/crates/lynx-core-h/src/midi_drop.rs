//! A MIDI file dropped on the Playlist, the Live-style arrangement or a clip-grid slot
//! becomes a clip. Port of `core/MidiDrop.h`.
//!
//! - Playlist (FL's model): one new pattern named after the file. On an instrument track every
//!   note goes to the track's channel; elsewhere each MIDI track with notes gets a new channel
//!   (LYNX Synth, as File › Import › MIDI file makes them), all in that one pattern.
//! - Clip-launch arrangement and clip-grid slots (Live's model): the notes go to the track's
//!   instrument; a track without one becomes an instrument track of a new LYNX Synth channel.
//!   Each further MIDI track of the file goes on its own track below; a slot takes all merged.
//!   An audio track takes no MIDI.
//!
//! The file's timing is kept (no realign); its tempo and time signature are not applied.

use std::sync::atomic::{AtomicBool, Ordering};

use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::playlistops::trackmodes;
use lynx_core::song::project::PlayMode;
use lynx_core::song::trackclips::trackonly;
use lynx_core::song::{Song, PPQ};
use lynx_midi::midi_import::{self, Group, Options, ParsedMidi};

use crate::clip_launcher;
use crate::detail_chain;

static PLAYLIST_DROP: AtomicBool = AtomicBool::new(true); // on by default since 0.1.31.2

// (on by default since 0.1.31.2, the owner's choice on #287: FL ignores a .mid dropped on its
// Playlist, so no FL gesture changes; Settings › LYNX extras turns it off)
pub fn playlist_drop() -> bool {
    PLAYLIST_DROP.load(Ordering::Relaxed)
}
pub fn set_playlist_drop(on: bool) {
    PLAYLIST_DROP.store(on, Ordering::Relaxed);
}
// whether the Playlist takes MIDI files: always in the Live-style arrangement, in the Pattern
// layout with the extra on (and in Track-only mode, where the Playlist works as the Live-style
// arrangement does)
pub fn playlist_takes(live_style: bool) -> bool {
    live_style || trackonly::active() || playlist_drop()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Result {
    pub ok: bool,
    pub patterns: Vec<i32>,
    pub channels: Vec<i32>,
    pub tracks: Vec<i32>, // what was made / used, in order
    pub error: String,   // "no notes", "audio track", "no track"
}

// The channel LYNX makes for a MIDI track with no channel to go to: LYNX Synth, as the MIDI import makes them.
pub fn new_channel(name: &str) -> ChannelDef {
    let mut c = ChannelDef::default();
    c.name = name.to_string();
    c.instrument = InstrumentKind::Synth;
    c.volume = 0.6;
    c
}

// The instrument channel that plays track `track`, -1 for none: an instrument track's channel;
// in the Live-style views (`live_style`) also the single instrument channel its clips play.
pub fn channel_under(song: &Song, track: i32, live_style: bool) -> i32 {
    if track < 0 {
        return -1;
    }
    if (track as usize) < song.playlist_tracks.len() {
        let t = &song.playlist_tracks[track as usize];
        if t.mode == PlaylistTrackMode::Instrument && t.channel >= 0 && (t.channel as usize) < song.channels.size() {
            return t.channel;
        }
    }
    if !live_style {
        return -1;
    }
    let chain = detail_chain::for_track(song, track);
    if chain.channel >= 0
        && (chain.channel as usize) < song.channels.size()
        && song.channels.as_slice()[chain.channel as usize].instrument != InstrumentKind::AudioClip
        && song.channels.as_slice()[chain.channel as usize].instrument != InstrumentKind::Controller
    {
        return chain.channel;
    }
    -1
}

pub fn is_audio_track(song: &Song, track: i32) -> bool {
    track >= 0
        && (track as usize) < song.playlist_tracks.len()
        && song.playlist_tracks[track as usize].mode == PlaylistTrackMode::Audio
}

// The MIDI tracks with notes (LYNX's import groups: one per file track; all channels of a track together).
pub fn note_groups(midi: &ParsedMidi) -> Vec<Group> {
    let mut gs = midi_import::groups(midi, &Options::default());
    gs.retain(|g| !g.notes.is_empty());
    gs
}

mod detail {
    use super::*;

    pub fn add_pattern(song: &mut Song, name: &str, notes: Vec<Note>) -> i32 {
        let mut p = Pattern::default();
        p.name = name.to_string();
        p.notes.extend(notes);
        p.sort_notes();
        song.patterns.push(p);
        song.patterns.len() as i32 - 1
    }

    pub fn append_notes(out: &mut Vec<Note>, notes: &[Note], channel: i32) {
        for n in notes {
            let mut n = n.clone();
            n.channel = channel;
            out.push(n);
        }
    }

    pub fn pattern_clip(song: &Song, pattern: i32, track: i32, start: i64) -> Clip {
        let mut clip = Clip::default();
        clip.kind = ClipKind::Pattern;
        clip.pattern = pattern;
        clip.track = track;
        clip.start = start.max(0);
        clip.length = PPQ.max(song.patterns[pattern as usize].effective_length(song.meter()));
        clip
    }

    // a channel's / track's name: the file track's own name, else the file's (numbered when the file has several)
    pub fn group_name(midi: &ParsedMidi, g: &Group, file_name: &str, index: usize, count: usize) -> String {
        if g.track >= 0 && (g.track as usize) < midi.track_names.len() && !midi.track_names[g.track as usize].is_empty() {
            return midi.track_names[g.track as usize].clone();
        }
        if count <= 1 { file_name.to_string() } else { format!("{file_name} {}", index + 1) }
    }

    // the channel of a Live-style track, made when it has none (an instrument track of a new LYNX
    // Synth); -1: an audio track, or no room
    pub fn instrument_of(song: &mut Song, track: i32, name: &str) -> i32 {
        let c = channel_under(song, track, true);
        if c >= 0 {
            return c;
        }
        if is_audio_track(song, track) {
            return -1;
        }
        trackmodes::add_instrument_track(song, new_channel(name), track)
    }

    // a track the next MIDI track of a file can take in the Live-style arrangement: `from` and down,
    // the first one with no clips that is not an audio track
    pub fn next_taking_track(song: &Song, from: i32) -> i32 {
        for t in from.max(0)..500 {
            if is_audio_track(song, t) {
                continue;
            }
            let busy = song.playlist.as_slice().iter().any(|c| c.track == t);
            let instrument = (t as usize) < song.playlist_tracks.len() && song.playlist_tracks[t as usize].mode == PlaylistTrackMode::Instrument;
            if !busy && !instrument {
                return t;
            }
        }
        -1
    }
}

// A drop on the Playlist at (`track`, `start`). `live_style`: the Clip-launch layout's arrangement.
// `file_name`: the file's name without its extension.
pub fn drop_on_playlist(song: &mut Song, midi: &ParsedMidi, file_name: &str, track: i32, start: i64, live_style: bool) -> Result {
    let mut r = Result::default();
    let gs = note_groups(midi);
    if gs.is_empty() {
        r.error = "no notes".into();
        return r;
    }
    if track < 0 || track >= 500 {
        r.error = "no track".into();
        return r;
    }
    if !live_style {
        let mut notes = Vec::new();
        let under = channel_under(song, track, false);
        if under >= 0 {
            for g in &gs {
                detail::append_notes(&mut notes, &g.notes, under);
            }
            r.channels.push(under);
        }
        if r.channels.is_empty() {
            for (i, g) in gs.iter().enumerate() {
                let mut c = new_channel(&detail::group_name(midi, g, file_name, i, gs.len()));
                c.mixer_track = song.claim_free_insert();
                song.channels.push(c);
                let channel = song.channels.size() as i32 - 1;
                detail::append_notes(&mut notes, &g.notes, channel);
                r.channels.push(channel);
            }
        }
        let pattern = detail::add_pattern(song, file_name, notes);
        song.playlist.push(detail::pattern_clip(song, pattern, track, start));
        r.patterns.push(pattern);
        r.tracks.push(track);
    } else {
        if is_audio_track(song, track) {
            r.error = "audio track".into();
            return r;
        }
        let before = song.clone();
        let mut next = track;
        for (i, g) in gs.iter().enumerate() {
            let name = detail::group_name(midi, g, file_name, i, gs.len());
            let t = if i == 0 { track } else { detail::next_taking_track(song, next + 1) };
            let channel = if t >= 0 { detail::instrument_of(song, t, &name) } else { -1 };
            if channel < 0 {
                if i == 0 {
                    *song = before;
                    r.error = "no track".into();
                    return r;
                }
                break; // (no more room: the tracks placed so far stay)
            }
            let mut notes = Vec::new();
            detail::append_notes(&mut notes, &g.notes, channel);
            let pattern = detail::add_pattern(song, if gs.len() > 1 { &name } else { file_name }, notes);
            song.playlist.push(detail::pattern_clip(song, pattern, t, start));
            r.patterns.push(pattern);
            r.channels.push(channel);
            r.tracks.push(t);
            next = t;
        }
    }
    song.mode = PlayMode::Song;
    r.ok = true;
    r
}

// A drop on the clip grid's slot (`track`, `scene`): one clip, every MIDI track of the file merged
// on the track's instrument (made when the track has none).
pub fn drop_on_slot(song: &mut Song, midi: &ParsedMidi, file_name: &str, track: i32, scene: i32) -> Result {
    let mut r = Result::default();
    let gs = note_groups(midi);
    if gs.is_empty() {
        r.error = "no notes".into();
        return r;
    }
    if track < 0
        || track >= clip_launcher::MAX_TRACKS
        || scene < 0
        || scene >= clip_launcher::MAX_SCENES
    {
        r.error = "no track".into();
        return r;
    }
    if is_audio_track(song, track) {
        r.error = "audio track".into();
        return r;
    }
    let before = song.clone();
    let channel = detail::instrument_of(song, track, file_name);
    if channel < 0 {
        *song = before;
        r.error = "no track".into();
        return r;
    }
    let mut notes = Vec::new();
    for g in &gs {
        detail::append_notes(&mut notes, &g.notes, channel);
    }
    let pattern = detail::add_pattern(song, file_name, notes);
    let clip = detail::pattern_clip(song, pattern, track, 0);
    if clip_launcher::set_clip(song, track, scene, clip) < 0 {
        *song = before;
        r.error = "no track".into();
        return r;
    }
    r.patterns.push(pattern);
    r.channels.push(channel);
    r.tracks.push(track);
    r.ok = true;
    r
}
