//! Port of src/core/PianoRollTools.{h,cpp}: the Piano roll's tools (quantizer, chopper, flamer, LFO, claw
//! machine, articulator, riff machine and the chord progression helper).
//!
//! This module currently ports the score types, the grid score, the flamer and the LFO (period and curve, and
//! applying a curve to a note level). The sections that are not ported yet are simply absent, as the porting
//! rules ask (no stubs).

use lynx_core::song::automation::PatternEvent;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::{Meter, Note};

/// Ticks per quarter note (Song.h's `ppq`).
pub const PPQ: i64 = 960;
/// One beat in ticks (`beatTicks` in PianoRollTools.cpp).
pub const BEAT_TICKS: i64 = PPQ;
/// One sixteenth note in ticks (`ticksPerStep`, stepsPerBeat = 4).
pub const TICKS_PER_STEP: i64 = PPQ / 4;

/// FL's Round: round half to even.
pub fn round_even(v: f64) -> i64 {
    v.round_ties_even() as i64
}

/// a / b rounded toward zero (Delphi's `div`).
pub fn div_trunc(a: i64, b: i64) -> i64 {
    a / b
}

fn floor_div(a: i64, b: i64) -> i64 {
    let mut q = a / b;
    if a % b != 0 && (a < 0) != (b < 0) {
        q -= 1;
    }
    q
}

fn floor_mod(a: i64, b: i64) -> i64 {
    a - floor_div(a, b) * b
}

// ------------------------------------------------------------------------------------------------- score templates
/// One note of an FL score template (`.fsc`).
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreNote {
    /// Ticks (LYNX PPQ).
    pub start: i64,
    pub length: i64,
    pub key: i32,
    /// 0..1 (FL byte / 128).
    pub velocity: f32,
    /// −1..1.
    pub pan: f32,
    /// 0..1.
    pub release: f32,
    /// Cents.
    pub fine_pitch: f32,
    pub mod_x: f32,
    pub mod_y: f32,
    /// FL note colour / MIDI channel 0..15.
    pub colour: i32,
    pub slide: bool,
    pub muted: bool,
    pub porta: bool,
    /// Note group (24-byte records only).
    pub group: i32,
}

impl Default for ScoreNote {
    fn default() -> Self {
        Self {
            start: 0,
            length: 0,
            key: 60,
            velocity: 100.0 / 128.0,
            pan: 0.0,
            release: 0.5,
            fine_pitch: 0.0,
            mod_x: 128.0 / 255.0,
            mod_y: 128.0 / 255.0,
            colour: 0,
            slide: false,
            muted: false,
            porta: false,
            group: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Score {
    pub name: String,
    /// Sorted by start.
    pub notes: Vec<ScoreNote>,
}

impl Score {
    /// The end of the last note (a note counts at least one tick); 0 when empty.
    pub fn length(&self) -> i64 {
        self.notes.iter().map(|n| n.start + n.length.max(1)).max().unwrap_or(0)
    }
}

/// One note per `step` over one beat, with `swing` (0..1) delaying every other step by up to half a step.
pub fn grid_score(step: i64, swing: f32) -> Score {
    let step = step.clamp(1, BEAT_TICKS);
    let count = (BEAT_TICKS / step).max(1);
    let mut score = Score { name: "Grid".into(), notes: Vec::with_capacity(count as usize) };
    for i in 0..count {
        let mut n = ScoreNote { start: i * step, length: step, ..Default::default() };
        if i % 2 == 1 {
            n.start += (swing.clamp(0.0, 1.0) as f64 * step as f64 * 0.5).round() as i64;
        }
        score.notes.push(n);
    }
    score
}

// ------------------------------------------------------------------------------------------------- score files
/// The score's notes as notes of `channel` (all of them, at their own times).
pub fn notes_from_score(score: &Score, channel: i32) -> Vec<Note> {
    score
        .notes
        .iter()
        .map(|s| Note {
            start: s.start.max(0),
            length: if s.length > 0 { s.length } else { TICKS_PER_STEP }.max(1),
            channel,
            key: s.key.clamp(0, 127),
            velocity: s.velocity.clamp(0.0, 1.0),
            pan: s.pan.clamp(-1.0, 1.0),
            release: s.release.clamp(0.0, 1.0),
            fine_pitch: s.fine_pitch.clamp(-120.0, 120.0),
            mod_x: s.mod_x.clamp(0.0, 1.0),
            mod_y: s.mod_y.clamp(0.0, 1.0),
            colour: s.colour.clamp(0, 15),
            slide: s.slide,
            muted: s.muted,
            porta: s.porta,
            group: s.group,
            ..Default::default()
        })
        .collect()
}

/// An `.fsc` of `notes` as FL writes one from the piano roll: header format 0x10, one channel, LYNX's PPQ,
/// the version text, then every note as a 24-byte 0xE0 record (the channel field 0).
pub fn write_score(notes: &[Note]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"FLhd");
    out.extend_from_slice(&6u32.to_le_bytes());
    out.extend_from_slice(&0x10u16.to_le_bytes()); // FL's score mode
    out.extend_from_slice(&1u16.to_le_bytes()); // one channel
    out.extend_from_slice(&(PPQ as u16).to_le_bytes());
    out.extend_from_slice(b"FLdt");
    let size_at = out.len();
    out.extend_from_slice(&0u32.to_le_bytes());

    let data_event = |out: &mut Vec<u8>, id: u8, data: &[u8]| {
        out.push(id);
        let mut size = data.len();
        loop {
            let b = (size & 0x7f) as u8;
            size >>= 7;
            out.push(if size != 0 { b | 0x80 } else { b });
            if size == 0 {
                break;
            }
        }
        out.extend_from_slice(data);
    };

    // The version text the 24-byte note records come with.
    data_event(&mut out, 0xC7, b"20.9.0\0");
    out.push(0x41); // the pattern (0)
    out.extend_from_slice(&0u16.to_le_bytes());

    let mut sorted: Vec<&Note> = notes.iter().collect();
    sorted.sort_by(|a, b| a.start.cmp(&b.start));
    let byte_of = |v: f64, lo: i32, hi: i32| (v.round() as i32).clamp(lo, hi) as u8;
    let mut records = Vec::with_capacity(sorted.len() * 24);
    for n in sorted {
        records.extend_from_slice(&(n.start.max(0) as u32).to_le_bytes());
        records.extend_from_slice(&(0x4000u16 | if n.slide { 8 } else { 0 }).to_le_bytes());
        records.extend_from_slice(&0u16.to_le_bytes()); // channel: FL sets it to 0 in a score
        records.extend_from_slice(&(n.length.max(1) as u32).to_le_bytes());
        records.extend_from_slice(&(n.key.clamp(0, 127) as u16).to_le_bytes());
        records.extend_from_slice(&(n.group.clamp(0, 0xffff) as u16).to_le_bytes());
        records.push(byte_of(120.0 + n.fine_pitch as f64, 0, 240));
        records.push(0); // repeats
        records.push(byte_of(n.release as f64 * 128.0, 0, 128));
        records.push(
            (n.colour.clamp(0, 15) as u8) | if n.porta { 0x10 } else { 0 } | if n.muted { 0x20 } else { 0 },
        );
        records.push(byte_of(64.0 + n.pan as f64 * 64.0, 0, 128));
        records.push(byte_of(n.velocity as f64 * 128.0, 0, 128));
        records.push(byte_of(n.mod_x as f64 * 255.0, 0, 255));
        records.push(byte_of(n.mod_y as f64 * 255.0, 0, 255));
    }
    data_event(&mut out, 0xE0, &records);

    let size = (out.len() - size_at - 4) as u32;
    out[size_at..size_at + 4].copy_from_slice(&size.to_le_bytes());
    out
}

/// One FLP event (this crate's minimal reader view: header, then id + varint-sized data / fixed-size values;
/// trial-scrambled value bytes are not unscrambled — scores are written by registered FL).
struct FlpEvent<'a> {
    id: u32,
    data: &'a [u8],
}

impl FlpEvent<'_> {
    fn is_data(&self) -> bool {
        let top = if self.id > 0xFF { self.id >> 24 } else { self.id };
        (top >> 6) == 3
    }
}

fn parse_version_number(text: &str) -> u32 {
    let mut parts = [0u32; 3];
    let mut part = 0usize;
    for c in text.chars() {
        if c == '.' {
            part += 1;
            if part == 3 {
                break;
            }
        } else if c.is_ascii_digit() {
            parts[part] = parts[part] * 10 + c as u32 - '0' as u32;
        } else {
            break;
        }
    }
    parts[0] * 1_000_000 + parts[1] * 1_000 + parts[2]
}

/// (format, ppq, events) of an .flp/.fsc buffer; `None` when malformed or truncated.
fn flp_events(bytes: &[u8]) -> Option<(u16, u16, Vec<FlpEvent<'_>>)> {
    if bytes.len() < 22 || &bytes[0..4] != b"FLhd" {
        return None;
    }
    let rd16 = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]);
    let rd32 = |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
    let header_size = rd32(4) as usize;
    if header_size < 6 || 8 + header_size + 8 > bytes.len() {
        return None;
    }
    let (format, ppq) = (rd16(8), rd16(12));
    let mut pos = 8 + header_size;
    if &bytes[pos..pos + 4] != b"FLdt" {
        return None;
    }
    pos += 8;
    let mut events = Vec::new();
    while pos < bytes.len() {
        let mut id = u32::from(bytes[pos]);
        pos += 1;
        if id == 0xAC {
            if pos + 4 > bytes.len() {
                return None;
            }
            id = rd32(pos);
            pos += 4;
        }
        let class = ((if id > 0xFF { id >> 24 } else { id }) >> 6) as usize;
        let data: &[u8] = match class {
            0 => {
                if pos + 1 > bytes.len() {
                    return None;
                }
                pos += 1;
                &[]
            }
            1 => {
                if pos + 2 > bytes.len() {
                    return None;
                }
                pos += 2;
                &[]
            }
            2 => {
                if pos + 4 > bytes.len() {
                    return None;
                }
                pos += 4;
                &[]
            }
            _ => {
                let mut size: u64 = 0;
                let mut shift = 0;
                loop {
                    if pos >= bytes.len() || shift > 28 {
                        return None;
                    }
                    let b = bytes[pos];
                    pos += 1;
                    size |= ((b & 0x7F) as u64) << shift;
                    if b & 0x80 == 0 {
                        break;
                    }
                    shift += 7;
                }
                if pos + size as usize > bytes.len() {
                    return None;
                }
                let d = &bytes[pos..pos + size as usize];
                pos += size as usize;
                d
            }
        };
        events.push(FlpEvent { id, data });
    }
    Some((format, ppq, events))
}

/// Reads an FL score file (.fsc: an .flp with one pattern of notes, event 0xE0), rescaled to LYNX's PPQ.
/// Files written before FL 5 use 20-byte records; colours before 5.3.0 are stored >> 2.
pub fn parse_score(bytes: &[u8]) -> Option<Score> {
    let (_format, ppq, events) = flp_events(bytes)?;
    let file_ppq = (ppq as i64).max(1);
    let rescale = |t: i64| round_even(t as f64 * PPQ as f64 / file_ppq as f64);
    let mut version: u32 = 0;
    let mut score = Score::default();
    for e in &events {
        if e.id == 0xC7 && e.is_data() {
            let end = e.data.iter().position(|&b| b == 0).unwrap_or(e.data.len());
            version = parse_version_number(&String::from_utf8_lossy(&e.data[..end]));
        }
        if e.id != 0xE0 || !e.is_data() || !score.notes.is_empty() {
            continue;
        }
        let old_records = version != 0 && version < 5_000_000;
        let size = if old_records { 20usize } else { 24usize };
        if e.data.len() % size != 0 {
            continue;
        }
        let u16 = |o: usize| i32::from(e.data[o]) | (i32::from(e.data[o + 1]) << 8);
        let u32 = |o: usize| {
            u32::from(e.data[o])
                | (u32::from(e.data[o + 1]) << 8)
                | (u32::from(e.data[o + 2]) << 16)
                | (u32::from(e.data[o + 3]) << 24)
        };
        for o in (0..e.data.len()).step_by(size) {
            let mut n = ScoreNote::default();
            n.start = rescale(u32(o) as i64);
            n.length = rescale(u32(o + 8) as i64);
            n.slide = (u16(o + 4) & 0xF) == 8;
            let (mut fine, mut release, extra, pan, velocity, mod_x, mod_y);
            if old_records {
                n.key = i32::from(e.data[o + 12]);
                fine = i32::from(e.data[o + 13]);
                release = 64;
                extra = i32::from(e.data[o + 15]);
                pan = i32::from(e.data[o + 16]);
                velocity = i32::from(e.data[o + 17]);
                mod_x = i32::from(e.data[o + 18]);
                mod_y = i32::from(e.data[o + 19]);
            } else {
                n.key = u16(o + 12);
                fine = i32::from(e.data[o + 16]);
                release = i32::from(e.data[o + 18]);
                extra = i32::from(e.data[o + 19]);
                pan = i32::from(e.data[o + 20]);
                velocity = i32::from(e.data[o + 21]);
                mod_x = i32::from(e.data[o + 22]);
                mod_y = i32::from(e.data[o + 23]);
            }
            if version != 0 && version < 3_001_006 {
                fine = 120;
            }
            if version != 0 && version < 6_005_000 {
                release = 64;
            }
            n.colour = if version != 0 && version < 5_003_000 { ((extra & 0x0F) << 2) & 0x0F } else { extra & 0x0F };
            n.muted = extra & 0x20 != 0;
            n.porta = extra & 0x10 != 0;
            n.group = if old_records { 0 } else { u16(o + 14) };
            n.velocity = velocity as f32 / 128.0;
            n.pan = ((pan - 64) as f32 / 64.0).clamp(-1.0, 1.0);
            n.release = release as f32 / 128.0;
            n.fine_pitch = (fine - 120).clamp(-120, 120) as f32;
            n.mod_x = mod_x as f32 / 255.0;
            n.mod_y = mod_y as f32 / 255.0;
            score.notes.push(n);
        }
    }
    if score.notes.is_empty() {
        return None;
    }
    score.notes.sort_by(|a, b| a.start.cmp(&b.start));
    Some(score)
}

/// An event score (.fsc, header format 0x18): 0x41 = 0, then 0xDF records {tick, control, value as f32}.
pub fn write_event_score(events: &[PatternEvent], control: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"FLhd");
    out.extend_from_slice(&6u32.to_le_bytes());
    out.extend_from_slice(&0x18u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(PPQ as u16).to_le_bytes());
    out.extend_from_slice(b"FLdt");
    let size_at = out.len();
    out.extend_from_slice(&0u32.to_le_bytes());
    out.push(0x41);
    out.extend_from_slice(&0u16.to_le_bytes());
    let mut records = Vec::with_capacity(events.len() * 12);
    for e in events {
        records.extend_from_slice(&(e.tick.max(0) as u32).to_le_bytes());
        records.extend_from_slice(&control.to_le_bytes());
        records.extend_from_slice(&e.value.clamp(0.0, 1.0).to_bits().to_le_bytes());
    }
    out.push(0xDF);
    let mut size = records.len();
    loop {
        let b = (size & 0x7f) as u8;
        size >>= 7;
        out.push(if size != 0 { b | 0x80 } else { b });
        if size == 0 {
            break;
        }
    }
    out.extend_from_slice(&records);
    let total = (out.len() - size_at - 4) as u32;
    out[size_at..size_at + 4].copy_from_slice(&total.to_le_bytes());
    out
}

/// The events of an event score at LYNX's PPQ, sorted, one per tick; `None` when the file is not one.
pub fn parse_event_score(bytes: &[u8]) -> Option<Vec<PatternEvent>> {
    let (format, ppq, flp) = flp_events(bytes)?;
    if format != 0x18 {
        return None;
    }
    let file_ppq = (ppq as i64).max(1);
    let mut events = Vec::new();
    for e in &flp {
        if e.id != 0xDF || !e.is_data() {
            continue;
        }
        for rec in e.data.chunks_exact(12) {
            // chunks_exact on the whole payload equals the C++ o+12 <= size loop (a trailing partial record is dropped)
            let tick = u32::from_le_bytes([rec[0], rec[1], rec[2], rec[3]]);
            let v = f32::from_bits(u32::from_le_bytes([rec[8], rec[9], rec[10], rec[11]]));
            if !v.is_finite() {
                continue;
            }
            events.push(PatternEvent { tick: round_even(tick as f64 * PPQ as f64 / file_ppq as f64), value: v.clamp(0.0, 1.0) });
        }
    }
    events.sort_by(|a, b| a.tick.cmp(&b.tick));
    let mut kept: Vec<PatternEvent> = Vec::with_capacity(events.len());
    for ev in events {
        if kept.last().map(|l: &PatternEvent| l.tick) == Some(ev.tick) {
            *kept.last_mut().unwrap() = ev;
        } else {
            kept.push(ev);
        }
    }
    Some(kept)
}

// ------------------------------------------------------------------------------------------------- quantizer
/// Per-level strengths (0..1) used when a template's levels are blended into the notes.
#[derive(Clone, Copy, Debug)]
pub struct LevelStrengths {
    pub pan: f32,
    pub velocity: f32,
    pub release: f32,
    pub mod_x: f32,
    pub mod_y: f32,
    pub pitch: f32,
}

