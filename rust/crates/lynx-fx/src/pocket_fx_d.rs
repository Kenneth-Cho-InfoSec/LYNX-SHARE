//! Port of `src/core/PocketFxD.cpp`: Pocket Comb Filter (FLM module 40),
//! Pocket Multiband Compressor (module 36) and Pocket Tape Stop (module 42).

use std::any::Any;

use lynx_dsp::effects::{Effect, EffectParams, NoteMask};

use crate::pocket_fx::tape::Tape;

pub const COMB_PARAMS: usize = 11;
pub const MULTIBAND_PARAMS: usize = 30;
pub const TAPE_STOP_PARAMS: usize = 7;

const TWO_PI: f64 = 6.283185307179586;

fn tiny(x: f32) -> f32 {
    if x > -1e-20 && x < 1e-20 {
        0.0
    } else {
        x
    }
}

// =====================================================================================================================
// Comb Filter (FLM module 40)
// =====================================================================================================================

const BLOCK: usize = 2048;
const HALF: usize = 1024;
const BITS: u32 = 11;

#[derive(Clone)]
struct CombDetector {
    fs: f32,
    meter_b: f32,
    low_k: f32,
    average_k: f32,
    ms_l: f32,
    ms_r: f32,
    ms_mid: f32,
    ms_side: f32,
    low: f32,
    mean: f32,
    output: f32,
    first: bool,
    mean_set: bool,
    selector: i32,
    fill: usize,
    at_a: usize,
    at_b: usize,
    ring_a: [f32; 3],
    ring_b: [f32; 3],
    samples: [f32; BLOCK],
    a_re: [f32; BLOCK],
    a_im: [f32; BLOCK],
    b_re: [f32; BLOCK],
    b_im: [f32; BLOCK],
    cos_table: [f32; BLOCK],
    sin_table: [f32; BLOCK],
    yin: [f32; HALF],
    reversed: [u16; BLOCK],
}

impl Default for CombDetector {
    fn default() -> Self {
        Self {
            fs: 44100.0,
            meter_b: 0.0,
            low_k: 0.0,
            average_k: 0.0,
            ms_l: 0.0,
            ms_r: 0.0,
            ms_mid: 0.0,
            ms_side: 0.0,
            low: 0.0,
            mean: 0.0,
            output: 0.0,
            first: true,
            mean_set: false,
            selector: 0,
            fill: 0,
            at_a: 0,
            at_b: 0,
            ring_a: [0.0; 3],
            ring_b: [0.0; 3],
            samples: [0.0; BLOCK],
            a_re: [0.0; BLOCK],
            a_im: [0.0; BLOCK],
            b_re: [0.0; BLOCK],
            b_im: [0.0; BLOCK],
            cos_table: [0.0; BLOCK],
            sin_table: [0.0; BLOCK],
            yin: [0.0; HALF],
            reversed: [0; BLOCK],
        }
    }
}

impl CombDetector {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = sample_rate as f32;
        self.meter_b = (-1.0f32 / (0.1 * self.fs)).exp();
        self.low_k = (-TWO_PI * 1250.0 / sample_rate).exp() as f32;
        self.average_k = (-4.0f32 * BLOCK as f32 / self.fs).exp();
        for i in 0..BLOCK {
            let a = -TWO_PI * i as f64 / BLOCK as f64;
            self.cos_table[i] = a.cos() as f32;
            self.sin_table[i] = a.sin() as f32;
        }
        for i in 0..BLOCK {
            let mut r = 0u16;
            for b in 0..BITS {
                r |= (((i >> b) & 1) as u16) << (BITS - 1 - b);
            }
            self.reversed[i] = r;
        }
        self.reset();
    }

    fn reset(&mut self) {
        self.ms_l = 0.0;
        self.ms_r = 0.0;
        self.ms_mid = 0.0;
        self.ms_side = 0.0;
        self.first = true;
        self.selector = 0;
        self.low = 0.0;
        self.fill = 0;
        self.mean = 0.0;
        self.mean_set = false;
        self.ring_a = [0.0; 3];
        self.ring_b = [0.0; 3];
        self.at_a = 0;
        self.at_b = 0;
        self.output = 0.0;
    }

    fn tick(&mut self, l: f32, r: f32) -> f32 {
        let b = if self.first { 0.0 } else { self.meter_b };
        let a = 1.0 - b;
        self.first = false;
        let mid = 0.5 * (l + r);
        let side = 0.5 * (l - r);
        self.ms_l = a * l * l + b * self.ms_l;
        self.ms_r = a * r * r + b * self.ms_r;
        self.ms_mid = a * mid * mid + b * self.ms_mid;
        self.ms_side = a * side * side + b * self.ms_side;
        let mut x = mid;
        if self.ms_side.sqrt() > 1.5 * self.ms_mid.sqrt() {
            let rl = self.ms_l.sqrt();
            let rr = self.ms_r.sqrt();
            let current = if self.selector > 0 { rr } else { rl };
            let other = if self.selector > 0 { rl } else { rr };
            if !(current >= other || other <= 1.2 * current) {
                self.selector = (rr - rl) as i32;
            }
            x = if self.selector > 0 { r } else { l };
        }
        self.low = self.low_k * self.low + (1.0 - self.low_k) * x;
        if self.low > -1e-20 && self.low < 1e-20 {
            self.low = 0.0;
        }
        self.samples[self.fill] = self.low;
        self.fill += 1;
        if self.fill == BLOCK {
            self.fill = 0;
            self.analyse();
        }
        self.output
    }

    fn period_of(&mut self, x: &[f32]) -> f32 {
        self.samples.copy_from_slice(&x[..BLOCK]);
        self.period()
    }

    fn fft(
        re: &mut [f32; BLOCK],
        im: &mut [f32; BLOCK],
        inverse: bool,
        cos_table: &[f32; BLOCK],
        sin_table: &[f32; BLOCK],
        reversed: &[u16; BLOCK],
    ) {
        for i in 0..BLOCK {
            let j = reversed[i] as usize;
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= BLOCK {
            let step = BLOCK / len;
            let h = len / 2;
            let mut i = 0;
            while i < BLOCK {
                for k in 0..h {
                    let c = cos_table[k * step];
                    let s = if inverse { -sin_table[k * step] } else { sin_table[k * step] };
                    let ia = i + k;
                    let ib = i + k + h;
                    let tr = re[ib] * c - im[ib] * s;
                    let ti = re[ib] * s + im[ib] * c;
                    re[ib] = re[ia] - tr;
                    im[ib] = im[ia] - ti;
                    re[ia] += tr;
                    im[ia] += ti;
                }
                i += len;
            }
            len <<= 1;
        }
    }

    fn period(&mut self) -> f32 {
        for i in 0..BLOCK {
            self.a_re[i] = self.samples[i];
            self.b_re[i] = if i < HALF { self.samples[i] } else { 0.0 };
            self.a_im[i] = 0.0;
            self.b_im[i] = 0.0;
        }
        Self::fft(&mut self.a_re, &mut self.a_im, false, &self.cos_table, &self.sin_table, &self.reversed);
        Self::fft(&mut self.b_re, &mut self.b_im, false, &self.cos_table, &self.sin_table, &self.reversed);
        for i in 0..BLOCK {
            let re = self.a_re[i] * self.b_re[i] + self.a_im[i] * self.b_im[i];
            let im = self.a_im[i] * self.b_re[i] - self.a_re[i] * self.b_im[i];
            self.a_re[i] = re;
            self.a_im[i] = im;
        }
        Self::fft(&mut self.a_re, &mut self.a_im, true, &self.cos_table, &self.sin_table, &self.reversed);
        let mut energy0 = 0.0f64;
        for j in 0..HALF {
            energy0 += self.samples[j] as f64 * self.samples[j] as f64;
        }
        let mut energy = energy0;
        let mut running = 0.0f64;
        self.yin[0] = 1.0;
        let mut found = -1i32;
        for tau in 1..HALF {
            let a = self.samples[tau + HALF - 1] as f64;
            let b = self.samples[tau - 1] as f64;
            energy += a * a - b * b;
            let d = (energy0 + energy - 2.0 * self.a_re[tau] as f64 / BLOCK as f64).max(0.0);
            running += d;
            self.yin[tau] = if running > 0.0 { (d * tau as f64 / running) as f32 } else { 1.0 };
            let at = tau as i32 - 3;
            if tau > 4 && self.yin[at as usize] < 0.15 && self.yin[at as usize] < self.yin[at as usize + 1] {
                found = at;
                break;
            }
        }
        if found < 0 {
            found = 0;
            for tau in 1..HALF {
                if self.yin[tau] < self.yin[found as usize] {
                    found = tau as i32;
                }
            }
        }
        if found <= 0 || found >= HALF as i32 - 1 {
            return found as f32;
        }
        let f = found as usize;
        let s0 = self.yin[f - 1];
        let s1 = self.yin[f];
        let s2 = self.yin[f + 1];
        let bend = s0 - 2.0 * s1 + s2;
        if bend != 0.0 {
            found as f32 + 0.5 * (s0 - s2) / bend
        } else {
            found as f32
        }
    }

    fn analyse(&mut self) {
        let mut sum = 0.0f64;
        for v in self.samples {
            sum += v as f64 * v as f64;
        }
        if !(10.0 * (sum / BLOCK as f64 + 1e-300).log10() > -50.0) {
            return;
        }
        let tau = self.period();
        let f0 = if tau > 0.0 { self.fs / tau } else { 0.0 };
        self.mean = if self.mean_set { f0 * f0 * (1.0 - self.average_k) + self.average_k * self.mean } else { f0 * f0 };
        self.mean_set = true;
        let average = self.mean.sqrt();
        let ratio = if f0 > 0.0 && average > 0.0 { (f0 / average).max(average / f0) } else { 3.0 };
        if f0 <= 0.0 || ratio >= 3.0 {
            self.output = self.ring_b[(self.at_b + 2) % 3];
            return;
        }
        self.ring_a[self.at_a] = f0;
        self.at_a = (self.at_a + 1) % 3;
        let mean_of = |r: &[f32; 3]| (r[0] + r[1] + r[2]) / 3.0;
        let mb = mean_of(&self.ring_b);
        let ma = mean_of(&self.ring_a);
        let near = |a: f32, b: f32| a.min(b) / a.max(b);
        if mb != 0.0 && near(mb, f0) <= 0.5 {
            if ma != 0.0 && near(mb, ma) < 0.5 {
                self.ring_b[self.at_b] = f0;
                self.at_b = (self.at_b + 1) % 3;
            }
            self.output = mean_of(&self.ring_b);
        } else {
            self.ring_b[self.at_b] = f0;
            self.at_b = (self.at_b + 1) % 3;
            self.output = f0;
        }
    }
}

