//! Port of `src/core/EmphasisFx.{h,cpp}`: FL Studio's Emphasis (the mastering limiter) front end —
//! FL's saved state (record 0xD5), its 16 controls, parameter texts, and what it sends to
//! [`super::emphasis_engine::Engine`]. DelphiMath comes from `lynx-fx`, as in the C++.

use std::any::Any;

use lynx_dsp::effects::{Effect, EffectParams};

use crate::emphasis_engine::Engine;

pub const NUM_PARAMS: usize = 16;
pub const RAW_MIN: [i32; NUM_PARAMS] = [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
pub const RAW_MAX: [i32; NUM_PARAMS] = [1, 1, 4, 1, 1, 3, 10000, 10000, 10000, 10000, 1, 4, 9, 1, 1, 1];
pub const RAW_DEFAULT: [i32; NUM_PARAMS] = [0, 0, 1, 0, 0, 0, 0, 10000, 10000, 9912, 0, 2, 7, 0, 1, 1];
pub const ENGINE_INDEX: [i32; NUM_PARAMS] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 25, 26, 27];

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn clamp_raw(k: usize, raw: i32) -> i32 {
    raw.clamp(RAW_MIN[k], RAW_MAX[k])
}

/// The plug-in's saved state (record 0xD5): i32 version (<= 10), 13 controls, UI page fields,
/// then (v >= 9) loudness compensation byte, (v >= 10) instant-recovery and DC-block bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub version: i32,
    pub raw: [i32; NUM_PARAMS],
}

impl Default for State {
    fn default() -> Self {
        Self { version: 10, raw: RAW_DEFAULT }
    }
}

pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 + 13 * 4 {
        return None;
    }
    let mut s = State::default();
    s.version = i32_at(d, 0);
    if s.version < 1 || s.version > 10 {
        return None;
    }
    for k in 0..13 {
        s.raw[k] = i32_at(d, 4 + 4 * k);
    }
    if s.version < 8 {
        s.raw[2] += 1; // envelope order was stored 0-based
    }
    let mut o = 4 + 13 * 4 + 4 + if s.version >= 7 { 4 } else { 0 };
    s.raw[13] = 0;
    s.raw[14] = 0;
    s.raw[15] = 0;
    if s.version >= 9 && d.len() > o {
        s.raw[13] = if d[o] != 0 { 1 } else { 0 };
        o += 1;
    }
    if s.version >= 10 && d.len() >= o + 2 {
        s.raw[14] = if d[o] != 0 { 1 } else { 0 };
        s.raw[15] = if d[o + 1] != 0 { 1 } else { 0 };
    }
    for k in 0..NUM_PARAMS {
        s.raw[k] = clamp_raw(k, s.raw[k]);
    }
    Some(s)
}

pub fn to_params(s: &State, params: &mut [f32]) {
    for k in 0..NUM_PARAMS {
        let lo = RAW_MIN[k];
        let hi = RAW_MAX[k];
        params[k] = (((s.raw[k] - lo) as f64 / (hi - lo) as f64).clamp(0.0, 1.0)) as f32;
    }
}

pub fn raw_value(param: i32, v01: f32) -> i32 {
    let k = (param.clamp(0, NUM_PARAMS as i32 - 1)) as usize;
    RAW_MIN[k] + (v01.clamp(0.0, 1.0) * (RAW_MAX[k] - RAW_MIN[k]) as f32).round() as i32
}

