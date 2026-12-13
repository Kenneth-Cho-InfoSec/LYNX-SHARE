//! Port of `src/core/Performance.h` / `Performance.cpp`: FL's Performance mode (round 165m) - the clips placed before
//! the Playlist's "Start" marker are launched live and loop on their own track by the track's Performance settings.
//!
//! Threads: the UI (or the MIDI callback) posts commands into `Live::commands`; the audio thread's `Player` applies
//! them at the start of each block and hands the scheduler one "virtual clip" per playing pass. `schedulePerformance`
//! itself is left to the Scheduler port (it needs its `EventBuffer` / `ScheduleIndex`).

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};

use crate::live_event_queue::SpscQueue;
use lynx_core::song::links::{Motion, Press, Sync, TrackPerformance};
use lynx_core::song::{Clip, ClipKind, Song};
use lynx_core::song::PPQ;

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
    let mut out = Vec::new();
    let end = song.performance_zone_end();
    if end <= 0 {
        return out;
    }
    for i in 0..song.playlist.size() {
        let c = &song.playlist[i];
        if c.start < end && c.length > 0 && c.track >= 0 && (c.track as usize) < MAX_TRACKS {
            out.push(i as i32);
        }
    }
    out.sort_by(|&a, &b| {
        let (x, y) = (&song.playlist[a as usize], &song.playlist[b as usize]);
        if x.track != y.track { x.track.cmp(&y.track) } else { x.start.cmp(&y.start) }
    });
    out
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
    pub clip_start: i64, // identifies the clip on its track
    pub column_start: i64,
    pub column_end: i64, // launchColumn: every zone clip starting in [columnStart, columnEnd)
    pub column: i32,     // press / release from a controller: the track's column-th zone clip
    // a controller's modifier notes
    pub scope: Scope,
    pub bar_sync: bool, // starts on the next bar instead of the track's trigger sync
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

/// FL's "MIDI channel used for playlist live mode".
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
                    124 => self.big_steps = !self.big_steps,
                    _ => {}
                }
            }
            return false;
        }
        *out = Command {
            kind: if on { CommandType::Press } else { CommandType::Release },
            track: key / 12 + self.track_offset,
            column: key % 12 + self.column_offset,
            scope: if self.playing_held {
                Scope::ColumnPlaying
            } else if self.column_held {
                Scope::Column
            } else {
                Scope::Track
            },
            bar_sync: self.bar_held,
            ..Default::default()
        };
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

#[derive(Debug)]
pub struct TrackView {
    pub playing: AtomicI64,
    pub pending: AtomicI64,
    progress_bits: AtomicU32,
}

impl Default for TrackView {
    fn default() -> Self {
        Self { playing: AtomicI64::new(-1), pending: AtomicI64::new(-1), progress_bits: AtomicU32::new(0) }
    }
}

impl TrackView {
    pub fn progress(&self) -> f32 {
        f32::from_bits(self.progress_bits.load(Ordering::Relaxed))
    }
    fn set_progress(&self, v: f32) {
        self.progress_bits.store(v.to_bits(), Ordering::Relaxed);
    }
}

/// The audio thread's view of the performance, published to the UI.
pub struct Live {
    pub commands: SpscQueue<Command, 256>,     // UI -> audio (one producer: the message thread)
    pub midi_commands: SpscQueue<Command, 256>, // MIDI input thread -> audio
    pub tracks: [TrackView; MAX_TRACKS],
    pub any_playing: AtomicBool,
    pub recording: AtomicBool, // UI -> audio
    pub recorded: SpscQueue<RecordedPass, 1024>, // audio -> UI
}

impl Default for Live {
    fn default() -> Self {
        Self {
            commands: SpscQueue::new(),
            midi_commands: SpscQueue::new(),
            tracks: std::array::from_fn(|_| TrackView::default()),
            any_playing: AtomicBool::new(false),
            recording: AtomicBool::new(false),
            recorded: SpscQueue::new(),
        }
    }
}

/// The clip's pass the scheduler plays in this block: a Clip copy placed on the Player's clock.
#[derive(Clone, Debug, Default)]
pub struct VirtualClip {
    pub clip: Clip, // start/length/offset on the Player's clock (offset includes the clip's own offset)
    pub playlist_index: usize,
    pub pass: i64, // the clip's loops played before this one since it was launched
}

