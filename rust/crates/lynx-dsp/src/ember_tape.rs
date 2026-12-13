//! Port of `src/core/EmberTape.h` - the measured Tape core of Ember's Style menu.
//!
//! A Jiles-Atherton magnetisation loop (textbook published model) between a record and a
//! playback EQ, with the level law and speed-dependent losses. All of it is header-only maths.

use std::sync::OnceLock;

const PI: f64 = 3.141592653589793;

/// one style's fitted constants at one speed
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Model {
    /// hysteresis (M normalised to Ms = 1): anhysteretic width a, pinning k, reversibility c, coupling alpha
    pub a: f64,
    pub k: f64,
    pub c: f64,
    pub alpha: f64,
    /// record level in dB at the reference's 0 dB drive (the field H = gain . input)
    pub gain0_db: f64,
    /// dB of record level per dB of Ember drive
    pub gain_per_db: f64,
    /// field clamp (0 = none): H = clip . tanh (H / clip)
    pub clip: f64,
    pub pre_low_hz: f64,
    pub pre_low_db: f64,
    pub pre_high_hz: f64,
    pub pre_high_db: f64,
    /// playback loss: one-pole low-pass (0 = none)
    pub loss_hz: f64,
    /// high-pass after the loop (first-order; 0 = none)
    pub dc_hz: f64,
    /// the magnetisation creeps back to the anhysteretic curve with this time constant (0 = none)
    pub relax_ms: f64,
    pub bump_hz: f64,
    pub bump_db: f64,
    pub bump_q: f64,
    pub post_high_hz: f64,
    pub post_high_db: f64,
    pub trim_db: f64,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            a: 0.35, k: 0.45, c: 0.25, alpha: 0.02,
            gain0_db: 0.0, gain_per_db: 1.0, clip: 0.0,
            pre_low_hz: 100.0, pre_low_db: 0.0, pre_high_hz: 3000.0, pre_high_db: 0.0,
            loss_hz: 0.0, dc_hz: 0.0, relax_ms: 0.0,
            bump_hz: 0.0, bump_db: 0.0, bump_q: 1.0,
            post_high_hz: 10000.0, post_high_db: 0.0, trim_db: 0.0,
        }
    }
}

/// L(q) = coth q - 1/q and L'(q) = 1/q^2 - 1/sinh^2 q, exactly (series near 0)
pub fn langevin_exact(q: f64) -> (f64, f64) {
    let aq = q.abs();
    if aq < 0.05 {
        let q2 = q * q;
        let value = q * (1.0 / 3.0 - q2 * (1.0 / 45.0 - q2 * (2.0 / 945.0)));
        let slope = 1.0 / 3.0 - q2 * (1.0 / 15.0 - q2 * (2.0 / 189.0));
        return (value, slope);
    }
    if aq > 20.0 {
        let value = if q > 0.0 { 1.0 } else { -1.0 } - 1.0 / q;
        return (value, 1.0 / (q * q));
    }
    let e = (-2.0 * aq).exp();
    let inv = 1.0 / (1.0 - e);
    let value = (if q > 0.0 { 1.0 } else { -1.0 }) * (1.0 + e) * inv - 1.0 / q;
    let slope = 1.0 / (q * q) - 4.0 * e * inv * inv;
    (value, slope)
}

const LANGEVIN_SIZE: usize = 4096;
const LANGEVIN_RANGE: f64 = 20.0;
const LANGEVIN_STEP: f64 = LANGEVIN_RANGE / LANGEVIN_SIZE as f64;

struct LangevinTable {
    value: Vec<f64>,
    slope: Vec<f64>,
}

fn langevin_table() -> &'static LangevinTable {
    static TABLE: OnceLock<LangevinTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut value = vec![0.0; LANGEVIN_SIZE + 2];
        let mut slope = vec![0.0; LANGEVIN_SIZE + 2];
        for i in 0..=LANGEVIN_SIZE + 1 {
            let (v, s) = langevin_exact(i as f64 * LANGEVIN_STEP);
            value[i] = v;
            slope[i] = s;
        }
        LangevinTable { value, slope }
    })
}

