//! Port of `src/core/EmphasizerFx.{h,cpp}`: FL Studio's Emphasizer (FL 2025+, the one-knob
//! sibling of Emphasis) front end and its limiter engine.
//!
//! The plug-in is a thin front end over a look-ahead limiter: input gain -> peak detector
//! (|L|,|R| max, scaled by the Emphasis amount) -> 8-stage peak hold -> attack / program-
//! dependent release envelope -> gain = ceiling / max(envelope, ceiling) applied to the 2 ms
//! delayed signal -> hard or soft clip -> output gain -> optional level matching (/ input gain)
//! -> bypass cross-fade with the delayed dry signal, * 0.9999.
//!
//! Parameters (0..1, FL's controls over their range, value = raw / max):
//!   [0] Input gain 0..10000 (0..+24 dB, linear in dB)   [1] Emphasis 0..10000 (0..100 %, default 5013)
//!   [2] Soft clipping 0/1                               [3] Level matching 0/1
//!   [4] Bypass 0/1 (20 Hz cross-fade)                   [5] Output 0..10000 (FL's volume curve, 10000 = 0 dB)
//! Host blocks longer than 512 frames are processed as 512-frame engine calls.

use std::any::Any;

use lynx_dsp::denormals::ScopedFlushDenormals;
use lynx_dsp::effects::{Effect, EffectParams};
use lynx_dsp::ildsp_math;

pub const NUM_PARAMS: usize = 6;
pub const RAW_MAX: [i32; NUM_PARAMS] = [10000, 10000, 1, 1, 1, 10000];
pub const RAW_DEFAULT: [i32; NUM_PARAMS] = [0, 5013, 0, 0, 0, 10000];

const CEILING: f32 = 0.9885531; // the limiter's threshold (≈ -0.1 dB)
const TWO_PI: f64 = 6.283185307179586; // the library's -2pi factor (time constant -> coefficient)

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

/// The plug-in's saved state (record 0xD5): i32 version (1 or 2) + 5 (v1) or 6 (v2) i32 controls
/// + u8 loudness meter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub raw: [i32; NUM_PARAMS],
    pub loudness_meter: bool,
}

impl Default for State {
    fn default() -> Self {
        Self { raw: RAW_DEFAULT, loudness_meter: true }
    }
}

pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 {
        return None;
    }
    let version = i32_at(d, 0);
    if version >= 3 {
        return None;
    }
    let controls = if version < 2 { 5usize } else { 6usize };
    if d.len() < 4 + 4 * controls {
        return None;
    }
    let mut s = State::default();
    for k in 0..controls {
        s.raw[k] = i32_at(d, 4 + 4 * k);
    }
    // version 1 has no output control: keep the control's default (0 dB)
    if d.len() > 4 + 4 * controls {
        s.loudness_meter = d[4 + 4 * controls] != 0;
    }
    Some(s)
}

pub fn to_params(s: &State, params: &mut [f32]) {
    for k in 0..NUM_PARAMS {
        params[k] = ((s.raw[k] as f64) / (RAW_MAX[k] as f64)).clamp(0.0, 1.0) as f32;
    }
}

pub fn raw_value(param: i32, v01: f32) -> i32 {
    let k = param.clamp(0, NUM_PARAMS as i32 - 1) as usize;
    (v01.clamp(0.0, 1.0) * (RAW_MAX[k] as f32)).round() as i32
}

/// What the front end sends to the engine for control k at raw value v (dB for 0 and 5, the
/// amount for 1, the raw switch for 2..4).
pub fn engine_value(k0: i32, raw0: i32) -> f32 {
    let k = k0.clamp(0, NUM_PARAMS as i32 - 1) as usize;
    let x = ((raw0 as f64) * (1.0 / (RAW_MAX[k] as f64))).clamp(0.0, 1.0) as f32;
    match k {
        0 => {
            // 0 + (24 - 0) * x^(1/1), through the run-time's Exp(Ln(x) / 1)
            let p = if x > 0.0 { lynx_fx::delphi_math::exp(lynx_fx::delphi_math::ln(x as f64) / 1.0) } else { 0.0 };
            (0.0 + (24.0 - 0.0) * p) as f32
        }
        1 => x,
        5 => {
            let v: f32 = if x == 1.0 {
                1.0
            } else {
                ((lynx_fx::delphi_math::exp((x * 2.39789534f32) as f64) - 1.0) * 0.1f64) as f32
            };
            if !(v > 0.0) {
                return f32::NEG_INFINITY;
            }
            (lynx_fx::delphi_math::ln(v as f64) * 0.4342944819032518 * 20.0) as f32
        }
        _ => raw0 as f32, // the switches go through as their raw integer
    }
}

