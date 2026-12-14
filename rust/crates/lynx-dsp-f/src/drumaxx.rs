//! Port of `src/core/Drumaxx.{h,cpp}`.
//!
//! Drumaxx keeps FL's raw plugin state ("SSLF" stream, engine versions DMS3…DMS5): a 256-byte kit name,
//! 720 floats (16 pads × 44, then the master), 16 patterns of 0x402 bytes, a 0x800-byte block of pad
//! names and the cut groups. This module reads and writes that state (the kit / pad names and every
//! parameter) and carries the pad engine: the 16 physical drum models at 38 kHz, the SOF resonator, the
//! master EQ and limiter, `render_reference`, and the `Instrument` wrapper.

use crate::drum_param_ranges as drumranges;
use lynx_dsp_b::host_slide::{HostSlide, LiveChannelPitch};
use lynx_instruments::instrument::{Instrument, NoteIdentity};

const PAD_COUNT: usize = 16;
const PAD_PARAMS: usize = 44;
/// 16 pads + master (level, swing, EQ on, bands, limiter).
pub const PARAM_COUNT: usize = 720;

fn u32_at(d: &[u8]) -> u32 {
    let mut b = [0u8; 4];
    b.copy_from_slice(&d[..4]);
    u32::from_le_bytes(b)
}

fn f32_at(d: &[u8], o: usize) -> f32 {
    let mut b = [0u8; 4];
    b.copy_from_slice(&d[o..o + 4]);
    f32::from_le_bytes(b)
}

fn name_at(d: &[u8], o: usize, max: usize) -> String {
    let end = d[o..o + max].iter().position(|&c| c == 0).unwrap_or(max);
    String::from_utf8_lossy(&d[o..o + end]).into_owned()
}

/// The parsed kit: its parameters, the pads' cut groups and the kit name.
#[derive(Clone, Debug)]
pub struct Kit {
    pub p: [f32; PARAM_COUNT],
    pub groups: [u8; PAD_COUNT],
    pub name: String,
}

impl Default for Kit {
    fn default() -> Self {
        Self { p: [0.0; PARAM_COUNT], groups: [0; PAD_COUNT], name: String::new() }
    }
}

/// "SSLF" + u32 size + the engine stream: tag DMS3…DMS5 (or DMD3…DMD5), 256-byte kit name, 720 floats,
/// 16 patterns of 0x402 bytes, 0x800 bytes, 16 cut groups, 16 varint output buses.
fn parse_state(s: &[u8], kit: &mut Kit) -> bool {
    if s.len() < 12 || &s[..4] != b"SSLF" {
        return false;
    }
    let size = u32_at(&s[4..]) as usize;
    if size == 0 || 8 + size > s.len() {
        return false;
    }
    let d = &s[8..8 + size];
    let tag = u32_at(d);
    let v3to5 = tag.wrapping_add(0xbbb2accd) < 3 || tag.wrapping_add(0xbbb2bbcd) < 3;
    if !v3to5 {
        return false; // (DMS1/DMS2 use older loaders: no installation state)
    }
    let mut o = 4usize;
    let mut left = size as i64 - 4;
    if 0x100 < left {
        kit.name = name_at(d, 4, 256);
        o = 0x104;
        left -= 0x100;
    }
    for i in 0..PARAM_COUNT {
        if left < 3 {
            return false;
        }
        kit.p[i] = f32_at(d, o);
        o += 4;
        left -= 4;
    }
    // patterns (not modelled: kept in the raw state), the 0x800-byte block, cut groups
    for _ in 0..PAD_COUNT {
        if left < 2 || left - 2 < 0x40 {
            return true;
        }
        o += 0x402;
        left -= 0x402;
    }
    if 0x7ff < left {
        o += 0x800;
        left -= 0x800;
    }
    let mut k = 0;
    while k < PAD_COUNT && 0 < left {
        kit.groups[k] = d[o];
        k += 1;
        o += 1;
        left -= 1;
    }
    if tag == 0x444d5333 || tag == 0x444d4433 {
        // version 3: EG retrig rescaled (×1/3)
        for k in 0..PAD_COUNT {
            let v = &mut kit.p[k * PAD_PARAMS + 6];
            let mut f = *v * 0.333333343;
            if f <= 0.0 {
                f = 0.0;
            }
            if 1.0 <= f {
                f = 1.0;
            }
            *v = f;
        }
    }
    true
}

/// True when the engine can read this Drumaxx state.
pub fn state_usable(state: &[u8]) -> bool {
    let mut k = Kit::default();
    parse_state(state, &mut k)
}

/// The kit name stored in the state (empty if none).
pub fn kit_name(state: &[u8]) -> String {
    let mut k = Kit::default();
    if parse_state(state, &mut k) { k.name.clone() } else { String::new() }
}

/// A pad's name (the kit's 16 names; empty when the state has none).
pub fn pad_name(state: &[u8], pad: usize) -> String {
    let mut k = Kit::default();
    if pad >= PAD_COUNT || !parse_state(state, &mut k) {
        return String::new();
    }
    // the 0x800-byte block after the patterns: 16 pad names of 128 bytes
    let at = 8 + 0x104 + 4 * PARAM_COUNT + PAD_COUNT * 0x402 + 128 * pad;
    let size = u32_at(&state[4..]) as i64;
    if size - 4 <= 0x100 || at + 128 > state.len() || at + 128 > 8 + size as usize {
        return String::new();
    }
    let name = name_at(state, at, 128);
    if name.bytes().any(|c| c < 0x20) {
        return String::new();
    }
    name
}

/// The byte offset of parameter `index` in a usable state with its kit name (−1 otherwise).
fn param_offset(state: &[u8], index: i64) -> i64 {
    let mut k = Kit::default();
    if index < 0 || index >= PARAM_COUNT as i64 || !parse_state(state, &mut k) || (u32_at(&state[4..]) as i64) - 4 <= 0x100 {
        return -1;
    }
    8 + 4 + 0x100 + 4 * index
}

/// Parameter `index` (0…719) of the state, 0…1 (NaN if unusable).
pub fn param(state: &[u8], index: i64) -> f32 {
    let o = param_offset(state, index);
    if o < 0 {
        return f32::NAN;
    }
    f32_at(state, o as usize)
}

/// Sets parameter `index` of the state.
pub fn set_param(state: &mut [u8], index: i64, value: f32) {
    let o = param_offset(state, index);
    if o >= 0 {
        state[o as usize..o as usize + 4].copy_from_slice(&value.to_le_bytes());
    }
}

// ---- the pad engine (Drumaxx.cpp: Biquad, Pad, Engine, renderReference) ----
//
// 16 pads, each a physical drum model running at 38 kHz: a mallet (an exponentially decaying impulse plus
// noise from the engine's LCG) drives a bank of up to 128 four-lane delay lines, then the SOF resonator,
// the LOW high-pass, the HIGH shelf, the enveloped MID peak, a clipper, the hold/release envelope and
// the lo-fi quantiser; linear resampling to the host rate. The pads mix into the master with the 8-band
// EQ, the limiter and the master level. Float/double types and operation order follow the C++ (the CRT's
// powf/sinf/cosf and vector sine included, §8); the C library's double pow/sinh are Rust's f64 ones.

const LINE_COUNT: usize = 128;
const INTERNAL_RATE: f32 = 38000.0;

const fn fbits(u: u32) -> f32 {
    f32::from_bits(u)
}
const TICK38K: f32 = fbits(0x37dcc0ba); // 1/38000
const INV2POW32: f32 = fbits(0x2f800000); // 2^-32
const SOF_SCALE: f32 = fbits(0x3925908c);
const INV_LN21: f32 = fbits(0x3ea82bbe);
const INV127: f32 = fbits(0x3c010204);
const SILENCE_LEVEL: f32 = fbits(0x38d1b717); // 0.0001

fn clamp01(v: f32) -> f32 {
    let mut v = v;
    if v <= 0.0 {
        v = 0.0;
    }
    if 1.0 <= v {
        v = 1.0;
    }
    v
}

/// The CRT's vector sine (|x| < 10000): reduction by n = round(|x|/π), an odd degree-9 polynomial.
fn vector_sin(x: f32) -> f32 {
    let sign = x.to_bits() & 0x8000_0000;
    let a = x.abs();
    let nf = a * fbits(0x3ea2f983) + fbits(0x4b400000);
    let nb = nf.to_bits();
    let n = nf - fbits(0x4b400000);
    let mut r = a - n * fbits(0x40490000);
    r -= n * fbits(0x3a7da000);
    r -= n * fbits(0x34222000);
    r -= n * fbits(0x2cb4611a);
    let r2 = r * r;
    let mut rb = r.to_bits();
    rb ^= nb << 31;
    r = f32::from_bits(rb);
    let mut p = fbits(0x362edef8) * r2 + fbits(0xb94fb7ff);
    p = p * r2 + fbits(0x3c088766);
    p = p * r2 + fbits(0xbe2aaaa6);
    let mut t = r2 * p;
    t *= r;
    let y = r + t;
    f32::from_bits(y.to_bits() ^ sign)
}

fn amd_sin_poly(r: f64) -> f64 {
    let x2 = r * r;
    let mut p = x2.mul_add(2.7557319223985893e-06, -0.0001984126984126984);
    p = p.mul_add(x2, 0.008333333333333333);
    p = p.mul_add(x2, -0.16666666666666666);
    p.mul_add(r * x2, r)
}

fn amd_cos_poly(r: f64) -> f64 {
    let x2 = r * r;
    let t = 1.0 - x2 * 0.5;
    let mut p = x2.mul_add(-2.755731922398589e-07, 2.4801587301587298e-05);
    p = p.mul_add(x2, -0.0013888888888888887);
    p = p.mul_add(x2, 0.041666666666666664);
    p.mul_add(x2 * x2, t)
}

fn amd_reduce(ax: f64) -> (f64, i64) {
    let n = ax.mul_add(0.6366197723675814, 0.5) as i32 as i64;
    let dn = n as i32 as f64;
    let r1 = (-dn).mul_add(1.5707963267341256, ax);
    let r2 = dn * 6.077100506506192e-11;
    (r1 - r2, n & 3)
}

