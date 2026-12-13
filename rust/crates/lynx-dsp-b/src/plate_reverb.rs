//! Port of `src/core/PlateReverb.h`.
//!
//! The plate-type reverb engine of FL Studio's shared `Shared/Reverb_x64.dll`: mono input, +10^-30 anti-denormal,
//! one-pole high cut, first-order all-pass low cut, four input diffusers, predelay line, a two-half "figure-eight"
//! tank and 7 output taps per channel, all in `f32`.

#[derive(Clone, Debug)]
pub struct PlateReverb {
    pub buf: [Vec<f32>; 12],
    pub l: [i32; 12],
    pub p: [i32; 12],
    pub tl: [i32; 7],
    pub tr: [i32; 7],
    pub pre: Vec<f32>,
    pub pp: i32,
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
    pub const LINES: [i32; 12] = [142, 107, 379, 277, 672, 4453, 1800, 3720, 908, 4217, 2656, 3163];
    pub const TAPS_L: [i32; 7] = [266, 2974, 1913, 2496, 1690, 187, 1566];
    pub const TAPS_R: [i32; 7] = [353, 3627, 1728, 3173, 1811, 335, 621];
    pub const COLOUR_FACTOR: [f64; 5] = [0.2, 0.6, 1.0, 1.5, 3.0];

    pub fn allocate(&mut self, predelay: i32) {
        for i in 0..12 {
            self.buf[i].clear();
            self.buf[i].resize(self.l[i].max(0) as usize, 0.0);
            self.p[i] = 0;
        }
        let pre_len = if predelay < 1 { 1 } else { predelay } as usize;
        self.pre.clear();
        self.pre.resize(pre_len, 0.0);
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

    #[inline]
    pub fn ap(&mut self, i: usize, v: f32, c: f32) -> f32 {
        let p = &mut self.p[i];
        let b = &mut self.buf[i];
        let w = b[*p as usize] - c * v;
        b[*p as usize] = c * w + v;
        *p = if *p > 0 { *p - 1 } else { self.l[i] - 1 };
        w
    }

    #[inline]
    pub fn dl(&mut self, i: usize, v: f32) -> f32 {
        let p = &mut self.p[i];
        let b = &mut self.buf[i];
        let r = b[*p as usize];
        b[*p as usize] = v;
        *p = if *p > 0 { *p - 1 } else { self.l[i] - 1 };
        r
    }

    #[inline]
    pub fn tap(&self, i: usize, off: i32) -> f32 {
        let k = off + self.p[i];
        let idx = if k >= self.l[i] { k - self.l[i] } else { k };
        self.buf[i][idx as usize]
    }

    pub fn process(&mut self, x: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        let t1 = 1.0f32 - self.g;
        let w74 = t1 * 0.6f32 + self.g;
        let w6c = t1 * 0.25f32 + self.g;
        let w78 = t1 * 0.7f32 + self.g;
        let w68 = t1 * 0.2f32 + self.g;
        let w70 = t1 * 0.5f32 + self.g;
        let pre_len = self.pre.len() as i32;
        for i in 0..n {
            let mut a = ((x[i] + 1.0e-30f32) - self.s10) * self.c_hc + self.s10;
            self.s10 = a;
            let h = (a - self.s14) * self.c_lc + self.s18;
            self.s18 = a;
            self.s14 = h;
            if self.c_lc != 0.0f32 {
                a = (a - h) * 0.5f32 + 1.0e-30f32;
            }
            for k in 0..4 {
                a = self.ap(k, a, self.c_in);
            }
            let z = self.pre[self.pp as usize];
            self.pre[self.pp as usize] = a;
            self.pp = if self.pp > 0 { self.pp - 1 } else { pre_len - 1 };
            // half 1
            let mut u = self.buf[11][self.p[11] as usize] * self.g;
            let mut f = (u - self.s50) * self.c44 + self.s4c;
            self.s4c = u;
            self.s50 = f;
            let mut v = (((f + u) * self.c48 + u + z) - self.s3c) * self.c_damp + self.s3c;
            self.s3c = v;
            let mut w = self.ap(4, v, self.c1);
            let mut r = self.dl(5, w) * self.g;
            let mut w2 = self.ap(6, r, self.c2);
            self.buf[7][self.p[7] as usize] = w2;
            self.p[7] = if self.p[7] > 0 { self.p[7] - 1 } else { self.l[7] - 1 };
            // half 2
            u = self.buf[7][self.p[7] as usize] * self.g;
            f = (u - self.s58) * self.c44 + self.s54;
            self.s54 = u;
            self.s58 = f;
            v = (((f + u) * self.c48 + u + z) - self.s40) * self.c_damp + self.s40;
            self.s40 = v;
            w = self.ap(8, v, self.c1);
            r = self.dl(9, w) * self.g;
            w2 = self.ap(10, r, self.c2);
            self.buf[11][self.p[11] as usize] = w2;
            self.p[11] = if self.p[11] > 0 { self.p[11] - 1 } else { self.l[11] - 1 };

            out_l[i] = (((self.tap(9, self.tl[0]) - w6c * self.tap(9, self.tl[1]))
                - w78 * self.tap(10, self.tl[2]))
                - w68 * self.tap(11, self.tl[3]))
                + w74 * self.tap(5, self.tl[4])
                + self.tap(6, self.tl[5])
                + w70 * self.tap(7, self.tl[6]);
            out_r[i] = ((((w6c * self.tap(5, self.tr[1]) + self.tap(5, self.tr[0]))
                - w78 * self.tap(6, self.tr[2]))
                - w68 * self.tap(7, self.tr[3]))
                - w74 * self.tap(9, self.tr[4]))
                + self.tap(10, self.tr[5])
                + w70 * self.tap(11, self.tr[6]);
        }
    }
}