pub struct Comb {
    fs: f64,
    tapes: [Tape; 2],
    glide: [f32; 2],
    detector: CombDetector,
    held: Vec<NoteMask>,
    lowest_key: i32,
    snap_note: i32,
}

impl Default for Comb {
    fn default() -> Self {
        Self::new()
    }
}

impl Comb {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            tapes: [Tape::default(), Tape::default()],
            glide: [0.0; 2],
            detector: CombDetector::default(),
            held: Vec::new(),
            lowest_key: 48,
            snap_note: -1,
        }
    }
}

impl Effect for Comb {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        let n = (self.fs as i32).max(4);
        for t in &mut self.tapes {
            t.allocate(n);
        }
        self.detector.prepare(self.fs);
        self.reset();
    }

    fn reset(&mut self) {
        for t in &mut self.tapes {
            t.clear();
            t.set_delay(0.5);
        }
        self.detector.reset();
        self.glide = [0.0, 0.0];
        self.snap_note = -1;
    }

    fn set_held_notes(&mut self, channels: &[NoteMask]) {
        self.held.clear();
        self.held.extend_from_slice(channels);
    }

    fn follows_held_notes(&self) -> bool {
        true
    }

    fn follows_held_notes_with(&self, p: &EffectParams) -> bool {
        comb_mode(p[0]) == 1
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        if self.tapes[0].w.points.is_empty() {
            let fs = self.fs;
            self.prepare(fs);
        }
        let mode = comb_mode(p[0]);
        let fb = p[2];
        let mix = p[3];
        let octaves = if mode != 0 { comb_offset_octaves(p[4]) } else { 0 };
        let c = comb_glide(p[5]);
        let polarity = comb_polarity(p[7]);
        let asymmetry = (p[8] - 0.5) * 0.1;
        self.tapes[0].fb = if polarity & 1 != 0 { -fb } else { fb };
        self.tapes[1].fb = if polarity & 2 != 0 { -fb } else { fb };
        let mut target = 0.0f32;
        if mode == 0 {
            target = if p[6] != 0.0 { comb_note_hz(comb_note(p[9], p[10])) } else { comb_free_hz(p[1]) };
        } else if mode == 1 {
            let note = comb_note(p[9], p[10]);
            if note != self.snap_note {
                self.lowest_key = note;
                self.snap_note = note;
            }
            let mut found = false;
            for k in 0..128i32 {
                for ch in &self.held {
                    if (ch[(k >> 6) as usize] >> (k & 63)) & 1 != 0 {
                        self.lowest_key = k;
                        found = true;
                        break;
                    }
                }
                if found {
                    break;
                }
            }
            target = comb_note_hz(self.lowest_key);
        }
        let scale = if octaves >= 0 { (1i32 << octaves) as f32 } else { 1.0 / (1i32 << -octaves) as f32 };
        let stereo = right.len() >= n;
        for i in 0..n {
            let in_l = left[i];
            let in_r = if stereo { right[i] } else { left[i] };
            if mode == 2 {
                target = self.detector.tick(in_l, in_r);
            }
            let f = (if mode != 0 { target * scale } else { target }).clamp(1.0, 20000.0);
            let goal = [f * (1.0 - asymmetry), f * (1.0 + asymmetry)];
            let input = [in_l, in_r];
            let mut wet = [0.0f32; 2];
            for ch in 0..2 {
                self.glide[ch] -= (self.glide[ch] - goal[ch]) * c;
                let delay = self.fs / (self.glide[ch] as f64 * self.fs);
                self.tapes[ch].set_delay(delay);
                wet[ch] = self.tapes[ch].tick(input[ch]);
            }
            left[i] = in_l + mix * wet[0];
            if stereo {
                right[i] = in_r + mix * wet[1];
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_comb() -> Box<dyn Effect> {
    Box::new(Comb::new())
}

pub fn comb_mode(v: f32) -> i32 {
    ((2.0 * v) as i32).clamp(0, 2)
}
pub fn comb_mode_clamped(v: f32) -> i32 {
    comb_mode(v)
}
pub fn comb_free_hz(v: f32) -> f32 {
    v * v * v * v * 2499.0 + 1.0
}
pub fn comb_note(octave: f32, note: f32) -> i32 {
    12 * (7.0 * octave).round() as i32 + (11.0 * note).round() as i32
}
pub fn comb_note_hz(note: i32) -> f32 {
    if note >= 1 { 440.0 * 2.0f32.powf((note as f32 - 69.0) / 12.0) } else { 0.0 }
}
pub fn comb_offset_octaves(v: f32) -> i32 {
    ((v - 0.5) * 4.0).round() as i32
}
pub fn comb_glide(v: f32) -> f32 {
    (1.0 - v * v) * 0.1999 + 0.0001
}
pub fn comb_polarity(v: f32) -> i32 {
    ((3.0 * v) as i32).clamp(0, 3)
}
pub fn comb_polarity_clamped(v: f32) -> i32 {
    comb_polarity(v)
}
pub fn comb_delay_samples(hz: f64, sample_rate: f64) -> f64 {
    ((sample_rate as i32).max(4) - 2) as f64 / hz + 3.0
}
pub fn comb_mode_name(mode: i32) -> &'static str {
    const NAMES: [&str; 3] = ["Manual", "Lowest Note", "Detect Pitch"];
    NAMES[mode.clamp(0, 2) as usize]
}
pub fn comb_detect_period(block2048: &[f32], sample_rate: f64) -> f32 {
    let mut d = CombDetector::default();
    d.prepare(sample_rate);
    d.period_of(block2048)
}

pub fn comb_param_text(param: i32, v: f32) -> String {
    const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    const POLARITIES: [&str; 4] = ["Both +", "Left -", "Right -", "Both -"];
    match param {
        0 => comb_mode_name(comb_mode_clamped(v)).into(),
        1 => {
            let hz = comb_free_hz(v) as f64;
            if hz >= 1000.0 { format!("{:.2} kHz", hz * 0.001) } else { format!("{:.1} Hz", hz) }
        }
        4 => {
            let o = comb_offset_octaves(v);
            if o > 0 { format!("+{o} Oct") } else { format!("{o} Oct") }
        }
        6 => if v != 0.0 { "On" } else { "Off" }.into(),
        7 => POLARITIES[comb_polarity_clamped(v) as usize].into(),
        8 => format!("{:.1} %", (v - 0.5) as f64 * 10.0),
        9 => format!("{:.0}", (7.0 * v - 1.0).round() as f64),
        10 => NOTES[((11.0 * v).round() as i32).clamp(0, 11) as usize].into(),
        _ => format!("{:.0} %", 100.0 * v as f64),
    }
}

// =====================================================================================================================
// Multiband Compressor (FLM module 36)
// =====================================================================================================================

#[derive(Clone, Copy, Default)]
struct Glide {
    s: f32,
    set: bool,
}

impl Glide {
    fn next(&mut self, target: f32) -> f32 {
        if !self.set {
            self.s = target;
            self.set = true;
        } else {
            self.s += (target - self.s) * 0.01;
        }
        self.s
    }
    fn reset(&mut self) {
        self.set = false;
    }
}

#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }
}

impl Biquad {
    fn tick(&mut self, x: f32) -> f32 {
        let mut y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        y = tiny(y);
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
    fn clear(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
    fn copy(&mut self, o: &Biquad) {
        self.b0 = o.b0;
        self.b1 = o.b1;
        self.b2 = o.b2;
        self.a1 = o.a1;
        self.a2 = o.a2;
    }
}

#[derive(Clone, Copy, Default)]
struct Crossover {
    lp: [[Biquad; 2]; 2],
    hp: [[Biquad; 2]; 2],
}

impl Crossover {
    fn design(&mut self, hz: f32, fs: f32) {
        let w = TWO_PI as f32 * hz / fs;
        let c = w.cos();
        let alpha = w.sin() / (2.0 * 0.707);
        let norm = 1.0 / (1.0 + alpha);
        let mut l = Biquad::default();
        let mut h = Biquad::default();
        l.b0 = (1.0 - c) * 0.5 * norm;
        l.b2 = l.b0;
        l.b1 = (1.0 - c) * norm;
        h.b0 = (1.0 + c) * 0.5 * norm;
        h.b2 = h.b0;
        h.b1 = -(1.0 + c) * norm;
        l.a1 = -2.0 * c * norm;
        h.a1 = l.a1;
        l.a2 = (1.0 - alpha) * norm;
        h.a2 = l.a2;
        for side in 0..2 {
            for q in 0..2 {
                self.lp[side][q].copy(&l);
                self.hp[side][q].copy(&h);
            }
        }
    }
    fn clear(&mut self) {
        for side in 0..2 {
            for q in 0..2 {
                self.lp[side][q].clear();
                self.hp[side][q].clear();
            }
        }
    }
    fn tick(&mut self, side: usize, x: f32, low: &mut f32, high: &mut f32) {
        *low = self.lp[side][0].tick(x);
        *low = self.lp[side][1].tick(*low);
        *high = self.hp[side][0].tick(x);
        *high = self.hp[side][1].tick(*high);
    }
}

#[derive(Clone, Copy, Default)]
struct MultibandBand {
    gin: Glide,
    gout: Glide,
    dry: Glide,
    width: Glide,
    e1: f32,
    e2: f32,
    envelope_set: bool,
}

impl MultibandBand {
    fn reset(&mut self) {
        self.gin.reset();
        self.gout.reset();
        self.dry.reset();
        self.width.reset();
        self.e1 = 0.0;
        self.e2 = 0.0;
        self.envelope_set = false;
    }
}

#[derive(Clone, Copy)]
struct BandSettings {
    gin: f32,
    thr: f32,
    slope: f32,
    ca: f32,
    cr: f32,
    gout: f32,
    width: f32,
    state: i32,
}

pub struct Multiband {
    fs: f32,
    low_hz: f32,
    high_hz: f32,
    cross: [Crossover; 3],
    bands: [MultibandBand; 3],
    master: Glide,
}

impl Default for Multiband {
    fn default() -> Self {
        Self::new()
    }
}

impl Multiband {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            low_hz: -1.0,
            high_hz: -1.0,
            cross: [Crossover::default(); 3],
            bands: [MultibandBand::default(); 3],
            master: Glide::default(),
        }
    }
}

impl Effect for Multiband {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 } as f32;
        self.low_hz = -1.0;
        self.high_hz = -1.0;
        self.reset();
    }

    fn reset(&mut self) {
        for c in &mut self.cross {
            c.clear();
        }
        for b in &mut self.bands {
            b.reset();
        }
        self.master.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        let f = multiband_crossover_hz(p[1]);
        if f != self.low_hz {
            self.low_hz = f;
            self.cross[0].design(f, self.fs);
        }
        let f = multiband_crossover_hz(p[2]);
        if f != self.high_hz {
            self.high_hz = f;
            self.cross[1].design(f, self.fs);
            self.cross[2].design(f, self.fs);
        }
        let master_target = multiband_gain(p[0]);
        let dry_target = p[4] * p[4];
        let solo = multiband_solo(p[3]);
        let mode = (p[29] + 0.5) as i32;
        let mut set = [BandSettings { gin: 0.0, thr: 0.0, slope: 0.0, ca: 0.0, cr: 0.0, gout: 0.0, width: 0.0, state: 0 }; 3];
        for j in 0..3 {
            let b = 5 + 7 * j;
            let t = multiband_transfer(p[b + 1], p[b + 2]);
            set[j].gin = multiband_gain(p[b]);
            set[j].thr = t.threshold;
            set[j].slope = t.slope;
            set[j].ca = multiband_attack_coefficient(p[b + 3]);
            set[j].cr = multiband_release_coefficient(p[b + 4]);
            set[j].state = ((2.0 * p[b + 6]) as i32).clamp(0, 2);
            set[j].gout = if set[j].state == 2 || (solo != 0 && solo != j as i32 + 1) { 0.0 } else { multiband_gain(p[b + 5]) };
            set[j].width = p[26 + j];
        }
        let stereo = right.len() >= n;
        for i in 0..n {
            let input = [left[i], if stereo { right[i] } else { left[i] }];
            let mut band = [[0.0f32; 2]; 3];
            for side in 0..2 {
                let mut low_raw = 0.0;
                let mut rest = 0.0;
                self.cross[0].tick(side, input[side], &mut low_raw, &mut rest);
                let mut b1 = 0.0;
                let mut b2 = 0.0;
                self.cross[1].tick(side, rest, &mut b1, &mut b2);
                band[1][side] = b1;
                band[2][side] = b2;
                let mut ll = 0.0;
                let mut lh = 0.0;
                self.cross[2].tick(side, low_raw, &mut ll, &mut lh);
                band[0][side] = ll + lh;
            }
            let mut sum = [0.0f32; 2];
            for j in 0..3 {
                let b = &mut self.bands[j];
                let q = set[j];
                let mut l = band[j][0];
                let mut r = band[j][1];
                if q.state != 1 {
                    let gin = b.gin.next(q.gin);
                    let gout = b.gout.next(q.gout);
                    let d = (gin * l).abs().max((gin * r).abs()) * gin;
                    b.e1 = if d > b.e1 { d } else { b.e1 - b.e1 * q.cr };
                    if !b.envelope_set {
                        b.e2 = b.e1;
                        b.envelope_set = true;
                    } else {
                        b.e2 += (b.e1 - b.e2) * q.ca;
                    }
                    let g = if b.e2 >= q.thr && b.e2 > 0.0 { (q.thr + (b.e2 - q.thr) * q.slope) / b.e2 } else { 1.0 };
                    if !b.dry.set {
                        b.dry.next(dry_target);
                    }
                    let k = (b.dry.s + g) * gin * gout;
                    l *= k;
                    r *= k;
                    if mode == 0 {
                        let mut w = b.width.next(q.width);
                        if (w - q.width).abs() < 0.001 {
                            w = q.width;
                            b.width.s = q.width;
                        }
                        let a = (2.0 * w).clamp(0.0, 1.0);
                        let m = (2.0 * (1.0 - w)).clamp(0.0, 1.0);
                        let s = a * (l - r);
                        let mid = m * (l + r);
                        l = (mid + s) * 0.5;
                        r = (mid - s) * 0.5;
                    } else if q.width <= 0.5 {
                        let mid = (l + r) * 0.5;
                        let s = q.width * (l - r);
                        l = mid + s;
                        r = mid - s;
                    } else {
                        let c = q.width - 0.5;
                        l -= c * r;
                        r -= c * l;
                    }
                    b.dry.next(dry_target);
                }
                sum[0] += l;
                sum[1] += r;
            }
            let g = self.master.next(master_target);
            left[i] = sum[0] * g;
            if stereo {
                right[i] = sum[1] * g;
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_multiband() -> Box<dyn Effect> {
    Box::new(Multiband::new())
}

pub fn multiband_gain(v: f32) -> f32 {
    10.0f32.powf((48.0 * v - 24.0) / 20.0)
}
pub fn multiband_crossover_hz(v: f32) -> f32 {
    20.0 * 2.0f32.powf(9.0 * v)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MultibandTransfer {
    pub threshold_db: f32,
    pub threshold: f32,
    pub ratio: f32,
    pub slope: f32,
}

pub fn multiband_transfer(threshold: f32, ratio: f32) -> MultibandTransfer {
    let mut t = MultibandTransfer::default();
    t.threshold_db = -48.0 * (1.0 - threshold);
    t.threshold = 10.0f32.powf(t.threshold_db / 20.0);
    t.ratio = 30.0 * ratio + 1.0;
    t.slope = 1.0 / t.ratio;
    t
}
pub fn multiband_output(t: &MultibandTransfer, level: f32) -> f32 {
    if level >= t.threshold { t.threshold + (level - t.threshold) * t.slope } else { level }
}
pub fn multiband_attack_seconds(v: f32) -> f32 {
    0.05 * v * v
}
pub fn multiband_release_seconds(v: f32) -> f32 {
    0.99 * v + 0.01
}
pub fn multiband_attack_coefficient(v: f32) -> f32 {
    let t = multiband_attack_seconds(v);
    if t < 1e-6 { 1.0 } else { 1.0 - 0.1f32.powf(1.0 / (t * 44100.0)) }
}
pub fn multiband_release_coefficient(v: f32) -> f32 {
    1.0 - 0.1f32.powf(1.0 / (multiband_release_seconds(v) * 44100.0))
}
pub fn multiband_solo(v: f32) -> i32 {
    ((3.0 * v + 0.5) as i32).clamp(0, 3)
}

pub fn multiband_param_text(param: i32, v: f32) -> String {
    let hz = |f: f32| if f >= 1000.0 { format!("{:.1} kHz", f as f64 * 0.001) } else { format!("{:.1} Hz", f) };
    if param == 0 {
        return format!("{:.1} dB", (48.0 * v - 24.0) as f64);
    }
    if param == 1 || param == 2 {
        return hz(multiband_crossover_hz(v));
    }
    if param == 3 {
        const NAMES: [&str; 4] = ["Off", "Low", "Mid", "High"];
        return NAMES[multiband_solo(v) as usize].into();
    }
    if param == 4 {
        return format!("{:.0}%", 100.0 * v as f64 * v as f64);
    }
    if (5..26).contains(&param) {
        return match (param - 5) % 7 {
            0 => format!("{:.1} dB", (48.0 * v - 24.0) as f64),
            1 => format!("{:.1} dB", (-48.0 * (1.0 - v)) as f64),
            2 => format!("{:.1}", (30.0 * v + 1.0) as f64),
            3 => format!("{:.1} ms", (1000.0f32 * multiband_attack_seconds(v)) as f64),
            4 => format!("{:.1} ms", (1000.0f32 * multiband_release_seconds(v)) as f64),
            5 => format!("{:.1} dB", ((2.0 * v - 1.0) * 24.0) as f64),
            _ => {
                const NAMES: [&str; 3] = ["On", "Bypass", "Mute"];
                NAMES[((2.0 * v) as i32).clamp(0, 2) as usize].into()
            }
        };
    }
    if (26..29).contains(&param) {
        return format!("{:.0}%", 200.0 * v as f64);
    }
    if (v + 0.5) as i32 != 0 { "Mode 2".into() } else { "Mode 1".into() }
}

// =====================================================================================================================
// Tape Stop (FLM module 42)
// =====================================================================================================================

pub struct TapeStop {
    fs: f32,
    decay_a: f32,
    fade_c: f32,
    buffer: [Vec<f32>; 2],
    mask: usize,
    write: usize,
    read_pos: f32,
    u: f32,
    du: f32,
    x: f32,
    dx: f32,
    fade: f32,
    pos: i32,
    len: i32,
    pos_b: i32,
    len_b: i32,
    last: [f32; 2],
    decay: [f32; 2],
    playing: bool,
    primed: bool,
    pending: bool,
    transport: bool,
}

impl Default for TapeStop {
    fn default() -> Self {
        Self::new()
    }
}

impl TapeStop {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            decay_a: 0.999,
            fade_c: 0.0,
            buffer: [Vec::new(), Vec::new()],
            mask: 0,
            write: 0,
            read_pos: 0.0,
            u: 1.0,
            du: 0.0,
            x: 0.0,
            dx: 0.0,
            fade: 0.0,
            pos: 0,
            len: 0,
            pos_b: 0,
            len_b: 0,
            last: [0.0; 2],
            decay: [0.0; 2],
            playing: true,
            primed: false,
            pending: false,
            transport: true,
        }
    }
}

impl Effect for TapeStop {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 } as f32;
        let mut size = 4usize;
        while (size as f64) < 5.0 * self.fs as f64 {
            size <<= 1;
        }
        for b in &mut self.buffer {
            *b = vec![0.0; size];
        }
        self.mask = size - 1;
        self.decay_a = 1.0 - 44.1 / self.fs;
        self.fade_c = (-(TWO_PI as f32) / (0.005 * self.fs)).exp();
        self.primed = false;
        self.reset();
    }

    fn reset(&mut self) {
        for b in &mut self.buffer {
            b.fill(0.0);
        }
        self.write = 0;
        self.read_pos = 0.0;
        self.pos = 0;
        self.len = 0;
        self.u = 1.0;
        self.du = 0.0;
        self.pos_b = 0;
        self.len_b = (0.1 * self.fs) as i32;
        self.x = 0.0;
        self.dx = if self.len_b > 0 { 1.0 / self.len_b as f32 } else { 0.0 };
        self.last = [0.0; 2];
        self.decay = [0.0; 2];
        self.pending = false;
        self.fade = 0.0;
    }

    fn set_playing(&mut self, playing: bool) {
        self.transport = playing;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        if self.buffer[0].is_empty() {
            let fs = self.fs;
            self.prepare(fs as f64);
        }
        let on = p[4] > 0.5;
        if !self.primed {
            self.playing = on;
            self.primed = true;
        }
        if !self.transport {
            return;
        }
        if on != self.playing {
            let synced = p[6] > 0.5;
            let busy = self.pos != self.len;
            let t_start = (if synced { tape_stop_synced_seconds(p[3], bpm) } else { tape_stop_seconds(p[1]) })
                * if busy { 1.0 - self.u } else { 1.0 };
            let t_stop = (if synced { tape_stop_synced_seconds(p[2], bpm) } else { tape_stop_seconds(p[0]) })
                * if busy { self.u } else { 1.0 };
            let from = if busy { self.u } else if on { 0.0 } else { 1.0 };
            let to = if on { 1.0 } else { 0.0 };
            self.len = ((if on { t_start } else { t_stop }) * self.fs) as i32;
            self.pos = 0;
            self.u = from;
            self.du = if self.len > 0 { (to - from) / self.len as f32 } else { 0.0 };
            if on {
                self.len_b = (t_start.min(0.1) * self.fs) as i32;
                self.pos_b = 0;
                self.x = 0.0;
                self.dx = if self.len_b > 0 { 1.0 / self.len_b as f32 } else { 0.0 };
            }
            self.playing = on;
        }
        let base = tape_stop_base(p[5]);
        let size = (self.mask + 1) as f32;
        let tail = (0.1 * self.fs) as i32;
        let stereo = right.len() >= n;
        for i in 0..n {
            let input = [left[i], if stereo { right[i] } else { left[i] }];
            self.buffer[0][self.write] = input[0];
            self.buffer[1][self.write] = input[1];
            self.write = (self.write + 1) & self.mask;
            let mut out = [0.0f32; 2];
            if self.pos == self.len {
                if self.playing {
                    out[0] = input[0];
                    out[1] = input[1];
                    self.last = input;
                } else {
                    if self.pending {
                        self.decay = self.last;
                        self.pending = false;
                    }
                    for ch in 0..2 {
                        self.decay[ch] *= self.decay_a;
                        self.last[ch] = self.decay[ch];
                        self.decay[ch] *= self.decay_a;
                        if self.decay[ch] > -1e-20 && self.decay[ch] < 1e-20 {
                            self.decay[ch] = 0.0;
                        }
                        out[ch] = self.decay[ch];
                    }
                    self.fade = 0.0;
                }
                self.read_pos = self.write as f32;
            } else {
                let i0 = (self.read_pos as usize) & self.mask;
                let i1 = (i0 + 1) & self.mask;
                let frac = self.read_pos - (self.read_pos as usize) as f32;
                let mut t = [
                    self.buffer[0][i0] + (self.buffer[0][i1] - self.buffer[0][i0]) * frac,
                    self.buffer[1][i0] + (self.buffer[1][i1] - self.buffer[1][i0]) * frac,
                ];
                self.pos += 1;
                let speed = tape_stop_speed(base, self.u);
                self.u += self.du;
                if self.playing {
                    self.fade = (1.0 - self.fade_c) + self.fade_c * self.fade;
                    t[0] *= self.fade;
                    t[1] *= self.fade;
                }
                let mut xf = 0.0;
                if self.len - self.pos <= tail {
                    if self.pos_b < self.len_b {
                        xf = self.x;
                        self.x += self.dx;
                        self.pos_b += 1;
                    } else {
                        xf = 1.0;
                    }
                }
                for ch in 0..2 {
                    out[ch] = if self.playing { xf * input[ch] + (1.0 - xf) * t[ch] } else { t[ch] };
                    self.last[ch] = out[ch];
                }
                self.pending = true;
                self.read_pos += speed;
                if self.read_pos >= size {
                    self.read_pos -= size;
                }
            }
            left[i] = out[0];
            if stereo {
                right[i] = out[1];
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_tape_stop() -> Box<dyn Effect> {
    Box::new(TapeStop::new())
}

pub fn tape_stop_seconds(v: f32) -> f32 {
    (5.0 * v).max(0.005)
}
pub fn tape_stop_synced_step(v: f32) -> i32 {
    (9.0 * v).round().clamp(0.0, 9.0) as i32
}
pub fn tape_stop_synced_seconds(v: f32, bpm: f64) -> f32 {
    const SECONDS_TIMES_BPM: [f32; 10] = [0.0, 15.0, 22.5, 30.0, 45.0, 60.0, 120.0, 240.0, 480.0, 960.0];
    let whole = bpm as i32;
    if whole > 0 {
        (SECONDS_TIMES_BPM[tape_stop_synced_step(v) as usize] / whole as f32).max(0.005)
    } else {
        0.005
    }
}
pub fn tape_stop_base(warp: f32) -> f32 {
    let b = 2.0 * warp - 1.0;
    let k = if b.abs() >= 0.005 { 1.0 - 200.0f32.powf(b) } else { 0.005 };
    1.0 / (1.0 - k)
}
pub fn tape_stop_speed(base: f32, u: f32) -> f32 {
    (base.powf(u) - 1.0) / (base - 1.0)
}

pub fn tape_stop_param_text(param: i32, v: f32) -> String {
    const STEPS: [&str; 10] = ["Off", "1/4 beat", "3/8 beat", "1/2 beat", "3/4 beat", "1 beat", "2 beats", "4 beats", "8 beats", "16 beats"];
    match param {
        0 | 1 => {
            let ms = (5000.0 * v).round();
            if ms <= 0.0 {
                "Off".into()
            } else if ms < 1000.0 {
                format!("{ms:.0} ms")
            } else {
                format!("{:.2} s", ms as f64 * 0.001)
            }
        }
        2 | 3 => STEPS[tape_stop_synced_step(v) as usize].into(),
        5 => format!("{:.0}%", ((2.0 * v - 1.0) * 100.0).round() as f64),
        _ => if v > 0.5 { "On" } else { "Off" }.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(n: usize, hz: f64, fs: f64, amp_l: f32, amp_r: f32) -> (Vec<f32>, Vec<f32>) {
        let mut l = Vec::with_capacity(n);
        let mut r = Vec::with_capacity(n);
        for i in 0..n {
            let v = (TWO_PI * hz * i as f64 / fs).sin() as f32;
            l.push(amp_l * v);
            r.push(amp_r * v);
        }
        (l, r)
    }

    fn rms(x: &[f32], from: usize, to: usize) -> f64 {
        let mut a = 0.0;
        for v in &x[from..to.min(x.len())] {
            a += *v as f64 * *v as f64;
        }
        (a / (to.min(x.len()) - from) as f64).sqrt()
    }

    fn db(x: f64) -> f64 {
        20.0 * x.log10()
    }

    const COMB_DEFAULTS: [f32; 11] = [0.0, 0.33, 0.8, 0.75, 0.5, 0.25, 1.0, 0.0, 0.5, 0.5, 0.4];
    const MULTIBAND_DEFAULTS: [f32; 30] = [
        0.5, 0.3, 0.7, 0.0, 0.0,
        0.5, 1.0, 0.0, 0.3, 0.3, 0.5, 0.0,
        0.5, 1.0, 0.0, 0.3, 0.3, 0.5, 0.0,
        0.5, 1.0, 0.0, 0.3, 0.3, 0.5, 0.0,
        0.5, 0.5, 0.5, 0.0,
    ];
    const TAPE_STOP_DEFAULTS: [f32; 7] = [0.2, 0.2, 1.0 / 3.0, 1.0 / 3.0, 1.0, 0.5, 0.0];

    fn run(
        mut fx: Box<dyn Effect>,
        defaults: &[f32],
        values: &[(usize, f32)],
        (mut l, mut r): (Vec<f32>, Vec<f32>),
        fs: f64,
        held: Option<&[NoteMask]>,
        bpm: f64,
    ) -> (Vec<f32>, Vec<f32>) {
        fx.prepare(fs);
        let mut p = [0.0f32; 192];
        p[..defaults.len()].copy_from_slice(defaults);
        for &(k, v) in values {
            p[k] = v;
        }
        let n = l.len();
        let mut at = 0;
        while at < n {
            if let Some(h) = held {
                fx.set_held_notes(h);
            }
            let m = 256.min(n - at);
            fx.process(&mut l[at..at + m], &mut r[at..at + m], m, &p, bpm);
            at += m;
        }
        (l, r)
    }

    #[test]
    fn comb_laws_and_texts() {
        assert_eq!(comb_mode(0.0), 0);
        assert_eq!(comb_mode_clamped(0.5), 1);
        assert_eq!(comb_mode_clamped(1.0), 2);
        assert_eq!(comb_mode_clamped(0.49), 0);
        assert_eq!(comb_free_hz(0.0), 1.0);
        assert_eq!(comb_free_hz(1.0), 2500.0);
        assert!((comb_free_hz(0.5) - 157.1875).abs() < 1e-3);
        assert!((comb_free_hz(0.33) - 30.636).abs() < 0.01);
        assert_eq!(comb_note(0.5, 0.4), 52);
        assert!((comb_note_hz(52) - 164.814).abs() < 0.01);
        assert_eq!(comb_note(0.0, 0.0), 0);
        assert_eq!(comb_note_hz(0), 0.0);
        assert_eq!(comb_note(1.0, 1.0), 95);
        assert_eq!(comb_note_hz(69), 440.0);
        assert_eq!(comb_offset_octaves(0.5), 0);
        assert_eq!(comb_offset_octaves(0.0), -2);
        assert_eq!(comb_offset_octaves(1.0), 2);
        assert_eq!(comb_offset_octaves(0.214), -1);
        assert_eq!(comb_offset_octaves(0.755), 1);
        assert!((comb_glide(0.0) - 0.2).abs() < 1e-6);
        assert!((comb_glide(1.0) - 0.0001).abs() < 1e-7);
        assert!((comb_glide(0.25) - 0.18751).abs() < 1e-5);
        assert_eq!(comb_polarity_clamped(0.0), 0);
        assert_eq!(comb_polarity_clamped(1.0 / 3.0), 1);
        assert_eq!(comb_polarity_clamped(2.0 / 3.0), 2);
        assert_eq!(comb_polarity_clamped(1.0), 3);
        assert!((comb_delay_samples(164.814, 44100.0) - 270.56).abs() < 0.01);
        assert!((comb_delay_samples(1000.0, 44100.0) - 47.098).abs() < 0.001);
        assert_eq!(comb_param_text(0, 0.0), "Manual");
        assert_eq!(comb_param_text(0, 0.5), "Lowest Note");
        assert_eq!(comb_param_text(0, 1.0), "Detect Pitch");
        assert_eq!(comb_param_text(1, 0.5), "157.2 Hz");
        assert_eq!(comb_param_text(1, 1.0), "2.50 kHz");
        assert_eq!(comb_param_text(2, 0.8), "80 %");
        assert_eq!(comb_param_text(3, 0.75), "75 %");
        assert_eq!(comb_param_text(4, 0.5), "0 Oct");
        assert_eq!(comb_param_text(4, 1.0), "+2 Oct");
        assert_eq!(comb_param_text(4, 0.0), "-2 Oct");
        assert_eq!(comb_param_text(6, 1.0), "On");
        assert_eq!(comb_param_text(6, 0.0), "Off");
        assert_eq!(comb_param_text(7, 0.0), "Both +");
        assert_eq!(comb_param_text(7, 1.0 / 3.0), "Left -");
        assert_eq!(comb_param_text(7, 2.0 / 3.0), "Right -");
        assert_eq!(comb_param_text(7, 1.0), "Both -");
        assert_eq!(comb_param_text(8, 1.0), "5.0 %");
        assert_eq!(comb_param_text(8, 0.5), "0.0 %");
        assert_eq!(comb_param_text(9, 0.5), "3");
        assert_eq!(comb_param_text(10, 0.4), "E");
        assert_eq!(comb_param_text(10, 0.0), "C");
    }

    #[test]
    fn comb_tuning_level_and_sample_rates() {
        let fs = 48000.0;
        let at = fs as usize;
        let n = at + (0.25 * fs) as usize;
        let mut impulse = vec![0.0f32; n];
        impulse[at] = 1.0;
        {
            let d = comb_delay_samples(157.1875, fs);
            let y = run(make_comb(), &COMB_DEFAULTS, &[(1, 0.5), (2, 0.0), (3, 0.5), (5, 0.0), (6, 0.0)], (impulse.clone(), impulse.clone()), fs, None, 120.0);
            assert_eq!(y.0[at], 1.0);
            let sum: f64 = y.0[at + 1..].iter().map(|v| *v as f64).sum();
            assert!((sum - 0.5).abs() < 1e-3);
            let centre: f64 = y.0.iter().enumerate().skip(at + 1).map(|(i, v)| i as f64 * *v as f64).sum::<f64>() / sum;
            assert!((centre - (at as f64 + d)).abs() < 0.02);
            assert_eq!(y.0, y.1);
        }
        {
            let d = comb_delay_samples(157.1875, fs);
            let y = run(make_comb(), &COMB_DEFAULTS, &[(1, 0.5), (2, 0.5), (3, 1.0), (5, 0.0), (6, 0.0)], (impulse.clone(), impulse), fs, None, 120.0);
            for k in 1..=3 {
                let a = at + (k as f64 * d) as usize - 3;
                let b = a + 7;
                let sum: f64 = y.0[a..b].iter().map(|v| *v as f64).sum();
                assert!((sum - 0.5f64.powi(k - 1)).abs() < 2e-3);
            }
        }
    }

    #[test]
    fn comb_detector_period() {
        let fs = 48000.0;
        let mut block = vec![0.0f32; 2048];
        for i in 0..2048 {
            block[i] = (TWO_PI * i as f64 / 100.25).sin() as f32 + 0.4 * (TWO_PI * 2.0 * i as f64 / 100.25).sin() as f32;
        }
        assert!((comb_detect_period(&block, fs) - 100.25).abs() < 0.05);
        let quiet = vec![0.0f32; 2048];
        let p = comb_detect_period(&quiet, fs);
        assert!(p == 0.0 || p.is_finite());
    }

    #[test]
    fn multiband_laws_and_texts() {
        assert!((multiband_gain(0.5) - 1.0).abs() < 1e-6);
        assert!((multiband_gain(1.0) - 15.8489).abs() < 1e-3);
        assert!((multiband_gain(0.0) - 0.0630957).abs() < 1e-6);
        assert!((multiband_crossover_hz(0.3) - 129.96).abs() < 0.01);
        assert!((multiband_crossover_hz(0.7) - 1575.9).abs() < 0.1);
        assert_eq!(multiband_crossover_hz(0.0), 20.0);
        assert!((multiband_crossover_hz(1.0) - 10240.0).abs() < 0.01);
        let t = multiband_transfer(0.5, 0.1);
        assert!((t.threshold_db + 24.0).abs() < 1e-5);
        assert!((t.threshold - 0.0630957).abs() < 1e-6);
        assert!((t.ratio - 4.0).abs() < 1e-5);
        assert!((multiband_output(&t, 1.0) - (0.0630957 + 0.9369043 / 4.0)).abs() < 1e-6);
        assert_eq!(multiband_output(&t, 0.05), 0.05);
        assert_eq!(multiband_transfer(1.0, 0.0).threshold, 1.0);
        assert_eq!(multiband_transfer(1.0, 1.0).ratio, 31.0);
        assert!((multiband_attack_seconds(0.3) - 0.0045).abs() < 1e-6);
        assert_eq!(multiband_attack_seconds(1.0), 0.05);
        assert!((multiband_release_seconds(0.3) - 0.307).abs() < 1e-6);
        assert!((multiband_release_seconds(0.0) - 0.01).abs() < 1e-7);
        assert_eq!(multiband_attack_coefficient(0.0), 1.0);
        assert!(((1.0 - multiband_release_coefficient(0.3) as f64).powf(0.307 * 44100.0) - 0.1).abs() < 2e-3);
        assert!(((1.0 - multiband_attack_coefficient(1.0) as f64).powf(0.05 * 44100.0) - 0.1).abs() < 2e-3);
        assert_eq!(multiband_solo(0.0), 0);
        assert_eq!(multiband_solo(1.0 / 3.0), 1);
        assert_eq!(multiband_solo(2.0 / 3.0), 2);
        assert_eq!(multiband_solo(1.0), 3);
        assert_eq!(multiband_param_text(0, 0.5), "0.0 dB");
        assert_eq!(multiband_param_text(0, 0.31), "-9.1 dB");
        assert_eq!(multiband_param_text(1, 0.3), "130.0 Hz");
        assert_eq!(multiband_param_text(2, 0.7), "1.6 kHz");
        assert_eq!(multiband_param_text(3, 0.0), "Off");
        assert_eq!(multiband_param_text(3, 2.0 / 3.0), "Mid");
        assert_eq!(multiband_param_text(4, 0.5), "25%");
        assert_eq!(multiband_param_text(13, 0.5), "-24.0 dB");
        assert_eq!(multiband_param_text(14, 0.1), "4.0");
        assert_eq!(multiband_param_text(15, 0.3), "4.5 ms");
        assert_eq!(multiband_param_text(16, 0.3), "307.0 ms");
        // regression: the C++ multiplies by 1000 in f32 (876.25 -> "876.2"); f64 gave "876.3"
        for param in [9, 16, 23] {
            assert_eq!(multiband_param_text(param, 0.875), "876.2 ms");
        }
        assert_eq!(multiband_param_text(17, 0.75), "12.0 dB");
        assert_eq!(multiband_param_text(12, 0.75), "12.0 dB");
        assert_eq!(multiband_param_text(11, 0.0), "On");
        assert_eq!(multiband_param_text(18, 0.5), "Bypass");
        assert_eq!(multiband_param_text(25, 1.0), "Mute");
        assert_eq!(multiband_param_text(26, 0.5), "100%");
        assert_eq!(multiband_param_text(29, 0.0), "Mode 1");
        assert_eq!(multiband_param_text(29, 1.0), "Mode 2");
    }

    #[test]
    fn multiband_rest_is_all_pass() {
        let fs = 48000.0;
        let n = fs as usize;
        let a = n / 2;
        for hz in [40.0, 130.0, 500.0, 1576.0, 6000.0] {
            let (l, r) = sine(n, hz, fs, 0.5, 0.5);
            let y = run(make_multiband(), &MULTIBAND_DEFAULTS, &[], (l, r), fs, None, 120.0);
            assert!(db(rms(&y.0, a, n) / (0.5 / 2.0f64.sqrt())).abs() < 0.05);
            assert_eq!(y.0, y.1);
        }
    }

    #[test]
    fn tape_stop_laws_and_texts() {
        assert_eq!(tape_stop_seconds(0.2), 1.0);
        assert_eq!(tape_stop_seconds(0.0), 0.005);
        assert_eq!(tape_stop_seconds(1.0), 5.0);
        assert_eq!(tape_stop_synced_step(1.0 / 3.0), 3);
        assert_eq!(tape_stop_synced_step(0.0), 0);
        assert_eq!(tape_stop_synced_step(1.0), 9);
        assert_eq!(tape_stop_synced_seconds(1.0 / 3.0, 120.0), 0.25);
        assert!((tape_stop_synced_seconds(1.0 / 3.0, 127.5) - 30.0 / 127.0).abs() < 1e-7);
        assert_eq!(tape_stop_synced_seconds(0.0, 120.0), 0.005);
        assert_eq!(tape_stop_synced_seconds(1.0, 120.0), 8.0);
        assert!((tape_stop_base(0.5) - 1.0 / 0.995).abs() < 1e-6);
        assert!((tape_stop_base(1.0) - 0.005).abs() < 1e-6);
        assert!((tape_stop_base(0.0) - 200.0).abs() < 1e-3);
        for warp in [0.0f32, 0.3, 0.5, 1.0] {
            let b = tape_stop_base(warp);
            assert!(tape_stop_speed(b, 0.0).abs() < 1e-6);
            assert!((tape_stop_speed(b, 1.0) - 1.0).abs() < 1e-5);
        }
        assert!((tape_stop_speed(tape_stop_base(0.5), 0.5) - 0.5).abs() < 0.002);
        assert!((tape_stop_speed(tape_stop_base(1.0), 0.5) - 0.934).abs() < 0.002);
        assert!((tape_stop_speed(tape_stop_base(0.0), 0.5) - 0.066).abs() < 0.002);
        assert_eq!(tape_stop_param_text(0, 0.2), "1.00 s");
        assert_eq!(tape_stop_param_text(1, 0.04), "200 ms");
        assert_eq!(tape_stop_param_text(0, 0.0), "Off");
        assert_eq!(tape_stop_param_text(2, 1.0 / 3.0), "1/2 beat");
        assert_eq!(tape_stop_param_text(3, 1.0), "16 beats");
        assert_eq!(tape_stop_param_text(4, 1.0), "On");
        assert_eq!(tape_stop_param_text(4, 0.0), "Off");
        assert_eq!(tape_stop_param_text(5, 0.5), "0%");
        assert_eq!(tape_stop_param_text(6, 1.0), "On");
    }

    #[test]
    fn tape_stop_play_passes_and_stop_is_silent() {
        let fs = 48000.0;
        let n = 2 * fs as usize;
        let (l, r) = sine(n, 1000.0, fs, 0.5, 0.25);
        let y = run(make_tape_stop(), &TAPE_STOP_DEFAULTS, &[], (l.clone(), r.clone()), fs, None, 120.0);
        assert_eq!(y.0, l);
        assert_eq!(y.1, r);
        let z = run(make_tape_stop(), &TAPE_STOP_DEFAULTS, &[(4, 0.0)], (l.clone(), r), fs, None, 120.0);
        assert!(z.0.iter().all(|v| *v == 0.0) && z.1.iter().all(|v| *v == 0.0));
        let mut fx = make_tape_stop();
        fx.prepare(fs);
        let p = [0.0f32; 192];
        let (mut a, mut b) = sine(4800, 1000.0, fs, 0.5, 0.5);
        let (ia, ib) = (a.clone(), b.clone());
        fx.set_playing(false);
        fx.process(&mut a, &mut b, 4800, &p, 120.0);
        assert_eq!(a, ia);
        assert_eq!(b, ib);
        assert_eq!(fx.latency_samples(), 0);
    }

    #[test]
    fn tape_stop_reset_is_deterministic() {
        let fs = 48000.0;
        let (l, r) = sine(9600, 1000.0, fs, 0.5, 0.5);
        let mut fx = make_tape_stop();
        fx.prepare(fs);
        let mut p = [0.0f32; 192];
        p[4] = 0.0;
        let (mut a, mut b) = (l.clone(), r.clone());
        fx.process(&mut a, &mut b, 9600, &p, 120.0);
        fx.reset();
        let (mut c, mut d) = (l, r);
        fx.process(&mut c, &mut d, 9600, &p, 120.0);
        assert_eq!(a, c);
        assert_eq!(b, d);
    }
}
