//! Port of the Song-facing parts of `core/Performance.{h,cpp}`: FL's Performance mode zone - the sync lengths,
//! the zone clips, the controller MIDI mapping, recorded passes and Tools > Macros > Prepare for performance mode.
//! The live `Player` / `Live` queues and `schedulePerformance` are ported in lynx-engine (`performance.rs`),
//! on the Scheduler there; this module is the model half SessionOps and the Playlist tools use.

use super::chordlane;
use super::links::{Sync, TrackPerformance};
use super::noteedit;
use super::project::PlayMode;
use super::sections;
use super::{Clip, Marker, Song, PPQ};

pub const MAX_TRACKS: usize = 500; // FL's Playlist tracks

/// The sync length in ticks (`AutoLength` -> the clip's length; `Off` -> 0).
pub fn sync_ticks(sync: Sync, clip_length: i64) -> i64 {
    match sync {
        Sync::Off => 0,
        Sync::QuarterBeat => PPQ / 4,
        Sync::HalfBeat => PPQ / 2,
        Sync::Beat => PPQ,
        Sync::TwoBeats => 2 * PPQ,
        Sync::FourBeats => 4 * PPQ,
        Sync::AutoLength => clip_length.max(1),
    }
}

/// The performance zone's clips of a song: playlist indices sorted by (track, start).
pub fn zone_clips(song: &Song) -> Vec<i32> {
    let end = song.performance_zone_end();
    if end <= 0 {
        return Vec::new();
    }
    let mut out: Vec<i32> = song
        .playlist
        .iter()
        .enumerate()
        .filter(|(_, c)| c.start < end && c.length > 0 && c.track >= 0 && (c.track as usize) < MAX_TRACKS)
        .map(|(i, _)| i as i32)
        .collect();
    out.sort_by(|&a, &b| {
        let (x, y) = (&song.playlist[a as usize], &song.playlist[b as usize]);
        if x.track != y.track { x.track.cmp(&y.track) } else { x.start.cmp(&y.start) }
    });
    out
}

fn first_of_track(song: &Song, zone: &[i32], track: i32) -> usize {
    zone.partition_point(|&i| song.playlist[i as usize].track < track)
}

/// Resolves a zone clip (track, start) to its playlist index (-1 = gone).
pub fn find_zone_clip(song: &Song, zone: &[i32], track: i32, clip_start: i64) -> i32 {
    for k in first_of_track(song, zone, track)..zone.len() {
        let c = &song.playlist[zone[k] as usize];
        if c.track != track || c.start > clip_start {
            break;
        }
        if c.start == clip_start {
            return zone[k];
        }
    }
    -1
}

/// The zone clips of a track, in order (start ticks), into `out`. Returns how many.
pub fn track_zone_clips(song: &Song, zone: &[i32], track: i32, out: &mut [i64]) -> usize {
    let mut n = 0;
    for k in first_of_track(song, zone, track)..zone.len() {
        if n >= out.len() {
            break;
        }
        let c = &song.playlist[zone[k] as usize];
        if c.track != track {
            break;
        }
        if n == 0 || out[n - 1] != c.start {
            out[n] = c.start;
            n += 1;
        }
    }
    n
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CommandType {
    #[default]
    Press,
    Release,
    StopTrack,
    StopAll,
    LaunchColumn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    Track,
    Column,
    ColumnPlaying,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub kind: CommandType,
    pub track: i32,
    pub clip_start: i64,
    pub column_start: i64,
    pub column_end: i64,
    pub column: i32,
    pub scope: Scope,
    pub bar_sync: bool,
}

impl Default for Command {
    fn default() -> Self {
        Self {
            kind: CommandType::Press,
            track: 0,
            clip_start: 0,
            column_start: 0,
            column_end: 0,
            column: -1,
            scope: Scope::Track,
            bar_sync: false,
        }
    }
}

/// FL's "MIDI channel used for playlist live mode": on that channel a note below 120 launches
/// track (note / 12 + trackOffset), column (note % 12 + columnOffset); 120..124 move the offsets / big steps;
/// 125/126/127 are held modifiers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MidiMapping {
    pub track_offset: i32,
    pub column_offset: i32,
    pub big_steps: bool,
    pub column_held: bool,
    pub playing_held: bool,
    pub bar_held: bool,
}

impl MidiMapping {
    /// Maps a MIDI note to a launch command. False when the note is a navigation or modifier key.
    pub fn note(&mut self, key: i32, on: bool, out: &mut Command) -> bool {
        if !(0..=127).contains(&key) {
            return false;
        }
        if key >= 125 {
            match key {
                125 => self.column_held = on,
                126 => self.playing_held = on,
                _ => self.bar_held = on,
            }
            return false;
        }
        if key >= 120 {
            if on {
                match key {
                    120 => self.track_offset = (self.track_offset - if self.big_steps { 10 } else { 1 }).max(0),
                    121 => self.track_offset = (self.track_offset + if self.big_steps { 10 } else { 1 }).min(MAX_TRACKS as i32),
                    122 => self.column_offset = (self.column_offset - if self.big_steps { 12 } else { 1 }).max(0),
                    123 => self.column_offset = (self.column_offset + if self.big_steps { 12 } else { 1 }).min(255),
                    _ => self.big_steps = !self.big_steps,
                }
            }
            return false;
        }
        *out = Command::default();
        out.kind = if on { CommandType::Press } else { CommandType::Release };
        out.track = key / 12 + self.track_offset;
        out.column = key % 12 + self.column_offset;
        out.scope = if self.playing_held {
            Scope::ColumnPlaying
        } else if self.column_held {
            Scope::Column
        } else {
            Scope::Track
        };
        out.bar_sync = self.bar_held;
        out.track < MAX_TRACKS as i32
    }
}

