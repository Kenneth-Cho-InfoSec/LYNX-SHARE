//! Port of `src/core/EmphasizerFx.{h,cpp}`.
//!
//! FL Studio's Emphasizer (the one-knob sibling of Emphasis) as an exact LYNX engine: a
//! look-ahead limiter of FL's shared DSP library - input gain, peak detector scaled by the
//! Emphasis amount, 8-stage peak hold, attack / program-dependent release envelope, gain applied
//! to the 2 ms delayed signal, hard or soft clip, output gain, optional level matching and a
//! bypass cross-fade with the delayed dry signal. Float32 throughout; the coefficient set-up
//! uses double exp, the gains the library's expf.

use std::any::Any;

use lynx_dsp::denormals::ScopedFlushDenormals;
use lynx_dsp::effects::{Effect, EffectParams};
use lynx_dsp::ildsp_math as ildsp;

use crate::delphi_math as dmath;

pub const NUM_PARAMS: usize = 6;
pub const RAW_MAX: [i32; NUM_PARAMS] = [10000, 10000, 1, 1, 1, 10000];
pub const RAW_DEFAULT: [i32; NUM_PARAMS] = [0, 5013, 0, 0, 0, 10000];

const CEILING: f32 = 0.9885531;
const TWO_PI: f64 = 6.283185307179586;

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

/// The plug-in's saved state (record 0xD5)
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
    let controls = if version < 2 { 5 } else { 6 };
    if d.len() < 4 + 4 * controls {
        return None;
    }
    let mut s = State { raw: RAW_DEFAULT, loudness_meter: true };
    for k in 0..controls {
        s.raw[k] = i32_at(d, 4 + 4 * k);
    }
    // version 1 has no output control: the plug-in keeps the control's default (0 dB)
    if d.len() > 4 + 4 * controls {
        s.loudness_meter = d[4 + 4 * controls] != 0;
    }
    Some(s)
}

pub fn to_params(s: &State, p: &mut [f32]) {
    for k in 0..NUM_PARAMS {
        p[k] = (s.raw[k] as f64 / RAW_MAX[k] as f64).clamp(0.0, 1.0) as f32;
    }
}

/// What the front end sends to the engine for control k at raw value v
pub fn engine_value(k: i32, raw: i32) -> f32 {
    let kk = k.clamp(0, NUM_PARAMS as i32 - 1) as usize;
    let x = (raw as f64 * (1.0 / RAW_MAX[kk] as f64)).clamp(0.0, 1.0) as f32;
    match k {
        0 => {
            let p = if x > 0.0 { dmath::exp(dmath::ln(x as f64) / 1.0) } else { 0.0 };
            (0.0 + (24.0 - 0.0) * p) as f32
        }
        1 => x,
        5 => {
            let v;
            if x == 1.0 {
                v = 1.0;
            } else {
                v = ((dmath::exp((x * 2.39789534) as f64) - 1.0) * 0.1) as f32;
            }
            if !(v > 0.0) {
                return f32::NEG_INFINITY;
            }
            (dmath::ln(v as f64) * 0.4342944819032518 * 20.0) as f32
        }
        _ => raw as f32, // the switches go through as their raw integer
    }
}

#[derive(Clone)]
struct Delay {
    buf: Vec<f32>,
    write: u16,
    read: u16,
    length: u16,
}

impl Delay {
    fn new() -> Self {
        Self { buf: vec![0.0; Engine::RING], write: 0, read: 0, length: 0 }
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.write = 0;
        self.read = 0;
    }
    fn run_in_place(&mut self, io: &mut [f32], n: usize) {
        for i in 0..n {
            self.buf[self.write as usize] = io[i];
            self.read = self.write.wrapping_sub(self.length);
            io[i] = self.buf[self.read as usize];
            self.write = self.write.wrapping_add(1);
        }
    }
    fn run(&mut self, input: &[f32], output: &mut [f32], n: usize) {
        for i in 0..n {
            self.buf[self.write as usize] = input[i];
            self.read = self.write.wrapping_sub(self.length);
            output[i] = self.buf[self.read as usize];
            self.write = self.write.wrapping_add(1);
        }
    }
}

