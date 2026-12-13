//! Port of `src/core/Platter.h` - LYNX's record-wear effect (stylus tracing error, pinch
//! distortion and surface crackle). Header-only DSP, clean-room from rendered behaviour.

use std::f64::consts::PI;

pub const DRIVE: usize = 0;
pub const TRACING_DRIVE: usize = 1;
pub const TRACING_FREQ: usize = 2;
pub const PINCH_DRIVE: usize = 3;
pub const PINCH_FREQ: usize = 4;
pub const CRACKLE_VOLUME: usize = 5;
pub const CRACKLE_DENSITY: usize = 6;
pub const TRACING_ON: usize = 7;
pub const TRACING_WIDTH: usize = 8;
pub const PINCH_ON: usize = 9;
pub const PINCH_WIDTH: usize = 10;
pub const HARD: usize = 11;
pub const MONO: usize = 12;
pub const COUNT: usize = 13;

pub fn band_hz(v: f32) -> f64 {
    50.0 * 360.0f64.powf(v.clamp(0.0, 1.0) as f64)
}
pub fn band_hz_value(hz: f64) -> f32 {
    ((hz.max(1.0) / 50.0).ln() / 360.0f64.ln()).clamp(0.0, 1.0) as f32
}
pub fn band_q(v: f32) -> f64 {
    0.1 + 2.9 * v.clamp(0.0, 1.0) as f64
}
pub fn band_q_value(q: f64) -> f32 {
    ((q - 0.1) / 2.9).clamp(0.0, 1.0) as f32
}
pub fn density(v: f32) -> f64 {
    50.0 * v.clamp(0.0, 1.0) as f64
}
pub fn on(v: f32) -> bool {
    v >= 0.5
}

