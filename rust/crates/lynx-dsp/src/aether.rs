//! Port of the Aether section of `src/core/MixSuite.{h,cpp}`: the air band (high shelf) plus a
//! harmonic exciter, oversampled, and the round-124 dynamic air model measured on the Fresh Air
//! trial. Its hidden five-band enhancer law runs `vitamin_law`.

use crate::biquad::Biquad;
use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};
use crate::mixsuite::{db_to_gain, lin, log_map, on, Delay2, Meters, PI};
use crate::oversampler::Oversampler;
use crate::vitamin_law::{self, Fit, Settings as VitSettings};
use std::any::Any;

pub const COUNT: usize = 10;

pub mod param {
    pub const AIR: usize = 0;
    pub const AIR_FREQ: usize = 1;
    pub const HARMONICS: usize = 2;
    pub const EXCITER_FREQ: usize = 3;
    pub const CHARACTER: usize = 4;
    pub const MIX: usize = 5;
    pub const OUTPUT: usize = 6;
    pub const DYNAMIC: usize = 7;
    pub const MID_AIR: usize = 8;
    pub const HIGH_AIR: usize = 9;
    pub const COUNT: usize = 10;
    /// hidden: the five-band harmonic enhancer law and its values
    pub const VIT_LAW: usize = 10;
    pub const VIT_GAIN0: usize = 11;
    pub const VIT_DIRECT: usize = 16;
    pub const VIT_CROSS0: usize = 17;
    pub const VIT_END: usize = 21;
}

pub fn vit_direct_db(v: f32) -> f64 {
    if v <= 0.0 {
        return 0.0;
    }
    if v >= 0.999 { -200.0 } else { v as f64 * 96.0 - 72.0 }
}

pub fn vit_direct_value(db: f64) -> f32 {
    if db <= -71.9 {
        return 1.0;
    }
    if db == 0.0 { 0.0 } else { ((db + 72.0) / 96.0).clamp(1.0e-4, 0.998) as f32 }
}

pub fn vit_cross_hz(v: f32) -> f64 {
    16.0 * (21357.0 / 16.0f64).powf(v.clamp(0.0, 1.0) as f64)
}

pub fn vit_cross_value(hz: f64) -> f32 {
    ((hz.max(16.0) / 16.0).ln() / (21357.0 / 16.0f64).ln()).clamp(1.0e-4, 1.0) as f32
}

pub fn air_db(v: f32) -> f64 {
    lin(v, 0.0, 15.0)
}
pub fn air_hz(v: f32) -> f64 {
    log_map(v, 5000.0, 20000.0)
}
pub fn exciter_hz(v: f32) -> f64 {
    log_map(v, 1000.0, 12000.0)
}

// ---- the dynamic air model (round 124) ----
mod dyna {
    use crate::biquad::Biquad;
    use crate::mixsuite::PI;

