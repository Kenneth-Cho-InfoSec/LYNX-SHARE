//! Port of `src/core/ClipLauncher.h` / `ClipLauncher.cpp`, the model half: the clip grid's slots and scenes, follow
//! actions, the launch-quantisation lengths, recorded passes and the slot index.
//!
//! The live launcher (`Runtime`, `Player`, `playBlock`, `resumeAudio`) needs the Scheduler's `EventBuffer` /
//! `ScheduleIndex` and is left to the Scheduler port.

use lynx_core::song::links::{RemoteAction, RemoteMapping};
use lynx_core::song::project::{ClipGrid, ClipGridScene, ClipGridSlot, FollowKind, LaunchQuant};
use lynx_core::song::{Clip, ClipKind, Meter, Song};
use lynx_core::song::PPQ;

pub const MAX_TRACKS: i32 = 500; // the Playlist's tracks
pub const MAX_SCENES: i32 = 1000;
pub const MAX_SLOTS: i32 = 32000; // Clip::gridSlot is 16 bits
// Audio clips: a grid clip's voice key sits above any real playlist index
pub const SLOT_KEY_BASE: usize = 900000;

/// The song's grid, created when it has none (with one scene).
pub fn ensure_grid(song: &mut Song) -> &mut ClipGrid {
    if song.clip_grid.is_none() {
        let mut grid = ClipGrid::default();
        grid.scenes.push(ClipGridScene::default());
        song.clip_grid = Some(grid);
    }
    song.clip_grid.as_mut().unwrap()
}

fn clip_index_at(grid: &ClipGrid, track: i32, scene: i32) -> Option<usize> {
    for (i, c) in grid.clips.iter().enumerate() {
        if c.track == track
            && c.length > 0
            && c.grid_slot >= 0
            && (c.grid_slot as usize) < grid.slots.len()
            && grid.slots[c.grid_slot as usize].scene == scene
        {
            return Some(i);
        }
    }
    None
}

// The hidden entry of an empty slot without a stop button: a Clip of length 0, so that it follows its track too.
fn stop_marker_at(grid: &ClipGrid, track: i32, scene: i32) -> Option<usize> {
    for (i, c) in grid.clips.iter().enumerate() {
        if c.track == track
            && c.length <= 0
            && c.grid_slot >= 0
            && (c.grid_slot as usize) < grid.slots.len()
            && grid.slots[c.grid_slot as usize].scene == scene
        {
            return Some(i);
        }
    }
    None
}

// A slot id no clip refers to, or a new one (-1 at the limit).
fn free_slot(grid: &mut ClipGrid) -> i32 {
    let mut used = vec![false; grid.slots.len()];
    for c in &grid.clips {
        if c.grid_slot >= 0 && (c.grid_slot as usize) < used.len() {
            used[c.grid_slot as usize] = true;
        }
    }
    if let Some(i) = used.iter().position(|u| !u) {
        return i as i32;
    }
    if grid.slots.len() as i32 >= MAX_SLOTS {
        return -1;
    }
    grid.slots.push(ClipGridSlot::default());
    grid.slots.len() as i32 - 1
}

/// The clip in (track, scene), or None.
pub fn clip_at(grid: &ClipGrid, track: i32, scene: i32) -> Option<&Clip> {
    clip_index_at(grid, track, scene).map(|i| &grid.clips[i])
}

/// Round 190hr: how far into its loop a launch of a clip `length` ticks long starts.
pub fn start_lead(slot: &ClipGridSlot, length: i64) -> f64 {
    if !slot.r#loop || slot.start_marker <= 0 || length <= 1 {
        return 0.0;
    }
    slot.start_marker.min(length - 1) as f64
}

/// Puts a clip in a slot, replacing what is there; returns the slot's id, -1 when it cannot be placed.
pub fn set_clip(song: &mut Song, track: i32, scene: i32, mut clip: Clip) -> i32 {
    if !(0..MAX_TRACKS).contains(&track)
        || !(0..MAX_SCENES).contains(&scene)
        || clip.length <= 0
        || (clip.kind != ClipKind::Pattern && clip.kind != ClipKind::Audio)
    {
        return -1;
    }
    let grid = ensure_grid(song);
    clear_clip(song, track, scene);
    let grid = song.clip_grid.as_mut().unwrap();
    let id = free_slot(grid);
    if id < 0 {
        return -1;
    }
    while grid.scenes.len() <= scene as usize {
        grid.scenes.push(ClipGridScene::default());
    }
    grid.slots[id as usize] = ClipGridSlot::default();
    grid.slots[id as usize].scene = scene;
    // a Playlist clip's groove goes with it: on the grid a clip's groove is its slot's
    if clip.kind == ClipKind::Pattern {
        grid.slots[id as usize].groove = clip.groove;
    }
    clip.groove = 0;
    clip.track = track;
    clip.start = 0;
    clip.crossfade_in = 0;
    clip.crossfade_out = 0;
    clip.grid_slot = id as i16;
    grid.clips.push(clip);
    id
}

/// Live 12's "Create Follow Action Chain" on the clips of tracks t0..t1, scenes s0..s1.
pub fn create_follow_chain(grid: &mut ClipGrid, mut t0: i32, mut s0: i32, mut t1: i32, mut s1: i32) -> i32 {
    if t1 < t0 {
        std::mem::swap(&mut t0, &mut t1);
    }
    if s1 < s0 {
        std::mem::swap(&mut s0, &mut s1);
    }
    let mut set = 0;
    for t in t0..=t1 {
        let mut first = -1;
        let mut last = -1;
        let mut count = 0;
        for s in s0..=s1 {
            if clip_at(grid, t, s).is_some() {
                if first < 0 {
                    first = s;
                }
                last = s;
                count += 1;
            }
        }
        if count < 2 {
            continue;
        }
        for s in first..=last {
            if clip_at(grid, t, s).is_none() {
                continue;
            }
            if let Some(slot) = settings_at(grid, t, s) {
                let f = &mut slot.follow;
                f.enabled = true;
                f.linked = true;
                f.iterations = 1;
                f.ticks = 4 * PPQ; // (Live's FollowTime 4 beats; with Linked on it is not used)
                f.a = if s == last { FollowKind::Jump } else { FollowKind::Next };
                f.jump_a = if s == last { first } else { 0 };
                f.chance_a = 100;
                f.b = FollowKind::None;
                f.chance_b = 0;
                f.jump_b = 0;
                set += 1;
            }
        }
    }
    set
}

/// Empties a slot. False when it was empty.
pub fn clear_clip(song: &mut Song, track: i32, scene: i32) -> bool {
    let Some(grid) = song.clip_grid.as_mut() else { return false };
    let Some(i) = clip_index_at(grid, track, scene) else { return false };
    grid.clips.remove(i);
    true
}

/// The settings of the clip in (track, scene), or None.
pub fn settings_at(grid: &mut ClipGrid, track: i32, scene: i32) -> Option<&mut ClipGridSlot> {
    let i = clip_index_at(grid, track, scene)?;
    let slot = grid.clips[i].grid_slot;
    grid.slots.get_mut(slot as usize)
}

/// An empty slot's stop button (on by default): a scene launch stops the track only where its slot has one.
pub fn set_stop_button(song: &mut Song, track: i32, scene: i32, on: bool) {
    if !(0..MAX_TRACKS).contains(&track) || !(0..MAX_SCENES).contains(&scene) {
        return;
    }
    let grid = ensure_grid(song);
    let marker = stop_marker_at(grid, track, scene);
    if on {
        if let Some(m) = marker {
            grid.clips.remove(m);
        }
        return;
    }
    if marker.is_some() || clip_index_at(grid, track, scene).is_some() {
        return; // (a clip's slot has no stop button to remove)
    }
    let id = free_slot(grid);
    if id < 0 {
        return;
    }
    grid.slots[id as usize] = ClipGridSlot::default();
    grid.slots[id as usize].scene = scene;
    grid.slots[id as usize].no_stop = true;
    let clip = Clip { pattern: -1, track, length: 0, grid_slot: id as i16, ..Default::default() };
    grid.clips.push(clip);
}

pub fn has_stop_button(grid: &ClipGrid, track: i32, scene: i32) -> bool {
    stop_marker_at(grid, track, scene).is_none()
}

/// `at` is the new scene's row; rows after it move down (with their clips).
pub fn insert_scene(song: &mut Song, at: i32) -> i32 {
    let grid = ensure_grid(song);
    let at = at.clamp(0, grid.scenes.len() as i32);
    if grid.scenes.len() as i32 >= MAX_SCENES {
        return -1;
    }
    grid.scenes.insert(at as usize, ClipGridScene::default());
    for c in &grid.clips {
        if c.grid_slot >= 0 && (c.grid_slot as usize) < grid.slots.len() {
            if grid.slots[c.grid_slot as usize].scene >= at {
                grid.slots[c.grid_slot as usize].scene += 1;
            }
        }
    }
    scenes_inserted(song, at);
    at
}

