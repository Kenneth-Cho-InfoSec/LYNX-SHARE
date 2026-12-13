//! Port of `src/core/Instruments.h` / `Instruments.cpp`, in slices: the global rendering switches, the per-thread
//! host offsets, the sampler's gain law, the clip fade law, and the shared synth/sampler building blocks
//! (`ModCoefficients`, `LfoCoefficients`, `SvfCoefficients`, `voicePan`, `decayCoefficient`, `midiToHz`) plus the
//! `makeInstrument` dispatch classification.
//!
//! Boundary: the full sampler/synth/plugin/VFX engine classes (`SamplerInstrument`, `SynthInstrument`,
//! `DrumInstrument`'s render loop, `VfxInstrument`'s processor) still live in their own crates / future slices;
//! here only the engine-independent laws they all share are ported, with their exact arithmetic.

use std::sync::atomic::{AtomicBool, Ordering};

use lynx_core::song::clipops;
use lynx_core::song::{ChannelLfo, InstrumentKind, ModEnvelope, PPQ};

static SYNTH_LANES: AtomicBool = AtomicBool::new(false);
static OFFLINE_RENDERING: AtomicBool = AtomicBool::new(false);
static RENDER_IN_PROGRESS: AtomicBool = AtomicBool::new(false);
static HQ_ALL: AtomicBool = AtomicBool::new(false);
static SAMPLE_ACCURATE: AtomicBool = AtomicBool::new(true);

pub fn set_synth_voice_lanes(on: bool) {
    SYNTH_LANES.store(on, Ordering::Relaxed);
}
pub fn synth_voice_lanes() -> bool {
    SYNTH_LANES.load(Ordering::Relaxed)
}
pub fn set_offline_rendering(on: bool) {
    OFFLINE_RENDERING.store(on, Ordering::Relaxed);
}
pub fn offline_rendering() -> bool {
    OFFLINE_RENDERING.load(Ordering::Relaxed)
}
pub fn set_render_in_progress(on: bool) {
    RENDER_IN_PROGRESS.store(on, Ordering::Relaxed);
}
pub fn render_in_progress() -> bool {
    RENDER_IN_PROGRESS.load(Ordering::Relaxed)
}
pub fn set_hq_for_all_plugins(on: bool) {
    HQ_ALL.store(on, Ordering::Relaxed);
}
pub fn hq_for_all_plugins() -> bool {
    HQ_ALL.load(Ordering::Relaxed)
}
pub fn set_sample_accurate_automation(on: bool) {
    SAMPLE_ACCURATE.store(on, Ordering::Relaxed);
}
pub fn sample_accurate_automation() -> bool {
    SAMPLE_ACCURATE.load(Ordering::Relaxed)
}

