//! Port of the Hush section of `src/core/MixSuite.{h,cpp}`: the de-esser - split-band or wideband,
//! listen, frequency / threshold / range, lookahead - with Hush's own engine, the measured
//! "Classic split" and "Vocal" voicings from `voicematch`, and the Renaissance de-esser law from
//! `ren_dynamics`.

use crate::biquad::Biquad;
use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};
use crate::mixsuite::{coef, db_to_gain, gain_to_db, lin, log_map, on, Delay2, Meters};
use crate::oversampler::Oversampler;
use crate::ren_dynamics::{self, EssSettings};
use crate::voicematch::{self, deesser, vocalds};
use std::any::Any;

pub const COUNT: usize = 27;

pub mod param {
    pub const FREQUENCY: usize = 0;
    pub const THRESHOLD: usize = 1;
    pub const RANGE: usize = 2;
    pub const MODE: usize = 3;
    pub const DETECTOR: usize = 4;
    pub const LISTEN: usize = 5;
    pub const LOOKAHEAD: usize = 6;
    pub const RELEASE: usize = 7;
    pub const OUTPUT: usize = 8;
    pub const VOICING: usize = 9;
    pub const ALLROUND: usize = 10;
    pub const LOW_PASS: usize = 11;
    pub const LOOKAHEAD_TIME: usize = 12;
    pub const STEREO_LINK: usize = 13;
    pub const LINK_MID: usize = 14;
    pub const EXTERNAL: usize = 15;
    pub const INPUT: usize = 16;
    pub const DISPLAY: usize = 17;
    pub const OVERSAMPLING: usize = 18;
    pub const VOCAL_VOICING: usize = 19;
    pub const INPUT_PAN: usize = 20;
    pub const OUTPUT_PAN: usize = 21;
    pub const RANGE_LAW: usize = 22;
    pub const LINK_ONLY: usize = 23;
    pub const LINK_SIDE: usize = 24;
    pub const AIR: usize = 25;
    pub const MIX: usize = 26;
    pub const COUNT: usize = 27;
    // hidden
    pub const TIMING: usize = 27;
    pub const VOCAL_REVISION: usize = 28;
    pub const ESS_LAW: usize = 29;
    pub const ESS_THRESHOLD: usize = 30;
    pub const ESS_RANGE: usize = 31;
    pub const ESS_FREQ: usize = 32;
    pub const ESS_BAND_PASS: usize = 33;
    pub const ESS_WIDE_BAND: usize = 34;
}

pub fn hz(v: f32) -> f64 {
    log_map(v, 2000.0, 16000.0)
}
pub fn low_pass_hz(v: f32) -> f64 {
    log_map(v, 2000.0, 20000.0)
}
pub fn threshold_db(v: f32) -> f64 {
    lin(v, -60.0, 0.0)
}
pub fn range_db(v: f32) -> f64 {
    lin(v, 0.0, 24.0)
}
pub fn release_ms(v: f32) -> f64 {
    log_map(v, 10.0, 250.0)
}
pub fn lookahead_ms() -> f64 {
    2.0
}
pub fn lookahead_time_ms(v: f32) -> f64 {
    (lin(v, 0.0, 15.0) * 100.0).round() / 100.0
}
pub fn lookahead_time_value(ms: f64) -> f32 {
    (ms / 15.0).clamp(0.0, 1.0) as f32
}
pub fn classic_threshold_db(v: f32) -> f64 {
    lin(v, -80.0, 0.0)
}
pub fn pan_value(v: f32) -> f64 {
    lin(v, -1.0, 1.0)
}

/// the reference's Input / Output Level: 72 dB per unit above 0.2, 40 log10(v) + 6.36 dB below
pub fn level_db(v: f32, ext: bool) -> f64 {
    if !ext {
        return lin(v, -12.0, 12.0);
    }
    let x = (v as f64).clamp(0.0, 1.0);
    if x >= 0.2 {
        72.0 * x - 36.0
    } else if x <= 0.0 {
        -200.0
    } else {
        40.0 * x.log10() + 6.3588
    }
}
pub fn level_value(db: f64, ext: bool) -> f32 {
    if !ext {
        return ((db + 12.0) / 24.0).clamp(0.0, 1.0) as f32;
    }
    if db >= -21.6 {
        ((db + 36.0) / 72.0).clamp(0.0, 1.0) as f32
    } else if db <= -199.0 {
        0.0
    } else {
        10.0f64.powf((db - 6.3588) / 40.0).clamp(0.0, 0.2) as f32
    }
}
pub fn hp_hz(v: f32, ext: bool) -> f64 {
    if ext { 2000.0 * 10.0f64.powf((v as f64).clamp(0.0, 1.0)) } else { hz(v) }
}
pub fn hp_value(f: f64, ext: bool) -> f32 {
    let x = f.max(1.0) / 2000.0;
    let y = if ext { x.log10() } else { x.ln() / 8.0f64.ln() };
    y.clamp(0.0, 1.0) as f32
}
pub fn extended(p: &EffectParams) -> bool {
    on(p[param::RANGE_LAW]) && !on(p[param::VOICING])
}
pub fn classic(p: &EffectParams) -> bool {
    on(p[param::VOICING])
}
pub fn vocal(p: &EffectParams) -> bool {
    on(p[param::VOCAL_VOICING]) && !on(p[param::VOICING])
}
pub fn air_db(v: f32) -> f64 {
    lin(v.clamp(0.0, 1.0), 0.0, 12.0)
}
pub const AIR_HZ: f64 = 8151.0;
pub const AIR_SLOPE: f64 = 0.5;
pub fn oversampling_of(v: f32) -> i32 {
    1 << ((v.clamp(0.0, 1.0) * 3.0).round() as i32).clamp(0, 3)
}

