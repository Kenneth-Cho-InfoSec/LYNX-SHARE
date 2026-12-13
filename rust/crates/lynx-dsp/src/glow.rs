//! Port of the Glow Leveler section of `src/core/MixSuite.{h,cpp}`: the optical leveler
//! (program-dependent attack / two-stage release of an electro-optical cell, peak reduction,
//! gain, compress / limit), with its own engine and the measured "Opto classic" voicing from
//! `voicematch::opto`.

use crate::biquad::Biquad;
use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};
use crate::mixsuite::{coef, db_to_gain, gain_to_db, lin, on, Meters, PI};
use crate::voicematch::opto;
use std::any::Any;

pub const COUNT: usize = 15;

pub mod param {
    pub const PEAK_REDUCTION: usize = 0;
    pub const GAIN: usize = 1;
    pub const MODE: usize = 2;
    pub const EMPHASIS: usize = 3;
    pub const MIX: usize = 4;
    pub const TRIM: usize = 5;
    pub const AUTO_MAKEUP: usize = 6;
    pub const VOICING: usize = 7;
    pub const OPTO_LAW: usize = 8;
    pub const ANALOG: usize = 9;
    pub const RELEASE_LAW: usize = 10;
    pub const MAKEUP_REF: usize = 11;
    pub const VU_DISPLAY: usize = 12;
    pub const OPTO_MEMORY: usize = 13;
    pub const SC_WEIGHTING: usize = 14;
    pub const COUNT: usize = 15;
    /// hidden (saved while non-zero): the Opto classic voicing's cell law
    pub const CELL_LAW: usize = 15;
}

pub fn gain_db(v: f32) -> f64 {
    lin(v, 0.0, 30.0)
}
pub fn sidechain_db(v: f32) -> f64 {
    lin(v, -20.0, 40.0)
}
pub fn classic(p: &EffectParams) -> bool {
    on(p[param::VOICING])
}
pub fn trim_db(v: f32) -> f64 {
    lin(v, -18.0, 18.0)
}
pub fn analog_hz(v: f32) -> i32 {
    if v < 0.25 { 0 } else if v < 0.75 { 50 } else { 60 }
}
pub fn vu_mode_of(v: f32) -> i32 {
    if v < 0.25 { 0 } else if v < 0.75 { 1 } else { 2 }
}

pub fn linked_edit(p: &EffectParams, param: usize, value: f32) -> Vec<(usize, f32)> {
    let mut edits = vec![(param, value)];
    if param != param::AUTO_MAKEUP || !classic(p) || !on(p[param::OPTO_LAW]) || on(value) == on(p[param::AUTO_MAKEUP]) {
        return edits;
    }
    let pr = 100.0 * (p[param::PEAK_REDUCTION] as f64).clamp(0.0, 1.0);
    if on(value) {
        // switched on: the dial as it is now is the reference
        edits.push((param::MAKEUP_REF, p[param::PEAK_REDUCTION]));
    } else {
        // switched off: the trial keeps the make-up; LYNX moves the Gain dial by as much
        let rf = 100.0 * (p[param::MAKEUP_REF] as f64).clamp(0.0, 1.0);
        let db = opto::makeup_db(100.0 * p[param::GAIN] as f64) + opto::auto_makeup_db(pr) - opto::auto_makeup_db(rf);
        edits.push((param::GAIN, (opto::gain_for_makeup_db(db) / 100.0) as f32));
    }
    edits
}

const MAX_BLOCK: usize = 1024;

struct Leveler {
    sr: f64,
    classic_engine: opto::Leveler,
    dry_l: [f32; MAX_BLOCK],
    dry_r: [f32; MAX_BLOCK],
    emph: Biquad,
    panel: f64,
    cell_fast: f64,
    cell_slow: f64,
    memory: f64,
    panel_attack: f64,
    panel_release: f64,
    fast_attack: f64,
    fast_release: f64,
    slow_attack: f64,
    memory_up: f64,
    memory_down: f64,
    auto_gr: f64,
    auto_coef: f64,
    last_l: f32,
    last_r: f32,
    meters: Meters,
    // ANALOG
    seed: [u32; 2],
    pink: [[f32; 3]; 2],
    hum_phase: f64,
    hum_amp: [f64; 12],
    hum_hz: i32,
}

impl Default for Leveler {
    fn default() -> Self {
        Self::new()
    }
}

