//! Port of `src/core/LrCrossover.h`.
//!
//! Linkwitz-Riley crossovers (S. Linkwitz, JAES 24(1), 1976): low = (Butterworth low-pass)²,
//! high = (Butterworth high-pass)² at the same frequency, so |low + high| = 1 (an all-pass).
//! 12 dB/oct = LR2 (one section of Q 0.5 per side, its high side polarity-flipped), 24 = LR4
//! (two of Q 0.7071), 48 = LR8 (four: the 4th-order Butterworth twice). Stereo, no allocation.
//!
//! Round 150 (Pro-MB's slopes): 6 dB/oct = the first-order pair (low + high = 1 exactly) and
//! 36 dB/oct = LR6 (the 3rd-order Butterworth twice: a Q 1 section and a first-order one per
//! Butterworth, the high side polarity-flipped like LR2). 12 / 24 / 48 are unchanged.

use crate::biquad::Biquad;
use std::f64::consts::PI;

pub const MAX_SECTIONS: usize = 4;

#[derive(Clone, Debug)]
pub struct LrSplit {
    pub lp: [Biquad; MAX_SECTIONS],
    pub hp: [Biquad; MAX_SECTIONS],
    pub sections: usize,
    pub flip: bool, // LR2 / LR6: the high side's polarity is flipped so low + high is the all-pass
}

impl Default for LrSplit {
    fn default() -> Self {
        Self {
            lp: [Biquad::new(); MAX_SECTIONS],
            hp: [Biquad::new(); MAX_SECTIONS],
            sections: 2,
            flip: false,
        }
    }
}

impl LrSplit {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn design(&mut self, sr: f64, hz: f64, slope_db_oct: i32) {
        let hz = hz.min(sr * 0.45);
        const Q8: [f64; 4] = [0.54119610, 1.30656296, 0.54119610, 1.30656296];
        self.flip = false;
        if slope_db_oct <= 6 {
            // round 150: the first-order pair
            self.sections = 1;
            let k = (PI * hz / sr).tan();
            let a1 = (k - 1.0) / (k + 1.0);
            self.lp[0].b0 = k / (1.0 + k);
            self.lp[0].b1 = k / (1.0 + k);
            self.lp[0].b2 = 0.0;
            self.lp[0].a1 = a1;
            self.lp[0].a2 = 0.0;
            self.hp[0].b0 = 1.0 / (1.0 + k);
            self.hp[0].b1 = -1.0 / (1.0 + k);
            self.hp[0].b2 = 0.0;
            self.hp[0].a1 = a1;
            self.hp[0].a2 = 0.0;
            return;
        }
        if slope_db_oct > 24 && slope_db_oct <= 36 {
            // round 150: LR6 = (Q 1 section + first-order section)²
            self.sections = 4;
            self.flip = true;
            let k = (PI * hz / sr).tan();
            let a1 = (k - 1.0) / (k + 1.0);
            let mut kk = 0;
            while kk < 4 {
                self.lp[kk].filter(sr, 0, hz, 1.0);
                self.hp[kk].filter(sr, 1, hz, 1.0);
                let l1 = &mut self.lp[kk + 1];
                let h1 = &mut self.hp[kk + 1];
                l1.b0 = k / (1.0 + k);
                l1.b1 = k / (1.0 + k);
                l1.b2 = 0.0;
                l1.a1 = a1;
                l1.a2 = 0.0;
                h1.b0 = 1.0 / (1.0 + k);
                h1.b1 = -1.0 / (1.0 + k);
                h1.b2 = 0.0;
                h1.a1 = a1;
                h1.a2 = 0.0;
                kk += 2;
            }
            return;
        }
        self.sections = if slope_db_oct <= 12 { 1 } else if slope_db_oct <= 24 { 2 } else { 4 };
        self.flip = self.sections == 1;
        for k in 0..self.sections {
            let q = if self.sections == 1 {
                0.5
            } else if self.sections == 2 {
                0.70710678
            } else {
                Q8[k]
            };
            self.lp[k].filter(sr, 0, hz, q);
            self.hp[k].filter(sr, 1, hz, q);
        }
    }

    pub fn reset(&mut self) {
        for b in self.lp.iter_mut().chain(self.hp.iter_mut()) {
            b.reset();
        }
    }

    pub fn run(&mut self, x: f32, channel: usize, lo: &mut f32, hi: &mut f32) {
        *lo = x;
        *hi = x;
        for k in 0..self.sections {
            *lo = self.lp[k].process(*lo, channel);
            *hi = self.hp[k].process(*hi, channel);
        }
        if self.flip {
            // LR2's (LR6's) high side has the opposite polarity: flip it so low + high is the all-pass
            *hi = -*hi;
        }
    }