#[derive(Clone, Copy, Debug)]
struct ProLink {
    k: f64,
    m: f64,
    side: bool,
}

impl ProLink {
    fn two_lanes(&self) -> bool {
        (self.m <= 0.0 && self.k < 1.0) || (self.m > 0.0 && self.side)
    }
    fn lanes(&self, a: f64, b: f64, d0: &mut f64, d1: &mut f64) {
        if self.m <= 0.0 && self.k < 1.0 {
            *d0 = (1.0 - 0.5 * self.k) * a + 0.5 * self.k * b;
            *d1 = 0.5 * self.k * a + (1.0 - 0.5 * self.k) * b;
        } else if !self.side {
            *d0 = 0.5 * (a + b);
            *d1 = *d0;
        } else {
            let mid = 0.5 * (a + b);
            let sd = 0.5 * (a - b);
            *d0 = (1.0 - self.m) * mid - self.m * sd;
            *d1 = (1.0 - self.m) * mid + self.m * sd;
        }
    }
    fn delta(&self, g0: f64, g1: f64, ba: f64, bb: f64, oa: &mut f64, ob: &mut f64) {
        if self.m <= 0.0 {
            *oa = (g0 - 1.0) * ba;
            *ob = ((if self.k < 1.0 { g1 } else { g0 }) - 1.0) * bb;
            return;
        }
        if !self.side {
            let mid = 0.5 * (ba + bb);
            *oa = (g0 - 1.0) * ((1.0 - self.m) * ba + self.m * mid);
            *ob = (g0 - 1.0) * ((1.0 - self.m) * bb + self.m * mid);
            return;
        }
        let sd = 0.5 * (ba - bb);
        *oa = (g0 - 1.0) * ((1.0 - self.m) * ba + self.m * sd);
        *ob = (g1 - 1.0) * ((1.0 - self.m) * bb - self.m * sd);
    }
}

fn pro_link_of(p: &EffectParams) -> ProLink {
    let k = (p[param::STEREO_LINK] as f64).clamp(0.0, 1.0);
    ProLink { k, m: if k >= 1.0 { (p[param::LINK_ONLY] as f64).clamp(0.0, 1.0) } else { 0.0 }, side: on(p[param::LINK_SIDE]) }
}

/// the reference's input / output pan: a balance (the far channel × (1 − |pan|))
fn balance(l: &mut [f32], r: &mut [f32], n: usize, pan: f64) {
    if pan == 0.0 {
        return;
    }
    let g = (1.0 - pan.abs().min(1.0)) as f32;
    let far = if pan > 0.0 { l } else { r };
    for v in far.iter_mut().take(n) {
        *v *= g;
    }
}

const MAX_BLOCK: usize = 1024;
const MAX_FACTOR: usize = 8;
const DRY_LEN: usize = 8192;

pub struct Hush {
    os_factor: i32,
    os: [Oversampler; 2],
    os_band: [Oversampler; 2],
    os_gain: [Oversampler; 2],
    band_buf: [[f32; MAX_BLOCK]; 2],
    gain_buf: [[f32; MAX_BLOCK]; 2],
    up_band: [[f32; MAX_BLOCK * MAX_FACTOR]; 2],
    up_gain: [[f32; MAX_BLOCK * MAX_FACTOR]; 2],
    sr: f64,
    primed_ms: f64,
    delay_ms: f64,
    delay: Delay2<4096>,
    sc_delay: Delay2<4096>,
    classic_engine: deesser::DeEsser,
    vocal_engine: vocalds::DeEsser,
    vocal_on: bool,
    classic_on: bool,
    ess_on: bool,
    ess_engine: ren_dynamics::DeEsser,
    detect: Biquad,
    detect_lp: Biquad,
    listen_f: Biquad,
    listen_lp: Biquad,
    split: Biquad,
    band_lp: Biquad,
    band_lp2: Biquad,
    top_hp: Biquad,
    top_hp2: Biquad,
    air_shelf: Biquad,
    air_design_db: f64,
    air_design_rate: f64,
    dry_buf: [[f32; MAX_BLOCK]; 2],
    dry_line: [[f32; DRY_LEN]; 2],
    dry_pos: usize,
    env: f64,
    gr: f64,
    full_env: f64,
    env_ch: [f64; 2],
    gr_ch: [f64; 2],
    // the side chain, copied (the C++ holds borrowed pointers)
    sc_l: Vec<f32>,
    sc_r: Vec<f32>,
    sc_present: bool,
    sc_offset: usize,
    meters: Meters,
}

