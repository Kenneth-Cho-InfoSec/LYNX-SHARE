//! Port of `src/core/HarmlessFx.h` and `src/core/HarmlessFx.cpp`.
//!
//! Shared effects rack for Harmless, Harmor, Ogun (reverb/chorus/delay), and the standalone Maximus
//! dynamics processor (`MaximusPreset`, `MaximusProcessor`, `Rack`, `HarmorRack`).

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

use crate::plate_reverb::PlateReverb;

const PI: f64 = 3.141592653589793;
const LN2: f64 = 0.6931471805599453;
const FLUSH_LEVEL: f32 = 5.960464477539063e-08; // 2^-24: FL's denormal guard
const RAMP_EPS: f32 = 5.960464477539063e-08;

#[inline]
fn ln001() -> f64 {
    0.01f64.ln()
}

#[inline]
fn f32_v(x: f64) -> f32 {
    x as f32
}

#[inline]
fn rint(x: f64) -> f64 {
    x.round_ties_even()
}

#[inline]
fn flush_state(v: f64) -> f64 {
    if v.abs() < FLUSH_LEVEL as f64 {
        0.0
    } else {
        v
    }
}

/// (11^x - 1)/10, exactly 1 at x = 1
#[inline]
fn g11(x: f32) -> f32 {
    if x == 1.0f32 {
        return 1.0f32;
    }
    let ln11 = (11.0f64.ln() as f32) as f64;
    f32_v(((x as f64 * ln11).exp() - 1.0) * (0.1f32 as f64))
}

/// 1 - (5^x - 1)/4 (chorus dry and wet gains)
#[inline]
fn g5(x: f32) -> f32 {
    let f = f32_v((x as f64 * 5.0f64.ln()).exp() - 1.0);
    f32_v(1.0 - (f as f64) * 0.25)
}

#[derive(Clone, Copy, Debug, Default)]
struct Ramp {
    start: f64,
    step: f64,
    end: f64,
}

fn ramp(cur: f64, target: f64, n: i32, max_step: f64) -> Ramp {
    let d = f32_v(target - cur) as f64;
    if d == 0.0 {
        return Ramp { start: cur, step: 0.0, end: cur };
    }
    let mut step = f32_v(d / (n as f64)) as f64;
    let mut end = target;
    if step.abs() > max_step {
        step = max_step.copysign(step);
        end = f32_v(cur + step * (n as f64)) as f64;
    }
    Ramp { start: cur, step, end }
}

#[inline]
fn i32_at(d: &[u8], at: usize) -> i32 {
    if at + 4 <= d.len() {
        i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
    } else {
        0
    }
}

#[inline]
fn f32_at(d: &[u8], at: usize) -> f32 {
    if at + 4 <= d.len() {
        f32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
    } else {
        0.0
    }
}

#[inline]
fn f64_at(d: &[u8], at: usize) -> f64 {
    if at + 8 <= d.len() {
        f64::from_le_bytes([
            d[at],
            d[at + 1],
            d[at + 2],
            d[at + 3],
            d[at + 4],
            d[at + 5],
            d[at + 6],
            d[at + 7],
        ])
    } else {
        0.0
    }
}

// =================================================================================================================
// Maximus (REA_rodada36 §2)
// =================================================================================================================

#[inline]
fn tms(v: i32) -> f64 {
    let x = ((v as f32) * 0.0001f32) as f64;
    f32_v((x * 501.0f64.ln()).exp() - 1.0) as f64
}

#[inline]
fn l7(v: i32) -> f32 {
    let x = (v as f32) * 0.001f32;
    if x == 1.0f32 {
        return 1.0f32;
    }
    let ln7 = 7.0f64.ln() as f32;
    f32_v((((x * ln7) as f64).exp() - 1.0) * ((1.0f32 / 6.0f32) as f64))
}