    const GRID_MID_S: [f64; 41] = [
        1.00237, 1.02960, 1.04368, 1.05483, 1.06431, 1.07263, 1.08006, 1.08676, 1.09284, 1.09838, 1.10343, 1.10804, 1.11224, 1.11606,
        1.11952, 1.12264, 1.12542, 1.12788, 1.13004, 1.13189, 1.13345, 1.13472, 1.13571, 1.13642, 1.13685, 1.13700, 1.13689, 1.13650,
        1.13584, 1.13492, 1.13373, 1.13227, 1.13055, 1.12855, 1.12629, 1.12376, 1.12097, 1.11790, 1.11456, 1.11095, 1.10707,
    ];
    const GRID_MID_K: [f64; 41] = [
        0.00000, 0.13781, 0.22533, 0.30473, 0.38070, 0.45506, 0.52874, 0.60230, 0.67608, 0.75035, 0.82529, 0.90102, 0.97767, 1.05531,
        1.13403, 1.21388, 1.29491, 1.37717, 1.46071, 1.54556, 1.63175, 1.71932, 1.80829, 1.89870, 1.99056, 2.08391, 2.17877, 2.27515,
        2.37309, 2.47260, 2.57371, 2.67643, 2.78079, 2.88681, 2.99451, 3.10390, 3.21501, 3.32786, 3.44246, 3.55884, 3.67701,
    ];
    const GRID_HIGH_S: [f64; 41] = [
        1.00237, 1.03339, 1.04999, 1.06349, 1.07527, 1.08587, 1.09559, 1.10462, 1.11306, 1.12100, 1.12851, 1.13562, 1.14238, 1.14881,
        1.15493, 1.16077, 1.16634, 1.17166, 1.17673, 1.18156, 1.18616, 1.19055, 1.19472, 1.19867, 1.20242, 1.20597, 1.20932, 1.21247,
        1.21543, 1.21820, 1.22077, 1.22316, 1.22535, 1.22736, 1.22918, 1.23082, 1.23227, 1.23353, 1.23461, 1.23550, 1.23620,
    ];
    const GRID_HIGH_K: [f64; 41] = [
        0.00000, 0.26995, 0.45609, 0.63358, 0.81042, 0.98969, 1.17298, 1.36128, 1.55524, 1.75537, 1.96206, 2.17564, 2.39639, 2.62458,
        2.86045, 3.10422, 3.35611, 3.61634, 3.88510, 4.16260, 4.44906, 4.74466, 5.04961, 5.36411, 5.68837, 6.02260, 6.36699, 6.72176,
        7.08712, 7.46329, 7.85048, 8.24890, 8.65879, 9.08036, 9.51384, 9.95946, 10.41747, 10.88807, 11.37154, 11.86810, 12.37801,
    ];

    fn grid(t: &[f64; 41], v: f64) -> f64 {
        let x = v.clamp(0.0, 1.0) * 40.0;
        let i = 39.min(x as usize);
        t[i] + (t[i + 1] - t[i]) * (x - i as f64)
    }
    // the dry gain with both bands at 0
    const BASE_GAIN: f64 = 1.00237;

    #[derive(Clone, Copy)]
    struct Tuning {
        mid_threshold: f64,
        mid_hold_ms: f64,
        mid_release_ms: f64,
        mid_gain_release_ms: f64,
        high_threshold: f64,
        high_release_ms: f64,
        high_gain_attack_ms: f64,
        high_gain_release_ms: f64,
        high2_release_ms: f64,
        high2_gain_attack_ms: f64,
        high2_gain_release_ms: f64,
        high2_slope: f64,
        high2_threshold: f64,
        high2_curve: f64,
    }
    const TUNING: Tuning = Tuning {
        mid_threshold: -30.13,
        mid_hold_ms: 5.0,
        mid_release_ms: 96.03,
        mid_gain_release_ms: 7.706,
        high_threshold: -38.03,
        high_release_ms: 0.5354,
        high_gain_attack_ms: 2.1428,
        high_gain_release_ms: 55.52,
        high2_release_ms: 0.0190,
        high2_gain_attack_ms: 56.73,
        high2_gain_release_ms: 53.45,
        high2_slope: 8.257,
        high2_threshold: -41.13,
        high2_curve: 15.585,
    };

    struct Hp2 {
        b: Biquad,
    }

    impl Default for Hp2 {
        fn default() -> Self {
            Self { b: Biquad::default() }
        }
    }

    impl Hp2 {
        fn hp(&mut self, rate: f64, fc: f64, q: f64) {
            let w = 2.0 * PI * fc / rate;
            let a = w.sin() / (2.0 * q);
            let cw = w.cos();
            self.b.set((1.0 + cw) / 2.0, -(1.0 + cw), (1.0 + cw) / 2.0, 1.0 + a, -2.0 * cw, 1.0 - a);
        }
        fn process(&mut self, x: f32, ch: usize) -> f64 {
            let x = x as f64;
            let y = self.b.b0 * x + self.b.z1[ch];
            self.b.z1[ch] = self.b.b1 * x - self.b.a1 * y + self.b.z2[ch];
            self.b.z2[ch] = self.b.b2 * x - self.b.a2 * y;
            y
        }
        fn reset(&mut self) {
            self.b.reset();
        }
    }

