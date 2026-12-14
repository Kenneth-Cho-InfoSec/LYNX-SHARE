//! The Detail View's device chain: which channel and mixer insert a Playlist track's chain
//! shows. Port of the parts of `core/DetailChain.h` that `MidiDrop` uses
//! (`Chain`, `channelsOfClip`, `insertOfChannel`, `forTrack`).
//!
//! `core/DetailChain.h` is also ported in full in `lynx-ui-l/src/detail_chain.rs`; this crate
//! only depends on `lynx-core`, so the small pure part is repeated here.

use lynx_core::song::{Clip, ClipKind, Song};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain {
    pub channel: i32,           // the instrument shown first (-1: none, an audio track or several channels)
    pub insert: i32,            // the mixer insert whose effects follow (-1: none; 0 = Master)
    pub channels: Vec<i32>,     // every channel the track plays, ascending (the picker's list)
    pub inserts: Vec<i32>,      // every insert those channels play through, ascending
    pub from_track_mode: bool,  // decided by the track's own mode (FL's "Track mode"), not by its clips
}

impl Chain {
    pub fn empty(&self) -> bool {
        self.channel < 0 && self.insert < 0
    }
}

// The channels a clip plays: an audio clip its channel, a pattern clip each channel with notes in
// the pattern, each channel once per clip.
pub fn channels_of_clip(song: &Song, clip: &Clip, out: &mut Vec<i32>) {
    if clip.kind == ClipKind::Audio {
        if clip.channel >= 0 && (clip.channel as usize) < song.channels.size() {
            out.push(clip.channel);
        }
        return;
    }
    if clip.kind != ClipKind::Pattern || clip.pattern < 0 || (clip.pattern as usize) >= song.patterns.len() {
        return;
    }
    let first = out.len();
    let mut last = -1; // (a pattern's notes come in runs of one channel)
    for n in song.patterns[clip.pattern as usize].notes.as_slice() {
        if n.channel != last && n.channel >= 0 && (n.channel as usize) < song.channels.size() {
            last = n.channel;
            if !out[first..].contains(&n.channel) {
                out.push(n.channel);
            }
        }
    }
}

pub fn insert_of_channel(song: &Song, channel: i32) -> i32 {
    if channel < 0 || (channel as usize) >= song.channels.size() {
        return -1;
    }
    let t = song.channels.as_slice()[channel as usize].mixer_track;
    if t >= 0 && (t as usize) < song.mixer.size() { t } else { -1 }
}

// The chain of Playlist track `track`. Rules, in order:
//  1. an instrument track (FL's track mode) shows its channel, then the insert the channel plays
//     through (else the track's linked insert);
//  2. an audio track shows its linked insert;
//  3. otherwise the clips decide (the current Playlist and the clip grid): one channel = that
//     channel and its insert; several channels on one insert = that insert alone; several inserts
//     = nothing chosen (the view offers the list).
pub fn for_track(song: &Song, track: i32) -> Chain {
    use lynx_core::song::links::PlaylistTrackMode;

    let mut c = Chain { channel: -1, insert: -1, ..Default::default() };
    if track < 0 {
        return c;
    }
    let valid_insert = |t: i32| if t >= 0 && (t as usize) < song.mixer.size() { t } else { -1 };

    if (track as usize) < song.playlist_tracks.len() {
        let pt = &song.playlist_tracks[track as usize];
        if pt.mode == PlaylistTrackMode::Instrument && pt.channel >= 0 && (pt.channel as usize) < song.channels.size() {
            c.channel = pt.channel;
            c.insert = insert_of_channel(song, pt.channel);
            if c.insert < 0 {
                c.insert = valid_insert(pt.mixer_track);
            }
            c.from_track_mode = true;
        } else if pt.mode == PlaylistTrackMode::Audio && valid_insert(pt.mixer_track) >= 0 {
            c.insert = pt.mixer_track;
            c.from_track_mode = true;
        }
    }

    let mut scan = |clips: &[Clip]| {
        for clip in clips {
            if clip.track == track && clip.length > 0 {
                channels_of_clip(song, clip, &mut c.channels);
            }
        }
    };
    scan(song.playlist.as_slice());
    if let Some(grid) = &song.clip_grid {
        scan(&grid.clips);
    }
    c.channels.sort();
    c.channels.dedup();
    for ch in c.channels.clone() {
        let t = insert_of_channel(song, ch);
        if t >= 0 {
            c.inserts.push(t);
        }
    }
    c.inserts.sort();
    c.inserts.dedup();

    if c.from_track_mode {
        return c;
    }
    if c.channels.len() == 1 {
        c.channel = c.channels[0];
        c.insert = insert_of_channel(song, c.channel);
    } else if c.inserts.len() == 1 {
        c.insert = c.inserts[0];
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::links::PlaylistTrackMode;
    use lynx_core::song::playlist::PlaylistTrack;
    use lynx_core::song::mixer::MixerTrack;
    use lynx_core::song::note::Note;
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::ChannelDef;

    #[test]
    fn for_track_covers_track_modes_and_clip_fallback() {
        let mut song = Song::default();
        song.mixer.resize(4, MixerTrack::default());
        for insert in [1, 1, 2] {
            let mut ch = ChannelDef::default();
            ch.mixer_track = insert;
            song.channels.push(ch);
        }

        let mut pat = Pattern::default();
        let mut n0 = Note::default();
        n0.channel = 0;
        let mut n1 = Note::default();
        n1.channel = 1;
        let mut n2 = Note::default();
        n2.channel = 2;
        pat.notes.push(n0);
        pat.notes.push(n1);
        song.patterns.push(pat);

        // Track 0: single channel via clip -> channel 0, insert 1.
        let mut c0 = Clip::default();
        c0.kind = ClipKind::Audio;
        c0.channel = 0;
        c0.track = 0;
        c0.length = 480;
        song.playlist.push(c0);
        let t0 = for_track(&song, 0);
        assert!(!t0.empty());
        assert_eq!((t0.channel, t0.insert, t0.from_track_mode), (0, 1, false));

        // Track 1: two channels on same insert -> no single channel, insert 1.
        let mut c1 = Clip::default();
        c1.kind = ClipKind::Pattern;
        c1.pattern = 0;
        c1.track = 1;
        c1.length = 480;
        song.playlist.push(c1);
        let t1 = for_track(&song, 1);
        assert_eq!((t1.channel, t1.insert, t1.channels.clone()), (-1, 1, vec![0, 1]));

        // Track 2: multiple inserts -> empty choice, lists both inserts.
        song.patterns[0].notes.push(n2);
        let mut c2 = Clip::default();
        c2.kind = ClipKind::Pattern;
        c2.pattern = 0;
        c2.track = 2;
        c2.length = 480;
        song.playlist.push(c2);
        let t2 = for_track(&song, 2);
        assert!(t2.empty());
        assert_eq!(t2.inserts, vec![1, 2]);

        // Track 3: Instrument track mode overrides clips.
        song.playlist_tracks.resize(5, PlaylistTrack::default());
        song.playlist_tracks[3].mode = PlaylistTrackMode::Instrument;
        song.playlist_tracks[3].channel = 2;
        let t3 = for_track(&song, 3);
        assert_eq!((t3.channel, t3.insert, t3.from_track_mode), (2, 2, true));

        // Track 4: Audio track mode.
        song.playlist_tracks[4].mode = PlaylistTrackMode::Audio;
        song.playlist_tracks[4].mixer_track = 3;
        let t4 = for_track(&song, 4);
        assert_eq!((t4.channel, t4.insert, t4.from_track_mode), (-1, 3, true));
    }
}
