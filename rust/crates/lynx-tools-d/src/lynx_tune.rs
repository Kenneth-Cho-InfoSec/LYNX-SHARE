//! LYNX Tune's engine (`src/core/LynxTune.{h,cpp}`), the half `tools/lynxtunelab.cpp`
//! drives: every parameter law, the key map, the note-choice rules, the shared-scale
//! slot, and the real-time pitch-correction `Engine` (YIN tracking, target-note
//! choice, retune following, TD-PSOLA shifting via `lynx-dsp-e`'s `vocal_pitch`,
//! the high-frequency make-up shelf, created vibrato, the voice drive stage, the
//! reference tone and the breath stage).
//!
//! Ported here rather than in a DSP crate because the task confines the work to
//! this crate; the `Effect` wrapper (`make` as an `Effect` slot) and
//! `sendScaleToAll`'s Song-mixer traversal stay in the C++, as they need the
//! rack's effect machinery. The lab tool needs only the engine surface ported
//! here (`prepare` / `reset` / `process` / `control_output` / `latency_samples`),
//! with the slot's output 0…5 meters as `control_output`.
//!
//! Parameter indices are the C++ `lynxtune::Param` enum, in order.

use std::sync::{Mutex, OnceLock};

use lynx_dsp_e::vocal_pitch::{
    hz_to_note, nearest_note, scale_mask, scale_name, BreathNoise, PitchDetector, Psola, Scale,
    SCALE_COUNT,
};

pub const KEY: usize = 0;
pub const SCALE: usize = 1;
pub const RETUNE: usize = 2;
pub const HUMANIZE: usize = 3;
pub const FORMANT_PRESERVE: usize = 4;
pub const FORMANT_SHIFT: usize = 5;
pub const TRANSPOSE: usize = 6;
pub const REFERENCE: usize = 7;
pub const RANGE: usize = 8;
pub const LOW_LATENCY: usize = 9;
pub const MIDI_CHANNEL: usize = 10;
pub const MIX: usize = 11;
pub const TRACKING: usize = 12;
pub const NOTE_C: usize = 13;
pub const FLEX_TUNE: usize = 25;
pub const NATURAL_VIBRATO: usize = 26;
pub const BYPASS_C: usize = 27;
pub const IGNORE_VIBRATO: usize = 39;
pub const VIBRATO_SHAPE: usize = 40;
pub const VIBRATO_RATE: usize = 41;
pub const VIBRATO_DEPTH: usize = 42;
pub const VIBRATO_DELAY: usize = 43;
pub const VIBRATO_ONSET: usize = 44;
pub const MORE_SCALES: usize = 45;
pub const LEARN_MIDI: usize = 46;
pub const CLASSIC_MODE: usize = 47;
pub const SPEED_LINK: usize = 48;
pub const SPEED: usize = 49;
pub const TOLERANCE_CENTS: usize = 50;
pub const TOLERANCE_TIME: usize = 51;
pub const KEEP_VIBRATO: usize = 52;
pub const VIBRATO_AMOUNT: usize = 53;
pub const CORRECTION: usize = 54;
pub const DRIVE_STAGE: usize = 55;
pub const DRIVE: usize = 56;
pub const WIDE_FORMANT: usize = 57;
pub const OUTPUT_TRIM: usize = 58;
pub const NOTE_DIR_C: usize = 59;
pub const RANGE_LOW: usize = 71;
pub const RANGE_HIGH: usize = 72;
pub const RECEIVE_SCALE: usize = 73;
pub const GROUP_OCTAVES: usize = 74;
pub const KEY_MAP_1: usize = 75;
pub const REFERENCE_TONE: usize = 87;
pub const REFERENCE_TONE_LEVEL: usize = 88;
pub const THROAT_LENGTH: usize = 89;
pub const VIBRATO_AMPLITUDE: usize = 90;
pub const VIBRATO_FORMANT: usize = 91;
pub const VIBRATO_VARIATION: usize = 92;
pub const TRANSPOSE_IN_SCALE: usize = 93;
pub const SCALE_TRANSPOSE: usize = 94;
pub const BREATHINESS: usize = 95;
/// Number of named parameters (`Param::count`); index 96 is the hidden `wavesLaw`.
pub const PARAM_COUNT: usize = 96;
/// The hidden revision / Waves-law parameter (`Param::wavesLaw == count`).
pub const WAVES_LAW: usize = PARAM_COUNT;
/// A slot's parameter array (`maxEffectParams` in the C++).
pub const MAX_EFFECT_PARAMS: usize = 192;

pub const KEY_MAP_FIRST: i32 = 24;
pub const KEY_MAP_PER_PARAM: i32 = 8;
pub const KEY_MAP_PARAMS: usize = 12;
pub const KEY_MAP_KEYS: i32 = KEY_MAP_PER_PARAM * KEY_MAP_PARAMS as i32;
pub const KEY_STATUSES: i32 = 6;
pub const RANGE_PRESETS: usize = 7;
pub const RANGE_COUNT: usize = 4;
pub const VIBRATO_SHAPES: usize = 4;
/// Round 190bb: the breath noise's level at full travel (a square law).
pub const BREATH_FULL: f64 = 2.0;

const MAX_RATE: f64 = 192000.0;
/// How far past the half-way point (semitones) a held target is kept (round 120).
const HYSTERESIS_ST: f64 = 0.03;
const DRY_RING: usize = 16384;

const KEY_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
// voice ranges: the lowest pitch sets the detector window and the latency
const RANGES: [(&str, f64, f64); RANGE_COUNT] = [
    ("Soprano", 150.0, 1200.0),
    ("Alto / Tenor", 80.0, 1000.0),
    ("Low male", 55.0, 700.0),
    ("Instrument", 40.0, 1200.0),
];

fn at(p: &[f32], i: usize) -> f32 {
    p.get(i).copied().unwrap_or(0.0)
}

fn stepped(v: f32, steps: i32) -> i32 {
    let s = steps - 1;
    ((v.clamp(0.0, 1.0) * s as f32).round() as i32).clamp(0, s)
}

/// C `lround`: round half away from zero (Rust's `f64::round`).
fn lround(x: f64) -> i64 {
    x.round() as i64
}

fn scale_from_index(i: i32) -> Scale {
    match i {
        0 => Scale::Chromatic,
        1 => Scale::Major,
        2 => Scale::Minor,
        3 => Scale::HarmonicMinor,
        4 => Scale::MelodicMinor,
        5 => Scale::MajorPentatonic,
        6 => Scale::MinorPentatonic,
        7 => Scale::Blues,
        8 => Scale::Dorian,
        9 => Scale::Mixolydian,
        10 => Scale::Phrygian,
        11 => Scale::Lydian,
        12 => Scale::Locrian,
        13 => Scale::Custom,
        14 => Scale::WholeTone,
        _ => Scale::Diminished,
    }
}

pub fn range_name(r: i32) -> &'static str {
    RANGES[r.clamp(0, RANGE_COUNT as i32 - 1) as usize].0
}
pub fn range_min_hz(r: i32) -> f64 {
    RANGES[r.clamp(0, RANGE_COUNT as i32 - 1) as usize].1
}
pub fn range_max_hz(r: i32) -> f64 {
    RANGES[r.clamp(0, RANGE_COUNT as i32 - 1) as usize].2
}
pub fn range_index(v: f32) -> i32 {
    stepped(v, RANGE_COUNT as i32)
}
pub fn scale_index(v: f32) -> i32 {
    stepped(v, SCALE_COUNT as i32)
}
pub fn key_index(v: f32) -> i32 {
    stepped(v, 12)
}
pub fn retune_ms(v: f32) -> f64 {
    400.0 * v as f64 * v as f64
}
pub fn formant_semitones(v: f32) -> f64 {
    14.0 * (v.clamp(0.0, 1.0) as f64 - 0.5)
}
pub fn formant_semitones_wide(v: f32, wide: bool) -> f64 {
    (if wide { 24.0 } else { 14.0 }) * (v.clamp(0.0, 1.0) as f64 - 0.5)
}
pub fn transpose_semitones(v: f32) -> i32 {
    stepped(v, 25) - 12
}
pub fn reference_hz(v: f32) -> f64 {
    430.0 + 20.0 * v.clamp(0.0, 1.0) as f64
}
pub fn midi_channel_index(v: f32) -> i32 {
    let k = (v.clamp(0.0, 1.0) * 128.0).round() as i32;
    if k <= 0 {
        -1
    } else {
        k - 1
    }
}
pub fn natural_vibrato_db(v: f32) -> f64 {
    24.0 * (v.clamp(0.0, 1.0) as f64 - 0.5)
}
pub fn vibrato_shape_index(v: f32) -> i32 {
    stepped(v, VIBRATO_SHAPES as i32)
}
pub fn vibrato_rate_hz(v: f32) -> f64 {
    0.1 + 9.9 * v.clamp(0.0, 1.0) as f64
}
pub fn vibrato_depth_cents(v: f32) -> f64 {
    100.0 * v.clamp(0.0, 1.0) as f64
}
pub fn vibrato_onset_ms(v: f32) -> f64 {
    1500.0 * v.clamp(0.0, 1.0) as f64
}

/// Throat length — 50 … 100 % on the knob's lower half, 100 … 180 % on the upper
/// half (exponential halves, round 165hb).
pub fn throat_percent(v: f32) -> f64 {
    let x = v.clamp(0.0, 1.0) as f64;
    if x < 0.5 {
        50.0 * (x / 0.5).exp2()
    } else {
        100.0 * 1.8f64.powf((x - 0.5) / 0.5)
    }
}
pub fn throat_value(percent: f64) -> f32 {
    let percent = percent.clamp(50.0, 180.0);
    (if percent < 100.0 {
        0.5 * (percent / 50.0).log2()
    } else {
        0.5 + 0.5 * (percent / 100.0).ln() / 1.8f64.ln()
    }) as f32
}
/// The measured throat law (round 165hb, Auto-Tune Pro black-box).
pub fn throat_semitones(percent: f64) -> f64 {
    let percent = percent.clamp(50.0, 180.0);
    let st = -12.0 * (percent / 100.0).log2();
    st * (if percent < 100.0 { 1.08 } else { 0.93 })
}
/// The created vibrato's amplitude (the reference's 0 … 30 units).
pub fn vibrato_amplitude_of(v: f32) -> f64 {
    30.0 * v.clamp(0.0, 1.0) as f64
}
/// The amplitude law: amount A swings the level by ±A % with the vibrato's pitch.
pub fn vibrato_amplitude_depth(amount: f64) -> f64 {
    amount.clamp(0.0, 30.0) / 100.0
}
/// Breathiness — a square law up to `BREATH_FULL` (round 190bb).
pub fn breath_gain(v: f32) -> f64 {
    let x = v.clamp(0.0, 1.0) as f64;
    BREATH_FULL * x * x
}
pub fn scale_transpose_steps(v: f32) -> i32 {
    stepped(v, 15) - 7
}
pub fn scale_transpose_value(steps: i32) -> f32 {
    (steps.clamp(-7, 7) + 7) as f32 / 14.0
}
/// The target note moved by `steps` steps of the scale `mask` (the note itself
/// counts as a step when it is in the scale; a note outside the scale moves
/// from the nearest scale note below it).
pub fn transpose_in_scale_note(note: i32, mask: u16, steps: i32) -> i32 {
    let mask = mask & 0xfff;
    if mask == 0 || steps == 0 {
        return note;
    }
    let in_scale = |n: i32| (mask >> n.rem_euclid(12)) & 1 == 1;
    let mut base = note;
    for _ in 0..12 {
        if in_scale(base) {
            break;
        }
        base -= 1;
    }
    let mut out = base;
    for _ in 0..steps.abs() {
        loop {
            out += if steps > 0 { 1 } else { -1 };
            if in_scale(out) {
                break;
            }
        }
    }
    out + (note - base)
}