    pub struct Engine {
        sr: f64,
        mid: Hp2,
        high: Hp2,
        env_m: f64,
        hold_m: f64,
        g_m: f64,
        env_h: f64,
        g1a: f64,
        g1b: f64,
        env2: f64,
        g2a: f64,
        g2b: f64,
    }

    impl Default for Engine {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Engine {
        pub fn new() -> Self {
            Self {
                sr: 48000.0,
                mid: Hp2::default(),
                high: Hp2::default(),
                env_m: 0.0,
                hold_m: 0.0,
                g_m: 0.0,
                env_h: 0.0,
                g1a: 0.0,
                g1b: 0.0,
                env2: 0.0,
                g2a: 0.0,
                g2b: 0.0,
            }
        }

        pub fn prepare(&mut self, rate: f64) {
            self.sr = rate;
            self.mid.hp(rate, 2993.0, 0.6291);
            self.high.hp(rate, 9000.0, 0.7069);
            self.reset();
        }

        pub fn reset(&mut self) {
            self.mid.reset();
            self.high.reset();
            self.env_m = 0.0;
            self.hold_m = 0.0;
            self.g_m = 0.0;
            self.env_h = 0.0;
            self.g1a = 0.0;
            self.g1b = 0.0;
            self.env2 = 0.0;
            self.g2a = 0.0;
            self.g2b = 0.0;
        }

        // processes in place; `out` is the output gain (linear)
        pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, mid_amount: f64, high_amount: f64, out: f64) {
            let t = TUNING;
            let c = |ms: f64| if ms <= 0.0 { 0.0 } else { (-1000.0 / (ms * self.sr)).exp() };
            let s = (grid(&GRID_MID_S, mid_amount) + grid(&GRID_HIGH_S, high_amount) - BASE_GAIN) * out;
            let km = grid(&GRID_MID_K, mid_amount) * out;
            let kh = grid(&GRID_HIGH_K, high_amount) * out;
            let m_rel = c(t.mid_release_ms);
            let m_gr = c(t.mid_gain_release_ms);
            let m_hold = t.mid_hold_ms * self.sr / 1000.0;
            let h_rel = c(t.high_release_ms);
            let h1a = c(t.high_gain_attack_ms);
            let h1r = c(t.high_gain_release_ms);
            let h2_rel = c(t.high2_release_ms);
            let h2a = c(t.high2_gain_attack_ms);
            let h2r = c(t.high2_gain_release_ms);
            let t2 = t.high2_threshold + t.high2_curve * (1.0 - high_amount) * (1.0 - high_amount);
            for i in 0..n {
                let xl = l[i] as f64;
                let xr = r[i] as f64;
                let ml = self.mid.process(xl as f32, 0);
                let mr = self.mid.process(xr as f32, 1);
                let hl = self.high.process(xl as f32, 0);
                let hr = self.high.process(xr as f32, 1);
                // mid: peak with hold, 4:1
                let pm = ml.abs().max(mr.abs());
                if pm >= self.env_m {
                    self.env_m = pm;
                    self.hold_m = m_hold;
                } else if self.hold_m > 0.0 {
                    self.hold_m -= 1.0;
                } else {
                    self.env_m = pm + (self.env_m - pm) * m_rel;
                }
                let gm_target = -0.75 * (20.0 * (self.env_m + 1e-30).log10() - t.mid_threshold).max(0.0);
                self.g_m = if gm_target < self.g_m { gm_target } else { gm_target + (self.g_m - gm_target) * m_gr };
                // high, stage 1: peak, 4:1, 2-pole gain smoothing
                let ph = hl.abs().max(hr.abs());
                self.env_h = if ph > self.env_h { ph } else { ph + (self.env_h - ph) * h_rel };
                let g1_target = -0.75 * (20.0 * (self.env_h + 1e-30).log10() - t.high_threshold).max(0.0);
                let k1 = if g1_target < self.g1b { h1a } else { h1r };
                self.g1a = g1_target + (self.g1a - g1_target) * k1;
                self.g1b = self.g1a + (self.g1b - self.g1a) * k1;
                let g1 = 10.0f64.powf(self.g1b / 20.0);
                // high, stage 2: feedback (detector after both stages), peak, 2-pole gain smoothing
                let g2 = 10.0f64.powf(self.g2b / 20.0);
                let p2 = ph * g1 * g2;
                self.env2 = if p2 >= self.env2 { p2 } else { p2 + (self.env2 - p2) * h2_rel };
                let g2_target = -t.high2_slope * (20.0 * (self.env2 + 1e-30).log10() - t2).max(0.0);
                let k2 = if g2_target < self.g2b { h2a } else { h2r };
                self.g2a = g2_target + (self.g2a - g2_target) * k2;
                self.g2b = self.g2a + (self.g2b - self.g2a) * k2;
                let gm = km * 10.0f64.powf(self.g_m / 20.0);
                let gh = kh * g1 * g2;
                l[i] = (s * xl + gm * ml + gh * hl) as f32;
                r[i] = (s * xr + gm * mr + gh * hr) as f32;
            }
        }