impl Default for LevelStrengths {
    fn default() -> Self {
        Self { pan: 1.0, velocity: 1.0, release: 1.0, mod_x: 1.0, mod_y: 1.0, pitch: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DurationMode {
    LeaveDuration,
    LeaveEnd,
    QuantizeDuration,
    QuantizeEnd,
}

#[derive(Clone, Copy, Debug)]
pub struct QuantizeOptions {
    /// Start-time strength 0..1.
    pub start: f32,
    /// Duration strength 0..1.
    pub duration: f32,
    /// FL wheel 12..192: the search window is sensitivity/48 steps.
    pub sensitivity: i32,
    pub duration_mode: DurationMode,
    pub levels: LevelStrengths,
}

impl Default for QuantizeOptions {
    fn default() -> Self {
        Self { start: 0.5, duration: 0.5, sensitivity: 36, duration_mode: DurationMode::LeaveDuration, levels: LevelStrengths::default() }
    }
}

fn blend_levels(n: &mut Note, t: &ScoreNote, s: &LevelStrengths) {
    let blend = |value: f32, target: f32, strength: f32| value + (target - value) * strength;
    let velocity_target = t.velocity * 128.0 / 100.0 * n.velocity;
    n.velocity = blend(n.velocity, velocity_target, s.velocity).clamp(0.0, 1.0);
    n.pan = blend(n.pan, t.pan + n.pan, s.pan).clamp(-1.0, 1.0);
    n.release = blend(n.release, t.release + (n.release - 0.5), s.release).clamp(0.0, 1.0);
    n.fine_pitch = blend(n.fine_pitch, t.fine_pitch + n.fine_pitch, s.pitch).clamp(-120.0, 120.0);
    n.mod_x = blend(n.mod_x, t.mod_x + (n.mod_x - 128.0 / 255.0), s.mod_x).clamp(0.0, 1.0);
    n.mod_y = blend(n.mod_y, t.mod_y + (n.mod_y - 128.0 / 255.0), s.mod_y).clamp(0.0, 1.0);
}

/// The nearest template point to `t` in the period before, at and after t's period, strictly inside `window`.
fn nearest_groove(groove: &Score, period: i64, t: i64, window: i64, end: bool) -> (i64, Option<usize>) {
    let mut target = t;
    let mut found = None;
    if groove.notes.is_empty() || period <= 0 {
        return (target, found);
    }
    let mut base = (div_trunc(t, period) - 1) * period;
    let mut best = window;
    for _ in 0..3 {
        for (index, n) in groove.notes.iter().enumerate() {
            let mut candidate = base + n.start;
            if end {
                candidate += n.length - 1;
            }
            let distance = (t - candidate).abs();
            if distance < best {
                best = distance;
                target = candidate;
                found = Some(index);
            }
        }
        base += period;
    }
    (target, found)
}

fn move_toward(value: i64, target: i64, strength: f32) -> i64 {
    let s = (strength.clamp(0.0, 1.0) * 128.0).round() as i64;
    value + div_trunc((target - value) * s, 128)
}

/// Moves the notes toward the template's repeated note starts; notes whose velocity becomes 0 are removed.
pub fn quantize(pattern: &mut Pattern, indices: &[i32], groove: &Score, options: &QuantizeOptions) {
    let period = ((groove.length() + BEAT_TICKS - 1) / BEAT_TICKS).max(1) * BEAT_TICKS;
    let window = options.sensitivity.clamp(12, 192) as i64 * TICKS_PER_STEP / 48;
    let minimum_length = PPQ / 24;
    rewrite(pattern, indices, |notes| {
        for n in notes.iter_mut() {
            let end = n.start + n.length - 1;
            let (target, hit) = nearest_groove(groove, period, n.start, window, false);
            n.start = move_toward(n.start, target, options.start).max(0);
            if let Some(index) = hit {
                blend_levels(n, &groove.notes[index], &options.levels);
            }
            if options.duration_mode != DurationMode::LeaveDuration && n.length > 0 {
                match options.duration_mode {
                    DurationMode::QuantizeDuration => {
                        if let Some(index) = hit {
                            n.length = move_toward(n.length, groove.notes[index].length, options.duration);
                        }
                    }
                    mode => {
                        let mut new_end = end;
                        if mode == DurationMode::QuantizeEnd {
                            new_end = move_toward(end, nearest_groove(groove, period, end, window, true).0, options.duration);
                        }
                        n.length = (new_end - n.start + 1).max(minimum_length);
                    }
                }
                n.length = n.length.max(1);
            }
        }
        notes.retain(|n| n.velocity > 0.0);
    });
}

// ------------------------------------------------------------------------------------------------- flamer
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlamOptions {
    /// FL wheel −192..192: relative = 1/192 step, absolute = 100/192 ms.
    pub time: i32,
    /// 0..128: the added note's velocity, relative to the original.
    pub velocity: i32,
    pub absolute: bool,
    pub before: bool,
}

impl Default for FlamOptions {
    fn default() -> Self {
        Self { time: 192, velocity: 85, absolute: false, before: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlamPreset {
    Flam,
    EarlyFlam,
    DoubleStroke,
    EarlyDoubleStroke,
}

pub fn flam_preset(preset: FlamPreset) -> FlamOptions {
    match preset {
        FlamPreset::Flam => FlamOptions { time: -64, velocity: 85, absolute: true, before: false },
        FlamPreset::EarlyFlam => FlamOptions { time: -64, velocity: 85, absolute: true, before: true },
        FlamPreset::DoubleStroke => FlamOptions { time: 192, velocity: 85, absolute: false, before: false },
        FlamPreset::EarlyDoubleStroke => FlamOptions { time: -192, velocity: 85, absolute: false, before: true },
    }
}

/// The flam's time offset in ticks.
pub fn flam_offset(options: &FlamOptions, bpm: f64) -> i64 {
    let time = options.time.clamp(-192, 192);
    if !options.absolute {
        return div_trunc(time as i64 * TICKS_PER_STEP, 192);
    }
    let ms = time as f64 * (100.0 / 192.0);
    round_even(ms * bpm.max(1.0) * PPQ as f64 / 60000.0)
}

fn valid_sorted(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    let mut v: Vec<i32> = indices.iter().copied().filter(|&i| i >= 0 && (i as usize) < pattern.notes.size()).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// Takes the notes at `indices` out of the pattern (sorted by start), lets `f` rewrite them, puts the result
/// back and re-sorts the pattern.
fn rewrite<F: FnOnce(&mut Vec<Note>)>(pattern: &mut Pattern, indices: &[i32], f: F) {
    let valid = valid_sorted(pattern, indices);
    if valid.is_empty() {
        return;
    }
    let notes = pattern.notes.edit();
    let mut work: Vec<Note> = valid.iter().map(|&i| notes[i as usize].clone()).collect();
    work.sort_by(|a, b| a.start.cmp(&b.start));
    for &i in valid.iter().rev() {
        notes.remove(i as usize);
    }
    f(&mut work);
    notes.extend(work);
    notes.sort_by(|a, b| a.start.cmp(&b.start));
}

/// Adds a second hit to each selected note, offset and at a fraction of its velocity.
pub fn flam(pattern: &mut Pattern, indices: &[i32], options: &FlamOptions, bpm: f64) {
    let t = flam_offset(options, bpm);
    let velocity = options.velocity.clamp(0, 128) as f32 / 128.0;
    rewrite(pattern, indices, |notes| {
        let mut out = Vec::with_capacity(notes.len() * 2);
        for n in notes.iter() {
            let mut original = n.start;
            if options.before != (t < 0) {
                original = n.start - t;
            }
            let extra = original + t;
            let mut moved = n.clone();
            moved.start = original.max(0);
            out.push(moved);
            if extra.max(0) != original {
                let mut added = n.clone();
                added.start = extra.max(0);
                added.velocity = (n.velocity * velocity).clamp(0.0, 1.0);
                if added.start < original && original - added.start < added.length {
                    added.length = original - added.start;
                }
                if added.length > 0 {
                    out.push(added);
                }
            }
        }
        *notes = out;
    });
}

// ------------------------------------------------------------------------------------------------- LFO
pub const LFO_SINE: i32 = 0;
pub const LFO_TRIANGLE: i32 = 1;
pub const LFO_SQUARE: i32 = 2;

#[derive(Clone, Debug)]
pub struct LfoOptions {
    pub start_value: i32,
    pub start_range: i32,
    pub start_speed: i32,
    pub use_end: bool,
    pub end_value: i32,
    pub end_range: i32,
    pub end_speed: i32,
    pub log_speed: bool,
    pub shape: i32,
    /// 0..65535.
    pub phase: i32,
}

impl Default for LfoOptions {
    fn default() -> Self {
        Self {
            start_value: 32768,
            start_range: 16384,
            start_speed: 20480,
            use_end: false,
            end_value: 32768,
            end_range: 16384,
            end_speed: 20480,
            log_speed: false,
            shape: LFO_SINE,
            phase: 32768,
        }
    }
}

/// Period in ticks for a speed wheel value (beat × 2^(7 − speed/4096)).
pub fn lfo_period(speed: i32) -> f64 {
    let exponent = 7.0 - speed.clamp(0, 40960) as f64 / 4096.0;
    (BEAT_TICKS as f64 * exponent.exp2()).max(1.0)
}

/// Values 0..1 for each tick of a span of `length` ticks (length >= 1).
pub fn lfo_curve(options: &LfoOptions, length: i64) -> Vec<f32> {
    let length = length.max(1);
    let mut out = vec![0.0f32; length as usize];
    let k = 1.0 / 65536.0;
    let start_value = options.start_value as f64;
    let start_range = options.start_range as f64;
    let value_delta = if options.use_end { (options.end_value - options.start_value) as f64 } else { 0.0 };
    let range_delta = if options.use_end { (options.end_range - options.start_range) as f64 } else { 0.0 };
    let end_speed = if options.use_end { options.end_speed } else { options.start_speed };

    let (mut speed_now, speed_step);
    if options.log_speed {
        speed_now = 7.0 - options.start_speed.clamp(0, 40960) as f64 / 4096.0;
        speed_step = ((7.0 - end_speed.clamp(0, 40960) as f64 / 4096.0) - speed_now) / length as f64;
    } else {
        speed_now = lfo_period(options.start_speed);
        speed_step = (lfo_period(end_speed) - speed_now) / length as f64;
    }

    const SHAPE_OFFSET: [f64; 3] = [0.25, 0.75, 0.5];
    let shape = options.shape.clamp(0, 2) as usize;
    let mut phase = options.phase.clamp(0, 65535) as f64 * k + SHAPE_OFFSET[shape];

    for t in 0..length {
        phase -= floor(phase);
        let wave = match shape {
            0 => (phase * std::f64::consts::TAU).sin(),
            1 => 1.0 - (phase * 4.0 - 2.0).abs(),
            _ => 1.0 - 2.0 * round_even(phase) as f64,
        };
        let p = t as f64 / length as f64;
        let v = (start_value + p * value_delta) * k + wave * (start_range + p * range_delta) * k;
        out[t as usize] = v.clamp(0.0, 1.0) as f32;
        let period = if options.log_speed { (BEAT_TICKS as f64 * speed_now.exp2()).max(1.0) } else { speed_now };
        phase += 1.0 / period;
        speed_now += speed_step;
    }
    out
}

fn floor(v: f64) -> f64 {
    v.floor()
}

/// The note levels the tools can set. The Channel Rack graph editor's own lanes were added last:
/// `NotePitch`, `Shift`, `Repeat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Velocity,
    Pan,
    Release,
    Pitch,
    ModX,
    ModY,
    NotePitch,
    Shift,
    Repeat,
}

/// The level's lane index (FL's graph lane ids are the enum values).
pub fn level_index(level: Level) -> i32 {
    match level {
        Level::Velocity => 0,
        Level::Pan => 1,
        Level::Release => 2,
        Level::Pitch => 3,
        Level::ModX => 4,
        Level::ModY => 5,
        Level::NotePitch => 6,
        Level::Shift => 7,
        Level::Repeat => 8,
    }
}

fn level_from_lane(lane: i32) -> Level {
    match lane.clamp(0, 8) {
        0 => Level::Velocity,
        1 => Level::Pan,
        2 => Level::Release,
        3 => Level::Pitch,
        4 => Level::ModX,
        5 => Level::ModY,
        6 => Level::NotePitch,
        7 => Level::Shift,
        _ => Level::Repeat,
    }
}

/// Sets one level of a note from a tool value (0..1). The mapping is this crate's documented view: velocity
/// and release are 0..1, pan −1..1, pitch ±120 cents around 0.5, Mod X / Y 0..1.
pub fn set_level(n: &mut Note, level: Level, value: f32) {
    let v = value.clamp(0.0, 1.0);
    match level {
        Level::Velocity => n.velocity = v,
        Level::Pan => n.pan = v * 2.0 - 1.0,
        Level::Release => n.release = v,
        Level::Pitch => n.fine_pitch = (v - 0.5) * 240.0,
        Level::ModX => n.mod_x = v,
        Level::ModY => n.mod_y = v,
        Level::NotePitch => n.key = (v * 127.0).round() as i32,
        Level::Shift => {
            // the note stays in its step: FL's 100 % is the step's last tick (never the next step)
            let step = n.start - n.start.rem_euclid(TICKS_PER_STEP);
            n.start = step + ((v as f64 * 0.99 * TICKS_PER_STEP as f64).round() as i64).min(TICKS_PER_STEP - 1);
        }
        Level::Repeat => n.repeat = (v * REPEAT_RATE_COUNT as f32).round() as i32,
    }
}

/// The note's normalised (0..1) value of `level` (the inverse of [`set_level`]).
pub fn level_value(n: &Note, level: Level) -> f32 {
    match level {
        Level::Velocity => n.velocity,
        Level::Pan => (n.pan + 1.0) * 0.5,
        Level::Release => n.release,
        Level::Pitch => (n.fine_pitch + 120.0) / 240.0,
        Level::ModX => n.mod_x,
        Level::ModY => n.mod_y,
        Level::NotePitch => n.key.clamp(0, 127) as f32 / 127.0,
        Level::Shift => ((n.start.rem_euclid(TICKS_PER_STEP) as f64 / (0.99 * TICKS_PER_STEP as f64)) as f32).clamp(0.0, 1.0),
        Level::Repeat => n.repeat.clamp(0, REPEAT_RATE_COUNT) as f32 / REPEAT_RATE_COUNT as f32,
    }
}

/// The normalised value of a fresh note.
pub fn level_default(level: Level) -> f32 {
    level_value(&Note::default(), level)
}

/// Drawn from the centre line (pan, fine pitch).
pub fn level_is_bipolar(level: Level) -> bool {
    matches!(level, Level::Pan | Level::Pitch)
}

/// The level's name (English).
pub fn level_name(level: Level) -> &'static str {
    match level {
        Level::Velocity => "Velocity",
        Level::Pan => "Pan",
        Level::Release => "Release",
        Level::Pitch => "Fine pitch",
        Level::ModX => "Mod X",
        Level::ModY => "Mod Y",
        Level::NotePitch => "Note pitch",
        Level::Shift => "Shift",
        Level::Repeat => "Repeat",
    }
}

pub const LEVEL_COUNT: i32 = 6;
pub const STEP_LEVEL_COUNT: i32 = 9;
pub const GRAPH_LANE_COUNT: i32 = STEP_LEVEL_COUNT;
pub const GRAPH_NOTE: i32 = 6;
pub const GRAPH_SHIFT: i32 = 7;
pub const GRAPH_REPEAT: i32 = 8;
/// The Channel Rack graph editor's lanes in FL's tab order (lane ids are [`Level`] values).
pub const GRAPH_TAB_ORDER: [i32; 9] = [GRAPH_NOTE, 0, 2, 3, 1, 4, 5, GRAPH_SHIFT, GRAPH_REPEAT];

/// The level of graph tab `tab` (clamped to the tabs).
pub fn step_level(tab: i32) -> Level {
    const ORDER: [Level; 9] = [Level::NotePitch, Level::Velocity, Level::Release, Level::Pitch, Level::Pan, Level::ModX, Level::ModY, Level::Shift, Level::Repeat];
    ORDER[tab.clamp(0, STEP_LEVEL_COUNT - 1) as usize]
}

/// FL's tab names: `size` 2 = full ("Release velocity"), 1 = medium ("Release", "Repeats"),
/// 0 = short ("Rel", "Rep").
pub fn step_level_name(tab: i32, size: i32) -> &'static str {
    const FULL: [&str; 9] = ["Note pitch", "Velocity", "Release velocity", "Fine pitch", "Panning", "Mod X", "Mod Y", "Shift", "Repeat"];
    const MEDIUM: [&str; 9] = ["Note pitch", "Velocity", "Release", "Fine pitch", "Pan", "Mod X", "Mod Y", "Shift", "Repeats"];
    const BRIEF: [&str; 9] = ["Note", "Vel", "Rel", "Fine", "Pan", "X", "Y", "Shift", "Rep"];
    let tab = tab.clamp(0, STEP_LEVEL_COUNT - 1) as usize;
    if size >= 2 { FULL[tab] } else if size == 1 { MEDIUM[tab] } else { BRIEF[tab] }
}

/// FL's full tab name for a graph lane; "" when `lane` is no level.
pub fn graph_lane_name(lane: i32) -> &'static str {
    for tab in 0..GRAPH_LANE_COUNT {
        if level_index(step_level(tab)) == lane {
            return step_level_name(tab, 2);
        }
    }
    ""
}

/// FL's note-repeat rates (index 0 = no repeat).
pub const REPEAT_RATE_COUNT: i32 = 14;

/// FL's rate names, as its hint bar shows them; "" outside the table.
pub fn repeat_rate_name(index: i32) -> &'static str {
    const NAMES: [&str; 15] = ["No repeat", "1/4 (Beat)", "1/8 dotted", "1/4 triplet", "1/8", "1/16 dotted", "1/8 triplet", "1/16 (Step)", "1/32 dotted", "1/16 triplet", "1/32 (Half step)", "1/64 dotted", "1/32 triplet", "1/64 (Quarter step)", "1/64 triplet"];
    if (0..=REPEAT_RATE_COUNT).contains(&index) { NAMES[index as usize] } else { "" }
}

/// The time between two strikes, in ticks: 0 for no repeat.
pub fn repeat_interval(index: i32) -> i64 {
    const TICKS_960: [i64; 14] = [960, 720, 640, 480, 360, 320, 240, 180, 160, 120, 90, 80, 60, 40];
    if (1..=REPEAT_RATE_COUNT).contains(&index) { PPQ * TICKS_960[(index - 1) as usize] / 960 } else { 0 }
}

/// FL's hint-bar value of the graph editor's own lanes; "" for the other lanes.
pub fn level_text(level: Level, value: f32) -> String {
    let v = value.clamp(0.0, 1.0);
    match level {
        Level::NotePitch => {
            const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
            let key = (v * 127.0).round() as i32;
            format!("{}{}", NAMES[(key % 12) as usize], key / 12)
        }
        Level::Shift => format!("{v:.2}"),
        Level::Repeat => repeat_rate_name((v * REPEAT_RATE_COUNT as f32).round() as i32).to_string(),
        _ => String::new(), // (the other lanes: the caller's percent)
    }
}

/// The note's normalised value on graph `lane` (the Shift lane reads against `step_ticks`).
pub fn graph_value(n: &Note, lane: i32, step_ticks: i64) -> f32 {
    if lane == GRAPH_SHIFT && step_ticks != TICKS_PER_STEP && step_ticks > 0 {
        return ((n.start.rem_euclid(step_ticks) as f64 / (0.99 * step_ticks as f64)) as f32).clamp(0.0, 1.0);
    }
    level_value(n, level_from_lane(lane))
}

/// Sets the note's normalised value on graph `lane` (the Shift lane moves the note in its step).
pub fn set_graph_value(n: &mut Note, lane: i32, value: f32, step_ticks: i64) {
    if lane == GRAPH_SHIFT && step_ticks != TICKS_PER_STEP && step_ticks > 0 {
        let base = n.start - n.start.rem_euclid(step_ticks);
        n.start = base + (value.clamp(0.0, 1.0) as f64 * 0.99 * step_ticks as f64).round() as i64;
        return;
    }
    set_level(n, level_from_lane(lane), value);
}

/// The normalised value of a fresh note on graph `lane`.
pub fn graph_default(lane: i32) -> f32 {
    level_default(level_from_lane(lane))
}

/// Drawn from the centre line (pan, fine pitch).
pub fn graph_is_bipolar(lane: i32) -> bool {
    level_is_bipolar(level_from_lane(lane))
}

fn level_span(pattern: &Pattern, targets: &[i32]) -> (i64, i64) {
    let (mut first, mut last) = (i64::MAX, i64::MIN);
    for &i in targets {
        let s = pattern.notes[i as usize].start;
        first = first.min(s);
        last = last.max(s);
    }
    (first, last)
}

fn level_t(first: i64, last: i64, start: i64) -> f32 {
    if last > first { (start - first) as f32 / (last - first) as f32 } else { 0.0 }
}

/// Each value becomes `centre + (value − centre) · scale + offset`, where `scale` ramps from
/// `scale_start` (first note) to `scale_end` (last note) through time: a fade in or out. The centre
/// is the level's centre line (0.5 for pan / fine pitch, else 0). The tension form is
/// [`scale_levels_with_tension`].
pub fn scale_levels(pattern: &mut Pattern, indices: &[i32], level: Level, scale_start: f32, scale_end: f32, offset: f32) {
    let targets = valid_sorted(pattern, indices);
    if targets.is_empty() {
        return;
    }
    let centre = if level_is_bipolar(level) { 0.5 } else { 0.0 };
    let (first, last) = level_span(pattern, &targets);
    let notes = pattern.notes.edit();
    for &i in &targets {
        let n = &mut notes[i as usize];
        let t = level_t(first, last, n.start);
        let scale = scale_start + (scale_end - scale_start) * t;
        let v = centre + (level_value(n, level) - centre) * scale + offset;
        set_level(n, level, v);
    }
}

/// FL's level scaling law on a normalised value x (0…1): centre 0…1, multiply, offset, tension
/// −1…1 (with tension 0 this is `(x − center) · multiply + center + offset`).
pub fn fl_level_scale(x: f64, center: f64, multiply: f64, offset: f64, tension: f64) -> f64 {
    let center = center.clamp(0.0, 1.0);
    let reach = center.max(1.0 - center);
    let delta = (x - center) as f32; // FL takes the side from the single-precision difference
    let side = if delta > 0.0 { 1.0 } else if delta < 0.0 { -1.0 } else { 0.0 };
    let mut f = (x - center).abs() / reach;
    // the bend: single-precision parameters, as FL keeps them
    let amount = tension.clamp(-1.0, 1.0).abs();
    let p = ((amount * 1001.0f64.ln()).exp() - 1.0) as f32;
    if p != 0.0 {
        let inverse = (1.0 / p as f64) as f32 as f64;
        let log = ((p as f64 + 1.0).ln()) as f32 as f64;
        f = if tension > 0.0 { 1.0 - (((1.0 - f) * log).exp() - 1.0) * inverse } else { ((f * log).exp() - 1.0) * inverse };
    }
    (side * f * (multiply * reach) + (offset + center)).clamp(0.0, 1.0)
}

/// The same tool with FL's Center and Tension; the multiplier still ramps from `scale_start` to
/// `scale_end` through time (LYNX's own extra: FL has one Multiply for all notes).
pub fn scale_levels_with_tension(pattern: &mut Pattern, indices: &[i32], level: Level, scale_start: f32, scale_end: f32, offset: f32, center: f32, tension: f32) {
    let targets = valid_sorted(pattern, indices);
    if targets.is_empty() {
        return;
    }
    let (first, last) = level_span(pattern, &targets);
    let notes = pattern.notes.edit();
    for &i in &targets {
        let n = &mut notes[i as usize];
        let t = level_t(first, last, n.start);
        let scale = scale_start + (scale_end - scale_start) * t;
        let v = fl_level_scale(level_value(n, level) as f64, center as f64, scale as f64, offset as f64, tension as f64) as f32;
        set_level(n, level, v);
    }
}

/// Sets `level` of each note to the LFO value at its start, over the span of the notes.
pub fn lfo(pattern: &mut Pattern, indices: &[i32], level: Level, options: &LfoOptions) {
    let valid = valid_sorted(pattern, indices);
    if valid.is_empty() {
        return;
    }
    let mut from = pattern.notes.get(valid[0] as usize).map(|n| n.start).unwrap_or(0);
    let mut to = from + 1;
    for &i in &valid {
        if let Some(n) = pattern.notes.get(i as usize) {
            from = from.min(n.start);
            to = to.max(n.start + n.length.max(1));
        }
    }
    let curve = lfo_curve(options, to - from);
    let notes = pattern.notes.edit();
    for &i in &valid {
        let n = &mut notes[i as usize];
        let t = (n.start - from).clamp(0, curve.len() as i64 - 1);
        set_level(n, level, curve[t as usize]);
    }
}

/// A bar in ticks.
pub fn bar_ticks(meter: Meter) -> i64 {
    meter.bar()
}

/// FL's minimum note length (1/24 beat).
pub const MINIMUM_LENGTH: i64 = PPQ / 24;

// ------------------------------------------------------------------------------------------------- chopper
#[derive(Clone, Copy, Debug)]
pub struct ChopOptions {
    /// FL wheel 1..7: x1/8, 1/4, 1/2, 1, 2, 3, 4.
    pub time_mul: i32,
    /// The pattern stays on the song's grid (else it restarts at each note).
    pub absolute: bool,
    /// The pieces of a chopped note that has no group get one new group.
    pub group_notes: bool,
    pub levels: LevelStrengths,
}

impl Default for ChopOptions {
    fn default() -> Self {
        Self { time_mul: 4, absolute: true, group_notes: false, levels: LevelStrengths::default() }
    }
}

pub fn chop_time_multiplier(wheel: i32) -> f32 {
    const TABLE: [f32; 7] = [0.125, 0.25, 0.5, 1.0, 2.0, 3.0, 4.0];
    TABLE[(wheel.clamp(1, 7) - 1) as usize]
}

/// Replaces each note by the pattern repeated over its length.
pub fn chop(pattern: &mut Pattern, indices: &[i32], source: &Score, options: &ChopOptions) {
    let mul = chop_time_multiplier(options.time_mul);
    let mut period = round_even((source.length() as f32 * mul) as f64).max(1);
    let mut pat: Vec<ScoreNote> = Vec::new();
    for n in &source.notes {
        let mut n = n.clone();
        n.start = round_even((n.start as f32 * mul) as f64);
        n.length = round_even((n.length as f32 * mul) as f64).max(1);
        if n.colour == 12 {
            period = n.length;
            continue;
        }
        pat.push(n);
    }
    pat.sort_by(|a, b| a.start.cmp(&b.start));
    if pat.is_empty() {
        return;
    }
    let mut next_group = 1;
    for n in pattern.notes.iter() {
        next_group = next_group.max(n.group + 1);
    }
    rewrite(pattern, indices, |notes| {
        let mut out = Vec::new();
        for n in notes.iter() {
            if n.length <= 0 {
                out.push(n.clone());
                continue;
            }
            let mut offset = if options.absolute { -floor_mod(n.start, period) } else { 0 };
            let mut group = n.group;
            if group == 0 && options.group_notes {
                group = next_group;
                next_group += 1;
            }
            let end = n.start + n.length;
            let mut first_round = true;
            let mut k = 0usize;
            loop {
                let p = &pat[k];
                let mut pos = n.start + offset + p.start;
                if pos >= end {
                    break;
                }
                let mut length = p.length.min(end - pos);
                if p.colour == 4 {
                    length = if first_round { end - pos } else { 0 };
                }
                if pos < n.start {
                    length -= n.start - pos;
                    pos = n.start;
                }
                if length > 0 {
                    let mut piece = n.clone();
                    piece.start = pos;
                    piece.length = length;
                    piece.key = (n.key + p.key - 60).clamp(0, 127);
                    piece.slide = p.slide;
                    piece.group = group;
                    blend_levels(&mut piece, p, &options.levels);
                    out.push(piece);
                }
                k += 1;
                if k == pat.len() {
                    k = 0;
                    offset += period;
                    first_round = false;
                }
            }
        }
        *notes = out;
    });
}

// ------------------------------------------------------------------------------------------------- claw machine
#[derive(Clone, Copy, Debug)]
pub struct ClawOptions {
    /// 0..4: 1, 2, 4, 8, 16 beats.
    pub period: i32,
    /// 0..9: 1/4, 2/4, 3/4, 4/4, 1/3, 2/3, 3/3, 1/2, 2/2, none.
    pub trash: i32,
    pub time_distortion: i32,
    pub stretch: bool,
    pub remove_short: bool,
}

impl Default for ClawOptions {
    fn default() -> Self {
        Self { period: 0, trash: 3, time_distortion: 0, stretch: true, remove_short: true }
    }
}

pub fn claw_trash_names() -> &'static [&'static str] {
    &["1/4", "2/4", "3/4", "4/4", "1/3", "2/3", "3/3", "1/2", "2/2", "(none)"]
}

/// Removes a slice of every period and bends time inside the period.
pub fn claw(pattern: &mut Pattern, indices: &[i32], options: &ClawOptions) {
    let period = BEAT_TICKS << options.period.clamp(0, 4);
    let trash = options.trash.clamp(0, 9);
    let slices: i32 = if trash < 4 { 4 } else if trash < 7 { 3 } else if trash < 9 { 2 } else { -1 };
    const ROTATION: [i32; 10] = [3, 2, 1, 0, 2, 1, 0, 1, 0, 0];
    let slice = if slices > 0 { period / slices as i64 } else { period };
    let shift = if slices > 0 { ROTATION[trash as usize] as i64 * slice } else { 0 };
    let keep = period - slice;
    let scale = if slices > 0 && options.stretch { slices as f64 / (slices - 1) as f64 } else { 1.0 };

    let d = options.time_distortion.clamp(-1024, 1024) as f32 / 1024.0;
    let c = ((101.0f64.powf(d.abs() as f64) - 1.0) * if d < 0.0 { -1.0 } else if d > 0.0 { 1.0 } else { 0.0 } * 0.5) as f32;
    let inv = if c != 0.0 { (1.0 / c.abs() as f64) as f32 } else { 0.0 };
    let logc = if c != 0.0 { (c.abs() as f64 + 1.0).ln() as f32 } else { 0.0 };
    let warp = |x: i64| -> i64 {
        let t = x as f64 * scale;
        let base = (t / period as f64).floor() as i64 * period;
        let mut f = (t - base as f64) / period as f64;
        if c > 0.0 {
            f = 1.0 - (((1.0 - f) * logc as f64).exp() - 1.0) * inv as f64;
        } else if c < 0.0 {
            f = ((f * logc as f64).exp() - 1.0) * inv as f64;
        }
        round_even(base as f64 + f * period as f64)
    };

    rewrite(pattern, indices, |notes| {
        let mut out = Vec::new();
        for n in notes.iter_mut() {
            let original_length = n.length;
            if slices > 0 {
                n.start += shift;
                if n.start % period > keep {
                    let skip = period - n.start % period;
                    n.start += skip;
                    n.length -= skip;
                }
                let end_in_period = (n.start + n.length) % period;
                if end_in_period > keep {
                    n.length -= end_in_period - keep;
                }
                let start = n.start;
                n.start -= (start / period) * slice;
                n.length -= ((n.length + start % period) / period) * slice;
                n.start -= shift;
            }
            if n.start < 0 {
                n.length += n.start;
                n.start = 0;
            }
            if original_length < 1 {
                n.start = warp(n.start);
                if n.length >= 0 {
                    out.push(n.clone());
                }
                continue;
            }
            let end = warp(n.start + n.length);
            n.start = warp(n.start);
            n.length = end - n.start;
            if n.length < 1 || (options.remove_short && n.length < MINIMUM_LENGTH) {
                continue;
            }
            n.length = n.length.max(MINIMUM_LENGTH);
            out.push(n.clone());
        }
        *notes = out;
    });
}

// ------------------------------------------------------------------------------------------------- articulator
#[derive(Clone, Copy, Debug)]
pub struct ArticulateOptions {
    /// 10..100 %.
    pub multiply: i32,
    /// 0..100 %.
    pub variation: i32,
    /// 0..240, in 1/960 beat.
    pub gap: i32,
    /// Scale the notes' own lengths instead of the room to the next note.
    pub use_lengths: bool,
    /// Cut held notes where a later note starts.
    pub chop_chords: bool,
    pub seed: u32,
}

impl Default for ArticulateOptions {
    fn default() -> Self {
        Self { multiply: 100, variation: 0, gap: 0, use_lengths: false, chop_chords: false, seed: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArticulatePreset {
    Legato,
    Portato,
    Staccato,
    SmallGaps,
    ChopChordsOnly,
}

pub fn articulate_preset(preset: ArticulatePreset) -> ArticulateOptions {
    let mut o = ArticulateOptions::default();
    match preset {
        ArticulatePreset::Legato => o.multiply = 100,
        ArticulatePreset::Portato => o.multiply = 75,
        ArticulatePreset::Staccato => o.multiply = 20,
        ArticulatePreset::SmallGaps => {
            o.multiply = 100;
            o.gap = 20;
            o.use_lengths = true;
        }
        ArticulatePreset::ChopChordsOnly => {
            o.multiply = 100;
            o.chop_chords = true;
            o.use_lengths = true;
        }
    }
    o
}

/// std::mt19937, so a seeded articulator matches the C++ exactly.
struct Mt19937 {
    state: [u32; 624],
    index: usize,
}

impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            state[i] = 1812433253u32.wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30)).wrapping_add(i as u32);
        }
        Self { state, index: 624 }
    }

    fn twist(&mut self) {
        for i in 0..624 {
            let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7fff_ffff);
            let mut next = self.state[(i + 397) % 624] ^ (y >> 1);
            if y & 1 != 0 {
                next ^= 0x9908_b0df;
            }
            self.state[i] = next;
        }
        self.index = 0;
    }

    fn next_u32(&mut self) -> u32 {
        if self.index >= 624 {
            self.twist();
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }
}

