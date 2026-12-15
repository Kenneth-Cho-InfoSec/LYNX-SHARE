//! The generic `SynthInstrument` of `Instruments.cpp`: the polyphonic synth
//! voice base, its parameters, envelopes / LFOs and note processing.
//!
//! The C++ runs a scalar voice loop and an optional four-lane SIMD loop that it
//! documents as the same samples; here the scalar loop is the reference (as
//! `lynx_dsp::physmod::modal_bank` does for ModalBank). The spectral oscillator
//! (band-limited wavetables and the evolving spectrum) and Kepler's chorus are
//! ported here; the generic oscillator / filter / envelope behaviour is here.

use lynx_core::song::synthparams as synthparam;
use lynx_core::song::{ChannelDef, SynthSettings, Waveform};

use crate::instrument::{Instrument, NoteIdentity, Prop};
use crate::modulation::{LfoCoefficients, LfoState, ModCoefficients, ModState, SvfCoefficients};
use crate::noise::Noise;
use crate::voice::{decay_coefficient, midi_to_hz, voice_pan};

const VOICES: usize = 16;
const LFO_PITCH: usize = 3;
const LFO_CUTOFF: usize = 2;
const LFO_VOLUME: usize = 1;
const LFO_PAN: usize = 0;

/// `SynthVoice` (`Instruments.cpp`): `played` is the C++ `age` (samples
/// since the note start).
#[derive(Clone, Copy)]
struct Voice {
    pan_l: f32,
    pan_r: f32,
    glide_ratio: f64,
    glide_left: i32,
    active: bool,
    releasing: bool,
    key: i32,
    velocity: f32,
    level: f32, // envelope
    stage: i32, // 0 attack, 1 decay, 2 sustain, 3 release
    delta: f64, // phaseDelta of the fundamental
    phase: [f64; 3],
    low: f32,
    band: f32,
    low_r: f32,
    band_r: f32,
    ladder: [[f32; 8]; 2],
    mod_state: [ModState; 2], // filter, pitch
    lfo: [LfoState; 4],
    lfo_gain: f32,
    lfo_gain_step: f32,
    base_pan: f32,
    cents: f32,
    filter: SvfCoefficients, // this voice's (only with a modulated cutoff)
    pitch_mul: f64,
    fm_level: f32,
    sweep: f64,
    tone: [[f32; 2]; 2],
    control_countdown: i32,
    played: u64,
    note_id: u32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            pan_l: 1.0,
            pan_r: 1.0,
            glide_ratio: 1.0,
            glide_left: 0,
            active: false,
            releasing: false,
            key: 0,
            velocity: 0.0,
            level: 0.0,
            stage: 0,
            delta: 0.0,
            phase: [0.0; 3],
            low: 0.0,
            band: 0.0,
            low_r: 0.0,
            band_r: 0.0,
            ladder: [[0.0; 8]; 2],
            mod_state: [ModState::default(); 2],
            lfo: [LfoState::default(); 4],
            lfo_gain: 1.0,
            lfo_gain_step: 0.0,
            base_pan: 0.0,
            cents: 0.0,
            filter: SvfCoefficients::default(),
            pitch_mul: 1.0,
            fm_level: 1.0,
            sweep: 1.0,
            tone: [[0.0; 2]; 2],
            control_countdown: 0,
            played: 0,
            note_id: 0,
        }
    }
}

/// `Song.h` `adjustedCutoff`: the cutoff with the Mod X offset applied on its
/// 20 Hz · 1000^position travel. No offset = the value itself.
pub(crate) fn adjusted_cutoff(hz: f32, offset: f32) -> f32 {
    if offset == 0.0 {
        return hz;
    }
    let position = ((hz.max(1.0e-3) / 20.0).ln() / 1000.0f32.ln()).clamp(0.0, 1.0);
    20.0 * 1000.0f32.powf((position + offset).clamp(0.0, 1.0))
}

/// `Song.h` `adjustedResonance`.
pub(crate) fn adjusted_resonance(resonance: f32, offset: f32) -> f32 {
    if offset == 0.0 { resonance } else { (resonance + offset).clamp(0.0, 1.0) }
}

/// Sine of a 0..1 phase via a refined parabola (error < 0.1%), much cheaper than
/// `sin` (`Instruments.cpp` `fastSine`).
fn fast_sine(phase: f64) -> f32 {
    let x = ((if phase < 0.5 { phase } else { phase - 1.0 }) as f32) * 2.0;
    let y = 4.0 * x * (1.0 - x.abs());
    0.225 * (y * y.abs() - y) + y
}

/// Aliasing correction at discontinuities (`Instruments.cpp` `polyBlep`).
fn poly_blep(mut t: f64, dt: f64) -> f32 {
    if t < dt {
        t /= dt;
        return (t + t - t * t - 1.0) as f32;
    }
    if t > 1.0 - dt {
        t = (t - 1.0) / dt;
        return (t * t + t + t + 1.0) as f32;
    }
    0.0
}

// ---------------------------------------------------------------------------
// The spectral oscillator: band-limited wavetables of the spectrum (IFFT per
// level; level j holds harmonics <= 1024 >> j) and the evolving spectrum's
// frames (`Instruments.cpp` `fftInPlace`, `fillTables`, `updateFrames`,
// `buildWavetables`).

/// Samples per wavetable.
pub const WAVETABLE_SIZE: usize = 2048;
/// Number of band-limited levels.
pub const WAVETABLE_LEVELS: usize = 10;
/// Snapshots of an evolving spectrum.
pub const FRAME_COUNT: usize = 8;