pub fn param_text(param: i32, v01: f32) -> String {
    let raw = raw_value(param, v01);
    match param {
        0 => format!("{:+.1} dB", engine_value(0, raw) as f64),
        1 => format!("{:.0}%", (raw as f64) / 100.0),
        2 => {
            if raw != 0 {
                "Soft".to_string()
            } else {
                "Hard".to_string()
            }
        }
        3 | 4 => {
            if raw != 0 {
                "On".to_string()
            } else {
                "Off".to_string()
            }
        }
        5 => {
            let db = engine_value(5, raw);
            if !db.is_finite() {
                "-inf dB".to_string()
            } else {
                format!("{:.1} dB", db as f64)
            }
        }
        _ => String::new(),
    }
}

const RING: usize = 65536; // per-channel work buffers / delay rings (FL: 0x10000 floats)

#[derive(Clone)]
struct Delay {
    buf: Vec<f32>,
    write: u16,
    read: u16,
    length: u16,
}

impl Delay {
    fn new() -> Self {
        Self { buf: vec![0.0; RING], write: 0, read: 0, length: 0 }
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.write = 0;
        self.read = 0;
    }

    fn run(&mut self, input: &[f32], out: &mut [f32], n: usize) {
        for i in 0..n {
            self.buf[self.write as usize] = input[i];
            self.read = self.write.wrapping_sub(self.length);
            out[i] = self.buf[self.read as usize];
            self.write = self.write.wrapping_add(1);
        }
    }

    fn run_in_place(&mut self, buf: &mut [f32], n: usize) {
        for i in 0..n {
            self.buf[self.write as usize] = buf[i];
            self.read = self.write.wrapping_sub(self.length);
            buf[i] = self.buf[self.read as usize];
            self.write = self.write.wrapping_add(1);
        }
    }
}

pub struct Engine {
    sr: f32,
    inv_sr: f32,
    smooth: f32, // one-pole 20 Hz coefficient for the gain ramps
    in_db: f32,
    in_target: f32,
    in_gain: f32,
    out_db: f32,
    out_target: f32,
    out_gain: f32, // the output ramp starts from 0 (a fresh instance fades in)
    amount2: f32,
    attack_t: f32,
    release_t: f32,
    rel_fast: f32,
    rel_slow: f32,
    det_scale: f32,
    soft_clip: f32,
    level_match: f32,
    bypass: f32,
    mix: f32,
    last_gain: f32,
    ref_gain: f32,
    // peak hold + envelope
    hold_v: [f32; 8],
    hold_n: [u64; 8],
    hold_len: f32,
    env_release: f32,
    env_attack: f32,
    env: f32,
    last_hold: f32,
    env_attack_t: f32,
    env_release_t: f32,
    dry_l: Delay,
    dry_r: Delay,
    wet_delay_l: Delay,
    wet_delay_r: Delay,
    dry_buf_l: Vec<f32>,
    dry_buf_r: Vec<f32>,
    wet_l: Vec<f32>,
    wet_r: Vec<f32>,
    gain: Vec<f32>,
}

impl Engine {
    pub fn new() -> Self {
        Self {
            sr: 44100.0,
            inv_sr: 1.0 / 44100.0,
            smooth: 0.0,
            in_db: 0.0,
            in_target: 1.0,
            in_gain: 1.0,
            out_db: 0.0,
            out_target: 1.0,
            out_gain: 0.0,
            amount2: 0.0,
            attack_t: 0.0,
            release_t: 0.0,
            rel_fast: 0.0,
            rel_slow: 0.0,
            det_scale: 1.0,
            soft_clip: 0.0,
            level_match: 0.0,
            bypass: 0.0,
            mix: 0.0,
            last_gain: 0.0,
            ref_gain: 0.0,
            hold_v: [0.0; 8],
            hold_n: [0; 8],
            hold_len: 0.0,
            env_release: 0.0,
            env_attack: 0.0,
            env: 0.0,
            last_hold: 0.0,
            env_attack_t: 0.0,
            env_release_t: 0.0,
            dry_l: Delay::new(),
            dry_r: Delay::new(),
            wet_delay_l: Delay::new(),
            wet_delay_r: Delay::new(),
            dry_buf_l: vec![0.0; RING],
            dry_buf_r: vec![0.0; RING],
            wet_l: vec![0.0; RING],
            wet_r: vec![0.0; RING],
            gain: vec![0.0; RING],
        }
    }

