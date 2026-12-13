//! Port of `core/ModelParams.{h,cpp}` and `core/ModelParamsSynths.{h,cpp}`: the automatable parameters of the
//! FL engines that keep their settings in the channel (`pluginState` / `modelParams`), as `EngineParam` tables
//! with their raw get/set laws. The engines whose tables live in their own engine files (DrumControls, Kepler,
//! the physical models, ...) keep them there; `tableOf` here covers Toxic, PoiZone and the synth group.

use super::channel::{ChannelDef, InstrumentKind};
use super::engineparams::{find_engine_param, EngineParam};

/// One engine's parameter table and its state accessors.
pub struct Table {
    pub params: Vec<EngineParam>,
    pub get: fn(&ChannelDef, &EngineParam) -> Option<f32>,
    pub set: fn(&mut ChannelDef, &EngineParam, f32) -> bool,
}

fn ep(index: i32, name: &str, low: f32, high: f32, stepped: bool) -> EngineParam {
    EngineParam { index, name: name.to_string(), low, high, stepped, ..Default::default() }
}

struct Builder {
    t: Vec<EngineParam>,
}

impl Builder {
    fn new() -> Self {
        Self { t: Vec::new() }
    }
    fn knob(&mut self, index: i32, name: &str, low: f32, high: f32) {
        self.t.push(ep(index, name, low, high, true));
    }
    fn sw(&mut self, index: i32, name: &str) {
        self.t.push(ep(index, name, 0.0, 1.0, true));
    }
    fn unit(&mut self, index: i32, name: &str) {
        self.t.push(ep(index, name, 0.0, 1.0, false));
    }
    fn sorted(mut self) -> Vec<EngineParam> {
        self.t.sort_by_key(|p| p.index);
        self.t
    }
}

fn state_float(state: &[u8], at: i32, p: &EngineParam) -> Option<f32> {
    if at < 0 || at as usize + 4 > state.len() {
        return None;
    }
    let v = f32::from_le_bytes(state[at as usize..at as usize + 4].try_into().unwrap());
    Some(if v.is_finite() { v } else { p.low })
}

fn set_state_float(state: &mut [u8], at: i32, raw: f32) -> bool {
    if at < 0 || at as usize + 4 > state.len() {
        return false;
    }
    state[at as usize..at as usize + 4].copy_from_slice(&raw.to_le_bytes());
    true
}

fn le32(state: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(state[at..at + 4].try_into().unwrap())
}

// --- Toxic -----------------------------------------------------------------------------------------------------------------

const TOXIC_PARAMS_AT: usize = 8 + 4 + 0x40 + 8192;
const TOXIC_PARAM_COUNT: i32 = 340;

fn toxic_offset(state: &[u8], index: i32) -> i32 {
    if index < 0 || index >= TOXIC_PARAM_COUNT || state.len() < TOXIC_PARAMS_AT + 4 * TOXIC_PARAM_COUNT as usize || &state[0..4] != b"SSLF" {
        return -1;
    }
    (TOXIC_PARAMS_AT + 4 * index as usize) as i32
}

fn toxic_get(c: &ChannelDef, p: &EngineParam) -> Option<f32> {
    state_float(c.plugin_state.as_slice(), toxic_offset(c.plugin_state.as_slice(), p.index), p)
}

fn toxic_set(c: &mut ChannelDef, p: &EngineParam, raw: f32) -> bool {
    let at = toxic_offset(c.plugin_state.as_slice(), p.index);
    set_state_float(c.plugin_state.edit(), at, raw)
}

fn toxic_step_text(unit: i32) -> String {
    if unit <= -26 {
        "---".to_string()
    } else if unit == -25 {
        "SUS".to_string()
    } else {
        unit.to_string()
    }
}

pub fn toxic_params() -> Vec<EngineParam> {
    let mut t: Vec<EngineParam> = Vec::new();
    fn add(t: &mut Vec<EngineParam>, index: i32, name: String, low: f32, high: f32, stepped: bool) {
        t.push(ep(index, &name, low, high, stepped));
    }
    let head = [
        "Gain", "Distortion", "Transpose", "Attack", "Decay", "Sustain", "Release", "Velocity curve", "Unison detune",
        "Unison pan", "Glide time", "Filter env to pitch", "LFO 2 to pitch", "LFO 1 speed", "LFO 2 speed", "Cutoff",
        "Resonance", "Key tracking", "Velocity tracking", "Filter attack", "Filter decay", "Filter sustain",
        "Filter release", "Filter env amount", "Filter LFO 1 amount",
    ];
    for (i, name) in head.iter().enumerate() {
        add(&mut t,i as i32, name.to_string(), 0.0, 1.0, false);
    }
    let fields = [
        "on", "coarse", "fine", "freq shift", "free run", "phase", "velocity", "init", "attack", "decay", "sustain",
        "release", "pan", "mix",
    ];
    for (f, field) in fields.iter().enumerate() {
        for o in 0..6 {
            add(&mut t,25 + 6 * f as i32 + o, format!("Osc {} {}", o + 1, field), 0.0, 1.0, f == 0 || f == 4);
        }
    }
    for j in 0..6 {
        for i in 0..6 {
            add(&mut t,109 + 6 * j + i, format!("FM {} to {}", i + 1, j + 1), 0.0, 1.0, false);
        }
    }
    for l in 0..2 {
        for o in 0..6 {
            add(&mut t,145 + 6 * l + o, format!("LFO {} to osc {}", l + 1, o + 1), 0.0, 1.0, false);
        }
    }
    add(&mut t,227, "EQ on".to_string(), 0.0, 1.0, true);
    for (b, band) in ["62", "125", "250", "500", "1k", "2k", "4k", "8k"].iter().enumerate() {
        add(&mut t,228 + b as i32, format!("EQ {band}"), 0.0, 1.0, false);
    }
    add(&mut t,236, "FX 1 on".to_string(), 0.0, 1.0, true);
    add(&mut t,237, "FX 2 on".to_string(), 0.0, 1.0, true);
    let slot = [
        "flanger delay", "flanger feedback", "flanger depth", "flanger rate", "flanger mix", "flanger invert feedback",
        "flanger invert mix", "chorus depth", "chorus rate", "chorus mix", "reverb mix", "reverb decay",
        "reverb damping", "reverb high cut", "delay time", "delay feedback", "delay rate", "delay depth",
        "delay blur", "delay mix", "lo-fi bits", "lo-fi rate", "lo-fi filter", "phaser frequency", "phaser rate",
        "phaser depth", "phaser feedback", "phaser mix",
    ];
    for (f, field) in slot.iter().enumerate() {
        for s in 0..2 {
            add(&mut t,238 + 2 * f as i32 + s, format!("FX {} {}", s + 1, field), 0.0, 1.0, f == 5 || f == 6);
        }
    }
    for (index, name, high) in [
        (295, "Bend range", 1.0),
        (296, "LFO 1 sync", 9.0),
        (297, "LFO 1 free", 1.0),
        (298, "LFO 2 sync", 9.0),
        (299, "LFO 2 free", 1.0),
        (300, "Filter mode", 3.0),
        (301, "Polyphony", 32.0),
        (302, "Unison voices", 7.0),
        (303, "Glide mode", 3.0),
        (304, "FX 1 delay sync", 9.0),
        (305, "FX 2 delay sync", 9.0),
    ] {
        add(&mut t,index, name.to_string(), 0.0, high, true);
    }
    for o in 0..6 {
        add(&mut t,306 + o, format!("Osc {} wave", o + 1), 0.0, 32.0, true);
    }
    add(&mut t,312, "LFO 1 wave".to_string(), 0.0, 32.0, true);
    add(&mut t,313, "LFO 2 wave".to_string(), 0.0, 32.0, true);
    add(&mut t,314, "FX 1 type".to_string(), 0.0, 5.0, true);
    add(&mut t,315, "FX 2 type".to_string(), 0.0, 5.0, true);
    for (index, name) in [(157, "Seq play"), (158, "Seq swing"), (159, "Seq ping-pong"), (160, "Seq random"), (161, "Seq dual")] {
        add(&mut t,index, name.to_string(), 0.0, 1.0, true);
    }
    add(&mut t,162, "Seq steps".to_string(), 0.0, 1.0, false);
    t.last_mut().unwrap().unit_low = 1;
    t.last_mut().unwrap().unit_high = 64;
    for i in 0..64 {
        add(&mut t,163 + i, format!("Seq step {}", i + 1), 0.0, 1.0, false);
        let p = t.last_mut().unwrap();
        p.unit_low = -26;
        p.unit_high = 24;
        p.unit_text = Some(toxic_step_text);
    }
    for k in 0..8 {
        let n = format!("Mod {}", k + 1);
        add(&mut t,316 + k, format!("{n} source"), 0.0, 134.0, true);
        add(&mut t,324 + k, format!("{n} destination"), 0.0, 294.0, true);
        add(&mut t,332 + k, format!("{n} amount"), 0.0, 1.0, false);
        let p = t.last_mut().unwrap();
        p.unit_low = -100;
        p.unit_high = 100;
    }
    t.sort_by_key(|p| p.index);
    t
}

