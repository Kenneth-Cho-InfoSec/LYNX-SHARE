//! Port of `src/core/MinPhaseBand.h` (round 147, Pro-MB parity): Prism Multiband's measured
//! Dynamic phase.
//!
//! A band's gain g acts as a MINIMUM-PHASE filter whose magnitude is the linear-phase one,
//! |F| = 1 + (g − 1)·A(ω), A = the band's crossover magnitudes, and the bands are in cascade.
//! Construction: with Linkwitz-Riley crossovers of order 2n, |L| = 1 / (1 + x_h),
//! |H| = x_l / (1 + x_l), x = (Ω / Ωc)^{2n}, Ω = tan(πf/fs);
//!   |F| = Num(u) / ((1 + x_l)(1 + x_h)), u = Ω^{2n}, Num = (1 + x_l)(1 + x_h) + (g − 1)·x_l
//! and F = S², |S|² = |F|: S's poles are the two Butterworth sets of the crossovers, its zeros
//! the left-half-plane roots of Num(−s²). The analog sections go through the bilinear
//! transform, the DC gain is set exactly, and S is run twice.

use std::f64::consts::PI;
use std::f64::NAN;

include!("minphase_tables.rs");

pub const pi: f64 = 3.14159265358979323846;

/// the prewarped axis of a frequency at a sample rate (capped like LrSplit: 0.45fs)
pub fn warp(hz: f64, sample_rate: f64) -> f64 {
    (pi * hz.min(sample_rate * 0.45) / sample_rate).tan()
}

// ---- a std::complex<double> with the operations these designs use ----
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct C64 {
    pub re: f64,
    pub im: f64,
}

impl C64 {
    pub const fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }
    pub fn polar(r: f64, theta: f64) -> Self {
        Self::new(r * theta.cos(), r * theta.sin())
    }
    pub fn norm(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
    pub fn abs(self) -> f64 {
        self.norm().sqrt()
    }
    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }
    pub fn conj(self) -> Self {
        Self::new(self.re, -self.im)
    }
    /// the principal square root, as libstdc++'s __complex_sqrt computes it
    pub fn sqrt(self) -> Self {
        if self.re == 0.0 && self.im == 0.0 {
            return Self::new(0.0, 0.0);
        }
        let t = ((self.re.abs() + self.norm().sqrt()) / 2.0).sqrt();
        if self.re >= 0.0 {
            Self::new(t, self.im / (2.0 * t))
        } else {
            Self::new(self.im.abs() / (2.0 * t), if self.im >= 0.0 { t } else { -t })
        }
    }
}