        pub fn reduction_db(&self) -> f32 {
            self.g_m.min(self.g1b + self.g2b) as f32
        }
    }
}

const MAX_BLOCK: usize = 2048;

pub struct Air {
    sr: f64,
    os: [Oversampler; 2],
    dry: Delay2<256>,
    shelf: Biquad,
    pre: Biquad,
    post: Biquad,
    dyn_engine: dyna::Engine,
    dynamic_mode: bool,
    hl: [f32; MAX_BLOCK],
    hr: [f32; MAX_BLOCK],
    meters: Meters,
    vit_engine: vitamin_law::Engine,
    vit_on: bool,
}

impl Default for Air {
    fn default() -> Self {
        Self::new()
    }
}

impl Air {
    pub fn new() -> Self {
        let mut os = std::array::from_fn(|_| Oversampler::new());
        for o in &mut os {
            o.set_factor(4);
        }
        Self {
            sr: 44100.0,
            os,
            dry: Delay2::new(),
            shelf: Biquad::default(),
            pre: Biquad::default(),
            post: Biquad::default(),
            dyn_engine: dyna::Engine::new(),
            dynamic_mode: true, // issue #77: the default model
            hl: [0.0; MAX_BLOCK],
            hr: [0.0; MAX_BLOCK],
            meters: Meters::new(),
            vit_engine: vitamin_law::Engine::new(),
            vit_on: false,
        }
    }

    pub fn with_params(initial: &EffectParams) -> Self {
        let mut a = Self::new();
        a.dynamic_mode = initial[param::DYNAMIC] >= 0.5;
        a
    }

    fn dynamic_chunk(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
        let in_peak = Meters::peak(l, r, n);
        let mx = p[param::MIX].clamp(0.0, 1.0);
        if mx < 1.0 {
            self.hl[..n].copy_from_slice(&l[..n]);
            self.hr[..n].copy_from_slice(&r[..n]);
        }
        self.dyn_engine.process(
            l,
            r,
            n,
            p[param::MID_AIR].clamp(0.0, 1.0) as f64,
            p[param::HIGH_AIR].clamp(0.0, 1.0) as f64,
            db_to_gain(lin(p[param::OUTPUT], -12.0, 12.0)),
        );
        if mx < 1.0 {
            for i in 0..n {
                l[i] = self.hl[i] + (l[i] - self.hl[i]) * mx;
                r[i] = self.hr[i] + (r[i] - self.hr[i]) * mx;
            }
        }
        self.meters.set(0.0, -self.dyn_engine.reduction_db(), in_peak, Meters::peak(l, r, n));
    }