/// Removes a scene with its clips (a grid keeps at least one scene).
pub fn remove_scene(song: &mut Song, scene: i32) -> bool {
    let Some(grid) = song.clip_grid.as_mut() else { return false };
    if scene < 0 || scene as usize >= grid.scenes.len() || grid.scenes.len() <= 1 {
        return false;
    }
    grid.clips.retain(|c| {
        !(c.grid_slot >= 0
            && (c.grid_slot as usize) < grid.slots.len()
            && grid.slots[c.grid_slot as usize].scene == scene)
    });
    grid.scenes.remove(scene as usize);
    for c in &grid.clips {
        if c.grid_slot >= 0 && (c.grid_slot as usize) < grid.slots.len() {
            let s = &mut grid.slots[c.grid_slot as usize];
            if s.scene > scene {
                s.scene -= 1;
            }
        }
    }
    scene_removed(song, scene);
    true
}

// RemoteMap.cpp's scenesInserted / sceneRemoved: a mapping belongs to its slot / scene and moves with it.
fn scenes_inserted(song: &mut Song, at: i32) {
    for m in &mut song.remote_mappings {
        if matches!(m.action, RemoteAction::ClipSlot | RemoteAction::SceneLaunch) && m.scene >= at {
            m.scene += 1;
        }
    }
}

fn scene_removed(song: &mut Song, scene: i32) {
    song.remote_mappings.retain(|m| {
        !(matches!(m.action, RemoteAction::ClipSlot | RemoteAction::SceneLaunch) && m.scene == scene)
    });
    for m in &mut song.remote_mappings {
        if matches!(m.action, RemoteAction::ClipSlot | RemoteAction::SceneLaunch) && m.scene > scene {
            m.scene -= 1;
        }
    }
}

/// Ticks of a launch quantisation (0 = none; `Global` is resolved by the caller).
pub fn quant_ticks(quant: LaunchQuant, meter: Meter) -> f64 {
    let beat = PPQ as f64;
    let bar = meter.bar() as f64; // (beat: a quarter note; Live's 1/4 is a quarter in any meter)
    match quant {
        LaunchQuant::Global | LaunchQuant::None => 0.0,
        LaunchQuant::Bars8 => 8.0 * bar,
        LaunchQuant::Bars4 => 4.0 * bar,
        LaunchQuant::Bars2 => 2.0 * bar,
        LaunchQuant::Bar => bar,
        LaunchQuant::Half => 2.0 * beat,
        LaunchQuant::HalfTriplet => 4.0 * beat / 3.0,
        LaunchQuant::Quarter => beat,
        LaunchQuant::QuarterTriplet => 2.0 * beat / 3.0,
        LaunchQuant::Eighth => beat / 2.0,
        LaunchQuant::EighthTriplet => beat / 3.0,
        LaunchQuant::Sixteenth => beat / 4.0,
        LaunchQuant::SixteenthTriplet => beat / 6.0,
        LaunchQuant::ThirtySecond => beat / 8.0,
    }
}

/// A row's clips form groups: runs of filled slots in a column. Writes the rows of the group holding `scene` on
/// `track` to `out`, in order; returns how many (0 for an empty slot).
pub fn follow_group(grid: &ClipGrid, track: i32, scene: i32, out: &mut [i32]) -> usize {
    if clip_index_at(grid, track, scene).is_none() {
        return 0;
    }
    let mut first = scene;
    while first > 0 && clip_index_at(grid, track, first - 1).is_some() {
        first -= 1;
    }
    let mut n = 0;
    let mut r = first;
    while n < out.len() && r < grid.scenes.len() as i32 && clip_index_at(grid, track, r).is_some() {
        out[n] = r;
        n += 1;
        r += 1;
    }
    n
}

/// What a follow action leads to from row `scene` (-1 = stop or nothing). `random`: any 32 random bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FollowOutcome {
    pub stops: bool,
    pub scene: i32,
}

pub fn follow_target(grid: &ClipGrid, track: i32, scene: i32, kind: FollowKind, jump: i32, random: u32) -> FollowOutcome {
    let mut outcome = FollowOutcome { stops: false, scene: -1 };
    let mut rows = [0i32; 256];
    let n = follow_group(grid, track, scene, &mut rows);
    if n == 0 {
        return outcome;
    }
    let mut here = 0;
    while here < n && rows[here] != scene {
        here += 1;
    }
    let n = n as i32;
    match kind {
        FollowKind::None => {}
        FollowKind::Stop => outcome.stops = true,
        FollowKind::PlayAgain => outcome.scene = scene,
        FollowKind::Previous => outcome.scene = rows[((here as i32 + n - 1) % n) as usize],
        FollowKind::Next => outcome.scene = rows[((here as i32 + 1) % n) as usize],
        FollowKind::First => outcome.scene = rows[0],
        FollowKind::Last => outcome.scene = rows[(n - 1) as usize],
        FollowKind::Any => outcome.scene = rows[(random % n as u32) as usize],
        FollowKind::Other => {
            if n == 1 {
                outcome.scene = scene;
            } else {
                let mut pick = (random % (n - 1) as u32) as i32;
                if pick >= here as i32 {
                    pick += 1;
                }
                outcome.scene = rows[pick as usize];
            }
        }
        FollowKind::Jump => {
            if clip_index_at(grid, track, jump).is_some() {
                outcome.scene = jump;
            }
        }
    }
    outcome
}

/// What a scene's follow action leads to from scene `scene` among the grid's scenes.
pub fn scene_follow_target(grid: &ClipGrid, scene: i32, kind: FollowKind, jump: i32, random: u32) -> FollowOutcome {
    let mut outcome = FollowOutcome { stops: false, scene: -1 };
    let n = grid.scenes.len() as i32;
    if n <= 0 || scene < 0 || scene >= n {
        return outcome;
    }
    match kind {
        FollowKind::None => {}
        FollowKind::Stop => outcome.stops = true,
        FollowKind::PlayAgain => outcome.scene = scene,
        FollowKind::Previous => outcome.scene = (scene + n - 1) % n,
        FollowKind::Next => outcome.scene = (scene + 1) % n,
        FollowKind::First => outcome.scene = 0,
        FollowKind::Last => outcome.scene = n - 1,
        FollowKind::Any => outcome.scene = (random % n as u32) as i32,
        FollowKind::Other => {
            if n == 1 {
                outcome.scene = scene;
            } else {
                let pick = (random % (n - 1) as u32) as i32;
                outcome.scene = if pick >= scene { pick + 1 } else { pick };
            }
        }
        FollowKind::Jump => {
            if jump >= 0 && jump < n {
                outcome.scene = jump;
            }
        }
    }
    outcome
}

/// Whether scene `scene` has a follow action that will act.
pub fn scene_follows(grid: &ClipGrid, scene: i32) -> bool {
    grid.follow_actions
        && scene >= 0
        && (scene as usize) < grid.scenes.len()
        && grid.scenes[scene as usize].follow.enabled
}

/// A pass the recorder turns into a Playlist clip.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RecordedPass {
    pub slot: i32,
    pub song_tick: f64,
    pub length: f64,
    pub offset: f64,
}

/// The Playlist clip for a recorded pass (message thread). False when the slot is gone.
pub fn recorded_clip(grid: &ClipGrid, pass: &RecordedPass, out: &mut Clip) -> bool {
    for c in &grid.clips {
        if c.grid_slot == pass.slot as i16 && c.length > 0 && pass.length >= 1.0 {
            *out = c.clone();
            out.grid_slot = -1;
            out.uid = 0;
            out.start = 0.max(pass.song_tick.round() as i64);
            out.length = 1.max(pass.length.round() as i64);
            out.offset = c.offset + pass.offset.round() as i64;
            return true;
        }
    }
    false
}

/// Slot id -> its clip's index in `ClipGrid::clips` (-1 = free).
pub type GridIndex = Vec<i32>;

pub fn make_index(grid: &ClipGrid) -> GridIndex {
    let mut index = vec![-1; grid.slots.len()];
    for (i, c) in grid.clips.iter().enumerate() {
        let s = c.grid_slot;
        if s >= 0 && (s as usize) < index.len() {
            index[s as usize] = i as i32;
        }
    }
    index
}

/// A documented boundary for a mapping the RemoteMap helpers read.
#[allow(dead_code)]
fn _mapping_is_scene(m: &RemoteMapping) -> bool {
    matches!(m.action, RemoteAction::ClipSlot | RemoteAction::SceneLaunch)
}

