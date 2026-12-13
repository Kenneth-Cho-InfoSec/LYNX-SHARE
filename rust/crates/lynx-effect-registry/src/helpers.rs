//! Pure-logic helpers and sub-namespaces ported from `src/core/Effects.h` and `src/core/Effects.cpp`.

use std::sync::atomic::{AtomicBool, Ordering};

/// The basic Filter's second stage at 24 dB/oct (C++ `filterSecondStageQ`).
///
/// `Q2 = 0.5 + x / (1 + x)` for `x = clamp((q - 0.5) / (q + 1.5), 0, 0.999)`.
pub fn filter_second_stage_q(q: f64) -> f64 {
    let x = ((q - 0.5) / (q + 1.5)).clamp(0.0, 0.999);
    0.5 + x / (1.0 + x)
}

static DECLARED_TAILS_FLAG: AtomicBool = AtomicBool::new(true);

/// Whether smart disable uses each built-in effect's declared tail instead of the fixed 1 s hold
/// (C++ `setDeclaredTails`).
pub fn set_declared_tails(on: bool) {
    DECLARED_TAILS_FLAG.store(on, Ordering::Relaxed);
}

/// Current declared-tails flag (C++ `declaredTails`).
pub fn declared_tails() -> bool {
    DECLARED_TAILS_FLAG.load(Ordering::Relaxed)
}

/// Samples for a biquad's free response to fall by `db` (C++ `biquadTailSamples`).
///
/// Returns `f64::INFINITY` for an unstable section (`radius >= 1.0`).
pub fn biquad_tail_samples(a1: f64, a2: f64, db: f64) -> f64 {
    let disc = a1 * a1 - 4.0 * a2;
    let radius = if disc < 0.0 {
        a2.max(0.0).sqrt()
    } else {
        let s = disc.sqrt();
        0.5 * (-a1 + s).abs().max((-a1 - s).abs())
    };
    if !(radius < 1.0) {
        return f64::INFINITY;
    }
    if radius < 1.0e-9 {
        return 4.0;
    }
    let tau = -1.0 / radius.ln();
    db / 8.685_889_638_065_035 * tau + 8.0 * tau + 4.0
}

fn format_g(x: f64, digits: usize) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    let exp = x.abs().log10().floor() as i32;
    if exp < -4 || exp >= digits as i32 {
        format!("{x:.prec$e}", prec = digits.saturating_sub(1))
    } else {
        let prec = (digits as i32 - 1 - exp).max(0) as usize;
        format!("{x:.prec$}")
    }
}

/// A parameter value as written to a file (C++ `savedEffectParamValue`): rounded to 4 decimals when
/// that reads back as the same `f32`, else the shortest decimal (6..=9 significant digits) that does.
pub fn saved_effect_param_value(v: f32) -> f64 {
    let rounded = ((v as f64) * 10000.0).round() / 10000.0;
    if (rounded as f32) == v {
        return rounded;
    }
    for digits in 6..=9 {
        let text = format_g(v as f64, digits);
        if let Ok(d) = text.parse::<f64>() {
            if (d as f32) == v {
                return d;
            }
        }
    }
    v as f64
}

/// FL's mode-0 pan law as a 2x2 matrix `(ll, rl, lr, rr)` where
/// `outL = ll*inL + rl*inR`, `outR = lr*inL + rr*inR` (C++ `flPanMatrix`).
pub fn fl_pan_matrix(pan: f64) -> (f32, f32, f32, f32) {
    let angle = (1.0 + pan) * std::f64::consts::PI / 4.0;
    let gl = std::f64::consts::SQRT_2 * angle.cos();
    let gr = std::f64::consts::SQRT_2 * angle.sin();
    let mut ll = gl as f32;
    let mut rr = gr as f32;
    let mut rl = 0.0f32;
    let mut lr = 0.0f32;
    if pan < 0.0 {
        let f = 1.0 - gr;
        ll = (gl * (1.0 - f / 2.0)) as f32;
        rl = (gl * f / 2.0) as f32;
    } else if pan > 0.0 {
        let f = 1.0 - gl;
        rr = (gr * (1.0 - f / 2.0)) as f32;
        lr = (gr * f / 2.0) as f32;
    }
    (ll, rl, lr, rr)
}