impl std::ops::Add for C64 {
    type Output = C64;
    fn add(self, o: C64) -> C64 {
        C64::new(self.re + o.re, self.im + o.im)
    }
}
impl std::ops::Sub for C64 {
    type Output = C64;
    fn sub(self, o: C64) -> C64 {
        C64::new(self.re - o.re, self.im - o.im)
    }
}
impl std::ops::Mul for C64 {
    type Output = C64;
    fn mul(self, o: C64) -> C64 {
        C64::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
}
impl std::ops::Div for C64 {
    type Output = C64;
    fn div(self, o: C64) -> C64 {
        let den = o.re * o.re + o.im * o.im;
        C64::new((self.re * o.re + self.im * o.im) / den, (self.im * o.re - self.re * o.im) / den)
    }
}
impl std::ops::Neg for C64 {
    type Output = C64;
    fn neg(self) -> C64 {
        C64::new(-self.re, -self.im)
    }
}
impl std::ops::Mul<f64> for C64 {
    type Output = C64;
    fn mul(self, k: f64) -> C64 {
        C64::new(self.re * k, self.im * k)
    }
}

// the band's crossover magnitude A at Ω (wl ≤ 0: no lower crossover, wh ≤ 0: no upper one)
pub fn band_share_orders(wl: f64, wh: f64, nl: i32, nh: i32, w: f64) -> f64 {
    let mut a = 1.0;
    if wh > 0.0 {
        a /= 1.0 + (w / wh).powf(2.0 * nh as f64);
    }
    if wl > 0.0 {
        let x = (w / wl).powf(2.0 * nl as f64);
        a *= x / (1.0 + x);
    }
    a
}
pub fn band_share(wl: f64, wh: f64, n: i32, w: f64) -> f64 {
    band_share_orders(wl, wh, n, n, w)
}

/// the magnitude of one band's filter at Ω: 1 + (g − 1)·A
pub fn band_magnitude_orders(wl: f64, wh: f64, nl: i32, nh: i32, g: f64, w: f64) -> f64 {
    1.0 + (g - 1.0) * band_share_orders(wl, wh, nl, nh, w)
}
pub fn band_magnitude(wl: f64, wh: f64, n: i32, g: f64, w: f64) -> f64 {
    band_magnitude_orders(wl, wh, n, n, g, w)
}

// ---- round 150: Pro-MB's other slopes in Dynamic phase ----
/// A side's slope (6 … 48 dB/oct) runs as one of five shapes: m = 1, 2, 4, 6, 8 (the exponent of x
/// in the linear-phase shape 1 / (1 + x^m)).
pub fn dynamic_side_code(db_oct: f64) -> i32 {
    if db_oct < 9.0 {
        1
    } else if db_oct < 18.0 {
        2
    } else if db_oct < 30.0 {
        4
    } else if db_oct < 42.0 {
        6
    } else {
        8
    }
}

/// e, k6, kn for a cut of gDb (≤ 0) on a band of edge ratio r, the other side of order n (1 … 4)
fn six_params(g_db: f64, r: f64, n: i32, e: &mut f64, k6: &mut f64, kn: &mut f64) {
    *e = 1.0;
    *k6 = 1.0;
    *kn = 1.0;
    if g_db >= 0.0 {
        return;
    }
    let lv = ((g_db + 30.0) / 2.0).clamp(0.0, 15.0); // index in −30, −28 … −2, 0
    let li = (lv as i32).min(14) as usize;
    let lf = lv - li as f64;
    let lr = r.max(1.0).ln().clamp(SIX_RATIO[0].ln(), SIX_RATIO[3].ln());
    let mut ri = 0usize;
    while ri < 2 && lr > SIX_RATIO[ri + 1].ln() {
        ri += 1;
    }
    let rf = (lr - SIX_RATIO[ri].ln()) / (SIX_RATIO[ri + 1].ln() - SIX_RATIO[ri].ln());
    let t = &SIX_TABLE[(n.clamp(1, 4) - 1) as usize];
    let mut v = [0.0f64; 3];
    for c in 0..3 {
        let a = t[ri][li][c] + (t[ri][li + 1][c] - t[ri][li][c]) * lf;
        let b = t[ri + 1][li][c] + (t[ri + 1][li + 1][c] - t[ri + 1][li][c]) * lf;
        v[c] = a + (b - a) * rf;
    }
    *e = v[0];
    *k6 = v[1];
    *kn = v[2];
}

/// round 152: Pro-MB's Dynamic phase makes a middle band with even-order sides wider and moves its
/// gain: the band becomes the linear shape 1 + (G − 1)·A at ω_l / k, ω_h · k.
#[allow(clippy::too_many_arguments)]
fn narrow_adjust(wl: &mut f64, wh: &mut f64, ml: i32, mh: i32, g: &mut f64) {
    if *wl <= 0.0 || *wh <= 0.0 || ml < 2 || mh < 2 || *g <= 0.0 {
        return;
    }
    let slope = (3.0 * (ml + mh) as f64).clamp(12.0, 48.0);
    let sf = (slope - 12.0) / 12.0;
    let si = (sf as usize).min(NARROW_SLOPES - 2);
    let st = sf - si as f64;
    let gd = (20.0 * g.log10()).clamp(-30.0, 30.0);
    let mut gi = 0usize;
    while gi < NARROW_GAINS - 2 && gd > NARROW_GAIN_AXIS[gi + 1] {
        gi += 1;
    }
    let gt = (gd - NARROW_GAIN_AXIS[gi]) / (NARROW_GAIN_AXIS[gi + 1] - NARROW_GAIN_AXIS[gi]);
    let lr = (*wh / *wl).max(NARROW_RATIO_AXIS[0]).ln();
    let mut ri = 0usize;
    while ri < NARROW_RATIOS - 2 && lr > NARROW_RATIO_AXIS[ri + 1].ln() {
        ri += 1;
    }
    let rt = (1.0f64).min((lr - NARROW_RATIO_AXIS[ri].ln()) / (NARROW_RATIO_AXIS[ri + 1].ln() - NARROW_RATIO_AXIS[ri].ln()));
    let fade = 1.0 - ((lr - NARROW_RATIO_AXIS[NARROW_RATIOS - 1].ln()) / 4.0f64.ln()).clamp(0.0, 1.0);
    let look = |t: &[[[f32; NARROW_RATIOS]; NARROW_GAINS]; NARROW_SLOPES]| {
        let mut v = 0.0;
        for a in 0..2 {
            for b in 0..2 {
                for c in 0..2 {
                    let wa = if a == 1 { st } else { 1.0 - st };
                    let wb = if b == 1 { gt } else { 1.0 - gt };
                    let wc = if c == 1 { rt } else { 1.0 - rt };
                    v += wa * wb * wc * t[si + a][gi + b][ri + c] as f64;
                }
            }
        }
        v
    };
    let k = 1.0 + (look(&NARROW_K) - 1.0) * fade;
    let dg = look(&NARROW_DG) * fade;
    *wl /= k;
    *wh *= k;
    *g *= 10.0f64.powf(dg / 20.0);
}

/// the analog model of a band with a 6 dB/oct side, as poles, zeros and a high-frequency gain
#[derive(Clone, Copy, Debug)]
pub struct SixDbModel {
    pub zeros: [C64; 10],
    pub poles: [C64; 10],
    pub nz: usize,
    pub np: usize,
    pub k: f64,
    pub dc_target: f64,
}

impl Default for SixDbModel {
    fn default() -> Self {
        Self { zeros: [C64::new(0.0, 0.0); 10], poles: [C64::new(0.0, 0.0); 10], nz: 0, np: 0, k: 1.0, dc_target: 1.0 }
    }
}

impl SixDbModel {
    fn add_butterworth(out: &mut [C64; 10], count: &mut usize, radius: f64, order: i32, times: i32) {
        for _ in 0..times {
            for j in 0..order {
                out[*count] = C64::polar(radius, pi * (2.0 * j as f64 + order as f64 + 1.0) / (2.0 * order as f64));
                *count += 1;
            }
        }
    }
    fn add_quadratic(out: &mut [C64; 10], count: &mut usize, a: f64, c: f64) {
        let d = a * a - 4.0 * c;
        if d >= 0.0 {
            let q = -0.5 * (a + d.sqrt());
            out[*count] = C64::new(q, 0.0);
            *count += 1;
            out[*count] = C64::new(c / q, 0.0);
            *count += 1;
        } else {
            out[*count] = C64::new(-0.5 * a, 0.5 * (-d).sqrt());
            *count += 1;
            out[*count] = C64::new(-0.5 * a, -0.5 * (-d).sqrt());
            *count += 1;
        }
    }

