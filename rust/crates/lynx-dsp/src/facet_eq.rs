//! Port of the part of `src/core/FacetEq.{h,cpp}` that the Anvil Bus engine uses.
//!
//! Boundary: this slice keeps the parameter laws, the band power switch, the analog
//! prototypes and the magnitude-matched digital design for every static shape, plus
//! (rounds 103/128/144/152c/166f) the dynamic-EQ gain law and its time laws, the
//! phase-mode latencies and resolutions, the spectral-dynamics steady-state law,
//! EQ match, the graph picking, the comparative-listen laws and the hidden
//! PuigTec / API-560 / Waves-code / dispersion parameter laws. The FIR phase-mode
//! convolution, the live dynamic/spectral stages and the `Effect` wrapper stay in
//! `FacetEq.cpp`; `design` documents the Waves-law guard it skips.

use crate::effects::EffectParams;

pub const BANDS: usize = 8;
pub const FIELDS_PER_BAND: usize = 5;
pub const SCALE_PARAM: usize = 41;
pub const POWER_PARAM0: usize = 64; // + band
pub const WAVES_LAW_PARAM: usize = 130;
pub const WAVES_BAND_PARAM0: usize = 131; // + band
pub const OUTPUT_PARAM: usize = 40;
pub const RANGE_PARAM0: usize = 42; // + band
pub const THRESHOLD_PARAM0: usize = 50; // + band
pub const ATTACK_PARAM: usize = 58;
pub const RELEASE_PARAM: usize = 59;
pub const PHASE_PARAM: usize = 60;
pub const SOLO_PARAM: usize = 61;
pub const DETECTOR_PARAM: usize = 62;
pub const ANALYZER_PARAM: usize = 63;
pub const PLACEMENT_PARAM0: usize = 72; // + band
pub const AUTO_GAIN_PARAM: usize = 80;
pub const INVERT_PARAM: usize = 81;
pub const PAN_PARAM: usize = 82;
pub const PAN_MODE_PARAM: usize = 83;
pub const SPEC_RANGE_PARAM: usize = 84;
pub const SPEC_SPEED_PARAM: usize = 85;
pub const SPEC_TILT_PARAM: usize = 86;
pub const DISPLAY_RANGE_PARAM: usize = 87;
pub const CHARACTER_PARAM: usize = 88;
pub const RESOLUTION_PARAM: usize = 89;
pub const SPECTRAL_PARAM0: usize = 90; // + band
pub const DENSITY_PARAM0: usize = 98; // + band
pub const SPECTRAL_TILT_PARAM0: usize = 106; // + band
pub const LISTEN_PARAM: usize = 114;
pub const TARGET_LEVEL_PARAM: usize = 115;
pub const CUT_LAW_PARAM: usize = 116;
pub const PARAM_COUNT: usize = 117;
pub const AUTO_THRESHOLD_PARAM0: usize = PARAM_COUNT; // + band (hidden)
pub const AUTO_REVISION_PARAM: usize = AUTO_THRESHOLD_PARAM0 + 8;
pub const DISPERSION_COUNT_PARAM: usize = AUTO_THRESHOLD_PARAM0 + 9;
pub const DISPERSION_FREQ_PARAM: usize = DISPERSION_COUNT_PARAM + 1;
pub const DISPERSION_Q_PARAM: usize = DISPERSION_COUNT_PARAM + 2;
pub const PUIG_LAW_PARAM: usize = DISPERSION_COUNT_PARAM + 3;
pub const PUIG_LATENCY: i32 = 3;
pub const API560_LAW_PARAM: usize = WAVES_BAND_PARAM0 + BANDS;
pub const API560_GAIN_PARAM0: usize = API560_LAW_PARAM + 1; // + slider (10)
pub const STORED_PARAM_COUNT: usize = API560_GAIN_PARAM0 + 10;
pub const MAX_DISPERSION_SECTIONS: i32 = 64;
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

pub fn output_db(v: f32) -> f64 {
    (v as f64 - 0.5) * 48.0
}

pub fn gain_scale(v: f32) -> f64 {
    v as f64 * 2.0
}

pub fn shape_name(s: Shape) -> &'static str {
    ["Off", "Bell", "Low Shelf", "High Shelf", "Low Cut", "High Cut", "Notch", "Band Pass", "Tilt Shelf", "Flat Tilt", "All Pass"][s as usize]
}