// --- PoiZone ---------------------------------------------------------------------------------------------------------------

const POIZONE_PARAM_COUNT: i32 = 156;
pub const POIZONE_MOD_WHEEL_PARAM: i32 = 157;
pub const POIZONE_BEND_WHEEL_PARAM: i32 = 158;

fn poizone_header(state: &[u8]) -> Option<usize> {
    if state.len() < 16 || &state[0..4] != b"SSLF" {
        return None;
    }
    let tag = le32(state, 8);
    if ![0x5665_7234, 0x5665_7233, 0x5634_4445, 0x5633_4445].contains(&tag) {
        return None;
    }
    Some(((state.len() - 12) / 4).min(POIZONE_PARAM_COUNT as usize))
}

fn poizone_offset(state: &[u8], index: i32) -> i32 {
    match poizone_header(state) {
        Some(n) if index >= 0 && (index as usize) < n => (12 + 4 * index) as i32,
        _ => -1,
    }
}

/// PoiZone's editor wheels, kept in modelParams[0..2] (FL's state has no room for them).
pub fn poizone_wheels_of(channel: &ChannelDef) -> (f32, f32) {
    let at = |i: usize, none: f32| {
        if i < channel.model_params.len() && channel.model_params[i].is_finite() {
            channel.model_params[i].clamp(0.0, 1.0)
        } else {
            none
        }
    };
    (at(0, 0.0), at(1, 0.5))
}

fn poizone_set_wheel(channel: &mut ChannelDef, index: i32, raw: f32) -> bool {
    if index != POIZONE_MOD_WHEEL_PARAM && index != POIZONE_BEND_WHEEL_PARAM {
        return false;
    }
    let (mw, pb) = poizone_wheels_of(channel);
    channel.model_params = vec![mw, pb];
    let slot = if index == POIZONE_MOD_WHEEL_PARAM { 0 } else { 1 };
    channel.model_params[slot] = if raw.is_finite() {
        raw.clamp(0.0, 1.0)
    } else if slot == 0 {
        0.0
    } else {
        0.5
    };
    true
}

fn poizone_get(c: &ChannelDef, p: &EngineParam) -> Option<f32> {
    if p.index == POIZONE_MOD_WHEEL_PARAM || p.index == POIZONE_BEND_WHEEL_PARAM {
        let (mw, pb) = poizone_wheels_of(c);
        return Some(if p.index == POIZONE_MOD_WHEEL_PARAM { mw } else { pb });
    }
    state_float(c.plugin_state.as_slice(), poizone_offset(c.plugin_state.as_slice(), p.index), p)
}

fn poizone_set(c: &mut ChannelDef, p: &EngineParam, raw: f32) -> bool {
    if poizone_set_wheel(c, p.index, raw) {
        return true;
    }
    let at = poizone_offset(c.plugin_state.as_slice(), p.index);
    set_state_float(c.plugin_state.edit(), at, raw)
}

pub fn poizone_params() -> Vec<EngineParam> {
    let mut b = Builder::new();
    b.sw(0, "Osc A shape");
    b.unit(1, "Osc A pulse width");
    b.sw(2, "Sync");
    b.sw(3, "Ring mod");
    b.sw(4, "Osc B shape");
    for (i, name) in [
        (5, "Osc B pulse width"),
        (6, "Osc B semitones"),
        (7, "Osc B detune"),
        (8, "Osc balance"),
        (9, "Noise"),
        (10, "Mod env amount"),
        (11, "Mod env attack"),
        (12, "Mod env decay"),
        (13, "Mod env sustain"),
        (14, "Mod env release"),
        (15, "Gain"),
        (16, "Fine"),
        (17, "Transpose"),
        (18, "Cutoff"),
        (19, "Resonance"),
        (20, "Key tracking"),
        (21, "Velocity tracking"),
        (22, "Amp attack"),
        (23, "Amp decay"),
        (24, "Amp sustain"),
        (25, "Amp release"),
        (26, "LFO amount"),
    ] {
        b.unit(i, name);
    }
    b.sw(27, "LFO retrigger");
    for (i, name) in [(28, "LFO rate"), (29, "Unison detune"), (30, "Unison pan")] {
        b.unit(i, name);
    }
    b.sw(31, "Delay on");
    for (i, name) in [
        (32, "Delay time L"),
        (33, "Delay time R"),
        (34, "Delay feedback"),
        (35, "Delay modulation"),
        (36, "Delay low cut"),
        (37, "Delay high cut"),
        (38, "Delay wet"),
    ] {
        b.unit(i, name);
    }
    b.sw(39, "Chorus on");
    for (i, name) in [
        (40, "Chorus rate"),
        (41, "Chorus depth"),
        (42, "Chorus wet"),
        (43, "Mod wheel amount"),
    ] {
        b.unit(i, name);
    }
    b.sw(44, "Mono");
    b.sw(45, "Octaver");
    for (i, name) in [(46, "Glide time"), (47, "Gate mix"), (48, "Gate smooth")] {
        b.unit(i, name);
    }
    for i in 0..16 {
        b.unit(49 + i, &format!("Gate step {}", i + 1));
    }
    for (i, name) in [
        (65, "Mod env destination"),
        (66, "Filter mode"),
        (67, "LFO destination"),
        (68, "LFO shape"),
        (69, "Arpeggiator mode"),
        (70, "Arpeggiator range"),
        (71, "Mod wheel destination"),
    ] {
        b.unit(i, name);
    }
    b.sw(72, "Glide held");
    b.sw(73, "Glide static");
    b.knob(75, "Unison voices", 0.0, 6.0);
    b.knob(76, "Polyphony", 0.0, 63.0);
    b.knob(77, "Arpeggiator speed", 0.0, 6.0);
    b.knob(78, "Bend range", 0.0, 23.0);
    b.knob(79, "Gate speed", 0.0, 6.0);
    b.knob(80, "LFO sync", 0.0, 10.0);
    b.unit(POIZONE_MOD_WHEEL_PARAM, "Mod wheel");
    b.unit(POIZONE_BEND_WHEEL_PARAM, "Pitch bend");
    b.sorted()
}

// --- Harmless --------------------------------------------------------------------------------------------------------------

pub const HARMLESS_PARAM_COUNT: usize = 1156; // 108 + 1048
const HARMLESS_COMBO_INDEX: i32 = 100;
const HARMLESS_CUSTOM_FLAG_INDEX: i32 = 107;

