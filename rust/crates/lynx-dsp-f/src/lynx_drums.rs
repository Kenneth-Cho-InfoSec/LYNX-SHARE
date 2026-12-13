//! Port of `src/core/LynxDrums.{h,cpp}` and the `DrumInstrument` engine of `src/core/Instruments.cpp`.
//!
//! LYNX's built-in Kick, Snare, Clap and Hat: one parameter index space for the four drums, the engine's
//! old constants as the defaults, and the small per-hit voice engine (a swept sine for the kick/snare body,
//! filtered noise for the snare/clap/hat, four voices, exponential amplitude and pitch decays).
//!
//! The C++ keeps the values in a `ChannelDef`; here the caller passes the channel's `modelParams` slice,
//! which is the same storage.

use std::f32::consts::PI;
use std::f64::consts::TAU;

pub mod param {
    pub const MAX_FREQ: usize = 0;
    pub const MIN_FREQ: usize = 1;
    pub const PITCH_DECAY: usize = 2;
    pub const AMP_DECAY: usize = 3;
    pub const LEVEL: usize = 4;
    pub const BODY: usize = 5;
    pub const SNAP: usize = 6;
    pub const TONE: usize = 7;
    pub const SNAPS: usize = 8;
    pub const SPREAD: usize = 9;
}

/// The size of the index space (the length of a channel's `modelParams` once a value is set).
pub const PARAM_COUNT: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DrumKind {
    Kick,
    Snare,
    Clap,
    Hat,
}

impl DrumKind {
    pub const ALL: [DrumKind; 4] = [DrumKind::Kick, DrumKind::Snare, DrumKind::Clap, DrumKind::Hat];

    pub fn is_drum(self) -> bool {
        true
    }
}

/// One automatable control (`core/EngineParams.h`'s `EngineParam`, the fields the drums use).
#[derive(Clone, Copy, Debug)]
pub struct EngineParam {
    pub index: usize,
    pub name: &'static str,
    pub low: f32,
    pub high: f32,
    pub stepped: bool,
}

impl EngineParam {
    /// A 0…1 automation value mapped onto the control's range.
    pub fn raw(&self, value01: f32) -> f32 {
        let v = if value01 <= 0.0 {
            0.0
        } else if value01 >= 1.0 {
            1.0
        } else {
            value01
        };
        let r = self.low + v * (self.high - self.low);
        if self.stepped {
            (r + if r >= 0.0 { 0.5 } else { -0.5 }) as i32 as f32
        } else {
            r
        }
    }
}

const fn make(index: usize, name: &'static str, low: f32, high: f32, stepped: bool) -> EngineParam {
    EngineParam { index, name, low, high, stepped }
}

static KICK: &[EngineParam] = &[
    make(param::MAX_FREQ, "Max freq", 30.0, 1000.0, false),
    make(param::MIN_FREQ, "Min freq", 20.0, 400.0, false),
    make(param::PITCH_DECAY, "Freq decay", 5.0, 1000.0, false),
    make(param::AMP_DECAY, "Amp decay", 20.0, 4000.0, false),
    make(param::LEVEL, "Level", 0.0, 200.0, false),
];
static SNARE: &[EngineParam] = &[
    make(param::MAX_FREQ, "Max freq", 60.0, 2000.0, false),
    make(param::MIN_FREQ, "Min freq", 40.0, 1000.0, false),
    make(param::PITCH_DECAY, "Freq decay", 5.0, 500.0, false),
    make(param::AMP_DECAY, "Amp decay", 20.0, 2000.0, false),
    make(param::LEVEL, "Level", 0.0, 200.0, false),
    make(param::BODY, "Body", 0.0, 100.0, false),
    make(param::SNAP, "Snap", 0.0, 100.0, false),
    make(param::TONE, "Tone", 1.0, 95.0, false),
];
static CLAP: &[EngineParam] = &[
    make(param::AMP_DECAY, "Amp decay", 20.0, 2000.0, false),
    make(param::LEVEL, "Level", 0.0, 200.0, false),
    make(param::TONE, "Tone", 1.0, 95.0, false),
    make(param::SNAPS, "Snaps", 1.0, 8.0, true),
    make(param::SPREAD, "Spread", 2.0, 40.0, false),
];
static HAT: &[EngineParam] = &[
    make(param::AMP_DECAY, "Amp decay", 10.0, 1500.0, false),
    make(param::LEVEL, "Level", 0.0, 200.0, false),
    make(param::TONE, "Tone", 1.0, 95.0, false),
];

