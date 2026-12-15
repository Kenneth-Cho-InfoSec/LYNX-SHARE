//! Port of `src/core/SpreaderEngine.h` and the Spreader section of `src/core/StereoFx.cpp`:
//! FL's Spreader engine (REA_rodada54 §5) — a Faust-built single-precision stereo widener with
//! smoothed controls (two cascaded 2-pole sections per channel for the low/high split, a
//! cross-faded pair of delay taps on the difference signals, and the mid/side reconstruction),
//! plus the effect's state, parameter laws and texts.
//!
//! The engine is single-precision code whose results depend on the order of operations: no FMA
//! contraction (Rust's plain float arithmetic).

use std::any::Any;

use crate::denormals::ScopedFlushDenormals;
use crate::effects::{Effect, EffectParams};

pub const SPREADER_PARAMS: usize = 5;
const FL_BLOCK: usize = 512;

const SP_LO: [i32; 5] = [0, -10000, 1000, 0, 0];
const SP_HI: [i32; 5] = [10000, 10000, 1000000, 1, 1];

fn i32_at(d: &[u8], pos: usize) -> i32 {
    i32::from_le_bytes([d[pos], d[pos + 1], d[pos + 2], d[pos + 3]])
}

fn to_unit(raw: i32, lo: i32, hi: i32) -> f32 {
    (raw.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32
}

fn from_unit(v: f32, lo: i32, hi: i32) -> i32 {
    lo + ((v as f64).clamp(0.0, 1.0) * (hi - lo) as f64).round() as i32
}

/// FL's normalised control value (double, clamped), as the plug-in hands it on.
pub fn spreader_unit(raw: i32, i: usize) -> f64 {
    ((raw - SP_LO[i]) as f64 * (1.0 / (SP_HI[i] - SP_LO[i]) as f64)).clamp(0.0, 1.0)
}

/// Low bypass control → Hz: 0…500 Hz over the first half, 500 Hz…10 kHz over the second, at
/// least 10 Hz.
pub fn spreader_low_hz(unit: f32) -> f32 {
    let mut x = unit as f64;
    let mut lo = 0.0f64;
    let mut hi = 1000.0f64;
    if !(0.5 >= x) {
        x = (x - 0.5) * 2.0;
        lo = 500.0;
        hi = 10000.0;
    }
    let v = if x > 0.0 { x.ln().exp() } else { 0.0 };
    let hz = (lo + (hi - lo) * v) as f32;
    if hz.is_nan() || hz < 10.0f32 {
        10.0
    } else {
        hz
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpreaderState {
    pub width: i32,
    pub separation: i32,
    pub low_bypass: i32,
    pub mono_bass: i32,
    pub enable: i32,
}

impl Default for SpreaderState {
    fn default() -> Self {
        Self { width: 5000, separation: 0, low_bypass: 10990, mono_bass: 0, enable: 1 }
    }
}

/// Record 0xD5: u32 version (0x10002 / 0x10003) + 5 × i32 + editor options (ignored).
pub fn parse_spreader(d: &[u8]) -> Option<SpreaderState> {
    if d.len() < 24 {
        return None;
    }
    let version = i32_at(d, 0) as u32;
    if version != 0x10002 && version != 0x10003 {
        return None;
    }
    Some(SpreaderState {
        width: i32_at(d, 4),
        separation: i32_at(d, 8),
        low_bypass: i32_at(d, 12),
        mono_bass: i32_at(d, 16),
        enable: i32_at(d, 20),
    })
}

pub fn spreader_to_params(s: &SpreaderState, p: &mut [f32]) {
    let raw = [s.width, s.separation, s.low_bypass, s.mono_bass, s.enable];
    for i in 0..5 {
        if i < p.len() {
            p[i] = to_unit(raw[i], SP_LO[i], SP_HI[i]);
        }
    }
}

pub fn spreader_from_params(p: &[f32]) -> SpreaderState {
    let f = |i: usize| from_unit(p.get(i).copied().unwrap_or(0.0), SP_LO[i], SP_HI[i]);
    SpreaderState { width: f(0), separation: f(1), low_bypass: f(2), mono_bass: f(3), enable: f(4) }
}

pub fn spreader_param_text(param: i32, v: f32) -> String {
    if param < 0 || param > 4 {
        return String::new();
    }
    let raw = from_unit(v, SP_LO[param as usize], SP_HI[param as usize]);
    match param {
        0 | 1 => format!("{:.0}%", raw as f64 / 100.0),
        2 => format!("{:.0} Hz", spreader_low_hz(spreader_unit(raw, 2) as f32) as f64),
        _ => {
            if raw != 0 {
                "on".to_string()
            } else {
                "off".to_string()
            }
        }
    }
}

/// The Spreader engine (REA_rodada54 §5): a Faust-built single-precision stereo widener with
/// smoothed controls.
pub struct SpreaderEngine {
    pub width: f32,
    pub separation: f32,
    pub low_bypass: f32,
    pub mono_bass: f32,
    pub enable: f32,
    k: f32,
    k1: f32,
    wc: f32,
    max_delay_f: f32,
    fade_step: f32,
    cb4: f32,
    cc4: f32,
    cb8: f32,
    max_delay: i32,
    lb: f32,
    en: f32,
    w: f32,
    fade: f32,
    fade_step_now: f32,
    s: [f32; 8], // two cascaded 2-pole sections per channel
    b0: f32,
    bc: f32,
    c8: f32,
    d0: f32,
    d8: f32,
    e0: f32,
    sep_now: f32,
    mb_now: f32,
    idx0: i32,
    idx1: i32,
    iota: u32,
    line_a: [f32; 2048],
    line_b: [f32; 2048],
}

impl Default for SpreaderEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SpreaderEngine {
    pub fn new() -> Self {
        Self {
            width: 1.0,
            separation: 0.5,
            low_bypass: 10.0,
            mono_bass: 0.0,
            enable: 0.0,
            k: 0.0,
            k1: 0.0,
            wc: 0.0,
            max_delay_f: 0.0,
            fade_step: 0.0,
            cb4: 0.0,
            cc4: 0.0,
            cb8: 0.0,
            max_delay: 0,
            lb: 0.0,
            en: 0.0,
            w: 0.0,
            fade: 0.0,
            fade_step_now: 0.0,
            s: [0.0; 8],
            b0: 0.0,
            bc: 0.0,
            c8: 0.0,
            d0: 0.0,
            d8: 0.0,
            e0: 0.0,
            sep_now: 0.0,
            mb_now: 0.0,
            idx0: 0,
            idx1: 0,
            iota: 0,
            line_a: [0.0; 2048],
            line_b: [0.0; 2048],
        }
    }

    pub fn constants(&mut self, sample_rate: i32) {
        let r = sample_rate as f32;
        let c0 = (if r > 1.0f32 { r } else { 1.0f32 }).min(192000.0f32);
        let c1 = 1.0f32 / c0;
        self.k = ((c1 * -500.0f32) as f64).exp() as f32;
        self.k1 = 1.0f32 - self.k;
        self.wc = c1 * 3.1415927410125732f32;
        self.max_delay = (c0 * 0.0063492064364254475f32) as i32;
        self.max_delay_f = self.max_delay as f32;
        self.fade_step = 1.0f32 / ((c0 * 0.02321995422244072f32) as i32) as f32;
        let t = ((c1 * 47123.890625f32) as f64).tan() as f32;
        let f = 1.0f32 / t;
        self.cb4 = 1.0f32 - f;
        self.cc4 = f * 0.5f32;
        self.cb8 = 1.0f32 / (f + 1.0f32);
    }

    pub fn clear(&mut self) {
        self.lb = 0.0;
        self.en = 0.0;
        self.w = 0.0;
        self.fade = 0.0;
        self.fade_step_now = 0.0;
        self.s = [0.0; 8];
        self.b0 = 0.0;
        self.bc = 0.0;
        self.c8 = 0.0;
        self.d0 = 0.0;
        self.d8 = 0.0;
        self.e0 = 0.0;
        self.sep_now = 0.0;
        self.mb_now = 0.0;
        self.idx0 = 0;
        self.idx1 = 0;
        self.iota = 0;
        self.line_a = [0.0; 2048];
        self.line_b = [0.0; 2048];
    }

    fn chain(e: f32, t: f32, t2: f32, g: f32, st: &mut [f32; 8], off: usize, hp: &mut f32, low: &mut f32) {
        const SQ8C: f32 = 2.8284270763397217f32;
        let v1 = ((e - (st[off] * t2 + st[off + 1])) * t) * g;
        let na = (v1 + v1) + st[off];
        let u1 = st[off] + v1;
        *hp = e - u1 * SQ8C;
        let w1 = u1 * t;
        let nb = (w1 + w1) + st[off + 1];
        let bb = w1 + st[off + 1];
        let v2 = ((bb - (st[off + 2] * t2 + st[off + 3])) * t) * g;
        let nc = (v2 + v2) + st[off + 2];
        let u2 = st[off + 2] + v2;
        let w2 = u2 * t;
        let nd = (w2 + w2) + st[off + 3];
        *low = st[off + 3] + w2;
        st[off] = na;
        st[off + 1] = nb;
        st[off + 2] = nc;
        st[off + 3] = nd;
    }

    pub fn compute(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        const SQ2: f32 = 1.4142135381698608f32;
        const C796: f32 = 0.7962143421173096f32;
        const C398: f32 = 0.3981071710586548f32;
        let n = n.min(in_l.len()).min(in_r.len()).min(out_l.len()).min(out_r.len());
        let a_lb = self.k1 * self.low_bypass;
        let a_en = self.k1 * self.enable;
        let a_w = self.k1 * self.width;
        let a_sep = self.k1 * self.separation;
        let a_mb = self.k1 * self.mono_bass;
        for i in 0..n {
            self.lb = self.lb * self.k + a_lb;
            let t = ((self.lb * self.wc) as f64).tan() as f32;
            let t2 = t + SQ2;
            let g = 1.0f32 / (t2 * t + 1.0f32);
            self.en = self.en * self.k + a_en;
            let x_l = in_l[i];
            let x_r = in_r[i];
            let (mut hp_l, mut low_l, mut hp_r, mut low_r) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            Self::chain(self.en * x_l, t, t2, g, &mut self.s, 0, &mut hp_l, &mut low_l);
            Self::chain(self.en * x_r, t, t2, g, &mut self.s, 4, &mut hp_r, &mut low_r);
            let io = (self.iota & 2047) as usize;
            self.line_a[io] = (low_r + hp_l) - (hp_r + low_l);
            self.w = self.w * self.k + a_w;
            let iv = (self.w * self.max_delay_f) as i32;
            let x = if self.fade_step_now != 0.0f32 {
                if self.fade > 0.0f32 && self.fade < 1.0f32 {
                    self.fade_step_now
                } else {
                    0.0f32
                }
            } else if self.fade == 0.0f32 {
                if iv != self.idx0 {
                    self.fade_step
                } else {
                    0.0f32
                }
            } else if self.fade == 1.0f32 {
                if iv != self.idx1 {
                    -self.fade_step
                } else {
                    0.0f32
                }
            } else {
                0.0f32
            };
            self.fade_step_now = x;
            let y = self.fade + x;
            let f = (if y >= 1.0f32 { 1.0f32 } else { y }).max(0.0f32);
            let n0 = if self.fade >= 1.0f32 && self.idx1 != iv { iv } else { self.idx0 };
            let n1 = if self.fade <= 0.0f32 && self.idx0 != iv { iv } else { self.idx1 };
            self.fade = f;
            let d1 = (if n0 > 0 { n0 } else { 0 }).min(self.max_delay);
            let d2 = (if n1 > 0 { n1 } else { 0 }).min(self.max_delay);
            let a = self.line_a[(self.iota.wrapping_sub(d1 as u32) & 2047) as usize];
            let b = self.line_a[(self.iota.wrapping_sub(d2 as u32) & 2047) as usize];
            let x10 = ((a - b) * f - a) * self.w;
            let nbc = -(((self.b0 + x10) * 0.5f32 + self.cb4 * self.bc) * self.cb8);
            let nc8 = -(((x10 - self.b0) * self.cc4 + self.cb4 * self.c8) * self.cb8);
            let hps = hp_r + hp_l;
            let lows = low_r + low_l;
            let hx = nc8 * C796 + hps;
            self.line_b[io] = hps - lows;
            let c = self.line_b[(self.iota.wrapping_sub(d1 as u32) & 2047) as usize];
            let d = self.line_b[(self.iota.wrapping_sub(d2 as u32) & 2047) as usize];
            let nd0 = (c - (c - d) * f) * self.w;
            let mb = self.k * self.mb_now + a_mb;
            let sep = self.k * self.sep_now + a_sep;
            let ne0 = ((nd0 - self.d0) * self.cc4 - self.cb4 * self.e0) * self.cb8;
            let nd8 = ((self.d0 + nd0) * 0.5f32 - self.cb4 * self.d8) * self.cb8;
            let mid = (((mb * lows + nbc) + (hx + nbc)) - lows) * 0.5f32;
            let side0 = (lows - ((nbc - (hp_l - low_l)) * 2.0f32 + hx)) * 0.5f32;
            let side = ((side0 + (ne0 + nc8) * C398) + (nd8 + nbc)) * (sep + sep);
            let dry = 1.0f32 - self.en;
            let mono = 1.0f32 - mb;
            out_l[i] = (dry * x_l + mid) + (mono * low_l + side);
            out_r[i] = ((mono * low_r + dry * x_r) + mid) - side;
            self.b0 = x10;
            self.bc = nbc;
            self.c8 = nc8;
            self.d0 = nd0;
            self.d8 = nd8;
            self.e0 = ne0;
            self.mb_now = mb;
            self.sep_now = sep;
            self.idx0 = n0;
            self.idx1 = n1;
            self.iota = self.iota.wrapping_add(1);
        }
    }
}

/// The `Effect` wrapper (`stereofx::makeSpreader()` in C++).
pub struct SpreaderEffect {
    rate: i32,
    engine: SpreaderEngine,
}

impl Default for SpreaderEffect {
    fn default() -> Self {
        Self::new()
    }
}

impl SpreaderEffect {
    pub fn new() -> Self {
        Self { rate: 44100, engine: SpreaderEngine::new() }
    }
}

pub fn make_spreader() -> SpreaderEffect {
    SpreaderEffect::new()
}

impl Effect for SpreaderEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = (if sample_rate > 0.0 { sample_rate } else { 44100.0 }).round() as i32;
        self.engine.constants(self.rate);
        self.engine.clear(); // the plug-in clears its engine when the sample rate is set
    }

    fn reset(&mut self) {
        self.engine.clear(); // FL's Flush clears the engine too
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let n = n.min(left.len()).min(right.len());
        let s = spreader_from_params(&params[..SPREADER_PARAMS]);
        self.engine.width = spreader_unit(s.width, 0) as f32;
        self.engine.separation = spreader_unit(s.separation, 1) as f32;
        self.engine.low_bypass = spreader_low_hz(spreader_unit(s.low_bypass, 2) as f32);
        self.engine.mono_bass = s.mono_bass as f32;
        self.engine.enable = s.enable as f32;
        let _ftz = ScopedFlushDenormals::new();
        let mut done = 0usize;
        while done < n {
            let m = FL_BLOCK.min(n - done);
            // split the channel buffers so the engine can read in and write its temp buffers
            let (lchunk, rchunk) = (&left[done..done + m], &right[done..done + m]);
            let mut ol = [0.0f32; FL_BLOCK];
            let mut orr = [0.0f32; FL_BLOCK];
            self.engine.compute(lchunk, rchunk, &mut ol, &mut orr, m);
            // FL's engine diverges where its fixed 15 kHz section passes Nyquist (22.05 kHz): keep
            // NaN/inf out of the mixer (REA_rodada54 §5.2)
            for i in 0..m {
                left[done + i] = if ol[i].is_finite() { ol[i] } else { 0.0 };
                right[done + i] = if orr[i].is_finite() { orr[i] } else { 0.0 };
            }
            done += m;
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
    use crate::effects::Effect as _;

    fn stereo_fx_input() -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0f32; 4096];
        let mut r = vec![0.0f32; 4096];
        for i in 0..4096 {
            l[i] = (1.5 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 44100.0).sin() * (1.0f64).min(i as f64 / 400.0)) as f32;
            r[i] = (1.2 * (2.0 * std::f64::consts::PI * 660.0 * i as f64 / 44100.0).sin()) as f32;
        }
        (l, r)
    }

    #[test]
    fn spreader_matches_fl_golden() {
        // `tests.cpp` `stereo_enhancer_transient_spreader_engines` (REA_rodada54 §5): the state
        // 0x10003 through effectFromFl("Spreader"), 512-frame blocks at 44.1 kHz.
        let mut st = Vec::new();
        for w in [0x10003i32, 7861, 3215, 106000, 1, 1] {
            st.extend_from_slice(&w.to_le_bytes());
        }
        st.push(1);
        st.push(1);
        let s = parse_spreader(&st).expect("spreader state parses");
        assert_eq!((s.width, s.separation, s.low_bypass, s.mono_bass, s.enable), (7861, 3215, 106000, 1, 1));
        let mut params: EffectParams = [0.0; 192];
        spreader_to_params(&s, &mut params);
        let (mut l, mut r) = stereo_fx_input();
        let mut fx = make_spreader();
        fx.prepare(44100.0);
        for b in (0..4096).step_by(512) {
            fx.process(&mut l[b..b + 512], &mut r[b..b + 512], 512, &params, 120.0);
        }
        let golden = [
            (100usize, 0.11841587f32, -0.0958916694f32),
            (1000, 1.40852344, 0.087452054),
            (2047, 1.07267976, -2.02493715),
            (3000, -0.781082511, 0.811192274),
            (4095, -1.80673707, 0.89967829),
        ];
        for &(i, gl, gr) in &golden {
            assert!(
                (l[i] - gl).abs() < 2e-6 && (r[i] - gr).abs() < 2e-6,
                "i={i} got ({}, {}) want ({gl}, {gr})",
                l[i],
                r[i]
            );
        }
        let mut bad = Vec::new();
        for w in [0x10001i32, 1, 2, 3, 4, 5] {
            bad.extend_from_slice(&w.to_le_bytes());
        }
        assert!(parse_spreader(&bad).is_none());
    }

    #[test]
    fn spreader_laws_round_trip() {
        let s = SpreaderState::default();
        let mut p = [0.0f32; 5];
        spreader_to_params(&s, &mut p);
        assert_eq!(spreader_from_params(&p), s);
        assert_eq!(spreader_low_hz(0.0), 10.0);
        assert!((spreader_low_hz(0.5) - 500.0).abs() < 1e-3);
        assert!((spreader_low_hz(1.0) - 10000.0).abs() < 1e-3);
        assert_eq!(spreader_param_text(4, 1.0), "on");
        assert_eq!(spreader_param_text(4, 0.0), "off");
        assert_eq!(spreader_param_text(9, 1.0), "");
        assert_eq!(spreader_param_text(2, 1.0), "10000 Hz");
    }
}
