//! Port of `core/SessionOps.{h,cpp}`: the clip grid as a place to work - recording into slots and moving clips
//! about. Pure song operations and the recorder's arithmetic; the launch engine is `cliplauncher` (core model)
//! / lynx-engine's `clip_launcher` (live half).
//!
//! Boundaries: `RecordedEvent` (`core/Recorder.h`) and `ScoreEntry` (`core/ScoreLog.h`) live in lynx-engine
//! today, so the fields SessionOps reads are kept as documented views here, as elsewhere in this crate.

use std::collections::BTreeMap;

use super::automation::{MAX_TEMPO, MIN_TEMPO};
use super::channel::{ChannelDef, InstrumentKind, AUDIO_CLIP_DECLICK_MODE};
use super::cliplauncher as launcher;
use super::meter::{Meter, TICKS_PER_STEP};
use super::pattern::Pattern;
use super::playlistops::pltracks::{clone_tracks, CloneOptions};
use super::project::{ClipGridScene, ClipGridSlot};
use super::rackops::new_pattern_name;
use super::trackclips;
use super::{Clip, ClipKind, Note, Song, PPQ};

/// `core/Recorder.h`'s RecordedEvent, the fields SessionOps reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecordedEvent {
    pub tick: f64,
    pub channel: i32,
    pub key: i32,
    pub velocity: f32,
    pub on: bool,
    pub expression: bool,
    pub fine_pitch: f32,
    pub mod_x: f32,
    pub mod_y: f32,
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

/// `core/ScoreLog.h`'s Entry, the fields SessionOps reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScoreEntry {
    pub start_ms: f64,
    pub end_ms: f64, // < 0 while the key is still held
    pub channel: i32,
    pub key: i32,
    pub velocity: f32,
    pub start_tick: f64,
    pub recorded: bool,
}

impl Default for ScoreEntry {
    fn default() -> Self {
        Self { start_ms: 0.0, end_ms: -1.0, channel: 0, key: 60, velocity: 0.78, start_tick: -1.0, recorded: false }
    }
}

// --- recording: when ---------------------------------------------------------------------------------------------------

/// The next point of a grid of `quant` ticks at or after `now` (quant 0: now itself, on a whole tick).
pub fn next_point(now: f64, quant: f64) -> f64 {
    if quant > 0.0 {
        (now / quant - 1.0e-9).ceil() * quant
    } else {
        (now - 1.0e-6).ceil()
    }
}

/// Where a recording asked for at `now` starts.
pub fn record_start(now: f64, quant: f64) -> f64 {
    next_point(now, quant)
}

/// Where a recording that started at `from` ends when asked to at `now`. `fixed_length` > 0: exactly that long.
pub fn record_end(from: f64, now: f64, quant: f64, fixed_length: f64) -> f64 {
    if fixed_length > 0.0 {
        return from + fixed_length;
    }
    let at = next_point(now.max(from), quant);
    let least = from + if quant > 0.0 { quant } else { 1.0 };
    if at < least - 1.0e-9 { least } else { at }
}

// --- recording: what ---------------------------------------------------------------------------------------------------

fn to_grid(tick: i64, grid: i64) -> i64 {
    if grid <= 1 {
        tick
    } else {
        (tick + grid / 2) / grid * grid
    }
}

fn note_of(on: &RecordedEvent) -> Note {
    let mut n = Note::default();
    n.channel = on.channel;
    n.key = on.key;
    n.velocity = on.velocity.clamp(1.0 / 127.0, 1.0);
    if on.expression {
        n.fine_pitch = on.fine_pitch;
        n.mod_x = on.mod_x;
    }
    n
}

// Pairs each "on" with the next event of its channel and key: its "off", or the next strike of the same key.
fn for_each_pair(events: &[RecordedEvent], mut f: impl FnMut(&RecordedEvent, Option<&RecordedEvent>)) {
    for (i, on) in events.iter().enumerate() {
        if !on.on {
            continue;
        }
        let end = (i + 1..events.len()).find(|&k| events[k].channel == on.channel && events[k].key == on.key);
        f(on, end.map(|k| &events[k]));
    }
}

/// The notes of a take: starts in [from - early, until), quantised to `grid`.
pub fn take_notes(events: &[RecordedEvent], from: f64, until: f64, grid: i64, early: i64) -> Vec<Note> {
    let mut notes = Vec::new();
    let length = (until - from).round() as i64;
    if length <= 0 {
        return notes;
    }
    for_each_pair(events, |on, off| {
        if on.tick < from - early as f64 || on.tick >= until {
            return;
        }
        let played = ((on.tick - from).round() as i64).max(0);
        let mut start = to_grid(played, grid);
        if start >= length {
            start = 0;
        }
        let end = off.map_or(length as f64, |o| (o.tick - from).min(length as f64));
        let mut n = note_of(on);
        n.start = start;
        n.length = (end.round() as i64 - played).clamp(1, length - start);
        if let Some(o) = off {
            if !o.on && o.expression {
                n.mod_y = o.mod_y;
            }
        }
        notes.push(n);
    });
    notes.sort_by_key(|n| n.start);
    notes
}

/// Overdub: each note lands where the loop was when it was played; one held across the loop's end is cut there.
pub fn overdub_notes(events: &[RecordedEvent], anchor: f64, length: i64, grid: i64) -> Vec<Note> {
    let mut notes = Vec::new();
    if length <= 0 {
        return notes;
    }
    for_each_pair(events, |on, off| {
        let Some(off) = off else { return };
        if on.tick < anchor {
            return;
        }
        let played = ((on.tick - anchor) % length as f64).round() as i64;
        let mut start = to_grid(played % length, grid);
        if start >= length {
            start = 0;
        }
        let mut n = note_of(on);
        n.start = start;
        n.length = ((off.tick - on.tick).round() as i64).clamp(1, length - start);
        if !off.on && off.expression {
            n.mod_y = off.mod_y;
        }
        notes.push(n);
    });
    notes.sort_by_key(|n| n.start);
    notes
}