// --- launching -----------------------------------------------------------------------------------------------------

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};

use crate::live_event_queue::SpscQueue;
use lynx_core::song::groove;
use crate::scheduler::NoteEventType;
use lynx_core::song::scheduler::{
    audio_clip_key, resume_audio_clip_at, schedule_resumed_audio, schedule_single_clip, schedule_song_around,
    EventBuffer, NoteEvent, ScheduleIndex, ScheduledNotes, TrackMask,
};
use lynx_core::song::{stretched_clips_loop, TICKS_PER_STEP};

fn load_f64(a: &AtomicU64) -> f64 {
    f64::from_bits(a.load(Ordering::Relaxed))
}
fn store_f64(a: &AtomicU64, v: f64) {
    a.store(v.to_bits(), Ordering::Relaxed);
}
fn load_f32(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}
fn store_f32(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommandType {
    #[default]
    Launch,
    Release,
    LaunchScene,
    StopTrack,
    StopAll,
    BackToArrangement,
    Reset,
    Record,
    RecordEnd,
    CancelLaunch,
    TrackBackToArrangement,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Command {
    pub kind: CommandType,
    pub track: i32,
    pub scene: i32,
    pub at: f64,
}

impl Default for Command {
    fn default() -> Self {
        Self { kind: CommandType::Launch, track: 0, scene: 0, at: -1.0 }
    }
}

/// A slot recording whose end is known (audio -> UI): `[from, until)` on the clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RecordedTake {
    pub track: i32,
    pub scene: i32,
    pub from: f64,
    pub until: f64,
    pub then_play: bool,
}

/// The clip's pass the scheduler plays in this block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VirtualClip {
    pub clip: Clip,
    pub slot: i32,
    pub pass: i64,
}

#[derive(Debug, Default)]
pub struct TrackView {
    pub playing: AtomicI32,
    pub pending: AtomicI32,
    progress: AtomicU32,
    pub stopping: AtomicBool,
    pub taken: AtomicBool,
    pub recording: AtomicI32,
    pub record_pending: AtomicI32,
    record_from: AtomicU64,
    anchor: AtomicU64,
}

impl TrackView {
    fn new() -> Self {
        Self {
            playing: AtomicI32::new(-1),
            pending: AtomicI32::new(-1),
            progress: AtomicU32::new(0),
            stopping: AtomicBool::new(false),
            taken: AtomicBool::new(false),
            recording: AtomicI32::new(-1),
            record_pending: AtomicI32::new(-1),
            record_from: AtomicU64::new(0),
            anchor: AtomicU64::new(0),
        }
    }
    pub fn progress(&self) -> f32 {
        load_f32(&self.progress)
    }
    pub fn record_from(&self) -> f64 {
        load_f64(&self.record_from)
    }
    pub fn anchor(&self) -> f64 {
        load_f64(&self.anchor)
    }
}

/// Everything the launcher needs at run time.
pub struct Runtime {
    pub commands: SpscQueue<Command, 256>, // UI -> audio (one producer: the message thread)
    pub tracks: Vec<TrackView>,
    pub any_playing: AtomicBool,
    pub running: AtomicBool, // the clock runs (the song plays)
    pub recording: AtomicBool,
    pub recorded: SpscQueue<RecordedPass, 1024>, // audio -> UI: the passes that ended
    pub takes: SpscQueue<RecordedTake, 256>,      // audio -> UI: slot recordings whose end is known
    clock_now: AtomicU64,     // the clock at the start of the last block
    clock_minus_song: AtomicU64, // what must be added to a song position to get the clock
    pub player: Player,
    pub clock: f64, // the steady clock (ticks), never wrapping
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new()
    }
}

impl Runtime {
    pub fn new() -> Self {
        Self {
            commands: SpscQueue::new(),
            tracks: (0..MAX_TRACKS as usize).map(|_| TrackView::new()).collect(),
            any_playing: AtomicBool::new(false),
            running: AtomicBool::new(false),
            recording: AtomicBool::new(false),
            recorded: SpscQueue::new(),
            takes: SpscQueue::new(),
            clock_now: AtomicU64::new(0),
            clock_minus_song: AtomicU64::new(0),
            player: Player::new(),
            clock: 0.0,
        }
    }
    pub fn clock_now(&self) -> f64 {
        load_f64(&self.clock_now)
    }
    pub fn clock_minus_song(&self) -> f64 {
        load_f64(&self.clock_minus_song)
    }
}

const NEVER: f64 = f64::INFINITY;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Play {
    slot: i32,
    anchor: f64,
    from: f64,
    until: f64,
    follow_at: f64, // when its follow action acts
    recorded: bool,
    stopping: bool,
    song_from: f64,
}

impl Play {
    fn new() -> Self {
        Self { slot: -1, anchor: 0.0, from: 0.0, until: NEVER, follow_at: NEVER, recorded: false, stopping: false, song_from: 0.0 }
    }
}

#[derive(Clone, Debug)]
struct TrackState {
    track: i32,
    current: Play,
    previous: Play,
    next: Play,
    held_slot: i32,        // gate / repeat: the slot whose trigger is down
    repeat_every: f64,     // repeat: while held, the clip starts over at this rate
    // recording into a slot: the scene, and [rec_from, rec_until) on the clock
    rec_scene: i32,
    rec_from: f64,
    rec_until: f64,
    rec_started: bool,
    rec_then_play: bool,
    rec_told: bool,
    rec_next_scene: i32,
    rec_next_length: f64,
    // a launch that waits for its clip to exist
    want_scene: i32,
    want_anchor: f64,
    want_blocks: i32,
}

impl Default for TrackState {
    fn default() -> Self {
        Self {
            track: -1,
            current: Play::new(),
            previous: Play::new(),
            next: Play::new(),
            held_slot: -1,
            repeat_every: 0.0,
            rec_scene: -1,
            rec_from: NEVER,
            rec_until: NEVER,
            rec_started: false,
            rec_then_play: false,
            rec_told: false,
            rec_next_scene: -1,
            rec_next_length: 0.0,
            want_scene: -1,
            want_anchor: 0.0,
            want_blocks: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Takeover {
    track: i32,
    at: f64,
}

/// A clip's play that ended before its pass did, in this block: its sounding notes end there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cut {
    pub slot: i32,
    pub position: f64, // ticks into the clip's source (its own offset included)
    pub at: f64,       // on the clock
}

pub struct Player {
    active: Vec<TrackState>,
    virtuals: Vec<VirtualClip>,
    num_virtual: usize,
    cuts: Vec<Cut>,
    takeovers: Vec<Takeover>,
    taken_tracks: TrackMask,
    back_tracks: TrackMask,
    follow_scene: i32,
    follow_scene_at: f64,
    follow_launch: bool,
    rng: u32,
    last_end: f64,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

fn clip_of_slot<'a>(grid: &'a ClipGrid, index: &[i32], slot: i32) -> Option<&'a Clip> {
    if slot < 0 || slot as usize >= index.len() || index[slot as usize] < 0 {
        return None;
    }
    grid.clips.get(index[slot as usize] as usize)
}

fn slot_quant(song: &Song, grid: &ClipGrid, slot: i32) -> f64 {
    let mut q = if slot >= 0 && (slot as usize) < grid.slots.len() {
        grid.slots[slot as usize].quant
    } else {
        LaunchQuant::Global
    };
    if q == LaunchQuant::Global {
        q = grid.global_quant;
    }
    quant_ticks(q, song.meter())
}

fn next_grid(now: f64, step: f64) -> f64 {
    if step > 0.0 { (now / step - 1.0e-9).ceil() * step } else { (now - 1.0e-6).ceil() }
}

impl Player {
    pub const MAX_ACTIVE: usize = 64;
    pub const MAX_VIRTUAL: usize = 4 * 64;
    pub const MAX_CUTS: usize = 2 * 64;

    pub fn new() -> Self {
        Self {
            active: Vec::with_capacity(Self::MAX_ACTIVE),
            virtuals: vec![VirtualClip::default(); Self::MAX_VIRTUAL],
            num_virtual: 0,
            cuts: Vec::with_capacity(Self::MAX_CUTS),
            takeovers: Vec::with_capacity(Self::MAX_ACTIVE),
            taken_tracks: TrackMask::new(),
            back_tracks: TrackMask::new(),
            follow_scene: -1,
            follow_scene_at: NEVER,
            follow_launch: false,
            rng: 0x9E37_79B9,
            last_end: 0.0,
        }
    }

