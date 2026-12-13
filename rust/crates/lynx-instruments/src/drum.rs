//! `DrumInstrument` + `lynxdrums` (core/LynxDrums.{h,cpp}, Instruments.cpp):
//! the built-in Kick/Snare/Hat/Clap. Defaults are the engine's old constants,
//! so an old project renders bit-identically (tests/LynxDrums190syTests.inc).

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::ChannelDef;

use crate::instrument::{Instrument, NoteIdentity};
use crate::noise::Noise;
use crate::voice::{decay_coefficient, voice_pan};

pub const PARAM_COUNT: usize = 10;
pub mod param {
    pub const MAX_FREQ: i32 = 0;
    pub const MIN_FREQ: i32 = 1;
    pub const PITCH_DECAY: i32 = 2;
    pub const AMP_DECAY: i32 = 3;
    pub const LEVEL: i32 = 4;
    pub const BODY: i32 = 5;
    pub const SNAP: i32 = 6;
    pub const TONE: i32 = 7;
    pub const SNAPS: i32 = 8;
    pub const SPREAD: i32 = 9;
}

const KIND_DEFAULTS: [(InstrumentKind, [f32; PARAM_COUNT]); 4] = [
    (InstrumentKind::Kick, [155.0, 45.0, 80.0, 450.0, 100.0, f32::NAN, f32::NAN, f32::NAN, f32::NAN, f32::NAN]),
    (InstrumentKind::Snare, [240.0, 180.0, 30.0, 220.0, 100.0, 50.0, 70.0, 15.0, f32::NAN, f32::NAN]),
    (InstrumentKind::Clap, [f32::NAN, f32::NAN, f32::NAN, 300.0, 100.0, f32::NAN, f32::NAN, 15.0, 3.0, 10.0]),
    (InstrumentKind::Hat, [f32::NAN, f32::NAN, f32::NAN, 60.0, 100.0, f32::NAN, f32::NAN, 15.0, f32::NAN, f32::NAN]),
];

pub fn is_drum(kind: InstrumentKind) -> bool {
    KIND_DEFAULTS.iter().any(|(k, _)| *k == kind)
}

pub fn drum_name(kind: InstrumentKind) -> &'static str {
    match kind {
        InstrumentKind::Kick => "Kick",
        InstrumentKind::Snare => "Snare",
        InstrumentKind::Clap => "Clap",
        InstrumentKind::Hat => "Hat",
        _ => "",
    }
}

pub fn default_value(kind: InstrumentKind, index: i32) -> f32 {
    if !(0..PARAM_COUNT as i32).contains(&index) {
        return f32::NAN;
    }
    KIND_DEFAULTS.iter().find(|(k, _)| *k == kind).map_or(f32::NAN, |(_, d)| d[index as usize])
}

/// The drum's parameters, sorted by index (lynxdrums::params).
pub fn drum_params(kind: InstrumentKind) -> Vec<lynx_core::song::engineparams::EngineParam> {
    use lynx_core::song::engineparams::EngineParam;
    let make = |index, name: &str, low, high, stepped| EngineParam {
        index,
        name: name.into(),
        low,
        high,
        stepped,
        ..Default::default()
    };
    match kind {
        InstrumentKind::Kick => vec![
            make(0, "Max freq", 30.0, 1000.0, false),
            make(1, "Min freq", 20.0, 400.0, false),
            make(2, "Freq decay", 5.0, 1000.0, false),
            make(3, "Amp decay", 20.0, 4000.0, false),
            make(4, "Level", 0.0, 200.0, false),
        ],
        InstrumentKind::Snare => vec![
            make(0, "Max freq", 60.0, 2000.0, false),
            make(1, "Min freq", 40.0, 1000.0, false),
            make(2, "Freq decay", 5.0, 500.0, false),
            make(3, "Amp decay", 20.0, 2000.0, false),
            make(4, "Level", 0.0, 200.0, false),
            make(5, "Body", 0.0, 100.0, false),
            make(6, "Snap", 0.0, 100.0, false),
            make(7, "Tone", 1.0, 95.0, false),
        ],
        InstrumentKind::Clap => vec![
            make(3, "Amp decay", 20.0, 2000.0, false),
            make(4, "Level", 0.0, 200.0, false),
            make(7, "Tone", 1.0, 95.0, false),
            make(8, "Snaps", 1.0, 8.0, true),
            make(9, "Spread", 2.0, 40.0, false),
        ],
        InstrumentKind::Hat => vec![
            make(3, "Amp decay", 10.0, 1500.0, false),
            make(4, "Level", 0.0, 200.0, false),
            make(7, "Tone", 1.0, 95.0, false),
        ],
        _ => Vec::new(),
    }
}

fn param_of(kind: InstrumentKind, index: i32) -> Option<lynx_core::song::engineparams::EngineParam> {
    drum_params(kind).into_iter().find(|p| p.index == index)
}

