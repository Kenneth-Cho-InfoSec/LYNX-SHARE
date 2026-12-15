//! Port of the Fret Channel of `src/core/StripSuite.inc` (included by `MixSuite.cpp`): LYNX's own
//! guitar / bass channel strip. Phase correction (20 ms centre delay, polarity, first/second-order
//! all-pass), a 3-band EQ and compressor on Ridge's engine, the measured amp models of the DRIVE
//! section, the guitar and bass voicings, output mix / gain and listen switches.
//! The reference (SSL Guitarstrip) was measured black-box; every law below is LYNX's own fit.

use std::any::Any;

use crate::biquad::Biquad;
use crate::effects::{Effect, EffectParams};
use crate::mixsuite::{db_to_gain, gain_to_db, lin, log_map, on, Meters, PI};
use crate::mixsuite_kiln::{drive_amount_value, DriveStage};
use crate::mixsuite_ridge::{
    RidgeStrip, COMP_FAST_ATTACK, COMP_MIX, COMP_RATIO, COMP_RELEASE, COMP_THRESHOLD, CURVE, DYN_ON, EQ_ON, HF_BELL,
    HF_FREQ, HF_GAIN, HMF_FREQ, HMF_GAIN, HMF_Q, HPF, INPUT, LF_BELL, LF_FREQ, LF_GAIN, LMF_FREQ, LMF_GAIN, LMF_Q, LPF,
    ORDER, OUTPUT, PHASE,
};

// ---- Fret parameters (MixSuite.h fret::Param) ---------------------------------------------------
pub const F_INPUT: usize = 0;
pub const F_OUTPUT: usize = 1;
pub const F_OUTPUT_MIX: usize = 2;
pub const F_PHASE_CORRECTION: usize = 3;
pub const F_ALIGN_MODE: usize = 4;
pub const F_DELAY_IN: usize = 5;
pub const F_DELAY: usize = 6;
pub const F_PHASE_INVERT: usize = 7;
pub const F_ALL_PASS_IN: usize = 8;
pub const F_ALL_PASS_FREQ: usize = 9;
pub const F_ALL_PASS_Q: usize = 10;
pub const F_ALL_PASS_ORDER: usize = 11;
pub const F_HPF: usize = 12;
pub const F_EQ_IN: usize = 13;
pub const F_EQ_PRE_POST: usize = 14;
pub const F_LPF: usize = 15;
pub const F_LOW_GAIN: usize = 16;
pub const F_MID_FREQ: usize = 17;
pub const F_MID_GAIN: usize = 18;
pub const F_HIGH_GAIN: usize = 19;
pub const F_COMP_IN: usize = 20;
pub const F_COMP_THRESHOLD: usize = 21;
pub const F_COMP_MIX: usize = 22;
pub const F_COMP_AUTO_GAIN: usize = 23;
pub const F_COMP_MODE: usize = 24;
pub const F_DRIVE_IN: usize = 25;
pub const F_DRIVE_MODEL: usize = 26;
pub const F_PRE_AMP: usize = 27;
pub const F_GUITAR_DRIVE: usize = 28;
pub const F_GUITAR_BOOST: usize = 29;
pub const F_GUITAR_PUNCH: usize = 30;
pub const F_GUITAR_EDGE: usize = 31;
pub const F_BASS_DRIVE: usize = 32;
pub const F_BASS_PUNCH: usize = 33;
pub const F_BASS_SHAPE: usize = 34;
pub const F_DRIVE_MIX: usize = 35;
pub const F_MONO_LISTEN: usize = 36;
pub const F_SC_LISTEN: usize = 37;
pub const F_AUTO_LISTEN: usize = 38;
pub const F_LISTEN_BAND: usize = 39;
pub const F_PARAMS: usize = 39;

