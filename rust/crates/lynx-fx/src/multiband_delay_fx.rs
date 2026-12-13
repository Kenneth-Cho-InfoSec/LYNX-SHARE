//! Port of `src/core/MultibandDelayFx.{h,cpp}`.
//!
//! FL Studio's Multiband Delay: 16 bands through a gentle / steep IIR or linear-phase crossover,
//! each band delayed with feedback and a volume / pan stage, summed through a 10 Hz..1 kHz high
//! pass and an optional compressor / saturator / clipper, then mixed with the latency-aligned dry
//! signal. Eight banks hold a delay, a volume and a pan per band; morph interpolates between them.
//!
//! The render runs with the plug-in's SSE mode (flush to zero, denormals as zero, rounding toward
//! zero), reproduced here through MXCSR on x86-64.

use std::any::Any;
use std::sync::Mutex;

use lynx_dsp::effects::{Effect, EffectParams, MAX_EFFECT_PARAMS};
use lynx_dsp::ildsp_math as ildsp;

use crate::sse_mode::CsrMode;

pub const NUM_BANDS: usize = 16;
pub const NUM_BANKS: usize = 8;
pub const NUM_ENGINE_PARAMS: usize = 396; // 8 banks x (16 delays, 16 volumes, 16 pans) + 12 globals
pub const NUM_GLOBALS: usize = 12;

// ------------------------------------------------------------------------------------------------ front end

#[derive(Clone, Copy)]
struct Range {
    min: i32,
    max: i32,
}

/// the twelve global controls (engine parameters 384..395), FL's control ranges
const GLOBAL_RANGE: [Range; NUM_GLOBALS] = [
    Range { min: -6000, max: 6000 },
    Range { min: 0, max: 1 },
    Range { min: 0, max: 6000 },
    Range { min: 0, max: 6000 },
    Range { min: 0, max: 2 },
    Range { min: 0, max: 1 },
    Range { min: 0, max: 7000 },
    Range { min: -128, max: 128 },
    Range { min: 0, max: 1 },
    Range { min: 0, max: 1 },
    Range { min: 1000, max: 100000 },
    Range { min: 0, max: 2 },
];
/// a control's value when a state does not store it (FL's editor defaults)
const GLOBAL_DEFAULT: [i32; NUM_GLOBALS] = [0, 0, 0, 1500, 0, 0, 0, 128, 0, 0, 1000, 0];

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn put_i32(d: &mut Vec<u8>, v: i32) {
    d.extend_from_slice(&v.to_le_bytes());
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub version: i32,
    /// FL's raw control values: bank cells x2^30, globals in their own ranges
    pub raw: [i32; NUM_ENGINE_PARAMS],
    /// editor: selected target and bank
    pub target_sel: i32,
    pub bank: i32,
    pub flag_a: u8,
    pub flag_b: u8,
    pub flag_c: u8,
    /// per band and target (delay, volume, pan): editor mode, 0 = on
    pub mode: [[i32; 3]; NUM_BANDS],
}

impl Default for State {
    fn default() -> Self {
        let mut raw = [0i32; NUM_ENGINE_PARAMS];
        for b in 0..NUM_BANKS {
            for k in 0..NUM_BANDS {
                raw[b * 48 + k] = 0;
                raw[b * 48 + 16 + k] = 1 << 30;
                raw[b * 48 + 32 + k] = 1 << 29;
            }
        }
        for g in 0..NUM_GLOBALS {
            raw[384 + g] = GLOBAL_DEFAULT[g];
        }
        Self { version: 7, raw, target_sel: 0, bank: 7, flag_a: 1, flag_b: 1, flag_c: 1, mode: [[0; 3]; NUM_BANDS] }
    }
}

/// FL's saved state (versions 1..7 are read); `None` = not a Multiband Delay state
pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 {
        return None;
    }
    let mut s = State::default();
    let mut o = 0;
    let ver = i32_at(d, o);
    o += 4;
    if !(1..=7).contains(&ver) {
        return None;
    }
    let mut count = 393;
    if ver != 1 {
        if d.len() < 8 {
            return None;
        }
        count = i32_at(d, o);
        o += 4;
        if count < 1 {
            return None;
        }
    }
    if d.len() < o + 4 * count as usize + 8 {
        return None;
    }
    for i in 0..count {
        if (i as usize) < NUM_ENGINE_PARAMS {
            s.raw[i as usize] = i32_at(d, o);
        }
        o += 4;
    }
    s.version = ver;
    s.target_sel = i32_at(d, o);
    s.bank = i32_at(d, o + 4);
    o += 8;
    if ver >= 4 {
        if d.len() < o + 1 {
            return None;
        }
        s.flag_a = d[o];
        o += 1;
        if ver > 4 && o < d.len() {
            s.flag_b = d[o];
            o += 1;
        }
        if ver > 5 && o < d.len() {
            s.flag_c = d[o];
            o += 1;
        }
        for band in s.mode.iter_mut() {
            for v in band.iter_mut() {
                if o + 4 > d.len() {
                    return Some(s);
                }
                *v = i32_at(d, o);
                o += 4;
            }
        }
    }
    Some(s)
}

pub fn serialize(s: &State) -> Vec<u8> {
    let mut d = Vec::new();
    put_i32(&mut d, 7);
    put_i32(&mut d, NUM_ENGINE_PARAMS as i32);
    for v in s.raw {
        put_i32(&mut d, v);
    }
    put_i32(&mut d, s.target_sel);
    put_i32(&mut d, s.bank);
    d.push(s.flag_a);
    d.push(s.flag_b);
    d.push(s.flag_c);
    for m in s.mode {
        for v in m {
            put_i32(&mut d, v);
        }
    }
    d
}

/// the value FL's front end hands the engine for parameter i after a state load
pub fn engine_value(s: &State, i: i32) -> f32 {
    if !(0..NUM_ENGINE_PARAMS as i32).contains(&i) {
        return 0.0;
    }
    let raw = s.raw[i as usize];
    if i < 384 {
        // after the load FL's editor re-sends the selected bank's cells, clamped to 0..2
        let bank = i / 48;
        let target = (i % 48) / 16;
        let band = i % 16;
        if bank == s.bank && s.mode[band as usize][target as usize] == 0 {
            let mut v = raw as f64 / 536870912.0;
            v = if 0.0 <= v { v.min(2.0) } else { 0.0 };
            let r = (v * 536870912.0).round_ties_even(); // Delphi Round: ties to even
            return (r / 1073741824.0) as f32;
        }
        return (raw as f64 / 1073741824.0) as f32;
    }
    let r = GLOBAL_RANGE[(i - 384) as usize];
    let mut v = (raw - r.min) as f64 * (1.0 / (r.max - r.min) as f64);
    v = v.clamp(0.0, 1.0);
    v as f32
}

pub fn to_params(s: &State, p: &mut EffectParams) {
    for g in 0..NUM_GLOBALS {
        let r = GLOBAL_RANGE[g];
        p[g] = ((s.raw[384 + g] - r.min) as f32 / (r.max - r.min) as f32).clamp(0.0, 1.0);
    }
}

fn raw_of(v: f32, r: Range) -> i32 {
    r.min + (v.clamp(0.0, 1.0) as f64 * (r.max - r.min) as f64).round() as i32
}

pub fn apply_params(p: &EffectParams, s: &mut State) {
    for g in 0..NUM_GLOBALS {
        s.raw[384 + g] = raw_of(p[g], GLOBAL_RANGE[g]);
    }
}

pub fn param_text(param: i32, v: f32) -> String {
    if !(0..NUM_GLOBALS as i32).contains(&param) {
        return String::new();
    }
    let raw = raw_of(v, GLOBAL_RANGE[param as usize]);
    match param {
        0 => format!("{:+.1}%", raw as f64 / 60.0),
        1 | 5 | 8 | 9 => if raw != 0 { "on" } else { "off" }.into(),
        2 => format!("{:.1}%", raw as f64 * 95.0 / 6000.0),
        3 => format!("{:.0} ms", raw as f64 / 6.0),
        4 => if raw == 0 { "gentle" } else if raw == 1 { "steep" } else { "linear phase" }.into(),
        6 => format!("bank {:.2}", 1.0 + raw as f64 * 0.001),
        7 => format!("{}% wet", ((raw + 128) as f64 * 100.0 / 256.0).round() as i32),
        10 => {
            let x = (raw - 1000) as f64 / 99000.0;
            format!("{:.0} Hz", 10.0 * 10.0f64.powf(2.0 * x))
        }
        11 => if raw == 0 { "comp" } else if raw == 1 { "saturate" } else { "clip" }.into(),
        _ => String::new(),
    }
}

// ------------------------------------------------------------------------------------------------ math