impl Default for Hush {
    fn default() -> Self {
        Self::new()
    }
}

impl Hush {
    pub fn new() -> Self {
        let mut h = Self {
            os_factor: 1,
            os: std::array::from_fn(|_| Oversampler::new()),
            os_band: std::array::from_fn(|_| Oversampler::new()),
            os_gain: std::array::from_fn(|_| Oversampler::new()),
            band_buf: [[0.0; MAX_BLOCK]; 2],
            gain_buf: [[0.0; MAX_BLOCK]; 2],
            up_band: [[0.0; MAX_BLOCK * MAX_FACTOR]; 2],
            up_gain: [[0.0; MAX_BLOCK * MAX_FACTOR]; 2],
            sr: 44100.0,
            primed_ms: lookahead_ms(),
            delay_ms: 2.0,
            delay: Delay2::new(),
            sc_delay: Delay2::new(),
            classic_engine: deesser::DeEsser::new(),
            vocal_engine: vocalds::DeEsser::new(),
            vocal_on: false,
            classic_on: false,
            ess_on: false,
            ess_engine: ren_dynamics::DeEsser::new(),
            detect: Biquad::default(),
            detect_lp: Biquad::default(),
            listen_f: Biquad::default(),
            listen_lp: Biquad::default(),
            split: Biquad::default(),
            band_lp: Biquad::default(),
            band_lp2: Biquad::default(),
            top_hp: Biquad::default(),
            top_hp2: Biquad::default(),
            air_shelf: Biquad::default(),
            air_design_db: -1.0,
            air_design_rate: 0.0,
            dry_buf: [[0.0; MAX_BLOCK]; 2],
            dry_line: [[0.0; DRY_LEN]; 2],
            dry_pos: 0,
            env: 0.0,
            gr: 0.0,
            full_env: 0.0,
            env_ch: [0.0; 2],
            gr_ch: [0.0; 2],
            sc_l: Vec::new(),
            sc_r: Vec::new(),
            sc_present: false,
            sc_offset: 0,
            meters: Meters::new(),
        };
        h.sc_l.reserve(8192);
        h.sc_r.reserve(8192);
        // (the same as process_core does when the factor moves)
        let factor = 1;
        if factor != h.os_factor {
            h.set_bank_factor(factor);
        }
        h
    }

    pub fn with_params(p: &EffectParams) -> Self {
        let mut h = Self::new();
        h.primed_ms = lookahead_time_ms(p[param::LOOKAHEAD_TIME]);
        h.vocal_on = vocal(p) || (extended(p) && on(p[param::ALLROUND]) && !classic(p));
        h.classic_on = classic(p);
        h.ess_on = p[param::ESS_LAW] >= 0.5;
        let factor = if !classic(p) { oversampling_of(p[param::OVERSAMPLING]) } else { 1 };
        if factor != h.os_factor {
            h.set_bank_factor(factor);
        }
        h
    }

    fn set_bank_factor(&mut self, factor: i32) {
        self.os_factor = factor;
        let f = factor.max(2);
        for bank in [&mut self.os, &mut self.os_band, &mut self.os_gain] {
            for o in bank {
                o.set_factor(f);
                o.reset();
            }
        }
    }

    fn set_delay(&mut self, ms: f64) {
        self.delay_ms = ms;
        let len = (ms * 0.001 * self.sr).round() as i32;
        self.delay.set_length(len);
        self.sc_delay.set_length(len);
    }

    fn air_and_mix(&mut self, l: &mut [f32], r: &mut [f32], n: usize, a_db: f64, mx: f32) {
        if a_db != self.air_design_db || self.sr != self.air_design_rate {
            self.air_design_db = a_db;
            self.air_design_rate = self.sr;
            self.air_shelf.shelf(self.sr, AIR_HZ.min(0.45 * self.sr), a_db, true, AIR_SLOPE);
        }
        if a_db > 0.0 {
            for i in 0..n {
                l[i] = self.air_shelf.process(l[i], 0);
                r[i] = self.air_shelf.process(r[i], 1);
            }
        } else {
            self.air_shelf.reset();
        }
        let lat = (self.latency_samples() as usize).clamp(0, DRY_LEN - 1);
        for i in 0..n {
            self.dry_line[0][self.dry_pos] = self.dry_buf[0][i];
            self.dry_line[1][self.dry_pos] = self.dry_buf[1][i];
            let rd = (self.dry_pos + DRY_LEN - lat) % DRY_LEN;
            self.dry_pos = (self.dry_pos + 1) % DRY_LEN;
            if mx < 1.0 {
                l[i] = l[i] * mx + self.dry_line[0][rd] * (1.0 - mx);
                r[i] = r[i] * mx + self.dry_line[1][rd] * (1.0 - mx);
            }
        }
    }