    /// wl / wh ≤ 0: absent; ml / mh: the side codes (1 or 2n); at least one side is 1
    pub fn design(&mut self, wl: f64, wh: f64, ml: i32, mh: i32, g: f64) {
        self.nz = 0;
        self.np = 0;
        self.k = 1.0;
        self.dc_target = if wl <= 0.0 { g } else { 1.0 };
        if wl <= 0.0 {
            // low edge band, 6 dB/oct: (s + g·ω)/(s + ω)
            self.zeros[self.nz] = C64::new(-g * wh, 0.0);
            self.nz += 1;
            self.poles[self.np] = C64::new(-wh, 0.0);
            self.np += 1;
            return;
        }
        if wh <= 0.0 {
            // high edge band: (g·s + ω)/(s + ω)
            self.k = g;
            self.zeros[self.nz] = C64::new(-wl / g, 0.0);
            self.nz += 1;
            self.poles[self.np] = C64::new(-wl, 0.0);
            self.np += 1;
            return;
        }
        let r = wh / wl;
        if ml == 1 && mh == 1 {
            // the bell
            let w0 = (wl * wh).sqrt();
            let sr = r.sqrt();
            let share = (sr / (1.0 + sr)) * (sr / (1.0 + sr));
            let t = 1.0 + (g - 1.0) * share;
            let mut ad = 2.0 * w0;
            let mut an = 2.0 * w0;
            if (g - 1.0).abs() > 1e-9 {
                let u = (1.0e-12f64).max((1.0 - t * g) / (g * (t - g))).sqrt();
                ad = w0 * (u + 1.0 / u);
                an = w0 * (g * u + 1.0 / (g * u));
                if g < 1.0 && an > 2.345 * w0 {
                    an = 2.345 * w0;
                    ad = an / t;
                }
            }
            Self::add_quadratic(&mut self.zeros, &mut self.nz, an, w0 * w0);
            Self::add_quadratic(&mut self.poles, &mut self.np, ad, w0 * w0);
            return;
        }
        // one 6 dB/oct side, the other of order n (m = 2n)
        let six_low = ml == 1;
        let n = ((if six_low { mh } else { ml }) / 2).clamp(1, 4);
        let (mut e, mut k6, mut kn) = (1.0, 1.0, 1.0);
        if g < 1.0 {
            six_params(20.0 * g.max(1e-9).log10(), r, n, &mut e, &mut k6, &mut kn);
        }
        let gg = g.max(1e-9).powf(e);
        if six_low {
            let c = wl / k6; // (G·s + c)/(s + c)
            self.k = gg;
            self.zeros[self.nz] = C64::new(-c / gg, 0.0);
            self.nz += 1;
            self.poles[self.np] = C64::new(-c, 0.0);
            self.np += 1;
            let rp = wh * kn; // Butterworth shelf squared: DC G, HF 1
            Self::add_butterworth(&mut self.zeros, &mut self.nz, rp * gg.powf(0.5 / n as f64), n, 2);
            Self::add_butterworth(&mut self.poles, &mut self.np, rp, n, 2);
            self.k /= gg;
        } else {
            let rp = wl / kn; // squared Butterworth shelf: DC 1, HF G
            Self::add_butterworth(&mut self.zeros, &mut self.nz, rp * gg.powf(-0.5 / n as f64), n, 2);
            Self::add_butterworth(&mut self.poles, &mut self.np, rp, n, 2);
            self.k = gg;
            let c = wh * k6; // (s + G·c)/(s + c): DC G, HF 1
            self.zeros[self.nz] = C64::new(-gg * c, 0.0);
            self.nz += 1;
            self.poles[self.np] = C64::new(-c, 0.0);
            self.np += 1;
            self.k /= gg;
        }
    }