/// Adds overdubbed notes to a pattern (sorted; a note that would double one already there replaces it).
pub fn merge_notes(pattern: &mut Pattern, notes: &[Note]) {
    for n in notes {
        let same = pattern
            .notes
            .edit()
            .iter_mut()
            .find(|o| o.channel == n.channel && o.key == n.key && o.start == n.start);
        if let Some(o) = same {
            *o = n.clone();
        } else {
            pattern.notes.push(n.clone());
        }
    }
    pattern.sort_notes();
}

fn track_colour(song: &Song, track: i32) -> u32 {
    if track >= 0 && (track as usize) < song.playlist_tracks.len() {
        song.playlist_tracks[track as usize].colour
    } else {
        0
    }
}

fn slot_free(song: &Song, track: i32, scene: i32) -> bool {
    match &song.clip_grid {
        None => true,
        Some(grid) => launcher::clip_at(grid, track, scene).is_none(),
    }
}

/// The name of a MIDI clip recorded into a slot: the track's name and the first free number from 1.
pub fn recorded_clip_name(song: &Song, track_name: &str) -> String {
    let taken = |name: &str| {
        song.patterns.iter().any(|p| p.name == name)
            || song.clip_grid.as_ref().is_some_and(|g| g.slots.iter().any(|s| s.name == name))
    };
    for n in 1.. {
        let name = format!("{track_name} {n}");
        if !taken(&name) {
            return name;
        }
    }
    unreachable!()
}

/// A slot recording's length counter as "bars.beats.sixteenths", each counted from 0.
pub fn length_counter(ticks: f64, meter: Meter) -> String {
    let whole = (ticks.max(0.0) + 1.0e-6).floor() as i64;
    let bar = meter.bar();
    let beat = meter.beat();
    let in_bar = whole % bar;
    format!("{}.{}.{}", whole / bar, in_bar / beat, (in_bar % beat) / (PPQ / 4))
}

/// A recorded MIDI clip in (track, scene). Returns the pattern's index (-1: the slot cannot take it).
pub fn place_recorded_pattern(song: &mut Song, track: i32, scene: i32, notes: Vec<Note>, length: i64, name: &str) -> i32 {
    if track < 0 || track >= launcher::MAX_TRACKS || scene < 0 || scene >= launcher::MAX_SCENES || length <= 0 {
        return -1;
    }
    let mut p = Pattern::default();
    p.name = if name.is_empty() { new_pattern_name(song) } else { name.to_string() };
    p.notes = crate::cowvector::CowVector::from_vec(notes);
    p.length_ticks = length;
    p.track_clip = true;
    p.sort_notes();
    song.patterns.push(p);
    let pattern = song.patterns.len() as i32 - 1;
    let mut clip = Clip::default();
    clip.pattern = pattern;
    clip.length = length;
    let slot = launcher::set_clip(song, track, scene, clip);
    if slot < 0 {
        song.patterns.pop();
        return -1;
    }
    let colour = track_colour(song, track);
    song.clip_grid.as_mut().unwrap().slots[slot as usize].colour = colour;
    pattern
}

/// A recorded audio clip in (track, scene). Returns the channel's index (-1: the slot cannot take it).
pub fn place_recorded_audio(
    song: &mut Song,
    track: i32,
    scene: i32,
    path: &str,
    name: &str,
    insert: i32,
    length: i64,
    offset: i64,
    offset_fraction: f32,
) -> i32 {
    if track < 0 || track >= launcher::MAX_TRACKS || scene < 0 || scene >= launcher::MAX_SCENES || length <= 0 || path.is_empty() {
        return -1;
    }
    let mut c = ChannelDef::default();
    c.name = name.to_string();
    c.instrument = InstrumentKind::AudioClip;
    c.sampler.declick_mode = AUDIO_CLIP_DECLICK_MODE;
    c.sample_path = path.to_string();
    c.mixer_track = if insert > 0 && (insert as usize) < song.mixer.size() { insert } else { song.claim_free_insert() };
    song.channels.push(c);
    let channel = song.channels.size() as i32 - 1;
    let mut clip = Clip::default();
    clip.kind = ClipKind::Audio;
    clip.channel = channel;
    clip.length = length;
    clip.offset = offset.max(0);
    clip.offset_fraction = offset_fraction;
    let slot = launcher::set_clip(song, track, scene, clip);
    if slot < 0 {
        song.channels.pop();
        return -1;
    }
    let colour = track_colour(song, track);
    let settings = &mut song.clip_grid.as_mut().unwrap().slots[slot as usize];
    settings.name = name.to_string();
    settings.colour = colour;
    channel
}

/// A new, empty MIDI clip in an empty slot: one bar long.
pub fn insert_empty_clip(song: &mut Song, track: i32, scene: i32) -> i32 {
    if !slot_free(song, track, scene) {
        return -1;
    }
    let bar = song.bar_ticks();
    place_recorded_pattern(song, track, scene, Vec::new(), bar, "")
}

// --- clips between slots -----------------------------------------------------------------------------------------------

/// What a slot holds: the clip and its settings (the clipboard's content).
#[derive(Clone, Debug, PartialEq)]
pub struct SlotClip {
    pub clip: Clip,
    pub settings: ClipGridSlot,
    pub track_clip: Option<Pattern>,
}