/// The parameters a drum has (sorted by index).
pub fn params(kind: DrumKind) -> &'static [EngineParam] {
    match kind {
        DrumKind::Kick => KICK,
        DrumKind::Snare => SNARE,
        DrumKind::Clap => CLAP,
        DrumKind::Hat => HAT,
    }
}

const NAN: f32 = f32::NAN;

const KICK_DEFAULTS: [f32; PARAM_COUNT] = [155.0, 45.0, 80.0, 450.0, 100.0, NAN, NAN, NAN, NAN, NAN];
const SNARE_DEFAULTS: [f32; PARAM_COUNT] = [240.0, 180.0, 30.0, 220.0, 100.0, 50.0, 70.0, 15.0, NAN, NAN];
const CLAP_DEFAULTS: [f32; PARAM_COUNT] = [NAN, NAN, NAN, 300.0, 100.0, NAN, NAN, 15.0, 3.0, 10.0];
const HAT_DEFAULTS: [f32; PARAM_COUNT] = [NAN, NAN, NAN, 60.0, 100.0, NAN, NAN, 15.0, NAN, NAN];

fn defaults_of(kind: DrumKind) -> &'static [f32; PARAM_COUNT] {
    match kind {
        DrumKind::Kick => &KICK_DEFAULTS,
        DrumKind::Snare => &SNARE_DEFAULTS,
        DrumKind::Clap => &CLAP_DEFAULTS,
        DrumKind::Hat => &HAT_DEFAULTS,
    }
}

fn param_of(kind: DrumKind, index: usize) -> Option<&'static EngineParam> {
    params(kind).iter().find(|p| p.index == index)
}

/// The kind's default of parameter `index` (the engine's old constant); NaN when the drum has no such parameter.
pub fn default_value(kind: DrumKind, index: usize) -> f32 {
    if index < PARAM_COUNT {
        defaults_of(kind)[index]
    } else {
        NAN
    }
}

/// The value of parameter `index` in a channel's modelParams (its default when not set, or out of range / not finite).
pub fn value(model: &[f32], kind: DrumKind, index: usize) -> f32 {
    let fallback = default_value(kind, index);
    let Some(p) = param_of(kind, index) else { return fallback };
    if index >= model.len() {
        return fallback;
    }
    let v = model[index];
    if !v.is_finite() {
        return fallback;
    }
    v.clamp(p.low, p.high)
}

/// Sets a value (clamped to the parameter's range); fills the values before it with the defaults.
/// False when the channel's drum has no such parameter.
pub fn set_value(model: &mut Vec<f32>, kind: DrumKind, index: usize, raw: f32) -> bool {
    let Some(p) = param_of(kind, index) else { return false };
    if !raw.is_finite() {
        return false;
    }
    if model.len() < PARAM_COUNT {
        let had = model.len();
        model.resize(PARAM_COUNT, 0.0);
        for i in had..PARAM_COUNT {
            let d = default_value(kind, i);
            model[i] = if d.is_finite() { d } else { 0.0 };
        }
    }
    let mut v = raw.clamp(p.low, p.high);
    if p.stepped {
        v = v.round();
    }
    model[index] = v;
    true
}