fn crt_sinf(xf: f32) -> f32 {
    let x = xf as f64;
    let ax = x.abs();
    if ax <= 0.7853981633974483 {
        if ax < 0.0001220703125 {
            return xf;
        }
        if ax < 0.0078125 {
            return (-(x * x * x)).mul_add(0.16666666666666666, x) as f32;
        }
        return amd_sin_poly(x) as f32;
    }
    let (r, region) = amd_reduce(ax);
    let y = if region & 1 == 0 { amd_sin_poly(r) } else { amd_cos_poly(r) };
    let flip = (region == 2 || region == 3) != x.is_sign_negative();
    (if flip { -y } else { y }) as f32
}

fn crt_cosf(xf: f32) -> f32 {
    let x = xf as f64;
    let ax = x.abs();
    if ax <= 0.7853981633974483 {
        if ax < 0.0001220703125 {
            return 1.0;
        }
        if ax < 0.0078125 {
            return (-(x * 0.5)).mul_add(x, 1.0) as f32;
        }
        return amd_cos_poly(x) as f32;
    }
    let (r, region) = amd_reduce(ax);
    let y = if region & 1 != 0 { amd_sin_poly(r) } else { amd_cos_poly(r) };
    (if ((region + 1) >> 1) & 1 != 0 { -y } else { y }) as f32
}

struct CrtPowTables {
    ln: [f64; 257],
    exp2: [f64; 64],
}

fn crt_pow_tables() -> &'static CrtPowTables {
    use std::sync::OnceLock;
    static T: OnceLock<CrtPowTables> = OnceLock::new();
    // ln(1 + i/256) and 2^(j/64), each the exact mathematical value rounded to nearest double
    T.get_or_init(|| {
        let mut ln = [0.0; 257];
        let mut exp2 = [0.0; 64];
        for i in 0..257 {
            ln[i] = (1.0 + i as f64 / 256.0).ln();
        }
        for j in 0..64 {
            exp2[j] = (j as f64 / 64.0).exp2();
        }
        CrtPowTables { ln, exp2 }
    })
}

/// The CRT's powf (the FMA path), for x > 0 and finite y (else the C library's).
fn crt_powf(x: f32, y: f32) -> f32 {
    let (ux, uy) = (x.to_bits(), y.to_bits());
    let ay = uy & 0x7fff_ffff;
    let ax = ux & 0x7fff_ffff;
    if ay >= 0x7f80_0000 || ax >= 0x7f80_0000 || ux as i32 <= 0 {
        return x.powf(y);
    }
    if ay == 0 {
        return 1.0;
    }
    if uy == 0x3f80_0000 {
        return x;
    }
    let (xd, yd) = (x as f64, y as f64);
    let tables = crt_pow_tables();
    let mut fused = true;
    let u = xd - 1.0;
    let lnx;
    if ux < 0x3f88_0000 && u.abs() < 0.0625 {
        let s = u / (u + 2.0);
        let su = s * u;
        let s2 = s + s;
        let w = s2 * s2;
        let a0 = w * 0.012500000003771751 + 0.08333333333333179; // unfused in the C++ (fp-contract off)
        let a1 = w * 0.0004348877777076146 + 0.0022321399879194482;
        let s3 = s2 * w;
        let s7 = (w * w) * s3;
        lnx = u + ((s7 * a1 + s3 * a0) - su);
        fused = false;
    } else {
        let bx = xd.to_bits();
        let m = bx & 0x000f_ffff_ffff_ffff;
        let idx = ((m >> 44) + ((m >> 43) & 1)) as usize;
        let c = f64::from_bits(((idx as u64) | 0x3fe00) << 44);
        let f = f64::from_bits(m | 0x3fe0_0000_0000_0000);
        let e = ((bx >> 52) as i32 - 0x3ff) as f64;
        let r = (c - f) * (1.0 / c);
        let mut t = 0.3333333333333333f64.mul_add(r, 0.5);
        t = t.mul_add(r, 1.0);
        lnx = ((e * 0.6931471805599453) + tables.ln[idx]) - r * t;
    }
    let t = yd * lnx;
    if t > 88.72283935546875 {
        return f32::INFINITY;
    }
    if !(t > -103.2789306640625) {
        return 0.0;
    }
    let k = (t * 92.33248261689366).round_ties_even() as i32;
    let big_t = tables.exp2[(k & 63) as usize];
    let res;
    if fused {
        let r = (-(k as f64)).mul_add(0.010830424696249145, t);
        let mut q = 0.16666666666666666f64.mul_add(r, 0.5);
        q = q.mul_add(r, 1.0);
        res = (r * q).mul_add(big_t, big_t);
    } else {
        let r = t - k as f64 * 0.010830424696249145;
        let q = (r * r) * (0.16666666666666666 * r + 0.5) + r;
        res = q * big_t + big_t;
    }
    let res = f64::from_bits(res.to_bits().wrapping_add(((k >> 6) as i64 as u64) << 52));
    res as f32
}

fn flush_tiny(v: &mut f32) {
    if *v < 1e-9 && -1e-9 < *v {
        *v = 0.0;
    }
}

/// A shelf/peak biquad design (type 0 low shelf, 1 peak, 2 high shelf), DF1 states first.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    pub x1: f32,
    pub x2: f32,
    pub y1: f32,
    pub y2: f32,
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
    pub rate: f32,
    pub gain: f32,
    pub freq: f32,
    pub q: f32,
    pub dirty: bool,
    pub ty: i32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self {
            x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0, b0: 0.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0,
            rate: 44100.0, gain: 0.0, freq: 1000.0, q: 1.0, dirty: true, ty: 1,
        }
    }
}

impl Biquad {
    pub fn design(&mut self, sr: f32) {
        self.dirty = self.dirty || sr != self.rate;
        self.rate = sr;
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let a = crt_powf(10.0, self.gain * 0.05);
        let mut w = ((self.freq as f64 * 6.283185) / sr as f64) as f32;
        w = w.min(3.0).max(0.0);
        let s = crt_sinf(w);
        let sh = (((self.q as f64 * 0.3465736) * w as f64) / s as f64).sinh();
        let al = (sh + sh) as f32;
        let sq_a = a.sqrt();
        let mut x8 = (s * al) * 0.5;
        let x13 = sq_a * al;
        let mut norm = 0.0f32;
        if self.ty == 0 {
            let c = crt_cosf(w);
            let t = s * x13;
            let (am1, ap1) = (a - 1.0, a + 1.0);
            let p = am1 * c;
            let e = ap1 - p;
            let f = p + ap1;
            let ap1c = ap1 * c;
            self.b0 = (e + t) * a;
            self.b2 = (e - t) * a;
            self.b1 = (a + a) * (am1 - ap1c);
            self.a1 = am1 * -2.0 - (ap1c + ap1c);
            self.a2 = f - t;
            norm = t + f;
        } else if self.ty == 1 {
            let x6 = x8 / a;
            x8 *= a;
            self.b0 = x8 + 1.0;
            norm = x6 + 1.0;
            let c = crt_cosf(w) * -2.0;
            self.a1 = c;
            self.b1 = c;
            self.a2 = 1.0 - x6;
            self.b2 = 1.0 - x8;
        } else if self.ty == 2 {
            let c = crt_cosf(w);
            let t = s * x13;
            let (am1, ap1) = (a - 1.0, a + 1.0);
            let p = am1 * c;
            let f = p + ap1;
            let e = ap1 - p;
            norm = e + t;
            self.b0 = (t + f) * a;
            self.b2 = (f - t) * a;
            self.b1 = ((ap1 * c + am1) * a) * -2.0;
            self.a1 = (am1 - ap1 * c) + (am1 - ap1 * c);
            self.a2 = e - t;
        } else {
            return;
        }
        let r = 1.0 / norm;
        self.b0 *= r;
        self.b1 *= r;
        self.b2 *= r;
        self.a1 *= r;
        self.a2 *= r;
        flush_tiny(&mut self.b0);
        flush_tiny(&mut self.b1);
        flush_tiny(&mut self.b2);
        flush_tiny(&mut self.a1);
        flush_tiny(&mut self.a2);
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let mut x = x;
        flush_tiny(&mut x);
        let mut y = ((self.x1 * self.b1 + x * self.b0 + self.x2 * self.b2) - self.y1 * self.a1) - self.y2 * self.a2;
        flush_tiny(&mut y);
        self.x2 = self.x1;
        self.y2 = self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }

    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

/// One pad: the physical model state and its post chain.
#[derive(Clone, Debug)]
pub struct Pad {
    pub index: usize,
    pub fs: f32,
    pub vel: f32,
    pub pitch48: f32,
    pub choked: bool,
    pub active: bool,
    pub attack: bool,
    // mallet / membrane parameters
    pub phase: f32,
    pub tension: f32,
    pub material: f32,
    pub shape: i32,
    pub size: i32,
    pub first: i32,
    pub count: i32,
    pub mallet_init: f32,
    pub mallet_decay: f32,
    pub mallet: f32,
    pub noise_amt: f32,
    pub noise_dry: f32,
    pub noise_retrig: bool,
    pub noise_seed_param: u32,
    pub seed: u32,
    pub table_dirty: bool,
    pub fb: f32,
    pub cut: f32,
    // SOF resonator
    pub sof_freq: f32,
    pub sof_decay: f32,
    pub sof_level: f32,
    pub s0: f32,
    pub s1: f32,
    pub s2: f32,
    pub s3: f32,
    pub sof_coef: f32,
    pub sof_k: f32,
    pub sof_g: f32,
    pub sof_on: bool,
    // LOW high-pass
    pub low_f: f32,
    pub low_q: f32,
    pub low_rate: f32,
    pub lc0: f32,
    pub lc1: f32,
    pub lc2: f32,
    pub low_x1: f32,
    pub low_x2: f32,
    pub low_y1: f32,
    pub low_y2: f32,
    pub low_on: bool,
    pub low_freq_param: f32,
    pub low_res_param: f32,
    // HIGH shelf / MID peak
    pub high: Biquad,
    pub high_freq: f32,
    pub high_q: f32,
    pub high_gain: f32,
    pub high_on: bool,
    pub mid: Biquad,
    pub mid_freq: f32,
    pub mid_freq_mod: f32,
    pub mid_level: f32,
    pub mid_level_mod: f32,
    pub mid_q: f32,
    pub mid_decay: f32,
    pub mid_level_on: bool,
    pub mid_mod_on: bool,
    pub mid_env: f32,
    pub mid_decay_now: f32,
    pub mid_retrig: i32,
    pub mid_retrig_now: i32,
    pub mid_counter: i32,
    // output stage
    pub lofi: i32,
    pub hold: f32,
    pub env: f32,
    pub hold_time: f32,
    pub silence: f32,
    pub pitch39b8: f64,
    // resampling
    pub pos: f64,
    pub count_prev: i32,
    pub ratio: f32,
    pub g_l: f32,
    pub g_r: f32,
    pub t_l: f32,
    pub t_r: f32,
    pub buf: [f32; 1025],
    // delay lines
    pub lines: Vec<Vec<f32>>,
    pub w: [i32; LINE_COUNT],
    pub lp: [f32; 512],
    pub weight: [f32; 512],
}

impl Default for Pad {
    fn default() -> Self {
        Self::new()
    }
}

impl Pad {
    pub fn new() -> Self {
        let mut lines = Vec::with_capacity(LINE_COUNT);
        for k in 0..LINE_COUNT {
            lines.push(vec![0.0; 4 * (512 - 4 * k)]);
        }
        let mut mid = Biquad::default();
        mid.ty = 1;
        Self {
            index: 0, fs: 44100.0, vel: 0.0, pitch48: 1.0, choked: false, active: false, attack: false,
            phase: 0.0, tension: 0.0, material: 0.0, shape: 0x80, size: 0, first: 0, count: 0,
            mallet_init: 0.0, mallet_decay: 0.0, mallet: 0.0, noise_amt: 0.0, noise_dry: 0.0,
            noise_retrig: false, noise_seed_param: 0, seed: 0, table_dirty: false, fb: 0.0, cut: 0.0,
            sof_freq: 0.0, sof_decay: 0.0, sof_level: 0.0, s0: 0.0, s1: 0.0, s2: 0.0, s3: 0.0,
            sof_coef: 0.0, sof_k: 0.0, sof_g: 1.0, sof_on: false,
            low_f: 0.0, low_q: 0.0, low_rate: 0.0, lc0: 0.0, lc1: 0.0, lc2: 0.0,
            low_x1: 0.0, low_x2: 0.0, low_y1: 0.0, low_y2: 0.0, low_on: false, low_freq_param: 0.0, low_res_param: 0.0,
            high: Biquad::default(), high_freq: 0.0, high_q: 0.0, high_gain: 0.0, high_on: false,
            mid, mid_freq: 0.0, mid_freq_mod: 0.0, mid_level: 0.0, mid_level_mod: 0.0, mid_q: 0.0, mid_decay: 0.0,
            mid_level_on: false, mid_mod_on: false, mid_env: 1.0, mid_decay_now: 0.0,
            mid_retrig: 0, mid_retrig_now: 0, mid_counter: 0,
            lofi: 0, hold: 0.0, env: 1.0, hold_time: 0.0, silence: 0.0, pitch39b8: 1.0,
            pos: 0.0, count_prev: 0, ratio: 1.0, g_l: -1.0, g_r: -1.0, t_l: 0.0, t_r: 0.0, buf: [0.0; 1025],
            lines, w: [0; LINE_COUNT], lp: [0.0; 512], weight: [0.0; 512],
        }
    }

