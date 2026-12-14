//! Port of `src/core/DrumControls.{h,cpp}`: the editable controls of FL's drum and physical-model
//! generators, and the parameter tables the editors and automation use.

use std::sync::OnceLock;

use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::engineparams::EngineParam;
use crate::drum_state;

/// The parameter table an engine's editor / automation uses (the same shape as `lynx::modelparams::Table`
/// in `lynx-physmod`, kept here so the UI crate depends only on `lynx-core` and `lynx-platform`).
#[derive(Clone, Copy)]
pub struct Table {
    pub params: &'static [EngineParam],
    pub get: fn(&ChannelDef, &EngineParam) -> Option<f32>,
    pub set: fn(&mut ChannelDef, &EngineParam, f32) -> bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    /// the knob's name (English, shown as the tooltip)
    pub name: String,
    /// parameter index in the engine's storage
    pub index: i32,
    pub low: f32,
    pub high: f32,
    /// whole numbers (switches, menus, raw FL integers)
    pub integer: bool,
    /// Drumaxx: a parameter of the selected pad (index + 44·pad); DrumSynth Live: of the selected key
    pub per_part: bool,
}

fn unit(name: &str, index: i32) -> Control {
    Control { name: name.into(), index, low: 0.0, high: 1.0, integer: false, per_part: false }
}

fn flag(name: &str, index: i32) -> Control {
    Control { integer: true, ..unit(name, index) }
}

fn ranged(name: &str, index: i32, low: f32, high: f32) -> Control {
    Control { name: name.into(), index, low, high, integer: true, per_part: false }
}

fn part(c: Control) -> Control {
    Control { per_part: true, ..c }
}

fn drumpad_voice() -> Vec<Control> {
    vec![
        flag("Mallet retrig", 0),
        unit("Mid retrig", 1),
        unit("Mallet amp", 2),
        unit("Mallet decay", 3),
        unit("Mallet noise", 4),
        unit("Mallet noise RP", 5),
        unit("Membrane decay", 6),
        unit("Membrane cutoff", 7),
        unit("Membrane tension", 8),
        unit("Membrane phase", 9),
        unit("Membrane material", 10),
        unit("Membrane size", 11),
        unit("Membrane shape", 12),
        unit("Low freq", 13),
        unit("Low res", 14),
        unit("SOF freq", 15),
        unit("SOF decay", 16),
        unit("SOF level", 17),
        unit("Mid freq", 18),
        unit("Mid level", 19),
        unit("Mid res", 20),
        unit("Mid freq mod", 21),
        unit("Mid level mod", 22),
        unit("Mid attack", 23),
        unit("High freq", 24),
        unit("High level", 25),
        unit("High res", 26),
        unit("Lo-fi", 27),
        unit("Hold", 28),
        unit("Pitch", 29),
        ranged("Vel mod 1 target", 30, 0.0, 28.0),
        ranged("Vel mod 2 target", 31, 0.0, 28.0),
        ranged("Vel mod 3 target", 32, 0.0, 28.0),
        ranged("Vel mod 4 target", 33, 0.0, 28.0),
        unit("Vel mod 1 value", 34),
        unit("Vel mod 2 value", 35),
        unit("Vel mod 3 value", 36),
        unit("Vel mod 4 value", 37),
    ]
}

fn make_drumaxx() -> Vec<Control> {
    let mut out = Vec::new();
    for c in drumpad_voice() {
        out.push(part(Control { index: c.index + 5, ..c }));
    }
    for pad in 0..16 {
        let p = pad + 1;
        out.push(unit(&format!("Pad {p} volume"), 44 * pad));
        out.push(unit(&format!("Pad {p} pan"), 44 * pad + 1));
        out.push(flag(&format!("Pad {p} mute"), 44 * pad + 2));
        out.push(flag(&format!("Pad {p} solo"), 44 * pad + 3));
    }
    out.push(unit("Master", 0x2c1));
    out.push(flag("EQ on", 0x2c3));
    const BANDS: [&str; 8] = ["EQ band 1", "EQ band 2", "EQ band 3", "EQ band 4", "EQ band 5", "EQ band 6", "EQ band 7", "EQ band 8"];
    for (b, name) in BANDS.iter().enumerate() {
        out.push(unit(name, 0x2c4 + b as i32));
    }
    out.push(flag("Limiter on", 0x2cc));
    out.push(unit("Limiter gain", 0x2cd));
    out.push(unit("Limiter release", 0x2ce));
    out
}

