//! Port of the Shell Channel of `src/core/StripSuite.inc` (included by `MixSuite.cpp`): LYNX's own
//! drum channel strip. Gate, transient shaper, low / high enhancers, listen-mic compressor, output
//! mix / gain and the 120 module orders. The reference (SSL Native Drumstrip) was measured
//! black-box; every law is LYNX's own fit.

use std::any::Any;

use crate::biquad::Biquad;
use crate::effects::{Effect, EffectParams};
use crate::mixsuite::{coef, db_to_gain, gain_to_db, lin, log_map, on, Meters, PI};

// ---- Shell parameters (MixSuite.h shell::Param) -------------------------------------------------
pub const S_INPUT: usize = 0;
pub const S_GATE_ON: usize = 1;
pub const S_GATE_ATTACK: usize = 2;
pub const S_GATE_HOLD: usize = 3;
pub const S_GATE_RELEASE: usize = 4;
pub const S_GATE_OPEN: usize = 5;
pub const S_GATE_CLOSE: usize = 6;
pub const S_GATE_RANGE: usize = 7;
pub const S_TS_GAIN: usize = 8;
pub const S_TS_SPEED: usize = 9;
pub const S_TS_AMOUNT: usize = 10;
pub const S_TS_ON: usize = 11;
pub const S_TS_INVERT: usize = 12;
pub const S_TS_LISTEN: usize = 13;
pub const S_HF_ON: usize = 14;
pub const S_HF_FREQ: usize = 15;
pub const S_HF_DRIVE: usize = 16;
pub const S_HF_AMOUNT: usize = 17;
pub const S_LF_ON: usize = 18;
pub const S_LF_FREQ: usize = 19;
pub const S_LF_DRIVE: usize = 20;
pub const S_LF_AMOUNT: usize = 21;
pub const S_LMC_ON: usize = 22;
pub const S_LMC_NARROW: usize = 23;
pub const S_LMC_COMP: usize = 24;
pub const S_LMC_MAKEUP: usize = 25;
pub const S_LMC_MIX: usize = 26;
pub const S_OUTPUT: usize = 27;
pub const S_OUTPUT_MIX: usize = 28;
pub const S_PROCESS_ORDER: usize = 29;
pub const S_PARAMS: usize = 30;

pub const MODULES: usize = 5;
pub const M_GATE: usize = 0;
pub const M_SHAPER: usize = 1;
pub const M_LOW_ENHANCER: usize = 2;
pub const M_HIGH_ENHANCER: usize = 3;
pub const M_LISTEN_MIC: usize = 4;