    /// Reset at a host rate (0 keeps the current rate).
    pub fn reset(&mut self, rate: f32) {
        if rate != 0.0 {
            self.fs = rate;
        }
        if 0.0 < self.fs {
            self.ratio = INTERNAL_RATE / self.fs;
        }
        self.active = false;
        self.attack = false;
        self.silence = 0.0;
        self.mid_env = 1.0;
        for line in self.lines.iter_mut() {
            line.fill(0.0);
        }
        self.w.fill(0);
        self.lp.fill(0.0);
        self.buf.fill(0.0);
        self.mid.reset();
        self.env = 1.0;
        self.low_x1 = 0.0;
        self.low_x2 = 0.0;
        self.low_y1 = 0.0;
        self.low_y2 = 0.0;
        self.high.reset();
        self.g_l = -1.0;
        self.g_r = -1.0;
        self.s0 = 0.0;
        self.s1 = 0.0;
        self.s2 = 0.0;
        self.s3 = 0.0;
        self.sof_g = 1.0;
    }

    /// `n` internal (38 kHz) samples into `out`.
    fn generate(&mut self, out: &mut [f32]) {
        if !self.active {
            out.fill(0.0);
            return;
        }
        let n = out.len();
        for i in 0..n {
            let rnd = self.seed;
            self.seed = self.seed.wrapping_mul(0xbb38435).wrapping_add(0x3619636b);
            let m = ((1e-07 - self.mallet as f64) * self.mallet_decay as f64 + self.mallet as f64) as f32;
            self.mallet = m;
            let exc = (((rnd as f32) * INV2POW32 - 0.5) * self.noise_amt + self.noise_dry) * m;
            let mut acc = [0.0f32; 4];
            for k in self.first..self.first + self.count {
                let ku = k as usize;
                let len = 512 - 4 * k;
                let mut wp = self.w[ku];
                {
                    let e = &mut self.lines[ku];
                    if wp == len - 1 {
                        e[4 * wp as usize + 1] = e[1];
                    }
                    if wp == len - 2 {
                        e[4 * wp as usize + 2] = e[2];
                        e[4 * wp as usize + 4 + 2] = e[4 + 2];
                    }
                    if wp == len - 3 {
                        e[4 * wp as usize + 3] = e[3];
                        e[4 * wp as usize + 4 + 3] = e[4 + 3];
                        e[4 * wp as usize + 8 + 3] = e[8 + 3];
                    }
                    for l in 0..4usize {
                        let rv = e[4 * wp as usize + l];
                        acc[l] += rv * self.weight[4 * ku + l];
                        let sv = (rv - self.lp[4 * ku + l]) * self.cut + self.lp[4 * ku + l];
                        self.lp[4 * ku + l] = sv;
                        e[4 * wp as usize + l] = sv * self.fb + exc;
                    }
                }
                wp += 1;
                if wp == len {
                    let e = &mut self.lines[ku];
                    for j in 0..(len - 1) as usize {
                        e[4 * j + 1] = e[4 * j + 5];
                    }
                    for j in 0..(len - 2) as usize {
                        e[4 * j + 2] = e[4 * j + 10];
                    }
                    for j in 0..(len - 3) as usize {
                        e[4 * j + 3] = e[4 * j + 15];
                    }
                    wp = 0;
                }
                self.w[ku] = wp;
            }
            let mut y = ((acc[1] + acc[0]) + acc[2]) + acc[3];
            if self.sof_on {
                let x4 = self.s3;
                let den = (self.sof_k + 1.0) - self.sof_g * self.sof_k;
                let x3 = y + x4 * -100000.0;
                y += x4 * self.sof_level;
                let coef = self.sof_coef / den;
                let z = (x3 as f64 / (x3.abs() as f64 * 0.005 + 1.0)) as f32;
                self.s0 = (z - self.s0) * coef + self.s0;
                self.s1 = (self.s0 - self.s1) * coef + self.s1;
                self.s2 = (self.s1 - self.s2) * coef + self.s2;
                self.sof_g -= self.sof_g * self.sof_decay;
                self.s3 = (self.s2 - x4) * coef + x4;
            }
            if self.low_on {
                let x = y;
                let mut t = (x - (self.low_x1 + self.low_x1)) + self.low_x2;
                t = t * self.lc0 - self.low_y1 * self.lc1;
                t -= self.low_y2 * self.lc2;
                self.low_x2 = self.low_x1;
                self.low_x1 = x;
                self.low_y2 = self.low_y1;
                self.low_y1 = t;
                y = t;
            }
            if self.high_on {
                let b = &mut self.high;
                let mut t = y * b.b0 + b.x1 * b.b1;
                t = t + b.x2 * b.b2;
                t = t - b.y1 * b.a1;
                t = t - b.y2 * b.a2;
                b.x2 = b.x1;
                b.x1 = y;
                b.y2 = b.y1;
                b.y1 = t;
                y = t;
            }
            if self.mid_mod_on || self.mid_level_on {
                if self.mid_counter == 0 {
                    let t = 1.0 - self.mid_env;
                    let g = t * self.mid_level_mod + self.mid_level;
                    let mut dirty = g != self.mid.gain || self.mid.dirty;
                    self.mid.gain = g;
                    let x2 = self.mid_freq_mod * t;
                    let mut f = if self.mid_freq_mod >= 0.0 {
                        (x2 + 1.0) * self.mid_freq
                    } else {
                        self.mid_freq / (1.0 - x2)
                    };
                    f = f.max(32.0).min(12000.0).max(0.0);
                    dirty = dirty || f != self.mid.freq;
                    self.mid.freq = f;
                    let q = self.mid_q.max(0.0001);
                    dirty = dirty || q != self.mid.q;
                    self.mid.q = q;
                    self.mid.dirty = dirty;
                    self.mid.design(INTERNAL_RATE);
                }
                self.mid_counter += 1;
                if self.mid_counter == 6 {
                    self.mid_counter = 0;
                }
                self.mid_env -= self.mid_env * self.mid_decay_now;
                if self.mid_retrig_now != 0 && (self.mid_env as f64) < 0.01 {
                    self.mid_env = 1.0;
                    self.mid_retrig_now -= 1;
                }
                let b = &mut self.mid;
                let mut t = y * b.b0 + b.x1 * b.b1;
                t = t + b.x2 * b.b2;
                t = t - b.y1 * b.a1;
                t = t - b.y2 * b.a2;
                b.x2 = b.x1;
                b.x1 = y;
                b.y2 = b.y1;
                b.y1 = t;
                y = t;
            }
            y = y.min(1.0).max(-1.0);
            let e = if self.choked || !(self.hold < self.hold_time) {
                self.env as f64 - self.env as f64 * 0.001
            } else {
                (1.0f32 - self.env) as f64 * 0.1 + self.env as f64
            };
            self.hold += TICK38K;
            self.env = e as f32;
            y *= self.env;
            if self.lofi != 0 {
                let lv = self.lofi as f32;
                y = (lv * y) as i32 as f32 / lv;
            }
            if y.abs() > SILENCE_LEVEL {
                self.silence = 0.0;
                self.attack = false;
            } else {
                self.silence += TICK38K;
            }
            out[i] = y;
        }
        if (!self.attack && 0.025 < self.silence as f64) || 0.5 < self.silence {
            let fs = self.fs;
            self.reset(fs);
        }
    }

