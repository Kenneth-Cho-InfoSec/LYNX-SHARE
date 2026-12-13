//! The Scheduler: a pattern's notes and the Playlist's clips as events with an exact sample offset.
//! Port of `core/Scheduler.{h,cpp}`. Runs with no allocation in the fixed-capacity event buffer.

use super::channel::{ChannelDef, InstrumentKind};
use super::chordlane;
use super::clip::{stretched_clips_loop, Clip, ClipKind};
use super::clipenv;
use super::clipops;
use super::groove;
use super::meter::{PPQ, TICKS_PER_STEP};
use super::note::Note;
use crate::notecurves::NoteCurveLane;
use super::notechance as chance;
use super::nolength;
use super::noterepeat;
use super::pattern::Pattern;
use super::project::PlayMode;
use super::song::{swing_delay, Song};
use crate::notecurves::NoteCurvesRef;

pub const AUDIO_CLIP_KEY_BASE: i32 = 128;
pub fn audio_clip_key(playlist_index: usize) -> i32 {
    AUDIO_CLIP_KEY_BASE + (playlist_index % 1_000_000) as i32
}

pub const NO_OFF_LENGTH: f32 = -2.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EventType {
    #[default]
    On,
    Off,
    Slide,
    Choke,
    Control,
    VoiceProp,
}

#[derive(Clone, Copy, Debug)]
pub struct NoteEvent {
    pub sample_offset: i32,
    pub r#type: EventType,
    pub channel: i32,
    pub key: i32,
    pub velocity: f32,
    pub start_seconds: f64,
    pub pan: f32,
    pub cents: f32,
    pub slide_samples: f32,
    pub porta: bool,
    pub echo: bool,
    pub arp_glide: bool,
    pub clip_elapsed: f32,
    pub clip_remaining: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub fade_shape: u16,
    pub fade_in_tension: f32,
    pub fade_out_tension: f32,
    pub clip_pitch: f32,
    pub clip_stretch: f32,
    pub clip_envelope: i32,
    pub clip_env_tick: f64,
    pub mod_x: f32,
    pub mod_y: f32,
    pub release: f32,
    pub gain: f32,
    pub prop: u8,
    pub expression: bool,
    pub colour: i8,
    pub source: u8,
    pub port: i16,
    pub length_ticks: f32,
    pub note_id: u32,
}

impl Default for NoteEvent {
    fn default() -> Self {
        Self {
            sample_offset: 0,
            r#type: EventType::On,
            channel: 0,
            key: 60,
            velocity: 0.0,
            start_seconds: 0.0,
            pan: 0.0,
            cents: 0.0,
            slide_samples: 0.0,
            porta: false,
            echo: false,
            arp_glide: false,
            clip_elapsed: 0.0,
            clip_remaining: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            fade_shape: 0,
            fade_in_tension: 0.0,
            fade_out_tension: 0.0,
            clip_pitch: 0.0,
            clip_stretch: 1.0,
            clip_envelope: -1,
            clip_env_tick: 0.0,
            mod_x: 0.5,
            mod_y: 0.5,
            release: 0.5,
            gain: 1.0,
            prop: 0,
            expression: false,
            colour: 0,
            source: 0,
            port: -1,
            length_ticks: 0.0,
            note_id: 0,
        }
    }
}

impl NoteEvent {
    pub const CONTROL_PITCH_BEND: i32 = 128;
    pub const CONTROL_PRESSURE: i32 = 129;
    pub const CONTROL_PROGRAM: i32 = 130;
}

// Fixed-capacity buffer: events beyond capacity are dropped (and counted), never allocate.
pub const EVENT_CAPACITY: usize = 2048;

#[derive(Clone)]
pub struct EventBuffer {
    events: [NoteEvent; EVENT_CAPACITY],
    count: usize,
    dropped: usize,
}

impl Default for EventBuffer {
    fn default() -> Self {
        Self { events: [NoteEvent::default(); EVENT_CAPACITY], count: 0, dropped: 0 }
    }
}

impl EventBuffer {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn clear(&mut self) {
        self.count = 0;
        self.dropped = 0;
    }
    pub fn add(&mut self, e: NoteEvent) {
        if self.count < EVENT_CAPACITY {
            self.events[self.count] = e;
            self.count += 1;
        } else {
            self.dropped += 1;
        }
    }
    // "off" before "on" on the same sample; a slide after the "on"s of its sample. Stable insertion sort.
    pub fn sort_by_offset(&mut self) {
        let rank = |t: EventType| match t {
            EventType::On => 1,
            EventType::Slide => 2,
            _ => 0,
        };
        let n = self.count;
        for i in 1..n {
            let e = self.events[i];
            let mut j = i;
            while j > 0 {
                let a = self.events[j - 1];
                let e_before_a = if e.sample_offset != a.sample_offset {
                    e.sample_offset < a.sample_offset
                } else {
                    rank(e.r#type) < rank(a.r#type)
                };
                if !e_before_a {
                    break;
                }
                self.events[j] = a;
                j -= 1;
            }
            self.events[j] = e;
        }
    }
    pub fn size(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub fn resize(&mut self, n: i32) {
        self.count = if n < 0 { 0 } else { (n as usize).min(self.count) };
    }
    pub fn dropped_count(&self) -> usize {
        self.dropped
    }
    pub fn get(&self, i: usize) -> &NoteEvent {
        &self.events[i]
    }
    pub fn at(&mut self, i: usize) -> &mut NoteEvent {
        &mut self.events[i]
    }
    pub fn as_slice(&self) -> &[NoteEvent] {
        &self.events[..self.count]
    }
    pub fn as_mut_slice(&mut self) -> &mut [NoteEvent] {
        &mut self.events[..self.count]
    }
}

impl std::ops::Index<usize> for EventBuffer {
    type Output = NoteEvent;
    fn index(&self, i: usize) -> &NoteEvent {
        &self.events[i]
    }
}

impl<'a> IntoIterator for &'a EventBuffer {
    type Item = &'a NoteEvent;
    type IntoIter = std::slice::Iter<'a, NoteEvent>;
    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

// ---- ScheduledNotes ----------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct Entry {
    channel: i32,
    key: i32,
    end: f64, // on `clock`; +inf = its "off" comes from the scheduler only
    id: u32,
}

pub const SCHEDULED_NOTES_CAPACITY: usize = 4096;
pub const HELD_CAPACITY: usize = 1024;

pub struct ScheduledNotes {
    entries: [Entry; SCHEDULED_NOTES_CAPACITY],
    count: usize,
    held: [Entry; HELD_CAPACITY],
    held_count: usize,
    overflow: bool,
    clock: f64,
    next_id: u32,
}

impl Default for ScheduledNotes {
    fn default() -> Self {
        Self {
            entries: [Entry::default(); SCHEDULED_NOTES_CAPACITY],
            count: 0,
            held: [Entry::default(); HELD_CAPACITY],
            held_count: 0,
            overflow: false,
            clock: 0.0,
            next_id: 1,
        }
    }
}

impl ScheduledNotes {
    pub const MATCH_SAMPLES: f64 = 3.0;
    pub const DUE_SAMPLES: f64 = 2.0;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.count = 0;
        self.held_count = 0;
        self.overflow = false;
        self.clock = 0.0;
    }

    fn next_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = if self.next_id >= 0xff_ffff { 1 } else { self.next_id + 1 };
        id
    }