const NEVER: f64 = f64::INFINITY;

#[derive(Clone, Debug)]
struct Play {
    clip_start: i64,
    anchor: f64,
    from: f64,
    until: f64,
    recorded: bool,
    song_from: f64, // recording: the transport position where the current pass began
}

impl Default for Play {
    fn default() -> Self {
        Self { clip_start: -1, anchor: 0.0, from: 0.0, until: NEVER, recorded: false, song_from: 0.0 }
    }
}

#[derive(Clone, Debug)]
struct TrackState {
    track: i32,
    current: Play,
    previous: Play,
    next: Play,
    held: bool,      // hold modes: the trigger is still down
    motion_at: f64,  // when the current play's motion acts (the end of its pass)
}

impl Default for TrackState {
    fn default() -> Self {
        Self { track: -1, current: Play::default(), previous: Play::default(), next: Play::default(), held: false, motion_at: NEVER }
    }
}

fn clip_at(song: &Song, index: i32) -> &Clip {
    &song.playlist[index as usize]
}

// the first zone entry of `track` (binary search on the sorted list)
fn first_of_track(song: &Song, zone: &[i32], track: i32) -> usize {
    zone.partition_point(|&i| clip_at(song, i).track < track)
}

fn settings_of(song: &Song, track: i32) -> TrackPerformance {
    if track >= 0 && (track as usize) < song.playlist_tracks.len() {
        song.playlist_tracks[track as usize].performance.clone()
    } else {
        TrackPerformance::default()
    }
}

fn next_random(rng: &mut u32) -> u32 {
    *rng ^= *rng << 13;
    *rng ^= *rng >> 17;
    *rng ^= *rng << 5;
    *rng
}

pub struct Player {
    active: Vec<TrackState>,
    virtuals: Vec<VirtualClip>,
    num_virtual: usize,
    rng: u32,
    last_clock: f64,
    last_song: f64,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            active: Vec::with_capacity(Self::MAX_ACTIVE),
            virtuals: vec![VirtualClip::default(); Self::MAX_VIRTUAL],
            num_virtual: 0,
            rng: 0x9E37_79B9,
            last_clock: 0.0,
            last_song: 0.0,
        }
    }
}

impl Player {
    pub const MAX_ACTIVE: usize = 64;
    pub const MAX_VIRTUAL: usize = 4 * 64;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn virtual_count(&self) -> usize {
        self.num_virtual
    }
    pub fn virtual_clip(&self, i: usize) -> &VirtualClip {
        &self.virtuals[i]
    }

    /// The random source for Random / Exclusive random (tests seed it).
    pub fn seed(&mut self, s: u32) {
        self.rng = if s != 0 { s } else { 1 };
    }

    /// What plays on a track now (zone clip start, -1 = none).
    pub fn playing_on(&self, track: i32) -> i64 {
        for t in &self.active {
            if t.track == track {
                return t.current.clip_start;
            }
        }
        -1
    }

    fn state_of(&mut self, track: i32, create: bool) -> Option<usize> {
        for i in 0..self.active.len() {
            if self.active[i].track == track {
                return Some(i);
            }
        }
        if !create || self.active.len() >= Self::MAX_ACTIVE {
            return None;
        }
        self.active.push(TrackState { track, ..Default::default() });
        Some(self.active.len() - 1)
    }

    /// Everything stops (transport stop): plays end at once.
    pub fn stop_all(&mut self) {
        self.active.clear();
        self.num_virtual = 0;
    }