    pub fn init(&mut self, rate: f32) {
        self.sr = rate;
        self.inv_sr = 1.0 / rate;
        self.in_db = 0.0;
        self.amount2 = 0.0;
        self.attack_t = 0.0;
        self.release_t = 0.0;
        self.in_target = 1.0;
        self.in_gain = 1.0;
        self.det_scale = 1.0;
        self.dry_buf_l.fill(0.0);
        self.dry_buf_r.fill(0.0);
        self.wet_l.fill(0.0);
        self.wet_r.fill(0.0);
        self.gain.fill(0.0);
        self.last_gain = 0.0;
        self.ref_gain = 0.0;
        self.soft_clip = 0.0;
        self.level_match = 0.0;
        self.bypass = 0.0;
        self.mix = 0.0;
        self.smooth = (((self.inv_sr as f64) * -125.66370614359172f64).exp()) as f32;
        let length = ((rate * 0.002f32).max(0.0f32) as u64) as u16;
        self.dry_l.clear();
        self.dry_l.length = length;
        self.dry_r.clear();
        self.dry_r.length = length;
        self.wet_delay_l.clear();
        self.wet_delay_l.length = length;
        self.wet_delay_r.clear();
        self.wet_delay_r.length = length;
        // the peak hold / envelope keeps its times; its coefficients follow the new rate
        self.hold_len = 0.025f32.max(0.0f32) * 0.125f32 * rate;
        if self.env_attack_t > 0.0 && self.env_release_t > 0.0 {
            self.env_attack = (((self.inv_sr as f64) * -TWO_PI / (self.env_attack_t as f64)).exp()) as f32;
            self.env_release = (((self.inv_sr as f64) * -TWO_PI / (self.env_release_t as f64)).exp()) as f32;
        }
    }

    pub fn set_param(&mut self, k: i32, v: f32) {
        match k {
            0 => {
                self.in_db = v;
                self.in_target = ildsp_math::expf(v * 0.115129255f32);
            }
            1 => {
                let a = v * v;
                self.amount2 = a;
                let rel = (1.0f32 - a) * 3.0f32;
                let att = a * 4.0f32 + 0.002f32;
                self.det_scale = 1.0f32 - a * 0.5f32;
                self.attack_t = att;
                self.release_t = ((rel as f64) + 0.1) as f32;
                self.env_attack_t = att;
                self.env_attack = ((((self.inv_sr as f64) * -TWO_PI) / (att as f64)).exp()) as f32;
                self.hold_len = self.sr * 0.003125f32;
                self.env_release_t = self.release_t;
                self.env_release = ((((self.inv_sr as f64) * -TWO_PI) / (self.release_t as f64)).exp()) as f32;
                let c = (self.inv_sr as f64) * -TWO_PI;
                self.rel_fast = ildsp_math::expf((c / (self.release_t as f64)) as f32);
                self.rel_slow = ildsp_math::expf((c / ((self.release_t * 0.25f32) as f64)) as f32);
            }
            2 => self.soft_clip = v,
            3 => self.level_match = v,
            4 => self.bypass = v,
            5 => {
                self.out_db = v;
                self.out_target = ildsp_math::expf(v * 0.115129255f32);
            }
            _ => {}
        }
    }

