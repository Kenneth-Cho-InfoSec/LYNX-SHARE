//! Port of `src/core/EmphasisFx.{h,cpp}`: FL Studio's Emphasis front end — FL's saved state
//! (record 0xD5), its controls and what it sends to the engine in `emphasis_engine`.
//!
//! Parameters are FL's controls over their range, value = (raw - min) / (max - min):
//!   [0] Bypass [1] Delta [2] Envelope order 1..4 [3] True peak [4] Channel mode 0 L/R, 1 M/S
//!   [5] Mode 0..3 [6] Input gain 0..10000 (0..+24 dB) [7] Linking 0..10000 [8] Emphasis 0..10000
//!   [9] Ceiling 0..10000 (FL's volume curve, 10000 = 0 dB) [10] Level matching [11] Oversampling 0..4
//!   [12] Hardness 0..9 [13] Loudness compensation [14] Instant recovery [15] DC block
//! Host blocks longer than 512 frames are processed as 512-frame engine calls, as FL's mixer does.

use crate::delphi_math;
use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};
use crate::emphasis_engine::Engine;
use std::any::Any;

pub const NUM_PARAMS: usize = 16;
pub const RAW_MIN: [i32; NUM_PARAMS] = [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
pub const RAW_MAX: [i32; NUM_PARAMS] = [1, 1, 4, 1, 1, 3, 10000, 10000, 10000, 10000, 1, 4, 9, 1, 1, 1];
/// A new instance (FL's "Default" preset).
pub const RAW_DEFAULT: [i32; NUM_PARAMS] = [0, 0, 1, 0, 0, 0, 0, 10000, 10000, 9912, 0, 2, 7, 0, 1, 1];
/// The engine's parameter index for each control.
pub const ENGINE_INDEX: [i32; NUM_PARAMS] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 25, 26, 27];

/// The plug-in's saved state (record 0xD5).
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

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn clamp_raw(k: usize, raw: i32) -> i32 {
    raw.clamp(RAW_MIN[k], RAW_MAX[k])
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
        s.raw[2] += 1; // the envelope order was stored 0-based
    }
    let mut o = 4 + 13 * 4 + 4 + if s.version >= 7 { 4 } else { 0 };
    s.raw[13] = 0;
    s.raw[14] = 0;
    s.raw[15] = 0;
    if s.version >= 9 && d.len() > o {
        s.raw[13] = (d[o] != 0) as i32;
        o += 1;
    }
    if s.version >= 10 && d.len() >= o + 2 {
        s.raw[14] = (d[o] != 0) as i32;
        s.raw[15] = (d[o + 1] != 0) as i32;
    }
    for k in 0..NUM_PARAMS {
        s.raw[k] = clamp_raw(k, s.raw[k]);
    }
    Some(s)
}

pub fn to_params(s: &State, params: &mut EffectParams) {
    for k in 0..NUM_PARAMS {
        let lo = RAW_MIN[k];
        let hi = RAW_MAX[k];
        params[k] = (((s.raw[k] - lo) as f64) / ((hi - lo) as f64)).clamp(0.0, 1.0) as f32;
    }
}

pub fn raw_value(param: i32, v01: f32) -> i32 {
    let k = (param.clamp(0, (NUM_PARAMS - 1) as i32)) as usize;
    RAW_MIN[k] + (v01.clamp(0.0, 1.0) * ((RAW_MAX[k] - RAW_MIN[k]) as f32)).round_ties_even() as i32
}