impl Leveler {
    pub fn new() -> Self {
        Self {
            sr: 44100.0,
            classic_engine: opto::Leveler::new(),
            dry_l: [0.0; MAX_BLOCK],
            dry_r: [0.0; MAX_BLOCK],
            emph: Biquad::default(),
            panel: 0.0,
            cell_fast: 0.0,
            cell_slow: 0.0,
            memory: 0.0,
            panel_attack: 0.0,
            panel_release: 0.0,
            fast_attack: 0.0,
            fast_release: 0.0,
            slow_attack: 0.0,
            memory_up: 0.0,
            memory_down: 0.0,
            auto_gr: 0.0,
            auto_coef: 0.0,
            last_l: 0.0,
            last_r: 0.0,
            meters: Meters::new(),
            seed: [0x9e3779b9, 0x85ebca6b],
            pink: [[0.0; 3]; 2],
            hum_phase: 0.0,
            hum_amp: [0.0; 12],
            hum_hz: 0,
        }
    }

    fn add_analog(&mut self, l: &mut [f32], r: &mut [f32], n: usize, hz: i32) {
        const HUM50: [f64; 12] = [-117.2, -98.7, -118.2, -105.2, -122.5, -120.6, -126.6, -126.4, -127.7, -123.8, -125.5, -125.5];
        const HUM60: [f64; 12] = [-117.8, -98.5, -118.7, -104.9, -121.8, -120.1, -121.8, -123.1, -128.7, -121.4, -127.7, -132.1];
        const SIGMA: f32 = 1.1322e-5; // 10^(−89.5 / 20) / the filter's RMS gain (2.9586)
        if self.hum_hz != hz {
            self.hum_hz = hz;
            for k in 0..12 {
                self.hum_amp[k] = db_to_gain(if hz == 50 { HUM50[k] } else { HUM60[k] });
            }
        }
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
        let dphi = hz as f64 / self.sr;
        for i in 0..n {
            for c in 0..2 {
                let w = gauss(&mut self.seed[c]);
                let b = &mut self.pink[c];
                b[0] = 0.99765 * b[0] + w * 0.0990460;
                b[1] = 0.96300 * b[1] + w * 0.2965164;
                b[2] = 0.57000 * b[2] + w * 1.0526913;
                let v = SIGMA * (b[0] + b[1] + b[2] + w * 0.1848);
                if c == 0 {
                    l[i] += v;
                } else {
                    r[i] += v;
                }
            }
            let mut hum = 0.0f64;
            for k in 0..12 {
                hum += self.hum_amp[k] * (2.0 * PI * (k + 1) as f64 * self.hum_phase).sin();
            }
            self.hum_phase += dphi;
            if self.hum_phase >= 1.0 {
                self.hum_phase -= 1.0;
            }
            l[i] += hum as f32;
            r[i] += hum as f32;
        }
    }
}

impl Effect for Leveler {
    fn prepare(&mut self, rate: f64) {
        self.sr = rate;
        self.panel_attack = coef(0.001, rate);
        self.panel_release = coef(0.030, rate);
        self.fast_attack = coef(0.010, rate);
        self.fast_release = coef(0.050, rate);
        self.slow_attack = coef(0.400, rate);
        self.memory_up = coef(2.0, rate);
        self.memory_down = coef(8.0, rate);
        self.auto_coef = coef(0.5, rate);
        self.classic_engine.prepare(rate);
        self.reset();
    }