pub fn gain_db(v: f32) -> f64 {
    lin(v, -20.0, 20.0)
}
pub fn attack_s(v: f32) -> f64 {
    lin(v, 0.0, 0.1)
}
pub fn hold_ms(v: f32) -> f64 {
    lin(v, 0.0, 4000.0)
}
pub fn release_s(v: f32) -> f64 {
    log_map(v, 0.01, 1.0)
}
pub fn threshold_db(v: f32) -> f64 {
    lin(v, -30.0, 0.0)
}
pub fn range_db(v: f32) -> f64 {
    lin(v, 0.0, 80.0)
}
pub fn hf_hz(v: f32) -> f64 {
    log_map(v, 2000.0, 20000.0)
}
pub fn lf_hz(v: f32) -> f64 {
    log_map(v, 20.0, 250.0)
}
pub fn drive_steps(v: f32) -> f64 {
    lin(v, 0.0, 10.0)
}
pub fn order_index(v: f32) -> i32 {
    (v.clamp(0.0, 1.0) * 119.0).round().clamp(0.0, 119.0) as i32
}
pub fn order_value(index: i32) -> f32 {
    index.clamp(0, 119) as f32 / 119.0
}
/// The five modules in processing order (0 = the default order, 119 = reversed).
pub fn order_of(index: i32) -> [usize; MODULES] {
    let mut left = [M_GATE, M_SHAPER, M_LOW_ENHANCER, M_HIGH_ENHANCER, M_LISTEN_MIC];
    let mut out = [0usize; MODULES];
    let mut n = MODULES as i32;
    let mut rest = index.clamp(0, 119);
    let mut fact = 24;
    for i in 0..MODULES {
        let k = if fact > 0 { rest / fact } else { 0 } as usize;
        out[i] = left[k];
        for j in k..(n as usize - 1) {
            left[j] = left[j + 1];
        }
        n -= 1;
        rest -= k as i32 * fact;
        fact = if n > 1 { fact / n } else { 0 };
    }
    out
}
pub fn index_of(order: &[usize; MODULES]) -> i32 {
    let mut left = [M_GATE, M_SHAPER, M_LOW_ENHANCER, M_HIGH_ENHANCER, M_LISTEN_MIC];
    let mut n = MODULES as i32;
    let mut index = 0;
    let mut fact = 24;
    for i in 0..MODULES {
        let mut k = 0usize;
        while k < n as usize && left[k] != order[i] {
            k += 1;
        }
        if k == n as usize {
            return 0;
        }
        index += k as i32 * fact;
        for j in k..(n as usize - 1) {
            left[j] = left[j + 1];
        }
        n -= 1;
        fact = if n > 1 { fact / n } else { 0 };
    }
    index
}
pub fn module_name(module: i32) -> &'static str {
    const NAMES: [&str; MODULES] = ["Gate", "Transient shaper", "Low freq enhancer", "High freq enhancer", "Listen mic compressor"];
    NAMES[module.clamp(0, MODULES as i32 - 1) as usize]
}
pub fn order_text(index: i32) -> String {
    const SHORT: [&str; MODULES] = ["Gate", "TS", "LF", "HF", "LMC"];
    let mut s = String::new();
    for m in order_of(index) {
        if !s.is_empty() {
            s.push_str(" > ");
        }
        s.push_str(SHORT[m]);
    }
    s
}
pub fn threshold_value(db: f64) -> f32 {
    lin_v(db, -30.0, 0.0)
}
pub fn release_value(s: f64) -> f32 {
    log_v(s, 0.01, 1.0)
}
pub fn hf_value(hz: f64) -> f32 {
    log_v(hz, 2000.0, 20000.0)
}
pub fn lf_value(hz: f64) -> f32 {
    log_v(hz, 20.0, 250.0)
}
pub fn latency_samples(sample_rate: f64) -> i32 {
    (199.0 * sample_rate / 48000.0).round() as i32
}
fn lin_v(x: f64, lo: f64, hi: f64) -> f32 {
    ((x - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
}
fn log_v(x: f64, lo: f64, hi: f64) -> f32 {
    ((x.max(1e-9) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0) as f32
}
fn first_order_high_pass(b: &mut Biquad, sr: f64, hz: f64) {
    let k = (PI * hz.min(sr * 0.45) / sr).tan();
    b.set(1.0 / (1.0 + k), -1.0 / (1.0 + k), 0.0, 1.0, (k - 1.0) / (k + 1.0), 0.0);
}
fn first_order_low_pass(b: &mut Biquad, sr: f64, hz: f64) {
    let k = (PI * hz.min(sr * 0.45) / sr).tan();
    b.set(k / (1.0 + k), k / (1.0 + k), 0.0, 1.0, (k - 1.0) / (k + 1.0), 0.0);
}

const RING_SIZE: usize = 2048;
const MAX_BLOCK: usize = 256;

pub struct ShellChannel {
    sr: f64,
    in_line: [[f32; RING_SIZE]; 2],
    pos: i32,
    gate_env: f64,
    gate_gain: f64,
    gate_open: bool,
    hold_left: i32,
    ef: f64,
    es: f64,
    lmc_gr: f64,
    lmc_peak_gr: f32,
    lf_k: f64,
    hf_k: f64,
    lf1: Biquad,
    lf2: Biquad,
    lf3: Biquad,
    hf1: Biquad,
    hf2: Biquad,
    nb_hp: Biquad,
    nb_lp: Biquad,
    last: [f32; 6],
    designed: bool,
    gate_gr_db: f32,
    shaper_lift: f32,
    meters: Meters,
    sides: [f32; 4],
}

impl Default for ShellChannel {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellChannel {
    pub fn new() -> Self {
        Self {
            sr: 44100.0,
            in_line: [[0.0; RING_SIZE]; 2],
            pos: 0,
            gate_env: 0.0,
            gate_gain: 1.0,
            gate_open: false,
            hold_left: 0,
            ef: 0.0,
            es: 0.0,
            lmc_gr: 0.0,
            lmc_peak_gr: 0.0,
            lf_k: 0.0,
            hf_k: 0.0,
            lf1: Biquad::new(),
            lf2: Biquad::new(),
            lf3: Biquad::new(),
            hf1: Biquad::new(),
            hf2: Biquad::new(),
            nb_hp: Biquad::new(),
            nb_lp: Biquad::new(),
            last: [0.0; 6],
            designed: false,
            gate_gr_db: 0.0,
            shaper_lift: 0.0,
            meters: Meters::new(),
            sides: [0.0; 4],
        }
    }

    pub fn prepare(&mut self, rate: f64) {
        self.sr = rate;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.in_line = [[0.0; RING_SIZE]; 2];
        self.pos = 0;
        self.gate_env = 0.0;
        self.gate_gain = 1.0;
        self.gate_open = false;
        self.hold_left = 0;
        self.ef = 0.0;
        self.es = 0.0;
        self.lmc_gr = 0.0;
        for b in [&mut self.lf1, &mut self.lf2, &mut self.lf3, &mut self.hf1, &mut self.hf2, &mut self.nb_hp, &mut self.nb_lp] {
            b.reset();
        }
        self.designed = false;
    }

    pub fn latency_samples(&self) -> i32 {
        latency_samples(self.sr)
    }

    pub fn control_output(&self, k: usize) -> f32 {
        if (4..8).contains(&k) {
            return self.sides[k - 4];
        }
        if k == 0 {
            return self.shaper_lift;
        }
        if k == 1 {
            return (self.gate_gr_db / 80.0).clamp(0.0, 1.0);
        }
        self.meters.read(k)
    }

    fn design(&mut self, p: &EffectParams) {
        let now = [p[S_LF_FREQ], p[S_LF_DRIVE], p[S_HF_FREQ], p[S_HF_DRIVE], p[S_LMC_NARROW], 0.0];
        if self.designed && now == self.last {
            return;
        }
        self.designed = true;
        self.last = now;
        let lfd = drive_steps(p[S_LF_DRIVE]);
        self.lf_k = if lfd <= 5.0 { 1.3 * lfd } else { 6.5 + 0.17 * (lfd - 5.0) };
        let lfc = 0.72 * lf_hz(p[S_LF_FREQ]);
        self.lf1.filter(self.sr, 0, lfc, 0.5176);
        self.lf2.filter(self.sr, 0, lfc, 0.7071);
        self.lf3.filter(self.sr, 0, lfc, 1.9319);
        let hfd = drive_steps(p[S_HF_DRIVE]);
        let mut hfc = hf_hz(p[S_HF_FREQ]) * if hfd > 5.0 { (5.0 / hfd).cbrt() } else { 1.0 };
        self.hf_k = if hfd <= 5.0 { 0.82 * hfd } else { 4.1 + 0.02 * (hfd - 5.0) };
        if let cap = self.sr * 0.45 {
            if hfc > cap {
                self.hf_k *= (cap / hfc).powi(3);
                hfc = cap;
            }
        }
        first_order_high_pass(&mut self.hf1, self.sr, hfc);
        self.hf2.filter(self.sr, 1, hfc, 1.0);
        first_order_high_pass(&mut self.nb_hp, self.sr, 300.0);
        first_order_low_pass(&mut self.nb_lp, self.sr, 8000.0);
    }

    fn run_gate(&mut self, a: &mut [f32], b: &mut [f32], n: usize, p: &EffectParams) {
        let open_db = threshold_db(p[S_GATE_OPEN]);
        let close_db = open_db.min(threshold_db(p[S_GATE_CLOSE]));
        let floor = db_to_gain(-range_db(p[S_GATE_RANGE]));
        let fall = coef(0.005, self.sr);
        let atk = coef(attack_s(p[S_GATE_ATTACK]) * 0.03, self.sr);
        let rel_step = (1.0 - floor) / (release_s(p[S_GATE_RELEASE]) * self.sr).max(1.0);
        let hold = (hold_ms(p[S_GATE_HOLD]) * 0.001 * self.sr) as i32;
        let open_lin = db_to_gain(open_db);
        let close_lin = db_to_gain(close_db);
        for i in 0..n {
            let x = (a[i].abs().max(b[i].abs())) as f64;
            self.gate_env = if x > self.gate_env { x } else { fall * self.gate_env };
            if self.gate_env >= open_lin {
                self.gate_open = true;
                self.hold_left = hold;
            } else if self.gate_env < close_lin && self.gate_open {
                if self.hold_left > 0 {
                    self.hold_left -= 1;
                } else {
                    self.gate_open = false;
                }
            }
            if self.gate_open {
                self.gate_gain = atk * self.gate_gain + (1.0 - atk);
            } else {
                self.gate_gain = floor.max(self.gate_gain - rel_step);
            }
            a[i] *= self.gate_gain as f32;
            b[i] *= self.gate_gain as f32;
        }
        self.gate_gr_db = -gain_to_db(self.gate_gain) as f32;
    }

    fn run_shaper(&mut self, a: &mut [f32], b: &mut [f32], n: usize, p: &EffectParams) {
        let speed = p[S_TS_SPEED].clamp(0.0, 1.0) as f64;
        let g = gain_db(p[S_TS_GAIN]);
        let depth = (2.435 - 0.838 * speed - 0.772 * speed * speed).max(0.0) * (1.0 + 0.0258 * g);
        let eps = db_to_gain(-8.0 - 0.48 * g);
        let a_f = 1.0 - (-1.0 / (0.136e-3 * self.sr)).exp();
        let a_s = 1.0 - (-1.0 / (121.6e-3 * (81.5f64 / 121.6).powf(speed) * self.sr)).exp();
        let rel = (-1.0 / (38.3e-3 * self.sr)).exp();
        let amount = p[S_TS_AMOUNT].clamp(0.0, 1.0) as f64;
        let sign = if on(p[S_TS_INVERT]) { -1.0 } else { 1.0 };
        let listen = on(p[S_TS_LISTEN]);
        let mut max_lift = 0.0f64;
        for i in 0..n {
            let x = (a[i].abs().max(b[i].abs())) as f64;
            self.ef = if x > self.ef { self.ef + (x - self.ef) * a_f } else { self.ef * rel };
            self.es = if x > self.es { self.es + (x - self.es) * a_s } else { self.es * rel };
            let lift_db = depth * (20.0 * ((self.ef + eps) / (self.es + eps)).log10() - 1.1).max(0.0);
            max_lift = max_lift.max(lift_db);
            let change = sign * amount * (db_to_gain(lift_db) - 1.0);
            let gain = (if listen { change } else { 1.0 + change }) as f32;
            a[i] *= gain;
            b[i] *= gain;
        }
        self.shaper_lift = (max_lift / 20.0).clamp(0.0, 1.0) as f32;
    }

    fn run_enhancer(&mut self, a: &mut [f32], b: &mut [f32], n: usize, k: f64, low: bool) {
        for i in 0..n {
            let (mut u, mut v) = (a[i], b[i]);
            if low {
                u = self.lf3.process(self.lf2.process(self.lf1.process(u, 0), 0), 0);
                v = self.lf3.process(self.lf2.process(self.lf1.process(v, 1), 1), 1);
            } else {
                u = self.hf2.process(self.hf1.process(u, 0), 0);
                v = self.hf2.process(self.hf1.process(v, 1), 1);
            }
            a[i] += k as f32 * u;
            b[i] += k as f32 * v;
        }
    }

    fn run_listen_mic(&mut self, a: &mut [f32], b: &mut [f32], n: usize, p: &EffectParams) {
        let thr = -7.4 - 40.0 * p[S_LMC_COMP].clamp(0.0, 1.0) as f64;
        let slope = 1.0 - 1.0 / 4.41;
        let att = coef(0.26e-3, self.sr);
        let rel = coef(11.3e-3, self.sr);
        let makeup = db_to_gain(gain_db(p[S_LMC_MAKEUP]));
        let mix = p[S_LMC_MIX].clamp(0.0, 1.0) as f64;
        let narrow = on(p[S_LMC_NARROW]);
        for i in 0..n {
            let (mut u, mut v) = (a[i] as f64, b[i] as f64);
            if narrow {
                u = self.nb_lp.process(self.nb_hp.process(u as f32, 0), 0) as f64;
                v = self.nb_lp.process(self.nb_hp.process(v as f32, 1), 1) as f64;
            }
            let lvl = gain_to_db(u.abs().max(v.abs()));
            let want = ((lvl - thr) * slope).max(0.0);
            self.lmc_gr = if want > self.lmc_gr { att * self.lmc_gr + (1.0 - att) * want } else { rel * self.lmc_gr + (1.0 - rel) * want };
            self.lmc_peak_gr = self.lmc_peak_gr.max(self.lmc_gr as f32);
            let g = db_to_gain(-self.lmc_gr) * makeup;
            a[i] = (mix * u * g + (1.0 - mix) * a[i] as f64) as f32;
            b[i] = (mix * v * g + (1.0 - mix) * b[i] as f64) as f32;
        }
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
        self.design(p);
        let in_gain = db_to_gain(gain_db(p[S_INPUT])) as f32;
        let lat = latency_samples(self.sr) as usize;
        for i in 0..n {
            let w = (self.pos as usize + i) & (RING_SIZE - 1);
            self.in_line[0][w] = l[i] * in_gain;
            self.in_line[1][w] = r[i] * in_gain;
            let rd = (self.pos as usize + i + RING_SIZE - lat) & (RING_SIZE - 1);
            l[i] = self.in_line[0][rd];
            r[i] = self.in_line[1][rd];
        }
        self.pos = (self.pos + n as i32) & (RING_SIZE as i32 - 1);
        let in_peak = Meters::peak(l, r, n);
        self.sides[0] = Meters::peak(l, l, n);
        self.sides[1] = Meters::peak(r, r, n);
        let mut start = 0usize;
        while start < n {
            let m = MAX_BLOCK.min(n - start);
            let a = &mut l[start..start + m];
            let b = &mut r[start..start + m];
            let dry_l: Vec<f32> = a.to_vec();
            let dry_r: Vec<f32> = b.to_vec();
            for module in order_of(order_index(p[S_PROCESS_ORDER])) {
                match module {
                    M_GATE => {
                        if on(p[S_GATE_ON]) {
                            self.run_gate(a, b, m, p);
                        } else {
                            self.gate_gr_db = 0.0;
                        }
                    }
                    M_SHAPER => {
                        if on(p[S_TS_ON]) {
                            self.run_shaper(a, b, m, p);
                        }
                    }
                    M_LOW_ENHANCER => {
                        if on(p[S_LF_ON]) && self.lf_k > 0.0 {
                            let k = self.lf_k * p[S_LF_AMOUNT] as f64;
                            self.run_enhancer(a, b, m, k, true);
                        }
                    }
                    M_HIGH_ENHANCER => {
                        if on(p[S_HF_ON]) && self.hf_k > 0.0 {
                            let k = -self.hf_k * p[S_HF_AMOUNT] as f64;
                            self.run_enhancer(a, b, m, k, false);
                        }
                    }
                    M_LISTEN_MIC => {
                        if on(p[S_LMC_ON]) {
                            self.run_listen_mic(a, b, m, p);
                        }
                    }
                    _ => {}
                }
            }
            let mix = p[S_OUTPUT_MIX].clamp(0.0, 1.0);
            let out_gain = db_to_gain(gain_db(p[S_OUTPUT])) as f32;
            for i in 0..m {
                a[i] = (mix * a[i] + (1.0 - mix) * dry_l[i]) * out_gain;
                b[i] = (mix * b[i] + (1.0 - mix) * dry_r[i]) * out_gain;
            }
            start += m;
        }
        self.meters.set(self.lmc_peak_gr, 0.0, in_peak, Meters::peak(l, r, n));
        self.lmc_peak_gr = 0.0;
        self.sides[2] = Meters::peak(l, l, n);
        self.sides[3] = Meters::peak(r, r, n);
    }
}

impl Effect for ShellChannel {
    fn prepare(&mut self, sample_rate: f64) {
        ShellChannel::prepare(self, sample_rate);
    }
    fn reset(&mut self) {
        ShellChannel::reset(self);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let n = n.min(left.len()).min(right.len());
        ShellChannel::process(self, left, right, n, params);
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

pub fn make_shell() -> ShellChannel {
    ShellChannel::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> EffectParams {
        let mut p = [0.0f32; 192];
        let d: [f32; S_PARAMS] = [
            0.5, 0.0, 0.5, 0.0, 0.494949, 0.5, 0.2, 1.0, 0.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.493109, 0.5, 0.0,
            0.0, 0.496001, 0.5, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 0.5, 1.0, 0.0,
        ];
        p[..S_PARAMS].copy_from_slice(&d);
        p
    }

    fn params() -> EffectParams {
        let mut p = defaults();
        p[S_GATE_ON] = 1.0;
        p[S_GATE_OPEN] = 0.6;
        p[S_GATE_CLOSE] = 0.3;
        p[S_GATE_RANGE] = 0.7;
        p[S_GATE_ATTACK] = 0.4;
        p[S_GATE_HOLD] = 0.2;
        p[S_GATE_RELEASE] = 0.5;
        p[S_TS_ON] = 1.0;
        p[S_TS_GAIN] = 0.6;
        p[S_TS_SPEED] = 0.4;
        p[S_TS_AMOUNT] = 0.5;
        p[S_HF_ON] = 1.0;
        p[S_HF_AMOUNT] = 0.4;
        p[S_HF_FREQ] = 0.5;
        p[S_HF_DRIVE] = 0.6;
        p[S_LF_ON] = 1.0;
        p[S_LF_AMOUNT] = 0.5;
        p[S_LF_FREQ] = 0.5;
        p[S_LF_DRIVE] = 0.7;
        p[S_LMC_ON] = 1.0;
        p[S_LMC_COMP] = 0.5;
        p[S_LMC_MAKEUP] = 0.6;
        p[S_LMC_MIX] = 0.8;
        p[S_LMC_NARROW] = 1.0;
        p[S_OUTPUT] = 0.4;
        p[S_OUTPUT_MIX] = 0.9;
        p[S_PROCESS_ORDER] = 0.3;
        p
    }

    // Reference: the C++ Shell Channel (StripSuite.inc), same parameters and input.
    #[test]
    fn engine_goldens() {
        let mut fx = ShellChannel::new();
        let p = params();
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
            (100usize, 0.0f32, 0.0f32),
            (500, 0.129496917, -0.151070833),
            (1000, 0.15226008, 0.174935445),
            (1500, 0.138069928, -0.173987046),
            (2047, -0.1904383, -0.124984726),
        ] {
            assert!((l[i] - gl).abs() <= 2e-5, "frame {i} L: {} vs {gl}", l[i]);
            assert!((r[i] - gr).abs() <= 2e-5, "frame {i} R: {} vs {gr}", r[i]);
        }
    }

    #[test]
    fn order_permutations() {
        let first = order_of(0);
        assert_eq!(first, [M_GATE, M_SHAPER, M_LOW_ENHANCER, M_HIGH_ENHANCER, M_LISTEN_MIC]);
        assert_eq!(index_of(&first), 0);
        let reversed = order_of(119);
        assert_eq!(reversed, [M_LISTEN_MIC, M_HIGH_ENHANCER, M_LOW_ENHANCER, M_SHAPER, M_GATE]);
        assert_eq!(index_of(&reversed), 119);
        let mut seen = [false; 120];
        for i in 0..120 {
            seen[index_of(&order_of(i)) as usize] = true;
        }
        assert!(seen.iter().all(|v| *v));
        assert_eq!(module_name(2), "Low freq enhancer");
        assert_eq!(order_text(0), "Gate > TS > LF > HF > LMC");
    }

    #[test]
    fn parameter_laws() {
        assert_eq!(latency_samples(48000.0), 199);
        assert!((gain_db(0.5)).abs() < 1e-12);
        assert!((threshold_db(0.5) + 15.0).abs() < 1e-6);
        assert!((hf_value(hf_hz(0.5)) - 0.5).abs() < 1e-5);
        assert!((lf_value(lf_hz(0.5)) - 0.5).abs() < 1e-5);
        assert_eq!(order_index(0.5), 60);
        assert!((order_value(60) - 60.0 / 119.0).abs() < 1e-7);
    }
}