thread_local! {
    static HOST_BLOCK_OFFSET: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    // issue #356: the host's latency shift
    static HOST_LATENCY_SHIFT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

pub fn set_host_block_offset(samples: i32) {
    HOST_BLOCK_OFFSET.with(|v| v.set(samples));
}
pub fn host_block_offset() -> i32 {
    HOST_BLOCK_OFFSET.with(|v| v.get())
}
pub fn set_host_latency_shift(samples: i32) {
    HOST_LATENCY_SHIFT.with(|v| v.set(samples));
}
pub fn host_latency_shift() -> i32 {
    HOST_LATENCY_SHIFT.with(|v| v.get())
}

/// FL's sampler gain: `db` clamped to ±24 dB, 0 dB (and any non-finite value) exactly unity.
pub fn sampler_gain(db: f32) -> f32 {
    if !db.is_finite() || db == 0.0 {
        return 1.0;
    }
    10.0f64.powf(db.clamp(-24.0, 24.0) as f64 / 20.0) as f32
}

// --- clip fades (Instruments.cpp `clipFadeGainOf` / `audioClipUnity`) ------------------------------------------------

/// An audio clip voice's fade gain at its position: FL's S curve (shape bits), with its tension, or straight fades.
/// A comp crossfade (shape bits 3/4) is the equal-power curve, which wins over the others and has no tension.
pub fn clip_fade_gain(
    elapsed: f32,
    remaining: f32,
    fade_in: f32,
    fade_out: f32,
    shape: u8,
    in_tension: f32,
    out_tension: f32,
) -> f32 {
    let mut gain = 1.0f32;
    if fade_in > 0.0 && elapsed < fade_in && (shape & 8) != 0 {
        gain *= clipops::equal_power_curve(elapsed / fade_in);
    } else if fade_in > 0.0 && elapsed < fade_in {
        let y = if (shape & 1) != 0 {
            clipops::crossfade_curve((elapsed + 1.0) / (fade_in + 1.0))
        } else {
            elapsed / fade_in
        };
        gain *= if in_tension != 0.0 { clipops::fade_tension_curve(y, in_tension) } else { y };
    }
    if fade_out > 0.0 && remaining < fade_out && (shape & 16) != 0 {
        gain *= clipops::equal_power_curve(remaining.max(0.0) / fade_out);
    } else if fade_out > 0.0 && remaining < fade_out {
        let y = if (shape & 2) != 0 {
            clipops::crossfade_curve(remaining.max(0.0) / (fade_out + 1.0))
        } else {
            remaining.max(0.0) / fade_out
        };
        gain *= if out_tension != 0.0 { clipops::fade_tension_curve(y, out_tension) } else { y };
    }
    gain
}

/// 1 / channelGain at FL's default channel volume (10000 of 12800): an audio clip plays its file at unity there.
/// `channelGain(v) = (11^v - 1) / 10` (Song.cpp), clamped to 0..1.
pub fn audio_clip_unity() -> f32 {
    let v = (10000.0f32 / 12800.0f32).clamp(0.0, 1.0);
    1.0 / ((11.0f32.powf(v) - 1.0) / 10.0)
}

// --- shared synth/sampler laws ----------------------------------------------------------------------------------------

/// Per-sample factor for an exponential decay that drops 60 dB in `seconds`.
pub fn decay_coefficient(seconds: f64, sample_rate: f64) -> f32 {
    (0.001f64.ln() / (seconds * sample_rate)).exp() as f32
}

/// MIDI key to Hz (A4 = key 69 = 440 Hz).
pub fn midi_to_hz(key: i32) -> f64 {
    440.0 * 2.0f64.powf((key - 69) as f64 / 12.0)
}

/// A note's own pan gains (`Instruments.cpp` `voicePan`, issue #63): constant-power, unity at centre.
pub fn voice_pan(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * std::f32::consts::PI;
    (angle.cos() * 1.41421356, angle.sin() * 1.41421356)
}

// --- ModEnvelope coefficients (Instruments.cpp `ModCoefficients` / `ModState`) ----------------------------------------

/// One voice's modulation-envelope state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModState {
    pub level: f32,
    pub release_step: f32, // fixed on note release: from the current level down to 0
    pub stage: i32,
    pub held: i32,
    pub block_left: i32, // Toxic shape: samples left in the current 128-sample block
    pub elapsed: f64,
    pub target: f32,
    pub coefficient: f32,
}

/// The per-sample steps of a `ModEnvelope` at a sample rate. Shape 1 is the Toxic Biohazard law.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModCoefficients {
    pub active: bool,
    pub toxic: bool,
    pub amount: f32,
    pub attack_step: f32,
    pub decay_step: f32,
    pub release_per_level: f32,
    pub sustain: f32,
    pub toxic_attack: f32,
    pub toxic_decay: f32,
    pub toxic_release: f32,
    pub hold_samples: i32,
}