    pub fn process(&mut self, events: &mut EventBuffer, num_samples: i32, tps: f64) {
        if num_samples <= 0 || tps <= 0.0 {
            return;
        }
        let total = events.size();
        let mut kept = 0;
        #[derive(Clone, Copy, Default)]
        struct HeldOff {
            channel: i32,
            key: i32,
            offset: i32,
            id: u32,
        }
        let mut held_offs: [HeldOff; 64] = [HeldOff::default(); 64];
        let mut held_off_count = 0;
        for i in 0..total {
            let mut e = events[i];
            let note = e.channel >= 0 && e.key >= 0 && e.key < AUDIO_CLIP_KEY_BASE;

            if note && e.r#type == EventType::On && self.held_count > 0 {
                let mut k = 0;
                while k < self.held_count {
                    if self.held[k].channel == e.channel {
                        if held_off_count < held_offs.len() {
                            held_offs[held_off_count] =
                                HeldOff { channel: e.channel, key: self.held[k].key, offset: e.sample_offset, id: self.held[k].id };
                            held_off_count += 1;
                        }
                        self.held_count -= 1;
                        self.held[k] = self.held[self.held_count];
                        break;
                    }
                    k += 1;
                }
            }

            let mut id = 0u32;
            if note && e.r#type == EventType::On && e.length_ticks <= NO_OFF_LENGTH {
                id = self.next_id();
            } else if note && e.r#type == EventType::On && e.length_ticks < 0.0 {
                id = self.next_id();
                if self.held_count < self.held.len() {
                    self.held[self.held_count] = Entry { channel: e.channel, key: e.key, end: 0.0, id };
                    self.held_count += 1;
                }
            } else if note && e.r#type == EventType::On {
                if self.count < self.entries.len() {
                    id = self.next_id();
                    self.entries[self.count] = Entry {
                        channel: e.channel,
                        key: e.key,
                        end: if e.length_ticks > 0.0 { self.clock + e.sample_offset as f64 * tps + e.length_ticks as f64 } else { f64::INFINITY },
                        id,
                    };
                    self.count += 1;
                } else {
                    self.overflow = true;
                }
            } else if note && e.r#type == EventType::Off {
                let at = self.clock + e.sample_offset as f64 * tps;
                let mut matched = None;
                for k in 0..self.count {
                    let entry = self.entries[k];
                    if entry.channel == e.channel
                        && entry.key == e.key
                        && (entry.end.is_infinite() || (entry.end - at).abs() <= Self::MATCH_SAMPLES * tps)
                    {
                        matched = Some(k);
                        break;
                    }
                }
                if let Some(k) = matched {
                    id = self.entries[k].id;
                    self.count -= 1;
                    self.entries[k] = self.entries[self.count];
                } else if !self.overflow {
                    continue;
                }
            }
            e.note_id = id;
            events.at(kept).clone_from(&e);
            kept += 1;
        }
        events.resize(kept as i32);

        let mut added = false;
        for k in 0..held_off_count {
            let h = held_offs[k];
            let off = NoteEvent {
                r#type: EventType::Off,
                channel: h.channel,
                key: h.key,
                velocity: 0.0,
                sample_offset: h.offset,
                note_id: h.id,
                ..Default::default()
            };
            events.add(off);
            added = true;
        }
        let mut k = 0;
        while k < self.count {
            let due = (self.entries[k].end - self.clock) / tps + Self::DUE_SAMPLES;
            if due >= num_samples as f64 {
                k += 1;
                continue;
            }
            let off = NoteEvent {
                r#type: EventType::Off,
                channel: self.entries[k].channel,
                key: self.entries[k].key,
                velocity: 0.0,
                sample_offset: ((due - 1.0e-6).ceil() as i32).clamp(0, num_samples - 1),
                note_id: self.entries[k].id,
                ..Default::default()
            };
            events.add(off);
            added = true;
            self.count -= 1;
            self.entries[k] = self.entries[self.count];
        }
        if added {
            events.sort_by_offset();
        }
        self.clock += num_samples as f64 * tps;
    }

    // The sounding notes of (channel, key) end `offset_ticks` into the next process() block at the latest.
    pub fn shorten(&mut self, channel: i32, key: i32, offset_ticks: f64) -> bool {
        let mut found = false;
        for k in 0..self.count {
            let entry = &mut self.entries[k];
            if entry.channel == channel && entry.key == key {
                entry.end = entry.end.min(self.clock + offset_ticks);
                found = true;
            }
        }
        found
    }

    pub fn move_channels(&mut self, from: &[i32]) {
        let mut kept = 0;
        for k in 0..self.count {
            let mut entry = self.entries[k];
            let Some(moved) = from.iter().position(|&c| c == entry.channel) else { continue };
            entry.channel = moved as i32;
            self.entries[kept] = entry;
            kept += 1;
        }
        self.count = kept;
        let mut kept = 0;
        for k in 0..self.held_count {
            let mut entry = self.held[k];
            let Some(moved) = from.iter().position(|&c| c == entry.channel) else { continue };
            entry.channel = moved as i32;
            self.held[kept] = entry;
            kept += 1;
        }
        self.held_count = kept;
    }

    pub fn forget_channels(&mut self, channels: &[bool]) {
        let taken = |c: i32| c >= 0 && (c as usize) < channels.len() && channels[c as usize];
        let mut kept = 0;
        for k in 0..self.count {
            if !taken(self.entries[k].channel) {
                self.entries[kept] = self.entries[k];
                kept += 1;
            }
        }
        self.count = kept;
        let mut kept = 0;
        for k in 0..self.held_count {
            if !taken(self.held[k].channel) {
                self.held[kept] = self.held[k];
                kept += 1;
            }
        }
        self.held_count = kept;
    }

    pub fn adopt_channels(&mut self, from: &ScheduledNotes, channels: &[bool]) {
        let taken = |c: i32| c >= 0 && (c as usize) < channels.len() && channels[c as usize];
        let mut kept = 0;
        for k in 0..self.count {
            if !taken(self.entries[k].channel) {
                self.entries[kept] = self.entries[k];
                kept += 1;
            }
        }
        self.count = kept;
        let shift = self.clock - from.clock;
        for k in 0..from.count {
            let mut entry = from.entries[k];
            if taken(entry.channel) {
                if self.count >= self.entries.len() {
                    self.overflow = true;
                    break;
                }
                entry.end += shift;
                self.entries[self.count] = entry;
                self.count += 1;
            }
        }
        let mut kept = 0;
        for k in 0..self.held_count {
            if !taken(self.held[k].channel) {
                self.held[kept] = self.held[k];
                kept += 1;
            }
        }
        self.held_count = kept;
        let mut k = 0;
        while k < from.held_count && self.held_count < self.held.len() {
            if taken(from.held[k].channel) {
                self.held[self.held_count] = from.held[k];
                self.held_count += 1;
            }
            k += 1;
        }
        self.overflow = self.overflow || from.overflow;
        self.next_id = self.next_id.max(from.next_id);
    }

    pub fn sounding(&self) -> usize {
        self.count
    }
    pub fn held_steps(&self) -> usize {
        self.held_count
    }
}

pub fn note_echo_id(id: u32, repeat: i32) -> u32 {
    if id == 0 { 0 } else { (id & 0xffffff) | (((repeat as u32) & 0xff) << 24) }
}

pub fn ticks_per_sample(bpm: f64, sample_rate: f64) -> f64 {
    bpm * PPQ as f64 / (60.0 * sample_rate)
}

fn fl_sample_of(samples: f64) -> f64 {
    let below = samples.floor();
    if (samples - below - 0.5).abs() < 1.0e-6 {
        return if below.rem_euclid(2.0) == 0.0 { below } else { below + 1.0 };
    }
    samples.round_ties_even()
}