pub fn copy_of(song: &Song, track: i32, scene: i32) -> Option<SlotClip> {
    let grid = song.clip_grid.as_ref()?;
    let clip = launcher::clip_at(grid, track, scene)?;
    let mut content = SlotClip {
        clip: clip.clone(),
        settings: grid.slots[clip.grid_slot as usize].clone(),
        track_clip: None,
    };
    if clip.kind == ClipKind::Pattern && trackclips::is_track_clip(song, clip.pattern) {
        content.track_clip = Some(song.patterns[clip.pattern as usize].clone());
    }
    Some(content)
}

/// Puts a copied clip into (track, scene), replacing what is there.
pub fn paste(song: &mut Song, track: i32, scene: i32, content: &SlotClip) -> bool {
    let mut clip = content.clip.clone();
    clip.uid = 0;
    if let Some(tc) = &content.track_clip {
        if clip.kind == ClipKind::Pattern {
            let carried = trackclips::Carried { patterns: vec![(clip.pattern, tc.clone())] };
            let mut one = vec![clip.clone()];
            trackclips::materialize(song, &mut one, &carried);
            clip = one.into_iter().next().unwrap();
        }
    }
    let slot = launcher::set_clip(song, track, scene, clip);
    if slot < 0 {
        return false;
    }
    let mut settings = content.settings.clone();
    settings.scene = scene;
    settings.no_stop = false;
    if settings.groove != 0 && !song.grooves.grooves.iter().any(|g| g.id == settings.groove) {
        settings.groove = 0;
    }
    song.clip_grid.as_mut().unwrap().slots[slot as usize] = settings;
    true
}

/// Cut: the copy, and the slot emptied.
pub fn cut(song: &mut Song, track: i32, scene: i32) -> Option<SlotClip> {
    let content = copy_of(song, track, scene);
    if content.is_some() {
        launcher::clear_clip(song, track, scene);
    }
    content
}

/// Drag: the clip goes to the other slot (what was there is replaced); `copy` leaves the original where it was.
pub fn move_clip(song: &mut Song, from_track: i32, from_scene: i32, to_track: i32, to_scene: i32, copy: bool) -> bool {
    if from_track == to_track && from_scene == to_scene {
        return false;
    }
    let mut content = match copy_of(song, from_track, from_scene) {
        Some(c) => c,
        None => return false,
    };
    if !copy {
        content.track_clip = None;
    }
    let uid = content.clip.uid;
    if !paste(song, to_track, to_scene, &content) {
        return false;
    }
    if !copy {
        launcher::clear_clip(song, from_track, from_scene);
        let grid = song.clip_grid.as_mut().unwrap();
        for c in grid.clips.iter_mut() {
            if c.track == to_track && c.length > 0 && (c.grid_slot as usize) < grid.slots.len() && grid.slots[c.grid_slot as usize].scene == to_scene {
                c.uid = uid;
            }
        }
    }
    true
}

/// Duplicate: a copy in the slot below. Returns the copy's scene, -1: nothing.
pub fn duplicate(song: &mut Song, track: i32, scene: i32) -> i32 {
    let Some(content) = copy_of(song, track, scene) else { return -1 };
    if scene + 1 >= launcher::MAX_SCENES {
        return -1;
    }
    if paste(song, track, scene + 1, &content) { scene + 1 } else { -1 }
}

/// Duplicate (Live's, no question asked): the Playlist track cloned right after it, and its clip grid slots copied
/// into the clone's column. Returns the clone's track, or -1 (an empty track).
pub fn duplicate_track(song: &mut Song, track: i32) -> i32 {
    if track < 0 {
        return -1;
    }
    let old_channel = instrument_channel(song, track);
    let opts = CloneOptions { routing: true, ..CloneOptions::default() };
    let at = clone_tracks(song, &[track], opts);
    if at < 0 || song.clip_grid.is_none() {
        return at;
    }
    let new_channel = instrument_channel(song, at);
    let scenes = scene_count(song);
    let mut pattern_for: BTreeMap<i32, i32> = BTreeMap::new();
    for s in 0..scenes {
        let Some(mut content) = copy_of(song, track, s) else { continue };
        if old_channel >= 0 && new_channel >= 0 && old_channel != new_channel && content.clip.kind == ClipKind::Pattern {
            if content.track_clip.is_some() {
                move_notes_channel(content.track_clip.as_mut().unwrap(), old_channel, new_channel);
            } else {
                let p = content.clip.pattern;
                if p >= 0 && (p as usize) < song.patterns.len() {
                    let mapped = *pattern_for.entry(p).or_insert_with(|| {
                        let mut copy = song.patterns[p as usize].clone();
                        move_notes_channel(&mut copy, old_channel, new_channel);
                        song.patterns.push(copy);
                        (song.patterns.len() - 1) as i32
                    });
                    content.clip.pattern = mapped;
                }
            }
        }
        paste(song, at, s, &content);
    }
    at
}

fn instrument_channel(song: &Song, track: i32) -> i32 {
    if track >= 0 && (track as usize) < song.playlist_tracks.len() && song.playlist_tracks[track as usize].mode == super::links::PlaylistTrackMode::Instrument {
        song.playlist_tracks[track as usize].channel
    } else {
        -1
    }
}

fn move_notes_channel(pattern: &mut Pattern, from: i32, to: i32) {
    for n in pattern.notes.edit().iter_mut() {
        if n.channel == from {
            n.channel = to;
        }
    }
}

fn scene_count(song: &Song) -> i32 {
    let Some(grid) = &song.clip_grid else { return 0 };
    let mut scenes = grid.scenes.len() as i32;
    for slot in &grid.slots {
        scenes = scenes.max(slot.scene + 1);
    }
    scenes
}