pub fn harmless_default_model_params() -> Vec<f32> {
    let mut p = vec![0.0f32; HARMLESS_PARAM_COUNT];
    for i in 11..23 {
        p[i] = 1000.0;
    }
    p[27] = 1000.0;
    p[28] = 250.0;
    p[31] = 1000.0;
    p[36] = 1000.0;
    p[37] = 1.0;
    p[47] = 1.0;
    p[49] = 500.0;
    p[51] = -300.0;
    p[54] = 8192.0;
    p[56] = 500.0;
    p[65] = 1.0;
    p[66] = 128.0;
    p[67] = 128.0;
    p[68] = 64.0;
    p[89] = 3000.0;
    p
}

fn harmless_get(c: &ChannelDef, p: &EngineParam) -> Option<f32> {
    if p.index < 0 || p.index >= HARMLESS_CUSTOM_FLAG_INDEX {
        return None;
    }
    if c.model_params.is_empty() {
        return Some(harmless_default_model_params()[p.index as usize]);
    }
    if c.model_params.len() < HARMLESS_PARAM_COUNT {
        return None;
    }
    let v = c.model_params[p.index as usize];
    Some(if v.is_finite() { v } else { p.low })
}

fn harmless_set(c: &mut ChannelDef, p: &EngineParam, raw: f32) -> bool {
    if p.index < 0 || p.index >= HARMLESS_CUSTOM_FLAG_INDEX {
        return false;
    }
    if c.model_params.is_empty() {
        c.model_params = harmless_default_model_params();
    }
    if c.model_params.len() < HARMLESS_PARAM_COUNT {
        return false;
    }
    c.model_params[p.index as usize] = raw.round();
    true
}

pub fn harmless_params() -> Vec<EngineParam> {
    let mut b = Builder::new();
    b.knob(0, "Phase randomness", -1000.0, 1000.0);
    b.knob(1, "Low harmonics protection", 0.0, 1024.0);
    b.knob(2, "Sub harmonic 1", 0.0, 2048.0);
    b.knob(3, "Sub harmonic 3", 0.0, 2048.0);
    b.knob(4, "Sub harmonic 4", 0.0, 2048.0);
    for i in 0..6 {
        b.knob(5 + i, &format!("Timbre EQ band {}", i + 1), -1024.0, 1024.0);
    }
    for i in 0..12 {
        b.knob(11 + i, &format!("Harmonic mask {}", i + 1), 0.0, 1000.0);
    }
    b.knob(23, "Harmonic mask mix", 0.0, 1000.0);
    b.knob(24, "Mask mix LFO amount", -1000.0, 1000.0);
    b.knob(25, "Stereo tremolo depth", 0.0, 1000.0);
    b.knob(26, "Volume attack", 0.0, 1000.0);
    b.knob(27, "Volume decay", 0.0, 1000.0);
    b.knob(28, "Volume release", 0.0, 1000.0);
    b.sw(29, "Velocity to attack");
    b.sw(30, "Release velocity to release");
    b.knob(31, "Pluck decay", 0.0, 1000.0);
    b.sw(32, "Velocity to pluck decay");
    b.sw(33, "Alternate pluck mode");
    b.sw(34, "Pluck uses harmonic mask");
    b.sw(35, "Pluck only on release");
    b.knob(36, "Master volume", 0.0, 2000.0);
    b.sw(37, "Velocity to volume");
    b.knob(38, "Master pitch", -2400.0, 2400.0);
    b.knob(39, "Detuning", -2400.0, 2400.0);
    b.knob(40, "Grittiness", -1000.0, 1000.0);
    b.knob(41, "Vibrato depth", 0.0, 1000.0);
    b.knob(42, "Pitch LFO amount", -1000.0, 1000.0);
    b.sw(43, "Portamento");
    b.sw(44, "Monophonic");
    b.knob(45, "Portamento time", -1000.0, 1000.0);
    b.sw(46, "Velocity to portamento time");
    b.sw(47, "Adaptive filter envelope");
    b.knob(48, "Filter env attack", 0.0, 1000.0);
    b.knob(49, "Filter env decay", 0.0, 1000.0);
    b.knob(50, "Filter env attack slope", -1000.0, 1000.0);
    b.knob(51, "Filter env decay slope", -1000.0, 1000.0);
    b.knob(52, "Filter env amount", -1000.0, 1000.0);
    b.sw(53, "Velocity to filter env amount");
    b.knob(54, "Filter frequency", 0.0, 8192.0);
    b.sw(55, "Filter scale");
    b.knob(56, "Filter width", 0.0, 1000.0);
    b.knob(57, "Key to filter frequency", -2000.0, 2000.0);
    b.knob(58, "Filter LFO amount", -1000.0, 1000.0);
    b.knob(59, "Resonance amount", 0.0, 1000.0);
    b.sw(60, "Resonance scale");
    b.knob(61, "Resonance offset", -2400.0, 2400.0);
    b.knob(62, "Resonance self-oscillation", 0.0, 2048.0);
    b.sw(63, "Adaptive resonance width");
    b.sw(64, "Track filter frequency motion");
    b.knob(65, "Unison order", 1.0, 9.0);
    b.knob(66, "Unison panning", 0.0, 128.0);
    b.knob(67, "Unison pitch thickness", 0.0, 256.0);
    b.knob(68, "Unison phase", 0.0, 128.0);
    b.knob(69, "Unison variation", 0.0, 128.0);
    b.knob(70, "Unison type", 0.0, 2.0);
    b.knob(71, "Phaser mix", 0.0, 1000.0);
    b.sw(72, "Phaser scale");
    b.knob(73, "Phaser width", 0.0, 10000.0);
    b.knob(74, "Phaser width LFO amount", -1000.0, 1000.0);
    b.knob(75, "Phaser offset", 0.0, 999.0);
    b.knob(76, "Phaser offset LFO amount", -1000.0, 1000.0);
    b.knob(77, "Phaser motion speed", -8000.0, 8000.0);
    b.knob(78, "Key to phaser offset", -2000.0, 2000.0);
    b.knob(79, "Harmonizer mix", 0.0, 1000.0);
    b.knob(80, "Harmonizer width", 0.0, 1000.0);
    b.knob(81, "Harmonizer width LFO amount", -1000.0, 1000.0);
    b.sw(82, "Velocity to harmonizer width");
    b.knob(83, "Harmonizer strength", 0.0, 1024.0);
    b.knob(84, "Harmonizer type", 0.0, 4.0);
    b.knob(85, "Harmonizer position", 0.0, 3.0);
    b.knob(86, "LFO shape", 0.0, 13.0);
    b.sw(87, "Global LFO");
    b.knob(88, "LFO attack", 0.0, 1000.0);
    b.knob(89, "LFO speed", -8000.0, 8000.0);
    b.knob(90, "Chorus type", 0.0, 9.0);
    b.knob(91, "Chorus mix", 0.0, 1000.0);
    b.knob(92, "Delay type", 0.0, 3.0);
    b.knob(93, "Delay input level", 0.0, 1000.0);
    b.knob(94, "Delay feedback", 0.0, 900.0);
    b.knob(95, "Delay time", 0.0, 384.0);
    b.knob(96, "Reverb type", 0.0, 6.0);
    b.knob(97, "Reverb wet level", 0.0, 1000.0);
    b.knob(98, "Compression level", 0.0, 1000.0);
    b.sw(99, "Velocity to unison pitch thickness");
    b.knob(HARMLESS_COMBO_INDEX, "Filter type", 0.0, 16.0);
    b.knob(HARMLESS_COMBO_INDEX + 1, "Resonance type", 0.0, 8.0);
    b.knob(HARMLESS_COMBO_INDEX + 2, "Phaser type", 0.0, 9.0);
    b.knob(HARMLESS_COMBO_INDEX + 3, "Compression type", 0.0, 4.0);
    b.knob(HARMLESS_COMBO_INDEX + 4, "Timbre color", 0.0, 11.0);
    b.sw(HARMLESS_COMBO_INDEX + 5, "Threaded");
    b.sw(HARMLESS_COMBO_INDEX + 6, "High quality");
    b.sorted()
}