// Emits an event for each repetition of tick `t` whose sample falls in the block [start, end).
fn emit_occurrences(
    t: f64,
    loop_length: i64,
    start: f64,
    end: f64,
    tps: f64,
    num_samples: i32,
    event: NoteEvent,
    out: &mut EventBuffer,
    roll: Option<&chance::Roll>,
) {
    let len = loop_length as f64;
    let first = (start / tps).round_ties_even();
    let mut k = ((start - tps - t) / len).ceil();
    let mut tick = t + k * len;
    while tick < end {
        let offset = fl_sample_of(tick / tps) - first;
        if offset >= 0.0 && offset < num_samples as f64 {
            let mut event = event;
            event.sample_offset = offset as i32;
            let mut play = true;
            if let Some(roll) = roll {
                let mut velocity = 0.0f32;
                if !chance::plays(roll, k as i64, &mut velocity) {
                    play = false;
                } else if event.r#type == EventType::On {
                    event.velocity = velocity;
                }
            }
            if play {
                out.add(event);
            }
        }
        tick += len;
        k += 1.0;
    }
}

fn pass_at(at: f64, len: f64) -> i64 {
    if len > 0.0 { (at / len).floor() as i64 } else { 0 }
}

fn channel_of<'a>(channels: &'a [ChannelDef], channel: i32) -> Option<&'a ChannelDef> {
    if channel >= 0 && (channel as usize) < channels.len() { Some(&channels[channel as usize]) } else { None }
}

struct CurveValues {
    cents: f32,
    mod_x: f32,
    mod_y: f32,
}

fn curve_values_at(note: &Note, rel: f64) -> CurveValues {
    let c: &NoteCurvesRef = &note.curves;
    let pressure = c.lane(NoteCurveLane::Pressure);
    CurveValues {
        cents: note.fine_pitch + c.value_at(NoteCurveLane::Pitch, rel, 0.0),
        mod_x: c.value_at(NoteCurveLane::Timbre, rel, note.mod_x),
        mod_y: if pressure.is_empty() { note.mod_y } else { 0.5 + 0.5 * c.value_at(NoteCurveLane::Pressure, rel, 0.0) },
    }
}