    /// One pad, resampled to the host rate, added into `l`/`r`.
    fn render_pad(&mut self, l: &mut [f32], r: &mut [f32]) {
        if !self.active {
            return;
        }
        let step = (self.ratio as f64 * self.pitch39b8) * self.pitch48 as f64;
        if self.g_l < 0.0 {
            self.g_l = self.t_l;
        }
        if self.g_r < 0.0 {
            self.g_r = self.t_r;
        }
        let mut done = 0usize;
        let mut n = l.len();
        // a 1024-sample buffer holds 256 host samples up to a step of 4; below ~38 kHz render fewer per pass
        let most = ((1000.0 / step.max(1.0e-6)) as i32).clamp(1, 256) as usize;
        while n > 0 {
            let mut m = n.min(most);
            n -= m;
            let mut pos = self.pos;
            while pos < 0.0 && m > 0 {
                m -= 1;
                let x = self.count_prev as f64 + pos;
                let i = x as i32 as usize;
                let (b1, b0) = (self.buf[i + 1], self.buf[i]);
                let v = (b1 - b0) * (x - i as f64) as f32 + b0;
                l[done] = v * self.g_l + l[done];
                r[done] = v * self.g_r + r[done];
                done += 1;
                pos = step + self.pos;
                self.pos = pos;
                self.g_l = (self.t_l - self.g_l) * 0.001 + self.g_l;
                self.g_r = (self.t_r - self.g_r) * 0.001 + self.g_r;
            }
            if m != 0 {
                let x = m as f64 * step + pos;
                let mut cnt = x as i32;
                if (cnt as f64) < x {
                    cnt += 1;
                }
                self.count_prev = cnt;
                // generate writes into buf[1..] while taking the whole pad: take buf out for the call
                // (a reset inside generate empties the pad's buffer, as in the C++: keep that buffer then)
                let mut buf = std::mem::replace(&mut self.buf, [0.0; 1025]);
                self.generate(&mut buf[1..1 + cnt as usize]);
                if self.active {
                    self.buf = buf;
                }
                for _ in 0..m {
                    let pp = self.pos;
                    let i = pp as i32 as usize;
                    let (b0, b1) = (self.buf[i], self.buf[i + 1]);
                    let v = (b1 - b0) * (pp - i as f64) as f32 + b0;
                    l[done] = v * self.g_l + l[done];
                    r[done] = v * self.g_r + r[done];
                    done += 1;
                    self.pos = step + self.pos;
                    self.g_l = (self.t_l - self.g_l) * 0.001 + self.g_l;
                    self.g_r = (self.t_r - self.g_r) * 0.001 + self.g_r;
                }
                self.pos -= self.count_prev as f64;
                self.buf[0] = self.buf[self.count_prev as usize];
            }
        }
        if (!self.attack && 0.025 < self.silence as f64) || 0.5 < self.silence {
            let fs = self.fs;
            self.reset(fs);
        }
    }
}

/// A pad parameter through the four velocity modulations.
fn vm(kit: &Kit, pad: usize, j: usize, v: f32) -> f32 {
    let base = pad * PAD_PARAMS;
    let v1 = kit.p[base + j];
    let mut v3 = v1;
    for m in 0..4 {
        let t = kit.p[base + 35 + m] as i32;
        if t != 0 && t + 6 == j as i32 {
            v3 = kit.p[base + 39 + m];
        }
    }
    (1.0 - v) * v1 + v3 * v
}

/// The pad's parameters from the kit at its current velocity.
fn pad_params(kit: &Kit, d: &mut Pad) {
    let (k, v) = (d.index, d.vel);
    let p = |i: usize| kit.p[i];
    let f = clamp01(vm(kit, k, 12, v));
    d.cut = f * f;
    let f = clamp01(vm(kit, k, 11, v));
    d.fb = -crt_powf(f, 0.3);
    let f = clamp01(vm(kit, k, 14, v));
    if f != d.phase {
        d.phase = f;
        d.table_dirty = true;
    }
    let f = clamp01(vm(kit, k, 13, v));
    if f != d.tension {
        d.tension = f;
        d.table_dirty = true;
    }
    let f = clamp01(vm(kit, k, 15, v));
    if f != d.material {
        d.material = f;
        d.table_dirty = true;
    }
    let f = clamp01(1.0 - vm(kit, k, 16, v));
    let mut sz = (f * 512.0) as i64 as u32;
    if 0x1ff < sz {
        sz = 0x1ff;
    }
    if sz as i32 != d.size {
        d.size = sz as i32;
        d.table_dirty = true;
    }
    let mut sh = (vm(kit, k, 17, v) * 128.0) as i32;
    sh = if sh < 1 { 1 } else if sh > 0x80 { 0x80 } else { sh };
    if sh != d.shape {
        d.shape = sh;
        d.table_dirty = true;
    }
    let f = clamp01(vm(kit, k, 7, v));
    d.mallet_init = (10.0f64).powf(((1.0f32 - f) * -4.0) as f64) as f32;
    let f = 1.0 - clamp01(vm(kit, k, 8, v));
    d.mallet_decay = ((((f * 500.0) * f) * (f * f) + 1.0) as f64 * 0.0001) as f32;
    let f = clamp01(vm(kit, k, 9, v));
    d.noise_amt = f;
    d.noise_dry = 1.0 - f;
    d.noise_retrig = p(5) != 0.0; // (the plugin reads pad 1's "Noise Retrig" for every pad)
    d.noise_seed_param = (vm(kit, k, 10, v) as f64 * 4294967295.0) as i64 as u32;
    let f = clamp01(vm(kit, k, 32, v));
    d.lofi = if 0.01 <= f as f64 {
        (((1.0f32 - f) as f64).powf(5.0) * 65536.0 + 4.0) as i32
    } else {
        0
    };
    let f = clamp01(vm(kit, k, 33, v));
    d.hold_time = (f * f) * (f * 3.0) + 0.001;
    let f = clamp01(vm(kit, k, 34, v));
    d.pitch39b8 = (2.0f64).powf(((f as f64 - 0.5) + f as f64) - 0.5);
    let f = vm(kit, k, 18, v);
    d.low_on = f != 0.0;
    d.low_freq_param = crt_powf(2.0, clamp01(f) * 11.0 + 2.0);
    d.low_res_param = clamp01(vm(kit, k, 19, v)) * 8.0 + 1.0;
    d.high_freq = crt_powf(2.0, clamp01(vm(kit, k, 29, v)) * 4.1 + 8.0);
    let f = clamp01(vm(kit, k, 31, v));
    d.high_q = (1.0 - f) + (1.0 - f) + 0.5;
    let f = clamp01(vm(kit, k, 30, v));
    d.high_gain = (f - 0.5) * 36.0;
    d.high_on = 0.01 < d.high_gain.abs();
    d.mid_freq = crt_powf(2.0, clamp01(vm(kit, k, 23, v)) * 9.0 + 5.0);
    d.mid_freq_mod = (clamp01(vm(kit, k, 26, v)) - 0.5) * 32.0;
    let f = vm(kit, k, 24, v);
    d.mid_level_on = f != 0.5;
    d.mid_level = (clamp01(f) - 0.5) * 32.0;
    let f = vm(kit, k, 27, v);
    d.mid_mod_on = f != 0.5;
    d.mid_level_mod = (clamp01(f) - 0.5) * 48.0;
    d.mid_q = (1.0 - clamp01(vm(kit, k, 25, v))) * 4.0 + 0.5;
    let f = 1.0 - clamp01(vm(kit, k, 28, v));
    d.mid_decay = ((((f * 1000.0) * f) * (f * f) + 1.0) as f64 * 1e-05) as f32;
    let rt = (p(6) * 3.0) as i32; // (pad 1's "EG Retrig" for every pad)
    d.mid_retrig = rt.clamp(0, 3);
    d.sof_freq = clamp01(vm(kit, k, 20, v));
    let f = clamp01(vm(kit, k, 21, v));
    d.sof_decay = (((((f * 0.5) * (f * 0.5)) * 250.0) * (f * f) + 1.0) as f64 * 1e-05) as f32;
    let f = vm(kit, k, 22, v);
    d.sof_on = f != 0.0;
    d.sof_level = ((clamp01(f) as f64).powf(8.0) * 0.5) as f32;
}

/// The LOW high-pass design.
fn low_design(d: &mut Pad, freq: f32, res: f32, rate: f32) {
    if freq == d.low_f && res == d.low_q && rate == d.low_rate {
        return;
    }
    d.low_f = freq;
    d.low_q = res;
    d.low_rate = rate;
    let wv = ((freq as f64 * 6.283185307179586) / rate as f64) as f32;
    let (s, c) = if wv.abs() >= 0.0001220703125 {
        (vector_sin(wv), vector_sin(wv.abs() + 1.57079637))
    } else {
        (wv, 1.0 - (wv * wv) * 0.5)
    };
    let r = 1.0 / (s + res);
    d.lc0 = (c + 1.0) / (s / res + 2.0);
    d.lc1 = (c * r) * (res * -2.0);
    d.lc2 = (res - s) * r;
    flush_tiny(&mut d.lc0);
    flush_tiny(&mut d.lc1);
    flush_tiny(&mut d.lc2);
}

/// Trigger a pad: parameters, the membrane weight table, filter designs, the SOF coefficient.
fn trigger(kit: &Kit, d: &mut Pad) {
    pad_params(kit, d);
    if d.noise_retrig {
        d.seed = d.noise_seed_param;
    }
    d.mallet = d.mallet_init;
    d.mid_decay_now = d.mid_decay;
    d.mid_retrig_now = d.mid_retrig;
    d.choked = false;
    d.hold = 0.0;
    d.silence = 0.0;
    d.mid_env = 1.0;
    if d.table_dirty {
        d.table_dirty = false;
        let first = (d.size / 4).clamp(0, 0x7f);
        d.first = first;
        let mut end = d.shape + d.size;
        let last;
        if end >= 0x200 {
            end = 0x1ff;
            last = 0x80;
        } else {
            let q = end / 4;
            last = if q * 4 < end { q + 1 } else { q }.min(0x80);
        }
        d.count = last - first;
        let t = (d.material + d.material) - 1.0;
        let mut e = ((t * 20.0) * t) * (t * t) + 1.0;
        if t < 0.0 {
            e = 1.0 / e;
        }
        let step = ((d.tension * 0.5) * d.tension) * (d.tension * d.tension);
        let mut ph = d.phase;
        for j in (0..512).rev() {
            let mut val = 0.0f32;
            if (j as i32) >= d.size && (j as i32) <= end {
                let mut x = ((ph - 0.5) + ph) - 0.5;
                if 0.5 < x {
                    x = 1.0 - x;
                }
                if x < -0.5 {
                    x = -1.0 - x;
                }
                x += x;
                val = if 0.0 <= x { crt_powf(x, e) } else { -crt_powf(x.abs(), e) };
            }
            ph += step;
            d.weight[j] = val;
            if 1.0 < ph {
                ph += -1.0;
            }
        }
    }
    low_design(d, d.low_freq_param, d.low_res_param, INTERNAL_RATE);
    d.high.dirty = d.high.dirty || d.high.ty != 2 || d.high.gain != d.high_gain;
    d.high.ty = 2;
    d.high.gain = d.high_gain;
    let q = d.high_q.max(0.0001);
    d.high.dirty = d.high.dirty || q != d.high.q;
    d.high.q = q;
    let fr = d.high_freq.max(0.0);
    d.high.dirty = d.high.dirty || fr != d.high.freq;
    d.high.freq = fr;
    d.high.design(INTERNAL_RATE);
    d.mid_counter = 0;
    let mut c = crt_powf(2.0, ((d.sof_freq * 0.5 + 0.1) as f64 * 9.3 + 5.0) as f32) * SOF_SCALE;
    c = if c < 0.0 { 0.0 } else if c > 1.0 { 1.0 } else { c };
    d.sof_coef = c;
    d.sof_g = 1.0;
    d.active = true;
    d.attack = true;
    d.sof_k = (c as f64 * 333.3333333333333) as f32;
}

/// The 16 pads, their per-key gains/pitch and the master section.
pub struct Engine {
    pub kit: Kit,
    pub pads: [Pad; PAD_COUNT],
    pub vol: [f32; PAD_COUNT],
    pub pan: [f32; PAD_COUNT],
    pub key_l: [f32; 128],
    pub key_r: [f32; 128],
    pub key_pitch: [f32; 128],
    pub eq_l: [Biquad; 8],
    pub eq_r: [Biquad; 8],
    pub lim_c: [f32; 2],
    pub lim_min: [f32; 2],
    pub level: f32,
    pub out_g: [f32; 2],
    pub fs: f32,
    m_l: Vec<f32>,
    m_r: Vec<f32>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        // each pad generator steps a process-global LCG 1000 times and takes it as its noise seed
        let mut g = 0u32;
        let mut pads: [Pad; PAD_COUNT] = std::array::from_fn(|_| Pad::new());
        for (k, pad) in pads.iter_mut().enumerate() {
            for _ in 0..1000 {
                g = g.wrapping_mul(0x1c3c718d).wrapping_add(0xf50d3da5);
            }
            pad.seed = g;
            pad.index = k;
        }
        Self {
            kit: Kit::default(),
            pads,
            vol: [0.0; PAD_COUNT],
            pan: [0.0; PAD_COUNT],
            key_l: [1.0; 128],
            key_r: [1.0; 128],
            key_pitch: [0.0; 128],
            eq_l: [Biquad::default(); 8],
            eq_r: [Biquad::default(); 8],
            lim_c: [0.0, 0.0],
            lim_min: [1.0, 1.0],
            level: 1.0,
            out_g: [0.0, 0.0],
            fs: 44100.0,
            m_l: vec![0.0; 512],
            m_r: vec![0.0; 512],
        }
    }