    fn reset(&mut self) {
        self.emph.reset();
        self.classic_engine.reset();
        self.panel = 0.0;
        self.cell_fast = 0.0;
        self.cell_slow = 0.0;
        self.memory = 0.0;
        self.auto_gr = 0.0;
        self.last_l = 0.0;
        self.last_r = 0.0;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        let in_peak = Meters::peak(l, r, n);
        if classic(p) {
            let mut c = opto::Settings::default();
            c.peak_reduction = 100.0 * (p[param::PEAK_REDUCTION] as f64).clamp(0.0, 1.0);
            c.gain = 100.0 * (p[param::GAIN] as f64).clamp(0.0, 1.0);
            c.hi_freq = 100.0 * (p[param::EMPHASIS] as f64).clamp(0.0, 1.0);
            c.limit = on(p[param::MODE]);
            c.measured = on(p[param::OPTO_LAW]);
            c.auto_makeup = on(p[param::AUTO_MAKEUP]);
            c.measured_release = on(p[param::RELEASE_LAW]);
            c.makeup_ref = 100.0 * (p[param::MAKEUP_REF] as f64).clamp(0.0, 1.0);
            c.memory = on(p[param::OPTO_MEMORY]);
            c.sc_weighting = if on(p[param::SC_WEIGHTING]) { 1 } else { 0 };
            c.cell_law = if on(p[param::CELL_LAW]) { 1 } else { 0 };
            let mx = p[param::MIX].clamp(0.0, 1.0);
            let hz = analog_hz(p[param::ANALOG]);
            let trim_gain = db_to_gain(trim_db(p[param::TRIM])) as f32;
            let mut off = 0;
            while off < n {
                let m = MAX_BLOCK.min(n - off);
                self.dry_l[..m].copy_from_slice(&l[off..off + m]);
                self.dry_r[..m].copy_from_slice(&r[off..off + m]);
                self.classic_engine.process(&mut l[off..off + m], &mut r[off..off + m], m, &c);
                if hz > 0 {
                    self.add_analog(&mut l[off..off + m], &mut r[off..off + m], m, hz);
                }
                for i in 0..m {
                    l[off + i] = (l[off + i] * mx + self.dry_l[i] * (1.0 - mx)) * trim_gain;
                    r[off + i] = (r[off + i] * mx + self.dry_r[i] * (1.0 - mx)) * trim_gain;
                }
                off += MAX_BLOCK;
            }
            self.meters.set(self.classic_engine.reduction_db(), 0.0, in_peak, Meters::peak(l, r, n));
            return;
        }
        let sc = if p[param::PEAK_REDUCTION] <= 0.0 { 0.0 } else { db_to_gain(sidechain_db(p[param::PEAK_REDUCTION])) };
        let gamma = if on(p[param::MODE]) { 9.0 } else { 2.0 }; // about 3:1 (compress), 10:1 (limit)
        self.emph.shelf(self.sr, 2500.0, 10.0 * (p[param::EMPHASIS] as f64).clamp(0.0, 1.0), true, 0.7);
        let makeup = db_to_gain(gain_db(p[param::GAIN])) as f32;
        let mx = p[param::MIX].clamp(0.0, 1.0);
        let trim_gain = db_to_gain(trim_db(p[param::TRIM])) as f32;
        let auto_up = on(p[param::AUTO_MAKEUP]);
        let hz = analog_hz(p[param::ANALOG]);
        let mut max_gr = 0.0f64;

        for i in 0..n {
            // feedback detection: the cell sees the leveler's own output (the previous sample)
            let s = (self.emph.process(self.last_l, 0).abs() as f64).max(self.emph.process(self.last_r, 1).abs() as f64);
            self.panel = if s > self.panel {
                self.panel_attack * self.panel + (1.0 - self.panel_attack) * s
            } else {
                self.panel_release * self.panel + (1.0 - self.panel_release) * s
            };
            let light = (sc * self.panel).powf(gamma);

            // the cell: a fast conductance and a slow one whose release lengthens with the memory
            self.cell_fast = if light > self.cell_fast {
                self.fast_attack * self.cell_fast + (1.0 - self.fast_attack) * light
            } else {
                self.fast_release * self.cell_fast + (1.0 - self.fast_release) * light
            };
            let slow_release = coef(0.4 + 4.6 * self.memory, self.sr);
            self.cell_slow = if light > self.cell_slow {
                self.slow_attack * self.cell_slow + (1.0 - self.slow_attack) * light
            } else {
                slow_release * self.cell_slow + (1.0 - slow_release) * light
            };
            let busy = if light > 0.1 { 1.0 } else { 0.0 };
            self.memory = if busy > self.memory {
                self.memory_up * self.memory + (1.0 - self.memory_up) * busy
            } else {
                self.memory_down * self.memory + (1.0 - self.memory_down) * busy
            };

            let conductance = 0.7 * self.cell_fast + 0.3 * self.cell_slow;
            let g = (1.0 / (1.0 + conductance)) as f32;
            self.last_l = l[i] * g;
            self.last_r = r[i] * g;
            // auto make-up: gives back ~2/3 of the slow average reduction
            let mut wet = makeup;
            if auto_up {
                let gr_db = -gain_to_db(g as f64);
                self.auto_gr = self.auto_coef * self.auto_gr + (1.0 - self.auto_coef) * gr_db;
                wet *= db_to_gain(0.66 * self.auto_gr) as f32;
            }
            let mut wl = self.last_l * wet;
            let mut wr = self.last_r * wet;
            if hz > 0 {
                self.add_analog(std::slice::from_mut(&mut wl), std::slice::from_mut(&mut wr), 1, hz);
            }
            l[i] = (wl * mx + l[i] * (1.0 - mx)) * trim_gain;
            r[i] = (wr * mx + r[i] * (1.0 - mx)) * trim_gain;
            max_gr = max_gr.max(-gain_to_db(g as f64));
        }
        self.meters.set(max_gr as f32, 0.0, in_peak, Meters::peak(l, r, n));
    }

