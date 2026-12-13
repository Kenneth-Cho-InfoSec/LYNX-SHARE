//! The generic `SynthInstrument` of `Instruments.cpp`: the polyphonic synth
//! voice base, its parameters, envelopes / LFOs and note processing.
//!
//! The C++ runs a scalar voice loop and an optional four-lane SIMD loop that it
//! documents as the same samples; here the scalar loop is the reference (as
//! `lynx_dsp::physmod::modal_bank` does for ModalBank). The spectral oscillator
//! table and Kepler's chorus are engine boundaries, documented in
//! `PORTING.md`; the generic oscillator / filter / envelope behaviour is here.

use lynx_core::song::synthparams as synthparam;
use lynx_core::song::{ChannelDef, ChannelLfo, SynthOscillator, SynthSettings, Waveform};
use lynx_dsp::biquad::Biquad;

use crate::instrument::{Instrument, NoteIdentity, Prop};
use crate::noise::Noise;
use crate::voice::{midi_to_hz, voice_pan, Adsr};

const VOICES: usize = 16;
const LFO_PITCH: usize = 3;
const LFO_CUTOFF: usize = 2;
const LFO_VOLUME: usize = 1;
const LFO_PAN: usize = 0;

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    releasing: bool,
    key: i32,
    note_id: u32,
    age: u32,
    velocity: f32,
    cents: f32,
    phase: [f64; 3],
    delta: f64,
    glide_ratio: f64,
    glide_left: i32,
    env: Adsr,
    filter: Biquad,
    pan_l: f32,
    pan_r: f32,
    base_pan: f32,
    lfo_phase: [f64; 4],
    noise: Noise,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            active: false,
            releasing: false,
            key: 0,
            note_id: 0,
            age: 0,
            velocity: 1.0,
            cents: 0.0,
            phase: [0.0; 3],
            delta: 0.0,
            glide_ratio: 1.0,
            glide_left: 0,
            env: Adsr::default(),
            filter: Biquad::default(),
            pan_l: 1.0,
            pan_r: 1.0,
            base_pan: 0.0,
            lfo_phase: [0.0; 4],
            noise: Noise::new(),
        }
    }
}

fn lfo_value(shape: i32, phase: f64) -> f32 {
    let p = phase.rem_euclid(1.0);
    match shape {
        1 => (1.0 - 4.0 * (p - 0.5).abs()) as f32,
        2 => (2.0 * p - 1.0) as f32,
        3 => if p < 0.5 { 1.0 } else { -1.0 },
        4 => if p < 0.5 { 1.0 } else { 0.0 },
        _ => (std::f64::consts::TAU * p).sin() as f32,
    }
}

