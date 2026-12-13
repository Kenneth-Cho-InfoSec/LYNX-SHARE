//! Port of `src/core/PitcherDsp.h`: FL Studio's Pitcher DSP, rebuilt from the behaviour decoded
//! in docs/analise/REA_rodada30.md §2 (clean-room).
//!
//! Detector: a 0.6 tracker high-pass, 16 one-pole low-passes in double, an integer-lag AMDF over
//! frames of N = 4·⌊fs/f_min/4⌋ samples, first local minimum below 0.3, valid f_min…1000 Hz.
//! Correction: nearest allowed note of a 128-note mask (midpoint rule), key bypass, Correction
//! Speed pole, Pitch Reference. Shifters: plain (4 Hermite read heads on a 2N delay line, period
//! splices with a 128-sample cross-fade, 9-sample latency) or formant (TD-PSOLA with 2-period Hann
//! grains resampled by the Gender factor; a 256-Hann overlap-add with 257-sample latency while
//! unvoiced or unshifted). Harmonize and MIDI take held notes through noteOn()/noteOff().
//!
//! Arithmetic follows the model: float32 everywhere, double where the model uses it (filter
//! stages, log2, pow, cos). Memory is reserved by reserve(); nothing allocates while processing.

use std::f32::consts::PI as PI32;
use std::f64::consts::PI;

/// FL's raw parameter values (Pitcher parameter indices in brackets)
#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub speed: f32,   // [0] Correction Speed
    pub stereo: f32,  // [1] harmony voice pan multiplier
    pub gender: f32,  // [2] formant path: grain resampling 2^(2v − 1)
    pub fine: f32,    // [3] 2v − 1 semitones
    pub bypass_all: bool, // [4]
    pub key_bypass: [bool; 12], // [5…16]
    pub voice_pan: [f32; 4], // [17…20]
    pub formant: bool, // [22]
    pub a_ref: f32,    // [23] A = 55·2^((2v − 1)/12)
    pub pitch_ref: f32, // [24] int(2v): 0 left, 1 independent, 2 right
    pub midi: bool,
    pub octaves: bool,
    pub harmonize: bool, // [25] [26] [27]
    pub mix: bool,       // [30] Replace/Mix
    pub vel: bool,       // [31] velocity weight
    pub range: i32,      // [32] f_min 220/170/110/80/55/25 Hz
    pub scale: [bool; 12], // note mask C…B
}

