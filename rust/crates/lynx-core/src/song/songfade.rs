//! The Simple layout's "Fade out the end": one automation clip on the Master's volume over
//! the last seconds of the song. Port of `core/SongFade.h`.
//!
//! It is an ordinary automation clip: the Pattern layout edits it like any clip, the engine
//! plays it and every export renders it. Applied again, the same clip and automation are reused.

use super::automation::{Automation, AutomationPoint, AutomationTarget, AutomationTargetKind};
use super::clip::{Clip, ClipKind};
use super::links::PlaylistTrackMode;
use super::meter::PPQ;
use super::song::Song;
use crate::cowvector::CowVector;

pub const FADE_NAME: &str = "Song fade-out"; // the automation's name (it identifies the fade)
pub const TRACK_NAME: &str = "Master"; // the Playlist track it sits on
pub const DEFAULT_SECONDS: f64 = 10.0;
pub const MIN_SECONDS: f64 = 1.0;
pub const MAX_SECONDS: f64 = 60.0;

pub fn is_fade(a: &Automation) -> bool {
    a.name == FADE_NAME && a.target.kind == AutomationTargetKind::MixerVolume && a.target.index == 0 && !a.is_live()
}

// The fade's automation (-1: none).
pub fn find_automation(song: &Song) -> i32 {
    (0..song.automations.size()).position(|i| is_fade(&song.automations[i])).map(|i| i as i32).unwrap_or(-1)
}

// Its clip in the current arrangement (-1: none).
pub fn find_clip(song: &Song) -> i32 {
    let a = find_automation(song);
    if a < 0 {
        return -1;
    }
    (0..song.playlist.size())
        .position(|i| {
            let c = &song.playlist[i];
            c.kind == ClipKind::Automation && c.automation == a && c.grid_slot < 0
        })
        .map(|i| i as i32)
        .unwrap_or(-1)
}

pub fn present(song: &Song) -> bool {
    find_clip(song) >= 0
}

// Ticks of `seconds` at the project's tempo.
pub fn ticks_for(song: &Song, seconds: f64) -> i64 {
    let bpm = if song.bpm > 0.0 { song.bpm } else { 120.0 };
    (seconds * bpm / 60.0 * PPQ as f64).round() as i64
}

pub fn seconds_of(song: &Song, ticks: i64) -> f64 {
    let bpm = if song.bpm > 0.0 { song.bpm } else { 120.0 };
    ticks as f64 / PPQ as f64 * 60.0 / bpm
}

// The end of the music: the end of the last clip that is not the fade itself (the clip grid is left
// out: it is not on the timeline). 0 = nothing placed.
pub fn music_end(song: &Song) -> i64 {
    let fade = find_automation(song);
    let mut end = 0;
    for c in song.playlist.iter() {
        if c.grid_slot < 0 && c.length > 0 && !(c.kind == ClipKind::Automation && c.automation == fade && fade >= 0) {
            end = end.max(c.end());
        }
    }
    end
}

// The fade's length now, in seconds (0 = none).
pub fn seconds(song: &Song) -> f64 {
    let c = find_clip(song);
    if c < 0 { 0.0 } else { seconds_of(song, song.playlist[c as usize].length) }
}

// The track the fade's clip goes on: the one it is on already, else the first track under every
// track in use.
pub fn track_for(song: &Song) -> i32 {
    let existing = find_clip(song);
    if existing >= 0 {
        return song.playlist[existing as usize].track;
    }
    let mut highest = -1;
    for c in song.playlist.iter() {
        if c.grid_slot < 0 {
            highest = highest.max(c.track);
        }
    }
    for (t, pt) in song.playlist_tracks.iter().enumerate() {
        if pt.mode != PlaylistTrackMode::Unassigned || !pt.name.is_empty() || !pt.lanes.is_empty() {
            highest = highest.max(t as i32);
        }
    }
    highest + 1
}

// GarageBand's four points (-10 s, -7 s, -4 s, the end), scaled to the fade's length, from the
// Master's level to silence.
pub fn points(length: i64, level: f32) -> Vec<AutomationPoint> {
    let level = level.clamp(0.0, 1.0);
    let at = |fraction: f64| (length as f64 * fraction).round() as i64;
    vec![
        AutomationPoint { tick: 0, value: level, ..Default::default() },
        AutomationPoint { tick: at(0.3), value: level * 0.75, ..Default::default() },
        AutomationPoint { tick: at(0.6), value: level * 0.45, ..Default::default() },
        AutomationPoint { tick: length.max(1), value: 0.0, ..Default::default() },
    ]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Result {
    pub ok: bool,
    pub automation: i32,
    pub clip: i32,
    pub track: i32,
    pub start: i64,
    pub length: i64,
}

// Adds (or moves and resizes) the fade over the last `seconds` of the music.
pub fn apply(song: &mut Song, seconds: f64) -> Result {
    let mut r = Result::default();
    let seconds = seconds.clamp(MIN_SECONDS, MAX_SECONDS);
    let end = music_end(song);
    if end <= 0 {
        return r;
    }
    let length = ticks_for(song, seconds).clamp(1, end);
    let level = if song.mixer.is_empty() { 0.8 } else { song.mixer[0].volume };
    let mut a = find_automation(song);
    if a < 0 {
        song.automations.push(Automation {
            name: FADE_NAME.to_string(),
            target: AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 0, slot: 0, param: 0 },
            ..Default::default()
        });
        a = song.automations.size() as i32 - 1;
    }
    song.automations.edit()[a as usize].points = CowVector::from_vec(points(length, level));
    let track = track_for(song);
    let mut c = find_clip(song);
    if c < 0 {
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: a, pattern: 0, ..Default::default() });
        c = song.playlist.size() as i32 - 1;
    }
    let start = {
        let clip = &mut song.playlist.edit()[c as usize];
        clip.track = track;
        clip.start = end - length;
        clip.length = length;
        clip.offset = 0;
        clip.muted = false;
        clip.start
    };
    if song.playlist_tracks.len() <= track as usize {
        song.playlist_tracks.resize(track as usize + 1, Default::default());
    }
    if song.playlist_tracks[track as usize].name.is_empty() {
        song.playlist_tracks[track as usize].name = TRACK_NAME.to_string();
    }
    r.ok = true;
    r.automation = a;
    r.clip = c;
    r.track = track;
    r.start = start;
    r.length = length;
    r
}