pub fn langevin(q: f64) -> (f64, f64) {
    let t = langevin_table();
    let aq = q.abs();
    if aq >= LANGEVIN_RANGE {
        return (if q > 0.0 { 1.0 } else { -1.0 } - 1.0 / q, 1.0 / (q * q));
    }
    let x = aq / LANGEVIN_STEP;
    let i = x as usize;
    let f = x - i as f64;
    let v = t.value[i] + f * (t.value[i + 1] - t.value[i]);
    let value = if q < 0.0 { -v } else { v };
    let slope = t.slope[i] + f * (t.slope[i + 1] - t.slope[i]);
    (value, slope)
}

/// the Jiles-Atherton loop, one channel; `process` takes the field H (any rate) and returns M
#[derive(Clone, Copy, Debug)]
pub struct Hysteresis {
    pub a: f64,
    pub k: f64,
    pub c: f64,
    pub alpha: f64,
    pub m: f64,
    pub h: f64,
    inv_a: f64,
    c_a: f64,
    ca_a: f64,
    omc: f64,
    omc_k: f64,
    /// per step: m += relax . (Man - m)
    relax: f64,
    man_now: f64,
    ld_now: f64,
}

impl Default for Hysteresis {
    fn default() -> Self {
        Self::new()
    }
}

impl Hysteresis {
    pub fn new() -> Self {
        let mut s = Self {
            a: 0.35, k: 0.45, c: 0.25, alpha: 0.02,
            m: 0.0, h: 0.0,
            inv_a: 0.0, c_a: 0.0, ca_a: 0.0, omc: 0.0, omc_k: 0.0, relax: 0.0,
            man_now: 0.0, ld_now: 1.0 / 3.0,
        };
        s.set(0.35, 0.45, 0.25, 0.02);
        s
    }

    pub fn set(&mut self, a: f64, k: f64, c: f64, alpha: f64) {
        self.a = a;
        self.k = k;
        self.c = c;
        self.alpha = alpha;
        self.inv_a = 1.0 / a;
        self.c_a = c / a;
        self.ca_a = c * alpha / a;
        self.omc = 1.0 - c;
        self.omc_k = self.omc * k;
        let (man, ld) = langevin((self.h + alpha * self.m) * self.inv_a);
        self.man_now = man;
        self.ld_now = ld;
    }

    pub fn set_relax(&mut self, ms: f64, rate: f64) {
        self.relax = if ms > 0.0 { 1.0 - (-1000.0 / (ms * rate)).exp() } else { 0.0 };
    }

    /// switched in on a running signal: start on the anhysteretic curve at the field there
    pub fn prime(&mut self, h_now: f64) {
        self.h = h_now;
        let (mut man, _) = langevin(h_now * self.inv_a);
        man = langevin((h_now + self.alpha * man) * self.inv_a).0;
        self.m = man;
        let (mn, ln) = langevin((self.h + self.alpha * self.m) * self.inv_a);
        self.man_now = mn;
        self.ld_now = ln;
    }

    pub fn reset(&mut self) {
        self.m = 0.0;
        self.h = 0.0;
        self.man_now = 0.0;
        self.ld_now = 1.0 / 3.0;
    }

    fn slope_from(&self, man: f64, ld: f64, mm: f64, delta: f64) -> f64 {
        let d = man - mm;
        let mut irr = 0.0;
        if delta * d > 0.0 {
            let mut den = delta * self.omc_k - self.alpha * d;
            if den.abs() < 1.0e-9 {
                den = if den < 0.0 { -1.0e-9 } else { 1.0e-9 };
            }
            irr = self.omc * d / den;
        }
        let u = self.ca_a * ld;
        (irr + self.c_a * ld) * (1.0 + u * (1.0 + u))
    }

    /// one field step: second-order Runge-Kutta (midpoint) on the field increment
    pub fn process(&mut self, h_new: f64) -> f64 {
        let dh = h_new - self.h;
        let mut mm = self.m;
        if dh != 0.0 {
            let delta = if dh > 0.0 { 1.0 } else { -1.0 };
            let k1 = self.slope_from(self.man_now, self.ld_now, self.m, delta);
            let m_mid = self.m + 0.5 * dh * k1;
            let (man, ld) = langevin((self.h + 0.5 * dh + self.alpha * m_mid) * self.inv_a);
            mm = self.m + dh * self.slope_from(man, ld, m_mid, delta);
        }
        let (man_now, ld_now) = langevin((h_new + self.alpha * mm) * self.inv_a);
        self.man_now = man_now;
        self.ld_now = ld_now;
        if self.relax > 0.0 {
            mm += self.relax * (man_now - mm);
            if mm.abs() < 1.0e-30 {
                mm = 0.0;
            }
        }
        if !mm.is_finite() {
            mm = 0.0;
        }
        self.m = mm.clamp(-1.5, 1.5);
        self.h = h_new;
        self.m
    }
}