/// The trial's taper (round 120): 0 … 0.5 → 0.1 … 50 ms, 0.5 … 2/3 → 50 …
/// 120 ms, 2/3 … 1 → 120 … 800 ms.
pub fn speed_ms(v: f32) -> f64 {
    let x = v.clamp(0.0, 1.0) as f64;
    if x <= 0.5 {
        0.1 + 49.9 * x / 0.5
    } else if x <= 2.0 / 3.0 {
        50.0 + 70.0 * (x - 0.5) / (2.0 / 3.0 - 0.5)
    } else {
        120.0 + 680.0 * (x - 2.0 / 3.0) / (1.0 / 3.0)
    }
}
pub fn speed_value(ms: f64) -> f32 {
    let ms = ms.clamp(0.1, 800.0);
    if ms <= 50.0 {
        (0.5 * (ms - 0.1) / 49.9) as f32
    } else if ms <= 120.0 {
        (0.5 + (2.0 / 3.0 - 0.5) * (ms - 50.0) / 70.0) as f32
    } else {
        (2.0 / 3.0 + (ms - 120.0) / 680.0 / 3.0) as f32
    }
}
pub fn tolerance_cents_of(v: f32) -> f64 {
    40.0 * v.clamp(0.0, 1.0) as f64
}
pub fn tolerance_time_ms(v: f32) -> f64 {
    300.0 * v.clamp(0.0, 1.0) as f64
}
pub fn vibrato_amount_of(v: f32) -> f64 {
    2.0 * v.clamp(0.0, 1.0) as f64
}

/// The scale in effect: the Scale parameter, or one of the extra scales chosen
/// by More scales (round 128).
pub fn effective_scale(scale_value: f32, more_scales_value: f32) -> Scale {
    match stepped(more_scales_value, 3) {
        1 => Scale::WholeTone,
        2 => Scale::Diminished,
        _ => scale_from_index(scale_index(scale_value)),
    }
}

pub fn latency_for(sample_rate: f64, range: i32, low_latency: bool) -> i32 {
    let pmax = sample_rate / range_min_hz(range);
    // Round 157c: low latency is half a longest period; the normal path two.
    ((if low_latency { 0.5 } else { 2.0 }) * pmax).ceil() as i32 + 4
}

pub fn reference_tone_db(v: f32) -> f64 {
    -18.0 + 36.0 * v.clamp(0.0, 1.0) as f64
}

// ---- the info table (names and defaults, `info()` in the C++) ----------------

pub const PARAM_NAMES: [&str; PARAM_COUNT] = [
    "Key", "Scale", "Retune", "Humanize", "Formant preserve", "Formant shift", "Transpose", "Reference",
    "Range", "Low latency", "MIDI", "Mix", "Tracking", "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A",
    "A#", "B", "Flex-Tune", "Natural vibrato", "C bypass", "C# bypass", "D bypass", "D# bypass", "E bypass",
    "F bypass", "F# bypass", "G bypass", "G# bypass", "A bypass", "A# bypass", "B bypass", "Ignore vibrato",
    "Vibrato shape", "Vibrato rate", "Vibrato depth", "Onset delay", "Onset rate", "More scales", "Learn MIDI",
    "Classic", "Speed link", "Speed", "Tolerance cents", "Tolerance time", "Keep vibrato", "Vibrato amount",
    "Correction", "Drive stage", "Drive", "Wide formant", "Output", "C dir", "C# dir", "D dir", "D# dir",
    "E dir", "F dir", "F# dir", "G dir", "G# dir", "A dir", "A# dir", "B dir", "Range low", "Range high", "Receive",
    "Group octaves", "Key map 1", "Key map 2", "Key map 3", "Key map 4", "Key map 5", "Key map 6", "Key map 7",
    "Key map 8", "Key map 9", "Key map 10", "Key map 11", "Key map 12", "Reference tone", "Tone level",
    "Throat length", "Vibrato amplitude", "Vibrato formant", "Vibrato variation", "Transpose in scale",
    "Scale transpose", "Breathiness",
];

/// The slot's default parameter values (`info()`'s defaults in the C++).
pub fn default_params() -> [f32; PARAM_COUNT] {
    let mut p = [0.0f32; PARAM_COUNT];
    p[SCALE] = 1.0 / (SCALE_COUNT as f32 - 1.0); // Major
    p[RETUNE] = 0.2236068; // 20 ms
    p[FORMANT_PRESERVE] = 1.0;
    p[FORMANT_SHIFT] = 0.5;
    p[TRANSPOSE] = 0.5;
    p[REFERENCE] = 0.5; // A4 = 440 Hz
    p[RANGE] = 1.0 / 3.0; // alto / tenor
    p[MIX] = 1.0;
    p[TRACKING] = 0.4;
    for k in 0..12 {
        p[NOTE_C + k] = 1.0;
    }
    p[NATURAL_VIBRATO] = 0.5;
    p[VIBRATO_RATE] = ((5.5 - 0.1) / 9.9) as f32; // 5.5 Hz
    p[VIBRATO_DEPTH] = 0.18; // 18 cents
    p[VIBRATO_DELAY] = 1.0 / 3.0; // 500 ms
    p[VIBRATO_ONSET] = 1.0 / 3.0; // 500 ms
    p[SPEED_LINK] = 1.0;
    p[SPEED] = speed_value(15.0);
    p[KEEP_VIBRATO] = 1.0;
    p[VIBRATO_AMOUNT] = 0.5;
    p[CORRECTION] = 1.0;
    p[OUTPUT_TRIM] = 0.5;
    p[RANGE_HIGH] = 1.0;
    p[RECEIVE_SCALE] = 1.0;
    p[GROUP_OCTAVES] = 1.0;
    p[REFERENCE_TONE_LEVEL] = 0.5;
    p[THROAT_LENGTH] = 0.5; // 100 %
    p[SCALE_TRANSPOSE] = 0.5; // 0 steps
    p
}

pub fn param_text(param: usize, v: f32) -> String {
    let on_off = |v: f32| if v >= 0.5 { "On" } else { "Off" }.to_string();
    match param {
        KEY => return KEY_NAMES[key_index(v) as usize].to_string(),
        SCALE => return scale_name(scale_from_index(scale_index(v))).to_string(),
        NATURAL_VIBRATO => return format!("{:+.1} dB", natural_vibrato_db(v)),
        IGNORE_VIBRATO => return on_off(v),
        VIBRATO_SHAPE => {
            const N: [&str; VIBRATO_SHAPES] = ["No vibrato", "Sine", "Square", "Sawtooth"];
            return N[vibrato_shape_index(v) as usize].to_string();
        }
        VIBRATO_RATE => return format!("{:.1} Hz", vibrato_rate_hz(v)),
        VIBRATO_DEPTH => return format!("{:.0} c", vibrato_depth_cents(v)),
        VIBRATO_DELAY | VIBRATO_ONSET => return format!("{:.0} ms", vibrato_onset_ms(v)),
        MORE_SCALES => {
            const N: [&str; 3] = ["Off", "Whole tone", "Diminished"];
            return N[stepped(v, 3) as usize].to_string();
        }
        SPEED_LINK | KEEP_VIBRATO => return on_off(v),
        SPEED => {
            let ms = speed_ms(v);
            return if ms < 10.0 {
                format!("{ms:.1} ms")
            } else {
                format!("{ms:.0} ms")
            };
        }
        TOLERANCE_CENTS => {
            return if v <= 0.0 {
                "Off".to_string()
            } else {
                format!("{:.0} c", tolerance_cents_of(v))
            };
        }
        TOLERANCE_TIME => {
            return if v <= 0.0 {
                "Off".to_string()
            } else {
                format!("{:.0} ms", tolerance_time_ms(v))
            };
        }
        VIBRATO_AMOUNT => return format!("{:.0}%", 100.0 * vibrato_amount_of(v)),
        CORRECTION => return format!("{:.0}%", 100.0 * v as f64),
        RETUNE => return format!("{:.0} ms", retune_ms(v)),
        HUMANIZE | FLEX_TUNE | MIX | TRACKING => return format!("{:.0}%", 100.0 * v as f64),
        FORMANT_PRESERVE | LEARN_MIDI | CLASSIC_MODE | LOW_LATENCY | DRIVE_STAGE | WIDE_FORMANT => {
            return on_off(v)
        }
        FORMANT_SHIFT => return format!("{:+.1} st", formant_semitones(v)),
        DRIVE => return format!("{:.1}", 10.0 * v as f64),
        OUTPUT_TRIM => return format!("{:+.1} dB", -24.0 + 48.0 * v as f64),
        TRANSPOSE => return format!("{:+} st", transpose_semitones(v)),
        REFERENCE => return format!("{:.1} Hz", reference_hz(v)),
        RANGE => return range_name(range_index(v)).to_string(),
        MIDI_CHANNEL => {
            let c = midi_channel_index(v);
            return if c < 0 {
                "Off".to_string()
            } else {
                format!("Channel {}", c + 1)
            };
        }
        _ => {}
    }
    if (NOTE_C..NOTE_C + 12).contains(&param) || (BYPASS_C..BYPASS_C + 12).contains(&param) {
        return on_off(v);
    }
    if (NOTE_DIR_C..NOTE_DIR_C + 12).contains(&param) {
        const N: [&str; 3] = ["Nearest", "Up", "Down"];
        return N[note_dir(v) as i32 as usize].to_string();
    }
    if param == RECEIVE_SCALE || param == GROUP_OCTAVES || param == REFERENCE_TONE {
        return on_off(v);
    }
    if param == THROAT_LENGTH {
        return format!("{:.0}%", throat_percent(v));
    }
    if param == VIBRATO_AMPLITUDE {
        return format!("{:.1}", vibrato_amplitude_of(v));
    }
    if param == VIBRATO_FORMANT || param == VIBRATO_VARIATION || param == BREATHINESS {
        return format!("{:.0}%", 100.0 * v.clamp(0.0, 1.0) as f64);
    }
    if param == TRANSPOSE_IN_SCALE {
        return if v >= 0.5 { "In scale" } else { "Ignoring scale" }.to_string();
    }
    if param == SCALE_TRANSPOSE {
        return format!("{:+} steps", scale_transpose_steps(v));
    }
    if param == REFERENCE_TONE_LEVEL {
        return format!("{:+.1} dB", reference_tone_db(v));
    }
    if (KEY_MAP_1..KEY_MAP_1 + KEY_MAP_PARAMS).contains(&param) {
        let lo = KEY_MAP_FIRST + KEY_MAP_PER_PARAM * (param - KEY_MAP_1) as i32;
        return format!("keys {}-{}", lo, lo + KEY_MAP_PER_PARAM - 1);
    }
    if param == RANGE_LOW || param == RANGE_HIGH {
        let k = range_note(v);
        return format!("{}{}", KEY_NAMES[(k % 12) as usize], k / 12 - 1);
    }
    format!("{v:.2}")
}

