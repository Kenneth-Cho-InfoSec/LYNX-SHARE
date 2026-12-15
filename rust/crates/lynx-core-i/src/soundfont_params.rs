//! Pure param/FL-state logic from `src/core/SoundFont.h/.cpp` (SoundFont player, round 158).
//! No font parsing, no audio, no Song types.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Param {
    Bank = 0,
    Program,
    ReverbAmount,
    ReverbOverride,
    ReverbBuiltIn,
    ReverbTrack,
    ChorusAmount,
    ChorusOverride,
    ChorusBuiltIn,
    ChorusTrack,
    Attack,
    Decay,
    Sustain,
    Release,
    LfoDelay,
    LfoAmount,
    LfoSpeed,
    Cutoff,
    CutoffMod,
    Resonance,
    BendRange,
    Resampling,
    ProgramMode,
    VelocityToCutoff,
    EmuEnvelope,
    IgnoreLinks,
    Polyphony,
    UseLoops,
    Volume,
    VelocityCurve,
    Transpose,
    ModWheel,
}

pub const PARAM_COUNT: usize = Param::ModWheel as usize + 1;

// Stable indices matching C++ enum values.
pub const P_BANK: usize = Param::Bank as usize;
pub const P_PROGRAM: usize = Param::Program as usize;
pub const P_REVERB_AMOUNT: usize = Param::ReverbAmount as usize;
pub const P_REVERB_OVERRIDE: usize = Param::ReverbOverride as usize;
pub const P_REVERB_BUILT_IN: usize = Param::ReverbBuiltIn as usize;
pub const P_REVERB_TRACK: usize = Param::ReverbTrack as usize;
pub const P_CHORUS_AMOUNT: usize = Param::ChorusAmount as usize;
pub const P_CHORUS_OVERRIDE: usize = Param::ChorusOverride as usize;
pub const P_CHORUS_BUILT_IN: usize = Param::ChorusBuiltIn as usize;
pub const P_CHORUS_TRACK: usize = Param::ChorusTrack as usize;
pub const P_ATTACK: usize = Param::Attack as usize;
pub const P_DECAY: usize = Param::Decay as usize;
pub const P_SUSTAIN: usize = Param::Sustain as usize;
pub const P_RELEASE: usize = Param::Release as usize;
pub const P_LFO_DELAY: usize = Param::LfoDelay as usize;
pub const P_LFO_AMOUNT: usize = Param::LfoAmount as usize;
pub const P_LFO_SPEED: usize = Param::LfoSpeed as usize;
pub const P_CUTOFF: usize = Param::Cutoff as usize;
pub const P_CUTOFF_MOD: usize = Param::CutoffMod as usize;
pub const P_RESONANCE: usize = Param::Resonance as usize;
pub const P_BEND_RANGE: usize = Param::BendRange as usize;
pub const P_RESAMPLING: usize = Param::Resampling as usize;
pub const P_PROGRAM_MODE: usize = Param::ProgramMode as usize;
pub const P_VELOCITY_TO_CUTOFF: usize = Param::VelocityToCutoff as usize;
pub const P_EMU_ENVELOPE: usize = Param::EmuEnvelope as usize;
pub const P_IGNORE_LINKS: usize = Param::IgnoreLinks as usize;
pub const P_POLYPHONY: usize = Param::Polyphony as usize;
pub const P_USE_LOOPS: usize = Param::UseLoops as usize;
pub const P_VOLUME: usize = Param::Volume as usize;
pub const P_VELOCITY_CURVE: usize = Param::VelocityCurve as usize;
pub const P_TRANSPOSE: usize = Param::Transpose as usize;
pub const P_MOD_WHEEL: usize = Param::ModWheel as usize;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub def: f32,
    pub integer: bool,
}

