//! Port of `src/core/Recorder.h` / `Recorder.cpp`: recording of notes played live into the current pattern, the
//! take placement (punch ranges, Song-mode origin and growth), automation recording, MPE note curves and the
//! note recorder, and Capture MIDI.
//!
//! Boundaries: `scorelog::Entry` (core/ScoreLog.h) and `layoutstyle::Style` (core/LayoutStyle.h) are not in
//! lynx-core yet, so they are the minimal documented views [`ScoreEntry`] and [`LayoutStyle`] here. The automation
//! lane helpers of `PlaylistOps.cpp` (`trackFor` / `ownerTrack` / `addLane`) are ported locally for the same reason.

use std::collections::BTreeMap;

use lynx_core::automodes;
use lynx_core::midicontrols as midictl;
use lynx_core::notecurves::{self, NoteCurveLane, NoteCurvePoint, NoteCurves, NOTE_CURVE_LANE_COUNT};
use lynx_core::song::links::{AutomationLane, PlaylistTrackMode};
use lynx_core::song::pattern::Pattern;
use lynx_core::song::project::PlayMode;
use lynx_core::song::{
    Automation, AutomationPoint, AutomationTarget, AutomationTargetKind, Clip, ClipKind, Marker, Note, PatternEvent,
    PatternEvents, Song, TICKS_PER_STEP,
};
use lynx_core::song::PPQ;

/// `[in, out)` ticks (the C++ `Recorder.h`'s `PunchRange`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PunchRange {
    pub start: i64,
    pub end: i64,
}

// --- recorded events and options -----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecordedEvent {
    pub tick: f64, // absolute transport position (may go past the end of the loop)
    pub channel: i32,
    pub key: i32,
    pub velocity: f32,
    pub on: bool,
    // MPE: a note from an MPE controller carries its own expression into the piano roll
    pub expression: bool,
    pub fine_pitch: f32,
    pub mod_x: f32,
    pub mod_y: f32,
    // MPE stage 2: -1 = a note's "on" / "off"; 0..2 = a NoteCurveLane changed at `tick`
    pub lane: i8,
    pub value: f32,
}