    fn control_output(&self, k: usize) -> f32 {
        self.meters.read(k)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make() -> Box<dyn Effect> {
    Box::new(Leveler::new())
}

pub fn info() -> EffectInfo {
    let names: [&'static str; COUNT] = [
        "Peak reduction", "Gain", "Limit", "Emphasis", "Mix", "Trim", "Auto makeup", "Voicing", "Opto law", "Analog", "Opto release",
        "Makeup ref", "VU display", "Opto memory", "SC weighting",
    ];
    let defaults = [0.46f32, 0.40, 0.0, 0.5, 1.0, 0.5, 0.0, 1.0, 1.0, 0.0, 1.0, 0.46, 0.0, 0.0, 0.0];
    EffectInfo { name: "Glow Leveler", params: (0..COUNT).map(|i| EffectParamInfo { name: names[i], default_value: defaults[i] }).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> EffectParams {
        let mut p: EffectParams = [0.0; crate::effects::MAX_EFFECT_PARAMS];
        for (i, info) in info().params.iter().enumerate() {
            p[i] = info.default_value;
        }
        p
    }

    fn sine(hz: f64, amp: f64, n: usize) -> Vec<f32> {
        (0..n).map(|i| (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / 44100.0).sin()) as f32).collect()
    }

    fn amplitude(x: &[f32], hz: f64, start: usize, len: usize) -> f64 {
        let (mut re, mut im, mut wsum) = (0.0f64, 0.0f64, 0.0f64);
        for i in 0..len {
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / len as f64).cos();
            let ph = 2.0 * std::f64::consts::PI * hz * (start + i) as f64 / 44100.0;
            re += w * x[start + i] as f64 * ph.cos();
            im += w * x[start + i] as f64 * ph.sin();
            wsum += w;
        }
        2.0 * (re * re + im * im).sqrt() / wsum
    }

    #[test]
    fn analog_and_vu_laws() {
        assert_eq!(analog_hz(0.0), 0);
        assert_eq!(analog_hz(0.5), 50);
        assert_eq!(analog_hz(1.0), 60);
        assert_eq!(vu_mode_of(0.0), 0);
        assert_eq!(vu_mode_of(0.5), 1);
        assert_eq!(vu_mode_of(1.0), 2);
        // switching Auto makeup on takes the dial as reference; off moves the Gain dial
        let p = defaults();
        let on_edit = linked_edit(&p, param::AUTO_MAKEUP, 1.0);
        assert_eq!(on_edit, vec![(param::AUTO_MAKEUP, 1.0), (param::MAKEUP_REF, p[param::PEAK_REDUCTION])]);
        // already off: switching off is a no-op
        assert_eq!(linked_edit(&p, param::AUTO_MAKEUP, 0.0).len(), 1);
        let mut on_p = p;
        on_p[param::AUTO_MAKEUP] = 1.0;
        let off_edit = linked_edit(&on_p, param::AUTO_MAKEUP, 0.0);
        assert_eq!(off_edit.len(), 2);
        assert_eq!(off_edit[0], (param::AUTO_MAKEUP, 0.0));
        assert_eq!(off_edit[1].0, param::GAIN);
    }

    #[test]
    fn own_engine_compresses_and_limits() {
        // the static curve: compress is gentle, limit is firmer
        let slope = |limit: f32| {
            let mut p = defaults();
            p[param::VOICING] = 0.0;
            p[param::GAIN] = 0.0;
            p[param::EMPHASIS] = 0.0;
            p[param::PEAK_REDUCTION] = 0.6;
            p[param::MODE] = limit;
            let mut run = |amp: f64| {
                let mut fx = make();
                fx.prepare(44100.0);
                let mut l = sine(1000.0, amp, 88200);
                let mut r = l.clone();
                fx.process(&mut l, &mut r, 88200, &p, 120.0);
                20.0 * amplitude(&l, 1000.0, 70000, 8192).max(1e-15).log10()
            };
            let a = run(10.0f64.powf(-12.0 / 20.0));
            let b = run(1.0);
            12.0 / (b - a)
        };
        let compress = slope(0.0);
        let limit = slope(1.0);
        assert!(compress > 1.5 && compress < 3.5, "compress {compress}");
        assert!(limit > 5.0, "limit {limit}");
    }

    #[test]
    fn classic_voicing_runs_the_opto_engine() {
        let mut p = defaults();
        p[param::VOICING] = 1.0;
        p[param::ANALOG] = 0.0;
        let mut fx = make();
        fx.prepare(48000.0);
        let mut l = sine(1000.0, 0.5, 48000);
        let mut r = l.clone();
        fx.process(&mut l, &mut r, 48000, &p, 120.0);
        assert!(fx.control_output(0) > 0.0);
        assert!(l.iter().all(|v| v.is_finite()));
    }
}
