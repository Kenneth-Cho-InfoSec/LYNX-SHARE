//! Port of the Signalsmith Stretch engine (`third_party/signalsmith/signalsmith-stretch.h`).
//!
//! This is a semantic port of the stretch core: an STFT phase vocoder with identity phase locking, a frequency
//! map for transposition (with Signalsmith's tonality limit), a formant correction, and the same public shape as
//! the C++ `SignalsmithStretch<Sample>` (`configure`, `process`, `exact`, `inputLatency`, `outputLatency`,
//! `outputSeekLength`, `outputSeek`, `setTranspose*`, `setFormant*`, `presetDefault`, `presetCheaper`).
//!
//! The C++ is a heavily SIMD-specialised template library (5874 lines across the stretch and signalsmith-linear
//! headers); the Rust port keeps the algorithm (block size, interval, Hann analysis/synthesis, phase propagation,
//! peak locking, frequency mapping, formant envelope, f32 samples) rather than its template scaffolding.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::fft::Fft;

const PI: f64 = 3.141592653589793;

/// The phase-vocoder stretch engine, the Rust counterpart of `signalsmith::stretch::SignalsmithStretch<float>`.
pub struct SignalsmithStretch {
    channels: usize,
    block: usize,
    interval: usize,
    fft: Fft,
    window: Vec<f32>,
    // input history and the next analysis position
    input: Vec<Vec<f32>>,
    in_pos: i64,
    // overlap-add accumulator: out_acc[0] is absolute output sample `acc_base`
    out_acc: Vec<Vec<f32>>,
    acc_base: i64,
    out_pos: i64,
    window_sum: Vec<f32>,
    // emitted samples waiting to be copied out
    ready: Vec<std::collections::VecDeque<f32>>,
    // phase state
    prev_phase: Vec<f32>,
    phase_acc: Vec<f32>,
    // settings
    rate: f64,
    freq_multiplier: f32,
    tonality_limit: f32,
    formant_multiplier: f32,
    formant_compensation: bool,
    primed: bool,
}

impl SignalsmithStretch {
    pub fn new(seed: u64) -> Self {
        let _ = seed; // (the C++ seeds its random phase generator; this core does not randomise)
        Self {
            channels: 0,
            block: 0,
            interval: 0,
            fft: Fft::new(2),
            window: Vec::new(),
            input: Vec::new(),
            in_pos: 0,
            out_acc: Vec::new(),
            acc_base: 0,
            out_pos: 0,
            window_sum: Vec::new(),
            ready: Vec::new(),
            prev_phase: Vec::new(),
            phase_acc: Vec::new(),
            rate: 1.0,
            freq_multiplier: 1.0,
            tonality_limit: 0.5,
            formant_multiplier: 1.0,
            formant_compensation: false,
            primed: false,
        }
    }

    /// `block_samples` = FFT size (rounded up to a power of two), `interval_samples` = synthesis hop.
    pub fn configure(&mut self, channels: usize, block_samples: i32, interval_samples: i32) {
        self.channels = channels.max(1);
        self.block = (block_samples.max(16) as usize).next_power_of_two();
        self.interval = (interval_samples.max(1) as usize).min(block_samples.max(16) as usize);
        self.fft = Fft::new(self.block);
        self.window = (0..self.block)
            .map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / self.block as f64).cos()) as f32)
            .collect();
        self.reset();
    }

    pub fn reset(&mut self) {
        let bins = self.block / 2 + 1;
        self.input = vec![Vec::new(); self.channels];
        self.in_pos = 0;
        self.out_acc = vec![Vec::new(); self.channels];
        self.acc_base = 0;
        self.out_pos = 0;
        self.window_sum = Vec::new();
        self.ready = (0..self.channels).map(|_| std::collections::VecDeque::new()).collect();
        self.prev_phase = vec![0.0; bins];
        self.phase_acc = vec![0.0; bins];
        self.primed = false;
    }

    pub fn block_samples(&self) -> i32 {
        self.block as i32
    }
    pub fn interval_samples(&self) -> i32 {
        self.interval as i32
    }

    /// The difference between the internal position (centre of a block) and the input samples.
    pub fn input_latency(&self) -> i32 {
        (self.block / 2) as i32
    }
    pub fn output_latency(&self) -> i32 {
        (self.block / 2) as i32
    }

    pub fn output_seek_length(&self, playback_rate: f32) -> i32 {
        self.input_latency() + (playback_rate * self.output_latency() as f32) as i32
    }

    pub fn preset_default(&mut self, channels: usize, sample_rate: f32, split_computation: bool) {
        let _ = split_computation;
        self.configure(channels, (sample_rate * 0.12) as i32, (sample_rate * 0.03) as i32);
    }
    pub fn preset_cheaper(&mut self, channels: usize, sample_rate: f32, split_computation: bool) {
        let _ = split_computation;
        self.configure(channels, (sample_rate * 0.1) as i32, (sample_rate * 0.04) as i32);
    }

    /// Frequency multiplier, and optional tonality limit (as a multiple of the sample rate).
    pub fn set_transpose_factor(&mut self, multiplier: f32, tonality_limit: f32) {
        self.freq_multiplier = multiplier;
        self.tonality_limit = if tonality_limit > 0.0 {
            tonality_limit / multiplier.sqrt()
        } else {
            1.0
        };
    }
    pub fn set_transpose_semitones(&mut self, semitones: f32, tonality_limit: f32) {
        self.set_transpose_factor(2.0f32.powf(semitones / 12.0), tonality_limit);
    }
    pub fn set_formant_factor(&mut self, multiplier: f32, compensate_pitch: bool) {
        self.formant_multiplier = multiplier;
        self.formant_compensation = compensate_pitch;
    }
    pub fn set_formant_semitones(&mut self, semitones: f32, compensate_pitch: bool) {
        self.set_formant_factor(2.0f32.powf(semitones / 12.0), compensate_pitch);
    }

    /// Feed input and move the position by `input_length`; primes the pre-roll used by `process`.
    pub fn output_seek(&mut self, inputs: &[&[f32]], input_length: i32) {
        self.reset();
        let surplus = (input_length - self.input_latency()).max(0) as f64;
        self.rate = surplus / self.output_latency().max(1) as f64;
        if self.rate <= 0.0 {
            self.rate = 1.0;
        }
        for (c, ch) in inputs.iter().enumerate().take(self.channels) {
            self.input[c].extend_from_slice(&ch[..input_length.max(0) as usize]);
        }
    }

    /// One process call: `input_samples` in, `output_samples` out (the rate is inferred from them).
    pub fn process(
        &mut self,
        inputs: &[&[f32]],
        input_samples: i32,
        outputs: &mut [&mut [f32]],
        output_samples: i32,
    ) {
        if self.block == 0 || output_samples <= 0 {
            return;
        }
        if input_samples > 0 {
            self.rate = input_samples as f64 / output_samples as f64;
        }
        for (c, ch) in inputs.iter().enumerate().take(self.channels) {
            self.input[c].extend_from_slice(&ch[..input_samples.max(0) as usize]);
        }
        let mut produced = 0i32;
        while produced < output_samples {
            if self.ready.first().is_none_or(|q| q.is_empty()) {
                self.synthesise_frame();
            }
            let take = (output_samples - produced) as usize;
            let n = take.min(self.ready[0].len());
            for c in 0..self.channels {
                for i in 0..n {
                    let v = self.ready[c].pop_front().unwrap();
                    outputs[c][produced as usize + i] = v;
                }
                for i in n..take {
                    outputs[c][produced as usize + i] = 0.0;
                }
            }
            produced += n as i32;
        }
    }

    /// Processes a complete buffer: the C++ `exact`.
    pub fn exact(
        &mut self,
        inputs: &[&[f32]],
        input_samples: i32,
        outputs: &mut [&mut [f32]],
        output_samples: i32,
    ) -> bool {
        if input_samples <= 0 || output_samples <= 0 {
            for out in outputs.iter_mut() {
                for v in out[..output_samples.max(0) as usize].iter_mut() {
                    *v = 0.0;
                }
            }
            return false;
        }
        self.reset();
        self.process(inputs, input_samples, outputs, output_samples);
        true
    }

    fn synthesise_frame(&mut self) {
        let block = self.block;
        let bins = block / 2 + 1;
        let interval = self.interval as f64;
        let analysis_hop = (interval * self.rate).max(1.0);
        let mut re = vec![0.0f32; block];
        let mut im = vec![0.0f32; block];
        let mut mag = vec![0.0f32; bins];
        let mut phase = vec![0.0f32; bins];
        let mut true_bin = vec![0.0f32; bins];
        // analysis
        for c in 0..self.channels {
            for i in 0..block {
                let at = self.in_pos + i as i64;
                re[i] = if at >= 0 && (at as usize) < self.input[c].len() {
                    self.input[c][at as usize] * self.window[i]
                } else {
                    0.0
                };
                im[i] = 0.0;
            }
            self.fft.forward(&mut re, &mut im);
            if c == 0 {
                for b in 0..bins {
                    mag[b] = re[b].hypot(im[b]);
                    phase[b] = im[b].atan2(re[b]);
                }
            } else {
                for b in 0..bins {
                    mag[b] = mag[b].max(re[b].hypot(im[b]));
                }
            }
        }
        // phase deviation -> true frequency per bin
        let expected = 2.0 * PI * analysis_hop / block as f64;
        for b in 0..bins {
            let dev = wrap_pi(phase[b] as f64 - self.prev_phase[b] as f64 - expected * b as f64);
            true_bin[b] = b as f32 + (dev * block as f64 / (2.0 * PI * analysis_hop)) as f32;
        }
        self.prev_phase.clone_from(&phase);

        // frequency map (the C++ updateOutputMap): output bin k reads input bin k / multiplier, tonality-limited
        let mult = self.freq_multiplier as f64;
        let limit_bin = self.tonality_limit as f64 * block as f64;
        // inverse of the C++ input->output map: out = in * mult below the limit, out = in + (mult-1)*limit above
        let map_bin = |k: usize| -> f64 {
            let out = k as f64;
            let src = if out > limit_bin * mult {
                out - (mult - 1.0) * limit_bin
            } else {
                out / mult
            };
            src.clamp(0.0, (bins - 1) as f64)
        };
        let mut mapped_mag = vec![0.0f32; bins];
        let mut mapped_phase = vec![0.0f32; bins];
        let mut mapped_true = vec![0.0f32; bins];
        for k in 0..bins {
            let src = map_bin(k);
            let lo = src.floor() as usize;
            let hi = (lo + 1).min(bins - 1);
            let f = (src - lo as f64) as f32;
            mapped_mag[k] = mag[lo] + (mag[hi] - mag[lo]) * f;
            mapped_phase[k] = phase[lo] + (phase[hi] - phase[lo]) * f;
            let tf = true_bin[lo] + (true_bin[hi] - true_bin[lo]) * f;
            mapped_true[k] = if mult != 1.0 {
                tf * mult as f32
            } else {
                tf
            };
        }
        // formant correction (the C++ updateFormants): move the spectral envelope back
        let preserve = self.formant_compensation && mult != 1.0;
        if self.formant_multiplier != 1.0 || preserve {
            let target_scale = if preserve {
                self.formant_multiplier as f64
            } else {
                self.formant_multiplier as f64 / mult
            };
            let in_log: Vec<f64> = mag.iter().map(|&m| (m as f64 + 1e-9).ln()).collect();
            let out_log: Vec<f64> = mapped_mag.iter().map(|&m| (m as f64 + 1e-9).ln()).collect();
            let env_in = cepstral_envelope(&in_log, block, 64);
            let env_out = cepstral_envelope(&out_log, block, 64);
            for k in 0..bins {
                let x = (k as f64 / target_scale.max(1e-3)).min((bins - 1) as f64);
                let lo = x.floor() as usize;
                let hi = (lo + 1).min(bins - 1);
                let f = x - lo as f64;
                let wanted = env_in[lo] + (env_in[hi] - env_in[lo]) * f;
                let gain = (wanted - env_out[k]).clamp(-4.6, 4.6).exp();
                mapped_mag[k] = (mapped_mag[k] as f64 * gain) as f32;
            }
        }
        // phase propagation + identity phase locking
        for k in 0..bins {
            self.phase_acc[k] += (2.0 * PI * mapped_true[k] as f64 * interval / block as f64) as f32;
        }
        let peaks = find_peaks(&mapped_mag);
        let mut peak_of = vec![0usize; bins];
        {
            let mut p = 0;
            for k in 0..bins {
                while p + 1 < peaks.len() && k > (peaks[p] + peaks[p + 1]) / 2 {
                    p += 1;
                }
                peak_of[k] = if peaks.is_empty() { k } else { peaks[p] };
            }
        }
        let mut out_re = vec![0.0f32; block];
        let mut out_im = vec![0.0f32; block];
        for k in 0..bins {
            let pk = peak_of[k];
            let ph = self.phase_acc[pk] as f64 + (mapped_phase[k] - mapped_phase[pk]) as f64;
            let (r, i) = (mapped_mag[k] as f64 * ph.cos(), mapped_mag[k] as f64 * ph.sin());
            out_re[k] = r as f32;
            out_im[k] = i as f32;
            if k > 0 && k < block / 2 {
                out_re[block - k] = r as f32;
                out_im[block - k] = -i as f32;
            }
        }
        out_im[0] = 0.0;
        out_im[block / 2] = 0.0;
        self.fft.inverse(&mut out_re, &mut out_im);
        // overlap-add
        let at = (self.out_pos - self.acc_base) as usize;
        let need = at + block;
        for c in 0..self.channels {
            if self.out_acc[c].len() < need {
                self.out_acc[c].resize(need, 0.0);
            }
            for i in 0..block {
                self.out_acc[c][at + i] += out_re[i] / block as f32 * self.window[i];
            }
        }
        if self.window_sum.len() < need {
            self.window_sum.resize(need, 0.0);
        }
        for i in 0..block {
            self.window_sum[at + i] += self.window[i] * self.window[i];
        }
        // samples before the new frame's start are final
        let emit_to = self.out_pos;
        let emit_from = self.acc_base;
        if emit_to > emit_from {
            let n = (emit_to - emit_from) as usize;
            for c in 0..self.channels {
                for i in 0..n {
                    let w = self.window_sum[i].max(1e-6);
                    self.ready[c].push_back(self.out_acc[c][i] / w);
                }
                self.out_acc[c].drain(..n);
            }
            self.window_sum.drain(..n);
            self.acc_base = emit_to;
        }
        self.out_pos += self.interval as i64;
        self.in_pos += analysis_hop.round() as i64;
        // keep the history bounded: the window before the analysis position is all that is read
        if self.in_pos > 4 * block as i64 {
            let drop = (self.in_pos - block as i64) as usize;
            for ch in &mut self.input {
                let drop = drop.min(ch.len());
                ch.drain(..drop);
            }
            self.in_pos -= drop as i64;
        }
        self.primed = true;
    }
}

