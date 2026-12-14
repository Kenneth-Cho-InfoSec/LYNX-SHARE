//! Keep-pitch support: FL's Pitch Shifter state and a granular pitch shifter
//! for a sampler voice whose length must stay while its pitch moves.
//!
//! The state and its parameter mapping are FL's (`src/core/PitchShifterFl.h`:
//! the 0xD5 record, the 13 raw ranges, the knob text). The shifter is a
//! time-domain granular overlap-add: the source is read at `ratio` speed inside
//! Hann-windowed grains while the output keeps the input's length.

/// FL's Pitch Shifter state (record 0xD5: 75 bytes for version 7, 69 for 6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PitchShifterState {
    pub version: i32,
    /// 0 pitch (cents), 1 formant, 2 analysis channel, 3 mix, 4 grain duration,
    /// 5 grain density, 6 jitter, 7 random, 8 delay, 9 delay feedback,
    /// 10 delay mode, 11 formant correction, 12 pitch mode
    pub params: [i32; 13],
    pub tempo_sync: bool,
    /// 0 = PSOLA ("FFT"), 1 = granular
    pub engine: i32,
    /// 0 = fast, 1 = accurate
    pub detector: i32,
}

impl Default for PitchShifterState {
    fn default() -> Self {
        Self {
            version: 7,
            params: [0, 0, 0, 2400, 8500, 200, 0, 0, 768, 0, 0, 65536, 0],
            tempo_sync: false,
            engine: 0,
            detector: 0,
        }
    }
}

const RAW_MIN: [i32; 13] = [-1200, -1200, 0, 0, 2000, 100, 0, 0, 1, 0, 0, 0, 0];
const RAW_MAX: [i32; 13] = [1200, 1200, 2, 2400, 15000, 500, 100, 100, 768, 100, 3, 65536, 3];

impl PitchShifterState {
    /// Parses FL's saved state. `None` when it is too short or the version is
    /// not 6 / 7.
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < 69 {
            return None;
        }
        let i32_at = |o: usize| i32::from_le_bytes(data[o..o + 4].try_into().unwrap());
        let version = i32_at(0);
        if version != 6 && version != 7 {
            return None;
        }
        let mut params = [0i32; 13];
        for (k, p) in params.iter_mut().enumerate() {
            *p = i32_at(4 + 4 * k);
        }
        Some(Self {
            version,
            params,
            tempo_sync: data[60] != 0,
            engine: if i32_at(61) != 0 { 1 } else { 0 },
            detector: if i32_at(65) != 0 { 1 } else { 0 },
        })
    }

    /// Range of parameter `index`'s raw value.
    pub fn raw_range(index: i32) -> (i32, i32) {
        if (0..13).contains(&index) {
            (RAW_MIN[index as usize], RAW_MAX[index as usize])
        } else {
            (0, 1)
        }
    }

    /// Normalised value (0…1) of the knob's raw value.
    pub fn normalised(index: i32, raw: i32) -> f32 {
        if !(0..13).contains(&index) {
            return 0.0;
        }
        let (min, max) = Self::raw_range(index);
        (((raw - min) as f64) / ((max - min) as f64)).clamp(0.0, 1.0) as f32
    }

    /// The knob's raw value from its normalised value.
    pub fn raw(index: i32, v: f32) -> i32 {
        let (min, max) = Self::raw_range(index);
        min + (v.clamp(0.0, 1.0) as f64 * (max - min) as f64).round() as i32
    }

    /// The text FL shows for knob `param` at normalised value `v`.
    pub fn param_text(param: i32, v: f32) -> String {
        if (13..16).contains(&param) {
            let names = [["FFT", "granular"], ["fast", "accurate"], ["off", "on"]];
            return names[(param - 13) as usize][if v >= 0.5 { 1 } else { 0 }].to_string();
        }
        if !(0..13).contains(&param) {
            return String::new();
        }
        let raw = Self::raw(param, v);
        match param {
            0 | 1 => format!("{:+.2} st", raw as f64 / 100.0),
            2 => match raw {
                0 => "left".into(),
                1 => "right".into(),
                _ => "left + right".into(),
            },
            3 => format!("{:.0}%", raw as f64 / 24.0),
            4 => format!("{:.0} ms", raw as f64 / 100.0),
            5 => format!("{}%", raw),
            8 => format!("{:.0} ms", 1.0 + 999.0 * (raw - 1) as f64 / 767.0),
            10 => match raw {
                0 => "off".into(),
                1 => "post".into(),
                2 => "pre".into(),
                _ => "no shift".into(),
            },
            11 => format!("{:.0}%", raw as f64 * 100.0 / 65536.0),
            12 => match raw {
                0 => "relative".into(),
                1 => "C4".into(),
                2 => "C5".into(),
                _ => "C6".into(),
            },
            _ => format!("{}%", raw),
        }
    }

    /// The transposition in semitones (knob 0), and the formant correction
    /// (knob 11, 0…1).
    pub fn semitones(&self) -> f32 {
        self.params[0] as f32 / 100.0
    }

    pub fn formant_keep(&self) -> f32 {
        1.0 - Self::normalised(11, self.params[11])
    }
}