/// the plug-in's CRT tanf for |x| <= pi/4
fn tanf_crt(x: f32) -> f32 {
    let xd = x as f64;
    let ax = xd.abs();
    if !xd.is_finite() || ax > 0.7853981633974483 {
        return xd.tan() as f32;
    }
    if ax < 7.450580596923828e-09 {
        return x;
    }
    if ax < 0.0001220703125 {
        return (((xd * xd) * xd) * 0.3333333333333333 + xd) as f32;
    }
    let x2 = xd * xd;
    let num = -0.017203248047148168 * x2 + 0.3852960712639954;
    let den = (0.01844239256901656 * x2 + -0.5139650547885454) * x2 + 1.1558882143468838;
    (xd + (x2 * xd) * (num / den)) as f32
}

const TANH_HI: [u32; 32] = [
    0x3f800000, 0x3f82c000, 0x3f858000, 0x3f888000, 0x3f8b8000, 0x3f8e8000, 0x3f91c000, 0x3f94c000,
    0x3f980000, 0x3f9b8000, 0x3f9ec000, 0x3fa24000, 0x3fa5c000, 0x3fa98000, 0x3fad4000, 0x3fb10000,
    0x3fb50000, 0x3fb8c000, 0x3fbd0000, 0x3fc10000, 0x3fc54000, 0x3fc98000, 0x3fce0000, 0x3fd28000,
    0x3fd74000, 0x3fdbc000, 0x3fe0c000, 0x3fe58000, 0x3feac000, 0x3fefc000, 0x3ff50000, 0x3ffa8000,
];
const TANH_LO: [u32; 32] = [
    0x00000000, 0x39d86988, 0x3aab0d9f, 0x3a407404, 0x3a2e0f1e, 0x3a90e62d, 0x38f4dce0, 0x3ad3bea3,
    0x3adfc146, 0x39d39b9c, 0x3ad4c982, 0x3ac10c0c, 0x3afb5aa6, 0x3a856ad3, 0x3a41f752, 0x3a8fd607,
    0x391e6678, 0x3aeebd1d, 0x398a39f4, 0x3ab13329, 0x3a9ca845, 0x3ae6f619, 0x3a923054, 0x3aa07647,
    0x391f9958, 0x3aeede5f, 0x39cdeec0, 0x3ae41b9d, 0x37c6e7c0, 0x3a92e66f, 0x3a95f454, 0x38ecb6d0,
];

fn tanhf_crt(x: f32) -> f32 {
    let bits = x.to_bits();
    let ax = bits & 0x7fff_ffff;
    if ax < 0x3900_0000 || ax > 0x7f80_0000 {
        return x; // tiny or NaN
    }
    let sgn = 1.0f32 - if ax != bits { 1.0 } else { 0.0 } * 2.0;
    let a = sgn * x;
    let r;
    if a > 10.0 {
        r = 1.0;
    } else if !(1.0 < a) {
        let x2 = a * a;
        let x3 = x2 * a;
        let (num, den);
        if 0.899999976 > a {
            num = ((x2 * 4.89163103e-05 - 0.00146283559) * x2) - 0.281928062;
            den = x2 * 0.342701793 + 0.845784187;
        } else {
            num = ((x2 * 3.82753497e-05 - 0.00123256445) * x2) - 0.240698591;
            den = x2 * 0.292529076 + 0.722097397;
        }
        r = (num * x3) / den + a;
    } else {
        let mut t = a + a;
        let mut y = t * 46.1662407;
        y = if y > 0.0 { y + 0.5 } else { y - 0.5 };
        let n = y as i32;
        let j = (n & 31) as usize;
        let m = n & !31;
        let hi = f32::from_bits(TANH_HI[j]);
        let lo = f32::from_bits(TANH_LO[j]);
        t -= n as f32 * 0.0216598511;
        let tl = (-n) as f32 * 9.98318228e-07;
        let k = m / 32;
        let k2 = k / 2;
        let s1 = f32::from_bits(((k2 + 127) as u32) << 23);
        let s2 = f32::from_bits(((k - k2 + 127) as u32) << 23);
        let rr = tl + t;
        let mut q = rr * 0.166666672 + 0.5;
        q *= rr * rr;
        q += tl;
        q += t;
        q *= lo + hi;
        q += lo;
        q += hi;
        q *= s1;
        q *= s2;
        q += 1.0;
        r = 1.0 - 2.0 / q;
    }
    r * sgn
}

/// the plug-in's double sine (a two-lane polynomial kernel)
fn vsin(x: f64) -> f64 {
    let sgn = x.to_bits() & 0x8000_0000_0000_0000;
    let ax = f64::from_bits(x.to_bits() & 0x7fff_ffff_ffff_ffff);
    let t = ax * 0.3183098861837907 + 6755399441055744.0;
    let n = t - 6755399441055744.0;
    let par = t.to_bits() << 63;
    let mut r = ax - n * 3.141592502593994;
    r -= n * 1.5099578831723193e-07;
    r -= n * 1.078060505991553e-14;
    r -= n * 6.564007085747001e-22;
    let r2 = r * r;
    let rp = f64::from_bits(r.to_bits() ^ par);
    let mut p = -7.373344533110665e-13 * r2 + 1.6048095404959637e-10;
    p = p * r2 + -2.505188027386288e-08;
    p = p * r2 + 2.7557316600552628e-06;
    p = p * r2 + -0.00019841269825056256;
    p = p * r2 + 0.008333333333285542;
    p = p * r2 + -0.16666666666666186;
    let mut q = r2 * p;
    q *= rp;
    f64::from_bits((rp + q).to_bits() ^ sgn)
}

fn sincos_d(x: f64) -> (f64, f64) {
    let ax = x.abs();
    if ax >= 7.450580596923828e-09 {
        (vsin(x), vsin(ax + 1.5707963267948966))
    } else {
        (x, 1.0 - (ax * ax) * 0.5)
    }
}

fn max_f(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

fn min_f(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

const SMOOTH01: f64 = 0.09999999999999998;
const CROSSOVER: [i32; 16] =
    [31, 47, 71, 112, 172, 264, 413, 624, 958, 1502, 2267, 3611, 5458, 8391, 12663, 18994];
/// weighted feedback, seconds
const WEIGHT_TIME: [f32; 8] = [0.0, 0.02, 0.1, 0.5, 2.5, 10.0, 10.0, 0.0];

// ------------------------------------------------------------------------------------------------ DSP blocks

/// four-lane biquad (lanes: band A left/right, band B left/right)
#[derive(Clone)]
struct Biquad4 {
    b0: [f32; 4],
    b1: [f32; 4],
    b2: [f32; 4],
    a1: [f32; 4],
    a2: [f32; 4],
    y1: [f32; 4],
    y2: [f32; 4],
    x1: [f32; 4],
    x2: [f32; 4],
    fs: f64,
}

impl Biquad4 {
    fn new() -> Self {
        Self {
            b0: [0.0; 4],
            b1: [0.0; 4],
            b2: [0.0; 4],
            a1: [0.0; 4],
            a2: [0.0; 4],
            y1: [0.0; 4],
            y2: [0.0; 4],
            x1: [0.0; 4],
            x2: [0.0; 4],
            fs: 44100.0,
        }
    }

    fn tick(&mut self, v: &mut [f32; 4]) {
        for l in 0..4 {
            let x = v[l];
            let y = (((self.x1[l] * self.b1[l] + x * self.b0[l]) + self.b2[l] * self.x2[l]) + self.y1[l] * self.a1[l])
                + self.a2[l] * self.y2[l];
            self.x2[l] = self.x1[l];
            self.x1[l] = x;
            self.y2[l] = self.y1[l];
            self.y1[l] = y;
            v[l] = y;
        }
    }

    fn identity(&mut self, pair: usize) {
        for l in 2 * pair..2 * pair + 2 {
            self.b0[l] = 1.0;
            self.b1[l] = 0.0;
            self.b2[l] = 0.0;
            self.a1[l] = 0.0;
            self.a2[l] = 0.0;
        }
    }

    fn set(&mut self, lane: usize, c0: f32, c1: f32, c2: f32, c3: f32, c4: f32) {
        self.b0[lane] = c0;
        self.b1[lane] = c1;
        self.b2[lane] = c2;
        self.a1[lane] = c3;
        self.a2[lane] = c4;
    }

    /// the plug-in's filter design
    fn design(&mut self, pair: usize, r#type: i32, f: f64, q: f64, gain: f32) {
        let mut nb0 = 1.0;
        let mut nb1 = 0.0;
        let mut nb2 = 0.0;
        let mut na0 = 1.0;
        let mut na1 = 0.0;
        let mut na2 = 0.0;
        if r#type == 10 || r#type == 11 {
            let t = ((f * 3.141592653589793) / self.fs).tan() as f32;
            let td = t as f64;
            nb0 = if r#type == 10 { td } else { 1.0 };
            nb1 = if r#type == 10 { td } else { -1.0 };
            na1 = (t - 1.0) as f64;
            na0 = (t + 1.0) as f64;
            nb2 = 0.0;
            na2 = 0.0;
        } else if r#type != 0 {
            let (s, c) = sincos_d((f * 6.283185307179586) * (1.0 / self.fs));
            let alpha = (0.5 / q) * s;
            let m2c = c * -2.0;
            na0 = alpha + 1.0;
            na1 = m2c;
            na2 = 1.0 - alpha;
            match r#type {
                1 => {
                    nb0 = (1.0 - c) * 0.5;
                    nb1 = 1.0 - c;
                    nb2 = (1.0 - c) * 0.5;
                }
                2 => {
                    nb0 = (c + 1.0) * 0.5;
                    nb1 = -(c + 1.0);
                    nb2 = (c + 1.0) * 0.5;
                }
                6 => {
                    nb0 = s * 0.5;
                    nb1 = 0.0;
                    nb2 = s * -0.5;
                }
                9 => {
                    nb0 = 1.0 - alpha;
                    nb1 = m2c;
                    nb2 = alpha + 1.0;
                }
                _ => {}
            }
        }
        let inv = 1.0 / na0;
        let c0 = (inv * nb0) as f32;
        let c1 = (inv * nb1) as f32;
        let c2 = (inv * nb2) as f32;
        let c3 = -(inv * na1) as f32;
        let c4 = -(inv * na2) as f32;
        for l in 2 * pair..2 * pair + 2 {
            self.set(l, gain * c0, gain * c1, gain * c2, c3, c4);
        }
    }
}