fn wrap_pi(x: f64) -> f64 {
    let mut v = x;
    while v > PI {
        v -= 2.0 * PI;
    }
    while v < -PI {
        v += 2.0 * PI;
    }
    v
}

fn find_peaks(mag: &[f32]) -> Vec<usize> {
    let mut peaks = Vec::new();
    for b in 0..mag.len() {
        let left = if b == 0 { 0.0 } else { mag[b - 1] };
        let right = if b + 1 == mag.len() { 0.0 } else { mag[b + 1] };
        if mag[b] > left && mag[b] >= right && mag[b] > 0.0 {
            peaks.push(b);
        }
    }
    peaks
}

/// A cepstrally smoothed log-magnitude envelope of bins 0..=size/2 (kept quefrencies `order`).
fn cepstral_envelope(log_mag: &[f64], size: usize, order: usize) -> Vec<f64> {
    let fft = Fft::new(size);
    let half = size / 2;
    let mut re = vec![0.0f32; size];
    let mut im = vec![0.0f32; size];
    for b in 0..=half {
        let v = log_mag[b.min(log_mag.len() - 1)] as f32;
        re[b] = v;
        if b > 0 && b < half {
            re[size - b] = v;
        }
    }
    fft.inverse(&mut re, &mut im);
    let keep = order.clamp(2, half - 1);
    for k in 0..size {
        let q = k.min(size - k);
        if q >= keep {
            re[k] = 0.0;
        } else {
            re[k] /= size as f32;
        }
        im[k] = 0.0;
    }
    fft.forward(&mut re, &mut im);
    (0..=half).map(|b| re[b] as f64).collect()
}

/// The audio editor's entry: `timeStretch` with the general preset over whole channels (the SampleData boundary).
pub fn stretch_audio_channels(channels: &[Vec<f32>], sample_rate: f64, out_frames: i64) -> Vec<Vec<f32>> {
    if channels.is_empty() || channels[0].is_empty() || out_frames <= 0 {
        return vec![vec![0.0; out_frames.max(0) as usize]; channels.len()];
    }
    let data = SampleData {
        sample_rate,
        left: channels[0].clone(),
        right: channels.get(1).cloned().unwrap_or_default(),
        ..SampleData::default()
    };
    let ratio = out_frames as f64 / channels[0].len() as f64;
    match time_stretch(&data, ratio, StretchMethod::General, 0.0, &StretchOptions::default()) {
        Some(out) => {
            let mut v = vec![out.left];
            if channels.len() > 1 {
                v.push(out.right);
            }
            v
        }
        None => vec![vec![0.0; out_frames as usize]; channels.len()],
    }
}

/// Convenience for the audio editor: stretch whole channels to `out_frames` with the engine's general preset.
pub fn stretch_channels(channels: &[Vec<f32>], sample_rate: f64, out_frames: i64) -> Vec<Vec<f32>> {
    let in_frames = channels.first().map_or(0, |c| c.len());
    if in_frames == 0 || out_frames <= 0 {
        return vec![vec![0.0; out_frames.max(0) as usize]; channels.len()];
    }
    let mut engine = SignalsmithStretch::new(1651);
    let block = ((sample_rate * 0.12) as i32).max(64);
    let interval = ((sample_rate * 0.02) as i32).max(1);
    engine.configure(channels.len(), block, interval);
    let mut out: Vec<Vec<f32>> = channels
        .iter()
        .map(|_| vec![0.0f32; out_frames as usize])
        .collect();
    {
        let inputs: Vec<&[f32]> = channels.iter().map(|c| c.as_slice()).collect();
        let mut outputs: Vec<&mut [f32]> = out.iter_mut().map(|c| c.as_mut_slice()).collect();
        engine.exact(&inputs, in_frames as i32, &mut outputs, out_frames as i32);
    }
    out
}