impl ModCoefficients {
    pub fn make(e: &ModEnvelope, sample_rate: f64) -> Self {
        let mut c = Self { active: e.amount != 0.0, amount: e.amount, ..Default::default() };
        if e.shape == 1 {
            // REA_rodada33: times in seconds (floor 0.001), sustain level as is
            let seconds = |t: f32| t.max(0.001);
            c.toxic = true;
            c.attack_step = seconds(e.attack); // the attack stage lasts while elapsed < A
            c.sustain = e.sustain;
            c.toxic_attack = (8.82 / (seconds(e.attack) as f64 * 39.441975 * sample_rate)) as f32;
            c.toxic_decay = (8.82 / (seconds(e.decay) as f64 * sample_rate)) as f32;
            c.toxic_release = (8.82 / (seconds(e.release) as f64 * sample_rate)) as f32;
            return c;
        }
        c.attack_step = (1.0 / (0.0005f64.max(e.attack as f64) * sample_rate)) as f32;
        c.hold_samples = (e.hold.max(0.0) as f64 * sample_rate) as i32;
        c.sustain = e.sustain.clamp(0.0, 1.0);
        c.decay_step = ((1.0 - c.sustain as f64) / (0.0005f64.max(e.decay as f64) * sample_rate)) as f32;
        c.release_per_level = (1.0 / (0.002f64.max(e.release as f64) * sample_rate)) as f32;
        c
    }

    pub fn advance(&self, m: &mut ModState) {
        if self.toxic {
            m.block_left -= 1;
            if m.block_left < 0 {
                m.block_left = 127;
                if m.stage == 4 {
                    m.target = 0.0;
                    m.coefficient = self.toxic_release;
                } else if (self.attack_step as f64) <= m.elapsed {
                    m.target = self.sustain + 1.0e-7;
                    m.coefficient = self.toxic_decay;
                } else {
                    m.target = 5.0;
                    m.coefficient = self.toxic_attack;
                }
                m.elapsed += 128.0 / 44100.0;
            }
            m.level = ((m.target - m.level) * m.coefficient + m.level).min(1.0);
            return;
        }
        match m.stage {
            0 => {
                m.level += self.attack_step;
                if m.level >= 1.0 {
                    m.level = 1.0;
                    m.stage = 1;
                }
            }
            1 => {
                m.held += 1;
                if m.held >= self.hold_samples {
                    m.stage = 2;
                }
            }
            2 => {
                m.level -= self.decay_step;
                if m.level <= self.sustain {
                    m.level = self.sustain;
                    m.stage = 3;
                }
            }
            3 => {}
            _ => {
                m.level = (m.level - m.release_step).max(0.0);
            }
        }
    }

    pub fn release(&self, m: &mut ModState) {
        m.stage = 4;
        m.release_step = m.level * self.release_per_level;
    }
}

// --- channel LFO (Instruments.cpp `LfoCoefficients` / `LfoState`) -----------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LfoState {
    pub phase: f64,
    pub fade: f32,
    pub delay_left: f64, // samples
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LfoCoefficients {
    pub active: bool,
    pub amount: f32,
    pub increment: f64, // cycles per sample
    pub delay_samples: f64,
    pub fade_step: f32, // per sample
    pub shape: i32,
    pub global: bool,
    pub cycles_per_tick: f64, // global: phase = song position (ticks) x this
}

impl LfoCoefficients {
    pub fn make(l: &ChannelLfo, sample_rate: f64, bpm: f64) -> Self {
        let mut c = Self { active: l.amount != 0.0, amount: l.amount, ..Default::default() };
        let unit = if l.sync { 60.0 / bpm.max(1.0) } else { 1.0 }; // beats -> seconds
        c.increment = 1.0 / (0.005f64.max(l.period as f64 * unit) * sample_rate);
        let time_unit = if l.seconds_timing { 1.0 } else { unit };
        c.delay_samples = (l.delay as f64 * time_unit * sample_rate).max(0.0);
        c.fade_step = if l.attack > 0.0 { (1.0 / (l.attack as f64 * time_unit * sample_rate)) as f32 } else { 1.0 };
        c.shape = l.shape.clamp(0, 2);
        c.global = l.global;
        let period_beats = if l.sync { (l.period as f64).max(0.005) } else { (l.period as f64).max(0.005) * bpm.max(1.0) / 60.0 };
        c.cycles_per_tick = 1.0 / (period_beats * PPQ as f64);
        c
    }

    pub fn start(&self, song_ticks: f64) -> LfoState {
        let mut s = LfoState { phase: 0.0, fade: if self.fade_step >= 1.0 { 1.0 } else { 0.0 }, delay_left: self.delay_samples };
        if self.global {
            s.phase = song_ticks * self.cycles_per_tick;
            s.phase -= s.phase.floor();
        }
        s
    }