    fn launch(&mut self, song: &Song, zone: &[i32], ti: usize, clip_start: i64, now: f64, immediate: bool, sync_override: f64) {
        let track = self.active[ti].track;
        let Some(index) = find_zone_clip(song, zone, track, clip_start) else { return };
        let clip = clip_at(song, index);
        let s = settings_of(song, track);
        let length = (clip.length.max(1)) as f64;

        // when it starts: the next trigger sync grid point; with Queue, the end of the playing pass; Tolerant: a launch
        // within the first 1/8 of a grid step after a grid point is taken as on it
        let mut from = (now - 1.0e-6).ceil();
        let mut grid = from;
        let step = if sync_override > 0.0 { sync_override } else { sync_ticks(s.trigger_sync, clip.length) as f64 };
        let cur = self.active[ti].current.clone();
        if !immediate && s.queue && cur.clip_start >= 0 && cur.until == NEVER {
            let cur_length = find_zone_clip(song, zone, track, cur.clip_start)
                .map_or(length, |ci| clip_at(song, ci).length.max(1) as f64);
            from = cur.anchor + (((now - cur.anchor) / cur_length).floor() + 1.0) * cur_length;
            grid = from;
        } else if !immediate && step > 0.0 {
            let below = (now / step).floor() * step;
            if s.tolerant && now - below <= step / 8.0 {
                grid = below; // late but tolerated: plays as if launched on the grid point
            } else {
                grid = (now / step - 1.0e-9).ceil() * step;
            }
            from = grid.max((now - 1.0e-6).ceil());
        }

        // where in the clip: its start at the grid point, or with position sync the song position modulo the sync length
        let mut anchor = grid;
        let p = sync_ticks(s.position_sync, clip.length) as f64;
        if p > 0.0 {
            anchor = grid - (grid % p) % length;
        }

        self.active[ti].next = Play { clip_start, anchor, from, until: NEVER, recorded: false, song_from: 0.0 };
    }

    fn stop_track(&mut self, song: &Song, zone: &[i32], ti: usize, now: f64, quantized: bool) {
        self.active[ti].next = Play::default();
        if self.active[ti].current.clip_start < 0 {
            return;
        }
        let track = self.active[ti].track;
        let mut at = (now - 1.0e-6).ceil();
        if quantized {
            let index = find_zone_clip(song, zone, track, self.active[ti].current.clip_start);
            let length = index.map_or(0, |i| clip_at(song, i).length);
            let step = sync_ticks(settings_of(song, track).trigger_sync, length) as f64;
            if step > 0.0 {
                at = at.max((now / step - 1.0e-9).ceil() * step);
            }
        }
        let cur_from = self.active[ti].current.from;
        self.active[ti].current.until = self.active[ti].current.until.min(at.max(cur_from));
        self.active[ti].motion_at = NEVER;
    }

    fn schedule_motion(&mut self, song: &Song, zone: &[i32], ti: usize) {
        self.active[ti].motion_at = NEVER;
        let p = self.active[ti].current.clone();
        if p.clip_start < 0 {
            return;
        }
        let track = self.active[ti].track;
        let s = settings_of(song, track);
        if s.motion == Motion::Stay {
            return;
        }
        // Hold & motion: the clip loops while the trigger is held; the motion acts when it is released
        if s.press == Press::HoldMotion && self.active[ti].held {
            return;
        }
        let Some(index) = find_zone_clip(song, zone, track, p.clip_start) else { return };
        let length = clip_at(song, index).length.max(1) as f64;
        // the end of the pass the play is in
        let base = p.from.max(self.last_clock);
        self.active[ti].motion_at = p.anchor + (((base - p.anchor) / length + 1.0e-9).floor() + 1.0) * length;
    }

    fn record_partial(&self, song: &Song, zone: &[i32], ti: usize, at: f64, live: &Live) {
        let p = self.active[ti].clone();
        let p = p.current;
        if !p.recorded || p.clip_start < 0 || at <= p.from || p.until <= at - 1.0e-6 {
            return;
        }
        let track = self.active[ti].track;
        let Some(index) = find_zone_clip(song, zone, track, p.clip_start) else { return };
        let length = clip_at(song, index).length.max(1) as f64;
        let ws = p.anchor + ((at - 1.0e-6 - p.anchor) / length).floor() * length;
        let vs = ws.max(p.from);
        if at > vs + 0.5 {
            live.recorded.push(RecordedPass { track, clip_start: p.clip_start, song_tick: p.song_from, length: at - vs, offset: vs - ws });
        }
    }