fn oscillator(wave: Waveform, phase: f64, noise: &mut Noise) -> f32 {
    let p = phase.fract();
    match wave {
        Waveform::Sine => (std::f64::consts::TAU * p).sin() as f32,
        Waveform::Triangle => (1.0 - 4.0 * (p - 0.5).abs()) as f32,
        Waveform::Saw => (2.0 * p - 1.0) as f32,
        Waveform::Square => if p < 0.5 { 1.0 } else { -1.0 },
        Waveform::Noise => noise.next(),
        // the spectral oscillator reads the channel's wavetable (an engine boundary)
        Waveform::Spectral => (std::f64::consts::TAU * p).sin() as f32,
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
    age: u32,
    identity: NoteIdentity,
    song_ticks: f64,
    vibrato_phase: f64,
    chorus: KeplerChorus,
    chorus_tail: i32,
    scratch_l: Vec<f32>,
    scratch_r: Vec<f32>,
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
            age: 0,
            identity: NoteIdentity::default(),
            song_ticks: 0.0,
            vibrato_phase: 0.0,
            chorus: KeplerChorus::new(),
            chorus_tail: 0,
            scratch_l: vec![0.0; 512],
            scratch_r: vec![0.0; 512],
        }
    }

    fn update_coefficients(&mut self) {
        // the per-voice filter is set at note start and on control ticks
    }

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
        v.base_pan = pan.clamp(-1.0, 1.0);
        let (l, r) = voice_pan(v.base_pan);
        v.pan_l = l;
        v.pan_r = r;
    }

    fn start_voice(&mut self, vi: usize, key: i32, velocity: f32) {
        let delta = midi_to_hz(key) / self.rate * 2.0f64.powf((self.next_cents + self.channel_pitch) as f64 / 1200.0);
        let mut v = Voice::default();
        v.active = true;
        v.key = key;
        v.note_id = self.starting_note_id();
        v.velocity = velocity;
        v.cents = self.next_cents + self.channel_pitch;
        v.env.start(self.settings.attack, self.settings.decay, self.settings.sustain, self.rate);
        v.filter.filter(
            self.rate,
            self.settings.filter_type.clamp(0, 3),
            self.settings.cutoff.clamp(20.0, (self.rate * 0.45) as f32) as f64,
            (0.707 + self.settings.resonance.clamp(0.0, 1.0) as f64 * 9.0).max(0.1),
        );
        self.glide(&mut v, self.last_delta, delta);
        self.last_delta = delta;
        let pan = self.next_pan;
        self.voice_pan(&mut v, pan);
        self.voices[vi] = v;
        self.next_pan = 0.0;
        self.next_cents = 0.0;
        self.next_porta = false;
    }

    fn render_voices(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32) {
        let settings = self.settings.clone();
        let bend = self.bend_mul;
        let oscs: [SynthOscillator; 3] = settings.osc;
        for vi in 0..VOICES {
            if !self.voices[vi].active {
                continue;
            }
            for i in 0..n {
                let v = &mut self.voices[vi];
                if v.glide_left > 0 {
                    v.delta *= v.glide_ratio;
                    v.glide_left -= 1;
                }
                // LFOs: one phase per target
                let mut lfo = [0.0f32; 4];
                let lfos: [&ChannelLfo; 4] = [&settings.lfo[0], &settings.lfo[1], &settings.lfo[2], &settings.lfo[3]];
                for (k, l) in lfos.iter().enumerate() {
                    if l.amount != 0.0 {
                        let hz = if l.period > 0.0 { 1.0 / l.period as f64 } else { 0.0 };
                        v.lfo_phase[k] = (v.lfo_phase[k] + hz / self.rate).fract();
                        lfo[k] = l.amount * lfo_value(l.shape, v.lfo_phase[k]);
                    }
                }
                let mut pitch = v.delta * bend;
                if lfo[LFO_PITCH] != 0.0 {
                    pitch *= 2.0f64.powf(lfo[LFO_PITCH] as f64 / 12.0);
                }
                if settings.vibrato_cents > 0.0 {
                    let r = (3.0 * (v.age as f64 + 1.0) / self.rate).min(1.0);
                    let phase = self.vibrato_phase + 6.0 * i as f64 / self.rate;
                    pitch *= 2.0f64.powf((settings.vibrato_cents as f64 / 100.0 * r * r
                        * (std::f64::consts::TAU * phase).sin())
                        / 12.0);
                }
                let mut l = 0.0f32;
                let mut r = 0.0f32;
                for (o, osc) in oscs.iter().enumerate() {
                    let step = pitch * 2.0f64.powf((osc.octave * 12 + osc.semitones) as f64 / 12.0 + osc.detune as f64 / 1200.0);
                    v.phase[o] = (v.phase[o] + step).fract();
                    let s = oscillator(osc.wave, v.phase[o], &mut v.noise) * osc.level;
                    let (pl, pr) = voice_pan(osc.pan);
                    l += s * pl;
                    r += s * pr;
                }
                let cutoff = settings.cutoff as f64
                    * 2.0f64.powf(
                        (settings.key_track as f64 * (v.key - 48) as f64 / 12.0 + lfo[LFO_CUTOFF] as f64) as f64,
                    );
                v.filter.filter(
                    self.rate,
                    settings.filter_type.clamp(0, 3),
                    cutoff.clamp(20.0, self.rate * 0.45),
                    (0.707 + settings.resonance.clamp(0.0, 1.0) as f64 * 9.0).max(0.1),
                );
                l = v.filter.process(l, 0);
                r = v.filter.process(r, 1);
                let env = v.env.next();
                let vol = if lfo[LFO_VOLUME] != 0.0 { (1.0 + lfo[LFO_VOLUME]).max(0.0) } else { 1.0 };
                let s = env * v.velocity * vol;
                let (pl, pr) = if lfo[LFO_PAN] != 0.0 {
                    voice_pan(v.base_pan + lfo[LFO_PAN])
                } else {
                    (v.pan_l, v.pan_r)
                };
                left[i] += l * s * gl * pl;
                right[i] += r * s * gr * pr;
                if !v.env.active() {
                    v.active = false;
                    break;
                }
            }
        }
        self.vibrato_phase = (self.vibrato_phase + n as f64 / self.rate).fract();
        let _ = self.song_ticks;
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
            // the Levels adjustment offsets (round 190dz): the same cutoff / resonance mapping
            s.cutoff = (s.cutoff + channel.misc.levels.mod_x * 4800.0).clamp(20.0, 20000.0);
            s.resonance = (s.resonance + channel.misc.levels.mod_y).clamp(0.0, 1.0);
        }
        self.settings = s;
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_ticks = ticks;
    }

    fn set_parameter(&mut self, index: i32, value: f32) {
        if synthparam::valid(index) && value.is_finite() {
            synthparam::set(&mut self.settings, synthparam::index_of(index), value);
        }
    }

    fn note_on(&mut self, key: i32, velocity: f32) {
        let mut target = None;
        if self.settings.mono {
            let mut sounding: Option<usize> = None;
            for (i, v) in self.voices.iter().enumerate() {
                if v.active && sounding.map_or(true, |s| v.age < self.voices[s].age) {
                    sounding = Some(i);
                }
            }
            if let Some(si) = sounding {
                for (i, v) in self.voices.iter_mut().enumerate() {
                    if i != si {
                        v.active = false;
                    }
                }
                let delta = midi_to_hz(key) / self.rate
                    * 2.0f64.powf((self.next_cents + self.channel_pitch) as f64 / 1200.0);
                let note_id = self.starting_note_id();
                let cents = self.next_cents + self.channel_pitch;
                let pan = self.next_pan;
                {
                    let mut v = std::mem::replace(&mut self.voices[si], Voice::default());
                    v.key = key;
                    v.note_id = note_id;
                    v.velocity = velocity;
                    v.releasing = false;
                    v.age = 0;
                    v.cents = cents;
                    let from = v.delta;
                    self.glide(&mut v, from, delta);
                    self.voice_pan(&mut v, pan);
                    v.env.start(self.settings.attack, self.settings.decay, self.settings.sustain, self.rate);
                    self.voices[si] = v;
                }
                self.last_delta = delta;
                self.next_pan = 0.0;
                self.next_cents = 0.0;
                self.next_porta = false;
                return;
            }
        }
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                target = Some(i);
                break;
            }
        }
        let ti = target.unwrap_or_else(|| {
            let mut oldest = 0;
            for i in 1..VOICES {
                if self.voices[i].age > self.voices[oldest].age {
                    oldest = i;
                }
            }
            oldest
        });
        self.age = self.age.wrapping_add(1);
        self.start_voice(ti, key, velocity);
        self.voices[ti].age = self.age;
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
        let rate = self.rate;
        let release = self.settings.release;
        for v in &mut self.voices {
            if v.active && !v.releasing && v.key == key && (off == 0 || v.note_id == off) {
                v.releasing = true;
                v.env.release(release, rate);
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