    fn process_block(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
        // Air and Mix (off and 100 %: nothing below runs, the sound before)
        let a_db = air_db(p[param::AIR]);
        let mx = p[param::MIX].clamp(0.0, 1.0);
        let post = a_db > 0.0 || mx < 1.0;
        if post {
            self.dry_buf[0][..n].copy_from_slice(&l[..n]);
            self.dry_buf[1][..n].copy_from_slice(&r[..n]);
        }
        self.process_core(l, r, n, p);
        if post {
            self.air_and_mix(l, r, n, a_db, mx);
        }
        balance(l, r, n, pan_value(p[param::OUTPUT_PAN]));
    }

    fn process_core(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
        let ms = lookahead_time_ms(p[param::LOOKAHEAD_TIME]);
        if (ms - self.delay_ms).abs() > 1e-9 {
            self.set_delay(ms);
        }
        let ext_law = extended(p);
        let in_gain_db = if classic(p) { lin(p[param::INPUT], -12.0, 12.0) } else { level_db(p[param::INPUT], ext_law) };
        if in_gain_db != 0.0 {
            let g_in = db_to_gain(in_gain_db) as f32;
            for i in 0..n {
                l[i] *= g_in;
                r[i] *= g_in;
            }
        }
        balance(l, r, n, pan_value(p[param::INPUT_PAN]));
        let in_peak = Meters::peak(l, r, n);
        // oversampling: the gain and the band it acts on are upsampled with the audio
        let factor = if classic(p) { 1 } else { oversampling_of(p[param::OVERSAMPLING]) };
        if factor != self.os_factor {
            self.set_bank_factor(factor);
        }
        let over = self.os_factor > 1;
        let pro_allround = ext_law && on(p[param::ALLROUND]) && !classic(p);
        self.vocal_on = vocal(p) || pro_allround;
        if self.vocal_on {
            let mut v = vocalds::Settings::default();
            v.gate = !pro_allround || vocal(p);
            v.threshold_db = threshold_db(p[param::THRESHOLD]);
            v.range_db = range_db(p[param::RANGE]);
            v.hp_hz = hp_hz(p[param::FREQUENCY], ext_law);
            v.lp_hz = if p[param::LOW_PASS] < 0.999 { low_pass_hz(p[param::LOW_PASS]) } else { 20000.0 };
            if ext_law {
                let pl = pro_link_of(p);
                v.pro_link = true;
                v.link = pl.k;
                v.link_only = pl.m;
                v.link_side = pl.side;
            }
            v.lookahead = on(p[param::LOOKAHEAD]);
            v.lookahead_ms = lookahead_time_ms(p[param::LOOKAHEAD_TIME]);
            v.wideband = on(p[param::MODE]);
            v.listen = on(p[param::LISTEN]);
            v.timing = if on(p[param::TIMING]) { 1 } else { 0 };
            v.vocal_revision = if on(p[param::VOCAL_REVISION]) { 1 } else { 0 };
            self.vocal_engine.process(l, r, n, &v);
            let out = db_to_gain(level_db(p[param::OUTPUT], ext_law)) as f32;
            for i in 0..n {
                l[i] *= out;
                r[i] *= out;
            }
            self.meters.set(self.vocal_engine.reduction_db(), 0.0, in_peak, Meters::peak(l, r, n));
            self.meters.set_detector(self.vocal_engine.detector_db());
            self.sc_present = false;
            return;
        }
        self.classic_on = classic(p);
        if self.classic_on {
            // the measured classic de-esser has no look-ahead and no latency, as the reference
            let mut c = deesser::Settings::default();
            c.hz = hz(p[param::FREQUENCY]);
            c.threshold_db = classic_threshold_db(p[param::THRESHOLD]);
            c.band_pass = on(p[param::DETECTOR]);
            c.wideband = on(p[param::MODE]);
            c.listen = on(p[param::LISTEN]);
            c.output_db = lin(p[param::OUTPUT], -12.0, 12.0);
            self.classic_engine.process(l, r, n, &c);
            self.meters.set(self.classic_engine.reduction_db(), 0.0, in_peak, Meters::peak(l, r, n));
            self.meters.set_detector(self.classic_engine.detector_db());
            return;
        }
        let f = hp_hz(p[param::FREQUENCY], ext_law).min(self.sr * 0.45);
        let band = on(p[param::DETECTOR]);
        if band {
            self.detect.filter(self.sr, 2, f, 1.4);
        } else {
            self.detect.filter(self.sr, 1, f, 0.70710678);
        }
        self.listen_f = self.detect;
        self.split.filter(self.sr, 0, f, 0.70710678);
        let lp_on = p[param::LOW_PASS] < 0.999;
        if lp_on {
            let lp_hz = low_pass_hz(p[param::LOW_PASS]).max(f * 1.05).min(self.sr * 0.45);
            self.detect_lp.filter(self.sr, 0, lp_hz, 0.70710678);
            self.listen_lp.filter(self.sr, 0, lp_hz, 0.70710678);
            self.band_lp.filter(self.sr, 0, lp_hz, 0.70710678);
            self.band_lp2 = self.band_lp;
            self.top_hp.filter(self.sr, 1, lp_hz, 0.70710678);
            self.top_hp2 = self.top_hp;
        }
        let thr = threshold_db(p[param::THRESHOLD]);
        let range = range_db(p[param::RANGE]);
        let wide = on(p[param::MODE]);
        let listening = on(p[param::LISTEN]);
        let ahead = on(p[param::LOOKAHEAD]);
        let allround_mode = on(p[param::ALLROUND]);
        let mid = on(p[param::LINK_MID]);
        let ext = on(p[param::EXTERNAL]) && self.sc_present;
        let link = (p[param::STEREO_LINK] as f64).clamp(0.0, 1.0);
        let linked = link >= 1.0 || mid;
        let release = coef(release_ms(p[param::RELEASE]) * 0.001, self.sr);
        let attack = coef(if ahead { self.delay_ms.max(0.03) * 0.001 / 3.0 } else { 0.0005 }, self.sr);
        let out = db_to_gain(level_db(p[param::OUTPUT], ext_law)) as f32;
        let pl = pro_link_of(p);
        let pro = ext_law;
        const KNEE: f64 = 3.0;
        let mut max_gr = 0.0f64;
        let mut max_det = 0.0f64;

        // gain reduction (dB) wanted for a detected level `s` (and the full-band level in allround mode)
        let wanted = |s: f64, full: f64| {
            let mut over = gain_to_db(s) - thr;
            if allround_mode {
                over -= 0.5 * (gain_to_db(full) - gain_to_db(s) - 6.0).max(0.0);
            }
            let mut want = 0.0;
            if over > KNEE {
                want = over;
            } else if over > -KNEE {
                want = (over + KNEE) * (over + KNEE) / (4.0 * KNEE);
            }
            want.min(range)
        };

        for i in 0..n {
            let a0 = l[i];
            let b0 = r[i];
            let mut da = a0;
            let mut db = b0;
            self.delay.process(&mut da, &mut db);
            // with lookahead the detector hears the signal before it is played; without, both see the delayed one
            let (mut xa, mut xb) = if ahead { (a0, b0) } else { (da, db) };
            if ext {
                let sa = self.sc_l[self.sc_offset + i];
                let sb = self.sc_r[self.sc_offset + i];
                let mut dsa = sa;
                let mut dsb = sb;
                self.sc_delay.process(&mut dsa, &mut dsb);
                xa = if ahead { sa } else { dsa };
                xb = if ahead { sb } else { dsb };
            }
            let (sa, sb);
            if pro {
                let (mut d0, mut d1) = (0.0, 0.0);
                pl.lanes(xa as f64, xb as f64, &mut d0, &mut d1);
                let mut ya = self.detect.process(d0 as f32, 0);
                let mut yb = self.detect.process(d1 as f32, 1);
                if lp_on {
                    ya = self.detect_lp.process(ya, 0);
                    yb = self.detect_lp.process(yb, 1);
                }
                sa = ya.abs() as f64;
                sb = yb.abs() as f64;
            } else if mid {
                let mut m = self.detect.process(0.5 * (xa + xb), 0);
                if lp_on {
                    m = self.detect_lp.process(m, 0);
                }
                sa = m.abs() as f64;
                sb = sa;
            } else {
                let mut ya = self.detect.process(xa, 0);
                let mut yb = self.detect.process(xb, 1);
                if lp_on {
                    ya = self.detect_lp.process(ya, 0);
                    yb = self.detect_lp.process(yb, 1);
                }
                sa = ya.abs() as f64;
                sb = yb.abs() as f64;
            }
            let mut full = 0.0;
            if allround_mode {
                let fa = (xa.abs() as f64).max(xb.abs() as f64);
                self.full_env = if fa > self.full_env { fa } else { release * self.full_env + (1.0 - release) * fa };
                full = self.full_env;
            }
            let (ga, gb);
            if pro {
                // each lane its own envelope and gain (one lane when both hear the same signal)
                let lanes = if pl.two_lanes() { 2 } else { 1 };
                let ss = [sa, sb];
                for c in 0..lanes {
                    self.env_ch[c] = if ss[c] > self.env_ch[c] { ss[c] } else { release * self.env_ch[c] + (1.0 - release) * ss[c] };
                    max_det = max_det.max(self.env_ch[c]);
                    let want = wanted(self.env_ch[c], full);
                    self.gr_ch[c] = if want > self.gr_ch[c] {
                        attack * self.gr_ch[c] + (1.0 - attack) * want
                    } else {
                        release * self.gr_ch[c] + (1.0 - release) * want
                    };
                    max_gr = max_gr.max(self.gr_ch[c]);
                }
                ga = db_to_gain(-self.gr_ch[0]) as f32;
                gb = db_to_gain(-self.gr_ch[lanes - 1]) as f32;
            } else if linked {
                let s = sa.max(sb);
                self.env = if s > self.env { s } else { release * self.env + (1.0 - release) * s };
                max_det = max_det.max(self.env);
                let want = wanted(self.env, full);
                self.gr = if want > self.gr { attack * self.gr + (1.0 - attack) * want } else { release * self.gr + (1.0 - release) * want };
                ga = db_to_gain(-self.gr) as f32;
                gb = ga;
                max_gr = max_gr.max(self.gr);
            } else {
                let s = sa.max(sb);
                let ss = [link * s + (1.0 - link) * sa, link * s + (1.0 - link) * sb];
                for c in 0..2 {
                    self.env_ch[c] = if ss[c] > self.env_ch[c] { ss[c] } else { release * self.env_ch[c] + (1.0 - release) * ss[c] };
                    max_det = max_det.max(self.env_ch[c]);
                    let want = wanted(self.env_ch[c], full);
                    self.gr_ch[c] = if want > self.gr_ch[c] {
                        attack * self.gr_ch[c] + (1.0 - attack) * want
                    } else {
                        release * self.gr_ch[c] + (1.0 - release) * want
                    };
                    max_gr = max_gr.max(self.gr_ch[c]);
                }
                ga = db_to_gain(-self.gr_ch[0]) as f32;
                gb = db_to_gain(-self.gr_ch[1]) as f32;
            }

            if listening {
                l[i] = self.listen_f.process(da, 0);
                r[i] = self.listen_f.process(db, 1);
                if lp_on {
                    l[i] = self.listen_lp.process(l[i], 0);
                    r[i] = self.listen_lp.process(r[i], 1);
                }
            } else if pro {
                // output = the pass-through + the link's change of the band
                let mut pa = da as f64;
                let mut pb = db as f64;
                let mut ba = da as f64;
                let mut bb = db as f64;
                if !wide {
                    let la = self.split.process(da, 0);
                    let lb = self.split.process(db, 1);
                    ba = da as f64 - la as f64;
                    bb = db as f64 - lb as f64;
                    if lp_on {
                        let ma0 = self.band_lp.process(ba as f32, 0);
                        let ma = self.band_lp2.process(ma0, 0);
                        let mb0 = self.band_lp.process(bb as f32, 1);
                        let mb = self.band_lp2.process(mb0, 1);
                        let ta0 = self.top_hp.process(ba as f32, 0);
                        let ta = self.top_hp2.process(ta0, 0);
                        let tb0 = self.top_hp.process(bb as f32, 1);
                        let tb = self.top_hp2.process(tb0, 1);
                        pa = la as f64 + ma as f64 + ta as f64;
                        pb = lb as f64 + mb as f64 + tb as f64;
                        ba = ma as f64;
                        bb = mb as f64;
                    }
                }
                let (mut oa, mut ob) = (0.0, 0.0);
                pl.delta(ga as f64, gb as f64, ba, bb, &mut oa, &mut ob);
                if over {
                    // the change goes to the high rate as a band with a unit gain
                    self.band_buf[0][i] = oa as f32;
                    self.band_buf[1][i] = ob as f32;
                    self.gain_buf[0][i] = 1.0;
                    self.gain_buf[1][i] = 1.0;
                    l[i] = pa as f32;
                    r[i] = pb as f32;
                } else {
                    l[i] = (pa + oa) as f32;
                    r[i] = (pb + ob) as f32;
                }
            } else if over {
                // output = input + band × (gain − 1)
                let mut ba = da;
                let mut bb = db;
                if !wide {
                    let la = self.split.process(da, 0);
                    let lb = self.split.process(db, 1);
                    ba = da - la;
                    bb = db - lb;
                    if lp_on {
                        let b0 = self.band_lp.process(ba, 0);
                        ba = self.band_lp2.process(b0, 0);
                        let b1 = self.band_lp.process(bb, 1);
                        bb = self.band_lp2.process(b1, 1);
                        // (kept running: switching back stays smooth)
                        let t0 = self.top_hp.process(da - la, 0);
                        self.top_hp2.process(t0, 0);
                        let t1 = self.top_hp.process(db - lb, 1);
                        self.top_hp2.process(t1, 1);
                    }
                }
                self.band_buf[0][i] = ba;
                self.band_buf[1][i] = bb;
                self.gain_buf[0][i] = ga - 1.0;
                self.gain_buf[1][i] = gb - 1.0;
                l[i] = da;
                r[i] = db;
            } else if wide {
                l[i] = da * ga;
                r[i] = db * gb;
            } else if !lp_on {
                // complementary split: low = 2nd-order low-pass, high = input − low
                let la = self.split.process(da, 0);
                let lb = self.split.process(db, 1);
                l[i] = la + (da - la) * ga;
                r[i] = lb + (db - lb) * gb;
            } else {
                // only the band between the two handles is turned down; above the low-pass it passes
                let la = self.split.process(da, 0);
                let lb = self.split.process(db, 1);
                let ha = da - la;
                let hb = db - lb;
                let ma0 = self.band_lp.process(ha, 0);
                let ma = self.band_lp2.process(ma0, 0);
                let mb0 = self.band_lp.process(hb, 1);
                let mb = self.band_lp2.process(mb0, 1);
                let ta0 = self.top_hp.process(ha, 0);
                let ta = self.top_hp2.process(ta0, 0);
                let tb0 = self.top_hp.process(hb, 1);
                let tb = self.top_hp2.process(tb0, 1);
                l[i] = la + ma * ga + ta;
                r[i] = lb + mb * gb + tb;
            }
            l[i] *= out;
            r[i] *= out;
        }
        if over {
            let m = n * self.os_factor as usize;
            for c in 0..2 {
                if listening {
                    let identity = |v: f32| v;
                    if c == 0 {
                        self.os[c].process(&mut l[..n], n, identity);
                    } else {
                        self.os[c].process(&mut r[..n], n, identity);
                    }
                    continue;
                }
                let mut k = 0usize;
                let mut j = 0usize;
                {
                    let ub = &mut self.up_band[c];
                    self.os_band[c].process(&mut self.band_buf[c][..n], n, |v| {
                        ub[k.min(m - 1)] = v;
                        k += 1;
                        0.0
                    });
                }
                {
                    let ug = &mut self.up_gain[c];
                    self.os_gain[c].process(&mut self.gain_buf[c][..n], n, |v| {
                        ug[j.min(m - 1)] = v;
                        j += 1;
                        0.0
                    });
                }
                let mut q = 0usize;
                let ub = &self.up_band[c];
                let ug = &self.up_gain[c];
                if c == 0 {
                    self.os[c].process(&mut l[..n], n, |v| {
                        let at = q.min(m - 1);
                        q += 1;
                        v + ub[at] * ug[at] * out
                    });
                } else {
                    self.os[c].process(&mut r[..n], n, |v| {
                        let at = q.min(m - 1);
                        q += 1;
                        v + ub[at] * ug[at] * out
                    });
                }
            }
        }
        self.meters.set(max_gr as f32, 0.0, in_peak, Meters::peak(l, r, n));
        self.meters.set_detector(gain_to_db(max_det) as f32);
        self.sc_present = false;
    }
}