// --- DX10 ------------------------------------------------------------------------------------------------------------------

const DX10_PARAM_COUNT: i32 = 22;

fn dx10_parseable(state: &[u8]) -> bool {
    if state.len() < 4 + 4 * DX10_PARAM_COUNT as usize {
        return false;
    }
    let version = le32(state, 0);
    version != 0x7fff_ffff && (version as i32) < 3
}

fn dx10_param(state: &[u8], index: i32) -> Option<i32> {
    if !dx10_parseable(state) || index < 0 || index >= DX10_PARAM_COUNT {
        return None;
    }
    Some(le32(state, 4 + 4 * index as usize) as i32)
}

fn dx10_set_param(state: &mut [u8], index: i32, value: i32) -> bool {
    if !dx10_parseable(state) || index < 0 || index >= DX10_PARAM_COUNT {
        return false;
    }
    let value = if index == 21 { value.clamp(-3, 3) } else { value.clamp(0, 65536) };
    state[4 + 4 * index as usize..8 + 4 * index as usize].copy_from_slice(&(value as u32).to_le_bytes());
    true
}

fn dx10_get(c: &ChannelDef, p: &EngineParam) -> Option<f32> {
    dx10_param(c.plugin_state.as_slice(), p.index).map(|v| v as f32)
}

fn dx10_set(c: &mut ChannelDef, p: &EngineParam, raw: f32) -> bool {
    let state = c.plugin_state.edit();
    dx10_set_param(state, p.index, raw.round() as i32)
}

pub fn dx10_params() -> Vec<EngineParam> {
    let names = [
        "Attack", "Decay", "Release", "Mod 1 coarse", "Mod 1 fine", "Mod 1 init", "Mod 1 time", "Mod 1 sustain",
        "Mod 1 release", "Mod 1 velocity", "Vibrato", "Waveform", "Mod thru", "LFO rate", "Mod 2 coarse", "Mod 2 fine",
        "Mod 2 init", "Mod 2 time", "Mod 2 sustain", "Mod 2 release", "Mod 2 velocity", "Coarse",
    ];
    let mut b = Builder::new();
    for i in 0..21 {
        b.knob(i, names[i as usize], 0.0, 65536.0);
    }
    b.knob(21, names[21], -3.0, 3.0);
    b.sorted()
}

// --- SimSynth --------------------------------------------------------------------------------------------------------------

const SIM_NUM_P: usize = 45;
const SIM_NUM_S: usize = 19;
const SIM_STATE_BYTES: usize = 564;
const SIM_S_AT: usize = 0x168 + 19 * 4;

struct HostParam {
    kind: i32,
    index: usize,
    scale: f64,
}

const SIM_HOST_PARAMS: [HostParam; 57] = [
    HostParam { kind: 1, index: 3, scale: 65535.0 },
    HostParam { kind: 1, index: 4, scale: 65535.0 },
    HostParam { kind: 1, index: 5, scale: 65535.0 },
    HostParam { kind: 1, index: 10, scale: 65535.0 },
    HostParam { kind: 1, index: 11, scale: 65535.0 },
    HostParam { kind: 1, index: 12, scale: 65535.0 },
    HostParam { kind: 1, index: 17, scale: 65535.0 },
    HostParam { kind: 1, index: 18, scale: 65535.0 },
    HostParam { kind: 1, index: 19, scale: 65535.0 },
    HostParam { kind: 1, index: 21, scale: 65535.0 },
    HostParam { kind: 1, index: 22, scale: 65535.0 },
    HostParam { kind: 1, index: 26, scale: 65535.0 },
    HostParam { kind: 1, index: 27, scale: 65535.0 },
    HostParam { kind: 1, index: 28, scale: 65535.0 },
    HostParam { kind: 1, index: 29, scale: 65535.0 },
    HostParam { kind: 1, index: 32, scale: 65535.0 },
    HostParam { kind: 1, index: 33, scale: 65535.0 },
    HostParam { kind: 1, index: 35, scale: 65535.0 },
    HostParam { kind: 1, index: 36, scale: 65535.0 },
    HostParam { kind: 1, index: 37, scale: 65535.0 },
    HostParam { kind: 1, index: 38, scale: 65535.0 },
    HostParam { kind: 1, index: 39, scale: 65535.0 },
    HostParam { kind: 1, index: 41, scale: 65535.0 },
    HostParam { kind: 1, index: 42, scale: 65535.0 },
    HostParam { kind: 1, index: 43, scale: 65535.0 },
    HostParam { kind: 1, index: 0, scale: 65535.0 },
    HostParam { kind: 1, index: 1, scale: 20160.0 },
    HostParam { kind: 1, index: 2, scale: 65535.0 },
    HostParam { kind: 1, index: 7, scale: 65535.0 },
    HostParam { kind: 1, index: 8, scale: 20160.0 },
    HostParam { kind: 1, index: 9, scale: 65535.0 },
    HostParam { kind: 1, index: 14, scale: 65535.0 },
    HostParam { kind: 1, index: 15, scale: 20160.0 },
    HostParam { kind: 1, index: 16, scale: 65535.0 },
    HostParam { kind: 1, index: 30, scale: 65535.0 },
    HostParam { kind: 0, index: 18, scale: 0.0 },
    HostParam { kind: 0, index: 13, scale: 0.0 },
    HostParam { kind: 0, index: 16, scale: 0.0 },
    HostParam { kind: 0, index: 12, scale: 0.0 },
    HostParam { kind: 0, index: 14, scale: 0.0 },
    HostParam { kind: 0, index: 0, scale: 0.0 },
    HostParam { kind: 0, index: 4, scale: 0.0 },
    HostParam { kind: 0, index: 8, scale: 0.0 },
    HostParam { kind: 0, index: 17, scale: 0.0 },
    HostParam { kind: 0, index: 1, scale: 0.0 },
    HostParam { kind: 0, index: 2, scale: 0.0 },
    HostParam { kind: 0, index: 3, scale: 0.0 },
    HostParam { kind: 0, index: 5, scale: 0.0 },
    HostParam { kind: 0, index: 6, scale: 0.0 },
    HostParam { kind: 0, index: 7, scale: 0.0 },
    HostParam { kind: 0, index: 9, scale: 0.0 },
    HostParam { kind: 0, index: 10, scale: 0.0 },
    HostParam { kind: 0, index: 11, scale: 0.0 },
    HostParam { kind: 2, index: 6, scale: 65535.0 },
    HostParam { kind: 2, index: 13, scale: 65535.0 },
    HostParam { kind: 2, index: 20, scale: 65535.0 },
    HostParam { kind: 2, index: 24, scale: 65535.0 },
];

const SIM_WAVE_SELECTOR: [f64; 5] = [0.2, 0.1, 0.0, 0.4, 0.3];
const SIM_FRONT_DEFAULTS: [f64; SIM_NUM_P] = [
    0.49999237048905165, 0.5, 0.52343022812237738, 0.49999237048905165, 0.49999237048905165, 0.49999237048905165, 0.1,
    0.49999237048905165, 0.25, 0.48825818265049209, 0.49999237048905165, 0.49999237048905165, 0.49999237048905165, 0.1,
    0.77343404287785156, 0.0, 0.49999237048905165, 0.63279163805600058, 0.49999237048905165, 0.49999237048905165, 0.2, 0.0,
    0.49999237048905165, 0.5, 0.0, 0.0, 0.20543221179522392, 0.19790951400015258, 0.68494697489890899, 0.49999237048905165,
    0.36719310292210272, 0.0, 0.0, 0.0, 0.0, 0.0, 0.65624475471122301, 0.82420080872816048, 0.12108033875028611,
    0.57419699397268631, 1.0, 0.093736171511406119, 0.22262912947280078, 0.3632715342946517, 0.11326771953917754,
];
const SIM_FRONT_DEFAULT_S: [i32; SIM_NUM_S] = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