/// What the front end sends to the engine for control `k` at raw value `raw`.
pub fn engine_value(k_in: i32, raw_in: i32) -> f32 {
    let k = (k_in.clamp(0, (NUM_PARAMS - 1) as i32)) as usize;
    let raw = clamp_raw(k, raw_in);
    let x = ((raw as f64) * (1.0 / 10000.0)) as f32;
    match k {
        2 => (raw - 1) as f32,
        6 => ((x as f64) * 24.0) as f32,
        7 | 8 => x,
        9 => {
            // FL's volume curve (e^(x*ln 11) - 1) / 10 in dB
            let v: f32 =
                if x == 1.0 { 1.0 } else { ((delphi_math::exp((x * 2.39789534f32) as f64) - 1.0) * (0.1f32 as f64)) as f32 };
            if !(v > 0.0) {
                return f32::NEG_INFINITY;
            }
            (delphi_math::ln(v as f64) * 0.4342944819032518 * 20.0) as f32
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
        2 | 12 => format!("{}", raw),
        4 => {
            if raw != 0 {
                "M/S".to_string()
            } else {
                "L/R".to_string()
            }
        }
        5 => ["Versatile", "Loud", "Transient", "Steady"][(raw.clamp(0, 3)) as usize].to_string(),
        6 => format!("{:+.1} dB", engine_value(6, raw) as f64),
        7 => format!("{:.0}%", (raw as f64) / 100.0),
        8 => {
            if raw == 0 {
                "Off".to_string()
            } else {
                format!("{:.0}%", (raw as f64) / 100.0)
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
                format!("{}x", 1 << raw)
            }
        }
        _ => String::new(),
    }
}

pub fn info() -> EffectInfo {
    let names = [
        "Bypass", "Delta", "Envelope order", "True peak", "Channel mode", "Mode", "Input gain", "Linking",
        "Emphasis", "Ceiling", "Level matching", "Oversampling", "Hardness", "Loudness compensation",
        "Instant recovery", "DC block",
    ];
    EffectInfo {
        name: "Emphasis",
        params: (0..NUM_PARAMS)
            .map(|k| EffectParamInfo {
                name: names[k],
                default_value: ((RAW_DEFAULT[k] - RAW_MIN[k]) as f32) / ((RAW_MAX[k] - RAW_MIN[k]) as f32),
            })
            .collect(),
    }
}

const MAX_BLOCK: usize = 512;
const WARM_UP: usize = 1536 + 768;

pub struct EmphasisEffect {
    ep: [f32; 28],
    engine: Engine,
    current: [i32; NUM_PARAMS],
    rate: f32,
    latency: i32,
    ready: bool,
}

impl EmphasisEffect {
    pub fn new(initial: Option<&EffectParams>) -> Self {
        let mut ep = [0.0f32; 28];
        for k in 0..NUM_PARAMS {
            ep[ENGINE_INDEX[k] as usize] =
                engine_value(k as i32, initial.map(|p| raw_value(k as i32, p[k])).unwrap_or(RAW_DEFAULT[k]));
        }
        Self { ep, engine: Engine::new(), current: [0; NUM_PARAMS], rate: 44100.0, latency: 0, ready: false }
    }
}

impl Effect for EmphasisEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate as f32;
        self.ready = false;
    }
    fn reset(&mut self) {} // FL's flush only resets the plug-in's meters
    fn latency_samples(&self) -> i32 {
        if self.ready { self.latency } else { Engine::latency_for(self.rate, &self.ep) }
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
            // FL's mixer runs the plug-in on silence before a render starts.
            let mut zl = [0.0f32; MAX_BLOCK];
            let mut zr = [0.0f32; MAX_BLOCK];
            let mut ol = [0.0f32; MAX_BLOCK];
            let mut orr = [0.0f32; MAX_BLOCK];
            let mut done = 0;
            while done < WARM_UP {
                zl.fill(0.0);
                zr.fill(0.0);
                let m = MAX_BLOCK.min(WARM_UP - done);
                self.engine.process(&zl, &zr, &mut ol, &mut orr, m);
                done += m;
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
            let inp_l: Vec<f32> = left[done..done + m].to_vec();
            let inp_r: Vec<f32> = right[done..done + m].to_vec();
            let mut ol = vec![0.0f32; m];
            let mut orr = vec![0.0f32; m];
            self.engine.process(&inp_l, &inp_r, &mut ol, &mut orr, m);
            left[done..done + m].copy_from_slice(&ol);
            right[done..done + m].copy_from_slice(&orr);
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

    fn emphasis_state(version: i32, raw13: [i32; 13], options: [u8; 3]) -> Vec<u8> {
        let mut d = vec![0u8; 4 + 13 * 4 + 8];
        d[0..4].copy_from_slice(&version.to_le_bytes());
        for (i, v) in raw13.iter().enumerate() {
            d[4 + 4 * i..8 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        d[60..64].copy_from_slice(&1i32.to_le_bytes());
        if version >= 9 {
            d.push(options[0]);
        }
        if version >= 10 {
            d.push(options[1]);
            d.push(options[2]);
        }
        d
    }

    fn fnv1a(l: &[f32], r: &[f32]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for i in 0..l.len() {
            for v in [l[i], r[i]] {
                h = (h ^ (v.to_bits() as u64)).wrapping_mul(0x100000001b3);
            }
        }
        h
    }

    fn signal() -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0f32; 24000];
        let mut r = vec![0.0f32; 24000];
        let mut s: u32 = 12345;
        let amps = [0.3f32, 1.5, 0.05, 3.0, 0.8, 0.0, 2.0, 0.4];
        for i in 0..24000 {
            let a = amps[(i / 3000) % 8];
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            l[i] = (((s >> 8) as f32) / 8388608.0 - 1.0) * a;
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            r[i] = (((s >> 8) as f32) / 8388608.0 - 1.0) * a;
        }
        (l, r)
    }

    // tests/Emphasis167fTests.inc emphasis_state_and_engine_values_match_fl (engine-value part)
    #[test]
    fn state_and_engine_values_match_fl() {
        let def = emphasis_state(10, [0, 0, 1, 0, 0, 0, 0, 10000, 10000, 9912, 0, 2, 7], [0, 1, 1]);
        let s = parse(&def).expect("default state");
        assert_eq!(s.raw, RAW_DEFAULT);
        let mut params: EffectParams = [0.0; crate::effects::MAX_EFFECT_PARAMS];
        to_params(&s, &mut params);
        for k in 0..NUM_PARAMS {
            let expect = ((RAW_DEFAULT[k] - RAW_MIN[k]) as f32) / ((RAW_MAX[k] - RAW_MIN[k]) as f32);
            assert!((params[k] - expect).abs() < 1e-6, "param {k}");
        }
        let v7 = parse(&emphasis_state(7, [0, 0, 0, 0, 0, 0, 0, 10000, 10000, 9912, 0, 2, 7], [0, 0, 0])).unwrap();
        assert_eq!(v7.raw[2], 1);
        assert_eq!(v7.raw[13], 0);
        assert_eq!(v7.raw[14], 0);
        assert_eq!(v7.raw[15], 0);
        let v9 = parse(&emphasis_state(9, [0, 0, 3, 0, 0, 0, 0, 10000, 10000, 9912, 0, 2, 7], [1, 1, 1])).unwrap();
        assert_eq!(v9.raw[2], 3);
        assert_eq!(v9.raw[13], 1);
        assert_eq!(v9.raw[14], 0);
        assert!(parse(&vec![0u8; 20]).is_none());

        assert_eq!(engine_value(2, 4), 3.0);
        assert_eq!(engine_value(6, 625), 1.5);
        assert_eq!(engine_value(6, 2081), 4.9944);
        assert_eq!(engine_value(7, 7475), 0.7475);
        assert_eq!(engine_value(8, 5033), 0.5033);
        let ceiling: [(i32, u32); 6] = [
            (1000, 0xc1fabac9),
            (3000, 0xc19c6707),
            (7000, 0xc0e6e0c7),
            (9500, 0xbf938d0a),
            (9900, 0xbe6ae35b),
            (9912, 0xbe4eabd5),
        ];
        for (raw, bits) in ceiling {
            assert_eq!(engine_value(9, raw).to_bits(), bits, "ceiling {raw}");
        }
        assert_eq!(engine_value(9, 10000), 0.0);
        assert!(engine_value(9, 0).is_infinite() && engine_value(9, 0) < 0.0);
        assert_eq!(param_text(5, 1.0), "Steady");
        assert_eq!(param_text(11, 1.0), "16x");
        assert_eq!(param_text(4, 1.0), "M/S");
        assert_eq!(param_text(8, 0.0), "Off");
        assert_eq!(param_text(2, 1.0), "4");
    }

    // tests/Emphasis167fTests.inc emphasis_matches_fl_engine: FNV-1a goldens of FL's DLL
    #[test]
    fn matches_fl_engine_goldens() {
        struct Case {
            version: i32,
            raw: [i32; 13],
            options: [u8; 3],
            hash44: u64,
            hash48: u64,
        }
        let cases = [
            Case {
                version: 10,
                raw: [0, 0, 1, 0, 0, 0, 0, 10000, 10000, 9912, 0, 2, 7],
                options: [0, 1, 1],
                hash44: 0x6dbb0cdfd687f2ab,
                hash48: 0xf990cbf2ee5448bf,
            },
            Case {
                version: 8,
                raw: [0, 0, 1, 0, 1, 0, 2499, 7475, 10000, 9900, 0, 1, 8],
                options: [0, 0, 0],
                hash44: 0x5b8303e83cbc37e5,
                hash48: 0x2b8742c7006b815b,
            },
            Case {
                version: 8,
                raw: [0, 0, 4, 1, 0, 3, 889, 10000, 10000, 9874, 0, 1, 6],
                options: [0, 0, 0],
                hash44: 0xc665f77415828310,
                hash48: 0xdbe633988df90965,
            },
            Case {
                version: 10,
                raw: [0, 0, 1, 0, 0, 1, 4000, 10000, 10000, 9912, 1, 4, 0],
                options: [1, 0, 1],
                hash44: 0x9500799e32c644e2,
                hash48: 0xe2cbb82388789043,
            },
            Case {
                version: 10,
                raw: [0, 1, 2, 0, 0, 2, 6000, 10000, 5000, 9912, 0, 0, 9],
                options: [0, 1, 0],
                hash44: 0x53159b307e2c57da,
                hash48: 0x87aa8e9a0d1e1ec2,
            },
            Case {
                version: 10,
                raw: [1, 0, 1, 0, 0, 0, 3000, 10000, 10000, 9912, 0, 2, 7],
                options: [0, 1, 1],
                hash44: 0xbe5984abc51cdaa6,
                hash48: 0xdaf3a86157b4b7cb,
            },
        ];
        for (ci, c) in cases.iter().enumerate() {
            let st = parse(&emphasis_state(c.version, c.raw, c.options)).unwrap();
            let mut params: EffectParams = [0.0; crate::effects::MAX_EFFECT_PARAMS];
            to_params(&st, &mut params);
            for (rate, expect) in [(44100.0, c.hash44), (48000.0, c.hash48)] {
                let mut fx = make(Some(&params));
                fx.prepare(rate);
                let (mut l, mut r) = signal();
                let mut i = 0;
                while i < 24000 {
                    let m = 512.min(24000 - i);
                    fx.process(&mut l[i..], &mut r[i..], m, &params, 120.0);
                    i += m;
                }
                assert_eq!(fnv1a(&l, &r), expect, "case {ci} @ {rate}");
            }
        }
    }

    // tests/Emphasis167fTests.inc emphasis_reports_its_latency_before_the_first_block
    #[test]
    fn reports_latency_before_first_block() {
        let mut params: EffectParams = [0.0; crate::effects::MAX_EFFECT_PARAMS];
        let st = State::default();
        to_params(&st, &mut params);
        let mut fx = make(Some(&params));
        fx.prepare(44100.0);
        assert_eq!(fx.latency_samples(), 2381);
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        fx.process(&mut l, &mut r, 512, &params, 120.0);
        assert_eq!(fx.latency_samples(), 2381);
    }
}