impl Effect for Hush {
    fn prepare(&mut self, rate: f64) {
        self.sr = rate;
        self.set_delay(self.primed_ms);
        self.classic_engine.prepare(rate);
        self.vocal_engine.prepare(rate);
        self.ess_engine.prepare(rate);
        self.reset();
    }

    fn reset(&mut self) {
        self.delay.reset();
        self.sc_delay.reset();
        self.classic_engine.reset();
        self.vocal_engine.reset();
        self.ess_engine.reset();
        self.detect.reset();
        self.detect_lp.reset();
        self.listen_f.reset();
        self.listen_lp.reset();
        self.split.reset();
        self.band_lp.reset();
        self.band_lp2.reset();
        self.top_hp.reset();
        self.top_hp2.reset();
        self.env = 0.0;
        self.gr = 0.0;
        self.env_ch = [0.0; 2];
        self.gr_ch = [0.0; 2];
        self.full_env = 0.0;
        self.air_shelf.reset();
        for d in &mut self.dry_line {
            d.fill(0.0);
        }
        self.dry_pos = 0;
        for o in &mut self.os {
            o.reset();
        }
        for o in &mut self.os_band {
            o.reset();
        }
        for o in &mut self.os_gain {
            o.reset();
        }
    }

    fn latency_samples(&self) -> i32 {
        if self.ess_on {
            return self.ess_engine.latency() as i32;
        }
        if self.vocal_on {
            return self.vocal_engine.latency_samples();
        }
        if self.classic_on {
            return 0;
        }
        self.delay.len as i32 + if self.os_factor > 1 { Oversampler::latency() } else { 0 }
    }