/// The shapes in the editor menu's order (the reference's order).
pub fn menu_shapes() -> [Shape; SHAPE_COUNT - 1] {
    [Shape::Bell, Shape::LowShelf, Shape::LowCut, Shape::HighShelf, Shape::HighCut, Shape::Notch, Shape::BandPass, Shape::TiltShelf, Shape::FlatTilt, Shape::AllPass]
}

/// 0 clean, 1 subtle, 2 warm.
pub fn character(v: f32) -> i32 {
    ((v * 2.0).round() as i32).clamp(0, 2)
}

pub fn character_sample(c: i32, x: f32) -> f32 {
    if c == 1 {
        return x / (1.0f32 + 0.12f32 * x * x).sqrt();
    }
    if c == 2 {
        return x / (1.0f32 + 0.3f32 * x * x).sqrt() * (1.0f32 + 0.02f32 * x.min(1.0f32 * 1.0).mul_add(x, 0.0).min(1.0));
    }
    x
}

pub fn dispersion_sections(v: f32) -> i32 {
    ((v as f64 * MAX_DISPERSION_SECTIONS as f64).round() as i32).clamp(0, MAX_DISPERSION_SECTIONS)
}

/// 0 off, 1 stage, 2 stage + 60 Hz mains, 3 stage + 50 Hz mains.
pub fn puig_law(v: f32) -> i32 {
    if v > 0.0 { ((v * 16.0).round() as i32).clamp(0, 3) } else { 0 }
}

pub fn puig_law_value(k: i32) -> f32 {
    k.clamp(0, 3) as f32 / 16.0
}

/// The PuigTec stage's waveshaper on one sample (unity gain at low level).
pub fn puig_shape(y: f64) -> f64 {
    const S: f64 = 3.32662;
    const G: f64 = 0.0411740;
    const C: f64 = 0.214359;
    const K: f64 = 2.44709;
    let v = S * y;
    (v + G * C * v / (G * v.abs() + C) * (1.0 + K * G * v)) / ((1.0 + G) * S)
}

pub fn api560_gain_value(db: f64) -> f32 {
    ((db + 12.0) / 24.0).clamp(0.0, 1.0) as f32
}

pub fn api560_gain_db(v: f32) -> f64 {
    24.0 * (v as f64).clamp(0.0, 1.0) - 12.0
}

/// The Waves design code (0 off … 15 q10PqBellX; `WaveCode` in FacetEq.h).
pub fn wave_code(v: f32) -> i32 {
    if v > 0.0 { ((v * 64.0).round() as i32).clamp(0, 15) } else { 0 }
}

pub fn wave_code_value(code: i32) -> f32 {
    code.clamp(0, 15) as f32 / 64.0
}

// ---- round 103: dynamic EQ laws, phase modes, solo, detector -------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    ZeroLatency,
    Natural,
    Linear,
}
pub const PHASE_COUNT: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Analyzer {
    Off,
    Pre,
    Post,
    Both,
}

pub fn range_db(v: f32) -> f64 {
    ((v.clamp(0.0, 1.0) as f64) - 0.5) * 60.0
}

pub fn range_value(db: f64) -> f32 {
    (db / 60.0 + 0.5).clamp(0.0, 1.0) as f32
}

pub fn threshold_db(v: f32) -> f64 {
    -80.0 + 80.0 * v.clamp(0.0, 1.0) as f64
}

pub fn threshold_value(db: f64) -> f32 {
    ((db + 80.0) / 80.0).clamp(0.0, 1.0) as f32
}

pub fn attack_ms(v: f32) -> f64 {
    0.25 * 200.0f64.powf(v.clamp(0.0, 1.0) as f64)
}

pub fn release_ms(v: f32) -> f64 {
    20.0 * 200.0f64.powf(v.clamp(0.0, 1.0) as f64)
}

pub fn phase(v: f32) -> Phase {
    match ((v * (PHASE_COUNT as f32 - 1.0)).round() as i32).clamp(0, 2) {
        1 => Phase::Natural,
        2 => Phase::Linear,
        _ => Phase::ZeroLatency,
    }
}

pub fn phase_value(p: Phase) -> f32 {
    p as i32 as f32 / (PHASE_COUNT as f32 - 1.0)
}

pub fn phase_name(p: Phase) -> &'static str {
    ["Zero Latency", "Natural Phase", "Linear Phase"][p as usize]
}