impl Default for RecordedEvent {
    fn default() -> Self {
        Self {
            tick: 0.0,
            channel: 0,
            key: 60,
            velocity: 0.8,
            on: true,
            expression: false,
            fine_pitch: 0.0,
            mod_x: 0.5,
            mod_y: 0.5,
            lane: -1,
            value: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecordMode {
    #[default]
    Overdub,
    Replace,
}

/// What "Blend recorded notes" starts as. A new install starts off, as FL Studio's factory form does.
pub fn starting_record_mode(settings_file_exists: bool, has_saved_blend: bool, saved_blend: bool) -> RecordMode {
    if has_saved_blend {
        if saved_blend { RecordMode::Overdub } else { RecordMode::Replace }
    } else if settings_file_exists {
        RecordMode::Overdub
    } else {
        RecordMode::Replace
    }
}

// --- take placement ------------------------------------------------------------------------------------------------

/// Where an absolute transport position falls within the current pattern.
pub fn pattern_position_for_tick(song: &Song, tick: f64, loop_length: i64) -> i64 {
    let position = 0.0f64.max(tick).floor() as i64;
    if song.mode == PlayMode::Song {
        let song_length = 1.max(song.song_length());
        let in_song = position % song_length; // the song plays in a loop
        for c in song.playlist.iter() {
            if c.kind == ClipKind::Pattern
                && c.pattern == song.current_pattern
                && in_song >= c.start
                && in_song < c.end()
            {
                return clip_pattern_tick(song, c, in_song);
            }
        }
    }
    position % 1.max(loop_length)
}

/// Commits finished notes of a take into `pattern`: starts quantised to `grid` (<= 1: as played; lengths kept).
pub fn commit_take(pattern: &mut Pattern, notes: &[Note], mode: RecordMode, grid: i64, cleared_channels: &mut Vec<i32>) {
    if mode == RecordMode::Replace {
        for n in notes {
            if !cleared_channels.contains(&n.channel) {
                cleared_channels.push(n.channel);
                let channel = n.channel;
                pattern.notes.edit().retain(|o| o.channel != channel);
            }
        }
    }
    let mut notes: Vec<Note> = notes.to_vec();
    if grid > 1 {
        for n in &mut notes {
            n.start = 0.max((n.start + grid / 2) / grid * grid);
        }
    }
    for n in notes {
        pattern.notes.push(n);
    }
    pattern.sort_notes();
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteEnd {
    #[default]
    KeepEnd,
    Quantize,
    KeepLength,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TakeQuantize {
    pub grid: i64, // ticks (<= 1: no grid)
    pub starts: bool,
    pub end: NoteEnd,
    pub step_sequencer: bool,
}

impl Default for TakeQuantize {
    fn default() -> Self {
        Self { grid: 0, starts: true, end: NoteEnd::KeepLength, step_sequencer: false }
    }
}

pub fn quantize_take(notes: &mut [Note], q: &TakeQuantize) {
    let nearest = |t: i64, g: i64| 0.max((t + g / 2) / g * g);
    for n in notes {
        let end = n.start + 1.max(n.length);
        if q.step_sequencer {
            n.start = nearest(n.start, TICKS_PER_STEP);
            n.length = TICKS_PER_STEP;
            continue;
        }
        if q.grid <= 1 {
            continue;
        }
        if q.starts {
            n.start = nearest(n.start, q.grid);
        }
        match q.end {
            NoteEnd::Quantize => n.length = q.grid.max(nearest(end, q.grid) - n.start),
            NoteEnd::KeepEnd => n.length = 1.max(end - n.start),
            NoteEnd::KeepLength => {}
        }
    }
}

pub fn commit_take_q(
    pattern: &mut Pattern,
    notes: &mut [Note],
    mode: RecordMode,
    q: &TakeQuantize,
    cleared_channels: &mut Vec<i32>,
) {
    quantize_take(notes, q);
    commit_take(pattern, notes, mode, 0, cleared_channels);
}

/// FL's record menu "Disarm on stop".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecordOffOnStop {
    pub recorded_while_playing: bool,
}

impl RecordOffOnStop {
    /// Called with the transport's state; true = switch recording off now.
    pub fn update(&mut self, playing: bool, recording: bool, enabled: bool) -> bool {
        if !recording {
            self.recorded_while_playing = false;
            return false;
        }
        if playing {
            self.recorded_while_playing = true;
            return false;
        }
        let stopped = self.recorded_while_playing;
        self.recorded_while_playing = false;
        stopped && enabled
    }
}

/// The Playlist's "Start recording" markers open a range and the next "Stop recording" closes it.
pub fn punch_ranges(markers: &[Marker]) -> Vec<PunchRange> {
    let mut sorted: Vec<&Marker> =
        markers.iter().filter(|m| m.action == Marker::PUNCH_IN || m.action == Marker::PUNCH_OUT).collect();
    sorted.sort_by_key(|m| m.tick); // stable
    let mut out = Vec::new();
    let mut open_at: i64 = -1;
    let mut any = false;
    for m in sorted {
        if m.action == Marker::PUNCH_IN {
            if open_at < 0 {
                open_at = m.tick;
            }
        } else if open_at >= 0 || !any {
            // a stop with no start before it: from the song start
            let from = if open_at >= 0 { open_at } else { 0 };
            if m.tick > from {
                out.push(PunchRange { start: from, end: m.tick });
            }
            open_at = -1;
        }
        any = true;
    }
    if open_at >= 0 {
        out.push(PunchRange { start: open_at, end: i64::MAX / 4 });
    }
    if out.is_empty() && any {
        // only markers that open and close nothing: an empty range (nothing recorded)
        out.push(PunchRange { start: 0, end: 0 });
    }
    out
}

pub fn in_punch_ranges(ranges: &[PunchRange], tick: f64) -> bool {
    if ranges.is_empty() {
        return true;
    }
    ranges.iter().any(|r| tick >= r.start as f64 && tick < r.end as f64)
}

/// The parts of a recorded audio clip `[start, start + length)` inside the ranges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipPart {
    pub start: i64,
    pub length: i64,
    pub offset: i64,
}

pub fn punch_parts(ranges: &[PunchRange], start: i64, length: i64, offset: i64) -> Vec<ClipPart> {
    if ranges.is_empty() {
        return vec![ClipPart { start, length, offset }];
    }
    let mut out = Vec::new();
    let end = start + length;
    for r in ranges {
        let from = start.max(r.start);
        let to = end.min(r.end);
        if to > from {
            out.push(ClipPart { start: from, length: to - from, offset: offset + (from - start) });
        }
    }
    out
}

/// Song mode: makes sure a clip of `pattern` plays at `tick`. True when a clip was added.
pub fn place_pattern_clip_at(song: &mut Song, pattern: i32, tick: i64) -> bool {
    if pattern < 0 || pattern as usize >= song.patterns.len() {
        return false;
    }
    let tick = tick.max(0);
    if song.playlist.iter().any(|c| c.kind == ClipKind::Pattern && c.pattern == pattern && tick >= c.start && tick < c.end()) {
        return false;
    }
    let bar = song.bar_at(tick);
    let clip = Clip {
        kind: ClipKind::Pattern,
        pattern,
        start: bar.tick,
        length: song.patterns[pattern as usize].effective_length(song.meter()),
        track: pattern_clip_track(song, bar.tick),
        ..Default::default()
    };
    song.playlist.push(clip);
    true
}

/// The Playlist track such a clip starting at `start` goes to.
pub fn pattern_clip_track(song: &Song, start: i64) -> i32 {
    // the first track with nothing from the clip's start on, a clip ending right there included
    let mut track = 0;
    loop {
        let busy = song.playlist.iter().any(|c| c.track == track && c.end() >= start);
        if !busy {
            return track;
        }
        track += 1;
    }
}

fn current_pattern_clip_at(song: &Song, tick: i64) -> Option<&Clip> {
    let mut found = None;
    for c in song.playlist.iter() {
        if c.kind == ClipKind::Pattern && c.pattern == song.current_pattern && tick >= c.start && tick < c.end() {
            found = Some(c);
        }
    }
    found
}

fn in_current_pattern_clip(song: &Song, tick: i64) -> bool {
    current_pattern_clip_at(song, tick).is_some()
}

/// Where a take played at song `tick` inside clip `c` lands in its pattern.
pub fn clip_pattern_tick(_song: &Song, c: &Clip, tick: i64) -> i64 {
    tick - c.start + c.offset
}

pub fn clip_loop_length(song: &Song, c: &Clip) -> i64 {
    if !lynx_core::song::stretched_clips_loop() || c.pattern < 0 || c.pattern as usize >= song.patterns.len() {
        return 0;
    }
    let length = song.patterns[c.pattern as usize].effective_length(song.meter());
    if length > 0 && c.offset + c.length > length { length } else { 0 }
}

pub fn pattern_content_length(song: &Song, pattern: i32) -> i64 {
    if pattern < 0 || pattern as usize >= song.patterns.len() {
        return 0;
    }
    let p = &song.patterns[pattern as usize];
    let mut end = 0;
    for n in p.notes.iter() {
        end = end.max(n.start + 1.max(n.length));
    }
    if end <= 0 {
        return 0;
    }
    let bar = song.bar_ticks();
    ((end + bar - 1) / bar * bar).min(1.max(p.effective_length(song.meter())))
}

/// The hybrid fold rule: with stretched pattern clips, a take into a looping clip folds only inside the content.
pub fn folded_take_tick(t: i64, lp: i64, content: i64) -> i64 {
    if lp > 0 && content > 0 && t >= lp && t % lp < content { t % lp } else { t }
}

pub fn take_origin_for(song: &Song, tick: i64, from_clip: Option<&mut bool>) -> i64 {
    let tick = tick.max(0);
    if let Some(c) = current_pattern_clip_at(song, tick) {
        if let Some(f) = from_clip {
            *f = true;
        }
        return c.start - c.offset;
    }
    if let Some(f) = from_clip {
        *f = false;
    }
    let mut origin = song.bar_at(tick).tick;
    // a loop region plays over and over: its notes keep one origin, the bar the region starts in
    if song.has_loop() && tick >= song.loop_start && tick < song.loop_end {
        origin = origin.min(song.bar_at(song.loop_start).tick);
    }
    origin
}

/// Where a note played at song position `tick` goes in the current pattern.
pub fn song_note_position(song: &Song, tick: i64, origin: i64) -> i64 {
    let tick = tick.max(0);
    if let Some(c) = current_pattern_clip_at(song, tick) {
        return 0.max(clip_pattern_tick(song, c, tick));
    }
    let mut local = tick - origin.max(0);
    if local < 0 {
        // played after the song (or the loop region) went back to its start: the take goes on after it
        local += if song.has_loop() { song.loop_end - song.loop_start } else { 1.max(song.song_length()) };
    }
    0.max(local)
}

/// After a batch of a Song-mode take was committed: grows a set-length pattern by whole bars and the take's clip.
pub fn grow_for_song_take(song: &mut Song, pattern: i32, origin: i64, reach: i64, notes: &[Note]) -> bool {
    if pattern < 0 || pattern as usize >= song.patterns.len() || notes.is_empty() || origin < 0 {
        return false;
    }
    let mut changed = false;
    let mut last_start: i64 = -1;
    for n in notes {
        last_start = last_start.max(n.start);
    }
    let bar = song.bar_ticks();
    {
        let p = &mut song.patterns[pattern as usize];
        // a set length grows by whole bars to the notes recorded past it
        if p.length_ticks > 0 && last_start >= p.length_ticks {
            p.length_ticks = (last_start / bar + 1) * bar;
            changed = true;
        }
    }
    if reach < origin {
        return changed;
    }
    let last_song = reach;
    let covered = song.playlist.iter().any(|c| {
        c.kind == ClipKind::Pattern && c.pattern == pattern && last_song >= c.start && last_song < c.end()
    });
    if covered {
        return changed;
    }
    let mut take: Option<usize> = None;
    for i in 0..song.playlist.size() {
        let c = &song.playlist[i];
        if c.kind == ClipKind::Pattern
            && c.pattern == pattern
            && c.start - c.offset == origin
            && c.start <= last_song
            && take.is_none_or(|t| c.end() > song.playlist[t].end())
        {
            take = Some(i);
        }
    }
    let Some(take) = take else { return changed };
    let last_bar = song.bar_at(last_song);
    let effective = song.patterns[pattern as usize].effective_length(song.meter());
    let end = (last_bar.tick + 1.max(last_bar.length)).max(origin + effective);
    if end > song.playlist[take].end() {
        song.playlist[take].length = end - song.playlist[take].start;
        changed = true;
    }
    changed
}

/// One batch of a take's finished notes into the song, as `AudioEngine::updateRecording` commits it.
#[allow(clippy::too_many_arguments)]
pub fn commit_note_batch(
    song: &mut Song,
    recorder: &NoteRecorder,
    mut notes: Vec<Note>,
    mode: RecordMode,
    q: &TakeQuantize,
    cleared_channels: &mut Vec<i32>,
    place_clip: bool,
    first_batch: bool,
) {
    let pattern = song.current_pattern;
    if pattern < 0 || pattern as usize >= song.patterns.len() || notes.is_empty() {
        return;
    }
    quantize_take(&mut notes, q);
    // a note folded into the loop and quantised onto the loop's end goes to its start
    if song.mode == PlayMode::Song && recorder.origin_from_clip() && recorder.fold_loop() > 0 && recorder.fold_content() > 0 {
        for n in &mut notes {
            if n.start == recorder.fold_loop() {
                n.start = 0;
            }
        }
    }
    commit_take(&mut song.patterns[pattern as usize], &notes, mode, 0, cleared_channels);
    if song.mode != PlayMode::Song || recorder.song_origin() < 0 {
        return;
    }
    if place_clip && first_batch && !recorder.origin_from_clip() {
        place_pattern_clip_at(song, pattern, recorder.song_origin());
    }
    grow_for_song_take(song, pattern, recorder.song_origin(), recorder.origin_reach(), &notes);
}

// --- live note timing and the count-in catch ----------------------------------------------------------------------

/// The audio clock as the last audio callback left it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LiveClock {
    pub tick: f64,
    pub time_ms: f64,
    pub ticks_per_ms: f64,
    pub running: bool,
}

/// The musical position of an event stamped at `event_ms`, moved back by `compensation_ms`.
pub fn live_tick_at(clock: &LiveClock, event_ms: f64, compensation_ms: f64) -> f64 {
    if !clock.running || clock.ticks_per_ms <= 0.0 {
        return clock.tick;
    }
    // (a time stamp from another clock or a stale queue: at most a quarter second either way)
    let elapsed = (event_ms - clock.time_ms).clamp(-250.0, 250.0);
    clock.tick + (elapsed - compensation_ms.max(0.0)) * clock.ticks_per_ms
}

/// The pattern-loop wrap for a count-in of `count_in` ticks over a pattern loop of `loop_length`.
pub fn count_in_wrap(count_in: i64, loop_length: i64) -> i64 {
    let lp = 1.max(loop_length);
    1.max((count_in.max(0) + lp - 1) / lp) * lp
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    pub channel: i32,
    pub key: i32,
    pub shift: f64, // how far its note-on was moved
    pub wrapped: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CountInCatch {
    pub start: i64,
    pub window: i64,
    pub song_mode: bool,
    pub wrap: i64,
    pub moved: Vec<Moved>,
}

impl Default for CountInCatch {
    fn default() -> Self {
        Self { start: -1, window: 0, song_mode: true, wrap: 0, moved: Vec::new() }
    }
}

/// Applies the catch to an event of the take (its tick in place); false = the event is dropped.
pub fn catch_early_note(e: &mut RecordedEvent, c: &mut CountInCatch) -> bool {
    if c.start < 0 {
        return true;
    }
    let found = c.moved.iter().position(|m| m.channel == e.channel && m.key == e.key);
    let start = c.start as f64;
    if e.on {
        if let Some(i) = found {
            // a repeated note-on: the previous one's move is over
            c.moved.remove(i);
        }
        if e.tick >= start {
            return true;
        }
        if e.tick >= start - c.window.max(0) as f64 {
            c.moved.push(Moved { channel: e.channel, key: e.key, shift: start - e.tick, wrapped: false });
            e.tick = start;
            return true;
        }
        if c.song_mode {
            return e.tick >= 0.0; // its real song position (nothing before the song start)
        }
        let wrap = 1.max(c.wrap) as f64;
        c.moved.push(Moved { channel: e.channel, key: e.key, shift: wrap, wrapped: true });
        e.tick += wrap;
        return true;
    }
    // a release: follows its note-on's move
    let Some(m) = found.map(|i| c.moved[i]) else { return true };
    if e.tick < start {
        e.tick += m.shift; // released before the start: the played length
    } else if m.wrapped {
        e.tick = start + 1.max(c.wrap) as f64; // held over the start: to the loop's end
    }
    c.moved.retain(|x| !(x.channel == e.channel && x.key == e.key));
    true
}

/// Length of a count-in of `bars` bars at the song position `tick`.
pub fn count_in_length(song: &Song, bars: i32, tick: i64) -> i64 {
    bars.max(0) as i64 * 1.max(song.bar_at(tick.max(0)).length)
}

// --- automation recording ------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RecordedValue {
    pub tick: f64,
    pub value: f32, // 0..1
}

/// One parameter's part of a take.
#[derive(Clone, Debug, PartialEq)]
pub struct AutomationWrite {
    pub target: AutomationTarget,
    pub name: String,           // for a new automation
    pub automation: i32,        // in/out: the automation this take writes (song mode)
    pub last_local: i64,        // in/out: the last point written
    pub created_by_take: bool,  // in/out
    pub had_curve: bool,        // in/out (Touch)
    pub return_value: f32,      // in/out (Touch)
}

impl Default for AutomationWrite {
    fn default() -> Self {
        Self {
            target: AutomationTarget::default(),
            name: String::new(),
            automation: -1,
            last_local: -1,
            created_by_take: false,
            had_curve: false,
            return_value: -1.0,
        }
    }
}

fn nearest_on_grid(t: i64, grid: i64) -> i64 {
    if grid > 1 { 0.max((t + grid / 2) / grid * grid) } else { t }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct LocalPoint {
    tick: i64,
    value: f32,
}

fn forward_runs(points: &[LocalPoint]) -> Vec<Vec<LocalPoint>> {
    let mut runs: Vec<Vec<LocalPoint>> = Vec::new();
    for p in points {
        if runs.last().is_none_or(|r| p.tick < r.last().unwrap().tick) {
            runs.push(Vec::new());
        }
        let run = runs.last_mut().unwrap();
        if let Some(last) = run.last_mut().filter(|l| l.tick == p.tick) {
            last.value = p.value; // one value per tick: the last one
        } else {
            run.push(*p);
        }
    }
    runs
}

fn same_value(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.0e-6
}

/// The song position of a recorded transport position (song mode loops over the loop region or the whole song).
pub fn song_tick_for_recorded(song: &Song, tick: f64, linear: bool) -> i64 {
    let mut t = 0.0f64.max(tick).floor() as i64;
    if linear && !song.has_loop() {
        return t;
    }
    if song.has_loop() {
        if t >= song.loop_end {
            t = song.loop_start + (t - song.loop_start) % 1.max(song.loop_end - song.loop_start);
        }
        return t;
    }
    if let length = song.song_length() {
        if length > 0 {
            t %= length;
        }
    }
    t
}

/// Removes the points between two of the same value (no change of the curve) in `[from, to]`.
pub fn thin_automation(points: &mut Vec<AutomationPoint>, from: i64, to: i64) {
    let mut i = 1;
    while i + 1 < points.len() {
        let p = points[i];
        if p.tick >= from
            && p.tick <= to
            && same_value(points[i - 1].value, p.value)
            && same_value(points[i + 1].value, p.value)
            && points[i - 1].tension == 0.0
            && p.tension == 0.0
            && points[i - 1].mode == 0
            && p.mode == 0
        {
            points.remove(i);
        } else {
            i += 1;
        }
    }
}

/// While recording goes on (song mode): the take's own clip reaches the playhead at `tick`.
pub fn grow_take_clip(song: &mut Song, w: &AutomationWrite, tick: i64, finished: bool) {
    if !w.created_by_take || w.automation < 0 {
        return;
    }
    for i in 0..song.playlist.size() {
        let c = &song.playlist[i];
        if c.kind == ClipKind::Automation && c.automation == w.automation {
            if tick <= c.start {
                return;
            }
            let mut end = c.end().max(tick);
            if finished {
                let bar = song.bar_at(c.start.max(end - 1));
                end = end.max(bar.tick + 1.max(bar.length));
            }
            song.playlist[i].length = end - song.playlist[i].start;
            return;
        }
    }
}

/// Song mode: writes a take's points into the automation clip playing there (or a new one).
pub fn commit_automation_points(song: &mut Song, w: &mut AutomationWrite, points: &[RecordedValue], grid: i64, linear: bool) {
    let ticks: Vec<LocalPoint> = points
        .iter()
        .map(|p| LocalPoint { tick: nearest_on_grid(song_tick_for_recorded(song, p.tick, linear), grid), value: p.value.clamp(0.0, 1.0) })
        .collect();

    for run in forward_runs(&ticks) {
        let (t0, t1) = (run[0].tick, run[run.len() - 1].tick);
        let covers = |song: &Song, i: usize, own: bool| {
            let c = &song.playlist[i];
            c.kind == ClipKind::Automation && c.start <= t0 && (own || t0 < c.end())
        };

        // the clip to write into: the one this take writes, else a clip of the parameter playing there, else a new one
        let mut clip_index: i32 = -1;
        for i in 0..song.playlist.size() {
            if song.playlist[i].automation == w.automation && w.automation >= 0 && covers(song, i, w.created_by_take) {
                clip_index = i as i32;
            }
        }
        if clip_index < 0 {
            for i in 0..song.playlist.size() {
                let c = &song.playlist[i];
                if covers(song, i, false)
                    && c.automation >= 0
                    && (c.automation as usize) < song.automations.size()
                    && song.automations[c.automation as usize].target == w.target
                    && !song.automations[c.automation as usize].is_live()
                {
                    clip_index = i as i32;
                }
            }
        }
        if clip_index >= 0 && song.playlist[clip_index as usize].automation != w.automation {
            w.automation = song.playlist[clip_index as usize].automation;
            w.created_by_take = false;
            w.last_local = -1;
        }
        if clip_index < 0 {
            let a = Automation { name: w.name.clone(), target: w.target, ..Default::default() };
            song.automations.push(a);
            let bar = song.bar_at(t0);
            let mut clip = Clip {
                kind: ClipKind::Automation,
                automation: song.automations.size() as i32 - 1,
                start: bar.tick,
                length: 1.max(bar.length),
                ..Default::default()
            };
            // the first track with nothing from the clip's start on
            let mut track = 0;
            loop {
                if !song.playlist.iter().any(|c| c.track == track && c.end() > clip.start) {
                    clip.track = track;
                    break;
                }
                track += 1;
            }
            song.playlist.push(clip);
            clip_index = song.playlist.size() as i32 - 1;
            w.automation = song.playlist[clip_index as usize].automation;
            w.created_by_take = true;
            w.last_local = -1;
        }

        if w.created_by_take && t1 >= song.playlist[clip_index as usize].end() {
            // the take's own clip grows by bars
            let bar = song.bar_at(t1);
            let clip = &mut song.playlist[clip_index as usize];
            clip.length = (t1 + 1).max(bar.tick + 1.max(bar.length)) - clip.start;
        }

        let automation = song.playlist[clip_index as usize].automation as usize;
        let (clip_start, clip_end, clip_offset) = {
            let c = &song.playlist[clip_index as usize];
            (c.start, c.end(), c.offset)
        };
        let fresh: Vec<AutomationPoint> = run
            .iter()
            .filter(|p| p.tick >= clip_start && p.tick < clip_end) // an existing clip is not stretched
            .map(|p| AutomationPoint { tick: p.tick - clip_start + clip_offset, value: p.value, tension: 0.0, mode: 0 })
            .collect();
        write_recorded_stretch(&mut song.automations[automation], fresh, w);
    }
}

/// The points of one batch of a gesture into automation `a`.
pub fn write_recorded_stretch(a: &mut Automation, fresh: Vec<AutomationPoint>, w: &mut AutomationWrite) {
    if fresh.is_empty() {
        return;
    }
    let mut fresh = fresh;
    // a hand move sampled about 30 times a second is kept as the few points that draw the same curve
    thin_recorded_curve(&mut fresh, RECORD_THIN_TOLERANCE);

    let (l0, l1) = (fresh[0].tick, fresh[fresh.len() - 1].tick);
    let continuing = w.last_local >= 0 && w.last_local < l0;
    let from = if continuing { w.last_local + 1 } else { l0 };
    let has_before = a.points.iter().any(|p| p.tick < from);
    let has_after = a.points.iter().any(|p| p.tick > l1 + 1);
    let old_at_from = a.value_at(from as f64 - 1.0);
    let old_after = a.value_at(l1 as f64 + 1.0);
    if !continuing {
        // (round 190pa: what Touch glides back to)
        w.had_curve = !a.points.is_empty();
    }
    w.return_value = old_after;

    // what lay under the gesture is replaced; the curve before and after it stays
    a.points.edit().retain(|p| !(p.tick >= from && p.tick <= l1 + 1));
    if !continuing && has_before && from > 0 {
        a.points.push(AutomationPoint { tick: from - 1, value: old_at_from, tension: 0.0, mode: 0 });
    }
    for p in fresh {
        a.points.push(p);
    }
    if has_after {
        a.points.push(AutomationPoint { tick: l1 + 1, value: old_after, tension: 0.0, mode: 0 });
    }
    a.points.edit().sort_by_key(|p| p.tick); // stable
    let points = a.points.edit();
    thin_automation(points, from, l1);
    w.last_local = l1;
}

/// One frame of a take for one touched control (every layout).
pub fn automation_take_frame(
    mode: i32,
    held: bool,
    ms_since_move: f64,
    tick: f64,
    value: f32,
    take_start: f64,
    started: &mut bool,
    pending: &mut Vec<RecordedValue>,
) -> bool {
    let m = automodes::from_int(mode);
    if !automodes::still_writing(m, held, ms_since_move) {
        return false;
    }
    if automodes::writes_from_start(m) && !*started && take_start >= 0.0 && take_start < tick {
        pending.push(RecordedValue { tick: take_start, value });
    }
    *started = true;
    pending.push(RecordedValue { tick, value });
    true
}

/// Touch: the stretch just written glides back to the curve that was there over `ticks`.
pub fn glide_back_to_curve(a: &mut Automation, w: &AutomationWrite, ticks: i64) -> bool {
    if w.last_local < 0 || !w.had_curve || ticks <= 1 {
        return false;
    }
    let t0 = w.last_local;
    let target = t0 + ticks;
    // the curve that was there: the points after the stretch's return point are the old ones
    let later = a.points.iter().any(|p| p.tick > t0 + 1);
    let value = if later { a.value_at(target as f64) } else { w.return_value };
    if value < 0.0 {
        return false;
    }
    a.points.edit().retain(|p| !(p.tick > t0 && p.tick <= target));
    a.points.push(AutomationPoint { tick: target, value: value.clamp(0.0, 1.0), tension: 0.0, mode: 0 });
    a.points.edit().sort_by_key(|p| p.tick);
    true
}

pub const RECORD_THIN_TOLERANCE: f32 = 1.0 / 512.0;

/// Ramer-Douglas-Peucker along the value axis.
pub fn thin_recorded_curve(points: &mut Vec<AutomationPoint>, tolerance: f32) {
    if points.len() < 3 || tolerance <= 0.0 {
        return;
    }
    let n = points.len();
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut spans = vec![(0usize, n - 1)];
    while let Some((a, b)) = spans.pop() {
        if b <= a + 1 {
            continue;
        }
        let (pa, pb) = (points[a], points[b]);
        let span = (pb.tick - pa.tick) as f64;
        let mut worst = 0.0;
        let mut at = a;
        for i in a + 1..b {
            let f = if span > 0.0 { (points[i].tick - pa.tick) as f64 / span } else { 0.0 };
            let line = pa.value as f64 + f * (pb.value - pa.value) as f64;
            let d = (points[i].value as f64 - line).abs();
            if d > worst {
                worst = d;
                at = i;
            }
        }
        if worst > tolerance as f64 {
            keep[at] = true;
            spans.push((a, at));
            spans.push((at, b));
        }
    }
    let mut out = 0;
    for i in 0..n {
        if keep[i] {
            points[out] = points[i];
            out += 1;
        }
    }
    points.truncate(out);
}

/// True for a target written as pattern events: a channel's parameter, not a controller's MIDI param.
pub fn records_as_pattern_events(t: &AutomationTarget) -> bool {
    t.kind == AutomationTargetKind::ChannelParam && !midictl::is_midi_param(t.param)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutomationDestination {
    #[default]
    AutomationClip,
    PatternEvents,
    Lane,
}

/// The main window's layout style (core/LayoutStyle.h): a documented boundary until it is in lynx-core.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayoutStyle {
    #[default]
    Pattern,
    ClipLaunch,
    Simple,
}

pub fn recorded_automation_destination(song_mode: bool, style: LayoutStyle, t: &AutomationTarget) -> AutomationDestination {
    if !song_mode {
        return AutomationDestination::PatternEvents;
    }
    match style {
        LayoutStyle::ClipLaunch => AutomationDestination::Lane,
        LayoutStyle::Pattern if records_as_pattern_events(t) => AutomationDestination::PatternEvents,
        _ => AutomationDestination::AutomationClip,
    }
}

// --- the autolanes helpers of PlaylistOps.cpp (not in lynx-core yet) ------------------------------------------------

fn lane_for(song: &Song, track: i32, target: &AutomationTarget) -> i32 {
    if track < 0 || track as usize >= song.playlist_tracks.len() {
        return -1;
    }
    for l in &song.playlist_tracks[track as usize].lanes {
        if l.automation >= 0
            && (l.automation as usize) < song.automations.size()
            && song.automations[l.automation as usize].target == *target
        {
            return l.automation;
        }
    }
    -1
}

pub fn lane_owner_track(song: &Song, automation: i32) -> i32 {
    for t in 0..song.playlist_tracks.len() {
        if song.playlist_tracks[t].lanes.iter().any(|l| l.automation == automation) {
            return t as i32;
        }
    }
    -1
}

pub fn lane_track_for(song: &Song, target: &AutomationTarget) -> i32 {
    for t in 0..song.playlist_tracks.len() as i32 {
        if lane_for(song, t, target) >= 0 {
            return t;
        }
    }
    let (mut channel, mut insert) = (-1, -1);
    match target.kind {
        AutomationTargetKind::ChannelVolume
        | AutomationTargetKind::ChannelPan
        | AutomationTargetKind::ChannelParam
        | AutomationTargetKind::ChannelAdjust => {
            channel = target.index;
            if channel >= 0 && (channel as usize) < song.channels.size() {
                insert = song.channels[channel as usize].mixer_track;
            }
        }
        AutomationTargetKind::MixerVolume
        | AutomationTargetKind::MixerPan
        | AutomationTargetKind::EffectParam
        | AutomationTargetKind::EffectMix
        | AutomationTargetKind::MixerSend => insert = target.index,
        _ => {}
    }
    if channel >= 0 {
        for t in 0..song.playlist_tracks.len() {
            let tr = &song.playlist_tracks[t];
            if tr.mode == PlaylistTrackMode::Instrument && tr.channel == channel {
                return t as i32;
            }
        }
    }
    if insert > 0 {
        for t in 0..song.playlist_tracks.len() {
            let tr = &song.playlist_tracks[t];
            if tr.mode != PlaylistTrackMode::Unassigned && tr.mixer_track == insert {
                return t as i32;
            }
        }
    }
    for t in 0..500 {
        if t < song.playlist_tracks.len() as i32 && !song.playlist_tracks[t as usize].lanes.is_empty() {
            continue;
        }
        if !song.playlist.iter().any(|c| c.track == t) {
            return t;
        }
    }
    0
}

pub fn add_lane(song: &mut Song, track: i32, target: AutomationTarget, name: &str, value: f32) -> i32 {
    if !(0..500).contains(&track) {
        return -1;
    }
    if let existing = lane_for(song, track, &target) {
        if existing >= 0 {
            return existing;
        }
    }
    if song.playlist_tracks.len() <= track as usize {
        song.playlist_tracks.resize(track as usize + 1, Default::default());
    }
    let bar = song.bar_ticks();
    let end = (bar * 4).max(if song.playlist.is_empty() { 0 } else { song.song_length() });
    let a = Automation {
        name: name.to_string(),
        target,
        points: lynx_core::cowvector::CowVector::from_vec(vec![
            AutomationPoint { tick: 0, value, tension: 0.0, mode: 0 },
            AutomationPoint { tick: end, value, tension: 0.0, mode: 0 },
        ]),
        ..Default::default()
    };
    song.automations.push(a);
    let index = song.automations.size() as i32 - 1;
    song.playlist_tracks[track as usize].lanes.push(AutomationLane { automation: index, height: 0 });
    song.playlist_tracks[track as usize].lanes_folded = false;
    index
}

/// Live's Arrangement automation: into the automation lane of the parameter under its track, in song time.
pub fn commit_lane_points(song: &mut Song, w: &mut AutomationWrite, points: &[RecordedValue], grid: i64, linear: bool) {
    let ticks: Vec<LocalPoint> = points
        .iter()
        .map(|p| LocalPoint { tick: nearest_on_grid(song_tick_for_recorded(song, p.tick, linear), grid), value: p.value.clamp(0.0, 1.0) })
        .collect();
    for run in forward_runs(&ticks) {
        let mut automation = w.automation;
        if automation < 0
            || automation as usize >= song.automations.size()
            || lane_owner_track(song, automation) < 0
        {
            let track = lane_track_for(song, &w.target);
            let before = song.automations.size();
            automation = add_lane(song, track, w.target, &w.name.clone(), run[0].value);
            if automation < 0 {
                continue;
            }
            if song.automations.size() > before {
                // (made now: no flat line of its own)
                song.automations[automation as usize].points.clear();
            }
            if automation != w.automation {
                w.last_local = -1;
            }
            w.automation = automation;
            w.created_by_take = false;
        }
        let fresh: Vec<AutomationPoint> =
            run.iter().map(|p| AutomationPoint { tick: p.tick, value: p.value, tension: 0.0, mode: 0 }).collect();
        write_recorded_stretch(&mut song.automations[automation as usize], fresh, w);
    }
}

/// Pattern mode: into `pattern`'s event lane for the target (one event per tick; held until the next one).
pub fn commit_event_points(
    song: &mut Song,
    pattern_index: i32,
    w: &mut AutomationWrite,
    points: &[RecordedValue],
    loop_length: i64,
    grid: i64,
) {
    if pattern_index < 0 || pattern_index as usize >= song.patterns.len() || points.is_empty() {
        return;
    }
    let lp = 1.max(loop_length);
    let ticks: Vec<LocalPoint> = points
        .iter()
        .map(|p| LocalPoint {
            tick: nearest_on_grid(pattern_position_for_tick(song, p.tick, lp), grid) % lp,
            value: p.value.clamp(0.0, 1.0),
        })
        .collect();
    write_event_runs(song, pattern_index, w, &ticks, lp);
}

/// Live's clip envelopes: into the event lane of `pattern`, in the clip's own positions.
pub fn commit_clip_envelope_points(
    song: &mut Song,
    pattern_index: i32,
    w: &mut AutomationWrite,
    local_points: &[RecordedValue],
    length: i64,
    grid: i64,
) {
    if pattern_index < 0 || pattern_index as usize >= song.patterns.len() || local_points.is_empty() {
        return;
    }
    let length = 1.max(length);
    let ticks: Vec<LocalPoint> = local_points
        .iter()
        .map(|p| {
            let t = 0.0f64.max(p.tick).floor() as i64;
            LocalPoint { tick: nearest_on_grid(t % length, grid) % length, value: p.value.clamp(0.0, 1.0) }
        })
        .collect();
    write_event_runs(song, pattern_index, w, &ticks, length);
}

fn write_event_runs(song: &mut Song, pattern_index: i32, w: &mut AutomationWrite, ticks: &[LocalPoint], loop_length: i64) {
    let pattern = &mut song.patterns[pattern_index as usize];
    let mut lane = pattern.events.iter().position(|e| e.target == w.target);
    if lane.is_none() {
        pattern.events.push(PatternEvents { target: w.target, events: Vec::new() });
        lane = Some(pattern.events.len() - 1);
        w.last_local = -1;
    }
    let lane = lane.unwrap();

    for run in forward_runs(ticks) {
        let (l0, l1) = (run[0].tick, run[run.len() - 1].tick);
        let continuing = w.last_local >= 0 && w.last_local < l0;
        let from = if continuing { w.last_local + 1 } else { l0 };
        // the value that held after the gesture before it was recorded
        let old_after = pattern.events[lane].value_at(l1 as f64 + 1.0);
        let events = &mut pattern.events[lane].events;
        let held_before = events.iter().any(|e| e.tick < from);
        let next_old = events.iter().find(|e| e.tick > l1 + 1).copied();
        let restore = held_before && next_old.is_none_or(|e| e.tick > l1 + 1);

        events.retain(|e| !(e.tick >= from && e.tick <= l1 + 1));
        for p in &run {
            events.push(PatternEvent { tick: p.tick, value: p.value });
        }
        if restore && l1 + 1 < loop_length {
            events.push(PatternEvent { tick: l1 + 1, value: old_after });
        }
        events.sort_by_key(|e| e.tick); // stable
        // steps: an event that repeats the value before it changes nothing
        let mut i = 1;
        while i < events.len() {
            if events[i].tick >= from && events[i].tick <= l1 && same_value(events[i].value, events[i - 1].value) {
                events.remove(i);
            } else {
                i += 1;
            }
        }
        w.last_local = l1;
    }
}

// --- NoteRecorder --------------------------------------------------------------------------------------------------

const MAX_TAKE_POINTS: usize = 20000; // per lane of one held note

#[derive(Clone, Debug, Default)]
struct Held {
    tick: f64,
    velocity: f32,
    expression: bool,
    fine_pitch: f32,
    mod_x: f32,
    mod_y: f32,
    curve: [Vec<NoteCurvePoint>; NOTE_CURVE_LANE_COUNT],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    pub notes: Vec<Note>,
    pub origin: i64,
    pub reach: i64,
    pub from_clip: bool,
}

#[derive(Clone, Debug, Default)]
pub struct NoteRecorder {
    active: bool,
    linear: bool,
    pattern_origin: f64,
    lp: i64,
    origin: i64,
    reach: i64,
    from_clip: bool,
    take_fold_loop: i64,
    take_fold_content: i64,
    held: BTreeMap<(i32, i32), Held>,
    finished: Vec<Note>,
}

impl NoteRecorder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a take; `loop_length` = the pattern loop length at its start.
    pub fn begin(&mut self, loop_length: i64) {
        self.active = true;
        self.linear = false;
        self.pattern_origin = -1.0;
        self.lp = 1.max(loop_length);
        self.origin = -1;
        self.reach = -1;
        self.from_clip = false;
        self.take_fold_loop = 0;
        self.take_fold_content = 0;
        self.held.clear();
    }
    pub fn is_active(&self) -> bool {
        self.active
    }
    /// Song mode: the song plays on past its end while the take records.
    pub fn set_linear(&mut self, on: bool) {
        self.linear = on;
    }
    /// Pattern mode, Loop record off: the notes go at their distance from this transport tick.
    pub fn set_pattern_origin(&mut self, tick: f64) {
        self.pattern_origin = tick;
    }
    pub fn pattern_origin(&self) -> f64 {
        self.pattern_origin
    }
    pub fn song_origin(&self) -> i64 {
        self.origin
    }
    pub fn origin_from_clip(&self) -> bool {
        self.from_clip
    }
    pub fn origin_reach(&self) -> i64 {
        self.reach
    }
    pub fn fold_loop(&self) -> i64 {
        self.take_fold_loop
    }
    pub fn fold_content(&self) -> i64 {
        self.take_fold_content
    }

    fn song_tick(&self, song: &Song, tick: f64) -> i64 {
        let position = 0.0f64.max(tick).floor() as i64;
        if self.linear || song.has_loop() {
            return position;
        }
        position % 1.max(song.song_length())
    }

    /// Delivers an event; the "off" of a held note goes to `take_finished`.
    pub fn add(&mut self, song: &Song, e: &RecordedEvent) {
        if !self.active {
            return;
        }
        if e.lane >= 0 {
            // MPE stage 2: a held MPE note's bend / timbre / pressure moved
            if e.lane as usize >= NOTE_CURVE_LANE_COUNT {
                return;
            }
            let Some(h) = self.held.get_mut(&(e.channel, e.key)) else { return };
            if !h.expression {
                return;
            }
            let curve = &mut h.curve[e.lane as usize];
            let at = 0.0f64.max(e.tick - h.tick) as f32;
            if curve.len() < MAX_TAKE_POINTS {
                if let Some(last) = curve.last_mut().filter(|l| l.tick >= at) {
                    last.value = e.value; // (two changes on one tick: the later)
                } else {
                    curve.push(NoteCurvePoint { tick: at, value: e.value });
                }
            }
            return;
        }

        let id = (e.channel, e.key);
        if e.on {
            // Song mode: the take's first note sets where the pattern's start lies for notes outside its clips
            if song.mode == PlayMode::Song && self.origin < 0 {
                let at = self.song_tick(song, e.tick);
                let mut from_clip = false;
                self.origin = take_origin_for(song, at, Some(&mut from_clip));
                self.from_clip = from_clip;
                // the hybrid fold: the clip's loop and its pattern's content as the take begins
                self.take_fold_loop = 0;
                self.take_fold_content = 0;
                if let Some(c) = current_pattern_clip_at(song, at) {
                    if from_clip {
                        self.take_fold_loop = clip_loop_length(song, c);
                        if self.take_fold_loop > 0 {
                            self.take_fold_content = pattern_content_length(song, c.pattern);
                        }
                    }
                }
            }
            // repeated note without an "off" in between: close the previous one
            if let Some(h) = self.held.get(&id).cloned() {
                self.finish(song, e.channel, e.key, &h, e.tick);
            }
            let mut h = Held {
                tick: e.tick,
                velocity: e.velocity,
                expression: e.expression,
                fine_pitch: e.fine_pitch,
                mod_x: e.mod_x,
                mod_y: e.mod_y,
                ..Default::default()
            };
            if e.expression {
                // (the take's curves start at the note's own values)
                h.curve[NoteCurveLane::Pitch as usize].push(NoteCurvePoint {
                    tick: 0.0,
                    value: if e.value.is_finite() { e.value } else { e.fine_pitch },
                });
                h.curve[NoteCurveLane::Timbre as usize].push(NoteCurvePoint { tick: 0.0, value: e.mod_x });
                h.curve[NoteCurveLane::Pressure as usize].push(NoteCurvePoint {
                    tick: 0.0,
                    value: ((e.mod_y - 0.5) * 2.0).clamp(0.0, 1.0),
                });
            }
            self.held.insert(id, h);
            return;
        }
        if let Some(h) = self.held.get(&id).cloned() {
            let mut h = h;
            if e.expression && h.expression {
                // (the note's peak pressure comes with its "off")
                h.mod_y = e.mod_y;
            }
            self.finish(song, e.channel, e.key, &h, e.tick);
            self.held.remove(&id);
        }
    }

    /// Closes the notes still held at `tick` (playback stopped) and ends the take.
    pub fn end(&mut self, song: &Song, tick: f64) {
        let held: Vec<((i32, i32), Held)> = self.held.iter().map(|(k, h)| (*k, h.clone())).collect();
        for ((channel, key), h) in held {
            self.finish(song, channel, key, &h, tick);
        }
        self.held.clear();
        self.active = false;
    }

    /// Notes completed since the last call.
    pub fn take_finished(&mut self) -> Vec<Note> {
        std::mem::take(&mut self.finished)
    }

    fn finish(&mut self, song: &Song, channel: i32, key: i32, h: &Held, end_tick: f64) {
        let mut origin = self.origin;
        let mut from_clip = self.from_clip;
        let mut reach = self.reach;
        let note = self.make_note(song, channel, key, h, end_tick, &mut origin, &mut from_clip, &mut reach);
        self.origin = origin;
        self.from_clip = from_clip;
        self.reach = reach;
        self.finished.push(note);
    }

    #[allow(clippy::too_many_arguments)]
    fn make_note(
        &self,
        song: &Song,
        channel: i32,
        key: i32,
        h: &Held,
        end_tick: f64,
        take_origin: &mut i64,
        take_from_clip: &mut bool,
        take_reach: &mut i64,
    ) -> Note {
        let mut n = Note::default();
        let mut folded_note = false;
        if song.mode == PlayMode::Song {
            let at = self.song_tick(song, h.tick);
            if *take_origin < 0 {
                *take_origin = take_origin_for(song, at, Some(take_from_clip));
            }
            n.start = song_note_position(song, at, *take_origin);
            if !in_current_pattern_clip(song, at) {
                *take_reach = (*take_reach).max(*take_origin + n.start);
            } else if let Some(c) = current_pattern_clip_at(song, at) {
                let from_clip = *take_from_clip;
                if from_clip && c.start - c.offset == *take_origin {
                    let folded = folded_take_tick(n.start, self.take_fold_loop, self.take_fold_content);
                    if folded != n.start {
                        n.start = folded;
                        folded_note = true;
                    }
                }
            }
        } else {
            n.start = if self.pattern_origin >= 0.0 {
                0.0f64.max(h.tick - self.pattern_origin).floor() as i64
            } else {
                pattern_position_for_tick(song, h.tick, self.lp)
            };
        }
        // Song mode loops: a note held across the loop's end ends after the wrap
        let mut played = end_tick - h.tick;
        if played < 0.0 && song.mode == PlayMode::Song {
            played += if song.has_loop() { (song.loop_end - song.loop_start) as f64 } else { 1.max(song.song_length()) as f64 };
        }
        n.length = (TICKS_PER_STEP / 8).max(played.round() as i64);
        if folded_note {
            // (a folded note held across the loop's end is cut there: the pattern keeps its length)
            n.length = n.length.clamp(1, self.take_fold_loop - n.start);
        }
        n.channel = channel;
        n.key = key.clamp(0, 127);
        n.velocity = h.velocity.clamp(0.0, 1.0);
        if h.expression {
            // an MPE note's bend, timbre and pressure, as the piano roll's per-note values
            n.fine_pitch = if h.fine_pitch.is_finite() { h.fine_pitch.clamp(-120.0, 120.0) } else { 0.0 };
            n.mod_x = if h.mod_x.is_finite() { h.mod_x.clamp(0.0, 1.0) } else { 0.5 };
            n.mod_y = if h.mod_y.is_finite() { h.mod_y.clamp(0.0, 1.0) } else { 0.5 };
            n.curves.set(Self::take_curves(&h.curve, n.fine_pitch, n.mod_x, n.length as f64));
        }
        n
    }

    fn take_curves(take: &[Vec<NoteCurvePoint>; NOTE_CURVE_LANE_COUNT], fine_pitch: f32, mod_x: f32, length: f64) -> NoteCurves {
        let mut c = NoteCurves::default();
        for i in 0..NOTE_CURVE_LANE_COUNT {
            let lane = [NoteCurveLane::Pitch, NoteCurveLane::Timbre, NoteCurveLane::Pressure][i];
            let points: Vec<NoteCurvePoint> = take[i]
                .iter()
                .filter(|q| q.tick as f64 <= length)
                .map(|q| NoteCurvePoint {
                    tick: q.tick,
                    value: notecurves::clamp_value(lane, if lane == NoteCurveLane::Pitch { q.value - fine_pitch } else { q.value }),
                })
                .collect();
            if points.is_empty() {
                continue;
            }
            let base = match lane {
                NoteCurveLane::Pitch => 0.0,
                NoteCurveLane::Timbre => mod_x,
                NoteCurveLane::Pressure => points[0].value,
            };
            let tolerance = notecurves::thin_tolerance(lane);
            let moved = points.iter().any(|q| (q.value - base).abs() > tolerance);
            // (the pitch lane also stays when it is constant but off the fine pitch)
            if !moved {
                continue;
            }
            if points.len() >= 2 || lane == NoteCurveLane::Pitch {
                *c.lane_mut(lane) = notecurves::thin(&points, tolerance);
            }
        }
        c
    }

    /// The notes still held, as they would be committed if released at `now_tick` (const).
    pub fn preview(&self, song: &Song, now_tick: f64) -> Preview {
        let mut p = Preview { origin: self.origin, from_clip: self.from_clip, reach: self.reach, ..Default::default() };
        if !self.active {
            return p;
        }
        p.notes.reserve(self.held.len());
        for (id, h) in &self.held {
            let mut origin = p.origin;
            let mut from_clip = p.from_clip;
            let mut reach = p.reach;
            let n = self.make_note(song, id.0, id.1, h, now_tick.max(h.tick), &mut origin, &mut from_clip, &mut reach);
            p.origin = origin;
            p.from_clip = from_clip;
            p.reach = reach;
            p.notes.push(n);
        }
        p
    }

    pub fn has_held_notes(&self) -> bool {
        !self.held.is_empty()
    }
}

// --- Capture MIDI --------------------------------------------------------------------------------------------------

/// `scorelog::Entry` (core/ScoreLog.h): a documented boundary until ScoreLog is in lynx-core.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScoreEntry {
    pub start_ms: f64,
    pub end_ms: f64, // < 0 while the key is still held
    pub channel: i32,
    pub key: i32,
    pub velocity: f32,
    pub start_tick: f64, // the transport position it was played at while playing (-1: stopped)
    pub recorded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureOptions {
    pub after_ms: f64,
    pub now_ms: f64,
    pub gap_ms: f64,
    pub playhead: i64,
    pub mode: RecordMode,
    pub quantize: TakeQuantize,
    pub place_clip: bool,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            after_ms: -1.0,
            now_ms: 0.0,
            gap_ms: 4000.0,
            playhead: 0,
            mode: RecordMode::Overdub,
            quantize: TakeQuantize::default(),
            place_clip: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CaptureResult {
    pub notes: i32,
    pub newest_ms: f64,
    pub played: bool,
}

fn capture_end(e: &ScoreEntry, o: &CaptureOptions) -> f64 {
    if e.end_ms >= 0.0 { e.end_ms } else { e.start_ms.max(o.now_ms) }
}

/// The phrase `capture_midi` would take (oldest first; empty: nothing).
pub fn capture_phrase(song: &Song, log: &[ScoreEntry], options: &CaptureOptions) -> Vec<ScoreEntry> {
    let mut phrase = Vec::new();
    let usable = |e: &ScoreEntry| {
        !e.recorded && e.start_ms > options.after_ms && e.channel >= 0 && (e.channel as usize) < song.channels.size()
    };
    // back from the newest note, while the transport state stays and no silence is longer than gapMs
    let mut newest = log.len() as i32 - 1;
    while newest >= 0 && !usable(&log[newest as usize]) {
        newest -= 1;
    }
    if newest < 0 {
        return phrase;
    }
    let played = log[newest as usize].start_tick >= 0.0;
    let mut phrase_start = log[newest as usize].start_ms;
    for i in (0..=newest).rev() {
        let e = &log[i as usize];
        if e.recorded || e.start_ms <= options.after_ms {
            break;
        }
        if (e.start_tick >= 0.0) != played || capture_end(e, options) < phrase_start - options.gap_ms.max(0.0) {
            break;
        }
        if e.channel < 0 || (e.channel as usize) >= song.channels.size() {
            continue; // (a channel deleted since)
        }
        phrase.push(*e);
        phrase_start = phrase_start.min(e.start_ms);
    }
    phrase.reverse();
    phrase
}

/// Puts the last phrase played and not recorded into the current pattern.
pub fn capture_midi(song: &mut Song, log: &[ScoreEntry], options: &CaptureOptions) -> CaptureResult {
    let mut result = CaptureResult::default();
    if song.patterns.is_empty() || song.current_pattern < 0 || song.current_pattern as usize >= song.patterns.len() {
        return result;
    }
    let phrase = capture_phrase(song, log, options);
    if phrase.is_empty() {
        return result;
    }
    for e in &phrase {
        result.newest_ms = result.newest_ms.max(e.start_ms);
    }
    let played = phrase[phrase.len() - 1].start_tick >= 0.0;
    result.played = played;

    let ticks_per_ms = song.bpm.max(1.0) * PPQ as f64 / 60000.0;
    let pattern = song.current_pattern;
    let mut cleared = Vec::new();

    if !played && song.mode != PlayMode::Song {
        // stopped, Pattern mode: from the pattern start, the timing kept
        let mut notes = Vec::new();
        for e in &phrase {
            notes.push(Note {
                start: ((e.start_ms - phrase[0].start_ms) * ticks_per_ms).round() as i64,
                length: (TICKS_PER_STEP / 8).max(((capture_end(e, options) - e.start_ms) * ticks_per_ms).round() as i64),
                channel: e.channel,
                key: e.key.clamp(0, 127),
                velocity: e.velocity.clamp(0.0, 1.0),
                ..Default::default()
            });
        }
        result.notes = notes.len() as i32;
        let none = NoteRecorder::default();
        commit_note_batch(song, &none, notes, options.mode, &options.quantize, &mut cleared, false, true);
        return result;
    }

    // as a take: the note-ons and releases through a NoteRecorder
    let base = if played { 0.0 } else { song.bar_at(options.playhead.max(0)).tick as f64 };
    let mut events = Vec::new();
    for e in &phrase {
        let on = if played { e.start_tick } else { base + (e.start_ms - phrase[0].start_ms) * ticks_per_ms };
        let off = on + (capture_end(e, options) - e.start_ms) * ticks_per_ms;
        events.push(RecordedEvent { tick: on, channel: e.channel, key: e.key, velocity: e.velocity, on: true, ..Default::default() });
        events.push(RecordedEvent { tick: off, channel: e.channel, key: e.key, on: false, ..Default::default() });
    }
    // in the order they happened (a release before a note-on at the same tick)
    events.sort_by(|a, b| {
        a.tick.partial_cmp(&b.tick).unwrap_or(std::cmp::Ordering::Equal).then_with(|| b.on.cmp(&a.on))
    });
    let mut recorder = NoteRecorder::default();
    recorder.begin(song.patterns[pattern as usize].effective_length(song.meter()));
    recorder.set_linear(song.mode == PlayMode::Song);
    let mut last = 0.0f64;
    for ev in &events {
        recorder.add(song, ev);
        last = last.max(ev.tick);
    }
    recorder.end(song, last);
    let notes = recorder.take_finished();
    result.notes = notes.len() as i32;
    commit_note_batch(song, &recorder, notes, options.mode, &options.quantize, &mut cleared, options.place_clip, true);
    result
}