    /// the split's all-pass (low + high), for keeping the other bands in phase
    pub fn allpass(&mut self, x: f32, channel: usize) -> f32 {
        let (mut lo, mut hi) = (0.0, 0.0);
        self.run(x, channel, &mut lo, &mut hi);
        lo + hi
    }

    pub fn response(&self, high: bool, w: f64) -> num::Complex {
        let mut h = num::Complex::new(1.0, 0.0);
        let z1 = num::Complex::from_polar(1.0, -w);
        let z2 = z1 * z1;
        let s = if high { &self.hp } else { &self.lp };
        for q in s.iter().take(self.sections) {
            h = h * (q.b0 + q.b1 * z1 + q.b2 * z2) / (1.0 + q.a1 * z1 + q.a2 * z2);
        }
        if high && self.flip { -h } else { h }
    }
}

/// Minimal complex number (std has none): only what LrSplit::response needs.
pub mod num {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Complex {
        pub re: f64,
        pub im: f64,
    }

    impl Complex {
        pub const fn new(re: f64, im: f64) -> Self {
            Self { re, im }
        }

        pub fn from_polar(r: f64, theta: f64) -> Self {
            Self::new(r * theta.cos(), r * theta.sin())
        }

        pub fn norm(self) -> f64 {
            (self.re * self.re + self.im * self.im).sqrt()
        }
    }

    impl core::ops::Mul for Complex {
        type Output = Complex;
        fn mul(self, o: Complex) -> Complex {
            Complex::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
        }
    }

    impl core::ops::Div for Complex {
        type Output = Complex;
        fn div(self, o: Complex) -> Complex {
            let d = o.re * o.re + o.im * o.im;
            Complex::new((self.re * o.re + self.im * o.im) / d, (self.im * o.re - self.re * o.im) / d)
        }
    }

    impl core::ops::Add for Complex {
        type Output = Complex;
        fn add(self, o: Complex) -> Complex {
            Complex::new(self.re + o.re, self.im + o.im)
        }
    }

    impl core::ops::Add<f64> for Complex {
        type Output = Complex;
        fn add(self, o: f64) -> Complex {
            Complex::new(self.re + o, self.im)
        }
    }

    impl core::ops::Add<Complex> for f64 {
        type Output = Complex;
        fn add(self, o: Complex) -> Complex {
            Complex::new(self + o.re, o.im)
        }
    }

    impl core::ops::Mul<Complex> for f64 {
        type Output = Complex;
        fn mul(self, o: Complex) -> Complex {
            Complex::new(self * o.re, self * o.im)
        }
    }

    impl core::ops::Neg for Complex {
        type Output = Complex;
        fn neg(self) -> Complex {
            Complex::new(-self.re, -self.im)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_plus_high_is_allpass_unit_magnitude() {
        for slope in [6, 12, 24, 36, 48] {
            let mut s = LrSplit::new();
            s.design(48000.0, 1000.0, slope);
            for i in 0..50 {
                let w = 0.05 * i as f64;
                let l = s.response(false, w);
                let h = s.response(true, w);
                let sum = l + h;
                assert!((sum.norm() - 1.0).abs() < 1e-6, "slope={slope} w={w} sum={}", sum.norm());
            }
        }
    }

    #[test]
    fn time_domain_low_plus_high_is_allpass() {
        for slope in [6, 12, 24, 36, 48] {
            let mut s = LrSplit::new();
            s.design(48000.0, 2000.0, slope);
            let mut sum = Vec::new();
            for i in 0..256 {
                let (mut lo, mut hi) = (0.0, 0.0);
                s.run((i as f32 * 0.1).sin(), 0, &mut lo, &mut hi);
                sum.push(lo + hi);
            }
            // all-pass: energy in equals energy out (steady state)
            let e_in: f32 = (0..256).map(|i| ((i as f32) * 0.1).sin().powi(2)).sum();
            let e_out: f32 = sum[128..].iter().map(|v| v * v).sum::<f32>() * 2.0;
            assert!((e_in - e_out).abs() / e_in < 0.05, "slope={slope} {e_in} {e_out}");
        }
    }

    #[test]
    fn first_order_split_exact_complement() {
        let mut s = LrSplit::new();
        s.design(44100.0, 500.0, 6);
        for i in 0..100 {
            let (mut lo, mut hi) = (0.0, 0.0);
            let x = (i as f32 * 0.3).sin();
            s.run(x, 0, &mut lo, &mut hi);
            assert!((lo + hi - x).abs() < 1e-6);
        }
    }
}