/// Assign Track Color to Clips: every clip grid slot of `track` takes the track's colour. Returns how many changed.
pub fn assign_track_colour_to_clips(song: &mut Song, track: i32) -> i32 {
    if song.clip_grid.is_none() || track < 0 {
        return 0;
    }
    let colour = if (track as usize) < song.playlist_tracks.len() {
        song.playlist_tracks[track as usize].colour
    } else {
        0
    };
    let scenes = scene_count(song);
    let mut changed = 0;
    for s in 0..scenes {
        let has = launcher::clip_at(song.clip_grid.as_ref().unwrap(), track, s).is_some();
        if has {
            let grid = song.clip_grid.as_mut().unwrap();
            if let Some(settings) = launcher::settings_at(grid, track, s) {
                if settings.colour != colour {
                    settings.colour = colour;
                    changed += 1;
                }
            }
        }
    }
    changed
}

/// A rectangle of slots on the clipboard.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlotBlock {
    pub tracks: i32,
    pub scenes: i32,
    pub clips: Vec<SlotBlockItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SlotBlockItem {
    pub track: i32, // offset in the rectangle
    pub scene: i32,
    pub content: SlotClip,
}

impl SlotBlock {
    pub fn empty(&self) -> bool {
        self.clips.is_empty()
    }
}

/// The clips of tracks t0..t1, scenes s0..s1 (either order).
pub fn copy_block(song: &Song, mut t0: i32, mut s0: i32, mut t1: i32, mut s1: i32) -> SlotBlock {
    if t0 > t1 {
        std::mem::swap(&mut t0, &mut t1);
    }
    if s0 > s1 {
        std::mem::swap(&mut s0, &mut s1);
    }
    let mut block = SlotBlock::default();
    if t0 < 0 || s0 < 0 {
        return block;
    }
    block.tracks = t1 - t0 + 1;
    block.scenes = s1 - s0 + 1;
    for s in s0..=s1 {
        for t in t0..=t1 {
            if let Some(content) = copy_of(song, t, s) {
                block.clips.push(SlotBlockItem { track: t - t0, scene: s - s0, content });
            }
        }
    }
    block
}

/// Empties the slots of the rectangle.
pub fn clear_block(song: &mut Song, t0: i32, s0: i32, t1: i32, s1: i32) {
    if song.clip_grid.is_none() {
        return;
    }
    for s in s0.min(s1)..=s0.max(s1) {
        for t in t0.min(t1)..=t0.max(t1) {
            if t >= 0 && s >= 0 {
                launcher::clear_clip(song, t, s);
            }
        }
    }
}

/// Puts the block with its top-left corner on (track, scene). Returns the clips placed.
pub fn paste_block(song: &mut Song, track: i32, scene: i32, block: &SlotBlock) -> i32 {
    if track < 0 || scene < 0 {
        return 0;
    }
    let mut placed = 0;
    for item in &block.clips {
        let t = track + item.track;
        let s = scene + item.scene;
        if t >= launcher::MAX_TRACKS || s >= launcher::MAX_SCENES {
            continue;
        }
        if paste(song, t, s, &item.content) {
            placed += 1;
        }
    }
    placed
}

/// Duplicate of a rectangle: a copy right under it.
pub fn duplicate_block(song: &mut Song, t0: i32, s0: i32, t1: i32, s1: i32) -> i32 {
    let block = copy_block(song, t0, s0, t1, s1);
    let to = s0.max(s1) + 1;
    if block.empty() || to + block.scenes > launcher::MAX_SCENES {
        return -1;
    }
    if paste_block(song, t0.min(t1), to, &block) > 0 { to } else { -1 }
}

/// A slot's clip on the Playlist: a copy on `playlist_track` at `tick`, one pass long.
pub fn to_playlist(song: &mut Song, track: i32, scene: i32, playlist_track: i32, tick: i64) -> bool {
    let Some(content) = copy_of(song, track, scene) else { return false };
    if playlist_track < 0 || playlist_track >= launcher::MAX_TRACKS {
        return false;
    }
    let mut clip = content.clip.clone();
    clip.grid_slot = -1;
    clip.uid = 0;
    clip.groove = if clip.kind == ClipKind::Pattern { content.settings.groove } else { 0 };
    clip.track = playlist_track;
    clip.start = tick.max(0);
    song.playlist.push(clip);
    let index = song.playlist.size() as i32 - 1;
    trackclips::make_copies_unique_in_playlist(song, &[index]);
    true
}

/// A copy of a Playlist-style clip into a slot.
pub fn put_clip(song: &mut Song, mut clip: Clip, track: i32, scene: i32) -> bool {
    if clip.length <= 0 {
        return false;
    }
    let invalid = match clip.kind {
        ClipKind::Pattern => clip.pattern < 0 || (clip.pattern as usize) >= song.patterns.len(),
        ClipKind::Audio => clip.channel < 0 || (clip.channel as usize) >= song.channels.size(),
        _ => true,
    };
    if invalid {
        return false;
    }
    clip.uid = 0;
    clip.muted = false;
    launcher::set_clip(song, track, scene, clip) >= 0
}

/// A Playlist clip into a slot: a copy that starts where the clip starts in its source. `move_` takes it off the Playlist.
pub fn from_playlist(song: &mut Song, playlist_index: usize, track: i32, scene: i32, move_: bool) -> bool {
    if playlist_index >= song.playlist.size() {
        return false;
    }
    let mut clip = song.playlist[playlist_index].clone();
    if !move_ {
        let mut one = vec![clip.clone()];
        trackclips::make_copies_unique(song, &mut one);
        clip = one.into_iter().next().unwrap();
    }
    if !put_clip(song, clip, track, scene) {
        return false;
    }
    if move_ {
        song.playlist.edit().remove(playlist_index);
    }
    true
}

