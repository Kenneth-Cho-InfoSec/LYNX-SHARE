//! Port of `src/core/ClipSample.h`.
//!
//! The Clip page's Sample panel for an audio clip of the clip grid: the Warp switch, the Start / End "Set" buttons,
//! the Clip section's fields, the BPM box with its ÷2 / ×2, the Fade switch and the sample's title.
//!
//! `isWarped`, `warpedBeats` and `setWarp` live in `clip_warp.rs` (the rest of that file's commands needed them
//! first); they are re-exported here so this module is the whole C++ namespace.
//!
//! Also here, as a documented stopgap beside the clip pitch rules it belongs with: FL's stretch-panel law
//! `applyFlStretchPanel` (`src/core/FlpImport.cpp`), the pure `SamplerSettings` half of the FLP import. It belongs
//! in `lynx-formats` once that crate carries the FLP channel import (only `lynx-engine-g` may be edited here).

use lynx_core::song::clip::ClipKind;
use lynx_core::song::meter::{Meter, PPQ};
use lynx_core::song::{Clip, SamplerSettings, Song};

use lynx_engine::time_stretch::stretch_method_for_fl_mode;

use crate::warp_edit;

pub use crate::clip_warp::{is_warped, set_warp, warped_beats};

// --- Start / End "Set" --------------------------------------------------------------------------------------------

/// A grid clip's place in its content: its offset plus the played part of its length (`progress` 0..1).
pub fn play_position(c: &Clip, progress: f32) -> i64 {
    c.offset + (progress.clamp(0.0, 1.0) as f64 * c.length as f64).round() as i64
}

/// Start here: the clip starts at `tick` of its content and still ends where it did.
pub fn set_start_at(c: &mut Clip, tick: i64) -> bool {
    let end = c.offset + c.length;
    if tick < 0 || tick >= end {
        return false;
    }
    c.offset = tick;
    c.offset_fraction = 0.0;
    c.length = end - tick;
    c.fade_in = c.fade_in.min(c.length);
    c.fade_out = c.fade_out.min(c.length - c.fade_in);
    true
}

/// End here: the clip ends at `tick` of its content.
pub fn set_end_at(c: &mut Clip, tick: i64) -> bool {
    if tick <= c.offset {
        return false;
    }
    c.length = tick - c.offset;
    c.fade_in = c.fade_in.min(c.length);
    c.fade_out = c.fade_out.min(c.length - c.fade_in);
    true
}

/// Position: the clip's part of its content moves to start at `tick`, keeping its length.
pub fn set_position_at(c: &mut Clip, tick: i64) -> bool {
    if tick < 0 {
        return false;
    }
    c.offset = tick;
    c.offset_fraction = 0.0;
    true
}

// --- the Clip section's fields -------------------------------------------------------------------------------------

/// "bar. beat. sixteenth" from 1 ("1. 1. 1"); as a length from 0 ("8. 0. 0").
pub fn position_text(ticks: i64, meter: Meter, as_length: bool) -> String {
    let bar_length = meter.bar();
    let beat_length = meter.beat();
    let sixteenth = (PPQ / 4).max(1);
    let ticks = ticks.max(0);
    let bar = ticks / bar_length;
    let beat = (ticks % bar_length) / beat_length;
    let six = (ticks % beat_length) / sixteenth;
    let base = if as_length { 0 } else { 1 };
    format!("{}. {}. {}", bar + base, beat + base, six + base)
}

/// "m:ss:mmm" from ticks at `bpm`.
pub fn seconds_text(ticks: i64, bpm: f64) -> String {
    let ms = (ticks.max(0) as f64 / PPQ as f64 * 60.0 / bpm.max(1.0) * 1000.0).round() as i64;
    format!("{}:{:02}:{:03}", ms / 60000, (ms / 1000) % 60, ms % 1000)
}

/// The longest C `strtod` prefix of `text` and its value.
fn strtod_prefix(text: &str) -> Option<f64> {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let mut exp = 0;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
            exp += 1;
        }
        if exp > 0 {
            i = j;
        }
    }
    text[start..i].parse::<f64>().ok()
}