const INFOS: [ParamInfo; PARAM_COUNT] = [
    ParamInfo { id: "bank", name: "Bank", min: 0.0, max: 128.0, def: 0.0, integer: true },
    ParamInfo { id: "program", name: "Patch", min: 0.0, max: 127.0, def: 0.0, integer: true },
    ParamInfo { id: "reverbAmount", name: "Reverb level", min: 0.0, max: 1.0, def: 0.5, integer: false },
    ParamInfo { id: "reverbOverride", name: "Reverb: custom level", min: 0.0, max: 1.0, def: 1.0, integer: true },
    ParamInfo { id: "reverbBuiltIn", name: "Reverb: built-in", min: 0.0, max: 1.0, def: 1.0, integer: true },
    ParamInfo { id: "reverbTrack", name: "Reverb: send to", min: -1.0, max: 125.0, def: -1.0, integer: true },
    ParamInfo { id: "chorusAmount", name: "Chorus level", min: 0.0, max: 1.0, def: 0.5, integer: false },
    ParamInfo { id: "chorusOverride", name: "Chorus: custom level", min: 0.0, max: 1.0, def: 1.0, integer: true },
    ParamInfo { id: "chorusBuiltIn", name: "Chorus: built-in", min: 0.0, max: 1.0, def: 1.0, integer: true },
    ParamInfo { id: "chorusTrack", name: "Chorus: send to", min: -1.0, max: 125.0, def: -1.0, integer: true },
    ParamInfo { id: "attack", name: "Attack", min: 0.0, max: 1.0, def: 0.0, integer: false },
    ParamInfo { id: "decay", name: "Decay", min: 0.0, max: 1.0, def: 0.0, integer: false },
    ParamInfo { id: "sustain", name: "Sustain", min: 0.0, max: 1.0, def: 0.0, integer: false },
    ParamInfo { id: "release", name: "Release", min: 0.0, max: 1.0, def: 0.0, integer: false },
    ParamInfo { id: "lfoDelay", name: "LFO delay", min: 0.0, max: 1.0, def: 0.0, integer: false },
    ParamInfo { id: "lfoAmount", name: "LFO amount", min: 0.0, max: 1.0, def: 0.0, integer: false },
    ParamInfo { id: "lfoSpeed", name: "LFO speed", min: 0.0, max: 1.0, def: 0.0, integer: false },
    ParamInfo { id: "cutoff", name: "Cutoff", min: 0.0, max: 1.0, def: 0.0, integer: false },
    ParamInfo { id: "cutoffMod", name: "Cutoff mod", min: 0.0, max: 1.0, def: 0.0, integer: false },
    ParamInfo { id: "resonance", name: "Resonance", min: 0.0, max: 1.0, def: 0.0, integer: false },
    ParamInfo { id: "bendRange", name: "Pitch bend range", min: 0.0, max: 48.0, def: 2.0, integer: true },
    ParamInfo { id: "resampling", name: "Resampling", min: 0.0, max: 3.0, def: 1.0, integer: true },
    ParamInfo { id: "programMode", name: "Program mode", min: 0.0, max: 2.0, def: 0.0, integer: true },
    ParamInfo { id: "velocityToCutoff", name: "Velocity to cutoff", min: 0.0, max: 1.0, def: 1.0, integer: true },
    ParamInfo { id: "emuEnvelope", name: "EMU volume envelope", min: 0.0, max: 1.0, def: 0.0, integer: true },
    ParamInfo { id: "ignoreLinks", name: "Ignore sample links", min: 0.0, max: 1.0, def: 0.0, integer: true },
    ParamInfo { id: "polyphony", name: "Polyphony", min: 1.0, max: 256.0, def: 64.0, integer: true },
    ParamInfo { id: "useLoops", name: "Use loops", min: 0.0, max: 1.0, def: 1.0, integer: true },
    ParamInfo { id: "volume", name: "Volume", min: -48.0, max: 12.0, def: 0.0, integer: false },
    ParamInfo { id: "velocityCurve", name: "Velocity curve", min: 0.0, max: 4.0, def: 0.0, integer: true },
    ParamInfo { id: "transpose", name: "Transpose", min: -48.0, max: 48.0, def: 0.0, integer: true },
    ParamInfo { id: "modWheel", name: "Mod wheel", min: 0.0, max: 1.0, def: 0.0, integer: false },
];

pub fn param_info(index: usize) -> ParamInfo {
    INFOS[index.min(PARAM_COUNT - 1)]
}

pub const fn automatable(index: usize) -> bool {
    index < PARAM_COUNT && index != P_BANK && index != P_PROGRAM && index != P_REVERB_TRACK && index != P_CHORUS_TRACK
}

pub fn read_params(model_params: &[f32]) -> [f32; PARAM_COUNT] {
    let mut p = [0.0f32; PARAM_COUNT];
    for i in 0..PARAM_COUNT {
        let info = INFOS[i];
        let mut v = if i < model_params.len() { model_params[i] } else { info.def };
        if !v.is_finite() {
            v = info.def;
        }
        v = v.clamp(info.min, info.max);
        if info.integer {
            v = v.round();
        }
        p[i] = v;
    }
    p
}

pub fn default_params() -> [f32; PARAM_COUNT] {
    let mut out = [0.0f32; PARAM_COUNT];
    for (i, info) in INFOS.iter().enumerate() {
        out[i] = info.def;
    }
    out
}

