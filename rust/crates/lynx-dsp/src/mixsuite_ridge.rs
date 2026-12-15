//! Port of the Ridge Strip of `src/core/MixSuite.{h,cpp}` (`makeRidge`), own engine (`voicing` off):
//! input trim, 3rd-order high-pass / low-pass, 4-band EQ (brown / black curves), compressor and gate /
//! expander with an optional side chain, process order, the DRIVE section, phase and the ANALOG noise.
//! The console voicings (E / 4K / Modern / Vocal / 32C) and the hidden omni law are not in this slice:
//! they live in the VoiceMatch / VoxStrip / OmniStrip counterparts.

use std::any::Any;

use crate::biquad::Biquad;
use crate::vox_strip::{self, Engine as VoxEngine};
use crate::mixsuite_omni::OmniEngine;
use crate::effects::{Effect, EffectParams};
use crate::mixsuite::{db_to_gain, gain_to_db, lin, log_map, on, Meters, OnePoleHp, PI};
use crate::mixsuite_kiln::{drive_input_db, drive_model_index, drive_trim_db, DriveStage};

// ---- Ridge parameter indices (MixSuite.h ridge::Param) -----------------------------------------
pub const INPUT: usize = 0;
pub const HPF: usize = 1;
pub const LPF: usize = 2;
pub const LF_GAIN: usize = 3;
pub const LF_FREQ: usize = 4;
pub const LF_BELL: usize = 5;
pub const LMF_GAIN: usize = 6;
pub const LMF_FREQ: usize = 7;
pub const LMF_Q: usize = 8;
pub const HMF_GAIN: usize = 9;
pub const HMF_FREQ: usize = 10;
pub const HMF_Q: usize = 11;
pub const HF_GAIN: usize = 12;
pub const HF_FREQ: usize = 13;
pub const HF_BELL: usize = 14;
pub const CURVE: usize = 15;
pub const EQ_ON: usize = 16;
pub const COMP_RATIO: usize = 17;
pub const COMP_THRESHOLD: usize = 18;
pub const COMP_RELEASE: usize = 19;
pub const COMP_FAST_ATTACK: usize = 20;
pub const GATE_RANGE: usize = 21;
pub const GATE_THRESHOLD: usize = 22;
pub const GATE_RELEASE: usize = 23;
pub const GATE_FAST_ATTACK: usize = 24;
pub const EXPANDER: usize = 25;
pub const DYN_ON: usize = 26;
pub const ORDER: usize = 27;
pub const FILTERS_TO_SIDECHAIN: usize = 28;
pub const OUTPUT: usize = 29;
pub const PHASE: usize = 30;
pub const COMP_MIX: usize = 31;
pub const AUTO_MAKEUP: usize = 68;
pub const ANALOG: usize = 69;
pub const DRIVE_ON: usize = 79;
pub const DRIVE_MODEL: usize = 80;
pub const DRIVE_AMOUNT: usize = 81;
pub const DRIVE_INPUT: usize = 82;
pub const DRIVE_TRIM: usize = 83;
pub const DRIVE_MIX: usize = 84;

pub fn hpf_hz(v: f32) -> f64 {
    if v <= 0.0 { 0.0 } else { log_map(v, 16.0, 350.0) }
}
pub fn lpf_hz(v: f32) -> f64 {
    if v <= 0.0 { 0.0 } else { log_map(v, 22000.0, 3000.0) }
}
pub fn band_gain_db(v: f32, black: bool) -> f64 {
    (2.0 * v.clamp(0.0, 1.0) as f64 - 1.0) * if black { 18.0 } else { 15.0 }
}
pub fn lf_hz(v: f32) -> f64 {
    log_map(v, 30.0, 450.0)
}
pub fn lmf_hz(v: f32) -> f64 {
    log_map(v, 200.0, 2500.0)
}
pub fn hmf_hz(v: f32) -> f64 {
    log_map(v, 600.0, 7000.0)
}
pub fn hf_hz(v: f32) -> f64 {
    log_map(v, 1500.0, 16000.0)
}
pub fn band_q(v: f32) -> f64 {
    log_map(v, 0.5, 2.5)
}
pub fn ratio(v: f32) -> f64 {
    if v >= 0.999 { 1e9 } else { 1.0 + 19.0 * (v.clamp(0.0, 1.0) as f64).powi(2) }
}
pub fn comp_threshold_db(v: f32) -> f64 {
    lin(v, -40.0, 0.0)
}
pub fn release_seconds(v: f32) -> f64 {
    log_map(v, 0.1, 4.0)
}
pub fn gate_range_db(v: f32) -> f64 {
    lin(v, 0.0, 60.0)
}
pub fn gate_threshold_db(v: f32) -> f64 {
    lin(v, -80.0, 0.0)
}
pub fn trim_db(v: f32) -> f64 {
    lin(v, -20.0, 20.0)
}
pub fn comp_gr_cap_db(v: f32) -> f64 {
    if v > 1e-6 { 60.0 * v.min(1.0) as f64 } else { 1e9 }
}
pub fn comp_attack_fine_seconds(v: f32) -> f64 {
    0.25 * v.clamp(0.0, 1.0) as f64
}

fn coef(seconds: f64, sr: f64) -> f64 {
    if seconds <= 0.0 { 0.0 } else { (-1.0 / (seconds * sr)).exp() }
}

// Giannoulis et al. 2012, eq. (4): soft-knee gain computer, output level for input level x (dB)
fn gain_computer(x: f64, threshold: f64, r: f64) -> f64 {
    const KNEE_DB: f64 = 6.0;
    let over = x - threshold;
    if 2.0 * over < -KNEE_DB {
        return x;
    }
    if 2.0 * over.abs() <= KNEE_DB {
        return x + (1.0 / r - 1.0) * (over + KNEE_DB / 2.0) * (over + KNEE_DB / 2.0) / (2.0 * KNEE_DB);
    }
    threshold + over / r
}

fn prop_q(q: f64, gain_db: f64) -> f64 {
    (q * (0.5 + gain_db.abs() / 12.0)).max(0.2)
}

// ---- the EQ section's filters (Ridge's own engine) ---------------------------------------------
#[derive(Clone, Default)]
struct EqDesign {
    hp1: OnePoleHp,
    hp2: Biquad,
    lp: Biquad,
    lf: Biquad,
    lmf: Biquad,
    hmf: Biquad,
    hf: Biquad,
    hp_on: bool,
    lp_on: bool,
}