/// What the front end sends to the engine for control k at raw value v.
pub fn engine_value(k0: i32, raw0: i32) -> f32 {
    let k = k0.clamp(0, NUM_PARAMS as i32 - 1) as usize;
    let raw = clamp_raw(k, raw0);
    let x = ((raw as f64) * (1.0 / 10000.0)) as f32;
    match k {
        2 => (raw - 1) as f32,
        6 => ((x as f64) * 24.0) as f32,
        7 | 8 => x,
        9 => {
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
        _ => raw as f32,
    }
}

pub fn param_text(param: i32, v01: f32) -> String {
    let raw = raw_value(param, v01);
    match param {
        0 | 1 | 3 | 10 | 13 | 14 | 15 => {
            if raw != 0 {
                "On".to_string()
            } else {
                "Off".to_string()
            }
        }
        2 => format!("{}", raw),
        4 => {
            if raw != 0 {
                "M/S".to_string()
            } else {
                "L/R".to_string()
            }
        }
        5 => ["Versatile", "Loud", "Transient", "Steady"][raw.clamp(0, 3) as usize].to_string(),
        6 => format!("{:+.1} dB", engine_value(6, raw) as f64),
        7 => format!("{:.0}%", raw as f64 / 100.0),
        8 => {
            if raw == 0 {
                "Off".to_string()
            } else {
                format!("{:.0}%", raw as f64 / 100.0)
            }
        }
        9 => {
            let db = engine_value(9, raw);
            if !db.is_finite() {
                "-inf dB".to_string()
            } else {
                format!("{:.2} dB", db as f64)
            }
        }
        11 => {
            if raw == 0 {
                "Off".to_string()
            } else {
                format!("{}x", 1i32 << raw)
            }
        }
        12 => format!("{}", raw),
        _ => String::new(),
    }
}

const MAX_BLOCK: usize = 512;
const WARM_UP_SAMPLES: usize = 1536 + 768;

pub struct EmphasisEffect {
    engine: Engine,
    ep: [f32; 28], // initial controls as engine values, by engine index
    current: [i32; NUM_PARAMS],
    rate: f32,
    latency: i32,
    ready: bool,
}

impl EmphasisEffect {
    pub fn new(initial: Option<&EffectParams>) -> Self {
        let mut ep = [0.0f32; 28];
        for k in 0..NUM_PARAMS {
            let raw = match initial {
                Some(p) => raw_value(k as i32, p[k]),
                None => RAW_DEFAULT[k],
            };
            ep[ENGINE_INDEX[k] as usize] = engine_value(k as i32, raw);
        }
        Self { engine: Engine::new(), ep, current: [0; NUM_PARAMS], rate: 44100.0, latency: 0, ready: false }
    }
}

impl Default for EmphasisEffect {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Effect for EmphasisEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate as f32;
        self.ready = false;
    }

    fn reset(&mut self) {} // FL's flush only resets the plug-in's meters

    fn latency_samples(&self) -> i32 {
        if self.ready {
            self.latency
        } else {
            Engine::latency_for(self.rate, &self.ep)
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let mut raw = [0i32; NUM_PARAMS];
        for k in 0..NUM_PARAMS {
            raw[k] = raw_value(k as i32, params[k]);
        }
        if !self.ready {
            self.engine.prepare(self.rate, MAX_BLOCK as i32);
            const LOAD_ORDER: [usize; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 10, 14, 15, 13];
            for &k in LOAD_ORDER.iter() {
                self.engine.set_param(ENGINE_INDEX[k], engine_value(k as i32, raw[k]));
            }
            self.current = raw;
            self.ready = true;
            self.latency = self.engine.latency();
            // FL's mixer runs the plug-in on silence before a render starts
            let mut zl = [0.0f32; MAX_BLOCK];
            let mut zr = [0.0f32; MAX_BLOCK];
            let mut ol = [0.0f32; MAX_BLOCK];
            let mut or = [0.0f32; MAX_BLOCK];
            let mut done = 0;
            while done < WARM_UP_SAMPLES {
                zl.fill(0.0);
                zr.fill(0.0);
                let m = MAX_BLOCK.min(WARM_UP_SAMPLES - done);
                self.engine.process(&zl.clone(), &zr.clone(), &mut ol[..m], &mut or[..m], m);
                // engine.process copies inputs to xin first; passing clones keeps ol/or independent above
                done += MAX_BLOCK;
            }
        } else {
            let mut changed = false;
            for k in 0..NUM_PARAMS {
                if raw[k] != self.current[k] {
                    self.engine.set_param(ENGINE_INDEX[k], engine_value(k as i32, raw[k]));
                    self.current[k] = raw[k];
                    changed = true;
                }
            }
            if changed {
                self.latency = self.engine.latency();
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

pub fn make(initial: Option<&EffectParams>) -> Box<dyn Effect> {
    Box::new(EmphasisEffect::new(initial))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_parse_versions() {
        assert!(parse(&[0u8; 10]).is_none());
        let mut d = vec![0u8; 4 + 13 * 4 + 4 + 4 + 3];
        d[0..4].copy_from_slice(&10i32.to_le_bytes());
        for k in 0..13 {
            d[4 + 4 * k..8 + 4 * k].copy_from_slice(&RAW_DEFAULT[k].to_le_bytes());
        }
        d[4 + 52 + 4 + 4] = 1; // loudness comp byte (v>=9)
        d[4 + 52 + 4 + 4 + 1] = 1; // instant recovery
        d[4 + 52 + 4 + 4 + 2] = 0;
        let s = parse(&d).unwrap();
        assert_eq!(s.version, 10);
        assert_eq!(s.raw[13], 1);
        assert_eq!(s.raw[14], 1);
        assert_eq!(s.raw[15], 0);
        assert_eq!(s.raw[2], 1);
        // v7: order stored 0-based, no option bytes
        let mut d7 = vec![0u8; 4 + 13 * 4 + 4 + 4];
        d7[0..4].copy_from_slice(&7i32.to_le_bytes());
        for k in 0..13 {
            let v = if k == 2 { 0 } else { RAW_DEFAULT[k] };
            d7[4 + 4 * k..8 + 4 * k].copy_from_slice(&v.to_le_bytes());
        }
        let s7 = parse(&d7).unwrap();
        assert_eq!(s7.raw[2], 1);
        assert_eq!(s7.raw[13], 0);
        // version out of range
        d7[0..4].copy_from_slice(&11i32.to_le_bytes());
        assert!(parse(&d7).is_none());
        // clamping
        let mut d8 = d.clone();
        d8[4 + 24..8 + 24].copy_from_slice(&99999i32.to_le_bytes()); // control 6 (input gain) raw
        let s8 = parse(&d8).unwrap();
        assert_eq!(s8.raw[6], 10000);
    }

    #[test]
    fn params_texts_and_engine_values() {
        let s = State::default();
        let mut p = [0.0f32; NUM_PARAMS];
        to_params(&s, &mut p);
        assert_eq!(p[2], 0.0);
        assert_eq!(p[7], 1.0);
        assert_eq!(p[11], 0.5);
        assert_eq!(engine_value(2, 1), 0.0);
        assert_eq!(engine_value(2, 4), 3.0);
        assert_eq!(engine_value(6, 5000), 12.0);
        assert_eq!(engine_value(9, 0), f32::NEG_INFINITY);
        assert!(engine_value(9, 10000).abs() < 1e-6);
        assert_eq!(param_text(0, 0.0), "Off");
        assert_eq!(param_text(0, 1.0), "On");
        assert_eq!(param_text(4, 1.0), "M/S");
        assert_eq!(param_text(5, 0.0), "Versatile");
        assert_eq!(param_text(5, 1.0), "Steady");
        assert_eq!(param_text(8, 0.0), "Off");
        assert_eq!(param_text(11, 0.0), "Off");
        assert_eq!(param_text(11, 0.5), "4x");
        assert_eq!(param_text(9, 0.0), "-inf dB");
        assert_eq!(param_text(99, 0.5), "");
    }

    #[test]
    fn effect_runs_finite_and_reports_latency() {
        let mut fx = make(None);
        fx.prepare(48000.0);
        // default preset: 4x (index 2), hardness 7, 1st order, instant recovery on
        let lat0 = fx.latency_samples();
        assert!(lat0 > 0, "latency {lat0}");
        let p: EffectParams = {
            let mut a = [0.0f32; 192];
            let s = State::default();
            let mut q = [0.0f32; NUM_PARAMS];
            to_params(&s, &mut q);
            a[..NUM_PARAMS].copy_from_slice(&q);
            a
        };
        let n = 900;
        let mut l: Vec<f32> = (0..n).map(|i| 0.8 * ((i as f32) * 0.09).sin()).collect();
        let mut r: Vec<f32> = (0..n).map(|i| 0.7 * ((i as f32) * 0.05).cos()).collect();
        fx.process(&mut l, &mut r, n, &p, 120.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        assert_eq!(fx.latency_samples(), lat0);
        // hard-driven input stays bounded-ish (limiter ceiling ~0 dB + gains)
        assert!(l.iter().chain(r.iter()).all(|v| v.abs() < 4.0));
    }

    #[test]
    fn emphasis_167f_engine_values_ceiling_bits_and_latency() {
        // From tests/Emphasis167fTests.inc: engine_value and exact ceiling bit patterns
        assert_eq!(engine_value(2, 4), 3.0);
        assert_eq!(engine_value(6, 625), 1.5);
        assert_eq!(engine_value(6, 2081), 4.9944);
        assert_eq!(engine_value(7, 7475), 0.7475);
        assert_eq!(engine_value(8, 5033), 0.5033);
        let ceiling_cases: [(i32, u32); 6] = [
            (1000, 0xc1fabac9),
            (3000, 0xc19c6707),
            (7000, 0xc0e6e0c7),
            (9500, 0xbf938d0a),
            (9900, 0xbe6ae35b),
            (9912, 0xbe4eabd5),
        ];
        for (raw, bits) in ceiling_cases {
            let v = engine_value(9, raw);
            assert_eq!(v.to_bits(), bits, "ceiling raw={raw} bits={:#010x}", v.to_bits());
        }
        assert_eq!(engine_value(9, 10000), 0.0);
        assert!(engine_value(9, 0).is_infinite());

        // From tests/Emphasis167fTests.inc: Default preset at 44.1 kHz reports 2381 samples before and after first block
        let mut fx = make(None);
        fx.prepare(44100.0);
        assert_eq!(fx.latency_samples(), 2381);
        let mut p: EffectParams = [0.0f32; 192];
        let mut q = [0.0f32; NUM_PARAMS];
        to_params(&State::default(), &mut q);
        p[..NUM_PARAMS].copy_from_slice(&q);
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        fx.process(&mut l, &mut r, 512, &p, 120.0);
        assert_eq!(fx.latency_samples(), 2381);
    }
}
