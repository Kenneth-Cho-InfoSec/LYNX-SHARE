//! The parameter texts of `src/core/MixSuite.cpp` for the strip effects whose
//! registry entries are handled here: Ridge Strip, Glow Leveler and Hush De-esser.
//!
//! The C++ dispatches on `EffectKind`; this port uses [`StripKind`] because the
//! effect kinds live in `lynx-core`, outside this crate.

use lynx_dsp::{glow, hush, vox_strip};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripKind {
    Ridge,
    Glow,
    Hush,
}

/// The C++ `lynx::mixsuite::paramText`.
pub fn param_text(kind: StripKind, param: usize, v: f32) -> String {
    match kind {
        StripKind::Ridge => ridge_param_text(param, v),
        StripKind::Glow => glow_param_text(param, v),
        StripKind::Hush => hush_param_text(param, v),
    }
}

fn on(v: f32) -> bool {
    v >= 0.5
}

fn on_off(v: f32) -> String {
    if on(v) { "on" } else { "off" }.into()
}

fn lin(v: f32, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * v.clamp(0.0, 1.0) as f64
}

fn log_map(v: f32, lo: f64, hi: f64) -> f64 {
    lo * (hi / lo).powf(v.clamp(0.0, 1.0) as f64)
}

fn hz_text(hz: f64) -> String {
    if hz >= 1000.0 {
        format!("{:.2} kHz", hz / 1000.0)
    } else {
        format!("{hz:.0} Hz")
    }
}

// ------------------------------------------------------------------------------------------------------------ Ridge

/// The Ridge parameter indices used by the text laws (the C++ `ridge::Param` order).
pub mod ridge_param {
    pub const INPUT: usize = 0;
    pub const HPF: usize = 1;
    pub const LPF: usize = 2;
    pub const LF_GAIN: usize = 3;
    pub const LF_FREQ: usize = 4;
    pub const LF_BELL: usize = 5;
    pub const LMF_GAIN: usize = 6;
    pub const LMF_FREQ: usize = 7;
    pub const LMF_Q: usize = 8;
    pub const HMF_GAIN: usize = 9;
    pub const HMF_FREQ: usize = 10;
    pub const HMF_Q: usize = 11;
    pub const HF_GAIN: usize = 12;
    pub const HF_FREQ: usize = 13;
    pub const HF_BELL: usize = 14;
    pub const CURVE: usize = 15;
    pub const COMP_RATIO: usize = 17;
    pub const COMP_THRESHOLD: usize = 18;
    pub const COMP_RELEASE: usize = 19;
    pub const GATE_RANGE: usize = 21;
    pub const GATE_THRESHOLD: usize = 22;
    pub const GATE_RELEASE: usize = 23;
    pub const EXPANDER: usize = 25;
    pub const ORDER: usize = 27;
    pub const OUTPUT: usize = 29;
    pub const PHASE: usize = 30;
    pub const COMP_MIX: usize = 31;
    pub const VOICING: usize = 32;
    pub const FILTER_SPLIT: usize = 33;
    pub const VOCAL: usize = 34;
    pub const V_INPUT: usize = 35;
    pub const V_OUTPUT: usize = 36;
    pub const V_ORDER: usize = 37;
    pub const V_DS_FREQ: usize = 39;
    pub const V_DS_THRESHOLD: usize = 40;
    pub const V_DS_SPLIT: usize = 41;
    pub const V_DP_FREQ: usize = 45;
    pub const V_DP_THRESHOLD: usize = 46;
    pub const V_DP_SPLIT: usize = 47;
    pub const V_HPF_FREQ: usize = 52;
    pub const V_NOTCH_FREQ: usize = 54;
    pub const V_NOTCH_GAIN: usize = 55;
    pub const V_HIGH_FREQ: usize = 57;
    pub const V_HIGH_GAIN: usize = 58;
    pub const V_EXP_THRESHOLD: usize = 60;
    pub const V_COMP_THRESHOLD: usize = 61;
    pub const V_RATIO: usize = 62;
    pub const V_ATTACK: usize = 63;
    pub const V_RELEASE: usize = 64;
    pub const V_MAKEUP: usize = 65;
    pub const V_KNEE: usize = 66;
    pub const ANALOG: usize = 69;
    pub const CONSOLE4K: usize = 70;
    pub const K4_COLOUR: usize = 71;
    pub const K4_MIC: usize = 73;
    pub const K4_MAKEUP_OFFSET: usize = 74;
    pub const MODERN: usize = 76;
    pub const COMP_PEAK: usize = 77;
    pub const GATE_HOLD: usize = 78;
    pub const DRIVE_MODEL: usize = 80;
    pub const DRIVE_AMOUNT: usize = 81;
    pub const DRIVE_INPUT: usize = 82;
    pub const DRIVE_TRIM: usize = 83;
    pub const DRIVE_MIX: usize = 84;
    pub const H32: usize = 92;
}