/// The library's limiter, one instance per plug-in
#[derive(Clone)]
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

impl Default for Engine {
    fn default() -> Self {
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
            dry_buf_l: vec![0.0; Engine::RING],
            dry_buf_r: vec![0.0; Engine::RING],
            wet_l: vec![0.0; Engine::RING],
            wet_r: vec![0.0; Engine::RING],
            gain: vec![0.0; Engine::RING],
        }
    }
}

impl Engine {
    pub const RING: usize = 65536; // per-channel work buffers / delay rings (FL: 0x10000 floats)

    pub fn new() -> Self {
        Self::default()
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
        self.smooth = (self.inv_sr as f64 * -125.66370614359172).exp() as f32;
        let length = (rate * 0.002).max(0.0) as u64 as u16;
        for d in [&mut self.dry_l, &mut self.dry_r, &mut self.wet_delay_l, &mut self.wet_delay_r] {
            d.clear();
            d.length = length;
        }
        // the peak hold / envelope keeps its times; its coefficients follow the new rate
        self.hold_len = 0.025f32.max(0.0) * 0.125 * rate;
        if self.env_attack_t > 0.0 && self.env_release_t > 0.0 {
            self.env_attack = ((self.inv_sr as f64 * -TWO_PI) / self.env_attack_t as f64).exp() as f32;
            self.env_release = ((self.inv_sr as f64 * -TWO_PI) / self.env_release_t as f64).exp() as f32;
        }
    }

    /// last sample's gain (<= 1)
    pub fn gain_reduction(&self) -> f32 {
        self.last_gain
    }

    pub fn set_param(&mut self, k: i32, v: f32) {
        match k {
            0 => {
                self.in_db = v;
                self.in_target = ildsp::expf(v * 0.115129255);
            }
            1 => {
                let a = v * v;
                self.amount2 = a;
                let rel = (1.0 - a) * 3.0;
                let att = a * 4.0 + 0.002;
                self.det_scale = 1.0 - a * 0.5;
                self.attack_t = att;
                self.release_t = (rel as f64 + 0.1) as f32;
                self.env_attack_t = att;
                self.env_attack = ((self.inv_sr as f64 * -TWO_PI) / att as f64).exp() as f32;
                self.hold_len = self.sr * 0.003125;
                self.env_release_t = self.release_t;
                self.env_release = ((self.inv_sr as f64 * -TWO_PI) / self.release_t as f64).exp() as f32;
                let c = self.inv_sr as f64 * -TWO_PI;
                self.rel_fast = ildsp::expf((c / self.release_t as f64) as f32);
                self.rel_slow = ildsp::expf((c / (self.release_t as f64 * 0.25)) as f32);
            }
            2 => self.soft_clip = v,
            3 => self.level_match = v,
            4 => self.bypass = v,
            5 => {
                self.out_db = v;
                self.out_target = ildsp::expf(v * 0.115129255);
            }
            _ => {}
        }
    }