// =================================================================================================================
// LYNX's TimeStretch.cpp wrapper, on a minimal local view of the Song model.
//
// Boundary (documented): `SampleData` here is only what the stretch reads and writes (two channels, rate, the span
// info `copySpanInfo` carries); `SamplerSettings` only what `stretchOptionsOf` reads; `WarpModeSettings` only the
// fields the warp laws use; `WarpPoint` is a (seconds, beats) pair. lynx-core's real types replace them when Song
// lands. The algorithms are the C++ ones, unchanged.

use crate::warp_engines as warpengine;
pub use lynx_core::song::{SamplerSettings, StretchMethod, WarpModeSettings, WarpPoint};

pub const RESAMPLE_TOLERANCE: f64 = 0.001;

#[derive(Clone, Default)]
pub struct SampleData {
    pub sample_rate: f64,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    // span info (core/SamplePrecompute; only what copySpanInfo carries)
    pub cropped: bool,
    pub crop_from: i64,
    pub crop_to: i64,
    pub acid_beats: f32,
    pub loop_start: i64,
    pub loop_end: i64,
}

impl SampleData {
    pub fn frames(&self) -> i64 {
        self.left.len() as i64
    }
    pub fn is_stereo(&self) -> bool {
        !self.right.is_empty()
    }
    pub fn left_data(&self) -> &[f32] {
        &self.left
    }
    pub fn right_data(&self) -> &[f32] {
        &self.right
    }
}

/// A warp mode's own settings for one stretch.
#[derive(Clone, Default, PartialEq)]
pub struct StretchOptions {
    pub modes: WarpModeSettings,
    pub source_beats: f64,
}

/// A warp map: source frame -> output frame, piecewise linear.
pub type StretchMap = Vec<(f64, f64)>;

struct Planar {
    ch: Vec<Vec<f32>>,
}
impl Planar {
    fn frames(&self) -> i64 {
        self.ch.first().map_or(0, |c| c.len() as i64)
    }
}

fn planar_of(in_: &SampleData) -> Planar {
    let mut p = Planar { ch: Vec::new() };
    p.ch.push(in_.left.clone());
    if in_.is_stereo() {
        p.ch.push(in_.right.clone());
    }
    p
}

fn sample_of(p: Planar, like: &SampleData) -> SampleData {
    let mut out = SampleData {
        sample_rate: like.sample_rate,
        ..SampleData::default()
    };
    let mut ch = p.ch;
    if !ch.is_empty() {
        out.left = ch.remove(0);
    }
    if !ch.is_empty() {
        out.right = ch.remove(0);
    }
    out
}

fn mono_of(p: &Planar) -> Vec<f32> {
    let mut m = p.ch[0].clone();
    if p.ch.len() > 1 {
        for (i, v) in m.iter_mut().enumerate() {
            *v = 0.5 * (*v + p.ch[1][i]);
        }
    }
    m
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    for k in 1..40 {
        let q = x / (2.0 * k as f64);
        term *= q * q;
        sum += term;
        if term < 1e-12 * sum {
            break;
        }
    }
    sum
}

/// Kaiser-windowed sinc resampling of the whole signal to `outFrames` (the C++ `resampleTo`, its own kernel).
fn resample_to(in_: &Planar, out_frames: i64) -> Planar {
    const HALF: i32 = 32;
    const TAPS: usize = 2 * HALF as usize;
    const PHASES: i32 = 512;
    const BETA: f64 = 9.0;
    let n = in_.frames();
    let step = n as f64 / out_frames as f64;
    let norm = 1.0 / bessel_i0(BETA);
    let kernel = |x: f64| -> f64 {
        let rr = x.abs() / HALF as f64;
        if rr >= 1.0 {
            return 0.0;
        }
        let w = bessel_i0(BETA * (1.0 - rr * rr).sqrt()) * norm;
        (if x == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) }) * w
    };
    let mut table = vec![0.0f32; (PHASES as usize + 1) * TAPS];
    for p in 0..=PHASES {
        for k in 0..TAPS {
            table[p as usize * TAPS + k] = kernel((k as i32 - HALF + 1) as f64 - p as f64 / PHASES as f64) as f32;
        }
    }
    let mut out = Planar { ch: Vec::new() };
    for c in &in_.ch {
        let mut y = vec![0.0f32; out_frames as usize];
        for j in 0..out_frames {
            let pos = j as f64 * step;
            let i0 = pos.floor() as i64;
            let phase = (pos - i0 as f64) * PHASES as f64;
            let p = (PHASES - 1).min(phase as i32);
            let g = (phase - p as f64) as f32;
            let k0 = &table[p as usize * TAPS..p as usize * TAPS + TAPS];
            let k1 = &table[(p as usize + 1) * TAPS..(p as usize + 1) * TAPS + TAPS];
            let first = i0 - HALF as i64 + 1;
            let mut a0 = 0.0f32;
            let mut a1 = 0.0f32;
            if first >= 0 && first + TAPS as i64 <= n {
                let x = &c[first as usize..first as usize + TAPS];
                for k in 0..TAPS {
                    a0 += x[k] * k0[k];
                    a1 += x[k] * k1[k];
                }
            } else {
                for k in 0..TAPS {
                    let i = first + k as i64;
                    if i >= 0 && i < n {
                        a0 += c[i as usize] * k0[k];
                        a1 += c[i as usize] * k1[k];
                    }
                }
            }
            y[j as usize] = a0 + (a1 - a0) * g;
        }
        out.ch.push(y);
    }
    out
}

/// 64-sample RMS envelope, one value per 16 frames.
struct RmsEnvelope {
    rms: Vec<f32>,
}
impl RmsEnvelope {
    const HOP: i64 = 16;
    const WIDTH: i64 = 64;
    fn new(x: &[f32]) -> Self {
        let n = x.len() as i64;
        let mut rms = vec![0.0f32; (n / Self::HOP + 1) as usize];
        for (k, v) in rms.iter_mut().enumerate() {
            let from = k as i64 * Self::HOP - Self::WIDTH / 2;
            let mut e = 0.0;
            for i in 0.max(from)..n.min(from + Self::WIDTH) {
                e += x[i as usize] as f64 * x[i as usize] as f64;
            }
            *v = (e / Self::WIDTH as f64).sqrt() as f32;
        }
        Self { rms }
    }
    fn at(&self, frame: i64) -> f32 {
        let k = (frame / Self::HOP).clamp(0, self.rms.len() as i64 - 1);
        self.rms[k as usize]
    }
}

fn correlation(a: &[f32], b: &[f32], n: i64) -> f64 {
    let mut ab = 0.0;
    let mut aa = 0.0;
    let mut bb = 0.0;
    for i in 0..n {
        ab += a[i as usize] as f64 * b[i as usize] as f64;
        aa += a[i as usize] as f64 * a[i as usize] as f64;
        bb += b[i as usize] as f64 * b[i as usize] as f64;
    }
    if aa > 0.0 && bb > 0.0 { ab / (aa * bb).sqrt() } else { 0.0 }
}

/// Puts each detected attack of the input back, unstretched, over the spectral stretcher's output.
fn splice_attacks(out: &mut Planar, in_: &Planar, to_out: &dyn Fn(f64) -> f64, sample_rate: f64, min_rise_db: f64, hold_seconds: f64) {
    let mono = mono_of(in_);
    let attacks = detect_attacks(&mono, sample_rate, min_rise_db);
    if attacks.is_empty() {
        return;
    }
    let n = in_.frames();
    let m = out.frames();
    let fade_in = 16.max((sample_rate * 0.002) as i64);
    let fade_out = 32.max((sample_rate * 0.008) as i64);
    let pre = (sample_rate * 0.004) as i64;
    let pre_roll = (sample_rate * 0.015) as i64;
    let mut last_end = 0i64;
    let search = (sample_rate * 0.006) as i64;
    let hold_max = (sample_rate * hold_seconds) as i64;
    let out_mono = mono_of(out);

    for (a, &o) in attacks.iter().enumerate() {
        let p = to_out(o as f64).round() as i64;
        let shift = p - o; // output index = input index + shift inside the spliced region
        let next_out = if a + 1 < attacks.len() {
            to_out(attacks[a + 1] as f64).round() as i64
        } else {
            m
        };
        let room = next_out - p - pre - fade_in - fade_out;
        if room < fade_out {
            continue;
        }
        let hold = hold_max.min(room);
        // the end of the unstretched part: where stretched and original agree best
        let mut best_end = p + hold;
        let mut best_score = -2.0;
        let mut e = p + fade_out.max(hold - search);
        while e <= p + hold {
            let src = e - shift;
            if e + fade_out > m || src + fade_out > n || src < 0 {
                break;
            }
            let score = correlation(
                &out_mono[e as usize..],
                &mono[src as usize..],
                fade_out,
            );
            if score > best_score {
                best_score = score;
                best_end = e;
            }
            e += 8;
        }
        // fade-in begins here: as early as the pre-roll allows, never before the previous splice's end
        let latest = p - pre - fade_in;
        let start = (p - pre_roll - fade_in).max(last_end.min(latest)).max(shift).max(0);
        if start > latest {
            continue;
        }
        let end = (best_end + fade_out).min(m).min(n + shift);
        last_end = end;

        for c in 0..out.ch.len() {
            let y = &mut out.ch[c];
            let x = &in_.ch[c];
            for i in start..end {
                let mut w = 1.0;
                if i < start + fade_in {
                    w = 0.5 - 0.5 * (PI * (i - start) as f64 / fade_in as f64).cos();
                } else if i >= best_end {
                    w = 0.5 + 0.5 * (PI * (i - best_end) as f64 / fade_out as f64).cos();
                }
                y[i as usize] = ((1.0 - w) * y[i as usize] as f64 + w * x[(i - shift) as usize] as f64) as f32;
            }
        }
    }
}