fn ridge_hpf_hz(v: f32) -> f64 {
    if v <= 0.0 { 0.0 } else { log_map(v, 16.0, 350.0) }
}
fn ridge_lpf_hz(v: f32) -> f64 {
    if v <= 0.0 { 0.0 } else { log_map(v, 22000.0, 3000.0) }
}
fn ridge_band_gain_db(v: f32, black: bool) -> f64 {
    (2.0 * v.clamp(0.0, 1.0) as f64 - 1.0) * if black { 18.0 } else { 15.0 }
}
fn ridge_lf_hz(v: f32) -> f64 {
    log_map(v, 30.0, 450.0)
}
fn ridge_lmf_hz(v: f32) -> f64 {
    log_map(v, 200.0, 2500.0)
}
fn ridge_hmf_hz(v: f32) -> f64 {
    log_map(v, 600.0, 7000.0)
}
fn ridge_hf_hz(v: f32) -> f64 {
    log_map(v, 1500.0, 16000.0)
}
fn ridge_band_q(v: f32) -> f64 {
    log_map(v, 0.5, 2.5)
}
fn ridge_ratio(v: f32) -> f64 {
    if v >= 0.999 { 1e9 } else { 1.0 + 19.0 * (v.clamp(0.0, 1.0) as f64).powi(2) }
}
fn ridge_comp_threshold_db(v: f32) -> f64 {
    lin(v, -40.0, 0.0)
}
fn ridge_release_seconds(v: f32) -> f64 {
    log_map(v, 0.1, 4.0)
}
fn ridge_gate_range_db(v: f32) -> f64 {
    lin(v, 0.0, 60.0)
}
fn ridge_gate_threshold_db(v: f32) -> f64 {
    lin(v, -80.0, 0.0)
}
fn ridge_trim_db(v: f32) -> f64 {
    lin(v, -20.0, 20.0)
}

const Q_DIAL: [f64; 21] = [
    3.5, 3.25, 3.0, 2.75, 2.5, 2.25, 2.0, 1.88, 1.75, 1.63, 1.5, 1.37, 1.25, 1.13, 1.0, 0.88, 0.75, 0.62, 0.5, 0.3, 0.1,
];

fn q_from_dial(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0) * 20.0;
    let i = (v as usize).min(19);
    Q_DIAL[i] + (v - i as f64) * (Q_DIAL[i + 1] - Q_DIAL[i])
}

fn ridge_e_q(v: f32) -> f64 {
    q_from_dial(1.0 - v.clamp(0.0, 1.0) as f64)
}
fn ridge_e_comp_threshold_db(v: f32) -> f64 {
    lin(v, -20.0, 10.0)
}
fn ridge_e_gate_range_db(v: f32) -> f64 {
    lin(v, 0.0, 40.0)
}
fn ridge_e_gate_threshold_db(v: f32) -> f64 {
    lin(v, -30.0, 10.0)
}

fn k4_q(v: f32) -> f64 {
    log_map(v, 0.5, 3.0)
}
fn k4_colour_index(v: f32) -> i32 {
    (v * 2.0).round().clamp(0.0, 2.0) as i32
}
fn k4_mic_db(v: f32) -> f64 {
    lin(v, 0.0, 50.0)
}
fn k4_offset_db(v: f32) -> f64 {
    lin(v, -12.0, 12.0)
}

fn modern_hpf_hz(v: f32) -> f64 {
    if v <= 0.0 { 0.0 } else { log_map(v, 20.9, 500.0) }
}
fn modern_lpf_khz(v: f32) -> f64 {
    if v <= 0.0 { 0.0 } else { log_map(v, 27.5, 3.0) }
}
fn modern_lf_hz(v: f32) -> f64 {
    log_map(v, 40.0, 600.0)
}
fn modern_lmf_khz(v: f32) -> f64 {
    log_map(v, 0.2, 2.0)
}
fn modern_hmf_khz(v: f32) -> f64 {
    log_map(v, 0.6, 7.0)
}
fn modern_hf_khz(v: f32) -> f64 {
    log_map(v, 1.5, 22.0)
}
fn modern_lf_gain_db(v: f32) -> f64 {
    lin(v, -16.5, 16.5)
}
fn modern_gain_db(v: f32) -> f64 {
    lin(v, -20.0, 20.0)
}
fn modern_q(v: f32) -> f64 {
    lin(v, 0.5, 2.5)
}
fn modern_hold_seconds(v: f32) -> f64 {
    lin(v, 0.0, 4.0)
}
fn modern_ratio(v: f32) -> f64 {
    const R: [f64; 8] = [1.0, 1.1, 1.8, 4.3, 10.0, 21.0, 38.0, 63.0];
    let x = v.clamp(0.0, 1.0) as f64 * 8.0;
    if v >= 0.999 {
        return 1e9;
    }
    if x >= 7.0 {
        return 63.0 * (2000.0f64 / 63.0).powf((x - 7.0) / (7.992 - 7.0));
    }
    let i = x as usize;
    R[i] * (R[i + 1] / R[i]).powf(x - i as f64)
}