    /// Advances `n` samples and returns the output (±1, fade-in already applied); 0 while the delay runs.
    pub fn tick(&self, s: &mut LfoState, n: i32) -> f32 {
        if s.delay_left > 0.0 {
            s.delay_left -= n as f64;
            return 0.0;
        }
        s.phase += self.increment * n as f64;
        s.phase -= s.phase.floor();
        s.fade = (s.fade + self.fade_step * n as f32).min(1.0);
        let p = s.phase;
        let value = match self.shape {
            1 => (if p < 0.25 { 4.0 * p } else if p < 0.75 { 2.0 - 4.0 * p } else { 4.0 * p - 4.0 }) as f32,
            2 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            _ => (6.283185307179586 * p).sin() as f32,
        };
        value * s.fade
    }
}

// --- TPT SVF + Toxic ladder (Instruments.cpp `SvfCoefficients`), shared by the synth and the sampler -----------------

/// The same filter gives all four responses (0 low-pass, 1 band-pass, 2 high-pass, 3 band-stop).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvfCoefficients {
    pub a1: f32,
    pub a2: f32,
    pub a3: f32,
    pub k: f32,
    pub mode: i32,
    pub ladder: bool,
    pub lp: f32,
    pub lk: f32,
    pub feedback: f32,
}

impl Default for SvfCoefficients {
    fn default() -> Self {
        Self { a1: 1.0, a2: 0.0, a3: 0.0, k: 2.0, mode: 0, ladder: false, lp: 0.0, lk: 0.0, feedback: 0.0 }
    }
}

impl SvfCoefficients {
    /// 4-pole ladder (Toxic Biohazard): modes 0..2 (LP/BP/HP).
    pub fn set_ladder(&mut self, cutoff_hz: f64, resonance: f32, sample_rate: f64, filter_mode: i32) {
        self.ladder = true;
        self.mode = filter_mode.clamp(0, 2);
        let fc = cutoff_hz.clamp(32.0, 16384.0 * sample_rate / 44100.0);
        let f = 2.0 * fc / sample_rate;
        let kk = 3.6 * f - 1.6 * f * f - 1.0;
        let p = (kk + 1.0) / 2.0;
        let u = ((fc.log2() - 5.0) / 9.0).clamp(0.0, 1.0);
        let r = 1.96 * (1.0 - u).powf(1.5)
            + 0.98 * (0.95 * ((1.0 - p) * 1.386249).exp() + if u > 0.7 { 8.0 / 9.0 * (u - 0.7) * (u - 0.7) } else { 0.0 });
        self.lp = p as f32;
        self.lk = kk as f32;
        self.feedback = (resonance.clamp(0.0, 1.0) as f64 * r) as f32;
    }

    /// State: s1..s4 and the previous input of each stage.
    pub fn process_ladder(&self, input: f32, st: &mut [f32; 8]) -> f32 {
        let mut v = input - self.feedback * st[3];
        let a = (v.abs() / 15.0).min(1.0);
        v *= 1.0 - 3.0 * a + 4.0 * a * a - 2.0 * a * a * a;
        let mut x = v;
        for i in 0..4 {
            let s = (x + st[i + 4]) * self.lp - self.lk * st[i];
            st[i + 4] = x;
            st[i] = s;
            x = s;
        }
        match self.mode {
            1 => st[2] - st[3],
            2 => v - st[3],
            _ => st[3],
        }
    }

    pub fn set(&mut self, cutoff_hz: f64, resonance: f32, sample_rate: f64, filter_mode: i32, use_ladder: bool) {
        if use_ladder {
            self.set_ladder(cutoff_hz, resonance, sample_rate, filter_mode);
            return;
        }
        self.ladder = false;
        let fc = cutoff_hz.clamp(20.0, sample_rate * 0.45);
        let g = (std::f64::consts::PI * fc / sample_rate).tan() as f32;
        self.k = 2.0 - 1.9 * resonance.clamp(0.0, 1.0); // 2 = no resonance
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
        self.mode = filter_mode.clamp(0, 3);
    }