pub fn preserve_division_beats(preserve: i32) -> f64 {
    const BEATS: [f64; 6] = [4.0, 2.0, 1.0, 0.5, 0.25, 0.125];
    if (0..6).contains(&preserve) { BEATS[preserve as usize] } else { 0.0 }
}

pub fn grid_cuts(frames: i64, out_frames: i64, source_beats: f64, division_beats: f64, to_source: &dyn Fn(f64) -> f64) -> Vec<i64> {
    let mut cuts = Vec::new();
    if frames < 2 || out_frames < 2 || !(source_beats > 0.0) || !(division_beats > 0.0) {
        return cuts;
    }
    let per_beat = out_frames as f64 / source_beats;
    let min_gap = 1.max(frames / 100000);
    let mut k = 1i64;
    loop {
        let y = k as f64 * division_beats * per_beat;
        if y >= out_frames as f64 - 0.5 || k > 1000000 {
            break;
        }
        let x = to_source(y).round() as i64;
        if x > 0 && x < frames && (cuts.is_empty() || x - *cuts.last().unwrap() >= min_gap) {
            cuts.push(x);
        }
        k += 1;
    }
    cuts
}

pub fn beats_envelope_gain_classic(envelope: f32, i: i64, span: i64) -> f32 {
    let e = (envelope as f64 / 100.0).clamp(0.0, 1.0);
    if e >= 1.0 || span <= 0 {
        return 1.0;
    }
    let k = 4.0 * (1.0 - e) / e.max(0.02);
    let x = (1.0 - i as f64 / span as f64).clamp(0.0, 1.0);
    x.powf(k) as f32
}

pub fn beats_envelope_seconds(envelope: f32) -> f64 {
    let e = (envelope as f64).clamp(0.0, 100.0);
    0.0155 * (0.0980 / 0.0155f64).powf(e / 50.0)
}

pub fn beats_envelope_gain(envelope: f32, since_end: i64, sample_rate: f64) -> f32 {
    let e = (envelope as f64).clamp(0.0, 100.0);
    if e >= 100.0 || since_end <= 0 || !(sample_rate > 0.0) {
        return 1.0;
    }
    let tau = beats_envelope_seconds(envelope);
    (-(since_end as f64) / (tau * sample_rate)).exp() as f32
}

pub const BEATS_TURN_SECONDS: f64 = 0.020;

pub fn texture_seed(frames: i64) -> u32 {
    0x190ac5u32 ^ ((frames as u64).wrapping_mul(2654435761) as u32)
}

#[derive(Clone, Copy)]
pub struct Preset {
    pub block_seconds: f64,
    pub interval_seconds: f64,
    pub attack_rise_db: f64,
    pub hold_seconds: f64,
}

pub fn preset_for(method: StretchMethod) -> Preset {
    match method {
        StretchMethod::Transients => Preset { block_seconds: 0.06, interval_seconds: 0.01, attack_rise_db: 6.0, hold_seconds: 0.030 },
        StretchMethod::Mono => Preset { block_seconds: 0.06, interval_seconds: 0.01, attack_rise_db: 9.0, hold_seconds: 0.020 },
        StretchMethod::Beats => Preset { block_seconds: 0.06, interval_seconds: 0.01, attack_rise_db: 6.0, hold_seconds: 0.030 },
        StretchMethod::Tones => Preset { block_seconds: 0.04, interval_seconds: 0.04 / 6.0, attack_rise_db: 0.0, hold_seconds: 0.0 },
        StretchMethod::Texture => Preset { block_seconds: 0.06, interval_seconds: 0.01, attack_rise_db: 0.0, hold_seconds: 0.0 },
        StretchMethod::Complex => Preset { block_seconds: 0.09, interval_seconds: 0.015, attack_rise_db: 0.0, hold_seconds: 0.0 },
        StretchMethod::General => Preset { block_seconds: 0.12, interval_seconds: 0.02, attack_rise_db: 9.0, hold_seconds: 0.020 },
    }
}

pub fn preset_for_modes(method: StretchMethod, modes: &WarpModeSettings) -> Preset {
    let mut preset = preset_for(method);
    let scaled = |preset: &mut Preset, size: f32, default_size: f32| {
        if size == default_size || !(size > 0.0) {
            return;
        }
        let block = (preset.block_seconds * size as f64 / default_size as f64).clamp(0.010, 0.250);
        preset.interval_seconds *= block / preset.block_seconds;
        preset.block_seconds = block;
    };
    if method == StretchMethod::Tones {
        scaled(&mut preset, modes.tones_grain, WarpModeSettings::DEFAULT_TONES_GRAIN);
    } else if method == StretchMethod::Texture {
        scaled(&mut preset, modes.texture_grain, WarpModeSettings::DEFAULT_TEXTURE_GRAIN);
    }
    preset
}

fn spectral_stretch(in_: &Planar, out_frames: i64, sample_rate: f64, block_seconds: f64, interval_seconds: f64) -> Planar {
    let channels = in_.ch.len();
    let mut stretch = SignalsmithStretch::new(1651);
    stretch.configure(
        channels,
        (sample_rate * block_seconds).round() as i32,
        (sample_rate * interval_seconds).round() as i32,
    );
    // exact() needs at least one block (plus an interval) of input: short sounds are padded and the result cut
    let ratio = out_frames as f64 / in_.frames() as f64;
    let min_input = (stretch.block_samples() + 2 * stretch.interval_samples()) as i64 * 2;
    let mut padded;
    let src = if in_.frames() < min_input {
        padded = Planar { ch: in_.ch.clone() };
        for c in &mut padded.ch {
            c.resize(min_input as usize, 0.0);
        }
        &padded
    } else {
        in_
    };
    let padded_out = (src.frames() as f64 * ratio).round() as i64;
    let mut out = Planar {
        ch: vec![vec![0.0f32; padded_out as usize]; channels],
    };
    {
        let inputs: Vec<&[f32]> = src.ch.iter().map(|c| c.as_slice()).collect();
        let mut outputs: Vec<&mut [f32]> = out.ch.iter_mut().map(|c| c.as_mut_slice()).collect();
        stretch.exact(&inputs, src.frames() as i32, &mut outputs, padded_out as i32);
    }
    for c in &mut out.ch {
        c.resize(out_frames as usize, 0.0);
    }
    out
}

/// Signalsmith Stretch along a warp map, in one pass: the playback rate follows the map, 256 output frames at a time.
fn spectral_stretch_mapped(in_: &Planar, map: &StretchMap, sample_rate: f64, block_seconds: f64, interval_seconds: f64) -> Planar {
    let channels = in_.ch.len();
    let out_frames = map.last().map_or(0.0, |p| p.1.round()) as i64;
    let mut stretch = SignalsmithStretch::new(1651);
    stretch.configure(
        channels,
        (sample_rate * block_seconds).round() as i32,
        (sample_rate * interval_seconds).round() as i32,
    );
    let in_latency = stretch.input_latency() as f64;
    let out_latency = stretch.output_latency() as f64;
    let input_for = |output_frame: f64| (stretch_map_source(map, output_frame) + in_latency).round() as i64;

    let mut src = Planar { ch: in_.ch.clone() };
    let need = in_.frames().max(input_for(out_frames as f64 + out_latency) + 16);
    for c in &mut src.ch {
        c.resize(need as usize, 0.0);
    }
    let mut out = Planar {
        ch: vec![vec![0.0f32; out_frames as usize]; channels],
    };
    let mut in_pos = 0.max(input_for(out_latency));
    {
        let inputs: Vec<&[f32]> = src.ch.iter().map(|c| &c[..in_pos as usize]).collect();
        stretch.output_seek(&inputs, in_pos as i32);
    }
    const CHUNK: i64 = 256;
    let mut o = 0i64;
    while o < out_frames {
        if o & (CHUNK * 64 - 1) == 0 && cancelled() {
            break;
        }
        let length = CHUNK.min(out_frames - o);
        let in_end = input_for(o as f64 + length as f64 + out_latency).clamp(in_pos, need);
        let inputs: Vec<&[f32]> = src.ch.iter().map(|c| &c[in_pos as usize..]).collect();
        let mut outputs: Vec<&mut [f32]> = out.ch.iter_mut().map(|c| &mut c[o as usize..]).collect();
        stretch.process(&inputs, (in_end - in_pos) as i32, &mut outputs, length as i32);
        in_pos = in_end;
        o += CHUNK;
    }
    out
}

// --- attacks and Beats cuts --------------------------------------------------------------------------------------