    fn apply(&mut self, song: &Song, zone: &[i32], command: &Command, now: f64) {
        let mut c = *command;
        if c.column >= 0 && (c.kind == CommandType::Press || c.kind == CommandType::Release) {
            // a controller's column: the track's column-th zone clip
            let mut clips = [0i64; 256];
            let n = track_zone_clips(song, zone, c.track, &mut clips);
            if c.column as usize >= n {
                return;
            }
            c.clip_start = clips[c.column as usize];
        }
        let bar_ticks = if c.bar_sync { song.bar_ticks() as f64 } else { 0.0 };
        if c.kind == CommandType::Press && c.scope != Scope::Track {
            // a controller's column launch: every track's zone clip that starts within the pressed clip's span
            let Some(index) = find_zone_clip(song, zone, c.track, c.clip_start) else { return };
            let pressed = clip_at(song, index).clone();
            let mut last_track = -1;
            for i in zone {
                let clip = clip_at(song, *i);
                if clip.track == last_track
                    || clip.start < pressed.start
                    || clip.start >= pressed.start + pressed.length.max(1)
                {
                    continue;
                }
                if c.scope == Scope::ColumnPlaying {
                    match self.state_of(clip.track, false) {
                        Some(ti) if self.active[ti].current.clip_start >= 0 => {}
                        _ => continue,
                    }
                }
                last_track = clip.track;
                if let Some(ti) = self.state_of(clip.track, true) {
                    self.launch(song, zone, ti, clip.start, now, false, bar_ticks);
                }
            }
            return;
        }
        match c.kind {
            CommandType::StopAll => {
                for i in 0..self.active.len() {
                    self.stop_track(song, zone, i, now, false);
                }
            }
            CommandType::StopTrack => {
                if let Some(ti) = self.state_of(c.track, false) {
                    self.stop_track(song, zone, ti, now, true);
                }
            }
            CommandType::LaunchColumn => {
                // every track's first zone clip that starts in the column launches
                let mut last_track = -1;
                for i in zone {
                    let clip = clip_at(song, *i);
                    if clip.track == last_track || clip.start < c.column_start || clip.start >= c.column_end {
                        continue;
                    }
                    last_track = clip.track;
                    if let Some(ti) = self.state_of(clip.track, true) {
                        let start = clip.start;
                        self.launch(song, zone, ti, start, now, false, 0.0);
                    }
                }
            }
            CommandType::Press => {
                let Some(ti) = self.state_of(c.track, true) else { return };
                let s = settings_of(song, c.track);
                if s.press == Press::Latch
                    && self.active[ti].current.clip_start == c.clip_start
                    && self.active[ti].current.until == NEVER
                    && self.active[ti].next.clip_start < 0
                {
                    self.stop_track(song, zone, ti, now, true);
                    return;
                }
                self.active[ti].held = s.press == Press::HoldStop || s.press == Press::HoldMotion;
                self.launch(song, zone, ti, c.clip_start, now, false, bar_ticks);
            }
            CommandType::Release => {
                let Some(ti) = self.state_of(c.track, false) else { return };
                if !self.active[ti].held {
                    return;
                }
                self.active[ti].held = false;
                let s = settings_of(song, c.track);
                if s.press == Press::HoldStop {
                    // the trigger let go: the clip stops right away (a waiting launch is dropped)
                    self.stop_track(song, zone, ti, now, false);
                } else if s.press == Press::HoldMotion {
                    if self.active[ti].next.clip_start < 0 && self.active[ti].current.clip_start >= 0 {
                        self.schedule_motion(song, zone, ti);
                    }
                }
            }
        }
    }