/// Shortens the notes (or puts gaps between them), with FL's chord chopping and variation.
pub fn articulate(pattern: &mut Pattern, indices: &[i32], options: &ArticulateOptions, meter: Meter) {
    let bar = bar_ticks(meter).max(1);
    let multiply = options.multiply.clamp(10, 100) as f32 * 0.01;
    let variation = options.variation.clamp(0, 100) as f32 * 0.01;
    let gap = round_even(options.gap.clamp(0, 240) as f64 * PPQ as f64 / 960.0);
    let mut random = Mt19937::new(options.seed);

    rewrite(pattern, indices, |notes| {
        if options.chop_chords {
            let mut sorted = notes.clone();
            let mut last = -1i64;
            let mut i = 0usize;
            while i < sorted.len() {
                let s = sorted[i].start;
                if s <= last {
                    i += 1;
                    continue;
                }
                last = s;
                let count = sorted.len();
                for j in 0..count {
                    if sorted[j].start >= s {
                        break;
                    }
                    if sorted[j].start + sorted[j].length > s {
                        let held_start = sorted[j].start;
                        let held_length = sorted[j].length;
                        let mut rest = sorted[j].clone();
                        rest.start = s;
                        rest.length = held_start + held_length - s;
                        sorted[j].length = s - held_start;
                        sorted.push(rest);
                    }
                }
                sorted[i..].sort_by(|a, b| a.start.cmp(&b.start));
                i += 1;
            }
            *notes = sorted;
        }

        let count = notes.len();
        let mut lengths = vec![0i64; count];
        for i in 0..count {
            let n = &notes[i];
            let mut room = 0i64;
            let mut found = false;
            for j in i + 1..count {
                if notes[j].start >= n.start + MINIMUM_LENGTH {
                    room = notes[j].start - n.start;
                    found = true;
                    break;
                }
            }
            if !found {
                let end = n.start + n.length;
                let nearest_bar = round_even(end as f64 / bar as f64) * bar;
                room = if end == nearest_bar { n.length } else { floor_div(end + bar - 1, bar) * bar - n.start };
            }
            let base = if options.use_lengths { n.length } else { room };
            let mut length = ((base as f32) * multiply).min((room - gap) as f32);
            if variation != 0.0 {
                length -= random.next_u32() as f64 as f32 * 2.328_306_4e-10 * (length * variation);
            }
            lengths[i] = round_even(length as f64).max(MINIMUM_LENGTH);
        }
        for i in 0..count {
            notes[i].length = lengths[i];
        }
        if !options.use_lengths && count > 1 {
            let last = lengths[count - 1];
            for i in 0..count - 1 {
                if notes[i].start == notes[count - 1].start {
                    notes[i].length = last;
                }
            }
        }
    });
}

// ------------------------------------------------------------------------------------------------- chords
const MAJOR_STEPS: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
const MINOR_STEPS: [i32; 7] = [0, 2, 3, 5, 7, 8, 10];

fn pitch_class(v: i32) -> i32 {
    ((v % 12) + 12) % 12
}

fn starts_with(s: &str, pos: usize, what: &str) -> bool {
    s.get(pos..).map(|rest| rest.starts_with(what)).unwrap_or(false)
}

/// A chord: the root's pitch class, its intervals above the root (0 first) and an optional different bass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    pub root: i32,
    pub intervals: Vec<i32>,
    /// Pitch class of a different bass note (a slash chord), −1 = none.
    pub bass: i32,
}

impl Default for Chord {
    fn default() -> Self {
        Self { root: 0, intervals: Vec::new(), bass: -1 }
    }
}

/// "I".."VII" (either case) at the start of `s`: the degree 0..6 and the characters used.
fn read_numeral(s: &str, pos: &mut usize, degree: &mut i32, upper: &mut bool) -> bool {
    const NAMES: [&str; 7] = ["VII", "III", "VI", "IV", "II", "V", "I"];
    const DEGREES: [i32; 7] = [6, 2, 5, 3, 1, 4, 0];
    let bytes = s.as_bytes();
    for i in 0..7 {
        let n = NAMES[i].as_bytes();
        if *pos + n.len() > bytes.len() {
            continue;
        }
        let (mut all_upper, mut all_lower, mut matched) = (true, true, true);
        for (k, &want) in n.iter().enumerate() {
            let c = bytes[*pos + k];
            if c.to_ascii_uppercase() != want {
                matched = false;
                break;
            }
            all_upper = all_upper && c.is_ascii_uppercase();
            all_lower = all_lower && c.is_ascii_lowercase();
        }
        if matched && (all_upper || all_lower) {
            *degree = DEGREES[i];
            *upper = all_upper;
            *pos += n.len();
            return true;
        }
    }
    false
}

/// Accidentals: `b`, `#`, and the UTF-8 flat / sharp signs.
fn read_accidentals(s: &str, pos: &mut usize) -> i32 {
    let mut shift = 0;
    loop {
        if starts_with(s, *pos, "\u{266d}") {
            shift -= 1;
            *pos += 3;
        } else if starts_with(s, *pos, "\u{266f}") {
            shift += 1;
            *pos += 3;
        } else if s.get(*pos..).map(|r| r.starts_with('b')).unwrap_or(false)
            && s.get(*pos + 1..).and_then(|r| r.chars().next()).map(|c| "IViv".contains(c)).unwrap_or(false)
        {
            shift -= 1;
            *pos += 1;
        } else if s.get(*pos..).map(|r| r.starts_with('#')).unwrap_or(false) {
            shift += 1;
            *pos += 1;
        } else {
            break;
        }
    }
    shift
}

fn parse_chord_symbol(s: &str, tonic: i32, _minor: bool) -> Option<Chord> {
    let mut pos = 0usize;
    while s.as_bytes().get(pos) == Some(&b' ') {
        pos += 1;
    }
    let shift = read_accidentals(s, &mut pos);
    let mut degree = 0;
    let mut upper = true;
    if !read_numeral(s, &mut pos, &mut degree, &mut upper) {
        return None;
    }
    let mut chord = Chord { root: pitch_class(tonic + MAJOR_STEPS[degree as usize] + shift), intervals: Vec::new(), bass: -1 };
    let mut third = vec![0, if upper { 4 } else { 3 }, 7];
    let (mut seventh, mut major_seventh, mut dim, mut half_dim) = (false, false, false, false);
    let mut extra: Vec<i32> = Vec::new();
    let mut sus = 0;
    let mut added = false;
    let bytes = s.as_bytes();

    while pos < bytes.len() {
        while bytes.get(pos) == Some(&b' ') {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        if bytes[pos] == b'/' {
            pos += 1;
            let mut p = pos;
            let bass_shift = read_accidentals(s, &mut p);
            let mut bass_degree = 0;
            let mut bass_upper = true;
            if !read_numeral(s, &mut p, &mut bass_degree, &mut bass_upper) {
                return None;
            }
            chord.bass = pitch_class(tonic + MAJOR_STEPS[bass_degree as usize] + bass_shift);
            pos = p;
            continue;
        }
        if starts_with(s, pos, "\u{2206}") {
            major_seventh = true;
            pos += 3;
            continue;
        }
        if starts_with(s, pos, "\u{b0}") {
            dim = true;
            pos += 2;
            continue;
        }
        if starts_with(s, pos, "maj7") {
            major_seventh = true;
            pos += 4;
            continue;
        }
        if starts_with(s, pos, "sus2") {
            sus = 2;
            pos += 4;
            continue;
        }
        if starts_with(s, pos, "sus4") {
            sus = 4;
            pos += 4;
            continue;
        }
        if starts_with(s, pos, "add") {
            added = true;
            pos += 3;
            continue;
        }
        if starts_with(s, pos, "dim") {
            dim = true;
            pos += 3;
            continue;
        }
        if starts_with(s, pos, "\u{266d}5") {
            half_dim = true;
            pos += 4;
            continue;
        }
        if starts_with(s, pos, "b5") {
            half_dim = true;
            pos += 2;
            continue;
        }
        // Extensions: "add9" adds only the ninth; a plain 9, 11 or 13 also implies the seventh.
        let mut extension = 0;
        if starts_with(s, pos, "13") {
            extension = 21;
            pos += 2;
        } else if starts_with(s, pos, "11") {
            extension = 17;
            pos += 2;
        } else if bytes[pos] == b'9' {
            extension = 14;
            pos += 1;
        } else if bytes[pos] == b'7' {
            seventh = true;
            pos += 1;
            continue;
        } else if bytes[pos] == b'6' {
            extension = 9;
            pos += 1;
        } else if bytes[pos] == b'4' {
            extension = 5;
            pos += 1;
        } else if bytes[pos] == b'2' {
            extension = 2;
            pos += 1;
        }
        if extension != 0 {
            if !added && extension >= 14 {
                seventh = true;
            }
            extra.push(extension);
            added = false;
            continue;
        }
        return None;
    }

    if dim {
        third = vec![0, 3, 6];
    }
    if half_dim {
        third[2] = 6;
    }
    if sus == 2 {
        third[1] = 2;
    } else if sus == 4 {
        third[1] = 5;
    }
    chord.intervals = third;
    if major_seventh {
        chord.intervals.push(11);
    } else if seventh {
        chord.intervals.push(if dim && !half_dim { 9 } else { 10 });
    }
    chord.intervals.extend(extra);
    chord.intervals.sort_unstable();
    chord.intervals.dedup();
    Some(chord)
}

/// Parses "I-V-vi-IV", "ii7 V7 I∆", "IV/♭VII", "Isus2 add9"... in the key of `tonic` and `minor`.
pub fn parse_progression(text: &str, tonic: i32, minor: bool) -> Option<Vec<Chord>> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut part = String::new();
    let flush = |part: &mut String, out: &mut Vec<Chord>| -> bool {
        let trimmed = part.trim_matches(' ').to_string();
        part.clear();
        if trimmed.is_empty() {
            return true;
        }
        match parse_chord_symbol(&trimmed, tonic, minor) {
            Some(chord) => {
                out.push(chord);
                true
            }
            None => false,
        }
    };
    let char_len = |b: u8| -> usize {
        if b < 0x80 {
            1
        } else if b >> 5 == 0b110 {
            2
        } else if b >> 4 == 0b1110 {
            3
        } else {
            4
        }
    };
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b':' {
            break;
        }
        if c == b'-' || c == b',' {
            if !flush(&mut part, &mut out) {
                return None;
            }
            i += 1;
            continue;
        }
        if c == b' ' {
            let mut p = i + 1;
            while p < bytes.len() && bytes[p] == b' ' {
                p += 1;
            }
            let mut q = p;
            read_accidentals(text, &mut q);
            let mut r = q;
            let mut d = 0;
            let mut up = false;
            if p < bytes.len() && bytes[p] != b'/' && read_numeral(text, &mut r, &mut d, &mut up) && !part.is_empty() {
                if !flush(&mut part, &mut out) {
                    return None;
                }
                i += 1;
                continue;
            }
        }
        let n = char_len(c);
        part.push_str(&text[i..i + n]);
        i += n;
    }
    if !flush(&mut part, &mut out) || out.is_empty() {
        return None;
    }
    Some(out)
}

pub fn chord_name(chord: &Chord) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let mut s = NAMES[pitch_class(chord.root) as usize].to_string();
    let has = |i: i32| chord.intervals.contains(&i);
    if has(3) && has(6) && !has(7) {
        s += if has(10) {
            "m7b5"
        } else if has(9) {
            "dim7"
        } else {
            "dim"
        };
    } else {
        if has(3) {
            s += "m";
        }
        if has(11) {
            s += "maj7";
        } else if has(10) {
            s += "7";
        }
        if has(2) && !has(3) && !has(4) {
            s += "sus2";
        }
        if has(5) && !has(3) && !has(4) {
            s += "sus4";
        }
        if has(14) {
            s += if has(10) || has(11) { "(9)" } else { "add9" };
        }
    }
    if chord.bass >= 0 && chord.bass != chord.root {
        s += "/";
        s += NAMES[pitch_class(chord.bass) as usize];
    }
    s
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedChord {
    pub root: i32,
    pub bass: i32,
    pub name: String,
}

/// Names the chord of a set of MIDI keys (up to 10 are read) from exact interval templates.
pub fn detect_chord(keys: Vec<i32>, prefer_flats: bool) -> Option<DetectedChord> {
    let mut keys: Vec<i32> = keys.into_iter().filter(|k| (0..=127).contains(k)).collect();
    keys.sort_unstable();
    keys.dedup();
    keys.truncate(10);
    let mut set = 0u32;
    for k in &keys {
        set |= 1u32 << (k % 12);
    }
    if set.count_ones() < 2 {
        return None;
    }
    const TEMPLATES: [(&[i32], &str); 33] = [
        (&[0, 4, 7], ""),
        (&[0, 3, 7], "m"),
        (&[0, 3, 6], "dim"),
        (&[0, 4, 8], "aug"),
        (&[0, 2, 7], "sus2"),
        (&[0, 5, 7], "sus4"),
        (&[0, 4, 7, 10], "7"),
        (&[0, 4, 7, 11], "maj7"),
        (&[0, 3, 7, 10], "m7"),
        (&[0, 3, 6, 10], "m7b5"),
        (&[0, 3, 6, 9], "dim7"),
        (&[0, 3, 7, 11], "m(maj7)"),
        (&[0, 4, 7, 9], "6"),
        (&[0, 3, 7, 9], "m6"),
        (&[0, 5, 7, 10], "7sus4"),
        (&[0, 2, 4, 7], "add9"),
        (&[0, 2, 3, 7], "madd9"),
        (&[0, 4, 8, 10], "7#5"),
        (&[0, 4, 6, 10], "7b5"),
        (&[0, 4, 8, 11], "maj7#5"),
        (&[0, 2, 4, 7, 10], "9"),
        (&[0, 2, 4, 7, 11], "maj9"),
        (&[0, 2, 3, 7, 10], "m9"),
        (&[0, 1, 4, 7, 10], "7b9"),
        (&[0, 3, 4, 7, 10], "7#9"),
        (&[0, 2, 4, 7, 9], "6/9"),
        (&[0, 2, 5, 7, 10], "9sus4"),
        (&[0, 2, 3, 5, 7, 10], "m11"),
        (&[0, 4, 7, 9, 10], "13"),
        (&[0, 4, 10], "7"),
        (&[0, 4, 11], "maj7"),
        (&[0, 3, 10], "m7"),
        (&[0, 7], "5"),
    ];
    const SHARPS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    const FLATS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];
    let names = if prefer_flats { FLATS } else { SHARPS };
    let bass = keys[0] % 12;
    let mask = |t: &(&[i32], &str), root: i32| -> u32 {
        let mut m = 0u32;
        for i in t.0 {
            m |= 1u32 << ((root + i).rem_euclid(12));
        }
        m
    };
    for t in &TEMPLATES {
        if mask(t, bass) == set {
            return Some(DetectedChord { root: bass, bass, name: format!("{}{}", names[bass as usize], t.1) });
        }
    }
    for t in &TEMPLATES {
        for root in 0..12i32 {
            if root != bass && (set >> root) & 1 != 0 && mask(t, root) == set {
                return Some(DetectedChord {
                    root,
                    bass,
                    name: format!("{}{}/{}", names[root as usize], t.1, names[bass as usize]),
                });
            }
        }
    }
    None
}

pub fn to_numerals(chords: &[Chord], tonic: i32) -> String {
    const UPPER: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
    const DEGREE_OF: [usize; 12] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];
    const FLAT_OF: [bool; 12] = [false, true, false, true, false, false, true, false, true, false, true, false];
    let mut out = String::new();
    for c in chords {
        if !out.is_empty() {
            out.push('-');
        }
        let has = |i: i32| c.intervals.contains(&i);
        let rel = pitch_class(c.root - tonic);
        let mut n = UPPER[DEGREE_OF[rel as usize]].to_string();
        if FLAT_OF[rel as usize] {
            n = format!("b{n}");
        }
        let minor_third = has(3) && !has(4);
        if minor_third {
            n = n.chars().map(|ch| if ch == 'b' { ch } else { ch.to_ascii_lowercase() }).collect();
        }
        if has(3) && has(6) && !has(7) {
            n += if has(10) { "7b5" } else { "dim" };
        } else {
            if has(2) && !has(3) && !has(4) {
                n += "sus2";
            }
            if has(5) && !has(3) && !has(4) {
                n += "sus4";
            }
            if has(11) {
                n += "maj7";
            } else if has(10) {
                n += "7";
            }
        }
        if has(14) {
            n += "add9";
        }
        if c.bass >= 0 && c.bass != c.root {
            let b = pitch_class(c.bass - tonic);
            n += "/";
            if FLAT_OF[b as usize] {
                n += "b";
            }
            n += UPPER[DEGREE_OF[b as usize]];
        }
        out += &n;
    }
    out
}

// ------------------------------------------------------------------------------------------------- progression extras
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressionPreset {
    pub name: String,
    pub numerals: String,
    pub minor: bool,
}

/// FL's Chords/presets.cpt text: a line starting with '-' switches to minor, each other line is
/// "name: numerals".
pub fn parse_progression_presets(text: &str) -> Vec<ProgressionPreset> {
    let mut out = Vec::new();
    let mut minor = false;
    for raw in text.split('\n') {
        let line = raw.trim_end_matches(['\r', ' ']);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('-') {
            minor = line.contains("inor");
            continue;
        }
        let numerals = line.split(':').next().unwrap_or("").to_string();
        let preset = ProgressionPreset { name: line.to_string(), numerals: numerals.clone(), minor };
        if parse_progression(&numerals, 0, minor).is_some() {
            out.push(preset);
        }
    }
    out
}

/// Common, well-known diatonic progressions.
pub fn built_in_progressions() -> &'static [ProgressionPreset] {
    use std::sync::OnceLock;
    static LIST: OnceLock<Vec<ProgressionPreset>> = OnceLock::new();
    LIST.get_or_init(|| {
        let make = |name: &str, minor: bool| ProgressionPreset { name: name.into(), numerals: name.into(), minor };
        vec![
            make("I-V-vi-IV", false),
            make("I-vi-IV-V", false),
            make("vi-IV-I-V", false),
            make("I-IV-V-IV", false),
            make("ii7-V7-Imaj7", false),
            make("I-IV-vi-V", false),
            make("i-VI-III-VII", true),
            make("i-iv-v-i", true),
            make("i-VII-VI-VII", true),
            make("i-iv-VII-III", true),
        ]
    })
}

fn uniform(random: &mut Mt19937) -> f32 {
    // libstdc++'s uniform_real_distribution<float> over mt19937: one draw / 2^32.
    random.next_u32() as f32 / 4_294_967_296.0
}