    /// n <= RING; in and out may alias.
    pub fn process(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        let _ftz = ScopedFlushDenormals::new();
        let scale = self.det_scale;
        let inv_scale = 1.0f32 / scale;
        let c = self.smooth;
        let rel = [self.rel_fast, self.rel_slow];
        let matching = self.level_match != 0.0;
        let clip_soft = self.soft_clip != 0.0;
        let wet_target = 1.0f32 - (if self.bypass != 0.0 { 1.0f32 } else { 0.0f32 });

        self.dry_l.run(in_l, &mut self.dry_buf_l, n);
        self.dry_r.run(in_r, &mut self.dry_buf_r, n);

        let mut g = self.in_gain;
        for i in 0..n {
            g = (g - self.in_target) * c + self.in_target;
            self.wet_l[i] = g * in_l[i];
            self.wet_r[i] = g * in_r[i];
        }
        for i in 0..n {
            let l = self.wet_l[i].abs();
            let r = self.wet_r[i].abs();
            self.gain[i] = scale * if r <= l { l } else { r };
        }

        let mut prev = self.last_gain;
        let mut ref_g = self.ref_gain;
        let mut gi = prev;
        for i in 0..n {
            // 8 cascaded holds of holdLen samples (a running maximum)
            let mut x = self.gain[i];
            for s in 0..8 {
                if self.hold_v[s] <= x || self.hold_len <= (self.hold_n[s] as f32) {
                    self.hold_n[s] = 0;
                } else {
                    self.hold_n[s] += 1;
                    x = self.hold_v[s];
                }
                self.hold_v[s] = x;
            }
            let h = x;
            self.last_hold = h;
            self.env = (self.env - h) * (if self.env <= h && h != self.env { self.env_attack } else { self.env_release }) + h;
            gi = CEILING / (if self.env <= CEILING { 0.9885531f32 } else { self.env });
            if gi <= prev {
                ref_g = gi;
            }
            let mut q = (inv_scale * h * 0.5f32) / ref_g;
            if q <= 1.0 {
                q = 1.0;
            }
            self.env_release = rel[if gi * gi < ref_g / q { 1 } else { 0 }];
            self.gain[i] = gi;
            prev = gi;
        }
        self.last_gain = if n > 0 { gi } else { self.last_gain };
        self.ref_gain = ref_g;

        self.wet_delay_l.run_in_place(&mut self.wet_l, n);
        self.wet_delay_r.run_in_place(&mut self.wet_r, n);
        for i in 0..n {
            out_l[i] = self.gain[i] * self.wet_l[i];
            out_r[i] = self.gain[i] * self.wet_r[i];
        }

        if !clip_soft {
            for i in 0..n {
                let mut v = if out_l[i] < 1.0 { out_l[i] } else { 1.0 };
                if v <= -1.0 {
                    v = -1.0;
                }
                out_l[i] = v;
                let mut v = if out_r[i] < 1.0 { out_r[i] } else { 1.0 };
                if v <= -1.0 {
                    v = -1.0;
                }
                out_r[i] = v;
            }
        } else {
            let a = 0.84139514f32;
            let k = 0.15860486f32;
            let s = 6.30497694f32;
            for i in 0..n {
                let mut v = out_l[i];
                if -a <= v {
                    if a < v {
                        let t = (v - a) * s;
                        v = (t / (t * t + 1.0f32).sqrt()) * k + a;
                    }
                } else {
                    let t = (v + a) * s;
                    v = (t / (t * t + 1.0f32).sqrt()) * k - a;
                }
                out_l[i] = v;
                let mut v = out_r[i];
                if -a <= v {
                    if a < v {
                        let t = (v - a) * s;
                        v = (t / (t * t + 1.0f32).sqrt()) * k + a;
                    }
                } else {
                    let t = (v + a) * s;
                    v = (t / (t * t + 1.0f32).sqrt()) * k - a;
                }
                out_r[i] = v;
            }
        }

        let mut go = self.out_gain;
        for i in 0..n {
            go = (go - self.out_target) * c + self.out_target;
            out_l[i] = go * out_l[i];
            out_r[i] = go * out_r[i];
        }
        self.out_gain = go;

        if matching {
            let m = 1.0f32 / g;
            for i in 0..n {
                out_l[i] = m * out_l[i];
                out_r[i] = m * out_r[i];
            }
        }

        let mut w = self.mix;
        for i in 0..n {
            w = (w - wet_target) * c + wet_target;
            let dl = self.dry_buf_l[i];
            let dr = self.dry_buf_r[i];
            out_l[i] = ((out_l[i] - dl) * w + dl) * 0.9999f32;
            out_r[i] = ((out_r[i] - dr) * w + dr) * 0.9999f32;
        }
        self.mix = w;
        self.in_gain = g;
    }