// The voice property changes of a note with moving curves while it sounds in the block.
fn emit_curves(
    note: &Note,
    occurrence: f64,
    length: i64,
    start_tick: f64,
    num_samples: i32,
    tps: f64,
    out: &mut EventBuffer,
) {
    const PROP_PITCH: u8 = 1;
    const PROP_MOD_X: u8 = 3;
    const PROP_MOD_Y: u8 = 4;
    let c = &note.curves;
    let lanes = [
        c.moves(NoteCurveLane::Pitch),
        c.moves(NoteCurveLane::Timbre),
        c.moves(NoteCurveLane::Pressure),
    ];
    if !lanes[0] && !lanes[1] && !lanes[2] {
        return;
    }
    let first = (start_tick / tps).round_ties_even();
    let step = 64.max((num_samples + 15) / 16) as i64;
    let from = 0.0f64.max((occurrence / tps - first).floor() + 1.0);
    let to = (num_samples as f64 - 1.0).min((((occurrence + length as f64) / tps) - first).ceil() - 1.0);
    if to < from {
        return;
    }
    let grid = first as i64;
    let mut j = from as i64;
    let r = (grid + j) % step;
    if r != 0 {
        j += step - (if r < 0 { r + step } else { r });
    }
    while (j as f64) <= to {
        let rel = (grid + j) as f64 * tps - occurrence;
        if rel > 0.0 && rel < length as f64 {
            let v = curve_values_at(note, rel);
            let mut e = NoteEvent {
                r#type: EventType::VoiceProp,
                expression: true,
                sample_offset: j as i32,
                channel: note.channel,
                key: note.key,
                colour: (note.colour & 15) as i8,
                ..Default::default()
            };
            let values = [v.cents, v.mod_x, v.mod_y];
            let props = [PROP_PITCH, PROP_MOD_X, PROP_MOD_Y];
            for lane in 0..3 {
                if lanes[lane] {
                    e.prop = props[lane];
                    e.velocity = values[lane];
                    out.add(e);
                }
            }
        }
        j += step;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayedTiming {
    pub start: i64,
    pub length: i64,
}

// FL's Misc › Time: Shift delays a channel's notes, Gate cuts the long ones (not porta notes when Full porta is on).
pub fn played_timing(note: &Note, swing: f32, c: Option<&ChannelDef>) -> PlayedTiming {
    let mut t = PlayedTiming {
        start: note.start + swing_delay(note.start, swing, c.map_or(1.0, |c| c.swing_mix)),
        length: note.length.max(1),
    };
    let Some(c) = c else { return t };
    if c.misc.shift_beats > 0.0 {
        t.start += (c.misc.shift_beats as f64 * PPQ as f64).round() as i64;
    }
    if c.misc.gate_beats > 0.0 {
        let porta = (if c.instrument == InstrumentKind::Synth {
            c.synth.porta
        } else if c.instrument == InstrumentKind::Sampler {
            c.sampler.porta
        } else {
            c.misc.porta
        }) != note.porta;
        if !(porta && c.misc.full_porta) {
            t.length = t.length.min((c.misc.gate_beats as f64 * PPQ as f64).round().max(1.0) as i64);
        }
    }
    t
}

pub fn max_channel_shift(channels: &[ChannelDef]) -> i64 {
    let mut beats = 0.0f32;
    for c in channels {
        beats = beats.max(c.misc.shift_beats);
    }
    (beats as f64 * PPQ as f64).ceil() as i64
}

pub fn schedule_pattern_loop(
    pattern: &Pattern,
    pattern_length: i64,
    start_tick: f64,
    num_samples: i32,
    tps: f64,
    out: &mut EventBuffer,
    swing: f32,
    channels: Option<&[ChannelDef]>,
    chase: bool,
    linear_origin: f64,
    chance_seed: u32,
    fill: bool,
) {
    if num_samples <= 0 || pattern_length <= 0 || tps <= 0.0 {
        return;
    }
    let linear = linear_origin >= 0.0;
    let end_tick = start_tick + num_samples as f64 * tps;
    let position = if linear { start_tick - linear_origin } else { start_tick % pattern_length as f64 };
    let place = chance::context(chance_seed, 0, 0);
    let notes = pattern.notes.vec();
    for note_index in 0..notes.len() {
        let note = &notes[note_index];
        if (!linear && note.start >= pattern_length) || note.muted {
            continue;
        }
        let mut note_roll = chance::Roll::new(place, note, notes, note_index);
        note_roll.fill = fill;
        let mut roll: Option<chance::Roll> = if chance::rolls(note) { Some(note_roll) } else { None };

        let mut emit = |t: f64, event: NoteEvent, roll: Option<&chance::Roll>, out: &mut EventBuffer| {
            if !linear {
                emit_occurrences(t, pattern_length, start_tick, end_tick, tps, num_samples, event, out, roll);
                return;
            }
            let tick = linear_origin + t;
            if tick < start_tick - tps || tick >= end_tick {
                return;
            }
            let offset = fl_sample_of(tick / tps) - (start_tick / tps).round_ties_even();
            if offset < 0.0 || offset >= num_samples as f64 {
                return;
            }
            let mut e = event;
            e.sample_offset = offset as i32;
            if let Some(roll) = roll {
                let mut velocity = 0.0f32;
                if !chance::plays(roll, 0, &mut velocity) {
                    return;
                }
                if e.r#type == EventType::On {
                    e.velocity = velocity;
                }
            }
            out.add(e);
        };

        let mut on = NoteEvent {
            r#type: EventType::On,
            channel: note.channel,
            key: note.key,
            velocity: note.velocity,
            pan: note.pan,
            cents: note.fine_pitch,
            porta: note.porta,
            mod_x: note.mod_x,
            mod_y: note.mod_y,
            release: note.release,
            colour: (note.colour & 15) as i8,
            ..Default::default()
        };
        let curved = note.curves.has();
        if curved {
            let v = curve_values_at(note, 0.0);
            on.cents = v.cents;
            on.mod_x = v.mod_x;
            on.mod_y = v.mod_y;
        }
        let timing = played_timing(note, swing, channel_of(channels.unwrap_or(&[]), note.channel));
        let start = timing.start;

        if note.slide {
            on.r#type = EventType::Slide;
            on.slide_samples = (note.length.max(1) as f64 / tps) as f32;
            emit(start as f64, on, roll.as_ref(), out);
            continue;
        }
        let rule = if note.held_step() {
            nolength::rule_for(channel_of(channels.unwrap_or(&[]), note.channel))
        } else {
            nolength::Rule::OneStep
        };
        if rule != nolength::Rule::OneStep {
            on.length_ticks = if rule == nolength::Rule::NoOff { NO_OFF_LENGTH } else { -1.0 };
            emit(start as f64, on, roll.as_ref(), out);
            continue;
        }

        let strikes = if note.ratchet_velocity != 0.0 { noterepeat::strike_count(note, timing.length) } else { 1 };
        let note_roll_of = roll;
        noterepeat::for_each_strike(
            note,
            start,
            timing.length,
            |strike_start, strike_length, k| {
                let gain = noterepeat::strike_gain(note, k, strikes);
                let mut strike_roll = note_roll_of;
                if gain != 1.0 {
                    if let Some(mut r) = strike_roll {
                        r.gain = gain;
                        strike_roll = Some(r);
                    }
                }
                let mut struck = on;
                struck.length_ticks = strike_length as f32;
                struck.velocity = noterepeat::strike_velocity(on.velocity, gain);
                emit(strike_start as f64, struck, strike_roll.as_ref(), out);
                if chase && strike_start as f64 + tps <= position && (strike_start + strike_length) as f64 > position {
                    let mut chased = struck;
                    chased.sample_offset = 0;
                    chased.length_ticks = ((strike_start + strike_length) as f64 - position) as f32;
                    let mut velocity = struck.velocity;
                    if strike_roll.is_none()
                        || chance::plays(strike_roll.as_ref().unwrap(), if linear { 0 } else { pass_at(start_tick, pattern_length as f64) }, &mut velocity)
                    {
                        chased.velocity = velocity;
                        if curved {
                            let v = curve_values_at(note, position - start as f64);
                            chased.cents = v.cents;
                            chased.mod_x = v.mod_x;
                            chased.mod_y = v.mod_y;
                        }
                        out.add(chased);
                    }
                }
                if strike_start + strike_length < start + timing.length {
                    let mut cut = on;
                    cut.r#type = EventType::Off;
                    cut.velocity = 0.0;
                    emit((strike_start + strike_length) as f64, cut, strike_roll.as_ref(), out);
                }
            },
            4096,
            -1,
        );
        roll = note_roll_of;
        if curved {
            if linear {
                let mut drawn = 0.0f32;
                if roll.is_none() || chance::plays(roll.as_ref().unwrap(), 0, &mut drawn) {
                    emit_curves(note, linear_origin + start as f64, timing.length, start_tick, num_samples, tps, out);
                }
            } else {
                let len = pattern_length as f64;
                let mut k = ((start_tick - start as f64 - timing.length as f64) / len).ceil();
                while start as f64 + k * len < end_tick {
                    let mut velocity = 0.0f32;
                    if roll.is_some() && !chance::plays(roll.as_ref().unwrap(), k as i64, &mut velocity) {
                        k += 1.0;
                        continue;
                    }
                    emit_curves(note, start as f64 + k * len, timing.length, start_tick, num_samples, tps, out);
                    k += 1.0;
                }
            }
        }

        let mut off = on;
        off.r#type = EventType::Off;
        off.velocity = 0.0;
        emit((start + timing.length) as f64, off, roll.as_ref(), out);
    }
    out.sort_by_offset();
}

// ---- song / playlist scheduling ----------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
pub struct PlaybackLoop {
    pub start: f64,
    pub end: f64,
}

impl PlaybackLoop {
    pub fn active(&self) -> bool {
        self.end > self.start
    }
}

pub fn playback_loop(song_mode: bool, loop_start: f64, loop_end: f64, song_length: f64, song_start: f64) -> PlaybackLoop {
    if !song_mode {
        return PlaybackLoop::default();
    }
    if loop_end > loop_start {
        return PlaybackLoop { start: loop_start, end: loop_end };
    }
    if song_start > 0.0 && song_start < song_length {
        return PlaybackLoop { start: song_start, end: song_length };
    }
    PlaybackLoop { start: 0.0, end: song_length.max(0.0) }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HostRun {
    pub live: bool,
    pub runs_on: bool,
    pub no_loop_region: bool,
}

pub fn host_position_tick(song: &Song, tick: f64, song_length: i64, run: HostRun) -> f64 {
    let tick = tick.max(0.0);
    if song.mode == PlayMode::Song {
        return if song.has_loop() || (run.live && run.runs_on) {
            tick
        } else {
            tick % (song_length.max(1) as f64)
        };
    }
    if song.patterns.is_empty() {
        return tick;
    }
    let index = song.current_pattern.clamp(0, song.patterns.len() as i32 - 1) as usize;
    tick % (song.patterns[index].effective_length(song.meter()).max(1) as f64)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HostPositionWrap {
    pub at: f64,
    pub to: f64,
}

pub fn host_position_wrap(song: &Song, song_length: i64, run: HostRun) -> HostPositionWrap {
    if song.mode == PlayMode::Song && run.live {
        if song.loop_plays() && !run.no_loop_region {
            return HostPositionWrap { at: song.loop_end as f64, to: song.loop_start as f64 };
        }
        return if run.runs_on {
            HostPositionWrap::default()
        } else {
            HostPositionWrap { at: song_length.max(1) as f64, to: 0.0 }
        };
    }
    if song.mode == PlayMode::Song {
        if song.loop_plays() {
            return HostPositionWrap { at: song.loop_end as f64, to: song.loop_start as f64 };
        }
        return if song.has_loop() {
            HostPositionWrap::default()
        } else {
            HostPositionWrap { at: song_length.max(1) as f64, to: 0.0 }
        };
    }
    if song.patterns.is_empty() {
        return HostPositionWrap::default();
    }
    let index = song.current_pattern.clamp(0, song.patterns.len() as i32 - 1) as usize;
    HostPositionWrap { at: song.patterns[index].effective_length(song.meter()).max(1) as f64, to: 0.0 }
}

pub fn host_looping(song: &Song, run: HostRun) -> bool {
    if song.mode == PlayMode::Song && run.live {
        return song.loop_plays() && !run.no_loop_region && !run.runs_on;
    }
    song.has_loop()
}

// An audio clip's "on" note as the song plays it at the clip's start.
pub fn audio_clip_note(song: &Song, clip: &Clip, clip_index: usize, tps: f64) -> NoteEvent {
    let seconds_per_tick = 60.0 / (song.bpm.max(1.0) * PPQ as f64);
    let mut e = NoteEvent {
        channel: clip.channel,
        key: audio_clip_key(clip_index),
        velocity: clip.gain,
        pan: clip.pan,
        fade_in: (clip.effective_fade_in() as f64 / tps) as f32,
        fade_out: (clip.effective_fade_out() as f64 / tps) as f32,
        ..Default::default()
    };
    e.fade_shape = ((if clip.crossfade_in > 0 || (clip.fade_in > 0 && (clip.linear_fades & 1) == 0) { 1 } else { 0 })
        | (if clip.crossfade_out > 0 || (clip.fade_out > 0 && (clip.linear_fades & 2) == 0) { 2 } else { 0 })
        | (if clip.reversed { 4 } else { 0 })
        | (if (clip.fade_curve & 1) != 0 { 8 } else { 0 })
        | (if (clip.fade_curve & 2) != 0 { 16 } else { 0 })) as u16;
    e.fade_in_tension = if clip.crossfade_in > 0 || (clip.fade_curve & 1) != 0 { 0.0 } else { clip.fade_in_tension };
    e.fade_out_tension = if clip.crossfade_out > 0 || (clip.fade_curve & 2) != 0 { 0.0 } else { clip.fade_out_tension };
    e.clip_pitch = clip.pitch;
    e.clip_stretch = clip.stretch as f32;
    e.clip_envelope = if clipenv::active_of(song, clip).is_some() { clip.envelope } else { -1 };
    e.clip_env_tick = clip.offset as f64 + clip.offset_fraction as f64;

    let mut declick_bits = 0u16;
    for side in 0..2 {
        let off = clipops::declick_choice(clip, side) == clipops::DECLICK_DISABLED
            || (side == 0 && clipops::declick_choice(clip, side) == clipops::DECLICK_JOINED);
        declick_bits |= (if off { if side == 0 { 32 } else { 64 } } else { 0 })
            | (if clipops::manual_fade(clip, side) { if side == 0 { 128 } else { 256 } } else { 0 });
    }
    e.fade_shape |= declick_bits;
    e.r#type = EventType::On;
    e.start_seconds = 0.0f64.max((clip.offset as f64 + clip.offset_fraction as f64) * seconds_per_tick);
    e.clip_elapsed = 0.0;
    e.clip_remaining = (clip.length as f64 / tps.max(1.0e-12)) as f32;
    e
}

// ---- the ScheduleIndex -------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct ScheduleIndex {
    pub song_length: i64,
    pub max_note_length: Vec<i64>,
    pub pattern_length: Vec<i64>,
    pub max_shift: i64,
    pub next_of_pattern: Vec<i32>,
    pub bucket_ticks: i64,
    pub clip_count: usize,
    pub bucket_first: Vec<u32>,
    pub bucket_clips: Vec<u32>,
}

pub fn schedule_index_length(song: &Song) -> i64 {
    let length = song.song_length();
    if song.loop_plays() { length.max(song.loop_end) } else { length }
}

pub fn make_schedule_index(song: &Song) -> ScheduleIndex {
    let mut index = ScheduleIndex { song_length: schedule_index_length(song), max_shift: max_channel_shift(song.channels.vec()), ..Default::default() };
    for p in song.patterns.iter() {
        let mut longest = 0;
        for n in p.notes.iter() {
            longest = longest.max(n.length);
        }
        index.max_note_length.push(longest);
        index.pattern_length.push(p.effective_length(song.meter()).max(1));
    }
    index.next_of_pattern = vec![-1; song.playlist.size()];
    let mut order: Vec<usize> = Vec::new();
    for i in 0..song.playlist.size() {
        let c = &song.playlist[i];
        if c.kind == ClipKind::Pattern && c.length > 0 {
            order.push(i);
        }
    }
    order.sort_by(|&a, &b| {
        let x = &song.playlist[a];
        let y = &song.playlist[b];
        if x.pattern != y.pattern { x.pattern.cmp(&y.pattern) } else { x.start.cmp(&y.start) }
    });
    for k in 0..order.len().saturating_sub(1) {
        if song.playlist[order[k]].pattern == song.playlist[order[k + 1]].pattern {
            index.next_of_pattern[order[k]] = order[k + 1] as i32;
        }
    }
    if !song.playlist.is_empty() {
        let mut last = 0i64;
        let mut span = 0i64;
        for c in song.playlist.iter() {
            last = last.max(c.end() + 1);
            span += c.length.max(0);
        }
        let mut bucket = (song.beats_per_bar.max(1) as i64 * PPQ).max(1);
        const MAX_BUCKETS: i64 = 1 << 16;
        const MAX_ENTRIES: i64 = 1 << 21;
        while last / bucket + 1 > MAX_BUCKETS || span / bucket + 2 * song.playlist.size() as i64 > MAX_ENTRIES {
            bucket *= 2;
        }
        let buckets = (last / bucket + 1) as usize;
        let of = |tick: i64| -> usize { ((if tick < 0 { 0 } else { tick / bucket }).clamp(0, buckets as i64 - 1)) as usize };
        index.bucket_first = vec![0u32; buckets + 1];
        for c in song.playlist.iter() {
            for b in of(c.start)..=of(c.end() + 1) {
                index.bucket_first[b + 1] += 1;
            }
        }
        for b in 0..buckets {
            index.bucket_first[b + 1] += index.bucket_first[b];
        }
        index.bucket_clips = vec![0u32; *index.bucket_first.last().unwrap() as usize];
        let mut fill = index.bucket_first.clone();
        for i in 0..song.playlist.size() {
            let c = &song.playlist[i];
            for b in of(c.start)..=of(c.end() + 1) {
                index.bucket_clips[fill[b] as usize] = i as u32;
                fill[b] += 1;
            }
        }
        index.bucket_ticks = bucket;
        index.clip_count = song.playlist.size();
    }
    index
}

fn clip_plays_in_song(song: &Song, clip: &Clip, zone_end: i64) -> bool {
    if song.audition_lane >= 0 {
        if clip.track == song.audition_comp {
            return false;
        }
        if clip.track != song.audition_lane && (clip.muted || song.is_track_muted(clip.track)) {
            return false;
        }
    } else if clip.muted || song.is_track_muted(clip.track) {
        return false;
    }
    clip.start >= zone_end
}

fn stops_at_for(song: &Song, clip_index: usize, index: Option<&ScheduleIndex>, zone_end: i64) -> i64 {
    const NEVER: i64 = i64::MAX;
    if !song.pattern_clip_takeover || clip_index >= song.playlist.size() {
        return NEVER;
    }
    let clip = &song.playlist[clip_index];
    if clip.kind != ClipKind::Pattern {
        return NEVER;
    }
    if let Some(index) = index {
        if index.next_of_pattern.len() == song.playlist.size() {
            let mut i = index.next_of_pattern[clip_index];
            while i >= 0 {
                if clip_plays_in_song(song, &song.playlist[i as usize], zone_end) {
                    return song.playlist[i as usize].start;
                }
                i = index.next_of_pattern[i as usize];
            }
            return NEVER;
        }
    }
    let mut stops = NEVER;
    for i in 0..song.playlist.size() {
        let d = &song.playlist[i];
        if i == clip_index || d.kind != ClipKind::Pattern || d.pattern != clip.pattern || d.length <= 0 {
            continue;
        }
        if d.start < clip.start || (d.start == clip.start && i < clip_index) || d.start >= stops {
            continue;
        }
        if clip_plays_in_song(song, d, zone_end) {
            stops = d.start;
        }
    }
    stops
}

pub fn pattern_clip_stops_at(song: &Song, clip_index: usize, index: Option<&ScheduleIndex>) -> i64 {
    stops_at_for(song, clip_index, index, song.performance_zone_end())
}

// Visits the clips that can play in the block, in Playlist order, each once.
fn for_clips_in_block(
    song: &Song,
    index: Option<&ScheduleIndex>,
    r#loop: i64,
    loop_start: f64,
    loop_end: f64,
    visit: &mut dyn FnMut(usize),
) {
    const MAX_RANGES: usize = 8;
    let mut at = [0u32; MAX_RANGES];
    let mut stop = [0u32; MAX_RANGES];
    let mut ranges = 0usize;
    let mut add = |from: f64, to: f64, index: &ScheduleIndex| -> bool {
        let bucket = index.bucket_ticks as f64;
        let buckets = index.bucket_first.len() as i64 - 1;
        let b0 = 0i64.max((from / bucket).floor() as i64);
        let b1 = (buckets - 1).min((to / bucket).floor() as i64);
        for b in b0..=b1 {
            if ranges == MAX_RANGES {
                return false;
            }
            at[ranges] = index.bucket_first[b as usize];
            stop[ranges] = index.bucket_first[b as usize + 1];
            ranges += 1;
        }
        true
    };
    let usable = if let Some(index) = index {
        index.bucket_ticks > 0
            && index.clip_count == song.playlist.size()
            && loop_start.is_finite()
            && loop_end.is_finite()
            && add(loop_start, loop_end, index)
            && (loop_end <= r#loop as f64 || add(0.0, loop_end - r#loop as f64, index))
    } else {
        false
    };
    if !usable {
        for clip_index in 0..song.playlist.size() {
            visit(clip_index);
        }
        return;
    }
    let index = index.unwrap();
    let mut previous = u32::MAX;
    loop {
        let mut best = u32::MAX;
        for r in 0..ranges {
            if at[r] < stop[r] {
                best = best.min(index.bucket_clips[at[r] as usize]);
            }
        }
        if best == u32::MAX {
            return;
        }
        for r in 0..ranges {
            if at[r] < stop[r] && index.bucket_clips[at[r] as usize] == best {
                at[r] += 1;
            }
        }
        if best != previous {
            visit(best as usize);
        }
        previous = best;
    }
}

#[derive(Clone, Copy, Default)]
struct NotePasses {
    launch: i64,
    fill: bool,
}

#[allow(clippy::too_many_arguments)]
fn schedule_clip(
    song: &Song,
    clip: &Clip,
    clip_index: usize,
    start_tick: f64,
    end_tick: f64,
    num_samples: i32,
    tps: f64,
    r#loop: i64,
    loop_start: f64,
    loop_end: f64,
    resume: bool,
    index: Option<&ScheduleIndex>,
    out: &mut EventBuffer,
    chase: bool,
    takeover_zone_end: Option<i64>,
    passes: NotePasses,
) {
    let overlaps = |from: f64, to: f64| {
        (from < loop_end && to > loop_start) || (loop_end > r#loop as f64 && from < loop_end - r#loop as f64)
    };
    let seconds_per_tick = 60.0 / (song.bpm.max(1.0) * PPQ as f64);

    if clip.kind == ClipKind::Audio {
        if clip.channel < 0 || clip.channel as usize >= song.channels.size() || clip.length <= 0 {
            return;
        }
        let resumes = resume && loop_start > clip.start as f64 && loop_start < clip.end() as f64;
        let reached = overlaps(clip.start as f64, clip.end() as f64 + 1.0);
        if !resumes && !reached {
            return;
        }
        let mut e = audio_clip_note(song, clip, clip_index, tps);
        if resumes {
            e.r#type = EventType::On;
            e.sample_offset = 0;
            e.start_seconds = (clip.offset as f64 + clip.offset_fraction as f64 + loop_start - clip.start as f64) * seconds_per_tick;
            e.clip_elapsed = ((loop_start - clip.start as f64) / tps) as f32;
            e.clip_remaining = ((clip.end() as f64 - loop_start) / tps) as f32;
            e.clip_env_tick = clipenv::clip_tick(clip, loop_start);
            out.add(e);
        }
        if !reached {
            return;
        }
        e.r#type = EventType::On;
        e.start_seconds = 0.0f64.max((clip.offset as f64 + clip.offset_fraction as f64) * seconds_per_tick);
        e.clip_elapsed = 0.0;
        e.clip_remaining = (clip.length as f64 / tps) as f32;
        e.clip_env_tick = clip.offset as f64 + clip.offset_fraction as f64;
        emit_occurrences(clip.start as f64, r#loop, start_tick, end_tick, tps, num_samples, e, out, None);

        e.r#type = EventType::Off;
        e.start_seconds = 0.0;
        emit_occurrences(clip.end() as f64, r#loop, start_tick, end_tick, tps, num_samples, e, out, None);
        return;
    }

    if clip.kind != ClipKind::Pattern
        || clip.pattern < 0
        || clip.pattern as usize >= song.patterns.len()
        || clip.length <= 0
    {
        return;
    }
    if !overlaps(clip.start as f64, clip.end() as f64 + 1.0) {
        return;
    }
    let stops_at = if takeover_zone_end.is_some() { stops_at_for(song, clip_index, index, takeover_zone_end.unwrap()) } else { i64::MAX };
    let pattern = &song.patterns[clip.pattern as usize];
    let notes = pattern.notes.vec();
    let period = if let Some(index) = index {
        if (clip.pattern as usize) < index.pattern_length.len() {
            index.pattern_length[clip.pattern as usize]
        } else {
            pattern.effective_length(song.meter()).max(1)
        }
    } else {
        pattern.effective_length(song.meter()).max(1)
    };
    let repeats = stretched_clips_loop() && clip.offset + clip.length > period;
    let first_pass = if repeats { clip.offset / period } else { 0 };
    let last_pass = if repeats { (clip.offset + clip.length - 1) / period } else { 0 };
    let clip_groove = groove::of_clip(song, clip);
    let groove_reach = clip_groove.map_or(0.0, |g| groove::max_shift(g, song.grooves.amount) as f64);

    let channels = song.channels.vec();
    let mut play_pass = |shift: i64, out: &mut EventBuffer| {
        let mut first = 0usize;
        let mut last = notes.len();
        if let Some(index) = index {
            if loop_end <= r#loop as f64 && (clip.pattern as usize) < index.max_note_length.len() {
                let local = (clip.offset - clip.start - shift) as f64;
                let from = loop_start + local
                    - (TICKS_PER_STEP + index.max_note_length[clip.pattern as usize] + index.max_shift) as f64
                    - 1.0
                    - groove_reach;
                let to = loop_end + local + 1.0 + groove_reach;
                if to < 0.0 || (repeats && from >= period as f64) {
                    return;
                }
                first = notes.partition_point(|n| (n.start as f64) < from);
                last = first + notes[first..].partition_point(|n| (n.start as f64) <= to);
            }
        }
        let place = chance::context(song.chance_seed, ((clip.track as u64) << 44) ^ clip.start as u64, shift);
        let pass_count = last_pass - first_pass + 1;
        let clip_pass = (if repeats { shift / period - first_pass } else { 0 }) + passes.launch * pass_count;
        for note_index in first..last {
            let note = &notes[note_index];
            if repeats && note.start >= period {
                continue;
            }
            let mut note_roll = chance::Roll::new(place, note, notes, note_index);
            note_roll.pass_base = clip_pass;
            note_roll.pass_stride = pass_count;
            note_roll.fill = passes.fill;
            let roll = if chance::rolls(note) { Some(note_roll) } else { None };
            let start = note.start + shift;
            if note.muted || start >= clip.offset + clip.length {
                continue;
            }
            let timing = played_timing(note, song.swing, channel_of(channels, note.channel));
            let mut groove_shift = 0i64;
            let mut groove_velocity = note.velocity;
            if let Some(g) = clip_groove {
                let played = groove::apply(
                    g,
                    song.grooves.amount,
                    note.start,
                    note.velocity,
                    groove::random_bits(song.chance_seed, note_index, clip.start - clip.offset + shift),
                );
                groove_shift = played.start - note.start;
                groove_velocity = played.velocity;
            }
            let mut on = (clip.start + (start - clip.offset) + (timing.start - note.start) + groove_shift).clamp(clip.start, clip.end() - 1);
            let mut off = (on + timing.length).min(clip.end());

            let no_length_rule = if note.held_step() { nolength::rule_for(channel_of(channels, note.channel)) } else { nolength::Rule::OneStep };
            if start < clip.offset && no_length_rule != nolength::Rule::OneStep {
                continue;
            }
            if start < clip.offset {
                let left = start + timing.length - clip.offset;
                if !song.play_truncated_notes || left < 1 {
                    continue;
                }
                on = clip.start;
                off = (clip.start + left).min(clip.end());
            }
            if on >= stops_at {
                continue;
            }

            let mut e = NoteEvent {
                r#type: EventType::On,
                channel: note.channel,
                key: chordlane::played_key(song, channel_of(channels, note.channel), note.key, on),
                velocity: groove_velocity,
                pan: note.pan,
                cents: note.fine_pitch,
                porta: note.porta,
                mod_x: note.mod_x,
                mod_y: note.mod_y,
                release: note.release,
                colour: (note.colour & 15) as i8,
                ..Default::default()
            };
            let curved_at = if note.curves.has() {
                on as f64 - if start < clip.offset { (clip.offset - start) as f64 } else { 0.0 }
            } else {
                -1.0
            };
            if curved_at >= 0.0 {
                let v = curve_values_at(note, on as f64 - curved_at);
                e.cents = v.cents;
                e.mod_x = v.mod_x;
                e.mod_y = v.mod_y;
            }

            if note.slide {
                e.r#type = EventType::Slide;
                e.slide_samples = ((off - on) as f64 / tps) as f32;
                emit_occurrences(on as f64, r#loop, start_tick, end_tick, tps, num_samples, e, out, roll.as_ref());
                continue;
            }
            if no_length_rule != nolength::Rule::OneStep {
                e.length_ticks = if no_length_rule == nolength::Rule::NoOff { NO_OFF_LENGTH } else { -1.0 };
                emit_occurrences(on as f64, r#loop, start_tick, end_tick, tps, num_samples, e, out, roll.as_ref());
                continue;
            }

            let strikes = if note.ratchet_velocity != 0.0 { noterepeat::strike_count(note, timing.length) } else { 1 };
            let note_roll_of = roll;
            noterepeat::for_each_strike(
                note,
                on,
                off - on,
                |strike_on, strike_length, k| {
                    let gain = noterepeat::strike_gain(note, k, strikes);
                    let mut strike_roll = note_roll_of;
                    if gain != 1.0 {
                        if let Some(mut r) = strike_roll {
                            r.gain = gain;
                            strike_roll = Some(r);
                        }
                    }
                    let strike_off = strike_on + strike_length;
                    let mut s = e;
                    s.length_ticks = strike_length as f32;
                    s.velocity = noterepeat::strike_velocity(e.velocity, gain);
                    emit_occurrences(strike_on as f64, r#loop, start_tick, end_tick, tps, num_samples, s, out, strike_roll.as_ref());
                    if chase && strike_on as f64 + tps <= loop_start && strike_off as f64 > loop_start {
                        s.sample_offset = 0;
                        s.length_ticks = (strike_off as f64 - loop_start) as f32;
                        let mut velocity = s.velocity;
                        if strike_roll.is_none()
                            || chance::plays(strike_roll.as_ref().unwrap(), pass_at(start_tick, r#loop as f64), &mut velocity)
                        {
                            let mut chased = s;
                            chased.velocity = velocity;
                            out.add(chased);
                        }
                    }
                    s.r#type = EventType::Off;
                    s.velocity = 0.0;
                    emit_occurrences(strike_off as f64, r#loop, start_tick, end_tick, tps, num_samples, s, out, strike_roll.as_ref());
                },
                4096,
                if start < clip.offset { -1 } else { timing.length },
            );
            if curved_at >= 0.0 {
                let length = (off - curved_at as i64).max(1);
                let len = r#loop as f64;
                let mut k = if len > 0.0 { ((start_tick - curved_at - length as f64) / len).ceil() } else { 0.0 };
                while curved_at + k * len < end_tick {
                    if curved_at + k * len + length as f64 > start_tick {
                        emit_curves(note, curved_at + k * len, length, start_tick, num_samples, tps, out);
                    }
                    if len <= 0.0 {
                        break;
                    }
                    k += 1.0;
                }
            }
        }
    };

    if !repeats {
        play_pass(0, out);
        return;
    }
    let mut from = first_pass;
    let mut to = last_pass;
    if let Some(index) = index {
        if loop_end <= r#loop as f64 && (clip.pattern as usize) < index.max_note_length.len() {
            let slack = (TICKS_PER_STEP + index.max_note_length[clip.pattern as usize] + index.max_shift) as f64 + 1.0;
            let at = |tick: f64| ((tick - clip.start as f64 + clip.offset as f64) / period as f64).floor() as i64;
            from = from.max(at(loop_start - slack));
            to = to.min(at(loop_end + 1.0));
        }
    }
    let mut pass = from;
    while pass <= to {
        play_pass(pass * period, out);
        pass += 1;
    }
}

pub fn schedule_single_clip(
    song: &Song,
    clip: &Clip,
    clip_index: usize,
    start_tick: f64,
    num_samples: i32,
    tps: f64,
    out: &mut EventBuffer,
    index: Option<&ScheduleIndex>,
    pass: i64,
    fill: bool,
) {
    if num_samples <= 0 || tps <= 0.0 {
        return;
    }
    let end_tick = start_tick + num_samples as f64 * tps;
    let r#loop = (end_tick.ceil() as i64).max(clip.end()).saturating_add(1) * 2;
    schedule_clip(
        song, clip, clip_index, start_tick, end_tick, num_samples, tps, r#loop, start_tick, end_tick, false, index, out, false, None,
        NotePasses { launch: pass, fill },
    );
}

pub fn schedule_song(
    song: &Song,
    start_tick: f64,
    num_samples: i32,
    tps: f64,
    out: &mut EventBuffer,
    resume: bool,
    index: Option<&ScheduleIndex>,
    wrap: bool,
    chase: bool,
    fill: bool,
) {
    if num_samples <= 0 || tps <= 0.0 || song.playlist.is_empty() {
        return;
    }
    let end_tick = start_tick + num_samples as f64 * tps;
    let mut r#loop = index.map_or_else(|| schedule_index_length(song), |i| i.song_length);
    if !wrap {
        r#loop = r#loop.max((end_tick.ceil() as i64) + 1) * 2;
    }
    let loop_start = start_tick % r#loop as f64;
    let loop_end = loop_start + (end_tick - start_tick);
    let zone_end = song.performance_zone_end();
    {
        let mut visit = |clip_index: usize| {
            let clip = &song.playlist[clip_index];
            if !clip_plays_in_song(song, clip, zone_end) {
                return;
            }
            schedule_clip(
                song, clip, clip_index, start_tick, end_tick, num_samples, tps, r#loop, loop_start, loop_end, resume, index, out, chase,
                Some(zone_end), NotePasses { launch: 0, fill },
            );
        };
        for_clips_in_block(song, index, r#loop, loop_start, loop_end, &mut visit);
    }
    out.sort_by_offset();
}

pub fn resume_audio_clip_at(song: &Song, clip: &Clip, key: usize, at: f64, tps: f64, out: &mut EventBuffer) -> bool {
    if clip.kind != ClipKind::Audio
        || clip.channel < 0
        || clip.channel as usize >= song.channels.size()
        || clip.length <= 0
        || tps <= 0.0
        || !(at > clip.start as f64 && at < clip.end() as f64)
    {
        return false;
    }
    let seconds_per_tick = 60.0 / (song.bpm.max(1.0) * PPQ as f64);
    let mut e = audio_clip_note(song, clip, key, tps);
    e.r#type = EventType::On;
    e.sample_offset = 0;
    e.start_seconds = (clip.offset as f64 + clip.offset_fraction as f64 + at - clip.start as f64) * seconds_per_tick;
    e.clip_elapsed = ((at - clip.start as f64) / tps) as f32;
    e.clip_remaining = ((clip.end() as f64 - at) / tps) as f32;
    e.clip_env_tick = clipenv::clip_tick(clip, at);
    out.add(e);
    true
}

pub const SCHEDULE_MASK_TRACKS: usize = 500;

#[derive(Clone, Debug)]
pub struct TrackMask {
    bits: Vec<bool>,
}

impl Default for TrackMask {
    fn default() -> Self {
        Self { bits: vec![false; SCHEDULE_MASK_TRACKS] }
    }
}

impl TrackMask {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set(&mut self, track: usize, on: bool) {
        if track < self.bits.len() {
            self.bits[track] = on;
        }
    }
    pub fn get(&self, track: usize) -> bool {
        self.bits.get(track).copied().unwrap_or(false)
    }
    pub fn none(&self) -> bool {
        !self.bits.iter().any(|&b| b)
    }
}

pub fn schedule_resumed_audio(
    song: &Song,
    channels: &[u8],
    start_tick: f64,
    num_samples: i32,
    tps: f64,
    out: &mut EventBuffer,
    index: Option<&ScheduleIndex>,
    wrap: bool,
    skip_tracks: Option<&TrackMask>,
) {
    if num_samples <= 0 || tps <= 0.0 || song.playlist.is_empty() || channels.is_empty() {
        return;
    }
    let end_tick = start_tick + num_samples as f64 * tps;
    let mut r#loop = index.map_or_else(|| schedule_index_length(song), |i| i.song_length);
    if !wrap {
        r#loop = r#loop.max((end_tick.ceil() as i64) + 1) * 2;
    }
    let loop_start = start_tick % r#loop as f64;
    let loop_end = loop_start + (end_tick - start_tick);
    let zone_end = song.performance_zone_end();
    let mut any = false;
    {
        let mut visit = |clip_index: usize| {
            let clip = &song.playlist[clip_index];
            if clip.kind != ClipKind::Audio
                || clip.channel < 0
                || clip.channel as usize >= channels.len()
                || channels[clip.channel as usize] == 0
                || !clip_plays_in_song(song, clip, zone_end)
            {
                return;
            }
            if let Some(skip) = skip_tracks {
                if clip.track >= 0 && (clip.track as usize) < SCHEDULE_MASK_TRACKS && skip.get(clip.track as usize) {
                    return;
                }
            }
            any = resume_audio_clip_at(song, clip, clip_index, loop_start, tps, out) || any;
        };
        for_clips_in_block(song, index, r#loop, loop_start, loop_end, &mut visit);
    }
    if any {
        out.sort_by_offset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::meter::{Meter, TICKS_PER_STEP};
    use crate::cowvector::CowVector;

    #[test]
    fn held_step_note_has_no_off() {
        let mut p = Pattern::default();
        let mut held = Note::default();
        held.start = 0;
        held.channel = 0;
        held.held = true;
        let mut plain = Note::default();
        plain.start = 0;
        plain.channel = 1;
        p.notes = CowVector::from_vec(vec![held, plain]);
        let tps = ticks_per_sample(120.0, 48000.0);
        let mut ev = EventBuffer::new();
        schedule_pattern_loop(&p, p.effective_length(Meter::new(4, 4)), 0.0, 24000, tps, &mut ev, 0.0, None, false, -1.0, 0, false);
        let (mut on0, mut off0, mut on1, mut off1) = (0, 0, 0, 0);
        for e in &ev {
            if e.r#type == EventType::On {
                if e.channel == 0 { on0 += 1 } else { on1 += 1 }
            }
            if e.r#type == EventType::Off {
                if e.channel == 0 { off0 += 1 } else { off1 += 1 }
            }
        }
        assert_eq!((on0, off0), (1, 0));
        assert_eq!((on1, off1), (1, 1));

        // the safety net that ends notes whose "off" did not come leaves the held one alone
        let mut sounding = ScheduledNotes::new();
        sounding.process(&mut ev, 24000, tps);
        assert_eq!(sounding.held_steps(), 1);
        let mut later = EventBuffer::new();
        sounding.process(&mut later, 48000 * 4, tps);
        assert_eq!(later.as_slice().iter().filter(|e| e.r#type == EventType::Off && e.channel == 0).count(), 0);

        // the channel's next note ends it: its "off" on that note's sample, before the "on", with the held note's id
        let held_id = ev
            .as_slice()
            .iter()
            .find(|e| e.r#type == EventType::On && e.channel == 0)
            .map(|e| e.note_id)
            .unwrap();
        let mut next = EventBuffer::new();
        next.add(NoteEvent { r#type: EventType::On, channel: 0, key: 67, velocity: 0.8, sample_offset: 100, ..Default::default() });
        next.add(NoteEvent { r#type: EventType::On, channel: 1, key: 67, velocity: 0.8, sample_offset: 50, ..Default::default() });
        next.sort_by_offset();
        sounding.process(&mut next, 512, tps);
        let mut held_off = None;
        let mut next_on = None;
        for (i, e) in next.as_slice().iter().enumerate() {
            if e.r#type == EventType::Off && e.channel == 0 && e.key == 60 && e.note_id == held_id && held_id != 0 {
                held_off = Some(i);
            }
            if e.r#type == EventType::On && e.channel == 0 {
                next_on = Some(i);
            }
        }
        assert!(held_off.is_some() && next_on.is_some() && next_on.unwrap() > held_off.unwrap());
        assert_eq!(next[held_off.unwrap()].sample_offset, 100);
        assert_eq!(sounding.held_steps(), 0);

        // once its length is edited it is an ordinary note again
        p.notes.edit()[0].length = TICKS_PER_STEP * 2;
        let mut ev2 = EventBuffer::new();
        schedule_pattern_loop(&p, p.effective_length(Meter::new(4, 4)), 0.0, 24000, tps, &mut ev2, 0.0, None, false, -1.0, 0, false);
        assert_eq!(ev2.as_slice().iter().filter(|e| e.r#type == EventType::Off && e.channel == 0).count(), 1);
    }
}

pub fn schedule_song_around(
    song: &Song,
    taken: &TrackMask,
    given_back: &TrackMask,
    start_tick: f64,
    num_samples: i32,
    tps: f64,
    out: &mut EventBuffer,
    resume: bool,
    index: Option<&ScheduleIndex>,
    wrap: bool,
    chase: bool,
    fill: bool,
) {
    if taken.none() && given_back.none() {
        return schedule_song(song, start_tick, num_samples, tps, out, resume, index, wrap, chase, fill);
    }
    if num_samples <= 0 || tps <= 0.0 || song.playlist.is_empty() {
        return;
    }
    let end_tick = start_tick + num_samples as f64 * tps;
    let mut r#loop = index.map_or_else(|| schedule_index_length(song), |i| i.song_length);
    if !wrap {
        r#loop = r#loop.max((end_tick.ceil() as i64) + 1) * 2;
    }
    let loop_start = start_tick % r#loop as f64;
    let loop_end = loop_start + (end_tick - start_tick);
    let zone_end = song.performance_zone_end();
    {
        let mut visit = |clip_index: usize| {
            let clip = &song.playlist[clip_index];
            if clip.muted || song.is_track_muted(clip.track) || clip.start < zone_end {
                return;
            }
            let in_mask = clip.track >= 0 && (clip.track as usize) < SCHEDULE_MASK_TRACKS;
            if in_mask && taken.get(clip.track as usize) {
                let first = out.size();
                schedule_clip(
                    song, clip, clip_index, start_tick, end_tick, num_samples, tps, r#loop, loop_start, loop_end, false, index, out, false,
                    Some(zone_end), NotePasses { launch: 0, fill },
                );
                let mut kept = first;
                for i in first..out.size() {
                    if out[i].r#type == EventType::Off {
                        let e = *out.get(i);
                        *out.at(kept) = e;
                        kept += 1;
                    }
                }
                out.resize(kept as i32);
                return;
            }
            let back = in_mask && given_back.get(clip.track as usize);
            schedule_clip(
                song, clip, clip_index, start_tick, end_tick, num_samples, tps, r#loop, loop_start, loop_end, resume || back, index, out,
                chase || back, Some(zone_end), NotePasses { launch: 0, fill },
            );
        };
        for_clips_in_block(song, index, r#loop, loop_start, loop_end, &mut visit);
    }
    out.sort_by_offset();
}