/// One table per band-limited level, each `WAVETABLE_SIZE + 1` long
/// (the extra sample repeats the first, for linear interpolation).
pub type Tables = [[f32; WAVETABLE_SIZE + 1]; WAVETABLE_LEVELS];

fn empty_tables() -> Tables {
    std::array::from_fn(|_| [0.0; WAVETABLE_SIZE + 1])
}

#[derive(Clone, Copy, Default)]
struct Complex {
    re: f64,
    im: f64,
}

impl Complex {
    fn add(self, o: Self) -> Self {
        Self { re: self.re + o.re, im: self.im + o.im }
    }
    fn sub(self, o: Self) -> Self {
        Self { re: self.re - o.re, im: self.im - o.im }
    }
    fn mul(self, o: Self) -> Self {
        Self { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }
    fn conj(self) -> Self {
        Self { re: self.re, im: -self.im }
    }
    fn polar(r: f64, theta: f64) -> Self {
        Self { re: r * theta.cos(), im: r * theta.sin() }
    }
}

/// In-place complex radix-2 FFT.
fn fft_in_place(a: &mut [Complex], inverse: bool) {
    let n = a.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let sign = if inverse { 2.0 } else { -2.0 };
        let w = Complex::polar(1.0, sign * std::f64::consts::TAU / 2.0 / len as f64);
        let mut i = 0;
        while i < n {
            let mut wn = Complex { re: 1.0, im: 0.0 };
            for k in 0..len / 2 {
                let u = a[i + k];
                let v = a[i + k + len / 2].mul(wn);
                a[i + k] = u.add(v);
                a[i + k + len / 2] = u.sub(v);
                wn = wn.mul(w);
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Fills every level's table from the spectrum's amplitudes and phases.
fn fill_tables(tables: &mut Tables, amplitude: &[f32; 256], phase: &[f32; 256], bins: &mut [Complex]) {
    for level in 0..WAVETABLE_LEVELS {
        bins.fill(Complex::default());
        let top = 256.min(1024 >> level);
        for h in 1..=top {
            // a·sin(2π(h·t + φ)) = Im: coefficient −i·a/2·e^(i2πφ) at +h and its conjugate at −h
            let a = amplitude[h - 1] as f64 * (2.0 / std::f64::consts::PI); // 1/n saw = LYNX's ±1 saw
            let c = Complex::polar(a / 2.0, std::f64::consts::TAU * phase[h - 1] as f64 - std::f64::consts::TAU / 4.0);
            bins[h] = c;
            bins[WAVETABLE_SIZE - h] = c.conj();
        }
        fft_in_place(bins, true);
        let t = &mut tables[level];
        for i in 0..WAVETABLE_SIZE {
            t[i] = bins[i].re as f32;
        }
        t[WAVETABLE_SIZE] = t[0];
    }
}

/// Snapshots of an evolving spectrum: `count` tables sets at
/// `t_f = span·(f/(count − 1))²`.
struct Frames {
    count: usize,
    span: f64,
    tables: Vec<Tables>,
}

/// The spectral oscillator's state: the static wavetables and, when the
/// spectrum evolves, its frames.
///
/// The C++ hands the frames to the audio thread through atomics; this port's
/// instrument interface is single-threaded, so they are stored directly.
pub struct Spectral {
    wavetables: Tables,
    built_spectrum: [f32; 256],
    built_phase: [f32; 256],
    wavetables_built: bool,
    frames: Option<Frames>,
    evolving: bool,
    framed_spectrum: [f32; 256],
    framed_phase: [f32; 256],
    framed_decay: [f32; 256],
    framed_target: [f32; 256],
    bins: Vec<Complex>,
}

impl Default for Spectral {
    fn default() -> Self {
        Self {
            wavetables: empty_tables(),
            built_spectrum: [0.0; 256],
            built_phase: [0.0; 256],
            wavetables_built: false,
            frames: None,
            evolving: false,
            framed_spectrum: [0.0; 256],
            framed_phase: [0.0; 256],
            framed_decay: [0.0; 256],
            framed_target: [0.0; 256],
            bins: vec![Complex::default(); WAVETABLE_SIZE],
        }
    }
}

impl Spectral {
    /// Rebuilds the static tables when the spectrum changes.
    fn build_wavetables(&mut self, settings: &SynthSettings) {
        if self.wavetables_built && self.built_spectrum == settings.spectrum && self.built_phase == settings.spectrum_phase {
            return;
        }
        self.built_spectrum = settings.spectrum;
        self.built_phase = settings.spectrum_phase;
        self.wavetables_built = true;
        // split the borrow: the tables are written, the bins are scratch
        let mut tables = std::mem::replace(&mut self.wavetables, empty_tables());
        fill_tables(&mut tables, &settings.spectrum, &settings.spectrum_phase, &mut self.bins);
        self.wavetables = tables;
    }

    /// Builds the evolving spectrum's frames when they change (from
    /// `configure`, off the audio thread).
    fn update_frames(&mut self, settings: &SynthSettings) {
        let spectral = settings.osc.iter().any(|o| o.wave == Waveform::Spectral);
        let evolving = spectral && settings.spectrum_decay.iter().any(|&t| t > 0.0);
        let was_evolving = self.framed_decay.iter().any(|&t| t > 0.0);
        if !evolving && !was_evolving {
            return;
        }
        if evolving
            && self.framed_spectrum == settings.spectrum
            && self.framed_phase == settings.spectrum_phase
            && self.framed_decay == settings.spectrum_decay
            && self.framed_target == settings.spectrum_target
        {
            return;
        }
        self.framed_target = settings.spectrum_target;
        self.framed_spectrum = settings.spectrum;
        self.framed_phase = settings.spectrum_phase;
        self.framed_decay = if evolving { settings.spectrum_decay } else { [0.0; 256] };

        self.frames = if evolving {
            let span = settings
                .spectrum_decay
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max)
                .min(60.0) as f64;
            let mut tables = Vec::with_capacity(FRAME_COUNT);
            let mut bins = vec![Complex::default(); WAVETABLE_SIZE];
            for f in 0..FRAME_COUNT {
                let t = span * ((f as f64) / (FRAME_COUNT - 1) as f64).powi(2);
                let mut amplitude = settings.spectrum;
                for h in 0..amplitude.len() {
                    if settings.spectrum_decay[h] > 0.0 {
                        amplitude[h] = settings.spectrum_target[h]
                            + (amplitude[h] - settings.spectrum_target[h]) * 10.0f32.powf(-3.0 * t as f32 / settings.spectrum_decay[h]);
                    }
                }
                let mut frame = empty_tables();
                fill_tables(&mut frame, &amplitude, &settings.spectrum_phase, &mut bins);
                tables.push(frame);
            }
            Some(Frames { count: FRAME_COUNT, span, tables })
        } else {
            None
        };
        self.evolving = self.frames.as_ref().is_some_and(|f| f.count > 1);
    }

    /// The two frames around a note's age and the mix between them.
    fn frame_at(&self, age_seconds: f64) -> Option<(usize, usize, f32)> {
        let frames = self.frames.as_ref()?;
        if !self.evolving || frames.count < 2 || frames.span <= 0.0 {
            return None;
        }
        let count = frames.count as f64;
        let x = ((count - 1.0) * (age_seconds / frames.span).sqrt()).min(count - 1.0);
        let k = (x as usize).min(frames.count - 2);
        Some((k, k + 1, (x - k as f64) as f32))
    }

    /// One sample of the band-limited table, at the lowest level whose
    /// harmonics stay below Nyquist.
    fn sample(&self, phase: f64, dt: f64, age_seconds: f64) -> f32 {
        let mut level = 0usize;
        while level < WAVETABLE_LEVELS - 1 && (1024 >> level) as f64 * dt > 0.5 {
            level += 1;
        }
        let pos = phase * WAVETABLE_SIZE as f64;
        let i = (pos as usize).min(WAVETABLE_SIZE - 1);
        let f = (pos - i as f64) as f32;
        let read = |tables: &Tables| {
            let t = &tables[level];
            t[i] + f * (t[i + 1] - t[i])
        };
        if let Some((a, b, mix)) = self.frame_at(age_seconds) {
            let frames = self.frames.as_ref().unwrap();
            let first = read(&frames.tables[a]);
            return first + mix * (read(&frames.tables[b]) - first);
        }
        read(&self.wavetables)
    }
}

fn oscillator(wave: Waveform, phase: f64, dt: f64, noise: &mut Noise, spectral: &Spectral, age_seconds: f64) -> f32 {
    let p = phase.fract();
    let p = if p < 0.0 { p + 1.0 } else { p };
    match wave {
        Waveform::Sine => fast_sine(p),
        Waveform::Triangle => (if p < 0.5 { 4.0 * p - 1.0 } else { 3.0 - 4.0 * p }) as f32,
        Waveform::Saw => (2.0 * p - 1.0) as f32 - poly_blep(p, dt),
        Waveform::Square => {
            let mut s = if p < 0.5 { 1.0f32 } else { -1.0 };
            s += poly_blep(p, dt);
            s -= poly_blep(if p < 0.5 { p + 0.5 } else { p - 0.5 }, dt);
            s
        }
        Waveform::Noise => noise.next(),
        Waveform::Spectral => spectral.sample(p, dt, age_seconds),
    }
}

/// Kepler's chorus (`Instruments.cpp`): mono input -> high-pass (0.5 Hz) ->
/// two RBJ low-passes (7 kHz, Q 0.707) -> modulated delay line -> post low-pass.
#[derive(Clone)]
pub struct KeplerChorus {
    sample_rate: f64,
    smooth: f64,
    hp_b: f64,
    hp_a: f64,
    lp_b: f64,
    lp_a: f64,
    bq: [f64; 5],
    biquad: [[f64; 2]; 2],
    post: [[f64; 2]; 2],
    hp_x: f64,
    hp_y: f64,
    mix: f64,
    output_gain: f64,
    delay: [f64; 2],
    line: Vec<f32>,
    write: usize,
    phase: f32,
}

impl Default for KeplerChorus {
    fn default() -> Self {
        Self::new()
    }
}

impl KeplerChorus {
    const SIZE: usize = 32768;
    const MASK: usize = Self::SIZE - 1;

    pub fn new() -> Self {
        let mut c = Self {
            sample_rate: 44100.0,
            smooth: 0.001,
            hp_b: 1.0,
            hp_a: 0.0,
            lp_b: 0.5,
            lp_a: 0.0,
            bq: [0.0; 5],
            biquad: [[0.0; 2]; 2],
            post: [[0.0; 2]; 2],
            hp_x: 0.0,
            hp_y: 0.0,
            mix: 0.0,
            output_gain: 0.0,
            delay: [0.01, 0.01],
            line: vec![0.0; Self::SIZE],
            write: 0,
            phase: 0.0,
        };
        c.prepare(44100.0);
        c
    }

    pub fn prepare(&mut self, sr: f64) {
        let sr = sr.max(1.0);
        self.sample_rate = sr;
        self.smooth = 1.0 - 0.1f64.powf(20.0 / sr);
        let th = (std::f64::consts::PI * 0.5 / sr).tan();
        self.hp_b = 1.0 / (1.0 + th);
        self.hp_a = (1.0 - th) / (1.0 + th);
        let tl = (std::f64::consts::PI * 7000.0 / sr).tan();
        self.lp_b = tl / (1.0 + tl);
        self.lp_a = (1.0 - tl) / (1.0 + tl);
        let w0 = std::f64::consts::TAU * 7000.0 / sr;
        let alpha = w0.sin() / (2.0 * 0.707);
        let a0 = 1.0 + alpha;
        let cos_w0 = w0.cos();
        self.bq = [
            (1.0 - cos_w0) / 2.0 / a0,
            (1.0 - cos_w0) / a0,
            (1.0 - cos_w0) / 2.0 / a0,
            -2.0 * cos_w0 / a0,
            (1.0 - alpha) / a0,
        ];
        self.reset();
    }

    pub fn reset(&mut self) {
        self.line.fill(0.0);
        self.write = 0;
        self.phase = 0.0;
        self.delay = [0.01, 0.01];
        self.mix = 0.0;
        self.output_gain = 0.0;
        self.hp_x = 0.0;
        self.hp_y = 0.0;
        self.biquad = [[0.0; 2]; 2];
        self.post = [[0.0; 2]; 2];
    }

    /// In-place on a mono-summed signal; `left`/`right` receive the stereo result.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], mode: i32) {
        let n = left.len().min(right.len());
        let rate = if mode == 3 {
            8.0
        } else if mode == 2 {
            0.6
        } else {
            0.4
        };
        let offset = if mode == 3 { 0.0286111f32 } else { 0.5f32 };
        let (base, depth) = if mode == 3 {
            (0.00285, 0.00052)
        } else {
            (0.00108, 0.00415)
        };
        let increment = (rate / self.sample_rate) as f32;
        for i in 0..n {
            let dry = 0.5 * (left[i] as f64 + right[i] as f64);
            let hp = self.hp_b * (dry - self.hp_x) + self.hp_a * self.hp_y;
            self.hp_x = dry;
            self.hp_y = hp;
            let mut x = hp;
            for st in &mut self.biquad {
                let y = self.bq[0] * x + st[0];
                st[0] = self.bq[1] * x - self.bq[3] * y + st[1];
                st[1] = self.bq[2] * x - self.bq[4] * y;
                x = y;
            }
            self.line[self.write] = x as f32;

            self.mix += (0.5 - self.mix) * self.smooth;
            self.output_gain += (1.0 - self.output_gain) * self.smooth;
            let wet_gain = self.mix.sqrt();
            let dry_gain = (1.0 - self.mix).sqrt();
            for c in 0..2 {
                let mut ph = self.phase + if c == 1 { offset } else { 0.0 };
                ph -= ph.floor();
                let w = if mode == 3 {
                    ((std::f64::consts::TAU * ph as f64).sin() + 1.0) / 2.0
                } else if ph < 0.25 {
                    2.0 * ph as f64 + 0.5
                } else if ph < 0.75 {
                    1.5 - 2.0 * ph as f64
                } else {
                    2.0 * ph as f64 - 1.5
                };
                self.delay[c] += (base + depth * w - self.delay[c]) * self.smooth;
                let samples = self.delay[c] * self.sample_rate;
                let whole = samples as isize;
                let t = samples - whole as f64;
                let tap = |back: isize| -> f64 {
                    let idx = (self.write as isize - back) as usize & Self::MASK;
                    self.line[idx] as f64
                };
                let y0 = tap(whole - 1);
                let y1 = tap(whole);
                let y2 = tap(whole + 1);
                let y3 = tap(whole + 2);
                let wet = y1
                    + 0.5
                        * t
                        * (y2 - y0
                            + t * (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3
                                + t * (3.0 * (y1 - y2) + y3 - y0)));
                let p = &mut self.post[c];
                let filtered = self.lp_b * (wet + p[0]) + self.lp_a * p[1];
                p[0] = wet;
                p[1] = filtered;
                let out = ((filtered * wet_gain + dry * dry_gain) * self.output_gain) as f32;
                if c == 0 {
                    left[i] = out;
                } else {
                    right[i] = out;
                }
            }
            self.phase += increment;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            self.write = (self.write + 1) & Self::MASK;
        }
    }
}

/// `SynthInstrument`.
pub struct SynthInstrument {
    rate: f64,
    bpm: f64,
    settings: SynthSettings,
    channel_pitch: f32,
    bend_mul: f64,
    next_pan: f32,
    next_cents: f32,
    next_porta: bool,
    last_delta: f64,
    voices: [Voice; VOICES],
    identity: NoteIdentity,
    song_ticks: f64,
    vibrato_phase: f64,
    tremolo_phase: f64,
    chorus: KeplerChorus,
    chorus_tail: i32,
    scratch_l: Vec<f32>,
    scratch_r: Vec<f32>,
    spectral: Spectral,
    attack_step: f32,
    decay_coeff: f32,
    release_coeff: f32,
    shared_filter: SvfCoefficients,
    mod_env: [ModCoefficients; 2],
    lfos: [LfoCoefficients; 4],
    modulated: bool,
    filter_modulated: bool,
    ratios: [f64; 3],
    osc_pan_l: [f32; 3],
    osc_pan_r: [f32; 3],
    stereo_oscillators: bool,
    osc3_modulates: bool,
    fm_decay_coeff: f32,
    sweep_coeff: f64,
    use_bands: bool,
    tone_coeff: [f32; 2],
    noise: Noise,
}

impl Default for SynthInstrument {
    fn default() -> Self {
        Self::new()
    }
}

impl SynthInstrument {
    pub fn new() -> Self {
        Self {
            rate: 44100.0,
            bpm: 120.0,
            settings: SynthSettings::default(),
            channel_pitch: 0.0,
            bend_mul: 1.0,
            next_pan: 0.0,
            next_cents: 0.0,
            next_porta: false,
            last_delta: 0.0,
            voices: std::array::from_fn(|_| Voice::default()),
            identity: NoteIdentity::default(),
            song_ticks: 0.0,
            vibrato_phase: 0.0,
            tremolo_phase: 0.0,
            chorus: KeplerChorus::new(),
            chorus_tail: 0,
            scratch_l: vec![0.0; 512],
            scratch_r: vec![0.0; 512],
            spectral: Spectral::default(),
            attack_step: 0.01,
            decay_coeff: 0.999,
            release_coeff: 0.999,
            shared_filter: SvfCoefficients::default(),
            mod_env: [ModCoefficients::default(); 2],
            lfos: [LfoCoefficients::default(); 4],
            modulated: false,
            filter_modulated: false,
            ratios: [1.0; 3],
            osc_pan_l: [1.0; 3],
            osc_pan_r: [1.0; 3],
            stereo_oscillators: false,
            osc3_modulates: false,
            fm_decay_coeff: 1.0,
            sweep_coeff: 1.0,
            use_bands: false,
            tone_coeff: [0.025, 0.155],
            noise: Noise::new(),
        }
    }

    fn update_coefficients(&mut self) {
        if self.settings.osc.iter().any(|o| o.wave == Waveform::Spectral) {
            self.spectral.build_wavetables(&self.settings); // only when the spectrum changes
        }
        let s = &self.settings;
        self.attack_step = (1.0 / ((s.attack as f64).max(0.0005) * self.rate)) as f32;
        self.decay_coeff = decay_coefficient((s.decay as f64).max(0.001), self.rate);
        self.release_coeff = decay_coefficient((s.release as f64).max(0.005), self.rate);
        for o in 0..3 {
            let osc = &s.osc[o];
            self.ratios[o] = 2.0f64.powf(osc.octave as f64 + (osc.semitones as f64 * 100.0 + osc.detune as f64) / 1200.0);
            let p = osc.pan.clamp(-1.0, 1.0);
            self.osc_pan_l[o] = if p > 0.0 { 1.0 - p } else { 1.0 };
            self.osc_pan_r[o] = if p < 0.0 { 1.0 + p } else { 1.0 };
        }
        self.stereo_oscillators = s.osc.iter().any(|o| o.pan != 0.0);
        self.osc3_modulates = s.am || s.fm > 0.0;
        self.fm_decay_coeff =
            if s.fm_decay > 0.0 { decay_coefficient((s.fm_decay as f64).max(0.001), self.rate) } else { 1.0 };
        self.shared_filter.set(s.cutoff as f64, s.resonance, self.rate, s.filter_type, s.ladder);
        self.mod_env[0] = ModCoefficients::make(&s.filter_env, self.rate);
        self.mod_env[1] = ModCoefficients::make(&s.pitch_env, self.rate);
        let mut any_lfo = false;
        for i in 0..4 {
            self.lfos[i] = LfoCoefficients::make(&s.lfo[i], self.rate, self.bpm);
            any_lfo = any_lfo || self.lfos[i].active;
        }
        self.filter_modulated = self.mod_env[0].active || self.lfos[LFO_CUTOFF].active || s.key_track != 0.0;
        self.modulated = self.mod_env[0].active
            || self.mod_env[1].active
            || any_lfo
            || s.key_track != 0.0
            || s.sweep > 0.0
            || s.vibrato_cents > 0.0;
        self.sweep_coeff = (-16.0 / ((s.sweep_time as f64).max(0.0005) * self.rate)).exp();
        self.use_bands = s.band_gain != [1.0, 1.0, 1.0];
        self.tone_coeff = [(1.0f64).min(0.025 * 44100.0 / self.rate) as f32, (1.0f64).min(0.155 * 44100.0 / self.rate) as f32];
    }

    // the synth's own porta (C++ `SynthInstrument::glide`): steps straight
    // from the beat knob, NOT the rack's quantized FL ticks (those are the
    // sampler's own porta and the channelpoly layer's, cf. `sampler.rs`)
    fn glide(&self, v: &mut Voice, from: f64, to: f64) {
        let steps = (self.settings.porta_beats as f64 * 60.0 / self.bpm * self.rate) as i32;
        let on = self.settings.porta != self.next_porta;
        if !on || self.settings.porta_beats <= 0.0 || from <= 0.0 || steps < 1 {
            v.delta = to;
            v.glide_left = 0;
            return;
        }
        v.delta = from;
        v.glide_ratio = (to / from).powf(1.0 / steps as f64);
        v.glide_left = steps;
    }

    fn voice_pan(&self, v: &mut Voice, pan: f32) {
        v.base_pan = pan;
        let (l, r) = voice_pan(pan);
        v.pan_l = l;
        v.pan_r = r;
    }

    fn start_modulation(&self, v: &mut Voice, pan: f32) {
        v.base_pan = pan;
        v.lfo_gain = 1.0;
        v.lfo_gain_step = 0.0;
        v.sweep = 1.0;
        v.tone = [[0.0; 2]; 2];
        v.control_countdown = 0;
        let song_ticks = self.song_ticks;
        for i in 0..4 {
            if self.lfos[i].active {
                self.lfos[i].start(&mut v.lfo[i], song_ticks);
            }
        }
    }

    // the control "tick" of voice `v` at sample `i` of the block (every 16
    // samples): pitch, filter, volume and pan
    fn control_tick(&self, v: &mut Voice, i: usize) {
        v.control_countdown = 16;
        let mut semitones = if self.mod_env[1].active { self.mod_env[1].amount * v.mod_state[1].level } else { 0.0 };
        let mut octaves = if self.mod_env[0].active { self.mod_env[0].amount * v.mod_state[0].level } else { 0.0 };
        octaves += self.settings.key_track * (v.key - 48) as f32 / 12.0;

        if self.lfos[LFO_PITCH].active {
            semitones += self.lfos[LFO_PITCH].amount * self.lfos[LFO_PITCH].tick(&mut v.lfo[LFO_PITCH], 16);
        }
        if self.settings.vibrato_cents > 0.0 {
            // 6 Hz global phase, depth × r², r = 3·age/fs ≤ 1
            let r = (3.0 * (v.played as f64 + 1.0) / self.rate).min(1.0);
            let phase = self.vibrato_phase + 6.0 * i as f64 / self.rate;
            semitones += (self.settings.vibrato_cents as f64 / 100.0 * r * r
                * (2.0 * 3.141592653589793 * phase).sin()) as f32;
        }
        if self.lfos[LFO_CUTOFF].active {
            octaves += self.lfos[LFO_CUTOFF].amount * self.lfos[LFO_CUTOFF].tick(&mut v.lfo[LFO_CUTOFF], 16);
        }
        if self.lfos[LFO_VOLUME].active {
            let target =
                (1.0 + self.lfos[LFO_VOLUME].amount * self.lfos[LFO_VOLUME].tick(&mut v.lfo[LFO_VOLUME], 16)).max(0.0);
            v.lfo_gain_step = (target - v.lfo_gain) / 16.0;
        }
        if self.lfos[LFO_PAN].active {
            let (l, r) = voice_pan(v.base_pan + self.lfos[LFO_PAN].amount * self.lfos[LFO_PAN].tick(&mut v.lfo[LFO_PAN], 16));
            v.pan_l = l;
            v.pan_r = r;
        }

        v.pitch_mul = if semitones != 0.0 { (semitones as f64 / 12.0).exp2() } else { 1.0 };
        if self.settings.sweep > 0.0 {
            let s2 = v.sweep * v.sweep;
            v.pitch_mul *= 1.0 + self.settings.sweep as f64 * s2 * s2;
            v.sweep *= self.sweep_coeff;
        }

        if self.filter_modulated {
            let cutoff = self.settings.cutoff as f64 * (octaves as f64).exp2();
            v.filter.set(cutoff, self.settings.resonance, self.rate, self.settings.filter_type, self.settings.ladder);
        }
    }

    fn start_voice(&mut self, vi: usize, key: i32, velocity: f32) {
        let delta = midi_to_hz(key) / self.rate * 2.0f64.powf((self.next_cents + self.channel_pitch) as f64 / 1200.0);
        let mut v = Voice::default();
        v.active = true;
        v.key = key;
        v.note_id = self.starting_note_id();
        v.velocity = velocity;
        v.cents = self.next_cents + self.channel_pitch;
        self.glide(&mut v, self.last_delta, delta);
        self.last_delta = delta;
        let pan = self.next_pan;
        self.voice_pan(&mut v, pan);
        self.start_modulation(&mut v, pan);
        self.voices[vi] = v;
        self.next_pan = 0.0;
        self.next_cents = 0.0;
        self.next_porta = false;
    }

    fn render_voices(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32) {
        // scalar voice loop (`renderVoice`); the C++ four-lane SIMD loop is
        // documented to give the same samples, so it is not ported.
        for vi in 0..VOICES {
            if !self.voices[vi].active {
                continue;
            }
            for i in 0..n {
                // ADSR envelope
                {
                    let v = &mut self.voices[vi];
                    match v.stage {
                        0 => {
                            v.level += self.attack_step;
                            if v.level >= 1.0 {
                                v.level = 1.0;
                                v.stage = 1;
                            }
                        }
                        1 => {
                            v.level = self.settings.sustain + (v.level - self.settings.sustain) * self.decay_coeff;
                            if v.level - self.settings.sustain < 0.001 {
                                v.level = self.settings.sustain;
                                v.stage = 2;
                            }
                        }
                        2 => {}
                        _ => {
                            v.level *= self.release_coeff;
                        }
                    }
                }
                let v = &mut self.voices[vi];
                if v.glide_left > 0 {
                    v.delta *= v.glide_ratio;
                    v.glide_left -= 1;
                }
                if self.modulated {
                    for e in 0..2 {
                        if self.mod_env[e].active {
                            let c = self.mod_env[e];
                            c.advance(&mut self.voices[vi].mod_state[e]);
                        }
                    }
                    let mut v = std::mem::take(&mut self.voices[vi]);
                    v.control_countdown -= 1;
                    if v.control_countdown <= 0 {
                        self.control_tick(&mut v, i);
                    }
                    self.voices[vi] = v;
                    self.voices[vi].lfo_gain += self.voices[vi].lfo_gain_step;
                }

                let mut sum = 0.0f32;
                let mut sum_r = 0.0f32;
                let mut modulator = 0.0f32;
                let mut fm_shift = 0.0f64;

                // AM/FM: osc 3 is not summed, it modulates
                if self.osc3_modulates {
                    let osc = &self.settings.osc[2];
                    if osc.level > 0.0 {
                        let v = &mut self.voices[vi];
                        let delta = (v.delta * self.ratios[2] * v.pitch_mul * self.bend_mul).min(0.49);
                        modulator = osc.level * oscillator(osc.wave, v.phase[2], delta, &mut self.noise, &self.spectral, v.played as f64 / self.rate);
                        v.phase[2] += delta;
                        if v.phase[2] >= 1.0 {
                            v.phase[2] -= 1.0;
                        }
                    }
                    if self.settings.fm > 0.0 {
                        let v = &mut self.voices[vi];
                        v.fm_level = self.settings.fm_sustain + (v.fm_level - self.settings.fm_sustain) * self.fm_decay_coeff;
                        fm_shift = (self.settings.fm * v.fm_level * modulator) as f64;
                    }
                }

                let summed = if self.osc3_modulates { 2 } else { 3 };
                for o in 0..summed {
                    let osc = &self.settings.osc[o];
                    if osc.level <= 0.0 {
                        continue;
                    }
                    let v = &mut self.voices[vi];
                    let delta = (v.delta * self.ratios[o] * v.pitch_mul * self.bend_mul).min(0.49);
                    let mut phase = v.phase[o];
                    if fm_shift != 0.0 {
                        phase += fm_shift;
                        phase -= phase.floor();
                    }
                    let value =
                        osc.level * oscillator(osc.wave, phase, delta, &mut self.noise, &self.spectral, v.played as f64 / self.rate);
                    sum += value * self.osc_pan_l[o];
                    sum_r += value * self.osc_pan_r[o];
                    v.phase[o] += delta;
                    if v.phase[o] >= 1.0 {
                        v.phase[o] -= 1.0; // delta < 0.5: at most one wrap
                    }
                }

                if self.settings.am {
                    // (o1·g1 + o2·g2)·(1 − g3·o3); ring: 1 − g3 + g3·o3
                    let factor = if self.settings.ring {
                        1.0f32 - self.settings.osc[2].level + modulator
                    } else {
                        1.0f32 - modulator
                    };
                    sum *= factor;
                    sum_r *= factor;
                }

                let f = if self.filter_modulated { self.voices[vi].filter } else { self.shared_filter };
                let v = &mut self.voices[vi];
                let mut out_l = if f.ladder {
                    f.process_ladder(sum, &mut v.ladder[0])
                } else {
                    f.process(sum, &mut v.low, &mut v.band)
                };
                let mut out_r = if !self.stereo_oscillators {
                    out_l
                } else if f.ladder {
                    f.process_ladder(sum_r, &mut v.ladder[1])
                } else {
                    f.process(sum_r, &mut v.low_r, &mut v.band_r)
                };

                if self.use_bands {
                    let bands = |x: f32, st: &mut [f32; 2], coeff: [f32; 2], gain: [f32; 3]| {
                        st[0] += coeff[0] * (x - st[0]);
                        st[1] += coeff[1] * (x - st[1]);
                        st[0] * gain[0] + (st[1] - st[0]) * gain[1] + (x - st[1]) * gain[2]
                    };
                    let (coeff, gain) = (self.tone_coeff, self.settings.band_gain);
                    out_l = bands(out_l, &mut v.tone[0], coeff, gain);
                    out_r = if self.stereo_oscillators { bands(out_r, &mut v.tone[1], coeff, gain) } else { out_l };
                }

                let s = 0.3f32 * v.level * v.velocity * v.lfo_gain;
                let (mut tl, mut tr) = (1.0f32, 1.0f32);
                if self.settings.stereo_tremolo > 0.0 {
                    // rectified 2.5 Hz, L/R a quarter period apart; 0.1 s fade-in per voice
                    let theta = 2.0 * 3.141592653589793 * (self.tremolo_phase + 2.5 * i as f64 / self.rate);
                    let d = self.settings.stereo_tremolo as f64;
                    let r = (v.played as f64 / (0.1 * self.rate).round().max(1.0)).min(1.0);
                    tl = (1.0 + r * d * ((1.25 * theta.cos()).abs() - 1.0)) as f32;
                    tr = (1.0 + r * d * ((1.25 * theta.sin()).abs() - 1.0)) as f32;
                }
                left[i] += out_l * s * gl * v.pan_l * tl;
                right[i] += out_r * s * gr * v.pan_r * tr;
                v.played += 1;
            }
            let v = &mut self.voices[vi];
            if v.stage == 3 && v.level < 0.0005 {
                v.active = false;
            }
        }
        // global free-running phases (tremolo and vibrato)
        self.tremolo_phase += 2.5 * n as f64 / self.rate;
        self.tremolo_phase -= self.tremolo_phase.floor();
        self.vibrato_phase += 6.0 * n as f64 / self.rate;
        self.vibrato_phase -= self.vibrato_phase.floor();
    }
}

impl Instrument for SynthInstrument {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate;
        self.last_delta = 0.0;
        self.chorus.prepare(sample_rate);
        self.chorus_tail = 0;
        self.update_coefficients();
        self.all_notes_off();
    }

    fn configure(&mut self, channel: &ChannelDef, bpm: f64) {
        self.bpm = bpm.max(1.0);
        self.channel_pitch = channel.sampler.pitch * 100.0;
        let mut s = channel.synth.clone();
        if channel.misc.levels.mod_x != 0.0 || channel.misc.levels.mod_y != 0.0 {
            // Levels adjustment Mod X / Y (Song.h adjustedCutoff/Resonance)
            s.cutoff = adjusted_cutoff(s.cutoff, channel.misc.levels.mod_x);
            s.resonance = adjusted_resonance(s.resonance, channel.misc.levels.mod_y);
        }
        self.settings = s;
        self.spectral.update_frames(&self.settings);
        self.update_coefficients();
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_ticks = ticks;
    }

    fn set_parameter(&mut self, index: i32, value: f32) {
        if synthparam::valid(index) && value.is_finite() {
            synthparam::set(&mut self.settings, synthparam::index_of(index), value);
            // single-threaded port: coefficients follow immediately (the C++
            // defers automated knobs to pullSettings at render/noteOn)
            self.update_coefficients();
        }
    }

    fn note_on(&mut self, key: i32, velocity: f32) {
        if self.settings.mono {
            // mono channel: the sounding voice changes note without resetting
            // phase or filter; the envelopes restart from the current level
            let mut sounding: Option<usize> = None;
            for (i, v) in self.voices.iter().enumerate() {
                if v.active && sounding.map_or(true, |s| v.played < self.voices[s].played) {
                    sounding = Some(i);
                }
            }
            if let Some(si) = sounding {
                for (i, v) in self.voices.iter_mut().enumerate() {
                    if i != si {
                        v.active = false;
                    }
                }
                let cents = self.next_cents + self.channel_pitch;
                let target = midi_to_hz(key) / self.rate * 2.0f64.powf(cents as f64 / 1200.0);
                let note_id = self.starting_note_id();
                let pan = self.next_pan;
                {
                    let v = &mut self.voices[si];
                    v.key = key;
                    v.note_id = note_id;
                    v.velocity = velocity;
                    v.releasing = false;
                    v.stage = 0;
                    v.played = 0;
                    v.cents = cents;
                    for m in &mut v.mod_state {
                        *m = ModState { level: m.level, ..ModState::default() };
                    }
                    v.fm_level = 1.0;
                }
                let from = self.voices[si].delta;
                let mut sounding_voice = std::mem::take(&mut self.voices[si]);
                self.glide(&mut sounding_voice, from, target);
                self.last_delta = target;
                self.voice_pan(&mut sounding_voice, pan);
                self.start_modulation(&mut sounding_voice, pan);
                self.voices[si] = sounding_voice;
                self.next_pan = 0.0;
                self.next_cents = 0.0;
                self.next_porta = false;
                return;
            }
        }
        let mut ti = 0usize;
        for i in 0..VOICES {
            if !self.voices[i].active {
                ti = i;
                break;
            }
            if self.voices[i].played > self.voices[ti].played {
                ti = i;
            }
        }
        self.start_voice(ti, key, velocity);
    }

    fn pitch_bend(&mut self, semitones: f32) {
        self.bend_mul = if semitones.is_finite() {
            2.0f64.powf(semitones.clamp(-48.0, 48.0) as f64 / 12.0)
        } else {
            1.0
        };
        let cents = self.bend_mul.log2() as f32 * 1200.0;
        self.note_identity_mut().wheel = cents;
    }

    fn set_next_note_expression(&mut self, pan: f32, cents: f32, porta: bool) {
        self.next_pan = pan;
        self.next_cents = cents;
        self.next_porta = porta;
    }

    fn voice_property(&mut self, key: i32, prop: Prop, value: f32) {
        if !value.is_finite() {
            return;
        }
        for v in &mut self.voices {
            if v.active && !v.releasing && v.key == key {
                match prop {
                    Prop::Pitch => {
                        if v.delta > 0.0 {
                            v.delta *= 2.0f64.powf((value - v.cents) as f64 / 1200.0);
                            v.cents = value;
                        }
                    }
                    Prop::Pan => {
                        v.base_pan = value.clamp(-1.0, 1.0);
                        let (l, r) = voice_pan(v.base_pan);
                        v.pan_l = l;
                        v.pan_r = r;
                    }
                    Prop::Velocity => v.velocity = value.clamp(0.0, 1.0),
                    _ => {}
                }
            }
        }
    }

    fn follows_slides(&self) -> bool {
        true
    }

    fn slide_to(&mut self, key: i32, cents: f32, samples: f32) {
        let target = midi_to_hz(key) / self.rate * 2.0f64.powf((cents + self.channel_pitch) as f64 / 1200.0);
        let steps = samples.max(1.0) as i32;
        for v in &mut self.voices {
            if v.active && !v.releasing && v.delta > 0.0 {
                v.glide_ratio = (target / v.delta).powf(1.0 / steps as f64);
                v.glide_left = steps;
            }
        }
    }

    fn note_off(&mut self, key: i32) {
        let off = self.ending_note_id();
        let mods = self.mod_env;
        for v in &mut self.voices {
            if v.active && !v.releasing && v.key == key && (off == 0 || v.note_id == off) {
                v.releasing = true;
                v.stage = 3;
                for e in 0..2 {
                    mods[e].release(&mut v.mod_state[e]);
                }
            }
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.active = false;
        }
        self.chorus.reset();
        self.chorus_tail = 0;
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32) {
        if self.settings.chorus > 0 {
            let any_active = self.voices.iter().any(|v| v.active);
            if any_active {
                self.chorus_tail = (0.05 * self.rate) as i32;
            }
            let mode = self.settings.chorus;
            let mut done = 0;
            while done < n {
                let m = (n - done).min(self.scratch_l.len());
                self.scratch_l[..m].fill(0.0);
                self.scratch_r[..m].fill(0.0);
                let mut sl = std::mem::take(&mut self.scratch_l);
                let mut sr = std::mem::take(&mut self.scratch_r);
                self.render_voices(&mut sl[..m], &mut sr[..m], m, 1.0, 1.0);
                self.chorus.process(&mut sl[..m], &mut sr[..m], mode);
                for i in 0..m {
                    left[done + i] += sl[i] * gl;
                    right[done + i] += sr[i] * gr;
                }
                self.scratch_l = sl;
                self.scratch_r = sr;
                done += m;
            }
            if !any_active {
                self.chorus_tail = (self.chorus_tail - n as i32).max(0);
            }
            return;
        }
        self.render_voices(left, right, n, gl, gr);
    }

    fn idle(&self) -> bool {
        self.chorus_tail <= 0 && !self.voices.iter().any(|v| v.active)
    }

    fn note_identity(&self) -> &NoteIdentity {
        &self.identity
    }

    fn note_identity_mut(&mut self) -> &mut NoteIdentity {
        &mut self.identity
    }
}