    /// Audio thread: applies commands, advances plays; `virtual_clips` then holds this block's passes.
    pub fn process(
        &mut self,
        song: &Song,
        zone: &[i32],
        mut live: Option<&mut Live>,
        clock: f64,
        song_tick: f64,
        block_ticks: f64,
        playing: bool,
    ) {
        self.num_virtual = 0;
        if !playing {
            // the passes cut short by the stop are recorded up to there
            if let Some(live) = live.as_deref() {
                for i in 0..self.active.len() {
                    self.record_partial(song, zone, i, self.last_clock, live);
                }
            }
            self.stop_all();
            if let Some(live) = live.as_deref_mut() {
                while live.commands.pop().is_some() {} // launches while stopped are dropped
                while live.midi_commands.pop().is_some() {}
                if live.any_playing.load(Ordering::Relaxed) {
                    for v in &live.tracks {
                        v.playing.store(-1, Ordering::Relaxed);
                        v.pending.store(-1, Ordering::Relaxed);
                    }
                    live.any_playing.store(false, Ordering::Relaxed);
                }
            }
            self.last_clock = clock;
            return;
        }

        let recording = live.as_ref().is_some_and(|l| l.recording.load(Ordering::Relaxed));
        let end = clock + block_ticks;
        let song_at = |c: f64| song_tick + (c - clock);

        if let Some(live) = live.as_deref_mut() {
            while let Some(c) = live.commands.pop() {
                self.apply(song, zone, &c, clock);
            }
            while let Some(c) = live.midi_commands.pop() {
                self.apply(song, zone, &c, clock);
            }
        }

        for i in 0..self.active.len() {
            for _guard in 0..8 {
                let pending = if self.active[i].next.clip_start >= 0 { self.active[i].next.from } else { NEVER };
                let ev = pending.min(self.active[i].current.until).min(self.active[i].motion_at);
                if ev >= end {
                    break;
                }
                if ev == pending {
                    if self.active[i].current.clip_start >= 0 {
                        self.active[i].current.until = self.active[i].current.until.min(ev);
                    }
                    self.active[i].previous = self.active[i].current.clone();
                    self.active[i].current = self.active[i].next.clone();
                    self.active[i].next = Play::default();
                    self.active[i].current.recorded = recording;
                    self.schedule_motion(song, zone, i);
                } else if ev == self.active[i].current.until {
                    self.active[i].previous = self.active[i].current.clone();
                    self.active[i].current = Play::default();
                    self.active[i].motion_at = NEVER;
                } else {
                    // the end of the pass: the track's motion
                    let at = self.active[i].motion_at;
                    self.active[i].motion_at = NEVER;
                    let track = self.active[i].track;
                    let s = settings_of(song, track);
                    let mut clips = [0i64; 256];
                    let n = track_zone_clips(song, zone, track, &mut clips);
                    let mut here = 0;
                    while here < n && clips[here] != self.active[i].current.clip_start {
                        here += 1;
                    }
                    let next: i32 = match s.motion {
                        Motion::Stay => here as i32,
                        Motion::OneShot => -1,
                        Motion::MarchWrap => if n > 0 { ((here + 1) % n) as i32 } else { -1 },
                        Motion::MarchStay => if here + 1 < n { (here + 1) as i32 } else { here as i32 },
                        Motion::MarchStop => if here + 1 < n { (here + 1) as i32 } else { -1 },
                        Motion::Random => if n > 0 { (next_random(&mut self.rng) % n as u32) as i32 } else { -1 },
                        Motion::ExclusiveRandom => {
                            if n <= 1 {
                                if n == 1 { 0 } else { -1 }
                            } else {
                                let mut r = (next_random(&mut self.rng) % (n as u32 - 1)) as i32;
                                if r >= here as i32 {
                                    r += 1;
                                }
                                r
                            }
                        }
                    };
                    if next < 0 || next as usize >= n {
                        self.active[i].current.until = self.active[i].current.until.min(at);
                    } else if clips[next as usize] == self.active[i].current.clip_start
                        && s.motion != Motion::Random
                        && s.motion != Motion::ExclusiveRandom
                    {
                        // stays on the same clip: it just loops on
                    } else {
                        self.active[i].next = Play {
                            clip_start: clips[next as usize],
                            anchor: at,
                            from: at,
                            until: NEVER,
                            recorded: false,
                            song_from: 0.0,
                        };
                    }
                }
            }
        }

        // this block's passes: each play's loop iterations that touch the block
        let num_active = self.active.len();
        for i in 0..num_active {
            let mut prev = self.active[i].previous.clone();
            self.add_play(song, zone, i, &mut prev, clock, end, song_at, recording, live.as_deref_mut());
            self.active[i].previous = prev;
            let mut cur = self.active[i].current.clone();
            self.add_play(song, zone, i, &mut cur, clock, end, song_at, recording, live.as_deref_mut());
            self.active[i].current = cur;
        }

        let mut any = false;
        if let Some(live) = live.as_deref_mut() {
            for i in 0..self.active.len() {
                let t = &self.active[i];
                if t.track >= 0 && (t.track as usize) < MAX_TRACKS {
                    let view = &live.tracks[t.track as usize];
                    let playing_now = if t.current.clip_start >= 0 && t.current.from <= end { t.current.clip_start } else { -1 };
                    view.playing.store(playing_now, Ordering::Relaxed);
                    view.pending.store(
                        if t.next.clip_start >= 0 {
                            t.next.clip_start
                        } else if t.current.from > end {
                            t.current.clip_start
                        } else {
                            -1
                        },
                        Ordering::Relaxed,
                    );
                    if playing_now >= 0 {
                        if let Some(index) = find_zone_clip(song, zone, t.track, playing_now) {
                            let length = clip_at(song, index).length.max(1) as f64;
                            view.set_progress(((clock - t.current.anchor).max(0.0) % length / length) as f32);
                        }
                    }
                }
            }
        }
        let mut i = 0;
        while i < self.active.len() {
            let t = &self.active[i];
            let idle = t.current.clip_start < 0
                && t.next.clip_start < 0
                && (t.previous.clip_start < 0 || t.previous.until < clock - 1.0);
            let held = t.held;
            let track = t.track;
            let active_now = t.current.clip_start >= 0 || t.next.clip_start >= 0;
            if idle && !held {
                if let Some(live) = live.as_deref_mut() {
                    if track >= 0 && (track as usize) < MAX_TRACKS {
                        live.tracks[track as usize].playing.store(-1, Ordering::Relaxed);
                        live.tracks[track as usize].pending.store(-1, Ordering::Relaxed);
                    }
                }
                self.active.swap_remove(i);
                continue;
            }
            any = any || active_now;
            i += 1;
        }
        if let Some(live) = live {
            live.any_playing.store(any || !self.active.is_empty(), Ordering::Relaxed);
        }
        self.last_clock = end;
        self.last_song = song_at(end);
    }

