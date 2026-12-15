//! Port of `src/core/FreqShifterFl.{h,cpp}`: FL Studio's Frequency Shifter as a LYNX mixer effect.
//!
//! The plugin's own engine rebuilt (docs/analise/REA_rodada154.md; clean-room). Per sample:
//! parameter glides -> feedback (the library's `tanhf` of the last wet sample) -> 20 Hz high-pass
//! and 20 kHz low-pass (the low-pass always designed for 44.1 kHz, as FL's) -> either ring
//! modulator, or the shifter (HQ: a 16th-order crossover re-designed every 32 samples, with a
//! 2 ms cross-fade when the shift changes sign; the dry path through matching all-pass crossovers)
//! -> a 4 + 4 section all-pass Hilbert pair -> single side band with the quadrature oscillator,
//! the L / R Shape knobs mixing the upper and lower bands -> wet / dry (Mix) -> Mono<Stereo
//! cross-mix. Float32 like the engine, coefficient design in double; the float math routines are
//! the ones of the engine's C run-time (`crate::ildsp_math`, `tanhf`).

use std::any::Any;

use crate::denormals::ScopedFlushDenormals;
use crate::effects::{Effect, EffectParams};
use crate::ildsp_math::{powf, vsin1};

pub const NUM_PARAMS: usize = 10;
pub const RAW_MIN: [i32; NUM_PARAMS] = [0, 0, -70000, 0, 0, 0, 0, 0, 0, 0];
pub const RAW_MAX: [i32; NUM_PARAMS] = [10000, 2, 70000, 10000, 10000, 10000, 10000, 10000, 2, 10000];
pub const SONG_PPQ: f64 = 960.0; // Song.h `ppq`

const TWO_PI_F: f32 = 6.2831855f32;
const BUTTERWORTH_Q: [f64; 4] = [0.509795606136322, 0.601344883441925, 0.8999761939048767, 2.562915325164795];
// the Hilbert pair's all-pass coefficients (first chain, then the second)
const HILBERT_COEF: [f32; 8] = [
    0.4794009, 0.8762185, 0.97659755, 0.9974992, 0.1617585, 0.7330289, 0.94534963, 0.99059916,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub raw: [i32; NUM_PARAMS],
}

impl Default for State {
    fn default() -> Self {
        Self { raw: [10000, 1, 70000, 0, 10000, 10000, 5000, 10000, 1, 5000] }
    }
}

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

/// FL's state (0xD5): i32 version (<= 4) + 10 x i32 controls + i32 flags + i32 side-chain track.
pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 + 4 * NUM_PARAMS || i32_at(d, 0) > 4 {
        return None;
    }
    let mut s = State { raw: [0; NUM_PARAMS] };
    for k in 0..NUM_PARAMS {
        s.raw[k] = i32_at(d, 4 + 4 * k).clamp(RAW_MIN[k], RAW_MAX[k]);
    }
    Some(s)
}

pub fn to_params(s: &State, params: &mut [f32]) {
    for k in 0..NUM_PARAMS.min(params.len()) {
        params[k] = ((s.raw[k] - RAW_MIN[k]) as f64 / (RAW_MAX[k] - RAW_MIN[k]) as f64) as f32;
    }
}

fn control_value(k: usize, raw: i32) -> f32 {
    let x = (raw - RAW_MIN[k]) as f64 * (1.0 / (RAW_MAX[k] - RAW_MIN[k]) as f64);
    x.clamp(0.0, 1.0) as f32
}

pub fn param_text(param: i32, v01: f32) -> String {
    let v = v01.clamp(0.0, 1.0);
    match param {
        1 => {
            if v < 1.0f32 / 3.0 {
                "Frequency shifter HQ".to_string()
            } else if v < 2.0f32 / 3.0 {
                "Frequency shifter".to_string()
            } else {
                "Ring modulator".to_string()
            }
        }
        2 => {
            let s = 2.0f32 * v - 1.0;
            let hz = if s == 0.0 {
                0.0
            } else {
                (if s < 0.0 { -0.1 } else { 0.1 }) * 2.0f64.powf(17.60964 * (s as f64).abs())
            };
            format!("{hz:.1} Hz (20 kHz range)")
        }
        3 => format!("{:.0}°", (v * 90.0) as f64),
        6 => format!("{:+.0}%", ((2.0 * v - 1.0) * 100.0) as f64),
        8 => {
            if v < 1.0f32 / 3.0 {
                "20 kHz".to_string()
            } else if v < 2.0f32 / 3.0 {
                "200 Hz".to_string()
            } else {
                "Tempo".to_string()
            }
        }
        9 => {
            let x = v + 0.5f32;
            let val = x * 360.0 - if x >= 1.0 { 360.0f32 } else { 0.0 };
            format!("{:.0}°", val as f64)
        }
        _ => format!("{:.0}%", (v * 100.0) as f64),
    }
}