/// The ticks a typed field means (-1: not readable). Missing parts are the first beat / sixteenth.
pub fn parse_position(text: &str, meter: Meter, as_length: bool) -> i64 {
    let mut part = [0i64; 3];
    let mut count = 0;
    let mut digits = String::new();
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if matches!(ch, '.' | ' ' | ':' | ',') {
            if !digits.is_empty() && count < 3 {
                part[count] = digits.parse().unwrap_or(i64::MAX);
                count += 1;
            }
            digits.clear();
        } else {
            return -1;
        }
    }
    if !digits.is_empty() && count < 3 {
        part[count] = digits.parse().unwrap_or(i64::MAX);
        count += 1;
    }
    if count == 0 {
        return -1;
    }
    let base = if as_length { 0 } else { 1 };
    for p in part.iter_mut().skip(count) {
        *p = base;
    }
    if !as_length && (part[0] < 1 || part[1] < 1 || part[2] < 1) {
        return -1;
    }
    (part[0] - base) * meter.bar() + (part[1] - base) * meter.beat() + (part[2] - base) * (PPQ / 4).max(1)
}

/// The ticks a typed seconds field means (-1: not readable): "m:ss:mmm", "ss:mmm" or "1.25".
pub fn parse_seconds(text: &str, bpm: f64) -> i64 {
    let seconds = if !text.contains(':') {
        match strtod_prefix(text) {
            Some(v) if v >= 0.0 => v,
            _ => return -1,
        }
    } else {
        let mut parts = Vec::new();
        for piece in text.split(':') {
            match strtod_prefix(piece) {
                Some(v) if v >= 0.0 => parts.push(v),
                _ => return -1,
            }
        }
        match parts.len() {
            2 => parts[0] + parts[1] / 1000.0,
            3 => parts[0] * 60.0 + parts[1] + parts[2] / 1000.0,
            _ => return -1,
        }
    };
    (seconds * bpm.max(1.0) / 60.0 * PPQ as f64).round() as i64
}

// --- the Audio section's BPM box and its ÷2 / ×2 -------------------------------------------------------------------

/// The tempo the warped sample is read at (0 while it is not warped).
pub fn file_bpm(s: &SamplerSettings, file_seconds: f64) -> f64 {
    if is_warped(s) && file_seconds > 0.0 { s.stretch_beats as f64 * 60.0 / file_seconds } else { 0.0 }
}

/// The sample read `factor` times as fast in beats: the warp markers (or the channel's length) and the grid clip
/// (track, scene) scale together. False when it is not warped.
pub fn scale_warped_tempo(song: &mut Song, channel: i32, track: i32, scene: i32, file_seconds: f64, factor: f64) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() || !(factor > 0.0) || !(file_seconds > 0.0) {
        return false;
    }
    let sampler = &mut song.channels[channel as usize].sampler;
    if !is_warped(sampler) {
        return false;
    }
    if sampler.warp.len() >= 2 {
        for m in &mut sampler.warp {
            m.beats *= factor;
        }
        warp_edit::sync_length(sampler, file_seconds);
    } else {
        sampler.stretch_beats = (warp_edit::MIN_BEAT_GAP).max(sampler.stretch_beats as f64 * factor) as f32;
    }
    if let Some(grid) = song.clip_grid.as_mut() {
        for c in &mut grid.clips {
            if c.track == track
                && c.kind == ClipKind::Audio
                && c.channel == channel
                && c.grid_slot >= 0
                && (c.grid_slot as usize) < grid.slots.len()
                && grid.slots[c.grid_slot as usize].scene == scene
            {
                c.length = ((c.length as f64 * factor).round() as i64).max(1);
                let exact = (c.offset as f64 + c.offset_fraction as f64) * factor;
                c.offset = exact.floor().max(0.0) as i64;
                c.offset_fraction = (exact - c.offset as f64) as f32;
                c.fade_in = c.fade_in.min(c.length);
                c.fade_out = c.fade_out.min(c.length - c.fade_in);
            }
        }
    }
    true
}