/// A spectral pitch shifter that keeps the length: `process` returns as many
/// frames as it receives, transposed by `ratio`.
///
/// A short-time Fourier transform (1024-point Hann, hop 256): each frame's
/// spectrum is read at `bin / ratio` and written back, so the frame timing (and
/// the length) stays while the partials move by the ratio.
pub struct KeepPitchShifter {
    n: usize,
    hop: usize,
    fft: lynx_dsp::spectral_core::Fft,
    window: Vec<f32>,
    input_l: Vec<f32>,
    input_r: Vec<f32>,
    wpos: usize,
    since_frame: usize,
    accum_l: Vec<f32>,
    accum_r: Vec<f32>,
    pending_l: std::collections::VecDeque<f32>,
    pending_r: std::collections::VecDeque<f32>,
    work: Vec<lynx_dsp::complex::C32>,
    mapped: Vec<lynx_dsp::complex::C32>,
    prev_phase: [Vec<f32>; 2],
    syn_phase: [Vec<f64>; 2],
    ratio: f64,
}

impl Default for KeepPitchShifter {
    fn default() -> Self {
        Self::new()
    }
}

impl KeepPitchShifter {
    pub const MIN_RATIO: f64 = 0.25;
    pub const MAX_RATIO: f64 = 4.0;

    pub fn new() -> Self {
        let mut s = Self {
            n: 1024,
            hop: 256,
            fft: Default::default(),
            window: Vec::new(),
            input_l: Vec::new(),
            input_r: Vec::new(),
            wpos: 0,
            since_frame: 0,
            accum_l: Vec::new(),
            accum_r: Vec::new(),
            pending_l: Default::default(),
            pending_r: Default::default(),
            work: Vec::new(),
            mapped: Vec::new(),
            prev_phase: Default::default(),
            syn_phase: Default::default(),
            ratio: 1.0,
        };
        s.prepare(44100.0);
        s
    }