    fn p(&self, i: usize) -> f32 {
        self.kit.p[i]
    }

    /// Loads a kit (parameters derived; the pads re-read theirs at every hit).
    pub fn load(&mut self, kit: Kit) {
        self.kit = kit;
        self.derive();
    }

    /// A live knob change: the pads read their parameters at every hit / block.
    pub fn set_param(&mut self, i: i32, v: f32) {
        if i < 0 || i >= PARAM_COUNT as i32 {
            return;
        }
        self.kit.p[i as usize] = v;
        self.derive();
    }

    fn derive(&mut self) {
        for i in 0..PAD_COUNT {
            let v = self.p(i * PAD_PARAMS);
            self.vol[i] = v * v + v * v;
            self.pan[i] = self.p(i * PAD_PARAMS + 1);
        }
        self.level = crt_powf(10.0, self.p(0x2c1) * 1.6) * 0.25;
    }

    /// The host rate: pads reset, the master EQ bands designed, the limiter cleared.
    pub fn set_rate(&mut self, rate: f32) {
        self.fs = rate;
        for pad in self.pads.iter_mut() {
            pad.reset(rate);
        }
        const FREQS: [f32; 8] = [80.0, 160.0, 320.0, 640.0, 1280.0, 2560.0, 5120.0, 10240.0];
        for b in 0..8 {
            for eq in [&mut self.eq_l[b], &mut self.eq_r[b]] {
                eq.freq = FREQS[b];
                eq.q = 2.0;
                eq.gain = 0.0;
                eq.ty = if b == 0 { 0 } else if b == 7 { 2 } else { 1 };
                eq.dirty = true;
                eq.reset();
            }
        }
        self.lim_c = [0.0, 0.0];
        self.lim_min = [1.0, 1.0];
    }

    /// Note on: every unmuted, unsoloed-out pad on `key` (cut-group chokes first).
    pub fn note_on(&mut self, key: i32, velocity: f32) {
        if velocity == 0.0 {
            return; // a note-off (it stops the running pattern: not modelled)
        }
        let mut solo = false;
        for k in 0..PAD_COUNT {
            solo = solo || self.p(k * PAD_PARAMS + 3) != 0.0;
        }
        for k in 0..PAD_COUNT {
            let mut play = self.p(k * PAD_PARAMS + 2) == 0.0;
            if solo && self.p(k * PAD_PARAMS + 3) == 0.0 {
                play = false;
            }
            if self.p(k * PAD_PARAMS + 4) as i32 != key || !play {
                continue;
            }
            self.pads[k].vel = velocity;
            let group = self.kit.groups[k];
            for (j, pad) in self.pads.iter_mut().enumerate() {
                if j != k && self.kit.groups[j] != 0 && self.kit.groups[j] == group {
                    pad.choked = true;
                }
            }
            let kit = &self.kit;
            let d = &mut self.pads[k];
            trigger(kit, d);
        }
    }

    /// One host block into `l`/`r` (overwritten).
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        l.fill(0.0);
        r.fill(0.0);
        let n = l.len();
        for k in 0..PAD_COUNT {
            if !self.pads[k].active {
                continue;
            }
            let key = (self.p(k * PAD_PARAMS + 4) as i32).clamp(0, 127) as usize;
            let pt = self.key_pitch[key].max(-12.0).min(12.0);
            let pitch48 = crt_powf(2.0, pt * 0.0833333358);
            let (pv, vv) = (self.pan[k], self.vol[k]);
            let (tl, tr) = ((1.0 - pv) * vv * self.key_l[key], pv * vv * self.key_r[key]);
            let d = &mut self.pads[k];
            d.pitch48 = pitch48;
            d.t_l = tl;
            d.t_r = tr;
        }
        let mut done = 0usize;
        while done < n {
            let m = 512.min(n - done);
            if self.m_l.len() < m {
                self.m_l.resize(m, 0.0);
                self.m_r.resize(m, 0.0);
            }
            self.m_l[..m].fill(0.0);
            self.m_r[..m].fill(0.0);
            let mut any = false;
            for pad in self.pads.iter_mut() {
                any = any || pad.active;
                pad.render_pad(&mut self.m_l[..m], &mut self.m_r[..m]);
            }
            if !any {
                // (the DLL leaves the host's buffer as it is, zeros in FL: clear ours)
                l[done..done + m].fill(0.0);
                r[done..done + m].fill(0.0);
                for b in self.eq_l.iter_mut() {
                    b.reset();
                }
                for b in self.eq_r.iter_mut() {
                    b.reset();
                }
                self.lim_c = [0.0, 0.0];
                self.lim_min = [1.0, 1.0];
            } else {
                let (ml, mr) = (std::mem::take(&mut self.m_l), std::mem::take(&mut self.m_r));
                self.master(&ml[..m], &mr[..m], &mut l[done..done + m], &mut r[done..done + m]);
                self.m_l = ml;
                self.m_r = mr;
            }
            done += m;
        }
        // the plugin's output gain: level·0.5, smoothed per sample
        let target = (self.level * 1.0) * 0.5;
        for i in 0..n {
            l[i] = self.out_g[0] * l[i];
            r[i] = r[i] * self.out_g[1];
            self.out_g[0] = (target - self.out_g[0]) * 0.005 + self.out_g[0];
            self.out_g[1] = (target - self.out_g[1]) * 0.005 + self.out_g[1];
        }
    }

    /// The master: 8-band EQ (reverse order), then the limiter; added into `l`/`r`.
    fn master(&mut self, ml: &[f32], mr: &[f32], l: &mut [f32], r: &mut [f32]) {
        for b in 0..8 {
            let g = (self.p(0x2c4 + b) - 0.5) * 16.0;
            for eq in [&mut self.eq_l[b], &mut self.eq_r[b]] {
                eq.dirty = eq.dirty || g != eq.gain;
                eq.gain = g;
            }
        }
        for b in 0..8 {
            self.eq_l[b].design(self.fs);
            self.eq_r[b].design(self.fs);
        }
        let eq_on = self.p(0x2c3) != 0.0;
        let lim_on = self.p(0x2cc) != 0.0;
        let pp = self.p(0x2ce);
        let rel = pp * pp * 3.0 + 2.0;
        let gain = crt_powf(10.0, self.p(0x2cd) * 1.5);
        for i in 0..l.len() {
            let (mut x, mut y) = (ml[i], mr[i]);
            if eq_on {
                for b in (0..8).rev() {
                    x = self.eq_l[b].process(x);
                }
                for b in (0..8).rev() {
                    y = self.eq_r[b].process(y);
                }
            }
            if lim_on {
                for c in 0..2 {
                    let v = if c == 0 { &mut x } else { &mut y };
                    *v *= gain;
                    let mut t = self.lim_c[c] * self.lim_c[c];
                    t = t * t * (1.0 - self.lim_min[c]) + self.lim_min[c];
                    if 1.0 < (t * *v).abs() {
                        self.lim_c[c] = 0.0;
                        t = 1.0 / v.abs();
                        self.lim_min[c] = t;
                    }
                    *v = t * *v;
                    let cc = (self.lim_c[c] as f64 + rel as f64 / self.fs as f64) as f32;
                    self.lim_c[c] = if 1.0 < cc { 1.0 } else { cc };
                }
            }
            l[i] = x + l[i];
            r[i] = y + r[i];
        }
    }
}

