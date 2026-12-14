//! Port of the part of `src/core/FacetEq.{h,cpp}` that the Anvil Bus engine uses.
//!
//! Boundary: this slice keeps the parameter laws, the band power switch, the analog
//! prototypes and the magnitude-matched digital design for every static shape. The
//! dynamic EQ, the FIR phase modes, the spectral / match / graph helpers, the Waves,
//! API-560, PuigTec and Dispenser laws and the `Effect` wrapper stay in `FacetEq.cpp`
//! and are not part of this port; `design` documents the Waves-law guard it skips.

use crate::effects::EffectParams;

pub const BANDS: usize = 8;
pub const FIELDS_PER_BAND: usize = 5;
pub const SCALE_PARAM: usize = 41;
pub const POWER_PARAM0: usize = 64; // + band
pub const WAVES_LAW_PARAM: usize = 130;
pub const WAVES_BAND_PARAM0: usize = 131; // + band
pub const MAX_SECTIONS: usize = 8; // 96 dB/oct = 16th order
pub const SLOPES: [i32; 9] = [6, 12, 18, 24, 30, 36, 48, 72, 96]; // dB/oct

const PI: f64 = 3.14159265358979323846;

/// The band shapes in the C++ enum's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Off,
    Bell,
    LowShelf,
    HighShelf,
    LowCut,
    HighCut,
    Notch,
    BandPass,
    TiltShelf,
    FlatTilt,
    AllPass,
}

pub const SHAPE_COUNT: usize = 11;

fn shape_from_index(k: i32) -> Shape {
    match k {
        0 => Shape::Off,
        1 => Shape::Bell,
        2 => Shape::LowShelf,
        3 => Shape::HighShelf,
        4 => Shape::LowCut,
        5 => Shape::HighCut,
        6 => Shape::Notch,
        7 => Shape::BandPass,
        8 => Shape::TiltShelf,
        9 => Shape::FlatTilt,
        _ => Shape::AllPass,
    }
}

/// One digital section: `b0 + b1 z^-1 + b2 z^-2` over `1 + a1 z^-1 + a2 z^-2`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Default for Section {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 }
    }
}

/// `band * 5 + field`: 0 shape, 1 frequency, 2 gain, 3 Q, 4 slope.
pub fn param(band: usize, field: usize) -> usize {
    band * FIELDS_PER_BAND + field
}

pub fn shape(v: f32) -> Shape {
    let k = ((v * 16.0).round() as i32).clamp(0, 16);
    if k % 2 == 0 {
        return shape_from_index(k / 2);
    }
    if k == 1 && (v - 1.0 / 16.0).abs() < 0.02 {
        return Shape::FlatTilt;
    }
    if k == 3 && (v - 3.0 / 16.0).abs() < 0.02 {
        return Shape::AllPass;
    }
    shape_from_index(((v * 8.0).round() as i32).clamp(0, 8))
}

pub fn shape_value(s: Shape) -> f32 {
    if s == Shape::FlatTilt {
        return 1.0 / 16.0;
    }
    if s == Shape::AllPass {
        return 3.0 / 16.0;
    }
    (s as i32) as f32 / 8.0
}

pub fn hz(v: f32) -> f64 {
    10.0 * 3000.0f64.powf(v.clamp(0.0, 1.0) as f64)
}

pub fn hz_value(f: f64) -> f32 {
    ((f / 10.0).ln() / 3000.0f64.ln()).clamp(0.0, 1.0) as f32
}

pub fn gain_db(v: f32) -> f64 {
    (v as f64 - 0.5) * 60.0
}

pub fn gain_value(db: f64) -> f32 {
    (db / 60.0 + 0.5).clamp(0.0, 1.0) as f32
}

pub fn q(v: f32) -> f64 {
    0.025 * 1600.0f64.powf(v.clamp(0.0, 1.0) as f64)
}

pub fn q_value(qq: f64) -> f32 {
    ((qq / 0.025).ln() / 1600.0f64.ln()).clamp(0.0, 1.0) as f32
}

pub fn slope_db(v: f32) -> i32 {
    SLOPES[((v * 8.0).round() as i32).clamp(0, 8) as usize]
}

pub fn slope_value(d: i32) -> f32 {
    for (i, s) in SLOPES.iter().enumerate() {
        if *s >= d {
            return i as f32 / 8.0;
        }
    }
    1.0
}