/// The engine's `tanhf`: a rational fit below 1, `1 - 2/(e^{2x} + 1)` with a 32-entry exp table
/// up to 10, 1 beyond.
pub fn tanhf(x: f32) -> f32 {
    const LEAD: [u32; 32] = [
        1065353216, 1065533440, 1065713664, 1065910272, 1066106880, 1066303488, 1066516480, 1066713088,
        1066926080, 1067155456, 1067368448, 1067597824, 1067827200, 1068072960, 1068318720, 1068564480,
        1068826624, 1069072384, 1069350912, 1069613056, 1069891584, 1070170112, 1070465024, 1070759936,
        1071071232, 1071366144, 1071693824, 1072005120, 1072349184, 1072676864, 1073020928, 1073381376,
    ];
    const TRAIL: [u32; 32] = [
        0, 970484104, 984288671, 977302532, 976097054, 982574637, 955571424, 986955427, 987742534,
        970169244, 987023746, 985730060, 989551270, 981822163, 977401682, 982504967, 958293624, 988724509,
        965360116, 984691497, 983345221, 988214809, 982659156, 983594567, 958372184, 988733023, 969797312,
        988027805, 935782336, 982705775, 982905940, 955037392,
    ];
    let ffrom = f32::from_bits;
    let ux = x.to_bits();
    let ax = ux & 0x7fffffff;
    if ax < 0x39000000 {
        return x;
    }
    if ax > 0x7f800000 {
        return x + x;
    }
    let mut two = if ax != ux { 1.0f32 } else { 0.0 };
    two += two;
    let sgn = 1.0f32 - two;
    let y = sgn * x;
    let r: f32;
    if y > 10.0 {
        r = 1.0;
    } else if !(1.0f32 < y) {
        let y2 = y * y;
        let y3 = y2 * y;
        let (p, q) = if ffrom(1063675494) > y {
            (
                (y2 * ffrom(944581501) - ffrom(985644190)) * y2 - ffrom(1049647328),
                y2 * ffrom(1051686556) + ffrom(1062765904),
            )
        } else {
            (
                (y2 * ffrom(941656536) - ffrom(983666176)) * y2 - ffrom(1047951793),
                y2 * ffrom(1050003039) + ffrom(1060690784),
            )
        };
        r = (p * y3) / q + y;
    } else {
        let z = y + y;
        let mut t = z * ffrom(1111009851);
        t = if t > 0.0 { t + 0.5 } else { t - 0.5 };
        let n = t as i32;
        let j = (n & 31) as usize;
        let m = n & !31;
        let r1 = z - (n as f32) * ffrom(1018261504);
        let r2 = (-n) as f32 * ffrom(897973748);
        let qd = m / 32;
        let h = qd / 2;
        let s1 = ffrom(((h + 0x7f) as u32) << 23);
        let s2 = ffrom(((qd - h + 0x7f) as u32) << 23);
        let rr = r2 + r1;
        let mut pp = rr * ffrom(1042983595) + 0.5;
        pp *= rr * rr;
        let t1 = ffrom(LEAD[j]);
        let t2 = ffrom(TRAIL[j]);
        pp += r2;
        pp += r1;
        pp *= t2 + t1;
        pp += t2;
        pp += t1;
        pp *= s1;
        pp *= s2;
        r = 1.0 - 2.0 / (pp + 1.0);
    }
    r * sgn
}