/// MIDI velocity of the wrapper: trunc(127·ln(10·Init.Vol + 1)/ln 21), 0…127.
fn midi_velocity(init_vol: f64) -> i32 {
    let v = ((init_vol as f32 * 10.0 + 1.0).ln() * INV_LN21) * 127.0;
    (v as i32).clamp(0, 127)
}

/// One reference note (`drumaxx::RefNote`).
#[derive(Clone, Copy, Debug)]
pub struct RefNote {
    pub start: i32,
    pub key: i32,
    pub init_vol: f64,     // Init.Vol (the plugin's MIDI velocity: 127·ln(10·v + 1)/ln 21)
    pub final_vol: f64,    // Final.Vol (scales the pad's output)
    pub pitch_offset: f64, // Final.Pitch − 100·(key − 60), cents
}

impl Default for RefNote {
    fn default() -> Self {
        Self { start: 0, key: 36, init_vol: 1.0, final_vol: 1.0, pitch_offset: 0.0 }
    }
}

/// Renders `notes` from a raw state like the EXEC harness drives the DLL (TriggerVoice at block starts,
/// the plugin's output gain starting from 0 at the first block). Interleaved stereo; empty if unusable.
pub fn render_reference(state: &[u8], notes: &[RefNote], sample_rate: f64, length: usize, block: usize) -> Vec<f32> {
    let mut kit = Kit::default();
    if !parse_state(state, &mut kit) || length == 0 {
        return Vec::new();
    }
    let mut engine = Engine::new();
    engine.load(kit);
    engine.set_rate(sample_rate as f32);
    let block = block.max(1);
    let mut out = vec![0.0f32; 2 * length];
    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];
    let mut n0 = 0usize;
    while n0 < length {
        let mut ln = block.min(length - n0);
        for nt in notes {
            let s = nt.start as usize;
            if nt.start >= 0 && n0 < s && s < n0 + ln {
                ln = s - n0;
            }
        }
        for nt in notes {
            if nt.start >= 0 && nt.start as usize == n0 {
                let k = nt.key.clamp(0, 127);
                engine.key_l[k as usize] = nt.final_vol as f32;
                engine.key_r[k as usize] = nt.final_vol as f32;
                // the host's Final.Pitch is a float (cents from C5): the offset left after the key
                let fp = 100.0f32 * nt.key as f32 - 6000.0 + nt.pitch_offset as f32;
                engine.key_pitch[k as usize] = ((fp as f64 - 100.0 * (nt.key - 60) as f64) / 100.0) as f32;
                engine.note_on(k, midi_velocity(nt.init_vol) as f32 * INV127);
            }
        }
        engine.render(&mut l[..ln], &mut r[..ln]);
        for j in 0..ln {
            out[2 * (n0 + j)] = l[j];
            out[2 * (n0 + j) + 1] = r[j];
        }
        n0 += ln;
    }
    out
}

/// Drumaxx as a real `Instrument` (the wrapper over [`Engine`]).
pub struct DrumaxxInstrument {
    engine: Engine,
    state: Vec<u8>,
    rate: f64,
    channel_vol: f64,
    channel_pan: f64,
    pitch_cents: f32,
    next_cents: f32,
    next_pan: f32,
    key_cents: [f64; 128],
    key_down: [bool; 128],
    key_slide: [HostSlide; 128],
    live: LiveChannelPitch,
    note_pan: [f32; 128],
    note_played: [bool; 128],
    identity: NoteIdentity,
    buf_l: [f32; 512],
    buf_r: [f32; 512],
}

impl DrumaxxInstrument {
    pub fn new() -> Self {
        Self {
            engine: Engine::new(),
            state: Vec::new(),
            rate: 44100.0,
            channel_vol: 1.0,
            channel_pan: 0.0,
            pitch_cents: 0.0,
            next_cents: 0.0,
            next_pan: 0.0,
            key_cents: [0.0; 128],
            key_down: [false; 128],
            key_slide: std::array::from_fn(|_| HostSlide::default()),
            live: LiveChannelPitch::default(),
            note_pan: [0.0; 128],
            note_played: [false; 128],
            identity: NoteIdentity::default(),
            buf_l: [0.0; 512],
            buf_r: [0.0; 512],
        }
    }

    fn settle(&mut self) {
        // FL renders the plugin from the moment it is loaded: its output gain has long reached the master level.
        // (round 169l: where FL's float glide from 0 comes to rest, a few ulps short of the target)
        let t = (self.engine.level * 1.0f32) * 0.5f32;
        let mut g = 0.0f32;
        for _ in 0..(1 << 20) {
            let next = (t - g) * 0.005f32 + g;
            if next == g {
                break;
            }
            g = next;
        }
        self.engine.out_g[0] = g;
        self.engine.out_g[1] = g;
    }

    fn key_levels(&mut self, k: usize) {
        let p = ((self.note_pan[k] as f64) + self.channel_pan).clamp(-1.0, 1.0);
        let t = (1.0 + p) * 0.78539816339744828f64; // pi/4
        self.engine.key_l[k] = (t.cos() * self.channel_vol) as f32;
        self.engine.key_r[k] = (t.sin() * self.channel_vol) as f32;
    }

    fn load_state(&mut self, state: &[u8]) {
        if state == self.state.as_slice() {
            return;
        }
        let mut kit = Kit::default();
        if !parse_state(state, &mut kit) {
            return;
        }
        self.state = state.to_vec();
        self.engine.load(kit);
        self.settle();
    }
}

impl Default for DrumaxxInstrument {
    fn default() -> Self {
        Self::new()
    }
}