// Takes the fade away: its clips and its automation. Returns whether anything was there.
pub fn remove(song: &mut Song) -> bool {
    let a = find_automation(song);
    if a < 0 {
        return false;
    }
    let mut track = -1;
    for c in song.playlist.iter() {
        if c.kind == ClipKind::Automation && c.automation == a {
            track = c.track;
        }
    }
    song.remove_automation(a);
    if track >= 0
        && (track as usize) < song.playlist_tracks.len()
        && song.playlist_tracks[track as usize].name == TRACK_NAME
        && !song.playlist.iter().any(|c| c.track == track)
    {
        song.playlist_tracks[track as usize].name.clear();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song_with_music(bars: i64) -> Song {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.mixer = CowVector::from_vec(Song::default_mixer(1));
        let bar = s.bar_ticks();
        s.playlist.push(Clip { length: bars * bar, ..Default::default() });
        s
    }

    #[test]
    fn the_fade_follows_the_end_and_is_reused() {
        let mut empty = Song::default();
        assert!(!apply(&mut empty, 10.0).ok); // (nothing placed)
        let mut s = song_with_music(16);
        let end = music_end(&s);
        assert_eq!(end, 16 * s.bar_ticks());
        let r = apply(&mut s, 10.0);
        assert!(r.ok && present(&s));
        assert!((seconds(&s) - 10.0).abs() < 1e-6);
        let clip = s.playlist[r.clip as usize].clone();
        assert_eq!(clip.kind, ClipKind::Automation);
        assert_eq!(clip.end(), end);
        assert_eq!(clip.start, end - ticks_for(&s, 10.0));
        assert_eq!(clip.track, r.track);
        assert_eq!(s.playlist_tracks[r.track as usize].name, TRACK_NAME);
        let a = &s.automations[r.automation as usize];
        assert_eq!(a.target.kind, AutomationTargetKind::MixerVolume);
        assert_eq!(a.target.index, 0);
        assert_eq!(a.points.size(), 4);
        assert_eq!(a.points[0].tick, 0);
        assert!((a.points[0].value - s.mixer[0].volume).abs() < 1e-6);
        assert!((seconds_of(&s, a.points[1].tick) - 3.0).abs() < 0.01);
        assert!((seconds_of(&s, a.points[2].tick) - 6.0).abs() < 0.01);
        assert_eq!(a.points[3].tick, clip.length);
        assert_eq!(a.points[3].value, 0.0);
        assert!(a.points[0].value > a.points[1].value && a.points[1].value > a.points[2].value && a.points[2].value > a.points[3].value);

        // applied again: one automation, one clip, same end
        let (automations, clips) = (s.automations.size(), s.playlist.size());
        let r2 = apply(&mut s, 5.0);
        assert!(r2.ok);
        assert_eq!(r2.automation, r.automation);
        assert_eq!(s.automations.size(), automations);
        assert_eq!(s.playlist.size(), clips);
        assert_eq!(s.playlist[r2.clip as usize].end(), end);
        assert!((seconds(&s) - 5.0).abs() < 1e-6);

        // the song grows: the fade follows
        let more = s.playlist[0].clone();
        s.playlist.push(Clip { start: end, ..more });
        let r3 = apply(&mut s, 10.0);
        assert_eq!(s.playlist[r3.clip as usize].end(), music_end(&s));
        assert!(music_end(&s) > end);

        // removed
        assert!(remove(&mut s));
        assert!(!present(&s) && find_automation(&s) < 0);
        assert!(s.playlist_tracks[clip.track as usize].name.is_empty());
        assert!(!remove(&mut s));
    }

    #[test]
    fn a_fade_longer_than_the_music_starts_at_its_start() {
        let mut s = song_with_music(1);
        let r = apply(&mut s, 30.0);
        assert!(r.ok);
        assert_eq!(r.start, 0);
        assert_eq!(r.length, s.bar_ticks());
    }
}