    #[allow(clippy::too_many_arguments)]
    fn add_play(
        &mut self,
        song: &Song,
        zone: &[i32],
        ti: usize,
        p: &mut Play,
        clock: f64,
        end: f64,
        song_at: impl Fn(f64) -> f64,
        recording: bool,
        mut live: Option<&mut Live>,
    ) {
        if p.clip_start < 0 || p.until < clock - 1.0 || p.from >= end {
            return;
        }
        let track = self.active[ti].track;
        let Some(index) = find_zone_clip(song, zone, track, p.clip_start) else { return };
        let clip = clip_at(song, index).clone();
        if clip.muted || song.is_track_muted(clip.track) {
            return;
        }
        let length = clip.length.max(1) as f64;
        let mut k = ((p.from.max(clock - 1.0) - p.anchor) / length).floor();
        for _guard in 0..4 {
            if self.num_virtual >= Self::MAX_VIRTUAL {
                break;
            }
            let ws = p.anchor + k * length;
            let we = ws + length;
            if ws >= end {
                break;
            }
            let vs = ws.max(p.from);
            let ve = we.min(p.until);
            let pass = k.max(0.0) as i64;
            k += 1.0;
            if ve <= vs || ve < clock - 1.0 {
                continue;
            }
            // recording: a pass becomes a clip of the arrangement once it ends
            if p.recorded && vs >= clock - 1.0e-6 && vs < end {
                p.song_from = song_at(vs);
            }
            if p.recorded && recording && ve >= clock && ve < end && ve > vs {
                if let Some(live) = live.as_deref_mut() {
                    live.recorded.push(RecordedPass {
                        track,
                        clip_start: p.clip_start,
                        song_tick: p.song_from,
                        length: ve - vs,
                        offset: vs - ws,
                    });
                }
            }
            let mut v = VirtualClip { clip: clip.clone(), playlist_index: index as usize, pass };
            v.clip.start = vs.round() as i64;
            v.clip.length = 1.max(ve.round() as i64 - v.clip.start);
            v.clip.offset = clip.offset + (vs - ws).round() as i64;
            if clip.kind == ClipKind::Audio {
                // the fades belong to the clip's own start / end only
                if vs > ws + 0.5 {
                    v.clip.fade_in = 0;
                    v.clip.crossfade_in = 0;
                }
                if ve < we - 0.5 {
                    v.clip.fade_out = 0;
                    v.clip.crossfade_out = 0;
                }
            }
            self.virtuals[self.num_virtual] = v;
            self.num_virtual += 1;
        }
    }
}