const TANH_SIZE: usize = 4096;
const TANH_RANGE: f64 = 8.0;
const TANH_STEP: f64 = TANH_RANGE / TANH_SIZE as f64;

fn tanh_table() -> &'static [f64] {
    static TABLE: OnceLock<Vec<f64>> = OnceLock::new();
    TABLE.get_or_init(|| (0..=TANH_SIZE + 1).map(|i| (i as f64 * TANH_STEP).tanh()).collect())
}

pub fn tanh_fast(x: f64) -> f64 {
    let t = tanh_table();
    let ax = x.abs();
    if ax >= TANH_RANGE {
        return if x > 0.0 { 1.0 } else { -1.0 };
    }
    let p = ax / TANH_STEP;
    let i = p as usize;
    let y = t[i] + (p - i as f64) * (t[i + 1] - t[i]);
    if x < 0.0 { -y } else { y }
}

/// first-order section y = b0 x + b1 x[-1] - a1 y[-1]
#[derive(Clone, Copy, Debug)]
pub struct First {
    pub b0: f64,
    pub b1: f64,
    pub a1: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Default for First {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, a1: 0.0, x1: 0.0, y1: 0.0 }
    }
}

impl First {
    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }
    pub fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.b1 * self.x1 - self.a1 * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
    pub fn shelf(&mut self, sr: f64, hz: f64, db: f64, high: bool) {
        let g = 10.0f64.powf(db / 20.0);
        let t = (PI * hz.min(sr * 0.45) / sr).tan();
        let (c0, c1) = if high { (g + t, t - g) } else { (1.0 + g * t, g * t - 1.0) };
        let d0 = 1.0 + t;
        let d1 = t - 1.0;
        self.b0 = c0 / d0;
        self.b1 = c1 / d0;
        self.a1 = d1 / d0;
    }
    pub fn high_pass(&mut self, sr: f64, hz: f64) {
        let t = (PI * hz.min(sr * 0.45) / sr).tan();
        self.b0 = 1.0 / (1.0 + t);
        self.b1 = -self.b0;
        self.a1 = (t - 1.0) / (1.0 + t);
    }
    pub fn low_pass(&mut self, sr: f64, hz: f64) {
        let t = (PI * hz.min(sr * 0.45) / sr).tan();
        self.b0 = t / (1.0 + t);
        self.b1 = self.b0;
        self.a1 = (t - 1.0) / (1.0 + t);
    }
    pub fn flat(&mut self) {
        self.b0 = 1.0;
        self.b1 = 0.0;
        self.a1 = 0.0;
    }
    /// the state a steady (DC) input x leaves; returns its output for x
    pub fn prime(&mut self, x: f64) -> f64 {
        self.x1 = x;
        self.y1 = x * (self.b0 + self.b1) / (1.0 + self.a1);
        self.y1
    }
}

/// RBJ peaking biquad (double state)
#[derive(Clone, Copy, Debug)]
pub struct Peak {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
    pub x1: f64,
    pub x2: f64,
    pub y1: f64,
    pub y2: f64,
}

impl Default for Peak {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }
}