/// The engine's settings from the values (what the drum engine reads; doubles where the engine computes in double).
#[derive(Clone, Copy, Debug)]
pub struct Settings {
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

impl Default for Settings {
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

/// One value's effect on the settings (the engine's automation path; `raw` already in the parameter's range).
pub fn apply_value(kind: DrumKind, s: &mut Settings, index: usize, raw: f32) {
    if param_of(kind, index).is_none() || !raw.is_finite() {
        return;
    }
    match index {
        param::MAX_FREQ => s.max_hz = raw as f64,
        param::MIN_FREQ => s.min_hz = raw as f64,
        param::PITCH_DECAY => s.pitch_decay_ms = raw as f64,
        param::AMP_DECAY => s.amp_decay_ms = raw as f64,
        param::LEVEL => s.level = raw / 100.0,
        param::BODY => s.body = raw / 100.0,
        param::SNAP => s.snap = raw / 100.0,
        param::TONE => s.high_pass = (100.0 - raw) / 100.0, // (15 % → 0.85f, the old constant)
        param::SNAPS => s.snaps = raw.round() as i32,
        param::SPREAD => s.spread_ms = raw as f64,
        _ => {}
    }
}

/// The engine's settings from a channel's values.
pub fn settings_of(kind: DrumKind, model: &[f32]) -> Settings {
    let mut s = Settings::default();
    for i in 0..PARAM_COUNT {
        let d = default_value(kind, i);
        if !d.is_finite() {
            continue;
        }
        let v = if i < model.len() && model[i].is_finite() { model[i] } else { d };
        apply_value(kind, &mut s, i, v);
    }
    s
}

/// The engine's name as LYNX shows it.
pub fn drum_name(kind: DrumKind) -> &'static str {
    match kind {
        DrumKind::Kick => "Kick",
        DrumKind::Snare => "Snare",
        DrumKind::Clap => "Clap",
        DrumKind::Hat => "Hat",
    }
}

// ------------------------------------------------------------------------------------------------------------
// The engine (core/Instruments.cpp's DrumInstrument)

const TWO_PI: f64 = TAU;

/// Cheap, deterministic white noise (xorshift), identical on every platform (`Instruments.h`'s `Noise`).
#[derive(Clone)]
struct Noise {
    state: u32,
}

impl Noise {
    fn new() -> Self {
        Self { state: 0x1234_5678 }
    }

    fn next(&mut self) -> f32 {
        let mut s = self.state;
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        self.state = s;
        (s as i32) as f32 * (1.0 / 2147483648.0)
    }
}

/// Per-sample factor for an exponential decay that drops 60 dB in `seconds`.
fn decay_coefficient(seconds: f64, sample_rate: f64) -> f32 {
    (0.001f64.ln() / (seconds * sample_rate)).exp() as f32
}

/// Per-voice pan gains (constant power, 1 at center).
fn voice_pan(pan: f32, left: &mut f32, right: &mut f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * PI;
    *left = angle.cos() * 1.41421356;
    *right = angle.sin() * 1.41421356;
}

#[derive(Clone, Copy, Default)]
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

impl DrumVoice {
    fn new() -> Self {
        Self { pan_l: 1.0, pan_r: 1.0, pitch_ratio: 1.0, ..Default::default() }
    }
}

/// The four-voice drum engine: `prepare`, `configure`, `note_on`, `render`.
pub struct DrumEngine {
    kind: DrumKind,
    sample_rate: f64,
    decay: f32,
    pitch_decay: f64,
    settings: Settings,
    sweep_hz: f64,
    burst_ms: f64,
    values: [f32; PARAM_COUNT],
    version: u32,
    taken: u32,
    voices: [DrumVoice; 4],
    noise: Noise,
    next_pan: f32,
    next_cents: f32,
}

impl DrumEngine {
    pub fn new(kind: DrumKind) -> Self {
        let mut values = [0.0f32; PARAM_COUNT];
        for (i, v) in values.iter_mut().enumerate() {
            *v = default_value(kind, i);
        }
        Self {
            kind,
            sample_rate: 44100.0,
            decay: 0.999,
            pitch_decay: 0.999,
            settings: Settings::default(),
            sweep_hz: 110.0,
            burst_ms: 30.0,
            values,
            version: 1,
            taken: 0,
            voices: [DrumVoice::new(); 4],
            noise: Noise::new(),
            next_pan: 0.0,
            next_cents: 0.0,
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        self.taken = 0; // (the coefficients follow the new rate)
        self.take();
        self.all_notes_off();
    }

    /// The channel's values (a `ChannelDef`'s modelParams in the C++).
    pub fn configure(&mut self, model: &[f32]) {
        let mut changed = false;
        for i in 0..PARAM_COUNT {
            let d = default_value(self.kind, i);
            if !d.is_finite() {
                continue;
            }
            let v = value(model, self.kind, i);
            if self.values[i] != v {
                self.values[i] = v;
                changed = true;
            }
        }
        if changed {
            self.version = self.version.wrapping_add(1);
        }
    }

    /// Automation: 0…1 over the parameter's range.
    pub fn set_parameter(&mut self, index: usize, value01: f32) {
        let Some(p) = param_of(self.kind, index) else { return };
        if !value01.is_finite() {
            return;
        }
        self.values[index] = p.raw(value01);
        self.version = self.version.wrapping_add(1);
    }

    pub fn note_on(&mut self, velocity: f32) {
        self.take();
        // Steals the oldest voice if all are busy.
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
        let v = &mut self.voices[target];
        *v = DrumVoice::new();
        v.active = true;
        v.level = 1.0;
        v.velocity = velocity;
        v.pitch_env = 1.0;
        if self.next_pan != 0.0 {
            voice_pan(self.next_pan, &mut v.pan_l, &mut v.pan_r);
        }
        if self.next_cents != 0.0 {
            v.pitch_ratio = 2.0f64.powf(self.next_cents as f64 / 1200.0);
        }
        self.next_pan = 0.0;
        self.next_cents = 0.0;
    }

    /// The note's pan and fine pitch for the next hit (issue #63).
    pub fn set_next_note_expression(&mut self, pan: f32, cents: f32) {
        self.next_pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
        self.next_cents = if cents.is_finite() { cents.clamp(-4800.0, 4800.0) } else { 0.0 };
    }

    pub fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.active = false;
        }
    }