impl EqDesign {
    fn design(&mut self, p: &EffectParams, sr: f64) {
        if h32_voicing(p) {
            self.design32(p, sr);
            return;
        }
        let black = on(p[CURVE]);
        self.hp_on = p[HPF] > 0.0;
        self.lp_on = p[LPF] > 0.0;
        if self.hp_on {
            self.hp1.set(sr, hpf_hz(p[HPF]));
            self.hp2.filter(sr, 1, hpf_hz(p[HPF]), 1.0);
        }
        if self.lp_on {
            self.lp.filter(sr, 0, lpf_hz(p[LPF]).min(sr * 0.45), 0.70710678);
        }
        let nyq = sr * 0.49;
        let shelf_s = if black { 1.6 } else { 1.0 };
        let lg = band_gain_db(p[LF_GAIN], black);
        let hg = band_gain_db(p[HF_GAIN], black);
        if on(p[LF_BELL]) {
            self.lf.peaking(sr, lf_hz(p[LF_FREQ]), if black { prop_q(0.9, lg) } else { 0.9 }, lg);
        } else {
            self.lf.shelf(sr, lf_hz(p[LF_FREQ]), lg, false, shelf_s);
        }
        if on(p[HF_BELL]) {
            self.hf.peaking(sr, hf_hz(p[HF_FREQ]).min(nyq), if black { prop_q(0.9, hg) } else { 0.9 }, hg);
        } else {
            self.hf.shelf(sr, hf_hz(p[HF_FREQ]).min(nyq), hg, true, shelf_s);
        }
        let mg = band_gain_db(p[LMF_GAIN], black);
        let ng = band_gain_db(p[HMF_GAIN], black);
        self.lmf.peaking(sr, lmf_hz(p[LMF_FREQ]), if black { prop_q(band_q(p[LMF_Q]), mg) } else { band_q(p[LMF_Q]) }, mg);
        self.hmf.peaking(sr, hmf_hz(p[HMF_FREQ]).min(nyq), if black { prop_q(band_q(p[HMF_Q]), ng) } else { band_q(p[HMF_Q]) }, ng);
    }

    fn reset(&mut self) {
        self.hp1.reset();
        for b in [&mut self.hp2, &mut self.lp, &mut self.lf, &mut self.lmf, &mut self.hmf, &mut self.hf] {
            b.reset();
        }
    }

    fn filters_mut(&mut self, a: f32, b: f32) -> (f32, f32) {
        let (mut a, mut b) = (a, b);
        if self.hp_on {
            a = self.hp2.process(self.hp1.process(a, 0), 0);
            b = self.hp2.process(self.hp1.process(b, 1), 1);
        }
        if self.lp_on {
            a = self.lp.process(a, 0);
            b = self.lp.process(b, 1);
        }
        (a, b)
    }

    fn bands(&mut self, a: f32, b: f32) -> (f32, f32) {
        let a = self.hf.process(self.hmf.process(self.lmf.process(self.lf.process(a, 0), 0), 0), 0);
        let b = self.hf.process(self.hmf.process(self.lmf.process(self.lf.process(b, 1), 1), 1), 1);
        (a, b)
    }
}

// ---- the strip ---------------------------------------------------------------------------------
pub struct RidgeStrip {
    sr: f64,
    audio: EqDesign,
    side: EqDesign,
    drive: DriveStage,
    drive_was_in: bool,
    drive_latency: i32,
    vocal: VoxEngine,
    vocal_latency: i32,
    omni: OmniEngine,
    comp_gr: f64,
    gate_gr: f64,
    level_env: f64,
    gate_open: bool,
    noise_l: u32,
    noise_r: u32,
    meters: Meters,
}

impl Default for RidgeStrip {
    fn default() -> Self {
        Self::new()
    }
}

impl RidgeStrip {
    pub fn new() -> Self {
        Self {
            sr: 44100.0,
            audio: EqDesign::default(),
            side: EqDesign::default(),
            drive: DriveStage::new(),
            drive_was_in: false,
            drive_latency: 0,
            vocal: VoxEngine::new(),
            vocal_latency: 0,
            omni: OmniEngine::new(),
            comp_gr: 0.0,
            gate_gr: 0.0,
            level_env: 0.0,
            gate_open: false,
            noise_l: 0x9e3779b9,
            noise_r: 0x85ebca6b,
            meters: Meters::new(),
        }
    }

    pub fn prepare(&mut self, rate: f64) {
        self.sr = rate;
        self.drive.prepare(rate);
        self.vocal.prepare(rate);
        self.omni.prepare(rate);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.drive.reset();
        self.vocal.reset();
        self.omni.reset();
        self.vocal_latency = 0;
        self.audio.reset();
        self.side.reset();
        self.comp_gr = 0.0;
        self.gate_gr = 0.0;
        self.level_env = 0.0;
        self.gate_open = false;
    }

    pub fn latency_samples(&self) -> i32 {
        self.vocal_latency + self.drive_latency
    }

    pub fn control_output(&self, k: usize) -> f32 {
        self.meters.read(k)
    }

    fn add_analog_noise(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        const SIGMA: f32 = 2.91e-6;
        fn gauss(st: &mut u32) -> f32 {
            let mut sum = 0.0f32;
            for _ in 0..4 {
                *st ^= *st << 13;
                *st ^= *st >> 17;
                *st ^= *st << 5;
                sum += (*st >> 8) as f32 * (1.0 / 16777216.0);
            }
            (sum - 2.0) * 1.7320508
        }
        for i in 0..n {
            l[i] += SIGMA * gauss(&mut self.noise_l);
            r[i] += SIGMA * gauss(&mut self.noise_r);
        }
    }