fn drive_model_index(v: f32) -> i32 {
    (v * 8.0).round().clamp(0.0, 8.0) as i32
}
fn drive_model_name(model: i32) -> &'static str {
    const NAMES: [&str; 9] = [
        "Saturate", "Console E", "Console G", "Console A", "Console N", "Console Y", "Tube", "Guitar amp", "Bass amp",
    ];
    NAMES[model.clamp(0, 8) as usize]
}
fn drive_input_db(v: f32) -> f64 {
    lin(v, -24.0, 24.0)
}
fn drive_trim_db(v: f32) -> f64 {
    lin(v, -24.0, 24.0)
}

/// Ridge Strip's parameter text (C++ `ridge::paramText`).
pub fn ridge_param_text(param: usize, v: f32) -> String {
    use ridge_param as k;
    match param {
        k::INPUT | k::OUTPUT => format!("{:+.1} dB", ridge_trim_db(v)),
        k::HPF => if v <= 0.0 { "off".into() } else { hz_text(ridge_hpf_hz(v)) },
        k::LPF => if v <= 0.0 { "off".into() } else { hz_text(ridge_lpf_hz(v)) },
        k::LF_GAIN | k::LMF_GAIN | k::HMF_GAIN | k::HF_GAIN => format!(
            "{:+.1} dB / {:+.1}",
            ridge_band_gain_db(v, false),
            ridge_band_gain_db(v, true)
        ),
        k::LF_FREQ => hz_text(ridge_lf_hz(v)),
        k::LMF_FREQ => hz_text(ridge_lmf_hz(v)),
        k::HMF_FREQ => hz_text(ridge_hmf_hz(v)),
        k::HF_FREQ => hz_text(ridge_hf_hz(v)),
        k::LMF_Q | k::HMF_Q => format!("Q {:.2}", ridge_band_q(v)),
        k::LF_BELL | k::HF_BELL => if on(v) { "bell".into() } else { "shelf".into() },
        k::CURVE => if on(v) { "black".into() } else { "brown".into() },
        k::COMP_RATIO => if v >= 0.999 { "inf : 1".into() } else { format!("{:.1} : 1", ridge_ratio(v)) },
        k::COMP_THRESHOLD => format!("{:.1} dB", ridge_comp_threshold_db(v)),
        k::COMP_RELEASE | k::GATE_RELEASE => format!("{:.2} s", ridge_release_seconds(v)),
        k::GATE_RANGE => if v <= 0.0 { "off".into() } else { format!("{:.0} dB", ridge_gate_range_db(v)) },
        k::GATE_THRESHOLD => format!("{:.1} dB", ridge_gate_threshold_db(v)),
        k::EXPANDER => if on(v) { "expander".into() } else { "gate".into() },
        k::ORDER => if on(v) { "dyn > EQ".into() } else { "EQ > dyn".into() },
        k::VOICING => if on(v) { "E console".into() } else { "classic".into() },
        k::CONSOLE4K => if on(v) { "4K console".into() } else { "off".into() },
        k::H32 => if on(v) { "32C console".into() } else { "off".into() },
        k::MODERN | k::COMP_PEAK | k::GATE_HOLD => modern_param_text(param, v),
        k::K4_COLOUR | k::K4_MIC | k::K4_MAKEUP_OFFSET => k4_param_text(param, v),
        k::FILTER_SPLIT => if on(v) { "split".into() } else { "with EQ".into() },
        k::VOCAL | k::V_INPUT | k::V_OUTPUT | k::V_ORDER | k::V_DS_FREQ | k::V_DS_THRESHOLD | k::V_DS_SPLIT
        | k::V_DP_FREQ | k::V_DP_THRESHOLD | k::V_DP_SPLIT | k::V_HPF_FREQ | k::V_NOTCH_FREQ | k::V_NOTCH_GAIN
        | k::V_HIGH_FREQ | k::V_HIGH_GAIN | k::V_EXP_THRESHOLD | k::V_COMP_THRESHOLD | k::V_RATIO | k::V_ATTACK
        | k::V_RELEASE | k::V_MAKEUP | k::V_KNEE => vocal_param_text(param, v),
        k::PHASE => if on(v) { "inverted".into() } else { "normal".into() },
        k::COMP_MIX => format!("{:.0}%", v as f64 * 100.0),
        k::DRIVE_MODEL => drive_model_name(drive_model_index(v)).into(),
        k::DRIVE_AMOUNT => format!("{:.1}", v as f64 * 10.0),
        k::DRIVE_INPUT | k::DRIVE_TRIM => {
            let db = if param == k::DRIVE_INPUT { drive_input_db(v) } else { drive_trim_db(v) };
            if db.abs() >= 9.95 { format!("{db:+.0} dB") } else { format!("{db:+.1} dB") }
        }
        k::DRIVE_MIX => format!("{:.0}%", v as f64 * 100.0),
        _ => on_off(v),
    }
}

/// The compressor's largest gain reduction in dB (C++ `ridge::compGrCapDb`): 0 = no cap.
pub fn comp_gr_cap_db(v: f32) -> f64 {
    if v > 1e-6 {
        60.0 * (v.min(1.0) as f64)
    } else {
        1e9
    }
}