    pub fn idle(&self) -> bool {
        self.voices.iter().all(|v| !v.active)
    }

    /// Adds the voices into `left`/`right` (the caller clears them first, as the rack does).
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32], gl: f32, gr: f32) {
        self.take();
        let level = self.settings.level;
        for vi in 0..self.voices.len() {
            if !self.voices[vi].active {
                continue;
            }
            for i in 0..left.len() {
                let s = self.next_sample(vi) * self.voices[vi].velocity * level;
                left[i] += s * gl * self.voices[vi].pan_l;
                right[i] += s * gr * self.voices[vi].pan_r;
            }
            if self.voices[vi].level < 0.0005 {
                self.voices[vi].active = false;
            }
        }
    }

    fn next_sample(&mut self, vi: usize) -> f32 {
        // (split borrow: the sample needs both the voice and the noise generator)
        let kind = self.kind;
        let sample_rate = self.sample_rate;
        let settings = self.settings;
        let decay = self.decay;
        let pitch_decay = self.pitch_decay;
        let sweep_hz = self.sweep_hz;
        let burst_ms = self.burst_ms;
        let noise = &mut self.noise;
        let v = &mut self.voices[vi];
        let mut out = 0.0f32;
        match kind {
            DrumKind::Kick => {
                let hz = (settings.min_hz + sweep_hz * v.pitch_env) * v.pitch_ratio;
                v.phase += TWO_PI * hz / sample_rate;
                out = (v.phase.sin() as f32) * v.level;
            }
            DrumKind::Snare => {
                let hz = (settings.min_hz + sweep_hz * v.pitch_env) * v.pitch_ratio;
                v.phase += TWO_PI * hz / sample_rate;
                let tone = (v.phase.sin() as f32) * (v.pitch_env as f32);
                let n = noise.next();
                let noise = high_pass(v, settings.high_pass, n);
                out = (settings.body * tone + settings.snap * noise) * v.level;
            }
            DrumKind::Hat => {
                let n = noise.next();
                out = 0.8 * high_pass(v, settings.high_pass, n) * v.level;
            }
            DrumKind::Clap => {
                // A few short snaps (Snaps, Spread ms apart) followed by a tail.
                let ms = v.age as f64 * 1000.0 / sample_rate;
                let burst = if ms < burst_ms { (-(ms % settings.spread_ms) / 2.0).exp() as f32 } else { 1.0 };
                let n = noise.next();
                out = 0.8 * band_pass(v, settings.high_pass, n) * v.level * burst;
            }
        }
        v.level *= decay;
        v.pitch_env *= pitch_decay;
        v.age += 1;
        out
    }

    fn take(&mut self) {
        let now = self.version;
        if now == self.taken {
            return;
        }
        self.taken = now;
        let mut settings = self.settings;
        for i in 0..PARAM_COUNT {
            apply_value(self.kind, &mut settings, i, self.values[i]);
        }
        self.settings = settings;
        self.decay = decay_coefficient(settings.amp_decay_ms / 1000.0, self.sample_rate);
        self.pitch_decay = decay_coefficient(settings.pitch_decay_ms / 1000.0, self.sample_rate) as f64;
        self.sweep_hz = settings.max_hz - settings.min_hz;
        self.burst_ms = settings.snaps as f64 * settings.spread_ms;
    }
}