/// Generates `count` chords in the key: common diatonic moves, more unusual as `adventure` (0..1) grows.
pub fn generate_progression(tonic: i32, minor: bool, count: i32, adventure: f32, seed: u32) -> Vec<Chord> {
    const MOVES: [[f32; 7]; 7] = [
        [0.2, 0.6, 0.4, 1.0, 1.0, 0.9, 0.1],
        [0.3, 0.1, 0.2, 0.4, 1.0, 0.3, 0.3],
        [0.3, 0.2, 0.1, 0.7, 0.3, 1.0, 0.1],
        [0.9, 0.5, 0.2, 0.1, 1.0, 0.4, 0.2],
        [1.0, 0.2, 0.3, 0.5, 0.1, 0.8, 0.1],
        [0.4, 0.7, 0.4, 1.0, 0.7, 0.1, 0.1],
        [1.0, 0.1, 0.5, 0.1, 0.2, 0.3, 0.0],
    ];
    const MAJOR_UPPER: [bool; 7] = [true, false, false, true, true, false, false];
    const MINOR_UPPER: [bool; 7] = [false, false, true, false, false, true, true];
    let count = count.clamp(1, 64);
    let adventure = adventure.clamp(0.0, 1.0);
    let mut random = Mt19937::new(seed);
    let steps: &[i32; 7] = if minor { &MINOR_STEPS } else { &MAJOR_STEPS };
    let mut out = Vec::with_capacity(count as usize);
    let mut degree = 0usize;
    for i in 0..count {
        if i > 0 {
            let mut weights = [0f32; 7];
            let mut total = 0.0f32;
            for d in 0..7 {
                weights[d] = MOVES[degree][d] * (1.0 - adventure) + adventure * 0.5;
                if i == count - 1 && count > 2 {
                    weights[d] *= if d == 4 || d == 3 { 2.0 } else { 1.0 };
                }
                total += weights[d];
            }
            let mut pick = uniform(&mut random) * total;
            let mut next = 0usize;
            while next < 6 {
                pick -= weights[next];
                if pick <= 0.0 {
                    break;
                }
                next += 1;
            }
            degree = next;
        }
        let mut c = Chord {
            root: pitch_class(tonic + steps[degree]),
            intervals: Vec::new(),
            bass: -1,
        };
        let upper = if minor { MINOR_UPPER[degree] } else { MAJOR_UPPER[degree] };
        let diminished = (!minor && degree == 6) || (minor && degree == 1);
        c.intervals = if diminished { vec![0, 3, 6] } else { vec![0, if upper { 4 } else { 3 }, 7] };
        if minor && degree == 4 && uniform(&mut random) < 0.5 * (1.0 - adventure) {
            c.intervals = vec![0, 4, 7]; // the harmonic minor's major V
        }
        if uniform(&mut random) < adventure * 0.6 {
            let seventh = pitch_class(steps[(degree + 6) % 7] - steps[degree]);
            c.intervals.push(if seventh == 0 { 11 } else { seventh });
        }
        if uniform(&mut random) < adventure * 0.25 {
            c.intervals.push(14);
        }
        out.push(c);
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RhythmPreset {
    pub name: String,
    /// e.g. ">---" × 4.
    pub cells: String,
}

/// FL's rhythm_presets.cpt (CSV): name, something, then the cells. Lines whose third field is "r" are
/// FL's random generator and are skipped.
pub fn parse_rhythm_presets(text: &str) -> Vec<RhythmPreset> {
    let mut out = Vec::new();
    for raw in text.split('\n') {
        let line = raw.trim_end_matches(['\r', ' ']);
        let fields: Vec<&str> = line.split(',').collect();
        if fields.len() < 3 || fields[2] == "r" {
            continue;
        }
        let mut r = RhythmPreset { name: fields[0].to_string(), cells: String::new() };
        for f in &fields[2..] {
            if f.chars().count() == 1 {
                r.cells.push_str(f);
            }
        }
        if !r.cells.is_empty() {
            out.push(r);
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct ChordWriteOptions {
    /// One bar in 4/4.
    pub chord_length: i64,
    /// Octave of the chord roots (C4 = 60).
    pub octave: i32,
    /// Add the root (or the slash bass) an octave below.
    pub bass_note: bool,
    /// Inversions that keep the chords close to the first one.
    pub voice_lead: bool,
    /// FL rhythm cells for 4 × chord length: '>' hit, '-' hold, anything else rest; empty = held.
    pub rhythm: String,
    pub velocity: f32,
}

impl Default for ChordWriteOptions {
    fn default() -> Self {
        Self { chord_length: 4 * PPQ, octave: 4, bass_note: true, voice_lead: true, rhythm: String::new(), velocity: 100.0 / 128.0 }
    }
}

/// Writes the chords as notes of `channel` from `start`; returns the indices of the new notes.
pub fn write_progression(pattern: &mut Pattern, channel: i32, start: i64, chords: &[Chord], options: &ChordWriteOptions) -> Vec<i32> {
    let mut added: Vec<Note> = Vec::new();
    let length = TICKS_PER_STEP.max(options.chord_length);
    let base_c = 12 * (options.octave.clamp(1, 8) + 1);
    let mut previous: Vec<i32> = Vec::new();
    for (i, c) in chords.iter().enumerate() {
        let mut keys: Vec<i32> = c.intervals.iter().map(|iv| base_c + c.root + iv).collect();
        if options.voice_lead && !previous.is_empty() && keys.len() >= 3 {
            let centre = |k: &[i32]| -> f64 { k.iter().map(|v| *v as f64).sum::<f64>() / k.len() as f64 };
            let target = centre(&previous);
            let mut best = keys.clone();
            let count = keys.len() as i32;
            for shift in -count..=count {
                let mut candidate = keys.clone();
                candidate.sort_unstable();
                for _ in 0..shift.abs() {
                    if shift > 0 {
                        candidate[0] += 12;
                    } else {
                        let last = candidate.len() - 1;
                        candidate[last] -= 12;
                    }
                    candidate.sort_unstable();
                }
                if (centre(&candidate) - target).abs() < (centre(&best) - target).abs() {
                    best = candidate;
                }
            }
            keys = best;
        }
        previous = keys.clone();
        let chord_start = start + i as i64 * length;
        let mut hits: Vec<(i64, i64)> = Vec::new();
        if options.rhythm.is_empty() {
            hits.push((chord_start, length));
        } else {
            let cells = options.rhythm.len() as i64;
            let block = 4 * length;
            let cell = (block / cells).max(1);
            let block_start = start + (i as i64 / 4) * block;
            let rhythm: Vec<char> = options.rhythm.chars().collect();
            for k in 0..cells {
                let t = block_start + k * cell;
                if t < chord_start || t >= chord_start + length {
                    continue;
                }
                let ch = rhythm.get(k as usize).copied().unwrap_or(' ');
                if ch == '>' || ch == 'p' {
                    hits.push((t, cell));
                } else if ch == '-' {
                    if let Some(last) = hits.last_mut() {
                        if last.0 + last.1 == t {
                            last.1 += cell;
                        }
                    }
                }
            }
        }
        for (t, len) in hits {
            for k in &keys {
                added.push(Note { start: t, length: len, channel, key: (*k).clamp(0, 127), velocity: options.velocity, ..Default::default() });
            }
            if options.bass_note {
                added.push(Note {
                    start: t,
                    length: len,
                    channel,
                    key: (base_c - 12 + if c.bass >= 0 { c.bass } else { c.root }).clamp(0, 127),
                    velocity: options.velocity,
                    ..Default::default()
                });
            }
        }
    }
    let first = pattern.notes.size();
    pattern.notes.edit().extend(added);
    let mut tagged: Vec<(Note, bool)> = pattern.notes.iter().enumerate().map(|(i, n)| (n.clone(), i >= first)).collect();
    tagged.sort_by(|a, b| a.0.start.cmp(&b.0.start));
    let notes = pattern.notes.edit();
    let mut result = Vec::new();
    for (i, (n, is_new)) in tagged.into_iter().enumerate() {
        notes[i] = n;
        if is_new {
            result.push(i as i32);
        }
    }
    result
}

// ------------------------------------------------------------------------------------------------- note tools (subset)
// This crate's documented view of `notetools::` (NoteTools.{h,cpp}), the pieces the riff machine calls:
// arpeggiate, flip, randomise, limit and scale snap. lynx-core/lynx-midi have only the scale helpers.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArpDirection {
    Up,
    Down,
    UpDown,
    DownUp,
}

#[derive(Clone, Copy, Debug)]
pub struct ArpeggiateOptions {
    pub step: i64,
    pub gate: f32,
    pub direction: ArpDirection,
    /// 1..4.
    pub octaves: i32,
}

impl Default for ArpeggiateOptions {
    fn default() -> Self {
        Self { step: TICKS_PER_STEP, gate: 0.8, direction: ArpDirection::Up, octaves: 1 }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RandomiseOptions {
    pub velocity: f32,
    pub pan: f32,
    pub fine_pitch: f32,
    pub mod_x: f32,
    pub mod_y: f32,
    pub release: f32,
    pub timing: i64,
    /// Maximum relative length change 0..1.
    pub length: f32,
    pub bipolar: bool,
    pub seed: u32,
}

impl Default for RandomiseOptions {
    fn default() -> Self {
        Self { velocity: 0.25, pan: 0.0, fine_pitch: 0.0, mod_x: 0.0, mod_y: 0.0, release: 0.0, timing: 0, length: 0.0, bipolar: true, seed: 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitSnap {
    Above,
    Under,
    Alternate,
}

#[derive(Clone, Copy, Debug)]
pub struct LimitOptions {
    pub low_key: i32,
    pub high_key: i32,
    pub min_velocity: f32,
    pub max_velocity: f32,
    pub root: i32,
    /// Index into `limit_restrictions()`; 0 = (none).
    pub scale: i32,
    pub snap: LimitSnap,
    pub wrap: bool,
    pub transpose: i32,
}

impl Default for LimitOptions {
    fn default() -> Self {
        Self { low_key: 36, high_key: 84, min_velocity: 0.0, max_velocity: 1.0, root: 0, scale: 0, snap: LimitSnap::Above, wrap: false, transpose: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitKind {
    None,
    Chord,
    Scale,
}

#[derive(Clone, Copy, Debug)]
pub struct LimitRestriction {
    pub name: &'static str,
    pub kind: LimitKind,
    pub group_start: bool,
    pub steps: &'static [i32],
}

/// FL's System/Config/Chords.map, in its order.
pub fn limit_restrictions() -> &'static [LimitRestriction] {
    static LIST: &[LimitRestriction] = &[
    LimitRestriction { name: "(none)", kind: LimitKind::None, group_start: false, steps: &[] },
    LimitRestriction { name: "Major", kind: LimitKind::Chord, group_start: true, steps: &[4,3] },
    LimitRestriction { name: "sus2", kind: LimitKind::Chord, group_start: false, steps: &[2,5] },
    LimitRestriction { name: "sus4", kind: LimitKind::Chord, group_start: false, steps: &[5,2] },
    LimitRestriction { name: "Majb5", kind: LimitKind::Chord, group_start: false, steps: &[4,2] },
    LimitRestriction { name: "minor", kind: LimitKind::Chord, group_start: false, steps: &[3,4] },
    LimitRestriction { name: "mb5", kind: LimitKind::Chord, group_start: false, steps: &[3,3] },
    LimitRestriction { name: "aug", kind: LimitKind::Chord, group_start: false, steps: &[4,4] },
    LimitRestriction { name: "augsus4", kind: LimitKind::Chord, group_start: false, steps: &[5,3] },
    LimitRestriction { name: "tri", kind: LimitKind::Chord, group_start: false, steps: &[3,3,3] },
    LimitRestriction { name: "6", kind: LimitKind::Chord, group_start: true, steps: &[4,3,2] },
    LimitRestriction { name: "6sus4", kind: LimitKind::Chord, group_start: false, steps: &[5,2,2] },
    LimitRestriction { name: "6add9", kind: LimitKind::Chord, group_start: false, steps: &[4,3,2,5] },
    LimitRestriction { name: "m6", kind: LimitKind::Chord, group_start: false, steps: &[3,4,2] },
    LimitRestriction { name: "m6add9", kind: LimitKind::Chord, group_start: false, steps: &[3,4,2,5] },
    LimitRestriction { name: "7", kind: LimitKind::Chord, group_start: true, steps: &[4,3,3] },
    LimitRestriction { name: "7sus4", kind: LimitKind::Chord, group_start: false, steps: &[5,2,3] },
    LimitRestriction { name: "7#5", kind: LimitKind::Chord, group_start: false, steps: &[4,4,2] },
    LimitRestriction { name: "7b5", kind: LimitKind::Chord, group_start: false, steps: &[4,2,4] },
    LimitRestriction { name: "7#9", kind: LimitKind::Chord, group_start: false, steps: &[4,3,3,5] },
    LimitRestriction { name: "7b9", kind: LimitKind::Chord, group_start: false, steps: &[4,3,3,3] },
    LimitRestriction { name: "7#5#9", kind: LimitKind::Chord, group_start: false, steps: &[4,4,2,5] },
    LimitRestriction { name: "7#5b9", kind: LimitKind::Chord, group_start: false, steps: &[4,4,2,3] },
    LimitRestriction { name: "7b5b9", kind: LimitKind::Chord, group_start: false, steps: &[4,2,4,3] },
    LimitRestriction { name: "7add11", kind: LimitKind::Chord, group_start: false, steps: &[4,3,3,7] },
    LimitRestriction { name: "7add13", kind: LimitKind::Chord, group_start: false, steps: &[4,3,3,11] },
    LimitRestriction { name: "7#11", kind: LimitKind::Chord, group_start: false, steps: &[4,3,3,8] },
    LimitRestriction { name: "Maj7", kind: LimitKind::Chord, group_start: false, steps: &[4,3,4] },
    LimitRestriction { name: "Maj7b5", kind: LimitKind::Chord, group_start: false, steps: &[4,2,5] },
    LimitRestriction { name: "Maj7#5", kind: LimitKind::Chord, group_start: false, steps: &[4,4,3] },
    LimitRestriction { name: "Maj7#11", kind: LimitKind::Chord, group_start: false, steps: &[4,3,4,7] },
    LimitRestriction { name: "Maj7add13", kind: LimitKind::Chord, group_start: false, steps: &[4,3,4,10] },
    LimitRestriction { name: "m7", kind: LimitKind::Chord, group_start: false, steps: &[3,4,3] },
    LimitRestriction { name: "m7b5", kind: LimitKind::Chord, group_start: false, steps: &[3,3,4] },
    LimitRestriction { name: "m7b9", kind: LimitKind::Chord, group_start: false, steps: &[3,4,3,3] },
    LimitRestriction { name: "m7add11", kind: LimitKind::Chord, group_start: false, steps: &[3,4,3,7] },
    LimitRestriction { name: "m7add13", kind: LimitKind::Chord, group_start: false, steps: &[3,4,3,11] },
    LimitRestriction { name: "m-Maj7", kind: LimitKind::Chord, group_start: false, steps: &[3,4,4] },
    LimitRestriction { name: "m-Maj7add11", kind: LimitKind::Chord, group_start: false, steps: &[3,4,4,6] },
    LimitRestriction { name: "m-Maj7add13", kind: LimitKind::Chord, group_start: false, steps: &[3,4,4,10] },
    LimitRestriction { name: "9", kind: LimitKind::Chord, group_start: true, steps: &[4,3,3,4] },
    LimitRestriction { name: "9sus4", kind: LimitKind::Chord, group_start: false, steps: &[5,2,3,4] },
    LimitRestriction { name: "add9", kind: LimitKind::Chord, group_start: false, steps: &[4,3,7] },
    LimitRestriction { name: "9#5", kind: LimitKind::Chord, group_start: false, steps: &[4,4,2,4] },
    LimitRestriction { name: "9b5", kind: LimitKind::Chord, group_start: false, steps: &[4,2,4,4] },
    LimitRestriction { name: "9#11", kind: LimitKind::Chord, group_start: false, steps: &[4,3,3,4,4] },
    LimitRestriction { name: "9b13", kind: LimitKind::Chord, group_start: false, steps: &[4,3,3,4,6] },
    LimitRestriction { name: "Maj9", kind: LimitKind::Chord, group_start: false, steps: &[4,3,4,3] },
    LimitRestriction { name: "Maj9sus4", kind: LimitKind::Chord, group_start: false, steps: &[5,2,4,3] },
    LimitRestriction { name: "Maj9#5", kind: LimitKind::Chord, group_start: false, steps: &[4,4,3,3] },
    LimitRestriction { name: "Maj9#11", kind: LimitKind::Chord, group_start: false, steps: &[4,3,4,3,4] },
    LimitRestriction { name: "m9", kind: LimitKind::Chord, group_start: false, steps: &[3,4,3,4] },
    LimitRestriction { name: "madd9", kind: LimitKind::Chord, group_start: false, steps: &[3,4,7] },
    LimitRestriction { name: "m9b5", kind: LimitKind::Chord, group_start: false, steps: &[3,3,4,4] },
    LimitRestriction { name: "m9-Maj7", kind: LimitKind::Chord, group_start: false, steps: &[3,4,4,3] },
    LimitRestriction { name: "11", kind: LimitKind::Chord, group_start: true, steps: &[4,3,3,4,3] },
    LimitRestriction { name: "11b9", kind: LimitKind::Chord, group_start: false, steps: &[4,3,3,3,4] },
    LimitRestriction { name: "Maj11", kind: LimitKind::Chord, group_start: false, steps: &[4,3,4,3,3] },
    LimitRestriction { name: "m11", kind: LimitKind::Chord, group_start: false, steps: &[3,4,3,4,3] },
    LimitRestriction { name: "m-Maj11", kind: LimitKind::Chord, group_start: false, steps: &[3,4,4,3,3] },
    LimitRestriction { name: "13", kind: LimitKind::Chord, group_start: true, steps: &[4,3,3,4,7] },
    LimitRestriction { name: "13#9", kind: LimitKind::Chord, group_start: false, steps: &[4,3,3,5,6] },
    LimitRestriction { name: "13b9", kind: LimitKind::Chord, group_start: false, steps: &[4,3,3,3,8] },
    LimitRestriction { name: "13b5b9", kind: LimitKind::Chord, group_start: false, steps: &[4,2,4,3,8] },
    LimitRestriction { name: "Maj13", kind: LimitKind::Chord, group_start: false, steps: &[4,3,4,3,7] },
    LimitRestriction { name: "m13", kind: LimitKind::Chord, group_start: false, steps: &[3,4,3,4,7] },
    LimitRestriction { name: "m-Maj13", kind: LimitKind::Chord, group_start: false, steps: &[3,4,4,3,7] },
    LimitRestriction { name: "Major", kind: LimitKind::Scale, group_start: true, steps: &[2,2,1,2,2,2] },
    LimitRestriction { name: "Major pentatonic", kind: LimitKind::Scale, group_start: false, steps: &[2,2,3,2] },
    LimitRestriction { name: "Major bebop", kind: LimitKind::Scale, group_start: false, steps: &[2,2,1,2,1,1,2] },
    LimitRestriction { name: "Minor Harmonic", kind: LimitKind::Scale, group_start: false, steps: &[2,1,2,2,1,3] },
    LimitRestriction { name: "Minor Melodic", kind: LimitKind::Scale, group_start: false, steps: &[2,1,2,2,2,2] },
    LimitRestriction { name: "Minor pentatonic", kind: LimitKind::Scale, group_start: false, steps: &[3,2,2,3] },
    LimitRestriction { name: "Minor Natural (Aeolian)", kind: LimitKind::Scale, group_start: false, steps: &[2,1,2,2,1,2] },
    LimitRestriction { name: "Minor Neapolitan", kind: LimitKind::Scale, group_start: false, steps: &[1,2,2,2,1,3] },
    LimitRestriction { name: "Minor Hungarian", kind: LimitKind::Scale, group_start: false, steps: &[2,1,3,1,1,3] },
    LimitRestriction { name: "Whole tone", kind: LimitKind::Scale, group_start: false, steps: &[2,2,2,2,2] },
    LimitRestriction { name: "Diminished", kind: LimitKind::Scale, group_start: false, steps: &[2,1,2,1,2,1,2] },
    LimitRestriction { name: "Dominant bebop", kind: LimitKind::Scale, group_start: false, steps: &[2,2,1,2,2,1,1] },
    LimitRestriction { name: "Jap in sen", kind: LimitKind::Scale, group_start: false, steps: &[1,4,2,3] },
    LimitRestriction { name: "Blues", kind: LimitKind::Scale, group_start: false, steps: &[3,2,1,1,3] },
    LimitRestriction { name: "Arabic", kind: LimitKind::Scale, group_start: false, steps: &[1,3,1,2,1,3] },
    LimitRestriction { name: "Enigmatic", kind: LimitKind::Scale, group_start: false, steps: &[1,3,2,2,2,1] },
    LimitRestriction { name: "Neapolitan", kind: LimitKind::Scale, group_start: false, steps: &[1,2,2,2,2,2] },
    LimitRestriction { name: "Dorian", kind: LimitKind::Scale, group_start: false, steps: &[2,1,2,2,2,1] },
    LimitRestriction { name: "Phrygian", kind: LimitKind::Scale, group_start: false, steps: &[1,2,2,2,1,2] },
    LimitRestriction { name: "Lydian", kind: LimitKind::Scale, group_start: false, steps: &[2,2,2,1,2,2] },
    LimitRestriction { name: "Mixolydian", kind: LimitKind::Scale, group_start: false, steps: &[2,2,1,2,2,1] },
    LimitRestriction { name: "Locrian", kind: LimitKind::Scale, group_start: false, steps: &[1,2,2,1,2,2] },
    ];
    LIST
}

/// The index of the entry with this name and kind; 0 when there is none.
pub fn limit_restriction_index(name: &str, kind: LimitKind) -> i32 {
    for (i, entry) in limit_restrictions().iter().enumerate().skip(1) {
        if entry.kind == kind && entry.name == name {
            return i as i32;
        }
    }
    0
}

pub fn limit_allowed_keys(root: i32, restriction: i32) -> [bool; 132] {
    let mut allowed = [false; 132];
    let list = limit_restrictions();
    if restriction <= 0 || restriction as usize >= list.len() {
        allowed.fill(true);
        return allowed;
    }
    let rp = ((root % 12) + 12) % 12;
    for octave in -1..=10i32 {
        let mut key = octave * 12 + rp;
        if (0..132).contains(&key) {
            allowed[key as usize] = true;
        }
        for &s in list[restriction as usize].steps {
            key += s;
            if (0..132).contains(&key) {
                allowed[key as usize] = true;
            }
        }
    }
    allowed
}

/// Scales for snap-to-scale (`notetools::scales()`); index 0 = no scale.
pub fn scales() -> &'static [(&'static str, &'static [i32])] {
    &[
        ("No scale", &[]),
        ("Major", &[0, 2, 4, 5, 7, 9, 11]),
        ("Natural minor", &[0, 2, 3, 5, 7, 8, 10]),
        ("Harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
        ("Major pentatonic", &[0, 2, 4, 7, 9]),
        ("Minor pentatonic", &[0, 3, 5, 7, 10]),
        ("Blues", &[0, 3, 5, 6, 7, 10]),
        ("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
        ("Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ]
}

/// FL Studio's Piano Roll reference scales, in FL's order (the index is what FL saves in .flp event 0xF3).
pub fn fl_reference_scales() -> &'static [(&'static str, &'static [i32])] {
    &[
        ("Major (Ionian)", &[0, 2, 4, 5, 7, 9, 11]),
        ("Major Bebop", &[0, 2, 4, 5, 7, 8, 9, 11]),
        ("Major Bulgarian", &[0, 2, 5, 6, 8, 9, 11]),
        ("Major Hexatonic", &[0, 2, 4, 5, 7, 9]),
        ("Major Pentatonic", &[0, 2, 4, 7, 9]),
        ("Major Persian", &[0, 1, 4, 5, 6, 8, 11]),
        ("Major Polymode", &[0, 2, 3, 5, 6, 8, 10, 11]),
        ("Minor Harmonic", &[0, 2, 3, 5, 7, 8, 11]),
        ("Minor Hungarian", &[0, 2, 3, 6, 7, 8, 11]),
        ("Minor Melodic", &[0, 2, 3, 5, 7, 9, 11]),
        ("Minor Natural (Aeolian)", &[0, 2, 3, 5, 7, 8, 10]),
        ("Minor Neapolitan", &[0, 1, 3, 5, 7, 8, 11]),
        ("Minor Pentatonic", &[0, 3, 5, 7, 10]),
        ("Minor Polymode", &[0, 1, 2, 4, 5, 7, 8, 10]),
        ("Minor Romanian", &[0, 2, 3, 6, 7, 9, 10]),
        ("Other Arabic", &[0, 1, 4, 5, 7, 8, 11]),
        ("Other Bebop Dominant", &[0, 2, 4, 5, 7, 9, 10, 11]),
        ("Other Blues Nonatonic", &[0, 2, 3, 4, 5, 6, 7, 9, 10]),
        ("Other Blues", &[0, 3, 5, 6, 7, 10]),
        ("Other Diminished", &[0, 2, 3, 5, 6, 8, 9, 11]),
        ("Other Dorian", &[0, 2, 3, 5, 7, 9, 10]),
        ("Other Eastern", &[0, 2, 3, 5, 7, 8, 10, 11]),
        ("Other Egyptian", &[0, 2, 5, 7, 10]),
        ("Other Enigmatic", &[0, 1, 4, 6, 8, 10, 11]),
        ("Other Hirajoshi", &[0, 2, 3, 7, 8]),
        ("Other Iwato", &[0, 1, 5, 6, 10]),
        ("Other Japanese Insen", &[0, 1, 5, 7, 10]),
        ("Other Locrian Super", &[0, 1, 3, 4, 6, 8, 10]),
        ("Other Locrian", &[0, 1, 3, 5, 6, 8, 10]),
        ("Other Lydian", &[0, 2, 4, 6, 7, 9, 11]),
        ("Other Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
        ("Other Neapolitan", &[0, 1, 3, 5, 7, 9, 11]),
        ("Other Phrygian Dominant", &[0, 1, 4, 5, 7, 8, 10]),
        ("Other Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
        ("Other Piongio", &[0, 2, 5, 7, 9, 10]),
        ("Other Prometheus", &[0, 2, 4, 6, 9, 10]),
        ("Other Whole Tone", &[0, 2, 4, 6, 8, 10]),
    ]
}

/// The `scales()` index with the same degrees as FL's reference scale `fl_index`; 0 = none.
pub fn scale_for_fl_reference(fl_index: i32) -> i32 {
    let list = fl_reference_scales();
    if fl_index < 0 || fl_index as usize >= list.len() {
        return 0;
    }
    let intervals = list[fl_index as usize].1;
    for (s, scale) in scales().iter().enumerate().skip(1) {
        if scale.1 == intervals {
            return s as i32;
        }
    }
    0
}

/// FL's own index of a reference scale (its menus' order) for an index of [`fl_reference_scales`],
/// and back (the same swap both ways; anything else unchanged).
pub fn fl_menu_scale_index(index: i32) -> i32 {
    match index {
        17 => 18,
        18 => 17,
        27 => 28,
        28 => 27,
        32 => 33,
        33 => 32,
        other => other,
    }
}

pub fn in_scale(key: i32, root: i32, scale: i32) -> bool {
    let list = scales();
    if scale <= 0 || scale as usize >= list.len() {
        return true;
    }
    list[scale as usize].1.contains(&(((key - root) % 12 + 12) % 12))
}

/// The in-scale key nearest to `key` (a tie goes down).
pub fn snap_to_scale(key: i32, root: i32, scale: i32) -> i32 {
    let key = key.clamp(0, 127);
    let list = scales();
    if scale <= 0 || scale as usize >= list.len() {
        return key;
    }
    for d in 0..12 {
        if key - d >= 0 && in_scale(key - d, root, scale) {
            return key - d;
        }
        if key + d <= 127 && in_scale(key + d, root, scale) {
            return key + d;
        }
    }
    key
}

pub fn snap_notes_to_scale(pattern: &mut Pattern, indices: &[i32], root: i32, scale: i32) {
    for i in valid_sorted(pattern, indices) {
        let notes = pattern.notes.edit();
        notes[i as usize].key = snap_to_scale(notes[i as usize].key, root, scale);
    }
}

/// Snap to scale while moving notes: every moved note goes to the in-scale key nearest to its own
/// key (`originals`, same order as `indices`) plus `delta_keys`; no move (0) leaves the pitch alone.
pub fn move_keys_on_scale(pattern: &mut Pattern, indices: &[i32], originals: &[Note], delta_keys: i32, root: i32, scale: i32) {
    if delta_keys == 0 {
        return;
    }
    let mut targets = Vec::new();
    for j in 0..indices.len().min(originals.len()) {
        let i = indices[j];
        if i < 0 || i as usize >= pattern.notes.size() {
            continue;
        }
        targets.push((i as usize, snap_to_scale((originals[j].key + delta_keys).clamp(0, 127), root, scale)));
    }
    let notes = pattern.notes.edit();
    for (i, key) in targets {
        notes[i].key = key;
    }
}

/// The keyboard's up / down by one: with a scale, the next in-scale key in that direction.
pub fn step_on_scale(key: i32, direction: i32, root: i32, scale: i32) -> i32 {
    if direction == 0 {
        return key;
    }
    let step = if direction > 0 { 1 } else { -1 };
    let mut k = key + step;
    while (0..=127).contains(&k) {
        if scale <= 0 || in_scale(k, root, scale) {
            return k;
        }
        k += step;
    }
    key
}

/// The Piano Roll's key rows, top to bottom (C++ `KeyRows`).
#[derive(Clone, Copy, Debug)]
pub struct KeyRows {
    /// The first `count` rows.
    pub key_of_row: [i32; 128],
    /// −1 = folded away.
    pub row_of_key: [i32; 128],
    pub count: i32,
}

impl Default for KeyRows {
    fn default() -> Self {
        Self { key_of_row: [0; 128], row_of_key: [0; 128], count: 128 }
    }
}

impl KeyRows {
    pub fn shown(&self, key: i32) -> bool {
        (0..128).contains(&key) && self.row_of_key[key as usize] >= 0
    }

    /// The key `rows` rows above (+) or below (−) `key` (the nearest shown key for a folded one),
    /// clamped to the rows.
    pub fn step(&self, key: i32, rows: i32) -> i32 {
        let key = key.clamp(0, 127);
        if self.count <= 0 {
            return key;
        }
        let mut row = self.row_of_key[key as usize];
        let mut rows = rows;
        if row < 0 {
            // a folded key sits between two rows: one step reaches the shown key above or below it
            let mut above = key;
            while above < 127 && self.row_of_key[above as usize] < 0 {
                above += 1;
            }
            row = if self.row_of_key[above as usize] >= 0 { self.row_of_key[above as usize] } else { -1 };
            if rows > 0 {
                rows -= 1;
            } else if rows == 0 {
                row = row.max(0);
            }
        }
        self.key_of_row[(row - rows).clamp(0, self.count - 1) as usize]
    }
}

/// All 128 keys, or only the in-scale ones when `fold` ("Fold to scale").
pub fn key_rows(root: i32, scale: i32, fold: bool) -> KeyRows {
    let mut rows = KeyRows::default();
    rows.count = 0;
    for key in (0..=127).rev() {
        let shown = !fold || scale <= 0 || in_scale(key, root, scale);
        rows.row_of_key[key as usize] = if shown { rows.count } else { -1 };
        if shown {
            rows.key_of_row[rows.count as usize] = key;
            rows.count += 1;
        }
    }
    rows
}

/// Rows of these keys only, highest at the top; every key when `keys` is empty.
pub fn key_rows_of(keys: &[i32]) -> KeyRows {
    if keys.is_empty() {
        return key_rows(0, 0, false);
    }
    let mut shown = [false; 128];
    for &k in keys {
        if (0..128).contains(&k) {
            shown[k as usize] = true;
        }
    }
    let mut rows = KeyRows::default();
    rows.count = 0;
    for key in (0..=127).rev() {
        rows.row_of_key[key as usize] = if shown[key as usize] { rows.count } else { -1 };
        if shown[key as usize] {
            rows.key_of_row[rows.count as usize] = key;
            rows.count += 1;
        }
    }
    rows
}

/// Groups the notes into chords: same channel and same start. Each group is sorted by key (low
/// first); the groups are in start order.
pub fn chords_of(pattern: &Pattern, indices: &[i32]) -> Vec<Vec<i32>> {
    let mut groups: Vec<((i64, i32), Vec<i32>)> = Vec::new();
    for i in valid_sorted(pattern, indices) {
        let n = &pattern.notes[i as usize];
        match groups.iter_mut().find(|(k, _)| *k == (n.start, n.channel)) {
            Some((_, g)) => g.push(i),
            None => groups.push(((n.start, n.channel), vec![i])),
        }
    }
    groups.sort_by_key(|(k, _)| *k);
    for (_, g) in &mut groups {
        g.sort_by_key(|&i| pattern.notes[i as usize].key);
    }
    groups.into_iter().map(|(_, g)| g).collect()
}

#[derive(Clone, Copy, Debug)]
pub struct StrumOptions {
    /// Ticks from one chord note to the next.
    pub spread: i64,
    /// −1..1: < 0 the strum speeds up, > 0 it slows down.
    pub curve: f32,
    /// Added to each successive note's velocity (−0.25..0.25).
    pub velocity_step: f32,
    /// High note first.
    pub downward: bool,
    /// Every other chord strums the other way.
    pub alternate: bool,
    /// Notes keep their end (they get shorter); otherwise they keep their length.
    pub keep_ends: bool,
}

impl Default for StrumOptions {
    fn default() -> Self {
        Self { spread: 40, curve: 0.0, velocity_step: 0.0, downward: false, alternate: false, keep_ends: true }
    }
}

/// Spreads each chord's notes in time (low to high, unless `downward`), curved by `curve`.
pub fn strum(pattern: &mut Pattern, indices: &[i32], o: &StrumOptions) {
    let chords = chords_of(pattern, indices);
    let mut chord_number = 0i32;
    let exponent = 2.0f64.powf(o.curve.clamp(-1.0, 1.0) as f64 * 2.0);
    let notes = pattern.notes.edit();
    for chord in &chords {
        if chord.len() < 2 {
            continue;
        }
        let mut downward = o.downward;
        if o.alternate && chord_number % 2 == 1 {
            downward = !downward;
        }
        chord_number += 1;
        let count = chord.len() as i32;
        let total = o.spread as f64 * (count - 1) as f64;
        for k in 0..count {
            let n = &mut notes[chord[if downward { count - 1 - k } else { k } as usize] as usize];
            let x = k as f64 / (count - 1) as f64;
            let offset = (total * x.powf(exponent)).round() as i64;
            let offset = offset.max(0);
            let end = n.start + n.length;
            n.start += offset;
            if o.keep_ends {
                n.length = n.length.min(10).max(end - n.start);
            }
            n.velocity = (n.velocity + o.velocity_step * k as f32).clamp(0.0, 1.0);
        }
    }
}

/// Replaces each chord (and, with more than one octave, each single note) by a run over its length.
pub fn arpeggiate(pattern: &mut Pattern, indices: &[i32], o: &ArpeggiateOptions) -> Vec<i32> {
    let step = o.step.max(1);
    let octaves = o.octaves.clamp(1, 4);
    let note_length = ((step as f64 * o.gate.clamp(0.05, 1.0) as f64).round() as i64).max(1);
    let mut doomed = Vec::new();
    let mut created: Vec<Note> = Vec::new();
    for chord in chords_of(pattern, indices) {
        if chord.len() < 2 && octaves == 1 {
            continue;
        }
        let mut base: Vec<Note> = Vec::new();
        let mut span = 0i64;
        for &i in &chord {
            let n = pattern.notes[i as usize].clone();
            span = span.max(n.length);
            base.push(n);
            doomed.push(i);
        }
        let mut run: Vec<Note> = Vec::new();
        for oct in 0..octaves {
            for n in &base {
                if n.key + 12 * oct <= 127 {
                    let mut n = n.clone();
                    n.key += 12 * oct;
                    run.push(n);
                }
            }
        }
        let mut down = run.clone();
        down.reverse();
        let sequence: Vec<Note> = match o.direction {
            ArpDirection::Down => down,
            ArpDirection::UpDown => {
                let mut s = run.clone();
                if down.len() > 2 {
                    s.extend_from_slice(&down[1..down.len() - 1]);
                }
                s
            }
            ArpDirection::DownUp => {
                let mut s = down.clone();
                if run.len() > 2 {
                    s.extend_from_slice(&run[1..run.len() - 1]);
                }
                s
            }
            ArpDirection::Up => run,
        };
        if sequence.is_empty() {
            continue;
        }
        let start = base[0].start;
        let mut t = 0i64;
        let mut k = 0usize;
        while t < span {
            let mut n = sequence[k % sequence.len()].clone();
            n.start = start + t;
            n.length = note_length.min(span - t);
            created.push(n);
            t += step;
            k += 1;
        }
    }
    doomed.sort_unstable();
    let notes = pattern.notes.edit();
    for &i in doomed.iter().rev() {
        notes.remove(i as usize);
    }
    let mut added = Vec::with_capacity(created.len());
    for n in created {
        added.push(notes.len() as i32);
        notes.push(n);
    }
    added
}

/// Horizontal mirrors in time inside the span; vertical mirrors keys around their range's middle.
pub fn flip(pattern: &mut Pattern, indices: &[i32], horizontal: bool, vertical: bool, preserve_starts: bool) {
    let targets = valid_sorted(pattern, indices);
    if targets.is_empty() {
        return;
    }
    let (mut from, mut to, mut last_start) = (i64::MAX, i64::MIN, i64::MIN);
    let (mut low, mut high) = (127, 0);
    for &i in &targets {
        let n = &pattern.notes[i as usize];
        from = from.min(n.start);
        to = to.max(n.start + n.length);
        last_start = last_start.max(n.start);
        low = low.min(n.key);
        high = high.max(n.key);
    }
    let notes = pattern.notes.edit();
    for &i in &targets {
        let n = &mut notes[i as usize];
        if horizontal {
            n.start = if preserve_starts { last_start - (n.start - from) } else { from + (to - (n.start + n.length)) }.max(0);
        }
        if vertical {
            n.key = (low + high - n.key).clamp(0, 127);
        }
    }
}

struct XorRandom {
    state: u32,
}

impl XorRandom {
    fn new(seed: u32) -> Self {
        Self { state: seed.wrapping_mul(2_654_435_761).wrapping_add(0x6d2b_79f5) }
    }
    fn next(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }
    fn bipolar(&mut self, both: bool) -> f32 {
        if both { self.next() * 2.0 - 1.0 } else { -self.next() }
    }
}

/// Randomises note levels (and optionally timing / length); every note draws the same number of values.
pub fn randomise(pattern: &mut Pattern, indices: &[i32], o: &RandomiseOptions) {
    let mut random = XorRandom::new(o.seed);
    let targets = valid_sorted(pattern, indices);
    // Draw all values first (the C++ draws per note while mutating that note; draws are independent of values).
    let draws: Vec<[f32; 8]> = targets.iter().map(|_| {
        let rv = random.bipolar(o.bipolar);
        let rp = random.bipolar(true);
        let rf = random.bipolar(true);
        let rx = random.bipolar(true);
        let ry = random.bipolar(true);
        let rt = random.bipolar(o.bipolar);
        let rl = random.bipolar(true);
        let rr = random.bipolar(true);
        [rv, rp, rf, rx, ry, rt, rl, rr]
    }).collect();
    let notes = pattern.notes.edit();
    for (idx, &i) in targets.iter().enumerate() {
        let d = &draws[idx];
        let way = |r: f32| if o.bipolar { r } else { r.abs() };
        let n = &mut notes[i as usize];
        n.velocity = (n.velocity + 0.5 * o.velocity * way(d[0])).clamp(0.0, 1.0);
        n.pan = (n.pan + o.pan * way(d[1])).clamp(-1.0, 1.0);
        n.fine_pitch = (n.fine_pitch + 120.0 * o.fine_pitch * way(d[2])).clamp(-120.0, 120.0);
        n.mod_x = (n.mod_x + 0.5 * o.mod_x * way(d[3])).clamp(0.0, 1.0);
        n.mod_y = (n.mod_y + 0.5 * o.mod_y * way(d[4])).clamp(0.0, 1.0);
        if o.release != 0.0 {
            let v = n.release + 0.5 * o.release * way(d[7]);
            n.release = v.clamp(0.0, 1.0);
        }
        if o.timing > 0 {
            n.start = (n.start + (o.timing as f64 * way(d[5]) as f64).round() as i64).max(0);
        }
        if o.length > 0.0 {
            n.length = ((n.length as f64 * (1.0 + o.length as f64 * d[6] as f64)).round() as i64).max(1);
        }
    }
}

/// FL's limiter: scale restriction, then range folding, then transpose; velocities clamped.
pub fn limit(pattern: &mut Pattern, indices: &[i32], o: &LimitOptions) {
    let low = o.low_key.min(o.high_key).clamp(0, 127);
    let high = o.low_key.max(o.high_key).clamp(0, 127);
    let min_v = o.min_velocity.min(o.max_velocity).clamp(0.0, 1.0);
    let max_v = o.min_velocity.max(o.max_velocity).clamp(0.0, 1.0);
    let restricted = o.scale > 0 && (o.scale as usize) < limit_restrictions().len();
    let allowed = limit_allowed_keys(o.root, if restricted { o.scale } else { 0 });
    let inside = |key: i32| key >= 0 && (key as usize) < allowed.len() && allowed[key as usize];
    let mut ties = 0u32;
    let targets = valid_sorted(pattern, indices);
    let notes = pattern.notes.edit();
    for &i in &targets {
        let n = &mut notes[i as usize];
        let mut key = n.key.clamp(0, 127);
        if restricted && !inside(key) {
            let mut down = key;
            loop {
                down -= 1;
                if down < 1 || inside(down) {
                    break;
                }
            }
            let mut up = key;
            loop {
                up += 1;
                if up > 126 || inside(up) {
                    break;
                }
            }
            down = down.max(0);
            up = up.min(127);
            let below = key - down;
            let over = up - key;
            if over < below {
                key = up;
            } else if over > below {
                key = down;
            } else if o.snap == LimitSnap::Under {
                key = down;
            } else if o.snap == LimitSnap::Alternate {
                key = if ties & 1 != 0 { down } else { up };
                ties += 1;
            } else {
                key = up;
            }
        }
        if key > high {
            key -= ((if o.wrap { key - low } else { key - high + 11 }) / 12) * 12;
        } else if key < low {
            key += ((if o.wrap { high - key } else { low - key + 11 }) / 12) * 12;
        }
        key = key.clamp(low, high) + o.transpose;
        while key < 0 {
            key += 12;
        }
        while key > 127 {
            key -= 12;
        }
        n.key = key;
        n.velocity = n.velocity.clamp(min_v, max_v);
    }
}

// ------------------------------------------------------------------------------------------------- riff machine
#[derive(Clone, Debug)]
pub struct RiffOptions {
    pub bars: i32,
    pub channel: i32,
    pub start: i64,
    pub on_existing_notes: bool,
    /// Preview up to this step (0..7).
    pub steps_up_to: i32,
    /// 0 Prog (chop), 1 Chord (chop), 2 Arp, 3 Mirror, 4 Levels, 5 Articulate, 6 Groove (quantize), 7 Fit (limit).
    pub enabled: [bool; 8],
    /// Chopping patterns of steps 0 and 1 (empty = built-in).
    pub progression: Score,
    pub chord: Score,
    pub progression_chop: ChopOptions,
    pub chord_chop: ChopOptions,
    pub arp: ArpeggiateOptions,
    pub levels: RandomiseOptions,
    pub flip_time: bool,
    pub flip_pitch: bool,
    pub articulation: ArticulateOptions,
    /// Empty = 1/16 grid.
    pub groove: Score,
    pub groove_options: QuantizeOptions,
    pub fit: LimitOptions,
    pub fit_root: i32,
    /// Snap to scale (`scales()` index; 0 = none).
    pub fit_scale: i32,
}

impl Default for RiffOptions {
    fn default() -> Self {
        Self {
            bars: 4,
            channel: 0,
            start: 0,
            on_existing_notes: false,
            steps_up_to: 7,
            enabled: [true, true, false, false, false, true, false, true],
            progression: Score::default(),
            chord: Score::default(),
            progression_chop: ChopOptions::default(),
            chord_chop: ChopOptions::default(),
            arp: ArpeggiateOptions::default(),
            levels: RandomiseOptions::default(),
            flip_time: false,
            flip_pitch: true,
            articulation: ArticulateOptions::default(),
            groove: Score::default(),
            groove_options: QuantizeOptions::default(),
            fit: LimitOptions::default(),
            fit_root: 0,
            fit_scale: 1,
        }
    }
}

fn riff_shape(name: &str, notes: &[(i64, i64, i32)], full_length: bool) -> Score {
    let mut score = Score { name: name.into(), notes: Vec::new() };
    for &(step, len, off) in notes {
        let mut n = ScoreNote { start: step * TICKS_PER_STEP, length: len * TICKS_PER_STEP, key: 60 + off, ..Default::default() };
        if full_length {
            n.colour = 4;
        }
        score.notes.push(n);
    }
    score
}

/// Built-in chopping patterns for the riff machine's first step (`variant` picks one, wrapping).
pub fn built_in_riff_progression(variant: i32) -> Score {
    const SHAPES: &[(&str, &[(i64, i64, i32)])] = &[
        ("Pulse", &[(0, 2, 0), (2, 2, 0), (4, 2, 7), (6, 2, 0), (8, 2, 3), (10, 2, 0), (12, 2, 7), (14, 2, 5)]),
        ("Climb", &[(0, 3, 0), (3, 3, 2), (6, 2, 3), (8, 3, 5), (11, 3, 7), (14, 2, 10)]),
        ("Offbeat", &[(2, 2, 0), (6, 2, 0), (10, 2, 7), (14, 2, 5)]),
        ("Gallop", &[(0, 1, 0), (1, 1, 0), (2, 2, 12), (4, 1, 0), (5, 1, 0), (6, 2, 10), (8, 1, 0), (9, 1, 0), (10, 2, 7), (12, 4, 5)]),
        ("Long", &[(0, 6, 0), (6, 2, 3), (8, 6, 5), (14, 2, 7)]),
        ("Syncopated", &[(0, 3, 0), (3, 3, 0), (6, 2, 12), (8, 3, 7), (11, 3, 5), (14, 2, 3)]),
    ];
    let v = ((variant % SHAPES.len() as i32) + SHAPES.len() as i32) % SHAPES.len() as i32;
    riff_shape(SHAPES[v as usize].0, SHAPES[v as usize].1, false)
}

pub fn built_in_riff_progression_count() -> i32 {
    6
}

/// Built-in chord shapes for the riff machine's second step (colour 4: held to the note end).
pub fn built_in_riff_chord(variant: i32) -> Score {
    const SHAPES: &[(&str, &[(i64, i64, i32)])] = &[
        ("Single", &[(0, 16, 0)]),
        ("Fifth", &[(0, 16, 0), (0, 16, 7)]),
        ("Minor triad", &[(0, 16, 0), (0, 16, 3), (0, 16, 7)]),
        ("Major triad", &[(0, 16, 0), (0, 16, 4), (0, 16, 7)]),
        ("Octaves", &[(0, 16, 0), (0, 16, 12)]),
        ("Minor 7th", &[(0, 16, 0), (0, 16, 3), (0, 16, 7), (0, 16, 10)]),
    ];
    let v = ((variant % SHAPES.len() as i32) + SHAPES.len() as i32) % SHAPES.len() as i32;
    riff_shape(SHAPES[v as usize].0, SHAPES[v as usize].1, true)
}

pub fn built_in_riff_chord_count() -> i32 {
    6
}

/// Runs the riff chain. Without `on_existing_notes`, the notes at `indices` are replaced by one note of `bars`
/// bars at key 48 before the steps run. Returns the indices of the riff's notes.
pub fn riff_machine(pattern: &mut Pattern, indices: &[i32], o: &RiffOptions, meter: Meter) -> Vec<i32> {
    let mut work = Pattern::default();
    let valid = valid_sorted(pattern, indices);
    if o.on_existing_notes {
        for &i in &valid {
            work.notes.edit().push(pattern.notes[i as usize].clone());
        }
    }
    {
        let notes = pattern.notes.edit();
        for &i in valid.iter().rev() {
            notes.remove(i as usize);
        }
    }
    if !o.on_existing_notes {
        let base = Note {
            start: o.start,
            length: o.bars.clamp(1, 64) as i64 * bar_ticks(meter),
            channel: o.channel,
            key: 48,
            velocity: 100.0 / 128.0,
            ..Default::default()
        };
        work.notes.edit().push(base);
    }
    work.sort_notes();
    let all = |w: &Pattern| -> Vec<i32> { (0..w.notes.size() as i32).collect() };
    let last = o.steps_up_to.clamp(0, 7);
    for step in 0..=last {
        if !o.enabled[step as usize] || work.notes.is_empty() {
            continue;
        }
        match step {
            0 => {
                let src = if o.progression.notes.is_empty() { built_in_riff_progression(0) } else { o.progression.clone() };
                let a = all(&work);
                chop(&mut work, &a, &src, &o.progression_chop);
            }
            1 => {
                let src = if o.chord.notes.is_empty() { built_in_riff_chord(0) } else { o.chord.clone() };
                let a = all(&work);
                chop(&mut work, &a, &src, &o.chord_chop);
            }
            2 => {
                let a = all(&work);
                arpeggiate(&mut work, &a, &o.arp);
            }
            3 => {
                let a = all(&work);
                flip(&mut work, &a, o.flip_time, o.flip_pitch, false);
            }
            4 => {
                let a = all(&work);
                randomise(&mut work, &a, &o.levels);
            }
            5 => {
                let a = all(&work);
                articulate(&mut work, &a, &o.articulation, meter);
            }
            6 => {
                let src = if o.groove.notes.is_empty() { grid_score(TICKS_PER_STEP, 0.0) } else { o.groove.clone() };
                let a = all(&work);
                quantize(&mut work, &a, &src, &o.groove_options);
            }
            7 => {
                let a = all(&work);
                limit(&mut work, &a, &o.fit);
                if o.fit_scale > 0 {
                    let a = all(&work);
                    snap_notes_to_scale(&mut work, &a, o.fit_root, o.fit_scale);
                }
            }
            _ => {}
        }
        work.sort_notes();
    }
    let first = pattern.notes.size();
    {
        let notes = pattern.notes.edit();
        for n in work.notes.iter() {
            let mut n = n.clone();
            n.channel = o.channel;
            notes.push(n);
        }
    }
    let mut tagged: Vec<(Note, bool)> = pattern.notes.iter().enumerate().map(|(i, n)| (n.clone(), i >= first)).collect();
    tagged.sort_by(|a, b| a.0.start.cmp(&b.0.start));
    let notes = pattern.notes.edit();
    let mut result = Vec::new();
    for (i, (n, is_new)) in tagged.into_iter().enumerate() {
        notes[i] = n;
        if is_new {
            result.push(i as i32);
        }
    }
    result
}


// ------------------------------------------------------------------------------------------------- script-like tools

/// True at a step that hits in the Euclidean (Bjorklund) rhythm.
pub fn euclidean_hit(steps: i32, pulses: i32, rotation: i32, step: i32) -> bool {
    if steps <= 0 || pulses <= 0 {
        return false;
    }
    let pulses = pulses.min(steps);
    let s = (step + rotation).rem_euclid(steps);
    (s * pulses) % steps < pulses
}

#[derive(Clone, Copy, Debug)]
pub struct EuclideanOptions {
    pub steps: i32,
    pub pulses: i32,
    pub rotation: i32,
    pub step_ticks: i64,
    pub start: i64,
    pub length: i64,
    pub channel: i32,
    pub key: i32,
    pub velocity: f32,
    /// Note length as a fraction of a step.
    pub gate: f32,
    /// Extra velocity on the first hit of each cycle.
    pub accent: f32,
}

impl Default for EuclideanOptions {
    fn default() -> Self {
        Self { steps: 16, pulses: 5, rotation: 0, step_ticks: TICKS_PER_STEP, start: 0, length: 4 * 4 * TICKS_PER_STEP, channel: 0, key: 60, velocity: 0.78, gate: 1.0, accent: 0.0 }
    }
}

/// Removes `replace` (note indices) and writes the rhythm; returns the new notes' indices.
pub fn euclidean(pattern: &mut Pattern, replace: &[i32], o: &EuclideanOptions) -> Vec<i32> {
    let step_ticks = o.step_ticks.max(1);
    let count = (o.length.max(0) / step_ticks) as i32;
    let mut added: Vec<Note> = Vec::new();
    let mut first = true;
    for step in 0..count {
        if step % o.steps.max(1) == 0 {
            first = true;
        }
        if !euclidean_hit(o.steps, o.pulses, o.rotation, step) {
            continue;
        }
        added.push(Note {
            start: o.start + step as i64 * step_ticks,
            length: ((step_ticks as f64 * o.gate.clamp(0.05, 1.0) as f64).round() as i64).max(1),
            channel: o.channel,
            key: o.key.clamp(0, 127),
            velocity: (o.velocity + if first { o.accent } else { 0.0 }).clamp(0.0, 1.0),
            ..Default::default()
        });
        first = false;
    }
    let doomed = valid_sorted(pattern, replace);
    let notes = pattern.notes.edit();
    for &i in doomed.iter().rev() {
        notes.remove(i as usize);
    }
    let base = notes.len() as i32;
    let added_count = added.len() as i32;
    notes.extend(added);
    (0..added_count).map(|k| base + k).collect()
}

#[derive(Clone, Copy, Debug)]
pub struct HumanizeOptions {
    /// Maximum timing shift in ticks (both ways, never before 0).
    pub timing: i64,
    pub velocity: f32,
    /// Maximum relative length change.
    pub length: f32,
    pub softer_offbeats: bool,
    pub seed: u32,
}

impl Default for HumanizeOptions {
    fn default() -> Self {
        Self { timing: 6, velocity: 0.08, length: 0.05, softer_offbeats: true, seed: 1 }
    }
}

/// Small, musical irregularities; notes of one chord (same start) move together.
pub fn humanize(pattern: &mut Pattern, indices: &[i32], o: &HumanizeOptions) {
    let mut random = XorRandom::new(o.seed);
    let targets = valid_sorted(pattern, indices);
    // Draws first, in the C++ order (two per timing/velocity, one for length, every note).
    let draws: Vec<(f32, f32, f32)> = targets.iter().map(|_| {
        let rt = (random.bipolar(true) + random.bipolar(true)) * 0.5;
        let rv = (random.bipolar(true) + random.bipolar(true)) * 0.5;
        let rl = random.bipolar(true);
        (rt, rv, rl)
    }).collect();
    let mut chord_shift: Vec<(i64, i64)> = Vec::new();
    let notes = pattern.notes.edit();
    for (idx, &i) in targets.iter().enumerate() {
        let (rt, rv, rl) = draws[idx];
        let n = &mut notes[i as usize];
        if o.timing > 0 {
            let shift = match chord_shift.iter().find(|(s, _)| *s == n.start) {
                Some((_, shift)) => *shift,
                None => {
                    let shift = (o.timing as f64 * rt as f64).round() as i64;
                    chord_shift.push((n.start, shift));
                    shift
                }
            };
            n.start = (n.start + shift).max(0);
        }
        let mut v = n.velocity + o.velocity * rv;
        if o.softer_offbeats && n.start % PPQ != 0 {
            v -= o.velocity * 0.5;
        }
        n.velocity = v.clamp(0.0, 1.0);
        if o.length > 0.0 {
            n.length = ((n.length as f64 * (1.0 + o.length as f64 * rl as f64)).round() as i64).max(1);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RepeatOptions {
    pub rate: i64,
    pub gate: f32,
    pub decay: f32,
    /// Semitones added at each repeat (0 = same key).
    pub pitch_step: i32,
}

impl Default for RepeatOptions {
    fn default() -> Self {
        Self { rate: TICKS_PER_STEP, gate: 0.5, decay: 0.9, pitch_step: 0 }
    }
}

/// Each note becomes repeats every `rate` ticks over its length (gate = repeat length / rate), the
/// velocity multiplied by `decay` at each repeat. Returns the indices of all the resulting notes.
pub fn repeat_notes(pattern: &mut Pattern, indices: &[i32], o: &RepeatOptions) -> Vec<i32> {
    let rate = o.rate.max(1);
    let targets = valid_sorted(pattern, indices);
    let gate = ((rate as f64 * o.gate.clamp(0.05, 1.0) as f64).round() as i64).max(1);
    let mut added: Vec<Note> = Vec::new();
    let mut shrinks: Vec<(usize, i64)> = Vec::new();
    for &i in &targets {
        let base_note = pattern.notes[i as usize].clone();
        let end = base_note.start + base_note.length;
        let mut velocity = base_note.velocity;
        let mut k = 1i32;
        let mut t = base_note.start + rate;
        while t < end {
            velocity *= o.decay.clamp(0.0, 1.5);
            let mut copy = base_note.clone();
            copy.start = t;
            copy.length = gate.min(end - t);
            copy.velocity = velocity.clamp(0.0, 1.0);
            copy.key = (base_note.key + k * o.pitch_step).clamp(0, 127);
            added.push(copy);
            t += rate;
            k += 1;
        }
        shrinks.push((i as usize, gate.min(base_note.length)));
    }
    let notes = pattern.notes.edit();
    for (i, length) in shrinks {
        notes[i].length = length;
    }
    let base = notes.len() as i32;
    let added_count = added.len() as i32;
    notes.extend(added);
    let mut out = targets;
    out.extend((0..added_count).map(|k| base + k));
    out
}

// ------------------------------------------------------------------------------------------------- selection / colour

fn in_time_order(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    let mut list = valid_sorted(pattern, indices);
    list.sort_by(|&a, &b| {
        let na = &pattern.notes.vec()[a as usize];
        let nb = &pattern.notes.vec()[b as usize];
        (na.start, na.key).cmp(&(nb.start, nb.key))
    });
    list
}

/// Indices of notes whose velocity is in [low, high] (inclusive, epsilon 1e-6), in sorted index order.
pub fn select_by_velocity(pattern: &Pattern, indices: &[i32], low: f32, high: f32) -> Vec<i32> {
    valid_sorted(pattern, indices)
        .into_iter()
        .filter(|&i| {
            let v = pattern.notes.vec()[i as usize].velocity;
            v >= low - 1.0e-6 && v <= high + 1.0e-6
        })
        .collect()
}

/// The `fraction` loudest (or quietest) notes, returned in sorted index order.
pub fn select_loudest(pattern: &Pattern, indices: &[i32], fraction: f32, loudest: bool) -> Vec<i32> {
    let mut list = valid_sorted(pattern, indices);
    if list.is_empty() {
        return list;
    }
    list.sort_by(|&a, &b| {
        let va = pattern.notes.vec()[a as usize].velocity;
        let vb = pattern.notes.vec()[b as usize].velocity;
        let ord = va.partial_cmp(&vb).unwrap_or(std::cmp::Ordering::Equal);
        if loudest { ord.reverse() } else { ord }
    });
    let keep = ((list.len() as f64) * (fraction.clamp(0.0, 1.0) as f64)).round() as usize;
    let keep = keep.max(1).min(list.len());
    list.truncate(keep);
    list.sort_unstable();
    list
}

/// Indices in `all` that are not in `selected` (both treated as sets).
pub fn invert_selection(all: &[i32], selected: &[i32]) -> Vec<i32> {
    let mut a = all.to_vec();
    let mut b = selected.to_vec();
    a.sort_unstable();
    a.dedup();
    b.sort_unstable();
    b.dedup();
    let mut out = Vec::new();
    let mut j = 0usize;
    for &x in &a {
        while j < b.len() && b[j] < x {
            j += 1;
        }
        if j >= b.len() || b[j] != x {
            out.push(x);
        }
    }
    out
}

/// Indices of notes with the given colour.
pub fn select_by_colour(pattern: &Pattern, indices: &[i32], colour: i32) -> Vec<i32> {
    valid_sorted(pattern, indices)
        .into_iter()
        .filter(|&i| pattern.notes.vec()[i as usize].colour == colour)
        .collect()
}

/// Every other note in time order (0-based: 0,2,4,...), returned in sorted index order.
pub fn select_odd(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    let list = in_time_order(pattern, indices);
    let mut out: Vec<i32> = list.iter().copied().step_by(2).collect();
    out.sort_unstable();
    out
}

/// Picks notes at random with probability `fraction` (deterministic for a given seed).
pub fn select_random(pattern: &Pattern, indices: &[i32], fraction: f32, seed: u32) -> Vec<i32> {
    let mut random = XorRandom::new(seed);
    let f = fraction.clamp(0.0, 1.0);
    valid_sorted(pattern, indices)
        .into_iter()
        .filter(|_| random.next() < f)
        .collect()
}

/// Indices of muted notes.
pub fn select_muted(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    valid_sorted(pattern, indices)
        .into_iter()
        .filter(|&i| pattern.notes.vec()[i as usize].muted)
        .collect()
}

/// Notes that start before the furthest end seen so far on the same key (per key, time order).
pub fn select_overlapping(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    let list = in_time_order(pattern, indices);
    let mut reach: std::collections::BTreeMap<i32, i64> = std::collections::BTreeMap::new();
    let mut out = Vec::new();
    for i in list {
        let n = &pattern.notes.vec()[i as usize];
        let end = n.start + n.length;
        if let Some(r) = reach.get_mut(&n.key) {
            if n.start < *r {
                out.push(i);
                if end > *r {
                    *r = end;
                }
            } else {
                *r = end;
            }
        } else {
            reach.insert(n.key, end);
        }
    }
    out.sort_unstable();
    out
}

/// Notes fully inside another note on the same key; for exact duplicates, only the later one in time order counts.
pub fn select_stacked(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    let list = in_time_order(pattern, indices);
    let mut out = Vec::new();
    for a in 0..list.len() {
        let n = &pattern.notes.vec()[list[a] as usize];
        let mut stacked = false;
        for b in 0..list.len() {
            if a == b {
                continue;
            }
            let o = &pattern.notes.vec()[list[b] as usize];
            if o.key != n.key || o.start > n.start || (o.start + o.length) < (n.start + n.length) {
                continue;
            }
            let same = o.start == n.start && (o.start + o.length) == (n.start + n.length);
            if !same || b < a {
                stacked = true;
                break;
            }
        }
        if stacked {
            out.push(list[a]);
        }
    }
    out.sort_unstable();
    out
}

fn next_group(pattern: &Pattern) -> i32 {
    pattern.notes.iter().fold(0, |top, n| top.max(n.group)) + 1
}

/// Grouping gives the notes a new group number (FL's Group Shift+G; one note is no group).
pub fn group_notes(pattern: &mut Pattern, indices: &[i32]) {
    let list = valid_sorted(pattern, indices);
    if list.len() < 2 {
        return;
    }
    let id = next_group(pattern);
    let notes = pattern.notes.edit();
    for i in list {
        notes[i as usize].group = id;
    }
}

/// Ungrouping clears the group number.
pub fn ungroup_notes(pattern: &mut Pattern, indices: &[i32]) {
    let list = valid_sorted(pattern, indices);
    let notes = pattern.notes.edit();
    for i in list {
        notes[i as usize].group = 0;
    }
}

/// The notes become one probability group that draws together, "Play one" (`play_one`) or "Play
/// all", at 100 % as in Live (one Chance marker per group; one note is no group).
pub fn group_chance(pattern: &mut Pattern, indices: &[i32], play_one: bool) {
    let list = valid_sorted(pattern, indices);
    if list.len() < 2 {
        return;
    }
    let id = pattern.notes.iter().fold(1, |id, n| id.max(n.chance_group + 1));
    let notes = pattern.notes.edit();
    for i in list {
        let n = &mut notes[i as usize];
        n.chance_group = id;
        n.chance_one = play_one;
        n.chance = 1.0; // a new group plays at 100 %
    }
}

/// Ungrouping keeps each note's chance.
pub fn ungroup_chance(pattern: &mut Pattern, indices: &[i32]) {
    let list = valid_sorted(pattern, indices);
    let notes = pattern.notes.edit();
    for i in list {
        let n = &mut notes[i as usize];
        n.chance_group = 0;
        n.chance_one = false;
    }
}

/// The notes of the same channel in `index`'s group (just `index` when it has none; empty when
/// `index` is not a note).
pub fn group_of(pattern: &Pattern, index: i32) -> Vec<i32> {
    if index < 0 || index as usize >= pattern.notes.size() {
        return Vec::new();
    }
    let n = &pattern.notes[index as usize];
    if n.group == 0 {
        return vec![index];
    }
    let (group, channel) = (n.group, n.channel);
    pattern.notes.iter().enumerate().filter(|(_, m)| m.group == group && m.channel == channel).map(|(i, _)| i as i32).collect()
}

/// Notes just pasted get new group numbers (each group of the copies its own), so copies never
/// join the originals' groups — probability groups too.
pub fn regroup(pattern: &mut Pattern, indices: &[i32]) {
    let list = valid_sorted(pattern, indices);
    let mut renamed: Vec<(i32, i32)> = Vec::new();
    let mut next = next_group(pattern);
    let mut renamed_chance: Vec<(i32, i32)> = Vec::new();
    let mut next_chance = pattern.notes.iter().fold(1, |id, n| id.max(n.chance_group + 1));
    let notes = pattern.notes.edit();
    for &i in &list {
        let n = &mut notes[i as usize];
        if n.group != 0 {
            match renamed.iter().find(|(old, _)| *old == n.group) {
                Some(&(_, new)) => n.group = new,
                None => {
                    renamed.push((n.group, next));
                    n.group = next;
                    next += 1;
                }
            }
        }
        if n.chance_group != 0 {
            match renamed_chance.iter().find(|(old, _)| *old == n.chance_group) {
                Some(&(_, new)) => n.chance_group = new,
                None => {
                    renamed_chance.push((n.chance_group, next_chance));
                    n.chance_group = next_chance;
                    next_chance += 1;
                }
            }
        }
    }
}

/// The groups of the `edited` notes take their chance (a group has one Chance marker, as in Live).
pub fn spread_group_chance(pattern: &mut Pattern, edited: &[i32]) {
    let list = valid_sorted(pattern, edited);
    let notes = pattern.notes.edit();
    for &i in &list {
        let (group, chance) = (notes[i as usize].chance_group, notes[i as usize].chance);
        if group == 0 {
            continue;
        }
        for n in notes.iter_mut() {
            if n.chance_group == group {
                n.chance = chance;
            }
        }
    }
}

/// General MIDI percussion name for a drum key (35..=81), or None.
pub fn general_midi_drum_name(key: i32) -> Option<&'static str> {
    const NAMES: [&str; 47] = [
        "Acoustic Bass Drum", "Bass Drum 1", "Side Stick", "Acoustic Snare", "Hand Clap",
        "Electric Snare", "Low Floor Tom", "Closed Hi-Hat", "High Floor Tom", "Pedal Hi-Hat",
        "Low Tom", "Open Hi-Hat", "Low-Mid Tom", "Hi-Mid Tom", "Crash Cymbal 1", "High Tom",
        "Ride Cymbal 1", "Chinese Cymbal", "Ride Bell", "Tambourine", "Splash Cymbal", "Cowbell",
        "Crash Cymbal 2", "Vibraslap", "Ride Cymbal 2", "Hi Bongo", "Low Bongo", "Mute Hi Conga",
        "Open Hi Conga", "Low Conga", "High Timbale", "Low Timbale", "High Agogo", "Low Agogo",
        "Cabasa", "Maracas", "Short Whistle", "Long Whistle", "Short Guiro", "Long Guiro",
        "Claves", "Hi Wood Block", "Low Wood Block", "Mute Cuica", "Open Cuica", "Mute Triangle",
        "Open Triangle",
    ];
    if (35..=81).contains(&key) {
        Some(NAMES[(key - 35) as usize])
    } else {
        None
    }
}

/// Sets the colour (clamped 0..15) on the given notes.
pub fn set_colour(pattern: &mut Pattern, indices: &[i32], colour: i32) {
    let c = colour.clamp(0, 15);
    let valid = valid_sorted(pattern, indices);
    let notes = pattern.notes.edit();
    for i in valid {
        notes[i as usize].colour = c;
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chops_a_note_into_the_pattern() {
        let mut pattern = Pattern::default();
        pattern.notes.edit().push(Note { start: 0, length: 960, key: 60, ..Default::default() });
        let source = grid_score(240, 0.0); // four sixteenths
        chop(&mut pattern, &[0], &source, &ChopOptions { time_mul: 4, ..Default::default() });
        let notes = pattern.notes.vec();
        assert_eq!(notes.len(), 4);
        assert_eq!(notes.iter().map(|n| n.start).collect::<Vec<_>>(), vec![0, 240, 480, 720]);
        assert!(notes.iter().all(|n| n.length == 240));
        // The time multiplier scales the pattern: x2 halves the piece count over the same note.
        let mut p2 = Pattern::default();
        p2.notes.edit().push(Note { start: 0, length: 960, key: 60, ..Default::default() });
        chop(&mut p2, &[0], &source, &ChopOptions { time_mul: 5, ..Default::default() });
        assert_eq!(p2.notes.vec().len(), 2);
    }

    #[test]
    fn claw_removes_a_slice_of_each_period() {
        let mut pattern = Pattern::default();
        pattern.notes.edit().push(Note { start: 0, length: 960, ..Default::default() });
        // period 960, trash 4/4: four slices, one removed, the rest stretched back over the period.
        claw(&mut pattern, &[0], &ClawOptions { period: 0, trash: 3, stretch: false, ..Default::default() });
        assert_eq!(pattern.notes.vec()[0].length, 720);
        // With stretch, the remaining time fills the period again.
        let mut p3 = Pattern::default();
        p3.notes.edit().push(Note { start: 0, length: 960, ..Default::default() });
        claw(&mut p3, &[0], &ClawOptions { period: 0, trash: 3, stretch: true, ..Default::default() });
        assert_eq!(p3.notes.vec()[0].length, 960);
        // (none) removes nothing.
        let mut p2 = Pattern::default();
        p2.notes.edit().push(Note { start: 0, length: 960, ..Default::default() });
        claw(&mut p2, &[0], &ClawOptions { trash: 9, ..Default::default() });
        assert_eq!(p2.notes.vec()[0].length, 960);
    }

    #[test]
    fn articulate_shortens_to_the_room() {
        let mut pattern = Pattern::default();
        pattern.notes.edit().push(Note { start: 0, length: 960, ..Default::default() });
        pattern.notes.edit().push(Note { start: 960, length: 480, ..Default::default() });
        let options = ArticulateOptions { multiply: 50, ..Default::default() };
        articulate(&mut pattern, &[0, 1], &options, Meter::default());
        assert_eq!(pattern.notes.vec()[0].length, 480); // half the room to the next note
        assert_eq!(pattern.notes.vec()[1].length, 1440); // the room to the bar's end

        // With the notes' own lengths, the second note is halved too.
        let mut p2 = Pattern::default();
        p2.notes.edit().push(Note { start: 0, length: 960, ..Default::default() });
        p2.notes.edit().push(Note { start: 960, length: 480, ..Default::default() });
        articulate(&mut p2, &[0, 1], &ArticulateOptions { multiply: 50, use_lengths: true, ..Default::default() }, Meter::default());
        assert_eq!(p2.notes.vec()[1].length, 240);
    }

    #[test]
    fn articulate_presets() {
        assert_eq!(articulate_preset(ArticulatePreset::Staccato).multiply, 20);
        assert!(articulate_preset(ArticulatePreset::ChopChordsOnly).chop_chords);
        assert_eq!(articulate_preset(ArticulatePreset::SmallGaps).gap, 20);
    }

    #[test]
    fn parses_and_names_progressions() {
        let chords = parse_progression("I-V-vi-IV", 0, false).unwrap();
        assert_eq!(chords.len(), 4);
        assert_eq!(chord_name(&chords[0]), "C");
        assert_eq!(chord_name(&chords[1]), "G");
        assert_eq!(chord_name(&chords[2]), "Am");
        assert_eq!(chord_name(&chords[3]), "F");
        assert_eq!(to_numerals(&chords, 0), "I-V-vi-IV");

        let minor = parse_progression("i-iv-v", 9, true).unwrap();
        assert_eq!(chord_name(&minor[0]), "Am");
        assert_eq!(chord_name(&minor[1]), "Dm");
        assert_eq!(chord_name(&minor[2]), "Em");

        let jazzy = parse_progression("ii7 V7 I∆", 0, false).unwrap();
        assert_eq!(chord_name(&jazzy[0]), "Dm7");
        assert_eq!(chord_name(&jazzy[1]), "G7");
        assert_eq!(chord_name(&jazzy[2]), "Cmaj7");

        let slash = parse_progression("IV/♭VII", 0, false).unwrap();
        assert_eq!(slash[0].root, 5); // F
        assert_eq!(slash[0].bass, 10); // Bb
        assert_eq!(chord_name(&slash[0]), "F/A#"); // chordName spells sharps

        assert!(parse_progression("", 0, false).is_none());
        assert!(parse_progression("I-?", 0, false).is_none());
    }

    #[test]
    fn progression_presets() {
        let text = "I-V-vi-IV: Pop\n-Minor\ni-iv-v-i: Sad\nnonsense";
        let presets = parse_progression_presets(text);
        assert_eq!(presets.len(), 2);
        assert_eq!(presets[0].numerals, "I-V-vi-IV");
        assert!(!presets[0].minor);
        assert_eq!(presets[1].numerals, "i-iv-v-i");
        assert!(presets[1].minor);
        // Every built-in progression is readable.
        assert_eq!(built_in_progressions().len(), 10);
        for p in built_in_progressions() {
            assert!(parse_progression(&p.numerals, 0, p.minor).is_some(), "{}", p.numerals);
        }
    }

    #[test]
    fn generates_deterministic_progressions() {
        let a = generate_progression(0, false, 8, 0.0, 42);
        let b = generate_progression(0, false, 8, 0.0, 42);
        assert_eq!(a, b);
        assert_eq!(a.len(), 8);
        // At adventure 0 no seventh / colour is added.
        assert!(a.iter().all(|c| c.intervals.len() == 3));
        // Every root is a pitch class and the first degree is the tonic.
        assert_eq!(a[0].root, 0);
        assert!(a.iter().all(|c| (0..12).contains(&c.root)));
        let other = generate_progression(0, false, 8, 0.0, 43);
        assert_ne!(a, other);
    }

    #[test]
    fn rhythm_presets() {
        let text = "Straight,0,>,>,>,>\nRandom,0,r,r,r\nHalf,0,>,-,-,-\n";
        let presets = parse_rhythm_presets(text);
        assert_eq!(presets.len(), 2);
        assert_eq!(presets[0].cells, ">>>>");
        assert_eq!(presets[1].cells, ">---");
    }

    #[test]
    fn writes_a_progression_as_notes() {
        let mut pattern = Pattern::default();
        let chords = parse_progression("I-V", 0, false).unwrap();
        let options = ChordWriteOptions { chord_length: 960, bass_note: false, voice_lead: false, ..Default::default() };
        let added = write_progression(&mut pattern, 0, 0, &chords, &options);
        assert_eq!(added, vec![0, 1, 2, 3, 4, 5]);
        let notes = pattern.notes.vec();
        assert_eq!(notes.len(), 6);
        // C major from C5 (octave 4: baseC = 60).
        assert_eq!(notes.iter().filter(|n| n.start == 0).map(|n| n.key).collect::<Vec<_>>(), vec![60, 64, 67]);
        assert_eq!(notes.iter().filter(|n| n.start == 960).map(|n| n.key).collect::<Vec<_>>(), vec![67, 71, 74]);
        // With a bass note there is one more note per hit.
        let mut p2 = Pattern::default();
        write_progression(&mut p2, 0, 0, &chords, &ChordWriteOptions { chord_length: 960, bass_note: true, ..Default::default() });
        assert_eq!(p2.notes.size(), 8);
        // Rhythm cells split the hits: ">->-" makes two hits per chord.
        let mut p3 = Pattern::default();
        let rhythm: String = ">->-".repeat(4); // 16 cells over the 4-bar block: two hits per bar
        write_progression(&mut p3, 0, 0, &chords, &ChordWriteOptions { chord_length: 960, bass_note: false, rhythm, ..Default::default() });
        assert_eq!(p3.notes.size(), 12);
    }

    #[test]
    fn detects_chords_from_keys() {
        let c = detect_chord(vec![60, 64, 67], false).unwrap();
        assert_eq!((c.root, c.bass, c.name.as_str()), (0, 0, "C"));
        let am = detect_chord(vec![57, 60, 64], false).unwrap();
        assert_eq!((am.root, am.name.as_str()), (9, "Am"));
        let slash = detect_chord(vec![52, 60, 64, 67], false).unwrap(); // E C E G
        assert_eq!(slash.name, "C/E");
        let flat = detect_chord(vec![58, 61, 65], true).unwrap();
        assert_eq!(flat.name, "Bbm");
        assert!(detect_chord(vec![60], false).is_none());
        assert!(detect_chord(vec![60, 61], false).is_none()); // no template
        // Out-of-range keys are ignored.
        assert_eq!(detect_chord(vec![-5, 60, 64, 67, 300], false).unwrap().name, "C");
    }

    #[test]
    fn score_notes_to_model_notes() {
        let score = Score {
            name: String::new(),
            notes: vec![ScoreNote {
                start: -5,
                length: 0,
                key: 200,
                velocity: 2.0,
                pan: -3.0,
                colour: 99,
                ..Default::default()
            }],
        };
        let notes = notes_from_score(&score, 3);
        assert_eq!(notes[0].start, 0);
        assert_eq!(notes[0].length, TICKS_PER_STEP);
        assert_eq!(notes[0].channel, 3);
        assert_eq!(notes[0].key, 127);
        assert_eq!(notes[0].velocity, 1.0);
        assert_eq!(notes[0].pan, -1.0);
        assert_eq!(notes[0].colour, 15);
    }

    #[test]
    fn writes_an_fl_score() {
        let notes = vec![
            Note { start: 0, length: 240, key: 60, velocity: 1.0, ..Default::default() },
            Note { start: 480, length: 120, key: 64, velocity: 0.5, slide: true, ..Default::default() },
        ];
        let bytes = write_score(&notes);
        assert_eq!(&bytes[0..4], b"FLhd");
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 0x10); // score format
        assert_eq!(u16::from_le_bytes([bytes[10], bytes[11]]), 1); // one channel
        assert_eq!(u16::from_le_bytes([bytes[12], bytes[13]]), 960); // PPQ
        assert_eq!(&bytes[14..18], b"FLdt");
        let size = u32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]) as usize;
        assert_eq!(size, bytes.len() - 22);

        // The event stream: the 0xC7 version text, the 0x41 pattern word, then the 0xE0 note records.
        let read_len = |at: &mut usize| -> usize {
            let mut len = 0usize;
            let mut shift = 0;
            loop {
                let b = bytes[*at];
                *at += 1;
                len |= ((b & 0x7f) as usize) << shift;
                shift += 7;
                if b & 0x80 == 0 {
                    return len;
                }
            }
        };
        let mut at = 22;
        assert_eq!(bytes[at], 0xC7);
        at += 1;
        let len = read_len(&mut at);
        at += len;
        assert_eq!(bytes[at], 0x41);
        at += 3;
        assert_eq!(bytes[at], 0xE0);
        at += 1;
        let len = read_len(&mut at);
        let records = &bytes[at..at + len];
        assert_eq!(records.len(), 48); // two 24-byte records
        assert_eq!(u32::from_le_bytes([records[0], records[1], records[2], records[3]]), 0);
        assert_eq!(u16::from_le_bytes([records[4], records[5]]), 0x4000);
        assert_eq!(u16::from_le_bytes([records[6], records[7]]), 0); // channel field
        assert_eq!(u32::from_le_bytes([records[8], records[9], records[10], records[11]]), 240);
        assert_eq!(u16::from_le_bytes([records[12], records[13]]), 60);
        // The second record carries the slide flag.
        assert_eq!(u16::from_le_bytes([records[24 + 4], records[24 + 5]]), 0x4008);
    }

    #[test]
    fn score_length_and_grid() {
        let empty = Score::default();
        assert_eq!(empty.length(), 0);
        let score = Score {
            name: "s".into(),
            notes: vec![ScoreNote { start: 0, length: 0, ..Default::default() }, ScoreNote { start: 480, length: 240, ..Default::default() }],
        };
        assert_eq!(score.length(), 720);

        let grid = grid_score(240, 0.0);
        assert_eq!(grid.notes.len(), 4); // four sixteenths in a beat
        assert_eq!(grid.notes[1].start, 240);
        assert_eq!(grid.notes[3].start, 720);
        // Swing delays the odd steps by up to half a step.
        let swung = grid_score(240, 1.0);
        assert_eq!(swung.notes[0].start, 0);
        assert_eq!(swung.notes[1].start, 360);
        assert_eq!(swung.notes[2].start, 480);
        // A step wider than a beat is clamped.
        assert_eq!(grid_score(2000, 0.0).notes.len(), 1);
    }

    #[test]
    fn quantize_pulls_notes_to_the_groove() {
        let mut pattern = Pattern::default();
        pattern.notes.edit().push(Note { start: 100, length: 100, velocity: 0.8, ..Default::default() });
        let groove = grid_score(480, 0.0); // two points per beat
        quantize(&mut pattern, &[0], &groove, &QuantizeOptions::default());
        assert_eq!(pattern.notes.vec()[0].start, 50); // halfway from 100 to the point at 0

        // A template level of 0 at full velocity strength drives the note's velocity to 0, so it is dropped.
        let mut p2 = Pattern::default();
        p2.notes.edit().push(Note { start: 0, length: 100, velocity: 0.5, ..Default::default() });
        let silent = Score { name: String::new(), notes: vec![ScoreNote { start: 0, length: 100, velocity: 0.0, ..Default::default() }] };
        let options = QuantizeOptions { levels: LevelStrengths { velocity: 1.0, ..Default::default() }, ..Default::default() };
        quantize(&mut p2, &[0], &silent, &options);
        assert!(p2.notes.vec().is_empty());
    }

    #[test]
    fn flam_presets_and_offsets() {
        assert_eq!(flam_preset(FlamPreset::DoubleStroke), FlamOptions { time: 192, velocity: 85, absolute: false, before: false });
        assert!(flam_preset(FlamPreset::EarlyFlam).before);
        // Relative: 192 is one step (240 ticks).
        assert_eq!(flam_offset(&FlamOptions { time: 192, absolute: false, ..Default::default() }, 120.0), TICKS_PER_STEP);
        assert_eq!(flam_offset(&FlamOptions { time: -96, absolute: false, ..Default::default() }, 120.0), -TICKS_PER_STEP / 2);
        // Absolute: 192 = 100 ms; at 120 BPM, 100 ms = 192 ticks.
        let absolute = FlamOptions { time: 192, absolute: true, ..Default::default() };
        assert_eq!(flam_offset(&absolute, 120.0), 192);
        // The time is clamped to ±192.
        assert_eq!(flam_offset(&FlamOptions { time: 900, absolute: false, ..Default::default() }, 120.0), TICKS_PER_STEP);
    }

    #[test]
    fn flam_adds_a_second_hit() {
        let mut pattern = Pattern::default();
        pattern.notes.edit().push(Note { start: 480, length: 240, velocity: 1.0, ..Default::default() });
        // A later hit (before = false, t > 0).
        flam(&mut pattern, &[0], &FlamOptions { time: 96, velocity: 64, absolute: false, before: false }, 120.0);
        let notes = pattern.notes.vec();
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].start, 480);
        assert_eq!(notes[1].start, 480 + 120);
        assert!((notes[1].velocity - 0.5).abs() < 1e-6);
        // The extra hit is shortened so it does not pass the original's end.
        assert!(notes[1].length <= 240);
    }

    #[test]
    fn lfo_period_and_curve() {
        // The default speed is halfway up the range: beat × 2^2 = four beats.
        assert!((lfo_period(20480) - 4.0 * BEAT_TICKS as f64).abs() < 1e-6);
        assert_eq!(lfo_period(40960), BEAT_TICKS as f64 / 8.0);
        assert_eq!(lfo_period(0), 128.0 * BEAT_TICKS as f64);
        let curve = lfo_curve(&LfoOptions::default(), 64);
        assert_eq!(curve.len(), 64);
        assert!(curve.iter().all(|v| (0.0..=1.0).contains(v)));
        // A square wave is only ever at its two levels.
        let square = lfo_curve(&LfoOptions { shape: LFO_SQUARE, ..Default::default() }, 32);
        // centre 0.5 ± range/2 = 0.25 / 0.75
        assert!(square.iter().all(|v| (*v - 0.25).abs() < 1e-6 || (*v - 0.75).abs() < 1e-6));
        // A zero range holds the value wheel.
        let flat = lfo_curve(&LfoOptions { start_range: 0, ..Default::default() }, 8);
        assert!(flat.iter().all(|v| (*v - flat[0]).abs() < 1e-6));
    }

    #[test]
    fn score_round_trips_through_an_fsc() {
        // Proll168gTests.inc: Save score as / Open score round trip.
        let mut notes = vec![
            Note { start: 0, length: 480, key: 60, velocity: 100.0 / 128.0, channel: 5, ..Default::default() },
            Note { start: 960, length: 240, key: 67, pan: -0.5, slide: true, colour: 3, channel: 5, ..Default::default() },
            Note { start: 1920, length: 960, key: 72, muted: true, porta: true, fine_pitch: 30.0, channel: 5, ..Default::default() },
        ];
        for n in &mut notes {
            n.velocity = if n.key == 60 { 100.0 / 128.0 } else { n.velocity };
        }
        let bytes = write_score(&notes);
        assert_eq!(&bytes[8..10], &[0x10, 0]);
        let score = parse_score(&bytes).expect("score");
        assert_eq!(score.notes.len(), 3);
        let back = notes_from_score(&score, 2);
        for (b, o) in back.iter().zip(&notes) {
            assert_eq!((b.start, b.length, b.key, b.channel), (o.start, o.length, o.key, 2));
            assert!((b.velocity - o.velocity).abs() < 0.01 && (b.pan - o.pan).abs() < 0.02);
            assert_eq!((b.slide, b.muted, b.porta, b.colour), (o.slide, o.muted, o.porta, o.colour));
            assert!((b.fine_pitch - o.fine_pitch).abs() < 0.5);
        }
        assert!(parse_score(&[1, 2, 3]).is_none());
        assert!(parse_score(&bytes[..30]).is_none());
    }

    #[test]
    fn event_score_round_trips() {
        // Issues178aTests.inc: event score round trip + a note score is not an event score.
        let events = vec![
            PatternEvent { tick: 0, value: (140.0f32.ln() / 5.0f32.ln()).recip().min(1.0) },
            PatternEvent { tick: PPQ / 2, value: 0.25 },
            PatternEvent { tick: 7 * PPQ, value: 1.0 },
        ];
        let events = vec![
            PatternEvent { tick: 0, value: events[0].value },
            events[1],
            events[2],
        ];
        let bytes = write_event_score(&events, 0);
        assert_eq!(&bytes[8..10], &[0x18, 0]);
        assert_eq!(parse_event_score(&bytes), Some(events.clone()));
        assert!(parse_event_score(&write_score(&[Note::default()])).is_none());
        assert!(parse_event_score(&[1, 2, 3]).is_none());
    }

    #[test]
    fn event_score_from_real_fl_file() {
        // Issues178aTests.inc: head/last record of a real FL 2026.1.7 "Save automation as" (control 5).
        let file: &[u8] = &[
            0x46, 0x4c, 0x68, 0x64, 0x06, 0x00, 0x00, 0x00, 0x18, 0x00, 0x21, 0x00, 0x60, 0x00, 0x46, 0x4c, 0x64, 0x74, 0x81, 0x00,
            0x00, 0x00, 0xc7, 0x0c, 0x32, 0x36, 0x2e, 0x31, 0x2e, 0x37, 0x2e, 0x35, 0x36, 0x35, 0x34, 0x00, 0x9f, 0x16, 0x16, 0x00,
            0x00, 0xa9, 0x0f, 0x00, 0x00, 0x00, 0x1c, 0x01, 0xac, 0x01, 0x01, 0x00, 0xc0, 0x36, 0x46, 0x00, 0x4c, 0x00, 0x20, 0x00,
            0x53, 0x00, 0x74, 0x00, 0x75, 0x00, 0x64, 0x00, 0x69, 0x00, 0x6f, 0x00, 0x20, 0x00, 0x32, 0x00, 0x36, 0x00, 0x2e, 0x00,
            0x31, 0x00, 0x2e, 0x00, 0x37, 0x00, 0x2e, 0x00, 0x35, 0x00, 0x36, 0x00, 0x35, 0x00, 0x34, 0x00, 0x2e, 0x00, 0x35, 0x00,
            0x36, 0x00, 0x35, 0x00, 0x34, 0x00, 0x00, 0x00, 0x25, 0x01, 0x41, 0x00, 0x00, 0xdf, 0x24, 0x25, 0x00, 0x00, 0x00, 0x05,
            0x00, 0x00, 0x00, 0x27, 0x31, 0x44, 0x3d, 0x26, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x0e, 0x2d, 0x45, 0x3d, 0x2b,
            0x01, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0xa0, 0x9a, 0xe2, 0x3d,
        ];
        let events = parse_event_score(file).expect("events");
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].tick, 37 * PPQ / 96);
        assert_eq!(events[2].tick, 299 * PPQ / 96);
        let written = write_event_score(&events, 5);
        assert_eq!(written[written.len() - 8], 5);
        assert_eq!(parse_event_score(&written), Some(events));
    }

    #[test]
    fn riff_mirror_before_levels_leaves_levels() {
        // QuickWins190vtTests.inc QW-F14: previewing up to step 3 (stepsUpTo=3) mirrors, levels untouched.
        let mut p = Pattern::default();
        for k in 0..4i64 {
            p.notes.edit().push(Note { start: k * PPQ, length: PPQ, key: 60 + 2 * k as i32, velocity: 0.5, ..Default::default() });
        }
        let mut r = RiffOptions { on_existing_notes: true, flip_time: false, flip_pitch: true, steps_up_to: 3, ..Default::default() };
        r.enabled = [false; 8];
        r.enabled[3] = true;
        r.enabled[4] = true;
        r.levels.velocity = 0.5;
        riff_machine(&mut p, &[0, 1, 2, 3], &r, Meter::default());
        let notes = p.notes.vec();
        assert!(notes.iter().all(|n| n.velocity == 0.5));
        assert!(notes.iter().any(|n| n.start == 0 && n.key != 60));
    }

    #[test]
    fn riff_built_ins_and_chop_chain() {
        assert_eq!(built_in_riff_progression_count(), 6);
        assert_eq!(built_in_riff_chord_count(), 6);
        assert_eq!(built_in_riff_progression(-1).name, "Syncopated");
        assert!(built_in_riff_chord(0).notes.iter().all(|n| n.colour == 4));
        // Default chain on a fresh 1-bar riff: Prog chops the base note, Chord holds, Articulate, Fit snaps.
        let mut p = Pattern::default();
        let mut r = RiffOptions { bars: 1, ..Default::default() };
        r.enabled = [true, false, false, false, false, false, false, false];
        let added = riff_machine(&mut p, &[], &r, Meter::default());
        assert!(!added.is_empty());
        assert_eq!(added.len(), p.notes.size());
        assert!(p.notes.vec().iter().all(|n| n.channel == 0 && n.key >= 48));
    }

    #[test]
    fn arpeggiate_flip_limit_and_snap() {
        let mut p = Pattern::default();
        p.notes.edit().push(Note { start: 0, length: 960, key: 60, ..Default::default() });
        p.notes.edit().push(Note { start: 0, length: 960, key: 64, ..Default::default() });
        let added = arpeggiate(&mut p, &[0, 1], &ArpeggiateOptions { step: 240, gate: 0.8, direction: ArpDirection::Up, octaves: 1 });
        assert_eq!(added.len(), 4);
        flip(&mut p, &[0, 1, 2, 3], false, true, false);
        limit(&mut p, &[0, 1, 2, 3], &LimitOptions { low_key: 62, high_key: 66, ..Default::default() });
        assert!(p.notes.vec().iter().all(|n| (62..=66).contains(&n.key)));
        assert_eq!(snap_to_scale(61, 0, 1), 60);
        assert_eq!(limit_restrictions().len(), 89);
        assert_eq!(limit_restrictions()[67].name, "Major");
    }

    fn major_scale() -> i32 {
        scales().iter().position(|(name, _)| *name == "Major").unwrap() as i32
    }

    #[test]
    fn fold_to_scale_rows_match_cpp_test() {
        // Feat166dTests.inc s166d_fold_to_scale_rows
        let major = major_scale();
        assert!(major > 0);
        let all = key_rows(0, major, false);
        assert_eq!(all.count, 128);
        assert_eq!(all.key_of_row[0], 127);
        assert_eq!(all.row_of_key[60], 67);
        assert_eq!(key_rows(0, 0, true).count, 128); // no scale chosen: nothing folds

        let c = key_rows(0, major, true); // C major: 7 of every 12 keys
        assert_eq!(c.count, 75); // 10 full octaves (70) + 120..127 has C D E F G (5)
        for r in 1..c.count as usize {
            assert!(c.key_of_row[r] < c.key_of_row[r - 1]);
        }
        for k in 0..128 {
            assert_eq!(c.shown(k), in_scale(k, 0, major));
        }
        assert_eq!(c.key_of_row[c.row_of_key[64] as usize], 64);
        // steps go through the scale: E +1 = F, F +1 = G, B +1 = C, C -1 = B
        assert_eq!(c.step(64, 1), 65);
        assert_eq!(c.step(65, 1), 67);
        assert_eq!(c.step(71, 1), 72);
        assert_eq!(c.step(72, -1), 71);
        assert_eq!(c.step(60, 7), 72);
        assert_eq!(c.step(60, -7), 48);
        // from a folded key (C#): one step up is D, one step down is C, no step is the key above
        assert_eq!(c.step(61, 1), 62);
        assert_eq!(c.step(61, -1), 60);
        assert_eq!(c.step(61, 0), 62);
        assert_eq!(c.step(127, 3), 127); // clamped to the rows
        assert_eq!(c.step(0, -3), 0);
        assert_eq!(c.step(127, -1), 125); // G (127) is in C major; the next shown key down is F (125)

        let a = key_rows(9, major, true); // A major: G# is in, G is not
        assert!(a.shown(68) && !a.shown(67) && a.shown(69));
    }

    #[test]
    fn key_rows_of_match_cpp_test() {
        // DrumRack190elTests.inc: a Drum Rack's filled pads, highest first
        let rows = key_rows_of(&[36, 42, 38]);
        assert_eq!(rows.count, 3);
        assert_eq!(rows.key_of_row[0], 42);
        assert_eq!(rows.key_of_row[2], 36);
        assert_eq!(rows.row_of_key[38], 1);
        assert!(!rows.shown(40) && rows.shown(36));
        assert_eq!(key_rows_of(&[]).count, 128);
        // duplicates and out-of-range keys are ignored, as in the C++
        let one = key_rows_of(&[-1, 200, 36, 36]);
        assert_eq!(one.count, 1);
        assert_eq!(one.key_of_row[0], 36);
    }

    #[test]
    fn issue14_snap_to_scale_moves_every_note() {
        // Issue14bugsTests.inc issue14_snap_to_scale_moves_every_note_onto_the_scale
        let major = major_scale();
        assert!(major > 0);
        let mut p = Pattern::default();
        for key in [60, 64, 67] {
            // C E G, C major
            p.notes.edit().push(Note { key, ..Default::default() });
        }
        let originals: Vec<Note> = p.notes.vec().to_vec();
        // the mouse moved two semitones up: each note goes to the scale near its own key + 2
        move_keys_on_scale(&mut p, &[0, 1, 2], &originals, 2, 0, major);
        assert_eq!(p.notes.vec()[0].key, 62); // F# -> F: a tie goes down
        assert_eq!(p.notes.vec()[1].key, 65);
        assert_eq!(p.notes.vec()[2].key, 69);
        for n in p.notes.vec() {
            assert!(in_scale(n.key, 0, major));
        }
        move_keys_on_scale(&mut p, &[0, 1, 2], &originals, 0, 0, major); // no vertical move: left alone
        assert_eq!(p.notes.vec()[0].key, 62);
        // the keyboard's up / down: one scale step
        assert_eq!(step_on_scale(64, 1, 0, major), 65);
        assert_eq!(step_on_scale(65, -1, 0, major), 64);
        assert_eq!(step_on_scale(60, 1, 0, major), 62);
        assert_eq!(step_on_scale(61, -1, 0, major), 60);
        assert_eq!(step_on_scale(60, 1, 0, 0), 61);
        assert_eq!(step_on_scale(127, 1, 0, major), 127);
        assert_eq!(step_on_scale(60, 0, 0, major), 60);
    }

    #[test]
    fn chords_of_groups_by_start_and_channel() {
        let mut p = Pattern::default();
        p.notes.edit().push(Note { start: 0, channel: 0, key: 67, ..Default::default() });
        p.notes.edit().push(Note { start: 0, channel: 0, key: 60, ..Default::default() });
        p.notes.edit().push(Note { start: 0, channel: 1, key: 62, ..Default::default() });
        p.notes.edit().push(Note { start: PPQ, channel: 0, key: 65, ..Default::default() });
        // same start + channel, sorted low first; groups in start order
        assert_eq!(chords_of(&p, &[0, 1, 2, 3]), vec![vec![1, 0], vec![2], vec![3]]);
        assert_eq!(chords_of(&p, &[]), Vec::<Vec<i32>>::new());
    }

    fn note_at(start: i64, key: i32, length: i64) -> Note {
        Note { start, key, length, velocity: 0.78, ..Default::default() }
    }

    #[test]
    fn p2_strum_match_cpp_test() {
        // WorkflowP2Tests.inc p2_strum
        let mut p = Pattern::default();
        p.notes.edit().push(note_at(0, 64, 960));
        p.notes.edit().push(note_at(0, 60, 960));
        p.notes.edit().push(note_at(0, 67, 960));
        p.notes.edit().push(note_at(960, 72, 480));
        let all: Vec<i32> = (0..p.notes.size() as i32).collect();
        let mut o = StrumOptions::default();
        o.spread = 30;
        o.velocity_step = 0.05;
        strum(&mut p, &all, &o);
        // low to high: 60 at 0, 64 at 30, 67 at 60; the ends stay at 960
        assert_eq!(p.notes.vec()[1].start, 0);
        assert_eq!(p.notes.vec()[0].start, 30);
        assert_eq!(p.notes.vec()[2].start, 60);
        assert_eq!(p.notes.vec()[0].start + p.notes.vec()[0].length, 960);
        assert_eq!(p.notes.vec()[2].length, 900);
        assert!((p.notes.vec()[2].velocity - 0.88).abs() < 1e-5);
        assert_eq!(p.notes.vec()[3].start, 960); // a single note is not a chord

        let mut q = Pattern::default();
        q.notes.edit().push(note_at(0, 60, TICKS_PER_STEP));
        q.notes.edit().push(note_at(0, 64, TICKS_PER_STEP));
        q.notes.edit().push(note_at(480, 60, TICKS_PER_STEP));
        q.notes.edit().push(note_at(480, 64, TICKS_PER_STEP));
        let all: Vec<i32> = (0..q.notes.size() as i32).collect();
        o.alternate = true;
        o.velocity_step = 0.0;
        o.keep_ends = false;
        strum(&mut q, &all, &o);
        assert_eq!(q.notes.vec()[0].start, 0); // first chord: up
        assert_eq!(q.notes.vec()[1].start, 30);
        assert_eq!(q.notes.vec()[3].start, 480); // second chord: down
        assert_eq!(q.notes.vec()[2].start, 510);
        assert_eq!(q.notes.vec()[2].length, TICKS_PER_STEP); // lengths kept

        // downward: the high note first
        let mut down = Pattern::default();
        down.notes.edit().push(note_at(0, 60, 960));
        down.notes.edit().push(note_at(0, 64, 960));
        down.notes.edit().push(note_at(0, 67, 960));
        let o = StrumOptions { spread: 30, downward: true, ..Default::default() };
        strum(&mut down, &[0, 1, 2], &o);
        assert_eq!(down.notes.vec()[2].start, 0);
        assert_eq!(down.notes.vec()[1].start, 30);
        assert_eq!(down.notes.vec()[0].start, 60);
    }

    #[test]
    fn rea143_euclidean_humanize_repeat_match_cpp_test() {
        // Rea143aTests.inc rea143_euclidean_humanize_repeat_and_select_by_velocity (euclidean/humanize/repeat part)
        // the Euclidean rhythm: E(3,8) = x..x..x. ; E(5,16) has 5 hits; rotation moves the pattern
        let e38: String = (0..8).map(|s| if euclidean_hit(8, 3, 0, s) { 'x' } else { '.' }).collect();
        assert_eq!(e38, "x..x..x.");
        let hits = (0..16).filter(|&s| euclidean_hit(16, 5, 0, s)).count();
        assert_eq!(hits, 5);
        assert!(!euclidean_hit(8, 0, 0, 0)); // no pulses: silence
        assert!(euclidean_hit(4, 9, 0, 3)); // pulses > steps: every step
        assert!(euclidean_hit(8, 3, 1, 2) && !euclidean_hit(8, 3, 1, 0));

        let mut p = Pattern::default();
        p.notes.edit().push(Note { channel: 2, key: 38, ..Default::default() });
        let o = EuclideanOptions { steps: 8, pulses: 3, step_ticks: TICKS_PER_STEP, length: 16 * TICKS_PER_STEP, channel: 2, key: 38, accent: 0.2, ..Default::default() };
        let made = euclidean(&mut p, &[0], &o);
        assert_eq!(made.len(), 6);
        assert_eq!(p.notes.size(), 6); // the replaced note is gone
        assert_eq!(made, (0..6).collect::<Vec<i32>>());
        assert_eq!(p.notes.vec()[0].start, 0);
        assert_eq!(p.notes.vec()[1].start, 3 * TICKS_PER_STEP);
        assert_eq!(p.notes.vec()[3].start, 8 * TICKS_PER_STEP);
        assert!(p.notes.vec()[0].velocity > p.notes.vec()[1].velocity); // accent per cycle
        assert!(p.notes.vec()[3].velocity > p.notes.vec()[4].velocity);
        assert_eq!(p.notes.vec()[2].key, 38);
        assert_eq!(p.notes.vec()[2].channel, 2);
        assert_eq!(p.notes.vec()[2].length, TICKS_PER_STEP);

        // humanize: a chord moves together, never before 0, velocities stay in range; same seed, same result
        let make = || {
            let mut h = Pattern::default();
            for key in [60, 64, 67] {
                h.notes.edit().push(note_at(PPQ, key, TICKS_PER_STEP));
            }
            h
        };
        let mut h = make();
        let mut h2 = make();
        let ho = HumanizeOptions { timing: 40, velocity: 0.3, ..Default::default() };
        humanize(&mut h, &[0, 1, 2], &ho);
        humanize(&mut h2, &[0, 1, 2], &ho);
        assert_eq!(h.notes.vec()[0].start, h.notes.vec()[1].start);
        assert_eq!(h.notes.vec()[1].start, h.notes.vec()[2].start);
        assert!((h.notes.vec()[0].start - PPQ).abs() <= 40);
        assert_eq!(h.notes.vec()[0].start, h2.notes.vec()[0].start);
        assert_eq!(h.notes.vec()[2].velocity, h2.notes.vec()[2].velocity);

        // note repeater: a beat-long note at 1/16 becomes four, each softer
        let mut r = Pattern::default();
        r.notes.edit().push(Note { length: PPQ, velocity: 1.0, ..Default::default() });
        let ro = RepeatOptions { rate: PPQ / 4, decay: 0.5, pitch_step: 1, ..Default::default() };
        let all = repeat_notes(&mut r, &[0], &ro);
        assert_eq!(all.len(), 4);
        assert_eq!(r.notes.size(), 4);
        assert_eq!(r.notes.vec()[0].length, PPQ / 8);
        assert_eq!(r.notes.vec()[3].start, 3 * PPQ / 4);
        assert!((r.notes.vec()[3].velocity - 0.125).abs() < 1e-6);
        assert_eq!(r.notes.vec()[3].key, 63);
        assert_eq!(all, vec![0, 1, 2, 3]);
    }

    #[test]
    fn level_values_roundtrip_match_cpp_test() {
        // WorkflowP2Tests.inc p2_note_levels_roundtrip, for this crate's six levels
        for level in [Level::Velocity, Level::Pan, Level::Release, Level::Pitch, Level::ModX, Level::ModY] {
            assert!((level_value(&Note::default(), level) - level_default(level)).abs() < 1e-6);
            let mut n = Note::default();
            set_level(&mut n, level, 0.25);
            assert!((level_value(&n, level) - 0.25).abs() < 1e-5, "{level:?}");
        }
        let mut n = Note::default();
        set_level(&mut n, Level::Pan, 0.25);
        set_level(&mut n, Level::Pitch, 0.25);
        assert!((n.pan + 0.5).abs() < 1e-5 && (n.fine_pitch + 60.0).abs() < 1e-3);
        set_level(&mut n, Level::Velocity, 3.0); // clamped
        assert_eq!(n.velocity, 1.0);
        assert!(level_is_bipolar(Level::Pan) && level_is_bipolar(Level::Pitch) && !level_is_bipolar(Level::Velocity));
    }

    #[test]
    fn curves190bw_level_scaling_follows_fls_law() {
        // Curves190bwTests.inc curves190bw_level_scaling_follows_fls_law
        let cases = [
            (0.25, 0.0, 1.0, 0.0, 0.0, 0.25),                 // FL's defaults change nothing
            (0.5, 0.0, 1.0, 0.0, 0.5, 0.8490524701655657),    // tension up
            (0.5, 0.0, 1.0, 0.0, -0.5, 0.15094752983443427),  // tension down: the mirror image
            (0.25, 0.0, 1.0, 0.0, 1.0, 0.8230387047047818),
            (0.8, 0.5, 0.5, 0.0, 0.0, 0.65),                  // halved around the centre
            (0.2, 0.5, 1.0, 0.1, 0.3, 0.1929459259302101),    // below the centre: bent away from it, plus the offset
            (0.9, 0.25, 2.0, -0.2, -0.7, 0.8314339767072285), // the reach is the longer side (0.75)
            (0.6, 1.0, 1.0, 0.0, 0.4, 0.28604890907218294),   // centre at the top
            (0.3, 0.5, -1.0, 0.0, 0.0, 0.7),                  // a negative multiplier mirrors around the centre
            (0.5, 0.5, 2.0, 0.0, 0.9, 0.5),                   // a value on the centre stays there
            (0.1, 0.0, 2.0, 0.9, 0.0, 1.0),                   // limited to the range
        ];
        for (x, center, multiply, offset, tension, expected) in cases {
            assert!((fl_level_scale(x, center, multiply, offset, tension) - expected).abs() < 2e-6, "x={x} c={center} m={multiply} o={offset} t={tension}");
        }

        // on the notes: velocity with tension, the multiplier ramping through time (LYNX's extra)
        let mut p = Pattern::default();
        for i in 0..3 {
            p.notes.edit().push(Note { start: i * 96, velocity: 0.5, ..Default::default() });
        }
        scale_levels_with_tension(&mut p, &[0, 1, 2], Level::Velocity, 1.0, 0.0, 0.0, 0.0, 0.5);
        assert!((p.notes.vec()[0].velocity - 0.8490525).abs() < 1e-5);
        assert!((p.notes.vec()[1].velocity - 0.8490525 * 0.5).abs() < 1e-5);
        assert_eq!(p.notes.vec()[2].velocity, 0.0);

        // without tension and with the centre on the level's centre line it is the tool as it always was
        let make = || {
            let mut p = Pattern::default();
            for i in 0..4 {
                p.notes.edit().push(Note { start: i * 48, pan: -0.6 + 0.4 * i as f32, ..Default::default() });
            }
            p
        };
        let mut a = make();
        let mut b = make();
        scale_levels(&mut a, &[0, 1, 2, 3], Level::Pan, 0.5, 1.5, 0.05);
        scale_levels_with_tension(&mut b, &[0, 1, 2, 3], Level::Pan, 0.5, 1.5, 0.05, 0.5, 0.0);
        for i in 0..4 {
            assert!((a.notes.vec()[i as usize].pan - b.notes.vec()[i as usize].pan).abs() < 1e-5);
        }
    }

    #[test]
    fn p2_scale_levels_match_cpp_test() {
        // WorkflowP2Tests.inc p2_scale_levels_and_limit (scaleLevels part)
        let mut p = Pattern::default();
        for start in [0, 480, 960] {
            p.notes.edit().push(note_at(start, 60, 240));
            p.notes.edit().last_mut().unwrap().velocity = 0.8;
        }
        scale_levels(&mut p, &[0, 1, 2], Level::Velocity, 1.0, 0.0, 0.0); // fade out
        assert!((p.notes.vec()[0].velocity - 0.8).abs() < 1e-5);
        assert!((p.notes.vec()[1].velocity - 0.4).abs() < 1e-5);
        assert_eq!(p.notes.vec()[2].velocity, 0.0);
        p.notes.edit()[0].pan = 0.5;
        scale_levels(&mut p, &[0], Level::Pan, 0.5, 0.5, 0.0); // pan scales around the centre
        assert!((p.notes.vec()[0].pan - 0.25).abs() < 1e-5);
    }

    #[test]
    fn rea168j_reference_scales_match_cpp_test() {
        // Rea168jTests.inc rea168j_reference_scales
        let fl = fl_reference_scales();
        assert_eq!(fl.len(), 37);
        assert_eq!(fl[10].0, "Minor Natural (Aeolian)");
        assert_eq!(scales()[scale_for_fl_reference(0) as usize].1, fl[0].1); // Major
        assert_eq!(scales()[scale_for_fl_reference(10) as usize].0, "Natural minor");
        assert_eq!(scales()[scale_for_fl_reference(7) as usize].0, "Harmonic minor");
        assert_eq!(scales()[scale_for_fl_reference(12) as usize].0, "Minor pentatonic");
        assert_eq!(scale_for_fl_reference(-2), 0);
        assert_eq!(scale_for_fl_reference(-1), 0);
        assert_eq!(scale_for_fl_reference(37), 0);
        assert_eq!(scale_for_fl_reference(2), 0); // Major Bulgarian: not in LYNX's list
        for s in fl {
            assert!(!s.1.is_empty() && s.1[0] == 0 && s.1.windows(2).all(|w| w[0] < w[1]), "{}", s.0);
        }
    }

    #[test]
    fn fl_menu_scale_index_swaps_match_cpp_test() {
        // KeyRegions190nuTests.inc rollup031s3_fl_scale_index_order (the index law)
        let list = fl_reference_scales();
        for (index, name) in [(17, "Other Blues"), (18, "Other Blues Nonatonic"), (27, "Other Locrian"), (28, "Other Locrian Super"), (32, "Other Phrygian"), (33, "Other Phrygian Dominant"), (7, "Minor Harmonic"), (4, "Major Pentatonic"), (20, "Other Dorian")] {
            assert_eq!(list[fl_menu_scale_index(index) as usize].0, name, "index {index}");
        }
        for i in -3..list.len() as i32 {
            assert_eq!(fl_menu_scale_index(fl_menu_scale_index(i)), i);
        }
    }

    #[test]
    fn rea153_note_groups_match_cpp_test() {
        // Rea153Tests.inc rea153_note_groups (the group tools part)
        let mut p = Pattern::default();
        p.notes.edit().push(Note { start: 0, length: 96, key: 60, ..Default::default() });
        p.notes.edit().push(Note { start: 0, length: 96, key: 64, ..Default::default() });
        p.notes.edit().push(Note { start: 96, length: 96, key: 67, ..Default::default() });
        p.notes.edit().push(Note { start: 192, length: 96, key: 60, channel: 1, ..Default::default() });
        group_notes(&mut p, &[0, 1]);
        assert_eq!(p.notes.vec()[0].group, 1);
        assert_eq!(p.notes.vec()[1].group, 1);
        assert_eq!(p.notes.vec()[2].group, 0);
        assert_eq!(group_of(&p, 0), vec![0, 1]);
        assert_eq!(group_of(&p, 2), vec![2]);
        assert_eq!(group_of(&p, 99), Vec::<i32>::new()); // no such note
        group_notes(&mut p, &[2]); // one note is no group
        assert_eq!(p.notes.vec()[2].group, 0);
        group_notes(&mut p, &[2, 3]);
        assert_eq!(p.notes.vec()[2].group, 2);
        assert_eq!(group_of(&p, 2), vec![2]); // groups never span channels
        // copies of the group form a group of their own
        let c0 = p.notes.vec()[0].clone();
        let c1 = p.notes.vec()[1].clone();
        p.notes.edit().push(c0);
        p.notes.edit().push(c1);
        regroup(&mut p, &[4, 5]);
        assert_eq!(p.notes.vec()[4].group, 3);
        assert_eq!(p.notes.vec()[5].group, 3);
        assert_eq!(p.notes.vec()[0].group, 1);
        ungroup_notes(&mut p, &[0, 1]);
        assert_eq!(p.notes.vec()[0].group, 0);
        assert_eq!(p.notes.vec()[1].group, 0);
    }

    #[test]
    fn nc187c_group_tools_match_cpp_test() {
        // NoteChance187cTests.inc nc187c_group_tools
        let mut p = Pattern::default();
        p.notes.edit().push(Note { start: 0, length: PPQ / 4, key: 60, velocity: 0.5, chance: 0.4, ..Default::default() });
        p.notes.edit().push(Note { start: 0, length: PPQ / 4, key: 64, velocity: 0.5, chance: 0.9, ..Default::default() });
        p.notes.edit().push(Note { start: 0, length: PPQ / 4, key: 67, velocity: 0.5, ..Default::default() });
        p.notes.edit().push(Note { start: PPQ, length: PPQ / 4, key: 60, velocity: 0.5, ..Default::default() });
        group_chance(&mut p, &[0, 1, 2], true);
        assert_eq!(p.notes.vec()[0].chance_group, 1);
        assert_eq!(p.notes.vec()[1].chance_group, 1);
        assert_eq!(p.notes.vec()[2].chance_group, 1);
        assert_eq!(p.notes.vec()[3].chance_group, 0);
        assert_eq!(p.notes.vec()[0].chance, 1.0); // a new group is at 100 % (Live)
        assert_eq!(p.notes.vec()[1].chance, 1.0);
        assert!(p.notes.vec()[2].chance_one);
        p.notes.edit()[2].chance = 0.75;
        spread_group_chance(&mut p, &[2]);
        assert_eq!(p.notes.vec()[0].chance, 0.75);
        assert_eq!(p.notes.vec()[1].chance, 0.75);
        assert_eq!(p.notes.vec()[3].chance, 1.0);
        group_chance(&mut p, &[3], false); // one note: no group
        assert_eq!(p.notes.vec()[3].chance_group, 0);
        // pasted copies of a group form a group of their own
        let c0 = p.notes.vec()[0].clone();
        let c1 = p.notes.vec()[1].clone();
        p.notes.edit().push(c0);
        p.notes.edit().push(c1);
        regroup(&mut p, &[4, 5]);
        assert_eq!(p.notes.vec()[4].chance_group, 2);
        assert_eq!(p.notes.vec()[5].chance_group, 2);
        assert_eq!(p.notes.vec()[0].chance_group, 1);
        ungroup_chance(&mut p, &[0, 1, 2]);
        assert_eq!(p.notes.vec()[0].chance_group, 0);
        assert!(!p.notes.vec()[2].chance_one);
        assert_eq!(p.notes.vec()[0].chance, 0.75); // ungrouping keeps each note's chance
    }

    #[test]
    fn i208_graph_lanes_in_fls_order() {
        // Issue208Tests.inc i208_graph_lanes_in_fls_order
        let fl = [Level::NotePitch, Level::Velocity, Level::Release, Level::Pitch, Level::Pan, Level::ModX, Level::ModY, Level::Shift, Level::Repeat];
        for tab in 0..STEP_LEVEL_COUNT {
            assert_eq!(step_level(tab), fl[tab as usize]);
        }
        assert_eq!(step_level_name(0, 2), "Note pitch");
        assert_eq!(step_level_name(2, 2), "Release velocity");
        assert_eq!(step_level_name(4, 2), "Panning");
        assert_eq!(step_level_name(8, 2), "Repeat");
        assert_eq!(step_level_name(2, 1), "Release");
        assert_eq!(step_level_name(8, 1), "Repeats");
        assert_eq!(step_level_name(0, 0), "Note");
        assert_eq!(step_level_name(8, 0), "Rep");
        assert_eq!(step_level_name(5, 0), "X");
        // round 190lx's lane ids and order (its Channel Rack code reads these)
        assert_eq!(GRAPH_NOTE, 6);
        assert_eq!(GRAPH_SHIFT, 7);
        assert_eq!(GRAPH_REPEAT, 8);
        assert_eq!(GRAPH_LANE_COUNT, 9);
        for tab in 0..GRAPH_LANE_COUNT {
            assert_eq!(GRAPH_TAB_ORDER[tab as usize], level_index(step_level(tab)));
        }
        let mut n = Note::default();
        set_graph_value(&mut n, GRAPH_SHIFT, 0.5, TICKS_PER_STEP);
        assert!((graph_value(&n, GRAPH_SHIFT, TICKS_PER_STEP) - 0.5).abs() < 0.01);
        assert_eq!(graph_default(GRAPH_SHIFT), 0.0);
        assert!(!graph_is_bipolar(GRAPH_SHIFT));
        assert_eq!(graph_lane_name(GRAPH_REPEAT), "Repeat");
        assert_eq!(graph_lane_name(99), "");
        assert_eq!(level_name(Level::Pitch), "Fine pitch");
        assert_eq!(level_name(Level::NotePitch), "Note pitch");
        assert_eq!(level_name(Level::Repeat), "Repeat");
    }

    #[test]
    fn i208_note_pitch_shift_and_repeat_levels() {
        // Issue208Tests.inc i208_note_pitch_shift_and_repeat_levels
        let mut n = Note { start: 5 * TICKS_PER_STEP, ..Default::default() };
        // Note pitch: the key
        set_level(&mut n, Level::NotePitch, 72.0 / 127.0);
        assert_eq!(n.key, 72);
        assert!((level_value(&n, Level::NotePitch) - 72.0 / 127.0).abs() < 1e-6);
        assert_eq!(level_text(Level::NotePitch, 60.0 / 127.0), "C5"); // (FL's C5 = 60)
        // Shift: the note moves inside its step, never into the next one
        set_level(&mut n, Level::Shift, 0.5);
        assert_eq!(n.start, 5 * TICKS_PER_STEP + (0.5 * 0.99 * TICKS_PER_STEP as f64).round() as i64);
        set_level(&mut n, Level::Shift, 1.0);
        assert_eq!(n.start, 5 * TICKS_PER_STEP + (0.99 * TICKS_PER_STEP as f64).round() as i64);
        assert!(n.start < 6 * TICKS_PER_STEP);
        assert!((level_value(&n, Level::Shift) - 1.0).abs() < 1e-3);
        set_level(&mut n, Level::Shift, 0.0);
        assert_eq!(n.start, 5 * TICKS_PER_STEP);
        assert_eq!(level_default(Level::Shift), 0.0);
        assert_eq!(level_text(Level::Shift, 0.25), "0.25");
        // Repeat: FL's rate index
        set_level(&mut n, Level::Repeat, 12.0 / 14.0);
        assert_eq!(n.repeat, 12);
        assert_eq!(level_text(Level::Repeat, 12.0 / 14.0), "1/32 triplet");
        assert_eq!(level_default(Level::Repeat), 0.0);
        assert_eq!(level_text(Level::Repeat, 0.0), "No repeat");
        assert_eq!(level_text(Level::Velocity, 0.5), ""); // (the other lanes: the caller's own text)
    }

    #[test]
    fn details190lx_graph_note_and_shift_lanes() {
        // Details190lxTests.inc details190lx_graph_note_and_shift_lanes
        let mut n = Note { start: 3 * TICKS_PER_STEP, key: 60, ..Default::default() };
        assert!((graph_value(&n, GRAPH_NOTE, TICKS_PER_STEP) - 60.0 / 127.0).abs() < 1e-5);
        set_graph_value(&mut n, GRAPH_NOTE, 1.0, TICKS_PER_STEP);
        assert_eq!(n.key, 127);
        assert_eq!(graph_value(&n, GRAPH_SHIFT, TICKS_PER_STEP), 0.0);
        set_graph_value(&mut n, GRAPH_SHIFT, 1.0, TICKS_PER_STEP);
        assert!(n.start > 3 * TICKS_PER_STEP && n.start < 4 * TICKS_PER_STEP);
        assert!((graph_value(&n, GRAPH_SHIFT, TICKS_PER_STEP) - 1.0).abs() < 0.01);
        set_graph_value(&mut n, GRAPH_SHIFT, 0.0, TICKS_PER_STEP);
        assert_eq!(n.start, 3 * TICKS_PER_STEP);
        set_graph_value(&mut n, level_index(Level::Velocity), 0.25, TICKS_PER_STEP);
        assert!((n.velocity - 0.25).abs() < 1e-6 && (graph_value(&n, level_index(Level::Velocity), TICKS_PER_STEP) - 0.25).abs() < 1e-6);
        assert!(graph_is_bipolar(level_index(Level::Pan)) && !graph_is_bipolar(GRAPH_NOTE) && !graph_is_bipolar(GRAPH_SHIFT));
        assert_eq!(graph_default(GRAPH_SHIFT), 0.0);
        assert!((graph_default(GRAPH_NOTE) - 60.0 / 127.0).abs() < 1e-5);
        // (rollup 0.1.30 step 11: round 190ma's lanes — FL's ninth, Repeat, after Shift)
        assert_eq!(GRAPH_TAB_ORDER[0], GRAPH_NOTE);
        assert_eq!(GRAPH_TAB_ORDER[(GRAPH_LANE_COUNT - 2) as usize], GRAPH_SHIFT);
        assert_eq!(GRAPH_TAB_ORDER[(GRAPH_LANE_COUNT - 1) as usize], GRAPH_REPEAT);
        // a custom step size reads and writes the Shift lane against that step (setGraphValue's own law)
        let mut m = Note { start: 100, ..Default::default() };
        set_graph_value(&mut m, GRAPH_SHIFT, 0.5, 480);
        assert_eq!(m.start, (0.5f64 * 0.99 * 480.0).round() as i64);
        assert!((graph_value(&m, GRAPH_SHIFT, 480) - 0.5).abs() < 0.01);
    }

    #[test]
    fn i208_repeat_rates_are_fls_table() {
        // Issue208Tests.inc i208_repeat_rates_are_fls_table (names and intervals)
        assert_eq!(repeat_rate_name(0), "No repeat");
        assert_eq!(repeat_rate_name(1), "1/4 (Beat)");
        assert_eq!(repeat_rate_name(7), "1/16 (Step)");
        assert_eq!(repeat_rate_name(10), "1/32 (Half step)");
        assert_eq!(repeat_rate_name(14), "1/64 triplet");
        assert_eq!(repeat_rate_name(15), "");
        assert_eq!(repeat_rate_name(-1), "");
        assert_eq!(repeat_interval(0), 0);
        assert_eq!(repeat_interval(1), PPQ);
        assert_eq!(repeat_interval(4), PPQ / 2);
        assert_eq!(repeat_interval(7), TICKS_PER_STEP);
        assert_eq!(repeat_interval(10), TICKS_PER_STEP / 2);
        assert_eq!(repeat_interval(13), TICKS_PER_STEP / 4);
        assert_eq!(repeat_interval(2), PPQ * 3 / 4);
        assert_eq!(repeat_interval(3), PPQ * 2 / 3);
        assert_eq!(repeat_interval(14), PPQ / 24);
        assert_eq!(repeat_interval(15), 0);
    }

    #[test]
    fn curves190ct_limit_restriction_index_match_cpp_test() {
        // Curves190bwTests.inc curves190ct_limit_list_is_fls_chords_and_scales (the index law)
        let fl_scales = ["Major", "Major pentatonic", "Major bebop", "Minor Harmonic", "Minor Melodic", "Minor pentatonic", "Minor Natural (Aeolian)", "Minor Neapolitan", "Minor Hungarian", "Whole tone", "Diminished", "Dominant bebop", "Jap in sen", "Blues", "Arabic", "Enigmatic", "Neapolitan", "Dorian", "Phrygian", "Lydian", "Mixolydian", "Locrian"];
        for (i, name) in fl_scales.iter().enumerate() {
            assert_eq!(limit_restriction_index(name, LimitKind::Scale), 67 + i as i32, "{name}");
        }
        assert_eq!(limit_restriction_index("Major", LimitKind::Chord), 1);
        assert_eq!(limit_restriction_index("nope", LimitKind::Chord), 0);
        // the kind must match, and the search starts past "(none)" (index 0)
        assert_eq!(limit_restriction_index("Major", LimitKind::None), 0);
        assert_eq!(limit_restriction_index("(none)", LimitKind::None), 0);
        assert_eq!(limit_restriction_index("m-Maj13", LimitKind::Chord), 66);
        // the keys the found restrictions allow (the same test's pitch classes, away from the ends)
        let pcs = |root: i32, index: i32| -> std::collections::BTreeSet<i32> {
            let allowed = limit_allowed_keys(root, index);
            (24..120).filter(|&k| allowed[k as usize]).map(|k| k % 12).collect()
        };
        assert_eq!(pcs(0, limit_restriction_index("Major", LimitKind::Scale)), [0, 2, 4, 5, 7, 9, 11].into_iter().collect());
        assert_eq!(pcs(0, limit_restriction_index("Major", LimitKind::Chord)), [0, 4, 7].into_iter().collect());
        assert_eq!(pcs(2, limit_restriction_index("9", LimitKind::Chord)), [2, 6, 9, 0, 4].into_iter().collect()); // D 9th
        assert_eq!(pcs(0, limit_restriction_index("Jap in sen", LimitKind::Scale)), [0, 1, 5, 7, 10].into_iter().collect());
    }

    #[test]
    fn lfo_sets_the_note_level() {
        let mut pattern = Pattern::default();
        pattern.notes.edit().push(Note { start: 0, length: 960, velocity: 0.0, ..Default::default() });
        pattern.notes.edit().push(Note { start: 480, length: 480, velocity: 0.0, ..Default::default() });
        let square = LfoOptions { shape: LFO_SQUARE, start_range: 32768, ..Default::default() };
        lfo(&mut pattern, &[0, 1], Level::Velocity, &square);
        assert!(pattern.notes.vec().iter().all(|n| n.velocity == 0.0 || n.velocity == 1.0));
    }

    #[test]
    fn round190vq_chopper_group_notes() {
        let fl_default = Score {
            name: "FL".into(),
            notes: vec![ScoreNote { start: 0, length: PPQ / 4, key: 60, ..Default::default() }],
        };
        let mut p = Pattern::default();
        p.notes.edit().push(Note { start: PPQ, length: PPQ, key: 64, ..Default::default() });
        let mut o = ChopOptions::default();
        assert!(!o.group_notes && o.absolute && o.time_mul == 4);
        chop(&mut p, &[0], &fl_default, &o);
        assert_eq!(p.notes.size(), 4);
        for (i, n) in p.notes.vec().iter().enumerate() {
            assert_eq!(n.start, PPQ + i as i64 * PPQ / 4);
            assert_eq!(n.length, PPQ / 4);
            assert_eq!(n.group, 0);
            assert_eq!(n.key, 64);
        }

        // Group notes on: each chopped note's pieces get one new group (next free number after 5)
        let mut p2 = Pattern::default();
        p2.notes.edit().push(Note { start: PPQ, length: PPQ, key: 64, ..Default::default() });
        p2.notes.edit().push(Note { start: 3 * PPQ, length: PPQ, key: 67, ..Default::default() });
        p2.notes.edit().push(Note { start: 8 * PPQ, length: PPQ, key: 64, group: 5, ..Default::default() });
        o.group_notes = true;
        chop(&mut p2, &[0, 1], &fl_default, &o);
        assert_eq!(p2.notes.size(), 9);
        assert_eq!(p2.notes.vec().iter().filter(|n| n.group == 6 && n.key == 64).count(), 4);
        assert_eq!(p2.notes.vec().iter().filter(|n| n.group == 7 && n.key == 67).count(), 4);
        assert_eq!(p2.notes.vec().iter().filter(|n| n.group == 5).count(), 1);

        // Existing group is preserved regardless of group_notes
        for on in [false, true] {
            let mut p3 = Pattern::default();
            p3.notes.edit().push(Note { start: PPQ, length: PPQ, key: 64, group: 3, ..Default::default() });
            let o3 = ChopOptions { group_notes: on, ..Default::default() };
            chop(&mut p3, &[0], &fl_default, &o3);
            assert_eq!(p3.notes.size(), 4);
            assert!(p3.notes.vec().iter().all(|n| n.group == 3));
        }

        // Time mul x1/2 (wheel 3): 1/32 pieces
        let mut p4 = Pattern::default();
        p4.notes.edit().push(Note { start: PPQ, length: PPQ, key: 64, ..Default::default() });
        let o4 = ChopOptions { time_mul: 3, ..Default::default() };
        chop(&mut p4, &[0], &fl_default, &o4);
        assert_eq!(p4.notes.size(), 8);
        assert_eq!(p4.notes.vec()[1].start - p4.notes.vec()[0].start, PPQ / 8);
    }

    #[test]
    fn rea153_chord_detection_matrix() {
        let name = |keys: &[i32], flats: bool| detect_chord(keys.to_vec(), flats).map(|c| c.name).unwrap_or_else(|| "-".into());
        assert_eq!(name(&[60, 64, 67], false), "C");
        assert_eq!(name(&[57, 60, 64], false), "Am");
        assert_eq!(name(&[64, 67, 72], false), "C/E");
        assert_eq!(name(&[55, 59, 62, 65], false), "G7");
        assert_eq!(name(&[60, 64, 67, 69], false), "C6");
        assert_eq!(name(&[57, 60, 64, 67], false), "Am7");
        assert_eq!(name(&[62, 65, 69, 72], false), "Dm7");
        assert_eq!(name(&[59, 62, 65, 69], false), "Bm7b5");
        assert_eq!(name(&[60, 63, 66, 69], false), "Cdim7");
        assert_eq!(name(&[60, 64, 68], false), "Caug");
        assert_eq!(name(&[60, 62, 67], false), "Csus2");
        assert_eq!(name(&[60, 65, 67], false), "Csus4");
        assert_eq!(name(&[60, 64, 67, 71], false), "Cmaj7");
        assert_eq!(name(&[60, 64, 67, 74], false), "Cadd9");
        assert_eq!(name(&[60, 64, 67, 70, 74], false), "C9");
        assert_eq!(name(&[40, 47], false), "E5");
        assert_eq!(name(&[58, 62, 65], true), "Bb");
        assert_eq!(name(&[58, 62, 65], false), "A#");
        assert_eq!(name(&[48, 60, 64, 67, 72], false), "C");
        assert_eq!(name(&[60], false), "-");
        assert_eq!(name(&[60, 72], false), "-");
        assert_eq!(name(&[60, 61, 62], false), "-");
        let c = detect_chord(vec![64, 67, 72], false).unwrap();
        assert_eq!((c.root, c.bass), (0, 4));
    }

    #[test]
    fn prtools_cpp_quantize_and_articulate_and_chords_parity() {
        let grid = grid_score(240, 0.0);
        // quantize leave_end, quantize_end, and velocity==0 removal
        let mut p = Pattern::default();
        p.notes.edit().push(Note { start: 1010, length: 500, ..Default::default() });
        let mut o = QuantizeOptions { start: 1.0, sensitivity: 36, duration_mode: DurationMode::LeaveEnd, ..Default::default() };
        quantize(&mut p, &[0], &grid, &o);
        assert_eq!((p.notes.vec()[0].start, p.notes.vec()[0].length), (960, 550));

        p.notes.edit().clear();
        p.notes.edit().push(Note { start: 1010, length: 500, ..Default::default() });
        o.duration_mode = DurationMode::QuantizeEnd;
        o.duration = 1.0;
        quantize(&mut p, &[0], &grid, &o);
        assert_eq!((p.notes.vec()[0].start, p.notes.vec()[0].length), (960, 1439 - 960 + 1));

        let mut zero_vel = grid.clone();
        for n in &mut zero_vel.notes {
            n.velocity = 0.0;
        }
        quantize(&mut p, &[0], &zero_vel, &QuantizeOptions::default());
        assert!(p.notes.is_empty());

        // articulate: gap, chop_chords_only, and seeded variation determinism
        let mut ap = Pattern::default();
        ap.notes.edit().push(Note { start: 0, length: 100, ..Default::default() });
        ap.notes.edit().push(Note { start: 480, length: 100, ..Default::default() });
        let mut ao = articulate_preset(ArticulatePreset::Legato);
        ao.gap = 20;
        articulate(&mut ap, &[0, 1], &ao, Meter::default());
        assert_eq!(ap.notes.vec()[0].length, 460);

        let mut cp = Pattern::default();
        cp.notes.edit().push(Note { start: 0, length: 960, key: 48, ..Default::default() });
        cp.notes.edit().push(Note { start: 480, length: 480, key: 60, ..Default::default() });
        articulate(&mut cp, &[0, 1], &articulate_preset(ArticulatePreset::ChopChordsOnly), Meter::default());
        assert_eq!(cp.notes.size(), 3);
        assert_eq!(cp.notes.vec()[0].length, 480);

        let mut vo = articulate_preset(ArticulatePreset::Legato);
        vo.variation = 50;
        vo.seed = 7;
        let mut va = Pattern::default();
        let mut vb = Pattern::default();
        for &(s, l) in &[(0, 100), (480, 100), (960, 100)] {
            va.notes.edit().push(Note { start: s, length: l, ..Default::default() });
            vb.notes.edit().push(Note { start: s, length: l, ..Default::default() });
        }
        articulate(&mut va, &[0, 1, 2], &vo, Meter::default());
        articulate(&mut vb, &[0, 1, 2], &vo, Meter::default());
        assert_eq!(va.notes.vec()[0].length, vb.notes.vec()[0].length);
        assert!((240..=480).contains(&va.notes.vec()[0].length));

        // generate_progression -> to_numerals -> parse_progression round-trip across 40 seeds
        for seed in 1..40u32 {
            let minor = seed % 2 == 0;
            let generated = generate_progression(2, minor, 8, 1.0, seed);
            let back = parse_progression(&to_numerals(&generated, 2), 2, minor).expect("round-trip numerals");
            assert_eq!(back, generated);
        }
        assert_eq!(
            to_numerals(&parse_progression("I-V-vi-IV/bVII", 0, false).unwrap(), 0),
            "I-V-vi-IV/bVII"
        );
    }

    #[test]
    fn notetools_selection_and_colour() {
        // Derived from C++ NoteTools.cpp selection/setColour/generalMidiDrumName behavior.
        let mut p = Pattern::default();
        // indices 0..4
        p.notes.edit().push(Note { start: 0, length: 100, key: 60, velocity: 0.2, colour: 1, ..Default::default() });
        p.notes.edit().push(Note { start: 240, length: 100, key: 60, velocity: 0.8, colour: 2, muted: true, ..Default::default() });
        p.notes.edit().push(Note { start: 480, length: 100, key: 64, velocity: 0.5, colour: 1, ..Default::default() });
        p.notes.edit().push(Note { start: 480, length: 100, key: 64, velocity: 0.5, colour: 1, ..Default::default() }); // exact duplicate of 2 by time/key/length
        p.notes.edit().push(Note { start: 720, length: 100, key: 67, velocity: 1.0, colour: 3, ..Default::default() });
        let all = [0, 1, 2, 3, 4];

        assert_eq!(select_by_velocity(&p, &all, 0.5, 0.8), vec![1, 2, 3]);
        assert_eq!(select_by_velocity(&p, &all, 0.5 - 1.0e-6, 0.5 + 1.0e-6), vec![2, 3]);

        assert_eq!(select_loudest(&p, &all, 0.4, true), vec![1, 4]); // keep=2, loudest by vel
        assert_eq!(select_loudest(&p, &all, 0.4, false), vec![0, 2]); // quietest two, stable tie keeps earlier
        assert_eq!(select_loudest(&p, &all, 0.0, true), vec![4]); // min keep 1
        let empty: Vec<i32> = vec![];
        assert_eq!(select_loudest(&p, &empty, 1.0, true), empty);

        assert_eq!(invert_selection(&[0, 1, 2, 3, 4, 4], &[2, 0]), vec![1, 3, 4]);
        assert_eq!(select_by_colour(&p, &all, 1), vec![0, 2, 3]);
        assert_eq!(select_muted(&p, &all), vec![1]);

        // select_odd: time order (start,key) -> indices 0,1,2,3,4 in that time order; odd positions 0,2,4
        assert_eq!(select_odd(&p, &all), vec![0, 2, 4]);

        // select_random: deterministic XorRandom, seed 42, fraction 0.5 over 5 valid-sorted indices -> [0]
        assert_eq!(select_random(&p, &all, 0.5, 42), vec![0]);
        assert_eq!(select_random(&p, &all, 0.5, 42), select_random(&p, &all, 0.5, 42));

        // overlapping: per key in time order. key 60: 0 then 1 (starts after 0 ends) no. key 64: 2 then 3 starts at same time as reach (480 < 580 is true?) 480 < 580 -> overlap
        let mut ov = Pattern::default();
        ov.notes.edit().push(Note { start: 0, length: 100, key: 60, ..Default::default() });
        ov.notes.edit().push(Note { start: 50, length: 100, key: 60, ..Default::default() }); // overlaps 0
        ov.notes.edit().push(Note { start: 200, length: 100, key: 60, ..Default::default() }); // no
        ov.notes.edit().push(Note { start: 0, length: 100, key: 61, ..Default::default() });
        assert_eq!(select_overlapping(&ov, &[0, 1, 2, 3]), vec![1]);

        // stacked: note fully inside another on same key; exact duplicates only later in time order counts
        let mut st = Pattern::default();
        st.notes.edit().push(Note { start: 0, length: 480, key: 60, ..Default::default() }); // outer
        st.notes.edit().push(Note { start: 0, length: 240, key: 60, ..Default::default() }); // inside 0
        st.notes.edit().push(Note { start: 0, length: 480, key: 60, ..Default::default() }); // exact dup of 0, later -> stacked
        st.notes.edit().push(Note { start: 0, length: 240, key: 61, ..Default::default() }); // different key
        let mut stacked = select_stacked(&st, &[0, 1, 2, 3]);
        stacked.sort_unstable();
        assert_eq!(stacked, vec![1, 2]);

        // drum names
        assert_eq!(general_midi_drum_name(35), Some("Acoustic Bass Drum"));
        assert_eq!(general_midi_drum_name(81), Some("Open Triangle"));
        assert_eq!(general_midi_drum_name(34), None);
        assert_eq!(general_midi_drum_name(82), None);

        // set_colour clamps
        let mut cp = Pattern::default();
        cp.notes.edit().push(Note { colour: 0, ..Default::default() });
        cp.notes.edit().push(Note { colour: 0, ..Default::default() });
        set_colour(&mut cp, &[0, 1], 99);
        assert_eq!(cp.notes.vec()[0].colour, 15);
        set_colour(&mut cp, &[1], -1);
        assert_eq!(cp.notes.vec()[1].colour, 0);
    }
}