fn make_sakura() -> Vec<Control> {
    let mut v = vec![
        unit("Master", 0),
        unit("Tune", 1),
        unit("Amp attack", 2),
        unit("Amp decay", 3),
        unit("Amp sustain", 4),
        unit("Amp release", 5),
        unit("Str1 decay", 6),
        flag("Str1 decay inv", 7),
        unit("Str1 damp offset", 8),
        unit("Str1 damp", 9),
        unit("Str1 damp sharp", 10),
        unit("Str2 decay", 11),
        flag("Str2 decay inv", 12),
        unit("Str2 damp offset", 13),
        unit("Str2 damp", 14),
        unit("Str2 damp sharp", 15),
        unit("Saturation", 16),
        unit("String mix", 17),
        unit("Stereo sep", 18),
        unit("Comb ratio", 19),
        unit("Comb feedback", 20),
        flag("Comb feedback inv", 21),
        unit("Comb level", 22),
        flag("Comb level inv", 23),
        unit("Lo-cut", 24),
        unit("Lo-cut res", 25),
        unit("Hi-cut attack", 26),
        unit("Hi-cut decay", 27),
        unit("Hi-cut sustain", 28),
        unit("Hi-cut", 29),
        unit("Hi-cut res", 30),
        unit("Noise level", 31),
        unit("Noise rate", 32),
        unit("Hi-cut drive", 33),
        unit("EG attack", 34),
        unit("EG decay", 35),
        unit("EG sustain", 36),
        unit("EG release", 37),
        unit("LFO rate", 38),
        flag("Delay on", 63),
        unit("Delay time", 64),
        unit("Delay feedback", 65),
        unit("Delay speed", 66),
        unit("Delay depth", 67),
        unit("Delay blur", 68),
        unit("Delay wet", 69),
        flag("Chorus on", 70),
        unit("Chorus rate", 71),
        unit("Chorus depth", 72),
        unit("Chorus wet", 73),
        flag("Reverb on", 74),
        unit("Reverb mix", 75),
        unit("Reverb decay", 76),
        unit("Reverb color", 77),
        ranged("Str2 ratio", 111, 0.0, 6.0),
        ranged("Delay sync", 112, 0.0, 9.0),
        unit("Transpose", 113),
    ];
    const RES: [[&str; 8]; 3] = [
        ["Res 1 freq", "Res 2 freq", "Res 3 freq", "Res 4 freq", "Res 5 freq", "Res 6 freq", "Res 7 freq", "Res 8 freq"],
        ["Res 1 feedback", "Res 2 feedback", "Res 3 feedback", "Res 4 feedback", "Res 5 feedback", "Res 6 feedback", "Res 7 feedback", "Res 8 feedback"],
        ["Res 1 on", "Res 2 on", "Res 3 on", "Res 4 on", "Res 5 on", "Res 6 on", "Res 7 on", "Res 8 on"],
    ];
    const MOD: [[&str; 8]; 4] = [
        ["Mod 1 source", "Mod 2 source", "Mod 3 source", "Mod 4 source", "Mod 5 source", "Mod 6 source", "Mod 7 source", "Mod 8 source"],
        ["Mod 1 amount", "Mod 2 amount", "Mod 3 amount", "Mod 4 amount", "Mod 5 amount", "Mod 6 amount", "Mod 7 amount", "Mod 8 amount"],
        ["Mod 1 negative", "Mod 2 negative", "Mod 3 negative", "Mod 4 negative", "Mod 5 negative", "Mod 6 negative", "Mod 7 negative", "Mod 8 negative"],
        ["Mod 1 target", "Mod 2 target", "Mod 3 target", "Mod 4 target", "Mod 5 target", "Mod 6 target", "Mod 7 target", "Mod 8 target"],
    ];
    for k in 0..8 {
        v.push(unit(RES[0][k], 39 + k as i32));
        v.push(unit(RES[1][k], 47 + k as i32));
        v.push(flag(RES[2][k], 55 + k as i32));
        v.push(ranged(MOD[0][k], 79 + 4 * k as i32, 0.0, 8.0));
        v.push(unit(MOD[1][k], 80 + 4 * k as i32));
        v.push(flag(MOD[2][k], 81 + 4 * k as i32));
        v.push(ranged(MOD[3][k], 82 + 4 * k as i32, 0.0, 14.0));
    }
    v
}