/// Simple 1st-order high-pass (difference), good enough for cymbal noise.
fn high_pass(v: &mut DrumVoice, coefficient: f32, x: f32) -> f32 {
    let y = coefficient * (v.filter_state + x - v.last_noise);
    v.last_noise = x;
    v.filter_state = y;
    y
}

/// Cheap band-pass: high-pass followed by a two-point average.
fn band_pass(v: &mut DrumVoice, coefficient: f32, x: f32) -> f32 {
    let hp = high_pass(v, coefficient, x);
    let y = 0.5 * (hp + v.last_high_pass);
    v.last_high_pass = hp;
    y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_ranges_and_storage() {
        assert_eq!(params(DrumKind::Kick).len(), 5);
        assert_eq!(params(DrumKind::Snare).len(), 8);
        assert_eq!(params(DrumKind::Clap).len(), 5);
        assert_eq!(params(DrumKind::Hat).len(), 3);
        for kind in DrumKind::ALL {
            let mut model: Vec<f32> = Vec::new();
            let mut previous: Option<usize> = None;
            for p in params(kind) {
                assert!(previous.is_none_or(|q| p.index > q));
                assert!(p.index < PARAM_COUNT);
                previous = Some(p.index);
                let d = default_value(kind, p.index);
                assert!(d.is_finite() && d >= p.low && d <= p.high);
                // empty values read as the defaults
                assert_eq!(value(&model, kind, p.index), d);
            }
            for p in params(kind) {
                assert!(set_value(&mut model, kind, p.index, p.high * 10.0));
                assert_eq!(value(&model, kind, p.index), p.high);
            }
            assert_eq!(model.len(), PARAM_COUNT);
            // a parameter the drum doesn't have is refused
            for i in 0..PARAM_COUNT {
                if !default_value(kind, i).is_finite() {
                    assert!(!set_value(&mut model, kind, i, 1.0));
                }
            }
        }
        let s = settings_of(DrumKind::Snare, &[]);
        assert_eq!(s.max_hz - s.min_hz, 60.0);
        assert_eq!(s.min_hz, 180.0);
        assert_eq!(s.amp_decay_ms / 1000.0, 0.22);
        assert_eq!(s.pitch_decay_ms / 1000.0, 0.03);
        assert_eq!(s.body, 0.5);
        assert_eq!(s.snap, 0.7);
        assert_eq!(s.high_pass, 0.85);
        assert_eq!(s.level, 1.0);
        let k = settings_of(DrumKind::Kick, &[]);
        assert_eq!(k.max_hz - k.min_hz, 110.0);
        assert_eq!(k.min_hz, 45.0);
        assert_eq!(k.amp_decay_ms / 1000.0, 0.45);
        assert_eq!(k.pitch_decay_ms / 1000.0, 0.08);
        let c = settings_of(DrumKind::Clap, &[]);
        assert_eq!(c.snaps as f64 * c.spread_ms, 30.0);
        assert_eq!(c.spread_ms, 10.0);
        assert_eq!(c.amp_decay_ms / 1000.0, 0.3);
        assert_eq!(settings_of(DrumKind::Hat, &[]).amp_decay_ms / 1000.0, 0.06);
    }

    // ---- the pre-round-190sy engine, kept verbatim from tests/LynxDrums190syTests.inc

    #[derive(Clone, Copy)]
    struct OldVoice {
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

    impl Default for OldVoice {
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

    fn old_decay_coefficient(seconds: f64, sample_rate: f64) -> f32 {
        (0.001f64.ln() / (seconds * sample_rate)).exp() as f32
    }

    fn old_voice_pan(pan: f32, left: &mut f32, right: &mut f32) {
        let angle = (pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * PI;
        *left = angle.cos() * 1.41421356;
        *right = angle.sin() * 1.41421356;
    }

    struct OldDrum {
        kind: DrumKind,
        sample_rate: f64,
        decay: f32,
        pitch_decay: f64,
        voices: [OldVoice; 4],
        noise: Noise,
        next_pan: f32,
        next_cents: f32,
    }

    impl OldDrum {
        fn new(kind: DrumKind) -> Self {
            Self {
                kind,
                sample_rate: 44100.0,
                decay: 0.999,
                pitch_decay: 0.999,
                voices: [OldVoice::default(); 4],
                noise: Noise::new(),
                next_pan: 0.0,
                next_cents: 0.0,
            }
        }

        fn prepare(&mut self, sr: f64) {
            self.sample_rate = sr;
            let decay_seconds = match self.kind {
                DrumKind::Kick => 0.45,
                DrumKind::Snare => 0.22,
                DrumKind::Clap => 0.30,
                DrumKind::Hat => 0.06,
            };
            self.decay = old_decay_coefficient(decay_seconds, sr);
            self.pitch_decay = old_decay_coefficient(if self.kind == DrumKind::Kick { 0.08 } else { 0.03 }, sr) as f64;
            for v in &mut self.voices {
                v.active = false;
            }
        }

        fn note_on(&mut self, velocity: f32) {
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
            let v = &mut self.voices[target];
            *v = OldVoice::default();
            v.active = true;
            v.level = 1.0;
            v.velocity = velocity;
            v.pitch_env = 1.0;
            if self.next_pan != 0.0 {
                old_voice_pan(self.next_pan, &mut v.pan_l, &mut v.pan_r);
            }
            if self.next_cents != 0.0 {
                v.pitch_ratio = 2.0f64.powf(self.next_cents as f64 / 1200.0);
            }
            self.next_pan = 0.0;
            self.next_cents = 0.0;
        }

        fn set_next_note_expression(&mut self, pan: f32, cents: f32) {
            self.next_pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
            self.next_cents = if cents.is_finite() { cents.clamp(-4800.0, 4800.0) } else { 0.0 };
        }

        fn render(&mut self, left: &mut [f32], right: &mut [f32], gl: f32, gr: f32) {
            for vi in 0..4 {
                if !self.voices[vi].active {
                    continue;
                }
                for i in 0..left.len() {
                    let s = self.next_sample(vi) * self.voices[vi].velocity;
                    left[i] += s * gl * self.voices[vi].pan_l;
                    right[i] += s * gr * self.voices[vi].pan_r;
                }
                if self.voices[vi].level < 0.0005 {
                    self.voices[vi].active = false;
                }
            }
        }

        fn next_sample(&mut self, vi: usize) -> f32 {
            let kind = self.kind;
            let sample_rate = self.sample_rate;
            let decay = self.decay;
            let pitch_decay = self.pitch_decay;
            let noise = &mut self.noise;
            let v = &mut self.voices[vi];
            let mut out = 0.0f32;
            match kind {
                DrumKind::Kick => {
                    let hz = (45.0 + 110.0 * v.pitch_env) * v.pitch_ratio;
                    v.phase += TWO_PI * hz / sample_rate;
                    out = (v.phase.sin() as f32) * v.level;
                }
                DrumKind::Snare => {
                    let hz = (180.0 + 60.0 * v.pitch_env) * v.pitch_ratio;
                    v.phase += TWO_PI * hz / sample_rate;
                    let tone = (v.phase.sin() as f32) * (v.pitch_env as f32);
                    let n = noise.next();
                    let noise = old_high_pass(v, n);
                    out = (0.5 * tone + 0.7 * noise) * v.level;
                }
                DrumKind::Hat => {
                    let n = noise.next();
                    out = 0.8 * old_high_pass(v, n) * v.level;
                }
                DrumKind::Clap => {
                    let ms = v.age as f64 * 1000.0 / sample_rate;
                    let burst = if ms < 30.0 { (-(ms % 10.0) / 2.0).exp() as f32 } else { 1.0 };
                    let n = noise.next();
                    out = 0.8 * old_band_pass(v, n) * v.level * burst;
                }
            }
            v.level *= decay;
            v.pitch_env *= pitch_decay;
            v.age += 1;
            out
        }
    }

    fn old_high_pass(v: &mut OldVoice, x: f32) -> f32 {
        let y = 0.85 * (v.filter_state + x - v.last_noise);
        v.last_noise = x;
        v.filter_state = y;
        y
    }

    fn old_band_pass(v: &mut OldVoice, x: f32) -> f32 {
        let hp = old_high_pass(v, x);
        let y = 0.5 * (hp + v.last_high_pass);
        v.last_high_pass = hp;
        y
    }

    #[derive(Clone, Copy)]
    struct Hit {
        at: usize,
        velocity: f32,
        pan: f32,
        cents: f32,
    }

    fn hits() -> &'static [Hit] {
        &[
            Hit { at: 0, velocity: 1.0, pan: 0.0, cents: 0.0 },
            Hit { at: 3000, velocity: 0.6, pan: 0.0, cents: 0.0 },
            Hit { at: 3100, velocity: 0.8, pan: -0.5, cents: 0.0 },
            Hit { at: 9000, velocity: 0.9, pan: 0.3, cents: 250.0 },
            Hit { at: 9050, velocity: 0.4, pan: 0.0, cents: -700.0 },
            Hit { at: 9100, velocity: 1.0, pan: 0.0, cents: 0.0 },
            Hit { at: 9150, velocity: 0.7, pan: 1.0, cents: 0.0 },
            Hit { at: 30000, velocity: 1.0, pan: 0.0, cents: 0.0 },
        ]
    }

    fn render_with<Play: FnMut(&Hit), Render: FnMut(&mut [f32], &mut [f32])>(length: usize, block: usize, mut play: Play, mut render: Render) -> Vec<f32> {
        let mut out = vec![0.0f32; length * 2];
        let mut l = vec![0.0f32; block];
        let mut r = vec![0.0f32; block];
        let mut next = 0usize;
        let mut pos = 0usize;
        while pos < length {
            let n = block.min(length - pos);
            while next < hits().len() && hits()[next].at < pos + n {
                play(&hits()[next]);
                next += 1;
            }
            l.fill(0.0);
            r.fill(0.0);
            render(&mut l, &mut r);
            for i in 0..n {
                out[2 * (pos + i)] = l[i];
                out[2 * (pos + i) + 1] = r[i];
            }
            pos += block;
        }
        out
    }

    fn old_render(kind: DrumKind, rate: f64, length: usize, block: usize) -> Vec<f32> {
        let mut d = OldDrum::new(kind);
        d.prepare(rate);
        let d = std::cell::RefCell::new(d);
        render_with(
            length,
            block,
            |h| {
                let mut d = d.borrow_mut();
                d.set_next_note_expression(h.pan, h.cents);
                d.note_on(h.velocity);
            },
            |l, r| d.borrow_mut().render(l, r, 0.8, 0.7),
        )
    }

    fn new_render(kind: DrumKind, rate: f64, length: usize, block: usize, mode: u8, model: Option<&[f32]>) -> Vec<f32> {
        let mut d = DrumEngine::new(kind);
        let empty: Vec<f32> = Vec::new();
        let mut configured = empty;
        if mode == 2 {
            for p in params(kind) {
                set_value(&mut configured, kind, p.index, default_value(kind, p.index));
            }
        }
        if mode >= 1 {
            d.configure(model.unwrap_or(&configured));
        }
        d.prepare(rate);
        let d = std::cell::RefCell::new(d);
        render_with(
            length,
            block,
            |h| {
                let mut d = d.borrow_mut();
                d.set_next_note_expression(h.pan, h.cents);
                d.note_on(h.velocity);
            },
            |l, r| d.borrow_mut().render(l, r, 0.8, 0.7),
        )
    }

    fn bit_identical(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
    }

    fn energy(a: &[f32], from: usize, to: usize) -> f64 {
        a[from..to.min(a.len())].iter().map(|&x| x as f64 * x as f64).sum()
    }

    #[test]
    fn defaults_render_bit_identical_to_the_old_engine() {
        for kind in DrumKind::ALL {
            for rate in [44100.0, 48000.0, 96000.0] {
                for block in [64usize, 512] {
                    let old = old_render(kind, rate, 48000, block);
                    assert!(energy(&old, 0, old.len()) > 1.0);
                    for mode in 0..=2u8 {
                        let now = new_render(kind, rate, 48000, block, mode, None);
                        assert!(bit_identical(&old, &now), "{} rate {} block {} mode {}", drum_name(kind), rate, block, mode);
                    }
                }
            }
        }
    }

    #[test]
    fn parameters_change_the_sound() {
        for kind in DrumKind::ALL {
            let base = new_render(kind, 44100.0, 30000, 256, 1, None);
            for p in params(kind) {
                let mut model: Vec<f32> = Vec::new();
                let d = default_value(kind, p.index);
                set_value(&mut model, kind, p.index, if (d - p.high).abs() > (d - p.low).abs() { p.high } else { p.low });
                let moved = new_render(kind, 44100.0, 30000, 256, 1, Some(&model));
                assert!(!bit_identical(&base, &moved), "{}: {} changes nothing", drum_name(kind), p.name);
            }
            let mut silent: Vec<f32> = Vec::new();
            set_value(&mut silent, kind, param::LEVEL, 0.0);
            assert_eq!(energy(&new_render(kind, 44100.0, 30000, 256, 1, Some(&silent)), 0, 60000), 0.0);
            let mut longer: Vec<f32> = Vec::new();
            set_value(&mut longer, kind, param::AMP_DECAY, default_value(kind, param::AMP_DECAY) * 3.0);
            let tail_long = energy(&new_render(kind, 44100.0, 3000, 256, 1, Some(&longer)), 2 * 2205, 2 * 3000);
            let tail_short = energy(&new_render(kind, 44100.0, 3000, 256, 1, None), 2 * 2205, 2 * 3000);
            assert!(tail_long > tail_short, "{}: a longer decay rings longer", drum_name(kind));
        }
    }

    #[test]
    fn automation_moves_the_engine_live() {
        let mut kick = DrumEngine::new(DrumKind::Kick);
        kick.prepare(44100.0);
        kick.note_on(1.0);
        let mut l = vec![0.0f32; 256];
        let mut r = vec![0.0f32; 256];
        kick.render(&mut l, &mut r, 1.0, 1.0);
        kick.set_parameter(param::LEVEL, 0.0);
        l.fill(0.0);
        kick.render(&mut l, &mut r, 1.0, 1.0);
        assert!(l.iter().all(|&v| v == 0.0));
        kick.set_parameter(param::SNAPS, 1.0); // (not a kick parameter: ignored)
        kick.set_parameter(param::LEVEL, 0.5);
        l.fill(0.0);
        kick.render(&mut l, &mut r, 1.0, 1.0);
        assert!(l.iter().any(|&v| v != 0.0));
    }
}