pub fn drum_value(channel: &ChannelDef, index: i32) -> f32 {
    let fallback = default_value(channel.instrument, index);
    let Some(p) = param_of(channel.instrument, index) else { return fallback };
    let Some(&v) = channel.model_params.get(index as usize) else { return fallback };
    if !v.is_finite() {
        fallback
    } else {
        v.clamp(p.low, p.high)
    }
}

pub fn set_drum_value(channel: &mut ChannelDef, index: i32, raw: f32) -> bool {
    let Some(p) = param_of(channel.instrument, index) else { return false };
    if !raw.is_finite() {
        return false;
    }
    if channel.model_params.len() < PARAM_COUNT {
        let had = channel.model_params.len();
        channel.model_params.resize(PARAM_COUNT, 0.0);
        for i in had..PARAM_COUNT {
            let d = default_value(channel.instrument, i as i32);
            channel.model_params[i] = if d.is_finite() { d } else { 0.0 };
        }
    }
    let mut v = raw.clamp(p.low, p.high);
    if p.stepped {
        v = v.round();
    }
    channel.model_params[index as usize] = v;
    true
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrumSettings {
    pub max_hz: f64,
    pub min_hz: f64,
    pub pitch_decay_ms: f64,
    pub amp_decay_ms: f64,
    pub level: f32,
    pub body: f32,
    pub snap: f32,
    pub high_pass: f32,
    pub snaps: i32,
    pub spread_ms: f64,
}

impl Default for DrumSettings {
    fn default() -> Self {
        Self {
            max_hz: 155.0,
            min_hz: 45.0,
            pitch_decay_ms: 80.0,
            amp_decay_ms: 450.0,
            level: 1.0,
            body: 0.5,
            snap: 0.7,
            high_pass: 0.85,
            snaps: 3,
            spread_ms: 10.0,
        }
    }
}

pub fn apply_value(kind: InstrumentKind, s: &mut DrumSettings, index: i32, raw: f32) {
    let Some(p) = param_of(kind, index) else { return };
    if !raw.is_finite() {
        return;
    }
    let v = raw.clamp(p.low, p.high);
    match index {
        param::MAX_FREQ => s.max_hz = v as f64,
        param::MIN_FREQ => s.min_hz = v as f64,
        param::PITCH_DECAY => s.pitch_decay_ms = v as f64,
        param::AMP_DECAY => s.amp_decay_ms = v as f64,
        param::LEVEL => s.level = v / 100.0,
        param::BODY => s.body = v / 100.0,
        param::SNAP => s.snap = v / 100.0,
        param::TONE => s.high_pass = (100.0 - v) / 100.0,
        param::SNAPS => s.snaps = v.round() as i32,
        param::SPREAD => s.spread_ms = v as f64,
        _ => {}
    }
}

pub fn settings_of(kind: InstrumentKind, model_params: &[f32]) -> DrumSettings {
    let mut s = DrumSettings::default();
    for i in 0..PARAM_COUNT as i32 {
        let d = default_value(kind, i);
        if !d.is_finite() {
            continue;
        }
        let v = model_params.get(i as usize).copied().filter(|v| v.is_finite()).unwrap_or(d);
        apply_value(kind, &mut s, i, v);
    }
    s
}

#[derive(Clone)]
struct DrumVoice {
    active: bool,
    level: f32,
    velocity: f32,
    phase: f64,
    pitch_env: f64,
    filter_state: f32,
    last_noise: f32,
    last_high_pass: f32,
    age: i32,
    pan_l: f32,
    pan_r: f32,
    pitch_ratio: f64,
}

impl Default for DrumVoice {
    fn default() -> Self {
        Self {
            active: false,
            level: 0.0,
            velocity: 0.0,
            phase: 0.0,
            pitch_env: 0.0,
            filter_state: 0.0,
            last_noise: 0.0,
            last_high_pass: 0.0,
            age: 0,
            pan_l: 1.0,
            pan_r: 1.0,
            pitch_ratio: 1.0,
        }
    }
}

/// `DrumInstrument` (Kick/Snare/Hat/Clap; other kinds stay silent, as in C++).
pub struct DrumInstrument {
    kind: InstrumentKind,
    sample_rate: f64,
    settings: DrumSettings,
    decay: f32,
    pitch_decay: f64,
    sweep_hz: f64,
    burst_ms: f64,
    voices: [DrumVoice; 4],
    noise: Noise,
    next_pan: f32,
    next_cents: f32,
    identity: NoteIdentity,
}

impl DrumInstrument {
    pub fn new(kind: InstrumentKind) -> Self {
        let mut d = Self {
            kind,
            sample_rate: 44100.0,
            settings: settings_of(kind, &[]),
            decay: 0.999,
            pitch_decay: 0.999,
            sweep_hz: 110.0,
            burst_ms: 30.0,
            voices: std::array::from_fn(|_| DrumVoice::default()),
            noise: Noise::new(),
            next_pan: 0.0,
            next_cents: 0.0,
            identity: NoteIdentity::default(),
        };
        d.take();
        d
    }

    // shortcut: coefficients follow configure/set_parameter immediately (C++ defers to the audio thread via atomics)
    fn take(&mut self) {
        self.decay = decay_coefficient(self.settings.amp_decay_ms / 1000.0, self.sample_rate);
        self.pitch_decay = decay_coefficient(self.settings.pitch_decay_ms / 1000.0, self.sample_rate) as f64;
        self.sweep_hz = self.settings.max_hz - self.settings.min_hz;
        self.burst_ms = self.settings.snaps as f64 * self.settings.spread_ms;
    }

    fn high_pass(&self, v: &mut DrumVoice, x: f32) -> f32 {
        let y = self.settings.high_pass * (v.filter_state + x - v.last_noise);
        v.last_noise = x;
        v.filter_state = y;
        y
    }

    fn band_pass(&self, v: &mut DrumVoice, x: f32) -> f32 {
        let hp = self.high_pass(v, x);
        let y = 0.5 * (hp + v.last_high_pass);
        v.last_high_pass = hp;
        y
    }

    fn next_sample(&mut self, v: &mut DrumVoice) -> f32 {
        const TWO_PI: f64 = 6.283185307179586;
        let mut out = 0.0f32;
        match self.kind {
            InstrumentKind::Kick => {
                let hz = (self.settings.min_hz + self.sweep_hz * v.pitch_env) * v.pitch_ratio;
                v.phase += TWO_PI * hz / self.sample_rate;
                out = v.phase.sin() as f32 * v.level;
            }
            InstrumentKind::Snare => {
                let hz = (self.settings.min_hz + self.sweep_hz * v.pitch_env) * v.pitch_ratio;
                v.phase += TWO_PI * hz / self.sample_rate;
                let tone = v.phase.sin() as f32 * v.pitch_env as f32;
                let nx = self.noise.next(); let noise = self.high_pass(v, nx);
                out = (self.settings.body * tone + self.settings.snap * noise) * v.level;
            }
            InstrumentKind::Hat => {
                let nx = self.noise.next(); out = 0.8 * self.high_pass(v, nx) * v.level;
            }
            InstrumentKind::Clap => {
                let ms = v.age as f64 * 1000.0 / self.sample_rate;
                let burst = if ms < self.burst_ms { (-(ms % self.settings.spread_ms) / 2.0).exp() as f32 } else { 1.0 };
                let nx = self.noise.next(); out = 0.8 * self.band_pass(v, nx) * v.level * burst;
            }
            _ => {}
        }
        v.level *= self.decay;
        v.pitch_env *= self.pitch_decay;
        v.age += 1;
        out
    }
}

impl Instrument for DrumInstrument {
    fn prepare(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        self.take();
        self.all_notes_off();
    }

    fn configure(&mut self, channel: &ChannelDef, _bpm: f64) {
        self.settings = settings_of(self.kind, &channel.model_params);
        self.take();
    }

    fn set_parameter(&mut self, index: i32, value01: f32) {
        let Some(p) = param_of(self.kind, index) else { return };
        if !value01.is_finite() {
            return;
        }
        let raw = p.raw(value01);
        apply_value(self.kind, &mut self.settings, index, raw);
        self.take();
    }

    fn note_on(&mut self, _key: i32, velocity: f32) {
        self.take();
        let mut target = 0usize;
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                target = i;
                break;
            }
            if v.age > self.voices[target].age {
                target = i;
            }
        }
        let mut v = DrumVoice::default();
        v.active = true;
        v.level = 1.0;
        v.velocity = velocity;
        v.pitch_env = 1.0;
        if self.next_pan != 0.0 {
            let (l, r) = voice_pan(self.next_pan);
            v.pan_l = l;
            v.pan_r = r;
        }
        if self.next_cents != 0.0 {
            v.pitch_ratio = 2.0f64.powf(self.next_cents as f64 / 1200.0);
        }
        self.next_pan = 0.0;
        self.next_cents = 0.0;
        self.voices[target] = v;
    }

    fn set_next_note_expression(&mut self, pan: f32, cents: f32, _porta: bool) {
        self.next_pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
        self.next_cents = if cents.is_finite() { cents.clamp(-4800.0, 4800.0) } else { 0.0 };
    }

    fn note_off(&mut self, _key: i32) {} // drums play until the end of the decay

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.active = false;
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32) {
        self.take();
        let level = self.settings.level;
        for vi in 0..self.voices.len() {
            if !self.voices[vi].active {
                continue;
            }
            for i in 0..n {
                // split borrow: take the voice out, advance it, put it back
                let mut v = std::mem::take(&mut self.voices[vi]);
                let s = self.next_sample(&mut v) * v.velocity * level;
                self.voices[vi] = v;
                let v = &self.voices[vi];
                left[i] += s * gain_left * v.pan_l;
                right[i] += s * gain_right * v.pan_r;
            }
            if self.voices[vi].level < 0.0005 {
                self.voices[vi].active = false;
            }
        }
    }

    fn idle(&self) -> bool {
        !self.voices.iter().any(|v| v.active)
    }

    fn note_identity(&self) -> &NoteIdentity {
        &self.identity
    }
    fn note_identity_mut(&mut self) -> &mut NoteIdentity {
        &mut self.identity
    }
}