    fn drive_after_voicing(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
        let drive_in = on(p[DRIVE_ON]);
        self.drive_latency = if drive_in { DriveStage::latency() } else { 0 };
        if drive_in && !self.drive_was_in {
            self.drive.reset();
        }
        self.drive_was_in = drive_in;
        if drive_in {
            self.drive.process(
                l,
                r,
                n,
                drive_model_index(p[DRIVE_MODEL]),
                p[DRIVE_AMOUNT],
                db_to_gain(drive_input_db(p[DRIVE_INPUT])) as f32,
                db_to_gain(drive_trim_db(p[DRIVE_TRIM])) as f32,
                p[DRIVE_MIX].clamp(0.0, 1.0),
            );
        }
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
        if p[OMNI_LAW] > 0.5 {
            self.vocal_latency = 0;
            self.drive_latency = 0;
            self.omni.process(l, r, n, p);
            return;
        }
        if on(p[VOCAL]) {
            let settings = vocal_settings(p);
            self.vocal.set(&settings);
            self.vocal_latency = self.vocal.latency_samples();
            self.vocal.process(l, r, n);
            self.drive_after_voicing(l, r, n, p);
            return;
        }
        self.vocal_latency = 0;
        self.audio.design(p, self.sr);
        self.side.design(p, self.sr);
        let in_peak = Meters::peak(l, r, n);
        let in_gain = db_to_gain(trim_db(p[INPUT])) as f32;
        let out_gain = (db_to_gain(trim_db(p[OUTPUT])) * if on(p[PHASE]) { -1.0 } else { 1.0 }) as f32;
        let eq = on(p[EQ_ON]);
        let dyn_ = on(p[DYN_ON]);
        let eq_first = !on(p[ORDER]);
        let fts = on(p[FILTERS_TO_SIDECHAIN]);
        let drive_in = on(p[DRIVE_ON]);
        if drive_in && !self.drive_was_in {
            self.drive.reset();
        }
        self.drive_was_in = drive_in;
        self.drive_latency = if drive_in { DriveStage::latency() } else { 0 };
        let drive_out_gain = if drive_in { 1.0 } else { out_gain };

        let thr = comp_threshold_db(p[COMP_THRESHOLD]);
        let rat = ratio(p[COMP_RATIO]);
        let gr_cap = comp_gr_cap_db(p[86]);
        let comp_attack = coef(
            if p[87] > 1e-6 { comp_attack_fine_seconds(p[87]) } else if on(p[COMP_FAST_ATTACK]) { 0.001 } else { 0.010 },
            self.sr,
        );
        let comp_rel = coef(release_seconds(p[COMP_RELEASE]), self.sr);
        let cmix = p[COMP_MIX].clamp(0.0, 1.0);
        let comp_on = p[COMP_RATIO] > 0.0005;
        let range = gate_range_db(p[GATE_RANGE]);
        let gthr = gate_threshold_db(p[GATE_THRESHOLD]);
        let gate_on = range > 0.05;
        let expand = on(p[EXPANDER]);
        let gate_attack = coef(if on(p[GATE_FAST_ATTACK]) { 0.0001 } else { 0.0015 }, self.sr);
        let gate_rel = coef(release_seconds(p[GATE_RELEASE]), self.sr);
        let level_release = coef(0.030, self.sr);
        let mut max_comp = 0.0f32;
        let mut max_gate = 0.0f32;

        for i in 0..n {
            let mut a = l[i] * in_gain;
            let mut b = r[i] * in_gain;
            if !fts {
                let (x, y) = self.audio.filters_mut(a, b);
                a = x;
                b = y;
            }
            if eq && eq_first {
                let (x, y) = self.audio.bands(a, b);
                a = x;
                b = y;
            }
            if dyn_ && (comp_on || gate_on) {
                let (mut sa, mut sb) = (a, b);
                if fts {
                    let (x, y) = self.side.filters_mut(sa, sb);
                    sa = x;
                    sb = y;
                }
                let rect = (sa.abs() as f64).max(sb.abs() as f64);
                self.level_env = if rect > self.level_env { rect } else { level_release * self.level_env + (1.0 - level_release) * rect };
                let peak = self.level_env;
                if gate_on {
                    let lvl = gain_to_db(peak);
                    let target;
                    if expand {
                        target = if lvl < gthr { range.min(gthr - lvl) } else { 0.0 };
                    } else {
                        if lvl >= gthr {
                            self.gate_open = true;
                        } else if lvl < gthr - 4.0 {
                            self.gate_open = false;
                        }
                        target = if self.gate_open { 0.0 } else { range };
                    }
                    self.gate_gr = if target < self.gate_gr {
                        gate_attack * self.gate_gr + (1.0 - gate_attack) * target
                    } else {
                        gate_rel * self.gate_gr + (1.0 - gate_rel) * target
                    };
                } else {
                    self.gate_gr = 0.0;
                }
                if comp_on {
                    let x = gain_to_db(peak) - self.gate_gr;
                    let want = (x - gain_computer(x, thr, rat)).min(gr_cap);
                    self.comp_gr = if want > self.comp_gr {
                        comp_attack * self.comp_gr + (1.0 - comp_attack) * want
                    } else {
                        comp_rel * self.comp_gr + (1.0 - comp_rel) * want
                    };
                } else {
                    self.comp_gr = 0.0;
                }
                let g = db_to_gain(-self.gate_gr) as f32;
                let c = db_to_gain(-self.comp_gr) as f32;
                let wet = g * (cmix * c + (1.0 - cmix));
                a *= wet;
                b *= wet;
                max_comp = max_comp.max(self.comp_gr as f32);
                max_gate = max_gate.max(self.gate_gr as f32);
            }
            if eq && !eq_first {
                let (x, y) = self.audio.bands(a, b);
                a = x;
                b = y;
            }
            l[i] = a * drive_out_gain;
            r[i] = b * drive_out_gain;
        }
        if drive_in {
            self.drive.process(
                l,
                r,
                n,
                drive_model_index(p[DRIVE_MODEL]),
                p[DRIVE_AMOUNT],
                db_to_gain(drive_input_db(p[DRIVE_INPUT])) as f32,
                db_to_gain(drive_trim_db(p[DRIVE_TRIM])) as f32,
                p[DRIVE_MIX].clamp(0.0, 1.0),
            );
            for i in 0..n {
                l[i] *= out_gain;
                r[i] *= out_gain;
            }
        }
        if on(p[ANALOG]) {
            self.add_analog_noise(l, r, n);
        }
        self.meters.set(max_comp, max_gate, in_peak, Meters::peak(l, r, n));
    }
}

