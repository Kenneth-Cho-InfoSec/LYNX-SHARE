//! Port of `src/core/DetailChain.h`: which channel and which mixer insert a Playlist track's
//! device chain shows (the Clip-launch workflow's Detail View), and whether an automation
//! target belongs to that chain.
//!
//! This belongs to `lynx-core`; it is here because no shared crate has it yet, and the plugin
//! drop rules use it.

use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::{Clip, ClipKind, Song};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain {
    /// the instrument shown first (-1: none, an audio track or several channels)
    pub channel: i32,
    /// the mixer insert whose effects follow (-1: none; 0 = Master)
    pub insert: i32,
    /// every channel the track plays, ascending (the picker's list)
    pub channels: Vec<i32>,
    /// every insert those channels play through, ascending
    pub inserts: Vec<i32>,
    /// decided by the track's own mode (FL's "Track mode"), not by its clips
    pub from_track_mode: bool,
}

impl Chain {
    pub fn empty(&self) -> bool {
        self.channel < 0 && self.insert < 0
    }
}

/// `t` is a control of what the chain holds (one of its channels' or one of its inserts'), so a
/// move of it belongs to that track. The Master is no track's.
pub fn holds(c: &Chain, t: &AutomationTarget) -> bool {
    let has = |list: &[i32], v: i32| list.contains(&v);
    match t.kind {
        AutomationTargetKind::ChannelVolume
        | AutomationTargetKind::ChannelPan
        | AutomationTargetKind::ChannelParam
        | AutomationTargetKind::ChannelAdjust => {
            t.index >= 0 && (c.channel == t.index || has(&c.channels, t.index))
        }
        AutomationTargetKind::MixerVolume
        | AutomationTargetKind::MixerPan
        | AutomationTargetKind::EffectParam
        | AutomationTargetKind::EffectMix
        | AutomationTargetKind::MixerSend => {
            t.index > 0 && (c.insert == t.index || has(&c.inserts, t.index))
        }
        _ => false,
    }
}

/// The channels a clip plays: an audio clip its channel, a pattern clip each channel with notes
/// in the pattern, each channel once per clip.
pub fn channels_of_clip(song: &Song, clip: &Clip, out: &mut Vec<i32>) {
    if clip.kind == ClipKind::Audio {
        if clip.channel >= 0 && clip.channel < song.channels.size() as i32 {
            out.push(clip.channel);
        }
        return;
    }
    if clip.kind != ClipKind::Pattern || clip.pattern < 0 || clip.pattern >= song.patterns.len() as i32 {
        return;
    }
    let first = out.len();
    let mut last = -1;
    for n in song.patterns[clip.pattern as usize].notes.iter() {
        if n.channel != last && n.channel >= 0 && n.channel < song.channels.size() as i32 {
            last = n.channel;
            if !out[first..].contains(&n.channel) {
                out.push(n.channel);
            }
        }
    }
}

pub fn insert_of_channel(song: &Song, channel: i32) -> i32 {
    if channel < 0 || channel >= song.channels.size() as i32 {
        return -1;
    }
    let t = song.channels[channel as usize].mixer_track;
    if t >= 0 && t < song.mixer.size() as i32 { t } else { -1 }
}