/// Resolves a zone clip (track, start) to its playlist index (None = gone).
pub fn find_zone_clip(song: &Song, zone: &[i32], track: i32, clip_start: i64) -> Option<i32> {
    for &i in &zone[first_of_track(song, zone, track)..] {
        let c = clip_at(song, i);
        if c.track != track || c.start > clip_start {
            break;
        }
        if c.start == clip_start {
            return Some(i);
        }
    }
    None
}

/// The zone clips of a track, in order (start ticks), into `out`; returns the count.
pub fn track_zone_clips(song: &Song, zone: &[i32], track: i32, out: &mut [i64; 256]) -> usize {
    let mut n = 0;
    for &i in &zone[first_of_track(song, zone, track)..] {
        let c = clip_at(song, i);
        if c.track != track || n >= out.len() {
            break;
        }
        if n == 0 || out[n - 1] != c.start {
            // (two clips at one place on a track: the first one)
            out[n] = c.start;
            n += 1;
        }
    }
    n
}

/// Recording: turns a pass into a clip copy for the arrangement (the zone clip moved to the song position).
pub fn recorded_clip(song: &Song, pass: &RecordedPass, out: &mut Clip) -> bool {
    let zone = zone_clips(song);
    let Some(index) = find_zone_clip(song, &zone, pass.track, pass.clip_start) else { return false };
    if pass.length < 1.0 {
        return false;
    }
    let clip = clip_at(song, index);
    *out = clip.clone();
    out.start = 0.max(pass.song_tick.round() as i64);
    out.length = 1.max(pass.length.round() as i64);
    out.offset = clip.offset + pass.offset.round() as i64;
    true
}

/// Schedules the Player's passes of this block (after the song), one clip played once where it is.
pub fn schedule_performance(
    song: &Song,
    player: &Player,
    clock: f64,
    num_samples: i32,
    tps: f64,
    out: &mut lynx_core::song::scheduler::EventBuffer,
    index: Option<&lynx_core::song::scheduler::ScheduleIndex>,
    fill: bool,
) {
    if player.virtual_count() == 0 {
        return;
    }
    for i in 0..player.virtual_count() {
        let v = player.virtual_clip(i);
        lynx_core::song::scheduler::schedule_single_clip(
            song,
            &v.clip,
            v.playlist_index,
            clock,
            num_samples,
            tps,
            out,
            index,
            v.pass,
            fill,
        );
    }
    out.sort_by_offset();
}

/// FL's Tools > Macros > Prepare for performance mode: makes room for a launch grid before the song.
pub fn prepare_for_performance(song: &mut Song, count: i32, spacing: i64) {
    use lynx_core::song::chordlane;
    use lynx_core::song::noteedit;
    use lynx_core::song::project::PlayMode;
    use lynx_core::song::sections;
    use lynx_core::song::Marker;

    let count = count.clamp(1, 256);
    let spacing = spacing.max(1);
    let zone = count as i64 * spacing;
    // noteedit::insertTime (clips and markers), then the Sections and Chord lanes
    {
        let mut markers = std::mem::take(song.markers());
        noteedit::insert_time(song.playlist.edit(), &mut markers, 0, zone);
        *song.markers() = markers;
    }
    sections::insert_time(song.sections(), 0, zone);
    chordlane::insert_time(song.chords(), 0, zone);
    for k in 0..count {
        song.add_marker(Marker { tick: k as i64 * spacing, name: (k + 1).to_string(), ..Default::default() });
    }
    song.add_marker(Marker { tick: zone, name: "Start".into(), action: Marker::SONG_START, ..Default::default() });
    song.performance_mode = true;
    song.mode = PlayMode::Song;
}