fn sim_parseable(state: &[u8]) -> bool {
    if state.len() < SIM_STATE_BYTES {
        return false;
    }
    (0..SIM_NUM_P).all(|i| {
        let v = f64::from_le_bytes(state[8 * i..8 * i + 8].try_into().unwrap());
        v.is_finite()
    })
}

fn sim_default_state() -> Vec<u8> {
    let mut out = vec![0u8; SIM_STATE_BYTES];
    for (i, v) in SIM_FRONT_DEFAULTS.iter().enumerate() {
        out[8 * i..8 * i + 8].copy_from_slice(&v.to_le_bytes());
    }
    for (i, v) in SIM_FRONT_DEFAULT_S.iter().enumerate() {
        out[SIM_S_AT + 4 * i..SIM_S_AT + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    out[SIM_STATE_BYTES - 4..].copy_from_slice(&14i32.to_le_bytes());
    out
}

fn sim_host_param(state: &[u8], h: i32) -> Option<i32> {
    if !sim_parseable(state) || h < 0 || h as usize >= SIM_HOST_PARAMS.len() {
        return None;
    }
    let hp = &SIM_HOST_PARAMS[h as usize];
    if hp.kind == 0 {
        return Some(i32::from(le32(state, SIM_S_AT + 4 * hp.index) != 0));
    }
    let x = f64::from_le_bytes(state[8 * hp.index..8 * hp.index + 8].try_into().unwrap()).clamp(0.0, 1.0);
    if hp.kind == 2 {
        return Some(if x == 0.0 {
            2
        } else if x == 0.4 {
            3
        } else if x == 0.2 {
            0
        } else if x == 0.3 {
            4
        } else {
            1
        });
    }
    let v = (hp.scale * x).floor() as i32;
    Some(if hp.scale == 20160.0 { (v as f64 / 420.0).round() as i32 } else { v })
}

fn sim_set_host_param(state: &mut [u8], h: i32, value: i32) -> bool {
    if !sim_parseable(state) || h < 0 || h as usize >= SIM_HOST_PARAMS.len() {
        return false;
    }
    let hp = &SIM_HOST_PARAMS[h as usize];
    if hp.kind == 0 {
        let v = i32::from(value != 0);
        state[SIM_S_AT + 4 * hp.index..SIM_S_AT + 4 * hp.index + 4].copy_from_slice(&v.to_le_bytes());
        return true;
    }
    let x = if hp.kind == 2 {
        SIM_WAVE_SELECTOR[value.clamp(0, if h == 57 { 3 } else { 4 }) as usize]
    } else if hp.scale == 20160.0 {
        (420 * value.clamp(0, 48)) as f64 / 20160.0
    } else {
        value.clamp(0, 65535) as f64 / 65535.0
    };
    state[8 * hp.index..8 * hp.index + 8].copy_from_slice(&x.to_le_bytes());
    true
}

fn sim_get(c: &ChannelDef, p: &EngineParam) -> Option<f32> {
    if c.plugin_state.is_empty() {
        let defaults = sim_default_state();
        sim_host_param(&defaults, p.index).map(|v| v as f32)
    } else {
        sim_host_param(c.plugin_state.as_slice(), p.index).map(|v| v as f32)
    }
}

fn sim_set(c: &mut ChannelDef, p: &EngineParam, raw: f32) -> bool {
    if c.plugin_state.is_empty() {
        *c.plugin_state.edit() = sim_default_state();
    }
    let state = c.plugin_state.edit();
    sim_set_host_param(state, p.index, raw.round() as i32)
}

pub fn simsynth_params() -> Vec<EngineParam> {
    let mut b = Builder::new();
    let knobs = [
        "Osc 1 level", "Osc 1 LFO", "Osc 1 envelope", "Osc 2 level", "Osc 2 LFO", "Osc 2 envelope", "Osc 3 level",
        "Osc 3 LFO", "Osc 3 envelope", "LFO delay", "LFO rate", "Cutoff", "Emphasis", "Filter envelope", "Filter LFO",
        "High pass", "Band pass", "Attack", "Decay", "Sustain", "Release", "Velocity to volume", "Filter attack",
        "Filter decay", "Filter sustain", "Filter release",
    ];
    for (i, name) in knobs.iter().enumerate() {
        b.knob(i as i32, name, 0.0, 65535.0);
    }
    for o in 0..3 {
        b.knob(26 + 3 * o, &format!("Osc {} shape", o + 1), 0.0, 65535.0);
        b.knob(27 + 3 * o, &format!("Osc {} coarse", o + 1), 0.0, 48.0);
        b.knob(28 + 3 * o, &format!("Osc {} fine", o + 1), 0.0, 65535.0);
    }
    b.knob(35, "Key tracking", 0.0, 65535.0);
    b.sw(36, "Chorus");
    b.sw(37, "LFO retrigger");
    b.sw(38, "Filter tracks amp envelope");
    b.sw(39, "LFO on");
    b.sw(40, "Filter on");
    b.sw(41, "Osc 1 on");
    b.sw(42, "Osc 2 on");
    b.sw(43, "Osc 3 on");
    b.sw(44, "Ring mod 1 x 2");
    for (i, name) in [
        "Osc 1 +1 octave", "Osc 1 +2 octaves", "Osc 1 warm", "Osc 2 +1 octave", "Osc 2 +2 octaves", "Osc 2 warm",
        "Osc 3 +1 octave", "Osc 3 +2 octaves", "Osc 3 warm",
    ]
    .iter()
    .enumerate()
    {
        b.sw(45 + i as i32, name);
    }
    b.knob(54, "Osc 1 wave", 0.0, 4.0);
    b.knob(55, "Osc 2 wave", 0.0, 4.0);
    b.knob(56, "Osc 3 wave", 0.0, 4.0);
    b.knob(57, "LFO shape", 0.0, 3.0);
    b.sorted()
}

// --- Ogun / Autogun ----------------------------------------------------------------------------------------------------------

const OGUN_REVERB_ON_INDEX: i32 = 53;
const OGUN_DELAY_TEMPO_INDEX: i32 = 64;
const OGUN_DELAY_ON_INDEX: i32 = 65;

fn ogun_body(state: &[u8]) -> Option<Vec<u8>> {
    if state.len() < 8 {
        return None;
    }
    let body = lynx_formats::inflate::inflate_zlib(&state[4..], false, 16 << 20)?;
    (body.len() >= 259).then_some(body)
}

fn ogun_param(state: &[u8], index: i32) -> Option<i32> {
    if index < 0 || index > OGUN_DELAY_ON_INDEX {
        return None;
    }
    let body = ogun_body(state)?;
    if index >= 64 {
        return Some(body[256 + (index - OGUN_DELAY_TEMPO_INDEX) as usize] as i32);
    }
    if index == OGUN_REVERB_ON_INDEX {
        return Some(i32::from(body[4 * 53] != 0));
    }
    Some(le32(&body, 4 * index as usize) as i32)
}

fn ogun_set_param(c: &mut ChannelDef, index: i32, value: i32) -> bool {
    if index < 0 || index > OGUN_DELAY_ON_INDEX {
        return false;
    }
    let state = c.plugin_state.as_slice().to_vec();
    let Some(mut body) = ogun_body(&state) else { return false };
    if index >= 64 {
        body[256 + (index - OGUN_DELAY_TEMPO_INDEX) as usize] = u8::from(value != 0);
    } else if index == OGUN_REVERB_ON_INDEX {
        body[4 * 53] = u8::from(value != 0);
    } else {
        body[4 * index as usize..4 * index as usize + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut out = state[0..4].to_vec();
    out.extend(lynx_formats::inflate::zlib_stored(&body));
    *c.plugin_state.edit() = out;
    true
}

fn ogun_get(c: &ChannelDef, p: &EngineParam) -> Option<f32> {
    ogun_param(c.plugin_state.as_slice(), p.index).map(|v| v as f32)
}

fn ogun_set(c: &mut ChannelDef, p: &EngineParam, raw: f32) -> bool {
    ogun_set_param(c, p.index, raw.round() as i32)
}

fn ogun_common(b: &mut Builder) {
    b.knob(0, "Master volume", 0.0, 256.0);
    b.knob(1, "Coarse pitch", -24.0, 24.0);
    b.knob(2, "Fine pitch", -50.0, 50.0);
    b.knob(3, "Modulation X", 0.0, 512.0);
    b.knob(4, "Modulation Y", 0.0, 512.0);
    b.knob(5, "Pre-decay", 0.0, 1000.0);
    b.knob(6, "Decay time", 0.0, 10000.0);
    b.knob(7, "Release time", 0.0, 10000.0);
    b.knob(8, "Fullness", -1000.0, 1000.0);
    b.knob(9, "Morph", 0.0, 1000.0);
    b.knob(10, "Seed 1", 0.0, 9999.0);
    b.knob(11, "Seed 2", 0.0, 9999.0);
    b.knob(12, "Unison order", 1.0, 9.0);
    b.knob(13, "Unison panning", 0.0, 128.0);
    b.knob(14, "Unison volume", 16.0, 128.0);
    b.knob(15, "Unison pitch", 0.0, 256.0);
    b.knob(16, "Unison phase", 0.0, 128.0);
    b.knob(17, "Filter frequency", 0.0, 256.0);
    b.knob(18, "Filter resonance", 0.0, 256.0);
    b.knob(19, "Chorus order", 0.0, 9.0);
    b.knob(20, "Chorus depth", 0.0, 1024.0);
    b.knob(21, "Chorus speed", 0.0, 1024.0);
    b.knob(22, "Chorus delay", 0.0, 128.0);
    b.knob(23, "Chorus spread", 0.0, 128.0);
    b.knob(24, "Chorus cross", -128.0, 128.0);
    b.knob(25, "Chorus mix", -128.0, 128.0);
    b.sw(OGUN_DELAY_ON_INDEX, "Delay on");
    b.sw(OGUN_DELAY_TEMPO_INDEX, "Delay tempo sync");
    b.knob(26, "Delay feedback", 0.0, 127.0);
    b.knob(27, "Delay time", 0.0, 384.0);
    b.knob(28, "Delay stereo offset", -512.0, 512.0);
    b.knob(29, "Delay volume", -128.0, 128.0);
    b.knob(30, "Delay feedback mode", 0.0, 3.0);
    b.sw(OGUN_REVERB_ON_INDEX, "Reverb on");
    b.knob(31, "Reverb low cut", 19.0, 3000.0);
    b.knob(32, "Reverb high cut", 5.0, 221.0);
    b.knob(33, "Reverb predelay", 0.0, 384.0);
    b.knob(34, "Reverb room size", 1.0, 100.0);
    b.knob(35, "Reverb diffusion", 0.0, 100.0);
    b.knob(36, "Reverb decay", 1.0, 200.0);
    b.knob(37, "Reverb high damping", 5.0, 221.0);
    b.knob(38, "Reverb color", 0.0, 4.0);
    b.knob(39, "Reverb wet", -128.0, 128.0);
    b.knob(40, "EQ band 1 level", -1800.0, 1800.0);
    b.knob(41, "EQ band 2 level", -1800.0, 1800.0);
    b.knob(42, "EQ band 3 level", -1800.0, 1800.0);
    b.knob(43, "EQ band 1 freq", 0.0, 65536.0);
    b.knob(44, "EQ band 2 freq", 0.0, 65536.0);
    b.knob(45, "EQ band 3 freq", 0.0, 65536.0);
    b.knob(46, "EQ band 1 width", 0.0, 65536.0);
    b.knob(47, "EQ band 2 width", 0.0, 65536.0);
    b.knob(48, "EQ band 3 width", 0.0, 65536.0);
    b.knob(52, "Richness", 6.0, 16.0);
    b.knob(54, "Quality", 0.0, 4.0);
}

pub fn ogun_params() -> Vec<EngineParam> {
    let mut b = Builder::new();
    ogun_common(&mut b);
    b.sorted()
}

pub fn autogun_params() -> Vec<EngineParam> {
    let mut b = Builder::new();
    ogun_common(&mut b);
    b.knob(63, "Magic dust", 0.0, 1000.0);
    b.sorted()
}

// --- MiniSynth / GMS / Morphine (floats in the state) ----------------------------------------------------------------------

fn mini_offset(state: &[u8], index: i32) -> i32 {
    // .flms body: signature, "HEAD" + size (u16 name length at +0x14), "DATA" + size, "0rev" + floats
    if state.len() < 8 || &state[0..4] != b"SSLF" || index < 0 || index >= 43 {
        return -1;
    }
    let mut body = 8usize;
    if state.len() > body + 60 && &state[body..body + 4] == b"CcnK" && &state[body + 8..body + 12] == b"FPCh" {
        body += 60;
    }
    if state.len() < body + 0x16 {
        return -1;
    }
    let name_len = (state[body + 0x14] as usize) | ((state[body + 0x15] as usize) << 8);
    let at = body + 0x16 + 2 * name_len;
    if at + 12 > state.len() {
        return -1;
    }
    let off = at + 12 + 4 * index as usize;
    if off + 4 > state.len() {
        -1
    } else {
        off as i32
    }
}

fn mini_get(c: &ChannelDef, p: &EngineParam) -> Option<f32> {
    state_float(c.plugin_state.as_slice(), mini_offset(c.plugin_state.as_slice(), p.index), p)
}

fn mini_set(c: &mut ChannelDef, p: &EngineParam, raw: f32) -> bool {
    let at = mini_offset(c.plugin_state.as_slice(), p.index);
    set_state_float(c.plugin_state.edit(), at, raw)
}

pub fn minisynth_params() -> Vec<EngineParam> {
    let names = [
        "Voices mode", "Transpose", "Slide time", "Mod wheel destination", "Mod wheel amount", "Osc kind", "Osc mod",
        "Noise", "Cutoff", "Resonance", "Filter key tracking", "Filter velocity", "Filter attack", "Filter decay",
        "Filter sustain", "Filter release", "Filter env amount", "LFO shape", "LFO destination", "LFO rate",
        "LFO amount", "Attack", "Decay", "Sustain", "Release", "Distortion on", "Overdrive", "Decimator", "Delay on",
        "Delay time", "Delay feedback", "Delay filter", "Delay mix", "Chorus on", "Chorus rate", "Chorus depth",
        "Chorus mix", "Phaser on", "Phaser speed", "Phaser width", "Phaser feedback", "Phaser mix", "Phaser frequency",
    ];
    let mut b = Builder::new();
    for (i, name) in names.iter().enumerate() {
        b.unit(i as i32, name);
    }
    b.sorted()
}

fn gms_offset(state: &[u8], index: i32) -> i32 {
    // "SSLF" + u32 n + preset: tag Syn4|Syn3 + 7 x 512 path slots + (Syn4: 3 x i32) + 212 x f32
    if state.len() < 8 || &state[0..4] != b"SSLF" || index < 0 || index >= 212 {
        return -1;
    }
    let n = le32(state, 4) as usize;
    if state.len() < 8 + n || n < 4 {
        return -1;
    }
    let tag = le32(state, 8);
    if tag != 0x5379_6e34 && tag != 0x5379_6e33 {
        return -1;
    }
    let mut o = 4 + 7 * 512;
    if tag == 0x5379_6e34 {
        o += 12;
    }
    if n < o + 4 * 212 {
        return -1;
    }
    (8 + o + 4 * index as usize) as i32
}

fn gms_get(c: &ChannelDef, p: &EngineParam) -> Option<f32> {
    state_float(c.plugin_state.as_slice(), gms_offset(c.plugin_state.as_slice(), p.index), p)
}

fn gms_set(c: &mut ChannelDef, p: &EngineParam, raw: f32) -> bool {
    let at = gms_offset(c.plugin_state.as_slice(), p.index);
    set_state_float(c.plugin_state.edit(), at, raw)
}

pub fn gms_params() -> Vec<EngineParam> {
    let mut b = Builder::new();
    let named: [(i32, &str); 66] = [
        (0, "Master level"),
        (1, "Panning"),
        (2, "Pitch"),
        (4, "Attack"),
        (5, "Decay"),
        (6, "Sustain"),
        (7, "Release"),
        (8, "Amp level"),
        (10, "Slide time"),
        (11, "Slide"),
        (12, "Cutoff"),
        (13, "Resonance"),
        (14, "Key tracking"),
        (15, "Filter type"),
        (16, "Envelope 1 amount"),
        (17, "Envelope 2 amount"),
        (18, "Envelope 1 invert"),
        (19, "Envelope 2 invert"),
        (20, "Envelope 1 attack"),
        (21, "Envelope 2 attack"),
        (22, "Envelope 1 decay"),
        (23, "Envelope 2 decay"),
        (24, "Envelope 1 destination"),
        (25, "Envelope 2 destination"),
        (26, "LFO 1 retrigger"),
        (27, "LFO 2 retrigger"),
        (28, "LFO 1 amount"),
        (29, "LFO 2 amount"),
        (30, "LFO 1 invert"),
        (31, "LFO 2 invert"),
        (32, "LFO 1 shape"),
        (33, "LFO 2 shape"),
        (34, "LFO 1 rate"),
        (35, "LFO 2 rate"),
        (36, "LFO 1 sync"),
        (37, "LFO 2 sync"),
        (38, "LFO 1 destination"),
        (39, "LFO 2 destination"),
        (40, "Mono"),
        (41, "Unison voices"),
        (42, "Unison detune"),
        (43, "Unison stereo"),
        (44, "Octave"),
        (45, "Noise mix"),
        (46, "Unison phase"),
        (47, "Unison phase retrigger"),
        (48, "Osc 2 mix"),
        (49, "Osc 3 mix"),
        (50, "Modulation"),
        (51, "Modulation kind"),
        (52, "Osc 2 phase offset"),
        (53, "Osc 2 phase retrigger"),
        (54, "Osc 2 invert"),
        (55, "Osc 1 pitch"),
        (56, "Osc 1 detune"),
        (57, "Osc 2 pitch"),
        (58, "Osc 2 detune"),
        (59, "Osc 3 pitch"),
        (60, "Osc 3 detune"),
        (205, "Pitch bend range"),
        (206, "Output EQ"),
        (207, "EQ band 1"),
        (208, "EQ band 2"),
        (209, "EQ band 3"),
        (210, "EQ band 4"),
        (211, "EQ band 5"),
    ];
    for (i, name) in named {
        b.unit(i, name);
    }
    for (k, f) in ["Distortion", "Crusher", "Flanger", "Phaser", "Low pass", "High pass", "Delay", "Reverb", "Panner", "Trancer"]
        .iter()
        .enumerate()
    {
        let k = k as i32;
        b.unit(117 + k, &format!("{f} X"));
        b.unit(127 + k, &format!("{f} Y"));
        b.unit(137 + k, &format!("{f} LFO rate"));
        b.unit(147 + k, &format!("{f} on"));
        b.unit(157 + k, &format!("{f} LFO shape"));
        b.unit(167 + k, &format!("{f} LFO sync"));
        b.unit(177 + k, &format!("{f} LFO amount"));
    }
    b.sorted()
}

fn morphine_offset(state: &[u8], index: i32) -> i32 {
    // "SSLF" + u32 n + Reader{ "Mor0", "MPR0", gens..., morph, mmd, global block }
    if index < 0 || index >= 40 || state.len() < 8 || &state[0..4] != b"SSLF" {
        return -1;
    }
    let n = le32(state, 4) as usize;
    if state.len() < 8 + n {
        return -1;
    }
    let r = |at: usize, len: usize| -> Option<&[u8]> { state.get(8 + at..8 + at + len) };
    let tag = |at: usize, want: &[u8; 4]| r(at, 4) == Some(&want[..]);
    if !tag(0, b"Mor0") || !tag(4, b"MPR0") {
        return -1;
    }
    let i32_at = |at: usize| -> Option<i32> { r(at, 4).map(|b| i32::from_le_bytes(b.try_into().unwrap())) };
    let at_end = |o: usize, sz: i32| -> Option<usize> { o.checked_add(4)?.checked_add(sz.try_into().ok()?) };
    let mut o = 8usize;
    // gens: length-prefixed chunks; the C++ walks generators, then morph (mml), then mmd - each size-prefixed
    let gens = i32_at(o).unwrap_or(-1);
    (gens >= 0).then(|| ()).map(|_| {
        o += 4;
        o += gens as usize;
    });
    // morph block
    let Some(sz) = i32_at(o) else { return -1 };
    let Some(next) = at_end(o, sz) else { return -1 };
    o = next;
    // mmd block
    let Some(sz) = i32_at(o) else { return -1 };
    let Some(next) = at_end(o, sz) else { return -1 };
    o = next;
    // global block at o: size, then payload with a 0x5c4 sizing check in the C++ (block check only)
    let Some(_bsz) = i32_at(o) else { return -1 };
    (o + 8 + 4 + 4 * index as usize) as i32
}

fn morphine_get(c: &ChannelDef, p: &EngineParam) -> Option<f32> {
    state_float(c.plugin_state.as_slice(), morphine_offset(c.plugin_state.as_slice(), p.index), p)
}

fn morphine_set(c: &mut ChannelDef, p: &EngineParam, raw: f32) -> bool {
    let at = morphine_offset(c.plugin_state.as_slice(), p.index);
    set_state_float(c.plugin_state.edit(), at, raw)
}

pub fn morphine_params() -> Vec<EngineParam> {
    let mut b = Builder::new();
    let named: [(i32, &str); 38] = [
        (0, "Master level"),
        (1, "Glide"),
        (4, "Velocity curve"),
        (5, "Transpose"),
        (6, "Fine"),
        (7, "Overdrive"),
        (8, "Bend range"),
        (9, "Attack"),
        (10, "Decay"),
        (11, "Sustain"),
        (12, "Release"),
        (13, "Chorus depth"),
        (14, "Chorus mix"),
        (15, "Chorus rate"),
        (16, "Chorus on"),
        (17, "Delay time"),
        (18, "Delay stereo"),
        (19, "Delay modulation"),
        (20, "Delay feedback"),
        (21, "Delay mix"),
        (22, "Delay on"),
        (23, "Reverb decay"),
        (24, "Reverb damping"),
        (25, "Reverb mix"),
        (26, "Reverb on"),
        (27, "EQ 62 Hz"),
        (28, "EQ 125 Hz"),
        (29, "EQ 250 Hz"),
        (30, "EQ 500 Hz"),
        (31, "EQ 1 kHz"),
        (32, "EQ 2 kHz"),
        (33, "EQ 4 kHz"),
        (34, "EQ 8 kHz"),
        (35, "EQ on"),
        (36, "Noise mix"),
        (37, "Noise pan"),
        (38, "Noise mute"),
        (39, "Noise velocity"),
    ];
    for (i, name) in named {
        b.unit(i, name);
    }
    b.knob(2, "Glide mode", 0.0, 3.0);
    b.knob(3, "Polyphony", 0.0, 31.0);
    let mut t = b.sorted();
    for p in t.iter_mut() {
        if [16, 22, 26, 35, 38].contains(&p.index) {
            p.stepped = true;
        }
    }
    t
}

// --- dispatch ------------------------------------------------------------------------------------------------------------

pub fn table_of(kind: InstrumentKind) -> Option<Table> {
    let table = match kind {
        InstrumentKind::Toxic => Table { params: toxic_params(), get: toxic_get, set: toxic_set },
        InstrumentKind::Poizone => Table { params: poizone_params(), get: poizone_get, set: poizone_set },
        InstrumentKind::Harmless => Table { params: harmless_params(), get: harmless_get, set: harmless_set },
        InstrumentKind::Dx10 => Table { params: dx10_params(), get: dx10_get, set: dx10_set },
        InstrumentKind::Simsynth => Table { params: simsynth_params(), get: sim_get, set: sim_set },
        InstrumentKind::Ogun => Table { params: ogun_params(), get: ogun_get, set: ogun_set },
        InstrumentKind::Autogun => Table { params: autogun_params(), get: ogun_get, set: ogun_set },
        InstrumentKind::Minisynth => Table { params: minisynth_params(), get: mini_get, set: mini_set },
        InstrumentKind::Gms => Table { params: gms_params(), get: gms_get, set: gms_set },
        InstrumentKind::Morphine => Table { params: morphine_params(), get: morphine_get, set: morphine_set },
        _ => return None,
    };
    if table.params.is_empty() {
        None
    } else {
        Some(table)
    }
}

pub fn find<'a>(table: &'a [EngineParam], index: i32) -> Option<&'a EngineParam> {
    find_engine_param(table, index)
}

pub fn find_by_name<'a>(table: &'a [EngineParam], name: &str) -> Option<&'a EngineParam> {
    table.iter().find(|p| p.name == name)
}