/// A pattern into a slot.
pub fn put_pattern(song: &mut Song, track: i32, scene: i32, pattern: i32) -> bool {
    if pattern < 0 || (pattern as usize) >= song.patterns.len() {
        return false;
    }
    let mut clip = Clip::default();
    clip.pattern = pattern;
    clip.length = PPQ.max(song.patterns[pattern as usize].effective_length(song.meter()));
    launcher::set_clip(song, track, scene, clip) >= 0
}

/// An audio channel already in the project into a slot.
pub fn put_audio(song: &mut Song, track: i32, scene: i32, channel: i32, length: i64) -> bool {
    if channel < 0 || (channel as usize) >= song.channels.size() || song.channels[channel as usize].instrument != InstrumentKind::AudioClip || length <= 0 {
        return false;
    }
    let mut clip = Clip::default();
    clip.kind = ClipKind::Audio;
    clip.channel = channel;
    clip.length = length;
    launcher::set_clip(song, track, scene, clip) >= 0
}

// --- scenes ------------------------------------------------------------------------------------------------------------

fn tracks_in(grid: &super::project::ClipGrid) -> Vec<i32> {
    let mut tracks: Vec<i32> = Vec::new();
    for c in &grid.clips {
        if !tracks.contains(&c.track) {
            tracks.push(c.track);
        }
    }
    tracks.sort();
    tracks
}

// a copy of `from`'s slot on track t into row `to` (the clip, its settings, or a removed stop button)
fn copy_slot(song: &mut Song, track: i32, from: i32, to: i32) {
    if let Some(content) = copy_of(song, track, from) {
        paste(song, track, to, &content);
        return;
    }
    if song.clip_grid.as_ref().is_some_and(|g| !launcher::has_stop_button(g, track, from)) {
        launcher::set_stop_button(song, track, to, false);
    }
}

/// Duplicate on a selected scene: a new row under `scene` with a copy of every slot of the row and the scene's
/// name, colour, tempo and bar length. Returns the new row, -1 when the grid is full or there is no such scene.
pub fn duplicate_scene(song: &mut Song, scene: i32) -> i32 {
    if scene < 0 || scene + 1 >= launcher::MAX_SCENES {
        return -1;
    }
    {
        let grid = launcher::ensure_grid(song);
        while (grid.scenes.len() as i32) <= scene {
            grid.scenes.push(ClipGridScene::default());
        }
    }
    let at = launcher::insert_scene(song, scene + 1);
    if at < 0 {
        return -1;
    }
    let scene_copy = song.clip_grid.as_ref().unwrap().scenes[scene as usize].clone();
    song.clip_grid.as_mut().unwrap().scenes[at as usize] = scene_copy;
    let tracks = tracks_in(song.clip_grid.as_ref().unwrap());
    for t in tracks {
        copy_slot(song, t, scene, at);
    }
    at
}

/// "Capture and Insert Scene": a new row under `below`. Clips play: copies of the playing clips, playback moves
/// to it at once. Nothing plays: an empty row like the selected scene.
pub fn capture_scene(song: &mut Song, below: i32, playing: &[i32], mut moved: Option<&mut Vec<i32>>) -> i32 {
    if let Some(m) = moved.as_deref_mut() {
        m.clear();
    }
    if below < -1 || below + 1 >= launcher::MAX_SCENES {
        return -1;
    }
    let mut taken: Vec<(i32, i32)> = Vec::new();
    {
        let grid = launcher::ensure_grid(song);
        for (t, &row) in playing.iter().enumerate() {
            if row >= 0 {
                if let Some(clip) = launcher::clip_at(grid, t as i32, row) {
                    taken.push((t as i32, clip.grid_slot as i32));
                }
            }
        }
        while (grid.scenes.len() as i32) <= below {
            grid.scenes.push(ClipGridScene::default());
        }
    }
    let mut like = ClipGridScene::default();
    if taken.is_empty() && below >= 0 {
        let from = &song.clip_grid.as_ref().unwrap().scenes[below as usize];
        like.name = from.name.clone();
        like.colour = from.colour;
        like.tempo = from.tempo;
        like.beats_per_bar = from.beats_per_bar;
        like.beat_unit = from.beat_unit;
        like.follow = from.follow.clone();
    }
    let at = launcher::insert_scene(song, below + 1);
    if at < 0 {
        return -1;
    }
    song.clip_grid.as_mut().unwrap().scenes[at as usize] = like;
    let mut moved_out: Vec<i32> = Vec::new();
    for &(t, slot) in &taken {
        let grid = song.clip_grid.as_ref().unwrap();
        if slot < 0 || slot as usize >= grid.slots.len() {
            continue;
        }
        let row = grid.slots[slot as usize].scene;
        let Some(content) = copy_of(song, t, row) else { continue };
        if !paste(song, t, at, &content) {
            continue;
        }
        let grid = song.clip_grid.as_mut().unwrap();
        let copy_slot_id = launcher::clip_at(grid, t, at).map(|c| c.grid_slot as i32);
        if let Some(copy_id) = copy_slot_id {
            if copy_id >= 0 && copy_id != slot && (copy_id as usize) < grid.slots.len() {
                grid.slots[copy_id as usize].scene = row;
                grid.slots[slot as usize].scene = at;
                moved_out.push(slot);
            }
        }
    }
    if let Some(m) = moved {
        *m = moved_out;
    }
    at
}