    pub fn virtual_count(&self) -> usize {
        self.num_virtual
    }
    pub fn virtual_clip(&self, i: usize) -> &VirtualClip {
        &self.virtuals[i]
    }
    pub fn cut_count(&self) -> usize {
        self.cuts.len()
    }
    pub fn cut(&self, i: usize) -> Cut {
        self.cuts[i]
    }
    pub fn taken(&self) -> &TrackMask {
        &self.taken_tracks
    }
    pub fn given_back(&self) -> &TrackMask {
        &self.back_tracks
    }
    pub fn takeover_count(&self) -> usize {
        self.takeovers.len()
    }
    pub fn takeover_track(&self, i: usize) -> i32 {
        self.takeovers[i].track
    }
    pub fn takeover_at(&self, i: usize) -> f64 {
        self.takeovers[i].at
    }
    pub fn playing_on(&self, track: i32) -> i32 {
        self.active.iter().find(|t| t.track == track).map_or(-1, |t| t.current.slot)
    }
    pub fn recording_on(&self, track: i32) -> i32 {
        self.active.iter().find(|t| t.track == track).map_or(-1, |t| t.rec_scene)
    }
    pub fn scene_follow_scene(&self) -> i32 {
        self.follow_scene
    }
    pub fn scene_follow_time(&self) -> f64 {
        self.follow_scene_at
    }
    /// The follow actions' random source (tests seed it).
    pub fn seed(&mut self, s: u32) {
        self.rng = if s != 0 { s } else { 1 };
    }

    fn state_of(&mut self, track: i32, create: bool) -> Option<usize> {
        if let Some(i) = self.active.iter().position(|t| t.track == track) {
            return Some(i);
        }
        if !create || self.active.len() >= Self::MAX_ACTIVE {
            return None;
        }
        self.active.push(TrackState { track, ..Default::default() });
        Some(self.active.len() - 1)
    }

    fn next_random(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng
    }

    fn tell_take(&mut self, ti: usize, runtime: Option<&mut Runtime>) {
        let t = &self.active[ti];
        if let Some(rt) = runtime {
            if t.rec_scene >= 0 {
                rt.takes.push(RecordedTake {
                    track: t.track,
                    scene: t.rec_scene,
                    from: t.rec_from,
                    until: t.rec_from.max(t.rec_until),
                    then_play: t.rec_then_play,
                });
            }
        }
        self.active[ti].rec_told = true;
    }

    fn tell_cancelled(mut runtime: Option<&mut Runtime>, track: i32, scene: i32) {
        if let Some(rt) = runtime {
            if scene >= 0 {
                rt.takes.push(RecordedTake { track, scene, from: 0.0, until: 0.0, then_play: false });
            }
        }
    }

    fn drop_next_recording(&mut self, ti: usize, runtime: Option<&mut Runtime>) {
        let scene = self.active[ti].rec_next_scene;
        Self::tell_cancelled(runtime, self.active[ti].track, scene);
        self.active[ti].rec_next_scene = -1;
        self.active[ti].rec_next_length = 0.0;
    }

    fn end_recording(
        &mut self,
        song: &Song,
        grid: &ClipGrid,
        ti: usize,
        now: f64,
        then_play: bool,
        mut runtime: Option<&mut Runtime>,
    ) {
        if self.active[ti].rec_scene < 0 {
            return;
        }
        let quant = quant_ticks(grid.global_quant, song.meter());
        if !self.active[ti].rec_started {
            // not begun yet (or asked for while the transport stood still): nothing was recorded
            let t = &mut self.active[ti];
            t.rec_until = t.rec_from;
            t.rec_then_play = false;
            self.tell_take(ti, runtime.as_deref_mut());
            let t = &mut self.active[ti];
            t.rec_scene = -1;
            t.rec_from = NEVER;
            t.rec_until = NEVER;
            t.rec_told = false;
            return;
        }
        let mut until = next_grid(now.max(self.active[ti].rec_from), quant);
        if until < self.active[ti].rec_from + if quant > 0.0 { quant } else { 1.0 } - 1.0e-9 {
            until = self.active[ti].rec_from + if quant > 0.0 { quant } else { 1.0 };
        }
        if until >= self.active[ti].rec_until && self.active[ti].rec_told {
            return; // (a fixed length, or an end already asked for, that comes first)
        }
        self.active[ti].rec_until = self.active[ti].rec_until.min(until);
        self.active[ti].rec_then_play = then_play;
        self.tell_take(ti, runtime.as_deref_mut());
    }

    fn launch(
        &mut self,
        song: &Song,
        grid: &ClipGrid,
        index: &[i32],
        ti: usize,
        slot: i32,
        now: f64,
        mut runtime: Option<&mut Runtime>,
    ) {
        let Some(clip) = clip_of_slot(grid, index, slot) else { return };
        if !grid.slots[slot as usize].active {
            return; // a deactivated clip stays silent
        }
        let clip = clip.clone();
        let settings = grid.slots[slot as usize].clone();
        // (a scene's follow action launches on the moment it acts, each clip on its own quantisation only)
        let own = settings.quant;
        let from = if self.follow_launch {
            if own == LaunchQuant::Global { now } else { next_grid(now, quant_ticks(own, song.meter())) }
        } else {
            next_grid(now, slot_quant(song, grid, slot))
        };
        // a clip launched on a track that records ends the recording where it starts
        self.drop_next_recording(ti, runtime.as_deref_mut());
        if self.active[ti].rec_scene >= 0 && (self.active[ti].rec_until == NEVER || self.active[ti].rec_until > from) {
            if !self.active[ti].rec_started && from <= self.active[ti].rec_from {
                self.end_recording(song, grid, ti, self.active[ti].rec_from - 1.0, false, runtime);
            } else {
                self.active[ti].rec_until = from.max(self.active[ti].rec_from);
                self.active[ti].rec_then_play = false;
                self.tell_take(ti, runtime.as_deref_mut());
            }
        }
        let length = 1.max(clip.length) as f64;

        // legato: the position the clip it replaces will have reached
        let replaced = self.active[ti].current;
        let legato = settings.legato && replaced.slot >= 0 && replaced.until > from;
        // a Start marker inside the loop: the first pass begins that far into the loop
        let anchor = if legato { replaced.anchor } else { from - start_lead(&settings, clip.length) };

        let mut until = NEVER;
        if !settings.r#loop {
            // one pass, from where it starts
            until = anchor + ((from - anchor) / length + 1.0e-9).floor().mul_add(length, length);
        }
        self.active[ti].next = Play { slot, anchor, from, until, ..Play::new() };
        self.schedule_follow(grid, index, ti);
    }

    fn schedule_follow(&mut self, grid: &ClipGrid, index: &[i32], ti: usize) {
        self.active[ti].next.follow_at = NEVER;
        let slot = self.active[ti].next.slot;
        if !grid.follow_actions || slot < 0 || slot as usize >= grid.slots.len() {
            return;
        }
        let follow = grid.slots[slot as usize].follow.clone();
        if !follow.enabled {
            return;
        }
        let Some(clip) = clip_of_slot(grid, index, slot) else { return };
        let length = 1.max(clip.length) as f64;
        self.active[ti].next.follow_at = self.active[ti].next.from
            + if follow.linked {
                follow.iterations.max(1) as f64 * length
            } else {
                follow.ticks.max(1) as f64
            };
    }