/// Convenience over a fresh table lookup by kind + index (the C++ `find(kind, index)`).
pub fn find_param(kind: InstrumentKind, index: i32) -> Option<EngineParam> {
    table_of(kind).and_then(|t| find_engine_param(&t.params, index).cloned())
}

pub fn find_param_by_name(kind: InstrumentKind, name: &str) -> Option<EngineParam> {
    table_of(kind).and_then(|t| find_by_name(&t.params, name).cloned())
}

pub fn raw_value(channel: &ChannelDef, index: i32) -> Option<f32> {
    let t = table_of(channel.instrument)?;
    let p = find_engine_param(&t.params, index)?;
    (t.get)(channel, p)
}

pub fn set_raw_value(channel: &mut ChannelDef, index: i32, raw: f32) -> bool {
    let Some(t) = table_of(channel.instrument) else { return false };
    let Some(p) = find_engine_param(&t.params, index).cloned() else { return false };
    if !raw.is_finite() {
        return false;
    }
    let clamped = p.raw(p.normalised(raw));
    (t.set)(channel, &p, clamped)
}

/// 0..1 over the parameter's range.
pub fn value01(channel: &ChannelDef, index: i32) -> Option<f32> {
    let t = table_of(channel.instrument)?;
    let p = find_engine_param(&t.params, index)?;
    raw_value(channel, index).map(|raw| p.normalised(raw))
}

