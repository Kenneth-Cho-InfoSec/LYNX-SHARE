//! Port of `src/core/PlateReverb.h`.
//!
//! The plate-type reverb engine of FL Studio's shared `Reverb_x64.dll` (clean-room behaviour): mono
//! input, +10^-30 anti-denormal, one-pole high cut, first-order all-pass low cut, four input
//! diffusers, predelay line, a two-half "figure-eight" tank (feedback line × decay, colour shelf,
//! + predelay output, damping one-pole, all-pass, delay × decay, all-pass, delay) and 7 output taps
//! per channel, all in float32. The plugins that host it compute the coefficients themselves and
//! fill the fields; the per-sample routine is the shared one.

pub const LINES: [i32; 12] = [142, 107, 379, 277, 672, 4453, 1800, 3720, 908, 4217, 2656, 3163];
pub const TAPS_L: [i32; 7] = [266, 2974, 1913, 2496, 1690, 187, 1566];
pub const TAPS_R: [i32; 7] = [353, 3627, 1728, 3173, 1811, 335, 621];
pub const COLOUR_FACTOR: [f64; 5] = [0.2, 0.6, 1.0, 1.5, 3.0];

#[derive(Clone, Debug)]
pub struct PlateReverb {
    pub buf: [Vec<f32>; 12],
    pub l: [i32; 12],
    pub p: [i32; 12],
    pub tl: [i32; 7],
    pub tr: [i32; 7],
    pub pre: Vec<f32>,
    pub pp: i32,
    // coefficients: high cut, low cut (0 = off), damping, input diffusers, tank all-passes, decay, colour shelf
    pub c_hc: f32,
    pub c_lc: f32,
    pub c_damp: f32,
    pub c_in: f32,
    pub c1: f32,
    pub c2: f32,
    pub g: f32,
    pub c48: f32,
    pub c44: f32,
    pub s10: f32,
    pub s14: f32,
    pub s18: f32,
    pub s3c: f32,
    pub s40: f32,
    pub s4c: f32,
    pub s50: f32,
    pub s54: f32,
    pub s58: f32,
}

impl Default for PlateReverb {
    fn default() -> Self {
        Self {
            buf: std::array::from_fn(|_| Vec::new()),
            l: [0; 12],
            p: [0; 12],
            tl: [0; 7],
            tr: [0; 7],
            pre: Vec::new(),
            pp: 0,
            c_hc: 1.0,
            c_lc: 0.0,
            c_damp: 1.0,
            c_in: 0.0,
            c1: 0.0,
            c2: 0.0,
            g: 0.0,
            c48: 0.0,
            c44: 0.0,
            s10: 0.0,
            s14: 0.0,
            s18: 0.0,
            s3c: 0.0,
            s40: 0.0,
            s4c: 0.0,
            s50: 0.0,
            s54: 0.0,
            s58: 0.0,
        }
    }
}

impl PlateReverb {
    pub fn new() -> Self {
        Self::default()
    }

    /// after l / pre lengths are set: zeroed lines
    pub fn allocate(&mut self, predelay: i32) {
        for i in 0..12 {
            self.buf[i] = vec![0.0; self.l[i].max(0) as usize];
            self.p[i] = 0;
        }
        self.pre = vec![0.0; if predelay < 1 { 1 } else { predelay as usize }];
        self.pp = 0;
        self.s10 = 0.0;
        self.s14 = 0.0;
        self.s18 = 0.0;
        self.s3c = 0.0;
        self.s40 = 0.0;
        self.s4c = 0.0;
        self.s50 = 0.0;
        self.s54 = 0.0;
        self.s58 = 0.0;
    }

    fn ap(&mut self, i: usize, v: f32, c: f32) -> f32 {
        let p = self.p[i] as usize;
        let w = self.buf[i][p] - c * v;
        self.buf[i][p] = c * w + v;
        self.p[i] = if self.p[i] > 0 { self.p[i] - 1 } else { self.l[i] - 1 };
        w
    }

    fn dl(&mut self, i: usize, v: f32) -> f32 {
        let p = self.p[i] as usize;
        let r = self.buf[i][p];
        self.buf[i][p] = v;
        self.p[i] = if self.p[i] > 0 { self.p[i] - 1 } else { self.l[i] - 1 };
        r
    }

    fn tap(&self, i: usize, off: i32) -> f32 {
        let k = off + self.p[i];
        self.buf[i][(if k >= self.l[i] { k - self.l[i] } else { k }) as usize]
    }