/// The compressor's attack time constant in seconds (C++ `ridge::compAttackFineSeconds`).
pub fn comp_attack_fine_seconds(v: f32) -> f64 {
    0.25 * (v.clamp(0.0, 1.0) as f64)
}

const KNEE_DB: f64 = 6.0;

/// Soft-knee gain computer (Giannoulis et al. 2012, eq. 4): output level in dB for input level `x` in dB.
pub fn gain_computer(x: f64, threshold: f64, r: f64) -> f64 {
    let over = x - threshold;
    if 2.0 * over < -KNEE_DB {
        x
    } else if 2.0 * over.abs() <= KNEE_DB {
        x + (1.0 / r - 1.0) * (over + KNEE_DB / 2.0).powi(2) / (2.0 * KNEE_DB)
    } else {
        threshold + over / r
    }
}

/// Static curve of Ridge's own compressor (C++ `ridge::compressorCurveDb`, without the Modern voicing).
pub fn compressor_curve_db(input_db: f64, threshold_db: f64, ratio: f64, gr_cap_db: f64) -> f64 {
    let out = gain_computer(input_db, threshold_db, ratio);
    out.max(input_db - gr_cap_db)
}

const MODERN_RATIO: [f64; 8] = [1.0, 1.1, 1.8, 4.3, 10.0, 21.0, 38.0, 63.0];

/// The Modern voicing's ratio dial (C++ `ridge::mRatio`): 1 .. 63 : 1, infinity at the top (1e9).
pub fn m_ratio(v: f32) -> f64 {
    let x = (v as f64).clamp(0.0, 1.0) * 8.0;
    if v >= 0.999 {
        return 1e9;
    }
    if x >= 7.0 {
        return 63.0 * (2000.0f64 / 63.0).powf((x - 7.0) / (7.992 - 7.0));
    }
    let i = x as usize;
    MODERN_RATIO[i] * (MODERN_RATIO[i + 1] / MODERN_RATIO[i]).powf(x - i as f64)
}

/// The inverse of [`m_ratio`] (C++ `ridge::mRatioValue`).
pub fn m_ratio_value(ratio: f64) -> f32 {
    if ratio <= 1.0 {
        return 0.0;
    }
    if ratio >= 99.5 {
        return 1.0;
    }
    if ratio >= 63.0 {
        let x = 7.0 + (ratio / 63.0).ln() / (2000.0f64 / 63.0).ln() * 0.992;
        return x.min(0.998 * 8.0) as f32 / 8.0;
    }
    let mut i = 0;
    while i < 6 && ratio > MODERN_RATIO[i + 1] {
        i += 1;
    }
    let x = i as f64 + (ratio / MODERN_RATIO[i]).ln() / (MODERN_RATIO[i + 1] / MODERN_RATIO[i]).ln();
    (x / 8.0) as f32
}

/// The Ridge "omni" law's module ids (C++ `ridge::omni::Module`).
pub mod omni_module {
    pub const PRE: i32 = 1;
    pub const GATE: i32 = 2;
    pub const DS2: i32 = 3;
    pub const EQ: i32 = 4;
    pub const COMP: i32 = 5;
}

/// The omni module order as a stored parameter (C++ `ridge::omni::orderValue`).
pub fn order_value(order: &[i32; 5]) -> f32 {
    let mut code: i64 = 0;
    for &m in order {
        code = code * 10 + m.clamp(0, 9) as i64;
    }
    (code as f64 / 100000.0) as f32
}

/// The omni module order for a stored parameter (C++ `ridge::omni::orderOf`): a bad value gives the default chain.
pub fn order_of(v: f32) -> [i32; 5] {
    const DEFAULT: [i32; 5] = [1, 5, 3, 4, 2]; // pre, comp, ds2, eq, gate
    let mut code = (v as f64 * 100000.0).round() as i64;
    let mut order = [0i32; 5];
    for i in (0..5).rev() {
        order[i] = (code % 10) as i32;
        code /= 10;
    }
    let mut seen = 0u32;
    for m in order {
        if (1..=5).contains(&m) {
            seen |= 1 << m;
        }
    }
    if seen != 0x3e {
        order = DEFAULT;
    }
    order
}

