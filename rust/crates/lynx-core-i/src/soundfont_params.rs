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
                let t = (1000.min((raw * 1000 / 127).abs()) as f64 / 1000.0).sqrt() as f32;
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