fn make_drum_synth() -> Vec<Control> {
    let mut v = vec![
        ranged("Level", 0, 0.0, 128.0),
        ranged("Pan", 1, -64.0, 64.0),
        ranged("Tone", 2, -50.0, 50.0),
        ranged("Osc1 harmonics", 3, -50.0, 50.0),
        ranged("Osc1 freq", 4, 0.0, 1000.0),
        ranged("Osc1 width", 5, 0.0, 127.0),
        ranged("Osc1 sweep", 6, 0.0, 127.0),
        ranged("Osc1 decay", 7, 0.0, 127.0),
        ranged("Osc1 level", 8, 0.0, 127.0),
        ranged("Osc2 shape", 9, 0.0, 127.0),
        ranged("Osc2 freq", 10, 0.0, 1000.0),
        ranged("Osc2 width", 11, 0.0, 127.0),
        ranged("Osc2 attack", 12, 0.0, 127.0),
        ranged("Osc2 decay", 13, 0.0, 127.0),
        ranged("Osc2 level", 14, 0.0, 127.0),
        ranged("Waveform", 15, -1.0, 17.0),
        ranged("Wave tune", 16, -50.0, 50.0),
        ranged("Wave mix", 17, 0.0, 127.0),
        ranged("Retrig count", 18, 0.0, 100.0),
        ranged("Retrig rate", 19, 0.0, 127.0),
        ranged("Retrig decay", 20, 0.0, 127.0),
        ranged("Release", 21, 0.0, 127.0),
        ranged("Osc1 invert", 22, 0.0, 1.0),
        ranged("Click", 23, 0.0, 100.0),
        ranged("Voice mode", 24, 0.0, 5.0),
        ranged("Vel > osc1 freq", 25, -50.0, 50.0),
        ranged("Vel > osc1 level", 26, -50.0, 50.0),
        ranged("Vel > osc2 freq", 27, -50.0, 50.0),
        ranged("Vel > osc2 level", 28, -50.0, 50.0),
        ranged("Vel > wave tune", 29, -50.0, 50.0),
        ranged("Vel > tone", 30, -50.0, 50.0),
        ranged("Vel > osc1 harm", 31, -50.0, 50.0),
        ranged("Osc1 noise", 32, 0.0, 1.0),
        ranged("Ring mod", 33, 0.0, 127.0),
        ranged("Send level", 35, 0.0, 128.0),
        ranged("Morph amount", 37, 0.0, 128.0),
    ];
    for c in &mut v {
        c.per_part = true;
    }
    v
}