/// The chain of Playlist track `track`:
/// 1. an instrument track shows its channel, then the insert it plays through (else the linked one);
/// 2. an audio track shows its linked insert;
/// 3. otherwise the clips decide: one channel = it and its insert; several channels on one insert =
///    that insert alone; several inserts = nothing chosen.
pub fn for_track(song: &Song, track: i32) -> Chain {
    let mut c = Chain { channel: -1, insert: -1, ..Default::default() };
    if track < 0 {
        return c;
    }
    let valid_insert = |t: i32| if t >= 0 && t < song.mixer.size() as i32 { t } else { -1 };

    if track < song.playlist_tracks.len() as i32 {
        let pt = &song.playlist_tracks[track as usize];
        if pt.mode == PlaylistTrackMode::Instrument
            && pt.channel >= 0
            && pt.channel < song.channels.size() as i32
        {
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

    for clip in song.playlist.iter().filter(|clip| clip.track == track && clip.length > 0) {
        channels_of_clip(song, clip, &mut c.channels);
    }
    if let Some(grid) = &song.clip_grid {
        for clip in grid.clips.iter().filter(|clip| clip.track == track && clip.length > 0) {
            channels_of_clip(song, clip, &mut c.channels);
        }
    }
    c.channels.sort_unstable();
    c.channels.dedup();
    for &ch in &c.channels {
        let t = insert_of_channel(song, ch);
        if t >= 0 {
            c.inserts.push(t);
        }
    }
    c.inserts.sort_unstable();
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
    use lynx_core::song::note::Note;
    use lynx_core::song::pattern::Pattern;

    fn song_with_channel(track_mode: PlaylistTrackMode, channel: i32, mixer: i32) -> Song {
        let mut song = Song::make_default();
        while song.channels.size() <= channel.max(0) as usize {
            song.channels.push(song.channels[0].clone());
        }
        song.channels.edit()[channel.max(0) as usize].mixer_track = mixer;
        while song.playlist_tracks.len() <= 4 {
            song.playlist_tracks.push(Default::default());
        }
        song.playlist_tracks[2].mode = track_mode;
        song.playlist_tracks[2].channel = channel;
        song.playlist_tracks[2].mixer_track = mixer;
        song
    }

    #[test]
    fn a_track_mode_decides_first() {
        let song = song_with_channel(PlaylistTrackMode::Instrument, 0, 1);
        let c = for_track(&song, 2);
        assert_eq!(c.channel, 0);
        assert_eq!(c.insert, 1);
        assert!(c.from_track_mode && !c.empty());
        // an audio track shows its linked insert
        let song = song_with_channel(PlaylistTrackMode::Audio, -1, 4);
        let c = for_track(&song, 2);
        assert_eq!((c.channel, c.insert), (-1, 4));
        // nothing
        assert!(for_track(&song, -1).empty());
        assert!(for_track(&song, 3).empty());
    }

    #[test]
    fn clips_decide_when_the_track_has_no_mode() {
        let mut song = song_with_channel(PlaylistTrackMode::Unassigned, 0, 1);
        song.playlist.clear();
        song.clip_grid = None;
        let mut clip = Clip { track: 2, length: 100, pattern: 0, ..Default::default() };
        clip.kind = ClipKind::Pattern;
        let pattern = song.patterns.len() as i32;
        song.patterns.push(Pattern::default());
        clip.pattern = pattern;
        song.patterns[pattern as usize].notes.push(Note { channel: 0, ..Default::default() });
        song.patterns[pattern as usize].notes.push(Note { channel: 0, ..Default::default() });
        song.playlist.push(clip);
        let c = for_track(&song, 2);
        assert_eq!(c.channels, vec![0]);
        assert_eq!(c.channel, 0);
        assert_eq!(c.insert, 1);
        assert!(!c.from_track_mode);
    }

    #[test]
    fn an_audio_clip_names_its_channel() {
        let mut song = song_with_channel(PlaylistTrackMode::Unassigned, 0, 1);
        let mut clip = Clip { track: 2, length: 10, channel: 0, ..Default::default() };
        clip.kind = ClipKind::Audio;
        song.playlist.push(clip);
        let mut out = Vec::new();
        channels_of_clip(&song, &song.playlist[0], &mut out);
        assert_eq!(out, vec![0]);
    }

    #[test]
    fn holds_its_own_controls_only() {
        let c = Chain { channel: 3, insert: 5, channels: vec![3, 4], inserts: vec![5, 6], from_track_mode: true };
        let t = |kind, index| AutomationTarget { kind, index, slot: 0, param: 0 };
        assert!(holds(&c, &t(AutomationTargetKind::ChannelParam, 4)));
        assert!(!holds(&c, &t(AutomationTargetKind::ChannelParam, 5)));
        assert!(holds(&c, &t(AutomationTargetKind::EffectParam, 6)));
        assert!(!holds(&c, &t(AutomationTargetKind::EffectParam, 0))); // the Master is no track's
        assert!(!holds(&c, &t(AutomationTargetKind::Tempo, 1)));
    }
}