fn scene_at(song: &mut Song, scene: i32) -> Option<&mut ClipGridScene> {
    if scene < 0 || scene >= launcher::MAX_SCENES {
        return None;
    }
    let grid = launcher::ensure_grid(song);
    while (grid.scenes.len() as i32) <= scene {
        grid.scenes.push(ClipGridScene::default());
    }
    Some(&mut grid.scenes[scene as usize])
}

pub const SCENE_BEATS_MIN: i32 = 1;
pub const SCENE_BEATS_MAX: i32 = 32;

pub fn set_scene_tempo(song: &mut Song, scene: i32, bpm: f64) -> bool {
    let Some(s) = scene_at(song, scene) else { return false };
    s.tempo = if bpm > 0.0 && bpm.is_finite() { bpm.clamp(MIN_TEMPO, MAX_TEMPO) } else { 0.0 };
    true
}

pub fn set_scene_beats(song: &mut Song, scene: i32, beats: i32) -> bool {
    let Some(s) = scene_at(song, scene) else { return false };
    s.beats_per_bar = if beats > 0 { beats.clamp(SCENE_BEATS_MIN, SCENE_BEATS_MAX) } else { 0 };
    if s.beats_per_bar == 0 {
        s.beat_unit = 4;
    }
    true
}

pub fn set_scene_signature(song: &mut Song, scene: i32, beats: i32, unit: i32) -> bool {
    if !set_scene_beats(song, scene, beats) {
        return false;
    }
    let s = &mut song.clip_grid.as_mut().unwrap().scenes[scene as usize];
    s.beat_unit = if s.beats_per_bar > 0 { scene_beat_unit(unit) } else { 4 };
    true
}

const BEAT_UNITS: [i32; 5] = [1, 2, 4, 8, 16];

fn unit_index(unit: i32) -> usize {
    let mut best = 2usize;
    for (i, &u) in BEAT_UNITS.iter().enumerate() {
        if (u - unit).abs() < (BEAT_UNITS[best] - unit).abs() {
            best = i;
        }
    }
    best
}

/// The nearest of 1, 2, 4, 8, 16 (4 when unit <= 0).
pub fn scene_beat_unit(unit: i32) -> i32 {
    if unit > 0 { BEAT_UNITS[unit_index(unit)] } else { 4 }
}

pub fn scene_beat_unit_step(unit: i32, steps: i32) -> i32 {
    let i = (unit_index(scene_beat_unit(unit)) as i32 + steps).clamp(0, 4);
    BEAT_UNITS[i as usize]
}

/// The bar's length in quarter notes (whole: 7/8 gives 4).
pub fn scene_bar_beats(beats: i32, unit: i32) -> i32 {
    let quarters = beats.max(1) as f64 * 4.0 / scene_beat_unit(unit) as f64;
    (quarters.round() as i32).clamp(SCENE_BEATS_MIN, SCENE_BEATS_MAX)
}

pub fn scene_tempo_text(bpm: f64) -> String {
    format!("{bpm:.2}")
}

pub fn scene_signature_text(beats: i32, unit: i32) -> String {
    format!("{} / {}", beats.max(1), scene_beat_unit(unit))
}

pub const SCENE_TEMPO_PER_PIXEL: f64 = 2.8;
pub const SCENE_BEATS_PER_PIXEL: f64 = 4.6;
pub const SCENE_UNIT_PIXELS_PER_STEP: f64 = 10.0;

pub fn scene_tempo_dragged(start: f64, pixels: f64) -> f64 {
    (start + pixels * SCENE_TEMPO_PER_PIXEL).round().clamp(MIN_TEMPO, MAX_TEMPO)
}

pub fn scene_beats_dragged(start: i32, pixels: f64) -> i32 {
    (start as f64 + pixels * SCENE_BEATS_PER_PIXEL).round().clamp(SCENE_BEATS_MIN as f64, SCENE_BEATS_MAX as f64) as i32
}

pub fn scene_unit_dragged(start: i32, pixels: f64) -> i32 {
    let steps = (pixels / SCENE_UNIT_PIXELS_PER_STEP) as i32;
    scene_beat_unit_step(start, steps)
}

/// The slot that takes a captured clip on `track`: `scene` when empty, else the first empty one below.
pub fn capture_slot(song: &Song, track: i32, scene: i32) -> i32 {
    let mut scene = scene.max(0);
    let Some(grid) = &song.clip_grid else { return scene };
    while scene < launcher::MAX_SCENES - 1 && launcher::clip_at(grid, track, scene).is_some() {
        scene += 1;
    }
    scene
}

/// The captured phrase as the notes of a new clip and its `length` (whole bars, at least one).
pub fn phrase_notes(phrase: &[ScoreEntry], now_ms: f64, bpm: f64, meter: Meter) -> (Vec<Note>, i64) {
    let bar = meter.bar();
    if phrase.is_empty() {
        return (Vec::new(), bar);
    }
    let ticks_per_ms = bpm.max(1.0) * PPQ as f64 / 60000.0;
    let played = !phrase.is_empty() && phrase[0].start_tick >= 0.0;
    let mut origin = 0.0f64;
    if played {
        let first = phrase.iter().map(|e| e.start_tick).fold(f64::INFINITY, f64::min);
        origin = (first / bar as f64).floor() * bar as f64;
    }
    let first_ms = phrase.iter().map(|e| e.start_ms).fold(f64::INFINITY, f64::min);
    let mut reach: i64 = 0;
    let mut notes: Vec<Note> = Vec::new();
    for e in phrase {
        let at = if played && e.start_tick >= 0.0 { e.start_tick - origin } else { (e.start_ms - first_ms) * ticks_per_ms };
        let end_ms = if e.end_ms >= 0.0 { e.end_ms } else { e.start_ms.max(now_ms) };
        let mut n = Note::default();
        n.start = (at.round() as i64).max(0);
        n.length = (((end_ms - e.start_ms) * ticks_per_ms).round() as i64).max(TICKS_PER_STEP / 8);
        n.channel = e.channel;
        n.key = e.key.clamp(0, 127);
        n.velocity = e.velocity.clamp(1.0 / 127.0, 1.0);
        reach = reach.max(n.start + n.length);
        notes.push(n);
    }
    let length = ((reach + bar - 1) / bar).max(1) * bar;
    for n in notes.iter_mut() {
        n.length = n.length.clamp(1, (length - n.start).max(1));
    }
    notes.sort_by_key(|n| n.start);
    (notes, length)
}