fn controls_table(kind: InstrumentKind) -> Option<Vec<Control>> {
    Some(match kind {
        InstrumentKind::Fruitkick => vec![
            ranged("Max freq", 0, -2400.0, 3600.0),
            ranged("Min freq", 1, -1200.0, 1200.0),
            ranged("Freq decay", 2, 0.0, 256.0),
            ranged("Amp decay", 3, 0.0, 256.0),
            ranged("Click", 4, 0.0, 64.0),
            ranged("Distortion", 5, 0.0, 128.0),
        ],
        InstrumentKind::Plucked => vec![
            ranged("Decay", 0, 0.0, 256.0),
            ranged("Color", 1, 0.0, 128.0),
            ranged("Normalize", 2, 0.0, 1.0),
            ranged("Gate", 3, 0.0, 1.0),
            ranged("Widen", 4, 0.0, 1.0),
        ],
        InstrumentKind::Drumpad => drumpad_voice(),
        InstrumentKind::Drumaxx => make_drumaxx(),
        InstrumentKind::Bassdrum => vec![
            unit("Output", 0),
            unit("Sampling", 1),
            unit("Duration", 2),
            unit("Sub bass", 3),
            unit("Drive", 4),
            unit("Attack", 5),
            unit("Base", 6),
            unit("Peak", 7),
            unit("Slide", 8),
            unit("Var base", 9),
            unit("Var peak", 10),
            unit("Var slide", 11),
            unit("Var phase", 12),
            unit("Click cut", 13),
            unit("Click freq", 14),
            unit("Click level", 15),
            unit("Noise A", 16),
            unit("Noise D", 17),
            unit("Noise S", 18),
            unit("Noise start", 19),
            unit("Noise pitch", 20),
            unit("Noise mix", 21),
            unit("Noise filter", 22),
        ],
        InstrumentKind::Drumsynth => make_drum_synth(),
        InstrumentKind::Sakura => make_sakura(),
        InstrumentKind::Slayer => vec![
            ranged("Strings", 0, 0.0, 6.0),
            ranged("Coils", 1, 0.0, 2.0),
            ranged("Pickup", 2, 0.0, 65535.0),
            ranged("Tone", 3, 0.0, 65535.0),
            ranged("Slap", 4, 0.0, 65535.0),
            ranged("Fret", 5, 0.0, 65535.0),
            ranged("Harmonic", 6, 0.0, 65535.0),
            ranged("Damp", 7, 0.0, 65535.0),
            ranged("Vel volume", 8, 0.0, 65535.0),
            ranged("Vel damp", 9, 0.0, 65535.0),
            ranged("Amp type", 12, 0.0, 3.0),
            ranged("Drive", 13, 0.0, 65535.0),
            ranged("Presence", 14, 0.0, 65535.0),
            ranged("Feedback", 15, 0.0, 65535.0),
            ranged("EQ low", 16, 0.0, 65535.0),
            ranged("EQ mid", 17, 0.0, 65535.0),
            ranged("EQ high", 18, 0.0, 65535.0),
            ranged("Cabinet", 19, 0.0, 3.0),
            ranged("Effect", 20, 0.0, 15.0),
            ranged("FX par 1", 21, 0.0, 65535.0),
            ranged("FX par 2", 22, 0.0, 65535.0),
            ranged("Mode", 24, 0.0, 5.0),
            ranged("Timing", 25, 0.0, 65535.0),
            ranged("Latch", 26, 0.0, 1.0),
            ranged("Glissando", 27, 0.0, 1.0),
            ranged("Pitchbend 2", 28, 0.0, 127.0),
        ],
        _ => return None,
    })
}

fn cache(kind: InstrumentKind) -> &'static OnceLock<Option<Vec<Control>>> {
    static KICK: OnceLock<Option<Vec<Control>>> = OnceLock::new();
    static PLUCK: OnceLock<Option<Vec<Control>>> = OnceLock::new();
    static PAD: OnceLock<Option<Vec<Control>>> = OnceLock::new();
    static MAXX: OnceLock<Option<Vec<Control>>> = OnceLock::new();
    static BASS: OnceLock<Option<Vec<Control>>> = OnceLock::new();
    static DSL: OnceLock<Option<Vec<Control>>> = OnceLock::new();
    static SAK: OnceLock<Option<Vec<Control>>> = OnceLock::new();
    static SLAY: OnceLock<Option<Vec<Control>>> = OnceLock::new();
    match kind {
        InstrumentKind::Fruitkick => &KICK,
        InstrumentKind::Plucked => &PLUCK,
        InstrumentKind::Drumpad => &PAD,
        InstrumentKind::Drumaxx => &MAXX,
        InstrumentKind::Bassdrum => &BASS,
        InstrumentKind::Drumsynth => &DSL,
        InstrumentKind::Sakura => &SAK,
        InstrumentKind::Slayer => &SLAY,
        _ => &KICK,
    }
}

/// The controls of an engine (empty for other kinds).
pub fn controls(kind: InstrumentKind) -> &'static [Control] {
    if !matches!(
        kind,
        InstrumentKind::Fruitkick
            | InstrumentKind::Plucked
            | InstrumentKind::Drumpad
            | InstrumentKind::Drumaxx
            | InstrumentKind::Bassdrum
            | InstrumentKind::Drumsynth
            | InstrumentKind::Sakura
            | InstrumentKind::Slayer
    ) {
        return &[];
    }
    cache(kind).get_or_init(|| controls_table(kind)).as_deref().unwrap_or(&[])
}

pub fn find(kind: InstrumentKind, name: &str) -> Option<&'static Control> {
    controls(kind).iter().find(|c| c.name == name)
}

pub fn default_part(def: &ChannelDef) -> i32 {
    if def.instrument == InstrumentKind::Drumsynth {
        let mut key = 60;
        if drum_state::DRUM_SYNTH_EDITOR_KEY_INDEX < def.model_params.len() {
            key = def.model_params[drum_state::DRUM_SYNTH_EDITOR_KEY_INDEX] as i32;
        }
        return if drum_state::drum_synth_key_to_slot(key) >= 0 { key } else { 60 };
    }
    0
}