/// The G-Channel EQ law's stored value scales (C++ `ridge::gch`).
pub mod gch {
    fn log_value(x: f64, lo: f64, hi: f64) -> f32 {
        ((x / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0) as f32
    }
    fn log_of(v: f32, lo: f64, hi: f64) -> f64 {
        lo * (hi / lo).powf((v as f64).clamp(0.0, 1.0))
    }
    pub fn gain_value(db: f64) -> f32 {
        ((db + 20.0) / 40.0).clamp(0.0, 1.0) as f32
    }
    pub fn gain_db(v: f32) -> f64 {
        40.0 * (v as f64).clamp(0.0, 1.0) - 20.0
    }
    pub fn lf_value(hz: f64) -> f32 {
        log_value(hz, 30.0, 450.0)
    }
    pub fn lf_hz(v: f32) -> f64 {
        log_of(v, 30.0, 450.0)
    }
    pub fn hf_value(khz: f64) -> f32 {
        log_value(khz, 1.5, 16.0)
    }
    pub fn hf_khz(v: f32) -> f64 {
        log_of(v, 1.5, 16.0)
    }
    pub fn lmf_value(khz: f64) -> f32 {
        log_value(khz, 0.2, 2.5)
    }
    pub fn lmf_khz(v: f32) -> f64 {
        log_of(v, 0.2, 2.5)
    }
    pub fn hmf_value(khz: f64) -> f32 {
        log_value(khz, 0.6, 7.0)
    }
    pub fn hmf_khz(v: f32) -> f64 {
        log_of(v, 0.6, 7.0)
    }
    pub fn q_value(q: f64) -> f32 {
        ((q - 0.1) / 3.4).clamp(0.0, 1.0) as f32
    }
    pub fn q(v: f32) -> f64 {
        0.1 + 3.4 * (v as f64).clamp(0.0, 1.0)
    }
}

fn e_param_text(param: usize, v: f32) -> String {
    use ridge_param as k;
    match param {
        k::LMF_Q | k::HMF_Q => format!("Q {:.2}", ridge_e_q(v)),
        k::LF_GAIN | k::LMF_GAIN | k::HMF_GAIN | k::HF_GAIN => format!("{:+.1} dB", ridge_band_gain_db(v, false)),
        k::COMP_THRESHOLD => format!("{:+.1} dB", ridge_e_comp_threshold_db(v)),
        k::GATE_RANGE => if v <= 0.0 { "off".into() } else { format!("{:.1} dB", ridge_e_gate_range_db(v)) },
        k::GATE_THRESHOLD => format!("{:+.1} dB", ridge_e_gate_threshold_db(v)),
        k::CURVE => "-".into(),
        _ => ridge_param_text(param, v),
    }
}

fn k4_param_text(param: usize, v: f32) -> String {
    use ridge_param as k;
    match param {
        k::LMF_Q | k::HMF_Q => format!("Q {:.2}", k4_q(v)),
        k::LPF => {
            let hz = ridge_lpf_hz(v);
            if v <= 0.0 || hz >= 15900.0 { "off".into() } else { hz_text(hz) }
        }
        k::K4_COLOUR => {
            const NAMES: [&str; 3] = ["brown", "black", "orange"];
            NAMES[k4_colour_index(v) as usize].into()
        }
        k::K4_MIC => format!("{:.1} dB", k4_mic_db(v)),
        k::K4_MAKEUP_OFFSET => format!("{:+.1} dB", k4_offset_db(v)),
        k::ANALOG => if on(v) { "VCA on".into() } else { "VCA off".into() },
        _ => e_param_text(param, v),
    }
}

fn modern_param_text(param: usize, v: f32) -> String {
    use ridge_param as k;
    match param {
        k::HPF => if v <= 0.0 { "off".into() } else { hz_text(modern_hpf_hz(v)) },
        k::LPF => if v <= 0.0 { "off".into() } else { hz_text(modern_lpf_khz(v) * 1000.0) },
        k::CURVE => if on(v) { "G type".into() } else { "E type".into() },
        k::LF_GAIN => format!("{:+.1} dB", modern_lf_gain_db(v)),
        k::LMF_GAIN | k::HMF_GAIN | k::HF_GAIN => format!("{:+.1} dB", modern_gain_db(v)),
        k::LF_FREQ => hz_text(modern_lf_hz(v)),
        k::LMF_FREQ => hz_text(modern_lmf_khz(v) * 1000.0),
        k::HMF_FREQ => hz_text(modern_hmf_khz(v) * 1000.0),
        k::HF_FREQ => hz_text(modern_hf_khz(v) * 1000.0),
        k::LMF_Q | k::HMF_Q => format!("Q {:.2}", modern_q(v)),
        k::COMP_RATIO => {
            let r = modern_ratio(v);
            if r > 1e6 {
                "inf : 1".into()
            } else if r < 10.0 {
                format!("{r:.1} : 1")
            } else {
                format!("{r:.0} : 1")
            }
        }
        k::GATE_HOLD => format!("{:.2} s", modern_hold_seconds(v)),
        k::COMP_PEAK => if on(v) { "peak".into() } else { "RMS".into() },
        k::MODERN => if on(v) { "modern console".into() } else { "off".into() },
        _ => k4_param_text(param, v),
    }
}

fn vocal_param_text(param: usize, v: f32) -> String {
    use ridge_param as k;
    match param {
        k::VOCAL => if on(v) { "vocal strip".into() } else { "off".into() },
        k::V_INPUT | k::V_OUTPUT => format!("{:+.1} dB", vox_strip::gain_db(v)),
        k::V_ORDER => vox_strip::order_name(vox_strip::order_of(v)).into(),
        k::V_DS_FREQ => hz_text(vox_strip::ds_freq_hz(v)),
        k::V_DP_FREQ => hz_text(vox_strip::dp_freq_hz(v)),
        k::V_DS_THRESHOLD | k::V_DP_THRESHOLD | k::V_COMP_THRESHOLD => {
            format!("{:.1} dB", vox_strip::threshold_db(v))
        }
        k::V_DS_SPLIT | k::V_DP_SPLIT => if on(v) { "split".into() } else { "broadband".into() },
        k::V_HPF_FREQ => hz_text(vox_strip::hpf_hz(v)),
        k::V_NOTCH_FREQ => hz_text(vox_strip::notch_hz(v)),
        k::V_NOTCH_GAIN => format!("{:+.1} dB", vox_strip::notch_gain_db(v)),
        k::V_HIGH_FREQ => hz_text(vox_strip::high_hz(v)),
        k::V_HIGH_GAIN => format!("{:+.1} dB", vox_strip::high_gain_db(v)),
        k::V_EXP_THRESHOLD => if v <= 0.0 { "off".into() } else { format!("{:.1} dB", vox_strip::exp_threshold_db(v)) },
        k::V_RATIO => format!("{:.1} : 1", vox_strip::ratio(v)),
        k::V_ATTACK => format!("{:.1} ms", vox_strip::attack_ms(v)),
        k::V_RELEASE => format!("{:.0} ms", vox_strip::release_ms(v)),
        k::V_MAKEUP => format!("{:+.1} dB", vox_strip::makeup_db(v)),
        k::V_KNEE => if on(v) { "soft".into() } else { "hard".into() },
        _ => on_off(v),
    }
}

// ------------------------------------------------------------------------------------------------------------- Glow

/// The Glow parameter indices (the C++ `glow::Param` order).
pub mod glow_param {
    pub const PEAK_REDUCTION: usize = 0;
    pub const GAIN: usize = 1;
    pub const MODE: usize = 2;
    pub const EMPHASIS: usize = 3;
    pub const MIX: usize = 4;
    pub const TRIM: usize = 5;
    pub const AUTO_MAKEUP: usize = 6;
    pub const OPTO_LAW: usize = 8;
    pub const ANALOG: usize = 9;
    pub const RELEASE_LAW: usize = 10;
    pub const MAKEUP_REF: usize = 11;
    pub const VU_DISPLAY: usize = 12;
    pub const OPTO_MEMORY: usize = 13;
    pub const SC_WEIGHTING: usize = 14;
}

/// Glow Leveler's parameter text (C++ `paramText (EffectKind::glowLeveler, …)`).
pub fn glow_param_text(param: usize, v: f32) -> String {
    use glow_param as k;
    match param {
        k::PEAK_REDUCTION => format!("{:.0}", v as f64 * 100.0),
        k::GAIN => format!("{:+.1} dB", glow::gain_db(v)),
        k::MODE => if on(v) { "limit".into() } else { "compress".into() },
        k::EMPHASIS | k::MIX => format!("{:.0}%", v as f64 * 100.0),
        k::TRIM => format!("{:+.1} dB", glow::trim_db(v)),
        k::AUTO_MAKEUP => if on(v) { "on".into() } else { "off".into() },
        k::OPTO_LAW | k::RELEASE_LAW => if on(v) { "measured".into() } else { "round 123".into() },
        k::MAKEUP_REF => format!("{:.0}", v as f64 * 100.0),
        k::VU_DISPLAY => match glow::vu_mode_of(v) {
            1 => "input".into(),
            2 => "output".into(),
            _ => "gain reduction".into(),
        },
        k::OPTO_MEMORY => if on(v) { "on".into() } else { "off".into() },
        k::SC_WEIGHTING => if on(v) { "even".into() } else { "emphasis".into() },
        k::ANALOG => match glow::analog_hz(v) {
            0 => "off".into(),
            50 => "50 Hz".into(),
            _ => "60 Hz".into(),
        },
        _ => format!("{:.2}", v),
    }
}

// ------------------------------------------------------------------------------------------------------------- Hush

/// The Hush parameter indices (the C++ `hush::Param` order).
pub mod hush_param {
    pub const FREQUENCY: usize = 0;
    pub const THRESHOLD: usize = 1;
    pub const RANGE: usize = 2;
    pub const MODE: usize = 3;
    pub const DETECTOR: usize = 4;
    pub const ALLROUND: usize = 10;
    pub const LOW_PASS: usize = 11;
    pub const LOOKAHEAD_TIME: usize = 12;
    pub const STEREO_LINK: usize = 13;
    pub const LINK_MID: usize = 14;
    pub const EXTERNAL: usize = 15;
    pub const INPUT: usize = 16;
    pub const DISPLAY: usize = 17;
    pub const OVERSAMPLING: usize = 18;
    pub const INPUT_PAN: usize = 20;
    pub const OUTPUT_PAN: usize = 21;
    pub const RANGE_LAW: usize = 22;
    pub const LINK_ONLY: usize = 23;
    pub const LINK_SIDE: usize = 24;
    pub const AIR: usize = 25;
    pub const MIX: usize = 26;
    pub const RELEASE: usize = 7;
    pub const OUTPUT: usize = 8;
    pub const VOICING: usize = 9;
}

/// Hush De-esser's parameter text (C++ `paramText (EffectKind::hushDeEsser, …)`).
pub fn hush_param_text(param: usize, v: f32) -> String {
    use hush_param as k;
    match param {
        k::FREQUENCY => hz_text(hush::hp_hz(v, true)),
        k::THRESHOLD => format!("{:.1} dB", hush::threshold_db(v)),
        k::RANGE => format!("{:.1} dB", hush::range_db(v)),
        k::MODE => if on(v) { "wideband".into() } else { "split".into() },
        k::DETECTOR => if on(v) { "band".into() } else { "high-pass".into() },
        k::ALLROUND => if on(v) { "allround".into() } else { "single vocal".into() },
        k::LOW_PASS => if v >= 0.999 { "off".into() } else { hz_text(hush::low_pass_hz(v)) },
        k::LOOKAHEAD_TIME => format!("{:.1} ms", hush::lookahead_time_ms(v)),
        k::STEREO_LINK => format!("{:.0}%", v as f64 * 100.0),
        k::LINK_MID => if on(v) { "mid".into() } else { "stereo".into() },
        k::EXTERNAL => if on(v) { "external".into() } else { "internal".into() },
        k::INPUT | k::OUTPUT => {
            if v <= 0.0 {
                "-inf dB".into()
            } else {
                format!("{:+.1} dB", hush::level_db(v, true))
            }
        }
        k::DISPLAY => if on(v) { "shown".into() } else { "hidden".into() },
        k::RELEASE => format!("{:.0} ms", hush::release_ms(v)),
        k::RANGE_LAW => if on(v) { "extended".into() } else { "round 165w".into() },
        k::LINK_ONLY => format!("{:.0}%", v as f64 * 100.0),
        k::LINK_SIDE => if on(v) { "side".into() } else { "mid".into() },
        k::AIR => if v <= 0.0 { "off".into() } else { format!("+{:.1} dB", hush::air_db(v)) },
        k::MIX => format!("{:.0}%", v as f64 * 100.0),
        k::INPUT_PAN | k::OUTPUT_PAN => {
            let pan = hush::pan_value(v);
            if pan.abs() < 0.0005 {
                "centre".into()
            } else if pan < 0.0 {
                format!("{:.0}% L", pan.abs() * 100.0)
            } else {
                format!("{:.0}% R", pan * 100.0)
            }
        }
        k::VOICING => if on(v) { "classic split".into() } else { "modern".into() },
        k::OVERSAMPLING => {
            let n = hush::oversampling_of(v);
            if n == 1 { "off".into() } else { format!("{n}x") }
        }
        _ => on_off(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ridge_param as k;

    #[test]
    fn ridge_texts() {
        assert_eq!(ridge_param_text(k::INPUT, 0.5), "+0.0 dB");
        assert_eq!(ridge_param_text(k::HPF, 0.0), "off");
        assert_eq!(ridge_param_text(k::LPF, 0.0), "off");
        assert_eq!(ridge_param_text(k::LF_GAIN, 0.5), "+0.0 dB / +0.0");
        assert_eq!(ridge_param_text(k::LF_FREQ, 0.0), "30 Hz");
        assert_eq!(ridge_param_text(k::LMF_Q, 0.0), "Q 0.50");
        assert_eq!(ridge_param_text(k::LF_BELL, 1.0), "bell");
        assert_eq!(ridge_param_text(k::CURVE, 0.0), "brown");
        assert_eq!(ridge_param_text(k::COMP_RATIO, 1.0), "inf : 1");
        assert_eq!(ridge_param_text(k::COMP_RATIO, 0.0), "1.0 : 1");
        assert_eq!(ridge_param_text(k::GATE_RANGE, 0.0), "off");
        assert_eq!(ridge_param_text(k::ORDER, 0.0), "EQ > dyn");
        assert_eq!(ridge_param_text(k::VOICING, 1.0), "E console");
        assert_eq!(ridge_param_text(k::ANALOG, 1.0), "on");
        assert_eq!(ridge_param_text(k::K4_COLOUR, 1.0), "orange");
        assert_eq!(ridge_param_text(k::MODERN, 1.0), "modern console");
        assert_eq!(ridge_param_text(k::COMP_PEAK, 1.0), "peak");
        assert_eq!(ridge_param_text(k::GATE_HOLD, 0.5), "2.00 s");
        assert_eq!(ridge_param_text(k::DRIVE_MODEL, 1.0), "Bass amp");
        assert_eq!(ridge_param_text(k::DRIVE_AMOUNT, 0.5), "5.0");
        assert_eq!(ridge_param_text(k::DRIVE_INPUT, 1.0), "+24 dB");
        assert_eq!(ridge_param_text(k::DRIVE_MIX, 0.5), "50%");
        assert_eq!(ridge_param_text(k::H32, 1.0), "32C console");
        assert_eq!(ridge_param_text(k::PHASE, 1.0), "inverted");
    }

    #[test]
    fn ridge_processing_laws() {
        // C++ oracle (build-cpp/liblynx_core.a, MixSuite.cpp)
        assert_eq!(comp_gr_cap_db(0.0), 1e9);
        assert_eq!(comp_gr_cap_db(0.5), 30.0);
        assert_eq!(comp_gr_cap_db(1.0), 60.0);
        assert_eq!(comp_attack_fine_seconds(0.5), 0.125);
        assert_eq!(comp_attack_fine_seconds(1.0), 0.25);

        // threshold 0.5 -> -20 dB, ratio 0.5 -> 5.75 : 1
        let threshold = ridge_comp_threshold_db(0.5);
        let ratio = ridge_ratio(0.5);
        for (x, want) in [(-60.0, -60.0), (-40.0, -40.0), (-20.0, -20.619565217391305), (-10.0, -18.260869565217391), (0.0, -16.521739130434781), (6.0, -15.478260869565219)] {
            let got = compressor_curve_db(x, threshold, ratio, comp_gr_cap_db(0.0));
            assert!((got - want).abs() < 1e-12, "curve({x}) = {got}, want {want}");
        }
        for (x, want) in [(-20.0, -20.619565217391305), (0.0, -15.0), (6.0, -9.0)] {
            let got = compressor_curve_db(x, threshold, ratio, comp_gr_cap_db(0.25));
            assert!((got - want).abs() < 1e-12, "capped({x}) = {got}, want {want}");
        }

        for (v, want) in [(0.0, 1.0), (0.25, 1.8), (0.5, 10.0), (0.999, 1e9), (1.0, 1e9)] {
            assert_eq!(m_ratio(v), want);
        }
        for (r, want) in [(1.0, 0.0), (4.3, 0.375), (63.0, 0.875), (200.0, 1.0), (2000.0, 1.0)] {
            assert_eq!(m_ratio_value(r), want);
        }

        let order = [1, 5, 3, 4, 2];
        assert_eq!(order_value(&order), 0.15342000126838684);
        assert_eq!(order_of(order_value(&order)), order);
        assert_eq!(order_of(0.0), order);
        assert_eq!(order_of(0.5), order);
        assert_eq!(order_of(1.0), order);
        assert_eq!(order_value(&[1, 2, 3, 4, 5]), 0.12345000356435776);
        assert_eq!(order_of(order_value(&[1, 2, 3, 4, 5])), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn ridge_gch_scales() {
        use gch;
        assert_eq!(gch::gain_db(0.5), 0.0);
        assert_eq!(gch::lf_hz(0.5), 116.18950038622251);
        assert_eq!(gch::hf_khz(0.5), 4.8989794855663558);
        assert_eq!(gch::lmf_khz(0.5), 0.70710678118654757);
        assert_eq!(gch::hmf_khz(0.5), 2.0493901531919199);
        assert_eq!(gch::q(0.5), 1.8);
        for v in [0.0, 0.25, 0.5, 0.75, 1.0] {
            assert!((gch::gain_value(gch::gain_db(v)) - v).abs() < 1e-6);
            assert!((gch::lf_value(gch::lf_hz(v)) - v).abs() < 1e-6);
            assert!((gch::hf_value(gch::hf_khz(v)) - v).abs() < 1e-6);
            assert!((gch::lmf_value(gch::lmf_khz(v)) - v).abs() < 1e-6);
            assert!((gch::hmf_value(gch::hmf_khz(v)) - v).abs() < 1e-6);
            assert!((gch::q_value(gch::q(v)) - v).abs() < 1e-6);
        }
    }

    #[test]
    fn glow_texts() {
        use glow_param as k;
        assert_eq!(glow_param_text(k::PEAK_REDUCTION, 0.5), "50");
        assert_eq!(glow_param_text(k::MODE, 1.0), "limit");
        assert_eq!(glow_param_text(k::EMPHASIS, 0.5), "50%");
        assert_eq!(glow_param_text(k::VU_DISPLAY, 0.5), "input");
        assert_eq!(glow_param_text(k::VU_DISPLAY, 1.0), "output");
        assert_eq!(glow_param_text(k::ANALOG, 0.5), "50 Hz");
        assert_eq!(glow_param_text(k::OPTO_LAW, 0.0), "round 123");
    }

    #[test]
    fn hush_texts() {
        use hush_param as k;
        assert_eq!(hush_param_text(k::MODE, 1.0), "wideband");
        assert_eq!(hush_param_text(k::DETECTOR, 1.0), "band");
        assert_eq!(hush_param_text(k::LOW_PASS, 1.0), "off");
        assert_eq!(hush_param_text(k::INPUT, 0.0), "-inf dB");
        assert_eq!(hush_param_text(k::DISPLAY, 1.0), "shown");
        assert_eq!(hush_param_text(k::RANGE_LAW, 0.0), "round 165w");
        assert_eq!(hush_param_text(k::LINK_SIDE, 1.0), "side");
        assert_eq!(hush_param_text(k::AIR, 0.0), "off");
        assert_eq!(hush_param_text(k::INPUT_PAN, 0.5), "centre");
        assert_eq!(hush_param_text(k::INPUT_PAN, 1.0), "100% R");
        assert_eq!(hush_param_text(k::VOICING, 1.0), "classic split");
        assert_eq!(hush_param_text(k::OVERSAMPLING, 0.0), "off");
    }
}