    pub fn process(&self, input: f32, low: &mut f32, band: &mut f32) -> f32 {
        let v3 = input - *low;
        let v1 = self.a1 * *band + self.a2 * v3;
        let v2 = *low + self.a2 * *band + self.a3 * v3;
        *band = 2.0 * v1 - *band;
        *low = 2.0 * v2 - *low;
        match self.mode {
            1 => v1,
            2 => input - self.k * v1 - v2,
            3 => input - self.k * v1,
            _ => v2,
        }
    }
}

// --- makeInstrument dispatch (Instruments.cpp) ------------------------------------------------------------------------

/// Which engine `makeInstrument(kind, sample)` builds, without constructing it: the C++ factory's routing.
/// Plugin channels and the kinds whose engines live in other crates map to their named factory here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineKind {
    Controller,
    MidiOut,
    SilentMidi, // Layer: notes go to its children
    Dashboard,
    Voltage,
    Vfx,
    VideoPlayer,
    Sampler,
    AudioClip,
    Synth,
    Slicer, // Fruity Slicer: the sampler's voices on the slices
    Named,  // a named native factory (Sakura, Harmless, Sytrus, ...): `engine_name` carries it
    Drum,   // the fallback: DrumInstrument (kick/snare/hat/clap and anything unlisted)
}

impl EngineKind {
    pub fn of(kind: InstrumentKind) -> Self {
        use InstrumentKind::*;
        match kind {
            Controller => Self::Controller,
            MidiOut => Self::MidiOut,
            Layer => Self::SilentMidi,
            Dashboard => Self::Dashboard,
            Voltage => Self::Voltage,
            Vfx => Self::Vfx,
            Videoplayer => Self::VideoPlayer,
            Sampler => Self::Sampler,
            AudioClip => Self::AudioClip,
            Synth => Self::Synth,
            Fruityslicer => Self::Slicer,
            Sakura | Drumpad | Boobass | Drumsynth | Harmless | Sytrus | Harmor | Gms | Morphine | Ogun | Minisynth
            | Dx10 | Kepler | KeplerExo | Poizone | Fruitkick | Bassdrum | Toxic | Threeosc | Autogun | Transistorbass
            | Simsynth | Wasp | Fruitydance | Plucked | Beepmap | Sawer | Granulizer | Wavetraveller | Slicex | Fpc
            | PocketSuperSaw | Tetra | Helix | Braid | LynxModel | Drumaxx | Slayer | Directwave | Soundfont => Self::Named,
            Plugin | Patcher | Kick | Snare | Hat | Clap | Flkeys => Self::Drum,
        }
    }
}

/// The named factory's engine for a `Named` kind (the C++ `makeXInstrument` it calls); `None` for the others.
pub fn engine_name(kind: InstrumentKind) -> Option<&'static str> {
    use InstrumentKind::*;
    Some(match kind {
        Sakura => "sakura",
        Drumpad => "drumpad",
        Boobass => "boobass",
        Drumsynth => "drumsynth",
        Harmless => "harmless",
        Sytrus => "sytrus",
        Harmor => "harmor",
        Gms => "gms",
        Morphine => "morphine",
        Ogun => "ogun",
        Minisynth => "minisynth",
        Dx10 => "dx10",
        Kepler | KeplerExo => "kepler",
        Poizone => "poizone",
        Fruitkick => "fruitkick",
        Bassdrum => "bassdrum",
        Toxic => "toxic",
        Threeosc => "threeosc",
        Autogun => "autogun",
        Transistorbass => "transistorbass",
        Simsynth => "simsynth",
        Wasp => "wasp",
        Fruitydance => "fruitydance",
        Plucked => "plucked",
        Beepmap => "beepmap",
        Sawer => "sawer",
        Granulizer => "granulizer",
        Wavetraveller => "wavetraveller",
        Slicex => "slicex",
        Fpc => "fpc",
        PocketSuperSaw => "pocketSuperSaw",
        Tetra => "tetra",
        Helix => "helix",
        Braid => "braid",
        LynxModel => "lynxModel",
        Drumaxx => "drumaxx",
        Slayer => "slayer",
        Directwave => "directwave",
        Soundfont => "soundfont",
        _ => return None,
    })
}