pub fn absolute_index(kind: InstrumentKind, c: &Control, part_index: i32) -> i32 {
    if !c.per_part {
        return c.index;
    }
    match kind {
        InstrumentKind::Drumaxx => c.index + 44 * part_index.clamp(0, 15),
        InstrumentKind::Drumsynth => {
            let slot = drum_state::drum_synth_key_to_slot(part_index);
            if slot < 0 { -1 } else { drum_state::DRUM_SYNTH_PATCH_PARAMS as i32 * slot + c.index }
        }
        _ => c.index,
    }
}

pub fn value(def: &ChannelDef, c: &Control, part_index: i32) -> Option<f32> {
    let index = absolute_index(def.instrument, c, part_index);
    if index < 0 { None } else { raw_value(def, index) }
}

pub fn set_value(def: &mut ChannelDef, c: &Control, v: f32, part_index: i32) -> bool {
    if !v.is_finite() {
        return false;
    }
    let mut v = v.clamp(c.low, c.high);
    if c.integer {
        v = v.round();
    }
    let index = absolute_index(def.instrument, c, part_index);
    index >= 0 && set_raw_value(def, index, v)
}

fn i32_at(s: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(s[at..at + 4].try_into().unwrap())
}

fn put32(s: &mut Vec<u8>, at: usize, v: i32) {
    s[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

const PLUCKED_DEFAULTS: [i32; 5] = [128, 64, 1, 0, 1];

/// A slayer state is usable when it has FL's version word.
fn slayer_state_usable(s: &[u8]) -> bool {
    s.len() >= 4
}

pub fn raw_value(def: &ChannelDef, index: i32) -> Option<f32> {
    let s = def.plugin_state.vec();
    let m = &def.model_params;
    if index < 0 {
        return None;
    }
    match def.instrument {
        InstrumentKind::Fruitkick => {
            if !drum_state::fruit_kick_state_usable(s) || index >= 6 {
                return None;
            }
            Some(drum_state::fruit_kick_param(s, index) as f32)
        }
        InstrumentKind::Plucked => {
            if index >= 5 {
                return None;
            }
            if s.is_empty() {
                return Some(PLUCKED_DEFAULTS[index as usize] as f32);
            }
            if s.len() < 20 {
                return None;
            }
            Some(i32_at(s, 4 * index as usize) as f32)
        }
        InstrumentKind::Drumpad | InstrumentKind::Sakura | InstrumentKind::Drumsynth => {
            m.get(index as usize).map(|v| if v.is_finite() { *v } else { 0.0 })
        }
        InstrumentKind::Drumaxx => {
            let v = drum_state::drumaxx_param(s, index as i64);
            v.is_finite().then_some(v)
        }
        InstrumentKind::Bassdrum => {
            let at = drum_state::bass_drum_param_offset(s, index as i64);
            if at < 0 || at as usize + 4 > s.len() {
                return None;
            }
            let v = f32::from_le_bytes(s[at as usize..at as usize + 4].try_into().unwrap());
            Some(if v.is_finite() { v } else { 0.0 })
        }
        InstrumentKind::Slayer => {
            if !slayer_state_usable(s) {
                return None;
            }
            let at = 4 + 4 * index as usize;
            if index == 28 && at + 4 > s.len() {
                return Some(0.0); // a version-0 state: no mod wheel saved
            }
            if at + 4 > s.len() {
                return None;
            }
            Some(i32_at(s, at) as f32)
        }
        _ => None,
    }
}

pub fn set_raw_value(def: &mut ChannelDef, index: i32, v: f32) -> bool {
    if index < 0 || !v.is_finite() {
        return false;
    }
    let instrument = def.instrument;
    let s = def.plugin_state.edit();
    let m = &mut def.model_params;
    match instrument {
        InstrumentKind::Fruitkick => drum_state::fruit_kick_set_param(s, index, v.round() as i32),
        InstrumentKind::Plucked => {
            if s.is_empty() && index < 5 {
                for d in PLUCKED_DEFAULTS {
                    s.extend_from_slice(&d.to_le_bytes());
                }
            }
            if s.len() < 20 || index >= 5 {
                return false;
            }
            put32(s, 4 * index as usize, v.round() as i32);
            true
        }
        InstrumentKind::Drumpad | InstrumentKind::Sakura | InstrumentKind::Drumsynth => {
            if index as usize >= m.len() {
                return false;
            }
            m[index as usize] = v;
            true
        }
        InstrumentKind::Drumaxx => {
            if !drum_state::drumaxx_param(s, index as i64).is_finite() {
                return false;
            }
            drum_state::drumaxx_set_param(s, index as i64, v);
            true
        }
        InstrumentKind::Bassdrum => {
            let at = drum_state::bass_drum_param_offset(s, index as i64);
            if at < 0 || at as usize + 4 > s.len() {
                return false;
            }
            s[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
            true
        }
        InstrumentKind::Slayer => {
            let at = 4 + 4 * index as usize;
            if !slayer_state_usable(s) {
                return false;
            }
            if index == 28 && s.len() == 4 + 4 * 28 && i32_at(s, 0) == 0 {
                s.resize(4 + 4 * 29, 0);
                put32(s, 0, 1);
            }
            if at + 4 > s.len() {
                return false;
            }
            put32(s, at, v.round() as i32);
            true
        }
        _ => false,
    }
}

/// Every automatable parameter of the engine, by engine index (sorted).
pub fn params(kind: InstrumentKind) -> Vec<EngineParam> {
    let mut out = Vec::new();
    const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    for c in controls(kind) {
        let base = EngineParam { index: c.index, name: c.name.clone(), low: c.low, high: c.high, stepped: c.integer, ..EngineParam::default() };
        if !c.per_part {
            out.push(base);
        } else if kind == InstrumentKind::Drumaxx {
            for pad in 0..16 {
                out.push(EngineParam { index: c.index + 44 * pad, name: format!("Pad {} {}", pad + 1, c.name), ..base.clone() });
            }
        } else {
            for key in 0..drum_state::DRUM_SYNTH_PATCHES as i32 {
                let slot = drum_state::drum_synth_key_to_slot(key);
                out.push(EngineParam {
                    index: drum_state::DRUM_SYNTH_PATCH_PARAMS as i32 * slot.max(0) + c.index,
                    name: format!("{}{} {}", NOTES[(key % 12) as usize], key / 12, c.name),
                    ..base.clone()
                });
            }
        }
    }
    out.sort_by_key(|p| p.index);
    out
}

fn params_static(kind: InstrumentKind) -> &'static [EngineParam] {
    static KICK: OnceLock<Vec<EngineParam>> = OnceLock::new();
    static PLUCK: OnceLock<Vec<EngineParam>> = OnceLock::new();
    static PAD: OnceLock<Vec<EngineParam>> = OnceLock::new();
    static MAXX: OnceLock<Vec<EngineParam>> = OnceLock::new();
    static BASS: OnceLock<Vec<EngineParam>> = OnceLock::new();
    static DSL: OnceLock<Vec<EngineParam>> = OnceLock::new();
    static SAK: OnceLock<Vec<EngineParam>> = OnceLock::new();
    static SLAY: OnceLock<Vec<EngineParam>> = OnceLock::new();
    let cell = match kind {
        InstrumentKind::Fruitkick => &KICK,
        InstrumentKind::Plucked => &PLUCK,
        InstrumentKind::Drumpad => &PAD,
        InstrumentKind::Drumaxx => &MAXX,
        InstrumentKind::Bassdrum => &BASS,
        InstrumentKind::Drumsynth => &DSL,
        InstrumentKind::Sakura => &SAK,
        InstrumentKind::Slayer => &SLAY,
        _ => return &[],
    };
    cell.get_or_init(|| params(kind))
}

fn get_drum(c: &ChannelDef, p: &EngineParam) -> Option<f32> {
    raw_value(c, p.index)
}

fn set_drum(c: &mut ChannelDef, p: &EngineParam, raw: f32) -> bool {
    set_raw_value(c, p.index, raw)
}

fn drum_table(kind: InstrumentKind) -> Table {
    Table { params: params_static(kind), get: get_drum, set: set_drum }
}

pub fn fruit_kick_model_table() -> Table {
    drum_table(InstrumentKind::Fruitkick)
}
pub fn plucked_model_table() -> Table {
    drum_table(InstrumentKind::Plucked)
}
pub fn drumpad_model_table() -> Table {
    drum_table(InstrumentKind::Drumpad)
}
pub fn drumaxx_model_table() -> Table {
    drum_table(InstrumentKind::Drumaxx)
}
pub fn bass_drum_model_table() -> Table {
    drum_table(InstrumentKind::Bassdrum)
}
pub fn drum_synth_model_table() -> Table {
    drum_table(InstrumentKind::Drumsynth)
}
pub fn sakura_model_table() -> Table {
    drum_table(InstrumentKind::Sakura)
}
pub fn slayer_model_table() -> Table {
    drum_table(InstrumentKind::Slayer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_and_find() {
        assert_eq!(controls(InstrumentKind::Fruitkick).len(), 6);
        assert_eq!(controls(InstrumentKind::Plucked).len(), 5);
        assert_eq!(controls(InstrumentKind::Drumpad).len(), 38);
        assert_eq!(controls(InstrumentKind::Bassdrum).len(), 23);
        assert_eq!(controls(InstrumentKind::Drumsynth).len(), 36);
        // 38 per-pad voice controls + 4 × 16 pad controls + 13 master controls (DrumControls.cpp makeDrumaxx)
        assert_eq!(controls(InstrumentKind::Drumaxx).len(), 38 + 4 * 16 + 13);
        assert_eq!(controls(InstrumentKind::Sakura).len(), 113);
        assert_eq!(controls(InstrumentKind::Slayer).len(), 26);
        assert!(controls(InstrumentKind::Synth).is_empty());
        assert_eq!(find(InstrumentKind::Drumpad, "Pitch").unwrap().index, 29);
        assert!(find(InstrumentKind::Drumpad, "nope").is_none());
    }

    #[test]
    fn per_part_indices() {
        let c = find(InstrumentKind::Drumaxx, "Pitch").unwrap();
        assert_eq!(absolute_index(InstrumentKind::Drumaxx, c, 2), c.index + 88);
        assert_eq!(absolute_index(InstrumentKind::Drumaxx, c, 99), c.index + 44 * 15);
        let d = find(InstrumentKind::Drumsynth, "Level").unwrap();
        assert_eq!(absolute_index(InstrumentKind::Drumsynth, d, 60), 38 * drum_state::drum_synth_key_to_slot(60));
        assert_eq!(absolute_index(InstrumentKind::Drumsynth, d, 200), -1);
    }

    #[test]
    fn model_params_read_and_write() {
        let mut def = ChannelDef::default();
        def.instrument = InstrumentKind::Drumpad;
        def.model_params = vec![0.0; 38];
        let c = find(InstrumentKind::Drumpad, "Pitch").unwrap();
        assert_eq!(value(&def, c, 0), Some(0.0));
        assert!(set_value(&mut def, c, 2.0, 0));
        assert_eq!(def.model_params[29], 1.0); // clamped to the control's 0…1
        assert!(!set_value(&mut def, c, f32::NAN, 0));
        def.model_params.clear();
        assert_eq!(value(&def, c, 0), None);
        assert!(!set_value(&mut def, c, 0.0, 0));
    }

    #[test]
    fn plucked_state_defaults_and_writes() {
        let mut def = ChannelDef::default();
        def.instrument = InstrumentKind::Plucked;
        let c = find(InstrumentKind::Plucked, "Decay").unwrap();
        assert_eq!(value(&def, c, 0), Some(128.0));
        assert!(set_value(&mut def, c, 200.0, 0));
        assert_eq!(def.plugin_state.vec().len(), 20);
        assert_eq!(i32_at(def.plugin_state.vec(), 0), 200);
    }

    #[test]
    fn drum_synth_default_part_and_tables() {
        let mut def = ChannelDef::default();
        def.instrument = InstrumentKind::Drumsynth;
        def.model_params = vec![0.0; drum_state::DRUM_SYNTH_PARAM_COUNT];
        def.model_params[drum_state::DRUM_SYNTH_EDITOR_KEY_INDEX] = 60.0;
        assert_eq!(default_part(&def), 60);
        def.model_params[drum_state::DRUM_SYNTH_EDITOR_KEY_INDEX] = 200.0;
        assert_eq!(default_part(&def), 60);
        assert!(!params(InstrumentKind::Drumsynth).is_empty());
        let t = drum_synth_model_table();
        assert!(!t.params.is_empty());
    }
}
