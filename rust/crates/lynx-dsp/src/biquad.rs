//! Port of `src/core/Biquad.h`.
//!
//! Biquad (classic formulas from R. Bristow-Johnson's "Audio EQ Cookbook"), in double,
//! stereo (per-channel state). Used by the built-in effects and the mixer tracks' EQ.
//!
//! The C++ has an SSE2 block path and a scalar one; its own comment states the block
//! result equals per-sample `process()`, and the SSE path performs the same double
//! operations in the same order per lane, so the scalar loop here is bit-identical.

const PI: f64 = 3.141592653589793;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Biquad {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
    pub z1: [f64; 2],
    pub z2: [f64; 2],
}

impl Default for Biquad {
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: [0.0; 2],
            z2: [0.0; 2],
        }
    }
}

impl Biquad {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }

    pub fn process(&mut self, x: f32, ch: usize) -> f32 {
        let x = x as f64;
        let y = self.b0 * x + self.z1[ch];
        self.z1[ch] = self.b1 * x - self.a1 * y + self.z2[ch];
        self.z2[ch] = self.b2 * x - self.a2 * y;
        y as f32
    }

    /// both channels of a block, with state in locals (same result as per-sample process())
    pub fn process_block(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        let (mut l1, mut l2) = (self.z1[0], self.z2[0]);
        let (mut r1, mut r2) = (self.z1[1], self.z2[1]);
        let (c0, c1, c2, d1, d2) = (self.b0, self.b1, self.b2, self.a1, self.a2);

        for i in 0..n {
            let xl = l[i] as f64;
            let xr = r[i] as f64;
            let yl = c0 * xl + l1;
            let yr = c0 * xr + r1;
            l1 = c1 * xl - d1 * yl + l2;
            r1 = c1 * xr - d1 * yr + r2;
            l2 = c2 * xl - d2 * yl;
            r2 = c2 * xr - d2 * yr;
            l[i] = yl as f32;
            r[i] = yr as f32;
        }

        self.z1[0] = l1;
        self.z2[0] = l2;
        self.z1[1] = r1;
        self.z2[1] = r2;
    }

    pub fn set(&mut self, nb0: f64, nb1: f64, nb2: f64, a0: f64, na1: f64, na2: f64) {
        self.b0 = nb0 / a0;
        self.b1 = nb1 / a0;
        self.b2 = nb2 / a0;
        self.a1 = na1 / a0;
        self.a2 = na2 / a0;
    }

    /// low/high/band-pass (cookbook); the band-pass has 0 dB gain at the peak
    pub fn filter(&mut self, sr: f64, type_: i32, hz: f64, q: f64) {
        let w = 2.0 * PI * hz.min(sr * 0.45) / sr;
        let cw = w.cos();
        let alpha = w.sin() / (2.0 * q);

        if type_ == 0 {
            self.set((1.0 - cw) / 2.0, 1.0 - cw, (1.0 - cw) / 2.0, 1.0 + alpha, -2.0 * cw, 1.0 - alpha);
        } else if type_ == 1 {
            self.set((1.0 + cw) / 2.0, -(1.0 + cw), (1.0 + cw) / 2.0, 1.0 + alpha, -2.0 * cw, 1.0 - alpha);
        } else {
            self.set(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cw, 1.0 - alpha);
        }
    }

    pub fn peaking(&mut self, sr: f64, hz: f64, q: f64, db: f64) {
        let a = 10.0f64.powf(db / 40.0);
        let w = 2.0 * PI * hz / sr;
        let alpha = w.sin() / (2.0 * q);
        self.set(
            1.0 + alpha * a,
            -2.0 * w.cos(),
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * w.cos(),
            1.0 - alpha / a,
        );
    }

    /// shelf; `slope` is the cookbook's S (1 = steepest without overshoot)
    pub fn shelf(&mut self, sr: f64, hz: f64, db: f64, high: bool, slope: f64) {
        let a = 10.0f64.powf(db / 40.0);
        let w = 2.0 * PI * hz / sr;
        let cw = w.cos();
        // (a slope steeper than the gain allows makes the root negative: the shelf's Q would be
        // infinite and the coefficients NaN. Capped at Q 10, round 111; the cookbook range S <= 1
        // never gets near it.)
        let alpha = w.sin() / 2.0
            * ((a + 1.0 / a) * (1.0 / slope - 1.0) + 2.0).max(0.01).sqrt();
        let sq = 2.0 * a.sqrt() * alpha;

        if high {
            self.set(
                a * ((a + 1.0) + (a - 1.0) * cw + sq),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cw),
                a * ((a + 1.0) + (a - 1.0) * cw - sq),
                (a + 1.0) - (a - 1.0) * cw + sq,
                2.0 * ((a - 1.0) - (a + 1.0) * cw),
                (a + 1.0) - (a - 1.0) * cw - sq,
            );
        } else {
            self.set(
                a * ((a + 1.0) - (a - 1.0) * cw + sq),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cw),
                a * ((a + 1.0) - (a - 1.0) * cw - sq),
                (a + 1.0) + (a - 1.0) * cw + sq,
                -2.0 * ((a - 1.0) + (a + 1.0) * cw),
                (a + 1.0) + (a - 1.0) * cw - sq,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn default_is_passthrough() {
        let mut bq = Biquad::new();
        for i in 0..8 {
            let x = (i as f32) * 0.125 - 0.5;
            assert_eq!(bq.process(x, 0), x);
            assert_eq!(bq.process(x, 1), x);
        }
    }

    #[test]
    fn lowpass_dc_gain_is_one() {
        let mut bq = Biquad::new();
        bq.filter(48000.0, 0, 1000.0, 0.707);
        // DC response = (b0+b1+b2)/(1+a1+a2)
        let dc = (bq.b0 + bq.b1 + bq.b2) / (1.0 + bq.a1 + bq.a2);
        assert!(approx(dc, 1.0, 1e-12), "dc = {dc}");
    }

    #[test]
    fn highpass_dc_gain_is_zero() {
        let mut bq = Biquad::new();
        bq.filter(48000.0, 1, 1000.0, 0.707);
        let dc = (bq.b0 + bq.b1 + bq.b2) / (1.0 + bq.a1 + bq.a2);
        assert!(dc.abs() < 1e-12, "dc = {dc}");
    }

    #[test]
    fn bandpass_peak_gain_is_one() {
        let mut bq = Biquad::new();
        let sr = 48000.0;
        let hz = 1500.0;
        let q = 2.0;
        bq.filter(sr, 2, hz, q);
        // evaluate |H| at the centre frequency
        let w = 2.0 * PI * hz / sr;
        let (cw, sw) = (w.cos(), w.sin());
        // H(e^jw) = (b0 + b1 e^-jw + b2 e^-2jw) / (1 + a1 e^-jw + a2 e^-2jw)
        let (zr, zi) = ((2.0 * w).cos(), -(2.0 * w).sin());
        let nr = bq.b0 + bq.b1 * cw + bq.b2 * zr;
        let ni = -bq.b1 * sw + bq.b2 * zi;
        let dr = 1.0 + bq.a1 * cw + bq.a2 * zr;
        let di = -bq.a1 * sw + bq.a2 * zi;
        let mag = ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt();
        assert!(approx(mag, 1.0, 1e-9), "mag = {mag}");
    }

    #[test]
    fn peaking_boost_is_exact_at_centre() {
        let mut bq = Biquad::new();
        let sr = 48000.0;
        let hz = 1000.0;
        bq.peaking(sr, hz, 1.5, 6.0);
        let w = 2.0 * PI * hz / sr;
        let (cw, sw) = (w.cos(), w.sin());
        let (zr, zi) = ((2.0 * w).cos(), -(2.0 * w).sin());
        let nr = bq.b0 + bq.b1 * cw + bq.b2 * zr;
        let ni = -bq.b1 * sw + bq.b2 * zi;
        let dr = 1.0 + bq.a1 * cw + bq.a2 * zr;
        let di = -bq.a1 * sw + bq.a2 * zi;
        let mag = ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt();
        assert!(approx(20.0 * mag.log10(), 6.0, 1e-9), "mag = {mag}");
    }

    #[test]
    fn shelf_gain_extremes() {
        let mut bq = Biquad::new();
        bq.shelf(48000.0, 2000.0, 6.0, true, 1.0);
        // at Nyquist the high shelf gives +6 dB
        let nyq = (bq.b0 - bq.b1 + bq.b2) / (1.0 - bq.a1 + bq.a2);
        assert!(approx(20.0 * nyq.abs().log10(), 6.0, 1e-9), "nyq = {nyq}");
        let dc = (bq.b0 + bq.b1 + bq.b2) / (1.0 + bq.a1 + bq.a2);
        assert!(approx(dc, 1.0, 1e-12), "dc = {dc}");
    }

    #[test]
    fn block_matches_per_sample() {
        let mut a = Biquad::new();
        a.filter(44100.0, 0, 800.0, 0.9);
        a.peaking(44100.0, 3000.0, 1.0, -4.0);
        let mut b = a;

        let n = 256;
        let mut l: Vec<f32> = (0..n).map(|i| ((i as f32) * 0.37).sin() * 0.8).collect();
        let mut r: Vec<f32> = (0..n).map(|i| ((i as f32) * 0.11).cos() * 0.8).collect();
        let (mut el, mut er) = (l.clone(), r.clone());

        a.process_block(&mut l, &mut r, n);
        for i in 0..n {
            el[i] = b.process(el[i], 0);
            er[i] = b.process(er[i], 1);
        }
        assert_eq!(l, el);
        assert_eq!(r, er);
    }

    #[test]
    fn block_matches_after_state_carries_over() {
        let mut a = Biquad::new();
        a.filter(48000.0, 2, 2200.0, 0.7);
        let mut b = a;
        let mut l1: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) - 0.5).collect();
        let mut r1 = l1.clone();
        let (mut el, mut er) = (l1.clone(), r1.clone());
        a.process_block(&mut l1, &mut r1, 64);
        for i in 0..64 {
            el[i] = b.process(el[i], 0);
            er[i] = b.process(er[i], 1);
        }
        assert_eq!(l1, el);
        assert_eq!(r1, er);
        assert_eq!(a.z1, b.z1);
        assert_eq!(a.z2, b.z2);
    }
}