/// RBJ low-pass (type 0) / high-pass (type 1) as the engine designs them, coefficients stored as
/// b0, b1, b2, -a1, -a2.
fn design_lp_hp(typ: i32, f: f64, fs: f64, q: f64, o: &mut [f32; 5]) {
    let w = (f * 6.283185307179586) / fs;
    let s = w.sin();
    let c = w.cos();
    let alpha = (0.5 / q) * s;
    let a1 = c * -2.0;
    let a2 = 1.0 - alpha;
    let a0 = alpha + 1.0;
    let (b0, b1) = if typ == 0 {
        let b1 = 1.0 - c;
        (b1 * 0.5, b1)
    } else {
        ((c + 1.0) * 0.5, -(c + 1.0))
    };
    let inv = 1.0 / a0;
    o[0] = (inv * b0) as f32;
    o[1] = (inv * b1) as f32;
    o[2] = (inv * b0) as f32;
    o[3] = -(inv * a1) as f32;
    o[4] = -(inv * a2) as f32;
}

/// One scalar section: y = ((c3*y1 + c4*y2) + c2*x2) + (c0*x + c1*x1).
#[derive(Clone)]
struct Biquad {
    rate: f64,
    c: [f32; 5],
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self { rate: 44100.0, c: [0.0; 5], x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }
}