    pub fn magnitude(&self, w: f64) -> f64 {
        let s = C64::new(0.0, w);
        let mut h = C64::new(self.k, 0.0);
        for i in 0..self.nz {
            h = h * (s - self.zeros[i]);
        }
        for i in 0..self.np {
            h = h / (s - self.poles[i]);
        }
        h.abs()
    }
}

/// round 150: one band's magnitude for any side codes (m = 1 … 8)
pub fn band_magnitude_m(wl: f64, wh: f64, ml: i32, mh: i32, g: f64, w: f64, narrow152: bool) -> f64 {
    let low_six = wl > 0.0 && ml == 1;
    let high_six = wh > 0.0 && mh == 1;
    if !low_six && !high_six {
        let (mut wl, mut wh, mut g) = (wl, wh, g);
        if narrow152 {
            narrow_adjust(&mut wl, &mut wh, ml, mh, &mut g);
        }
        return band_magnitude_orders(wl, wh, (ml / 2).max(1), (mh / 2).max(1), g, w);
    }
    let mut m = SixDbModel::default();
    m.design(wl, wh, ml, mh, g);
    m.magnitude(w)
}

#[derive(Clone, Copy, Debug)]
struct Analog {
    c2: f64,
    c1: f64,
    c0: f64,
}

impl Default for Analog {
    fn default() -> Self {
        Self { c2: 0.0, c1: 0.0, c0: 1.0 } // c2·s² + c1·s + c0 (the default: 1)
    }
}

#[derive(Clone, Copy, Debug)]
struct Digital {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Default for Digital {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Band {
    c: [Digital; 8],
    state: [[f64; 2]; 8],
    count: usize,
    gain: f64,
    // round 190px: the last design's pole sections and what they were made from (NaN: none yet)
    pole_key: [f64; 2],
    pole_orders: [i32; 2],
    kept_den: [Analog; 4],
    kept_sections: i32,
}

impl Default for Band {
    fn default() -> Self {
        Self {
            c: [Digital::default(); 8],
            state: [[0.0; 2]; 8],
            count: 0,
            gain: 1.0,
            pole_key: [NAN, NAN],
            pole_orders: [0, 0],
            kept_den: [Analog::default(); 4],
            kept_sections: 0,
        }
    }
}

impl Band {
    // design for gain g (linear) between Ω_l and Ω_h (≤ 0 = absent), crossovers of order 2n (n = 1, 2, 4)
    pub fn design(&mut self, wl: f64, wh: f64, n: i32, g: f64) {
        self.design_orders(wl, wh, n, n, g)
    }