/// The BPM box: the sample read at `bpm`.
pub fn set_file_bpm(song: &mut Song, channel: i32, track: i32, scene: i32, file_seconds: f64, bpm: f64) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() || !(bpm > 0.0) {
        return false;
    }
    let now = file_bpm(&song.channels[channel as usize].sampler, file_seconds);
    now > 0.0 && (bpm - now).abs() > 1.0e-9 && scale_warped_tempo(song, channel, track, scene, file_seconds, bpm / now)
}

// --- the Fade switch -----------------------------------------------------------------------------------------------

pub const EDGE_FADE_MS: f64 = 4.0;

pub fn has_edge_fades(c: &Clip) -> bool {
    c.fade_in > 0 || c.fade_out > 0
}

pub fn set_edge_fades(c: &mut Clip, on: bool, bpm: f64) {
    let ticks = ((EDGE_FADE_MS / 1000.0 * bpm.max(1.0) / 60.0 * PPQ as f64).round() as i64).max(1);
    c.fade_in = if on { ticks.min(c.length / 2) } else { 0 };
    c.fade_out = if on { ticks.min(c.length / 2) } else { 0 };
}

// --- the sample's title ---------------------------------------------------------------------------------------------

/// FL's stretch panel (`applyFlStretchPanel`, `src/core/FlpImport.cpp`): a non-Resample mode keeps the length and
/// folds the panel pitch into the channel pitch (clamped to LYNX's ±4800 cents / ±24 semitones); with no TIME set
/// and a MUL, the sample's stretched length in beats is recorded (the MUL belonging to the TIME, when one is set,
/// is the caller's). Mode 0 (Resample) changes nothing by itself.
pub fn apply_fl_stretch_panel(s: &mut SamplerSettings, mode: i32, pitch_cents: i32, mul: i32, time_ticks: f32, sample_seconds: f64, bpm: f64) {
    if mode != 0 {
        s.keep_pitch = true;
        s.stretch_method = stretch_method_for_fl_mode(mode);
        s.fl_stretch_mode = mode;
        s.fl_stretch_pitch = pitch_cents.clamp(-4800, 4800);
        s.pitch = (s.pitch + s.fl_stretch_pitch as f32 / 100.0).clamp(-24.0, 24.0);
    }
    if time_ticks <= 0.0 && mul != 0 && sample_seconds > 0.0 && bpm > 0.0 {
        s.stretch_beats = ((sample_seconds * (2.0f64).powf(mul as f64 / 10000.0) * bpm / 60.0) as f32).clamp(0.0, 4096.0);
        s.stretch_mul = mul.clamp(-20000, 20000); // the page shows TIME = the sample's beats, and MUL
    }
}

/// FL's TIME stem (`src/core/FlpImport.cpp`, the channel conversion beside the panel above): a sample with a
/// TIME lasts TIME/192 beats × MUL, only Resample (`mode` 0) changes its pitch, and Fruity Granulizer is handed
/// the TIME as its beat count without the MUL. No TIME (≤ 0) records nothing.
pub fn apply_fl_stretch_time(s: &mut SamplerSettings, stretch_time: f32, stretch_mul: i32, stretch_mode: i32, granulizer: bool) {
    if !(stretch_time > 0.0) {
        return;
    }
    s.stretch_beats = (stretch_time as f64 / 192.0 * (2.0f64).powf(stretch_mul as f64 / 10000.0)) as f32;
    s.stretch_mul = stretch_mul.clamp(-20000, 20000); // (the page's MUL)
    s.keep_pitch = stretch_mode != 0; // only FL's "Resample" changes the pitch
    s.stretch_method = stretch_method_for_fl_mode(stretch_mode);
    if granulizer {
        s.stretch_beats = stretch_time / 192.0;
        s.stretch_mul = 0;
    }
}

/// "loop16.wav  48.0 kHz · 16-Bit · 2 Ch"; bits or channels 0 are left out.
pub fn info_text(file_name: &str, sample_rate: f64, bits: i32, channels: i32) -> String {
    let mut text = file_name.to_string();
    if sample_rate > 0.0 {
        text += &format!("  {:.1} kHz", sample_rate / 1000.0);
    }
    if bits > 0 {
        text += &format!(" · {}-Bit", bits);
    }
    if channels > 0 {
        text += &format!(" · {} Ch", channels);
    }
    text
}