    pub fn prepare(&mut self, _sample_rate: f64) {
        self.fft.prepare(self.n);
        self.window = (0..self.n)
            .map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / self.n as f64).cos()) as f32)
            .collect();
        self.input_l = vec![0.0; self.n];
        self.input_r = vec![0.0; self.n];
        self.accum_l = vec![0.0; self.n];
        self.accum_r = vec![0.0; self.n];
        self.pending_l = std::iter::repeat(0.0).take(self.n - self.hop).collect();
        self.pending_r = std::iter::repeat(0.0).take(self.n - self.hop).collect();
        self.work = vec![Default::default(); self.n];
        self.mapped = vec![Default::default(); self.n];
        self.prev_phase = [vec![0.0; self.n / 2 + 1], vec![0.0; self.n / 2 + 1]];
        self.syn_phase = [vec![0.0; self.n / 2 + 1], vec![0.0; self.n / 2 + 1]];
        self.wpos = 0;
        self.since_frame = 0;
    }

    pub fn reset(&mut self) {
        self.input_l.fill(0.0);
        self.input_r.fill(0.0);
        self.accum_l.fill(0.0);
        self.accum_r.fill(0.0);
        self.pending_l.clear();
        self.pending_r.clear();
        self.pending_l.extend(std::iter::repeat(0.0).take(self.n - self.hop));
        self.pending_r.extend(std::iter::repeat(0.0).take(self.n - self.hop));
        self.wpos = 0;
        self.since_frame = 0;
    }

    /// The transposition factor (2 = one octave up), clamped to ±2 octaves.
    pub fn set_ratio(&mut self, ratio: f64) {
        self.ratio = ratio.clamp(Self::MIN_RATIO, Self::MAX_RATIO);
    }

    pub fn ratio(&self) -> f64 {
        self.ratio
    }

    fn frame(&mut self) {
        let n = self.n;
        let half = n / 2;
        let scale = 1.0 / n as f32;
        let norm = 1.5; // Hann analysis × synthesis at a hop of n/4
        for channel in 0..2 {
            for k in 0..n {
                let x = if channel == 0 { self.input_l[(self.wpos + k) % n] } else { self.input_r[(self.wpos + k) % n] };
                self.work[k] = lynx_dsp::complex::C32::new(x * self.window[k], 0.0);
            }
            self.fft.run(&mut self.work, false);
            self.mapped.fill(Default::default());
            let mut cur_phase = vec![0.0f32; half + 1];
            for k in 0..=half {
                cur_phase[k] = self.work[k].im.atan2(self.work[k].re);
                let src = k as f64 / self.ratio;
                if src > half as f64 {
                    continue;
                }
                let i0 = src.floor() as usize;
                let fr = (src - i0 as f64) as f32;
                let a = self.work[i0];
                let b = self.work[(i0 + 1).min(half)];
                let mag = a.norm() * (1.0 - fr) + b.norm() * fr;
                let phase = a.im.atan2(a.re);
                let expected = std::f64::consts::TAU * src * self.hop as f64 / n as f64;
                let mut dev = phase as f64 - self.prev_phase[channel][i0] as f64 - expected;
                dev = (dev + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
                let true_bin = src + dev * n as f64 / (std::f64::consts::TAU * self.hop as f64);
                let out_bin = true_bin * self.ratio;
                self.syn_phase[channel][k] += std::f64::consts::TAU * out_bin * self.hop as f64 / n as f64;
                self.mapped[k] = lynx_dsp::complex::C32::polar(mag, self.syn_phase[channel][k] as f32);
                if k > 0 && k < half {
                    self.mapped[n - k] = self.mapped[k].conj();
                }
            }
            self.prev_phase[channel].copy_from_slice(&cur_phase);
            self.fft.run(&mut self.mapped, true);
            for k in 0..n {
                let v = self.mapped[k].re * scale * self.window[k] / norm;
                if channel == 0 {
                    self.accum_l[k] += v;
                } else {
                    self.accum_r[k] += v;
                }
            }
        }
        for _ in 0..self.hop {
            self.pending_l.push_back(self.accum_l.remove(0));
            self.pending_r.push_back(self.accum_r.remove(0));
            self.accum_l.push(0.0);
            self.accum_r.push(0.0);
        }
    }

    /// Processes `n` frames: `out` gets `n` frames, transposed but the same length.
    pub fn process(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        for i in 0..n {
            let l = in_l.get(i).copied().unwrap_or(0.0);
            let r = in_r.get(i).copied().unwrap_or(l);
            self.input_l[self.wpos] = l;
            self.input_r[self.wpos] = r;
            self.wpos = (self.wpos + 1) % self.n;
            self.since_frame += 1;
            if self.since_frame >= self.hop {
                self.since_frame = 0;
                self.frame();
            }
            out_l[i] = self.pending_l.pop_front().unwrap_or(0.0);
            out_r[i] = self.pending_r.pop_front().unwrap_or(0.0);
        }
    }
}