/// FFT convolver of the linear-phase crossover: 1024-tap FIR, blocks of 1024, FFT size 2048
struct Convolver {
    kre: Vec<f64>,
    kim: Vec<f64>,
    wre: Vec<f64>,
    wim: Vec<f64>,
    inb: [Vec<f32>; 2],
    out: [Vec<f32>; 2],
    pos: usize,
}

impl Convolver {
    const N: usize = 2048;
    const H: usize = 1024;

    fn tables() -> &'static (Vec<f64>, Vec<f64>, Vec<usize>) {
        use std::sync::OnceLock;
        static T: OnceLock<(Vec<f64>, Vec<f64>, Vec<usize>)> = OnceLock::new();
        T.get_or_init(|| {
            let n = Self::N;
            let mut c = vec![0.0; n / 2];
            let mut s = vec![0.0; n / 2];
            for k in 0..n / 2 {
                c[k] = (2.0 * 3.141592653589793 * k as f64 / n as f64).cos();
                s[k] = (2.0 * 3.141592653589793 * k as f64 / n as f64).sin();
            }
            let mut rev = vec![0usize; n];
            let mut j = 0usize;
            for i in 0..n {
                rev[i] = j;
                let mut bit = n >> 1;
                while j & bit != 0 {
                    j ^= bit;
                    bit >>= 1;
                }
                j ^= bit;
            }
            (c, s, rev)
        })
    }

    fn new() -> Self {
        Self {
            kre: vec![0.0; Self::N],
            kim: vec![0.0; Self::N],
            wre: vec![0.0; Self::N],
            wim: vec![0.0; Self::N],
            inb: [vec![0.0; Self::H], vec![0.0; Self::H]],
            out: [vec![0.0; Self::N], vec![0.0; Self::N]],
            pos: 0,
        }
    }

    fn clear(&mut self) {
        self.pos = 0;
        for v in self.inb.iter_mut() {
            v.fill(0.0);
        }
        for v in self.out.iter_mut() {
            v.fill(0.0);
        }
    }

    /// in place; inverse: conjugate twiddles, unscaled
    fn fft(re: &mut [f64], im: &mut [f64], inverse: bool) {
        let (c, s, rev) = Self::tables();
        let n = Self::N;
        for i in 0..n {
            let j = rev[i];
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let sg = if inverse { 1.0 } else { -1.0 };
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            let mut i = 0;
            while i < n {
                for k in 0..half {
                    let cc = c[k * step];
                    let ss = sg * s[k * step];
                    let a = i + k;
                    let b = a + half;
                    let xr = re[b] * cc - im[b] * ss;
                    let xi = re[b] * ss + im[b] * cc;
                    re[b] = re[a] - xr;
                    im[b] = im[a] - xi;
                    re[a] += xr;
                    im[a] += xi;
                }
                i += len;
            }
            len <<= 1;
        }
    }

    /// the band's FIR: the brick-wall bin mask as a zero-phase response centred on N/2, the
    /// middle 1024 taps under a sine window
    fn design(&mut self, mask: &[f32]) {
        let n = Self::N;
        let h = Self::H;
        let mut re = vec![0.0f64; n];
        let mut im = vec![0.0f64; n];
        for k in 0..n {
            let kk = if k <= n / 2 { k } else { n - k };
            re[k] = mask[kk] as f64 * if k & 1 != 0 { -1.0 } else { 1.0 }; // delay of N/2
        }
        Self::fft(&mut re, &mut im, true);
        self.kre.fill(0.0);
        self.kim.fill(0.0);
        for i in 0..h {
            let tap = re[h / 2 + i] / n as f64;
            let w = (i as f64 * 3.141592653589793 / (h - 1) as f64).sin();
            self.kre[i] = ((tap as f32) * (w as f32)) as f64;
        }
        Self::fft(&mut self.kre, &mut self.kim, false);
    }

    fn tick(&mut self, l: &mut f32, r: &mut f32) {
        let n = Self::N;
        let h = Self::H;
        self.inb[0][self.pos] = *l;
        self.inb[1][self.pos] = *r;
        *l = self.out[0][self.pos];
        *r = self.out[1][self.pos];
        self.pos += 1;
        if self.pos == h {
            self.pos = 0;
            for i in 0..n {
                self.wre[i] = if i < h { self.inb[0][i] as f64 } else { 0.0 };
                self.wim[i] = if i < h { self.inb[1][i] as f64 } else { 0.0 };
            }
            Self::fft(&mut self.wre, &mut self.wim, false);
            for k in 0..n {
                let a = self.wre[k];
                let b = self.wim[k];
                let c = self.kre[k];
                let d = self.kim[k];
                self.wre[k] = a * c - b * d;
                self.wim[k] = a * d + b * c;
            }
            Self::fft(&mut self.wre, &mut self.wim, true);
            let inv = 1.0 / n as f32;
            for c in 0..2 {
                let o = &mut self.out[c];
                let v: &[f64] = if c == 0 { &self.wre } else { &self.wim };
                o.copy_within(h..2 * h, 0);
                o[h..].fill(0.0);
                for i in 0..n {
                    o[i] = inv * (v[i] as f32) + o[i];
                }
            }
        }
    }
}

/// per-band-pair delay line (four lanes per frame)
#[derive(Clone)]
struct DelayLine {
    fb: [f32; 4],
    coef: f32,
    da: f32,
    db: f32,
    ta: f32,
    tb: f32,
    tap: [i32; 4], // keep-pitch taps: A slot 0, A slot 1, B slot 0, B slot 1
    max_seconds: f64,
    buf: Vec<f32>,
    size: usize,
    w: usize,
    mask: usize,
}

impl DelayLine {
    fn new() -> Self {
        Self {
            fb: [0.0; 4],
            coef: 0.001,
            da: 0.0,
            db: 0.0,
            ta: 0.0,
            tb: 0.0,
            tap: [0; 4],
            max_seconds: 1.0,
            buf: Vec::new(),
            size: 1,
            w: 0,
            mask: 0,
        }
    }
}

/// one band pair (bands 2k and 2k + 1)
struct BandPair {
    f: [Biquad4; 10],
    conv: [Convolver; 2],
    dl: DelayLine,
    mode: i32,         // 0 steep (8 biquads), 1 linear phase, 2 gentle
    second: bool,      // gentle mode runs f[9] after f[8] (the top pair only)
    g_cur: [f32; 4],
    g_tgt: [f32; 4],
    g_coef: [f32; 4],
}

impl BandPair {
    fn new() -> Self {
        Self {
            f: std::array::from_fn(|_| Biquad4::new()),
            conv: [Convolver::new(), Convolver::new()],
            dl: DelayLine::new(),
            mode: 0,
            second: false,
            g_cur: [1.0; 4],
            g_tgt: [1.0; 4],
            g_coef: [0.5; 4],
        }
    }
}

// ------------------------------------------------------------------------------------------------ engine