/// Fruity Squeeze: maximum of each raw control (`Effects.h` / `Effects.cpp` `squeezeMax`).
pub const SQUEEZE_MAX: [f32; 12] = [
    160.0, 128.0, 32768.0, 1.0, 4.0, 65536.0, 65536.0, 1.0, 3.0, 44100.0, 44100.0, 65536.0,
];

// Compressor hidden parameter indices from `Effects.h`.
pub const COMPRESSOR_REN_LAW: usize = 20;
pub const COMPRESSOR_VOX_LAW: usize = 21;
pub const COMPRESSOR_VOX_GATE: usize = 22;
pub const COMPRESSOR_VOX_GATE_RELEASE: usize = 23;
pub const COMPRESSOR_VOX_GAIN: usize = 24;

pub const COMPRESSOR_API_LAW: usize = 25;
pub const COMPRESSOR_API_THRESHOLD: usize = 26;
pub const COMPRESSOR_API_RATIO: usize = 27;
pub const COMPRESSOR_API_ATTACK: usize = 28;
pub const COMPRESSOR_API_RELEASE: usize = 29;
pub const COMPRESSOR_API_VAR: usize = 30;
pub const COMPRESSOR_API_KNEE: usize = 31;
pub const COMPRESSOR_API_THRUST: usize = 32;
pub const COMPRESSOR_API_FEEDBACK: usize = 33;
pub const COMPRESSOR_API_MANUAL: usize = 34;
pub const COMPRESSOR_API_MAKEUP: usize = 35;
pub const COMPRESSOR_API_DRY: usize = 36;
pub const COMPRESSOR_API_TRIM: usize = 37;
pub const COMPRESSOR_API_END: usize = 38;

pub const COMPRESSOR_RVOX_TYPE: usize = 38;

pub const COMPRESSOR_RCH_GATE: usize = 39;
pub const COMPRESSOR_RCH_GATE_THRESHOLD: usize = 40;
pub const COMPRESSOR_RCH_GATE_FLOOR: usize = 41;
pub const COMPRESSOR_RCH_GATE_RELEASE: usize = 42;
pub const COMPRESSOR_RCH_GATE_MODE: usize = 43;

pub const COMPRESSOR_CHANNEL_LAW: usize = 48;
pub const COMPRESSOR_CHANNEL_ROUTING: usize = 49;
pub const COMPRESSOR_CHANNEL_BAND0: usize = 50;