    /// x: mono input (n samples); writes the wet stereo output (not scaled)
    pub fn process(&mut self, x: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        let g = self.g;
        let t1 = 1.0 - g;
        let w74 = t1 * 0.6 + g;
        let w6c = t1 * 0.25 + g;
        let w78 = t1 * 0.7 + g;
        let w68 = t1 * 0.2 + g;
        let w70 = t1 * 0.5 + g;
        for i in 0..n {
            let mut a = ((x[i] + 1.0e-30) - self.s10) * self.c_hc + self.s10;
            self.s10 = a;
            let h = (a - self.s14) * self.c_lc + self.s18;
            self.s18 = a;
            self.s14 = h;
            if self.c_lc != 0.0 {
                a = (a - h) * 0.5 + 1.0e-30;
            }
            for k in 0..4 {
                a = self.ap(k, a, self.c_in);
            }
            let z = self.pre[self.pp as usize];
            self.pre[self.pp as usize] = a;
            self.pp = if self.pp > 0 { self.pp - 1 } else { self.pre.len() as i32 - 1 };
            // half 1
            let mut u = self.buf[11][self.p[11] as usize] * g;
            let mut f = (u - self.s50) * self.c44 + self.s4c;
            self.s4c = u;
            self.s50 = f;
            let mut v = (((f + u) * self.c48 + u + z) - self.s3c) * self.c_damp + self.s3c;
            self.s3c = v;
            let mut w = self.ap(4, v, self.c1);
            let mut r = self.dl(5, w) * g;
            let mut w2 = self.ap(6, r, self.c2);
            self.buf[7][self.p[7] as usize] = w2;
            self.p[7] = if self.p[7] > 0 { self.p[7] - 1 } else { self.l[7] - 1 };
            // half 2
            u = self.buf[7][self.p[7] as usize] * g;
            f = (u - self.s58) * self.c44 + self.s54;
            self.s54 = u;
            self.s58 = f;
            v = (((f + u) * self.c48 + u + z) - self.s40) * self.c_damp + self.s40;
            self.s40 = v;
            w = self.ap(8, v, self.c1);
            r = self.dl(9, w) * g;
            w2 = self.ap(10, r, self.c2);
            self.buf[11][self.p[11] as usize] = w2;
            self.p[11] = if self.p[11] > 0 { self.p[11] - 1 } else { self.l[11] - 1 };
            out_l[i] = (((self.tap(9, self.tl[0]) - w6c * self.tap(9, self.tl[1])) - w78 * self.tap(10, self.tl[2]))
                - w68 * self.tap(11, self.tl[3]))
                + w74 * self.tap(5, self.tl[4])
                + self.tap(6, self.tl[5])
                + w70 * self.tap(7, self.tl[6]);
            out_r[i] = ((((w6c * self.tap(5, self.tr[1]) + self.tap(5, self.tr[0])) - w78 * self.tap(6, self.tr[2]))
                - w68 * self.tap(7, self.tr[3]))
                - w74 * self.tap(9, self.tr[4]))
                + self.tap(10, self.tr[5])
                + w70 * self.tap(11, self.tr[6]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate() -> PlateReverb {
        let mut p = PlateReverb::new();
        for i in 0..12 {
            p.l[i] = LINES[i] + 3;
        }
        p.tl = TAPS_L;
        p.tr = TAPS_R;
        p.c_hc = 0.5;
        p.c_lc = 0.2;
        p.c_damp = 0.4;
        p.c_in = 0.5;
        p.c1 = 0.5;
        p.c2 = 0.5;
        p.g = 0.8;
        p.c48 = 0.6;
        p.c44 = 0.5;
        p.allocate(64);
        p
    }

    #[test]
    fn impulse_produces_a_finite_decaying_tail() {
        let mut p = plate();
        let n = 20000;
        let mut x = vec![0.0f32; n];
        x[0] = 1.0;
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        p.process(&x, &mut l, &mut r, n);
        assert!(l.iter().all(|v| v.is_finite()) && r.iter().all(|v| v.is_finite()));
        let e_early: f32 = l[100..4000].iter().map(|v| v * v).sum();
        let e_late: f32 = l[16000..].iter().map(|v| v * v).sum();
        assert!(e_early > 0.0);
        assert!(e_late < e_early, "the tail decays: {e_early} {e_late}");
        assert!(l.iter().any(|v| v.abs() > 1e-6));
    }

    #[test]
    fn silence_in_silence_out() {
        let mut p = plate();
        let n = 500;
        let x = vec![0.0f32; n];
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        p.process(&x, &mut l, &mut r, n);
        // the +1e-30 anti-denormal reaches the output: silence stays tiny, never NaN
        assert!(l.iter().all(|v| v.abs() < 1e-12));
        assert!(r.iter().all(|v| v.abs() < 1e-12));
    }

    #[test]
    fn left_and_right_differ() {
        let mut p = plate();
        let n = 5000;
        let mut x = vec![0.0f32; n];
        x[0] = 1.0;
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        p.process(&x, &mut l, &mut r, n);
        assert_ne!(l, r);
    }
}