pub fn gain_db(v: f32) -> f64 {
    lin(v, -24.0, 24.0)
}
pub fn delay_ms(v: f32) -> f64 {
    lin(v, -20.0, 20.0)
}
pub fn all_pass_hz(v: f32) -> f64 {
    log_map(v, 20.0, 20000.0)
}
pub fn all_pass_q_of(v: f32) -> f64 {
    log_map(v, 0.1, 6.0)
}
pub fn hpf_hz(v: f32) -> f64 {
    if v <= 0.0 { 0.0 } else { log_map(v, 20.0, 300.0) }
}
pub fn lpf_khz(v: f32) -> f64 {
    if v >= 0.9999 { 0.0 } else { log_map(v, 3.0, 20.0) }
}
pub fn shelf_db(v: f32) -> f64 {
    lin(v, -12.0, 12.0)
}
pub fn mid_khz(v: f32) -> f64 {
    let x = v.clamp(0.0, 1.0) as f64;
    if x < 0.5 { 0.5 * 2.0f64.powf(x / 0.5) } else { 7.0f64.powf((x - 0.5) / 0.5) }
}
pub fn threshold_db(v: f32) -> f64 {
    lin(v, -36.0, 0.0)
}
pub fn pre_amp_db(v: f32) -> f64 {
    lin(v, -6.0, 30.0)
}
pub fn amp_drive(v: f32) -> f64 {
    lin(v, 0.0, 11.0)
}
pub fn voice_pct(v: f32) -> f64 {
    lin(v, -100.0, 100.0)
}
pub fn voice_steps(v: f32) -> f64 {
    lin(v, 0.0, 10.0)
}
pub fn align_of(v: f32) -> i32 {
    (v.clamp(0.0, 1.0) * 2.0 + 0.5).floor().clamp(0.0, 2.0) as i32
}
pub fn mode_of(v: f32) -> i32 {
    (v.clamp(0.0, 1.0) * 4.0 + 0.5).floor().clamp(0.0, 4.0) as i32
}
pub fn mode_value(mode: i32) -> f32 {
    mode.clamp(0, 4) as f32 / 4.0
}
pub fn mode_name(mode: i32) -> &'static str {
    const NAMES: [&str; 5] = ["Fastest", "Fast", "Medium", "Slow", "Slowest"];
    NAMES[mode.clamp(0, 4) as usize]
}
pub fn align_name(align: i32) -> &'static str {
    const NAMES: [&str; 3] = ["Side chain", "Left", "Right"];
    NAMES[align.clamp(0, 2) as usize]
}
pub fn mid_value(khz: f64) -> f32 {
    if khz < 1.0 { 0.5 * log_v(khz, 0.5, 1.0) } else { 0.5 + 0.5 * log_v(khz, 1.0, 7.0) }
}
pub fn hpf_value(hz: f64) -> f32 {
    if hz <= 20.5 { 0.0 } else { log_v(hz, 20.0, 300.0).max(1e-4) }
}
pub fn lpf_value(khz: f64) -> f32 {
    if khz >= 19.95 { 1.0 } else { log_v(khz, 3.0, 20.0).min(0.9998) }
}
pub fn base_delay_samples(sample_rate: f64) -> i32 {
    (0.020 * sample_rate).round() as i32
}
fn lin_v(x: f64, lo: f64, hi: f64) -> f32 {
    ((x - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
}
fn log_v(x: f64, lo: f64, hi: f64) -> f32 {
    ((x.max(1e-9) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0) as f32
}
fn mode_ratio(mode: i32) -> f64 {
    2.0 + 0.5 * mode as f64
}
pub fn auto_gain_db(p: &EffectParams) -> f64 {
    if !on(p[F_COMP_IN]) || !on(p[F_COMP_AUTO_GAIN]) {
        return 0.0;
    }
    (-18.0 - threshold_db(p[F_COMP_THRESHOLD])).max(0.0) * (1.0 - 1.0 / mode_ratio(mode_of(p[F_COMP_MODE])))
}

// first-order sections by the bilinear transform
fn first_order_shelf(b: &mut Biquad, sr: f64, hz: f64, db: f64, high: bool) {
    let g = 10.0f64.powf(db / 20.0);
    let sg = g.sqrt();
    let wc = 2.0 * sr * (PI * hz.min(sr * 0.45) / sr).tan();
    let wz = if high { wc / sg } else { wc * sg };
    let wp = if high { wc * sg } else { wc / sg };
    let k = if high { g } else { 1.0 };
    let c = 2.0 * sr;
    let a0 = c + wp;
    b.set(k * (c + wz) / a0, k * (wz - c) / a0, 0.0, 1.0, (wp - c) / a0, 0.0);
}
fn first_order_low_pass(b: &mut Biquad, sr: f64, hz: f64) {
    let k = (PI * hz.min(sr * 0.45) / sr).tan();
    b.set(k / (1.0 + k), k / (1.0 + k), 0.0, 1.0, (k - 1.0) / (k + 1.0), 0.0);
}
fn first_order_high_pass(b: &mut Biquad, sr: f64, hz: f64) {
    let k = (PI * hz.min(sr * 0.45) / sr).tan();
    b.set(1.0 / (1.0 + k), -1.0 / (1.0 + k), 0.0, 1.0, (k - 1.0) / (k + 1.0), 0.0);
}

/// Ridge's engine settings for Fret's EQ and compressor.
pub fn ridge_params(p: &EffectParams) -> EffectParams {
    let mut q = [0.0f32; 192];
    q[INPUT] = 0.5;
    q[OUTPUT] = 0.5;
    q[PHASE] = 0.0;
    q[CURVE] = 0.0;
    q[EQ_ON] = if on(p[F_EQ_IN]) { 1.0 } else { 0.0 };
    q[LF_BELL] = 0.0;
    q[HF_BELL] = 0.0;
    let lo_db = shelf_db(p[F_LOW_GAIN]);
    let hi_db = shelf_db(p[F_HIGH_GAIN]);
    q[LF_GAIN] = lin_v(lo_db * if lo_db < 0.0 { 0.928 } else { 1.0 }, -15.0, 15.0);
    q[LF_FREQ] = log_v(if lo_db < 0.0 { 327.5 } else { 450.0 }, 30.0, 450.0);
    q[HF_GAIN] = lin_v(hi_db * 0.867, -15.0, 15.0);
    q[HF_FREQ] = log_v(4262.0, 1500.0, 16000.0);
    let mid_hz = mid_khz(p[F_MID_FREQ]) * 1000.0;
    let mid_db = shelf_db(p[F_MID_GAIN]);
    let low_mid = mid_hz < 600.0;
    q[LMF_GAIN] = lin_v(if low_mid { mid_db } else { 0.0 }, -15.0, 15.0);
    q[LMF_FREQ] = log_v(if low_mid { mid_hz } else { 1000.0 }, 200.0, 2500.0);
    q[LMF_Q] = 0.0;
    q[HMF_GAIN] = lin_v(if low_mid { 0.0 } else { mid_db }, -15.0, 15.0);
    q[HMF_FREQ] = log_v(if low_mid { 3000.0 } else { mid_hz }, 600.0, 7000.0);
    q[HMF_Q] = 0.0;
    let hp = hpf_hz(p[F_HPF]);
    let lpk = lpf_khz(p[F_LPF]);
    let hp_k = if hp < 30.0 { 1.03 } else { 1.25 };
    q[HPF] = if on(p[F_EQ_IN]) && hp > 20.5 { log_v(hp * hp_k, 16.0, 350.0).max(1e-4) } else { 0.0 };
    let lp = if lpk > 0.0 { lpk } else { 20.0 };
    let lp_k = (0.523 + (0.74 - 0.523) * (lp.max(3.0) / 3.6).ln() / (11.3f64 / 3.6).ln()).clamp(0.5, 0.8);
    q[LPF] = if on(p[F_EQ_IN]) && lpk > 0.0 && lp < 19.5 {
        log_v(3000.0f64.max(lp * 1000.0 * lp_k), 22000.0, 3000.0).max(1e-4)
    } else {
        0.0
    };
    let comp_on = on(p[F_COMP_IN]);
    let mode = mode_of(p[F_COMP_MODE]);
    q[DYN_ON] = if comp_on { 1.0 } else { 0.0 };
    q[COMP_RATIO] = if comp_on { ((mode_ratio(mode) - 1.0) / 19.0).clamp(0.0, 0.996).sqrt() as f32 } else { 0.0 };
    q[COMP_THRESHOLD] = lin_v(threshold_db(p[F_COMP_THRESHOLD]) + 3.0, -40.0, 0.0);
    q[COMP_FAST_ATTACK] = if mode < 1 { 1.0 } else { 0.0 };
    q[COMP_RELEASE] = log_v((0.1f64.ln() + (0.3f64.ln() - 0.1f64.ln()) * mode as f64 / 4.0).exp(), 0.1, 4.0);
    q[COMP_MIX] = p[F_COMP_MIX].clamp(0.0, 1.0);
    q[ORDER] = if on(p[F_EQ_PRE_POST]) { 1.0 } else { 0.0 };
    q
}

const RING_SIZE: usize = 16384;

pub struct FretChannel {
    sr: f64,
    eq_comp: RidgeStrip,
    amp: DriveStage,
    ridge_settings: EffectParams,
    phase_line: [[f32; RING_SIZE]; 2],
    dry_line: [[f32; RING_SIZE]; 2],
    pos: i32,
    ap1: Biquad,
    ap2: Biquad,
    boost: Biquad,
    punch: Biquad,
    edge_broad: Biquad,
    edge_high: Biquad,
    bass_a: Biquad,
    bass_b: Biquad,
    shape_bell: Biquad,
    shape_high: Biquad,
    boost_on: bool,
    punch_on: bool,
    edge_on: bool,
    bass_punch_on: bool,
    shape_on: bool,
    sides: [f32; 4],
    meters: Meters,
    side_l: Vec<f32>,
    side_r: Vec<f32>,
    side_set: bool,
}

impl Default for FretChannel {
    fn default() -> Self {
        Self::new()
    }
}

impl FretChannel {
    pub fn new() -> Self {
        Self {
            sr: 44100.0,
            eq_comp: RidgeStrip::new(),
            amp: DriveStage::new(),
            ridge_settings: [0.0; 192],
            phase_line: [[0.0; RING_SIZE]; 2],
            dry_line: [[0.0; RING_SIZE]; 2],
            pos: 0,
            ap1: Biquad::new(),
            ap2: Biquad::new(),
            boost: Biquad::new(),
            punch: Biquad::new(),
            edge_broad: Biquad::new(),
            edge_high: Biquad::new(),
            bass_a: Biquad::new(),
            bass_b: Biquad::new(),
            shape_bell: Biquad::new(),
            shape_high: Biquad::new(),
            boost_on: false,
            punch_on: false,
            edge_on: false,
            bass_punch_on: false,
            shape_on: false,
            sides: [0.0; 4],
            meters: Meters::new(),
            side_l: Vec::new(),
            side_r: Vec::new(),
            side_set: false,
        }
    }

    pub fn prepare(&mut self, rate: f64) {
        self.sr = rate;
        self.eq_comp.prepare(rate);
        self.amp.prepare(rate);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.eq_comp.reset();
        self.amp.reset();
        self.phase_line = [[0.0; RING_SIZE]; 2];
        self.dry_line = [[0.0; RING_SIZE]; 2];
        self.pos = 0;
        for b in [
            &mut self.ap1,
            &mut self.ap2,
            &mut self.boost,
            &mut self.punch,
            &mut self.edge_broad,
            &mut self.edge_high,
            &mut self.bass_a,
            &mut self.bass_b,
            &mut self.shape_bell,
            &mut self.shape_high,
        ] {
            b.reset();
        }
    }

    pub fn latency_samples(&self) -> i32 {
        base_delay_samples(self.sr) + DriveStage::latency()
    }

    pub fn set_sidechain(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
        self.side_l = left.map(|s| s.to_vec()).unwrap_or_default();
        self.side_r = right.map(|s| s.to_vec()).unwrap_or_default();
        self.side_set = left.is_some() || right.is_some();
    }

    fn design(&mut self, p: &EffectParams) {
        self.ridge_settings = ridge_params(p);
        let sr = self.sr;
        let ap_hz = all_pass_hz(p[F_ALL_PASS_FREQ]);
        {
            let k = (PI * ap_hz.min(sr * 0.45) / sr).tan();
            let a = (k - 1.0) / (k + 1.0);
            self.ap1.set(-a, -1.0, 0.0, 1.0, a, 0.0);
            let w = 2.0 * PI * ap_hz.min(sr * 0.45) / sr;
            let alpha = w.sin() / (2.0 * all_pass_q_of(p[F_ALL_PASS_Q]));
            self.ap2.set(1.0 - alpha, -2.0 * w.cos(), 1.0 + alpha, 1.0 + alpha, -2.0 * w.cos(), 1.0 - alpha);
        }
        let boost_pct = voice_pct(p[F_GUITAR_BOOST]) / 100.0;
        self.boost_on = boost_pct.abs() > 1e-4;
        let bdb = if boost_pct < 0.0 { -15.0 * (-boost_pct).powf(0.45) } else { 15.0 * boost_pct.powf(1.4) };
        first_order_shelf(&mut self.boost, sr, 250.0, bdb, false);
        let punch_pct = voice_pct(p[F_GUITAR_PUNCH]) / 100.0;
        self.punch_on = punch_pct.abs() > 1e-4;
        if punch_pct < 0.0 {
            self.punch.peaking(sr, 712.0, 0.51, -27.3 * (-punch_pct).powf(0.82));
        } else {
            self.punch.peaking(sr, 843.0, 0.15, 11.7 * punch_pct.powf(1.8));
        }
        let e = voice_steps(p[F_GUITAR_EDGE]);
        self.edge_on = e > 1e-3;
        let nodes = |x: f64, v: [f64; 5]| -> f64 {
            let t = (x / 2.5).clamp(0.0, 4.0);
            let i = (t as usize).min(3);
            v[i] + (v[i + 1] - v[i]) * (t - i as f64)
        };
        first_order_shelf(&mut self.edge_broad, sr, 206.0, nodes(e, [0.0, 0.3, 2.5, 4.5, 12.5]), true);
        self.edge_high.shelf(sr, 7100.0f64.min(sr * 0.45), nodes(e, [0.0, 0.3, 5.0, 14.0, 18.9]), true, 1.0);
        let bp = voice_pct(p[F_BASS_PUNCH]) / 100.0;
        self.bass_punch_on = bp.abs() > 1e-4;
        if bp < 0.0 {
            self.bass_a.shelf(sr, 813.0, 12.6 * bp, true, 0.55);
            self.bass_b.set(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        } else {
            self.bass_a.peaking(sr, 717.0, 0.335, 5.79 * bp);
            self.bass_b.shelf(sr, 6350.0f64.min(sr * 0.45), 3.04 * bp, true, 0.7);
        }
        let sh = voice_steps(p[F_BASS_SHAPE]);
        self.shape_on = sh > 1e-3;
        self.shape_bell.peaking(sr, 699.0, 0.71, -2.22 * sh);
        self.shape_high.shelf(sr, 1311.0, 0.307 * sh, true, 0.7);
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
        let in_gain = db_to_gain(gain_db(p[F_INPUT])) as f32;
        for i in 0..n {
            l[i] *= in_gain;
            r[i] *= in_gain;
        }
        let in_peak = Meters::peak(l, r, n);
        self.sides[0] = Meters::peak(l, l, n);
        self.sides[1] = Meters::peak(r, r, n);
        self.design(p);

        let base = base_delay_samples(self.sr);
        let pc = on(p[F_PHASE_CORRECTION]);
        let align = align_of(p[F_ALIGN_MODE]);
        let shift = if pc && on(p[F_DELAY_IN]) { (delay_ms(p[F_DELAY]) * 0.001 * self.sr).round() as i32 } else { 0 };
        let move_l = align != 1;
        let move_r = align != 2;
        let invert = pc && on(p[F_PHASE_INVERT]);
        let all_pass = pc && on(p[F_ALL_PASS_IN]);
        let second = on(p[F_ALL_PASS_ORDER]);
        let total_latency = base + DriveStage::latency();
        let side_l = if self.side_set { Some(self.side_l.clone()) } else { None };
        let side_r = if self.side_set { Some(self.side_r.clone()) } else { None };
        for i in 0..n {
            let w = (self.pos as usize) & (RING_SIZE - 1);
            self.phase_line[0][w] = l[i];
            self.phase_line[1][w] = r[i];
            self.dry_line[0][w] = l[i];
            self.dry_line[1][w] = r[i];
            let read_at = |line: &[[f32; RING_SIZE]; 2], c: usize, d: i32, pos: i32| -> f32 {
                line[c][((pos - d.clamp(0, RING_SIZE as i32 - 1)) as usize) & (RING_SIZE - 1)]
            };
            let mut a = read_at(&self.phase_line, 0, if move_l { base + shift } else { base }, self.pos);
            let mut b = read_at(&self.phase_line, 1, if move_r { base + shift } else { base }, self.pos);
            if all_pass {
                if move_l {
                    a = if second { self.ap2.process(a, 0) } else { self.ap1.process(a, 0) };
                }
                if move_r {
                    b = if second { self.ap2.process(b, 1) } else { self.ap1.process(b, 1) };
                }
            }
            if invert {
                if move_l {
                    a = -a;
                }
                if move_r {
                    b = -b;
                }
            }
            l[i] = a;
            r[i] = b;
            let _ = (&side_l, &side_r, align);
            self.pos += 1;
        }

        let rs = self.ridge_settings;
        self.eq_comp.process(l, r, n, &rs);
        let mk = auto_gain_db(p);
        if mk > 0.0 {
            let g = db_to_gain(mk) as f32;
            for i in 0..n {
                l[i] *= g;
                r[i] *= g;
            }
        }

        let drive_in = on(p[F_DRIVE_IN]);
        let bass = on(p[F_DRIVE_MODEL]);
        let model = if bass { 8 } else { 7 }; // Bass amp / Guitar amp
        let amount = drive_amount_value(model, amp_drive(p[if bass { F_BASS_DRIVE } else { F_GUITAR_DRIVE }]));
        let pre = if bass { 1.0 } else { db_to_gain(pre_amp_db(p[F_PRE_AMP])) as f32 };
        if drive_in && bass {
            if self.bass_punch_on {
                self.bass_a.process_block(l, r, n);
                self.bass_b.process_block(l, r, n);
            }
            if self.shape_on {
                self.shape_bell.process_block(l, r, n);
                self.shape_high.process_block(l, r, n);
            }
        }
        self.amp.process(
            l,
            r,
            n,
            model,
            amount,
            if drive_in { pre } else { 1.0 },
            1.0,
            if drive_in { p[F_DRIVE_MIX].clamp(0.0, 1.0) } else { 0.0 },
        );
        if drive_in && !bass {
            if self.boost_on {
                self.boost.process_block(l, r, n);
            }
            if self.punch_on {
                self.punch.process_block(l, r, n);
            }
            if self.edge_on {
                self.edge_broad.process_block(l, r, n);
                self.edge_high.process_block(l, r, n);
            }
        }

        let mix = p[F_OUTPUT_MIX].clamp(0.0, 1.0);
        let out_gain = db_to_gain(gain_db(p[F_OUTPUT])) as f32;
        let mono = on(p[F_MONO_LISTEN]);
        let sc_listen = on(p[F_SC_LISTEN]) && self.side_set;
        for i in 0..n {
            let rd = ((self.pos - n as i32 + i as i32 - total_latency) as usize) & (RING_SIZE - 1);
            let mut a = mix * l[i] + (1.0 - mix) * self.dry_line[0][rd];
            let mut b = mix * r[i] + (1.0 - mix) * self.dry_line[1][rd];
            a *= out_gain;
            b *= out_gain;
            if sc_listen {
                a = side_l.as_ref().map(|s| s[i]).unwrap_or(0.0);
                b = side_r.as_ref().map(|s| s[i]).or_else(|| side_l.as_ref().map(|s| s[i])).unwrap_or(0.0);
            }
            if mono {
                let m = 0.5 * (a + b);
                a = m;
                b = m;
            }
            l[i] = a;
            r[i] = b;
        }
        let _ = F_AUTO_LISTEN;
        let _ = F_LISTEN_BAND;
        self.meters.set(0.0, 0.0, in_peak, Meters::peak(l, r, n));
        self.sides[2] = Meters::peak(l, l, n);
        self.sides[3] = Meters::peak(r, r, n);
        self.side_set = false;
    }

    pub fn control_output(&self, k: usize) -> f32 {
        if (4..8).contains(&k) {
            self.sides[k - 4]
        } else {
            self.meters.read(k)
        }
    }
}

impl Effect for FretChannel {
    fn prepare(&mut self, sample_rate: f64) {
        FretChannel::prepare(self, sample_rate);
    }
    fn reset(&mut self) {
        FretChannel::reset(self);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let n = n.min(left.len()).min(right.len());
        FretChannel::process(self, left, right, n, params);
    }
    fn set_sidechain(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
        FretChannel::set_sidechain(self, left, right);
    }
    fn latency_samples(&self) -> i32 {
        self.latency_samples()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_fret() -> FretChannel {
    FretChannel::new()
}

#[allow(dead_code)]
fn unused(_: f32) -> f64 {
    gain_to_db(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> EffectParams {
        let mut p = [0.0f32; 192];
        let d: [f32; F_PARAMS] = [
            0.5, 0.5, 1.0, 1.0, 0.0, 1.0, 0.5, 0.0, 0.0, 2.0 / 3.0, 0.562382, 1.0, 0.0, 1.0, 0.0, 1.0, 0.5, 0.5,
            0.5, 0.5, 1.0, 1.0, 1.0, 0.0, 0.5, 0.0, 0.0, 1.0 / 6.0, 0.0, 0.5, 0.5, 0.0, 0.0, 0.5, 0.0, 1.0, 0.0, 0.0,
            0.0,
        ];
        p[..F_PARAMS].copy_from_slice(&d);
        p
    }

    fn params(bass: bool) -> EffectParams {
        let mut p = defaults();
        p[F_INPUT] = 0.6;
        p[F_OUTPUT] = 0.4;
        p[F_OUTPUT_MIX] = 0.8;
        p[F_PHASE_CORRECTION] = 1.0;
        p[F_DELAY_IN] = 1.0;
        p[F_DELAY] = 0.6;
        p[F_ALL_PASS_IN] = 1.0;
        p[F_ALL_PASS_FREQ] = 0.5;
        p[F_ALL_PASS_Q] = 0.5;
        p[F_ALL_PASS_ORDER] = 1.0;
        p[F_HPF] = 0.3;
        p[F_EQ_IN] = 1.0;
        p[F_LOW_GAIN] = 0.7;
        p[F_MID_FREQ] = 0.3;
        p[F_MID_GAIN] = 0.6;
        p[F_HIGH_GAIN] = 0.4;
        p[F_COMP_IN] = 1.0;
        p[F_COMP_THRESHOLD] = 0.5;
        p[F_COMP_MIX] = 0.7;
        p[F_COMP_MODE] = 0.5;
        p[F_DRIVE_IN] = 1.0;
        p[F_DRIVE_MODEL] = if bass { 1.0 } else { 0.0 };
        p[F_GUITAR_DRIVE] = 0.5;
        p[F_GUITAR_BOOST] = 0.3;
        p[F_GUITAR_PUNCH] = 0.3;
        p[F_GUITAR_EDGE] = 0.4;
        p[F_BASS_DRIVE] = 0.5;
        p[F_BASS_PUNCH] = 0.3;
        p[F_BASS_SHAPE] = 0.5;
        p[F_DRIVE_MIX] = 1.0;
        p
    }

    fn run(bass: bool) -> (Vec<f32>, Vec<f32>) {
        let mut fx = FretChannel::new();
        let p = params(bass);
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

    // Reference: the C++ Fret Channel (StripSuite.inc), same parameters and input.
    #[test]
    fn engine_goldens() {
        check(&run(false), &[
            (100, 0.0, 0.0),
            (500, 0.0, 0.0),
            (1000, 0.0, 0.0),
            (1500, -0.0715689734, -0.043555893),
            (2047, 0.182852715, -0.0799491033),
        ]);
        check(&run(true), &[
            (100, 0.0, 0.0),
            (500, 0.0, 0.0),
            (1000, 0.0, 0.0),
            (1500, 0.00693859719, 0.0147352498),
            (2047, 0.189429864, -0.0102424938),
        ]);
    }

    #[test]
    fn parameter_laws() {
        assert_eq!(align_of(0.0), 0);
        assert_eq!(align_of(0.5), 1);
        assert_eq!(align_of(1.0), 2);
        assert_eq!(mode_of(0.0), 0);
        assert_eq!(mode_of(1.0), 4);
        assert_eq!(mode_name(2), "Medium");
        assert_eq!(align_name(1), "Left");
        assert_eq!(base_delay_samples(48000.0), 960);
        assert!((gain_db(0.5)).abs() < 1e-12);
        assert!((delay_ms(0.5)).abs() < 1e-12);
        assert!(auto_gain_db(&defaults()) == 0.0);
    }
}