impl Biquad {
    fn run(&mut self, x: f32) -> f32 {
        let y = ((self.c[3] * self.y1 + self.c[4] * self.y2) + self.c[2] * self.x2)
            + (x * self.c[0] + self.x1 * self.c[1]);
        self.y2 = self.y1;
        self.x2 = self.x1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Four lanes of a section (lanes 0, 1 and 2, 3 share their coefficients).
#[derive(Clone)]
struct Stage4 {
    rate: f64,
    c: [[f32; 4]; 5],
    y1: [f32; 4],
    y2: [f32; 4],
    x1: [f32; 4],
    x2: [f32; 4],
}

impl Default for Stage4 {
    fn default() -> Self {
        Self {
            rate: 44100.0,
            c: [[0.0; 4]; 5],
            y1: [0.0; 4],
            y2: [0.0; 4],
            x1: [0.0; 4],
            x2: [0.0; 4],
        }
    }
}

#[derive(Clone)]
struct Bank {
    st: [Stage4; 8],
    count: usize,
}

impl Default for Bank {
    fn default() -> Self {
        Self { st: Default::default(), count: 0 }
    }
}

impl Bank {
    /// Lanes 0, 1 low-pass at `f_low`, lanes 2, 3 high-pass at `f_high`.
    fn design(&mut self, f_low: f32, f_high: f32) {
        self.count = 8;
        for k in 0..4 {
            let (mut lo, mut hi) = ([0.0f32; 5], [0.0f32; 5]);
            design_lp_hp(0, f_low as f64, self.st[k].rate, BUTTERWORTH_Q[k], &mut lo);
            design_lp_hp(1, f_high as f64, self.st[k].rate, BUTTERWORTH_Q[k], &mut hi);
            for i in 0..5 {
                self.st[k].c[i][0] = lo[i];
                self.st[k].c[i][1] = lo[i];
                self.st[k].c[i][2] = hi[i];
                self.st[k].c[i][3] = hi[i];
            }
        }
        for k in 0..4 {
            let c = self.st[k].c;
            self.st[k + 4].c = c;
        }
    }

    fn run(&mut self, v: &mut [f32; 4]) {
        for k in 0..self.count {
            let s = &mut self.st[k];
            for l in 0..4 {
                let x = v[l];
                let mut y = s.x1[l] * s.c[1][l] + x * s.c[0][l];
                y += s.c[2][l] * s.x2[l];
                y += s.y1[l] * s.c[3][l];
                y += s.c[4][l] * s.y2[l];
                s.x2[l] = s.x1[l];
                s.x1[l] = x;
                s.y2[l] = s.y1[l];
                s.y1[l] = y;
                v[l] = y;
            }
        }
    }
}

struct Hilbert {
    coef: [[f32; 4]; 8],
    st: [[[f32; 4]; 4]; 8], // x1, x2, y1, y2 per section
    delayed: [f32; 4],
}

impl Hilbert {
    fn run(&mut self, inp: &[f32; 4], a: &mut [f32; 4], b: &mut [f32; 4]) {
        a.copy_from_slice(&self.delayed);
        for chain in 0..2 {
            let mut v = *inp;
            for k in chain * 4..chain * 4 + 4 {
                for l in 0..4 {
                    let s = &mut self.st[k][l];
                    let mut t = v[l] + s[3];
                    t *= self.coef[k][l];
                    t -= s[1];
                    s[3] = s[2];
                    s[1] = s[0];
                    s[0] = v[l];
                    s[2] = t;
                    v[l] = t;
                }
            }
            if chain == 0 {
                self.delayed.copy_from_slice(&v);
            } else {
                b.copy_from_slice(&v);
            }
        }
    }
}

/// FL's Frequency Shifter engine (FL dispatch 2 / 5 in the C++ is the host's business).
pub struct Engine {
    target: [f32; NUM_PARAMS],
    cur: [f32; NUM_PARAMS],
    k_smooth: f32,
    k_freq: f32,
    fade: f32,
    fade_step: f32,
    fade_rate: f32,
    phase0: f32,
    restart: u8,
    playing: bool,
    hq: bool,
    tempo_range: bool,
    range200: bool,
    shifter: i32,
    dry: f32,
    wet: f32,
    shape_r1: f32,
    shape_l1: f32,
    shape_r: f32,
    shape_l: f32,
    freq_target: f32,
    freq: f32,
    lr_offset: f32,
    stereo: f32,
    pos: f64,
    next: f64,
    inc: f64,
    phase: f64,
    inv_rate_d: f64,
    rate: f64,
    inv_rate: f32,
    fb: f32,
    counter: i32,
    last_l: f32,
    last_r: f32,
    hilbert: Hilbert,
    banks: [Bank; 5], // 0x390 split, 0x8a0 / 0xdb0 the two halves, 0x12c0 / 0x17d0 the dry path
    hp_l: Biquad,
    hp_r: Biquad,
    lp_l: Biquad,
    lp_r: Biquad,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut hilbert = Hilbert { coef: [[0.0; 4]; 8], st: [[[0.0; 4]; 4]; 8], delayed: [0.0; 4] };
        for k in 0..8 {
            for l in 0..4 {
                hilbert.coef[k][l] = HILBERT_COEF[k];
            }
        }
        let mut e = Self {
            target: [0.0; NUM_PARAMS],
            cur: [0.0; NUM_PARAMS],
            k_smooth: 0.0,
            k_freq: 0.0,
            fade: 1.0,
            fade_step: 0.0,
            fade_rate: 0.0,
            phase0: 0.0,
            restart: 0,
            playing: false,
            hq: false,
            tempo_range: false,
            range200: false,
            shifter: 0,
            dry: 0.0,
            wet: 0.0,
            shape_r1: 0.0,
            shape_l1: 0.0,
            shape_r: 0.0,
            shape_l: 0.0,
            freq_target: 0.0,
            freq: 0.0,
            lr_offset: 0.0,
            stereo: 1.0,
            pos: 0.0,
            next: 0.0,
            inc: 0.0,
            phase: 0.0,
            inv_rate_d: 0.0,
            rate: 44100.0,
            inv_rate: 0.0,
            fb: 0.0,
            counter: 0,
            last_l: 0.0,
            last_r: 0.0,
            hilbert,
            banks: Default::default(),
            hp_l: Biquad::default(),
            hp_r: Biquad::default(),
            lp_l: Biquad::default(),
            lp_r: Biquad::default(),
        };
        // the constructor: 44.1 kHz, then every control at its default
        e.set_rate(44100.0);
        for i in 0..NUM_PARAMS {
            let mut v = 0.5f32;
            if i == 0 {
                v = 1.0;
            } else if i == 1 || i == 3 || i == 8 {
                v = 0.0;
            }
            e.target[i] = v;
            e.cur[i] = v;
            e.set_param(i, v);
        }
        e
    }

    pub fn set_rate(&mut self, fs: f64) {
        self.rate = fs;
        self.hp_l.rate = fs;
        self.hp_r.rate = fs;
        design_lp_hp(1, 20.0, fs, 0.5, &mut self.hp_l.c);
        design_lp_hp(1, 20.0, fs, 0.5, &mut self.hp_r.c);
        // the low-pass keeps its construction rate (44.1 kHz), as FL's
        let lp_rate = self.lp_l.rate;
        design_lp_hp(0, 20000.0, lp_rate, 0.5, &mut self.lp_l.c);
        let lp_rate_r = self.lp_r.rate;
        design_lp_hp(0, 20000.0, lp_rate_r, 0.5, &mut self.lp_r.c);
        self.fade_rate = 499.99997f32 / fs as f32;
        self.k_smooth = (1.0 - 0.09999999999999998f64.powf(200.0 / fs)) as f32;
        self.k_freq = (1.0 - 0.09999999999999998f64.powf(10.0 / fs)) as f32;
        self.inv_rate_d = 1.0 / fs;
        self.inv_rate = self.inv_rate_d as f32;
        for b in &mut self.banks {
            for s in &mut b.st {
                s.rate = fs;
            }
        }
    }

    /// FL's dispatch 3: the control's target (0..1).
    pub fn set_control(&mut self, index: i32, v: f32) {
        if index < 0 || index as usize >= NUM_PARAMS {
            return;
        }
        let i = index as usize;
        self.target[i] = v;
        if i == 1 || i == 2 || i == 8 {
            self.set_param(i, v);
        }
    }

    fn set_param(&mut self, i: usize, v: f32) {
        match i {
            0 => {
                let t = v + v;
                self.wet = if t >= 0.0 { t.min(1.0) } else { 0.0 };
                let d = 2.0f32 - t;
                self.dry = if d >= 0.0 { d.min(1.0) } else { 0.0 };
            }
            1 => {
                self.hq = if v < 0.6666 { v < 0.3333 } else { false };
                self.shifter = if v < 0.6666 { 1 } else { 0 };
            }
            2 => self.freq_target = v,
            3 => self.lr_offset = v * 0.25,
            4 => {
                self.shape_l = v;
                self.shape_l1 = 1.0 - v;
            }
            5 => {
                self.shape_r = v;
                self.shape_r1 = 1.0 - v;
            }
            6 => self.fb = (v * 1.005 + v * 1.005) - 1.005,
            7 => self.stereo = (1.0 - v) * 0.5,
            8 => {
                let t = v >= 0.6666;
                if t != self.tempo_range {
                    self.tempo_range = t;
                    self.restart = 1;
                }
                self.range200 = v >= 0.3333 && v < 0.6666;
            }
            9 => self.phase0 = v + 0.5,
            _ => {}
        }
    }

    fn glide(&mut self) {
        const ORDER: [usize; 7] = [0, 4, 5, 6, 7, 3, 9];
        for &i in &ORDER {
            if self.cur[i] == self.target[i] {
                continue;
            }
            let c = (self.target[i] - self.cur[i]) * self.k_smooth + self.cur[i];
            self.cur[i] = c;
            let mut v = c;
            if (c - self.target[i]).abs() < 1.0e-5 {
                self.cur[i] = self.target[i];
                v = self.target[i];
            }
            self.set_param(i, v);
        }
    }

    fn frequency_hz(&self, x: f32) -> f32 {
        let k = if self.range200 { 10.965784f32 } else { 17.60964 };
        if x >= 0.5 {
            let s = ((x - 0.5) + x) - 0.5;
            if s == 0.0 {
                return 0.0;
            }
            return powf(2.0, s * k) * 0.1;
        }
        let mut t = 0.5f32 - x;
        t += t;
        if t == 0.0 {
            return -0.0;
        }
        powf(2.0, k * t) * -0.1
    }

    /// One sample in place; `tempo` in BPM; the song position (beats) of this and the next sample
    /// while the transport plays, -1 when stopped (FL's per-sample call).
    pub fn process_sample(&mut self, left: &mut f32, right: &mut f32, tempo: f64, host_pos: f64, host_next: f64) {
        let on = host_pos >= 0.0;
        if !self.playing && on {
            self.restart |= 1;
            self.pos = host_pos;
            self.playing = on;
            self.next = host_next;
        } else {
            self.playing = on;
            if on {
                self.pos = host_pos;
                self.next = host_next;
            } else {
                let d = tempo * 0.016666666666666666 * self.inv_rate_d;
                self.pos = d + self.pos;
                self.next = self.pos + d;
            }
        }
        self.glide();
        {
            let d = self.freq_target - self.freq;
            self.freq = if d.abs() > 1.0e-4 { d * self.k_freq + self.freq } else { self.freq_target };
        }
        let in_l = *left;
        let in_r = *right;
        let p_l = self.lp_l.run(self.hp_l.run(tanhf(self.fb * self.last_l) + in_l));
        let p_r = self.lp_r.run(self.hp_r.run(tanhf(self.fb * self.last_r) + in_r));

        let mut f = 0.0f32; // the shift in Hz (or the tempo period's frequency) — the HQ crossover's centre
        if self.tempo_range {
            let d = if self.shifter == 0 {
                2.0f64.powf(((1.0f32 - self.freq) * 7.0) as f64) * 48.0
            } else if self.freq >= 0.5 {
                2.0f64.powf((7.0f32 - (self.freq - 0.5) * 14.0) as f64) * 48.0
            } else {
                2.0f64.powf((7.0f32 - (0.5 - self.freq) * 14.0) as f64) * -48.0
            };
            let period = (d as i32) as f64 * 0.005208333333333333;
            if self.restart != 0 {
                self.restart = 0;
                if period > 0.0 {
                    let t = ((self.pos / period) as f32 + self.phase0) as f64;
                    self.phase = t - (t as i32) as f64;
                } else {
                    let t = ((-1.0 / period) * self.pos) as f32 as f64;
                    let u = 1.0 - (t - (t as i32) as f64) + self.phase0 as f64;
                    self.phase = u - (u as i32) as f64;
                }
            }
            self.inc = (((self.next - self.pos) / period) as f32) as f64;
            f = if self.inc == 0.0 { 0.0 } else { (1.0 / (self.inc * self.rate)) as f32 };
        } else {
            if self.restart != 0 {
                self.restart = 0;
                self.phase = self.phase0 as f64;
            }
            if self.shifter == 0 {
                if self.freq != 0.0 {
                    let k = if self.range200 { 10.965784f32 } else { 17.60964 };
                    f = powf(2.0, self.freq * k) * 0.1;
                }
            } else {
                f = self.frequency_hz(self.freq);
            }
            self.inc = (f * self.inv_rate) as f64;
        }

        let mut dry_l = in_l;
        let mut dry_r = in_r;
        let (wet_l, wet_r);
        if self.shifter == 0 {
            // ring modulator (the side chain input is not routed in LYNX: the oscillator path)
            let ph = self.phase as f32;
            wet_l = (((ph * TWO_PI_F) as f64).cos() * p_l as f64) as f32;
            let mut t = ph + self.lr_offset;
            t = (t - (t as i32) as f32) * TWO_PI_F;
            wet_r = ((t as f64).cos() * p_r as f64) as f32;
            let u = self.inc + self.phase;
            self.phase = u - (u as i32) as f64;
        } else {
            let mut v = [0.0f32; 4];
            if self.hq {
                if self.counter == 0 {
                    self.fade_step = if f >= 0.0 { self.fade_rate } else { -self.fade_rate };
                    let af = f.abs();
                    let mut lo = 22050.0f32 - af;
                    lo = if lo < 20.0 { 20.0 } else { lo.min(20000.0) };
                    let hi = if af >= 20.0 { af.min(20000.0) } else { 20.0 };
                    self.banks[0].design(lo, hi);
                    self.banks[1].design(hi, hi);
                    self.banks[2].design(lo, lo);
                    self.banks[3].design(lo, lo);
                    self.banks[4].design(hi, hi);
                }
                self.counter = if self.counter + 1 == 32 { 0 } else { self.counter + 1 };
                let mut s = [p_l, p_r, p_l, p_r];
                self.banks[0].run(&mut s);
                let mut a = [s[0], s[1], s[0], s[1]];
                let mut b = [s[2], s[3], s[2], s[3]];
                self.banks[1].run(&mut a);
                self.banks[2].run(&mut b);
                let (a0, a1) = (a[0] + a[2], a[1] + a[3]);
                let (b0, b1) = (b[0] + b[2], b[1] + b[3]);
                let mut d = [in_l, in_r, in_l, in_r];
                self.banks[3].run(&mut d);
                let (s0, s1) = (d[0] + d[2], d[1] + d[3]);
                let mut e = [s0, s1, s0, s1];
                self.banks[4].run(&mut e);
                dry_l = e[0] + e[2];
                dry_r = e[1] + e[3];
                let m = self.fade;
                let m1 = 1.0f32 - m;
                v[0] = a0 * m + b0 * m1;
                v[1] = a1 * m + b1 * m1;
                v[2] = b0 * m + a0 * m1;
                v[3] = b1 * m + a1 * m1;
                let nm = m + self.fade_step;
                self.fade = nm;
                if !(nm >= 0.0) {
                    self.fade = 0.0;
                } else if nm > 1.0 {
                    self.fade = 1.0;
                }
            } else {
                v = [p_l, p_r, p_l, p_r];
            }
            let (mut a, mut b) = ([0.0f32; 4], [0.0f32; 4]);
            self.hilbert.run(&v, &mut a, &mut b);
            let ph = self.phase as f32;
            let x = ph * TWO_PI_F;
            let mut t = ph + self.lr_offset;
            t = (t - (t as i32) as f32) * TWO_PI_F;
            let s0 = vsin1(x);
            let s1 = vsin1(x + 1.5707964f32);
            let s2 = vsin1(t);
            let s3 = vsin1(t + 1.5707964f32);
            let mut u = self.inc + 1000.0;
            u += self.phase;
            self.phase = u - (u as i32) as f64;
            wet_l = (b[2] * s1 + a[2] * s0) * self.shape_l1 + (b[0] * s1 - a[0] * s0) * self.shape_l;
            wet_r = (b[3] * s3 + a[3] * s2) * self.shape_r1 + (b[1] * s3 - a[1] * s2) * self.shape_r;
        }
        self.last_l = wet_l;
        self.last_r = wet_r;
        let mix_l = self.wet * wet_l + self.dry * dry_l;
        let mix_r = self.wet * wet_r + self.dry * dry_r;
        *left = self.stereo * mix_r + (1.0f32 - self.stereo) * mix_l;
        *right = (1.0f32 - self.stereo) * mix_r + mix_l * self.stereo;
    }
}

/// The `Effect` wrapper (`fsfl::make()` in C++).
pub struct FreqShifterEffect {
    engine: Option<Box<Engine>>,
    current: [i32; NUM_PARAMS],
    fs: f64,
    song_beats: f64,
    ready: bool,
    transport: bool,
}

impl Default for FreqShifterEffect {
    fn default() -> Self {
        Self::new()
    }
}

impl FreqShifterEffect {
    pub fn new() -> Self {
        Self { engine: None, current: [0; NUM_PARAMS], fs: 44100.0, song_beats: 0.0, ready: false, transport: false }
    }
}

pub fn make() -> FreqShifterEffect {
    FreqShifterEffect::new()
}

impl Effect for FreqShifterEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = sample_rate;
        self.ready = false;
    }

    fn reset(&mut self) {}

    fn set_song_position(&mut self, ticks: f64) {
        self.song_beats = ticks / SONG_PPQ;
    }

    fn set_playing(&mut self, on: bool) {
        self.transport = on;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, bpm: f64) {
        let n = n.min(left.len()).min(right.len());
        let mut raw = [0i32; NUM_PARAMS];
        for k in 0..NUM_PARAMS {
            raw[k] = RAW_MIN[k]
                + (params[k].clamp(0.0, 1.0) * (RAW_MAX[k] - RAW_MIN[k]) as f32).round() as i32;
        }
        if !self.ready {
            // a fresh plugin, its rate, then the state's controls in index order
            let mut engine = Box::new(Engine::new());
            engine.set_rate(self.fs);
            for k in 0..NUM_PARAMS {
                engine.set_control(k as i32, control_value(k, raw[k]));
            }
            self.current = raw;
            self.ready = true;
            // FL's mixer runs the plug-in on silence before a render starts — 1536 samples with the
            // transport stopped — so the controls' glides are part-way when the song begins
            {
                let _ftz = ScopedFlushDenormals::new();
                let (mut zl, mut zr) = (0.0f32, 0.0f32);
                for _ in 0..1536 {
                    engine.process_sample(&mut zl, &mut zr, bpm, -1.0, -1.0);
                }
            }
            self.engine = Some(engine);
        } else {
            let engine = self.engine.as_mut().expect("prepared");
            for k in 0..NUM_PARAMS {
                if raw[k] != self.current[k] {
                    engine.set_control(k as i32, control_value(k, raw[k]));
                    self.current[k] = raw[k];
                }
            }
        }
        let engine = self.engine.as_mut().expect("prepared");
        let _ftz = ScopedFlushDenormals::new();
        let step = bpm / 60.0 / self.fs;
        for i in 0..n {
            let p = if self.transport { self.song_beats + i as f64 * step } else { -1.0 };
            let next = if self.transport { p + step } else { -1.0 };
            engine.process_sample(&mut left[i], &mut right[i], bpm, p, next);
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Goldens from tests.cpp `fl_frequency_shifter_matches_fl_engine` (REA_rodada154 section 4).
    fn run_case(raw: [i32; NUM_PARAMS], rate: f64) -> u64 {
        let state = State { raw };
        let mut params: EffectParams = [0.0; 192];
        to_params(&state, &mut params);
        let mut fx = make();
        fx.prepare(rate);
        let amps = [0.3f32, 1.5, 0.05, 3.0, 0.8, 0.0, 2.0, 0.4];
        let (mut l, mut r) = (vec![0.0f32; 24000], vec![0.0f32; 24000]);
        let mut s: u32 = 12345;
        for i in 0..24000 {
            let a = amps[(i / 3000) % 8];
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            l[i] = (((s >> 8) as f64 / 8388608.0 - 1.0) as f32) * a;
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            r[i] = (((s >> 8) as f64 / 8388608.0 - 1.0) as f32) * a;
        }
        for i in (0..24000).step_by(800) {
            fx.process(&mut l[i..], &mut r[i..], 800, &params, 120.0);
        }
        let mut h: u64 = 0xcbf29ce484222325;
        for i in 0..24000 {
            for v in [l[i], r[i]] {
                h = (h ^ v.to_bits() as u64).wrapping_mul(0x100000001b3);
            }
        }
        h
    }

    #[test]
    fn engine_fnv_goldens() {
        assert_eq!(
            run_case([10000, 0, -60480, 0, 10000, 10000, 5000, 10000, 1, 5000], 44100.0),
            0x462af5f13683c90e
        );
        assert_eq!(
            run_case([7000, 2, 40000, 3000, 10000, 10000, 8000, 6000, 0, 2000], 44100.0),
            0xcd597b95bf1bbb1a
        );
        assert_eq!(
            run_case([6000, 1, -30000, 6000, 3000, 7000, 3000, 4000, 0, 5000], 48000.0),
            0x5592232115cb3ac
        );
        assert_eq!(
            run_case([10000, 0, 51542, 2000, 8000, 10000, 5000, 10000, 0, 5000], 48000.0),
            0x63d3051ba14bd00f
        );
    }

    #[test]
    fn tanhf_points() {
        assert_eq!(tanhf(0.0), 0.0);
        assert_eq!(tanhf(20.0), 1.0);
        assert_eq!(tanhf(-20.0), -1.0);
        assert!((tanhf(0.5) - 0.462117165f32).abs() < 1e-7);
        assert!((tanhf(2.0) - 0.964027584f32).abs() < 1e-7);
    }

    #[test]
    fn param_texts_and_parse() {
        assert_eq!(param_text(1, 1.0), "Ring modulator");
        assert_eq!(param_text(1, 0.0), "Frequency shifter HQ");
        assert_eq!(param_text(8, 0.0), "20 kHz");
        assert_eq!(param_text(8, 0.5), "200 Hz");
        assert_eq!(param_text(8, 1.0), "Tempo");
        assert_eq!(param_text(0, 1.0), "100%");
        assert_eq!(param_text(2, 0.5), "0.0 Hz (20 kHz range)");
        assert_eq!(param_text(6, 0.5), "+0%");

        let raw: [i32; NUM_PARAMS] = [6000, 1, -30000, 6000, 3000, 7000, 3000, 4000, 0, 5000];
        let mut bytes = vec![0u8; 4 + 40 + 8];
        bytes[0..4].copy_from_slice(&4i32.to_le_bytes());
        for (k, v) in raw.iter().enumerate() {
            bytes[4 + 4 * k..8 + 4 * k].copy_from_slice(&v.to_le_bytes());
        }
        assert_eq!(parse(&bytes).map(|s| s.raw), Some(raw));
        assert_eq!(parse(&bytes[..20]), None);
        let mut v5 = bytes.clone();
        v5[0] = 5;
        assert_eq!(parse(&v5), None);
        // out-of-range controls clamp to the FL ranges
        let mut over = bytes.clone();
        over[4 + 8..4 + 12].copy_from_slice(&999999i32.to_le_bytes());
        assert_eq!(parse(&over).unwrap().raw[2], RAW_MAX[2]);
    }
}