pub fn has_gain(s: Shape) -> bool {
    matches!(s, Shape::Bell | Shape::LowShelf | Shape::HighShelf | Shape::TiltShelf | Shape::FlatTilt)
}

/// The band's power switch (stored as "bypassed", so a zeroed array is on).
pub fn band_power(p: &EffectParams, b: usize) -> bool {
    p[POWER_PARAM0 + b] < 0.5
}

/// Analog section in normalized frequency (`s = jw/w0`): `(n2 s² + n1 s + n0) / (d2 s² + d1 s + d0)`.
#[derive(Clone, Copy, Debug, Default)]
struct Analog {
    n2: f64,
    n1: f64,
    n0: f64,
    d2: f64,
    d1: f64,
    d0: f64,
}

impl Analog {
    fn new(n2: f64, n1: f64, n0: f64, d2: f64, d1: f64, d0: f64) -> Self {
        Self { n2, n1, n0, d2, d1, d0 }
    }
}

/// `(re, im)` complex helpers in f64.
type Cd = (f64, f64);

fn cmul(a: Cd, b: Cd) -> Cd {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

fn cadd(a: Cd, b: Cd) -> Cd {
    (a.0 + b.0, a.1 + b.1)
}

fn cdiv(a: Cd, b: Cd) -> Cd {
    let d = b.0 * b.0 + b.1 * b.1;
    ((a.0 * b.0 + a.1 * b.1) / d, (a.1 * b.0 - a.0 * b.1) / d)
}

fn cnorm(a: Cd) -> f64 {
    a.0 * a.0 + a.1 * a.1
}

fn eval_analog(a: &Analog, w: f64) -> Cd {
    let s: Cd = (0.0, w);
    let s2 = cmul(s, s);
    let num = cadd(cadd(cmul((a.n2, 0.0), s2), cmul((a.n1, 0.0), s)), (a.n0, 0.0));
    let den = cadd(cadd(cmul((a.d2, 0.0), s2), cmul((a.d1, 0.0), s)), (a.d0, 0.0));
    cdiv(num, den)
}

fn mag2(a: &Analog, w: f64) -> f64 {
    cnorm(eval_analog(a, w))
}

fn matched_ok(a: &Analog, w0: f64) -> (Section, bool) {
    let mut s = Section::default();
    let mut ok = true;
    if a.n1 < 0.0 && a.n2 == a.d2 && a.n0 == a.d0 && a.d2 != 0.0 {
        // all pass: no magnitude to match - the bilinear all-pass at the band frequency, same Q
        let qb = 1.0 / a.d1;
        let w = w0.min(0.98 * PI);
        let alpha = w.sin() / (2.0 * qb);
        let c = w.cos();
        let a0 = 1.0 + alpha;
        s.b0 = (1.0 - alpha) / a0;
        s.b1 = -2.0 * c / a0;
        s.b2 = 1.0;
        s.a1 = -2.0 * c / a0;
        s.a2 = (1.0 - alpha) / a0;
        return (s, ok);
    }
    let nyq = PI / w0; // digital Nyquist on the normalized analog axis

    if a.d2 == 0.0 {
        // first order: pole by impulse invariance, zero matched at DC and Nyquist
        let wp = (a.d0 / a.d1 * w0).min(0.999 * PI);
        let p = (-wp).exp();
        let h0 = mag2(a, 0.0).sqrt();
        let hn = mag2(a, nyq).sqrt();
        let sum = h0 * (1.0 - p);
        let diff = hn * (1.0 + p);
        s.b0 = 0.5 * (sum + diff);
        s.b1 = 0.5 * (sum - diff);
        s.a1 = -p;
        return (s, ok);
    }

    // poles of d2 s² + d1 s + d0: natural frequency wp, damping zeta
    let wpn = (a.d0 / a.d2).sqrt();
    let zeta = a.d1 / (2.0 * (a.d0 * a.d2).sqrt());
    let wp = (wpn * w0).min(0.999 * PI);
    let e = (-zeta * wp).exp();
    s.a2 = e * e;
    s.a1 = if zeta <= 1.0 {
        -2.0 * e * ((1.0 - zeta * zeta).sqrt() * wp).cos()
    } else {
        -2.0 * e * ((zeta * zeta - 1.0).sqrt() * wp).cosh()
    };

    // squared magnitude of the denominator as A0 phi0 + A1 phi1 + A2 phi2
    let a0 = (1.0 + s.a1 + s.a2) * (1.0 + s.a1 + s.a2);
    let a1 = (1.0 - s.a1 + s.a2) * (1.0 - s.a1 + s.a2);
    let a2 = -4.0 * s.a2;
    let den = |w: f64| {
        let p1 = (w * 0.5).sin() * (w * 0.5).sin();
        let p0 = 1.0 - p1;
        a0 * p0 + a1 * p1 + a2 * 4.0 * p0 * p1
    };
    let wm = w0.min(0.9 * PI);
    let p1 = (wm * 0.5).sin() * (wm * 0.5).sin();
    let p0 = 1.0 - p1;
    let target = mag2(a, wm / w0) * den(wm);

    if a.n1 == 0.0 && a.n0 == 0.0 {
        // high-pass: double zero at DC, matched at the band frequency
        let k = target.sqrt() / (4.0 * p1);
        s.b0 = k;
        s.b1 = -2.0 * k;
        s.b2 = k;
        return (s, ok);
    }
    if a.n1 == 0.0 && a.n2 != 0.0 && a.n0 != 0.0 {
        // notch: zeros on the unit circle, gain matched at DC
        let wz = ((a.n0 / a.n2).sqrt() * w0).min(0.999 * PI);
        let k = mag2(a, 0.0).sqrt() * (1.0 + s.a1 + s.a2) / (2.0 - 2.0 * wz.cos());
        s.b0 = k;
        s.b1 = -2.0 * k * wz.cos();
        s.b2 = k;
        return (s, ok);
    }

    // numerator matched at DC, Nyquist and the match point
    let b0 = a0 * mag2(a, 0.0);
    let b1 = a1 * mag2(a, nyq);
    let mut b2 = (target - b0 * p0 - b1 * p1) / (4.0 * p0 * p1);

    let sb0 = b0.max(0.0).sqrt();
    let sb1 = b1.max(0.0).sqrt();
    let w = 0.5 * (sb0 + sb1);
    if b2 < -w * w {
        b2 = -w * w;
        ok = false;
    }
    s.b0 = 0.5 * (w + (w * w + b2).sqrt());
    s.b1 = 0.5 * (sb0 - sb1);
    s.b2 = if s.b0 != 0.0 { -b2 / (4.0 * s.b0) } else { 0.0 };
    (s, ok)
}

/// Matched design; when the numerator cannot be realised (cuts near Nyquist), the reciprocal
/// section is designed instead and inverted.
fn matched(a: &Analog, w0: f64) -> Section {
    let (s, ok) = matched_ok(a, w0);
    if ok || a.d2 == 0.0 || a.n2 == 0.0 || a.n0 == 0.0 {
        return s;
    }
    let inv = Analog::new(a.d2, a.d1, a.d0, a.n2, a.n1, a.n0);
    let (r, ok2) = matched_ok(&inv, w0);
    if !ok2 || r.b0 == 0.0 {
        return s;
    }
    Section { b0: 1.0 / r.b0, b1: r.a1 / r.b0, b2: r.a2 / r.b0, a1: r.b1 / r.b0, a2: r.b2 / r.b0 }
}

fn band_q(p: &EffectParams, b: usize) -> f64 {
    q(p[param(b, 3)])
}

/// Butterworth section Qs of an order-n filter, ascending.
fn butterworth_qs(n: i32, qs: &mut [f64]) -> usize {
    let m = (n / 2) as usize;
    for k in 0..m {
        qs[k] = 1.0 / (2.0 * ((2 * k + 1) as f64 * PI / (2.0 * n as f64)).sin());
    }
    qs[..m].sort_by(|a, b| a.partial_cmp(b).unwrap());
    m
}

fn analog_sections(p: &EffectParams, b: usize, out: &mut [Analog], extra_db: f64, keep_flat: bool) -> usize {
    if !band_power(p, b) {
        return 0;
    }
    let sh = shape(p[param(b, 0)]);
    let scale = p[SCALE_PARAM] as f64 * 2.0;
    let g = (gain_db(p[param(b, 2)]) + extra_db) * scale;
    let qv = band_q(p, b);
    let slope = slope_db(p[param(b, 4)]);

    match sh {
        Shape::Off => 0,
        Shape::Bell => {
            // symmetric bell: (s² + s·A/Qb + 1) / (s² + s/(A·Qb) + 1), Qb = Q/√2
            if g.abs() < 1e-9 && !keep_flat {
                return 0;
            }
            let a = 10.0f64.powf(g / 40.0);
            let qb = qv / 2.0f64.sqrt();
            out[0] = Analog::new(1.0, a / qb, 1.0, 1.0, 1.0 / (a * qb), 1.0);
            1
        }
        Shape::LowShelf | Shape::HighShelf | Shape::TiltShelf => {
            if g.abs() < 1e-9 && !keep_flat {
                return 0;
            }
            let tilt = sh == Shape::TiltShelf;
            let gg = if tilt { 2.0 * g } else { g };
            let a = 10.0f64.powf(gg / 40.0);
            let sa = a.sqrt();
            let norm = if tilt { 10.0f64.powf(-g / 20.0) } else { 1.0 };
            let high = sh != Shape::LowShelf;
            if slope <= 6 {
                // first-order shelf, geometric half-gain point at the band frequency
                if high {
                    out[0] = Analog::new(0.0, a * norm, norm, 0.0, 1.0 / a, 1.0);
                } else {
                    out[0] = Analog::new(0.0, norm, a * norm, 0.0, 1.0, 1.0 / a);
                }
                return 1;
            }
            // second-order cookbook shelf, Qs = 0.7071·Q^0.4697 (measured)
            let qs = 0.5f64.sqrt() * qv.powf(0.4697);
            if high {
                out[0] = Analog::new(a * a * norm, a * sa / qs * norm, a * norm, 1.0, sa / qs, a);
            } else {
                out[0] = Analog::new(a * norm, a * sa / qs * norm, a * a * norm, a, sa / qs, 1.0);
            }
            1
        }
        Shape::LowCut | Shape::HighCut => {
            let hp = sh == Shape::LowCut;
            let n = (slope / 6).max(1);
            let mut qs = [0.0f64; 16];
            let m = butterworth_qs(n, &mut qs);
            if p[116] >= 0.5 {
                for k in 0..m {
                    qs[k] *= qv; // every section scaled (Q 1 = Butterworth)
                }
            } else if m > 0 {
                qs[m - 1] *= qv; // the highest-Q section carries the band's resonance
            }
            let mut c = 0;
            for k in 0..m {
                out[c] = if hp {
                    Analog::new(1.0, 0.0, 0.0, 1.0, 1.0 / qs[k], 1.0)
                } else {
                    Analog::new(0.0, 0.0, 1.0, 1.0, 1.0 / qs[k], 1.0)
                };
                c += 1;
            }
            if n % 2 != 0 {
                out[c] = if hp { Analog::new(0.0, 1.0, 0.0, 0.0, 1.0, 1.0) } else { Analog::new(0.0, 0.0, 1.0, 0.0, 1.0, 1.0) };
                c += 1;
            }
            c
        }
        Shape::Notch => {
            let qb = qv / 2.0f64.sqrt();
            out[0] = Analog::new(1.0, 0.0, 1.0, 1.0, 1.0 / qb, 1.0);
            1
        }
        Shape::BandPass => {
            let qb = qv / 2.0f64.sqrt();
            out[0] = Analog::new(0.0, 1.0 / qb, 0.0, 1.0, 1.0 / qb, 1.0);
            1
        }
        Shape::AllPass => {
            let qb = qv / 2.0f64.sqrt();
            out[0] = Analog::new(1.0, -1.0 / qb, 1.0, 1.0, 1.0 / qb, 1.0);
            1
        }
        Shape::FlatTilt => {
            // eight first-order shelves 1.25 octaves apart, each a step of g / 4 dB
            if g.abs() < 1e-9 && !keep_flat {
                return 0;
            }
            let a = 10.0f64.powf((g / 4.0) / 40.0);
            let mut at1 = 1.0;
            for k in 0..8 {
                let c = 2.0f64.powf((k as f64 - 3.5) * 1.25);
                out[k] = Analog::new(0.0, a / c, 1.0, 0.0, 1.0 / (a * c), 1.0);
                at1 *= mag2(&out[k], 1.0).sqrt();
            }
            out[0].n1 /= at1;
            out[0].n0 /= at1;
            8
        }
    }
}

/// The sections of one band at a sample rate; returns how many were written (0 = off / flat).
/// `extra_db` is added to the band's gain (the dynamic EQ's movement).
///
/// Boundary: the Waves design law (`FacetEq.h` [130 … 138]) is not in this slice; the
/// Anvil Bus never sets it, and a band under it writes no sections here.
pub fn design(p: &EffectParams, band: usize, sample_rate: f64, out: &mut [Section; MAX_SECTIONS], extra_db: f64) -> usize {
    if p[WAVES_LAW_PARAM] > 0.0 && p[WAVES_BAND_PARAM0 + band] > 0.0 {
        return 0;
    }
    let mut a = [Analog::default(); MAX_SECTIONS];
    let n = analog_sections(p, band, &mut a, extra_db, false);
    let f0 = hz(p[param(band, 1)]).min(0.4999 * sample_rate);
    let w0 = 2.0 * PI * f0 / sample_rate;
    for k in 0..n {
        out[k] = matched(&a[k], w0);
    }
    n
}

/// The analog prototype's response of one band (dB) - the target the digital design matches.
pub fn analog_db(p: &EffectParams, band: usize, f: f64, extra_db: f64) -> f64 {
    let mut a = [Analog::default(); MAX_SECTIONS];
    let n = analog_sections(p, band, &mut a, extra_db, false);
    let w = f / hz(p[param(band, 1)]);
    let mut m = 1.0;
    for k in 0..n {
        m *= mag2(&a[k], w).sqrt();
    }
    20.0 * m.max(1e-15).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laws_round_trip() {
        for f in [10.0, 100.0, 1000.0, 20000.0] {
            assert!((hz(hz_value(f)) - f).abs() < f * 1e-4);
        }
        for db in [-30.0, -6.0, 0.0, 12.0, 30.0] {
            assert!((gain_db(gain_value(db)) - db).abs() < 1e-4);
        }
        for qq in [0.025, 0.5, 1.0, 10.0, 40.0] {
            assert!((q(q_value(qq)) - qq).abs() < qq * 1e-4);
        }
        assert_eq!(slope_db(slope_value(96)), 96);
        assert_eq!(slope_db(slope_value(6)), 6);
        for s in [Shape::Off, Shape::Bell, Shape::LowShelf, Shape::HighShelf, Shape::LowCut, Shape::HighCut, Shape::Notch, Shape::BandPass, Shape::TiltShelf, Shape::FlatTilt, Shape::AllPass] {
            assert_eq!(shape(shape_value(s)), s, "{s:?}");
        }
        assert!(has_gain(Shape::Bell) && has_gain(Shape::LowShelf) && !has_gain(Shape::LowCut));
    }

    #[test]
    fn bell_design_matches_the_analog_prototype() {
        let mut p: EffectParams = [0.0; crate::effects::MAX_EFFECT_PARAMS];
        p[SCALE_PARAM] = 0.5;
        p[param(0, 0)] = shape_value(Shape::Bell);
        p[param(0, 1)] = hz_value(1000.0);
        p[param(0, 2)] = gain_value(12.0);
        p[param(0, 3)] = q_value(1.0);
        p[param(0, 4)] = slope_value(12);
        let mut s = [Section::default(); MAX_SECTIONS];
        let n = design(&p, 0, 48000.0, &mut s, 0.0);
        assert_eq!(n, 1);
        // the digital magnitude matches the analog one at DC, Nyquist and the band frequency
        for f in [0.0, 1000.0, 24000.0] {
            let w = 2.0 * PI * f / 48000.0;
            let z1 = (w.cos(), -w.sin());
            let z2 = cmul(z1, z1);
            let num = cadd(cadd((s[0].b0, 0.0), cmul((s[0].b1, 0.0), z1)), cmul((s[0].b2, 0.0), z2));
            let den = cadd(cadd((1.0, 0.0), cmul((s[0].a1, 0.0), z1)), cmul((s[0].a2, 0.0), z2));
            let digital = 10.0 * (cnorm(cdiv(num, den))).max(1e-30).log10();
            let analog = analog_db(&p, 0, f.max(1e-9), 0.0);
            assert!((digital - analog).abs() < 0.02, "f {f}: digital {digital} analog {analog}");
        }
    }
}