impl Default for Params {
    fn default() -> Self {
        Self {
            speed: 1.0,
            stereo: 1.0,
            gender: 0.5,
            fine: 0.5,
            bypass_all: false,
            key_bypass: [false; 12],
            voice_pan: [0.5; 4],
            formant: false,
            a_ref: 0.5,
            pitch_ref: 0.0,
            midi: false,
            octaves: false,
            harmonize: false,
            mix: false,
            vel: false,
            range: 2,
            scale: [true; 12],
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct PowCache {
    arg: f32,
    value: f32,
}

impl PowCache {
    fn new() -> Self {
        Self { arg: 0.0, value: 1.0 }
    }
}

fn pow2_cached(cache: &mut PowCache, x: f32) -> f32 {
    if x != cache.arg {
        cache.arg = x;
        cache.value = 2.0f64.powf(x as f64) as f32;
    }
    cache.value
}

/// 4-point cubic Hermite between the 2nd and 3rd points from ⌊pos⌋
fn interp(buf: &[f32], l: usize, pos: f32) -> f32 {
    if pos < 0.0 {
        return 0.0;
    }
    let mut i0 = pos as usize;
    let f = pos - i0 as f32;
    i0 = if i0 >= l { i0 - l } else { i0 };
    let mut i1 = i0 + 1;
    i1 = if i1 >= l { i1 - l } else { i1 };
    let mut i2 = i1 + 1;
    i2 = if i2 >= l { i2 - l } else { i2 };
    let mut i3 = i2 + 1;
    i3 = if i3 >= l { i3 - l } else { i3 };
    let (y0, y1, y2, y3) = (buf[i0], buf[i1], buf[i2], buf[i3]);
    let c1 = (y2 - y0) * 0.5;
    let c3 = (y3 - y0) * 0.5 + (y1 - y2) * 1.5;
    let c2 = ((y0 - y1) + c1) - c3;
    ((c3 * f + c2) * f + c1) * f + y1
}

// grain overlap-add into the output ring from the current position; step 0 = no resampling
fn overlap_add(out: &mut [f32], grain: &[f32], b: usize, mut pos: usize, n: usize, step: f32, gain: f32) {
    if step == 0.0 {
        for i in 0..n {
            let q = if pos >= b { pos - b } else { pos };
            out[q] = gain * grain[i] + out[q];
            pos = q + 1;
        }
        return;
    }
    let mut fp = 0.0f32;
    while fp < n as f32 {
        let i = fp as usize;
        let fr = fp - i as f32;
        let mut v = (1.0 - fr) * grain[i];
        if i < n - 1 {
            v = fr * grain[i + 1] + v;
        }
        fp += step;
        let q = if pos >= b { pos - b } else { pos };
        out[q] = v * gain + out[q];
        pos = q + 1;
    }
}

pub struct Pitcher {
    fs: f64,
    fmin: f64,
    initialised: bool,
    formant_on: bool,
    midi: bool,
    bypass_all: bool,
    any_allowed: bool,
    range_index: i32,
    n: usize,
    l: usize,
    b: usize,
    capacity_n: usize,
    capacity_b: usize,
    speed: f32,
    fine: f32,
    a: f32,
    gender_step: f32,
    last_gender_param: f32,
    ref_ch: i32,
    key_bypass: [bool; 12],
    mask: [bool; 128],
    held: [f32; 128],
    // detector
    dc: [f32; 2],
    lp: [[f64; 16]; 2],
    hist: [Vec<f32>; 2],
    amdf: [Vec<f32>; 2],
    hist_pos: usize,
    frame_count: usize,
    freq: [f32; 2],
    period: [f32; 2],
    cls: [f32; 2],
    target: [f32; 2],
    sm: [f32; 2],
    octave: [i32; 2],
    // harmony (per block)
    h_gain: [[f32; 4]; 2],
    h_shift: [[f32; 4]; 2],
    h_mix: bool,
    // plain shifter
    delay: [Vec<f32>; 2],
    w: usize,
    r: [[f32; 4]; 2],
    o: [[f32; 4]; 2],
    g: [[f32; 4]; 2],
    k: [[i32; 4]; 2],
    rho_cache: [[PowCache; 4]; 2],
    spacing_cache: [[PowCache; 4]; 2],
    // formant shifter
    in_ring: [Vec<f32>; 2],
    lp_ring: [Vec<f32>; 2],
    out_ring: [Vec<f32>; 2],
    grain: Vec<f32>,
    w2: usize,
    timer: [[i32; 4]; 2],
    hann256: [f32; 256],
}

impl Default for Pitcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Pitcher {
    pub const RANGE_HZ: [f64; 6] = [220.0, 170.0, 110.0, 80.0, 55.0, 25.0];

    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            fmin: 110.0,
            initialised: false,
            formant_on: false,
            midi: false,
            bypass_all: false,
            any_allowed: true,
            range_index: 2,
            n: 0,
            l: 0,
            b: 0,
            capacity_n: 0,
            capacity_b: 0,
            speed: 1.0,
            fine: 0.0,
            a: 55.0,
            gender_step: 1.0,
            last_gender_param: -1.0,
            ref_ch: 0,
            key_bypass: [false; 12],
            mask: [false; 128],
            held: [0.0; 128],
            dc: [0.0; 2],
            lp: [[0.0; 16]; 2],
            hist: std::array::from_fn(|_| Vec::new()),
            amdf: std::array::from_fn(|_| Vec::new()),
            hist_pos: 0,
            frame_count: 0,
            freq: [0.0; 2],
            period: [0.0; 2],
            cls: [-1.0; 2],
            target: [0.0; 2],
            sm: [0.0; 2],
            octave: [-1; 2],
            h_gain: [[0.0; 4]; 2],
            h_shift: [[0.0; 4]; 2],
            h_mix: false,
            delay: std::array::from_fn(|_| Vec::new()),
            w: 0,
            r: [[0.0; 4]; 2],
            o: [[0.0; 4]; 2],
            g: [[0.0; 4]; 2],
            k: [[0; 4]; 2],
            rho_cache: [[PowCache::new(); 4]; 2],
            spacing_cache: [[PowCache::new(); 4]; 2],
            in_ring: std::array::from_fn(|_| Vec::new()),
            lp_ring: std::array::from_fn(|_| Vec::new()),
            out_ring: std::array::from_fn(|_| Vec::new()),
            grain: Vec::new(),
            w2: 0,
            timer: [[0; 4]; 2],
            hann256: [0.0; 256],
        }
    }

    pub fn window_for(fs: f64, range: i32) -> usize {
        let r = range.clamp(0, 5) as usize;
        4 * (((fs / Self::RANGE_HZ[r]) as i32) >> 2) as usize
    }

    /// Reserves the buffers for every range up to `max_fs` (call off the audio thread).
    pub fn reserve(&mut self, max_fs: f64) {
        let n = Self::window_for(max_fs, 5) + 4;
        let b = (max_fs * 0.1) as usize + 4;
        for c in 0..2 {
            self.hist[c] = vec![0.0; n];
            self.amdf[c] = vec![0.0; n];
            self.delay[c] = vec![0.0; 2 * n];
            self.in_ring[c] = vec![0.0; b + 2];
            self.lp_ring[c] = vec![0.0; b + 2];
            self.out_ring[c] = vec![0.0; b];
        }
        self.grain = vec![0.0; 2 * n + 4];
        self.capacity_n = n - 4;
        self.capacity_b = b - 4;
        for i in 0..256 {
            self.hann256[i] = ((1.0 - ((i as f32 * 0.00390625) as f64 * 6.283185307179586).cos()) * 0.5) as f32;
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.fs = sample_rate;
        self.initialised = false;
    }

    pub fn reset(&mut self) {
        self.initialised = false;
    }

    /// MIDI input (Harmonize / MIDI mode): velocity 0…127, 0 = note off
    pub fn note_on(&mut self, key: i32, velocity: i32) {
        if (0..128).contains(&key) {
            self.held[key as usize] = velocity as f32 * 0.007874015718698502;
        }
    }
    pub fn note_off(&mut self, key: i32) {
        self.note_on(key, 0);
    }
    pub fn all_notes_off(&mut self) {
        self.held.fill(0.0);
    }

    /// Latency of the current path in samples (plain 9; formant pass-through 257)
    pub fn latency(&self) -> i32 {
        if self.formant_on { 257 } else { 9 }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &Params) {
        self.configure(p);
        if self.n <= 0 {
            return;
        }
        self.harmony(p);
        let l = self.l;
        for t in 0..n {
            let in_ = [left[t], right[t]];
            let mut shifts = [[0.0f32; 4]; 2];
            let mut gains = [[0.0f32; 4]; 2];
            let mut mix_dry = false;
            if !p.harmonize {
                shifts[0][0] = self.fine + if self.ref_ch == 2 { self.sm[1] } else { self.sm[0] };
                shifts[1][0] = self.fine + if self.ref_ch == 1 || self.ref_ch == 2 { self.sm[1] } else { self.sm[0] };
                gains[0][0] = 1.0;
                gains[1][0] = 1.0;
            } else {
                for c in 0..2 {
                    for v in 0..4 {
                        shifts[c][v] = self.h_shift[c][v];
                        gains[c][v] = self.h_gain[c][v];
                    }
                }
                mix_dry = self.h_mix;
            }

            let mut o = [0.0f32; 2];
            if self.formant_on {
                if self.ref_ch == 0 {
                    let src = self.timer[0];
                    self.timer[1] = src;
                } else if self.ref_ch == 2 {
                    let src = self.timer[1];
                    self.timer[0] = src;
                }
                o[0] = self.render_formant(0, &shifts, &gains, in_[0]);
                o[1] = self.render_formant(1, &shifts, &gains, in_[1]);
                self.w2 += 1;
                if self.w2 == self.b {
                    self.w2 = 0;
                }
            }
            // the reference channel's read heads are copied (only the heads, as FL does)
            if self.ref_ch == 0 {
                self.r[1] = self.r[0];
            } else if self.ref_ch == 2 {
                self.r[0] = self.r[1];
            }
            if !self.formant_on {
                for c in 0..2 {
                    let period = self.period[c];
                    let w = self.w;
                    for v in 0..4 {
                        let mut rho = 1.0f32;
                        if period != 0.0 {
                            let mut s = shifts[c][v];
                            s = if s > 12.0 { 12.0 } else if s < -12.0 { -12.0 } else { s };
                            rho = pow2_cached(&mut self.rho_cache[c][v], s * 0.083333336);
                        }
                        let mut r = self.r[c][v];
                        let mut y = interp(&self.delay[c], l, r);
                        if rho < 1.0 {
                            let mut d = r - w as f32;
                            if d < 0.0 {
                                d += l as f32;
                            }
                            if d <= 128.0 {
                                self.o[c][v] = r;
                                r += period;
                                self.k[c][v] = 128;
                            }
                        } else if rho > 1.0 {
                            let mut d = r - w as f32;
                            if d < 0.0 {
                                d += l as f32;
                            }
                            if d >= (l - 128) as f32 {
                                self.o[c][v] = r;
                                r -= period;
                                self.k[c][v] = 128;
                                if r < 0.0 {
                                    r = l as f32 + r;
                                }
                            }
                        }
                        let k = self.k[c][v];
                        if k > 0 {
                            let yo = interp(&self.delay[c], l, self.o[c][v]);
                            self.k[c][v] = k - 1;
                            self.o[c][v] += rho;
                            let wgt = k as f32 * 0.0078125;
                            y = (1.0 - wgt) * y + wgt * yo;
                        }
                        while r >= l as f32 {
                            r -= l as f32;
                        }
                        while r < 0.0 {
                            r += l as f32;
                        }
                        self.r[c][v] = r + rho;
                        let g = (gains[c][v] - self.g[c][v]) * 0.007 + self.g[c][v];
                        self.g[c][v] = g;
                        o[c] += g * y;
                    }
                    self.delay[c][self.w] = in_[c];
                }
                self.w += 1;
                if self.w == l {
                    self.w = 0;
                }
            }
            if mix_dry {
                o[0] += in_[0];
                o[1] += in_[1];
            }
            left[t] = o[0];
            right[t] = o[1];

            // detector
            for c in 0..2 {
                let xi = in_[c];
                let d = (xi - self.dc[c]) * 0.6 + self.dc[c];
                self.dc[c] = d;
                if 1e-9f32 > d && d > -1e-9f32 {
                    self.dc[c] = 0.0;
                }
                let mut v = (xi - d) as f64;
                for k in 0..16 {
                    let s = (v - self.lp[c][k]) * 0.125 + self.lp[c][k];
                    self.lp[c][k] = if 1e-9 > s && s > -1e-9 { 0.0 } else { s };
                    v = s as f32 as f64;
                }
                let y = v as f32;
                self.lp_ring[c][self.w2] = y;
                // AMDF: slot k (lag N − k) pairs y with the k-th oldest history value
                let h0 = self.hist_pos;
                let first = self.n - h0;
                for k in 0..first {
                    self.amdf[c][k] += (self.hist[c][h0 + k] - y).abs();
                }
                for k in first..self.n {
                    self.amdf[c][k] += (self.hist[c][k - first] - y).abs();
                }
                self.hist[c][h0] = y;
                self.sm[c] = if self.freq[c] == 0.0 { 0.0 } else { (self.target[c] - self.sm[c]) * self.speed + self.sm[c] };
            }
            self.hist_pos += 1;
            if self.hist_pos == self.n {
                self.hist_pos = 0;
            }
            self.frame_count += 1;
            if self.frame_count == self.n {
                self.detect();
                self.frame_count = 0;
            }
        }
    }

    /// the detected pitch class of the left (reference) channel, 0 … 12 from C (continuous, −1 = none),
    /// and where the correction takes it
    pub fn input_class(&self) -> f32 {
        if self.freq[0] > 0.0 && self.cls[0] >= 0.0 {
            (self.cls[0] + 12.0) % 12.0
        } else {
            -1.0
        }
    }
    pub fn output_class(&self) -> f32 {
        if self.freq[0] > 0.0 && self.cls[0] >= 0.0 {
            (self.cls[0] + self.sm[0] + 24.0) % 12.0
        } else {
            -1.0
        }
    }

    fn configure(&mut self, p: &Params) {
        let range = p.range.clamp(0, 5);
        let mut n = Self::window_for(self.fs, range);
        if n > self.capacity_n {
            n = self.capacity_n;
        }
        if !self.initialised || n != self.n || range != self.range_index {
            self.range_index = range;
            self.n = n;
            self.l = 2 * n;
            self.b = (self.fs * 0.1) as usize;
            if self.b > self.capacity_b {
                self.b = self.capacity_b;
            }
            self.fmin = Self::RANGE_HZ[range as usize];
            self.restart_detector();
            self.formant_on = p.formant;
            self.restart_shifter();
            self.initialised = true;
        } else if p.formant != self.formant_on {
            self.formant_on = p.formant;
            self.restart_shifter();
        }

        let u = 1.0 - p.speed;
        self.speed = if u as f64 >= 0.01 { (8.82 / (self.fs * ((u * u * u * 3.0 + 0.001) as f64)) ) as f32 } else { 1.0 };
        self.fine = p.fine + p.fine - 1.0;
        self.a = ((2.0f64.powf((2.0 * p.a_ref as f64 - 1.0) / 12.0)) * 55.0) as f32;
        self.ref_ch = (p.pitch_ref as f64 + p.pitch_ref as f64) as i32;
        if p.gender != self.last_gender_param {
            self.last_gender_param = p.gender;
            self.gender_step = 2.0f64.powf((2.0 * p.gender - 1.0) as f64) as f32;
        }
        self.midi = p.midi;
        self.bypass_all = p.bypass_all;
        self.key_bypass = p.key_bypass;
        self.build_mask(p);
    }

    fn restart_detector(&mut self) {
        for c in 0..2 {
            self.hist[c].fill(0.0);
            self.amdf[c].fill(0.0);
            self.lp[c].fill(0.0);
            self.dc[c] = 0.0;
            self.freq[c] = 0.0;
            self.period[c] = 0.0;
            self.cls[c] = 0.0;
            self.target[c] = 0.0;
            self.sm[c] = 0.0;
            self.cls[c] = -1.0;
            self.octave[c] = -1;
        }
        self.hist_pos = 0;
        self.frame_count = 0;
    }

    /// FL's restart (Formant toggled, sample rate set): buffers cleared, heads at L − 10, timers and gains 0
    fn restart_shifter(&mut self) {
        for c in 0..2 {
            self.delay[c].fill(0.0);
            self.in_ring[c].fill(0.0);
            self.lp_ring[c].fill(0.0);
            self.out_ring[c].fill(0.0);
            for v in 0..4 {
                self.r[c][v] = self.l as f32 - 10.0;
                self.o[c][v] = 0.0;
                self.k[c][v] = 0;
                self.g[c][v] = 0.0;
                self.timer[c][v] = 0;
            }
        }
        self.w = 0;
        self.w2 = 0;
    }

    fn build_mask(&mut self, p: &Params) {
        self.mask.fill(false);
        if !p.midi {
            for c in 0..12 {
                if p.scale[c] {
                    let mut k = c;
                    while k < 128 {
                        self.mask[k] = true;
                        k += 12;
                    }
                }
            }
        } else if !p.octaves {
            for k in 0..128 {
                if self.held[k] != 0.0 {
                    let mut j = k % 12;
                    while j < 128 {
                        self.mask[j] = true;
                        j += 12;
                    }
                }
            }
        } else {
            for k in 13..128 {
                if self.held[k] != 0.0 {
                    self.mask[k - 12] = true;
                }
            }
        }
        self.any_allowed = false;
        for m in self.mask {
            self.any_allowed = self.any_allowed || m;
        }
    }

    // frame end: normalised AMDF, first local minimum below 0.3 from the short lags
    fn detect(&mut self) {
        for c in 0..2 {
            let mut mx = 0.0f32;
            for i in 0..self.n {
                mx = if self.amdf[c][i] > mx { self.amdf[c][i] } else { mx };
            }
            if mx == 0.0 {
                self.period[c] = 0.0;
                self.freq[c] = 0.0;
                continue;
            }
            let inv = 1.0 / mx;
            for i in 0..self.n {
                self.amdf[c][i] = inv * self.amdf[c][i];
            }
            let mut found: i32 = -1;
            let mut i = self.n as i32 - 2;
            while i > 0 {
                let k = i as usize;
                if self.amdf[c][k] < self.amdf[c][k - 1] && self.amdf[c][k] < self.amdf[c][k + 1] && self.amdf[c][k] < 0.3 {
                    found = i;
                    break;
                }
                i -= 1;
            }
            let mut f = 0.0f32;
            if found < 0 {
                self.period[c] = 0.0;
            } else {
                self.period[c] = self.n as f32 - found as f32;
                f = (self.fs / self.period[c] as f64) as f32;
            }
            self.freq[c] = f;
            if f < self.fmin as f32 || 1000.0 < f {
                self.period[c] = 0.0;
                self.freq[c] = 0.0;
            }
        }
        for c in 0..2 {
            let n = self.n;
            self.amdf[c][..n].fill(0.0);
        }
        self.targets();
    }

    fn targets(&mut self) {
        for c in 0..2 {
            if self.freq[c] == 0.0 || !self.any_allowed {
                self.cls[c] = -1.0;
                self.octave[c] = -1;
                self.target[c] = 0.0;
                self.sm[c] = 0.0;
                continue;
            }
            let lg = (self.a / self.freq[c]) as f64;
            let lg = lg.log2() as f32;
            let nn = 9.0 - lg * 12.0;
            let o = (nn * 0.083333336) as i32;
            self.octave[c] = o;
            let mut idx = ((nn + 0.5).abs()) as i32;
            idx = idx.min(127);
            let cl = nn - o as f32 * 12.0;
            self.cls[c] = cl;
            let mut lo = idx;
            let mut hi = idx;
            if !self.mask[idx as usize] {
                while lo >= 1 {
                    lo -= 1;
                    if self.mask[lo as usize] {
                        break;
                    }
                }
                while hi <= 0x7e {
                    hi += 1;
                    if self.mask[hi as usize] {
                        break;
                    }
                }
            }
            let chosen = if nn < (hi - lo) as f32 * 0.5 + lo as f32 { lo } else { hi };
            self.target[c] = chosen as f32 - nn;
            if !self.midi {
                let mut k = (cl + 0.5) as i32;
                if k >= 12 {
                    k = 0;
                }
                if k < 0 {
                    k += 12; // (the model's index wraps; only reachable below C1 with the 25 Hz range)
                }
                if self.key_bypass[k as usize] || self.bypass_all {
                    self.target[c] = 0.0;
                }
            }
        }
    }

    // Harmonize: voices from the first 4 held notes, once per block
    fn harmony(&mut self, p: &Params) {
        if !p.harmonize {
            return;
        }
        for c in 0..2 {
            for v in 0..4 {
                self.h_gain[c][v] = 0.0;
                self.h_shift[c][v] = 0.0;
            }
        }
        self.h_mix = p.mix;
        if !self.h_mix {
            self.h_gain[0][0] = 1.0;
            self.h_gain[1][0] = 1.0;
        }
        let mut notes = [-1i32; 4];
        let mut weights = [0.0f32; 4];
        if p.midi {
            let mut count = 0usize;
            for k in 0..128 {
                if count >= 4 {
                    break;
                }
                let v = self.held[k];
                if v == 0.0 {
                    continue;
                }
                if !p.octaves {
                    let cl = (k % 12) as i32;
                    if cl == notes[0] || cl == notes[1] || cl == notes[2] {
                        continue;
                    }
                    weights[count] = v * v + v * v;
                    notes[count] = cl;
                } else {
                    notes[count] = k as i32 - 12;
                }
                count += 1;
            }
        }
        for c in 0..2 {
            let mut nd = self.cls[c];
            if p.octaves {
                nd = (self.octave[c] as f64 * 12.0 + nd as f64) as f32;
            }
            for j in 0..4 {
                if notes[j] >= 0 && self.freq[c] != 0.0 {
                    let d = (p.voice_pan[j] - 0.5) * p.stereo;
                    let mut g = if c == 0 { 0.5 - d } else { d + 0.5 };
                    g += g;
                    g = if g < 0.0 { 0.0 } else if g > 1.0 { 1.0 } else { g };
                    if p.vel {
                        g *= weights[j];
                    }
                    self.h_gain[c][j] = g;
                    self.h_shift[c][j] = notes[j] as f32 - nd;
                }
            }
        }
    }

    fn render_formant(&mut self, c: usize, shifts: &[[f32; 4]; 2], gains: &[[f32; 4]; 2], x: f32) -> f32 {
        let period = self.period[c];
        for v in 0..4 {
            let sh = shifts[c][v];
            let mut f25 = 1.0f32;
            if period != 0.0 {
                f25 = pow2_cached(&mut self.spacing_cache[c][v], sh * -0.083333336);
            }
            self.timer[c][v] -= 1;
            if self.timer[c][v] < 1 {
                if period == 0.0 || !(sh.abs() > 0.0) {
                    // pass-through grain: 256-sample periodic Hann from 257…2 samples back, every 128 samples
                    let mut st = self.w2 as i32 - 0x101;
                    if st < 0 {
                        st += self.b as i32;
                    }
                    let mut st = st as usize;
                    for i in 0..256 {
                        self.grain[i] = self.hann256[i] * self.in_ring[c][st];
                        st += 1;
                        if st >= self.b {
                            st = 0;
                        }
                    }
                    let gain = self.g[c][v];
                    overlap_add(&mut self.out_ring[c], &self.grain, self.b, self.w2, 256, 0.0, gain);
                    self.timer[c][v] = 128;
                } else {
                    // PSOLA grain: 2 periods centred 70 samples before the pitch mark
                    let len = (period + period) as usize;
                    let h = len >> 1;
                    let mut k = h + 1;
                    let mut found: i32 = -1;
                    let mut j = self.w2 as i32 - k as i32;
                    let mut best = 0.0f32;
                    let mut count = (period as f64 * 1.1) as i32;
                    while count > 0 {
                        let jj = (if j < 0 { j + self.b as i32 } else { j }) as usize;
                        let s = self.lp_ring[c][jj];
                        let before = self.lp_ring[c][if jj == 0 { self.b + 1 } else { jj - 1 }];
                        if best < s && before < s && self.lp_ring[c][jj + 1] < s {
                            best = s;
                            found = k as i32;
                        }
                        count -= 1;
                        k += 1;
                        j -= 1;
                    }
                    if found >= 0 {
                        let centre = self.w2 as i32 - h as i32 - found;
                        let mut st = centre - 70;
                        if st < 0 {
                            st = self.b as i32 - 70 + centre;
                        }
                        let mut st = st as usize;
                        let inv = 1.0 / len as f32;
                        for i in 0..len {
                            let w = ((1.0 - ((i as f32 * inv) as f64 * 6.283185307179586).cos()) * 0.5) as f32;
                            self.grain[i] = w * self.in_ring[c][st];
                            st += 1;
                            if st >= self.b {
                                st -= self.b;
                            }
                        }
                        let step = self.gender_step;
                        let gain = self.g[c][v];
                        overlap_add(&mut self.out_ring[c], &self.grain, self.b, self.w2, len, step, gain);
                    }
                    self.timer[c][v] = (f25 * period) as i32;
                }
            }
            self.g[c][v] = (gains[c][v] - self.g[c][v]) * 0.007 + self.g[c][v];
        }
        self.in_ring[c][self.w2] = x;
        let slot = self.out_ring[c][self.w2];
        self.out_ring[c][self.w2] = 0.0;
        slot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_and_latency() {
        assert_eq!(Pitcher::window_for(44100.0, 2), 400);
        assert_eq!(Pitcher::window_for(48000.0, 5), 4 * ((48000.0f64 / 25.0) as i32 >> 2) as usize);
        let mut p = Pitcher::new();
        p.reserve(48000.0);
        p.prepare(48000.0);
        let params = Params::default();
        let mut l = vec![0.0f32; 256];
        let mut r = vec![0.0f32; 256];
        p.process(&mut l, &mut r, 256, &params);
        assert_eq!(p.latency(), 9);
        assert!(l.iter().all(|v| *v == 0.0) && r.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn detects_a_sine_and_is_deterministic() {
        let mut p = Pitcher::new();
        p.reserve(48000.0);
        p.prepare(48000.0);
        let params = Params::default();
        let n = 96000;
        let mut l: Vec<f32> = (0..n).map(|i| 0.3 * (2.0 * PI * 440.0 * i as f64 / 48000.0).sin() as f32).collect();
        let mut r = l.clone();
        let (l0, r0) = (l.clone(), r.clone());
        for at in (0..n).step_by(256) {
            let m = 256.min(n - at);
            p.process(&mut l[at..at + m], &mut r[at..at + m], m, &params);
        }
        // A 440 Hz is pitch class 9; the correction with every note allowed leaves it there
        assert!((p.input_class() - 9.0).abs() < 0.2, "input class {}", p.input_class());
        assert!((p.output_class() - 9.0).abs() < 0.2, "output class {}", p.output_class());
        // the same input renders the same output
        let mut q = Pitcher::new();
        q.reserve(48000.0);
        q.prepare(48000.0);
        let mut l2 = l0;
        let mut r2 = r0;
        for at in (0..n).step_by(256) {
            let m = 256.min(n - at);
            q.process(&mut l2[at..at + m], &mut r2[at..at + m], m, &params);
        }
        assert_eq!(l, l2);
        assert_eq!(r, r2);
    }

    #[test]
    fn formant_path_reports_its_latency() {
        let mut p = Pitcher::new();
        p.reserve(48000.0);
        p.prepare(48000.0);
        let mut params = Params::default();
        params.formant = true;
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        p.process(&mut l, &mut r, 512, &params);
        assert_eq!(p.latency(), 257);
    }
}