pub fn detect_attacks(mono: &[f32], sample_rate: f64, min_rise_db: f64) -> Vec<i64> {
    let frames = mono.len() as i64;
    let mut found = Vec::new();
    if frames < 256 {
        return found;
    }
    // the envelope of the first difference
    let mut slope = vec![0.0f32; frames as usize];
    slope[0] = mono[0];
    for i in 1..frames as usize {
        slope[i] = mono[i] - mono[i - 1];
    }
    let env = RmsEnvelope::new(&slope);
    let r = &env.rms;
    let peak = r.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    if peak <= 0.0 {
        return found;
    }
    let floor_level = peak * 0.02;
    let rise_factor = 10.0f64.powf(min_rise_db / 20.0) as f32;
    let ahead = 1.max(((sample_rate * 0.003) as i64) / RmsEnvelope::HOP);
    let behind = 1.max(((sample_rate * 0.010) as i64) / RmsEnvelope::HOP);
    let min_gap = (sample_rate * 0.05) as i64;
    let mut candidates: Vec<(i64, f32)> = Vec::new();
    let mut k = behind;
    while k + ahead < r.len() as i64 {
        let mut before = 0.0f32;
        for j in k - behind..k {
            before = before.max(r[j as usize]);
        }
        let after = r[(k + ahead) as usize];
        if after >= floor_level {
            let rise = after / before.max(peak * 1e-4);
            if rise >= rise_factor {
                candidates.push((k * RmsEnvelope::HOP, rise));
            }
        }
        k += 1;
    }
    // keep the strongest of each cluster, at least min_gap apart
    candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    for (frame, _) in candidates {
        if !found.iter().any(|f| (f - frame).abs() < min_gap) {
            found.push(frame);
        }
    }
    found.sort_unstable();
    // to the sample: the first 8-frame step whose level reaches half the attack's peak
    let look = (sample_rate * 0.012) as i64;
    for f in &mut found {
        let from = 0.max(*f - (sample_rate * 0.002) as i64);
        let to = (frames - 8).min(*f + look);
        let mut peak_step = 0.0f64;
        let mut i = from;
        while i < to {
            let mut e = 0.0f64;
            for j in i..i + 8 {
                e = e.max(mono[j as usize].abs() as f64);
            }
            peak_step = peak_step.max(e);
            i += 8;
        }
        let mut i = from;
        while i < to {
            let mut e = 0.0f64;
            let mut at = i;
            for j in i..i + 8 {
                if mono[j as usize].abs() as f64 > e {
                    e = mono[j as usize].abs() as f64;
                    at = j;
                }
            }
            if e >= 0.5 * peak_step {
                *f = at;
                break;
            }
            i += 8;
        }
    }
    found
}

pub fn beats_cuts(mono: &[f32], sample_rate: f64, measured: bool) -> Vec<i64> {
    let mut cuts = detect_attacks(mono, sample_rate, 6.0);
    let n = mono.len() as i64;
    // each cut moves to where the attack rises fastest
    {
        let mut sum = vec![0.0f64; n as usize + 1];
        for i in 0..n as usize {
            sum[i + 1] = sum[i] + mono[i] as f64 * mono[i] as f64;
        }
        let w = 8.max((sample_rate * 0.010).round() as i64);
        let hop = 1.max((sample_rate * 0.0005).round() as i64);
        let rms = |at: i64| ((sum[(at + w) as usize] - sum[at as usize]) / w as f64).sqrt();
        for c in &mut cuts {
            let from = 0.max(*c - (sample_rate * 0.030) as i64);
            let to = (n - 2 * w).min(*c + (sample_rate * 0.050) as i64);
            let mut steepest = -1.0;
            let mut k = from;
            while k < to {
                let rise = rms(k + w) - rms(k);
                if rise > steepest {
                    steepest = rise;
                    *c = if measured { k + w } else { k };
                }
                k += hop;
            }
        }
        cuts.sort_unstable();
        let min_gap = (sample_rate * 0.010) as i64;
        cuts.dedup_by(|a, b| (*b - *a).abs() < min_gap);
    }
    cuts.retain(|&c| c > 0 && c < n);
    cuts
}

pub fn beats_cuts_of_law(mono: &[f32], sample_rate: f64, beats_law: u8) -> Vec<i64> {
    if beats_law == WarpModeSettings::BEATS_LAW_CLASSIC {
        return beats_cuts(mono, sample_rate, false);
    }
    let cuts = beats_cuts(mono, sample_rate, true);
    if beats_law >= WarpModeSettings::BEATS_LAW_PITCH_AWARE {
        warpengine::pitch_aware_cuts(mono, mono.len() as i64, sample_rate, &cuts)
    } else {
        cuts
    }
}

fn cubic_at(x: &[f32], a: i64, length: i64, at: i64, f: f32) -> f32 {
    let get = |j: i64| x[(a + j.clamp(0, length - 1)) as usize];
    let y0 = get(at - 1);
    let y1 = get(at);
    let y2 = get(at + 1);
    let y3 = get(at + 2);
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * f + c2) * f + c1) * f + y1
}