    /// n <= RING
    pub fn process(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        let _ftz = ScopedFlushDenormals::new();
        let scale = self.det_scale;
        let inv_scale = 1.0 / scale;
        let c = self.smooth;
        let rel = [self.rel_fast, self.rel_slow];
        let matching = self.level_match != 0.0;
        let clip_soft = self.soft_clip != 0.0;
        let wet_target = 1.0 - if self.bypass != 0.0 { 1.0 } else { 0.0 };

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
        let mut refg = self.ref_gain;
        let mut gi = prev;
        for i in 0..n {
            // 8 cascaded holds of holdLen samples (a running maximum)
            let mut x = self.gain[i];
            for s in 0..8 {
                if self.hold_v[s] <= x || self.hold_len <= self.hold_n[s] as f32 {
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
            gi = CEILING / (if self.env <= CEILING { 0.9885531 } else { self.env });
            if gi <= prev {
                refg = gi;
            }
            let mut q = (inv_scale * h * 0.5) / refg;
            if q <= 1.0 {
                q = 1.0;
            }
            self.env_release = rel[if gi * gi < refg / q { 1 } else { 0 }];
            self.gain[i] = gi;
            prev = gi;
        }
        self.last_gain = if n > 0 { gi } else { self.last_gain };
        self.ref_gain = refg;

        self.wet_delay_l.run_in_place(&mut self.wet_l, n);
        self.wet_delay_r.run_in_place(&mut self.wet_r, n);
        for i in 0..n {
            out_l[i] = self.gain[i] * self.wet_l[i];
            out_r[i] = self.gain[i] * self.wet_r[i];
        }

        fn clip(b: &mut [f32], n: usize, soft: bool) {
            if !soft {
                for v in b[..n].iter_mut() {
                    let mut x = if *v < 1.0 { *v } else { 1.0 };
                    if x <= -1.0 {
                        x = -1.0;
                    }
                    *v = x;
                }
                return;
            }
            const A: f32 = 0.84139514;
            const K: f32 = 0.15860486;
            const S: f32 = 6.30497694;
            for v in b[..n].iter_mut() {
                let mut x = *v;
                if -A <= x {
                    if A < x {
                        let t = (x - A) * S;
                        x = (t / (t * t + 1.0).sqrt()) * K + A;
                    }
                } else {
                    let t = (x + A) * S;
                    x = (t / (t * t + 1.0).sqrt()) * K - A;
                }
                *v = x;
            }
        }
        clip(out_l, n, clip_soft);
        clip(out_r, n, clip_soft);

        let mut go = self.out_gain;
        for i in 0..n {
            go = (go - self.out_target) * c + self.out_target;
            out_l[i] = go * out_l[i];
            out_r[i] = go * out_r[i];
        }
        self.out_gain = go;

        if matching {
            let m = 1.0 / g;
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
            out_l[i] = ((out_l[i] - dl) * w + dl) * 0.9999;
            out_r[i] = ((out_r[i] - dr) * w + dr) * 0.9999;
        }
        self.mix = w;
        self.in_gain = g;
    }
}

pub fn param_text(param: i32, v01: f32) -> String {
    let k = param.clamp(0, NUM_PARAMS as i32 - 1) as usize;
    let raw = (v01.clamp(0.0, 1.0) * RAW_MAX[k] as f32).round() as i32;
    match param {
        0 => format!("{:+.1} dB", engine_value(0, raw)),
        1 => format!("{:.0}%", raw as f64 / 100.0),
        2 => if raw != 0 { "Soft" } else { "Hard" }.into(),
        3 | 4 => if raw != 0 { "On" } else { "Off" }.into(),
        5 => {
            let db = engine_value(5, raw);
            if !db.is_finite() { "-inf dB".into() } else { format!("{:.1} dB", db) }
        }
        _ => String::new(),
    }
}

/// The Emphasizer plug-in: the limiter plus FL's block handling and warm-up.
pub struct EmphasizerEffect {
    engine: Engine,
    current: [i32; NUM_PARAMS],
    rate: f32,
    ready: bool,
}

impl Default for EmphasizerEffect {
    fn default() -> Self {
        Self { engine: Engine::new(), current: [0; NUM_PARAMS], rate: 44100.0, ready: false }
    }
}

impl EmphasizerEffect {
    const WARM_UP_SAMPLES: usize = 1536 + 768;
}

impl Effect for EmphasizerEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate as f32;
        self.ready = false;
    }
    fn reset(&mut self) {} // FL's flush only resets the plug-in's meters
    fn latency_samples(&self) -> i32 {
        (self.rate * 0.002).round() as i32 // reported to FL's PDC
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let mut raw = [0i32; NUM_PARAMS];
        for k in 0..NUM_PARAMS {
            raw[k] = (params[k].clamp(0.0, 1.0) * RAW_MAX[k] as f32).round() as i32;
        }
        if !self.ready {
            // FL: the sample rate first (the engine starts), then the state's controls in index order
            self.engine.init(self.rate);
            for k in 0..NUM_PARAMS {
                self.engine.set_param(k as i32, engine_value(k as i32, raw[k]));
            }
            self.current = raw;
            self.ready = true;
            // FL's mixer runs the plug-in on silence before a render starts
            let mut zl = [0.0f32; 512];
            let mut zr = [0.0f32; 512];
            let mut done = 0;
            while done < Self::WARM_UP_SAMPLES {
                zl.fill(0.0);
                zr.fill(0.0);
                let m = 512.min(Self::WARM_UP_SAMPLES - done);
                let (il, ir) = (zl, zr);
                self.engine.process(&il, &ir, &mut zl, &mut zr, m);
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
        let mut inl = [0.0f32; 512];
        let mut inr = [0.0f32; 512];
        let mut done = 0;
        while done < n {
            let m = 512.min(n - done);
            inl[..m].copy_from_slice(&left[done..done + m]);
            inr[..m].copy_from_slice(&right[done..done + m]);
            self.engine.process(&inl[..m], &inr[..m], &mut left[done..done + m], &mut right[done..done + m], m);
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
    Box::new(EmphasizerEffect::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Golden vectors from the C++ oracle (`src/core/EmphasizerFx.cpp` linked into a harness).

    pub const ENGINE_VALUE: [u32; 6] = [0x41c00000, 0x3f005532, 0x3f800000, 0x3f800000, 0x3f800000, 0x00000000, ];
    pub const ENGINE_VALUE2: [u32; 6] = [0x40c00000, 0x3e800000, 0x00000000, 0x00000000, 0x00000000, 0xc096f3b5, ];
    pub const PARAMS: [u32; 6] = [0x3e99999a, 0x3f333333, 0x3f800000, 0x00000000, 0x3f800000, 0x3f666666, ];
    pub const EMPH_B0_L: [u32; 128] = [0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0xbf35fba5, 0x3ee30b8e, 0x3db546b9, 0xbe87b097, 0xbf1dfee6, 0x3f072997, 0x3e33deb9, 0xbe3386d5, 0xbf0663d7, 0x3f1c7e62, 0x3e85e329, 0xbdb22fb0, 0xbede52fe, 0x3f315b61, 0x3eb1371b, 0x00000000, 0xbeb0958b, 0xbf2fff73, 0x3edbf51e, 0x3dafa968, 0xbe838542, 0xbf192cb0, 0x3f031381, 0x3e2e7a10, 0xbe2e3044, 0xbf026d77, 0x3f17e4b5, 0x3e8201d1, 0xbdad1133, 0xbed7fe51, 0x3f2bc5a0, 0x3eac425c, 0x00000000, 0xbeabbc76, 0xbf2a878c, 0x3ed6082b, 0x3daaf98f, 0xbe800ba1, 0xbf14fe33, 0x3eff5c9e, ];
    pub const EMPH_B0_R: [u32; 128] = [0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0xbf123fd8, 0x3e698839, 0xbe6911c9, 0x3f1161c6, 0x3de8282e, 0xbeadc7c2, 0x3ee742ee, 0x00000000, 0xbee66204, 0x3eac7661, 0xbde5856b, 0xbf0f2f76, 0x3e64ad22, 0xbe64429a, 0x3f0e67b6, 0x3de370bf, 0xbeaa4710, 0x3ee2a328, 0x00000000, 0xbee1d9cf, 0x3ea9190c, 0xbde114b3, 0xbf0c7053, 0x3e6053cb, 0xbe5ff4eb, 0x3f0bbe6d, 0x3ddf3a4b, 0xbea726e8, 0x3ede83d4, 0x00000000, 0xbeddd182, 0x3ea61b6b, 0xbddd234d, 0xbf0a0092, 0x3e5c7931, 0xbe5c25a9, 0x3f0963af, 0x3ddb81a6, 0xbea464de, 0x3edae1ac, ];
    pub const EMPH_B1_L: [u32; 128] = [0x3e27647b, 0xbe271ccd, 0xbefa40b2, 0x3f11812c, 0x3e796ec1, 0xbda604de, 0xbecf30b8, 0x3f241c3f, 0x3ea539ff, 0x00000000, 0xbea4b614, 0xbf22d99e, 0x3ecd4206, 0x3da3f52d, 0xbe759147, 0xbf0e7665, 0x3ef4d511, 0x3e22fd22, 0xbe22c0bf, 0xbef3c1ee, 0x3f0d3ec3, 0x3e731726, 0xbda1d59b, 0xbeca0386, 0x3f1eeb94, 0x3ea12bed, 0x00000000, 0xbea0bdf4, 0xbf1dc2be, 0x3ec86716, 0x3da01da8, 0xbe6fde32, 0xbf0a7138, 0x3eef0862, 0x3e1f508c, 0xbe1f1eca, 0xbeee1236, 0x3f0952be, 0x3e6dd3b3, 0xbd9e5dc7, 0xbec5bac6, 0x3f1a2593, 0x3e9dd344, 0x00000000, 0xbe9d79de, 0xbf1914af, 0x3ec46b7c, 0x3d9cf81d, 0xbe6b3508, 0xbf06c07b, 0x3ee9c691, 0x3e1c5327, 0xbe1c2b54, 0xbee8e4cc, 0x3f05ba1d, 0x3e6992d7, 0xbd9b91a2, 0xbec247c0, 0x3f15c242, 0x3e9b242b, 0x00000000, 0xbe9addeb, 0xbf14c76f, 0x3ec14048, 0x3d9a7894, 0xbe6783ce, 0xbf036001, 0x3ee4f383, 0x3e19f8e7, 0xbe19da4b, 0xbee424a8, 0x3f027040, 0x3e66425e, 0xbd996508, 0xbebf9754, 0x3f11b9bf, 0x3e991273, 0x00000000, 0xbe98dde6, 0xbf10d32f, 0x3ebec8e7, 0x3d9892ce, 0xbe64b821, 0xbf004a65, 0x3ee08aca, 0x3e183584, 0xbe181f67, 0xbedfce79, 0x3efedf22, 0x3e63cfdd, 0xbd97cbaf, 0xbebd7021, 0x3f0e048f, 0x3e9791d0, 0x00000000, 0xbe976d89, 0xbf0d3090, 0x3ebcc231, 0x3d973a87, 0xbe62bfa2, 0xbefaf3c1, 0x3edc89a2, 0x3e16fcc4, 0xbe16ee6d, 0xbedbdf21, 0x3ef96489, 0x3e622905, 0xbd96b968, 0xbebb9708, 0x3f0a9bb7, 0x3e96961f, 0x00000000, 0xbe9680b2, 0xbf09d8bc, 0x3ebafd14, 0x3d9663a8, 0xbe618832, 0xbef5d177, 0x3ed8eb0e, 0x3e1642a0, 0xbe163b5e, 0xbed8514d, 0x3ef46570, 0x3e613bef, 0xbd962244, 0xbeb9f1fe, 0x3f0778cf, 0x3e96137e, ];
    pub const EMPH_B1_R: [u32; 128] = [0x00000000, 0xbed6dbe3, 0x3ea0e072, 0xbdd62630, 0xbf059b50, 0x3e5573f9, 0xbe551c2b, 0x3f04f29f, 0x3dd46f23, 0xbe9f136e, 0x3ed3c589, 0x00000000, 0xbed31f56, 0x3e9e1a22, 0xbdd27c86, 0xbf033f21, 0x3e51dd13, 0xbe518e9a, 0x3f02a097, 0x3dd0f424, 0xbe9c7e1d, 0x3ed05cfd, 0x00000000, 0xbecfc91c, 0x3e9ba04b, 0xbdcf387c, 0xbf01052e, 0x3e4eab15, 0xbe4e6597, 0x3f006ef8, 0x3dcddcfc, 0xbe9a3369, 0x3ecd5790, 0x00000000, 0xbeccd545, 0x3e996ffa, 0xbdcc561b, 0xbefdd1c4, 0x3e4bda08, 0xbe4b9d25, 0x3efcb4fb, 0x3dcb25a9, 0xbe98304a, 0x3ecab136, 0x00000000, 0xbeca3fc3, 0x3e97861e, 0xbdc9d14b, 0xbef9d216, 0x3e4965c9, 0xbe493121, 0x3ef8c4ad, 0x3dc8ca00, 0xbe9671a4, 0x3ec865c1, 0x00000000, 0xbec80448, 0x3e95df94, 0xbdc7a5db, 0xbef60a85, 0x3e474a24, 0xbe471d54, 0x3ef50c41, 0x3dc6c5c7, 0xbe94f446, 0x3ec66be9, 0x00000000, 0xbec61703, 0x3e947928, 0xbdc5cf85, 0xbef279fe, 0x3e4582d1, 0xbe455d75, 0x3ef18a7b, 0x3dc514b6, 0xbe93b4fd, 0x3ec4ade3, 0x00000000, 0xbec461a1, 0x3e934fa6, 0xbdc44a03, 0xbeef1ee8, 0x3e440b8b, 0xbe43ed40, 0x3eee3d9e, 0x3dc3b285, 0xbe92b090, 0x3ec318e5, 0x00000000, 0xbec2d2af, 0x3e925fd6, 0xbdc3110e, 0xbeebf736, 0x3e42e00d, 0xbe42c86e, 0x3eeb238b, 0x3dc29af6, 0xbe91e3d4, 0x3ec1a1b7, 0x00000000, 0xbec16038, 0x3e91a68f, 0xbdc22069, 0xbee90094, 0x3e41fc1a, 0xbe41eac9, 0x3ee839e0, 0x3dc1c9d0, 0xbe914b9c, 0x3ec04310, 0x00000000, 0xbec005c3, 0x3e9120ac, 0xbdc173ed, 0xbee63893, 0x3e415b8e, 0xbe41502b, 0x3ee57e29, 0x3dc13aef, 0xbe90e4d0, 0x3ebefb06, 0x00000000, 0xbebec1c1, 0x3e90cb1a, 0xbdc1077d, 0xbee39cbb, 0x3e40fa55, 0xbe40f47e, ];
    pub const EMPH_B2_L: [u32; 128] = [0x00000000, 0xbe90d7c3, 0xbf037822, 0x3eb31434, 0x3d90b19d, 0xbe58f867, 0xbeea69cd, 0x3ecef39f, 0x3e1083a3, 0xbe1078ff, 0xbece4e6c, 0x3ee8f180, 0x3e5888ae, 0xbd9051d4, 0xbeb1bc41, 0x3f010f1e, 0x3e9037f1, 0x00000000, 0xbe90284e, 0xbf005853, 0x3eb10939, 0x3d901344, 0xbe581354, 0xbee58ea6, 0x3ecb6dec, 0x3e0ffb9d, 0xbe0ff67a, 0xbecad73f, 0x3ee43409, 0x3e57dd57, 0xbd8fe4f7, 0xbeafd095, 0x3efc383f, 0x3e8fdaf7, 0x00000000, 0xbe8fd5c3, 0xbefae522, 0x3eaf2e78, 0x3d8fd020, 0xbe57b639, 0xbee11567, 0x3ec837be, 0x3e0fcc8f, 0xbe0fcc5b, 0xbec7ae65, 0x3edfd5fd, 0x3e57b41b, 0xbd8fce4b, 0xbeae1464, 0x3ef6bf41, 0x3e8fd053, 0x00000000, 0xbe8fd368, 0xbef58481, 0x3ead82a3, 0x3d8fdeda, 0xbe57d31f, 0xbedcf5ea, 0x3ec54a73, 0x3e0fed41, 0xbe0ff178, 0xbec4cd50, 0x3edbcf75, 0x3e57ff62, 0xbd9004c6, 0xbeac85da, 0x3ef1aaaa, 0x3e8fff22, 0x00000000, 0xbe90072c, 0xbef0865a, 0x3eac03a0, 0x3d9036a9, 0xbe585ce4, 0xbed928be, 0x3ec29fd4, 0x3e10550a, 0xbe105d2f, 0xbec22dd8, 0x3ed8192c, 0x3e58b25b, 0xbd907fe7, 0xbeab226b, 0x3eecf294, 0x3e904e7e, 0x00000000, 0xbe905922, 0xbeebe2fc, 0x3eaaaeb7, 0x3d90cf50, 0xbe594738, 0xbed5a711, 0x3ec03212, 0x3e10fbce, 0xbe110769, 0xbebfca42, 0x3ed4ac7d, 0x3e59c10e, 0xbd9137ba, 0xbea9e71e, 0x3ee88fce, 0x3e90ae2c, 0x00000000, 0xbe90ba07, 0xbee7934b, 0x3ea980d3, 0x3d91a11c, 0xbe5a869d, 0xbed26aa1, 0x3ebdfbd3, 0x3e11da00, 0xbe11e8a6, 0xbebd9d48, 0x3ed18351, 0x3e5b205c, 0xbd9224df, 0xbea8d0c9, 0x3ee47bba, 0x3e911566, 0x00000000, 0xbe9121d3, 0xbee390d1, 0x3ea876c6, 0x3d92a4ef, 0xbe5c1073, 0xbecf6dba, 0x3ebbf827, 0x3e12e89d, ];
    pub const EMPH_B2_R: [u32; 128] = [0x3edc6ffc, 0x3dba39fb, 0xbe8b9ee1, 0x3eb7649b, 0x00000000, 0xbeb71c56, 0x3e8b6fde, 0xbdb9dbee, 0xbeda6524, 0x3e39c024, 0xbe39b2e7, 0x3ed9a68e, 0x3db999ba, 0xbe8b2a56, 0x3eb5e0c0, 0x00000000, 0xbeb59cbe, 0x3e8b09ad, 0xbdb95865, 0xbed7b878, 0x3e3945f3, 0xbe393d57, 0x3ed7045c, 0x3db92d56, 0xbe8adc74, 0x3eb4742e, 0x00000000, 0xbeb4345d, 0x3e8ac938, 0xbdb906dd, 0xbed53174, 0x3e38fd25, 0xbe38f8dd, 0x3ed48741, 0x3db8f16e, 0xbe8ab2b4, 0x3eb31e68, 0x00000000, 0xbeb2e2ab, 0x3e8aac00, 0xbdb8e402, 0xbed2ce06, 0x3e38e26f, 0xbe38e22d, 0x3ed22d2d, 0x3db8e2b9, 0xbe8aaaa4, 0x3eb1dec0, 0x00000000, 0xbeb1a6f1, 0x3e8aaf99, 0xbdb8eca4, 0xbed08c32, 0x3e38f2a4, 0xbe38f622, 0x3ecff430, 0x3db8fe1a, 0xbe8ac1ee, 0x3eb0b466, 0x00000000, 0xbeb0805f, 0x3e8ad1b6, 0xbdb91daf, 0xbece6a17, 0x3e392ab5, 0xbe3931ae, 0x3ecdda6d, 0x3db94089, 0xbe8af5bc, 0x3eaf9e71, 0x00000000, 0xbeaf6e06, 0x3e8b0e89, 0xbdb97430, 0xbecc65ed, 0x3e3987b8, 0xbe3991e9, 0x3ecbde21, 0x3db9a721, 0xbe8b4026, 0x3eae9bed, 0x00000000, 0xbeae6eef, 0x3e8b5f84, 0xbdb9ed55, 0xbeca7e06, 0x3e3a06df, 0xbe3a1407, 0x3ec9fda6, 0x3dba2f1d, 0xbe8b9ab6, 0x3eadabda, 0x00000000, 0xbead8219, 0x3e8bbe90, 0xbdba866a, 0xbec8b0c4, 0x3e3aa579, 0xbe3ab55e, 0x3ec83766, 0x3dbad5db, 0xbe8c000e, 0x3eaccd35, 0x00000000, 0xbeaca685, 0x3e8c26bd, 0xbdbb3cdb, 0xbec6fcab, 0x3e3b60fe, 0xbe3b7363, 0x3ec689e9, 0x3dbb98d6, 0xbe8c6c0d, 0x3eabff06, 0x00000000, 0xbeabdb39, 0x3e8c9458, 0xbdbc0e39, 0xbec5604d, 0x3e3c36ff, 0xbe3c4bae, 0x3ec4f3c6, 0x3dbc75a5, 0xbe8cdba9, 0x3eab404f, 0x00000000, 0xbeab1f3a, 0x3e8d04ba, ];

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }

    #[test]
    fn engine_values_match_the_cpp() {
        let raws = [10000, 5013, 1, 1, 1, 10000];
        let v: Vec<f32> = (0..6).map(|k| engine_value(k, raws[k as usize])).collect();
        assert_eq!(bits(&v), ENGINE_VALUE);
        let raws2 = [2500, 2500, 0, 0, 0, 8000];
        let v2: Vec<f32> = (0..6).map(|k| engine_value(k, raws2[k as usize])).collect();
        assert_eq!(bits(&v2), ENGINE_VALUE2);
    }

    #[test]
    fn state_reader_matches_the_cpp() {
        let mut d = vec![0u8; 4 + 4 * 6 + 1];
        d[0..4].copy_from_slice(&2i32.to_le_bytes());
        for (k, raw) in [3000i32, 7000, 1, 0, 1, 9000].iter().enumerate() {
            d[4 + 4 * k..8 + 4 * k].copy_from_slice(&raw.to_le_bytes());
        }
        d[4 + 4 * 6] = 1;
        let s = parse(&d).unwrap();
        let mut p = [0.0f32; 6];
        to_params(&s, &mut p);
        assert_eq!(bits(&p), PARAMS);
        assert!(s.loudness_meter);
        let mut d1 = vec![0u8; 4 + 4 * 5];
        d1[0..4].copy_from_slice(&1i32.to_le_bytes());
        for (k, raw) in [1i32, 2, 3, 4, 5].iter().enumerate() {
            d1[4 + 4 * k..8 + 4 * k].copy_from_slice(&raw.to_le_bytes());
        }
        let s1 = parse(&d1).unwrap();
        assert_eq!(s1.raw[5], 10000);
        assert!(s1.loudness_meter);
        assert!(parse(&[3, 0, 0, 0]).is_none());
    }

    #[test]
    fn texts_match_the_cpp() {
        assert_eq!(param_text(0, 1.0), "+24.0 dB");
        assert_eq!(param_text(1, 0.5), "50%");
        assert_eq!(param_text(2, 0.0), "Hard");
        assert_eq!(param_text(5, 0.8), "-4.7 dB");
        assert_eq!(param_text(4, 1.0), "On");
    }

    #[test]
    fn limiter_matches_the_cpp() {
        let mut e = Engine::new();
        e.init(44100.0);
        let raws = [4000, 7000, 1, 1, 0, 9000];
        for (k, raw) in raws.iter().enumerate() {
            e.set_param(k as i32, engine_value(k as i32, *raw));
        }
        for blk in 0..3 {
            let mut l: Vec<f32> = (0..128).map(|i| { let t = blk * 128 + i; (((t * 13 % 17) as i32) - 8) as f32 / 9.0 }).collect();
            let mut r: Vec<f32> = (0..128).map(|i| { let t = blk * 128 + i; (((t * 7 % 11) as i32) - 5) as f32 / 7.0 }).collect();
            let (il, ir) = (l.clone(), r.clone());
            e.process(&il, &ir, &mut l, &mut r, 128);
            let (gl, gr) = match blk {
                0 => (&EMPH_B0_L[..], &EMPH_B0_R[..]),
                1 => (&EMPH_B1_L[..], &EMPH_B1_R[..]),
                _ => (&EMPH_B2_L[..], &EMPH_B2_R[..]),
            };
            assert_eq!(bits(&l), gl.to_vec(), "block {blk} L");
            assert_eq!(bits(&r), gr.to_vec(), "block {blk} R");
        }
        assert_eq!(e.gain_reduction().to_bits(), 0x3f800000);
    }
}