    fn follow(&mut self, song: &Song, grid: &ClipGrid, index: &[i32], ti: usize, at: f64) {
        self.active[ti].current.follow_at = NEVER;
        let slot = self.active[ti].current.slot;
        let f = grid.slots[slot as usize].follow.clone();
        let (a, b) = (f.chance_a.max(0), f.chance_b.max(0));
        if a + b <= 0 {
            return;
        }
        let use_a = (self.next_random() % (a + b) as u32) < a as u32;
        let scene = grid.slots[slot as usize].scene;
        let outcome = follow_target(
            grid,
            self.active[ti].track,
            scene,
            if use_a { f.a } else { f.b },
            if use_a { f.jump_a } else { f.jump_b },
            self.next_random(),
        );
        if outcome.stops {
            self.active[ti].next = Play::new();
            self.active[ti].current.until = self.active[ti].current.until.min(at);
            return;
        }
        if outcome.scene < 0 {
            return;
        }
        let Some(target) = clip_at(grid, self.active[ti].track, outcome.scene) else { return };
        let target = target.clone();
        let slot = target.grid_slot as i32;
        let own = grid.slots[slot as usize].quant;
        let from = if own == LaunchQuant::Global { at } else { next_grid(at, quant_ticks(own, song.meter())) };
        let length = 1.max(target.length) as f64;
        let settings = grid.slots[slot as usize].clone();
        let mut next = Play { slot, from, ..Play::new() };
        next.anchor = if settings.legato { self.active[ti].current.anchor } else { from - start_lead(&settings, target.length) };
        if !settings.r#loop {
            next.until = next.anchor + ((from - next.anchor) / length + 1.0e-9).floor().mul_add(length, length);
        }
        self.active[ti].next = next;
        self.schedule_follow(grid, index, ti);
    }

    fn record_partial(&self, grid: &ClipGrid, index: &[i32], ti: usize, at: f64, runtime: Option<&mut Runtime>) {
        let p = self.active[ti].current;
        let Some(rt) = runtime else { return };
        if !p.recorded || p.slot < 0 || at <= p.from || p.until <= at - 1.0e-6 {
            return;
        }
        let Some(clip) = clip_of_slot(grid, index, p.slot) else { return };
        let length = 1.max(clip.length) as f64;
        let ws = p.anchor + ((at - 1.0e-6 - p.anchor) / length).floor() * length;
        let vs = ws.max(p.from);
        if at > vs + 0.5 {
            rt.recorded.push(RecordedPass { slot: p.slot, song_tick: p.song_from, length: at - vs, offset: vs - ws });
        }
    }

    fn stop_track(&mut self, song: &Song, grid: &ClipGrid, ti: usize, now: f64, mut runtime: Option<&mut Runtime>) {
        self.active[ti].next = Play::new();
        self.active[ti].want_scene = -1;
        self.drop_next_recording(ti, runtime.as_deref_mut());
        self.end_recording(song, grid, ti, now, false, runtime.as_deref_mut()); // (a stop ends a recording on its grid point too)
        if self.active[ti].rec_scene >= 0 && self.active[ti].rec_then_play {
            // (its end was asked for already, to play on: a stop now ends it there without that)
            self.active[ti].rec_then_play = false;
            self.tell_take(ti, runtime.as_deref_mut());
        }
        if self.active[ti].current.slot < 0 {
            return;
        }
        let at = next_grid(now, quant_ticks(grid.global_quant, song.meter()));
        self.active[ti].current.until = self.active[ti].current.until.min(at.max(self.active[ti].current.from));
        self.active[ti].current.stopping = true;
    }

    fn apply(
        &mut self,
        song: &Song,
        grid: &ClipGrid,
        index: &[i32],
        c: &Command,
        now: f64,
        mut runtime: Option<&mut Runtime>,
    ) {
        match c.kind {
            CommandType::Record => {
                if c.track < 0 || c.track >= MAX_TRACKS || c.scene < 0 {
                    return;
                }
                let ti = if clip_at(grid, c.track, c.scene).is_some() { None } else { self.state_of(c.track, true) };
                if let Some(i) = ti {
                    if self.active[i].rec_scene >= 0 && self.active[i].rec_scene != c.scene && self.active[i].rec_next_scene < 0 {
                        // another record button on a track that records
                        if !self.active[i].rec_started {
                            self.end_recording(song, grid, i, now, false, runtime.as_deref_mut());
                        } else {
                            self.end_recording(song, grid, i, now, true, runtime.as_deref_mut());
                            self.active[i].rec_next_scene = c.scene;
                            self.active[i].rec_next_length = c.at.max(0.0);
                            return;
                        }
                    }
                }
                let Some(i) = ti else {
                    Self::tell_cancelled(runtime, c.track, c.scene);
                    return;
                };
                if self.active[i].rec_scene >= 0 {
                    if self.active[i].rec_scene != c.scene && self.active[i].rec_next_scene != c.scene {
                        Self::tell_cancelled(runtime, c.track, c.scene);
                    }
                    return;
                }
                let from = next_grid(now, quant_ticks(grid.global_quant, song.meter()));
                {
                    let t = &mut self.active[i];
                    t.next = Play::new();
                    t.want_scene = -1;
                    t.held_slot = -1;
                    t.repeat_every = 0.0;
                    if t.current.slot >= 0 {
                        t.current.until = t.current.until.min(from.max(t.current.from));
                    }
                    t.rec_scene = c.scene;
                    t.rec_from = from;
                    t.rec_until = if c.at > 0.0 { from + c.at } else { NEVER };
                    t.rec_started = false;
                    t.rec_then_play = c.at > 0.0;
                    t.rec_told = false;
                }
                if c.at > 0.0 {
                    self.tell_take(i, runtime.as_deref_mut());
                }
            }
            CommandType::RecordEnd => {
                if let Some(i) = self.state_of(c.track, false) {
                    self.end_recording(song, grid, i, now, c.scene != 0, runtime.as_deref_mut());
                }
            }
            CommandType::Launch => {
                if c.track < 0 || c.track >= MAX_TRACKS {
                    return;
                }
                if c.at >= 0.0 {
                    // the clip just recorded: in phase with its recording, as soon as it exists
                    if let Some(i) = self.state_of(c.track, true) {
                        self.active[i].want_scene = c.scene;
                        self.active[i].want_anchor = c.at;
                        self.active[i].want_blocks = 0;
                    }
                    return;
                }
                if let Some(clip) = clip_at(grid, c.track, c.scene).cloned() {
                    if let Some(i) = self.state_of(c.track, true) {
                        let slot = clip.grid_slot as i32;
                        let mode = grid.slots[slot as usize].mode;
                        // toggle: the next press stops the clip
                        if mode == lynx_core::song::project::LaunchMode::Toggle
                            && self.active[i].current.slot == slot
                            && self.active[i].current.until == NEVER
                            && self.active[i].next.slot < 0
                        {
                            self.stop_track(song, grid, i, now, runtime);
                            return;
                        }
                        self.active[i].held_slot = if mode == lynx_core::song::project::LaunchMode::Gate
                            || mode == lynx_core::song::project::LaunchMode::Repeat
                        {
                            slot
                        } else {
                            -1
                        };
                        self.active[i].repeat_every = if mode == lynx_core::song::project::LaunchMode::Repeat {
                            slot_quant(song, grid, slot)
                        } else {
                            0.0
                        };
                        self.launch(song, grid, index, i, slot, now, runtime);
                    }
                }
            }
            CommandType::Release => {
                if let Some(i) = self.state_of(c.track, false) {
                    if self.active[i].held_slot >= 0 {
                        let held = self.active[i].held_slot;
                        let same = clip_at(grid, c.track, c.scene).is_some_and(|clip| clip.grid_slot as i32 == held);
                        if !same {
                            return;
                        }
                        let gate = grid.slots[held as usize].mode == lynx_core::song::project::LaunchMode::Gate;
                        self.active[i].held_slot = -1;
                        self.active[i].repeat_every = 0.0;
                        if gate {
                            // up stops the clip
                            self.stop_track(song, grid, i, now, runtime);
                        }
                    }
                }
            }
            CommandType::LaunchScene => self.launch_scene(song, grid, index, c.scene, now, false, runtime),
            CommandType::StopTrack => {
                if let Some(i) = self.state_of(c.track, false) {
                    self.stop_track(song, grid, i, now, runtime);
                }
            }
            CommandType::StopAll => {
                for i in 0..self.active.len() {
                    self.stop_track(song, grid, i, now, runtime.as_deref_mut());
                }
                self.follow_scene = -1;
                self.follow_scene_at = NEVER;
            }
            CommandType::CancelLaunch => {
                for t in &mut self.active {
                    if t.next.slot >= 0 && t.next.from > now {
                        t.next = Play::new();
                        t.held_slot = -1;
                        t.repeat_every = 0.0;
                    }
                }
            }
            CommandType::TrackBackToArrangement => {
                if c.track < 0 || c.track >= MAX_TRACKS {
                    return;
                }
                if let Some(i) = self.state_of(c.track, false) {
                    self.active[i].next = Play::new();
                    if self.active[i].current.slot >= 0 {
                        self.active[i].current.until = self.active[i]
                            .current
                            .until
                            .min((now - 1.0e-6).ceil().max(self.active[i].current.from));
                    }
                }
                if self.taken_tracks.get(c.track as usize) {
                    self.back_tracks.set(c.track as usize, true);
                    self.taken_tracks.set(c.track as usize, false);
                }
            }
            CommandType::BackToArrangement => {
                // at once: the grid's clips end here and the Playlist resumes in this block
                for i in 0..self.active.len() {
                    self.active[i].next = Play::new();
                    if self.active[i].current.slot >= 0 {
                        self.active[i].current.until = self.active[i]
                            .current
                            .until
                            .min((now - 1.0e-6).ceil().max(self.active[i].current.from));
                    }
                }
                self.back_tracks = self.taken_tracks.clone();
                self.taken_tracks = TrackMask::new();
            }
            CommandType::Reset => {
                self.follow_scene = -1;
                self.follow_scene_at = NEVER;
                for i in 0..self.active.len() {
                    if self.active[i].rec_scene >= 0 {
                        self.drop_next_recording(i, runtime.as_deref_mut());
                        self.active[i].rec_until = self.active[i].rec_from; // (nothing of it is kept)
                        self.active[i].rec_then_play = false;
                        self.tell_take(i, runtime.as_deref_mut());
                    }
                }
                self.active.clear();
                self.taken_tracks = TrackMask::new();
                self.back_tracks = TrackMask::new();
            }
        }
    }

    fn launch_scene(
        &mut self,
        song: &Song,
        grid: &ClipGrid,
        index: &[i32],
        scene: i32,
        now: f64,
        by_follow: bool,
        mut runtime: Option<&mut Runtime>,
    ) {
        let quant = quant_ticks(grid.global_quant, song.meter());
        let start = if by_follow { now } else { next_grid(now, quant) };
        // a track with no clip in the scene stops, if its slot has a stop button
        let mut to_stop = Vec::new();
        for i in 0..self.active.len() {
            let track = self.active[i].track;
            if clip_at(grid, track, scene).is_none() && has_stop_button(grid, track, scene) {
                if by_follow {
                    self.active[i].next = Play::new();
                    if self.active[i].current.slot >= 0 {
                        self.active[i].current.until = self.active[i].current.until.min(now.max(self.active[i].current.from));
                    }
                } else {
                    to_stop.push(i);
                }
            }
        }
        for i in to_stop {
            self.stop_track(song, grid, i, now, runtime.as_deref_mut());
        }
        self.follow_launch = by_follow;
        let launches: Vec<(i32, i32)> = grid
            .clips
            .iter()
            .filter(|clip| {
                clip.grid_slot >= 0
                    && (clip.grid_slot as usize) < grid.slots.len()
                    && grid.slots[clip.grid_slot as usize].scene == scene
                    && clip.track >= 0
                    && clip.track < MAX_TRACKS
            })
            .map(|clip| (clip.track, clip.grid_slot as i32))
            .collect();
        for (track, slot) in launches {
            if let Some(i) = self.state_of(track, true) {
                self.launch(song, grid, index, i, slot, now, runtime.as_deref_mut());
            }
        }
        self.follow_launch = false;
        // a scene launched replaces any scene follow action that waits; its own acts its Follow Action Time after
        self.follow_scene = -1;
        self.follow_scene_at = NEVER;
        if scene_follows(grid, scene) {
            self.follow_scene = scene;
            self.follow_scene_at = start + 1.max(grid.scenes[scene as usize].follow.ticks) as f64;
        }
    }

    fn scene_follow(&mut self, song: &Song, grid: &ClipGrid, index: &[i32], at: f64, runtime: Option<&mut Runtime>) {
        let scene = self.follow_scene;
        self.follow_scene = -1;
        self.follow_scene_at = NEVER;
        if !scene_follows(grid, scene) {
            return;
        }
        let f = grid.scenes[scene as usize].follow.clone();
        let (a, b) = (f.chance_a.max(0), f.chance_b.max(0));
        if a + b <= 0 {
            return;
        }
        let use_a = (self.next_random() % (a + b) as u32) < a as u32;
        let outcome = scene_follow_target(
            grid,
            scene,
            if use_a { f.a } else { f.b },
            if use_a { f.jump_a } else { f.jump_b },
            self.next_random(),
        );
        if outcome.stops {
            // every clip ends there
            for i in 0..self.active.len() {
                self.active[i].next = Play::new();
                if self.active[i].current.slot >= 0 {
                    self.active[i].current.until = self.active[i].current.until.min(at.max(self.active[i].current.from));
                }
            }
            return;
        }
        if outcome.scene >= 0 {
            self.launch_scene(song, grid, index, outcome.scene, at, true, runtime);
        }
    }

    fn add_cut(&mut self, grid: &ClipGrid, index: &[i32], p: &Play, at: f64) {
        let Some(clip) = clip_of_slot(grid, index, p.slot) else { return };
        if self.cuts.len() >= Self::MAX_CUTS {
            return;
        }
        let length = 1.max(clip.length) as f64;
        self.cuts.push(Cut { slot: p.slot, position: (at - p.anchor).max(0.0) % length + clip.offset as f64, at });
    }

    /// Before stop_all: the passes the stop cuts short are recorded up to there.
    pub fn record_stop(&self, grid: &ClipGrid, index: &[i32], runtime: Option<&mut Runtime>) {
        let mut rt = runtime;
        for i in 0..self.active.len() {
            self.record_partial(grid, index, i, self.last_end, rt.as_deref_mut());
        }
    }

    /// Transport stopped: every clip ends at once.
    pub fn stop_all(&mut self, mut runtime: Option<&mut Runtime>, give_back: bool) {
        // a recording into a slot ends where the transport stopped
        for i in 0..self.active.len() {
            if self.active[i].rec_scene >= 0 {
                let last_end = self.last_end;
                self.active[i].rec_until = if self.active[i].rec_started {
                    self.active[i].rec_until.min(last_end.max(self.active[i].rec_from + 1.0))
                } else {
                    self.active[i].rec_from
                };
                self.active[i].rec_then_play = false;
            }
        }
        if let Some(rt) = runtime {
            for i in 0..self.active.len() {
                if self.active[i].rec_scene >= 0 {
                    let take = RecordedTake {
                        track: self.active[i].track,
                        scene: self.active[i].rec_scene,
                        from: self.active[i].rec_from,
                        until: self.active[i].rec_from.max(self.active[i].rec_until),
                        then_play: false,
                    };
                    rt.takes.push(take);
                }
            }
            for v in &rt.tracks {
                v.playing.store(-1, Ordering::Relaxed);
                v.pending.store(-1, Ordering::Relaxed);
                v.stopping.store(false, Ordering::Relaxed);
                v.recording.store(-1, Ordering::Relaxed);
                v.record_pending.store(-1, Ordering::Relaxed);
                if give_back {
                    v.taken.store(false, Ordering::Relaxed);
                }
            }
            rt.any_playing.store(false, Ordering::Relaxed);
            rt.running.store(false, Ordering::Relaxed);
        }
        self.active.clear();
        self.num_virtual = 0;
        self.cuts.clear();
        self.takeovers.clear();
        self.follow_scene = -1;
        self.follow_scene_at = NEVER;
        self.back_tracks = TrackMask::new();
        if give_back {
            self.taken_tracks = TrackMask::new();
        }
    }

    /// Audio thread: applies commands, advances plays; `virtual_clip` then holds this block's passes.
    pub fn process(
        &mut self,
        song: &Song,
        grid: &ClipGrid,
        index: &[i32],
        mut runtime: Option<&mut Runtime>,
        clock: f64,
        block_ticks: f64,
        song_tick: f64,
    ) {
        self.num_virtual = 0;
        self.cuts.clear();
        self.takeovers.clear();
        self.back_tracks = TrackMask::new();
        let end = clock + block_ticks;
        self.last_end = end;
        let recording = runtime.as_ref().is_some_and(|r| r.recording.load(Ordering::Relaxed));
        let song_at = |c: f64| song_tick + (c - clock);

        if let Some(rt) = runtime.as_deref_mut() {
            store_f64(&rt.clock_now, clock);
            store_f64(&rt.clock_minus_song, clock - song_tick);
        }
        let mut commands = Vec::new();
        if let Some(rt) = runtime.as_deref_mut() {
            while let Some(c) = rt.commands.pop() {
                commands.push(c);
            }
        }
        for c in commands {
            self.apply(song, grid, index, &c, clock, runtime.as_deref_mut());
        }

        // recordings into slots and the launches that wait for their recorded clip
        for i in 0..self.active.len() {
            if self.active[i].want_scene >= 0 {
                if let Some(clip) = clip_at(grid, self.active[i].track, self.active[i].want_scene).cloned() {
                    // position 0 at the anchor; it plays from the anchor, or from now when the clip arrived after it
                    let slot = clip.grid_slot as i32;
                    let from = self.active[i].want_anchor.max((clock - 1.0e-6).ceil());
                    let length = 1.max(clip.length) as f64;
                    let anchor = self.active[i].want_anchor;
                    self.active[i].next = Play { slot, anchor, from, ..Play::new() };
                    if !grid.slots[slot as usize].r#loop {
                        self.active[i].next.until = anchor + ((from - anchor) / length + 1.0e-9).floor().mul_add(length, length);
                    }
                    self.schedule_follow(grid, index, i);
                    self.active[i].want_scene = -1;
                } else {
                    self.active[i].want_blocks += 1;
                    if self.active[i].want_blocks > 4000 {
                        // (it never came: an undo, another project)
                        self.active[i].want_scene = -1;
                    }
                }
            }
            if self.active[i].rec_scene < 0 {
                continue;
            }
            if !self.active[i].rec_started && self.active[i].rec_from < end {
                self.active[i].rec_started = true;
                // the track is the grid's from here on, as when a clip starts
                let track = self.active[i].track;
                if track >= 0 && track < MAX_TRACKS && !self.taken_tracks.get(track as usize) {
                    self.taken_tracks.set(track as usize, true);
                    if self.takeovers.len() < Self::MAX_ACTIVE {
                        self.takeovers.push(Takeover { track, at: self.active[i].rec_from.max(clock) });
                    }
                }
            }
            if self.active[i].rec_started && self.active[i].rec_until < end {
                if !self.active[i].rec_told {
                    self.tell_take(i, runtime.as_deref_mut());
                }
                let ended = self.active[i].rec_until;
                {
                    let t = &mut self.active[i];
                    t.rec_scene = -1;
                    t.rec_from = NEVER;
                    t.rec_until = NEVER;
                    t.rec_started = false;
                    t.rec_told = false;
                }
                // the slot queued by another record button records from here, while the take that ended plays on
                if self.active[i].rec_next_scene >= 0 {
                    let scene = self.active[i].rec_next_scene;
                    let length = self.active[i].rec_next_length;
                    self.active[i].rec_next_scene = -1;
                    self.active[i].rec_next_length = 0.0;
                    if clip_at(grid, self.active[i].track, scene).is_some() {
                        Self::tell_cancelled(runtime.as_deref_mut(), self.active[i].track, scene);
                    } else {
                        let t = &mut self.active[i];
                        t.rec_scene = scene;
                        t.rec_from = ended;
                        t.rec_until = if length > 0.0 { ended + length } else { NEVER };
                        t.rec_started = true;
                        t.rec_then_play = length > 0.0;
                        t.rec_told = false;
                        if length > 0.0 {
                            self.tell_take(i, runtime.as_deref_mut());
                        }
                    }
                }
            }
        }

        // a scene's follow action due in this block launches its target before the tracks advance
        for _guard in 0..4 {
            if self.follow_scene_at >= end {
                break;
            }
            let at = self.follow_scene_at.max(clock);
            self.scene_follow(song, grid, index, at, runtime.as_deref_mut());
        }

        for i in 0..self.active.len() {
            for _guard in 0..8 {
                let pending = if self.active[i].next.slot >= 0 { self.active[i].next.from } else { NEVER };
                let ev = pending.min(self.active[i].current.until).min(self.active[i].current.follow_at);
                if ev >= end {
                    break;
                }
                if ev == self.active[i].current.follow_at
                    && ev < pending
                    && ev < self.active[i].current.until
                {
                    self.follow(song, grid, index, i, ev);
                    continue;
                }
                if ev == pending {
                    if self.active[i].current.slot >= 0 {
                        self.active[i].current.until = self.active[i].current.until.min(ev);
                        let p = self.active[i].current;
                        self.add_cut(grid, index, &p, ev);
                    }
                    self.active[i].previous = self.active[i].current;
                    self.active[i].current = self.active[i].next;
                    self.active[i].next = Play::new();
                    self.active[i].current.recorded = recording;
                    // repeat: while held, it starts over at the quantisation rate
                    if self.active[i].repeat_every > 0.0 && self.active[i].held_slot == self.active[i].current.slot {
                        self.active[i].next = self.active[i].current;
                        self.active[i].next.from = self.active[i].current.from + self.active[i].repeat_every;
                        self.active[i].next.anchor =
                            self.active[i].next.from - (self.active[i].current.from - self.active[i].current.anchor);
                        self.active[i].next.recorded = false;
                        self.schedule_follow(grid, index, i);
                    }
                    let track = self.active[i].track;
                    if track >= 0 && track < MAX_TRACKS && !self.taken_tracks.get(track as usize) {
                        self.taken_tracks.set(track as usize, true);
                        if self.takeovers.len() < Self::MAX_ACTIVE {
                            self.takeovers.push(Takeover { track, at: ev });
                        }
                    }
                } else {
                    let p = self.active[i].current;
                    self.add_cut(grid, index, &p, ev);
                    self.active[i].previous = self.active[i].current;
                    self.active[i].current = Play::new();
                }
            }
        }

        // this block's passes
        for i in 0..self.active.len() {
            for which in [false, true] {
                let mut p = if which { self.active[i].current } else { self.active[i].previous };
                add_play(&mut p, song, grid, index, clock, end, &song_at, recording, &mut self.virtuals, &mut self.num_virtual, runtime.as_deref_mut());
                if which {
                    self.active[i].current = p;
                } else {
                    self.active[i].previous = p;
                }
            }
            let track = self.active[i].track;
            if let Some(rt) = runtime.as_deref_mut() {
                if track >= 0 && track < MAX_TRACKS {
                    let view = &rt.tracks[track as usize];
                    let scene_of = |slot: i32| {
                        if slot >= 0 && (slot as usize) < grid.slots.len() { grid.slots[slot as usize].scene } else { -1 }
                    };
                    let playing_now = if self.active[i].current.slot >= 0 && self.active[i].current.from <= end {
                        self.active[i].current.slot
                    } else {
                        -1
                    };
                    view.playing.store(scene_of(playing_now), Ordering::Relaxed);
                    view.pending.store(scene_of(self.active[i].next.slot), Ordering::Relaxed);
                    view.stopping.store(
                        playing_now >= 0 && self.active[i].current.stopping && self.active[i].next.slot < 0,
                        Ordering::Relaxed,
                    );
                    view.recording.store(if self.active[i].rec_started { self.active[i].rec_scene } else { -1 }, Ordering::Relaxed);
                    view.record_pending.store(
                        if self.active[i].rec_started { self.active[i].rec_next_scene } else { self.active[i].rec_scene },
                        Ordering::Relaxed,
                    );
                    if self.active[i].rec_scene >= 0 {
                        store_f64(&view.record_from, self.active[i].rec_from);
                    }
                    if playing_now >= 0 {
                        store_f64(&view.anchor, self.active[i].current.anchor);
                    }
                    if let Some(clip) = clip_of_slot(grid, index, playing_now) {
                        let length = 1.max(clip.length) as f64;
                        store_f32(&view.progress, ((clock - self.active[i].current.anchor).max(0.0) % length / length) as f32);
                    }
                }
            }
        }

        let mut any = false;
        let mut i = 0;
        while i < self.active.len() {
            let idle = self.active[i].current.slot < 0
                && self.active[i].next.slot < 0
                && self.active[i].rec_scene < 0
                && self.active[i].want_scene < 0
                && (self.active[i].previous.slot < 0 || self.active[i].previous.until < clock - 1.0);
            if idle {
                if let Some(rt) = runtime.as_deref_mut() {
                    let track = self.active[i].track;
                    if track >= 0 && track < MAX_TRACKS {
                        let v = &rt.tracks[track as usize];
                        v.playing.store(-1, Ordering::Relaxed);
                        v.pending.store(-1, Ordering::Relaxed);
                        v.stopping.store(false, Ordering::Relaxed);
                        v.recording.store(-1, Ordering::Relaxed);
                        v.record_pending.store(-1, Ordering::Relaxed);
                    }
                }
                self.active.swap_remove(i);
                continue;
            }
            any = true;
            i += 1;
        }
        if let Some(rt) = runtime {
            rt.any_playing.store(any, Ordering::Relaxed);
            for t in &self.takeovers {
                rt.tracks[t.track as usize].taken.store(true, Ordering::Relaxed);
            }
            if !self.back_tracks.none() {
                for t in 0..MAX_TRACKS as usize {
                    if self.back_tracks.get(t) {
                        rt.tracks[t].taken.store(false, Ordering::Relaxed);
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_play(
    p: &mut Play,
    song: &Song,
    grid: &ClipGrid,
    index: &[i32],
    clock: f64,
    end: f64,
    song_at: &dyn Fn(f64) -> f64,
    recording: bool,
    virtuals: &mut [VirtualClip],
    num_virtual: &mut usize,
    mut runtime: Option<&mut Runtime>,
) {
    if p.slot < 0 || p.until < clock - 1.0 || p.from >= end {
        return;
    }
    let Some(clip) = clip_of_slot(grid, index, p.slot) else { return };
    let clip = clip.clone();
    if clip.muted || song.is_track_muted(clip.track) {
        return;
    }
    let length = 1.max(clip.length) as f64;
    let mut k = ((p.from.max(clock - 1.0) - p.anchor) / length).floor();
    for _guard in 0..4 {
        if *num_virtual >= Player::MAX_VIRTUAL {
            break;
        }
        let ws = p.anchor + k * length;
        let we = ws + length;
        if ws >= end {
            break;
        }
        let vs = ws.max(p.from);
        let ve = we.min(p.until);
        k += 1.0;
        if ve <= vs || ve < clock - 1.0 {
            continue;
        }
        // recording: a pass becomes a Playlist clip once it ends
        if p.recorded && vs >= clock - 1.0e-6 && vs < end {
            p.song_from = song_at(vs);
        }
        if p.recorded && recording && ve >= clock && ve < end && ve > vs {
            if let Some(rt) = runtime.as_deref_mut() {
                rt.recorded.push(RecordedPass { slot: p.slot, song_tick: p.song_from, length: ve - vs, offset: vs - ws });
            }
        }
        let mut v = VirtualClip { clip: clip.clone(), slot: p.slot, pass: (k - 1.0).max(0.0) as i64 };
        v.clip.start = vs.round() as i64;
        v.clip.length = 1.max(ve.round() as i64 - v.clip.start);
        v.clip.offset = clip.offset + (vs - ws).round() as i64;
        if clip.kind == ClipKind::Audio {
            // the fades belong to the clip's own start / end only
            if vs > ws + 0.5 {
                v.clip.fade_in = 0;
            }
            if ve < we - 0.5 {
                v.clip.fade_out = 0;
            }
        }
        virtuals[*num_virtual] = v;
        *num_virtual += 1;
    }
}

/// Schedules the Player's passes of this block.
#[allow(clippy::too_many_arguments)]
pub fn schedule_passes(
    song: &Song,
    player: &Player,
    clock: f64,
    num_samples: i32,
    tps: f64,
    out: &mut EventBuffer,
    index: Option<&ScheduleIndex>,
    fill: bool,
) {
    if player.virtual_count() == 0 {
        return;
    }
    for i in 0..player.virtual_count() {
        let v = player.virtual_clip(i);
        schedule_single_clip(song, &v.clip, SLOT_KEY_BASE + v.slot as usize, clock, num_samples, tps, out, index, v.pass, fill);
    }
    out.sort_by_offset();
}

// The notes of `clip`'s pattern sounding at `position` end `offset_ticks` into the block, before anything starts there.
fn cut_pattern_notes(
    song: &Song,
    clip: &Clip,
    position: f64,
    offset_ticks: f64,
    sample: i32,
    index: Option<&ScheduleIndex>,
    out: &mut EventBuffer,
    notes: &mut ScheduledNotes,
) {
    if clip.pattern < 0 || clip.pattern as usize >= song.patterns.len() {
        return;
    }
    let p = &song.patterns[clip.pattern as usize];
    let period = 1.max(
        index
            .and_then(|i| i.pattern_length.get(clip.pattern as usize).copied())
            .unwrap_or_else(|| p.effective_length(song.meter())),
    );
    let loops = stretched_clips_loop() && clip.offset + clip.length > period;
    let at = position.max(0.0);
    let mut slack = TICKS_PER_STEP as f64 + index.map_or(0, |i| i.max_shift) as f64;
    if let Some(g) = groove::of_clip(song, clip) {
        // (a groove may have moved the note later)
        slack += groove::max_shift(g, song.grooves.amount) as f64;
    }
    for n in p.notes.iter() {
        let start = n.start as f64;
        if !loops && start >= at {
            break; // (the notes are sorted by start)
        }
        if n.muted || (loops && n.start >= period) {
            continue;
        }
        let mut since = at - start;
        if loops {
            since %= period as f64;
            if since <= 0.0 {
                since += period as f64; // (0: it starts just now; the pass before's is the one that may be sounding)
            }
            if since > at {
                continue; // no pass has played it yet
            }
        }
        if since >= n.length as f64 + slack {
            continue;
        }
        if notes.shorten(n.channel, n.key, offset_ticks) {
            out.add(NoteEvent {
                r#type: NoteEventType::Off,
                channel: n.channel,
                key: n.key,
                velocity: 0.0,
                sample_offset: sample,
                ..Default::default()
            });
        }
    }
}

// A track was just taken `offset_ticks` into the block: what its Playlist clips were sounding ends there.
#[allow(clippy::too_many_arguments)]
fn cut_playlist_track(
    song: &Song,
    track: i32,
    song_tick: f64,
    offset_ticks: f64,
    sample: i32,
    index: Option<&ScheduleIndex>,
    out: &mut EventBuffer,
    notes: &mut ScheduledNotes,
) {
    let lp = 1.max(index.map_or_else(|| song.song_length(), |i| i.song_length)) as f64;
    let at = song_tick.max(0.0) % lp;
    for (i, clip) in song.playlist.iter().enumerate() {
        if clip.track != track || clip.muted || clip.start as f64 > at || clip.end() as f64 <= at {
            continue;
        }
        if clip.kind == ClipKind::Audio && clip.channel >= 0 {
            out.add(NoteEvent {
                r#type: NoteEventType::Off,
                channel: clip.channel,
                key: audio_clip_key(i),
                sample_offset: sample,
                ..Default::default()
            });
        } else if clip.kind == ClipKind::Pattern {
            cut_pattern_notes(
                song,
                clip,
                at - clip.start as f64 + clip.offset as f64,
                offset_ticks,
                sample,
                index,
                out,
                notes,
            );
        }
    }
}

/// One block of the song while the project has a grid.
#[allow(clippy::too_many_arguments)]
pub fn play_block(
    runtime: &mut Runtime,
    song: &Song,
    grid: &ClipGrid,
    grid_index: &[i32],
    start_tick: f64,
    num_samples: i32,
    tps: f64,
    out: &mut EventBuffer,
    resume: bool,
    index: Option<&ScheduleIndex>,
    wrap: bool,
    chase: bool,
    notes: &mut ScheduledNotes,
    fill: bool,
) {
    if num_samples <= 0 || tps <= 0.0 {
        return;
    }
    let clock = runtime.clock;
    // the Player lives inside the Runtime; move it out so both sides can be borrowed (the C++ aliases them)
    let mut player = std::mem::take(&mut runtime.player);
    player.process(song, grid, grid_index, Some(runtime), clock, num_samples as f64 * tps, start_tick);
    runtime.player = player;

    let sample_of = |at: f64| ((at - clock) / tps).round().clamp(0.0, (num_samples - 1) as f64) as i32;
    // the ends first: on a shared sample, the note that ends must not take the one that starts with it
    let takeovers: Vec<(i32, f64)> =
        (0..runtime.player.takeover_count()).map(|i| (runtime.player.takeover_track(i), runtime.player.takeover_at(i))).collect();
    for (track, at) in takeovers {
        cut_playlist_track(
            song,
            track,
            start_tick + (at - clock),
            at - clock,
            sample_of(at),
            index,
            out,
            notes,
        );
    }
    let cuts: Vec<Cut> = (0..runtime.player.cut_count()).map(|i| runtime.player.cut(i)).collect();
    for cut in cuts {
        if let Some(clip) = clip_of_slot(grid, grid_index, cut.slot) {
            if clip.kind == ClipKind::Pattern {
                cut_pattern_notes(song, clip, cut.position, cut.at - clock, sample_of(cut.at), index, out, notes);
            }
        }
    }
    let taken = runtime.player.taken().clone();
    let given_back = runtime.player.given_back().clone();
    schedule_song_around(song, &taken, &given_back, start_tick, num_samples, tps, out, resume, index, wrap, chase, fill);
    let player = &runtime.player;
    schedule_passes(song, player, clock, num_samples, tps, out, index, fill);
    out.sort_by_offset();
    runtime.clock = clock + num_samples as f64 * tps;
    runtime.running.store(true, Ordering::Relaxed);
}

/// After `play_block`, the grid's audio clips of the marked channels that are in progress start in the middle.
#[allow(clippy::too_many_arguments)]
pub fn resume_audio(
    runtime: &Runtime,
    song: &Song,
    channels: &[u8],
    clock: f64,
    start_tick: f64,
    num_samples: i32,
    tps: f64,
    out: &mut EventBuffer,
    index: Option<&ScheduleIndex>,
    wrap: bool,
) {
    let player = &runtime.player;
    let mut any = false;
    for i in 0..player.virtual_count() {
        let v = player.virtual_clip(i);
        if v.clip.kind == ClipKind::Audio
            && v.clip.channel >= 0
            && (v.clip.channel as usize) < channels.len()
            && channels[v.clip.channel as usize] != 0
        {
            any = resume_audio_clip_at(song, &v.clip, SLOT_KEY_BASE + v.slot as usize, clock, tps, out) || any;
        }
    }
    if any {
        out.sort_by_offset();
    }
    schedule_resumed_audio(song, channels, start_tick, num_samples, tps, out, index, wrap, Some(player.taken()));
}