/// A pass the recorder turns into a clip in the arrangement.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RecordedPass {
    pub track: i32,
    pub clip_start: i64,
    pub song_tick: f64,
    pub length: f64,
    pub offset: f64,
}

/// Recording: turns a pass into a clip copy for the arrangement (the zone clip moved to the song position).
pub fn recorded_clip(song: &Song, pass: &RecordedPass, out: &mut Clip) -> bool {
    let zone = zone_clips(song);
    let index = find_zone_clip(song, &zone, pass.track, pass.clip_start);
    if index < 0 || pass.length < 1.0 {
        return false;
    }
    let clip = &song.playlist[index as usize];
    *out = clip.clone();
    out.start = (pass.song_tick.round() as i64).max(0);
    out.length = (pass.length.round() as i64).max(1);
    out.offset = clip.offset + pass.offset.round() as i64;
    true
}

/// Tools > Macros > Prepare for performance mode: `count` columns `spacing` ticks wide inserted at the start,
/// a marker at each column, a "Start" marker where the song now begins, and Performance mode on (song mode).
pub fn prepare_for_performance(song: &mut Song, count: i32, spacing: i64) {
    let count = count.clamp(1, 256);
    let spacing = spacing.max(1);
    let zone = count as i64 * spacing;
    {
        let mut markers = std::mem::take(song.markers());
        noteedit::slice_insert_time(song.playlist.edit(), &mut markers, 0, zone);
        *song.markers() = markers;
    }
    sections::insert_time(song.sections(), 0, zone);
    chordlane::insert_time(song.chords(), 0, zone);
    for k in 0..count {
        let mut m = Marker::default();
        m.tick = k as i64 * spacing;
        m.name = (k + 1).to_string();
        song.add_marker(m);
    }
    let mut start = Marker::default();
    start.tick = zone;
    start.name = "Start".to_string();
    start.action = Marker::SONG_START;
    song.add_marker(start);
    song.performance_mode = true;
    song.mode = PlayMode::Song;
}

// The track's Performance settings (for the engine Player, which reads them through the Song).
pub fn settings_of(song: &Song, track: i32) -> TrackPerformance {
    if track >= 0 && (track as usize) < song.playlist_tracks.len() {
        song.playlist_tracks[track as usize].performance.clone()
    } else {
        TrackPerformance::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perf_song() -> Song {
        // tests from PerfMode165Tests.inc / Perf165Tests.inc (zone + mapping parts)
        let mut song = Song::default();
        song.performance_mode = true;
        let mut start = Marker::default();
        start.tick = 4 * PPQ;
        start.name = "Start".to_string();
        start.action = Marker::SONG_START;
        song.add_marker(start);
        for (track, at) in [(0, 0), (0, PPQ), (1, 2 * PPQ)] {
            let mut c = Clip::default();
            c.track = track;
            c.start = at;
            c.length = PPQ;
            song.playlist.push(c);
        }
        song
    }

    #[test]
    fn zone_sync_and_midi_mapping() {
        let song = perf_song();
        let zone = zone_clips(&song);
        assert_eq!(zone.len(), 3);
        assert_eq!(find_zone_clip(&song, &zone, 0, PPQ), 1);
        let mut starts = [0i64; 4];
        assert_eq!(track_zone_clips(&song, &zone, 0, &mut starts), 2);
        assert_eq!(sync_ticks(Sync::AutoLength, 99), 99);
        assert_eq!(sync_ticks(Sync::QuarterBeat, 99), PPQ / 4);
        let mut map = MidiMapping::default();
        let mut cmd = Command::default();
        assert!(map.note(13, true, &mut cmd));
        assert_eq!((cmd.track, cmd.column, cmd.kind), (1, 1, CommandType::Press));
        assert!(!map.note(125, true, &mut cmd) && map.column_held);
        assert!(map.note(0, true, &mut cmd));
        assert_eq!(cmd.scope, Scope::Column);
        // recorded pass
        let pass = RecordedPass { track: 1, clip_start: 2 * PPQ, song_tick: 10.0, length: 5.0, offset: 3.0 };
        let mut out = Clip::default();
        assert!(recorded_clip(&song, &pass, &mut out));
        assert_eq!((out.start, out.length, out.offset), (10, 5, 3));
    }

    #[test]
    fn prepare_for_performance_inserts_zone() {
        let mut song = Song::default();
        let mut c = Clip::default();
        c.start = 0;
        c.length = PPQ;
        song.playlist.push(c);
        prepare_for_performance(&mut song, 4, PPQ);
        assert!(song.performance_mode);
        assert_eq!(song.playlist[0].start, 4 * PPQ);
        assert!(song.markers_ref().iter().any(|m| m.name == "Start" && m.action == Marker::SONG_START));
    }
}