    fn control_output(&self, k: usize) -> f32 {
        self.meters.read(k)
    }

    fn set_sidechain(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
        match (left, right) {
            (Some(l), Some(r)) => {
                self.sc_l.clear();
                self.sc_l.extend_from_slice(l);
                self.sc_r.clear();
                self.sc_r.extend_from_slice(r);
                self.sc_present = true;
            }
            _ => self.sc_present = false,
        }
        self.sc_offset = 0;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        if p[param::ESS_LAW] >= 0.5 {
            // the Renaissance de-esser law
            self.ess_on = true;
            let st = EssSettings {
                threshold_db: -80.0 * (p[param::ESS_THRESHOLD] as f64).clamp(0.0, 1.0),
                range_db: -48.0 * (p[param::ESS_RANGE] as f64).clamp(0.0, 1.0),
                freq_hz: 2000.0 + 14000.0 * (p[param::ESS_FREQ] as f64).clamp(0.0, 1.0),
                band_pass: p[param::ESS_BAND_PASS] >= 0.5,
                wide_band: p[param::ESS_WIDE_BAND] >= 0.5,
                ..EssSettings::default()
            };
            let in_peak = Meters::peak(l, r, n);
            self.ess_engine.process(l, r, n, &st);
            self.meters.set(self.ess_engine.reduction_db(), 0.0, in_peak, Meters::peak(l, r, n));
            return;
        }
        self.ess_on = false;
        if n > MAX_BLOCK {
            // the oversampled path works on blocks of at most MAX_BLOCK samples
            let mut off = 0;
            while off < n {
                self.sc_offset = off;
                let m = MAX_BLOCK.min(n - off);
                self.process_block(&mut l[off..off + m], &mut r[off..off + m], m, p);
                off += MAX_BLOCK;
            }
            self.sc_offset = 0;
            self.sc_present = false;
            return;
        }
        self.process_block(l, r, n, p);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make() -> Box<dyn Effect> {
    Box::new(Hush::new())
}

pub fn make_with_params(p: &EffectParams) -> Box<dyn Effect> {
    Box::new(Hush::with_params(p))
}

pub fn info() -> EffectInfo {
    const NAMES: [&str; COUNT] = [
        "Frequency", "Threshold", "Range", "Wideband", "Band detector", "Listen", "Lookahead", "Release", "Output", "Voicing", "Allround",
        "Low-pass freq.", "Lookahead time", "Stereo link", "Link mid", "External SC", "Input", "Display", "Oversampling", "Vocal voicing",
        "Input pan", "Output pan", "Range law", "Link only", "Link only side", "Air", "Mix",
    ];
    const DEFAULTS: [f32; COUNT] = [
        0.4786, 0.5, 0.5, 0.0, 0.0, 0.0, 1.0, 0.56, 0.5, 0.0, 0.0, 1.0, 2.0 / 15.0, 1.0, 0.0, 0.0, 0.5, 1.0, 0.0, 0.0, 0.5, 0.5, 1.0, 0.0, 0.0,
        0.0, 1.0,
    ];
    EffectInfo { name: "Hush De-esser", params: (0..COUNT).map(|i| EffectParamInfo { name: NAMES[i], default_value: DEFAULTS[i] }).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> EffectParams {
        let mut p: EffectParams = [0.0; crate::effects::MAX_EFFECT_PARAMS];
        for (i, inf) in info().params.iter().enumerate() {
            p[i] = inf.default_value;
        }
        p
    }

    #[test]
    fn law_ranges() {
        assert!((hz(0.0) - 2000.0).abs() < 1e-9);
        assert!((hz(1.0) - 16000.0).abs() < 1e-6);
        assert!((threshold_db(0.0) + 60.0).abs() < 1e-9);
        assert!((range_db(1.0) - 24.0).abs() < 1e-9);
        assert!((lookahead_time_ms(2.0 / 15.0) - 2.0).abs() < 1e-9);
        assert!((level_db(0.5, true)).abs() < 1e-9);
        assert_eq!(level_db(0.0, true), -200.0);
        assert!((level_value(0.0, true) - 0.5).abs() < 1e-6);
        assert_eq!(oversampling_of(0.0), 1);
        assert_eq!(oversampling_of(1.0), 8);
        // the 2 … 20 kHz extended high-pass round trips
        assert!((hp_hz(hp_value(6020.0, true), true) - 6020.0).abs() < 1e-3);
    }

    #[test]
    fn own_engine_reduces_sibilance() {
        let mut p = defaults();
        p[param::THRESHOLD] = 20.0 / 60.0; // −40 dBFS
        p[param::RANGE] = 0.5;
        p[param::FREQUENCY] = 0.5 * ((2.0f64).ln() / (8.0f64).ln()) as f32; // 2.83 kHz split
        let n = 44100;
        let mut l: Vec<f32> = (0..n).map(|i| {
            (0.3 * (2.0 * std::f64::consts::PI * 300.0 * i as f64 / 44100.0).sin()
                + 0.3 * (2.0 * std::f64::consts::PI * 7000.0 * i as f64 / 44100.0).sin()) as f32
        })
        .collect();
        let mut r = l.clone();
        let mut fx = make();
        fx.prepare(44100.0);
        for at in (0..n).step_by(512) {
            let m = 512.min(n - at);
            fx.process(&mut l[at..at + m], &mut r[at..at + m], m, &p, 120.0);
        }
        assert!(fx.control_output(0) > 0.0);
        assert!(l.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn classic_and_vocal_voicings_run() {
        for voicing in [param::VOICING, param::VOCAL_VOICING] {
            let mut p = defaults();
            p[voicing] = 1.0;
            let n = 24000;
            let mut l = vec![0.0f32; n];
            let mut r = vec![0.0f32; n];
            l[100] = 1.0;
            r[100] = 1.0;
            let mut fx = make();
            fx.prepare(48000.0);
            fx.process(&mut l, &mut r, n, &p, 120.0);
            assert!(l.iter().all(|v| v.is_finite()));
        }
    }
}