pub struct Engine {
    p: [f32; NUM_ENGINE_PARAMS + 64], // morph reads one bank past the last one (always weighted by 0)
    band_on: [u8; NUM_BANDS],
    fs: f64,
    bp: [BandPair; 8],
    dirty: bool,
    // output stage
    mix_s: f32,
    hp_s: f32,
    smooth: f32,
    pi_over_fs: f32,
    hp_freq: f32,
    hp_x1_l: f32,
    hp_y1_l: f32,
    hp_x1_r: f32,
    hp_y1_r: f32,
    sat_type: i32,
    env_l: f32,
    env_r: f32,
    att_l: f32,
    rel_l: f32,
    att_r: f32,
    rel_r: f32,
    att_t: f64,
    rel_t: f64,
    // keep pitch
    keep_pitch: bool,
    fading: bool,
    recomputed: bool,
    fade_pos: f32,
    fade_inc: f32,
    fade_step: f32,
    fade_slot: usize,
    // dry path
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    dry_size: usize,
    dry_pos: usize,
    latency: i32,
}

impl Default for Engine {
    fn default() -> Self {
        let mut p = [0.0f32; NUM_ENGINE_PARAMS + 64];
        for b in 0..NUM_BANKS {
            for k in 0..NUM_BANDS {
                p[b * 48 + 32 + k] = 0.5;
                p[b * 48 + 16 + k] = 1.0;
                p[b * 48 + k] = k as f32 * 0.0666666701;
            }
        }
        p[0x187] = 1.0;
        p[0x180] = 0.5;
        p[0x183] = 0.25;
        let mut e = Self {
            p,
            band_on: [1; NUM_BANDS],
            fs: 44100.0,
            bp: std::array::from_fn(|_| BandPair::new()),
            dirty: false,
            mix_s: 0.0,
            hp_s: 0.0,
            smooth: 0.0,
            pi_over_fs: 0.0,
            hp_freq: 100.0,
            hp_x1_l: 0.0,
            hp_y1_l: 0.0,
            hp_x1_r: 0.0,
            hp_y1_r: 0.0,
            sat_type: 0,
            env_l: 0.0,
            env_r: 0.0,
            att_l: 0.00520202,
            rel_l: 0.000521,
            att_r: 0.00520202,
            rel_r: 0.000521,
            att_t: 0.01,
            rel_t: 0.1,
            keep_pitch: false,
            fading: false,
            recomputed: false,
            fade_pos: 1.0,
            fade_inc: 0.0,
            fade_step: 0.0,
            fade_slot: 0,
            dry_l: Vec::new(),
            dry_r: Vec::new(),
            dry_size: 0,
            dry_pos: 0,
            latency: 0,
        };
        e.bp[7].second = true;
        e.att_l = ildsp::ffrom(0x3baaa523);
        e.att_r = e.att_l;
        e.rel_l = ildsp::ffrom(0x3a08d648);
        e.rel_r = e.rel_l;
        e.set_sample_rate(44100.0); // the constructor's own set-up
        e
    }
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    fn ramp(t: f64, rate: f64) -> f32 {
        if !(t > 0.0) {
            return 1.0;
        }
        1.0 - 0.1f64.powf(1.0 / (t * rate)) as f32
    }

    pub fn set_parameter(&mut self, i: i32, v: f32) {
        if !(0..NUM_ENGINE_PARAMS as i32).contains(&i) {
            return;
        }
        self.p[i as usize] = v;
        if i < 0x183 || i == 0x188 || i == 0x189 || i == 0x186 {
            self.dirty = true;
            return;
        }
        match i {
            0x18b => self.sat_type = if v < 0.333000004 { 0 } else if v >= 0.666000009 { 3 } else { 2 },
            0x183 => {
                let c = if v == 0.0 { 1.0 } else { 1.0 - SMOOTH01.powf(1.0 / (v as f64 * self.fs)) };
                for b in self.bp.iter_mut() {
                    b.dl.coef = c as f32;
                }
            }
            0x184 => {
                let m = if v < 0.333332986 { 2 } else if v >= 0.666665971 { 1 } else { 0 };
                for b in self.bp.iter_mut() {
                    b.mode = m;
                }
                self.latency = if m == 1 { 0x600 } else { 0 };
            }
            0x185 => {
                self.keep_pitch = 0.5 < v;
                self.fade_pos = 1.0;
                self.fading = false;
                if self.keep_pitch {
                    self.fade_slot = 1;
                    self.recomputed = false;
                    self.fade_inc = 0.0;
                    for b in self.bp.iter_mut() {
                        let dl = &mut b.dl;
                        dl.da = dl.ta;
                        dl.db = dl.tb;
                        dl.tap[0] = dl.ta as i32;
                        dl.tap[2] = dl.tb as i32;
                        dl.da = dl.ta;
                        dl.db = dl.tb;
                        dl.tap[1] = dl.ta as i32;
                        dl.tap[3] = dl.tb as i32;
                    }
                } else {
                    self.fade_slot = 0;
                }
            }
            _ => {}
        }
    }

    /// runs inside the render, rounding toward zero
    fn recompute(&mut self) {
        self.recomputed = true;
        let fs = self.fs;
        let fs_ms = (fs * 0.001) as f32;
        let x_scale = if 0.5 > self.p[0x181] { 1.0 } else { 0.10000000149011612 };
        let harmonic = 0.5 <= self.p[0x188];
        let weighted = 0.1 <= self.p[0x189];
        let m = self.p[0x186] * 7.0;
        let bank = m as i32;
        let fr = m - bank as f32;
        let g = 1.0 - fr;
        let fb_plain = self.p[0x182] * 0.949999988;
        let p0 = bank as usize * 48;
        let p1 = p0 + 48;
        for k in 0..NUM_BANDS {
            let b = &mut self.bp[k >> 1];
            let ln = (k & 1) * 2;
            if self.band_on[k] != 0 {
                let vol = g * self.p[p0 + 16 + k] + fr * self.p[p1 + 16 + k];
                let mut pan = g * self.p[p0 + 32 + k] + fr * self.p[p1 + 32 + k];
                pan = min_f(max_f(pan, 0.0), 1.0);
                let sl = (1.0 - pan).sqrt();
                let sr = pan.sqrt();
                let v2 = (vol * 0.327543139) * vol;
                let v3 = (vol * vol) * (vol * 1.39229143);
                b.g_tgt[ln] = ((v3 * sl) - (v2 * sl)) + (vol * sl) * 0.349678934;
                b.g_tgt[ln + 1] = ((v3 * sr) - (v2 * sr)) + (vol * sr) * 0.349678934;
            } else {
                b.g_tgt[ln] = 0.0;
                b.g_tgt[ln + 1] = 0.0;
            }
            let dly = fr * self.p[p1 + k] + g * self.p[p0 + k];
            let samples;
            if harmonic {
                let semis = ((self.p[0x180] - 0.5) * 96.0) as i32;
                let e = semis as f32 * -0.0833333358 - (dly - 0.5) * 4.0;
                let mut x = ildsp::powf(2.0, e) * 0.00191112794;
                x = min_f(x, 1.0);
                samples = 1.max((x as f64 * fs) as i32);
            } else {
                let s = self.p[0x180];
                let mut d = dly;
                let sc = ((s + s) - 1.0).abs();
                if !(s >= 0.5) {
                    d = 1.0 - d;
                }
                samples = 1.max(((sc * d) as f64 * fs * x_scale) as i32);
            }
            if ln == 0 {
                b.dl.ta = samples as f32;
            } else {
                b.dl.tb = samples as f32;
            }
            let mut fb = fb_plain;
            if weighted {
                let x5 = fb_plain * 5.0;
                let ix = x5 as i32;
                let fr2 = x5 - ix as f32;
                let mut t = (1.0 - fr2) * WEIGHT_TIME[ix as usize] + fr2 * WEIGHT_TIME[ix as usize + 1];
                t *= fs as f32;
                let den = samples.max(fs_ms as i32);
                t /= den as f32;
                fb = ildsp::powf(0.1, 1.0 / t);
            }
            b.dl.fb[ln] = fb;
            b.dl.fb[ln + 1] = fb;
        }
    }