/// The phrase's tempo estimate: onsets (chords merged within 40 ms), median gap refined by a least-squares fit,
/// folded into [80, 160) BPM. Fewer than three onsets: `fallback`.
pub fn phrase_tempo(phrase: &[ScoreEntry], fallback: f64) -> f64 {
    let mut onsets: Vec<f64> = phrase.iter().map(|e| e.start_ms).collect();
    onsets.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut merged: Vec<f64> = Vec::new();
    for t in onsets {
        if merged.is_empty() || t - *merged.last().unwrap() > 40.0 {
            merged.push(t);
        }
    }
    if merged.len() < 3 {
        return fallback;
    }
    let mut gaps: Vec<f64> = merged.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut unit = gaps[gaps.len() / 2];
    if !(unit > 0.0) {
        return fallback;
    }
    let mut sxy = 0.0;
    let mut sxx = 0.0;
    for &t in &merged {
        let k = ((t - merged[0]) / unit).round();
        sxy += (t - merged[0]) * k;
        sxx += k * k;
    }
    if sxx > 0.0 {
        unit = sxy / sxx;
    }
    let mut bpm = 60000.0 / unit;
    for _ in 0..16 {
        if bpm >= 80.0 {
            break;
        }
        bpm *= 2.0;
    }
    for _ in 0..16 {
        if bpm < 160.0 {
            break;
        }
        bpm *= 0.5;
    }
    if !bpm.is_finite() {
        return fallback;
    }
    (bpm * 100.0).round() / 100.0
}

/// The phrase on the unwrapped timeline of a clip that plays (notes still held end at `now_ms`).
pub fn clip_time_notes(phrase: &[ScoreEntry], now_ms: f64, bpm: f64, shift: f64) -> Vec<Note> {
    let ticks_per_ms = bpm.max(1.0) * PPQ as f64 / 60000.0;
    let mut notes = Vec::new();
    for e in phrase {
        if e.start_tick < 0.0 {
            continue;
        }
        let end_ms = if e.end_ms >= 0.0 { e.end_ms } else { e.start_ms.max(now_ms) };
        let mut n = Note::default();
        n.start = ((e.start_tick + shift).round() as i64).max(0);
        n.length = (((end_ms - e.start_ms) * ticks_per_ms).round() as i64).max(TICKS_PER_STEP / 8);
        n.channel = e.channel;
        n.key = e.key.clamp(0, 127);
        n.velocity = e.velocity.clamp(1.0 / 127.0, 1.0);
        notes.push(n);
    }
    notes.sort_by_key(|n| n.start);
    notes
}

/// Capture into the clip playing in (track, scene): its loop content is unrolled, the notes added there, and the
/// clip's start and loop move to those bars.
pub fn capture_into_clip(song: &mut Song, track: i32, scene: i32, notes: &[Note]) -> bool {
    if song.clip_grid.is_none() || notes.is_empty() {
        return false;
    }
    let found = {
        let grid = song.clip_grid.as_ref().unwrap();
        match launcher::clip_at(grid, track, scene) {
            Some(c) => c.clone(),
            None => return false,
        }
    };
    if found.kind != ClipKind::Pattern || found.pattern < 0 || (found.pattern as usize) >= song.patterns.len() || found.length <= 0 {
        return false;
    }
    let clip_index = song
        .clip_grid
        .as_ref()
        .unwrap()
        .clips
        .iter()
        .position(|c| c.track == track && c.length > 0 && c.grid_slot == found.grid_slot)
        .unwrap();
    let (loop_start, loop_length) = (found.offset, found.length);
    let mut pattern = found.pattern;
    let mut users = 0;
    // count every clip list's pattern users (playlist + stored lists + grid clips, as forEachClipList sees them)
    let count_in = |clips: &[Clip], users: &mut i32| {
        for c in clips {
            if c.kind == ClipKind::Pattern && c.pattern == pattern {
                *users += 1;
            }
        }
    };
    count_in(song.playlist.as_slice(), &mut users);
    // (stored lists are arrangements / track versions; the C++ counts them all through forEachClipList)
    let stored: Vec<Vec<Clip>> = song
        .arrangements
        .iter()
        .enumerate()
        .filter(|(i, _)| *i as i32 != song.current_arrangement)
        .map(|(_, a)| a.clips.as_slice().to_vec())
        .collect();
    for list in &stored {
        count_in(list, &mut users);
    }
    if let Some(grid) = &song.clip_grid {
        count_in(&grid.clips, &mut users);
        for t in &song.playlist_tracks {
            for (v, ver) in t.versions.iter().enumerate() {
                if v as i32 != t.active_version {
                    count_in(&ver.clips, &mut users);
                }
            }
        }
    }
    if users > 1 {
        song.patterns.push(song.patterns[pattern as usize].clone());
        pattern = (song.patterns.len() - 1) as i32;
    }
    let bar = song.bar_ticks();
    let mut first = i64::MAX;
    let mut reach: i64 = 0;
    for n in notes {
        first = first.min(n.start);
        reach = reach.max(n.start + n.length);
    }
    let from_bar = first / bar * bar;
    let to = (from_bar + bar).max((reach + bar - 1) / bar * bar);
    let p = &mut song.patterns[pattern as usize];
    let loop_notes: Vec<Note> = p
        .notes
        .iter()
        .filter(|n| n.start >= loop_start && n.start < loop_start + loop_length)
        .cloned()
        .collect();
    let mut unrolled: Vec<Note> = Vec::new();
    let mut pass = 0i64;
    while pass < to {
        for n in &loop_notes {
            let mut n = n.clone();
            n.start = pass + (n.start - loop_start);
            if n.start >= to {
                continue;
            }
            n.length = n.length.clamp(1, ((pass + loop_length).min(to) - n.start).max(1));
            unrolled.push(n);
        }
        pass += loop_length;
    }
    p.notes = crate::cowvector::CowVector::from_vec(unrolled);
    p.sort_notes();
    merge_notes(p, notes);
    p.length_ticks = to;
    let clip = &mut song.clip_grid.as_mut().unwrap().clips[clip_index];
    clip.pattern = pattern;
    clip.offset = from_bar;
    clip.length = to - from_bar;
    true
}