#[allow(clippy::too_many_arguments)]
fn beats_stretch_classic(
    in_: &Planar,
    out_frames: i64,
    sample_rate: f64,
    semitones: f64,
    to_out: &dyn Fn(f64) -> f64,
    modes: &WarpModeSettings,
    source_beats: f64,
    to_source: Option<&dyn Fn(f64) -> f64>,
) -> Planar {
    let n = in_.frames();
    let mono = mono_of(in_);
    let division = preserve_division_beats(modes.beats_preserve as i32);
    let mut cuts = if division > 0.0 && source_beats > 0.0 && to_source.is_some() {
        grid_cuts(n, out_frames, source_beats, division, to_source.unwrap())
    } else {
        beats_cuts(&mono, sample_rate, false)
    };
    let loop_mode = (modes.beats_loop as i32).min(2);
    let envelope = modes.beats_envelope.clamp(0.0, 100.0);
    cuts.insert(0, 0);
    cuts.push(n);
    let fade = 16.max((sample_rate * 0.016).round() as i64);
    let speed = if semitones == 0.0 { 1.0 } else { 2.0f64.powf(semitones / 12.0) };
    let weight = |k: usize, i: i64, own: i64| -> f32 {
        let mut w = 1.0f32;
        if k > 0 && i < fade {
            w = i as f32 / fade as f32;
        }
        if i >= own {
            w *= 1.0 - (i - own) as f32 / fade as f32;
        }
        w
    };
    let mut out = Planar {
        ch: vec![vec![0.0f32; out_frames as usize]; in_.ch.len()],
    };
    for k in 0..cuts.len() - 1 {
        let a = cuts[k];
        let length = cuts[k + 1] - a;
        let o0 = (to_out(a as f64).round() as i64).clamp(0, out_frames);
        let last = k + 2 == cuts.len();
        let o1 = if last {
            out_frames
        } else {
            (to_out(cuts[k + 1] as f64).round() as i64).clamp(o0, out_frames)
        };
        let span = (out_frames - o0).min((o1 - o0) + if last { 0 } else { fade });
        if length <= 0 || span <= 0 {
            continue;
        }
        if speed == 1.0 {
            let period = 2 * length;
            for i in 0..span {
                let mut w = weight(k, i, o1 - o0);
                let src;
                if loop_mode == 2 {
                    let m = i % period;
                    src = a + if m < length { m } else { period - 1 - m };
                } else if loop_mode == 1 {
                    src = a + i % length;
                } else {
                    if i >= length + fade || a + i >= n {
                        break;
                    }
                    if i >= length {
                        w *= 1.0 - (i - length) as f32 / fade as f32;
                    }
                    src = a + i;
                }
                if envelope < 100.0 {
                    w *= beats_envelope_gain_classic(envelope, i, o1 - o0);
                }
                for c in 0..in_.ch.len() {
                    out.ch[c][(o0 + i) as usize] += w * in_.ch[c][src as usize];
                }
            }
            continue;
        }
        // the piece resampled
        let played = 1.max(((length - 1) as f64 / speed).floor() as i64 + 1);
        let period = 2 * played;
        for i in 0..span {
            let m = i % period;
            let mut w = weight(k, i, o1 - o0);
            let t;
            if loop_mode == 2 {
                t = (if m < played { m } else { period - 1 - m }) as f64 * speed;
            } else if loop_mode == 1 {
                t = (i % played) as f64 * speed;
            } else {
                if i >= played {
                    break;
                }
                t = i as f64 * speed;
                if i >= played - played.min(fade) {
                    w *= (played - i) as f32 / played.min(fade) as f32;
                }
            }
            if envelope < 100.0 {
                w *= beats_envelope_gain_classic(envelope, i, o1 - o0);
            }
            let at = t as i64;
            let f = (t - at as f64) as f32;
            for c in 0..in_.ch.len() {
                out.ch[c][(o0 + i) as usize] += w * cubic_at(&in_.ch[c], a, length, at, f);
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn beats_stretch(
    in_: &Planar,
    out_frames: i64,
    sample_rate: f64,
    semitones: f64,
    to_out: &dyn Fn(f64) -> f64,
    modes: &WarpModeSettings,
    source_beats: f64,
    to_source: Option<&dyn Fn(f64) -> f64>,
) -> Planar {
    if modes.beats_law == WarpModeSettings::BEATS_LAW_CLASSIC {
        return beats_stretch_classic(in_, out_frames, sample_rate, semitones, to_out, modes, source_beats, to_source);
    }
    let n = in_.frames();
    let mono = mono_of(in_);
    let division = preserve_division_beats(modes.beats_preserve as i32);
    let on_grid_source = division > 0.0 && source_beats > 0.0 && to_source.is_some();
    let mut cuts = if on_grid_source {
        grid_cuts(n, out_frames, source_beats, division, to_source.unwrap())
    } else {
        beats_cuts_of_law(&mono, sample_rate, modes.beats_law)
    };
    let loop_mode = (modes.beats_loop as i32).min(2);
    let envelope = modes.beats_envelope.clamp(0.0, 100.0);
    cuts.insert(0, 0);
    cuts.push(n);
    let fade = 16.max((sample_rate * 0.016).round() as i64);
    let speed = if semitones == 0.0 { 1.0 } else { 2.0f64.powf(semitones / 12.0) };
    let on_grid = on_grid_source;
    let fade_in_len = if on_grid { fade } else { 1.max((sample_rate * 0.002).round() as i64) };
    let weight = |k: usize, i: i64, own: i64| -> f32 {
        let mut w = 1.0f32;
        if k > 0 && i < fade_in_len {
            w = i as f32 / fade_in_len as f32;
        }
        if i >= own {
            w *= 1.0 - (i - own) as f32 / fade as f32;
        }
        w
    };
    #[derive(Clone, Copy, Default)]
    struct Read {
        pos: f64,
        pos2: f64,
        mix: f32,
        gain: f32,
        stop: bool,
    }
    let turn_frames = if on_grid { 0 } else { (sample_rate * BEATS_TURN_SECONDS).round() as i64 };
    let loop_xfade = 8.max((sample_rate * 0.005).round() as i64);
    let off_fade = 8.max((sample_rate * 0.010).round() as i64);
    let read_of = |i: i64, own: i64, fills: bool| -> Read {
        let mut r = Read { gain: 1.0, pos2: -1.0, ..Read::default() };
        if !fills {
            r.pos = i as f64;
        } else if i < own && (loop_mode == 0 || i < own - turn_frames || own < 4 * turn_frames) {
            r.pos = i as f64;
            if loop_mode == 0 && i >= own - own.min(off_fade) {
                r.gain = (own - i) as f32 / own.min(off_fade) as f32;
            }
        } else if loop_mode == 0 {
            r.stop = true;
        } else {
            let turn = if own < 4 * turn_frames { own } else { own - turn_frames };
            let mid = turn / 2;
            let seg = 1.max(turn - mid);
            let u = i - turn;
            if loop_mode == 2 {
                let m = u % (2 * seg);
                r.pos = if m < seg { (turn - 1 - m) as f64 } else { (mid + (m - seg)) as f64 };
            } else {
                let m = u % seg;
                r.pos = (mid + m) as f64;
                if m < loop_xfade {
                    r.pos2 = (turn + m) as f64;
                    r.mix = m as f32 / loop_xfade as f32;
                }
            }
        }
        if envelope < 100.0 && i >= own {
            r.gain *= beats_envelope_gain(envelope, i - own, sample_rate);
        }
        r
    };
    let mut out = Planar {
        ch: vec![vec![0.0f32; out_frames as usize]; in_.ch.len()],
    };
    let mut previous_cut = false;
    for k in 0..cuts.len() - 1 {
        let a = cuts[k];
        let length = cuts[k + 1] - a;
        let o0 = (to_out(a as f64).round() as i64).clamp(0, out_frames);
        let last = k + 2 == cuts.len();
        let o1 = if last {
            out_frames
        } else {
            (to_out(cuts[k + 1] as f64).round() as i64).clamp(o0, out_frames)
        };
        let span = (out_frames - o0).min((o1 - o0) + if last { 0 } else { fade });
        if length <= 0 || span <= 0 {
            continue;
        }
        let own = if speed == 1.0 {
            length
        } else {
            1.max(((length - 1) as f64 / speed).floor() as i64 + 1)
        };
        let fills = o1 - o0 > own;
        let fade_in = loop_mode != 0 || previous_cut;
        previous_cut = !fills;
        for i in 0..span {
            let r = read_of(i, own, fills);
            if r.stop {
                break;
            }
            let w = (if fade_in {
                weight(k, i, o1 - o0)
            } else if i >= o1 - o0 {
                1.0 - (i - o1 + o0) as f32 / fade as f32
            } else {
                1.0
            }) * r.gain;
            for c in 0..in_.ch.len() {
                let sample = |pos: f64| -> f32 {
                    if speed == 1.0 {
                        in_.ch[c][(n - 1).min(a + pos as i64) as usize]
                    } else {
                        let t = pos * speed;
                        let at = t as i64;
                        cubic_at(&in_.ch[c], a, length, at, (t - at as f64) as f32)
                    }
                };
                let mut v = sample(r.pos);
                if r.pos2 >= 0.0 {
                    v = r.mix * v + (1.0 - r.mix) * sample(r.pos2);
                }
                out.ch[c][(o0 + i) as usize] += w * v;
            }
        }
    }
    out
}

fn granular_texture(method: StretchMethod, modes: &WarpModeSettings) -> bool {
    method == StretchMethod::Texture && modes.warp_law >= WarpModeSettings::WARP_LAW_MEASURED
}

fn texture_stretch(in_: &Planar, out_frames: i64, sample_rate: f64, to_source: &dyn Fn(f64) -> f64, modes: &WarpModeSettings, semitones: f64) -> Planar {
    let ch = warpengine::texture(
        &in_.ch,
        out_frames,
        sample_rate,
        to_source,
        modes.texture_grain as f64,
        modes.texture_flux as f64,
        texture_seed(in_.frames()),
        2.0f64.powf(semitones.clamp(-48.0, 48.0) / 12.0),
    );
    Planar { ch }
}

fn pro_stretch(in_: &Planar, out_frames: i64, sample_rate: f64, semitones: f64, modes: &WarpModeSettings, map: Option<&StretchMap>) -> Planar {
    let factor = 2.0f64.powf(semitones.clamp(-48.0, 48.0) / 12.0);
    let preset = Preset { block_seconds: 0.1, interval_seconds: 0.025, attack_rise_db: 0.0, hold_seconds: 0.0 };
    let stretched = if let Some(map) = map {
        let scaled: StretchMap = map.iter().map(|&(a, b)| (a, b * factor)).collect();
        spectral_stretch_mapped(in_, &scaled, sample_rate, preset.block_seconds, preset.interval_seconds)
    } else {
        spectral_stretch(
            in_,
            1.max((out_frames as f64 * factor).round() as i64),
            sample_rate,
            preset.block_seconds,
            preset.interval_seconds,
        )
    };
    let mut ch = warpengine::resample_to(&stretched.ch, out_frames);
    warpengine::keep_formants(
        &mut ch,
        sample_rate,
        factor,
        (modes.pro_formants as f64).clamp(0.0, 100.0) / 100.0,
        modes.pro_envelope as f64,
    );
    Planar { ch }
}

pub fn stretch_bakes_pitch(method: StretchMethod, modes: &WarpModeSettings) -> bool {
    method == StretchMethod::Beats
        || granular_texture(method, modes)
        || (method == StretchMethod::Complex && modes.complex_pro && modes.warp_law >= WarpModeSettings::WARP_LAW_MEASURED)
}

fn stretch_with(in_: &SampleData, ratio: f64, preset: Preset) -> SampleData {
    let planar = planar_of(in_);
    let frames = planar.frames();
    let out_frames = 1.max((frames as f64 * ratio).round() as i64);
    let mut out = spectral_stretch(&planar, out_frames, in_.sample_rate, preset.block_seconds, preset.interval_seconds);
    if preset.attack_rise_db > 0.0 {
        let ratio = out_frames as f64 / frames as f64;
        splice_attacks(&mut out, &planar, &|x| x * ratio, in_.sample_rate, preset.attack_rise_db, preset.hold_seconds);
    }
    sample_of(out, in_)
}

/// `ratio` = output duration / input duration (2 = twice as long, same pitch).
pub fn time_stretch(in_: &SampleData, ratio: f64, method: StretchMethod, semitones: f64, options: &StretchOptions) -> Option<SampleData> {
    if cancelled() {
        return None;
    }
    let mut semitones = semitones;
    let frames = in_.frames();
    if !stretch_bakes_pitch(method, &options.modes) {
        semitones = 0.0;
    }
    // the granular Texture runs at any ratio
    if frames >= 4 && ratio > 0.0 && (semitones != 0.0 || granular_texture(method, &options.modes)) {
        let out_frames = 1.max((frames as f64 * ratio.clamp(0.05, 20.0)).round() as i64);
        let r = out_frames as f64 / frames as f64;
        if method == StretchMethod::Beats {
            return Some(sample_of(
                beats_stretch(
                    &planar_of(in_),
                    out_frames,
                    in_.sample_rate,
                    semitones.clamp(-48.0, 48.0),
                    &|x| x * r,
                    &options.modes,
                    options.source_beats,
                    Some(&|y| y / r),
                ),
                in_,
            ));
        }
        if granular_texture(method, &options.modes) {
            return Some(sample_of(
                texture_stretch(&planar_of(in_), out_frames, in_.sample_rate, &|y| y / r, &options.modes, semitones),
                in_,
            ));
        }
        return Some(sample_of(
            pro_stretch(&planar_of(in_), out_frames, in_.sample_rate, semitones, &options.modes, None),
            in_,
        ));
    }
    if frames < 4 || !(ratio > 0.0) || (ratio - 1.0).abs() < 1e-9 {
        return Some(in_.clone());
    }
    let ratio = ratio.clamp(0.05, 20.0);
    let out_frames = 1.max((frames as f64 * ratio).round() as i64);
    let planar = planar_of(in_);
    if (ratio - 1.0).abs() <= RESAMPLE_TOLERANCE {
        return Some(sample_of(resample_to(&planar, out_frames), in_));
    }
    let r = out_frames as f64 / frames as f64;
    let linear = move |x: f64| x * r;
    if method == StretchMethod::Beats {
        return Some(sample_of(
            beats_stretch(&planar, out_frames, in_.sample_rate, 0.0, &linear, &options.modes, options.source_beats, Some(&|y| y / r)),
            in_,
        ));
    }
    let preset = preset_for_modes(method, &options.modes);
    let mut out = spectral_stretch(&planar, out_frames, in_.sample_rate, preset.block_seconds, preset.interval_seconds);
    if preset.attack_rise_db > 0.0 {
        splice_attacks(&mut out, &planar, &linear, in_.sample_rate, preset.attack_rise_db, preset.hold_seconds);
    }
    Some(sample_of(out, in_))
}

pub fn stretch_map_output(map: &StretchMap, x: f64) -> f64 {
    if map.len() < 2 {
        return x;
    }
    let mut i = 1;
    while i + 1 < map.len() && x > map[i].0 {
        i += 1;
    }
    let a = map[i - 1];
    let b = map[i];
    a.1 + (x - a.0) * (b.1 - a.1) / (1e-12f64).max(b.0 - a.0)
}

pub fn stretch_map_source(map: &StretchMap, y: f64) -> f64 {
    if map.len() < 2 {
        return y;
    }
    let mut i = 1;
    while i + 1 < map.len() && y > map[i].1 {
        i += 1;
    }
    let a = map[i - 1];
    let b = map[i];
    a.0 + (y - a.1) * (b.0 - a.0) / (1e-12f64).max(b.1 - a.1)
}

/// A channel's warp markers as the map that stretches a source of `frames` frames at `sampleRate` to `outFrames`.
pub fn warp_stretch_map(warp: &[WarpPoint], frames: f64, sample_rate: f64, out_frames: f64) -> StretchMap {
    if warp.len() < 2 || !(frames > 0.0) || !(sample_rate > 0.0) || !(out_frames > 0.0) {
        return Vec::new();
    }
    let mut w = warp.to_vec();
    w.sort_by(|a, b| a.seconds.partial_cmp(&b.seconds).unwrap_or(std::cmp::Ordering::Equal));
    let mut m: Vec<WarpPoint> = Vec::new();
    for p in w {
        if m.is_empty() || (p.seconds > m.last().unwrap().seconds + 1e-9 && p.beats > m.last().unwrap().beats + 1e-9) {
            m.push(p);
        }
    }
    if m.len() < 2 {
        return Vec::new();
    }
    let beats: StretchMap = m.iter().map(|p| (p.seconds, p.beats)).collect(); // sample seconds -> beats
    let end = frames / sample_rate;
    let b0 = stretch_map_output(&beats, 0.0);
    let b1 = stretch_map_output(&beats, end);
    if !(b1 > b0) {
        return Vec::new();
    }
    let scale = out_frames / (b1 - b0);
    let mut map: StretchMap = vec![(0.0, 0.0)];
    for p in &m {
        if p.seconds > 0.0 && p.seconds < end {
            let x = p.seconds * sample_rate;
            let y = (p.beats - b0) * scale;
            if x > map.last().unwrap().0 + 0.5 && y > map.last().unwrap().1 + 0.5 {
                map.push((x, y));
            }
        }
    }
    if map.len() > 1 && (!(out_frames > map.last().unwrap().1 + 0.5) || !(frames > map.last().unwrap().0 + 0.5)) {
        map.pop();
    }
    map.push((frames, out_frames));
    // one tempo: no map
    let overall = out_frames / frames;
    let mut bends = false;
    for i in 1..map.len() {
        let r = (map[i].1 - map[i - 1].1) / (map[i].0 - map[i - 1].0);
        bends = bends || (r / overall - 1.0).abs() > 1e-4;
    }
    if bends && map.len() >= 3 { map } else { Vec::new() }
}

/// The stretch along a warp map.
pub fn time_stretch_mapped(in_: &SampleData, map: &StretchMap, method: StretchMethod, semitones: f64, options: &StretchOptions) -> Option<SampleData> {
    if cancelled() {
        return None;
    }
    let frames = in_.frames();
    let plain = || {
        let ratio = if frames > 0 && !map.is_empty() { map.last().unwrap().1 / frames as f64 } else { 1.0 };
        time_stretch(in_, ratio, method, semitones, options)
    };
    if map.len() < 3
        || frames < 4
        || (map.last().unwrap().0 - frames as f64).abs() > 0.5
        || map[0] != (0.0, 0.0)
    {
        return plain();
    }
    for i in 1..map.len() {
        let dx = map[i].0 - map[i - 1].0;
        let dy = map[i].1 - map[i - 1].1;
        if !(dx > 0.0) || !(dy > 0.0) || dy / dx < 0.05 || dy / dx > 20.0 {
            return plain();
        }
    }
    let mut semitones = semitones;
    if !stretch_bakes_pitch(method, &options.modes) {
        semitones = 0.0;
    }
    let out_frames = 1.max(map.last().unwrap().1.round() as i64);
    let planar = planar_of(in_);
    let to_out = |x: f64| stretch_map_output(map, x);
    if method == StretchMethod::Beats {
        return Some(sample_of(
            beats_stretch(
                &planar,
                out_frames,
                in_.sample_rate,
                semitones.clamp(-48.0, 48.0),
                &to_out,
                &options.modes,
                options.source_beats,
                Some(&|y| stretch_map_source(map, y)),
            ),
            in_,
        ));
    }
    if granular_texture(method, &options.modes) {
        return Some(sample_of(
            texture_stretch(&planar, out_frames, in_.sample_rate, &|y| stretch_map_source(map, y), &options.modes, semitones),
            in_,
        ));
    }
    if semitones != 0.0 {
        return Some(sample_of(
            pro_stretch(&planar, out_frames, in_.sample_rate, semitones, &options.modes, Some(map)),
            in_,
        ));
    }
    let preset = preset_for_modes(method, &options.modes);
    let mut out = spectral_stretch_mapped(&planar, map, in_.sample_rate, preset.block_seconds, preset.interval_seconds);
    if preset.attack_rise_db > 0.0 {
        splice_attacks(&mut out, &planar, &to_out, in_.sample_rate, preset.attack_rise_db, preset.hold_seconds);
    }
    Some(sample_of(out, in_))
}

pub fn stretch_options_of(sampler: &SamplerSettings) -> StretchOptions {
    StretchOptions {
        modes: sampler.warp_modes.clone(),
        source_beats: sampler.stretch_beats as f64,
    }
}

fn num(v: f64) -> String {
    // C++ uses "%.6g"; this keeps six significant-ish digits without trailing zeros
    let s = format!("{:.6}", v);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub fn stretch_options_key(o: &StretchOptions, method: StretchMethod) -> String {
    let d = WarpModeSettings::default();
    let mut key = String::new();
    if method == StretchMethod::Beats {
        if o.modes.beats_law == WarpModeSettings::BEATS_LAW_CLASSIC {
            key += "|classic";
        } else if o.modes.beats_law >= WarpModeSettings::BEATS_LAW_PITCH_AWARE {
            key += "|pa";
        }
        if o.modes.beats_preserve != d.beats_preserve && preserve_division_beats(o.modes.beats_preserve as i32) > 0.0 {
            key += &format!("|bp{}@{}", o.modes.beats_preserve, num(o.source_beats));
        }
        if (o.modes.beats_loop as i32).min(2) != d.beats_loop as i32 {
            key += &format!("|bl{}", (o.modes.beats_loop as i32).min(2));
        }
        if o.modes.beats_envelope.clamp(0.0, 100.0) < 100.0 {
            key += &format!("|be{}", num(o.modes.beats_envelope as f64));
        }
    } else if method == StretchMethod::Tones && o.modes.tones_grain != d.tones_grain {
        key += &format!("|tg{}", num(o.modes.tones_grain as f64));
    } else if granular_texture(method, &o.modes) {
        key += &format!("|gx{}f{}", num(o.modes.texture_grain as f64), num(o.modes.texture_flux as f64));
    } else if method == StretchMethod::Texture && o.modes.texture_grain != d.texture_grain {
        key += &format!("|xg{}", num(o.modes.texture_grain as f64));
    } else if method == StretchMethod::Complex && stretch_bakes_pitch(method, &o.modes) {
        key += &format!("|pro{},{}", num(o.modes.pro_formants as f64), num(o.modes.pro_envelope as f64));
    }
    key
}

pub fn stretch_method_for_fl_mode(fl_mode: i32) -> StretchMethod {
    match fl_mode {
        2 | 8 | 9 => StretchMethod::Mono,
        3 | 4 | 7 => StretchMethod::Transients,
        _ => StretchMethod::General,
    }
}

/// A precomputed/trimmed span stretched, its end faded to zero and its span info carried over.
pub fn time_stretch_span(span: &SampleData, ratio: f64, method: StretchMethod, semitones: f64, options: &StretchOptions) -> Option<SampleData> {
    let mut out = time_stretch(span, ratio, method, semitones, options)?;
    let fade = (out.frames() as i64).min((out.sample_rate * 0.001).round() as i64);
    for i in 0..fade {
        let g = (0.5 - 0.5 * (PI * i as f64 / 1.max(fade) as f64).cos()) as f32;
        let at = out.frames() as usize - 1 - i as usize;
        out.left[at] *= g;
        if !out.right.is_empty() {
            out.right[at] *= g;
        }
    }
    copy_span_info(span, &mut out);
    Some(out)
}

pub fn copy_span_info(span: &SampleData, out: &mut SampleData) {
    out.cropped = span.cropped;
    out.crop_from = span.crop_from;
    out.crop_to = span.crop_to;
    out.acid_beats = span.acid_beats;
    if span.loop_start >= 0 && span.loop_end > span.loop_start {
        let scale = out.frames() as f64 / 1.max(span.frames()) as f64;
        out.loop_start = (span.loop_start as f64 * scale).round() as i64;
        out.loop_end = (span.loop_end as f64 * scale).round().max(1.0) as i64;
        out.loop_end = out.loop_end.max(out.loop_start + 1);
    }
}

// --- cancellation -----------------------------------------------------------------------------------------------

thread_local! {
    static CANCEL_FLAG: std::cell::Cell<*const AtomicBool> = const { std::cell::Cell::new(std::ptr::null()) };
}

/// While one lives on a thread, the long stretch loops stop early once `flag` turns true.
pub struct CancelScope {
    previous: *const AtomicBool,
}

impl CancelScope {
    pub fn new(flag: &AtomicBool) -> Self {
        let previous = CANCEL_FLAG.with(|f| f.get());
        CANCEL_FLAG.with(|f| f.set(flag as *const AtomicBool));
        Self { previous }
    }
}
impl Drop for CancelScope {
    fn drop(&mut self) {
        CANCEL_FLAG.with(|f| f.set(self.previous));
    }
}

pub fn cancelled() -> bool {
    let p = CANCEL_FLAG.with(|f| f.get());
    // SAFETY: the CancelScope keeps the flag alive for its whole lifetime, as the C++ raw pointer contract does.
    !p.is_null() && unsafe { (*p).load(Ordering::Relaxed) }
}

// --- the voice pitch shifter -------------------------------------------------------------------------------------

/// A voice's real-time pitch shifter: the source read `factor` times faster, stretched back to its length.
pub struct VoicePitchShifter {
    engine: Option<SignalsmithStretch>,
    rate: f64,
}

impl Default for VoicePitchShifter {
    fn default() -> Self {
        Self { engine: None, rate: 44100.0 }
    }
}

impl VoicePitchShifter {
    pub const MIN_FACTOR: f64 = 0.25;
    pub const MAX_FACTOR: f64 = 4.0;
    pub const MIN_CLIP_FACTOR: f64 = 1.0 / 16.0;
    pub const MAX_CLIP_FACTOR: f64 = 16.0;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn allocate(&mut self, sample_rate: f64, method: StretchMethod) {
        let sample_rate = if !sample_rate.is_finite() || sample_rate < 8000.0 { 44100.0 } else { sample_rate };
        self.rate = sample_rate;
        let block = if method == StretchMethod::Transients || method == StretchMethod::Beats { 0.08 } else { 0.1 };
        let mut e = SignalsmithStretch::new(162); // fixed seed: renders repeat exactly
        e.configure(2, (sample_rate * block).round() as i32, (sample_rate * block / 4.0).round() as i32);
        self.engine = Some(e);
    }
    pub fn ready(&self) -> bool {
        self.engine.is_some()
    }
    pub fn prime_length(&self, factor: f64) -> i32 {
        let Some(e) = &self.engine else { return 0 };
        let factor = factor.clamp(Self::MIN_CLIP_FACTOR, Self::MAX_CLIP_FACTOR);
        e.output_seek_length((1.0 / factor) as f32) + 1
    }
    pub fn max_prime_length(&self) -> i32 {
        self.prime_length(Self::MIN_FACTOR)
    }
    pub fn max_clip_prime_length(&self) -> i32 {
        self.prime_length(Self::MIN_CLIP_FACTOR)
    }
    /// `l`/`r` (r may equal l): primeLength (factor) frames of the transposed source from the note's start.
    pub fn start(&mut self, l: &[f32], r: &[f32], frames: i32) {
        if let Some(e) = &mut self.engine {
            e.output_seek(&[l, r], frames);
        }
    }
    pub fn process(&mut self, in_l: &[f32], in_r: &[f32], in_frames: i32, out_l: &mut [f32], out_r: &mut [f32], out_frames: i32) {
        if let Some(e) = &mut self.engine {
            e.process(&[in_l, in_r], in_frames, &mut [out_l, out_r], out_frames);
        }
    }
    /// The stretcher's output latency (frames).
    pub fn output_latency(&self) -> i32 {
        self.engine.as_ref().map_or(0, |e| e.output_latency())
    }
}

// --- the rack's stock of fresh voice pitch shifters --------------------------------------------------------------

use std::sync::{Arc, Mutex, OnceLock, Weak};

/// The rack's stock of fresh voice pitch shifters, by analysis-block kind.
pub struct ShifterStock {
    rate: f64,
    makes_on_demand: bool,
    slots: [Mutex<Vec<Option<VoicePitchShifter>>>; 2],
    wanted: Mutex<[usize; 2]>,
    fill: Mutex<()>,
    misses: std::sync::atomic::AtomicI32,
    taken: std::sync::atomic::AtomicI32,
}

impl ShifterStock {
    pub const KINDS: usize = 2;
    pub const CAPACITY: usize = 128;
    pub const LIVE_RESERVE: usize = 4;

    pub fn kind_of(method: StretchMethod) -> usize {
        if method == StretchMethod::Transients || method == StretchMethod::Beats { 1 } else { 0 }
    }

    pub fn new(sample_rate: f64, offline: bool) -> Arc<Self> {
        let stock = Arc::new(Self {
            rate: sample_rate,
            makes_on_demand: offline && !shifterstock::strict(),
            slots: [Mutex::new(Vec::new()), Mutex::new(Vec::new())],
            wanted: Mutex::new([0, 0]),
            fill: Mutex::new(()),
            misses: std::sync::atomic::AtomicI32::new(0),
            taken: std::sync::atomic::AtomicI32::new(0),
        });
        shifterstock::enlist(&stock);
        stock
    }

    pub fn sample_rate(&self) -> f64 {
        self.rate
    }
    pub fn offline(&self) -> bool {
        self.makes_on_demand
    }

    /// A fresh shifter of that kind (not from the stock).
    pub fn make(&self, kind: usize) -> VoicePitchShifter {
        let mut s = VoicePitchShifter::new();
        s.allocate(self.rate, if kind == 1 { StretchMethod::Transients } else { StretchMethod::General });
        s
    }

    pub fn max_prime_length(&self, kind: usize) -> i32 {
        self.make(kind).max_prime_length()
    }
    pub fn max_clip_prime_length(&self, kind: usize) -> i32 {
        self.make(kind).max_clip_prime_length()
    }

    pub fn set_reserve(&self, kind: usize, count: usize) {
        let _l = self.fill.lock().unwrap();
        self.wanted.lock().unwrap()[kind.min(1)] = count.min(Self::CAPACITY);
    }

    pub fn top_up(&self) {
        let _l = self.fill.lock().unwrap();
        let wanted = *self.wanted.lock().unwrap();
        for kind in 0..Self::KINDS {
            let mut slots = self.slots[kind].lock().unwrap();
            let mut missing = wanted[kind].saturating_sub(slots.iter().filter(|s| s.is_some()).count());
            if missing == 0 {
                continue;
            }
            for slot in slots.iter_mut() {
                if missing == 0 {
                    break;
                }
                if slot.is_none() {
                    *slot = Some(self.make(kind));
                    missing -= 1;
                }
            }
            while missing > 0 && slots.len() < Self::CAPACITY {
                slots.push(Some(self.make(kind)));
                missing -= 1;
            }
        }
    }

    pub fn take(&self, kind: usize) -> Option<VoicePitchShifter> {
        let kind = kind.min(1);
        {
            let mut slots = self.slots[kind].lock().unwrap();
            for slot in slots.iter_mut() {
                if let Some(s) = slot.take() {
                    self.taken.fetch_add(1, Ordering::Relaxed);
                    return Some(s);
                }
            }
        }
        if self.makes_on_demand {
            self.taken.fetch_add(1, Ordering::Relaxed);
            return Some(self.make(kind));
        }
        self.misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    pub fn ready(&self, kind: usize) -> usize {
        self.slots[kind.min(1)].lock().unwrap().iter().filter(|s| s.is_some()).count()
    }
    pub fn missed(&self) -> i32 {
        self.misses.load(Ordering::Relaxed)
    }
    pub fn handed_out(&self) -> i32 {
        self.taken.load(Ordering::Relaxed)
    }
}

pub mod shifterstock {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn registry() -> &'static Mutex<Vec<Weak<ShifterStock>>> {
        static REGISTRY: OnceLock<Mutex<Vec<Weak<ShifterStock>>>> = OnceLock::new();
        REGISTRY.get_or_init(|| Mutex::new(Vec::new()))
    }

    /// The stocks register themselves (weakly) for `topUpAll`.
    pub fn enlist(stock: &Arc<ShifterStock>) {
        let mut r = registry().lock().unwrap();
        r.retain(|w| w.strong_count() > 0);
        if r.iter().any(|w| std::ptr::eq(w.as_ptr(), Arc::as_ptr(stock))) {
            return;
        }
        r.push(Arc::downgrade(stock));
    }

    /// Every live rack's stock refilled to its reserve.
    pub fn top_up_all() {
        let live: Vec<Arc<ShifterStock>> = {
            let r = registry().lock().unwrap();
            r.iter().filter_map(|w| w.upgrade()).collect()
        };
        for s in live {
            s.top_up();
        }
    }

    fn planned_flag() -> &'static AtomicBool {
        static PLANNED: OnceLock<AtomicBool> = OnceLock::new();
        PLANNED.get_or_init(|| {
            let on = std::env::var("LYNX_SHIFTER_STOCK").map_or(true, |e| !e.starts_with('0'));
            AtomicBool::new(on)
        })
    }
    pub fn planned() -> bool {
        planned_flag().load(Ordering::Relaxed)
    }
    pub fn set_planned(on: bool) {
        planned_flag().store(on, Ordering::Relaxed);
    }
    pub fn strict() -> bool {
        static STRICT: OnceLock<bool> = OnceLock::new();
        *STRICT.get_or_init(|| std::env::var("LYNX_SHIFTER_STRICT").is_ok_and(|e| e.starts_with('1')))
    }
}