pub fn solo_band(v: f32) -> i32 {
    ((v * BANDS as f32).round() as i32).clamp(0, BANDS as i32) - 1
}

pub fn solo_value(band: i32) -> f32 {
    if band < 0 { 0.0 } else { (band + 1) as f32 / BANDS as f32 }
}

pub fn sidechain_detector(v: f32) -> bool {
    v >= 0.5
}

pub fn analyzer(v: f32) -> Analyzer {
    match ((v * 3.0).round() as i32).clamp(0, 3) {
        1 => Analyzer::Pre,
        2 => Analyzer::Post,
        3 => Analyzer::Both,
        _ => Analyzer::Off,
    }
}

pub fn analyzer_value(a: Analyzer) -> f32 {
    a as i32 as f32 / 3.0
}

pub fn is_dynamic(p: &EffectParams, b: usize) -> bool {
    has_gain(shape(p[param(b, 0)])) && band_power(p, b) && range_db(p[RANGE_PARAM0 + b]).abs() > 0.01
}

/// The dynamic gain (dB) for a detector level (dB, sine peak): 0 below the knee, then
/// 1 dB per dB over the threshold (10 dB soft knee), clamped at the range.
pub fn dynamic_gain_db(level: f64, threshold: f64, range: f64) -> f64 {
    let x = level - threshold;
    const KNEE: f64 = 10.0;
    let over = if x <= -0.5 * KNEE { 0.0 } else if x < 0.5 * KNEE { (x + 0.5 * KNEE) * (x + 0.5 * KNEE) / (2.0 * KNEE) } else { x };
    if range < 0.0 { -(-range).min(over) } else { range.min(over) }
}

// ---- round 103/144: phase-mode latency and linear-phase resolution -------------------------

pub const RESOLUTION_COUNT: usize = 5;
const NATURAL_BLOCK: i32 = 128;
const NATURAL_DELAY: i32 = 192;
const LINEAR_BLOCK: i32 = 1024;

/// The FIR grid factor: 1 up to 48 kHz, 2 up to 96 kHz, 4 above.
pub fn rate_factor(sr: f64) -> i32 {
    if sr <= 50000.0 { 1 } else if sr <= 100000.0 { 2 } else { 4 }
}

pub fn resolution(v: f32) -> i32 {
    ((v.clamp(0.0, 1.0) * 4.0).round() as i32).clamp(0, RESOLUTION_COUNT as i32 - 1)
}

pub fn resolution_value(r: i32) -> f32 {
    r.clamp(0, RESOLUTION_COUNT as i32 - 1) as f32 / 4.0
}

pub fn resolution_name(r: i32) -> &'static str {
    ["Low", "Medium", "High", "Very High", "Maximum"][r.clamp(0, RESOLUTION_COUNT as i32 - 1) as usize]
}

pub fn linear_half_taps(r: i32, sample_rate: f64) -> i32 {
    const HALF: [i32; RESOLUTION_COUNT] = [2048, 4096, 8192, 16384, 65536];
    HALF[r.clamp(0, RESOLUTION_COUNT as i32 - 1) as usize] * rate_factor(sample_rate)
}

pub fn latency_for(p: Phase, sample_rate: f64, r: i32) -> i32 {
    let f = rate_factor(sample_rate);
    match p {
        Phase::Natural => (NATURAL_BLOCK + NATURAL_DELAY) * f,
        Phase::Linear => LINEAR_BLOCK * f + linear_half_taps(r, sample_rate),
        Phase::ZeroLatency => 0,
    }
}

// ---- round 128: placement, pan, display laws ------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Stereo,
    Left,
    Right,
    Mid,
    Side,
}
pub const PLACEMENT_COUNT: usize = 5;

pub fn placement(v: f32) -> Placement {
    match ((v * (PLACEMENT_COUNT as f32 - 1.0)).round() as i32).clamp(0, 4) {
        1 => Placement::Left,
        2 => Placement::Right,
        3 => Placement::Mid,
        4 => Placement::Side,
        _ => Placement::Stereo,
    }
}

pub fn placement_value(p: Placement) -> f32 {
    p as i32 as f32 / (PLACEMENT_COUNT as f32 - 1.0)
}

pub fn placement_name(p: Placement) -> &'static str {
    ["Stereo", "Left", "Right", "Mid", "Side"][p as usize]
}