#[derive(Clone, Copy, Debug)]
pub struct Tuning {
    pub tracing_soft: f64,
    pub tracing_hard: f64,
    pub c2: f64,
    pub c3: f64,
    pub c4: f64,
    pub c5: f64,
    pub pinch_high_pass: bool,
    pub clicks_per_density: f64,
    pub click_peak: f64,
    pub tail_mix: f64,
    pub tail_hz: f64,
    pub tail_q: f64,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            tracing_soft: 1.95,
            tracing_hard: 8.0,
            c2: -1.0976,
            c3: -0.8676,
            c4: 0.3978,
            c5: 0.1527,
            pinch_high_pass: true,
            clicks_per_density: 10.0,
            click_peak: 1.24,
            tail_mix: 0.9,
            tail_hz: 1150.0,
            tail_q: 2.6,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Default for Biquad {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct State {
    s1: f64,
    s2: f64,
}

#[derive(Clone, Copy, Debug)]
struct Band {
    lp: Biquad,
    use_lp: bool,
    hp0: f64,
    hp_a: f64,
    norm: f64,
}

impl Default for Band {
    fn default() -> Self {
        Self { lp: Biquad::default(), use_lp: false, hp0: 1.0, hp_a: 0.0, norm: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct BandState {
    lp: State,
    x1: f64,
    y1: f64,
}

fn biquad(s: &mut State, c: &Biquad, x: f64) -> f64 {
    let y = c.b0 * x + s.s1;
    s.s1 = c.b1 * x - c.a1 * y + s.s2;
    s.s2 = c.b2 * x - c.a2 * y;
    y
}

fn run_band(b: &Band, s: &mut BandState, x: f64) -> f64 {
    let hp = b.hp0 * (x - s.x1) - b.hp_a * s.y1;
    s.x1 = x;
    s.y1 = hp;
    (if b.use_lp { biquad(&mut s.lp, &b.lp, hp) } else { hp }) * b.norm
}

/// complex helpers for the band normalisation (a magnitude only)
fn cmul(ar: f64, ai: f64, br: f64, bi: f64) -> (f64, f64) {
    (ar * br - ai * bi, ar * bi + ai * br)
}
fn cdiv(ar: f64, ai: f64, br: f64, bi: f64) -> (f64, f64) {
    let d = br * br + bi * bi;
    ((ar * br + ai * bi) / d, (ai * br - ar * bi) / d)
}

pub struct Engine {
    pub tuning: Tuning,
    rate: f64,
    band_state: [BandState; 2],
    pinch_state: [State; 2],
    pinch_hp_state: [State; 2],
    tail_state: [State; 2],
    pending: [f64; 2],
    last: [f32; COUNT],
    tracing_c: Band,
    pinch_c: Biquad,
    pinch_hp: Biquad,
    tail_c: Biquad,
    hard_mode: bool,
    use_tracing: bool,
    use_pinch: bool,
    mono_tracing: bool,
    tracing_gain: f64,
    pinch_gain: f64,
    click_prob: f64,
    crackle_gain: f64,
    seed: u32,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Self {
            tuning: Tuning::default(),
            rate: 48000.0,
            band_state: [BandState::default(); 2],
            pinch_state: [State::default(); 2],
            pinch_hp_state: [State::default(); 2],
            tail_state: [State::default(); 2],
            pending: [0.0; 2],
            last: [-1.0; COUNT],
            tracing_c: Band::default(),
            pinch_c: Biquad::default(),
            pinch_hp: Biquad::default(),
            tail_c: Biquad::default(),
            hard_mode: false,
            use_tracing: false,
            use_pinch: false,
            mono_tracing: false,
            tracing_gain: 0.0,
            pinch_gain: 0.0,
            click_prob: 0.0,
            crackle_gain: 0.0,
            seed: 0x2545_f491,
        };
        e.reset();
        e
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.rate = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
        self.reset();
    }

    pub fn reset(&mut self) {
        self.band_state = [BandState::default(); 2];
        self.pinch_state = [State::default(); 2];
        self.pinch_hp_state = [State::default(); 2];
        self.tail_state = [State::default(); 2];
        self.seed = 0x2545_f491;
        self.last = [-1.0; COUNT];
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32; COUNT]) {
        if !self.same(p) {
            self.design(p);
        }
        let d = p[DRIVE].clamp(0.0, 1.0) as f64;
        let crackling = self.crackle_gain > 0.0 && self.click_prob > 0.0;
        if d <= 0.0 && !crackling {
            return;
        }
        for i in 0..n {
            for ch in 0..2 {
                let io = if ch == 0 { &mut *l } else { &mut *r };
                let x = io[i] as f64;
                let mut y = x;
                if d > 0.0 {
                    if self.use_tracing {
                        let u = self.tracing_gain * run_band(&self.tracing_c, &mut self.band_state[ch], x);
                        let t = if self.hard_mode {
                            self.tuning.tracing_hard * u * u
                        } else {
                            self.tuning.tracing_soft * u.abs()
                        };
                        y += if ch == 0 || self.mono_tracing { t } else { -t };
                    }
                    if self.use_pinch {
                        let b = biquad(&mut self.pinch_state[ch], &self.pinch_c, x);
                        if self.pinch_gain > 0.0 {
                            let u = (self.pinch_gain * b).clamp(-2.5, 2.5);
                            let u2 = u * u;
                            let dist = u2 * (self.tuning.c2 + u * (self.tuning.c3 + u * (self.tuning.c4 + u * self.tuning.c5)))
                                / self.pinch_gain;
                            y += if self.tuning.pinch_high_pass {
                                biquad(&mut self.pinch_hp_state[ch], &self.pinch_hp, dist)
                            } else {
                                dist
                            };
                        }
                    }
                }
                if crackling {
                    y += self.crackle(ch);
                }
                io[i] = y as f32;
            }
        }
    }

    fn band(&self, hz: f64, width: f64) -> Band {
        let mut b = Band::default();
        let w3 = width * width * width;
        let fh = hz * 2.0f64.powf(0.35 * w3);
        let fl = hz * 2.0f64.powf(-0.2 * w3);
        b.use_lp = fh < 0.45 * self.rate;
        if b.use_lp {
            let w0 = 2.0 * PI * fh / self.rate;
            let c = w0.cos();
            let al = w0.sin() / (2.0 * 1.5);
            let a0 = 1.0 + al;
            b.lp = Biquad {
                b0: (1.0 - c) / 2.0 / a0,
                b1: (1.0 - c) / a0,
                b2: (1.0 - c) / 2.0 / a0,
                a1: -2.0 * c / a0,
                a2: (1.0 - al) / a0,
            };
        }
        let k = (PI * fl.min(0.45 * self.rate) / self.rate).tan();
        b.hp0 = 1.0 / (1.0 + k);
        b.hp_a = (k - 1.0) / (k + 1.0);
        // the gain at f, from the digital responses
        let theta = -2.0 * PI * hz.min(0.45 * self.rate) / self.rate;
        let (zr, zi) = (theta.cos(), theta.sin());
        let (mut hr, mut hi) = cdiv(
            b.hp0 * (1.0 - zr),
            b.hp0 * (0.0 - zi),
            1.0 + b.hp_a * zr,
            b.hp_a * zi,
        );
        if b.use_lp {
            let (nr, ni) = (
                b.lp.b0 + b.lp.b1 * zr + b.lp.b2 * (2.0 * theta).cos(),
                b.lp.b1 * zi + b.lp.b2 * (2.0 * theta).sin(),
            );
            let (dr, di) = (
                1.0 + b.lp.a1 * zr + b.lp.a2 * (2.0 * theta).cos(),
                b.lp.a1 * zi + b.lp.a2 * (2.0 * theta).sin(),
            );
            let (qr, qi) = cdiv(nr, ni, dr, di);
            let r = cmul(hr, hi, qr, qi);
            hr = r.0;
            hi = r.1;
        }
        let mag = (hr * hr + hi * hi).sqrt();
        b.norm = if mag > 1.0e-9 { 1.0 / mag } else { 1.0 };
        b
    }

    fn resonator(&self, hz: f64, q: f64) -> Biquad {
        let w0 = 2.0 * PI * hz.min(0.45 * self.rate) / self.rate;
        let al = w0.sin() / (2.0 * q.max(0.05));
        let a0 = 1.0 + al;
        Biquad {
            b0: al / a0,
            b1: 0.0,
            b2: -al / a0,
            a1: -2.0 * w0.cos() / a0,
            a2: (1.0 - al) / a0,
        }
    }

    fn same(&self, p: &[f32; COUNT]) -> bool {
        (0..COUNT).all(|k| p[k] == self.last[k])
    }

    fn design(&mut self, p: &[f32; COUNT]) {
        self.last = *p;
        let d = p[DRIVE].clamp(0.0, 1.0) as f64;
        self.hard_mode = on(p[HARD]);
        self.mono_tracing = on(p[MONO]);
        self.use_tracing = on(p[TRACING_ON]);
        self.use_pinch = on(p[PINCH_ON]);
        self.tracing_gain = 2.0 * (p[TRACING_DRIVE] as f64).clamp(0.0, 1.0) * d;
        self.pinch_gain = 2.0 * (p[PINCH_DRIVE] as f64).clamp(0.0, 1.0) * d;
        self.tracing_c = self.band(band_hz(p[TRACING_FREQ]), band_q(p[TRACING_WIDTH]));
        self.pinch_c = self.resonator(band_hz(p[PINCH_FREQ]), band_q(p[PINCH_WIDTH]));
        {
            let w0 = 2.0 * PI * (band_hz(p[PINCH_FREQ]) * 0.25).min(0.45 * self.rate) / self.rate;
            let c = w0.cos();
            let al = w0.sin() / (2.0 * 0.7071);
            let a0 = 1.0 + al;
            self.pinch_hp = Biquad {
                b0: (1.0 + c) / 2.0 / a0,
                b1: -(1.0 + c) / a0,
                b2: (1.0 + c) / 2.0 / a0,
                a1: -2.0 * c / a0,
                a2: (1.0 - al) / a0,
            };
        }
        self.click_prob = self.tuning.clicks_per_density * density(p[CRACKLE_DENSITY]) / self.rate;
        self.crackle_gain = self.tuning.click_peak * (p[CRACKLE_VOLUME] as f64).clamp(0.0, 1.0);
        self.tail_c = self.resonator(self.tuning.tail_hz, self.tuning.tail_q);
    }

    fn uniform(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f64 * (1.0 / 4294967296.0)
    }

    fn crackle(&mut self, ch: usize) -> f64 {
        if ch == 0 {
            self.pending = [0.0; 2];
            if self.uniform() < self.click_prob {
                let a = self.crackle_gain * (0.3 + 0.7 * self.uniform()) * if self.uniform() < 0.5 { -1.0 } else { 1.0 };
                let where_ = self.uniform();
                if where_ < 0.65 {
                    self.pending[0] = a;
                }
                if where_ < 0.3 || where_ >= 0.65 {
                    self.pending[1] = a * 1.41;
                }
            }
        }
        let click = self.pending[ch];
        let tail = biquad(&mut self.tail_state[ch], &self.tail_c, click);
        self.tuning.tail_mix * tail + (1.0 - self.tuning.tail_mix) * click
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knob_laws_and_inverses() {
        assert_eq!(band_hz(0.0), 50.0);
        assert!((band_hz(1.0) - 18000.0).abs() < 1e-9);
        for v in [0.0f32, 0.3, 0.7, 1.0] {
            assert!((band_hz_value(band_hz(v)) - v).abs() < 1e-5);
            assert!((band_q_value(band_q(v)) - v).abs() < 1e-5);
        }
        assert_eq!(density(0.5), 25.0);
        assert!(on(0.5) && !on(0.49));
    }

    #[test]
    fn drive_zero_passes_the_input_untouched() {
        let mut e = Engine::new();
        e.prepare(48000.0);
        let p = [0.0f32; COUNT];
        let mut l = [0.1f32, -0.25, 0.5];
        let mut r = [-0.1f32, 0.25, -0.5];
        let (el, er) = (l, r);
        e.process(&mut l, &mut r, 3, &p);
        assert_eq!(l, el);
        assert_eq!(r, er);
    }

    #[test]
    fn processing_is_finite_and_deterministic() {
        let mut p = [0.0f32; COUNT];
        p[DRIVE] = 0.8;
        p[TRACING_ON] = 1.0;
        p[PINCH_ON] = 1.0;
        p[TRACING_DRIVE] = 0.7;
        p[PINCH_DRIVE] = 0.7;
        p[TRACING_FREQ] = 0.4;
        p[PINCH_FREQ] = 0.3;
        p[CRACKLE_VOLUME] = 1.0;
        p[CRACKLE_DENSITY] = 0.5;
        let run = || {
            let mut e = Engine::new();
            e.prepare(48000.0);
            let mut l: Vec<f32> = (0..2048).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
            let mut r: Vec<f32> = (0..2048).map(|i| (i as f32 * 0.03).cos() * 0.3).collect();
            e.process(&mut l, &mut r, 2048, &p);
            (l, r)
        };
        let (l, r) = run();
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        let (l2, r2) = run();
        assert_eq!(l, l2);
        assert_eq!(r, r2);
        // crackle moved the signal
        assert!(l.iter().zip(0..).any(|(v, i)| (*v - (i as f32 * 0.05).sin() * 0.3).abs() > 1e-4));
    }
}