// ---- round 152: Group Octaves off — the key map -------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum KeyStatus {
    Follow = 0,
    Legal = 1,
    Removed = 2,
    RemovedUp = 3,
    RemovedDown = 4,
    Bypass = 5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum NoteDir {
    Nearest = 0,
    Up = 1,
    Down = 2,
}

pub fn note_dir(v: f32) -> NoteDir {
    match stepped(v, 3) {
        1 => NoteDir::Up,
        2 => NoteDir::Down,
        _ => NoteDir::Nearest,
    }
}

const KEY_MAP_SCALE: f64 = 16777216.0; // 2^24

fn key_map_word(p: &[f32], i: usize) -> u32 {
    lround(at(p, KEY_MAP_1 + i) as f64 * KEY_MAP_SCALE).clamp(0, 1679615) as u32
}

pub fn group_octaves_on(p: &[f32]) -> bool {
    at(p, GROUP_OCTAVES) >= 0.5
}

pub fn key_override(p: &[f32], note: i32) -> KeyStatus {
    let k = note - KEY_MAP_FIRST;
    if k < 0 || k >= KEY_MAP_KEYS {
        return KeyStatus::Follow;
    }
    let mut w = key_map_word(p, (k / KEY_MAP_PER_PARAM) as usize);
    for _ in 0..k % KEY_MAP_PER_PARAM {
        w /= KEY_STATUSES as u32;
    }
    match w % KEY_STATUSES as u32 {
        1 => KeyStatus::Legal,
        2 => KeyStatus::Removed,
        3 => KeyStatus::RemovedUp,
        4 => KeyStatus::RemovedDown,
        5 => KeyStatus::Bypass,
        _ => KeyStatus::Follow,
    }
}

pub fn set_key_override(p: &mut [f32], note: i32, st: KeyStatus) {
    let k = note - KEY_MAP_FIRST;
    if k < 0 || k >= KEY_MAP_KEYS {
        return;
    }
    let i = (k / KEY_MAP_PER_PARAM) as usize;
    let mut digits = [0u32; KEY_MAP_PER_PARAM as usize];
    let mut w = key_map_word(p, i);
    for d in digits.iter_mut() {
        *d = w % KEY_STATUSES as u32;
        w /= KEY_STATUSES as u32;
    }
    digits[(k % KEY_MAP_PER_PARAM) as usize] = st as u32;
    let mut out: u32 = 0;
    for &d in digits.iter().rev() {
        out = out * KEY_STATUSES as u32 + d;
    }
    if KEY_MAP_1 + i < p.len() {
        p[KEY_MAP_1 + i] = (out as f64 / KEY_MAP_SCALE) as f32;
    }
}

pub fn any_key_override(p: &[f32]) -> bool {
    (0..KEY_MAP_PARAMS).any(|i| key_map_word(p, i) != 0)
}

pub fn clear_key_overrides(p: &mut [f32]) {
    for i in 0..KEY_MAP_PARAMS {
        if KEY_MAP_1 + i < p.len() {
            p[KEY_MAP_1 + i] = 0.0;
        }
    }
}

/// A note's status in effect: its key's own (Group Octaves off) or its note name's
/// (legal = a target in the scale mask `mask`, the note switches, bypasses and
/// directions) — never follow.
pub fn note_status(p: &[f32], note: i32, mask: u16) -> KeyStatus {
    if !group_octaves_on(p) {
        let o = key_override(p, note);
        if o != KeyStatus::Follow {
            return o;
        }
    }
    let pc = note.rem_euclid(12);
    if (mask >> pc) & 1 == 0 {
        return match note_dir(at(p, NOTE_DIR_C + pc as usize)) {
            NoteDir::Up => KeyStatus::RemovedUp,
            NoteDir::Down => KeyStatus::RemovedDown,
            NoteDir::Nearest => KeyStatus::Removed,
        };
    }
    if at(p, BYPASS_C + pc as usize) >= 0.5 {
        KeyStatus::Bypass
    } else {
        KeyStatus::Legal
    }
}

/// The target note with the key map in effect (Group Octaves off).
pub fn target_note_keys(sung: f64, p: &[f32], mask: u16, previous: i32, hysteresis: f64) -> i32 {
    let allowed = |n: i32| {
        matches!(
            note_status(p, n, mask),
            KeyStatus::Legal | KeyStatus::Bypass
        )
    };
    if previous >= 0 && allowed(previous) && (sung - previous as f64).abs() < 0.5 + hysteresis {
        return previous;
    }
    let base = lround(sung) as i32;
    let own = note_status(p, base, mask);
    if own == KeyStatus::RemovedUp || own == KeyStatus::RemovedDown {
        for k in 1..=24 {
            let n = base + if own == KeyStatus::RemovedUp { k } else { -k };
            if allowed(n) {
                return n;
            }
        }
    }
    let mut best = -1;
    let mut best_d = 1e9;
    for d in -12..=12 {
        let n = base + d;
        if allowed(n) && (sung - n as f64).abs() < best_d - 1e-12 {
            best_d = (sung - n as f64).abs();
            best = n;
        }
    }
    if best >= 0 {
        best
    } else {
        base
    }
}

/// The next status of a REMOVE click on a key: legal → removed → removed up →
/// removed down → legal.
pub fn next_remove_status(c: KeyStatus) -> KeyStatus {
    match c {
        KeyStatus::Legal | KeyStatus::Bypass | KeyStatus::Follow => KeyStatus::Removed,
        KeyStatus::Removed => KeyStatus::RemovedUp,
        KeyStatus::RemovedUp => KeyStatus::RemovedDown,
        KeyStatus::RemovedDown => KeyStatus::Legal,
    }
}

pub fn range_note(v: f32) -> i32 {
    ((v.clamp(0.0, 1.0) * 127.0).round() as i32).clamp(0, 127)
}
pub fn range_note_value(note: i32) -> f32 {
    note.clamp(0, 127) as f32 / 127.0
}
pub fn range_preset_name(k: i32) -> &'static str {
    const N: [&str; RANGE_PRESETS] = [
        "Bass", "Baritone", "Tenor", "Alto", "Mezzo", "Soprano", "Generic",
    ];
    N[k.clamp(0, RANGE_PRESETS as i32 - 1) as usize]
}
pub fn range_preset_notes(k: i32) -> (i32, i32) {
    // The classical voice ranges widened by a third on each side; Generic = the
    // whole keyboard (no note bypassed).
    const R: [(i32, i32); RANGE_PRESETS] = [(36, 68), (41, 73), (44, 76), (49, 81), (53, 85), (56, 88), (0, 127)];
    R[k.clamp(0, RANGE_PRESETS as i32 - 1) as usize]
}

/// The target note (a MIDI note number) for a sung pitch: the nearest legal one
/// with the hysteresis toward `previous`, then an illegal note's direction;
/// −1 = none legal.
pub fn target_note(sung: f64, legal_mask: u16, previous: i32, hysteresis: f64, dirs: Option<&[NoteDir; 12]>) -> i32 {
    let t = nearest_note(sung, legal_mask, previous, hysteresis);
    let legal = legal_mask & 0xfff;
    let Some(dirs) = dirs else { return t };
    if legal == 0 || t == previous {
        return t;
    }
    let base = lround(sung) as i32;
    let pc = base.rem_euclid(12);
    if (legal >> pc) & 1 == 1 {
        return t;
    }
    let d = dirs[pc as usize];
    if d == NoteDir::Nearest {
        return t;
    }
    let step = if d == NoteDir::Up { 1 } else { -1 };
    for k in 1..=12 {
        let n = base + step * k;
        if (legal >> n.rem_euclid(12)) & 1 == 1 {
            return n;
        }
    }
    t
}

// ---- round 150: Send / Receive between instances ----------------------------

/// The shared scale parameters (key, scale, More scales, note switches, bypasses
/// and directions, the keyboard's range, Group Octaves and the key map).
pub const SHARED_SCALE_PARAMS: usize = 3 + 12 * 3 + 2 + 1 + 12;

pub fn shared_scale_list() -> [i32; SHARED_SCALE_PARAMS] {
    let mut l = [0i32; SHARED_SCALE_PARAMS];
    let mut n = 0;
    let push = |v: i32, l: &mut [i32; SHARED_SCALE_PARAMS], n: &mut usize| {
        l[*n] = v;
        *n += 1;
    };
    push(KEY as i32, &mut l, &mut n);
    push(SCALE as i32, &mut l, &mut n);
    push(MORE_SCALES as i32, &mut l, &mut n);
    for k in 0..12 {
        push((NOTE_C + k) as i32, &mut l, &mut n);
    }
    for k in 0..12 {
        push((BYPASS_C + k) as i32, &mut l, &mut n);
    }
    for k in 0..12 {
        push((NOTE_DIR_C + k) as i32, &mut l, &mut n);
    }
    push(RANGE_LOW as i32, &mut l, &mut n);
    push(RANGE_HIGH as i32, &mut l, &mut n);
    push(GROUP_OCTAVES as i32, &mut l, &mut n);
    for k in 0..KEY_MAP_PARAMS {
        push((KEY_MAP_1 + k) as i32, &mut l, &mut n);
    }
    l
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SharedScale {
    pub values: [f32; SHARED_SCALE_PARAMS],
}

impl Default for SharedScale {
    fn default() -> Self {
        Self { values: [0.0; SHARED_SCALE_PARAMS] }
    }
}

pub fn capture_scale(params: &[f32]) -> SharedScale {
    let list = shared_scale_list();
    let mut s = SharedScale::default();
    for (i, &idx) in list.iter().enumerate() {
        s.values[i] = at(params, idx as usize);
    }
    s
}

pub fn apply_scale(params: &mut [f32], s: &SharedScale) {
    let list = shared_scale_list();
    for (i, &idx) in list.iter().enumerate() {
        let k = idx as usize;
        if k < params.len() {
            params[k] = s.values[i].clamp(0.0, 1.0);
        }
    }
}

fn shared_slot() -> &'static Mutex<(SharedScale, bool)> {
    static SLOT: OnceLock<Mutex<(SharedScale, bool)>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new((SharedScale::default(), false)))
}

