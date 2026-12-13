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