impl Peak {
    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
    pub fn set(&mut self, sr: f64, hz: f64, db: f64, q: f64) {
        if hz <= 0.0 || db == 0.0 {
            self.b0 = 1.0;
            self.b1 = 0.0;
            self.b2 = 0.0;
            self.a1 = 0.0;
            self.a2 = 0.0;
            return;
        }
        let a = 10.0f64.powf(db / 40.0);
        let w = 2.0 * PI * hz.min(sr * 0.45) / sr;
        let al = w.sin() / (2.0 * q);
        let cw = w.cos();
        let n = 1.0 + al / a;
        self.b0 = (1.0 + al * a) / n;
        self.b1 = -2.0 * cw / n;
        self.b2 = (1.0 - al * a) / n;
        self.a1 = -2.0 * cw / n;
        self.a2 = (1.0 - al / a) / n;
    }
    pub fn prime(&mut self, x: f64) -> f64 {
        self.x1 = x;
        self.x2 = x;
        self.y1 = x * (self.b0 + self.b1 + self.b2) / (1.0 + self.a1 + self.a2);
        self.y2 = self.y1;
        self.y1
    }
    pub fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// the small-signal gain of a loop (M per unit of field) at a record level
pub fn small_signal_gain(md: &Model, field_gain: f64, rate: f64) -> f64 {
    let mut hy = Hysteresis::new();
    hy.set(md.a, md.k, md.c, md.alpha);
    hy.set_relax(md.relax_ms, rate);
    let amp = 1.0e-3 * field_gain;
    let per = ((rate / 1000.0).round() as i32).max(8) as usize;
    let mut sx = 0.0;
    let mut sy = 0.0;
    for i in 0..3 * per {
        let s = (2.0 * PI * i as f64 / per as f64).sin();
        let y = hy.process(amp * s);
        if i >= per {
            sx += s * s;
            sy += s * y;
        }
    }
    let g = sy / sx / amp;
    if g > 1.0e-9 { g } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn langevin_series_matches_the_exact_function() {
        for &q in &[0.001, 0.01, 0.04] {
            let (v, s) = langevin_exact(q);
            let coth = 1.0 / q.tanh();
            assert!((v - (coth - 1.0 / q)).abs() < 1e-9);
            assert!((s - (1.0 / (q * q) - 1.0 / q.sinh().powi(2))).abs() < 1e-9);
        }
    }

    #[test]
    fn langevin_table_is_close_to_the_exact_values() {
        for &q in &[0.1, 1.0, 5.0, 19.0] {
            let (v, s) = langevin(q);
            let (ev, es) = langevin_exact(q);
            assert!((v - ev).abs() < 2e-6, "q = {q}");
            assert!((s - es).abs() < 2e-6, "q = {q}");
        }
    }

    #[test]
    fn tanh_fast_matches_tanh() {
        for &x in &[-7.9, -3.0, -0.5, 0.0, 0.25, 4.0, 100.0] {
            assert!((tanh_fast(x) - x.tanh()).abs() < 4e-7, "x = {x}");
        }
    }

    #[test]
    fn hysteresis_is_bounded_and_returns_to_zero() {
        let mut h = Hysteresis::new();
        h.set_relax(10.0, 48000.0);
        for i in 0..2000 {
            let x = (i as f64 * 0.01).sin();
            let m = h.process(x);
            assert!(m.is_finite() && m.abs() <= 1.5);
        }
        for _ in 0..20000 {
            h.process(0.0);
        }
        assert!(h.m.abs() < 1e-6, "m = {}", h.m);
    }

    #[test]
    fn first_sections() {
        let mut f = First::default();
        f.shelf(48000.0, 1000.0, 6.0, true);
        // DC passes unchanged for a high shelf
        assert!((f.prime(0.5) - 0.5).abs() < 1e-12);
        f.reset();
        f.high_pass(48000.0, 100.0);
        let mut y = 0.0;
        for _ in 0..48000 {
            y = f.process(1.0);
        }
        assert!(y.abs() < 1e-3, "y = {y}");
        f.flat();
        assert_eq!(f.process(0.25), 0.25);
    }

    #[test]
    fn peaking_boost_at_centre() {
        let mut p = Peak::default();
        p.set(48000.0, 1000.0, 6.0, 1.0);
        let w = 2.0 * PI * 1000.0 / 48000.0;
        let (cw, sw) = (w.cos(), w.sin());
        let (zr, zi) = ((2.0 * w).cos(), -(2.0 * w).sin());
        let nr = p.b0 + p.b1 * cw + p.b2 * zr;
        let ni = -p.b1 * sw + p.b2 * zi;
        let dr = 1.0 + p.a1 * cw + p.a2 * zr;
        let di = -p.a1 * sw + p.a2 * zi;
        let mag = ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt();
        assert!((20.0 * mag.log10() - 6.0).abs() < 1e-9);
    }

    #[test]
    fn small_signal_gain_is_positive() {
        let g = small_signal_gain(&Model::default(), 1.0, 48000.0);
        assert!(g.is_finite() && g > 0.0);
    }
}