    pub fn gain_reduction(&self) -> f32 {
        self.last_gain
    } // last sample's gain (<= 1)
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

const MAX_BLOCK: usize = 512;
const WARM_UP_SAMPLES: usize = 1536 + 768;

pub struct EmphasizerEffect {
    engine: Engine,
    current: [i32; NUM_PARAMS],
    rate: f32,
    ready: bool,
}

impl EmphasizerEffect {
    pub fn new() -> Self {
        Self { engine: Engine::new(), current: [0; NUM_PARAMS], rate: 44100.0, ready: false }
    }
}

impl Default for EmphasizerEffect {
    fn default() -> Self {
        Self::new()
    }
}

impl Effect for EmphasizerEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate as f32;
        self.ready = false;
    }

    fn reset(&mut self) {} // FL's flush only resets the plug-in's meters

    fn latency_samples(&self) -> i32 {
        (self.rate * 0.002f32).round() as i32
    } // reported to FL's PDC

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let mut raw = [0i32; NUM_PARAMS];
        for k in 0..NUM_PARAMS {
            raw[k] = raw_value(k as i32, params[k]);
        }
        if !self.ready {
            // FL: the sample rate first (the engine starts), then the state's controls in index order
            self.engine.init(self.rate);
            for k in 0..NUM_PARAMS {
                self.engine.set_param(k as i32, engine_value(k as i32, raw[k]));
            }
            self.current = raw;
            self.ready = true;
            // FL's mixer runs the plug-in on silence before a render starts (measured against FL's renders on the
            // reference PC: 1536 samples, plus 768 for a plug-in that reports latency, as this one does), so its gain
            // ramps and bypass cross-fade have nearly settled when the song begins
            let zl = [0.0f32; MAX_BLOCK];
            let zr = [0.0f32; MAX_BLOCK];
            let mut ol = [0.0f32; MAX_BLOCK];
            let mut or = [0.0f32; MAX_BLOCK];
            let mut done = 0;
            while done < WARM_UP_SAMPLES {
                let m = MAX_BLOCK.min(WARM_UP_SAMPLES - done);
                self.engine.process(&zl[..m], &zr[..m], &mut ol[..m], &mut or[..m], m);
                done += m;
            }
        } else {
            for k in 0..NUM_PARAMS {
                if raw[k] != self.current[k] {
                    self.engine.set_param(k as i32, engine_value(k as i32, raw[k]));
                    self.current[k] = raw[k];
                }
            }
        }
        let mut done = 0;
        while done < n {
            let m = MAX_BLOCK.min(n - done);
            let mut tl = [0.0f32; MAX_BLOCK];
            let mut tr = [0.0f32; MAX_BLOCK];
            tl[..m].copy_from_slice(&left[done..done + m]);
            tr[..m].copy_from_slice(&right[done..done + m]);
            self.engine.process(&tl[..m], &tr[..m], &mut left[done..done + m], &mut right[done..done + m], m);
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

pub fn make() -> Box<dyn Effect> {
    Box::new(EmphasizerEffect::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_state(version: i32, raw: &[i32], meter: Option<u8>) -> Vec<u8> {
        let mut d = Vec::with_capacity(4 + raw.len() * 4 + 1);
        d.extend_from_slice(&version.to_le_bytes());
        for &v in raw {
            d.extend_from_slice(&v.to_le_bytes());
        }
        if let Some(m) = meter {
            d.push(m);
        }
        d
    }

    #[test]
    fn state_parse_versions() {
        assert!(parse(&[0u8; 3]).is_none());
        assert!(parse(&make_state(3, &RAW_DEFAULT, Some(1))).is_none());
        // v1: 5 controls, output keeps default 10000
        let v1_data = make_state(1, &[1234, 5013, 1, 0, 1], Some(0));
        let s1 = parse(&v1_data).unwrap();
        assert_eq!(s1.raw, [1234, 5013, 1, 0, 1, 10000]);
        assert!(!s1.loudness_meter);
        // v1 without optional meter byte keeps default loudness_meter = true
        let s1_no_meter = parse(&make_state(1, &[0, 5013, 0, 0, 0], None)).unwrap();
        assert!(s1_no_meter.loudness_meter);
        // v1 truncated
        assert!(parse(&make_state(1, &[0, 0, 0, 0], None)).is_none());
        // v2: 6 controls + meter byte
        let v2_data = make_state(2, &[2500, 7500, 1, 1, 0, 8000], Some(1));
        let s2 = parse(&v2_data).unwrap();
        assert_eq!(s2.raw, [2500, 7500, 1, 1, 0, 8000]);
        assert!(s2.loudness_meter);
    }

    #[test]
    fn params_texts_and_engine_values() {
        let s = State::default();
        let mut p = [0.0f32; NUM_PARAMS];
        to_params(&s, &mut p);
        assert_eq!(p[0], 0.0);
        assert!((p[1] - 0.5013).abs() < 1e-6);
        assert_eq!(p[5], 1.0);

        assert_eq!(raw_value(0, 0.5), 5000);
        assert_eq!(raw_value(2, 0.6), 1);

        assert_eq!(engine_value(0, 0), 0.0);
        assert!((engine_value(0, 5000) - 12.0).abs() < 1e-4);
        assert!((engine_value(0, 10000) - 24.0).abs() < 1e-4);
        assert!((engine_value(1, 5013) - 0.5013).abs() < 1e-6);
        assert_eq!(engine_value(2, 1), 1.0);
        assert_eq!(engine_value(5, 0), f32::NEG_INFINITY);
        assert!(engine_value(5, 10000).abs() < 1e-6);

        assert_eq!(param_text(0, 0.0), "+0.0 dB");
        assert_eq!(param_text(1, 0.5), "50%");
        assert_eq!(param_text(2, 0.0), "Hard");
        assert_eq!(param_text(2, 1.0), "Soft");
        assert_eq!(param_text(3, 0.0), "Off");
        assert_eq!(param_text(3, 1.0), "On");
        assert_eq!(param_text(4, 0.0), "Off");
        assert_eq!(param_text(4, 1.0), "On");
        assert_eq!(param_text(5, 0.0), "-inf dB");
        assert_eq!(param_text(5, 1.0), "0.0 dB");
        assert_eq!(param_text(99, 0.5), "");
    }

    #[test]
    fn engine_runs_finite_and_limits() {
        for soft in [0.0f32, 1.0f32] {
            let mut eng = Engine::new();
            eng.init(48000.0);
            eng.set_param(0, 12.0);
            eng.set_param(1, 0.5);
            eng.set_param(2, soft);
            eng.set_param(3, 0.0);
            eng.set_param(4, 0.0);
            eng.set_param(5, 0.0);
            let n = 512;
            let in_l: Vec<f32> = (0..n).map(|i| 0.9 * ((i as f32) * 0.08).sin()).collect();
            let in_r: Vec<f32> = (0..n).map(|i| 0.9 * ((i as f32) * 0.05).cos()).collect();
            let mut out_l = vec![0.0f32; n];
            let mut out_r = vec![0.0f32; n];
            // Run two blocks so output ramp and 2 ms delay settle
            eng.process(&in_l, &in_r, &mut out_l, &mut out_r, n);
            eng.process(&in_l, &in_r, &mut out_l, &mut out_r, n);
            assert!(out_l.iter().chain(out_r.iter()).all(|v| v.is_finite()));
            assert!(out_l.iter().chain(out_r.iter()).all(|v| v.abs() <= 1.0));
            assert!(eng.gain_reduction() > 0.0 && eng.gain_reduction() <= 1.0);
        }
    }

    #[test]
    fn effect_runs_finite_and_reports_latency() {
        let mut fx = make();
        fx.prepare(44100.0);
        assert_eq!(fx.latency_samples(), 88);
        let mut p: EffectParams = [0.0f32; 192];
        let mut q = [0.0f32; NUM_PARAMS];
        to_params(&State::default(), &mut q);
        p[..NUM_PARAMS].copy_from_slice(&q);

        let n = 900;
        let mut l: Vec<f32> = (0..n).map(|i| 0.8 * ((i as f32) * 0.07).sin()).collect();
        let mut r: Vec<f32> = (0..n).map(|i| 0.7 * ((i as f32) * 0.04).cos()).collect();
        fx.process(&mut l, &mut r, n, &p, 120.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        assert!(l.iter().chain(r.iter()).all(|v| v.abs() <= 1.0));
        assert_eq!(fx.latency_samples(), 88);

        // Engage bypass and level match
        p[3] = 1.0;
        p[4] = 1.0;
        fx.process(&mut l, &mut r, n, &p, 120.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
    }
}