    // the band's two crossovers may have different orders 2·nl (lower) and 2·nh (upper)
    pub fn design_orders(&mut self, wl: f64, wh: f64, nl: i32, nh: i32, g: f64) {
        let n = if wl <= 0.0 { nh } else { nl }; // the edge bands have one crossover
        self.gain = 1.0;
        self.count = 0;
        if wl <= 0.0 && wh <= 0.0 {
            self.gain = g; // a single band: a plain gain
            return;
        }
        let mut zeros = [C64::new(0.0, 0.0); 8];
        let mut poles = [C64::new(0.0, 0.0); 8];
        let mut nz = 0usize;
        let mut np = 0usize;
        fn butterworth(radius: f64, out: &mut [C64; 8], k0: &mut usize, order: i32) {
            for k in 0..order {
                out[*k0] = C64::polar(radius, pi * (2.0 * k as f64 + order as f64 + 1.0) / (2.0 * order as f64));
                *k0 += 1;
            }
        }
        let poles_kept =
            self.pole_key[0] == wl && self.pole_key[1] == wh && self.pole_orders[0] == nl && self.pole_orders[1] == nh;
        if !poles_kept {
            if wh > 0.0 {
                butterworth(wh, &mut poles, &mut np, nh);
            }
            if wl > 0.0 {
                butterworth(wl, &mut poles, &mut np, nl);
            }
        }
        if wl > 0.0 && wh > 0.0 && nl != nh {
            Self::mixed_zeros(wl, wh, nl, nh, g, &mut zeros, &mut nz);
        } else if wl <= 0.0 {
            butterworth(wh * g.powf(0.5 / n as f64), &mut zeros, &mut nz, n); // Num = g + x_h
        } else if wh <= 0.0 {
            butterworth(wl * g.powf(-0.5 / n as f64), &mut zeros, &mut nz, n); // Num = 1 + g·x_l
        } else {
            // ρ t² + (g + ρ) t + 1 = 0, t = x_l, ρ = (Ω_l / Ω_h)^{2n}; stable quadratic roots
            let rho = (wl / wh).powf(2.0 * n as f64);
            let b = C64::new(g + rho, 0.0);
            let sq = C64::new(b.re * b.re - 4.0 * rho, 0.0).sqrt();
            let q = (b + sq) * -0.5; // b > 0, so b + √D never cancels
            let t = [q / C64::new(rho, 0.0), C64::new(1.0, 0.0) / q];
            for tr in t {
                // s^{2n} = (−1)^n · t · Ω_l^{2n}: 2n solutions on a circle, the left-half-plane ones kept
                let radius = wl * tr.abs().powf(0.5 / n as f64);
                let phase = tr.arg() + if n % 2 != 0 { pi } else { 0.0 };
                for k in 0..2 * n {
                    if nz >= 8 {
                        break;
                    }
                    let s = C64::polar(radius, (phase + 2.0 * pi * k as f64) / (2.0 * n as f64));
                    if s.re < 0.0 {
                        zeros[nz] = s;
                        nz += 1;
                    }
                }
            }
        }
        // sections: conjugate pairs, then the real roots two by two, a last real root alone
        let mut num = [Analog::default(); 4];
        let mut den = [Analog::default(); 4];
        let sn = Self::sections(&zeros, nz, &mut num);
        let sd;
        if poles_kept {
            den = self.kept_den;
            sd = self.kept_sections;
        } else {
            sd = Self::sections(&poles, np, &mut den);
            self.kept_den = den;
            self.kept_sections = sd;
            self.pole_key = [wl, wh];
            self.pole_orders = [nl, nh];
        }
        let m = sn.max(sd) as usize;
        for k in 0..m {
            let nn = if k < sn as usize { num[k] } else { Analog::default() };
            let dd = if k < sd as usize { den[k] } else { Analog::default() };
            self.c[k] = Self::bilinear(nn, dd);
        }
        // the DC gain: g for the low band (no lower crossover), 1 otherwise; S carries its square root
        let mut dc = 1.0;
        for k in 0..m {
            let s = &self.c[k];
            dc *= (s.b0 + s.b1 + s.b2) / (1.0 + s.a1 + s.a2);
        }
        let target = (if wl <= 0.0 { g } else { 1.0 }).sqrt();
        let k0 = target / dc;
        self.c[0].b0 *= k0;
        self.c[0].b1 *= k0;
        self.c[0].b2 *= k0;
        for k in 0..m {
            self.c[m + k] = self.c[k]; // F = S²
        }
        self.count = 2 * m;
    }