pub fn set_value01(channel: &mut ChannelDef, index: i32, value: f32) -> bool {
    let Some(t) = table_of(channel.instrument) else { return false };
    let Some(p) = find_engine_param(&t.params, index).cloned() else { return false };
    value.is_finite() && set_raw_value(channel, index, p.raw(value))
}

pub fn has_table(kind: InstrumentKind) -> bool {
    table_of(kind).is_some()
}

pub fn param_count(kind: InstrumentKind) -> Option<usize> {
    table_of(kind).map(|t| t.params.len())
}

pub fn param_indices(kind: InstrumentKind) -> Option<Vec<i32>> {
    table_of(kind).map(|t| t.params.into_iter().map(|p| p.index).collect())
}

/// Snapshot automatable raw values as (index, raw) pairs. Only params that currently read are included.
pub fn snapshot_raw(channel: &ChannelDef) -> Vec<(i32, f32)> {
    let Some(t) = table_of(channel.instrument) else { return Vec::new() };
    t.params
        .iter()
        .filter_map(|p| (t.get)(channel, p).map(|v| (p.index, v)))
        .collect()
}

/// Apply a raw snapshot; returns how many params were set.
pub fn apply_raw_snapshot(channel: &mut ChannelDef, values: &[(i32, f32)]) -> usize {
    let mut n = 0;
    for &(index, raw) in values {
        if set_raw_value(channel, index, raw) {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_and_accessors() {
        // counts/names from ModelParamsSynths.cpp + ModelParams.cpp (Toxic/PoiZone)
        assert_eq!(harmless_params().len(), 107);
        assert_eq!(dx10_params().len(), 22);
        assert_eq!(simsynth_params().len(), 58);
        assert_eq!(minisynth_params().len(), 43);
        assert_eq!(gms_params().len(), 66 + 70);
        assert_eq!(morphine_params().len(), 40);
        assert!(toxic_params().len() > 300);
        assert_eq!(find_by_name(&toxic_params(), "Seq step 1").unwrap().unit_string(-26), "---");
        assert!(poizone_params().iter().any(|p| p.index == 157));
        // harmless defaults on an empty channel
        let mut ch = ChannelDef { instrument: InstrumentKind::Harmless, ..Default::default() };
        assert_eq!(raw_value(&ch, 36), Some(1000.0));
        assert!(set_raw_value(&mut ch, 36, 500.0));
        assert_eq!(raw_value(&ch, 36), Some(500.0));
        assert_eq!(value01(&ch, 36), Some(0.25));
        // dx10 ints in the state
        let mut dx = ChannelDef { instrument: InstrumentKind::Dx10, ..Default::default() };
        let mut state = vec![0u8; 4 + 4 * 22];
        state[0..4].copy_from_slice(&2i32.to_le_bytes());
        *dx.plugin_state.edit() = state;
        assert!(set_value01(&mut dx, 0, 0.5));
        assert_eq!(raw_value(&dx, 0), Some(32768.0));
        // poizone wheels live in modelParams
        let mut pz = ChannelDef { instrument: InstrumentKind::Poizone, ..Default::default() };
        assert_eq!(raw_value(&pz, POIZONE_MOD_WHEEL_PARAM), Some(0.0));
        assert_eq!(raw_value(&pz, POIZONE_BEND_WHEEL_PARAM), Some(0.5));
        assert!(set_value01(&mut pz, POIZONE_MOD_WHEEL_PARAM, 1.0));
        assert_eq!(raw_value(&pz, POIZONE_MOD_WHEEL_PARAM), Some(1.0));
        // tables are sorted by index and findable
        for kind in [InstrumentKind::Ogun, InstrumentKind::Autogun, InstrumentKind::Gms, InstrumentKind::Morphine] {
            assert!(find_param(kind, 0).is_some());
            assert!(table_of(kind).unwrap().params.windows(2).all(|w| w[0].index < w[1].index));
        }
        assert!(table_of(InstrumentKind::Synth).is_none());
    }

    #[test]
    fn table_helpers_and_snapshots() {
        assert!(!has_table(InstrumentKind::Synth));
        assert!(has_table(InstrumentKind::Harmless));
        assert_eq!(param_count(InstrumentKind::Harmless), Some(107));
        let idx = param_indices(InstrumentKind::Dx10).unwrap();
        assert_eq!(idx.len(), 22);
        assert!(idx.windows(2).all(|w| w[0] < w[1]));

        let mut ch = ChannelDef { instrument: InstrumentKind::Harmless, ..Default::default() };
        let snap = snapshot_raw(&ch);
        assert_eq!(snap.len(), 107);
        assert!(snap.iter().any(|&(i, v)| i == 36 && v == 1000.0));
        assert!(set_raw_value(&mut ch, 36, 321.0));
        assert_eq!(raw_value(&ch, 36), Some(321.0));
        let n = apply_raw_snapshot(&mut ch, &snap);
        assert_eq!(n, 107);
        assert_eq!(raw_value(&ch, 36), Some(1000.0));

        // unknown kind / empty snapshot
        let none = ChannelDef::default();
        assert!(snapshot_raw(&none).is_empty());
        assert_eq!(apply_raw_snapshot(&mut ChannelDef::default(), &[]), 0);
    }
}