/// The notes' channel becomes the track's instrument channel (`channel` >= 0).
pub fn set_notes_channel(notes: &mut [Note], channel: i32) {
    if channel >= 0 {
        for n in notes.iter_mut() {
            n.channel = channel;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(tick: f64, key: i32, on: bool) -> RecordedEvent {
        RecordedEvent { tick, key, on, ..Default::default() }
    }

    #[test]
    fn record_grid_and_take_notes() {
        // tests from Session190bvTests.inc
        let bar = 4.0 * PPQ as f64;
        assert_eq!(record_start(bar * 0.4, bar), bar);
        assert_eq!(record_start(100.3, 0.0), 101.0);
        assert_eq!(record_end(bar, 3.6 * bar, bar, 0.0), 4.0 * bar);
        assert_eq!(record_end(bar, bar * 0.9, bar, 0.0), 2.0 * bar);
        assert_eq!(record_end(100.0, 100.0, 0.0, 0.0), 101.0);
        assert_eq!(record_end(bar, 1.2 * bar, bar, 4.0 * bar), 5.0 * bar);
        let events = vec![ev(105.0, 60, true), ev(200.0, 60, false), ev(150.0, 62, true)];
        let notes = take_notes(&events, 100.0, 300.0, 0, PPQ / 8);
        assert_eq!(notes.len(), 2);
        assert_eq!((notes[0].start, notes[0].length), (5, 95));
        // quantised to the grid; early downbeat lands on 0
        let notes = take_notes(&[ev(95.0, 60, true), ev(190.0, 60, false)], 100.0, 300.0, 96, PPQ / 8);
        assert_eq!(notes[0].start, 0);
        // overdub wraps into the loop
        let notes = overdub_notes(&[ev(1100.0, 60, true), ev(1200.0, 60, false)], 100.0, 1000, 0);
        assert_eq!(notes[0].start, 0);
        assert_eq!(length_counter(PPQ as f64, Meter::default()), "0.1.0");
        assert_eq!(scene_beat_unit(3), 4);
        assert_eq!(scene_beat_unit_step(4, 1), 8);
        assert_eq!(scene_bar_beats(7, 8), 4);
        assert_eq!(scene_signature_text(3, 4), "3 / 4");
    }

    #[test]
    fn slot_clips_copy_move_and_scenes() {
        let mut song = Song::default();
        let idx = place_recorded_pattern(&mut song, 0, 0, vec![Note { start: 10, ..Default::default() }], 4 * PPQ, "");
        assert!(idx >= 0);
        assert!(copy_of(&song, 0, 0).is_some());
        assert_eq!(recorded_clip_name(&song, "rec"), "rec 1");
        assert!(move_clip(&mut song, 0, 0, 0, 2, false));
        assert!(copy_of(&song, 0, 0).is_none());
        assert!(copy_of(&song, 0, 2).is_some());
        assert_eq!(duplicate(&mut song, 0, 2), 3);
        assert!(to_playlist(&mut song, 0, 2, 1, 100));
        assert_eq!(song.playlist.size(), 1);
        // scene tempo / signature laws
        assert!(set_scene_tempo(&mut song, 1, 148.0));
        assert_eq!(song.clip_grid.as_ref().unwrap().scenes[1].tempo, 148.0);
        assert!(set_scene_signature(&mut song, 1, 3, 8));
        assert_eq!(scene_tempo_dragged(120.0, 10.0), 148.0);
        assert_eq!(scene_beats_dragged(4, 10.0), 50.min(32));
        // phrase tempo of evenly played notes: 500 ms apart -> 120 BPM
        let phrase: Vec<ScoreEntry> = (0..6)
            .map(|k| ScoreEntry { start_ms: k as f64 * 500.0, end_ms: k as f64 * 500.0 + 100.0, ..Default::default() })
            .collect();
        assert_eq!(phrase_tempo(&phrase, 90.0), 120.0);
        assert_eq!(phrase_tempo(&phrase[..2], 90.0), 90.0);
        // capture into clip unrolls and merges
        let mut song2 = Song::default();
        let p = place_recorded_pattern(&mut song2, 0, 0, vec![Note { start: 10, length: 50, ..Default::default() }], 4 * PPQ, "");
        assert!(p >= 0);
        assert!(capture_into_clip(&mut song2, 0, 0, &[Note { start: 4 * PPQ + 20, ..Default::default() }]));
    }
}