/// Publishes a scale to the process-wide slot (the last sender wins).
pub fn publish_scale(s: &SharedScale) {
    let mut g = shared_slot().lock().unwrap_or_else(|e| e.into_inner());
    g.0 = *s;
    g.1 = true;
}

/// The scale sent last by any instance; `None` = nothing sent yet.
pub fn published_scale() -> Option<SharedScale> {
    let g = shared_slot().lock().unwrap_or_else(|e| e.into_inner());
    if g.1 {
        Some(g.0)
    } else {
        None
    }
}

/// Clears the published scale (tests).
pub fn clear_published_scale() {
    let mut g = shared_slot().lock().unwrap_or_else(|e| e.into_inner());
    g.1 = false;
}

// ---- the engine --------------------------------------------------------------

/// The pitch-correction engine (C++ `Tune`). `process` takes the slot's
/// parameters each block, exactly as the C++ `Effect::process` does; the held
/// MIDI notes are a `NoteMask` (128 bits) per channel, as `setHeldNotes` takes.
pub struct Engine {
    sr: f64,
    cur_range: i32,
    cur_low: bool,
    det_hop: i32,
    latency: i32,
    latency_now: i32,
    det: PitchDetector,
    psola: Psola,
    breath: BreathNoise,
    dry: Vec<f32>,
    voiced_ring: Vec<u8>,
    dry_pos: i64,
    // correction state (reset() in the C++)
    shift: f64,
    wanted: f64,
    target: i32,
    note_age: f64,
    steady_ref: f64,
    since_jump: f64,
    unvoiced_for: f64,
    sung: f64,
    center1: f64,
    center2: f64,
    extra_wanted: f64,
    extra: f64,
    note_time: f64,
    lfo_phase: f64,
    candidate_time: f64,
    candidate: i32,
    scale_offset: i32,
    var_rate: f64,
    var_depth: f64,
    var_rate_aim: f64,
    var_depth_aim: f64,
    activity: f64,
    hp_x: [f64; 2],
    hp_y: [f64; 2],
    pass_gain: f64,
    pass_quiet: f64,
    breath_now: f64,
    breath_gate: f64,
    breath_running: bool,
    rng: u32,
    held: Vec<[u64; 2]>,
    tone_phase: [f64; 128],
    tone_gain: [f64; 128],
    tone_active: bool,
    meter_sung: f32,
    meter_target: f32,
    meter_shift: f32,
    meter_held: f32,
    meter_in: f32,
    meter_out: f32,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Engine {
    /// `initial` (may be `None`): the slot's parameters, so the range /
    /// low-latency path (the latency) is known after `prepare`, before the
    /// first block.
    pub fn new(initial: Option<&[f32]>) -> Self {
        let mut e = Self {
            sr: 44100.0,
            cur_range: 1,
            cur_low: false,
            det_hop: 128,
            latency: 1200,
            latency_now: 1200,
            det: PitchDetector::new(),
            psola: Psola::new(),
            breath: BreathNoise::new(),
            dry: vec![0.0; 2 * DRY_RING],
            voiced_ring: vec![0; DRY_RING],
            dry_pos: 0,
            shift: 0.0,
            wanted: 0.0,
            target: -1,
            note_age: 0.0,
            steady_ref: 0.0,
            since_jump: 1.0,
            unvoiced_for: 1e9,
            sung: -1.0,
            center1: 0.0,
            center2: 0.0,
            extra_wanted: 0.0,
            extra: 0.0,
            note_time: 0.0,
            lfo_phase: 0.0,
            candidate_time: 0.0,
            candidate: -1,
            scale_offset: 0,
            var_rate: 1.0,
            var_depth: 1.0,
            var_rate_aim: 1.0,
            var_depth_aim: 1.0,
            activity: 0.0,
            hp_x: [0.0; 2],
            hp_y: [0.0; 2],
            pass_gain: 1.0,
            pass_quiet: 0.0,
            breath_now: 0.0,
            breath_gate: 0.0,
            breath_running: false,
            rng: 0x2545F491,
            held: Vec::new(),
            tone_phase: [0.0; 128],
            tone_gain: [0.0; 128],
            tone_active: false,
            meter_sung: -1.0,
            meter_target: -1.0,
            meter_shift: 0.0,
            meter_held: 0.0,
            meter_in: 0.0,
            meter_out: 0.0,
        };
        if let Some(p) = initial {
            e.cur_range = range_index(at(p, RANGE));
            e.cur_low = at(p, LOW_LATENCY) >= 0.5 || at(p, CLASSIC_MODE) >= 0.5;
        }
        e
    }

    /// C++ `make(params)`: a fresh engine prepared at 44100 Hz.
    pub fn make(initial: Option<&[f32]>) -> Self {
        let mut e = Self::new(initial);
        e.prepare(44100.0);
        e
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.sr = (if sample_rate > 0.0 { sample_rate } else { 44100.0 }).clamp(8000.0, MAX_RATE);
        self.breath.prepare(self.sr);
        let (rg, low) = (self.cur_range, self.cur_low);
        self.configure(rg, low);
    }

    pub fn reset(&mut self) {
        self.det.reset();
        self.psola.reset();
        self.activity = 0.0;
        self.pass_gain = 1.0;
        self.pass_quiet = 0.0;
        self.hp_x = [0.0; 2];
        self.hp_y = [0.0; 2];
        self.dry.iter_mut().for_each(|v| *v = 0.0);
        self.dry_pos = 0;
        self.shift = 0.0;
        self.wanted = 0.0;
        self.target = -1;
        self.note_age = 0.0;
        self.unvoiced_for = 1e9;
        self.sung = -1.0;
        self.center1 = 0.0;
        self.center2 = 0.0;
        self.extra_wanted = 0.0;
        self.extra = 0.0;
        self.note_time = 0.0;
        self.lfo_phase = 0.0;
        self.candidate_time = 0.0;
        self.candidate = -1;
        self.scale_offset = 0;
        self.var_rate = 1.0;
        self.var_depth = 1.0;
        self.var_rate_aim = 1.0;
        self.var_depth_aim = 1.0;
        self.breath.reset();
        self.voiced_ring.iter_mut().for_each(|v| *v = 0);
        self.breath_now = 0.0;
        self.breath_gate = 0.0;
        self.breath_running = false;
    }

    pub fn set_held_notes(&mut self, channels: Vec<[u64; 2]>) {
        self.held = channels;
    }

    /// Whether the engine follows the held notes with these parameters.
    pub fn follows_held_notes_with(params: &[f32]) -> bool {
        midi_channel_index(at(params, MIDI_CHANNEL)) >= 0
    }

    pub fn latency_samples(&self) -> i32 {
        self.latency_now
    }

    /// 0: sung note / 127, 1: target note / 127, 2: applied correction
    /// (0.5 ± semitones / 4), 3: input peak, 4: output peak, 5: held MIDI
    /// pitch classes / 4096.
    pub fn control_output(&self, o: i32) -> f32 {
        match o {
            0 => self.meter_sung.max(0.0) / 127.0,
            1 => self.meter_target.max(0.0) / 127.0,
            2 => (0.5 + self.meter_shift / 4.0).clamp(0.0, 1.0),
            3 => self.meter_in,
            4 => self.meter_out,
            5 => self.meter_held,
            _ => 0.0,
        }
    }

    fn configure(&mut self, rg: i32, low: bool) {
        self.cur_range = rg;
        self.cur_low = low;
        self.det_hop = (128.0 * self.sr / 44100.0).round().max(16.0) as i32;
        self.det
            .prepare(self.sr, range_min_hz(rg), range_max_hz(rg), self.det_hop);
        self.det.set_harmonic_guard(true);
        self.latency = latency_for(self.sr, rg, low).min(DRY_RING as i32 - 1);
        self.psola
            .prepare(self.sr, self.sr / range_min_hz(rg), self.latency);
        let centre = self.det.window_centre();
        self.psola.set_mark_lag(centre);
        self.latency_now = self.latency;
        self.reset();
    }

    fn next_random(&mut self) -> f64 {
        let mut r = self.rng;
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        self.rng = r;
        r as f64 / 2147483647.5 - 1.0
    }

    fn held_bit(&self, ch: i32, k: i32) -> bool {
        if ch < 0 || ch as usize >= self.held.len() {
            return false;
        }
        (self.held[ch as usize][(k >> 6) as usize] >> (k & 63)) & 1 == 1
    }

    /// Processes `l` (and `r` when given) in place with the slot's parameters
    /// `p` (a `maxEffectParams` array; missing entries read 0, as a
    /// value-initialised C++ `EffectParams` does beyond its defaults).
    pub fn process(&mut self, l: &mut [f32], r: Option<&mut [f32]>, p: &[f32]) {
        let rg = range_index(at(p, RANGE));
        // Classic runs the short-latency path.
        let low = at(p, LOW_LATENCY) >= 0.5 || at(p, CLASSIC_MODE) >= 0.5;
        if rg != self.cur_range || low != self.cur_low {
            let (rg2, low2) = (rg, low);
            self.configure(rg2, low2);
        }
        self.det
            .set_threshold((0.05 + 0.25 * at(p, TRACKING).clamp(0.0, 1.0)) as f32);

        // the target notes: the scale on the key, minus the notes switched off
        let mut notes: u16 = 0;
        for k in 0..12 {
            if at(p, NOTE_C + k) >= 0.5 {
                notes |= 1u16 << k;
            }
        }
        let sc = effective_scale(at(p, SCALE), at(p, MORE_SCALES));
        let mut bypass: u16 = 0;
        for k in 0..12 {
            if at(p, BYPASS_C + k) >= 0.5 {
                bypass |= 1u16 << k;
            }
        }
        let nat_db = natural_vibrato_db(at(p, NATURAL_VIBRATO));
        let nat_gain: f64 = (if nat_db < 0.0 { 0.66f64 } else { 0.0f64 }).max(10f64.powf(nat_db / 34.0))
            * (if at(p, KEEP_VIBRATO) >= 0.5 {
                vibrato_amount_of(at(p, VIBRATO_AMOUNT))
            } else {
                0.0
            });
        let linked = at(p, SPEED_LINK) >= 0.5;
        let speed_tau = speed_ms(at(p, SPEED)) * 0.001;
        let hysteresis = HYSTERESIS_ST + tolerance_cents_of(at(p, TOLERANCE_CENTS)) / 100.0;
        let hold_time = tolerance_time_ms(at(p, TOLERANCE_TIME)) * 0.001;
        let amount = at(p, CORRECTION).clamp(0.0, 1.0) as f64;
        let natural = (nat_gain - 1.0).abs() > 1e-9 || !linked;
        let ignore_vib = at(p, IGNORE_VIBRATO) >= 0.5;
        let vib_shape = vibrato_shape_index(at(p, VIBRATO_SHAPE));
        let vib_inc = vibrato_rate_hz(at(p, VIBRATO_RATE)) / self.sr;
        let vib_depth = vibrato_depth_cents(at(p, VIBRATO_DEPTH)) / 100.0;
        let vib_delay = vibrato_onset_ms(at(p, VIBRATO_DELAY)) * 0.001;
        let vib_onset = vibrato_onset_ms(at(p, VIBRATO_ONSET)) * 0.001;
        let vib_amp = vibrato_amplitude_depth(vibrato_amplitude_of(at(p, VIBRATO_AMPLITUDE)));
        let vib_formant = at(p, VIBRATO_FORMANT).clamp(0.0, 1.0) as f64;
        let vib_var = at(p, VIBRATO_VARIATION).clamp(0.0, 1.0) as f64;
        let throat_ratio =
            (throat_semitones(throat_percent(at(p, THROAT_LENGTH))) / 12.0).exp2();
        let in_scale = at(p, TRANSPOSE_IN_SCALE) >= 0.5;
        let scale_steps = scale_transpose_steps(at(p, SCALE_TRANSPOSE));
        let mut mask: u16 = scale_mask(sc, key_index(at(p, KEY)), notes) & notes;
        let mut dirs = [NoteDir::Nearest; 12];
        let mut any_dir = false;
        for k in 0..12 {
            dirs[k] = note_dir(at(p, NOTE_DIR_C + k));
            any_dir = any_dir || dirs[k] != NoteDir::Nearest;
        }
        let low_note = range_note(at(p, RANGE_LOW));
        let high_note = range_note(at(p, RANGE_HIGH));
        let ranged = low_note > 0 || high_note < 127;
        let keyed = !group_octaves_on(p) && any_key_override(p);

        // MIDI targets: the pitch classes held on the source channel
        let ch = midi_channel_index(at(p, MIDI_CHANNEL));
        let mut held_mask: u16 = 0;
        if ch >= 0 {
            for k in 0..128 {
                if self.held_bit(ch, k) {
                    held_mask |= 1u16 << (k % 12);
                }
            }
            if held_mask != 0 && at(p, LEARN_MIDI) < 0.5 {
                mask = held_mask;
            }
        }
        self.meter_held = held_mask as f32 / 4096.0;

        let a_ref = reference_hz(at(p, REFERENCE));
        let tau = retune_ms(at(p, RETUNE)) * 0.001;
        let human = at(p, HUMANIZE).clamp(0.0, 1.0) as f64;
        let flex = at(p, FLEX_TUNE).clamp(0.0, 1.0) as f64;
        let knob_trans = transpose_semitones(at(p, TRANSPOSE)) as f64;
        let f_shift = (formant_semitones_wide(at(p, FORMANT_SHIFT), at(p, WIDE_FORMANT) >= 0.5)
            / 12.0)
            .exp2();
        // the drive stage: y = K·(s(G·x + b) − s(b))
        let drive_on = at(p, DRIVE_STAGE) >= 0.5;
        let dv = 10.0 * at(p, DRIVE).clamp(0.0, 1.0) as f64;
        let dg = 10f64.powf((-2.646 + 3.6529 * dv) / 20.0);
        let dk = 10f64.powf((0.751 - 1.9875 * dv) / 20.0);
        let trim_gain = 10f64.powf((-24.0 + 48.0 * at(p, OUTPUT_TRIM).clamp(0.0, 1.0) as f64) / 20.0);
        let side = |v: f64| v / (1.0 + (v / 1.2707).abs().powf(2.0545)).powf(1.0 / 2.0545);
        let side_b = side(0.341);
        let preserve = at(p, FORMANT_PRESERVE) >= 0.5;
        let breath_aim = breath_gain(at(p, BREATHINESS));
        let breath_on = breath_aim > 0.0 || self.breath_now > 1e-6;
        if !breath_on && self.breath_running {
            self.breath.reset();
            self.voiced_ring.iter_mut().for_each(|v| *v = 0);
            self.breath_now = 0.0;
            self.breath_gate = 0.0;
            self.breath_running = false;
        }
        let breath_smooth = 1.0 - (-1.0 / (0.01 * self.sr)).exp();
        let voiced_delay = (self.latency - self.det.window_centre()).clamp(0, DRY_RING as i32 - 1) as i64;
        let wet = at(p, MIX).clamp(0.0, 1.0) as f64;
        let waves = at(p, WAVES_LAW) >= 0.5;
        let pass_smooth = if waves {
            1.0 - (-1.0 / (0.005 * self.sr)).exp()
        } else {
            0.0
        };
        let dt = 1.0 / self.sr;
        let stereo = r.is_some();
        let n = if let Some(rv) = r.as_deref() {
            l.len().min(rv.len())
        } else {
            l.len()
        };
        let mut peak_in = 0.0f32;
        let mut peak_out = 0.0f32;
        let shelf_pole = (-2.0 * std::f64::consts::PI * 3000.0 / self.sr).exp();
        let activity_coef = 1.0 - (-1.0 / (0.01 * self.sr)).exp();
        let extra_coef = 1.0 - (-dt / 0.003).exp();
        let mut retune_t = -1.0;
        let mut retune_coef = 1.0;

        // scalar correction state, written back at the end
        let (mut shift, mut wanted, mut target) = (self.shift, self.wanted, self.target);
        let (mut note_age, mut steady_ref, mut since_jump, mut unvoiced_for, mut sung) =
            (self.note_age, self.steady_ref, self.since_jump, self.unvoiced_for, self.sung);
        let (mut center1, mut center2, mut extra_wanted, mut extra, mut note_time) =
            (self.center1, self.center2, self.extra_wanted, self.extra, self.note_time);
        let (mut lfo_phase, mut candidate_time, mut candidate, mut scale_offset) =
            (self.lfo_phase, self.candidate_time, self.candidate, self.scale_offset);
        let (mut var_rate, mut var_depth, mut var_rate_aim, mut var_depth_aim) =
            (self.var_rate, self.var_depth, self.var_rate_aim, self.var_depth_aim);
        let (mut pass_gain, mut pass_quiet) = (self.pass_gain, self.pass_quiet);

        let mut r = r;
        for i in 0..n {
            let clean = |v: f32| if v.is_finite() { v } else { 0.0 };
            let xin0 = clean(l[i]);
            let xin1 = match r.as_deref() {
                Some(rv) => clean(rv[i]),
                None => xin0,
            };
            let xin = [xin0, xin1];
            let mid = if stereo { 0.5f32 * (xin[0] + xin[1]) } else { xin[0] };

            let trans = if in_scale { scale_offset as f64 } else { knob_trans };
            if self.det.push(mid) {
                let (hz, period, voiced) = {
                    let e = self.det.estimate();
                    (e.hz, e.period, e.voiced)
                };
                let hop = self.det_hop as f64 / self.sr;
                if voiced && hz > 0.0 {
                    self.psola.set_pitch(period, true);
                    sung = hz_to_note(hz, a_ref);
                    let new_phrase = unvoiced_for > 0.06;
                    since_jump += hop;
                    if new_phrase {
                        center1 = sung;
                        center2 = sung;
                    } else {
                        let a = 1.0 - (-hop / 0.08).exp();
                        center1 += a * (sung - center1);
                        center2 += a * (center1 - center2);
                    }
                    let resid = sung - center2;
                    let flatten = if linked {
                        0.0
                    } else {
                        (0.001 / speed_tau.max(1e-4)).min(1.0)
                    };
                    extra_wanted = if natural {
                        (nat_gain - 1.0) * (1.0 - flatten) * resid - flatten * resid
                    } else {
                        0.0
                    };
                    let heard = sung + extra_wanted;
                    if new_phrase {
                        steady_ref = sung;
                        note_age = 0.0;
                        since_jump = 1.0;
                    } else if (sung - steady_ref).abs() > 0.04 {
                        steady_ref = sung;
                        if since_jump >= 0.03 && since_jump < 0.15 {
                            note_age = 0.0;
                        }
                        since_jump = 0.0;
                    } else {
                        steady_ref += (1.0 - (-hop / 0.05).exp()) * (sung - steady_ref);
                        note_age += hop;
                    }
                    if new_phrase {
                        target = -1;
                        shift = 0.0;
                    }
                    let heard_pitch = if ignore_vib { center2 } else { sung };
                    let t = if keyed {
                        target_note_keys(heard_pitch, p, mask, target, hysteresis)
                    } else if any_dir {
                        target_note(heard_pitch, mask, target, hysteresis, Some(&dirs))
                    } else {
                        nearest_note(heard_pitch, mask, target, hysteresis)
                    };
                    if t != target && hold_time > 0.0 && target >= 0 {
                        if t == candidate {
                            candidate_time += hop;
                        } else {
                            candidate = t;
                            candidate_time = hop;
                        }
                    }
                    if t != target && (hold_time <= 0.0 || target < 0 || candidate_time >= hold_time) {
                        target = t;
                        note_age = 0.0;
                        note_time = 0.0;
                        candidate = -1;
                        candidate_time = 0.0;
                    } else {
                        note_time += hop;
                        if t == target {
                            candidate = -1;
                        }
                    }
                    if new_phrase {
                        note_time = 0.0;
                    }
                    wanted = target as f64 - heard;
                    if target >= 0 {
                        scale_offset = transpose_in_scale_note(target, mask, scale_steps) - target;
                    }
                    let bypassed = if keyed {
                        note_status(p, target, mask) == KeyStatus::Bypass
                    } else {
                        (bypass >> target.rem_euclid(12)) & 1 == 1
                    };
                    if bypassed {
                        wanted = 0.0;
                    }
                    if ranged && (sung < low_note as f64 - 0.5 || sung > high_note as f64 + 0.5) {
                        wanted = 0.0;
                    }
                    if flex > 0.0 {
                        let up = sung > target as f64;
                        let mut gap = 1;
                        while gap < 12
                            && mask != 0
                            && (mask >> (target + if up { gap } else { -gap }).rem_euclid(12)) & 1 == 0
                        {
                            gap += 1;
                        }
                        let d = wanted.abs() * 100.0 / gap as f64;
                        let keep = if d > 1e-6 {
                            ((1.0 - flex) / flex * (50.0 - d) / d).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        wanted *= keep;
                    }
                    if unvoiced_for > 0.06 && tau <= 0.0 {
                        shift = wanted;
                    }
                    unvoiced_for = 0.0;
                } else {
                    self.psola.set_pitch(0.0, false);
                    extra_wanted = 0.0;
                    unvoiced_for += hop;
                    if unvoiced_for > 0.06 {
                        sung = -1.0;
                    }
                }
            }

            let mut t = tau;
            if human > 0.0 {
                let x = ((note_age - 0.275) / 0.1).clamp(0.0, 1.0);
                t += human * 0.135 * x * x * (3.0 - 2.0 * x);
            }
            if t != retune_t {
                retune_t = t;
                retune_coef = if t > 0.0 { 1.0 - (-dt / t).exp() } else { 1.0 };
            }
            shift += retune_coef * (wanted - shift);

            let mut semis = shift + trans;
            if natural || extra != 0.0 {
                extra += extra_coef * (extra_wanted - extra);
                semis += extra;
            }
            if amount < 1.0 {
                semis = (semis - trans) * amount + trans;
            }
            let mut vib_semis = 0.0;
            let mut vib_level = 0.0;
            if vib_shape > 0 {
                lfo_phase += vib_inc * var_rate;
                if lfo_phase >= 1.0 {
                    lfo_phase -= lfo_phase.floor();
                    var_rate_aim = 1.0 + 0.25 * vib_var * self.next_random();
                    var_depth_aim = 1.0 + 0.5 * vib_var * self.next_random();
                }
                if vib_var <= 0.0 {
                    var_rate_aim = 1.0;
                    var_depth_aim = 1.0;
                }
                let glide = 1.0 - (-vib_inc * 2.0).exp();
                var_rate += glide * (var_rate_aim - var_rate);
                var_depth += glide * (var_depth_aim - var_depth);
                if unvoiced_for <= 0.0 && note_time > vib_delay {
                    let env = if vib_onset > 0.0 {
                        ((note_time - vib_delay) / vib_onset).min(1.0)
                    } else {
                        1.0
                    };
                    let w = if vib_shape == 1 {
                        (2.0 * std::f64::consts::PI * lfo_phase).sin()
                    } else if vib_shape == 2 {
                        if lfo_phase < 0.5 { 1.0 } else { -1.0 }
                    } else {
                        2.0 * lfo_phase - 1.0
                    };
                    vib_semis = vib_depth * var_depth * env * w;
                    vib_level = vib_amp * var_depth * env * w;
                    semis += vib_semis;
                }
            }
            semis = semis.clamp(-24.0, 24.0);
            let ratio = (semis / 12.0).exp2();
            let formant = if preserve {
                f_shift
                    * throat_ratio
                    * (if vib_formant > 0.0 {
                        (vib_formant * vib_semis / 12.0).exp2()
                    } else {
                        1.0
                    })
            } else {
                ratio * f_shift
            };
            self.psola.set_shift(ratio, formant);
            self.psola.set_normalise(self.activity as f32);

            let mut y = [0.0f32; 2];
            self.psola
                .process(&xin, &mut y, if stereo { 2 } else { 1 });

            // the dry signal, delayed like the wet one
            let w = (self.dry_pos & (DRY_RING as i64 - 1)) as usize;
            let rd = ((self.dry_pos - self.latency as i64) & (DRY_RING as i64 - 1)) as usize;
            self.dry[w] = xin[0];
            self.dry[w + DRY_RING] = xin[1];
            let (d0, d1) = (self.dry[rd], self.dry[rd + DRY_RING]);
            self.dry_pos += 1;

            {
                let a = shelf_pole;
                let want = if unvoiced_for > 0.0 {
                    0.0
                } else {
                    ((semis - trans).abs() / 0.05).min(1.0)
                };
                self.activity += activity_coef * (want - self.activity);
                const LIFT: f64 = 0.18850222743702228; // 10^(1.5/20) - 1
                for c in 0..2 {
                    self.hp_y[c] = a * (self.hp_y[c] + y[c] as f64 - self.hp_x[c]);
                    self.hp_x[c] = y[c] as f64;
                    y[c] = (y[c] as f64 + self.activity * LIFT * self.hp_y[c]) as f32;
                }
            }
            if breath_on {
                self.breath_running = true;
                self.voiced_ring[(self.dry_pos & (DRY_RING as i64 - 1)) as usize] =
                    if unvoiced_for <= 0.0 { 1 } else { 0 };
                let voiced_then = self.voiced_ring
                    [((self.dry_pos - voiced_delay) & (DRY_RING as i64 - 1)) as usize]
                    != 0;
                self.breath_now += breath_smooth * (breath_aim - self.breath_now);
                self.breath_gate +=
                    breath_smooth * ((if voiced_then { 1.0 } else { 0.0 }) - self.breath_gate);
                let nz = self.breath.process(
                    if stereo {
                        0.5f32 * (y[0] + y[1])
                    } else {
                        y[0]
                    },
                    (self.breath_now * self.breath_gate) as f32,
                );
                y[0] += nz;
                y[1] += nz;
            }
            if waves {
                // the reference is the input itself while nothing is being corrected
                let applied = if unvoiced_for > 0.0 {
                    -1.0
                } else {
                    (semis - trans).abs()
                };
                let mut aim = if applied < 0.0 {
                    0.0
                } else {
                    ((applied - 0.01) / 0.02).clamp(0.0, 1.0)
                };
                pass_quiet = if aim < 1.0 { pass_quiet + dt } else { 0.0 };
                if pass_quiet < 0.08 {
                    aim = 1.0;
                }
                pass_gain += pass_smooth * (aim - pass_gain);
                if (aim - pass_gain).abs() < 1e-6 {
                    pass_gain = aim;
                }
                if pass_gain <= 0.0 {
                    y[0] = d0;
                    y[1] = d1;
                } else if pass_gain < 1.0 {
                    let hp = 0.5 * std::f64::consts::PI * pass_gain;
                    let gw = 0.5 * (pass_gain + hp.sin());
                    let gd = 0.5 * (1.0 - pass_gain + hp.cos());
                    y[0] = (gd * d0 as f64 + gw * y[0] as f64) as f32;
                    if stereo {
                        y[1] = (gd * d1 as f64 + gw * y[1] as f64) as f32;
                    }
                }
            }
            if vib_level != 0.0 {
                for v in y.iter_mut() {
                    *v = (*v as f64 * (1.0 + vib_level)) as f32;
                }
            }
            if drive_on {
                for v in y.iter_mut() {
                    *v = (dk * (side(dg * *v as f64 + 0.341) - side_b)) as f32;
                }
            }
            let out0 = (trim_gain * (d0 as f64 + wet * (y[0] as f64 - d0 as f64))) as f32;
            l[i] = out0;
            let mut out1 = 0.0f32;
            if let Some(rv) = r.as_deref_mut() {
                out1 = (trim_gain * (d1 as f64 + wet * (y[1] as f64 - d1 as f64))) as f32;
                rv[i] = out1;
            }
            peak_in = peak_in.max(xin[0].abs()).max(xin[1].abs());
            peak_out = peak_out.max(out0.abs());
            if stereo {
                peak_out = peak_out.max(out1.abs());
            }
        }

        // the MIDI reference tone: the held notes as sines at −18 … +18 dB
        if at(p, REFERENCE_TONE) >= 0.5 || self.tone_active {
            let amp = if at(p, REFERENCE_TONE) >= 0.5 {
                0.25 * 10f64.powf(reference_tone_db(at(p, REFERENCE_TONE_LEVEL)) / 20.0)
            } else {
                0.0
            };
            let fade = 1.0 / (0.005 * self.sr);
            self.tone_active = false;
            for k in 0..128i32 {
                let on = amp > 0.0 && ch >= 0 && self.held_bit(ch, k);
                let g = &mut self.tone_gain[k as usize];
                if !on && *g <= 0.0 {
                    continue;
                }
                let inc = a_ref * ((k - 69) as f64 / 12.0).exp2() / self.sr;
                let ph = &mut self.tone_phase[k as usize];
                for i in 0..n {
                    *g = if on {
                        (*g + fade).min(1.0)
                    } else {
                        (*g - fade).max(0.0)
                    };
                    let v = (amp * *g * (2.0 * std::f64::consts::PI * *ph).sin()) as f32;
                    *ph += inc;
                    *ph -= ph.floor();
                    l[i] += v;
                    if let Some(rv) = r.as_deref_mut() {
                        rv[i] += v;
                    }
                }
                if *g > 0.0 {
                    self.tone_active = true;
                }
            }
        }
        if breath_on {
            self.breath.tidy();
        }
        self.meter_in = peak_in.min(1.0);
        self.meter_out = peak_out.min(1.0);
        self.meter_sung = sung as f32;
        self.meter_target = target as f32;
        self.meter_shift = shift as f32;

        self.shift = shift;
        self.wanted = wanted;
        self.target = target;
        self.note_age = note_age;
        self.steady_ref = steady_ref;
        self.since_jump = since_jump;
        self.unvoiced_for = unvoiced_for;
        self.sung = sung;
        self.center1 = center1;
        self.center2 = center2;
        self.extra_wanted = extra_wanted;
        self.extra = extra;
        self.note_time = note_time;
        self.lfo_phase = lfo_phase;
        self.candidate_time = candidate_time;
        self.candidate = candidate;
        self.scale_offset = scale_offset;
        self.var_rate = var_rate;
        self.var_depth = var_depth;
        self.var_rate_aim = var_rate_aim;
        self.var_depth_aim = var_depth_aim;
        self.pass_gain = pass_gain;
        self.pass_quiet = pass_quiet;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PI: f64 = std::f64::consts::PI;

    #[test]
    fn laws_match_the_cpp() {
        assert_eq!(PARAM_NAMES.len(), PARAM_COUNT);
        assert_eq!(PARAM_NAMES[KEY], "Key");
        assert_eq!(PARAM_NAMES[BREATHINESS], "Breathiness");
        assert_eq!(range_index(0.0), 0);
        assert_eq!(range_name(1), "Alto / Tenor");
        assert!((range_min_hz(1) - 80.0).abs() < 1e-12);
        assert!((retune_ms(0.5) - 100.0).abs() < 1e-12);
        assert!((retune_ms(default_params()[RETUNE]) - 20.0).abs() < 0.01);
        assert_eq!(transpose_semitones(1.0), 12);
        assert_eq!(transpose_semitones(0.0), -12);
        assert!((reference_hz(0.5) - 440.0).abs() < 1e-12);
        assert_eq!(midi_channel_index(0.0), -1);
        assert_eq!(midi_channel_index(3.0 / 128.0), 2);
        assert!((natural_vibrato_db(1.0) - 12.0).abs() < 1e-12);
        assert!((formant_semitones(0.0) + 7.0).abs() < 1e-12);
        assert!((formant_semitones_wide(1.0, true) - 12.0).abs() < 1e-12);
        // the speed taper round-trips
        for ms in [0.1, 1.0, 15.0, 50.0, 120.0, 300.0, 800.0] {
            assert!((speed_ms(speed_value(ms)) - ms).abs() < 0.05, "{ms}");
        }
        // the throat law round-trips and is measured-shaped
        for pct in [50.0, 72.0, 100.0, 135.0, 180.0] {
            assert!((throat_percent(throat_value(pct)) - pct).abs() < 0.01, "{pct}");
        }
        assert!((throat_semitones(50.0) - 12.0 * 1.08).abs() < 1e-9);
        assert!((throat_semitones(180.0) + 12.0 * 1.8f64.log2() * 0.93).abs() < 1e-9);
        assert!((breath_gain(0.5) - 0.5).abs() < 1e-12); // square law, half travel = −12 dB of full
        assert!((breath_gain(1.0) - BREATH_FULL).abs() < 1e-12);
        assert_eq!(scale_transpose_steps(0.5), 0);
        assert_eq!(scale_transpose_value(3), 10.0 / 14.0);
        assert_eq!(latency_for(44100.0, 1, false), (2.0f64 * 44100.0 / 80.0).ceil() as i32 + 4);
        assert!(latency_for(44100.0, 0, true) < latency_for(44100.0, 3, false));
        assert_eq!(effective_scale(0.0, 0.5), Scale::WholeTone);
        assert_eq!(effective_scale(0.0, 1.0), Scale::Diminished);
        assert_eq!(effective_scale(1.0 / 13.0, 0.0), Scale::Major);
        assert_eq!(range_note(1.0), 127);
        assert_eq!(range_preset_notes(6), (0, 127));
        assert_eq!(range_preset_name(0), "Bass");
    }

    #[test]
    fn param_texts_match_the_cpp() {
        let d = default_params();
        // lynx_tune_slot_and_project_round95
        assert_eq!(param_text(SCALE, d[SCALE]), "Major");
        assert_eq!(param_text(RETUNE, d[RETUNE]), "20 ms");
        assert_eq!(param_text(REFERENCE, d[REFERENCE]), "440.0 Hz");
        assert_eq!(param_text(RANGE, d[RANGE]), "Alto / Tenor");
        assert_eq!(param_text(TRANSPOSE, 1.0), "+12 st");
        assert_eq!(param_text(MIDI_CHANNEL, 3.0 / 128.0), "Channel 3");
        assert_eq!(param_text(MIDI_CHANNEL, 0.0), "Off");
        assert_eq!(param_text(KEY, 0.0), "C");
        assert_eq!(param_text(KEY, 1.0), "B");
        assert_eq!(param_text(FORMANT_PRESERVE, 1.0), "On");
        assert_eq!(param_text(FORMANT_PRESERVE, 0.0), "Off");
        assert_eq!(param_text(FORMANT_SHIFT, 0.5), "+0.0 st");
        assert_eq!(param_text(TOLERANCE_CENTS, 0.0), "Off");
        assert_eq!(param_text(RANGE_LOW, 60.0 / 127.0), "C4");
        assert_eq!(param_text(TRANSPOSE_IN_SCALE, 1.0), "In scale");
        assert_eq!(param_text(SCALE_TRANSPOSE, 1.0), "+7 steps");
    }

    #[test]
    fn transpose_in_scale_and_note_choice() {
        // C major mask
        let cmaj = scale_mask(Scale::Major, 0, 0xfff);
        assert_eq!(transpose_in_scale_note(60, cmaj, 1), 62);
        assert_eq!(transpose_in_scale_note(60, cmaj, -1), 59);
        assert_eq!(transpose_in_scale_note(61, cmaj, 1), 63); // C# moves from C, +2, +1 = D#→63: base 60 +2 steps=62, +1
        assert_eq!(transpose_in_scale_note(60, cmaj, 0), 60);
        assert_eq!(transpose_in_scale_note(60, 0, 3), 60);
        // targetNote: nearest with hysteresis, then direction for an illegal sung key
        assert_eq!(target_note(61.4, cmaj, -1, 0.0, None), 62);
        assert_eq!(target_note(60.55, 0xfff, 60, 0.1, None), 60);
        let mut dirs = [NoteDir::Nearest; 12];
        dirs[1] = NoteDir::Up; // C# up
        assert_eq!(target_note(61.4, cmaj, -1, 0.0, Some(&dirs)), 62);
        dirs[1] = NoteDir::Down;
        assert_eq!(target_note(61.4, cmaj, -1, 0.0, Some(&dirs)), 60);
    }

    #[test]
    fn key_map_packing_and_status() {
        let mut p = default_params();
        assert!(!any_key_override(&p));
        assert_eq!(key_override(&p, 60), KeyStatus::Follow);
        assert_eq!(key_override(&p, 10), KeyStatus::Follow); // outside 24..119
        set_key_override(&mut p, 60, KeyStatus::Removed);
        set_key_override(&mut p, 61, KeyStatus::Bypass);
        set_key_override(&mut p, 119, KeyStatus::Legal);
        assert!(any_key_override(&p));
        assert_eq!(key_override(&p, 60), KeyStatus::Removed);
        assert_eq!(key_override(&p, 61), KeyStatus::Bypass);
        assert_eq!(key_override(&p, 119), KeyStatus::Legal);
        // group octaves on: the overrides are ignored, the note name rules
        let cmaj = scale_mask(Scale::Major, 0, 0xfff);
        assert_eq!(note_status(&p, 60, cmaj), KeyStatus::Legal);
        p[GROUP_OCTAVES] = 0.0;
        assert_eq!(note_status(&p, 60, cmaj), KeyStatus::Removed);
        assert_eq!(note_status(&p, 61, cmaj), KeyStatus::Bypass);
        // targetNoteKeys: a removed sung key with no direction goes to the nearest allowed
        assert_eq!(target_note_keys(60.0, &p, cmaj, -1, 0.0), 59); // C removed, B below is nearer than D? |60-59|=1 < |62-60|=2
        assert_eq!(next_remove_status(KeyStatus::Legal), KeyStatus::Removed);
        assert_eq!(next_remove_status(KeyStatus::Removed), KeyStatus::RemovedUp);
        assert_eq!(next_remove_status(KeyStatus::RemovedUp), KeyStatus::RemovedDown);
        assert_eq!(next_remove_status(KeyStatus::RemovedDown), KeyStatus::Legal);
        clear_key_overrides(&mut p);
        assert!(!any_key_override(&p));
    }

    #[test]
    fn shared_scale_round_trip() {
        clear_published_scale();
        assert_eq!(published_scale(), None);
        let mut p = default_params();
        p[KEY] = 4.0 / 11.0;
        p[NOTE_C + 2] = 0.0;
        let s = capture_scale(&p);
        publish_scale(&s);
        assert_eq!(published_scale(), Some(s));
        let mut q = default_params();
        apply_scale(&mut q, &s);
        assert_eq!(q[KEY], 4.0 / 11.0);
        assert_eq!(q[NOTE_C + 2], 0.0);
        assert_eq!(shared_scale_list().len(), SHARED_SCALE_PARAMS);
        clear_published_scale();
        assert_eq!(published_scale(), None);
    }

    // ---- synthetic vocals, as in tests/LynxTuneTests95.inc --------------------

    fn vowel(fs: f64, n: usize, f0: &dyn Fn(f64) -> f64) -> Vec<f32> {
        // a band-limited harmonic source (1/k^1.3) through three formant resonators
        struct Res {
            a1: f64,
            a2: f64,
            g: f64,
            z1: f64,
            z2: f64,
        }
        let res = |f: f64, bw: f64| {
            let r = (-PI * bw / fs).exp();
            Res {
                a1: -2.0 * r * (2.0 * PI * f / fs).cos(),
                a2: r * r,
                g: 1.0 - r,
                z1: 0.0,
                z2: 0.0,
            }
        };
        let mut rs = [res(700.0, 80.0), res(1220.0, 90.0), res(2600.0, 120.0)];
        let amps: Vec<f64> = (1..=80).map(|k| (k as f64).powf(-1.3)).collect();
        let mut y = vec![0.0f32; n];
        let mut ph = 0.0;
        let mut seed: u32 = 1;
        for (i, slot) in y.iter_mut().enumerate() {
            let f = f0(i as f64 / fs);
            ph += f / fs;
            ph -= ph.floor();
            let harmonics = ((fs * 0.45 / f) as i32).min(80);
            let mut x = 0.0;
            for k in 1..=harmonics {
                x += (2.0 * PI * k as f64 * ph).sin() * amps[(k - 1) as usize];
            }
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            x += 1e-3 * ((seed >> 8) as f64 / 16777216.0 - 0.5);
            let mut o = 0.0;
            for r in rs.iter_mut() {
                let v = r.g * x - r.a1 * r.z1 - r.a2 * r.z2;
                r.z2 = r.z1;
                r.z1 = v;
                o += v;
            }
            *slot = (0.3 * o) as f32;
        }
        y
    }

    fn measure_hz(x: &[f32], from: i64, len: usize, fs: f64, fmin: f64, fmax: f64) -> f64 {
        // McLeod NSDF pitch measure, as the C++ test's independent measure
        let tmin = (fs / fmax) as i32;
        let tmax = (fs / fmin) as i32;
        if from < 0 || from as usize + len + tmax as usize + 2 > x.len() {
            return 0.0;
        }
        let mut nsdf = vec![0.0f64; (tmax + 2) as usize];
        for t in 0..=tmax + 1 {
            let (mut r, mut m) = (0.0, 0.0);
            for j in from..(from + len as i64 - t as i64) {
                let a = x[j as usize] as f64;
                let b = x[(j + t as i64) as usize] as f64;
                r += a * b;
                m += a * a + b * b;
            }
            nsdf[t as usize] = if m > 0.0 { 2.0 * r / m } else { 0.0 };
        }
        let top = (tmin..=tmax).map(|t| nsdf[t as usize]).fold(f64::MIN, f64::max);
        for t in tmin.max(1)..=tmax {
            let (a, b, c) = (nsdf[(t - 1) as usize], nsdf[t as usize], nsdf[(t + 1) as usize]);
            if b >= 0.9 * top && b >= a && b >= c {
                let d = a - 2.0 * b + c;
                return fs / (t as f64 + if d != 0.0 { 0.5 * (a - c) / d } else { 0.0 });
            }
        }
        0.0
    }

    fn cents(hz: f64, ref_hz: f64) -> f64 {
        1200.0 * (hz / ref_hz).log2()
    }

    fn formant_centre(x: &[f32], from: usize, len: usize, fs: f64) -> f64 {
        let (mut num, mut den) = (0.0, 0.0);
        let mut f = 200.0;
        while f <= 1800.0 {
            let w = 2.0 * PI * f / fs;
            let (mut re, mut im) = (0.0, 0.0);
            for i in 0..len {
                let v = x[from + i] as f64
                    * (0.5 - 0.5 * (2.0 * PI * i as f64 / (len - 1) as f64).cos());
                re += v * (w * i as f64).cos();
                im -= v * (w * i as f64).sin();
            }
            num += f * (re * re + im * im);
            den += re * re + im * im;
            f += 10.0;
        }
        if den > 0.0 {
            num / den
        } else {
            0.0
        }
    }

    fn run_tune(
        x: &[f32],
        fs: f64,
        p: &[f32],
        held: Option<&Vec<[u64; 2]>>,
        block: usize,
    ) -> (Vec<f32>, i32) {
        let mut fx = Engine::make(Some(p));
        fx.prepare(fs);
        if let Some(h) = held {
            fx.set_held_notes(h.clone());
        }
        let mut y = x.to_vec();
        for chunk in y.chunks_mut(block) {
            fx.process(chunk, None, p);
        }
        (y, fx.latency_samples())
    }

    #[test]
    fn corrects_to_the_scale_round95() {
        let fs = 44100.0;
        let sung = [
            220.0 * (30.0f64 / 1200.0).exp2(),
            261.6256 * (-40.0f64 / 1200.0).exp2(),
            277.1826 * (40.0f64 / 1200.0).exp2(),
        ];
        let x = vowel(fs, (fs * 2.4) as usize, &|t| sung[((t / 0.8) as usize).min(2)]);
        let mut p = default_params();
        p[RETUNE] = 0.0;
        let (y, latency) = run_tune(&x, fs, &p, None, 256);
        assert_eq!(latency, latency_for(fs, 1, false));
        let want = [220.0, 261.6256, 293.6648];
        let mut worst = 0.0f64;
        for k in 0..3 {
            for t in [0.3, 0.5] {
                worst = worst.max(
                    cents(
                        measure_hz(&y, ((k as f64 * 0.8 + t) * fs) as i64 + latency as i64, 2048, fs, 60.0, 1200.0),
                        want[k],
                    )
                    .abs(),
                );
            }
        }
        assert!(worst < 3.0, "worst {worst} cents");

        // chromatic: the third note goes to C#4 instead
        p[SCALE] = 0.0;
        let (z, latency) = run_tune(&x, fs, &p, None, 256);
        let c = cents(measure_hz(&z, (2.0 * fs) as i64 + latency as i64, 2048, fs, 60.0, 1200.0), 277.1826);
        assert!(c.abs() < 3.0, "{c}");

        // a note switched off is never a target: without D the third note goes to C
        p[SCALE] = 1.0 / (SCALE_COUNT as f32 - 1.0);
        p[NOTE_C + 2] = 0.0;
        let (w, latency) = run_tune(&x, fs, &p, None, 256);
        let c = cents(measure_hz(&w, (2.0 * fs) as i64 + latency as i64, 2048, fs, 60.0, 1200.0), 261.6256);
        assert!(c.abs() < 3.0, "{c}");

        // key and reference: E major, A4 = 432 Hz — the first note goes to that tuning's A3
        let mut p = default_params();
        p[RETUNE] = 0.0;
        p[KEY] = 4.0 / 11.0;
        p[REFERENCE] = (432.0f32 - 430.0) / 20.0;
        let (v, latency) = run_tune(&x, fs, &p, None, 256);
        let c = cents(measure_hz(&v, (0.4 * fs) as i64 + latency as i64, 2048, fs, 60.0, 1200.0), 216.0);
        assert!(c.abs() < 3.0, "{c}");

        // transpose +2 on top of the correction, at 48 kHz in low-latency mode too
        let mut p = default_params();
        p[RETUNE] = 0.0;
        p[TRANSPOSE] = 14.0 / 24.0;
        p[LOW_LATENCY] = 1.0;
        let x48 = vowel(48000.0, 48000, &|_| sung[0]);
        let (u, latency) = run_tune(&x48, 48000.0, &p, None, 256);
        assert_eq!(latency, latency_for(48000.0, 1, true));
        assert!(latency < (0.016 * 48000.0) as i32);
        let c = cents(
            measure_hz(&u, 24000 + latency as i64, 2048, 48000.0, 60.0, 1200.0),
            220.0 * (2.0f64 / 12.0).exp2(),
        );
        assert!(c.abs() < 3.0, "{c}");
    }

    #[test]
    fn retune_speed_round95() {
        let fs = 44100.0;
        let x = vowel(fs, (fs * 2.0) as usize, &|t| {
            220.0 * ((25.0 + 25.0 * (2.0 * PI * 5.5 * t).sin()) / 1200.0).exp2()
        });
        let spread = |y: &[f32], latency: i32| {
            let (mut lo, mut hi) = (1e9f64, -1e9f64);
            let mut t = 0.6;
            while t < 1.8 {
                let c = cents(
                    measure_hz(y, (t * fs) as i64 + latency as i64, 1024, fs, 150.0, 400.0),
                    220.0,
                );
                lo = lo.min(c);
                hi = hi.max(c);
                t += 0.02;
            }
            hi - lo
        };
        let in_spread = spread(&x, 0);
        let mut p = default_params();
        p[RETUNE] = 0.0;
        let (y, lat) = run_tune(&x, fs, &p, None, 256);
        let hard = spread(&y, lat);
        p[RETUNE] = 1.0;
        let (y, lat) = run_tune(&x, fs, &p, None, 256);
        let slow = spread(&y, lat);
        p[RETUNE] = 0.1;
        p[HUMANIZE] = 1.0;
        let (y, lat) = run_tune(&x, fs, &p, None, 256);
        let human = spread(&y, lat);
        p[HUMANIZE] = 0.0;
        let (y, lat) = run_tune(&x, fs, &p, None, 256);
        let fast = spread(&y, lat);
        assert!(in_spread > 40.0, "{in_spread}");
        assert!(hard < 0.2 * in_spread, "{hard} vs {in_spread}");
        assert!(slow > 0.6 * in_spread, "{slow} vs {in_spread}");
        assert!(human < fast * 1.5 + 2.0, "{human} vs {fast}");
    }

    #[test]
    fn formants_round95() {
        let fs = 44100.0;
        let x = vowel(fs, (fs * 1.5) as usize, &|_| 164.8138);
        let mut p = default_params();
        p[RETUNE] = 0.0;
        p[SCALE] = 0.0;
        p[TRANSPOSE] = 14.0 / 24.0;
        let f1_in = formant_centre(&x, 30000, 4096, fs);
        let (kept, latency) = run_tune(&x, fs, &p, None, 256);
        let f1_kept = formant_centre(&kept, 30000 + latency as usize, 4096, fs);
        p[FORMANT_PRESERVE] = 0.0;
        let (moved, latency) = run_tune(&x, fs, &p, None, 256);
        let f1_moved = formant_centre(&moved, 30000 + latency as usize, 4096, fs);
        p[FORMANT_PRESERVE] = 1.0;
        p[FORMANT_SHIFT] = 0.5 - 3.0 / 14.0;
        let (lower, latency) = run_tune(&x, fs, &p, None, 256);
        let f1_lower = formant_centre(&lower, 30000 + latency as usize, 4096, fs);
        assert!((f1_kept / f1_in - 1.0).abs() < 0.06, "{} vs {}", f1_kept, f1_in);
        assert!(f1_moved / f1_in > 1.06);
        assert!(f1_lower / f1_in < 0.94);
        let c = cents(
            measure_hz(&moved, 30000 + latency as i64, 2048, fs, 60.0, 1200.0),
            184.9972,
        );
        assert!(c.abs() < 3.0, "{c}");
    }

    #[test]
    fn midi_targets_round95() {
        let fs = 44100.0;
        let x = vowel(fs, fs as usize, &|_| 220.0 * (60.0f64 / 1200.0).exp2());
        let mut p = default_params();
        p[RETUNE] = 0.0;
        p[MIDI_CHANNEL] = 3.0 / 128.0;
        let mut held = vec![[0u64; 2]; 4];
        held[2][1] |= 1u64 << (82 - 64); // A#5 held: A#3 is the target
        let (y, latency) = run_tune(&x, fs, &p, Some(&held), 256);
        let c = cents(measure_hz(&y, 22050 + latency as i64, 2048, fs, 60.0, 1200.0), 233.0819);
        assert!(c.abs() < 3.0, "{c}");
        let none = vec![[0u64; 2]; 4];
        let (z, latency) = run_tune(&x, fs, &p, Some(&none), 256);
        let c = cents(measure_hz(&z, 22050 + latency as i64, 2048, fs, 60.0, 1200.0), 220.0);
        assert!(c.abs() < 3.0, "{c}");
    }

    #[test]
    fn transparency_and_dry_mix_round95() {
        let fs = 44100.0;
        let mut x = vowel(fs, fs as usize, &|_| 196.0);
        let mut seed: u32 = 3;
        for i in 30000..34000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            x[i] = 0.1 * ((seed >> 8) as f32 / 16777216.0 - 0.5);
        }
        let p = default_params();
        let (y, latency) = run_tune(&x, fs, &p, None, 256);
        let residual_db = |a: usize, b: usize| {
            let (mut err, mut refr) = (0.0, 0.0);
            for i in a..b {
                let e = y[i + latency as usize] as f64 - x[i] as f64;
                err += e * e;
                refr += x[i] as f64 * x[i] as f64;
            }
            10.0 * (err / refr).log10()
        };
        assert!(residual_db(8000, 29500) < -50.0, "{}", residual_db(8000, 29500));
        assert!(residual_db(30500, 33500) < -60.0, "{}", residual_db(30500, 33500));
        assert!(residual_db(38500, 42000) < -50.0, "{}", residual_db(38500, 42000));

        // dry mix 0 = the input delayed exactly; non-finite input does not poison the state
        let mut p = default_params();
        p[MIX] = 0.0;
        let (d, latency) = run_tune(&x, fs, &p, None, 256);
        for i in 0..x.len() {
            if i + latency as usize >= x.len() {
                break;
            }
            assert_eq!(d[i + latency as usize], x[i], "dry sample {i}");
        }
        let mut bad = x.clone();
        bad[100] = f32::NAN;
        let (o, _) = run_tune(&bad, fs, &p, None, 256);
        assert!(o[100..2000].iter().all(|v| v.is_finite()));
    }

    #[test]
    fn meters_follow_the_voice() {
        let fs = 44100.0;
        let x = vowel(fs, fs as usize, &|_| 220.0 * (40.0f64 / 1200.0).exp2());
        let mut p = default_params();
        p[RETUNE] = 0.0;
        let mut fx = Engine::make(Some(&p));
        fx.prepare(fs);
        assert!(fx.latency_samples() > 0);
        let mut y = x.clone();
        for chunk in y.chunks_mut(256) {
            fx.process(chunk, None, &p);
        }
        // sung A3+40c ≈ note 57.4, target A3 = 57, correction ≈ −0.4 st
        let sung = fx.control_output(0) * 127.0;
        let target = fx.control_output(1) * 127.0;
        assert!((sung - 57.4).abs() < 0.3, "{sung}");
        assert_eq!(target, 57.0);
        let shift = 4.0 * (fx.control_output(2) - 0.5);
        assert!((shift + 0.4).abs() < 0.1, "{shift}");
        assert!(fx.control_output(3) > 0.0 && fx.control_output(3) <= 1.0);
        assert_eq!(fx.control_output(9), 0.0);
        assert!(Engine::follows_held_notes_with(&{
            let mut q = default_params();
            q[MIDI_CHANNEL] = 3.0 / 128.0;
            q
        }));
        let _ = y;
    }
}