impl Effect for RidgeStrip {
    fn prepare(&mut self, sample_rate: f64) {
        RidgeStrip::prepare(self, sample_rate);
    }
    fn reset(&mut self) {
        RidgeStrip::reset(self);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let n = n.min(left.len()).min(right.len());
        RidgeStrip::process(self, left, right, n, params);
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_ridge() -> RidgeStrip {
    RidgeStrip::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(drive: bool) -> EffectParams {
        let mut p = [0.0f32; 192];
        p[INPUT] = 0.6;
        p[HPF] = 0.5;
        p[LPF] = 0.5;
        p[LF_GAIN] = 0.6;
        p[LF_FREQ] = 0.5;
        p[LMF_GAIN] = 0.4;
        p[LMF_FREQ] = 0.5;
        p[LMF_Q] = 0.5;
        p[HMF_GAIN] = 0.3;
        p[HMF_FREQ] = 0.5;
        p[HMF_Q] = 0.5;
        p[HF_GAIN] = 0.6;
        p[HF_FREQ] = 0.5;
        p[HF_BELL] = 1.0;
        p[CURVE] = 1.0;
        p[EQ_ON] = 1.0;
        p[COMP_RATIO] = 0.5;
        p[COMP_THRESHOLD] = 0.4;
        p[COMP_RELEASE] = 0.5;
        p[COMP_FAST_ATTACK] = 1.0;
        p[GATE_RANGE] = 0.3;
        p[GATE_THRESHOLD] = 0.4;
        p[GATE_RELEASE] = 0.5;
        p[DYN_ON] = 1.0;
        p[OUTPUT] = 0.5;
        p[COMP_MIX] = 0.7;
        p[DRIVE_ON] = if drive { 1.0 } else { 0.0 };
        p[DRIVE_MODEL] = 0.2;
        p[DRIVE_AMOUNT] = 0.5;
        p[DRIVE_INPUT] = 0.5;
        p[DRIVE_TRIM] = 0.5;
        p[DRIVE_MIX] = 1.0;
        p
    }

    fn run(drive: bool) -> (Vec<f32>, Vec<f32>) {
        let mut fx = RidgeStrip::new();
        let p = params(drive);
        fx.prepare(48000.0);
        let n = 2048;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        for i in 0..n {
            l[i] = (0.5 * (i as f64 * 0.05).sin()) as f32;
            r[i] = (0.4 * (i as f64 * 0.07).cos()) as f32;
        }
        for s in (0..n).step_by(512) {
            fx.process(&mut l[s..s + 512], &mut r[s..s + 512], 512, &p);
        }
        (l, r)
    }

    fn check(out: &(Vec<f32>, Vec<f32>), golden: &[(usize, f32, f32)]) {
        for &(i, gl, gr) in golden {
            assert!((out.0[i] - gl).abs() <= 2e-5, "frame {i} L: {} vs {gl}", out.0[i]);
            assert!((out.1[i] - gr).abs() <= 2e-5, "frame {i} R: {} vs {gr}", out.1[i]);
        }
    }

    // Reference: the C++ Ridge Strip (MixSuite.cpp), own engine, same parameters and input.
    #[test]
    fn engine_goldens() {
        check(&run(false), &[
            (100, -0.318068802, 0.162614912),
            (500, -0.0395772234, -0.165397242),
            (1000, -0.0746969804, 0.127251804),
            (1500, -0.107246727, -0.0653329939),
            (2047, 0.248770222, 0.0345185846),
        ]);
        check(&run(true), &[
            (100, 0.184074968, -0.247299165),
            (500, -0.0524278097, 0.165114149),
            (1000, -0.0263186768, -0.180015728),
            (1500, 0.00811930839, 0.160372898),
            (2047, -0.217864916, 0.0865213051),
        ]);
    }

    #[test]
    fn parameter_laws() {
        assert_eq!(hpf_hz(0.0), 0.0);
        assert_eq!(lpf_hz(0.0), 0.0);
        assert!((band_gain_db(0.5, false)).abs() < 1e-12);
        assert!((band_gain_db(1.0, true) - 18.0).abs() < 1e-12);
        assert_eq!(trim_db(0.5), 0.0);
        assert!((ratio(0.0) - 1.0).abs() < 1e-12);
        assert_eq!(ratio(1.0), 1e9);
        assert!((comp_threshold_db(0.0) + 40.0).abs() < 1e-12);
        assert!((gate_threshold_db(1.0)).abs() < 1e-12);
        assert!(comp_gr_cap_db(0.0) > 1e8);
        assert!((comp_gr_cap_db(1.0) - 60.0).abs() < 1e-12);
    }
}

// ---- round 190le: the 32C voicing's EQ (Harrison 32Classic) -------------------------------------
pub const H32: usize = 93;

// the Vocal strip voicing's parameters (MixSuite.h ridge::Param)
pub const VOCAL: usize = 34;
pub const V_INPUT: usize = 35;
pub const V_OUTPUT: usize = 36;
pub const V_ORDER: usize = 37;
pub const V_DS_ON: usize = 38;
pub const V_DS_FREQ: usize = 39;
pub const V_DS_THRESHOLD: usize = 40;
pub const V_DS_SPLIT: usize = 41;
pub const V_DS_LOOKAHEAD: usize = 42;
pub const V_DS_LISTEN: usize = 43;
pub const V_DP_ON: usize = 44;
pub const V_DP_FREQ: usize = 45;
pub const V_DP_THRESHOLD: usize = 46;
pub const V_DP_SPLIT: usize = 47;
pub const V_DP_LOOKAHEAD: usize = 48;
pub const V_DP_LISTEN: usize = 49;
pub const V_EQ_ON: usize = 50;
pub const V_HPF_ON: usize = 51;
pub const V_HPF_FREQ: usize = 52;
pub const V_NOTCH_ON: usize = 53;
pub const V_NOTCH_FREQ: usize = 54;
pub const V_NOTCH_GAIN: usize = 55;
pub const V_HIGH_ON: usize = 56;
pub const V_HIGH_FREQ: usize = 57;
pub const V_HIGH_GAIN: usize = 58;
pub const V_COMP_ON: usize = 59;
pub const V_EXP_THRESHOLD: usize = 60;
pub const V_COMP_THRESHOLD: usize = 61;
pub const V_RATIO: usize = 62;
pub const V_ATTACK: usize = 63;
pub const V_RELEASE: usize = 64;
pub const V_MAKEUP: usize = 65;
pub const V_KNEE: usize = 66;
pub const V_DRIVE: usize = 67;

/// The Vocal strip voicing's settings in the engine's units.
pub fn vocal_settings(p: &EffectParams) -> vox_strip::Settings {
    let mut s = vox_strip::Settings::default();
    s.input_db = vox_strip::gain_db(p[V_INPUT]);
    s.output_db = vox_strip::gain_db(p[V_OUTPUT]);
    s.order = vox_strip::order_of(p[V_ORDER]);
    s.ds_on = on(p[V_DS_ON]);
    s.ds_split = on(p[V_DS_SPLIT]);
    s.ds_lookahead = on(p[V_DS_LOOKAHEAD]);
    s.ds_listen = on(p[V_DS_LISTEN]);
    s.ds_hz = vox_strip::ds_freq_hz(p[V_DS_FREQ]);
    s.ds_threshold_db = vox_strip::threshold_db(p[V_DS_THRESHOLD]);
    s.dp_on = on(p[V_DP_ON]);
    s.dp_split = on(p[V_DP_SPLIT]);
    s.dp_lookahead = on(p[V_DP_LOOKAHEAD]);
    s.dp_listen = on(p[V_DP_LISTEN]);
    s.dp_hz = vox_strip::dp_freq_hz(p[V_DP_FREQ]);
    s.dp_threshold_db = vox_strip::threshold_db(p[V_DP_THRESHOLD]);
    s.eq_on = on(p[V_EQ_ON]);
    s.hpf_on = on(p[V_HPF_ON]);
    s.notch_on = on(p[V_NOTCH_ON]);
    s.high_on = on(p[V_HIGH_ON]);
    s.hpf_hz = vox_strip::hpf_hz(p[V_HPF_FREQ]);
    s.notch_hz = vox_strip::notch_hz(p[V_NOTCH_FREQ]);
    s.notch_db = vox_strip::notch_gain_db(p[V_NOTCH_GAIN]);
    s.high_hz = vox_strip::high_hz(p[V_HIGH_FREQ]);
    s.high_db = vox_strip::high_gain_db(p[V_HIGH_GAIN]);
    s.comp_on = on(p[V_COMP_ON]);
    s.soft_knee = on(p[V_KNEE]);
    s.drive = on(p[V_DRIVE]);
    s.exp_threshold_db = vox_strip::exp_threshold_db(p[V_EXP_THRESHOLD]);
    s.comp_threshold_db = vox_strip::threshold_db(p[V_COMP_THRESHOLD]);
    s.ratio = vox_strip::ratio(p[V_RATIO]);
    s.attack_ms = vox_strip::attack_ms(p[V_ATTACK]);
    s.release_ms = vox_strip::release_ms(p[V_RELEASE]);
    s.makeup_db = vox_strip::makeup_db(p[V_MAKEUP]);
    s
}

fn log_knots(v: f32, hz: &[f64]) -> f64 {
    let x = v.clamp(0.0, 1.0) as f64 * (hz.len() - 1) as f64;
    let i = (x as usize).min(hz.len() - 2);
    hz[i] * (hz[i + 1] / hz[i]).powf(x - i as f64)
}
fn log_knots_value(f: f64, hz: &[f64]) -> f32 {
    if !(f > hz[0]) {
        return 0.0;
    }
    if f >= hz[hz.len() - 1] {
        return 1.0;
    }
    let mut i = 0usize;
    while i + 2 < hz.len() && f > hz[i + 1] {
        i += 1;
    }
    (((i as f64 + (f / hz[i]).ln() / (hz[i + 1] / hz[i]).ln()) / (hz.len() - 1) as f64) as f32)
}

const H32_HPF: [f64; 9] = [25.0, 33.0, 85.0, 215.0, 456.0, 841.0, 1400.0, 2160.0, 3150.0];
const H32_LPF: [f64; 9] = [160.0, 212.0, 538.0, 1360.0, 2900.0, 5340.0, 8880.0, 13710.0, 20000.0];
const H32_LMF: [f64; 9] = [103.586, 210.0, 311.709, 414.0, 608.74, 950.0, 1778.5, 2980.0, 4366.39];
const H32_HMF: [f64; 9] = [270.697, 427.0, 711.314, 996.0, 1421.74, 2050.0, 3544.21, 5780.0, 8000.0];
const H32_LO_BELL: [f64; 5] = [18.9487, 58.8066, 111.355, 369.313, 798.73];
const H32_HI_BELL: [f64; 5] = [689.048, 1389.53, 3618.97, 9021.65, 14497.6];
const H32_TAPER_X: [f64; 6] = [0.0, 0.3, 0.5, 0.7, 0.75, 1.0];
const H32_TAPER_DB: [f64; 6] = [0.0, 2.490617, 4.5, 6.936618, 7.8, 13.737392];

fn taper_db(x_in: f64) -> f64 {
    const N: usize = 6;
    let x = x_in.clamp(0.0, 1.0);
    let mut d = [0.0f64; N - 1];
    let mut m = [0.0f64; N];
    for k in 0..N - 1 {
        d[k] = (H32_TAPER_DB[k + 1] - H32_TAPER_DB[k]) / (H32_TAPER_X[k + 1] - H32_TAPER_X[k]);
    }
    m[0] = d[0];
    m[N - 1] = d[N - 2];
    for k in 1..N - 1 {
        let h0 = H32_TAPER_X[k] - H32_TAPER_X[k - 1];
        let h1 = H32_TAPER_X[k + 1] - H32_TAPER_X[k];
        let w1 = 2.0 * h1 + h0;
        let w2 = h1 + 2.0 * h0;
        m[k] = if d[k - 1] * d[k] <= 0.0 { 0.0 } else { (w1 + w2) / (w1 / d[k - 1] + w2 / d[k]) };
    }
    let mut k = 0usize;
    while k < N - 2 && x > H32_TAPER_X[k + 1] {
        k += 1;
    }
    let h = H32_TAPER_X[k + 1] - H32_TAPER_X[k];
    let t = (x - H32_TAPER_X[k]) / h;
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * H32_TAPER_DB[k]
        + (t3 - 2.0 * t2 + t) * h * m[k]
        + (-2.0 * t3 + 3.0 * t2) * H32_TAPER_DB[k + 1]
        + (t3 - t2) * h * m[k + 1]
}

pub fn h32_hpf_hz(v: f32) -> f64 {
    if v <= 0.0 { 0.0 } else { log_knots(v, &H32_HPF) }
}
pub fn h32_lpf_hz(v: f32) -> f64 {
    if v <= 0.0 { 0.0 } else { log_knots(1.0 - v, &H32_LPF) }
}
pub fn h32_lmf_hz(v: f32) -> f64 {
    log_knots(v, &H32_LMF)
}
pub fn h32_hmf_hz(v: f32) -> f64 {
    log_knots(v, &H32_HMF)
}
pub fn h32_lf_hz(v: f32, bell: bool) -> f64 {
    let x = v.clamp(0.0, 1.0) as f64;
    if bell { log_knots(v, &H32_LO_BELL) } else if x <= 0.5 { 25.0 + 240.0 * x } else { 145.0 + 2710.0 * (x - 0.5) }
}
pub fn h32_hf_hz(v: f32, bell: bool) -> f64 {
    let x = v.clamp(0.0, 1.0) as f64;
    if bell { log_knots(v, &H32_HI_BELL) } else if x <= 0.5 { 400.0 + 4500.0 * x } else { 2650.0 + 14700.0 * (x - 0.5) }
}
pub fn h32_shelf_db(v: f32) -> f64 {
    27.0 * (v.clamp(0.0, 1.0) as f64 - 0.5)
}
pub fn h32_bell_db(v: f32) -> f64 {
    let x = 2.0 * (v.clamp(0.0, 1.0) as f64 - 0.5);
    taper_db(x.abs()).copysign(x)
}
pub fn h32_q(gain_db: f64) -> f64 {
    let g = gain_db.abs().min(13.74);
    0.5248794 - 0.00356832 * g + 0.00145216 * g * g
}
pub fn h32_voicing(p: &EffectParams) -> bool {
    on(p[H32])
}

impl EqDesign {
    fn design32(&mut self, p: &EffectParams, sr: f64) {
        self.hp_on = p[HPF] > 0.0;
        self.lp_on = p[LPF] > 0.0;
        self.hp1.bypass();
        if self.hp_on {
            Self::matched_pass(&mut self.hp2, sr, h32_hpf_hz(p[HPF]), true);
        }
        if self.lp_on {
            Self::matched_pass(&mut self.lp, sr, h32_lpf_hz(p[LPF]), false);
        }
        let lo_bell = on(p[LF_BELL]);
        let hi_bell = on(p[HF_BELL]);
        if lo_bell {
            Self::bell32(&mut self.lf, sr, h32_lf_hz(p[LF_FREQ], true), h32_bell_db(p[LF_GAIN]));
        } else {
            Self::low_shelf32(&mut self.lf, sr, h32_lf_hz(p[LF_FREQ], false), h32_shelf_db(p[LF_GAIN]));
        }
        if hi_bell {
            Self::bell32(&mut self.hf, sr, h32_hf_hz(p[HF_FREQ], true), h32_bell_db(p[HF_GAIN]));
        } else {
            Self::high_shelf32(&mut self.hf, sr, h32_hf_hz(p[HF_FREQ], false), h32_shelf_db(p[HF_GAIN]));
        }
        Self::bell32(&mut self.lmf, sr, h32_lmf_hz(p[LMF_FREQ]), h32_bell_db(p[LMF_GAIN]));
        Self::bell32(&mut self.hmf, sr, h32_hmf_hz(p[HMF_FREQ]), h32_bell_db(p[HMF_GAIN]));
    }

    fn matched_poles(w0: f64, zeta: f64) -> (f64, f64) {
        let a1 = if zeta <= 1.0 {
            -2.0 * (-zeta * w0).exp() * ((1.0 - zeta * zeta).sqrt() * w0).cos()
        } else {
            -2.0 * (-zeta * w0).exp() * ((zeta * zeta - 1.0).sqrt() * w0).cosh()
        };
        (a1, (-2.0 * zeta * w0).exp())
    }

    fn matched_pass(b: &mut Biquad, sr: f64, hz: f64, high: bool) {
        const Q: f64 = 0.70710678118654752;
        let w0 = 2.0 * PI * hz.clamp(1.0, sr * 0.49) / sr;
        let (a1, a2) = Self::matched_poles(w0, 0.5 / Q);
        let a0sq = (1.0 + a1 + a2) * (1.0 + a1 + a2);
        let a1sq = (1.0 - a1 + a2) * (1.0 - a1 + a2);
        let a2v = -4.0 * a2;
        let p1 = (w0 / 2.0).sin() * (w0 / 2.0).sin();
        let p0 = 1.0 - p1;
        let p2 = 4.0 * p0 * p1;
        if high {
            let b0 = Q * ((a0sq * p0 + a1sq * p1 + a2v * p2).max(0.0)).sqrt() / (4.0 * p1);
            b.set(b0, -2.0 * b0, b0, 1.0, a1, a2);
            return;
        }
        let r1 = (a0sq * p0 + a1sq * p1 + a2v * p2) * Q * Q;
        let bb0 = a0sq;
        let bb1 = (r1 - bb0 * p0) / p1;
        let b0 = 0.5 * (bb0.sqrt() + bb1.max(0.0).sqrt());
        b.set(b0, bb0.sqrt() - b0, 0.0, 1.0, a1, a2);
    }

    fn bell32(b: &mut Biquad, sr: f64, hz: f64, db: f64) {
        if db.abs() < 1e-4 {
            b.set(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        } else {
            crate::vox_strip::matched_peak(b, sr, hz, h32_q(db), db);
        }
    }

    fn low_shelf32(b: &mut Biquad, sr: f64, centre_hz: f64, db: f64) {
        let g = db_to_gain(db).sqrt();
        let wc = 2.0 * PI * centre_hz.min(sr * 0.45);
        let wz = wc * g;
        let wp = wc / g;
        let k = wc / (wc / (2.0 * sr)).tan();
        b.set(k + wz, wz - k, 0.0, k + wp, wp - k, 0.0);
    }

    fn high_shelf32(b: &mut Biquad, sr: f64, centre_hz: f64, db: f64) {
        if db.abs() < 1e-4 {
            b.set(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
            return;
        }
        let g = db_to_gain(db);
        let sg = g.sqrt();
        let wc = 2.0 * PI * centre_hz.min(sr * 0.45);
        let wz = wc / sg;
        let wp = wc * sg;
        let wn = PI * sr;
        let hn = g * g * (wn * wn + wz * wz) / (wn * wn + wp * wp);
        let hm = g;
        let phi = (wc / (2.0 * sr)).sin() * (wc / (2.0 * sr)).sin();
        let pp = (1.0 - phi) - hm;
        let qq = hn * phi;
        let bb = (2.0 * pp - 2.0 * qq + 4.0 * hm * phi) / (pp + qq);
        if !bb.is_finite() || bb * bb <= 4.0 {
            Self::low_shelf32(b, sr, centre_hz, 0.0);
            return;
        }
        let big = 0.5 * (-bb - (bb * bb - 4.0).sqrt().copysign(bb));
        let a1 = 1.0 / big;
        let s = 1.0 + a1;
        let d = hn.sqrt() * (1.0 - a1);
        b.set(0.5 * (s + d), 0.5 * (s - d), 0.0, 1.0, a1, 0.0);
    }
}

#[cfg(test)]
mod h32_tests {
    use super::*;

    // Reference: the C++ Ridge Strip with the 32C voicing on (MixSuite.cpp design32), same parameters.
    #[test]
    fn h32_engine_goldens() {
        let mut fx = RidgeStrip::new();
        let mut p = [0.0f32; 192];
        p[INPUT] = 0.6;
        p[HPF] = 0.3;
        p[LPF] = 0.5;
        p[LF_GAIN] = 0.7;
        p[LF_FREQ] = 0.5;
        p[LMF_GAIN] = 0.6;
        p[LMF_FREQ] = 0.4;
        p[HMF_GAIN] = 0.4;
        p[HMF_FREQ] = 0.6;
        p[HF_GAIN] = 0.4;
        p[HF_FREQ] = 0.5;
        p[EQ_ON] = 1.0;
        p[OUTPUT] = 0.5;
        p[COMP_MIX] = 1.0;
        p[H32] = 1.0;
        fx.prepare(48000.0);
        let n = 2048;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        for i in 0..n {
            l[i] = (0.5 * (i as f64 * 0.05).sin()) as f32;
            r[i] = (0.4 * (i as f64 * 0.07).cos()) as f32;
        }
        for s in (0..n).step_by(512) {
            fx.process(&mut l[s..s + 512], &mut r[s..s + 512], 512, &p);
        }
        for &(i, gl, gr) in &[
            (100usize, -1.03346062f32, 0.670817196f32),
            (500, -0.0966224894, -0.727274001),
            (1000, -0.225940555, 0.584701836),
            (1500, -0.351939797, -0.329633594),
            (2047, 0.953226209, 0.0994258523),
        ] {
            assert!((l[i] - gl).abs() <= 2e-5, "frame {i} L: {} vs {gl}", l[i]);
            assert!((r[i] - gr).abs() <= 2e-5, "frame {i} R: {} vs {gr}", r[i]);
        }
    }

    #[test]
    fn h32_laws() {
        assert_eq!(h32_hpf_hz(0.0), 0.0);
        assert!((h32_hpf_hz(1.0) - 3150.0).abs() < 1e-9);
        assert_eq!(h32_lpf_hz(0.0), 0.0);
        assert!((h32_lpf_hz(1.0) - 160.0).abs() < 1e-9);
        assert!((h32_shelf_db(0.5)).abs() < 1e-12);
        assert!((h32_bell_db(0.5)).abs() < 1e-12);
        assert!((h32_q(0.0) - 0.5248794).abs() < 1e-9);
    }
}

#[cfg(test)]
mod vocal_tests {
    use super::*;

    // Reference: the C++ Ridge Strip with the Vocal strip voicing on (VoxStrip engine), same parameters.
    #[test]
    fn vocal_engine_goldens() {
        let mut fx = RidgeStrip::new();
        let mut p = [0.0f32; 192];
        p[VOCAL] = 1.0;
        p[V_INPUT] = 0.6;
        p[V_OUTPUT] = 0.4;
        p[V_ORDER] = 0.3;
        p[V_DS_ON] = 1.0;
        p[V_DS_FREQ] = 0.5;
        p[V_DS_THRESHOLD] = 0.5;
        p[V_DS_SPLIT] = 1.0;
        p[V_DP_ON] = 1.0;
        p[V_DP_FREQ] = 0.5;
        p[V_DP_THRESHOLD] = 0.5;
        p[V_DP_SPLIT] = 1.0;
        p[V_EQ_ON] = 1.0;
        p[V_HPF_ON] = 1.0;
        p[V_HPF_FREQ] = 0.3;
        p[V_NOTCH_ON] = 1.0;
        p[V_NOTCH_FREQ] = 0.4;
        p[V_NOTCH_GAIN] = 0.5;
        p[V_HIGH_ON] = 1.0;
        p[V_HIGH_FREQ] = 0.4;
        p[V_HIGH_GAIN] = 0.6;
        p[V_COMP_ON] = 1.0;
        p[V_EXP_THRESHOLD] = 0.3;
        p[V_COMP_THRESHOLD] = 0.5;
        p[V_RATIO] = 0.5;
        p[V_ATTACK] = 0.2;
        p[V_RELEASE] = 0.3;
        p[V_MAKEUP] = 0.3;
        p[V_KNEE] = 1.0;
        fx.prepare(48000.0);
        let n = 2048;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        for i in 0..n {
            l[i] = (0.5 * (i as f64 * 0.05).sin()) as f32;
            r[i] = (0.4 * (i as f64 * 0.07).cos()) as f32;
        }
        for s in (0..n).step_by(512) {
            fx.process(&mut l[s..s + 512], &mut r[s..s + 512], 512, &p);
        }
        for &(i, gl, gr) in &[
            (100usize, -0.137315467f32, 0.0980157703f32),
            (500, 0.0233103391, -0.0997025967),
            (1000, 0.0107248304, 0.0499754176),
            (1500, -0.00463698991, -0.0111691859),
            (2047, 0.072910212, 0.0303106308),
        ] {
            assert!((l[i] - gl).abs() <= 2e-5, "frame {i} L: {} vs {gl}", l[i]);
            assert!((r[i] - gr).abs() <= 2e-5, "frame {i} R: {} vs {gr}", r[i]);
        }
    }
}

// ---- the hidden omni law's front-end laws (MixSuite.h omni) -------------------------------------
pub const OMNI_LAW: usize = 100;
pub const OMNI_ORDER: usize = 101;
pub const OMNI_PRE: i32 = 1;
pub const OMNI_GATE: i32 = 2;
pub const OMNI_DS2: i32 = 3;
pub const OMNI_EQ: i32 = 4;
pub const OMNI_COMP: i32 = 5;

pub fn omni_db(v: f32) -> f64 {
    lin(v, -72.0, 24.0)
}
pub fn omni_db_value(db: f64) -> f32 {
    ((db + 72.0) / 96.0).clamp(0.0, 1.0) as f32
}
pub fn omni_hz(v: f32) -> f64 {
    log_map(v, 20.0, 20000.0)
}
pub fn omni_hz_value(hz: f64) -> f32 {
    ((hz.max(20.0) / 20.0).ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
}
pub fn omni_q(v: f32) -> f64 {
    log_map(v, 0.1, 10.0)
}
pub fn omni_q_value(q: f64) -> f32 {
    ((q.max(0.1) / 0.1).ln() / 100.0f64.ln()).clamp(0.0, 1.0) as f32
}
pub fn omni_ms(v: f32) -> f64 {
    log_map(v, 0.01, 10000.0)
}
pub fn omni_ms_value(ms: f64) -> f32 {
    ((ms.max(0.01) / 0.01).log10() / 6.0).clamp(0.0, 1.0) as f32
}
pub fn omni_ratio(v: f32) -> f64 {
    1.0 / (1.0 - 0.95 * v.clamp(0.0, 1.0) as f64).max(0.05)
}
pub fn omni_ratio_value(r: f64) -> f32 {
    ((1.0 - 1.0 / r.clamp(1.0, 20.0)) / 0.95).clamp(0.0, 1.0) as f32
}
pub fn omni_index(v: f32) -> i32 {
    (v.clamp(0.0, 1.0) * 8.0).round() as i32
}
pub fn omni_index_value(k: i32) -> f32 {
    k.clamp(0, 8) as f32 / 8.0
}
pub fn omni_order_value(order: &[i32; 5]) -> f32 {
    let mut code = 0i64;
    for &m in order {
        code = code * 10 + m.clamp(0, 9) as i64;
    }
    (code as f64 / 100000.0) as f32
}
pub fn omni_order_of(v: f32) -> [i32; 5] {
    const DEFAULT: [i32; 5] = [OMNI_PRE, OMNI_COMP, OMNI_DS2, OMNI_EQ, OMNI_GATE];
    let mut code = (v as f64 * 100000.0).round() as i64;
    let mut order = [0i32; 5];
    for i in (0..5).rev() {
        order[i] = (code % 10) as i32;
        code /= 10;
    }
    let mut seen = 0;
    for &m in &order {
        if (OMNI_PRE..=OMNI_COMP).contains(&m) {
            seen |= 1 << m;
        }
    }
    if seen != 0x3e {
        return DEFAULT;
    }
    order
}
pub fn omni_law_on(p: &EffectParams) -> bool {
    p[OMNI_LAW] > 0.5
}

#[cfg(test)]
mod omni_law_tests {
    use super::*;

    // Reference: MixSuite.h's ridge::omni laws.
    #[test]
    fn omni_front_laws() {
        assert!((omni_db(0.5) - (-24.0)).abs() < 1e-9);
        assert!((omni_hz(0.5) - 632.455532).abs() < 1e-6);
        assert!((omni_q(0.5) - 1.0).abs() < 1e-9);
        assert!((omni_ms(0.5) - 10.0).abs() < 1e-9);
        assert!((omni_ratio(0.5) - 1.9047619).abs() < 1e-6);
        assert_eq!(omni_index(0.5), 4);
        let order = omni_order_of(0.5);
        assert_eq!(order, [1, 5, 3, 4, 2]);
        assert!((omni_order_value(&order) - 0.153420001).abs() < 1e-7);
        assert!((omni_db_value(0.0) - 0.75).abs() < 1e-6);
        assert!((omni_hz_value(200.0) - 0.333333343).abs() < 1e-6);
        assert!((omni_q_value(1.0) - 0.5).abs() < 1e-6);
        assert!((omni_ms_value(10.0) - 0.5).abs() < 1e-6);
        assert!((omni_ratio_value(4.0) - 0.789473712).abs() < 1e-6);
        assert!(!omni_law_on(&[0.0; 192]));
        let mut p = [0.0f32; 192];
        p[OMNI_LAW] = 1.0;
        assert!(omni_law_on(&p));
    }
}

#[cfg(test)]
mod omni_engine_tests {
    use super::*;
    use crate::mixsuite_omni::{OMNI_IN, OMNI_OUT};

    // Reference: the C++ Ridge Strip with the omni law on (OmniStrip.inc), same parameters.
    #[test]
    fn omni_engine_goldens() {
        let mut fx = RidgeStrip::new();
        let mut p = [0.0f32; 192];
        p[OMNI_LAW] = 1.0;
        p[OMNI_IN] = 0.6;
        p[OMNI_OUT] = 0.5;
        p[110] = 1.0; p[111] = 1.0; p[112] = 0.4; p[113] = 0.5; p[114] = 0.5;
        p[115] = 1.0; p[116] = 0.6; p[117] = 0.5; p[118] = 0.5;
        p[119] = 0.5; p[120] = 1.0; p[121] = 0.3; p[122] = 0.5;
        p[125] = 0.0; p[126] = 0.5; p[127] = 0.3; p[128] = 0.4; p[129] = 0.3; p[130] = 0.4;
        p[140] = 1.0; p[141] = 1.0; p[142] = 0.6; p[143] = 0.3; p[144] = 0.5; p[145] = 0.9;
        p[146] = 1.0; p[147] = 0.6; p[148] = 0.6; p[149] = 0.5; p[150] = 0.9;
        p[151] = 0.5; p[152] = 0.3; p[153] = 0.4;
        p[155] = 1.0;
        for b in 0..4 {
            let base = 156 + 5 * b;
            p[base] = 1.0; p[base + 1] = 0.3; p[base + 2] = 0.3 + 0.1 * b as f32; p[base + 3] = 0.6; p[base + 4] = 0.4;
        }
        p[176] = 1.0; p[177] = 0.3; p[178] = 0.5; p[179] = 0.3; p[180] = 0.4; p[181] = 0.7; p[182] = 1.0; p[183] = 0.5;
        p[184] = 1.0; p[185] = 0.4; p[186] = 1.0; p[187] = 0.5; p[188] = 0.5;
        p[106] = 1.0; p[107] = 0.6;
        fx.prepare(48000.0);
        let n = 2048;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        for i in 0..n {
            l[i] = (0.5 * (i as f64 * 0.05).sin()) as f32;
            r[i] = (0.4 * (i as f64 * 0.07).cos()) as f32;
        }
        for s in (0..n).step_by(512) {
            fx.process(&mut l[s..s + 512], &mut r[s..s + 512], 512, &p);
        }
        for &(i, gl, gr) in &[
            (100usize, 6.29092881e-07f32, -3.60835401e-07f32),
            (500, 9.59147656e-07, -1.293824e-07),
            (1000, 9.9629824e-07, -6.9111826e-07),
            (1500, 1.00015734e-06, 1.38266898e-06),
            (2047, -5.57510987e-07, 1.8735667e-06),
        ] {
            assert!((l[i] - gl).abs() <= 2e-5, "frame {i} L: {} vs {gl}", l[i]);
            assert!((r[i] - gr).abs() <= 2e-5, "frame {i} R: {} vs {gr}", r[i]);
        }
    }
}