/// Auto-pan's rhythmic-panner parameter helpers (`Effects.h` / `Effects.cpp` `namespace autopan`).
pub mod autopan {
    pub const SOURCE: usize = 7;
    pub const RATE: usize = 8;
    pub const DIRECTION: usize = 9;
    pub const SMOOTHING: usize = 10;
    pub const STEPS_PARAM: usize = 11;
    pub const STEP_NOTE: usize = 12;
    pub const INPUT_GAIN: usize = 13;
    pub const OUTPUT_GAIN: usize = 14;
    pub const ANALOG_STAGE: usize = 15;
    pub const COUNT: usize = 16;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Source {
        Fl = 0,
        Lfo = 1,
        Steps = 2,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Direction {
        Both = 0,
        Right = 1,
        Left = 2,
    }

    pub fn source_of(v: f32) -> Source {
        match (v.clamp(0.0, 1.0) * 2.0).round() as i32 {
            0 => Source::Fl,
            1 => Source::Lfo,
            _ => Source::Steps,
        }
    }

    pub fn direction_of(v: f32) -> Direction {
        match (v.clamp(0.0, 1.0) * 2.0).round() as i32 {
            0 => Direction::Both,
            1 => Direction::Right,
            _ => Direction::Left,
        }
    }

    pub fn rate_hz(v: f32) -> f64 {
        0.01 * 1000.0f64.powf(v.clamp(0.0, 1.0) as f64)
    }

    pub fn rate_value(hz: f64) -> f32 {
        ((hz.max(1e-6) / 0.01).ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
    }

    pub fn step_count(v: f32) -> i32 {
        2 + ((v.clamp(0.0, 1.0) * 6.0).round() as i32).clamp(0, 6)
    }

    pub fn step_beats(v: f32) -> f64 {
        let shift = ((v.clamp(0.0, 1.0) * 5.0).round() as i32).clamp(0, 5);
        4.0 / (1 << shift) as f64
    }

    pub fn input_db(v: f32) -> f64 {
        -24.0 + 48.0 * (v.clamp(0.0, 1.0) as f64)
    }

    pub fn param_text(param: usize, v: f32) -> String {
        match param {
            SOURCE => match source_of(v) {
                Source::Fl => "FL LFO".to_string(),
                Source::Lfo => "LFO".to_string(),
                Source::Steps => "Rhythm steps".to_string(),
            },
            RATE => {
                let hz = rate_hz(v);
                if hz < 1.0 {
                    format!("{:.1} s", 1.0 / hz)
                } else {
                    format!("{hz:.2} Hz")
                }
            }
            DIRECTION => match direction_of(v) {
                Direction::Both => "Back and forth".to_string(),
                Direction::Right => "Left to right".to_string(),
                Direction::Left => "Right to left".to_string(),
            },
            SMOOTHING => format!("{:.0}%", 100.0 * v.clamp(0.0, 1.0) as f64),
            STEPS_PARAM => step_count(v).to_string(),
            STEP_NOTE => {
                const NAMES: [&str; 6] = ["1/1", "1/2", "1/4", "1/8", "1/16", "1/32"];
                let idx = ((v.clamp(0.0, 1.0) * 5.0).round() as usize).min(5);
                NAMES[idx].to_string()
            }
            INPUT_GAIN | OUTPUT_GAIN => format!("{:+.1} dB", input_db(v)),
            ANALOG_STAGE => if v >= 0.5 { "Analog" } else { "Digital" }.to_string(),
            _ => format!("{v:.2}"),
        }
    }
}

/// 7-band parametric EQ parameter mapping & text helpers (`Effects.h` / `Effects.cpp` `namespace peq`).
pub mod peq {
    pub const BANDS: usize = 7;
    pub const OUTPUT_PARAM: usize = 28;
    pub const SLOPE_PARAM: usize = 29;
    pub const BAND_TYPES: usize = 8;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum BandType {
        Off = 0,
        Peak = 1,
        LowShelf = 2,
        HighShelf = 3,
        LowCut = 4,
        HighCut = 5,
        BandPass = 6,
        Notch = 7,
    }

    pub const fn param(band: usize, field: usize) -> usize {
        band * 4 + field
    }

    pub fn band_type(v: f32) -> BandType {
        match (v * (BAND_TYPES - 1) as f32).round().clamp(0.0, 7.0) as i32 {
            0 => BandType::Off,
            1 => BandType::Peak,
            2 => BandType::LowShelf,
            3 => BandType::HighShelf,
            4 => BandType::LowCut,
            5 => BandType::HighCut,
            6 => BandType::BandPass,
            _ => BandType::Notch,
        }
    }

    pub fn type_value(t: BandType) -> f32 {
        (t as i32) as f32 / (BAND_TYPES - 1) as f32
    }

    pub fn hz(v: f32) -> f64 {
        20.0 * 1000.0f64.powf((v as f64).clamp(0.0, 1.0))
    }

    pub fn hz_value(f: f64) -> f32 {
        ((f.max(1.0) / 20.0).ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
    }

    pub fn gain_db(v: f32) -> f64 {
        ((v as f64).clamp(0.0, 1.0) - 0.5) * 36.0
    }

    pub fn gain_value(db: f64) -> f32 {
        (db / 36.0 + 0.5).clamp(0.0, 1.0) as f32
    }

    pub fn q(v: f32) -> f64 {
        0.1 * 180.0f64.powf((v as f64).clamp(0.0, 1.0))
    }

    pub fn q_value(value: f64) -> f32 {
        ((value.max(0.01) / 0.1).ln() / 180.0f64.ln()).clamp(0.0, 1.0) as f32
    }

    pub fn slope_stages(v: f32) -> i32 {
        1 + (v.clamp(0.0, 1.0) * 3.0).round() as i32
    }

    pub fn slope_value(stages: i32) -> f32 {
        (stages.clamp(1, 4) - 1) as f32 / 3.0
    }

    pub fn type_name(t: BandType) -> &'static str {
        const NAMES: [&str; 8] = [
            "Off",
            "Peak",
            "Low shelf",
            "High shelf",
            "Low cut",
            "High cut",
            "Band-pass",
            "Notch",
        ];
        NAMES[t as usize]
    }

    // ParametricEqFl.h: lawParam = 36; 0 = LYNX, 0.5 = PEQ 2, 1.0 = PEQ 1.
    const PEQ_FL_LAW_PARAM: usize = 36;

    fn fl_law_kind(params: &[f32]) -> i32 {
        let p = params.get(PEQ_FL_LAW_PARAM).copied().unwrap_or(0.0);
        (p * 2.0).round() as i32
    }

    pub fn fl_law(params: &[f32]) -> bool {
        let k = fl_law_kind(params);
        k == 1 || k == 2
    }

    pub fn order_text(params: &[f32], band: usize) -> String {
        let v = params.get(SLOPE_PARAM + band).copied().unwrap_or(0.0);
        let k = fl_law_kind(params);
        if k != 1 && k != 2 {
            return format!("{} dB/oct", 12 * slope_stages(v));
        }
        if k == 2 {
            return "12 dB/oct".to_string();
        }
        const NAMES: [&str; 7] = [
            "Steep 8", "Steep 6", "Steep 4", "2", "Gentle 4", "Gentle 6", "Gentle 8",
        ];
        let idx = ((v * 6.0).round() as usize).min(6);
        NAMES[idx].to_string()
    }

    pub fn width_text(params: &[f32], band: usize) -> String {
        let v = params.get(param(band, 3)).copied().unwrap_or(0.0);
        if fl_law(params) {
            format!("BW {:.0}%", v as f64 * 100.0)
        } else {
            format!("Q {:.2}", q(v))
        }
    }

    pub fn solo_q(params: &[f32], band: usize) -> f64 {
        let b = band.min(BANDS - 1);
        let v = params.get(param(b, 3)).copied().unwrap_or(0.0);
        let mapped = if fl_law(params) { 1.0 - v } else { v };
        q(mapped).clamp(0.5, 18.0)
    }

    #[derive(Clone, Copy, Default)]
    struct BiquadCoeffs {
        b0: f64,
        b1: f64,
        b2: f64,
        a1: f64,
        a2: f64,
    }

    impl BiquadCoeffs {
        fn set(nb0: f64, nb1: f64, nb2: f64, a0: f64, na1: f64, na2: f64) -> Self {
            Self {
                b0: nb0 / a0,
                b1: nb1 / a0,
                b2: nb2 / a0,
                a1: na1 / a0,
                a2: na2 / a0,
            }
        }

        fn filter(sr: f64, kind: i32, hz: f64, q: f64) -> Self {
            let w = 2.0 * std::f64::consts::PI * hz.min(sr * 0.45) / sr;
            let cw = w.cos();
            let alpha = w.sin() / (2.0 * q);
            if kind == 0 {
                Self::set(
                    (1.0 - cw) / 2.0,
                    1.0 - cw,
                    (1.0 - cw) / 2.0,
                    1.0 + alpha,
                    -2.0 * cw,
                    1.0 - alpha,
                )
            } else if kind == 1 {
                Self::set(
                    (1.0 + cw) / 2.0,
                    -(1.0 + cw),
                    (1.0 + cw) / 2.0,
                    1.0 + alpha,
                    -2.0 * cw,
                    1.0 - alpha,
                )
            } else {
                Self::set(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cw, 1.0 - alpha)
            }
        }

        fn peaking(sr: f64, hz: f64, q: f64, db: f64) -> Self {
            let a = 10.0f64.powf(db / 40.0);
            let w = 2.0 * std::f64::consts::PI * hz / sr;
            let alpha = w.sin() / (2.0 * q);
            Self::set(
                1.0 + alpha * a,
                -2.0 * w.cos(),
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * w.cos(),
                1.0 - alpha / a,
            )
        }

        fn shelf(sr: f64, hz: f64, db: f64, high: bool, slope: f64) -> Self {
            let a = 10.0f64.powf(db / 40.0);
            let w = 2.0 * std::f64::consts::PI * hz / sr;
            let cw = w.cos();
            let alpha =
                w.sin() / 2.0 * ((a + 1.0 / a) * (1.0 / slope - 1.0) + 2.0).max(0.01).sqrt();
            let sq = 2.0 * a.sqrt() * alpha;
            if high {
                Self::set(
                    a * ((a + 1.0) + (a - 1.0) * cw + sq),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cw),
                    a * ((a + 1.0) + (a - 1.0) * cw - sq),
                    (a + 1.0) - (a - 1.0) * cw + sq,
                    2.0 * ((a - 1.0) - (a + 1.0) * cw),
                    (a + 1.0) - (a - 1.0) * cw - sq,
                )
            } else {
                Self::set(
                    a * ((a + 1.0) - (a - 1.0) * cw + sq),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cw),
                    a * ((a + 1.0) - (a - 1.0) * cw - sq),
                    (a + 1.0) + (a - 1.0) * cw + sq,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cw),
                    (a + 1.0) + (a - 1.0) * cw - sq,
                )
            }
        }
    }

    const BUTTERWORTH_Q: [[f64; 4]; 4] = [
        [0.70710678, 0.0, 0.0, 0.0],
        [0.54119610, 1.30656296, 0.0, 0.0],
        [0.51763809, 0.70710678, 1.93185165, 0.0],
        [0.50979558, 0.60134489, 0.89997622, 2.56291545],
    ];

    fn band_stages(params: &[f32], band: usize, sr: f64, out: &mut [BiquadCoeffs; 4]) -> usize {
        let get = |idx: usize| params.get(idx).copied().unwrap_or(0.0);
        let t = band_type(get(param(band, 0)));
        let f = hz(get(param(band, 1))).min(sr * 0.45);
        let db = gain_db(get(param(band, 2)));
        let qv = q(get(param(band, 3)));
        match t {
            BandType::Off => 0,
            BandType::Peak => {
                if db.abs() < 0.01 {
                    return 0;
                }
                out[0] = BiquadCoeffs::peaking(sr, f, qv, db);
                1
            }
            BandType::LowShelf | BandType::HighShelf => {
                if db.abs() < 0.01 {
                    return 0;
                }
                out[0] = BiquadCoeffs::shelf(
                    sr,
                    f,
                    db,
                    t == BandType::HighShelf,
                    qv.clamp(0.1, 4.0),
                );
                1
            }
            BandType::LowCut | BandType::HighCut => {
                let stages = slope_stages(get(SLOPE_PARAM + band)) as usize;
                let qs = &BUTTERWORTH_Q[stages - 1];
                let kind = if t == BandType::LowCut { 1 } else { 0 };
                for s in 0..stages {
                    let stage_q = if stages == 1 {
                        qv
                    } else {
                        qs[s] * qv / 0.70710678
                    };
                    out[s] = BiquadCoeffs::filter(sr, kind, f, stage_q);
                }
                stages
            }
            BandType::BandPass => {
                out[0] = BiquadCoeffs::filter(sr, 2, f, qv);
                1
            }
            BandType::Notch => {
                let w = 2.0 * std::f64::consts::PI * f / sr;
                let alpha = w.sin() / (2.0 * qv);
                let cw = w.cos();
                out[0] = BiquadCoeffs::set(
                    1.0,
                    -2.0 * cw,
                    1.0,
                    1.0 + alpha,
                    -2.0 * cw,
                    1.0 - alpha,
                );
                1
            }
        }
    }

    /// Magnitude response of the LYNX-law 7-band parametric EQ in dB (`Effects.cpp` `peq::responseDb`).
    pub fn response_db_lynx(params: &[f32], sr: f64, f: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * f.clamp(1.0, sr * 0.499) / sr;
        let (z1_im, z1_re) = (-w).sin_cos();
        let (z2_im, z2_re) = (-2.0 * w).sin_cos();
        let mut total = gain_db(params.get(OUTPUT_PARAM).copied().unwrap_or(0.5));
        for b in 0..BANDS {
            let mut st = [BiquadCoeffs::default(); 4];
            let count = band_stages(params, b, sr, &mut st);
            for c in &st[..count] {
                let num_re = c.b0 + c.b1 * z1_re + c.b2 * z2_re;
                let num_im = c.b1 * z1_im + c.b2 * z2_im;
                let den_re = 1.0 + c.a1 * z1_re + c.a2 * z2_re;
                let den_im = c.a1 * z1_im + c.a2 * z2_im;
                let mag = num_re.hypot(num_im) / den_re.hypot(den_im);
                if mag.is_finite() {
                    total += 20.0 * mag.max(1.0e-9).log10();
                }
            }
        }
        total
    }

    /// Magnitude response in dB for LYNX-law EQ slots (`None` when `fl_law(params)` is true, as
    /// `peqfl::responseDb` lives in `lynx-dsp`).
    pub fn response_db(params: &[f32], sr: f64, f: f64) -> Option<f64> {
        (!fl_law(params)).then(|| response_db_lynx(params, sr, f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::MAX_EFFECT_PARAMS;

    #[test]
    fn filter_second_stage_q_cpp_cases() {
        // tests/AlsDevices190cfTests.inc:166
        assert!((filter_second_stage_q(0.5) - 0.5).abs() < 1e-9);
        assert!((filter_second_stage_q(2.5) - (0.5 + 0.5 / 1.5)).abs() < 1e-9);
    }

    #[test]
    fn declared_tails_toggle() {
        let prev = declared_tails();
        set_declared_tails(false);
        assert!(!declared_tails());
        set_declared_tails(true);
        assert!(declared_tails());
        set_declared_tails(prev);
    }

    #[test]
    fn biquad_tail_samples_cases() {
        // Zero poles -> 4.0 samples.
        assert_eq!(biquad_tail_samples(0.0, 0.0, 60.0), 4.0);
        // Unstable poles (radius >= 1.0) -> infinity.
        assert!(biquad_tail_samples(-2.0, 1.0, 60.0).is_infinite());
        assert!(biquad_tail_samples(0.0, 1.2, 60.0).is_infinite());
        // Stable complex poles (radius = 0.5): tau = -1 / ln(0.5)
        let expected_tau = -1.0 / 0.5f64.ln();
        let expected = 60.0 / 8.685_889_638_065_035 * expected_tau + 8.0 * expected_tau + 4.0;
        assert!((biquad_tail_samples(0.0, 0.25, 60.0) - expected).abs() < 1e-12);
        // Stable real poles (a1 = -0.5, a2 = 0 -> radius = 0.5)
        assert!((biquad_tail_samples(-0.5, 0.0, 60.0) - expected).abs() < 1e-12);
    }

    #[test]
    fn saved_effect_param_value_round_trip() {
        // tests/Issues171aTests.inc:82-88
        for raw in (0..=65536).step_by(7) {
            let v = (raw as f64 / 65536.0) as f32;
            assert_eq!(saved_effect_param_value(v) as f32, v, "raw={raw}");
        }
        assert_eq!(saved_effect_param_value(0.25), 0.25);
        assert_eq!(saved_effect_param_value(0.5), 0.5);
        assert_eq!(saved_effect_param_value(0.0), 0.0);
    }

    #[test]
    fn fl_pan_matrix_matches_love_philter_dll() {
        // tests/tests.cpp:8968-8981 (values printed by Love Philter pan routine for vol 0.8)
        let rows: [(f64, f64, f64, f64, f64); 5] = [
            (-1.5, 0.239782482, -0.432956904, 0.805467963, 0.0),
            (-0.5, 0.805467963, 0.432956904, 0.239782482, 0.0),
            (0.0, 0.8, 0.8, 0.0, 0.0),
            (0.75, 0.220719516, 0.707889318, 0.0, 0.401742548),
            (1.0, 0.0, 0.565685451, 0.0, 0.565685451),
        ];
        for (pan, exp_ll, exp_rr, exp_rl, exp_lr) in rows {
            let (ll, rl, lr, rr) = fl_pan_matrix(pan);
            assert!((0.8 * ll as f64 - exp_ll).abs() < 1e-6, "pan={pan} ll");
            assert!((0.8 * rr as f64 - exp_rr).abs() < 1e-6, "pan={pan} rr");
            assert!((0.8 * rl as f64 - exp_rl).abs() < 1e-6, "pan={pan} rl");
            assert!((0.8 * lr as f64 - exp_lr).abs() < 1e-6, "pan={pan} lr");
        }
    }

    #[test]
    fn autopan_helpers_and_text() {
        use autopan::*;
        assert_eq!(source_of(0.0), Source::Fl);
        assert_eq!(source_of(0.5), Source::Lfo);
        assert_eq!(source_of(1.0), Source::Steps);
        assert_eq!(direction_of(0.0), Direction::Both);
        assert_eq!(direction_of(0.5), Direction::Right);
        assert_eq!(direction_of(1.0), Direction::Left);
        // tests/AlsDevices190cfTests.inc:503
        let v2hz = rate_value(2.0);
        assert!((rate_hz(v2hz) - 2.0).abs() < 1e-3);
        assert_eq!(step_count(0.0), 2);
        assert_eq!(step_count(1.0), 8);
        assert_eq!(step_beats(0.0), 4.0);
        assert_eq!(step_beats(1.0), 0.125);
        assert_eq!(input_db(0.0), -24.0);
        assert_eq!(input_db(0.5), 0.0);
        assert_eq!(input_db(1.0), 24.0);
        assert_eq!(param_text(SOURCE, 0.0), "FL LFO");
        assert_eq!(param_text(RATE, v2hz), "2.00 Hz");
        assert_eq!(param_text(RATE, 0.0), "100.0 s");
        assert_eq!(param_text(DIRECTION, 0.5), "Left to right");
        assert_eq!(param_text(SMOOTHING, 0.25), "25%");
        assert_eq!(param_text(STEPS_PARAM, 0.5), "5");
        assert_eq!(param_text(STEP_NOTE, 0.4), "1/4");
        assert_eq!(param_text(INPUT_GAIN, 0.5), "+0.0 dB");
        assert_eq!(param_text(ANALOG_STAGE, 0.0), "Digital");
        assert_eq!(param_text(ANALOG_STAGE, 1.0), "Analog");
    }

    #[test]
    fn peq_param_helpers() {
        use peq::*;
        // tests/tests.cpp:4488-4490
        assert!((hz(hz_value(440.0)) - 440.0).abs() < 0.5);
        assert!((q(q_value(2.5)) - 2.5).abs() < 0.01);
        assert_eq!(band_type(type_value(BandType::Notch)), BandType::Notch);
        assert!((gain_db(gain_value(-12.0)) - (-12.0)).abs() < 1e-4);
        assert_eq!(slope_stages(slope_value(3)), 3);
        assert_eq!(type_name(BandType::LowCut), "Low cut");

        let mut params = [0.0f32; MAX_EFFECT_PARAMS];
        assert!(!fl_law(&params));
        assert_eq!(order_text(&params, 0), "12 dB/oct");
        params[SLOPE_PARAM] = 1.0;
        assert_eq!(order_text(&params, 0), "48 dB/oct");

        // PEQ 2 law (lawParam = 36 -> 0.5)
        params[36] = 0.5;
        params[SLOPE_PARAM] = 0.0;
        assert!(fl_law(&params));
        assert_eq!(order_text(&params, 0), "Steep 8");
        params[param(0, 3)] = 0.5;
        assert_eq!(width_text(&params, 0), "BW 50%");

        // PEQ 1 law (lawParam = 36 -> 1.0)
        params[36] = 1.0;
        assert!(fl_law(&params));
        assert_eq!(order_text(&params, 0), "12 dB/oct");
    }

    #[test]
    fn peq_response_db_lynx_cpp_cases() {
        use peq::*;
        use crate::{make_effect_slot};
        use lynx_core::song::mixer::EffectKind;

        // tests/tests.cpp:4462-4486
        let mut slot = make_effect_slot(EffectKind::ParametricEq);
        assert!(response_db(&slot.params, 48000.0, 1000.0).unwrap().abs() < 0.01);

        // +12 dB peak at 1 kHz on band 4 (index 3)
        slot.params[param(3, 1)] = hz_value(1000.0);
        slot.params[param(3, 2)] = gain_value(12.0);
        assert!((response_db_lynx(&slot.params, 48000.0, 1000.0) - 12.0).abs() < 0.2);
        assert!(response_db_lynx(&slot.params, 48000.0, 100.0).abs() < 1.0);

        // Low cut at 48 dB/oct at 200 Hz (Butterworth)
        let mut cut = make_effect_slot(EffectKind::ParametricEq);
        cut.params[param(0, 0)] = type_value(BandType::LowCut);
        cut.params[param(0, 1)] = hz_value(200.0);
        cut.params[param(0, 3)] = q_value(0.70710678);
        cut.params[SLOPE_PARAM] = 1.0;
        assert!(response_db_lynx(&cut.params, 48000.0, 50.0) < -80.0);
        assert!((response_db_lynx(&cut.params, 48000.0, 200.0) + 3.0).abs() < 0.5);
        assert!(response_db_lynx(&cut.params, 48000.0, 2000.0).abs() < 0.1);

        // tests/CrashFuzzTests111.inc:88-98 (high-gain shelf with steep Q never produces NaN)
        for band_t in [BandType::LowShelf, BandType::HighShelf] {
            for db in [-18.0, 18.0] {
                for q_knob in [0.6f32, 0.8, 1.0] {
                    let mut p = make_effect_slot(EffectKind::ParametricEq).params;
                    p[param(0, 0)] = type_value(band_t);
                    p[param(0, 2)] = gain_value(db);
                    p[param(0, 3)] = q_knob;
                    for freq in [20.0, 1000.0, 20000.0] {
                        assert!(response_db_lynx(&p, 48000.0, freq).is_finite());
                    }
                }
            }
        }

        // FL-law slot returns None from response_db
        slot.params[36] = 0.5;
        assert_eq!(response_db(&slot.params, 48000.0, 1000.0), None);
        // solo_q clamps to 0.5..=18.0
        assert!((solo_q(&slot.params, 0) - 18.0).abs() < 1e-6);
    }
}