pub fn normalise(index: usize, value: f32) -> f32 {
    let info = param_info(index);
    if info.max > info.min {
        ((value - info.min) / (info.max - info.min)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

pub fn denormalise(index: usize, value01: f32) -> f32 {
    let info = param_info(index);
    let v01 = if value01.is_finite() { value01 } else { 0.0 };
    let v = info.min + v01.clamp(0.0, 1.0) * (info.max - info.min);
    if info.integer { v.round() } else { v }
}

fn knob_seconds(k: f32) -> f32 {
    0.001 * 20000.0f32.powf(k.clamp(0.0, 1.0))
}

fn knob_cutoff_cents(k: f32) -> i32 {
    (1500.0f32 + 12000.0f32 * k.clamp(0.0, 1.0)).round() as i32
}

fn knob_lfo_cents(k: f32) -> f32 {
    let x = (k.clamp(0.0, 1.0) - 0.5) * 2.0;
    let sign = if x < 0.0 { -1000.0f32 } else { 1000.0f32 };
    sign * x * x
}

fn level_multiplier(k: f32) -> f32 {
    (19.0f32.powf(2.0 * k.clamp(0.0, 1.0)) - 1.0) / 18.0
}

fn knob_lfo_hz(k: f32) -> f32 {
    0.1 * 200.0f32.powf(k.clamp(0.0, 1.0))
}

fn fmt_seconds(s: f32) -> String {
    if s < 0.9995 {
        format!("{:.0} ms", s * 1000.0)
    } else {
        format!("{:.2} s", s)
    }
}

pub fn display_value(index: usize, v: f32) -> String {
    match index {
        x if x == P_ATTACK || x == P_DECAY || x == P_RELEASE || x == P_LFO_DELAY => {
            if v <= 0.0 { "Preset".to_string() } else { fmt_seconds(knob_seconds(v)) }
        }
        x if x == P_SUSTAIN => {
            if v <= 0.0 {
                "Preset".to_string()
            } else {
                format!("{:.0} %", v * 100.0)
            }
        }
        x if x == P_LFO_AMOUNT => {
            if v <= 0.0 {
                "Preset".to_string()
            } else {
                format!("{:+.0} cents", knob_lfo_cents(v))
            }
        }
        x if x == P_LFO_SPEED => {
            if v <= 0.0 {
                "Preset".to_string()
            } else {
                format!("{:.2} Hz", knob_lfo_hz(v))
            }
        }
        x if x == P_CUTOFF => {
            if v <= 0.0 {
                "Preset".to_string()
            } else {
                let hz = 8.176f64 * 2.0f64.powf(knob_cutoff_cents(v) as f64 / 1200.0);
                format!("{:.0} Hz", hz)
            }
        }
        x if x == P_REVERB_AMOUNT || x == P_CHORUS_AMOUNT => {
            format!("{:.0} %", level_multiplier(v) * 100.0)
        }
        x if x == P_CUTOFF_MOD || x == P_RESONANCE => {
            if v <= 0.0 {
                "Preset".to_string()
            } else {
                format!("{:.0} %", v * 100.0)
            }
        }
        x if x == P_MOD_WHEEL => {
            format!("{:.0} %", v * 100.0)
        }
        x if x == P_BEND_RANGE || x == P_TRANSPOSE => {
            let s = format!("{:+.0} st", v);
            if index == P_BEND_RANGE {
                if v >= 0.0 { s[1..].to_string() } else { s }
            } else {
                s
            }
        }
        x if x == P_RESAMPLING => {
            const NAMES: [&str; 4] = ["Crunchy (linear)", "Standard", "HQ", "Extreme HQ"];
            let i = (v as i32).clamp(0, 3) as usize;
            NAMES[i].to_string()
        }
        x if x == P_PROGRAM_MODE => {
            const NAMES: [&str; 3] = ["Automatic", "Instrument", "Drums"];
            let i = (v as i32).clamp(0, 2) as usize;
            NAMES[i].to_string()
        }
        x if x == P_VELOCITY_CURVE => {
            const NAMES: [&str; 5] = ["SoundFont", "Linear", "Soft", "Hard", "Fixed"];
            let i = (v as i32).clamp(0, 4) as usize;
            NAMES[i].to_string()
        }
        x if x == P_POLYPHONY => {
            format!("{:.0} voices", v)
        }
        x if x == P_VOLUME => {
            format!("{:+.1} dB", v)
        }
        x if x == P_REVERB_TRACK || x == P_CHORUS_TRACK => {
            if v < 0.0 {
                "None".to_string()
            } else if v < 1.0 {
                "Master".to_string()
            } else {
                format!("Insert {:.0}", v)
            }
        }
        _ => {
            let info = param_info(index);
            if info.integer && info.max <= 1.0 {
                if v >= 0.5 { "On".to_string() } else { "Off".to_string() }
            } else {
                format!("{}", v)
            }
        }
    }
}

/// FL Soundfont Player's velocity law (round 190qo): `(v / 0.78125)^0.75`, scaled so velocity
/// 100 keeps the SF2 curve's level there. The instrument picks this over `velocity_gain01` only
/// for the default curve on the current engine revision; that gate stays with the instrument.
pub fn fl_velocity_gain(velocity01: f32) -> f32 {
    let at100 = (99.0f32 / 127.0) * (99.0 / 127.0); // the SF2 curve's level at FL's velocity 100
    at100 * (velocity01.clamp(0.0, 1.0) / 0.78125f32).powf(0.75)
}

/// The `pVelocityCurve` gain law: 1 linear, 2 soft, 3 hard, 4 fixed, anything else the SF2
/// default (`v * v`, 960 cB concave). `curve` is the parameter value, truncated like the C++ cast.
pub fn velocity_gain01(curve: f32, v01: f32) -> f32 {
    let v = v01.clamp(0.0, 1.0);
    match curve as i32 {
        1 => v,
        2 => v.sqrt(),
        3 => v * v * v,
        4 => 1.0,
        _ => v * v,
    }
}

/// `velocityGain(vel)`: the gain law at a MIDI velocity over 127.
pub fn velocity_gain(curve: f32, vel: i32) -> f32 {
    velocity_gain01(curve, vel as f32 / 127.0)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetInfo {
    pub name: String,
    pub bank: i32,
    pub program: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlPlayerState {
    pub version: i32,
    pub p: [i32; 13],
    pub path: String,
    pub reverb_target: i32,
    pub chorus_target: i32,
    pub reverb_built_in: bool,
    pub chorus_built_in: bool,
    pub ignore_links: bool,
    pub velocity_filter: bool,
    pub emu_envelope: bool,
    pub resampling: i32,
    pub preset_index: i32,
    pub reverb_level: bool,
    pub chorus_level: bool,
    pub program_mode: i32,
}

impl Default for FlPlayerState {
    fn default() -> Self {
        Self {
            version: 0,
            p: [0; 13],
            path: String::new(),
            reverb_target: -1,
            chorus_target: -1,
            reverb_built_in: false,
            chorus_built_in: false,
            ignore_links: true,
            velocity_filter: true,
            emu_envelope: true,
            resampling: -1,
            preset_index: -1,
            reverb_level: true,
            chorus_level: true,
            program_mode: 0,
        }
    }
}

pub fn parse_fl_player_state(state: &[u8], out: &mut FlPlayerState) -> bool {
    let mut at: usize = 0;
    let have = |at: usize, n: usize, len: usize| at + n <= len;
    let read_i32 = |at: &mut usize| -> i32 {
        let mut v: u32 = 0;
        for b in 0..4 {
            v |= (state[*at + b] as u32) << (8 * b);
        }
        *at += 4;
        v as i32
    };
    let read_u8 = |at: &mut usize| -> u8 {
        let v = state[*at];
        *at += 1;
        v
    };

    let mut s = FlPlayerState::default();
    if !have(at, 4 + 52 + 1, state.len()) {
        return false;
    }
    s.version = read_i32(&mut at);
    if !(2..=6).contains(&s.version) {
        return false;
    }
    for i in 0..13 {
        s.p[i] = read_i32(&mut at);
    }
    let mut len: usize = read_u8(&mut at) as usize;
    if len == 0xFF {
        if !have(at, 4, state.len()) {
            return false;
        }
        len = read_i32(&mut at) as u32 as usize;
    }
    if !have(at, len, state.len()) {
        return false;
    }
    s.path = String::from_utf8_lossy(&state[at..at + len]).into_owned();
    at += len;
    while !s.path.is_empty() {
        let last = *s.path.as_bytes().last().unwrap();
        if last < 0x20 {
            s.path.pop();
        } else {
            break;
        }
    }
    if !have(at, 11, state.len()) {
        return false;
    }
    s.reverb_target = read_i32(&mut at);
    s.reverb_built_in = read_u8(&mut at) != 0;
    s.chorus_target = read_i32(&mut at);
    s.chorus_built_in = read_u8(&mut at) != 0;
    let _ = read_u8(&mut at); // (a flag with no use found)
    if s.version >= 3 && have(at, 18, state.len()) {
        s.ignore_links = read_u8(&mut at) != 0;
        s.velocity_filter = read_u8(&mut at) != 0;
        s.resampling = read_i32(&mut at);
        let _ = read_i32(&mut at); // (an engine argument FL resets to 1)
        s.preset_index = read_i32(&mut at);
    }
    if s.version >= 4 && have(at, 1, state.len()) {
        s.emu_envelope = read_u8(&mut at) != 0;
    }
    if s.version >= 5 && have(at, 2, state.len()) {
        s.reverb_level = read_u8(&mut at) != 0;
        let _ = read_u8(&mut at);
        s.chorus_level = true; // (FL's loader puts both bytes into the reverb box)
    }
    if s.version >= 6 && have(at, 4, state.len()) {
        s.program_mode = read_i32(&mut at);
        if !(0..=2).contains(&s.program_mode) {
            s.program_mode = 0;
        }
    }
    *out = s;
    true
}

pub fn fl_param_range(fl_index: i32) -> (i32, i32) {
    const RANGES: [(i32, i32); 13] = [
        (1, 256), (0, 127), (0, 256), (0, 256), (0, 127), (-1, 5940), (-1, 5940),
        (-1, 127), (-1, 5940), (-1, 5900), (-128, 127), (-1, 127), (-1, 127),
    ];
    if fl_index >= 0 && (fl_index as usize) < RANGES.len() {
        RANGES[fl_index as usize]
    } else {
        (0, 0)
    }
}

pub fn param_from_fl(fl_index: i32, raw: i32) -> Option<(usize, f32)> {
    let tiny: f32 = 1.0e-4;
    let seconds_knob = |s: f64| -> f32 {
        if s <= 0.001 {
            tiny
        } else {
            ((s / 0.001).ln() / 20000.0f64.ln()).clamp(1.0e-4, 1.0) as f32
        }
    };
    match fl_index {
        2 => Some((P_REVERB_AMOUNT, (raw.clamp(0, 256) as f32) / 256.0)),
        3 => Some((P_CHORUS_AMOUNT, (raw.clamp(0, 256) as f32) / 256.0)),
        4 => Some((P_MOD_WHEEL, (raw.clamp(0, 127) as f32) / 127.0)),
        5 => Some((P_ATTACK, if raw < 0 { 0.0 } else { seconds_knob(raw as f64 * 0.001) })),
        6 => Some((P_DECAY, if raw < 0 { 0.0 } else { seconds_knob(raw as f64 * 0.004) })),
        7 => {
            let v = if raw < 0 {
                0.0f32
            } else {
                let inner = (raw.min(127) as f64 / 127.0).powf(0.2);
                let db = -(1000.0 - 1000.0 * inner) / 200.0;
                (10.0f64.powf(db) as f32).max(tiny)
            };
            Some((P_SUSTAIN, v))
        }
        8 => Some((P_RELEASE, if raw < 0 { 0.0 } else { seconds_knob(raw as f64 * 0.004) })),
        9 => Some((P_LFO_DELAY, if raw < 0 { 0.0 } else { seconds_knob(raw as f64 * 0.004) })),
        10 => {
            let v = if raw <= -128 {
                0.0f32
            } else {
                // i64: raw comes from a saved FL state and can be any i32; raw * 1000 overflowed i32
                let t = ((raw as i64 * 1000 / 127).abs().min(1000) as f64 / 1000.0).sqrt() as f32;
                0.5 + 0.5 * t
            };
            Some((P_LFO_AMOUNT, v))
        }
        11 => {
            if raw < 0 {
                Some((P_LFO_SPEED, 0.0))
            } else {
                let hz = 8.176f64 * 2.0f64.powf(
                    (1200.0 * (raw as f64 * 0.0102739726).max(1.0e-9).log2()).round().clamp(-16000.0, 4500.0) / 1200.0
                );
                let v = ((hz / 0.1).ln() / 200.0f64.ln()).clamp(1.0e-4, 1.0) as f32;
                Some((P_LFO_SPEED, v))
            }
        }
        12 => {
            let v = if raw < 0 {
                0.0f32
            } else {
                ((raw.min(127) * 12000 / 127) as f32 / 12000.0).max(tiny)
            };
            Some((P_CUTOFF, v))
        }
        _ => None,
    }
}

pub fn automation_from_fl(fl_index: i32, fl_normalised: f32) -> Option<(usize, f32)> {
    let (lo, hi) = fl_param_range(fl_index);
    if hi <= lo || !fl_normalised.is_finite() {
        return None;
    }
    let raw = lo + ((fl_normalised.clamp(0.0, 1.0) * ((hi - lo) as f32) + 1.0e-3f32) as i32);
    let (param, value) = param_from_fl(fl_index, raw)?;
    Some((param, normalise(param, value)))
}

pub fn params_from_fl(fl: &FlPlayerState, font_presets: &[PresetInfo]) -> [f32; PARAM_COUNT] {
    let mut p = default_params();
    let v = fl.p;
    // the preset: v3+ by index into the presets sorted by bank, program; else (or no font) P1 = bank, P0 = program + 1
    let mut bank = v[1].clamp(0, 127);
    let mut program = v[0].clamp(1, 256) - 1;
    if program >= 128 {
        program -= 128;
        bank = 128;
    }
    if fl.version >= 3 && fl.preset_index >= 0 && (fl.preset_index as usize) < font_presets.len() {
        let mut sorted: Vec<PresetInfo> = font_presets.to_vec();
        sorted.sort_by(|a, b| a.bank.cmp(&b.bank).then(a.program.cmp(&b.program)));
        let picked = &sorted[fl.preset_index as usize];
        bank = picked.bank;
        program = picked.program;
    }
    p[P_BANK] = bank.clamp(0, 128) as f32;
    p[P_PROGRAM] = program.clamp(0, 127) as f32;
    // sends
    p[P_REVERB_AMOUNT] = (v[2].clamp(0, 256) as f32) / 256.0;
    p[P_CHORUS_AMOUNT] = (v[3].clamp(0, 256) as f32) / 256.0;
    p[P_REVERB_OVERRIDE] = if fl.reverb_level { 1.0 } else { 0.0 };
    p[P_CHORUS_OVERRIDE] = if fl.chorus_level { 1.0 } else { 0.0 };
    p[P_REVERB_BUILT_IN] = if fl.reverb_built_in { 1.0 } else { 0.0 };
    p[P_CHORUS_BUILT_IN] = if fl.chorus_built_in { 1.0 } else { 0.0 };
    p[P_REVERB_TRACK] = (if fl.reverb_target >= 0 { fl.reverb_target + 1 } else { -1 }).clamp(-1, 125) as f32;
    p[P_CHORUS_TRACK] = (if fl.chorus_target >= 0 { fl.chorus_target + 1 } else { -1 }).clamp(-1, 125) as f32;
    // envelope / LFO / cut-off overrides
    for k in 4..=12 {
        if let Some((param, value)) = param_from_fl(k, v[k as usize]) {
            p[param] = value;
        }
    }
    // options
    p[P_RESAMPLING] = if fl.resampling == 1 { 0.0 } else if fl.resampling == 6 { 2.0 } else if fl.resampling == 8 { 3.0 } else { 1.0 };
    p[P_PROGRAM_MODE] = fl.program_mode as f32;
    p[P_VELOCITY_TO_CUTOFF] = if fl.velocity_filter { 1.0 } else { 0.0 };
    p[P_EMU_ENVELOPE] = if fl.emu_envelope { 1.0 } else { 0.0 };
    p[P_IGNORE_LINKS] = if fl.ignore_links { 1.0 } else { 0.0 };
    p[P_POLYPHONY] = 256.0; // (FL: 512 voices, the channel's own limit on top)
    p[P_BEND_RANGE] = 2.0;
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(name: &str, bank: i32, program: i32) -> PresetInfo {
        PresetInfo { name: name.to_string(), bank, program }
    }

    /// The FL state builder of `soundfont158_fl_state_import` (version 6).
    fn fl_state(p: [i32; 13], path: &str, preset_index: i32, resampling: i32, program_mode: i32, reverb_built_in: bool) -> Vec<u8> {
        let mut s = Vec::new();
        let i32s = |s: &mut Vec<u8>, v: i32| s.extend_from_slice(&v.to_le_bytes());
        i32s(&mut s, 6);
        for v in p {
            i32s(&mut s, v);
        }
        s.push(path.len() as u8);
        s.extend_from_slice(path.as_bytes());
        i32s(&mut s, -1);
        s.push(reverb_built_in as u8);
        i32s(&mut s, 4);
        s.push(0);
        s.push(1);
        s.push(1);
        s.push(0);
        i32s(&mut s, resampling);
        i32s(&mut s, 1);
        i32s(&mut s, preset_index);
        s.push(0);
        s.push(0);
        s.push(1);
        i32s(&mut s, program_mode);
        s
    }

    // soundfont158_params_roundtrip
    #[test]
    fn params_roundtrip_like_the_cpp_test() {
        let d = default_params();
        assert_eq!(d.len(), PARAM_COUNT);
        assert_eq!(read_params(&[]), d);
        // out of range / NaN / truncated states read as valid values
        let q = read_params(&[999.0, f32::NAN, -5.0]);
        assert_eq!(q[P_BANK], 128.0);
        assert_eq!(q[P_PROGRAM], 0.0);
        assert_eq!(q[P_REVERB_AMOUNT], 0.0);
        assert_eq!(q[P_POLYPHONY], 64.0);
        for i in 0..PARAM_COUNT {
            let info = param_info(i);
            assert!((denormalise(i, normalise(i, info.def)) - info.def).abs() < 1.0e-4, "param {i}");
            assert!(!display_value(i, info.def).is_empty(), "param {i}");
        }
    }

    #[test]
    fn automatable_excludes_bank_program_and_send_tracks() {
        for i in 0..PARAM_COUNT {
            let expected = i != P_BANK && i != P_PROGRAM && i != P_REVERB_TRACK && i != P_CHORUS_TRACK;
            assert_eq!(automatable(i), expected, "param {i}");
        }
        assert!(!automatable(PARAM_COUNT));
        assert!(!automatable(usize::MAX));
    }

    // soundfont158_fl_state_import, the pure part (no FLP import, no rendering)
    #[test]
    fn fl_state_import_like_the_cpp_test() {
        let path = "x.sf2";
        let p = [1, 0, 128, 256, 127, 100, 250, -1, 50, -1, 127, -1, 127];
        let state = fl_state(p, path, 1, 6, 1, true);
        let mut fl = FlPlayerState::default();
        assert!(parse_fl_player_state(&state, &mut fl));
        assert_eq!(fl.version, 6);
        assert_eq!(fl.path, path);
        assert_eq!(fl.preset_index, 1);
        assert_eq!(fl.resampling, 6);
        assert_eq!(fl.program_mode, 1);
        assert!(fl.reverb_built_in && !fl.chorus_built_in && fl.chorus_target == 4);
        assert!(!fl.velocity_filter && !fl.emu_envelope && !fl.reverb_level);
        assert!(fl.chorus_level); // FL's loader puts both level bytes into the reverb box
        // damaged / short / other versions are rejected, never read past the end
        for n in 0..57 {
            assert!(!parse_fl_player_state(&state[..n], &mut fl), "len {n}");
        }
        let mut wrong = state.clone();
        wrong[0] = 9;
        assert!(!parse_fl_player_state(&wrong, &mut fl));
        for n in 57..state.len() {
            let _ = parse_fl_player_state(&state[..n], &mut fl); // accepted or rejected, never a panic
        }

        assert!(parse_fl_player_state(&state, &mut fl)); // the truncation sweep above overwrote it
        let presets = [preset("Low", 0, 5), preset("Kit", 128, 0), preset("High", 0, 2)];
        let q = read_params(&params_from_fl(&fl, &presets));
        assert_eq!(q[P_BANK], 0.0); // sorted index 1 of (0:2, 0:5, 128:0)
        assert_eq!(q[P_PROGRAM], 5.0);
        assert_eq!(display_value(P_ATTACK, q[P_ATTACK]), "100 ms");
        assert_eq!(display_value(P_DECAY, q[P_DECAY]), "1.00 s");
        assert_eq!(display_value(P_RELEASE, q[P_RELEASE]), "200 ms");
        assert_eq!(q[P_SUSTAIN], 0.0);
        assert_eq!(q[P_LFO_DELAY], 0.0);
        assert_eq!(q[P_LFO_SPEED], 0.0);
        assert_eq!(display_value(P_LFO_AMOUNT, q[P_LFO_AMOUNT]), "+1000 cents");
        assert!((q[P_CUTOFF] - 1.0).abs() < 1.0e-6);
        assert_eq!(display_value(P_REVERB_AMOUNT, q[P_REVERB_AMOUNT]), "100 %");
        assert_eq!(display_value(P_CHORUS_AMOUNT, q[P_CHORUS_AMOUNT]), "2000 %");
        assert_eq!(q[P_REVERB_OVERRIDE], 0.0);
        assert_eq!(q[P_CHORUS_OVERRIDE], 1.0);
        assert_eq!(q[P_REVERB_BUILT_IN], 1.0);
        assert_eq!(q[P_CHORUS_BUILT_IN], 0.0);
        assert_eq!(q[P_CHORUS_TRACK], 5.0);
        assert_eq!(q[P_RESAMPLING], 2.0);
        assert_eq!(q[P_PROGRAM_MODE], 1.0);
        assert_eq!(q[P_VELOCITY_TO_CUTOFF], 0.0);
        assert_eq!(q[P_MOD_WHEEL], 1.0);
        assert_eq!(display_value(P_MOD_WHEEL, q[P_MOD_WHEEL]), "100 %");

        // a version 2 state: P0/P1 pick the preset (129 = drum kit 0), v3+ fields stay default
        let mut v2 = fl_state([129, 0, 128, 128, 0, -1, -1, -1, -1, -1, -128, -1, -1], path, 0, 4, 0, false);
        v2[0] = 2;
        v2.truncate(4 + 52 + 1 + path.len() + 11);
        let mut fl2 = FlPlayerState::default();
        assert!(parse_fl_player_state(&v2, &mut fl2));
        assert_eq!(fl2.version, 2);
        let r = read_params(&params_from_fl(&fl2, &presets));
        assert_eq!(r[P_BANK], 128.0);
        assert_eq!(r[P_PROGRAM], 0.0);
        assert_eq!(r[P_ATTACK], 0.0);
        assert_eq!(r[P_LFO_AMOUNT], 0.0);
        assert_eq!(r[P_CUTOFF], 0.0);
        assert_eq!(r[P_RESAMPLING], 1.0);
    }

    #[test]
    fn fl_automation_half_way_on_attack_displays_297_s() {
        let (param, value) = automation_from_fl(5, 0.5).expect("P5 is automatable");
        assert_eq!(param, P_ATTACK); // FL's scale: half way on A (-1..5940) = 2969 ms
        assert_eq!(display_value(param, denormalise(param, value)), "2.97 s");
        assert_eq!(automation_from_fl(0, 0.5), None); // P0 (patch) is not automatable in FL
        assert_eq!(automation_from_fl(1, 0.5), None);
        assert_eq!(automation_from_fl(5, f32::NAN), None);
        assert_eq!(automation_from_fl(99, 0.5), None);
        assert_eq!(fl_param_range(5), (-1, 5940));
        assert_eq!(fl_param_range(99), (0, 0));
    }

    // soundfont158_velocity_layers_and_presets: the FL law's ratio at velocities 0.6 and 1.0
    #[test]
    fn velocity_gains_match_the_cpp_laws() {
        let expect = 0.6f32.powf(0.75);
        assert!((fl_velocity_gain(0.6) / fl_velocity_gain(1.0) - expect).abs() < 1.0e-6);
        assert_eq!(fl_velocity_gain(0.0), 0.0);
        assert_eq!(fl_velocity_gain(1.5), fl_velocity_gain(1.0));
        assert_eq!(fl_velocity_gain(-1.0), 0.0);
        let at100 = (99.0f32 / 127.0) * (99.0 / 127.0);
        assert!((fl_velocity_gain(0.78125) - at100).abs() < 1.0e-6);

        assert_eq!(velocity_gain01(1.0, 0.5), 0.5); // linear
        assert!((velocity_gain01(2.0, 0.25) - 0.5).abs() < 1.0e-7); // soft
        assert_eq!(velocity_gain01(3.0, 0.5), 0.125); // hard
        assert_eq!(velocity_gain01(4.0, 0.0), 1.0); // fixed
        assert_eq!(velocity_gain01(0.0, 0.5), 0.25); // SF2 default
        assert_eq!(velocity_gain01(99.0, 0.5), 0.25); // any other value: SF2 default
        assert_eq!(velocity_gain01(0.0, 2.0), 1.0); // clamped
        assert_eq!(velocity_gain(0.0, 127), 1.0);
        assert_eq!(velocity_gain(4.0, 0), 1.0);
        assert_eq!(velocity_gain(1.0, 0), 0.0);
    }

    // displayValue: every switch branch, with the C++ printf formats ("%.0f %%", "%+.0f st" minus
    // the sign for bend range, "%g" in the default arm recovered by Rust's Display)
    #[test]
    fn display_value_covers_every_branch() {
        assert_eq!(display_value(P_ATTACK, 0.0), "Preset");
        assert_eq!(display_value(P_DECAY, -1.0), "Preset");
        assert_eq!(display_value(P_RELEASE, 0.0), "Preset");
        assert_eq!(display_value(P_LFO_DELAY, 0.0), "Preset");
        assert_eq!(display_value(P_ATTACK, 1.0), "20.00 s");
        assert_eq!(display_value(P_SUSTAIN, 0.0), "Preset");
        assert_eq!(display_value(P_SUSTAIN, 0.5), "50 %");
        assert_eq!(display_value(P_LFO_AMOUNT, 0.0), "Preset");
        assert_eq!(display_value(P_LFO_AMOUNT, 0.25), "-250 cents");
        assert_eq!(display_value(P_LFO_AMOUNT, 0.5), "+0 cents");
        assert_eq!(display_value(P_LFO_SPEED, 1.0), "20.00 Hz");
        assert_eq!(display_value(P_LFO_SPEED, 0.5), "1.41 Hz");
        assert_eq!(display_value(P_CUTOFF, 0.0), "Preset");
        assert_eq!(display_value(P_CUTOFF, 0.5), "622 Hz");
        assert_eq!(display_value(P_CUTOFF, 1.0), "19913 Hz");
        assert_eq!(display_value(P_CUTOFF_MOD, 0.25), "25 %");
        assert_eq!(display_value(P_CUTOFF_MOD, 0.0), "Preset");
        assert_eq!(display_value(P_RESONANCE, 0.25), "25 %");
        assert_eq!(display_value(P_RESONANCE, 0.0), "Preset");
        assert_eq!(display_value(P_REVERB_AMOUNT, 0.0), "0 %");
        assert_eq!(display_value(P_MOD_WHEEL, 0.37), "37 %");
        assert_eq!(display_value(P_BEND_RANGE, 2.0), "2 st");
        assert_eq!(display_value(P_BEND_RANGE, 0.0), "0 st");
        assert_eq!(display_value(P_BEND_RANGE, -3.0), "-3 st");
        assert_eq!(display_value(P_TRANSPOSE, 5.0), "+5 st");
        assert_eq!(display_value(P_TRANSPOSE, -12.0), "-12 st");
        assert_eq!(display_value(P_RESAMPLING, 0.0), "Crunchy (linear)");
        assert_eq!(display_value(P_RESAMPLING, 1.0), "Standard");
        assert_eq!(display_value(P_RESAMPLING, 2.9), "HQ"); // (int) truncation, then clamp
        assert_eq!(display_value(P_RESAMPLING, 99.0), "Extreme HQ");
        assert_eq!(display_value(P_RESAMPLING, -1.0), "Crunchy (linear)");
        assert_eq!(display_value(P_PROGRAM_MODE, 1.0), "Instrument");
        assert_eq!(display_value(P_PROGRAM_MODE, 99.0), "Drums");
        assert_eq!(display_value(P_VELOCITY_CURVE, 2.0), "Soft");
        assert_eq!(display_value(P_VELOCITY_CURVE, -0.5), "SoundFont"); // (int) -0.5 == 0
        assert_eq!(display_value(P_VELOCITY_CURVE, 99.0), "Fixed");
        assert_eq!(display_value(P_POLYPHONY, 64.0), "64 voices");
        assert_eq!(display_value(P_POLYPHONY, 1.0), "1 voices"); // %.0f, no singular form
        assert_eq!(display_value(P_VOLUME, 0.0), "+0.0 dB");
        assert_eq!(display_value(P_VOLUME, -6.5), "-6.5 dB");
        assert_eq!(display_value(P_VOLUME, 12.3), "+12.3 dB");
        assert_eq!(display_value(P_REVERB_TRACK, -0.5), "None");
        assert_eq!(display_value(P_REVERB_TRACK, 0.5), "Master");
        assert_eq!(display_value(P_REVERB_TRACK, 3.0), "Insert 3");
        assert_eq!(display_value(P_CHORUS_TRACK, 0.0), "Master");
        // default arm: integer params with max <= 1 are switches, the rest print the value
        assert_eq!(display_value(P_VELOCITY_TO_CUTOFF, 1.0), "On");
        assert_eq!(display_value(P_VELOCITY_TO_CUTOFF, 0.49), "Off");
        assert_eq!(display_value(P_VELOCITY_TO_CUTOFF, 0.5), "On");
        assert_eq!(display_value(P_EMU_ENVELOPE, 0.0), "Off");
        assert_eq!(display_value(P_BANK, 5.0), "5");
        assert_eq!(display_value(P_PROGRAM, 127.0), "127");
        assert_eq!(display_value(usize::MAX, 0.25), "0.25"); // paramInfo clamps the index
    }

    #[test]
    fn normalise_denormalise_and_read_params_edges() {
        assert_eq!(normalise(P_BANK, 999.0), 1.0);
        assert_eq!(normalise(P_BANK, -5.0), 0.0);
        assert_eq!(normalise(P_VOLUME, 999.0), 1.0);
        assert_eq!(denormalise(P_VOLUME, 2.0), 12.0);
        assert_eq!(denormalise(P_VOLUME, -1.0), -48.0);
        assert_eq!(denormalise(P_BANK, f32::NAN), 0.0);
        assert_eq!(denormalise(P_POLYPHONY, 0.5), 129.0); // integer params round (half away)
        assert_eq!(param_info(usize::MAX).id, "modWheel"); // clamped like the C++
        // readParams rounds integer params after clamping, leaves the rest alone
        let q = read_params(&[12.6, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 64.4]);
        assert_eq!(q[P_BANK], 13.0);
        assert_eq!(q[P_POLYPHONY], 64.0);
        let q = read_params(&[128.4]);
        assert_eq!(q[P_BANK], 128.0);
        let mut v = default_params();
        v[P_VOLUME] = -6.54;
        assert_eq!(read_params(&v)[P_VOLUME], -6.54);
    }

    #[test]
    fn extreme_fl_values_never_panic() {
        // regression: raw * 1000 overflowed i32 in the LFO-amount mapping
        assert_eq!(param_from_fl(10, i32::MAX).map(|(_, v)| v), Some(1.0));
        assert_eq!(param_from_fl(10, i32::MIN).map(|(_, v)| v), Some(0.0));
        for raw in [i32::MIN, -128, -1, 0, 127, i32::MAX] {
            for k in -1..=13 {
                let _ = param_from_fl(k, raw);
                let _ = automation_from_fl(k, raw as f32);
            }
        }
        let mut fl = FlPlayerState::default();
        fl.p = [i32::MAX; 13];
        let _ = params_from_fl(&fl, &[]);
        fl.p = [i32::MIN; 13];
        let _ = params_from_fl(&fl, &[]);
        let q = read_params(&[f32::NAN; PARAM_COUNT]);
        assert_eq!(q, default_params());
        let q = read_params(&[f32::INFINITY, f32::NEG_INFINITY, f32::NAN]);
        assert_eq!(q, default_params());
    }
}