#[inline]
fn coef_for(n: f64) -> f64 {
    if n > 0.0 {
        (ln001() / n.max(1.0)).exp()
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MaximusBuild {
    Shared,
    Soundgoodizer,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MaximusCurvePoint {
    pub dx: f64,
    pub y: f32,
    pub tension: f32,
    pub point_type: u8,
}

#[derive(Clone, Copy, Debug, Default)]
struct Point {
    dx: f64,
    y: f32,
    tension: f32,
    q: f32,
    b: f32,
    c: f32,
    point_type: i32,
    sign: i32,
}

struct Curve {
    p: Vec<Point>,
    idx: usize,
    t: f64,
    rate: f64,
    y0: f64,
    dy: f64,
}

impl Curve {
    fn new(p: Vec<Point>) -> Self {
        Self { p, idx: 0, t: 0.0, rate: 0.0, y0: 0.0, dy: 0.0 }
    }

    fn supported(&self) -> bool {
        if self.p.is_empty() {
            return false;
        }
        for pt in self.p.iter().skip(1) {
            if pt.point_type != 0 && pt.point_type != 7 {
                return false;
            }
        }
        true
    }

    fn start(&mut self) {
        self.idx = 0;
        self.y0 = self.p[0].y as f64;
        self.dy = 0.0;
        if self.p[0].dx == 0.0 {
            self.rate = 1.0;
            self.t = 1.0;
        } else {
            self.rate = 1.0 / self.p[0].dx;
            self.t = 0.0;
        }
    }

    fn step(&mut self, dx: f64) -> f64 {
        let n = self.p.len();
        self.t += dx * self.rate;
        while self.t >= 1.0 {
            let old = self.idx;
            self.t = if self.rate == 0.0 { dx } else { (self.t - 1.0) / self.rate };
            self.y0 = self.p[self.idx].y as f64;
            if self.idx + 1 < n {
                self.idx += 1;
            }
            self.dy = (self.p[self.idx].y as f64) - self.y0;
            if old == self.idx {
                self.t = 0.0;
                self.rate = 0.0;
            } else {
                let d = self.p[self.idx].dx;
                if d <= 0.0 {
                    self.rate = 1.0;
                    self.t += 1.0;
                } else {
                    self.rate = 1.0 / d;
                    self.t *= self.rate;
                }
            }
        }
        let mut s = self.t;
        let pt = &self.p[self.idx];
        if pt.sign != 2 {
            if pt.point_type == 0 {
                if pt.q > 0.0f32 {
                    s = 1.0 - (((1.0 - s) * (pt.c as f64)).exp() - 1.0) * (pt.b as f64);
                } else if pt.q < 0.0f32 {
                    s = ((s * (pt.c as f64)).exp() - 1.0) * (pt.b as f64);
                }
            } else {
                let u = if pt.sign > 0 { 1.0 - s } else { s };
                let u3 = u * u * u;
                s = s - (u3 * u3 - u) * (pt.tension as f64);
            }
        }
        self.y0 + s * self.dy
    }
}

#[derive(Clone, Debug)]
pub struct MaximusBandPreset {
    pub gain: Vec<f32>,
    pub size: usize,
    pub end: f64,
    pub peak: f64,
    pub sat: Vec<f32>,
    pub sat_out: f32,
    pub sat_in: f32,
    pub sat_b: i32,
    pub sat_t: f32,
    pub sat_r: f32,
    pub sat_k: f32,
    pub mode: i32,
    pub rms: bool,
    pub pre: f32,
    pub post: f32,
    pub g20: f32,
    pub matrix: [f32; 4],
}

impl Default for MaximusBandPreset {
    fn default() -> Self {
        Self {
            gain: Vec::new(),
            size: 0,
            end: 0.0,
            peak: 1.0,
            sat: Vec::new(),
            sat_out: 0.0,
            sat_in: 0.0,
            sat_b: 0,
            sat_t: 0.0,
            sat_r: 1.0,
            sat_k: 1.0,
            mode: 3,
            rms: false,
            pre: 1.0,
            post: 1.0,
            g20: 1.0,
            matrix: [1.0, 1.0, 0.0, 0.0],
        }
    }
}

#[derive(Clone, Debug)]
pub struct MaximusPreset {
    pub p: [i32; 59],
    pub oversampling: i32,
    pub scale: f32,
    pub band: [MaximusBandPreset; 4],
    pub valid: bool,
    pub legacy_fir: bool,
    pub linear_phase_split: bool,
    pub build: MaximusBuild,
}

impl Default for MaximusPreset {
    fn default() -> Self {
        Self {
            p: [0; 59],
            oversampling: 0,
            scale: 0.975,
            band: std::array::from_fn(|_| MaximusBandPreset::default()),
            valid: false,
            legacy_fir: false,
            linear_phase_split: false,
            build: MaximusBuild::Shared,
        }
    }
}

fn make_point(dx: f64, y: f64, ten: f32, point_type: i32, first: bool) -> Point {
    let mut pt = Point {
        dx: if dx.is_finite() && dx > 0.0 { dx } else { 0.0 },
        y: if y.is_finite() { y as f32 } else { 0.0 },
        tension: if ten.is_finite() { ten } else { 0.0 },
        q: 0.0,
        b: 0.0,
        c: 0.0,
        point_type,
        sign: 0,
    };
    pt.sign = if pt.tension == 0.0 {
        0
    } else if pt.tension < 0.0 {
        -1
    } else {
        1
    };
    if !first {
        if pt.point_type < 2 {
            let mut q = f32_v(((pt.tension.abs() as f64) * 1000001.0f64.ln()).exp() - 1.0);
            if pt.tension < 0.0 {
                q = -q;
            }
            pt.q = q;
            if q != 0.0 {
                pt.b = f32_v(1.0 / (q.abs() as f64));
                pt.c = f32_v(((q.abs() as f64) + 1.0).ln());
            }
        }
        if (pt.point_type == 0 || pt.point_type == 7) && pt.tension == 0.0 {
            pt.sign = 2;
        }
    }
    pt
}

fn read_curve(d: &[u8], pos: &mut usize, ok: &mut bool) -> Vec<Point> {
    let mut pts = Vec::new();
    let n = i32_at(d, *pos + 8);
    if n < 1 || n > 4096 || *pos + 12 + 24 * (n as usize) + 20 > d.len() {
        *ok = false;
        return pts;
    }
    for k in 0..n as usize {
        let at = *pos + 12 + 24 * k;
        let dx = f64_at(d, at);
        let y = f64_at(d, at + 8);
        let ten = f32_at(d, at + 16);
        let ty = d[at + 20] as i32;
        pts.push(make_point(dx, y, ten, ty, k == 0));
    }
    *pos += 12 + 24 * (n as usize) + 20;
    pts
}

fn build_gain_table(curve: &mut Curve, scale: f32, b: &mut MaximusBandPreset, soundgoodizer: bool) {
    if soundgoodizer {
        curve.start();
        b.gain.assign_zeros(32770);
        let dv9 = 0.5 / 3.0f64.ln();
        let dv10 = 3.0f64.ln() * 2.0;
        let half = 0.48750001192092896f64;
        let mut prev = 0.0f64;
        let mut out;
        let mut mx = 0.0f64;
        let mut last = 0.0f64;
        let mut last_ok = 0usize;
        for i in 0..32769 {
            let lv = (i.max(1)) as f64;
            let c = (lv * 0.0001220703125 * 2.0 + 1.0).ln() * dv9;
            let y = curve.step(c - prev);
            prev = c;
            out = ((y * dv10).exp() - 1.0) * half;
            let mut idx = i;
            let mut keep = out;
            if (out - 0.975).abs() < 5.960464477539063e-08 {
                out = 0.975;
                idx = last_ok;
                keep = last;
            }
            mx = mx.max(out);
            b.gain[i] = f32_v(out / (lv * 0.0001220703125));
            last_ok = idx;
            last = keep;
        }
        b.gain[last_ok + 1] = b.gain[last_ok];
        b.gain.resize(last_ok + 2, 0.0);
        b.size = last_ok;
        b.end = last;
        b.peak = mx / 0.9750000238418579;
        return;
    }
    curve.start();
    b.gain.assign_zeros(32770);
    let dv9 = 0.5 / 3.0f64.ln();
    let dv10 = 3.0f64.ln() * 2.0;
    let dv14 = (scale as f64) * 0.5;
    let mut prev = 0.0f64;
    let mut out = 0.0f64;
    let mut mx = 0.0f64;
    let mut last_ok = 0usize;
    for i in 0..32769 {
        let lv = (i.max(1)) as f64;
        let c = (lv * 0.0001220703125 * 2.0 + 1.0).ln() * dv9;
        let y = curve.step(c - prev);
        prev = c;
        out = ((y * dv10).exp() - 1.0) * dv14;
        let mut idx = i;
        if (out - (scale as f64)).abs() < 5.960464477539063e-08 {
            out = scale as f64;
            idx = last_ok;
        }
        mx = mx.max(out);
        b.gain[i] = f32_v(out / (lv * 0.0001220703125));
        last_ok = idx;
    }
    b.gain[last_ok + 1] = b.gain[last_ok];
    b.gain.resize(last_ok + 2, 0.0);
    b.size = last_ok;
    b.end = out;
    b.peak = mx / (scale as f64);
}

trait VecZeroExt {
    fn assign_zeros(&mut self, len: usize);
}

impl VecZeroExt for Vec<f32> {
    fn assign_zeros(&mut self, len: usize) {
        self.clear();
        self.resize(len, 0.0);
    }
}

fn build_saturation(thr: i32, ceil: f32, top: f64, b: &mut MaximusBandPreset, soundgoodizer: bool) {
    let thr_f = f32_v((thr as f64) * -0.1) + 1.0f32;
    let log_ratio = f32_v((thr_f as f64).ln() as f32 as f64 / 101.0f64.ln());
    let p = f32_v((20.0f32 - log_ratio * 19.0f32) as f64) as f64;
    let ip = 1.0 / p;
    let mut d = 1.0f64;
    if ceil > 0.0f32 {
        d = top / ((ceil as f64) * 65536.0);
    }
    let norm = 1.0 / ((d * 65536.0).powf(p).atan()).powf(ip);
    b.sat.assign_zeros(65538);
    for i in 0..=65536 {
        let mut v = (((i as f64) * d).powf(p).atan()).powf(ip) * norm;
        if soundgoodizer {
            let q = rint(v * 32767.0).clamp(-32767.0, 32767.0);
            b.sat[i] = q as f32;
            continue;
        }
        if v < 5.960464477539063e-08 {
            v = 0.0;
        }
        b.sat[i] = v as f32;
    }
    b.sat[65537] = b.sat[65536];
    b.sat_out = if soundgoodizer {
        f32_v((ceil as f64) * 3.0517578125e-05)
    } else {
        ceil
    };
    b.sat_in = if top > 0.0 { f32_v(1.0 / top) } else { 0.0f32 };
}

pub fn maximus_state_from_fst(b: &[u8]) -> Option<Vec<u8>> {
    if b.len() < 22 || &b[0..4] != b"FLhd" {
        return None;
    }
    let mut pos = 8 + i32_at(b, 4).max(0) as usize;
    if pos + 8 > b.len() || &b[pos..pos + 4] != b"FLdt" {
        return None;
    }
    pos += 8;
    while pos < b.len() {
        let id = b[pos];
        pos += 1;
        let len: usize;
        if id < 64 {
            len = 1;
        } else if id < 128 {
            len = 2;
        } else if id < 192 {
            len = 4;
        } else {
            let mut l = 0usize;
            let mut shift = 0u32;
            while pos < b.len() {
                let c = b[pos];
                pos += 1;
                l |= ((c & 0x7f) as usize) << shift;
                shift += 7;
                if (c & 0x80) == 0 || shift > 28 {
                    break;
                }
            }
            len = l;
        }
        if pos + len > b.len() {
            return None;
        }
        if id == 0xD5 {
            return Some(b[pos..pos + len].to_vec());
        }
        pos += len;
    }
    None
}

fn maximus_pre_v3_as_v3(d: &[u8], version: i32) -> Vec<u8> {
    let last = if version < 2 { 0xe5usize } else { 0xe6usize };
    let read = 0x18 + 0xd0 + 0x18 + last;
    if d.len() < 4 + read {
        return Vec::new();
    }
    let mut v = Vec::with_capacity(d.len() + 8);
    let header = [3u8, 0, 0, 0];
    let half = [0u8, 0x80, 0, 0];
    v.extend_from_slice(&header);
    v.extend_from_slice(&d[4..4 + 0x18]);
    v.extend_from_slice(&half);
    v.extend_from_slice(&d[4 + 0x18..4 + 0x18 + 0xd0 + 0x18]);
    v.extend_from_slice(&half);
    v.extend_from_slice(&d[4 + 0x18 + 0xd0 + 0x18..4 + 0x18 + 0xd0 + 0x18 + last]);
    if last == 0xe5 {
        v.push(0);
    }
    v.extend_from_slice(&d[4 + read..]);
    v
}

pub fn maximus_state_as_v3(d: &[u8]) -> Vec<u8> {
    let header = if d.len() >= 4 { i32_at(d, 0) as u32 } else { 0 };
    let version = if header > 0xFFFF { (header >> 16) as i32 } else { header as i32 };
    if version < 1 || version >= 3 {
        return d.to_vec();
    }
    let v = maximus_pre_v3_as_v3(d, version);
    if v.is_empty() { d.to_vec() } else { v }
}

pub fn make_maximus_preset(original: &[u8]) -> Option<Arc<MaximusPreset>> {
    make_maximus_preset_with_build(original, MaximusBuild::Shared)
}

pub fn make_maximus_preset_with_build(
    original: &[u8],
    build: MaximusBuild,
) -> Option<Arc<MaximusPreset>> {
    let mut converted = Vec::new();
    {
        let header = if original.len() >= 4 { i32_at(original, 0) as u32 } else { 0 };
        let version = if header > 0xFFFF { (header >> 16) as i32 } else { header as i32 };
        if (1..3).contains(&version) {
            converted = maximus_pre_v3_as_v3(original, version);
            if converted.is_empty() {
                return None;
            }
        }
    }
    let d: &[u8] = if converted.is_empty() { original } else { &converted };
    let sgz = build == MaximusBuild::Soundgoodizer;
    if sgz && (i32_at(d, 0) as u32) > 13 {
        return None;
    }
    if d.len() < 0x1fe + 12 {
        return None;
    }
    let mut m = MaximusPreset { build, ..Default::default() };
    let header = i32_at(d, 0) as u32;
    let version = if header > 0xFFFF { (header >> 16) as i32 } else { header as i32 };
    if version < 3 {
        return None;
    }
    let block: usize = if version >= 7 {
        0x1fa
    } else if version == 6 {
        0x1f9
    } else if version == 5 {
        0x1f5
    } else if version == 4 {
        0x1f1
    } else {
        0x1ee
    };
    if d.len() < 4 + block {
        return None;
    }
    let byte_at = |at: usize| -> i32 {
        if at < 4 + block { d[at] as i32 } else { 0 }
    };
    for i in 0..59 {
        m.p[i] = i32_at(d, 4 + 4 * i);
    }
    m.oversampling =
        byte_at(0x1f4) | (byte_at(0x1f5) << 8) | (byte_at(0x1f6) << 16) | (byte_at(0x1f7) << 24);
    if m.oversampling < 0 || m.oversampling > 1 {
        return None;
    }
    if byte_at(0x1fc) != 0 {
        return None;
    }
    m.legacy_fir = byte_at(0x1fd) != 0;
    let solo = byte_at(0x1ef) != 0;
    let solo_band = i32_at(d, 0x1e0);
    let mut pos = 4 + block;
    if version >= 14 {
        if pos + 9 + 20 > d.len() {
            return None;
        }
        if (d[pos + 8] & 0x40) != 0 {
            m.scale = 1.0f32;
        }
        m.linear_phase_split = (d[pos + 8] & 0x01) != 0;
        pos += 9 + 20;
    }
    if version >= 15 {
        pos += 4;
    }
    let mut env: [Vec<Point>; 8] = std::array::from_fn(|_| Vec::new());
    let mut ok = true;
    for e in env.iter_mut() {
        if ok {
            *e = read_curve(d, &mut pos, &mut ok);
        }
    }
    if !ok {
        return None;
    }

    let p = m.p;
    let scale = m.scale;
    for b in 0..4 {
        let q = |j: usize| -> i32 { p[13 * b + j] };
        let band = &mut m.band[b];
        let mode = q(7);
        band.pre = l7(q(8));
        band.post = l7(q(9));
        let sep = (q(10) as f32) * 0.001f32;
        if sep != 0.0f32 {
            let mut s = if sep < 0.0f32 {
                sep
            } else {
                let f = f32_v(((sep as f64) * 5.0f64.ln()).exp() - 1.0);
                f32_v((f as f64) * 0.25)
            };
            s = s.min(1.0f32);
            let h = s * 0.5f32;
            band.matrix = [1.0f32 - h, 1.0f32 - h, h, h];
        }
        let mut curve = Curve::new(std::mem::take(&mut env[2 * b]));
        if !curve.supported() {
            return None;
        }
        build_gain_table(&mut curve, scale, band, sgz);
        band.g20 = (band.pre * band.post) * band.gain[0];
        band.mode = mode;
        if solo && solo_band != 3 && (b as i32) != solo_band {
            band.mode = band.mode.max(if b == 3 { 1 } else { 2 });
        }
        band.rms = q(19) != 0;
        let thr = q(11);
        if thr < 0 {
            let top0 = if q(19) == 0 && mode < 1 { band.peak } else { 4.0 };
            let ceil = l7(q(12));
            build_saturation(thr, ceil, (top0 * (band.post as f64)).max(ceil as f64), band, sgz);
        } else if thr > 0 {
            let ceil = l7(q(12));
            band.sat_b = 1;
            band.sat_t = f32_v(((1.0f32 - (thr as f32) * 0.001f32) as f64) * (ceil as f64));
            band.sat_r = ceil - band.sat_t;
            if band.sat_r <= 0.0f32 {
                band.sat_r = 1.5258789e-05f32;
            }
            band.sat_k = 1.0f32 / band.sat_r;
        }
    }
    m.valid = true;
    Some(Arc::new(m))
}

fn maximus_envelope_span(d: &[u8], envelope: i32) -> Option<(usize, usize)> {
    if !(0..=7).contains(&envelope) || d.len() < 0x1fe + 12 {
        return None;
    }
    let header = i32_at(d, 0) as u32;
    let version = if header > 0xFFFF { (header >> 16) as i32 } else { header as i32 };
    if version < 3 {
        return None;
    }
    let block: usize = if version >= 7 {
        0x1fa
    } else if version == 6 {
        0x1f9
    } else if version == 5 {
        0x1f5
    } else if version == 4 {
        0x1f1
    } else {
        0x1ee
    };
    let mut pos = 4 + block;
    if version >= 14 {
        pos += 9 + 20;
    }
    if version >= 15 {
        pos += 4;
    }
    let mut ok = true;
    let mut start = 0;
    for _ in 0..=envelope {
        start = pos;
        let _ = read_curve(d, &mut pos, &mut ok);
        if !ok {
            return None;
        }
    }
    Some((start, pos))
}

pub fn maximus_curve(d: &[u8], envelope: i32) -> Vec<MaximusCurvePoint> {
    let mut out = Vec::new();
    let Some((start, _end)) = maximus_envelope_span(d, envelope) else {
        return out;
    };
    let n = i32_at(d, start + 8);
    for k in 0..n as usize {
        let at = start + 12 + 24 * k;
        let mut dx = f64_at(d, at);
        let y = f64_at(d, at + 8);
        let mut tension = f32_at(d, at + 16);
        let point_type = d[at + 20];
        if !dx.is_finite() || dx < 0.0 {
            dx = 0.0;
        }
        let yf = if y.is_finite() { y as f32 } else { 0.0f32 };
        if !tension.is_finite() {
            tension = 0.0f32;
        }
        out.push(MaximusCurvePoint { dx, y: yf, tension, point_type });
    }
    out
}

pub fn with_maximus_curve(
    d: &[u8],
    envelope: i32,
    points: &[MaximusCurvePoint],
) -> Vec<u8> {
    if points.is_empty() || points.len() > 4096 {
        return d.to_vec();
    }
    let Some((start, _end)) = maximus_envelope_span(d, envelope) else {
        return d.to_vec();
    };
    let n = i32_at(d, start + 8);
    let mut out = d[..start + 8].to_vec();
    out.extend_from_slice(&(points.len() as i32).to_le_bytes());

    let mut next = 0usize;
    let max_j = n.max(0) as usize;
    for (k, p) in points.iter().enumerate() {
        let mut found = None;
        for j in next..max_j {
            let rec = start + 12 + 24 * j;
            let dx = f64_at(d, rec);
            let y = f64_at(d, rec + 8);
            let ten = f32_at(d, rec + 16);
            if dx == p.dx && (y as f32) == p.y && ten == p.tension && d[rec + 20] == p.point_type {
                found = Some(rec);
                next = j + 1;
                break;
            }
        }
        if let Some(rec) = found {
            out.extend_from_slice(&d[rec..rec + 24]);
            continue;
        }
        out.extend_from_slice(&p.dx.to_le_bytes());
        out.extend_from_slice(&(p.y as f64).to_le_bytes());
        out.extend_from_slice(&p.tension.to_le_bytes());
        out.push(p.point_type);
        out.push(0);
        out.push(0);
        let mut dir: u8 = if p.tension == 0.0 {
            0
        } else if p.tension < 0.0 {
            0xff
        } else {
            1
        };
        if k > 0 && (p.point_type == 0 || p.point_type == 7) && p.tension == 0.0 {
            dir = 2;
        }
        out.push(dir);
    }
    let trailer = start + 12 + 24 * (n as usize);
    out.extend_from_slice(&d[trailer..]);
    out
}

pub fn maximus_curve_type_supported(point_type: i32) -> bool {
    point_type == 0 || point_type == 7
}

pub fn maximus_curve_shape(points: &[MaximusCurvePoint], n: i32) -> Vec<f32> {
    let mut out = Vec::new();
    if points.is_empty() || n < 1 {
        return out;
    }
    let mut pts = Vec::with_capacity(points.len());
    for (k, p) in points.iter().enumerate() {
        if k > 0 && !maximus_curve_type_supported(p.point_type as i32) {
            return out;
        }
        pts.push(make_point(p.dx, p.y as f64, p.tension, p.point_type as i32, k == 0));
    }
    let mut curve = Curve::new(pts);
    curve.start();
    out.reserve((n as usize) + 1);
    let mut prev = 0.0f64;
    for i in 0..=n {
        let x = (i as f64) / (n as f64);
        out.push(curve.step(x - prev) as f32);
        prev = x;
    }
    out
}

pub fn maximus_envelopes(d: &[u8]) -> Vec<Vec<(f64, f32)>> {
    let mut out = Vec::new();
    if d.len() < 0x1fe + 12 {
        return out;
    }
    let header = i32_at(d, 0) as u32;
    let version = if header > 0xFFFF { (header >> 16) as i32 } else { header as i32 };
    if version < 3 {
        return out;
    }
    let block: usize = if version >= 7 {
        0x1fa
    } else if version == 6 {
        0x1f9
    } else if version == 5 {
        0x1f5
    } else if version == 4 {
        0x1f1
    } else {
        0x1ee
    };
    let mut pos = 4 + block;
    if version >= 14 {
        pos += 9 + 20;
    }
    if version >= 15 {
        pos += 4;
    }
    let mut ok = true;
    for _ in 0..8 {
        if !ok {
            break;
        }
        let pts = read_curve(d, &mut pos, &mut ok);
        if !ok {
            break;
        }
        out.push(pts.into_iter().map(|p| (p.dx, p.y)).collect());
    }
    if !ok {
        out.clear();
    }
    out
}

// =================================================================================================================
// Filters, Smoothers, Windows
// =================================================================================================================

#[derive(Clone, Copy, Debug)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    s: [f64; 8], // per channel: lx1, lx2, ly1, ly2, rx1, rx2, ry1, ry2
}

impl Default for Biquad {
    fn default() -> Self {
        Self { b0: 0.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, s: [0.0; 8] }
    }
}

impl Biquad {
    fn design(&mut self, kind: i32, w: f64, alpha: f64) {
        let sn = w.sin();
        let cs = w.cos();
        let a = alpha * sn;
        let norm = 1.0 / (a + 1.0);
        self.a1 = norm * cs * -2.0;
        self.a2 = norm * (1.0 - a);
        if kind == 1 {
            self.b1 = norm * (1.0 - cs);
            self.b0 = self.b1 * 0.5;
            self.b2 = self.b0;
        } else if kind == 4 {
            self.b1 = norm * -(cs + 1.0);
            self.b0 = -self.b1 * 0.5;
            self.b2 = self.b0;
        } else {
            self.b1 = self.a1;
            self.b0 = self.a2;
            self.b2 = 1.0;
        }
    }

    fn reset(&mut self) {
        self.s = [0.0; 8];
    }

    fn process(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        let mut lx1 = self.s[0];
        let mut lx2 = self.s[1];
        let mut ly1 = self.s[2];
        let mut ly2 = self.s[3];
        let mut rx1 = self.s[4];
        let mut rx2 = self.s[5];
        let mut ry1 = self.s[6];
        let mut ry2 = self.s[7];
        for i in 0..n {
            let xl = in_l[i] as f64;
            let xr = in_r[i] as f64;
            let yl = xl * self.b0 + (((lx1 * self.b1 - ly2 * self.a2) + lx2 * self.b2) - ly1 * self.a1);
            let yr = xr * self.b0 + (((rx1 * self.b1 - ry2 * self.a2) + rx2 * self.b2) - ry1 * self.a1);
            out_l[i] = yl as f32;
            out_r[i] = yr as f32;
            lx2 = lx1;
            lx1 = xl;
            ly2 = ly1;
            ly1 = yl;
            rx2 = rx1;
            rx1 = xr;
            ry2 = ry1;
            ry1 = yr;
        }
        self.s = [
            flush_state(lx1),
            flush_state(lx2),
            flush_state(ly1),
            flush_state(ly2),
            flush_state(rx1),
            flush_state(rx2),
            flush_state(ry1),
            flush_state(ry2),
        ];
    }

    fn process_in_place(&mut self, buf_l: &mut [f32], buf_r: &mut [f32], n: usize) {
        let mut lx1 = self.s[0];
        let mut lx2 = self.s[1];
        let mut ly1 = self.s[2];
        let mut ly2 = self.s[3];
        let mut rx1 = self.s[4];
        let mut rx2 = self.s[5];
        let mut ry1 = self.s[6];
        let mut ry2 = self.s[7];
        for i in 0..n {
            let xl = buf_l[i] as f64;
            let xr = buf_r[i] as f64;
            let yl = xl * self.b0 + (((lx1 * self.b1 - ly2 * self.a2) + lx2 * self.b2) - ly1 * self.a1);
            let yr = xr * self.b0 + (((rx1 * self.b1 - ry2 * self.a2) + rx2 * self.b2) - ry1 * self.a1);
            buf_l[i] = yl as f32;
            buf_r[i] = yr as f32;
            lx2 = lx1;
            lx1 = xl;
            ly2 = ly1;
            ly1 = yl;
            rx2 = rx1;
            rx1 = xr;
            ry2 = ry1;
            ry1 = yr;
        }
        self.s = [
            flush_state(lx1),
            flush_state(lx2),
            flush_state(ly1),
            flush_state(ly2),
            flush_state(rx1),
            flush_state(rx2),
            flush_state(ry1),
            flush_state(ry2),
        ];
    }
}

fn biquad_chain(
    q: &mut [Biquad],
    in_l: &[f32],
    in_r: &[f32],
    out_l: &mut [f32],
    out_r: &mut [f32],
    n: usize,
) {
    if q.is_empty() {
        out_l[..n].copy_from_slice(&in_l[..n]);
        out_r[..n].copy_from_slice(&in_r[..n]);
        return;
    }
    for i in 0..n {
        let mut fl = in_l[i];
        let mut fr = in_r[i];
        for stage in q.iter_mut() {
            let xl = fl as f64;
            let xr = fr as f64;
            let yl = xl * stage.b0
                + (((stage.s[0] * stage.b1 - stage.s[3] * stage.a2) + stage.s[1] * stage.b2)
                    - stage.s[2] * stage.a1);
            let yr = xr * stage.b0
                + (((stage.s[4] * stage.b1 - stage.s[7] * stage.a2) + stage.s[5] * stage.b2)
                    - stage.s[6] * stage.a1);
            stage.s[1] = stage.s[0];
            stage.s[0] = xl;
            stage.s[3] = stage.s[2];
            stage.s[2] = yl;
            stage.s[5] = stage.s[4];
            stage.s[4] = xr;
            stage.s[7] = stage.s[6];
            stage.s[6] = yr;
            fl = yl as f32;
            fr = yr as f32;
        }
        out_l[i] = fl;
        out_r[i] = fr;
    }
    for stage in q.iter_mut() {
        for v in stage.s.iter_mut() {
            *v = flush_state(*v);
        }
    }
}

fn biquad_chain_in_place(q: &mut [Biquad], buf_l: &mut [f32], buf_r: &mut [f32], n: usize) {
    if q.is_empty() {
        return;
    }
    for i in 0..n {
        let mut fl = buf_l[i];
        let mut fr = buf_r[i];
        for stage in q.iter_mut() {
            let xl = fl as f64;
            let xr = fr as f64;
            let yl = xl * stage.b0
                + (((stage.s[0] * stage.b1 - stage.s[3] * stage.a2) + stage.s[1] * stage.b2)
                    - stage.s[2] * stage.a1);
            let yr = xr * stage.b0
                + (((stage.s[4] * stage.b1 - stage.s[7] * stage.a2) + stage.s[5] * stage.b2)
                    - stage.s[6] * stage.a1);
            stage.s[1] = stage.s[0];
            stage.s[0] = xl;
            stage.s[3] = stage.s[2];
            stage.s[2] = yl;
            stage.s[5] = stage.s[4];
            stage.s[4] = xr;
            stage.s[7] = stage.s[6];
            stage.s[6] = yr;
            fl = yl as f32;
            fr = yr as f32;
        }
        buf_l[i] = fl;
        buf_r[i] = fr;
    }
    for stage in q.iter_mut() {
        for v in stage.s.iter_mut() {
            *v = flush_state(*v);
        }
    }
}

#[inline]
fn crossover_alpha(order: i32) -> f64 {
    if order == 1 { 0.70710678118654746 } else { 1.0 }
}

#[derive(Clone, Copy, Debug)]
struct Halfband {
    s: [f64; 24],
}

impl Default for Halfband {
    fn default() -> Self {
        Self { s: [0.0; 24] }
    }
}

impl Halfband {
    const KA: [f64; 3] = [0.14737711360104661, 0.48246854276970014, 0.88300502576937312];
    const KB: [f64; 3] = [0.039151597734460045, 0.30264684832849342, 0.6746159185469639];

    fn reset(&mut self) {
        self.s = [0.0; 24];
    }

    #[inline]
    fn chain(st: &mut [f64], x: f64, k: &[f64; 3]) -> f64 {
        let y1 = st[3] + (x - st[0]) * k[0];
        st[3] = x;
        let y2 = st[4] + (y1 - st[1]) * k[1];
        st[4] = y1;
        let y3 = st[5] + (y2 - st[2]) * k[2];
        st[5] = y2;
        st[0] = y1;
        st[1] = y2;
        st[2] = y3;
        y3
    }

    fn end_block(&mut self) {
        for c in 0..2 {
            for k in [0, 1, 2, 6, 7, 8] {
                self.s[12 * c + k] = flush_state(self.s[12 * c + k]);
            }
        }
    }

    fn up(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        for i in 0..n {
            let vl = in_l[i] as f64;
            let vr = in_r[i] as f64;
            let al = Self::chain(&mut self.s[0..6], vl, &Self::KA);
            let bl = Self::chain(&mut self.s[6..12], vl, &Self::KB);
            let ar = Self::chain(&mut self.s[12..18], vr, &Self::KA);
            let br = Self::chain(&mut self.s[18..24], vr, &Self::KB);
            out_l[2 * i] = bl as f32;
            out_l[2 * i + 1] = al as f32;
            out_r[2 * i] = br as f32;
            out_r[2 * i + 1] = ar as f32;
        }
        self.end_block();
    }

    fn down(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        for i in 0..n {
            let al = Self::chain(&mut self.s[0..6], in_l[2 * i] as f64, &Self::KA);
            let bl = Self::chain(&mut self.s[6..12], in_l[2 * i + 1] as f64, &Self::KB);
            let ar = Self::chain(&mut self.s[12..18], in_r[2 * i] as f64, &Self::KA);
            let br = Self::chain(&mut self.s[18..24], in_r[2 * i + 1] as f64, &Self::KB);
            out_l[i] = ((bl + al) * 0.5) as f32;
            out_r[i] = ((br + ar) * 0.5) as f32;
        }
        self.end_block();
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Smoother {
    c0: f64,
    c1: f64,
    s: f64,
}

impl Smoother {
    #[allow(dead_code)]
    fn run(&mut self, x: &mut [f32], n: usize) {
        let mut st = self.s;
        if self.c0 == self.c1 {
            let c = self.c0;
            for v in x[..n].iter_mut() {
                let u = *v as f64;
                st = (st - u) * c + u;
                *v = st as f32;
            }
        } else {
            let k0 = self.c0;
            let k1 = self.c1;
            for v in x[..n].iter_mut() {
                let u = *v as f64;
                let c = if u >= st { k0 } else { k1 };
                st = (st - u) * c + u;
                *v = st as f32;
            }
        }
        self.s = if st.abs() > FLUSH_LEVEL as f64 { st } else { 0.0 };
    }
}

fn smoother_chain(sm: &mut [Smoother], x: &mut [f32], n: usize) {
    if sm.is_empty() {
        return;
    }
    let single = sm.iter().all(|s| s.c0 == s.c1);
    if single {
        for v in x[..n].iter_mut() {
            let mut f = *v;
            for s in sm.iter_mut() {
                let u = f as f64;
                s.s = (s.s - u) * s.c0 + u;
                f = s.s as f32;
            }
            *v = f;
        }
    } else {
        for v in x[..n].iter_mut() {
            let mut f = *v;
            for s in sm.iter_mut() {
                let u = f as f64;
                let d = s.s - u;
                let p0 = d * s.c0;
                let p1 = d * s.c1;
                s.s = (if u >= s.s { p0 } else { p1 }) + u;
                f = s.s as f32;
            }
            *v = f;
        }
    }
    for s in sm.iter_mut() {
        if !(s.s.abs() > FLUSH_LEVEL as f64) {
            s.s = 0.0;
        }
    }
}

#[derive(Clone, Debug, Default)]
struct PeakWindow {
    w: usize,
    pos: usize,
    head: usize,
    tail: usize,
    count: usize,
    ring: Vec<i32>,
    dq: Vec<usize>,
}

impl PeakWindow {
    fn set_length(&mut self, w: usize) {
        self.w = w.max(1);
        self.ring.clear();
        self.ring.resize(self.w, 0);
        self.dq.clear();
        self.dq.resize(self.w, 0);
        self.pos = 0;
        self.head = if self.w > 1 { 1 } else { 0 };
        self.tail = 0;
        self.count = 0;
    }

    fn run(&mut self, l: &[f32], r: &[f32], out: &mut [f32], n: usize) {
        for i in 0..n {
            out[i] = l[i].abs().max(r[i].abs());
        }
        if self.w <= 1 {
            return;
        }
        let w = self.w;
        let mut ps = self.pos;
        let mut hd = self.head;
        let mut tl = self.tail;
        let mut ct = self.count;
        for sample in out[..n].iter_mut() {
            let mut x = sample.to_bits() as i32;
            let mut next = ps + 1;
            if next >= w {
                next = 0;
            }
            let old = if ct < 1 { self.ring[ps] } else { self.ring[self.dq[hd]] };
            if self.ring[ps] < x {
                while ct > 0 {
                    if x <= self.ring[self.dq[tl]] {
                        let j = self.dq[hd] as isize - 1;
                        if next as isize == j || next as isize == j + (w as isize) {
                            ct -= 1;
                            hd += 1;
                            if hd >= w {
                                hd = 0;
                            }
                        }
                        break;
                    }
                    ct -= 1;
                    if tl == 0 {
                        tl = w - 1;
                    } else {
                        tl -= 1;
                    }
                }
            } else {
                tl += 1;
                if tl >= w {
                    tl = 0;
                }
                self.dq[tl] = ps;
                let j = self.dq[hd] as isize - 1;
                if next as isize == j || next as isize == j + (w as isize) {
                    hd += 1;
                    if hd >= w {
                        hd = 0;
                    }
                } else {
                    ct += 1;
                }
            }
            self.ring[next] = x;
            if x < old {
                x = old;
            }
            *sample = f32::from_bits(x as u32);
            ps = next;
        }
        self.pos = ps;
        self.head = hd;
        self.tail = tl;
        self.count = ct;
    }
}

#[derive(Clone, Debug, Default)]
struct RmsWindow {
    w: usize,
    idx: usize,
    sum: f64,
    scale: f32,
    ring: Vec<f32>,
}

impl RmsWindow {
    fn set_length(&mut self, w: usize) {
        self.w = w.max(1);
        self.ring.clear();
        self.ring.resize(self.w, 0.0);
        self.scale = (1.0 / ((self.w * 2) as f64)) as f32;
        self.reset();
    }

    fn reset(&mut self) {
        self.ring.fill(0.0);
        self.idx = 0;
        self.sum = 0.0;
    }

    fn run(&mut self, l: &[f32], r: &[f32], out: &mut [f32], n: usize) {
        let mut acc = self.sum;
        let mut k = self.idx;
        let scale = self.scale as f64;
        for i in 0..n {
            let x = l[i] * l[i] + r[i] * r[i];
            k += 1;
            if k >= self.w {
                k = 0;
            }
            acc = (acc - (self.ring[k] as f64)) + (x as f64);
            self.ring[k] = x;
            out[i] = (acc * scale) as f32;
        }
        self.sum = acc;
        self.idx = k;
        for v in out[..n].iter_mut() {
            *v = v.max(0.0f32).sqrt();
        }
    }
}

#[inline]
fn saturate_b(x: f32, t: f32, range: f32, k: f32) -> f32 {
    let a = x.abs();
    if !(a > t) {
        return x;
    }
    let e = (((t as f64) - (a as f64)) * (k as f64)).exp();
    let y = ((1.0 - e) * (range as f64) + (t as f64)) as f32;
    if x.is_sign_negative() { -y } else { y }
}

#[derive(Clone, Debug, Default)]
struct FrameDelay {
    l: Vec<f32>,
    r: Vec<f32>,
    len: usize,
    p: usize,
}

impl FrameDelay {
    fn set_length(&mut self, n: usize) {
        self.len = n;
        let alloc = n.max(1);
        self.l.clear();
        self.l.resize(alloc, 0.0);
        self.r.clear();
        self.r.resize(alloc, 0.0);
        self.p = 0;
    }

    fn reset(&mut self) {
        self.l.fill(0.0);
        self.r.fill(0.0);
        self.p = 0;
    }

    fn run(&mut self, xl: &mut [f32], xr: &mut [f32], n: usize) {
        if self.len == 0 {
            return;
        }
        let len = self.len;
        let mut q = self.p;
        for i in 0..n {
            std::mem::swap(&mut xl[i], &mut self.l[q]);
            std::mem::swap(&mut xr[i], &mut self.r[q]);
            q += 1;
            if q >= len {
                q = 0;
            }
        }
        self.p = q;
    }
}

fn sinc_lowpass(l: usize, fc: f64) -> Vec<f64> {
    let mut h = vec![0.0f64; l];
    let w = fc * 6.283185307179586;
    for i in 0..l {
        if i == (l - 1) / 2 {
            h[i] = fc * 2.0;
        } else {
            let d = ((i as f32) - ((l - 1) as f32) * 0.5f32) as f64;
            h[i] = (w * d).sin() / (d * 3.141592653589793);
        }
    }
    let a = 6.283185307179586 / ((l - 1) as f64);
    for (i, v) in h.iter_mut().enumerate() {
        let c1 = (a * (i as f64)).cos();
        let c2 = (a * 2.0 * (i as f64)).cos();
        let c3 = (a * 3.0 * (i as f64)).cos();
        *v *= ((0.35875 - c1 * 0.48829) + c2 * 0.14128) - c3 * 0.01168;
    }
    h
}

fn invert(h: &mut [f64]) {
    for v in h.iter_mut() {
        *v *= -1.0;
    }
    let mid = (h.len() - 1) / 2;
    h[mid] += 1.0;
}

fn legacy_taps(n: usize, kind: i32, f1: f64, l1: usize, f2: f64, l2: usize) -> Vec<f32> {
    let mut buf = vec![0.0f64; n];
    let f1 = f1.min(0.5);
    let f2 = f2.min(0.5);
    let l1 = l1 | 1;
    let l2 = l2 | 1;
    let place = |to: &mut [f64], h: &[f64]| {
        let at = (n - h.len()) / 2;
        to[at..at + h.len()].copy_from_slice(h);
    };
    if kind == 0 {
        place(&mut buf, &sinc_lowpass(l1, f1));
    } else if kind == 3 {
        let mut h = sinc_lowpass(l1, f1);
        invert(&mut h);
        place(&mut buf, &h);
    } else {
        let mut hi = vec![0.0f64; n];
        place(&mut buf, &sinc_lowpass(l1, f1));
        let mut h = sinc_lowpass(l2, f2);
        invert(&mut h);
        place(&mut hi, &h);
        for i in 0..n {
            buf[i] += hi[i];
        }
        if kind == 1 {
            invert(&mut buf);
        }
    }
    buf.into_iter().map(|v| v as f32).collect()
}

#[derive(Clone, Debug, Default)]
struct Fir {
    taps: Vec<f32>,
    rev: Vec<f32>,
    hist: [Vec<f32>; 2],
}

impl Fir {
    fn reset(&mut self) {
        for h in &mut self.hist {
            h.fill(0.0);
        }
    }

    fn prepare(&mut self, t: Vec<f32>, max_frames: usize) {
        self.taps = t;
        self.rev = self.taps.iter().copied().rev().collect();
        let len = self.taps.len().saturating_sub(1) + max_frames;
        for h in &mut self.hist {
            h.clear();
            h.resize(len, 0.0);
        }
    }

    fn process(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        let tap_n = self.taps.len();
        let ins = [in_l, in_r];
        let mut outs = [out_l, out_r];
        for c in 0..2 {
            let h = &mut self.hist[c];
            h[tap_n - 1..tap_n - 1 + n].copy_from_slice(&ins[c][..n]);
            let rt = &self.rev;
            for i in 0..n {
                let x = &h[i..i + tap_n];
                let mut a0 = 0.0f64;
                let mut a1 = 0.0f64;
                let mut a2 = 0.0f64;
                let mut a3 = 0.0f64;
                let mut k = 0;
                while k + 4 <= tap_n {
                    a0 += (rt[k] as f64) * (x[k] as f64);
                    a1 += (rt[k + 1] as f64) * (x[k + 1] as f64);
                    a2 += (rt[k + 2] as f64) * (x[k + 2] as f64);
                    a3 += (rt[k + 3] as f64) * (x[k + 3] as f64);
                    k += 4;
                }
                while k < tap_n {
                    a0 += (rt[k] as f64) * (x[k] as f64);
                    k += 1;
                }
                outs[c][i] = ((a0 + a1) + (a2 + a3)) as f32;
            }
            h.copy_within(n..n + tap_n - 1, 0);
        }
    }
}

#[derive(Clone, Debug, Default)]
struct BandState {
    mode: i32,
    l: usize,
    g18: f32,
    rms: bool,
    det: PeakWindow,
    rms_det: RmsWindow,
    att: Vec<Smoother>,
    rel: Vec<Smoother>,
    delay: FrameDelay,
}

const MAX_BLOCK: usize = 512;
const MAX_FRAMES: usize = MAX_BLOCK * 8;

struct Maximus {
    pr: Arc<MaximusPreset>,
    fs: f64,
    k: usize,
    first: usize,
    in_place_stages: usize,
    tail_length: i32,
    counter: i32,
    reported_latency: i32,
    fir_latency: usize,
    fir_on: bool,
    fir: [Fir; 3],
    mix: f32,
    mix_on: bool,
    band: [BandState; 4],
    stages: [Vec<Biquad>; 3],
    low_cut: Vec<Biquad>,
    up: [Halfband; 1],
    down: [Halfband; 1],
    xl: Vec<f32>,
    xr: Vec<f32>,
    bl: Vec<f32>,
    br: Vec<f32>,
    sl: Vec<f32>,
    sr: Vec<f32>,
    dl: Vec<f32>,
    dr: Vec<f32>,
    gain: Vec<f32>,
    metering: bool,
    meter_peaks: [f32; 8],
}

impl Maximus {
    fn new(pr: Arc<MaximusPreset>, rate: f64, mix_param: i32) -> Self {
        let mut m = Self {
            pr,
            fs: rate,
            k: 1,
            first: 0,
            in_place_stages: 0,
            tail_length: 0,
            counter: 0,
            reported_latency: 0,
            fir_latency: 0,
            fir_on: false,
            fir: std::array::from_fn(|_| Fir::default()),
            mix: 1.0,
            mix_on: false,
            band: std::array::from_fn(|_| BandState::default()),
            stages: std::array::from_fn(|_| Vec::new()),
            low_cut: Vec::new(),
            up: [Halfband::default(); 1],
            down: [Halfband::default(); 1],
            xl: vec![0.0; MAX_FRAMES],
            xr: vec![0.0; MAX_FRAMES],
            bl: vec![0.0; MAX_FRAMES],
            br: vec![0.0; MAX_FRAMES],
            sl: vec![0.0; MAX_FRAMES],
            sr: vec![0.0; MAX_FRAMES],
            dl: vec![0.0; MAX_FRAMES],
            dr: vec![0.0; MAX_FRAMES],
            gain: vec![0.0; MAX_FRAMES],
            metering: false,
            meter_peaks: [0.0; 8],
        };
        m.prepare_internal(rate, mix_param);
        m
    }

    fn prepare_internal(&mut self, rate: f64, mix_param: i32) {
        self.fs = rate;
        let p = self.pr.p;
        self.k = 1usize << self.pr.oversampling;
        self.mix = (mix_param as f32) * 0.001f32;
        self.mix_on = self.mix != 1.0f32;
        let mut mode = [0i32; 4];
        for b in 0..4 {
            mode[b] = self.pr.band[b].mode;
        }
        let any_comp = mode[0] < 1 || mode[1] < 1 || mode[2] < 1;
        let mut latency = 0usize;
        for b in 0..4 {
            let q = |j: usize| -> i32 { p[13 * b + j] };
            let band = &mut self.band[b];
            band.mode = mode[b];
            let k = if b == 3 { 1 } else { self.k };
            let mut l = 0usize;
            if band.mode < 2 && (b != 3 || band.mode < 1) && (b > 2 || any_comp) {
                l = (rint(tms(if b == 3 { q(13) } else { p[4] }) * 2.0 * 0.001 * self.fs) as usize) * k;
            }
            band.l = l;
            if b < 3 {
                latency = latency.max(l);
            }
            let a = q(13);
            let big_a = if a == 0 {
                l as f64
            } else {
                tms(a) * 2.0 * 0.001 * self.fs * (k as f64)
            };
            let na = q(15).max(1) as usize;
            let att_n = (big_a * 0.800000011920929) / (na as f64).sqrt();
            let rel2_n = if q(14) == 0 {
                att_n
            } else {
                (tms(q(14)) * 2.0 * 0.001 * self.fs * (k as f64) * 2.0) / (na as f64).sqrt()
            };
            let sus = rint(tms(q(18)) * 2.0 * 0.001 * self.fs) as usize;
            band.det.set_length(l.max(1).max(sus * k));
            band.rms = self.pr.band[b].rms;
            if band.rms {
                band.rms_det.set_length(l.max(1).max(sus * k));
            }
            band.att = vec![Smoother { c0: coef_for(rel2_n), c1: coef_for(att_n), s: 0.0 }; na];
            let big_r = tms(q(16)) * 2.0 * 0.001 * self.fs * (k as f64);
            band.rel.clear();
            if big_r > 0.0 {
                let nr = q(17).max(1) as usize;
                band.rel = vec![
                    Smoother {
                        c0: 0.0,
                        c1: coef_for((big_r * 2.0) / (nr as f64).sqrt()),
                        s: 0.0,
                    };
                    nr
                ];
            }
            band.delay.set_length(l);
        }
        let latency_bands = latency;
        let lat = latency / self.k + self.band[3].l;
        self.reported_latency = lat as i32;
        self.tail_length = (lat as i32) + (rint(self.fs * 1.5) as i32);

        let freq = |v: i32| -> f32 {
            f32_v(((v as f64) * 0.00013822774794088088 * 0.69314718055994529).exp() * 30.0)
        };
        let mut f_l = freq(p[0]);
        let mut f_h = freq(p[2]);
        let s_l = if mode[0] != 3 { p[1].clamp(0, 1) } else { -1 };
        let s_h = if mode[2] != 3 { p[3].clamp(0, 1) } else { -1 };
        if s_l >= 0 && s_h >= 0 && f_h < f_l {
            std::mem::swap(&mut f_l, &mut f_h);
        }
        self.first = 1;
        for b in 0..3 {
            if mode[b] != 3 {
                self.first = b;
                break;
            }
        }
        let polarity = |s: i32| -> f32 {
            if s < 0 { 0.0 } else if s == 0 { -1.0 } else { 1.0 }
        };
        self.band[0].g18 = polarity(s_l);
        self.band[1].g18 = 1.0;
        self.band[2].g18 = polarity(s_h);
        self.band[3].g18 = 1.0;
        let rate_b = self.fs * (self.k as f64);
        let fmax = f32_v(0.4999 * rate_b) as f64;
        let w = 2.0 * PI / rate_b;
        let stage = |kind: i32, f: f32, order: i32| -> Biquad {
            let mut q = Biquad::default();
            let fc = (f as f64).min(fmax);
            q.design(kind, fc * w, crossover_alpha(order));
            q
        };
        for st in &mut self.stages {
            st.clear();
        }
        let all_pass = s_h > 0 && self.pr.build == MaximusBuild::Shared;
        let n0 = (s_l + if all_pass { 1 } else { 0 } + 1) as usize;
        for i in 0..n0 {
            self.stages[0].push(if i + 1 == n0 && all_pass {
                stage(5, f_h, 0)
            } else {
                stage(1, f_l, s_l)
            });
        }
        for _ in 0..=s_l {
            self.stages[1].push(stage(4, f_l, s_l));
        }
        for _ in 0..=s_h {
            self.stages[1].push(stage(1, f_h, s_h));
        }
        for _ in 0..=s_h {
            self.stages[2].push(stage(4, f_h, s_h));
        }
        self.in_place_stages = ((s_l + 1) as usize).min(self.stages[1].len().saturating_sub(1));
        self.fir_on = self.pr.legacy_fir;
        if self.fir_on {
            let n = ((rint(rate_b * 0.004) as usize) | 1).max(5);
            let len = |c: f64, slope: i32, f: f32| -> usize {
                let v = (self.k as f64) * c * ((slope + 1) as f64) / (f as f64);
                let mut l = rint(v) as usize;
                l = if (l | 1) < 6 { 5 } else { l | 1 };
                l.min(n)
            };
            let ll = len(27500.0, s_l, f_l);
            let lh = len(
                if self.pr.build == MaximusBuild::Soundgoodizer { 110000.0 } else { 27500.0 },
                s_h,
                f_h,
            );
            let nl = (f_l / (rate_b as f32)) as f64;
            let nh = (f_h / (rate_b as f32)) as f64;
            self.fir[0].prepare(legacy_taps(n, 0, nl, ll, 0.0, 0), MAX_FRAMES);
            if s_l < 0 {
                let taps = if s_h >= 0 {
                    legacy_taps(n, 0, nh, lh, 0.0, 0)
                } else {
                    vec![0.0; n]
                };
                self.fir[1].prepare(taps, MAX_FRAMES);
            } else if s_h < 0 {
                self.fir[1].prepare(legacy_taps(n, 3, nl, ll, 0.0, 0), MAX_FRAMES);
            } else {
                self.fir[1].prepare(legacy_taps(n, 1, nl, ll, nh, lh), MAX_FRAMES);
            }
            self.fir[2].prepare(legacy_taps(n, 3, nh, lh, 0.0, 0), MAX_FRAMES);
            self.band[0].g18 = 1.0;
            self.band[2].g18 = 1.0;
            self.fir_latency = (n - 1) / 2;
            self.reported_latency = ((latency_bands + self.fir_latency) / self.k + self.band[3].l) as i32;
            self.tail_length = self.reported_latency + (rint(self.fs * 1.5) as i32);
        }

        self.low_cut.clear();
        if p[6] >= 0 {
            let f = f32_v(((p[6] as f64) * 6.103515625e-05 * 0.69314718055994529).exp() * 5.0);
            for k in [
                0.19771184027194977,
                0.61932772397995,
                0.6768445372581482,
                1.0793569087982178,
            ] {
                let mut q = Biquad::default();
                q.design(4, ((f as f64) * 0.8) * (2.0 * PI / self.fs), k);
                self.low_cut.push(q);
            }
        }
        self.up[0].reset();
        self.down[0].reset();
        self.reset();
        self.counter = -1073741823;
    }

    fn reset(&mut self) {
        for b in 0..4 {
            let g20 = self.pr.band[b].g20 as f64;
            let band = &mut self.band[b];
            for s in &mut band.att {
                s.s = g20;
            }
            for s in &mut band.rel {
                s.s = 0.0;
            }
            band.delay.reset();
        }
        for st in &mut self.stages {
            for q in st {
                q.reset();
            }
        }
        for q in &mut self.low_cut {
            q.reset();
        }
        for f in &mut self.fir {
            f.reset();
        }
        self.up[0].reset();
        self.down[0].reset();
    }

    fn silence(&mut self, n: i32) {
        self.counter -= n;
        if !(self.counter > -n) {
            if self.counter > -0x3fffffff {
                self.reset();
            }
            self.counter = -1073741823;
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        let mut silent = true;
        for i in 0..n {
            if l[i].abs() > 9.999999974752427e-07f32 || r[i].abs() > 9.999999974752427e-07f32 {
                silent = false;
                break;
            }
        }
        let ni = n as i32;
        if !silent {
            self.counter = self.tail_length;
        } else {
            self.counter -= ni;
        }
        if !(self.counter > -ni) {
            if self.counter > -0x3fffffff {
                self.reset();
            }
            self.counter = -1073741823;
            return;
        }
        biquad_chain_in_place(&mut self.low_cut, l, r, n);
        let nb = n * self.k;
        if self.k > 1 {
            self.up[0].up(l, r, &mut self.xl, &mut self.xr, n);
        } else {
            self.xl[..nb].copy_from_slice(&l[..nb]);
            self.xr[..nb].copy_from_slice(&r[..nb]);
        }
        let mut have_sum = false;
        let peak_of = |a: &[f32], b: &[f32], count: usize| -> f32 {
            let mut p = 0.0f32;
            for i in 0..count {
                p = p.max(a[i].abs()).max(b[i].abs());
            }
            p
        };
        for b in 0..3 {
            if self.stages[b].is_empty() {
                self.bl[..nb].copy_from_slice(&self.xl[..nb]);
                self.br[..nb].copy_from_slice(&self.xr[..nb]);
            } else if self.fir_on {
                self.fir[b].process(&self.xl, &self.xr, &mut self.bl, &mut self.br, nb);
            } else if b == 1 && b != self.first {
                let in_place = self.in_place_stages.min(self.stages[b].len());
                biquad_chain_in_place(&mut self.stages[b][..in_place], &mut self.xl, &mut self.xr, nb);
                biquad_chain(
                    &mut self.stages[b][in_place..],
                    &self.xl,
                    &self.xr,
                    &mut self.bl,
                    &mut self.br,
                    nb,
                );
            } else {
                biquad_chain(&mut self.stages[b], &self.xl, &self.xr, &mut self.bl, &mut self.br, nb);
            }
            if self.metering {
                self.meter_peaks[2 * b] = self.meter_peaks[2 * b].max(peak_of(&self.bl, &self.br, nb));
            }
            Self::process_band(
                &self.pr,
                &mut self.band[b],
                b,
                self.mix,
                self.mix_on,
                &mut self.bl,
                &mut self.br,
                &mut self.dl,
                &mut self.dr,
                &mut self.gain,
                nb,
            );
            let mode = self.band[b].mode;
            if self.metering {
                let pk = if mode < 2 { peak_of(&self.bl, &self.br, nb) } else { 0.0 };
                self.meter_peaks[2 * b + 1] = self.meter_peaks[2 * b + 1].max(pk);
            }
            if mode < 2 {
                if !have_sum && b == 2 {
                    for i in 0..nb {
                        self.sl[i] = self.bl[i] + self.bl[i];
                        self.sr[i] = self.br[i] + self.br[i];
                    }
                    have_sum = true;
                } else if !have_sum {
                    self.sl[..nb].copy_from_slice(&self.bl[..nb]);
                    self.sr[..nb].copy_from_slice(&self.br[..nb]);
                    have_sum = true;
                } else {
                    for i in 0..nb {
                        self.sl[i] = self.sl[i] + self.bl[i];
                        self.sr[i] = self.sr[i] + self.br[i];
                    }
                }
            } else if b == self.first {
                self.sl[..nb].fill(0.0);
                self.sr[..nb].fill(0.0);
                have_sum = true;
            }
        }
        if !have_sum {
            self.sl[..nb].fill(0.0);
            self.sr[..nb].fill(0.0);
        }
        if self.k > 1 {
            self.down[0].down(&self.sl, &self.sr, l, r, n);
        } else {
            l[..n].copy_from_slice(&self.sl[..n]);
            r[..n].copy_from_slice(&self.sr[..n]);
        }
        if self.metering {
            self.meter_peaks[6] = self.meter_peaks[6].max(peak_of(l, r, n));
        }
        Self::process_band(
            &self.pr,
            &mut self.band[3],
            3,
            self.mix,
            self.mix_on,
            l,
            r,
            &mut self.dl,
            &mut self.dr,
            &mut self.gain,
            n,
        );
        if self.metering {
            self.meter_peaks[7] = self.meter_peaks[7].max(peak_of(l, r, n));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn process_band(
        pr: &MaximusPreset,
        band: &mut BandState,
        b: usize,
        mix: f32,
        mix_on: bool,
        xl: &mut [f32],
        xr: &mut [f32],
        dl: &mut [f32],
        dr: &mut [f32],
        g: &mut [f32],
        n: usize,
    ) {
        let s = &pr.band[b];
        if band.mode < 2 {
            let m = s.matrix;
            if m[2] != 0.0 || m[3] != 0.0 {
                for i in 0..n {
                    let l = xl[i];
                    let r = xr[i];
                    xl[i] = l * m[0] + r * m[2];
                    xr[i] = r * m[1] + l * m[3];
                }
            } else if m[0] != 1.0 || m[1] != 1.0 {
                for i in 0..n {
                    xl[i] = xl[i] * m[0];
                    xr[i] = xr[i] * m[1];
                }
            }
        }
        if band.mode == 0 {
            if band.rms {
                band.rms_det.run(xl, xr, g, n);
            } else {
                band.det.run(xl, xr, g, n);
            }
            smoother_chain(&mut band.rel, g, n);
            let k = f32_v((s.pre as f64) * 8192.25);
            let pp = s.pre * s.post;
            let hi_gain = f32_v(s.end * (s.post as f64));
            let t = &s.gain;
            for gv in g[..n].iter_mut() {
                let lv = *gv;
                let idxf = lv * k;
                let mut idx = idxf as i32;
                if idx < 0 {
                    idx = 0;
                }
                let uidx = idx as usize;
                if uidx > s.size {
                    *gv = hi_gain / lv;
                } else {
                    let fr = idxf - (idx as f32);
                    *gv = (t[uidx] + (t[uidx + 1] - t[uidx]) * fr) * pp;
                }
            }
            smoother_chain(&mut band.att, g, n);
        }
        band.delay.run(xl, xr, n);
        let keep_dry = mix_on && b < 3;
        if keep_dry {
            dl[..n].copy_from_slice(&xl[..n]);
            dr[..n].copy_from_slice(&xr[..n]);
        }
        if band.mode == 0 {
            for i in 0..n {
                xl[i] = xl[i] * g[i];
                xr[i] = xr[i] * g[i];
            }
        } else {
            for i in 0..n {
                xl[i] = xl[i] * s.post;
                xr[i] = xr[i] * s.post;
            }
        }
        if !s.sat.is_empty() && band.mode < 2 {
            let k = (s.sat_in as f64) * 65536.0;
            let t = &s.sat;
            let sat_out = s.sat_out as f64;
            let sat = |x: f32| -> f32 {
                let v = (x as f64) * k;
                let a = v.abs();
                if !(a < 65536.0) {
                    let edge = if v < 0.0 { -(t[65536] as f64) } else { t[65536] as f64 };
                    return (edge * sat_out) as f32;
                }
                let i = a as usize;
                let fr = a - (i as f64);
                let y = (t[i] as f64) + ((t[i + 1] as f64) - (t[i] as f64)) * fr;
                let signed = if v < 0.0 { -y } else { y };
                (signed * sat_out) as f32
            };
            for i in 0..n {
                xl[i] = sat(xl[i]);
                xr[i] = sat(xr[i]);
            }
        } else if s.sat_b != 0 && band.mode < 2 {
            for i in 0..n {
                xl[i] = saturate_b(xl[i], s.sat_t, s.sat_r, s.sat_k);
                xr[i] = saturate_b(xr[i], s.sat_t, s.sat_r, s.sat_k);
            }
        }
        if b == 3 {
            if band.mode == 2 {
                xl[..n].fill(0.0);
                xr[..n].fill(0.0);
            }
            return;
        }
        if band.mode < 2 {
            if mix_on {
                let a = mix * band.g18;
                let d = (1.0f32 - mix) * band.g18;
                for i in 0..n {
                    xl[i] = xl[i] * a + dl[i] * d;
                    xr[i] = xr[i] * a + dr[i] * d;
                }
            } else if band.g18 == -1.0f32 {
                for i in 0..n {
                    xl[i] = -xl[i];
                    xr[i] = -xr[i];
                }
            }
        }
    }

    fn latency(&self) -> i32 {
        self.reported_latency
    }
}

// =================================================================================================================
// Chorus, delay, reverb (REA_rodada36 §1)
// =================================================================================================================

#[derive(Clone, Copy, Debug, Default)]
struct ChorusTap {
    ch: i32,
    gl: f32,
    gr: f32,
    p3: f32,
    p8: f32,
    p9: f32,
    p10: f32,
    phase: u32,
    inc: u32,
}

#[derive(Clone, Debug)]
struct ChorusUnit {
    taps: Vec<ChorusTap>,
    dry: f32,
    max_delay: i32,
    ring_l: Vec<f32>,
    ring_r: Vec<f32>,
    mask: usize,
    w: usize,
}

impl ChorusUnit {
    #[allow(clippy::too_many_arguments)]
    fn new(
        n_order: i32,
        depth: f32,
        speed: f32,
        dly: f32,
        spread: f32,
        cross: f32,
        dry_gain: f32,
        vol: f32,
        fs: f64,
    ) -> Self {
        const Q: [f32; 20] = [
            0.967, 1.039, 1.021, 0.1013, 0.977, 1.033, 0.997, 0.971, 1.061, 0.947, 1.031, 0.1009,
            1.063, 0.953, 0.991, 1.049, 0.983, 1.051, 1.019, 1.069,
        ];
        let n = n_order.max(1);
        let a = f32_v((11.0f64.powf(depth as f64) - 1.0) * (1092.5 / 10.0));
        let b = (2147483648.0
            / ((f32_v(101.0f64.powf((1.0f32 - speed) as f64) - 1.0) as f64) * 75000.0
                + 50000.0))
            * 500.0;
        let c = f32_v((11.0f64.powf(dly as f64) - 1.0) * (4410.0 / 10.0));
        let sg = f32_v(f32_v(1001.0f64.powf(spread as f64) - 1.0) as f64 / 1000.0f64);
        let mixf = |va: f64, vb: f64| -> f64 { va * (sg as f64) + vb * (1.0 - (sg as f64)) };
        let fsr = f32_v(44100.0 / fs);
        let mut sum_abs = 0.0f32;
        let mut mx = 0.0f32;
        let mut taps = Vec::with_capacity((2 * n) as usize);
        for i in 0..(2 * n) {
            let mut t = ChorusTap::default();
            let f: f32;
            let mut ph: u32 = 0;
            if i < n {
                f = i as f32;
                t.ch = 0;
            } else {
                f = (2 * n - 1 - i) as f32;
                t.ch = 1;
                ph = 0x80000000u32;
            }
            let wv = 1.0f32 - f / (n as f32);
            let rr = Q[(i as usize) % 20];
            let dv = f32_v(mixf((rr * rr) as f64, 1.0));
            let mut gl = 1.0f32;
            let mut gr = cross * wv;
            if t.ch != 0 {
                std::mem::swap(&mut gl, &mut gr);
            }
            sum_abs = f32_v((sum_abs as f64) + (gl.abs() as f64) + (gr.abs() as f64));
            let mut p0 = a * wv + 10.0f32;
            let d11 = mixf(b * (dv as f64) / (p0 as f64), b / ((a + 10.0f32) as f64));
            let mut p3 = f32_v(mixf(((c * wv) * dv) as f64, c as f64));
            let ph_add = ((rint(((wv * sg) * 2147483648.0f32) as f64 / 256.0) as i64) << 8) as u32;
            ph = ph.wrapping_add(ph_add);
            t.phase = ph;
            t.inc = (rint(d11 * (fsr as f64)) as i64) as u32;
            p0 = p0 / fsr;
            let mut t3 = p3 / fsr;
            if !(t3 > 8.0f32) {
                t3 = 8.0f32;
            }
            p3 = p0 + t3;
            if p3 + p0 > mx {
                mx = p3 + p0;
            }
            let qq = ((p0 * 4.0f32) as f64).sqrt();
            t.gl = gl;
            t.gr = gr;
            t.p3 = p3;
            t.p8 = f32_v(qq / 2147483648.0);
            t.p9 = f32_v(qq);
            t.p10 = f32_v(qq / 2.0);
            taps.push(t);
        }
        let norm = f32_v(
            ((1.0f32 - f32_v((f32_v(1001.0f64.powf((1.0f32 - 1.0f32 / sum_abs) as f64) - 1.0) as f64) / 1000.0))
                as f64)
                * (vol as f64),
        );
        for t in &mut taps {
            t.gl *= norm;
            t.gr *= norm;
        }
        let max_delay = (rint(mx as f64) as i32) + 8;
        let mut size = 1usize;
        while size < (max_delay as usize) + MAX_BLOCK + 8 {
            size <<= 1;
        }
        Self {
            taps,
            dry: dry_gain,
            max_delay,
            ring_l: vec![0.0; size],
            ring_r: vec![0.0; size],
            mask: size - 1,
            w: 0,
        }
    }

    fn advance(&mut self, n: usize) {
        let nu = n as u32;
        for t in &mut self.taps {
            t.phase = t.phase.wrapping_add(t.inc.wrapping_mul(nu));
        }
    }

    fn process(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        for i in 0..n {
            let idx = (self.w + i) & self.mask;
            self.ring_l[idx] = in_l[i];
            self.ring_r[idx] = in_r[i];
        }
        out_l[..n].fill(0.0);
        out_r[..n].fill(0.0);
        let mut first_tap = true;
        for t in &mut self.taps {
            let ring = if t.ch != 0 { &self.ring_r } else { &self.ring_l };
            let mut ph = t.phase;
            for i in 0..n {
                let sp = (ph as i32) as f64;
                let mut v = (sp * (t.p8 as f64)).abs() - (t.p10 as f64);
                v = ((t.p9 as f64) - v.abs()) * v + (t.p3 as f64);
                ph = ph.wrapping_add(t.inc);
                let k = v as i32;
                let at = (self.w as isize) + (i as isize) - (k as isize);
                let a = ring[(at as usize) & self.mask] as f64;
                let b = ring[((at - 1) as usize) & self.mask] as f64;
                let s = (b - a) * (v - (k as f64)) + a;
                if first_tap {
                    out_l[i] = (s * (t.gl as f64)) as f32;
                    out_r[i] = (s * (t.gr as f64)) as f32;
                } else {
                    out_l[i] = (s * (t.gl as f64) + (out_l[i] as f64)) as f32;
                    out_r[i] = (s * (t.gr as f64) + (out_r[i] as f64)) as f32;
                }
            }
            t.phase = ph;
            first_tap = false;
        }
        self.w = (self.w + n) & self.mask;
    }
}

fn make_harmless_chorus(kind: i32, mix_knob: f32, fs: f64) -> ChorusUnit {
    const REC: [[i32; 6]; 8] = [
        [4, 512, 768, 8, 128, -32],
        [5, 1024, 856, 0, 128, 68],
        [7, 512, 512, 128, 128, 54],
        [6, 561, 854, 0, 0, 38],
        [1, 136, 312, 0, 0, 128],
        [2, 86, 632, 0, 0, 0],
        [1, 42, 944, 0, 0, -22],
        [9, 81, 170, 0, 0, -66],
    ];
    let r = REC[(kind.clamp(1, 8) - 1) as usize];
    ChorusUnit::new(
        r[0],
        (r[1] as f32) * 0.0009765625f32,
        (r[2] as f32) * 0.0009765625f32,
        (r[3] as f32) * 0.0078125f32,
        (r[4] as f32) * 0.0078125f32,
        (r[5] as f32) * 0.0078125f32,
        g5(mix_knob),
        g5(f32_v(1.0 - (mix_knob as f64))),
        fs,
    )
}

#[derive(Clone, Debug)]
struct RackDelay {
    l: Vec<f32>,
    r: Vec<f32>,
    s: usize,
    rp: usize,
    d: usize,
    o_l: usize,
    o_r: usize,
    ping_pong: bool,
    vol: f32,
    fb: f32,
    cur: f64,
    max_step: f64,
}

impl RackDelay {
    fn new(kind: i32, vol_knob: i32, fb_knob: i32, time: i32, fs: f64, bpm: f64) -> Self {
        const REC: [[i32; 2]; 3] = [[0, 0], [1, 2], [-20, 2]];
        let rc = REC[(kind.clamp(1, 3) - 1) as usize];
        let o = rint((rc[0].abs() as f64) * 0.001 * fs) as usize;
        let (o_l, o_r) = if rc[0] > 0 { (0, o) } else { (o, 0) };
        let ping_pong = rc[1] != 0;
        let d = (rint((time as f64) * fs * 0.3125 / bpm.max(1.0)) as usize).max(1);
        let vol = g11((vol_knob as f32) * 0.001f32);
        let fb = (fb_knob as f32) * 0.001f32;
        let cur = fb as f64;
        let max_step = f32_v(0.001 * 44100.0 / fs) as f64;
        let s = d + o + MAX_BLOCK + 8;
        Self {
            l: vec![0.0; s],
            r: vec![0.0; s],
            s,
            rp: 0,
            d,
            o_l,
            o_r,
            ping_pong,
            vol,
            fb,
            cur,
            max_step,
        }
    }

    fn write(&mut self, in_l: &[f32], in_r: &[f32], n: usize) {
        let w = self.rp + self.d;
        for i in 0..n {
            let il = (w + self.o_l + i) % self.s;
            self.l[il] = self.l[il] + in_l[i] * self.vol;
            let ir = (w + self.o_r + i) % self.s;
            self.r[ir] = self.r[ir] + in_r[i] * self.vol;
        }
    }

    fn advance(&mut self, n: i32) {
        self.cur = ramp(self.cur, self.fb as f64, n, self.max_step).end;
    }

    fn process(&mut self, out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        let rr = ramp(self.cur, self.fb as f64, n as i32, self.max_step);
        self.cur = rr.end;
        let mut g = rr.start;
        for i in 0..n {
            let a = self.l[self.rp];
            let b = self.r[self.rp];
            self.l[self.rp] = 0.0;
            self.r[self.rp] = 0.0;
            let w = (self.rp + self.d) % self.s;
            let (fl, fr) = if self.ping_pong {
                out_l[i] = b;
                out_r[i] = a;
                (b, a)
            } else {
                out_l[i] = a;
                out_r[i] = b;
                (a, b)
            };
            let u = ((fl as f64) * g + (self.l[w] as f64)) as f32;
            let v = ((fr as f64) * g + (self.r[w] as f64)) as f32;
            self.l[w] = if u.abs() < FLUSH_LEVEL { 0.0 } else { u };
            self.r[w] = if v.abs() < FLUSH_LEVEL { 0.0 } else { v };
            g += rr.step;
            self.rp += 1;
            if self.rp >= self.s {
                self.rp = 0;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn make_reverb_unit(
    lowcut: f32,
    highcut: f32,
    pre_s: i32,
    room: i32,
    diffusion: i32,
    decay_samples: f32,
    damping: f32,
    colour_index: i32,
    fs: f64,
) -> PlateReverb {
    let mut rev = PlateReverb::default();
    let rate = fs as i64;
    let decay = decay_samples as f64;
    let f17 = f32_v(1.0 / (rate as f64)) as f64;
    let half = f32_v((rate as f64) * 0.5) as f64;
    if lowcut != 0.0f32 {
        let t = f32_v(((lowcut as f64).min(half) * PI * f17).tan()) as f64;
        rev.c_lc = f32_v((t - 1.0) / (t + 1.0));
    }
    let lp = |v: f32| -> f32 {
        if v == 0.0f32 {
            return 1.0f32;
        }
        let x = f32_v(2.0 - ((v as f64).min(half) * 628.3185307179587 * f17).cos()) as f64;
        f32_v(1.0 - (x - (x * x - 1.0).sqrt()))
    };
    rev.c_hc = lp(highcut);
    rev.c_damp = lp(damping);
    let muldiv = |a: i64, b: i64, c: i64| -> i32 { ((a * b) / c) as i32 };
    let sc = muldiv(rate, (room as i64) + 15, 115) as i64;
    for i in 0..12 {
        rev.l[i] = muldiv(PlateReverb::LINES[i] as i64, sc, 20000).max(1);
    }
    for i in 0..7 {
        rev.tl[i] = muldiv(PlateReverb::TAPS_L[i] as i64, sc, 20000);
        rev.tr[i] = muldiv(PlateReverb::TAPS_R[i] as i64, sc, 20000);
    }
    let dv = f32_v((diffusion as f64) * 0.01) as f64;
    let f13 = f32_v(f17 * 0.5) as f64;
    if dv != 0.0 {
        let e = |a: i32, b: i32, k: f64| -> f32 {
            let num = 0.001f64.ln() * (f32_v(((a + b) as f64) * f13) as f64);
            f32_v((num / (dv * k)).exp())
        };
        rev.c_in = e(rev.l[0], rev.l[1], 0.07);
        rev.c1 = e(rev.l[4], rev.l[8], 0.35);
        rev.c2 = e(rev.l[6], rev.l[10], 0.51);
    }
    let ssum = (rev.l[5] + rev.l[7] + rev.l[9] + rev.l[11]) as f64;
    rev.g = f32_v(((0.001f64.ln() * ssum / decay).exp()).powf(0.25));
    let cf = PlateReverb::COLOUR_FACTOR[colour_index.clamp(0, 4) as usize];
    let inner = f32_v((0.001f64.ln() * ssum / (f32_v(decay * cf) as f64)).exp().powf(0.25)) as f64;
    let mut r2 = f32_v(inner / (rev.g as f64)) as f64;
    rev.c48 = f32_v((r2 - 1.0) * 0.5);
    if r2 > 1.0 {
        r2 = 1.0;
    }
    let t = f32_v((500.0 * PI * f17).tan()) as f64;
    rev.c44 = f32_v((t - r2) / (t + r2));
    rev.allocate(pre_s.max(1));
    rev
}

fn make_harmless_reverb(kind: i32, fs: f64) -> PlateReverb {
    const REC: [[i32; 8]; 6] = [
        [75, 40, 0, 40, 100, 15, 40, 2],
        [0, 115, 18, 40, 100, 22, 50, 2],
        [34, 21, 27, 90, 100, 45, 31, 3],
        [400, 60, 31, 60, 65, 23, 37, 1],
        [100, 36, 0, 35, 100, 6, 36, 2],
        [100, 60, 0, 17, 100, 5, 30, 2],
    ];
    let r = REC[(kind.clamp(1, 6) - 1) as usize];
    let rate = fs as i64;
    make_reverb_unit(
        r[0] as f32,
        r[1] as f32,
        rint((r[2] as f64) * (rate as f64) / 384.0) as i32,
        r[3],
        r[4],
        f32_v((r[5] as f64) * (rate as f64) / 10.0),
        r[6] as f32,
        r[7],
        fs,
    )
}

// =================================================================================================================
// Harmless Rack
// =================================================================================================================

pub struct Rack {
    chorus: Option<ChorusUnit>,
    delay: Option<RackDelay>,
    reverb: Option<PlateReverb>,
    comp: Option<Maximus>,
    comp_preset: Option<Arc<MaximusPreset>>,
    wet: f32,
    tail: i32,
    tail_length: i32,
    quiet_for: i64,
    quiet_needed: i64,
    on: bool,
    scratch_l: [f32; MAX_BLOCK],
    scratch_r: [f32; MAX_BLOCK],
    mono: [f32; MAX_BLOCK],
}

impl Default for Rack {
    fn default() -> Self {
        Self::new()
    }
}

impl Rack {
    pub const MAX_BLOCK: usize = MAX_BLOCK;

    pub fn new() -> Self {
        Self {
            chorus: None,
            delay: None,
            reverb: None,
            comp: None,
            comp_preset: None,
            wet: 0.0,
            tail: 0,
            tail_length: 0,
            quiet_for: 0,
            quiet_needed: 0,
            on: false,
            scratch_l: [0.0; MAX_BLOCK],
            scratch_r: [0.0; MAX_BLOCK],
            mono: [0.0; MAX_BLOCK],
        }
    }

    pub fn prepare(
        &mut self,
        p: &[i32; 100],
        t: &[i32; 7],
        fs: f64,
        bpm: f64,
        preset: Option<Arc<MaximusPreset>>,
    ) {
        self.chorus = None;
        self.delay = None;
        self.reverb = None;
        self.comp = None;
        self.comp_preset = None;
        if p[90] > 0 {
            self.chorus = Some(make_harmless_chorus(p[90], (p[91] as f32) * 0.001f32, fs));
        }
        if p[92] > 0 {
            self.delay = Some(RackDelay::new(p[92], p[93], p[94], p[95], fs, bpm));
        }
        if p[96] > 0 {
            self.reverb = Some(make_harmless_reverb(p[96], fs));
        }
        self.wet = f32_v((g11((p[97] as f32) * 0.001f32) as f64) * 0.5);
        if t[3] > 0 {
            if let Some(pr) = preset {
                if pr.valid {
                    self.comp_preset = Some(pr.clone());
                    self.comp = Some(Maximus::new(pr, fs, p[98]));
                }
            }
        }
        self.on = self.chorus.is_some() || self.delay.is_some() || self.reverb.is_some() || self.comp.is_some();
        self.tail_length = (rint(fs * 0.004) as i32)
            + self.chorus.as_ref().map_or(0, |c| (MAX_BLOCK as i32) + c.max_delay);
        self.tail = 0;
        self.quiet_needed = (0.25 * fs) as i64
            + self.chorus.as_ref().map_or(0, |c| c.max_delay as i64)
            + self.delay.as_ref().map_or(0, |d| (d.d * 2 + d.o_l + d.o_r) as i64)
            + self.reverb.as_ref().map_or(0, |r| {
                (r.pre.len() as i64) + (r.l[5] as i64) + (r.l[9] as i64)
            });
        self.quiet_for = self.quiet_needed;
    }

    pub fn enabled(&self) -> bool {
        self.on
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, voices: bool) {
        if !self.on || n == 0 {
            return;
        }
        let ni = n as i32;
        if voices {
            self.tail = self.tail_length;
        } else if self.tail > 0 {
            self.tail -= ni;
        }
        if let Some(chorus) = &mut self.chorus {
            if self.tail < 1 {
                chorus.advance(n);
            } else {
                chorus.process(left, right, &mut self.scratch_l, &mut self.scratch_r, n);
                if chorus.dry != 1.0f32 {
                    for i in 0..n {
                        left[i] = left[i] * chorus.dry;
                        right[i] = right[i] * chorus.dry;
                    }
                }
                for i in 0..n {
                    left[i] = left[i] + self.scratch_l[i];
                    right[i] = right[i] + self.scratch_r[i];
                }
            }
        }
        if let Some(delay) = &mut self.delay {
            if self.tail > 0 {
                delay.write(left, right, n);
            }
            delay.process(&mut self.scratch_l, &mut self.scratch_r, n);
            for i in 0..n {
                left[i] = left[i] + self.scratch_l[i];
                right[i] = right[i] + self.scratch_r[i];
            }
        }
        if let Some(reverb) = &mut self.reverb {
            for i in 0..n {
                self.mono[i] = left[i] + right[i];
            }
            reverb.process(&self.mono, &mut self.scratch_l, &mut self.scratch_r, n);
            for i in 0..n {
                left[i] = left[i] + self.scratch_l[i] * self.wet;
                right[i] = right[i] + self.scratch_r[i] * self.wet;
            }
        }
        if let Some(comp) = &mut self.comp {
            comp.process(left, right, n);
        }
        let mut peak = 0.0f32;
        for i in 0..n {
            peak = peak.max(left[i].abs().max(right[i].abs()));
        }
        if voices || peak > 1.0e-7f32 {
            self.quiet_for = 0;
        } else {
            self.quiet_for += n as i64;
        }
    }

    pub fn advance(&mut self, n: i32) {
        if !self.on || n <= 0 {
            return;
        }
        if self.tail > 0 {
            self.tail -= n;
        }
        if let Some(chorus) = &mut self.chorus {
            chorus.advance(n as usize);
        }
        if let Some(delay) = &mut self.delay {
            delay.advance(n);
        }
        if let Some(comp) = &mut self.comp {
            comp.silence(n);
        }
    }

    pub fn quiet(&self) -> bool {
        !self.on || self.quiet_for >= self.quiet_needed
    }
}

// =================================================================================================================
// Harmor's rack (REA_rodada38)
// =================================================================================================================

pub fn with_maximus_params(mut state: Vec<u8>, params: &[(i32, i32)]) -> Vec<u8> {
    for &(index, value) in params {
        if (0..59).contains(&index) {
            let at = 4 + 4 * (index as usize);
            if at + 4 <= state.len() {
                state[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    state
}

#[derive(Clone, Copy, Debug, Default)]
struct StereoRamp {
    t_l: f32,
    t_r: f32,
    c_l: f32,
    c_r: f32,
    coef: f32,
}

impl StereoRamp {
    fn settled(&mut self) -> bool {
        if !((self.t_l - self.c_l).abs() >= RAMP_EPS) && !((self.t_r - self.c_r).abs() >= RAMP_EPS) {
            self.c_l = self.t_l;
            self.c_r = self.t_r;
            true
        } else {
            false
        }
    }

    fn mul(&mut self, i_l: &[f32], i_r: &[f32], o_l: &mut [f32], o_r: &mut [f32], n: usize) {
        if self.settled() {
            if self.t_l == 0.0
                && self.t_r == 0.0
                && !self.t_l.is_sign_negative()
                && !self.t_r.is_sign_negative()
            {
                o_l[..n].fill(0.0);
                o_r[..n].fill(0.0);
            } else {
                for i in 0..n {
                    o_l[i] = i_l[i] * self.t_l;
                    o_r[i] = i_r[i] * self.t_r;
                }
            }
            return;
        }
        let mut d_l = self.c_l - self.t_l;
        let mut d_r = self.c_r - self.t_r;
        for i in 0..n {
            d_l *= self.coef;
            d_r *= self.coef;
            o_l[i] = i_l[i] * (d_l + self.t_l);
            o_r[i] = i_r[i] * (d_r + self.t_r);
        }
        self.c_l = d_l + self.t_l;
        self.c_r = d_r + self.t_r;
    }

    fn mul_in_place(&mut self, buf_l: &mut [f32], buf_r: &mut [f32], n: usize) {
        if self.settled() {
            if self.t_l == 0.0
                && self.t_r == 0.0
                && !self.t_l.is_sign_negative()
                && !self.t_r.is_sign_negative()
            {
                buf_l[..n].fill(0.0);
                buf_r[..n].fill(0.0);
            } else {
                for i in 0..n {
                    buf_l[i] *= self.t_l;
                    buf_r[i] *= self.t_r;
                }
            }
            return;
        }
        let mut d_l = self.c_l - self.t_l;
        let mut d_r = self.c_r - self.t_r;
        for i in 0..n {
            d_l *= self.coef;
            d_r *= self.coef;
            buf_l[i] *= d_l + self.t_l;
            buf_r[i] *= d_r + self.t_r;
        }
        self.c_l = d_l + self.t_l;
        self.c_r = d_r + self.t_r;
    }

    fn mul_add(&mut self, i_l: &[f32], i_r: &[f32], o_l: &mut [f32], o_r: &mut [f32], n: usize) {
        if self.settled() {
            if self.t_l.to_bits() != 0 || self.t_r.to_bits() != 0 {
                for i in 0..n {
                    o_l[i] = i_l[i] * self.t_l + o_l[i];
                    o_r[i] = i_r[i] * self.t_r + o_r[i];
                }
            }
            return;
        }
        let mut d_l = self.c_l - self.t_l;
        let mut d_r = self.c_r - self.t_r;
        for i in 0..n {
            d_l *= self.coef;
            d_r *= self.coef;
            o_l[i] = i_l[i] * (d_l + self.t_l) + o_l[i];
            o_r[i] = i_r[i] * (d_r + self.t_r) + o_r[i];
        }
        self.c_l = d_l + self.t_l;
        self.c_r = d_r + self.t_r;
    }

    fn values(&mut self, o_l: &mut [f32], o_r: &mut [f32], n: usize) {
        let mut d_l = self.c_l - self.t_l;
        let mut d_r = self.c_r - self.t_r;
        for i in 0..n {
            d_l *= self.coef;
            d_r *= self.coef;
            o_l[i] = d_l + self.t_l;
            o_r[i] = d_r + self.t_r;
        }
        self.c_l = d_l + self.t_l;
        self.c_r = d_r + self.t_r;
    }

    fn all_zero(&self) -> bool {
        self.t_l.to_bits() == 0
            && self.t_r.to_bits() == 0
            && self.c_l.to_bits() == 0
            && self.c_r.to_bits() == 0
    }
}

#[inline]
fn note_hz(v: i32) -> f32 {
    f32_v((((v as f32) * 0.01f32) as f64 * LN2).exp() * (16.3515987f32 as f64))
}

#[inline]
fn pan_law(pan: f32, v: f32) -> (f32, f32) {
    let t = (1.0f64 + (pan as f64)) * 0.78539816339744830961566;
    ((t.cos() * (v as f64)) as f32, (t.sin() * (v as f64)) as f32)
}

#[derive(Clone, Debug)]
pub struct HarmorRackSettings {
    pub g: [i32; 53],
    pub order: [i32; 6],
    pub distortion: i32,
    pub precision: i32,
    pub fs: f64,
    pub bpm: f64,
    pub comp: Option<Arc<MaximusPreset>>,
    pub comp_mix: i32,
}

impl Default for HarmorRackSettings {
    fn default() -> Self {
        Self {
            g: [0; 53],
            order: [0, 1, 2, 3, 4, 5],
            distortion: 0,
            precision: 0,
            fs: 44100.0,
            bpm: 120.0,
            comp: None,
            comp_mix: 1000,
        }
    }
}

pub struct HarmorRack {
    s: HarmorRackSettings,
    fs: f64,
    list: [i32; 6],
    count: usize,
    counter: i32,
    reload: i32,
    on: bool,
    quiet_for: i64,
    quiet_needed: i64,

    dist_type: i32,
    stages: usize,
    f_factor: usize,
    bias: StereoRamp,
    drive: StereoRamp,
    dry: StereoRamp,
    wet: StereoRamp,
    bias_flag: bool,
    post: bool,
    q_mul: f32,
    q_inv: f32,
    up: [Halfband; 3],
    down: [Halfband; 3],
    post_lp: [Biquad; 2],
    dc_c2: f32,
    dc_c1: f32,
    dc_v: [f64; 2],
    dc_p: [f64; 2],

    chorus: Option<ChorusUnit>,

    delay_on: bool,
    delay_loop: bool,
    d_mode: i32,
    d: usize,
    s0: usize,
    rp: usize,
    o_l: usize,
    o_r: usize,
    fb_target: f32,
    fb_cur: f32,
    max_step: f32,
    ring_l: Vec<f32>,
    ring_r: Vec<f32>,
    in_gain: StereoRamp,
    d_filt: [Biquad; 2],
    d_filt_on: [bool; 2],

    reverb: Option<PlateReverb>,
    rev_wet: StereoRamp,

    comp: Option<Maximus>,

    x_l: Vec<f32>,
    x_r: Vec<f32>,
    a_l: Vec<f32>,
    a_r: Vec<f32>,
    b_l: Vec<f32>,
    b_r: Vec<f32>,
    c_l: Vec<f32>,
    c_r: Vec<f32>,
    t_l: [f32; MAX_BLOCK],
    t_r: [f32; MAX_BLOCK],
    mono: [f32; MAX_BLOCK],
}

impl std::fmt::Debug for HarmorRack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HarmorRack").field("on", &self.on).field("fs", &self.fs).finish_non_exhaustive()
    }
}

impl Default for HarmorRack {
    fn default() -> Self {
        Self::new()
    }
}

impl HarmorRack {
    pub const MAX_BLOCK: usize = MAX_BLOCK;

    pub fn new() -> Self {
        Self {
            s: HarmorRackSettings::default(),
            fs: 44100.0,
            list: [0; 6],
            count: 0,
            counter: 0,
            reload: 0,
            on: false,
            quiet_for: 0,
            quiet_needed: 0,
            dist_type: 0,
            stages: 1,
            f_factor: 2,
            bias: StereoRamp::default(),
            drive: StereoRamp::default(),
            dry: StereoRamp::default(),
            wet: StereoRamp::default(),
            bias_flag: false,
            post: false,
            q_mul: 0.0,
            q_inv: 0.0,
            up: [Halfband::default(); 3],
            down: [Halfband::default(); 3],
            post_lp: [Biquad::default(); 2],
            dc_c2: 0.0,
            dc_c1: 0.96,
            dc_v: [0.0; 2],
            dc_p: [0.0; 2],
            chorus: None,
            delay_on: false,
            delay_loop: false,
            d_mode: 0,
            d: 1,
            s0: 1,
            rp: 0,
            o_l: 0,
            o_r: 0,
            fb_target: 0.5,
            fb_cur: 0.0,
            max_step: 0.001,
            ring_l: Vec::new(),
            ring_r: Vec::new(),
            in_gain: StereoRamp::default(),
            d_filt: [Biquad::default(); 2],
            d_filt_on: [false; 2],
            reverb: None,
            rev_wet: StereoRamp::default(),
            comp: None,
            x_l: vec![0.0; MAX_FRAMES],
            x_r: vec![0.0; MAX_FRAMES],
            a_l: vec![0.0; MAX_FRAMES],
            a_r: vec![0.0; MAX_FRAMES],
            b_l: vec![0.0; MAX_FRAMES],
            b_r: vec![0.0; MAX_FRAMES],
            c_l: vec![0.0; MAX_FRAMES],
            c_r: vec![0.0; MAX_FRAMES],
            t_l: [0.0; MAX_BLOCK],
            t_r: [0.0; MAX_BLOCK],
            mono: [0.0; MAX_BLOCK],
        }
    }

    pub fn prepare(&mut self, settings: &HarmorRackSettings) {
        self.s = settings.clone();
        self.fs = settings.fs;
        let g = &settings.g;
        let ramp_coef = f32_v((ln001() / (0.015 * self.fs)).exp());
        self.dist_type = settings.distortion;
        self.reload = rint((if self.dist_type > 0 { 0x212 } else { 0x1e }) as f64 * 0.001 * self.fs) as i32;
        self.chorus = None;
        if g[32] > 0 {
            let m = (g[38].abs() as f32) * 0.001f32;
            let sign = if g[38] == 0 {
                0.0f32
            } else if g[38] < 0 {
                -1.0f32
            } else {
                1.0f32
            };
            let ch = ChorusUnit::new(
                g[32],
                (g[33] as f32) * 0.0009765625f32,
                (g[34] as f32) * 0.0009765625f32,
                (g[35] as f32) * 0.0078125f32,
                (g[36] as f32) * 0.0078125f32,
                (g[37] as f32) * 0.0078125f32,
                g5(m),
                sign * g5(1.0f32 - m),
                self.fs,
            );
            self.reload += 384 + ch.max_delay;
            self.chorus = Some(ch);
        }
        self.counter = self.reload;

        self.stages = (settings.precision + 1).clamp(1, 3) as usize;
        self.f_factor = 1usize << self.stages;
        for h in &mut self.up {
            h.reset();
        }
        for h in &mut self.down {
            h.reset();
        }
        self.dc_v = [0.0; 2];
        self.dc_p = [0.0; 2];
        self.dc_c2 = f32_v((44100.0 / self.fs) * 2.2834999999999997e-05);
        if self.dist_type > 0 {
            self.setup_distortion(g);
        }
        self.post = self.dist_type > 0 && g[21] != 1100;
        if self.post {
            let f = note_hz(g[21]).min(f32_v(0.4999 * self.fs) * (self.f_factor as f32));
            for q in &mut self.post_lp {
                q.design(
                    1,
                    (f as f64) * ((2.0 * PI / self.fs) / (self.f_factor as f64)),
                    0.70710678118654746,
                );
                q.reset();
            }
        }
        let dist_coef = f32_v((ln001() / (((self.f_factor * 15) as f64) * 0.001 * self.fs)).exp());
        self.bias.coef = dist_coef;
        self.drive.coef = dist_coef;
        self.dry.coef = dist_coef;
        self.wet.coef = dist_coef;

        self.delay_on = g[39] > 0;
        if self.delay_on {
            self.d_mode = g[40].clamp(0, 2);
            let off_ms = f32_v((((g[43].abs() as f64) * 0.015625 * LN2).exp() - 1.0) * 1.9607843137254901);
            let off = rint((off_ms as f64) * 0.001 * self.fs) as usize;
            let t = if g[42] < 0 {
                (((g[42] as f64) * -0.010416666666666666 * LN2).exp() - 1.0) * 0.06666666666666667
            } else {
                ((g[42] as f64) * 0.3125) / ((settings.bpm as f32) as f64)
            };
            self.d = (rint(((t as f32) * (self.fs as f32)) as f64) as usize).max(1);
            self.o_l = if g[43] > 0 { 0 } else { off };
            self.o_r = if g[43] > 0 { off } else { 0 };
            self.s0 = off + 384 + self.d;
            self.ring_l.assign_zeros(self.s0);
            self.ring_r.assign_zeros(self.s0);
            self.rp = 0;
            self.fb_target = (g[41] as f32) * 0.001f32;
            self.fb_cur = 0.5f32;
            self.max_step = f32_v(0.001 * 44100.0 / self.fs);
            let mut vol = (g[44] as f32) * 0.001f32;
            vol = vol * vol * vol;
            let mut pan = (g[45] as f32) * 0.0078125f32;
            if self.d_mode > 0 {
                pan = -pan;
            }
            if pan == 0.0f32 && !pan.is_sign_negative() {
                self.in_gain.t_l = vol;
                self.in_gain.t_r = vol;
            } else if vol == 0.0f32 {
                self.in_gain.t_l = 0.0f32;
                self.in_gain.t_r = 0.0f32;
            } else {
                let (l, r) = pan_law(pan, vol * 1.41421354f32);
                self.in_gain.t_l = l;
                self.in_gain.t_r = r;
            }
            self.in_gain.c_l = 0.0f32;
            self.in_gain.c_r = 0.0f32;
            self.in_gain.coef = ramp_coef;
            self.delay_loop = g[48] > 0;
            let types = [4, 1];
            for k in 0..2 {
                self.d_filt_on[k] = g[46 + k] != (k as i32) * 1050;
                if self.d_filt_on[k] {
                    let f = note_hz(g[46 + k]).min(f32_v(0.4999 * self.fs));
                    self.d_filt[k].design(types[k], (f as f64) * (2.0 * PI / self.fs), 1.0);
                    self.d_filt[k].reset();
                }
            }
        }

        self.reverb = None;
        if g[22] > 0 {
            let rate = self.fs as i64;
            let pre = if g[25] < 0 {
                (((g[25] as f64) * -0.015625 * LN2).exp() - 1.0) * 0.015873015873015872
            } else {
                ((g[25] as f64) * 0.3125) / ((settings.bpm as f32) as f64)
            };
            let pre_s = rint(pre * (rate as f64)) as i32;
            let decay = f32_v((((g[28] as f32) * 0.01f32) as f64 * LN2).exp() * 0.1 * (rate as f64));
            let lc = if g[23] > 0 { note_hz(g[23]) } else { 0.0f32 };
            let hz100 = |v: i32| -> f32 {
                if v < 1050 {
                    f32_v((((v as f32) * 0.01f32) as f64 * LN2).exp() * (16.3515987f32 as f64) * 0.01f32 as f64)
                } else {
                    0.0f32
                }
            };
            self.reverb = Some(make_reverb_unit(
                lc,
                hz100(g[24]),
                pre_s,
                g[26],
                g[27],
                decay,
                hz100(g[29]),
                g[30],
                self.fs,
            ));
            let w = ((g[31] as f32) * 0.001f32) as f64;
            let target = f32_v(w * w * w * 0.5);
            self.rev_wet.t_l = target;
            self.rev_wet.t_r = target;
            self.rev_wet.c_l = 0.0f32;
            self.rev_wet.c_r = 0.0f32;
            self.rev_wet.coef = ramp_coef;
        }

        self.comp = None;
        if let Some(pr) = &settings.comp {
            if pr.valid {
                self.comp = Some(Maximus::new(pr.clone(), self.fs, settings.comp_mix));
            }
        }

        self.count = 0;
        for &t in &settings.order {
            let present = match t {
                0 => self.dist_type > 0,
                1 => self.chorus.is_some(),
                2 => self.delay_on,
                3 => self.reverb.is_some(),
                4 => true,
                _ => self.comp.is_some(),
            };
            if present && self.count < 6 {
                self.list[self.count] = t;
                self.count += 1;
            }
        }
        self.on = self.dist_type > 0
            || self.chorus.is_some()
            || self.delay_on
            || self.reverb.is_some()
            || self.comp.is_some();
        self.quiet_needed = (0.25 * self.fs) as i64
            + (self.reload as i64)
            + if self.delay_on {
                (self.d * 2 + self.o_l + self.o_r) as i64
            } else {
                0
            }
            + self.reverb.as_ref().map_or(0, |r| {
                (r.pre.len() as i64) + (r.l[5] as i64) + (r.l[9] as i64)
            })
            + ((1.6 * self.fs) as i64);
        self.quiet_for = self.quiet_needed;
    }

    pub fn enabled(&self) -> bool {
        self.on
    }

    fn setup_distortion(&mut self, g: &[i32; 53]) {
        let ty = self.dist_type;
        let v = (g[19] as f32) * 0.001f32;
        let vol = if v == 1.0f32 {
            1.0f32
        } else {
            f32_v((((v * 1.09861231f32) as f64).exp() - 1.0) * (0.5f32 as f64))
        };
        let mix_f = (g[20] as f32) * 0.001f32;
        self.dry.t_l = mix_f;
        self.dry.t_r = mix_f;
        let d12 = (vol as f64) * (1.0 - (mix_f as f64).abs());
        let g17 = g[17];
        self.bias_flag = true;
        let dr: f32;
        let wt: f32;
        if (1..=3).contains(&ty) {
            let d = (((g17 as f32) * 0.01f32 - 4.0f32) as f64 * LN2).exp();
            dr = f32_v(d * PI);
            wt = f32_v(d12 / (d.tanh() * PI));
        } else if ty == 4 {
            let d = (((g17 as f32) * 0.01f32 - 2.0f32) as f64 * LN2).exp();
            let t = (d * 4.0).tanh();
            dr = f32_v(d * PI);
            wt = f32_v(d12 / (t * t * t * PI));
        } else if ty == 5 {
            let d = (((g17 as f64) * 0.025 - 5.0) * LN2).exp();
            dr = f32_v(d);
            wt = f32_v(d12 / ((d + 1.0).ln() * (((g17 as f32) * 0.001f32 + 1.0f32) as f64)));
        } else if ty == 6 {
            let d = (((g17 as f64) * 0.005 - 3.0) * LN2).exp();
            dr = f32_v(d * PI);
            wt = f32_v(d12 / (d.tanh() * PI));
        } else if ty == 7 {
            let d = (((g17 as f64) * 0.002 - 1.0) * LN2).exp() * PI;
            dr = f32_v(d * d);
            wt = f32_v(d12 / d.sqrt());
        } else if ty == 8 {
            let d = (((g17 as f32) * 0.01f32 - 4.0f32) as f64 * LN2).exp();
            dr = f32_v(d * PI);
            wt = f32_v(d12 / (d.tanh() * PI));
        } else if ty == 9 {
            let b = f32_v(((g[18] as f64) * 0.004 * LN2).exp());
            self.bias.t_l = b;
            self.bias.t_r = b;
            dr = f32_v(((7.0 - (g17 as f64) * 0.007) * LN2).exp() * PI);
            wt = f32_v(d12 / ((dr * b) as f64));
            self.bias_flag = false;
        } else if ty == 10 {
            dr = f32_v(((9.0 - (g17 as f64) * 0.007) * LN2).exp());
            wt = f32_v(d12 / (dr as f64));
        } else {
            let q = f32_v(((g[18] as f64) * 0.02 * LN2).exp() * 1024.0);
            dr = q;
            self.q_mul = f32_v(((10.0 - (g17 as f64) * 0.007) * LN2).exp() / ((q + 1.0f32) as f64).ln());
            self.q_inv = 1.0f32 / self.q_mul;
            wt = f32_v(d12 / (q as f64));
            self.bias_flag = false;
        }
        self.drive.t_l = dr;
        self.drive.t_r = dr;
        self.wet.t_l = wt;
        self.wet.t_r = wt;
        if self.bias_flag {
            let b = ((g[18] as f64) * 0.002) as f32;
            let f = if ty == 8 { b * b * dr } else { f32_v(((b * b) as f64) * 0.75) };
            self.bias.t_l = f;
            self.bias.t_r = if b <= 0.0f32 { -f } else { f };
            self.bias_flag = ty != 8;
        }
        for r in [&mut self.bias, &mut self.drive, &mut self.dry, &mut self.wet] {
            r.c_l = r.t_l;
            r.c_r = r.t_r;
        }
    }

    fn distortion(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        let mut m = n;
        let mut k = 0usize; // 0 => a_l/a_r, 1 => b_l/b_r
        let mut have_src = false;
        for st in (0..self.stages).rev() {
            if !have_src {
                if k == 0 {
                    self.up[st].up(l, r, &mut self.a_l, &mut self.a_r, m);
                } else {
                    self.up[st].up(l, r, &mut self.b_l, &mut self.b_r, m);
                }
                have_src = true;
            } else if k == 0 {
                self.up[st].up(&self.b_l, &self.b_r, &mut self.a_l, &mut self.a_r, m);
            } else {
                self.up[st].up(&self.a_l, &self.a_r, &mut self.b_l, &mut self.b_r, m);
            }
            m *= 2;
            k ^= 1;
        }
        // The last written buffer is `1 - k`
        let in_a = (1 - k) == 0;
        let (xl, xr, other_l, other_r) = if in_a {
            (&mut self.a_l[..], &mut self.a_r[..], &mut self.b_l[..], &mut self.b_r[..])
        } else {
            (&mut self.b_l[..], &mut self.b_r[..], &mut self.a_l[..], &mut self.a_r[..])
        };
        self.dry.mul(xl, xr, &mut self.x_l, &mut self.x_r, m);
        if self.bias_flag && !self.bias.all_zero() {
            self.bias.values(&mut self.c_l, &mut self.c_r, m);
            for i in 0..m {
                xl[i] = self.c_l[i] + xl[i];
                xr[i] = self.c_r[i] + xr[i];
            }
        }
        self.drive.mul_in_place(xl, xr, m);
        Self::shape(
            self.dist_type,
            self.q_mul,
            self.q_inv,
            &mut self.bias,
            xl,
            xr,
            &mut self.c_l,
            &mut self.c_r,
            other_l,
            other_r,
            m,
        );
        self.wet.mul_add(&self.c_l, &self.c_r, &mut self.x_l, &mut self.x_r, m);
        if self.post {
            biquad_chain_in_place(&mut self.post_lp, &mut self.x_l, &mut self.x_r, m);
        }
        for st in (0..self.stages).rev() {
            m /= 2;
            if st == 0 {
                self.down[st].down(&self.x_l, &self.x_r, xl, xr, m);
            } else {
                self.down[st].down(&self.x_l, &self.x_r, other_l, other_r, m);
                self.x_l[..m].copy_from_slice(&other_l[..m]);
                self.x_r[..m].copy_from_slice(&other_r[..m]);
            }
        }
        let ch = [xl as &[f32], xr as &[f32]];
        let mut out = [l, r];
        let c2 = self.dc_c2 as f64;
        let c1 = self.dc_c1 as f64;
        for c in 0..2 {
            let mut v = self.dc_v[c];
            let mut pp = self.dc_p[c];
            for i in 0..n {
                let x = ch[c][i] as f64;
                v = v + (x - pp) * c2;
                pp = pp + v;
                v = v * c1;
                out[c][i] = (x - pp) as f32;
            }
            self.dc_v[c] = v;
            self.dc_p[c] = pp;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shape(
        dist_type: i32,
        q_mul: f32,
        q_inv: f32,
        bias: &mut StereoRamp,
        xl: &[f32],
        xr: &[f32],
        yl: &mut [f32],
        yr: &mut [f32],
        bl: &mut [f32],
        br: &mut [f32],
        m: usize,
    ) {
        let sgn1 = |x: f32| -> f32 { if x.is_sign_negative() { -1.0f32 } else { 1.0f32 } };
        let ch = [xl, xr];
        let mut out = [yl as &mut [f32], yr as &mut [f32]];
        for c in 0..2 {
            let x = ch[c];
            let y = &mut out[c];
            match dist_type {
                1 => {
                    for i in 0..m {
                        y[i] = x[i].tanh();
                    }
                }
                2 => {
                    for i in 0..m {
                        y[i] = x[i].tanh().exp() + -1.0f32;
                    }
                }
                3 => {
                    for i in 0..m {
                        y[i] = (x[i].exp() + -1.0f32).tanh();
                    }
                }
                4 => {
                    for i in 0..m {
                        let t = x[i].tanh();
                        y[i] = t * (t * t);
                    }
                }
                5 => {
                    for i in 0..m {
                        y[i] = (x[i].abs() + 1.0f32).ln() * sgn1(x[i]);
                    }
                }
                6 => {
                    for i in 0..m {
                        y[i] = ((x[i] * x[i]) * x[i]).tanh().cbrt();
                    }
                }
                7 => {
                    for i in 0..m {
                        y[i] = x[i].abs().sqrt().sin() * sgn1(x[i]);
                    }
                }
                9 => {
                    for i in 0..m {
                        y[i] = x[i].sin();
                    }
                }
                10 => {
                    for i in 0..m {
                        y[i] = x[i].round();
                    }
                }
                8 => {}
                _ => {
                    for i in 0..m {
                        let l = (x[i].abs() + 1.0f32).ln() * q_mul;
                        y[i] = (l.round() * q_inv).exp_m1() * sgn1(x[i]);
                    }
                }
            }
        }
        let [yl, yr] = out;
        if dist_type == 8 {
            bias.values(bl, br, m);
            for i in 0..m {
                yl[i] = xl[i].tanh();
                yr[i] = xr[i].tanh();
                let mut ul = xl[i] + bl[i];
                let mut ur = xr[i] + br[i];
                yl[i] *= ul.tanh();
                yr[i] *= ur.tanh();
                ul += bl[i];
                ur += br[i];
                yl[i] *= ul.tanh();
                yr[i] *= ur.tanh();
            }
        } else if dist_type == 9 {
            bias.mul_add(xl, xr, yl, yr, m);
        }
    }

    fn delay(&mut self, l: &mut [f32], r: &mut [f32], n: usize, active: bool) {
        let mut at = 0;
        while at < n {
            let c = 384.min(n - at);
            let tl = &mut self.t_l[at..at + c];
            let tr = &mut self.t_r[at..at + c];
            if !active {
                self.in_gain.c_l = self.in_gain.t_l;
                self.in_gain.c_r = self.in_gain.t_r;
            } else {
                self.in_gain.mul(&l[at..at + c], &r[at..at + c], tl, tr, c);
                if !self.delay_loop {
                    for k in 0..2 {
                        if self.d_filt_on[k] {
                            self.d_filt[k].process_in_place(tl, tr, c);
                        }
                    }
                }
                let w = self.rp + self.d;
                for i in 0..c {
                    let il = (w + self.o_l + i) % self.s0;
                    self.ring_l[il] += tl[i];
                    let ir = (w + self.o_r + i) % self.s0;
                    self.ring_r[ir] += tr[i];
                }
            }
            let mut left = c;
            let mut o = 0usize;
            while left > 0 {
                let seg = self.d.min(self.s0 - self.rp).min(left);
                if self.delay_loop {
                    for k in 0..2 {
                        if self.d_filt_on[k] {
                            self.d_filt[k].process_in_place(
                                &mut self.ring_l[self.rp..self.rp + seg],
                                &mut self.ring_r[self.rp..self.rp + seg],
                                seg,
                            );
                        }
                    }
                }
                let start = self.fb_cur;
                let mut step = self.fb_target - start;
                if step != 0.0f32 {
                    self.fb_cur = self.fb_target;
                    step /= seg as f32;
                    if self.max_step < step.abs() {
                        step = self.max_step.copysign(step);
                        self.fb_cur = start + step * (seg as f32);
                        if self.fb_cur.abs() < 5.960464477539063e-08f32 {
                            self.fb_cur = 0.0f32;
                            step = -start / (seg as f32);
                        }
                    }
                }
                let mut g = start;
                for i in 0..seg {
                    let r_idx = self.rp;
                    let mut w = self.rp + self.d;
                    if w >= self.s0 {
                        w -= self.s0;
                    }
                    let a = self.ring_l[r_idx];
                    let b = self.ring_r[r_idx];
                    self.ring_l[r_idx] = 0.0;
                    self.ring_r[r_idx] = 0.0;
                    let (out_l, out_r, fl, fr) = if self.d_mode == 1 {
                        (b, a, a, b)
                    } else if self.d_mode == 2 {
                        (b, a, b, a)
                    } else {
                        (a, b, a, b)
                    };
                    tl[o + i] = out_l;
                    tr[o + i] = out_r;
                    let u = fl * g + self.ring_l[w];
                    let v = fr * g + self.ring_r[w];
                    self.ring_l[w] = if u.abs() < 5.960464477539063e-08f32 { 0.0 } else { u };
                    self.ring_r[w] = if v.abs() < 5.960464477539063e-08f32 { 0.0 } else { v };
                    g += step;
                    self.rp += 1;
                    if self.rp >= self.s0 {
                        self.rp = 0;
                    }
                }
                left -= seg;
                o += seg;
            }
            for i in 0..c {
                l[at + i] += tl[i];
                r[at + i] += tr[i];
            }
            at += 384;
        }
    }

    pub fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        fx_l: Option<&[f32]>,
        fx_r: Option<&[f32]>,
        n: usize,
        voices: bool,
    ) {
        if voices {
            self.counter = self.reload;
        } else if self.counter > 0 {
            self.counter -= n as i32;
        }
        let mut active = self.counter;
        for k in 0..self.count {
            match self.list[k] {
                0 => {
                    if active >= 1 {
                        self.distortion(left, right, n);
                    }
                }
                1 => {
                    if let Some(ch) = &mut self.chorus {
                        if active < 1 {
                            ch.advance(n);
                        } else {
                            ch.process(left, right, &mut self.t_l, &mut self.t_r, n);
                            if ch.dry != 1.0f32 {
                                for i in 0..n {
                                    left[i] *= ch.dry;
                                    right[i] *= ch.dry;
                                }
                            }
                            for i in 0..n {
                                left[i] += self.t_l[i];
                                right[i] += self.t_r[i];
                            }
                        }
                    }
                }
                2 => {
                    self.delay(left, right, n, active >= 1);
                    active = 0x7fffffff;
                }
                3 => {
                    if let Some(rev) = &mut self.reverb {
                        for i in 0..n {
                            self.mono[i] = left[i] + right[i];
                        }
                        rev.process(&self.mono, &mut self.t_l, &mut self.t_r, n);
                        self.rev_wet.mul_add(&self.t_l, &self.t_r, left, right, n);
                        active = 0x7fffffff;
                    }
                }
                4 => {
                    if let (Some(fl), Some(fr)) = (fx_l, fx_r) {
                        for i in 0..n {
                            left[i] += fl[i];
                            right[i] += fr[i];
                        }
                    }
                }
                _ => {
                    if let Some(comp) = &mut self.comp {
                        comp.process(left, right, n);
                        active = 0x7fffffff;
                    }
                }
            }
        }
        let mut peak = 0.0f32;
        for i in 0..n {
            peak = peak.max(left[i].abs().max(right[i].abs()));
        }
        if voices || peak > 1.0e-7f32 {
            self.quiet_for = 0;
        } else {
            self.quiet_for += n as i64;
        }
    }

    pub fn advance(&mut self, n: i32) {
        if self.counter > 0 {
            self.counter -= n;
        }
        if let Some(ch) = &mut self.chorus {
            ch.advance(n as usize);
        }
        if self.delay_on {
            self.in_gain.c_l = self.in_gain.t_l;
            self.in_gain.c_r = self.in_gain.t_r;
            self.fb_cur = self.fb_target;
        }
        if self.reverb.is_some() {
            self.rev_wet.c_l = self.rev_wet.t_l;
            self.rev_wet.c_r = self.rev_wet.t_r;
        }
        if let Some(comp) = &mut self.comp {
            comp.silence(n);
        }
    }

    pub fn quiet(&self) -> bool {
        !self.on || self.quiet_for >= self.quiet_needed
    }
}

// =================================================================================================================
// MaximusProcessor (standalone Maximus / Soundgoodizer / Vocodex SG stage)
// =================================================================================================================

pub struct MaximusProcessor {
    engine: Option<Maximus>,
    metering: bool,
    latency: AtomicI32,
}

impl Default for MaximusProcessor {
    fn default() -> Self {
        Self::new()
    }
}

impl MaximusProcessor {
    pub fn new() -> Self {
        Self { engine: None, metering: false, latency: AtomicI32::new(0) }
    }

    pub fn prepare(
        &mut self,
        preset: Option<Arc<MaximusPreset>>,
        sample_rate: f64,
        mix_parameter: i32,
    ) {
        let Some(pr) = preset else {
            self.engine = None;
            self.latency.store(0, Ordering::Relaxed);
            return;
        };
        let eng = Maximus::new(pr, sample_rate, mix_parameter);
        let lat = eng.latency();
        self.engine = Some(eng);
        self.latency.store(lat, Ordering::Relaxed);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        let Some(eng) = &mut self.engine else {
            return;
        };
        eng.metering = self.metering;
        if self.metering {
            eng.meter_peaks = [0.0; 8];
        }
        let mut done = 0;
        while done < n {
            let len = MAX_BLOCK.min(n - done);
            eng.process(&mut left[done..done + len], &mut right[done..done + len], len);
            done += len;
        }
        self.latency.store(eng.latency(), Ordering::Relaxed);
    }

    pub fn reset(&mut self) {
        if let Some(eng) = &mut self.engine {
            eng.reset();
            self.latency.store(eng.latency(), Ordering::Relaxed);
        } else {
            self.latency.store(0, Ordering::Relaxed);
        }
    }

    pub fn latency_samples(&self) -> i32 {
        self.latency.load(Ordering::Relaxed)
    }

    pub fn set_metering(&mut self, on: bool) {
        self.metering = on;
    }

    pub fn band_peak(&self, band: usize, out: bool) -> f32 {
        let Some(eng) = &self.engine else {
            return 0.0;
        };
        if band > 3 {
            return 0.0;
        }
        eng.meter_peaks[2 * band + if out { 1 } else { 0 }]
    }
}

pub fn maximus_mix_parameter(preset: &MaximusPreset) -> i32 {
    preset.p[5]
}

pub fn kernels_match_reference(mut seed: u32) -> bool {
    let mut rnd = || -> f64 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 8) as f64) / 16777216.0
    };
    const MAX_N: usize = 300;
    let mut xl = [0.0f32; MAX_N];
    let mut xr = [0.0f32; MAX_N];
    let mut yl = [0.0f32; MAX_N];
    let mut yr = [0.0f32; MAX_N];
    let mut al = [0.0f32; 2 * MAX_N];
    let mut ar = [0.0f32; 2 * MAX_N];
    let mut bl = [0.0f32; 2 * MAX_N];
    let mut br = [0.0f32; 2 * MAX_N];
    let same_f32 = |a: &[f32], b: &[f32]| -> bool {
        a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.to_bits() == y.to_bits())
    };
    let same_f64 = |a: &[f64], b: &[f64]| -> bool {
        a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.to_bits() == y.to_bits())
    };

    for count in 0..=9usize {
        for n in [1usize, 37, 128, MAX_N] {
            for in_place in [false, true] {
                let mut a = [Biquad::default(); 9];
                for k in 0..count {
                    a[k].design(
                        if k % 3 == 0 { 1 } else if k % 3 == 1 { 4 } else { 5 },
                        0.05 + 2.5 * rnd(),
                        0.5 + rnd(),
                    );
                    for v in &mut a[k].s {
                        *v = if rnd() < 0.2 { 1.0e-9 * rnd() } else { rnd() - 0.5 };
                    }
                }
                let mut b = a;
                for i in 0..n {
                    xl[i] = if i % 89 == 0 {
                        0.0f32
                    } else {
                        ((rnd() - 0.5) as f32) * if i % 7 == 0 { 1.0e-7f32 } else { 1.0f32 }
                    };
                    xr[i] = if i % 61 == 0 { -0.0f32 } else { (rnd() - 0.5) as f32 };
                }
                yl[..n].copy_from_slice(&xl[..n]);
                yr[..n].copy_from_slice(&xr[..n]);
                let mut ol = [0.0f32; MAX_N];
                let mut orr = [0.0f32; MAX_N];
                let mut pl = [0.0f32; MAX_N];
                let mut pr = [0.0f32; MAX_N];
                if count == 0 && !in_place {
                    ol[..n].copy_from_slice(&xl[..n]);
                    orr[..n].copy_from_slice(&xr[..n]);
                }
                if in_place {
                    for stage in &mut a[..count] {
                        stage.process_in_place(&mut xl, &mut xr, n);
                    }
                    biquad_chain_in_place(&mut b[..count], &mut yl, &mut yr, n);
                    if !same_f32(&xl[..n], &yl[..n]) || !same_f32(&xr[..n], &yr[..n]) {
                        return false;
                    }
                } else {
                    for (k, stage) in a[..count].iter_mut().enumerate() {
                        if k == 0 {
                            stage.process(&xl, &xr, &mut ol, &mut orr, n);
                        } else {
                            stage.process_in_place(&mut ol, &mut orr, n);
                        }
                    }
                    biquad_chain(&mut b[..count], &yl, &yr, &mut pl, &mut pr, n);
                    if !same_f32(&ol[..n], &pl[..n]) || !same_f32(&orr[..n], &pr[..n]) {
                        return false;
                    }
                }
                for k in 0..count {
                    if !same_f64(&a[k].s, &b[k].s) {
                        return false;
                    }
                }

                let mut u = Vec::with_capacity(count);
                for k in 0..count {
                    let c1 = 0.9 + 0.0999 * rnd();
                    let c0 = if in_place {
                        c1
                    } else if k % 2 == 0 {
                        0.0
                    } else {
                        0.5 + 0.4 * rnd()
                    };
                    let s = if rnd() < 0.2 { 0.0 } else { rnd() };
                    u.push(Smoother { c0, c1, s });
                }
                let mut w = u.clone();
                for i in 0..n {
                    xl[i] = xl[i].abs() * if i % 50 < 25 { 1.0 } else { 0.25 };
                    yl[i] = xl[i];
                }
                for m in &mut u {
                    m.run(&mut xl, n);
                }
                smoother_chain(&mut w, &mut yl, n);
                if !same_f32(&xl[..n], &yl[..n]) {
                    return false;
                }
                for k in 0..count {
                    if u[k].s != w[k].s && !(u[k].s.is_nan() && w[k].s.is_nan()) {
                        return false;
                    }
                }
            }
        }
    }

    for n in [1usize, 37, 150] {
        let mut h = Halfband::default();
        for v in &mut h.s {
            *v = if rnd() < 0.2 { 0.0 } else { rnd() - 0.5 };
        }
        let mut g = h;
        for i in 0..n {
            xl[i] = if i % 89 == 0 { 0.0 } else { (rnd() - 0.5) as f32 };
            xr[i] = if i % 61 == 0 { -0.0 } else { (rnd() - 0.5) as f32 };
        }
        for c in 0..2 {
            let st = &mut h.s[12 * c..12 * c + 12];
            let in_c = if c == 0 { &xl[..] } else { &xr[..] };
            let out_c = if c == 0 { &mut al[..] } else { &mut ar[..] };
            for i in 0..n {
                let v = in_c[i] as f64;
                let a = Halfband::chain(&mut st[0..6], v, &Halfband::KA);
                let b = Halfband::chain(&mut st[6..12], v, &Halfband::KB);
                out_c[2 * i] = b as f32;
                out_c[2 * i + 1] = a as f32;
            }
        }
        h.end_block();
        g.up(&xl, &xr, &mut bl, &mut br, n);
        if !same_f32(&al[..2 * n], &bl[..2 * n])
            || !same_f32(&ar[..2 * n], &br[..2 * n])
            || !same_f64(&h.s, &g.s)
        {
            return false;
        }
        for c in 0..2 {
            let st = &mut h.s[12 * c..12 * c + 12];
            let in_c = if c == 0 { &al[..] } else { &ar[..] };
            let out_c = if c == 0 { &mut yl[..] } else { &mut yr[..] };
            for i in 0..n {
                let a = Halfband::chain(&mut st[0..6], in_c[2 * i] as f64, &Halfband::KA);
                let b = Halfband::chain(&mut st[6..12], in_c[2 * i + 1] as f64, &Halfband::KB);
                out_c[i] = ((b + a) * 0.5) as f32;
            }
        }
        h.end_block();
        g.down(&bl, &br, &mut xl, &mut xr, n);
        if !same_f32(&yl[..n], &xl[..n]) || !same_f32(&yr[..n], &xr[..n]) || !same_f64(&h.s, &g.s) {
            return false;
        }
    }
    true
}