    /// round 150: any side codes (m = 1 … 8, dynamicSideCode)
    pub fn design_m(&mut self, wl: f64, wh: f64, ml: i32, mh: i32, g: f64, narrow152: bool) {
        let low_six = wl > 0.0 && ml == 1;
        let high_six = wh > 0.0 && mh == 1;
        if !low_six && !high_six {
            let (mut wl, mut wh, mut g) = (wl, wh, g);
            if narrow152 {
                // round 152: the measured narrow-band law
                narrow_adjust(&mut wl, &mut wh, ml, mh, &mut g);
            }
            self.design_orders(wl, wh, (ml / 2).max(1), (mh / 2).max(1), g);
            return;
        }
        self.gain = 1.0;
        let mut m = SixDbModel::default();
        m.design(wl, wh, ml, mh, g);
        let mut num = [Analog::default(); 8];
        let mut den = [Analog::default(); 8];
        let sn = Self::sections10(&m.zeros, m.nz, &mut num);
        let sd = Self::sections10(&m.poles, m.np, &mut den);
        let cnt = sn.max(sd) as usize;
        for i in 0..cnt {
            let nn = if i < sn as usize { num[i] } else { Analog::default() };
            let dd = if i < sd as usize { den[i] } else { Analog::default() };
            self.c[i] = Self::bilinear(nn, dd);
        }
        let mut dc = 1.0;
        for i in 0..cnt {
            let q = &self.c[i];
            dc *= (q.b0 + q.b1 + q.b2) / (1.0 + q.a1 + q.a2);
        }
        let k0 = m.dc_target / dc;
        self.c[0].b0 *= k0;
        self.c[0].b1 *= k0;
        self.c[0].b2 *= k0;
        self.count = cnt;
    }

    pub fn reset(&mut self) {
        self.state = [[0.0; 2]; 8];
    }

    pub fn process(&mut self, x: f64) -> f64 {
        let mut x = x;
        for k in 0..self.count {
            let q = self.c[k];
            let z = &mut self.state[k];
            let y = q.b0 * x + z[0];
            z[0] = q.b1 * x - q.a1 * y + z[1];
            z[1] = q.b2 * x - q.a2 * y;
            x = y;
        }
        x * self.gain
    }

    /// the designed digital response at ω (radians per sample)
    pub fn response(&self, w: f64) -> C64 {
        let mut h = C64::new(self.gain, 0.0);
        let z1 = C64::polar(1.0, -w);
        let z2 = z1 * z1;
        for k in 0..self.count {
            let q = self.c[k];
            h = h * (C64::new(q.b0, 0.0) + z1 * q.b1 + z2 * q.b2)
                / (C64::new(1.0, 0.0) + z1 * q.a1 + z2 * q.a2);
        }
        h
    }

    /// a middle band whose crossovers have different orders: Num in z = (Ω / Ω_l)² is
    /// P(z) = 1 + g·z^nl + ρ·z^nh + ρ·z^(nl+nh), its roots by Aberth's method.
    fn mixed_zeros(wl: f64, wh: f64, nl: i32, nh: i32, g: f64, zeros: &mut [C64; 8], nz: &mut usize) {
        let d = (nl + nh) as usize;
        let rho = (wl / wh).powf(2.0 * nh as f64);
        let mut a = [0.0f64; 9]; // monic coefficients, a[k] for z^k
        a[0] += 1.0;
        a[nl as usize] += g;
        a[nh as usize] += rho;
        a[d] += rho;
        for x in &mut a {
            *x /= rho;
        }
        let mut z = [C64::new(0.0, 0.0); 8];
        let r1 = g.powf(-1.0 / nl as f64);
        let r2 = (g / rho).powf(1.0 / nh as f64);
        for k in 0..nl as usize {
            z[k] = C64::polar(r1, pi * (2.0 * k as f64 + 1.0) / nl as f64 + 0.31);
        }
        for k in 0..nh as usize {
            z[nl as usize + k] = C64::polar(r2, pi * (2.0 * k as f64 + 1.0) / nh as f64 + 0.17);
        }
        for _ in 0..80 {
            let mut worst = 0.0f64;
            for i in 0..d {
                let mut p = C64::new(1.0, 0.0);
                let mut dp = C64::new(0.0, 0.0);
                for k in (0..d).rev() {
                    dp = dp * z[i] + p;
                    p = p * z[i] + C64::new(a[k], 0.0);
                }
                if dp.abs() == 0.0 {
                    continue;
                }
                let ratio = p / dp;
                let mut sum = C64::new(0.0, 0.0);
                for j in 0..d {
                    if j != i {
                        sum = sum + C64::new(1.0, 0.0) / (z[i] - z[j]);
                    }
                }
                let step = ratio / (C64::new(1.0, 0.0) - ratio * sum);
                z[i] = z[i] - step;
                worst = worst.max(step.abs() / z[i].abs().max(1e-300));
            }
            if worst < 1e-14 {
                break;
            }
        }
        for i in 0..d {
            if *nz >= 8 {
                break;
            }
            let mut s = (-z[i]).sqrt() * -wl;
            if s.re > 0.0 {
                s = -s;
            }
            zeros[*nz] = s;
            *nz += 1;
        }
    }