pub fn pan_amount(v: f32) -> f64 {
    (v as f64 * 2.0 - 1.0).clamp(-1.0, 1.0)
}

pub fn pan_mid_side(v: f32) -> bool {
    v >= 0.5
}

pub fn analyzer_range_db(v: f32) -> f64 {
    60.0 + 30.0 * ((v * 2.0).round() as i32).clamp(0, 2) as f64
}

pub fn analyzer_speed(v: f32) -> i32 {
    ((v * 4.0).round() as i32).clamp(0, 4)
}

pub fn analyzer_tilt_db(v: f32) -> f64 {
    1.5 * ((v * 4.0).round() as i32).clamp(0, 4) as f64
}

pub fn display_range_db(v: f32) -> f64 {
    [3.0, 6.0, 12.0, 30.0][((v * 3.0).round() as i32).clamp(0, 3) as usize]
}

pub fn display_range_value(db: f64) -> f32 {
    if db <= 4.5 { 0.0 } else if db <= 9.0 { 1.0 / 3.0 } else if db <= 21.0 { 2.0 / 3.0 } else { 1.0 }
}

// ---- round 166f: graph picking, comparative listen -----------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GraphHit {
    pub band: i32,
    pub range: bool,
}

/// What a press on the graph grabs: a node's radius always wins (moving a band);
/// a dynamic band's range handle is its own smaller target, the selected band's
/// first on a tie. Band -1: nothing. Callers pass radii 11 px / 6 px (the C++ defaults).
pub fn pick_graph_target(node_x: &[f32], node_y: &[f32], on: &[bool], dynamic: &[bool], range_x: &[f32], range_y: &[f32], count: usize, selected_band: i32, px: f32, py: f32, node_radius: f32, range_radius: f32) -> GraphHit {
    let dist = |x: f32, y: f32| (x - px).hypot(y - py);
    let mut hit = GraphHit::default();
    let mut best = node_radius;
    for b in 0..count {
        if on[b] {
            let d = dist(node_x[b], node_y[b]);
            if d < best { best = d; hit = GraphHit { band: b as i32, range: false }; }
        }
    }
    if hit.band >= 0 { return hit; }
    best = range_radius;
    for b in 0..count {
        if on[b] && dynamic[b] {
            let d = dist(range_x[b], range_y[b]) - if b as i32 == selected_band { 0.01 } else { 0.0 };
            if d < best { best = d; hit = GraphHit { band: b as i32, range: true }; }
        }
    }
    hit
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listen {
    Eq,
    Source,
    Target,
}

pub fn listen(v: f32) -> Listen {
    if v < 0.25 { Listen::Eq } else if v < 0.75 { Listen::Source } else { Listen::Target }
}

pub fn listen_value(l: Listen) -> f32 {
    match l { Listen::Eq => 0.0, Listen::Source => 0.5, Listen::Target => 1.0 }
}

pub fn listen_name(l: Listen) -> &'static str {
    match l { Listen::Eq => "EQ", Listen::Source => "Source", Listen::Target => "Target" }
}

pub fn listens_to_target(p: &EffectParams) -> bool {
    listen(p[LISTEN_PARAM]) == Listen::Target
}

/// The level-match gain (linear) for the target from the two mean powers (0 power: unity, ±24 dB clamp).
pub fn target_match_gain(source_power: f64, target_power: f64) -> f64 {
    const FLOOR: f64 = 1e-10;
    if !(source_power > FLOOR) || !(target_power > FLOOR) { return 1.0; }
    (source_power / target_power).sqrt().clamp(0.0630957, 15.8489)
}

// ---- rounds 190jh/190js/190lg: the automatic threshold laws --------------------------------

pub const AUTO_FLOOR_DB: f64 = -39.7;
pub const AUTO_DECAY_DB_PER_SECOND: f64 = 1.70;
pub const AUTO_KNEE_DB: f64 = 30.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoLaw {
    pub floor_db: f64,
    pub decay_db_per_second: f64,
    pub knee_db: f64,
    pub top_offset_db: f64,
    pub top_rise_ms: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub knee_per_range: f64,
}