    fn design_crossover(&mut self) {
        // gentle: one filter per band
        for k in 0..NUM_BANDS {
            let b = &mut self.bp[k >> 1];
            let pair = k & 1;
            b.f[9].identity(pair);
            let r#type = if k == 0 { 10 } else if k == 15 { 11 } else { 6 };
            let freq = if k == 0 { 31 } else if k == 15 { 18994 } else { CROSSOVER[k] };
            b.f[8].design(pair, r#type, freq as f64, 0.5, if k == 0 { 1.0 } else { 0.5 });
        }
        // the top pair's second gentle filter: band 15 also runs through an all pass at 18994 Hz
        {
            let f9 = &mut self.bp[7].f[9];
            f9.identity(0);
            let (s, c) = sincos_d(119342.82172456906 / f9.fs);
            let inv = 1.0 / (s + 1.0);
            let c0 = ((1.0 - s) * inv) as f32;
            let c1 = ((c * -2.0) * inv) as f32;
            let c2 = (inv * (s + 1.0)) as f32;
            f9.set(2, c0 + c0, c1 + c1, c2 + c2, ((c + c) * inv) as f32, ((s - 1.0) * inv) as f32);
            f9.set(3, c0 + c0, c1 + c1, c2 + c2, ((c + c) * inv) as f32, ((s - 1.0) * inv) as f32);
        }
        // linear phase: brick-wall FIRs between the crossover frequencies
        for k in 0..NUM_BANDS {
            let mut mask = vec![0.0f32; 1025];
            let lo = if k == 0 { 0.0 } else { CROSSOVER[k - 1] as f64 };
            let hi = if k < 15 { CROSSOVER[k] as f64 } else { self.fs * 0.5 };
            if k == 15 {
                mask[1024] = 1.0;
            }
            let scale = 2048.0 / self.fs;
            let a = ((scale * lo) as i64).min(1025) as usize;
            let z = ((scale * hi) as i64).min(1025) as usize;
            for v in mask.iter_mut().take(z).skip(a) {
                *v = 1.0;
            }
            self.bp[k >> 1].conv[k & 1].design(&mask);
        }
        // steep
        {
            let gain = 0.5 * 2.8283999;
            let qs = [0.92387972283855013, 0.38268341629224528, 0.92387972283855013, 0.38268341629224528];
            for j in 0..4 {
                let f = &mut self.bp[0].f[j];
                let (s, c) = sincos_d(194.77874452256717 / f.fs);
                let k2 = s * qs[j];
                let inv = 1.0 / (k2 + 1.0);
                let omc = 1.0 - c;
                let (c0, c1, c2);
                if j == 0 {
                    c0 = ((omc * 0.5) * inv) as f32 * gain;
                    c1 = (inv * omc) as f32 * gain;
                    c2 = ((omc * 0.5) * inv) as f32 * gain;
                } else {
                    c0 = ((omc * 0.5) * inv) as f32;
                    c1 = (inv * omc) as f32;
                    c2 = c0;
                }
                let a1 = ((c + c) * inv) as f32;
                let a2 = ((k2 - 1.0) * inv) as f32;
                f.set(0, c0, c1, c2, a1, a2);
                f.set(1, c0, c1, c2, a1, a2);
            }
            for j in 4..7 {
                self.bp[0].f[j].identity(0);
            }
            self.bp[0].f[7].design(0, 0, 0.0, 0.0, 1.0);
            let qa = 0.54119598865509033;
            let qb = 1.3065630197525024;
            for k in 1..NUM_BANDS {
                let b = &mut self.bp[k >> 1];
                let pair = k & 1;
                let lo = CROSSOVER[k - 1] as f64;
                let hi = CROSSOVER[k] as f64;
                b.f[0].design(pair, 2, lo, qa, gain);
                b.f[1].design(pair, 2, lo, qb, 1.0);
                b.f[2].design(pair, 2, lo, qa, 1.0);
                b.f[3].design(pair, 2, lo, qb, 1.0);
                let t = if k == 15 { 9 } else { 1 };
                b.f[4].design(pair, t, hi, qa, 1.0);
                b.f[5].design(pair, t, hi, qb, 1.0);
                b.f[6].design(pair, t, hi, qa, 1.0);
                b.f[7].design(pair, t, hi, qb, 1.0);
            }
        }
    }

    pub fn set_sample_rate(&mut self, rate: f64) {
        self.fs = rate;
        self.pi_over_fs = (1.0 / rate) as f32 * 3.14159274;
        self.hp_freq = self.hp_freq.min((rate as f32) * 0.49000001);
        let gc = (1.0 - SMOOTH01.powf(20.0 / rate)) as f32;
        for b in self.bp.iter_mut() {
            let dl = &mut b.dl;
            let want = (rate * dl.max_seconds + 0.5) as usize;
            let mut size = 1;
            while size < want {
                size *= 2;
            }
            dl.size = size;
            dl.mask = size - 1;
            dl.buf = vec![0.0; size * 4];
            dl.w = 0;
            for j in 0..8 {
                // the gentle filters f[8], f[9] keep the constructor's 44.1 kHz (as in FL)
                b.f[j].fs = rate;
            }
            b.g_coef = [gc; 4];
        }
        for i in 0..NUM_ENGINE_PARAMS {
            let v = self.p[i];
            self.set_parameter(i as i32, v);
        }
        self.att_l = Self::ramp(self.att_t, rate);
        self.att_r = self.att_l;
        self.rel_l = Self::ramp(self.rel_t, rate);
        self.rel_r = self.rel_l;
        self.design_crossover();
        self.fade_step = 1.0 / (rate * 0.10000000000000001) as f32;
        self.dry_size = 0x60a;
        self.smooth = (1.0 - SMOOTH01.powf(200.0 / rate)) as f32;
        self.dry_l = vec![0.0; self.dry_size];
        self.dry_r = vec![0.0; self.dry_size];
        if self.dry_pos >= self.dry_size {
            self.dry_pos = 0;
        }
    }

    pub fn suspend(&mut self) {
        self.hp_x1_l = 0.0;
        self.hp_y1_l = 0.0;
        self.hp_x1_r = 0.0;
        self.hp_y1_r = 0.0;
        for b in self.bp.iter_mut() {
            b.dl.buf.fill(0.0);
            for c in b.conv.iter_mut() {
                c.clear();
            }
        }
    }

    fn process_band(b: &mut BandPair, v: &mut [f32; 4], keep_pitch: bool, fade_pos: f32) {
        if b.mode == 1 {
            let (v0, rest) = v.split_at_mut(1);
            let (v1, rest) = rest.split_at_mut(1);
            let (v2, v3) = rest.split_at_mut(1);
            b.conv[0].tick(&mut v0[0], &mut v1[0]);
            b.conv[1].tick(&mut v2[0], &mut v3[0]);
        } else if b.mode == 0 {
            for j in 0..8 {
                b.f[j].tick(v);
            }
        } else {
            b.f[8].tick(v);
            if b.second {
                b.f[9].tick(v);
            }
        }
        let dl = &mut b.dl;
        let mut r = [0.0f32; 4];
        if keep_pitch {
            let a = fade_pos;
            let bb = 1.0 - fade_pos;
            let at = |dl: &DelayLine, tap: i32, lane: usize| -> f32 {
                dl.buf[(((dl.w as i32 - tap) & dl.mask as i32) as usize) * 4 + lane]
            };
            if a == 1.0 {
                r[0] = at(dl, dl.tap[0], 0);
                r[1] = at(dl, dl.tap[0], 1);
                r[2] = at(dl, dl.tap[2], 2);
                r[3] = at(dl, dl.tap[2], 3);
            } else if bb == 1.0 {
                r[0] = at(dl, dl.tap[1], 0);
                r[1] = at(dl, dl.tap[1], 1);
                r[2] = at(dl, dl.tap[3], 2);
                r[3] = at(dl, dl.tap[3], 3);
            } else {
                r[0] = bb * at(dl, dl.tap[1], 0) + a * at(dl, dl.tap[0], 0);
                r[1] = bb * at(dl, dl.tap[1], 1) + a * at(dl, dl.tap[0], 1);
                r[2] = bb * at(dl, dl.tap[3], 2) + a * at(dl, dl.tap[2], 2);
                r[3] = bb * at(dl, dl.tap[3], 3) + a * at(dl, dl.tap[2], 3);
            }
        } else {
            dl.da = (dl.ta - dl.da) * dl.coef + dl.da;
            dl.db = (dl.tb - dl.db) * dl.coef + dl.db;
            let ia = dl.da as i32;
            let ib = dl.db as i32;
            let fa = dl.da - ia as f32;
            let fb = dl.db - ib as f32;
            let ja = (dl.w as i32 - ia) & dl.mask as i32;
            let jb = (dl.w as i32 - ib) & dl.mask as i32;
            let ka = (ja - 1) & dl.mask as i32;
            let kb = (jb - 1) & dl.mask as i32;
            let ba0 = ja as usize * 4;
            let ba1 = ka as usize * 4;
            let bb0 = jb as usize * 4;
            let bb1 = kb as usize * 4;
            let ga = 1.0 - fa;
            let gb = 1.0 - fb;
            r[0] = ga * dl.buf[ba0] + fa * dl.buf[ba1];
            r[1] = fa * dl.buf[ba1 + 1] + ga * dl.buf[ba0 + 1];
            r[2] = fb * dl.buf[bb1 + 2] + gb * dl.buf[bb0 + 2];
            r[3] = fb * dl.buf[bb1 + 3] + gb * dl.buf[bb0 + 3];
        }
        let w = dl.w;
        for l in 0..4 {
            dl.buf[w * 4 + l] = min_f(max_f(r[l] * dl.fb[l], -1.0), 1.0) + v[l];
        }
        dl.w = (dl.w + 1) & dl.mask;
        for l in 0..4 {
            v[l] = r[l] * b.g_cur[l];
            b.g_cur[l] = (b.g_tgt[l] - b.g_cur[l]) * b.g_coef[l] + b.g_cur[l];
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        let _mode = CsrMode::new(0xE040);
        if self.dirty {
            self.recompute();
            self.dirty = false;
        }
        if self.keep_pitch && !self.fading && self.recomputed {
            self.fading = true;
            self.recomputed = false;
            for b in self.bp.iter_mut() {
                let dl = &mut b.dl;
                dl.da = dl.ta;
                dl.db = dl.tb;
                dl.tap[self.fade_slot] = dl.ta as i32;
                dl.tap[2 + self.fade_slot] = dl.tb as i32;
            }
            if self.fade_slot == 0 {
                self.fade_inc = self.fade_step;
                self.fade_slot = 1;
            } else {
                self.fade_slot = 0;
                self.fade_inc = -self.fade_step;
            }
        }
        for i in 0..n {
            let in_l = left[i];
            let in_r = right[i];
            let mut s = [0.0f32; 4];
            for b in self.bp.iter_mut() {
                let mut v = [in_l, in_r, in_l, in_r];
                Self::process_band(b, &mut v, self.keep_pitch, self.fade_pos);
                for l in 0..4 {
                    s[l] += v[l];
                }
            }
            if self.fading {
                let x = self.fade_inc + self.fade_pos;
                self.fade_pos = x;
                if !(x >= 0.0) {
                    self.fade_pos = 0.0;
                    self.fading = false;
                } else if x > 1.0 {
                    self.fade_pos = 1.0;
                    self.fading = false;
                }
            }
            self.hp_s = (self.p[0x18a] - self.hp_s) * self.smooth + self.hp_s;
            let wl = s[0] + s[2];
            let wr = s[1] + s[3];
            let fq = ildsp::powf(10.0, self.hp_s * 2.0) * 10.0;
            self.hp_freq = (fq as f64).min(self.fs * 0.49000001) as f32;
            let t = tanf_crt(fq * self.pi_over_fs);
            let a0 = 1.0 / (t + 1.0);
            let a1 = -a0;
            let c1 = -((t - 1.0) * a0);
            let mut yl = ((a0 * wl) + a1 * self.hp_x1_l) + c1 * self.hp_y1_l;
            let mut yr = ((a0 * wr) + a1 * self.hp_x1_r) + c1 * self.hp_y1_r;
            self.hp_x1_l = wl;
            self.hp_x1_r = wr;
            self.hp_y1_l = yl;
            self.hp_y1_r = yr;
            if self.sat_type == 0 {
                let mut ax = yl.abs();
                self.env_l = (ax - self.env_l) * if ax < self.env_l { self.rel_l } else { self.att_l } + self.env_l;
                if self.env_l > 1.0 {
                    yl /= self.env_l;
                }
                ax = yr.abs();
                self.env_r = (ax - self.env_r) * if ax < self.env_r { self.rel_r } else { self.att_r } + self.env_r;
                if self.env_r > 1.0 {
                    yr /= self.env_r;
                }
            } else if self.sat_type == 2 {
                yl = tanhf_crt(yl);
                yr = tanhf_crt(yr);
            } else if self.sat_type == 3 {
                yl = if yl >= -1.0 { min_f(yl, 1.0) } else { -1.0 };
                yr = if yr >= -1.0 { min_f(yr, 1.0) } else { -1.0 };
            }
            self.dry_l[self.dry_pos] = in_l;
            self.dry_r[self.dry_pos] = in_r;
            let mut j = self.dry_pos as i32 - self.latency;
            while j < 0 {
                j += self.dry_size as i32;
            }
            let dl = self.dry_l[j as usize];
            let dr = self.dry_r[j as usize];
            self.dry_pos = if self.dry_pos + 1 >= self.dry_size { 0 } else { self.dry_pos + 1 };
            self.mix_s = (self.p[0x187] - self.mix_s) * self.smooth + self.mix_s;
            let dm = 1.0 - self.mix_s;
            left[i] = self.mix_s * yl + dm * dl;
            right[i] = yr * self.mix_s + dm * dr;
        }
    }

    /// every parameter of a state, in order (as FL's state load)
    pub fn load(&mut self, s: &State) {
        for i in 0..NUM_ENGINE_PARAMS {
            self.set_parameter(i as i32, engine_value(s, i as i32));
        }
    }

    pub fn latency_samples(&self) -> i32 {
        self.latency
    }
}

// ------------------------------------------------------------------------------------------------ LYNX effect

struct StateHandoff {
    slot: Mutex<Option<State>>,
}

impl StateHandoff {
    fn new() -> Self {
        Self { slot: Mutex::new(None) }
    }
    fn offer(&self, value: &State) -> bool {
        let mut slot = self.slot.lock().unwrap();
        if slot.is_some() {
            return false;
        }
        *slot = Some(value.clone());
        true
    }
    fn take(&self) -> Option<State> {
        self.slot.lock().unwrap().take()
    }
}

pub struct MultibandDelayEffect {
    state: State,
    incoming: StateHandoff,
    have_params: bool,
    last_params: EffectParams,
    engine: Engine,
}

impl MultibandDelayEffect {
    /// `initial` (may be null): the slot's parameters, applied over the state as process() does on
    /// its first block, so the mode (the linear-phase latency) is known before it
    pub fn new(fl_state: &[u8], initial: Option<&EffectParams>) -> Self {
        let mut state = parse(fl_state).unwrap_or_default();
        if let Some(p) = initial {
            apply_params(p, &mut state);
        }
        let mut engine = Engine::new();
        engine.load(&state);
        Self { state, incoming: StateHandoff::new(), have_params: false, last_params: [0.0; MAX_EFFECT_PARAMS], engine }
    }
}

impl Effect for MultibandDelayEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.engine.load(&self.state);
        self.engine.set_sample_rate(sample_rate);
        self.engine.suspend();
    }
    fn reset(&mut self) {
        self.engine.suspend();
    }
    // the editor changed band cells or the selected bank: the running engine takes the new cell values
    fn accept_state(&mut self, bytes: &[u8]) -> bool {
        match parse(bytes) {
            Some(s) => self.incoming.offer(&s),
            None => false,
        }
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        if let Some(next) = self.incoming.take() {
            for i in 0..384 {
                let v = engine_value(&next, i as i32);
                if v != engine_value(&self.state, i as i32) {
                    self.engine.set_parameter(i as i32, v);
                }
            }
            for i in 0..384 {
                self.state.raw[i] = next.raw[i];
            }
            self.state.target_sel = next.target_sel;
            self.state.bank = next.bank;
            self.state.mode = next.mode;
        }
        if !self.have_params || *p != self.last_params {
            self.last_params = *p;
            self.have_params = true;
            let mut s = self.state.clone();
            apply_params(p, &mut s);
            for g in 0..NUM_GLOBALS {
                if s.raw[384 + g] != self.state.raw[384 + g] {
                    self.state.raw[384 + g] = s.raw[384 + g];
                    let v = engine_value(&self.state, (384 + g) as i32);
                    self.engine.set_parameter((384 + g) as i32, v);
                }
            }
        }
        self.engine.process(left, right, n);
    }
    fn latency_samples(&self) -> i32 {
        self.engine.latency_samples()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make(fl_state: &[u8], params: Option<&EffectParams>) -> Box<dyn Effect> {
    Box::new(MultibandDelayEffect::new(fl_state, params))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Golden vectors from the C++ oracle (`src/core/MultibandDelayFx.cpp` linked into a harness).

    pub const ENGINE_VALUE: [u32; 6] = [0x00000000, 0x3f800000, 0x3f000000, 0x00000000, 0x3f000000, 0x00000000, ];
    pub const PARAMS: [u32; 12] = [0x3f000000, 0x00000000, 0x00000000, 0x3e800000, 0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, ];
    pub const MBD_A0_L: [u32; 64] = [0xbf613110, 0x3f0b4804, 0x3ddc889e, 0xbea3acae, 0xbf3cfcd0, 0x3f2049e4, 0x3e538996, 0xbe5140b0, 0xbf1b5c9c, 0x3f33545e, 0x3e98352a, 0xbdc87502, 0xbef8513e, 0x3f448a0b, 0x3ec2b69a, 0x399ead2e, 0xbebe7765, 0xbf3ca6a6, 0x3ee90f62, 0x3db82c1d, 0xbe88b2a8, 0xbf1e68d5, 0x3f061efc, 0x3e311403, 0xbe2e6dcb, 0xbf022da8, 0x3f15fd4f, 0x3e7f58eb, 0xbda636e5, 0xbecfe89c, 0x3f245a43, 0x3ea38145, 0x3aa24853, 0xbe9f4b8e, 0xbf1e30a4, 0x3ec2a91c, 0x3d991e99, 0xbe635f04, 0xbf04fb92, 0x3ee031d3, 0x3e14389d, 0xbe1095b7, 0xbeda4f9e, 0x3efa88fb, 0x3e56a8a5, 0xbd8866ac, 0xbeae0ad9, 0x3f093ee9, 0x3e89afa6, 0x3b2b323b, 0xbe851299, 0xbf04d0d9, 0x3ea23e06, 0x3d7d0a2a, 0xbe3c085b, 0xbedfb8ba, 0x3ebb1d80, 0x3df80f5e, 0xbdeddf53, 0xbeb73c9e, 0x3ed0dc6e, 0x3e34eea9, 0xbd5cac4d, 0xbe91aaa6, ];
    pub const MBD_A0_R: [u32; 64] = [0xbf34f523, 0x3e8f428f, 0xbe8dc699, 0x3f2f60a4, 0x3e0ada62, 0xbece143b, 0x3f07f6d8, 0x37848be7, 0xbf052341, 0x3ec594b3, 0xbe025254, 0xbf21516d, 0x3e7f35fd, 0xbe7cd617, 0x3f1c5cef, 0x3df7a2f2, 0xbeb7863e, 0x3ef244f6, 0x393d9bae, 0xbeed3be2, 0x3eafe4a2, 0xbde801d3, 0xbf0fc99e, 0x3e62f0d2, 0xbe6178ca, 0x3f0b6b5f, 0x3ddcfa87, 0xbea34458, 0x3ed7ba26, 0x39d77eec, 0xbed337f6, 0x3e9c6002, 0xbdce2f26, 0xbf002750, 0x3e4973c0, 0xbe4923d8, 0x3ef8a9df, 0x3dc54783, 0xbe910c35, 0x3ebff3a3, 0x3a3e9985, 0xbebbec5d, 0x3e8ad0b6, 0xbdb6eff9, 0xbee468c6, 0x3e326fed, 0xbe337db0, 0x3eddc9cc, 0x3db03d1c, 0xbe80a888, 0x3eaaa707, 0x3a913bb1, 0xbea70e2a, 0x3e7603a7, 0xbda1fe03, 0xbecb84a0, 0x3e1da4a2, 0xbe203b9a, 0x3ec5daa7, 0x3d9d900f, 0xbe63d051, 0x3e9790b4, 0x3aca300c, 0xbe945b25, ];
    pub const MBD_A1_L: [u32; 64] = [0x3ee4d0f4, 0x3e68b334, 0x3b8da4fd, 0xbe5e03f4, 0xbedf6110, 0x3e86d912, 0x3d4f66f5, 0xbe1a5a56, 0xbebca97a, 0x3e9be211, 0x3dcf7fbc, 0xbdc1b1b6, 0xbe99fd99, 0x3eadb616, 0x3e190345, 0xbd2ef8a1, 0xbe73c75b, 0x3ebe4f17, 0x3e457f74, 0x3bcdb683, 0xbe38dcb4, 0xbebc39a1, 0x3e5f5a4e, 0x3d282a75, 0xbdfaeab2, 0xbe9f9932, 0x3e818ef9, 0x3dad7d61, 0xbd9b8d91, 0xbe819def, 0x3e900a3d, 0x3e01efa5, 0xbd06c673, 0xbe4bed69, 0x3e9dd1b9, 0x3e2884ed, 0x3c09be97, 0xbe198ffb, 0xbe9f0079, 0x3e381bb4, 0x3d065907, 0xbdc93875, 0xbe8789f8, 0x3e56b4ae, 0x3d90f81a, 0xbd750fb0, 0xbe5aa240, 0x3e6df029, 0x3dddcbd6, 0xbcc6965e, 0xbe2a8729, 0x3e82619d, 0x3e10b9ba, 0x3c2e98fe, 0xbdfe591f, 0xbe86bbcc, 0x3e16d482, 0x3cd23b2c, 0xbd9e5dfc, 0xbe674fb9, 0x3e313573, 0x3d7217c0, 0xbd3bb23e, 0xbe38d859, ];
    pub const MBD_A1_R: [u32; 64] = [0x3e598903, 0xbd8f1bf0, 0xbeb54ee4, 0x3e0ad758, 0xbe0f1ab2, 0x3eb08a76, 0x3d8cfdc5, 0xbe493e59, 0x3e867455, 0x3b046e9a, 0xbe83981f, 0x3e3fdd8f, 0xbd7c258a, 0xbea17d4c, 0x3df3a712, 0xbdffbec3, 0x3e9d9028, 0x3d7c95e8, 0xbe314c76, 0x3e6e37f6, 0x3b2614bc, 0xbe692065, 0x3e28b617, 0xbd5d626b, 0xbe8fcd9c, 0x3dd4d426, 0xbde4a92c, 0x3e8caaa2, 0x3d6285ad, 0xbe1bb43f, 0x3e52aef5, 0x3b49935f, 0xbe4e2841, 0x3e13cf47, 0xbd41963c, 0xbe8004c0, 0x3db8e163, 0xbdcc9612, 0x3e7b3fc2, 0x3d4b6cf5, 0xbe0836a7, 0x3e39f790, 0x3b6e8641, 0xbe35f36a, 0x3e00ecd2, 0xbd2871e7, 0xbe63dc18, 0x3d9f82ed, 0xbdb73140, 0x3e60785f, 0x3d36f81f, 0xbded366f, 0x3e23c4e1, 0x3b8a4c90, 0xbe203673, 0x3ddfb177, 0xbd11ae8f, 0xbe4ab50e, 0x3d8874ba, 0xbda42fb8, 0x3e48a2fd, 0x3d24dccf, 0xbdcd5ee0, 0x3e0fd237, ];
    pub const MBD_B0_L: [u32; 64] = [0xbf6208dd, 0x3f0c4d0f, 0x3ddef3d1, 0xbea5f402, 0xbf40b40f, 0x3f23b3af, 0x3e599f9a, 0xbe565ec3, 0xbf20d982, 0x3f398ae4, 0x3e9fdfa7, 0xbdcb72f5, 0xbf02432d, 0x3f4e25f4, 0x3ed11ee9, 0x3bea25d2, 0xbec985ae, 0xbf4c0fd9, 0x3ef69ca5, 0x3dba80a3, 0xbe8d961a, 0xbf2f9d34, 0x3f103c5e, 0x3e40383b, 0xbe2fed55, 0xbf117043, 0x3f22ba50, 0x3e92a56d, 0xbd90d753, 0xbee79837, 0x3f35036c, 0x3ec3a9c6, 0x3d005941, 0xbeadf180, 0xbf3b74e6, 0x3ed17a8b, 0x3d81f298, 0xbe64385b, 0xbf2343c2, 0x3ef812bc, 0x3e24451c, 0xbe02e1b5, 0xbf03f085, 0x3f0be4d9, 0x3e87f565, 0xbd05d72a, 0xbeca0c5e, 0x3f1d5f65, 0x3ebba9c1, 0x3d8fbefe, 0xbe8de17b, 0xbf2de6cf, 0x3eaa275e, 0x3cba1704, 0xbe2ed9c1, 0xbf1a64b4, 0x3ece1d6a, 0x3e00b7a3, 0xbda9de3a, 0xbeef4b89, 0x3eeb7d54, 0x3e7aa569, 0x3c3ccb28, 0xbeaa7eb4, ];
    pub const MBD_B0_R: [u32; 64] = [0xbf35a28d, 0x3e904af3, 0xbe8f6bba, 0x3f320f3a, 0x3e0db16f, 0xbed2572c, 0x3f0b70a1, 0x39980493, 0xbf0941a5, 0x3ecb8c34, 0xbe0669c2, 0xbf28d83b, 0x3e83eea3, 0xbe8646b8, 0x3f2608c9, 0x3e04c1aa, 0xbebfb2e2, 0x3f008b33, 0x3b49c170, 0xbefc7517, 0x3eb9083d, 0xbdf69942, 0xbf1cc882, 0x3e6a549d, 0xbe7e6ab2, 0x3f1b3622, 0x3dfcff49, 0xbeab71d5, 0x3eec94e7, 0x3bcdd2d4, 0xbee5a0bf, 0x3ea5894f, 0xbde17f60, 0xbf11b37e, 0x3e4a2640, 0xbe761fa4, 0x3f116d01, 0x3df36ae5, 0xbe9572e8, 0x3ed9c5f0, 0x3c2ac60b, 0xbece6b27, 0x3e922fbd, 0xbdcfeefa, 0xbf077375, 0x3e27aa8f, 0xbe73bf56, 0x3f08305d, 0x3debcf85, 0xbe7c409e, 0x3ec95ead, 0x3c80722f, 0xbeb6bc71, 0x3e7f5356, 0xbdc1f472, 0xbefc121a, 0x3e038200, 0xbe779b29, 0x3efe2bf3, 0x3de3ebdb, 0xbe4bd37f, 0x3ebbc8c1, 0x3cb9be01, 0xbe9e6717, ];
    pub const MBD_B1_L: [u32; 64] = [0x3f087393, 0x3eb7a235, 0x3dfa6978, 0xbe4e77aa, 0xbf20b0ef, 0x3e832e2a, 0xbcff43cc, 0xbe02950d, 0xbf14c02d, 0x3ea1e251, 0x3da251e6, 0xbd372494, 0xbed9830b, 0x3ec0e17c, 0x3e6265c1, 0x3d6b76ac, 0xbe887aab, 0x3eee7daa, 0x3eb7d652, 0x3e3fc9c2, 0xbddef45c, 0xbf10e6fc, 0x3e42f4b5, 0xbdbe7d21, 0xbdc5f0b1, 0xbf129c45, 0x3e63e0a7, 0x3c80c784, 0xbcb9e18c, 0xbec9a774, 0x3e960064, 0x3e423e07, 0x3dca699d, 0xbe4abeba, 0x3ed43429, 0x3ebd1c5c, 0x3e8886fb, 0x3bdad900, 0xbef63854, 0x3e19fd50, 0xbe186313, 0xbd941847, 0xbf131ca9, 0x3df7fcc4, 0xbd8e453b, 0xbce3f704, 0xbec5dbc8, 0x3e49c54c, 0x3e0df63c, 0x3df9a33d, 0xbe0e24c3, 0x3ebe4d05, 0x3ec580c0, 0x3eb7a20c, 0x3e1834af, 0xbeb79ef1, 0x3e214d33, 0xbe309285, 0xbd01ac24, 0xbf112d8a, 0x3cd90ae0, 0xbe2bb042, 0xbd7b2a5d, 0xbed2a47c, ];
    pub const MBD_B1_R: [u32; 64] = [0x3e5d5892, 0xbdb6b4d0, 0xbeeace63, 0x3dbc548b, 0xbe80ecf5, 0x3eeb6474, 0x3dd8c3bd, 0xbe1aed63, 0x3eb1250e, 0x3d036e1e, 0xbe851c03, 0x3e3fef8b, 0xbdac391e, 0xbedad0bd, 0x3d60f0c4, 0xbe89360d, 0x3ed73eb8, 0x3dc6ab6c, 0xbdd6d7d6, 0x3ea92e68, 0x3d358497, 0xbe5507aa, 0x3e28af5f, 0xbd9f6483, 0xbecb8070, 0x3c95c660, 0xbe9468ed, 0x3ec1171f, 0x3da99af2, 0xbd7f0fd4, 0x3ea31de3, 0x3d71c4b8, 0xbe1ce82f, 0x3e190932, 0xbd8c3b54, 0xbebbe783, 0xbc851328, 0xbea1dcc1, 0x3ea8a920, 0x3d7c02b7, 0xbcd64698, 0x3e9da4c0, 0x3d991223, 0xbdc4ed46, 0x3e11b8d1, 0xbd5db877, 0xbeaacd10, 0xbd3ce9e8, 0xbeb05051, 0x3e8e5b44, 0x3d0478c8, 0x3a7d1500, 0x3e972015, 0x3db5ceb8, 0xbd1f08e0, 0x3e120514, 0xbd0a915b, 0xbe9716b9, 0xbd8c0bf0, 0xbebdf01a, 0x3e66e496, 0xbb77af60, 0x3c931c30, 0x3e8e205d, ];
    pub const MBD_LP_L: [u32; 64] = [0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, ];
    pub const MBD_LP_R: [u32; 64] = [0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, ];

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }
    fn ramp(n: usize, off: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        for i in 0..n {
            let t = off + i;
            l[i] = (((t * 13 % 17) as i32) - 8) as f32 / 9.0;
            r[i] = (((t * 7 % 11) as i32) - 5) as f32 / 7.0;
        }
        (l, r)
    }

    #[test]
    fn state_round_trip_matches_the_cpp() {
        let s = State::default();
        let bytes = serialize(&s);
        assert_eq!(bytes.len(), 1795);
        let back = parse(&bytes).unwrap();
        assert_eq!(back.bank, 7);
        assert_eq!(back.version, 7);
        assert_eq!(back.raw[0], 0);
        assert_eq!(back.raw[16], 1 << 30);
        assert_eq!(back.raw[384], 0);
        let idx = [0, 16, 32, 48, 384, 395];
        let ev: Vec<f32> = idx.iter().map(|&i| engine_value(&back, i)).collect();
        assert_eq!(bits(&ev), ENGINE_VALUE);
        assert!(parse(&[9, 0, 0, 0, 0, 0, 0, 0]).is_none());
    }

    #[test]
    fn params_and_texts_match_the_cpp() {
        let back = parse(&serialize(&State::default())).unwrap();
        let mut p: EffectParams = [0.0; MAX_EFFECT_PARAMS];
        to_params(&back, &mut p);
        assert_eq!(bits(&p[..12]), PARAMS);
        let mut s2 = back.clone();
        apply_params(&p, &mut s2);
        assert_eq!([s2.raw[384], s2.raw[392], s2.raw[395]], [0, 0, 0]);
        assert_eq!(param_text(0, 0.5), "+0.0%");
        assert_eq!(param_text(2, 0.5), "47.5%");
        assert_eq!(param_text(4, 0.4), "steep");
        assert_eq!(param_text(7, 0.5), "50% wet");
        assert_eq!(param_text(10, 0.5), "100 Hz");
        assert_eq!(param_text(11, 0.9), "clip");
    }

    #[test]
    fn default_engine_matches_the_cpp() {
        let mut e = Engine::new();
        e.set_sample_rate(44100.0);
        e.load(&State::default());
        for blk in 0..2 {
            let (mut l, mut r) = ramp(64, blk * 64);
            e.process(&mut l, &mut r, 64);
            let (gl, gr) = if blk == 0 { (&MBD_A0_L[..], &MBD_A0_R[..]) } else { (&MBD_A1_L[..], &MBD_A1_R[..]) };
            assert_eq!(bits(&l), gl.to_vec(), "block {blk} L");
            assert_eq!(bits(&r), gr.to_vec(), "block {blk} R");
        }
        assert_eq!(e.latency_samples(), 0);
    }

    #[test]
    fn changed_parameters_match_the_cpp() {
        let mut e = Engine::new();
        e.set_sample_rate(48000.0);
        e.load(&State::default());
        let ids = [0x180, 0x182, 0x183, 0x185, 0x186, 0x187, 0x188, 0x189, 0x18a, 0x18b];
        let vals = [0.8f32, 0.6, 0.5, 0.0, 0.4, 0.7, 1.0, 1.0, 0.5, 0.7];
        for k in 0..10 {
            e.set_parameter(ids[k], vals[k]);
        }
        for blk in 0..2 {
            let (mut l, mut r) = ramp(64, blk * 64);
            e.process(&mut l, &mut r, 64);
            let (gl, gr) = if blk == 0 { (&MBD_B0_L[..], &MBD_B0_R[..]) } else { (&MBD_B1_L[..], &MBD_B1_R[..]) };
            assert_eq!(bits(&l), gl.to_vec(), "block {blk} L");
            assert_eq!(bits(&r), gr.to_vec(), "block {blk} R");
        }
    }

    #[test]
    fn linear_phase_matches_the_cpp() {
        let mut e = Engine::new();
        e.set_sample_rate(44100.0);
        e.load(&State::default());
        e.set_parameter(0x184, 0.7);
        assert_eq!(e.latency_samples(), 1536);
        let (mut l, mut r) = ramp(64, 0);
        e.process(&mut l, &mut r, 64);
        assert_eq!(bits(&l), MBD_LP_L);
        assert_eq!(bits(&r), MBD_LP_R);
    }
}