    fn sections(roots: &[C64; 8], n: usize, out: &mut [Analog; 4]) -> i32 {
        let mut k = 0usize;
        let mut reals = [0.0f64; 8];
        let mut nr = 0usize;
        for i in 0..n {
            let r = roots[i];
            if r.im.abs() > 1e-9 * r.abs() {
                if r.im > 0.0 && k < 4 {
                    // one of each conjugate pair
                    out[k] = Analog { c2: 1.0, c1: -2.0 * r.re, c0: r.norm() };
                    k += 1;
                }
            } else {
                reals[nr] = r.re;
                nr += 1;
            }
        }
        let mut i = 0;
        while i + 1 < nr && k < 4 {
            out[k] = Analog { c2: 1.0, c1: -(reals[i] + reals[i + 1]), c0: reals[i] * reals[i + 1] };
            k += 1;
            i += 2;
        }
        if nr % 2 != 0 && k < 4 {
            out[k] = Analog { c2: 0.0, c1: 1.0, c0: -reals[nr - 1] };
            k += 1;
        }
        k as i32
    }

    fn sections10(roots: &[C64; 10], n: usize, out: &mut [Analog; 8]) -> i32 {
        let mut k = 0usize;
        let mut reals = [0.0f64; 10];
        let mut nr = 0usize;
        for i in 0..n {
            let r = roots[i];
            if r.im.abs() > 1e-9 * r.abs() {
                if r.im > 0.0 && k < 8 {
                    out[k] = Analog { c2: 1.0, c1: -2.0 * r.re, c0: r.norm() };
                    k += 1;
                }
            } else {
                reals[nr] = r.re;
                nr += 1;
            }
        }
        let mut i = 0;
        while i + 1 < nr && k < 8 {
            out[k] = Analog { c2: 1.0, c1: -(reals[i] + reals[i + 1]), c0: reals[i] * reals[i + 1] };
            k += 1;
            i += 2;
        }
        if nr % 2 != 0 && k < 8 {
            out[k] = Analog { c2: 0.0, c1: 1.0, c0: -reals[nr - 1] };
            k += 1;
        }
        k as i32
    }