pub fn auto_law() -> AutoLaw {
    AutoLaw { floor_db: AUTO_FLOOR_DB, decay_db_per_second: AUTO_DECAY_DB_PER_SECOND, knee_db: AUTO_KNEE_DB, top_offset_db: 0.0, top_rise_ms: 0.0, attack_ms: 0.0, release_ms: 0.0, knee_per_range: 1.53 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoLaw1 {
    pub thr_k: f64,
    pub thr_off: f64,
    pub knee_k: f64,
    pub env_sec: f64,
    pub floor: f64,
    pub t0: f64,
    pub t1: f64,
    pub t2a: f64,
    pub t2r: f64,
    pub rel_curve: f64,
}

impl Default for AutoLaw1 {
    fn default() -> Self {
        Self { thr_k: 1.0, thr_off: 0.0, knee_k: 1.53, env_sec: 10.0, floor: 0.01, t0: 1.0, t1: 0.65, t2a: 0.05, t2r: 0.6, rel_curve: 3.32 }
    }
}

pub fn auto_law1() -> AutoLaw1 {
    AutoLaw1::default()
}

fn knee_over(x: f64, knee: f64) -> f64 {
    if x <= -0.5 * knee { 0.0 } else if x < 0.5 * knee { (x + 0.5 * knee) * (x + 0.5 * knee) / (2.0 * knee) } else { x }
}

pub fn auto_dynamic_gain_db1(rel: f64, range: f64) -> f64 {
    let l = auto_law1();
    let x = rel + l.thr_k * range.abs() - l.thr_off;
    let knee = (l.knee_k * range.abs()).max(0.01);
    let over = knee_over(x, knee);
    if range < 0.0 { -(-range).min(over) } else { range.min(over) }
}

pub fn auto_threshold(p: &EffectParams, b: usize) -> bool {
    b < BANDS && p[AUTO_THRESHOLD_PARAM0 + b] >= 0.5
}

pub fn auto_dynamic_gain_db(level: f64, top: f64, range: f64) -> f64 {
    let x = level - (top - range.abs());
    let a = auto_law();
    let knee = (if a.knee_per_range > 0.0 { a.knee_per_range * range.abs() } else { a.knee_db }).max(0.01);
    let over = knee_over(x, knee);
    if range < 0.0 { -(-range).min(over) } else { range.min(over) }
}

// ---- round 152c: spectral dynamics (steady-state law) ---------------------------------------

pub fn is_spectral(p: &EffectParams, b: usize) -> bool {
    is_dynamic(p, b) && p[SPECTRAL_PARAM0 + b] >= 0.5
}

pub fn density(v: f32) -> f64 {
    (v as f64).clamp(0.0, 1.0)
}

pub fn spectral_latency(sample_rate: f64) -> i32 {
    5120 * rate_factor(sample_rate)
}

fn share_params(p: &EffectParams, b: usize) -> (EffectParams, f64) {
    let mut q = *p;
    let range = range_db(p[RANGE_PARAM0 + b]);
    q[param(b, 2)] = gain_value(range.clamp(-30.0, 30.0));
    q[SCALE_PARAM] = 0.5;
    let f0 = hz(p[param(b, 1)]);
    let mut reference = 0.0f64;
    for f in [f0, 20.0, 20000.0] {
        let v = analog_db(&q, b, f, 0.0);
        if v.abs() > reference.abs() { reference = v; }
    }
    (q, reference)
}

/// The steady-state gain (dB) of a spectral band on partials: `level_db` is each
/// partial's sine-peak level at `freqs[i]`; writes the gain of each into `out_db`.
pub fn spectral_gains_db(p: &EffectParams, b: usize, _sample_rate: f64, freqs: &[f64], level_db: &[f64], out_db: &mut [f64]) {
    let n = freqs.len();
    let (q, reference) = share_params(p, b);
    let f0 = hz(p[param(b, 1)]);
    let tilt = p[SPECTRAL_TILT_PARAM0 + b] >= 0.5;
    let mut shares = vec![0.0f64; n];
    let mut weighted = vec![0.0f64; n];
    for i in 0..n {
        shares[i] = if reference.abs() < 1e-6 { 0.0 } else { (analog_db(&q, b, freqs[i], 0.0) / reference).clamp(0.0, 1.0) };
        weighted[i] = level_db[i] + 0.181 * 20.0 * shares[i].max(1e-4).log10() + if tilt { 4.5 * (freqs[i] / f0).log2() } else { 0.0 };
    }
    let threshold = threshold_db(p[THRESHOLD_PARAM0 + b]);
    let range = range_db(p[RANGE_PARAM0 + b]);
    let mut wmax = -400.0f64;
    for i in 0..n { if shares[i] > 0.02 { wmax = wmax.max(weighted[i]); } }
    let t = (threshold - 30.47).max(wmax - 11.58);
    let depth = range.abs();
    for i in 0..n {
        let over = if shares[i] > 1e-4 { (1.066 * (weighted[i] - t)).max(0.0) } else { 0.0 };
        let v = (depth * shares[i].powf(2.18)).min(over);
        out_db[i] = if range < 0.0 { -v } else { v };
    }
}

// ---- responses and auto gain ---------------------------------------------------------------

fn eval_digital_db(s: &Section, w: f64) -> f64 {
    let z1: Cd = (w.cos(), -w.sin());
    let z2 = cmul(z1, z1);
    let num = cadd(cadd((s.b0, 0.0), cmul((s.b1, 0.0), z1)), cmul((s.b2, 0.0), z2));
    let den = cadd(cadd((1.0, 0.0), cmul((s.a1, 0.0), z1)), cmul((s.a2, 0.0), z2));
    let m = cnorm(cdiv(num, den)).sqrt();
    20.0 * m.max(1e-15).log10()
}

/// One band's response (dB) at `f`, the C++ rules: the digital sections in zero-latency
/// mode, the analog prototype in the FIR modes.
pub fn band_response_db(p: &EffectParams, band: usize, sample_rate: f64, f: f64, extra_db: f64) -> f64 {
    if phase(p[PHASE_PARAM]) != Phase::ZeroLatency {
        return analog_db(p, band, f, extra_db);
    }
    let mut s = [Section::default(); MAX_SECTIONS];
    let n = design(p, band, sample_rate, &mut s, extra_db);
    let w = 2.0 * PI * f.min(0.5 * sample_rate) / sample_rate;
    let mut db = 0.0;
    for k in 0..n { db += eval_digital_db(&s[k], w); }
    db
}

/// Response of the whole EQ (dB) at `f`; `dynamic_db` (8 values) are the bands' live gains.
pub fn response_db(p: &EffectParams, sample_rate: f64, f: f64, dynamic_db: Option<&[f32; BANDS]>) -> f64 {
    let mut db = output_db(p[OUTPUT_PARAM]);
    for b in 0..BANDS {
        let extra = match dynamic_db { Some(d) if is_dynamic(p, b) => d[b] as f64, _ => 0.0 };
        db += band_response_db(p, b, sample_rate, f, extra);
    }
    db
}

/// The level change of the EQ's static curve (dB) that auto gain takes back: the mean
/// of the curve over log-spaced frequencies (20 Hz … 20 kHz) with dynamics at rest.
pub fn auto_gain_db(p: &EffectParams, sample_rate: f64) -> f64 {
    const POINTS: usize = 32;
    let mut sum = 0.0;
    for b in 0..BANDS {
        let mut a = [Analog::default(); MAX_SECTIONS];
        let c = analog_sections(p, b, &mut a, 0.0, false);
        if c == 0 { continue; }
        let f0 = hz(p[param(b, 1)]);
        for i in 0..POINTS {
            let f = (20.0 * 1000.0f64.powf((i as f64 + 0.5) / POINTS as f64)).min(0.49 * sample_rate);
            let w = f / f0;
            let mut m = 1.0;
            for k in 0..c { m *= mag2(&a[k], w); }
            sum += 10.0 * m.max(1e-30).log10();
        }
    }
    sum / POINTS as f64
}

// ---- round 152c: EQ match -------------------------------------------------------------------

/// Fits bells/shelves in the free (shape-off) bands to `reference - current` (mean level
/// removed, smoothed in log frequency), applying `amount`; writes (parameter, value)
/// changes and returns the bands placed.
pub fn match_eq(p: &EffectParams, freqs: &[f64], current_db: &[f64], reference_db: &[f64], amount: f64, max_bands: usize, smoothing_oct: f64, changes: &mut Vec<(usize, f32)>) -> usize {
    changes.clear();
    let n = freqs.len();
    if n < 8 { return 0; }
    let mut d = vec![0.0f64; n];
    let mut t = vec![0.0f64; n];
    let lf: Vec<f64> = freqs.iter().map(|f| f.max(1.0).log2()).collect();
    let mut mean = 0.0;
    let mut cnt = 0usize;
    for i in 0..n {
        d[i] = reference_db[i] - current_db[i];
        if freqs[i] >= 100.0 && freqs[i] <= 10_000.0 { mean += d[i]; cnt += 1; }
    }
    mean = if cnt > 0 { mean / cnt as f64 } else { 0.0 };
    let sg = smoothing_oct.max(0.02);
    for i in 0..n {
        let (mut acc, mut w) = (0.0, 0.0);
        for j in 0..n {
            let u = (lf[j] - lf[i]) / sg;
            if u.abs() > 3.0 { continue; }
            let k = (-0.5 * u * u).exp();
            acc += k * (d[j] - mean);
            w += k;
        }
        t[i] = (amount * acc / w.max(1e-12)).clamp(-18.0, 18.0);
    }
    let free_bands: Vec<usize> = (0..BANDS).filter(|&b| shape(p[param(b, 0)]) == Shape::Off).collect();
    let mut work = *p;
    let mut r = t;
    let mut used: Vec<usize> = Vec::new();
    let band_at = |work: &EffectParams, b: usize, out: &mut [f64]| {
        for i in 0..n { out[i] = analog_db(work, b, freqs[i], 0.0); }
    };
    let mut resp = vec![0.0f64; n];
    for &b in &free_bands {
        if used.len() >= max_bands { break; }
        let mut peak = -1i32;
        let mut best = 0.0f64;
        for i in 0..n {
            if freqs[i] >= 25.0 && freqs[i] <= 18_000.0 && r[i].abs() > best { best = r[i].abs(); peak = i as i32; }
        }
        if peak < 0 || best < 0.5 { break; }
        let peak = peak as usize;
        let g = r[peak];
        let mut lo = peak;
        while lo > 0 && r[lo - 1] * g > 0.0 && r[lo - 1].abs() > 0.5 * g.abs() { lo -= 1; }
        let mut hi = peak;
        while hi < n - 1 && r[hi + 1] * g > 0.0 && r[hi + 1].abs() > 0.5 * g.abs() { hi += 1; }
        let (sh, mut fc, mut qv) = (Shape::Bell, freqs[peak], 1.0f64);
        let sh = if lo == 0 && freqs[peak] < 120.0 { fc = freqs[hi]; qv = 0.7; Shape::LowShelf } else if hi == n - 1 && freqs[peak] > 6000.0 { fc = freqs[lo]; qv = 0.7; Shape::HighShelf } else { let bw = (lf[hi] - lf[lo]).max(0.1); qv = (1.0 / (2.0 * (std::f64::consts::LN_2 / 2.0 * bw).sinh())).clamp(0.3, 8.0); sh };
        work[param(b, 0)] = shape_value(sh);
        work[param(b, 1)] = hz_value(fc.clamp(20.0, 20_000.0));
        work[param(b, 2)] = gain_value(g);
        work[param(b, 3)] = q_value(qv);
        work[param(b, 4)] = slope_value(12);
        work[RANGE_PARAM0 + b] = 0.5;
        work[POWER_PARAM0 + b] = 0.0;
        band_at(&work, b, &mut resp);
        for i in 0..n { r[i] -= resp[i]; }
        used.push(b);
    }
    for _pass in 0..3 {
        for &b in &used {
            let fb = hz(work[param(b, 1)]);
            let mut k = 0usize;
            for i in 1..n { if (freqs[i] - fb).abs() < (freqs[k] - fb).abs() { k = i; } }
            band_at(&work, b, &mut resp);
            for i in 0..n { r[i] += resp[i]; }
            let sh = shape(work[param(b, 0)]);
            let target = if sh == Shape::LowShelf { r[0] } else if sh == Shape::HighShelf { r[n - 1] } else { r[k] };
            let now = gain_db(work[param(b, 2)]);
            let ref0 = if sh == Shape::Bell { resp[k] } else if sh == Shape::LowShelf { resp[0] } else { resp[n - 1] };
            let gnew = (now + 0.8 * (target - ref0)).clamp(-30.0, 30.0);
            work[param(b, 2)] = gain_value(gnew);
            band_at(&work, b, &mut resp);
            for i in 0..n { r[i] -= resp[i]; }
        }
    }
    for &b in &used {
        for prm in [param(b, 0), param(b, 1), param(b, 2), param(b, 3), param(b, 4), RANGE_PARAM0 + b, POWER_PARAM0 + b] {
            changes.push((prm, work[prm]));
        }
    }
    used.len()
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