impl Instrument for DrumaxxInstrument {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate;
        self.engine.set_rate(sample_rate as f32);
        self.settle();
    }

    fn configure(&mut self, channel: &lynx_core::song::ChannelDef, _bpm: f64) {
        self.pitch_cents = channel.sampler.pitch * 100.0;
        self.load_state(channel.plugin_state.as_slice());
    }

    fn set_next_note_expression(&mut self, pan: f32, cents: f32, _porta: bool) {
        self.next_pan = pan;
        self.next_cents = cents;
    }

    fn set_parameter(&mut self, index: i32, value: f32) {
        let r = drumranges::drumaxx(index);
        if r.valid && value.is_finite() {
            self.engine.set_param(index, r.raw(value));
        }
    }

    fn note_on(&mut self, key: i32, velocity: f32) {
        let k = key.clamp(0, 127) as usize;
        let vel = (velocity as f64).clamp(0.0, 1.0);
        let init_vol = (11.0f64.powf(1.28 * vel) - 1.0) / 10.0;
        self.note_pan[k] = self.next_pan;
        self.note_played[k] = true;
        self.key_levels(k);
        let knob = self.pitch_cents;
        self.key_cents[k] = knob as f64 + self.next_cents as f64;
        self.key_down[k] = true;
        self.key_slide[k] = HostSlide::default();
        self.key_slide[k].anchor(self.live.reference(knob), 1.0);
        self.engine.key_pitch[k] = (self.key_cents[k] / 100.0) as f32;
        self.engine.note_on(k as i32, midi_velocity(init_vol) as f32 * INV127);
        self.next_cents = 0.0;
        self.next_pan = 0.0;
    }

    fn note_off(&mut self, key: i32) {
        if (0..128).contains(&key) {
            self.key_down[key as usize] = false;
        }
    }

    fn all_notes_off(&mut self) {}

    fn follows_channel_porta(&self) -> bool {
        true
    }

    fn slide_to(&mut self, key: i32, cents: f32, samples: f32) {
        let to = 100.0 * (key.clamp(0, 127) - 60) as f64 + self.pitch_cents as f64 + cents as f64;
        for k in 0..128usize {
            if self.key_down[k] {
                let from = 100.0 * (k as i32 - 60) as f64 + self.key_cents[k];
                self.key_slide[k].start((to - from) as f32, samples);
            }
        }
    }

    fn set_channel_pitch_now(&mut self, knob: f32, rest: f32) {
        self.live.set(knob, rest);
        let now = self.live.now();
        for sl in &mut self.key_slide {
            sl.follow(now);
        }
    }

    fn idle(&self) -> bool {
        self.engine.pads.iter().all(|d| !d.active)
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32) {
        let vol = (((gain_left as f64) * (gain_left as f64) + (gain_right as f64) * (gain_right as f64)) * 0.5).sqrt();
        let mut pan = if vol > 0.0 {
            (gain_right as f64).atan2(gain_left as f64) * (4.0 / std::f64::consts::PI) - 1.0
        } else {
            0.0
        };
        if pan.abs() < 1e-9 {
            pan = 0.0;
        }
        if vol != self.channel_vol || pan != self.channel_pan {
            self.channel_vol = vol;
            self.channel_pan = pan;
            for k in 0..128usize {
                if self.note_played[k] {
                    self.key_levels(k);
                }
            }
        }
        for k in 0..128usize {
            if self.key_slide[k].moving() {
                self.key_slide[k].advance_first(n as f32);
                self.engine.key_pitch[k] = ((self.key_cents[k] + self.key_slide[k].cents as f64) / 100.0) as f32;
            }
        }
        let mut done = 0usize;
        while done < n {
            let m = (n - done).min(512);
            self.engine.render(&mut self.buf_l[..m], &mut self.buf_r[..m]);
            for j in 0..m {
                left[done + j] += self.buf_l[j];
                right[done + j] += self.buf_r[j];
            }
            done += m;
        }
    }

    fn note_identity(&self) -> &NoteIdentity {
        &self.identity
    }

    fn note_identity_mut(&mut self) -> &mut NoteIdentity {
        &mut self.identity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The smallest readable state: "SSLF", size, the DMS3 tag, a 256-byte kit name, the 720 parameters and the
    /// pattern / pad-name / cut-group blocks.
    fn make_state(name: &str) -> Vec<u8> {
        let size = 4 + 0x100 + 4 * PARAM_COUNT + PAD_COUNT * 0x402 + 0x800 + PAD_COUNT;
        let mut s = Vec::with_capacity(8 + size);
        s.extend_from_slice(b"SSLF");
        s.extend_from_slice(&(size as u32).to_le_bytes());
        s.extend_from_slice(&0x444d5333u32.to_le_bytes());
        let mut n = [0u8; 0x100];
        n[..name.len()].copy_from_slice(name.as_bytes());
        s.extend_from_slice(&n);
        for i in 0..PARAM_COUNT {
            s.extend_from_slice(&(i as f32).to_le_bytes());
        }
        s.resize(8 + size, 0);
        s
    }

    #[test]
    fn reads_the_kit_name_and_parameters() {
        let s = make_state("Default Kit");
        assert!(state_usable(&s));
        assert_eq!(kit_name(&s), "Default Kit");
        assert_eq!(param(&s, 0), 0.0);
        assert_eq!(param(&s, 44), 44.0);
        assert_eq!(param(&s, 719), 719.0);
        assert!(param(&s, 720).is_nan());
        assert!(param(&s, -1).is_nan());
    }

    #[test]
    fn writes_a_parameter() {
        let mut s = make_state("Kit");
        set_param(&mut s, 44 * 3, 1.0); // pad 3's volume
        set_param(&mut s, 44 * 3 + 2, 0.0); // not muted
        set_param(&mut s, 44 * 3 + 4, 36.0); // pad 3's key
        assert_eq!(param(&s, 44 * 3 + 4), 36.0);
        // the pad keys of the kit, as the C++ test helper collects them
        let keys: Vec<i32> = (0..16)
            .filter(|&k| param(&s, 44 * k) > 0.0 && param(&s, 44 * k + 2) == 0.0 && param(&s, 44 * k + 4) > 0.0)
            .map(|k| param(&s, 44 * k + 4) as i32)
            .collect();
        assert!(keys.contains(&36));
    }

    #[test]
    fn reads_a_pad_name() {
        let mut s = make_state("Kit");
        let at = 8 + 0x104 + 4 * PARAM_COUNT + PAD_COUNT * 0x402 + 128 * 2;
        s[at..at + 4].copy_from_slice(b"Snar");
        assert_eq!(pad_name(&s, 2), "Snar");
        assert!(pad_name(&s, 16).is_empty());
    }

    #[test]
    fn rejects_a_bad_state() {
        assert!(!state_usable(b""));
        assert!(!state_usable(b"NOPE"));
        let mut s = make_state("Kit");
        s[0] = b'X';
        assert!(!state_usable(&s));
        assert!(kit_name(&s).is_empty());
        let mut s = make_state("Kit");
        s[8] = 0; // a tag the loader does not know
        s[9] = 0;
        assert!(!state_usable(&s));
    }

    #[test]
    fn version_three_rescales_eg_retrig() {
        let mut s = make_state("Kit");
        // pad 0's EG retrig parameter (index 6) = 0.9 → ×1/3 = 0.3
        let o = 8 + 4 + 0x100 + 4 * 6;
        s[o..o + 4].copy_from_slice(&0.9f32.to_le_bytes());
        let mut k = Kit::default();
        assert!(parse_state(&s, &mut k));
        assert!((k.p[6] - 0.3).abs() < 1e-6);
    }

    /// A state with one playable pad (index 0, key 36) and a sane master section.
    fn play_state() -> Vec<u8> {
        let mut s = make_state("Kit");
        let set = |s: &mut Vec<u8>, pad: usize, j: i64, v: f32| set_param(s, (44 * pad) as i64 + j, v);
        for pad in 0..16 {
            set(&mut s, pad, 0, 0.0); // volume 0 (silent spare pads)
            set(&mut s, pad, 2, 0.0); // not muted
            set(&mut s, pad, 3, 0.0); // not soloed
            set(&mut s, pad, 4, 0.0);
        }
        set(&mut s, 0, 0, 0.5);
        set(&mut s, 0, 1, 0.5);
        set(&mut s, 0, 2, 0.0);
        set(&mut s, 0, 4, 36.0);
        set(&mut s, 0, 7, 0.5);
        set(&mut s, 0, 8, 0.5);
        set(&mut s, 0, 9, 0.5);
        set(&mut s, 0, 11, 0.5);
        set(&mut s, 0, 12, 0.5);
        set(&mut s, 0, 13, 0.5);
        set(&mut s, 0, 14, 0.5);
        set(&mut s, 0, 15, 0.5);
        set(&mut s, 0, 16, 0.5);
        set(&mut s, 0, 17, 0.5);
        set(&mut s, 0, 20, 0.5);
        set(&mut s, 0, 21, 0.5);
        set(&mut s, 0, 22, 0.5); // SOF on
        set_param(&mut s, 0x2c1, 0.5); // master level
        set_param(&mut s, 0x2c3, 1.0); // EQ on
        for b in 0..8 {
            set_param(&mut s, 0x2c4 + b, 0.5);
        }
        set_param(&mut s, 0x2cc, 1.0); // limiter on
        set_param(&mut s, 0x2cd, 0.5);
        set_param(&mut s, 0x2ce, 0.5);
        s
    }

    /// The C++ test's own deterministic 16-pad kit (tests.cpp `drumaxxTestState`): LCG-chosen parameters.
    fn drumaxx_test_state(eq: bool) -> Vec<u8> {
        let mut s: u32 = 20261015;
        let mut u = || {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            ((s >> 8) as f64 * (1.0 / 16777216.0)) as f32
        };
        let mul = |a: f32, b: f32| a * b; // (a product rounded on its own: no fused multiply-add)
        const TARGETS: [i32; 7] = [0, 9, 10, 16, 21, 23, 26];
        let mut p = [0.0f32; 720];
        for k in 0..16 {
            for i in 0..44 {
                let mut v = u();
                if i == 0 {
                    v = 0.5 + mul(v, 0.5);
                } else if (7..=18).contains(&i) || (20..=34).contains(&i) {
                    v = 0.2 + mul(v, 0.6);
                } else if i == 2 || i == 3 {
                    v = 0.0;
                } else if i == 4 {
                    v = (36 + k) as f32;
                } else if i == 5 {
                    v = if v < 0.5 { 0.0 } else { 1.0 };
                } else if i == 6 {
                    v = (v * 4.0) as i32 as f32;
                } else if (35..=38).contains(&i) {
                    v = TARGETS[(v * 7.0) as usize] as f32;
                }
                p[44 * k + i] = v;
            }
        }
        for i in 0..16 {
            let mut v = u();
            if i == 1 {
                v = 0.3 + mul(v, 0.4);
            } else if i == 3 {
                v = if eq { 1.0 } else { 0.0 };
            } else if (4..=11).contains(&i) {
                v = 0.35 + mul(v, 0.3);
            } else if i == 12 {
                v = 1.0;
            } else if i == 13 {
                v = v * 0.1;
            } else if i == 0 || i == 15 {
                v = 0.0;
            }
            p[704 + i] = v;
        }
        let mut b = Vec::new();
        let put32 = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
        b.extend_from_slice(b"SSLF");
        put32(&mut b, 21636);
        put32(&mut b, 0x444d5333); // engine stream version 3
        let name = b"LYNX test kit";
        b.extend_from_slice(name);
        b.resize(b.len() + 256 - name.len(), 0);
        for v in p {
            b.extend_from_slice(&v.to_le_bytes());
        }
        for _ in 0..16 {
            b.resize(b.len() + 0x400, 0);
            b.push(100);
            b.push(100); // pattern length, trigger key
        }
        b.resize(b.len() + 0x800, 0);
        for k in 0..16 {
            b.push(if (2..=4).contains(&k) { 1 } else { 0 }); // pads 3…5 in cut group 1
        }
        b.resize(b.len() + 16, 0); // every pad on the master
        b
    }

    #[test]
    fn drumaxx_engine_from_the_cpp_reference() {
        // Port of tests/tests.cpp TEST (drumaxx_engine)'s goldens: LYNX's renders, bit-identical to
        // Drumaxx_x64.dll + engine_x64.dll driven by the round-67 harness.
        let st = drumaxx_test_state(true);
        assert_eq!(st.len(), 21644);
        let mut kit = Kit::default();
        assert!(parse_state(&st, &mut kit));
        assert_eq!(kit.name, "LYNX test kit");
        assert_eq!(param(&st, 4), 36.0);
        assert_eq!(param(&st, 44 * 15 + 4), 51.0);
        assert_eq!(param(&st, 0x2c3), 1.0);
        let mut edited = st.clone();
        set_param(&mut edited, 0x2c1, 0.25);
        assert_eq!(param(&edited, 0x2c1), 0.25);
        assert!(param(&edited, 720).is_nan());
        let mut bad = st.clone();
        bad[8] = b'X';
        let mut k2 = Kit::default();
        assert!(!parse_state(&bad, &mut k2));
        assert!(param(&bad, 0).is_nan());

        struct Golden {
            eq: bool,
            fs: i32,
            block: usize,
            notes: Vec<RefNote>,
            el: f64,
            er: f64,
            at: [(usize, f32, f32); 6],
        }
        let n = |start: i32, key: i32, init_vol: f64, final_vol: f64, pitch_offset: f64| RefNote {
            start,
            key,
            init_vol,
            final_vol,
            pitch_offset,
        };
        let check = |g: &Golden| {
            let y = render_reference(&drumaxx_test_state(g.eq), &g.notes, g.fs as f64, 20000, g.block);
            assert_eq!(y.len(), 2 * 20000);
            let (mut el, mut er) = (0.0f64, 0.0f64);
            for i in (0..y.len()).step_by(2) {
                el += (y[i] as f64) * (y[i] as f64);
                er += (y[i + 1] as f64) * (y[i + 1] as f64);
            }
            assert!((el - g.el).abs() <= 1e-6 * g.el, "left energy {el} not {}", g.el);
            assert!((er - g.er).abs() <= 1e-6 * g.er, "right energy {er} not {}", g.er);
            for &(i, l, r) in &g.at {
                assert!(
                    (y[2 * i] - l).abs() <= 1e-6 * 1e-16f32.max(l.abs()),
                    "left[{i}] = {} not {l}",
                    y[2 * i]
                );
                assert!(
                    (y[2 * i + 1] - r).abs() <= 1e-6 * 1e-16f32.max(r.abs()),
                    "right[{i}] = {} not {r}",
                    y[2 * i + 1]
                );
            }
        };
        // master EQ and limiter on: velocities, Final.Vol, pitch offsets, the cut group (pads 3…5)
        check(&Golden {
            eq: true,
            fs: 44100,
            block: 512,
            notes: vec![
                n(0, 36, 1.0, 1.0, 0.0),
                n(1500, 38, 0.7, 0.8, 0.0),
                n(3000, 37, 0.5, 1.0, -120.0),
                n(4000, 38, 1.0, 1.0, 0.0),
                n(5200, 42, 0.9, 1.0, 0.0),
                n(6000, 43, 0.6, 1.0, 35.0),
                n(7000, 44, 1.0, 0.5, 0.0),
                n(9000, 40, 0.8, 1.0, 0.0),
                n(11000, 45, 1.0, 1.0, 250.0),
                n(12500, 48, 0.4, 1.0, 0.0),
                n(14000, 51, 1.0, 1.0, 0.0),
                n(15000, 39, 1.0, 0.7, -40.0),
            ],
            el: 2698.372377185949,
            er: 3678.285731410973,
            at: [
                (100, 0.0, 0.0),
                (1000, -0.0034233136102557182, -0.005708245560526848),
                (2500, -0.41297006607055664, -0.0276018138974905),
                (4000, -0.04906991869211197, -0.7206904292106628),
                (7777, 0.7544509172439575, 0.7584841847419739),
                (15000, -0.13438990712165833, -0.6798369884490967),
            ],
        });
        // EQ off, 48 kHz in 333-sample blocks, two pads on the same sample
        check(&Golden {
            eq: false,
            fs: 48000,
            block: 333,
            notes: vec![
                n(0, 46, 1.0, 1.0, 0.0),
                n(800, 47, 0.9, 1.0, 0.0),
                n(2600, 41, 1.0, 1.0, -300.0),
                n(5000, 49, 0.75, 1.0, 0.0),
                n(7000, 50, 1.0, 0.9, 77.0),
                n(9000, 36, 1.0, 1.0, 0.0),
                n(9001, 42, 1.0, 1.0, 0.0),
                n(13000, 43, 0.3, 1.0, 0.0),
            ],
            el: 2241.008810618806,
            er: 1814.5219804412964,
            at: [
                (100, 0.0, 0.0),
                (1000, -0.32539352774620056, -0.7439078688621521),
                (2500, -0.1711389720439911, -0.39125433564186096),
                (4000, 0.15524788200855255, 0.3445436358451843),
                (7777, 0.5472834706306458, 0.08737402409315109),
                (15000, -0.03079034946858883, -0.06140122935175896),
            ],
        });
        // 96 kHz in 64-sample blocks, an octave down
        check(&Golden {
            eq: true,
            fs: 96000,
            block: 64,
            notes: vec![
                n(0, 36, 1.0, 1.0, 0.0),
                n(500, 44, 1.0, 1.0, 0.0),
                n(1000, 38, 0.85, 1.0, 12.0),
                n(6000, 37, 1.0, 1.0, 0.0),
                n(10000, 51, 1.0, 1.0, -1200.0),
            ],
            el: 3522.8420617665834,
            er: 5746.555795626526,
            at: [
                (100, 0.0, 0.0),
                (1000, -0.04133236035704613, -0.09954667836427689),
                (2500, 0.2800408899784088, -0.9350972175598145),
                (4000, 0.9537044167518616, 0.8892703056335449),
                (7777, 0.8376388549804688, -0.14166420698165894),
                (15000, -0.05926012247800827, -0.5840796828269958),
            ],
        });
    }

    #[test]
    fn drumaxx_instrument_from_the_cpp_reference() {
        // Port of tests/tests.cpp TEST (drumaxx_engine)'s instrument part: a pad sounds on its key and
        // dies away; keys without a pad stay silent.
        use lynx_core::cowvector::CowVector;
        use lynx_core::song::ChannelDef;
        let st = drumaxx_test_state(true);
        let mut inst = DrumaxxInstrument::new();
        let mut def = ChannelDef::default();
        def.plugin_state = CowVector::from_vec(st);
        inst.configure(&def, 140.0);
        inst.prepare(44100.0);
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        inst.note_on(90, 1.0);
        inst.render(&mut l, &mut r, 512, 1.0, 1.0);
        assert!(inst.idle() && l.iter().all(|&v| v == 0.0));
        inst.note_on(36, 0.8);
        inst.render(&mut l, &mut r, 512, 1.0, 1.0);
        let e: f64 = l.iter().map(|&v| (v as f64) * (v as f64)).sum();
        assert!(!inst.idle() && e > 1e-3, "energy {e}");
        for _ in 0..200 {
            if inst.idle() {
                break;
            }
            inst.render(&mut l, &mut r, 512, 1.0, 1.0);
        }
        assert!(inst.idle());
    }

    #[test]
    fn crt_math_matches_the_library() {
        assert_eq!(crt_powf(10.0, 0.0), 1.0);
        assert_eq!(crt_powf(7.0, 1.0), 7.0);
        assert!((crt_powf(2.0, 0.5) - std::f32::consts::SQRT_2).abs() < 1e-6);
        assert!((crt_powf(10.0, 0.8) - 10.0f32.powf(0.8)).abs() < 1e-5);
        assert!((crt_powf(0.5, 0.3) - 0.5f32.powf(0.3)).abs() < 1e-6);
        assert!((crt_sinf(std::f32::consts::PI / 2.0) - 1.0).abs() < 1e-6);
        assert!((crt_cosf(1.0) - 1.0f32.cos()).abs() < 1e-6);
        assert!((crt_sinf(-2.0) - (-2.0f32).sin()).abs() < 1e-6);
        assert!((vector_sin(1.0) - 1.0f32.sin()).abs() < 1e-5);
        assert_eq!(midi_velocity(1.0), 100);
        assert_eq!(midi_velocity(2.0), 127);
        assert_eq!(midi_velocity(0.0), 0);
    }

    #[test]
    fn a_hit_renders_and_the_pad_finishes() {
        let s = play_state();
        let out = render_reference(&s, &[RefNote::default()], 48000.0, 48000, 512);
        assert_eq!(out.len(), 96000);
        assert!(out.iter().all(|v| v.is_finite()));
        let head = out[..2 * 4800].iter().fold(0.0f32, |m, &v| m.max(v.abs()));
        let tail = out[2 * 47000..].iter().fold(0.0f32, |m, &v| m.max(v.abs()));
        assert!(head > 1e-4, "head {head}");
        assert!(tail < head, "tail {tail} head {head}");
        assert!(tail < 1e-3, "tail {tail}");
        // a different pitch renders differently
        let up = render_reference(&s, &[RefNote { pitch_offset: 1200.0, ..Default::default() }], 48000.0, 4800, 512);
        assert_ne!(out[..9600], up[..]);
        // starting mid-block still renders from the note on
        let late = render_reference(&s, &[RefNote { start: 100, ..Default::default() }], 48000.0, 4800, 512);
        assert!(late[..200].iter().all(|&v| v == 0.0));
        assert!(late[200..].iter().any(|&v| v != 0.0));
    }

    #[test]
    fn silent_and_unusable_states_render_nothing() {
        let mut s = play_state();
        set_param(&mut s, 0, 0.0); // pad 0 volume 0: tL = tR = 0
        let out = render_reference(&s, &[RefNote::default()], 48000.0, 4800, 512);
        assert!(out.iter().all(|&v| v == 0.0));
        assert!(render_reference(b"NOPE", &[RefNote::default()], 48000.0, 4800, 512).is_empty());
        assert!(render_reference(&play_state(), &[RefNote::default()], 48000.0, 0, 512).is_empty());
    }

    #[test]
    fn cut_group_chokes_the_other_pad() {
        let mut s = play_state();
        // pad 1 on the same key, same cut group (byte 0 of the group block)
        set_param(&mut s, 44, 0.5);
        set_param(&mut s, 44 + 4, 36.0);
        let at = 8 + 0x104 + 4 * PARAM_COUNT + PAD_COUNT * 0x402 + 0x800;
        s[at] = 7;
        s[at + 1] = 7;
        let mut kit = Kit::default();
        assert!(parse_state(&s, &mut kit));
        let mut e = Engine::new();
        e.load(kit);
        e.set_rate(48000.0);
        e.key_l[36] = 1.0;
        e.key_r[36] = 1.0;
        e.note_on(36, 1.0);
        assert!(e.pads[0].active && e.pads[1].active);
        assert!(e.pads[0].choked, "pad 0 choked by pad 1's trigger");
        assert!(!e.pads[1].choked);
        // velocity 0 is a note-off: nothing triggers
        let mut e2 = Engine::new();
        e2.load(e.kit.clone());
        e2.note_on(36, 0.0);
        assert!(e2.pads.iter().all(|p| !p.active));
    }

    #[test]
    fn the_master_limiter_bounds_the_output() {
        let out = render_reference(&play_state(), &[RefNote::default()], 48000.0, 48000, 512);
        let peak = out.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
        assert!(peak < 2.0, "peak {peak}");
        assert!(peak > 1e-3);
    }
}