    fn chunk(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
        let in_peak = Meters::peak(l, r, n);
        self.shelf.shelf(self.sr, air_hz(p[param::AIR_FREQ]).min(self.sr * 0.45), air_db(p[param::AIR]), true, 0.6);
        let ex = exciter_hz(p[param::EXCITER_FREQ]).min(self.sr * 0.45);
        self.pre.filter(self.sr, 1, ex, 0.70710678);
        self.post.filter(self.sr, 1, ex, 0.70710678);
        let amount = 2.0 * p[param::HARMONICS].clamp(0.0, 1.0);
        let odd = p[param::CHARACTER].clamp(0.0, 1.0);
        let mx = p[param::MIX].clamp(0.0, 1.0);
        let out = db_to_gain(lin(p[param::OUTPUT], -12.0, 12.0)) as f32;

        // harmonic generator: only the band above the exciter frequency is shaped, at 4x
        let shape = move |x: f32| {
            let k = 4.0 * x;
            let even = ((1.0 + k * k).sqrt() - 1.0) * 0.25;
            let odd_part = (3.0 * x).tanh() / 3.0 - x;
            (1.0 - odd) * even - odd * odd_part * 3.0
        };

        for i in 0..n {
            self.hl[i] = self.pre.process(l[i], 0);
            self.hr[i] = self.pre.process(r[i], 1);
        }
        if amount > 0.0 {
            self.os[0].process(&mut self.hl[..n], n, shape);
            self.os[1].process(&mut self.hr[..n], n, shape);
        } else {
            // keep the oversamplers' state moving so turning the harmonics up does not click
            let zero = |_x: f32| 0.0f32;
            self.os[0].process(&mut self.hl[..n], n, zero);
            self.os[1].process(&mut self.hr[..n], n, zero);
        }

        for i in 0..n {
            let mut a = l[i];
            let mut b = r[i];
            self.dry.process(&mut a, &mut b);
            let wa = self.shelf.process(a, 0) + amount * self.post.process(self.hl[i], 0);
            let wb = self.shelf.process(b, 1) + amount * self.post.process(self.hr[i], 1);
            l[i] = (a + (wa - a) * mx) * out;
            r[i] = (b + (wb - b) * mx) * out;
        }
        self.meters.set(0.0, 0.0, in_peak, Meters::peak(l, r, n));
    }
}

impl Effect for Air {
    fn prepare(&mut self, rate: f64) {
        self.sr = rate;
        self.dry.set_length(Oversampler::latency() as i32);
        self.dyn_engine.prepare(rate);
        self.reset();
    }

    fn reset(&mut self) {
        for o in &mut self.os {
            o.reset();
        }
        self.dry.reset();
        self.shelf.reset();
        self.pre.reset();
        self.post.reset();
        self.dyn_engine.reset();
    }

    // the dynamic model has no latency; the exciter path is oversampled
    fn latency_samples(&self) -> i32 {
        if self.dynamic_mode { 0 } else { Oversampler::latency() }
    }