    // s = (1 − z⁻¹) / (1 + z⁻¹) (the axis is already prewarped)
    fn bilinear(n: Analog, d: Analog) -> Digital {
        let second = n.c2 != 0.0 || d.c2 != 0.0;
        let map = |a: Analog| -> (f64, f64, f64) {
            if !second {
                // first order: c1·(1 − z⁻¹) + c0·(1 + z⁻¹)
                (a.c1 + a.c0, a.c0 - a.c1, 0.0)
            } else {
                (a.c2 + a.c1 + a.c0, 2.0 * (a.c0 - a.c2), a.c2 - a.c1 + a.c0)
            }
        };
        let (n0, n1, n2) = map(n);
        let (d0, d1, d2) = map(d);
        Digital { b0: n0 / d0, b1: n1 / d0, b2: n2 / d0, a1: d1 / d0, a2: d2 / d0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db_to_gain(db: f64) -> f64 {
        10.0f64.powf(db / 20.0)
    }
    fn gain_to_db(g: f64) -> f64 {
        20.0 * g.max(1e-15).log10()
    }

    #[test]
    fn measured_dynamic_band_magnitude_and_phase() {
        // Pro-MB 1.3.3 at 48 kHz, Dynamic phase, static band levels: magnitude (dB) and phase
        // (degrees) at 1 kHz
        struct Case {
            lo: f64,
            hi: f64,
            n: i32,
            gain_db: f64,
            mag_db: f64,
            phase_deg: f64,
        }
        let cases = [
            Case { lo: 0.0, hi: 1000.0, n: 2, gain_db: -12.0, mag_db: -4.08, phase_deg: 53.0 },
            Case { lo: 0.0, hi: 1000.0, n: 1, gain_db: -12.0, mag_db: -4.08, phase_deg: 36.8 },
            Case { lo: 0.0, hi: 1000.0, n: 2, gain_db: 12.0, mag_db: 7.93, phase_deg: -53.0 },
            Case { lo: 1000.0, hi: 0.0, n: 2, gain_db: -12.0, mag_db: -4.07, phase_deg: -53.0 },
            Case { lo: 300.0, hi: 3000.0, n: 2, gain_db: -12.0, mag_db: -11.50, phase_deg: 2.6 },
            Case { lo: 300.0, hi: 3000.0, n: 4, gain_db: -12.0, mag_db: -11.99, phase_deg: 2.0 },
        ];
        for c in cases {
            let mut b = Band::default();
            let wl = if c.lo > 0.0 { warp(c.lo, 48000.0) } else { 0.0 };
            let wh = if c.hi > 0.0 { warp(c.hi, 48000.0) } else { 0.0 };
            b.design(wl, wh, c.n, db_to_gain(c.gain_db));
            let h = b.response(2.0 * pi * 1000.0 / 48000.0);
            let mag = gain_to_db(h.abs());
            let ph = h.arg() * 180.0 / pi;
            assert!((mag - c.mag_db).abs() < 0.1, "{mag} vs {}", c.mag_db);
            assert!((ph - c.phase_deg).abs() < 1.0, "{ph} vs {}", c.phase_deg);
            // the designed magnitude is the linear-phase one everywhere
            for hz in [50.0, 200.0, 700.0, 2000.0, 8000.0, 16000.0] {
                let want = band_magnitude(wl, wh, c.n, db_to_gain(c.gain_db), warp(hz, 48000.0));
                assert!((b.response(2.0 * pi * hz / 48000.0).abs() - want).abs() < 1e-6);
            }
            // stable: the impulse response dies away
            b.reset();
            let mut tail = 0.0;
            for i in 0..96000 {
                let y = b.process(if i == 0 { 1.0 } else { 0.0 });
                if i > 90000 {
                    tail += y * y;
                }
            }
            assert!(tail < 1e-20);
        }
    }

    #[test]
    fn kept_poles_design_as_a_fresh_band() {
        // a gain sweep as Prism's dynamic bands make it (every step a new design of the same band),
        // and the crossovers moved half way: each design against a band that never designed before
        struct Case {
            wl: f64,
            wh: f64,
            ml: i32,
            mh: i32,
        }
        let cases = [
            Case { wl: 0.0, wh: 0.31, ml: 0, mh: 4 },
            Case { wl: 0.12, wh: 0.0, ml: 4, mh: 0 },
            Case { wl: 0.05, wh: 0.4, ml: 4, mh: 4 },
            Case { wl: 0.05, wh: 0.4, ml: 2, mh: 8 },
            Case { wl: 0.2, wh: 0.9, ml: 8, mh: 8 },
            Case { wl: 0.08, wh: 0.6, ml: 2, mh: 2 },
        ];
        for c in cases {
            let mut kept = Band::default();
            for step in 0..60 {
                let g = 10.0f64.powf((-24.0 + 0.8 * step as f64) / 20.0);
                let wl = if step < 30 { c.wl } else { c.wl * 1.1 };
                let wh = if step < 30 { c.wh } else { c.wh * 0.9 };
                let mut fresh = Band::default();
                kept.design_m(wl, wh, c.ml, c.mh, g, false);
                fresh.design_m(wl, wh, c.ml, c.mh, g, false);
                let mut same = true;
                for w in [0.01, 0.1, 0.5, 1.0, 2.0, 3.0] {
                    let a = kept.response(w);
                    let b = fresh.response(w);
                    same = same && a.re == b.re && a.im == b.im;
                }
                let mut k2 = kept;
                let mut f2 = fresh;
                k2.reset();
                f2.reset();
                for i in 0..64 {
                    let x = if i == 0 { 1.0 } else { (0.37 * i as f64).sin() };
                    same = same && k2.process(x) == f2.process(x);
                }
                assert!(same);
            }
        }
    }
}