    fn control_output(&self, k: usize) -> f32 {
        self.meters.read(k)
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        if p[param::VIT_LAW] >= 0.5 {
            // the five-band harmonic enhancer law
            const DEFAULTS: [f64; 4] = [90.0, 500.0, 2594.0, 9310.0];
            let mut st = VitSettings::default();
            for k in 0..4 {
                st.cross_hz[k] = if p[param::VIT_CROSS0 + k] > 0.0 { vit_cross_hz(p[param::VIT_CROSS0 + k]) } else { DEFAULTS[k] };
            }
            for b in 0..5 {
                st.band_gain_db[b] =
                    if p[param::VIT_GAIN0 + b] > 0.0 { 48.0 * (p[param::VIT_GAIN0 + b] as f64).clamp(0.0, 1.0) } else { -200.0 };
            }
            st.direct_db = vit_direct_db(p[param::VIT_DIRECT]);
            if !self.vit_on {
                self.vit_engine.prepare(self.sr, Fit::default());
                self.vit_on = true;
            }
            let in_peak = Meters::peak(l, r, n);
            self.vit_engine.process(l, r, n, &st);
            self.meters.set(0.0, 0.0, in_peak, Meters::peak(l, r, n));
            return;
        }
        self.vit_on = false;
        let dynamic_now = p[param::DYNAMIC] >= 0.5;
        if dynamic_now != self.dynamic_mode {
            self.dynamic_mode = dynamic_now;
            self.reset();
        }
        let mut off = 0;
        while off < n {
            let m = MAX_BLOCK.min(n - off);
            if self.dynamic_mode {
                self.dynamic_chunk(&mut l[off..off + m], &mut r[off..off + m], m, p);
            } else {
                self.chunk(&mut l[off..off + m], &mut r[off..off + m], m, p);
            }
            off += MAX_BLOCK;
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
    Box::new(Air::new())
}

pub fn info() -> EffectInfo {
    let names: [&'static str; COUNT] = [
        "Air", "Air freq.", "Harmonics", "Exciter freq.", "Character", "Mix", "Output", "Dynamic", "Mid air", "High air",
    ];
    let defaults = [0.0f32, 0.62, 0.0, 0.56, 0.5, 1.0, 0.5, 1.0, 0.0, 0.0];
    EffectInfo { name: "Aether", params: (0..COUNT).map(|i| EffectParamInfo { name: names[i], default_value: defaults[i] }).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::MAX_EFFECT_PARAMS;

    fn defaults() -> EffectParams {
        let mut p: EffectParams = [0.0; MAX_EFFECT_PARAMS];
        for (i, inf) in info().params.iter().enumerate() {
            p[i] = inf.default_value;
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

    fn run(p: &EffectParams, input: Vec<f32>, block: usize) -> (Vec<f32>, Box<dyn Effect>) {
        let mut fx = make();
        fx.prepare(44100.0);
        let mut l = input;
        let mut r = l.clone();
        let mut at = 0;
        while at < l.len() {
            let m = block.min(l.len() - at);
            fx.process(&mut l[at..at + m], &mut r[at..at + m], m, p, 120.0);
            at += m;
        }
        (l, fx)
    }

    #[test]
    fn neutral_is_a_pure_delay_and_air_is_a_shelf() {
        let mut p = defaults();
        p[param::DYNAMIC] = 0.0; // the round-114 shelf + exciter
        let input = sine(440.0, 0.5, 8192);
        let (y, fx) = run(&p, input.clone(), 333);
        let lat = fx.latency_samples() as usize;
        assert_eq!(lat, Oversampler::latency() as usize);
        let mut err = 0.0f64;
        for i in lat..y.len() {
            err = err.max((y[i] - input[i - lat]).abs() as f64);
        }
        assert!(err < 1e-6, "{err}");

        // air shelf: +10 dB at 10 kHz, measured at 16 kHz and 200 Hz
        p[param::AIR] = 10.0 / 15.0;
        p[param::AIR_FREQ] = 0.5;
        let hi = 20.0 * (amplitude(&run(&p, sine(16000.0, 0.1, 22050), 512).0, 16000.0, 11025, 8192) / 0.1).log10();
        let lo = 20.0 * (amplitude(&run(&p, sine(200.0, 0.1, 22050), 512).0, 200.0, 11025, 8192) / 0.1).log10();
        assert!(hi > 8.0 && hi < 10.5, "{hi}");
        assert!(lo.abs() < 0.1, "{lo}");
    }

    #[test]
    fn exciter_adds_harmonics_only_above_its_band() {
        let mut p = defaults();
        p[param::DYNAMIC] = 0.0;
        p[param::HARMONICS] = 1.0;
        p[param::CHARACTER] = 0.0;
        p[param::EXCITER_FREQ] = ((3000.0f64 / 1000.0).ln() / 12.0f64.ln()) as f32;
        let ex = run(&p, sine(5000.0, 0.5, 22050), 512).0;
        let h2 = 20.0 * (amplitude(&ex, 10000.0, 11025, 8192) / amplitude(&ex, 5000.0, 11025, 8192)).log10();
        let low = run(&p, sine(300.0, 0.5, 22050), 512).0;
        let l2 = 20.0 * (amplitude(&low, 600.0, 11025, 8192) / amplitude(&low, 300.0, 11025, 8192)).log10();
        p[param::CHARACTER] = 1.0;
        let ex_odd = run(&p, sine(5000.0, 0.5, 22050), 512).0;
        let o3 = 20.0 * (amplitude(&ex_odd, 15000.0, 11025, 8192) / amplitude(&ex_odd, 5000.0, 11025, 8192)).log10();
        let o2 = 20.0 * (amplitude(&ex_odd, 10000.0, 11025, 8192) / amplitude(&ex_odd, 5000.0, 11025, 8192)).log10();
        assert!(h2 > -30.0, "{h2}");
        assert!(l2 < -80.0, "{l2}");
        assert!(o3 > -40.0 && o2 < -80.0, "{o3} {o2}");
    }
}
