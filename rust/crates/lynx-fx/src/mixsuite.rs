//! The parameter texts of `src/core/MixSuite.cpp` for the strip effects whose
//! registry entries are handled here: Ridge Strip, Glow Leveler, Hush De-esser,
//! Aether, Kiln Channel, Strike Shaper, Diptych, Corrode, Soundboard, Platter,
//! Timeprism, Harmonia, Fret Channel, Shell Channel and Ember. (Anvil Bus's
//! texts live with its engine in `lynx_dsp::anvil_bus`.)
//!
//! The C++ dispatches on `EffectKind`; this port uses [`StripKind`] because the
//! effect kinds live in `lynx-core`, outside this crate.

use lynx_dsp::{aether, corrode, diptych, ember_classic, glow, harmonia, hush, mixsuite::gain_to_db, mixsuite_ember as ember, mixsuite_fret as fret, mixsuite_kiln as kiln, mixsuite_shell as shell, platter, soundboard, strike_shaper as strike, timeprism, vox_strip};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripKind {
    Ridge,
    Glow,
    Hush,
    Aether,
    Kiln,
    Strike,
    Diptych,
    Corrode,
    Soundboard,
    Platter,
    Timeprism,
    Harmonia,
    Fret,
    Shell,
    Ember,
}

/// The C++ `lynx::mixsuite::paramText`.
pub fn param_text(kind: StripKind, param: usize, v: f32) -> String {
    match kind {
        StripKind::Ridge => ridge_param_text(param, v),
        StripKind::Glow => glow_param_text(param, v),
        StripKind::Hush => hush_param_text(param, v),
        StripKind::Aether => aether_param_text(param, v),
        StripKind::Kiln => kiln_param_text(param, v),
        StripKind::Strike => strike_param_text(param, v),
        StripKind::Diptych => diptych_param_text(param, v),
        StripKind::Corrode => corrode_param_text(param, v),
        StripKind::Soundboard => soundboard_param_text(param, v),
        StripKind::Platter => platter_param_text(param, v),
        StripKind::Timeprism => timeprism_param_text(param, v),
        StripKind::Harmonia => harmonia_param_text(param, v),
        StripKind::Fret => fret_param_text(param, v),
        StripKind::Shell => shell_param_text(param, v),
        StripKind::Ember => ember_param_text(param, v),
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


// ------------------------------------------------------------------------------------------------------------- Aether

/// The Aether parameter indices (the C++ `aether::Param` order).
pub mod aether_param {
    pub const AIR: usize = 0;
    pub const AIR_FREQ: usize = 1;
    pub const HARMONICS: usize = 2;
    pub const EXCITER_FREQ: usize = 3;
    pub const CHARACTER: usize = 4;
    pub const MIX: usize = 5;
    pub const OUTPUT: usize = 6;
    pub const DYNAMIC: usize = 7;
    pub const MID_AIR: usize = 8;
    pub const HIGH_AIR: usize = 9;
}

/// Aether's parameter text (C++ `paramText (EffectKind::aether, …)`).
pub fn aether_param_text(param: usize, v: f32) -> String {
    use aether_param as k;
    match param {
        k::AIR => format!("{:+.1} dB", aether::air_db(v)),
        k::AIR_FREQ => hz_text(aether::air_hz(v)),
        k::EXCITER_FREQ => hz_text(aether::exciter_hz(v)),
        k::CHARACTER => {
            if v < 0.05 {
                "even".into()
            } else if v > 0.95 {
                "odd".into()
            } else {
                format!("{:.0}% odd", v as f64 * 100.0)
            }
        }
        k::OUTPUT => format!("{:+.1} dB", lin(v, -12.0, 12.0)),
        k::DYNAMIC => on_off(v),
        _ => format!("{:.0}%", v as f64 * 100.0),
    }
}

// ------------------------------------------------------------------------------------------------------------- Kiln

/// The Kiln Channel parameter indices (the C++ `kiln::Param` order).
pub mod kiln_param {
    pub const INPUT: usize = 0;
    pub const OUTPUT: usize = 1;
    pub const CONSOLE: usize = 2;
    pub const DRIVE: usize = 3;
    pub const NOISE_REDUCTION: usize = 4;
    pub const GROUP: usize = 5;
    pub const GROUP_BYPASS: usize = 6;
    pub const MAIN_IN: usize = 7;
    pub const MAIN_OUT: usize = 8;
    pub const IO_LINK: usize = 9;
    pub const IO_GROUP: usize = 10;
}

/// Kiln Channel's parameter text (C++ `paramText (EffectKind::kilnChannel, …)`).
pub fn kiln_param_text(param: usize, v: f32) -> String {
    use kiln_param as k;
    match param {
        k::INPUT | k::OUTPUT => format!("{:+.1} dB", kiln::trim_db(v)),
        k::MAIN_IN | k::MAIN_OUT => format!("{:+.1} dB", kiln::main_db(v)),
        k::CONSOLE => kiln::console_name(kiln::console_step(v)).to_string(),
        k::DRIVE => format!("{:.1} dB", kiln::drive_db(v)),
        k::GROUP => {
            let g = kiln::group_of(v);
            if g == 0 {
                "None".into()
            } else {
                g.to_string()
            }
        }
        _ => if v >= 0.5 { "On".into() } else { "Off".into() },
    }
}


// ------------------------------------------------------------------------------------------------------------- Strike

/// The Strike Shaper parameter indices (the C++ `strike::Param` order).
pub mod strike_param {
    pub const ATTACK: usize = 0;
    pub const SUSTAIN: usize = 1;
    pub const OUTPUT: usize = 2;
    pub const GUARD: usize = 3;
    pub const MIX: usize = 4;
    pub const LINK: usize = 5;
    pub const DETECT_HP: usize = 6;
}

/// Strike Shaper's parameter text (C++ `strikeParamText`).
pub fn strike_param_text(param: usize, v: f32) -> String {
    use strike_param as k;
    match param {
        k::ATTACK => format!("{:+.1} dB", strike::attack_db(v)),
        k::SUSTAIN => format!("{:+.1} dB", strike::sustain_db(v)),
        k::OUTPUT => format!("{:+.1} dB", strike::output_db(v)),
        k::MIX => format!("{:.0}%", v as f64 * 100.0),
        k::DETECT_HP => {
            if v <= 0.0 {
                "off".into()
            } else {
                hz_text(strike::detect_hp_hz(v))
            }
        }
        _ => if v >= 0.5 { "On".into() } else { "Off".into() },
    }
}


// ------------------------------------------------------------------------------------------------------------- Diptych

/// The Diptych parameter indices (the C++ `diptych::Param` order).
pub mod diptych_param {
    pub const MODE: usize = 0;
    pub const INPUT: usize = 1;
    pub const MIX: usize = 2;
    pub const CROSS: usize = 3;
    pub const NOISE: usize = 4;
    pub const INPUT_MODE: usize = 5;
    pub const OUTPUT: usize = 6;
}

/// Diptych's parameter text (C++ `diptychParamText`).
pub fn diptych_param_text(param: usize, v: f32) -> String {
    use diptych_param as k;
    match param {
        k::MODE => diptych::MODES[diptych::mode_of(v) as usize].name.to_string(),
        k::INPUT => format!("{:+.1} dB", diptych::input_db(v)),
        k::OUTPUT => format!("{:+.1} dB", diptych::output_db(v)),
        k::INPUT_MODE => if diptych::mono_input(v) { "Mono".into() } else { "Stereo".into() },
        _ => format!("{:.0}%", v as f64 * 100.0),
    }
}

// ------------------------------------------------------------------------------------------------------------- Corrode

/// The Corrode parameter indices (the C++ `corrode::Param` order).
pub mod corrode_param {
    pub const AMOUNT: usize = 0;
    pub const FREQUENCY: usize = 1;
    pub const WIDTH: usize = 2;
    pub const NOISE: usize = 3;
    pub const STEREO: usize = 4;
}

/// Corrode's parameter text (C++ `corrodeParamText`).
pub fn corrode_param_text(param: usize, v: f32) -> String {
    use corrode_param as k;
    match param {
        k::AMOUNT | k::NOISE | k::STEREO => format!("{:.0}%", v as f64 * 100.0),
        k::FREQUENCY => hz_text(corrode::frequency_hz(v)),
        k::WIDTH => format!("{:.2} oct", corrode::width_oct(v)),
        _ => String::new(),
    }
}

// ------------------------------------------------------------------------------------------------------------- Soundboard

/// The Soundboard parameter indices (the C++ `soundboard::Param` order).
pub mod soundboard_param {
    pub const TYPE: usize = 0;
    pub const QUALITY: usize = 1;
    pub const TUNE: usize = 2;
    pub const DECAY: usize = 3;
    pub const MATERIAL: usize = 4;
    pub const BRIGHTNESS: usize = 5;
    pub const INHARMONICS: usize = 6;
    pub const RADIUS: usize = 7;
    pub const OPENING: usize = 8;
    pub const RATIO: usize = 9;
    pub const HIT: usize = 10;
    pub const LISTEN_L: usize = 11;
    pub const LISTEN_R: usize = 12;
    pub const SPREAD: usize = 13;
    pub const GAIN: usize = 14;
    pub const BLEED: usize = 15;
    pub const DRY_WET: usize = 16;
    pub const WIDTH: usize = 17;
    pub const FILTER_ON: usize = 18;
    pub const FILTER_HZ: usize = 19;
    pub const FILTER_WIDTH: usize = 20;
}

/// Soundboard's parameter text (C++ `soundboardParamText`).
pub fn soundboard_param_text(param: usize, v: f32) -> String {
    use soundboard_param as k;
    match param {
        k::TYPE => soundboard::kind_name(soundboard::kind_of(v)).to_string(),
        k::QUALITY => ["Eco", "Mid", "High", "Full"][soundboard::quality_of(v) as usize].to_string(),
        k::TUNE => hz_text(soundboard::tune_hz(v)),
        k::DECAY => format!("{:.2} s", soundboard::decay_seconds(v as f64)),
        k::MATERIAL | k::BRIGHTNESS | k::INHARMONICS => format!("{:+.0}%", soundboard::bipolar(v) * 100.0),
        k::SPREAD => format!("{:+.2} st", soundboard::bipolar(v)),
        k::GAIN => format!("{:+.1} dB", soundboard::gain_db(v)),
        k::FILTER_ON => if soundboard::on(v) { "On".into() } else { "Off".into() },
        k::FILTER_HZ => hz_text(soundboard::filter_hz_of(v)),
        k::FILTER_WIDTH => format!("{:.1} oct", soundboard::filter_octaves(v)),
        _ => format!("{:.0}%", v as f64 * 100.0),
    }
}

// ------------------------------------------------------------------------------------------------------------- Platter

/// The Platter parameter indices (the C++ `platter::Param` order).
pub mod platter_param {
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
}

/// Platter's parameter text (C++ `platterParamText`).
pub fn platter_param_text(param: usize, v: f32) -> String {
    use platter_param as k;
    match param {
        k::TRACING_ON | k::PINCH_ON | k::MONO => if platter::on(v) { "On".into() } else { "Off".into() },
        k::HARD => if platter::on(v) { "Hard".into() } else { "Soft".into() },
        k::TRACING_FREQ | k::PINCH_FREQ => hz_text(platter::band_hz(v)),
        k::TRACING_WIDTH | k::PINCH_WIDTH => format!("{:.2}", platter::band_q(v)),
        k::CRACKLE_DENSITY => format!("{:.1}", platter::density(v)),
        _ => format!("{:.0}%", v as f64 * 100.0),
    }
}

// ------------------------------------------------------------------------------------------------------------- Timeprism

/// The Timeprism parameter indices (the C++ `timeprism::Param` order).
pub mod timeprism_param {
    pub const TIME: usize = 0;
    pub const FEEDBACK: usize = 1;
    pub const SHIFT: usize = 2;
    pub const TILT: usize = 3;
    pub const SPRAY: usize = 4;
    pub const DELAY_MIX: usize = 5;
    pub const MIX: usize = 6;
    pub const MASK: usize = 7;
    pub const STEREO: usize = 8;
    pub const INPUT: usize = 9;
    pub const DELAY_ON: usize = 10;
    pub const TIME_UNIT: usize = 11;
    pub const DIVISIONS: usize = 12;
    pub const SIXTEENTHS: usize = 13;
    pub const FREEZER_ON: usize = 14;
    pub const FREEZE: usize = 15;
    pub const FREEZE_MODE: usize = 16;
    pub const RETRIGGER: usize = 17;
    pub const SYNC_UNITS: usize = 18;
    pub const INTERVAL: usize = 19;
    pub const INTERVAL_BEATS: usize = 20;
    pub const FADE_TYPE: usize = 21;
    pub const FADE_IN: usize = 22;
    pub const FADE_OUT: usize = 23;
    pub const CROSSFADE: usize = 24;
    pub const SENSITIVITY: usize = 25;
    pub const RESOLUTION: usize = 26;
    pub const ORDER: usize = 27;
}

/// Timeprism's stepped-index law (C++ `timeprism::stepOf`), kept local because the
/// `lynx-dsp` copy is private to that crate.
fn timeprism_step_of(v: f32, steps: i32) -> i32 {
    ((v * (steps - 1) as f32).round() as i32).clamp(0, steps - 1)
}

/// Timeprism's parameter text (C++ `timeprismParamText`).
pub fn timeprism_param_text(param: usize, v: f32) -> String {
    use timeprism_param as k;
    match param {
        k::FREEZER_ON | k::FREEZE | k::DELAY_ON | k::SYNC_UNITS => {
            if timeprism::on(v) { "On".into() } else { "Off".into() }
        }
        k::FREEZE_MODE => if timeprism::on(v) { "Retrigger".into() } else { "Manual".into() },
        k::RETRIGGER => if timeprism::on(v) { "Sync".into() } else { "Onsets".into() },
        k::FADE_TYPE => if timeprism::on(v) { "Envelope".into() } else { "Crossfade".into() },
        k::ORDER => if timeprism::on(v) { "Dly > Frz".into() } else { "Frz > Dly".into() },
        k::INTERVAL => format!("{:.0} ms", timeprism::interval_seconds(v) * 1000.0),
        k::FADE_IN => format!("{:.0} ms", timeprism::fade_in_seconds(v) * 1000.0),
        k::FADE_OUT => format!("{:.0} ms", timeprism::fade_out_seconds(v) * 1000.0),
        k::TIME => format!("{:.0} ms", timeprism::time_seconds(v) * 1000.0),
        k::TIME_UNIT => ["Time", "Notes", "16th", "16th T", "16th D"][timeprism_step_of(v, 5) as usize].to_string(),
        k::SIXTEENTHS => format!("{:.0}", (1 + timeprism_step_of(v, 16)) as f64),
        k::TILT => format!("{:+.2}", timeprism::tilt_of(v)),
        k::SPRAY => format!("{:.0} ms", timeprism::spray_of(v) * 1000.0),
        k::MASK => format!("{:+.0}%", timeprism::mask_of(v) * 100.0),
        k::SHIFT => format!("{:+.1} Hz", timeprism::shift_hz(v)),
        k::RESOLUTION => ["Low", "Mid", "High", "Ultra"][timeprism::resolution_of(v) as usize].to_string(),
        _ => format!("{:.0}%", v as f64 * 100.0),
    }
}

// ------------------------------------------------------------------------------------------------------------- Harmonia

/// The Harmonia parameter indices (the C++ `harmonia::Param` order).
pub mod harmonia_param {
    pub const FREQUENCY: usize = 0;
    pub const DECAY: usize = 1;
    pub const STRETCH: usize = 2;
    pub const SHIFT: usize = 3;
    pub const HF_DAMP: usize = 4;
    pub const LF_DAMP: usize = 5;
    pub const MIX: usize = 6;
    pub const MOD_MODE: usize = 7;
    pub const MOD_RATE: usize = 8;
    pub const PITCH_MOD: usize = 9;
    pub const HARMONICS: usize = 10;
    pub const UNISON: usize = 11;
    pub const UNISON_AMOUNT: usize = 12;
    pub const INPUT: usize = 13;
}

/// Harmonia's parameter text (C++ `harmoniaParamText`).
pub fn harmonia_param_text(param: usize, v: f32) -> String {
    use harmonia_param as k;
    match param {
        k::FREQUENCY => hz_text(harmonia::frequency_hz(v)),
        k::SHIFT => format!("{:+.1} st", harmonia::shift_semis(v)),
        k::STRETCH => format!("{:+.0}%", harmonia::stretch_of(v) * 100.0),
        k::DECAY => {
            let s = harmonia::decay_seconds(v);
            if s < 1.0 {
                format!("{:.0} ms", s * 1000.0)
            } else {
                format!("{:.2} s", s)
            }
        }
        k::MOD_MODE => ["None", "Chorus", "Wander", "Granular"][harmonia::mode_of(v)].to_string(),
        k::PITCH_MOD => format!("{:.2} st", harmonia::pitch_mod_semis(v)),
        k::HARMONICS => format!("{:.0}", harmonia::harmonic_count(v) as f64),
        k::UNISON => format!("{:.0}", harmonia::unison_voices(v) as f64),
        k::INPUT => format!("{:+.1} dB", harmonia::input_db(v)),
        _ => format!("{:.0}%", v as f64 * 100.0),
    }
}


// ------------------------------------------------------------------------------------------------------------- Fret

/// The Fret Channel parameter indices (the C++ `fret::Param` order).
pub mod fret_param {
    pub const INPUT: usize = 0;
    pub const OUTPUT: usize = 1;
    pub const OUTPUT_MIX: usize = 2;
    pub const PHASE_CORRECTION: usize = 3;
    pub const ALIGN_MODE: usize = 4;
    pub const DELAY_IN: usize = 5;
    pub const DELAY: usize = 6;
    pub const PHASE_INVERT: usize = 7;
    pub const ALL_PASS_IN: usize = 8;
    pub const ALL_PASS_FREQ: usize = 9;
    pub const ALL_PASS_Q: usize = 10;
    pub const ALL_PASS_ORDER: usize = 11;
    pub const HPF: usize = 12;
    pub const EQ_IN: usize = 13;
    pub const EQ_PRE_POST: usize = 14;
    pub const LPF: usize = 15;
    pub const LOW_GAIN: usize = 16;
    pub const MID_FREQ: usize = 17;
    pub const MID_GAIN: usize = 18;
    pub const HIGH_GAIN: usize = 19;
    pub const COMP_IN: usize = 20;
    pub const COMP_THRESHOLD: usize = 21;
    pub const COMP_MIX: usize = 22;
    pub const COMP_AUTO_GAIN: usize = 23;
    pub const COMP_MODE: usize = 24;
    pub const DRIVE_IN: usize = 25;
    pub const DRIVE_MODEL: usize = 26;
    pub const PRE_AMP: usize = 27;
    pub const GUITAR_DRIVE: usize = 28;
    pub const GUITAR_BOOST: usize = 29;
    pub const GUITAR_PUNCH: usize = 30;
    pub const GUITAR_EDGE: usize = 31;
    pub const BASS_DRIVE: usize = 32;
    pub const BASS_PUNCH: usize = 33;
    pub const BASS_SHAPE: usize = 34;
    pub const DRIVE_MIX: usize = 35;
    pub const MONO_LISTEN: usize = 36;
    pub const SC_LISTEN: usize = 37;
    pub const AUTO_LISTEN: usize = 38;
}

/// Fret Channel's parameter text (C++ `fretParamText`).
pub fn fret_param_text(param: usize, v: f32) -> String {
    use fret_param as k;
    match param {
        k::INPUT | k::OUTPUT => format!("{:+.1} dB", fret::gain_db(v)),
        k::OUTPUT_MIX | k::COMP_MIX | k::DRIVE_MIX => format!("{:.1} %", v as f64 * 100.0),
        k::ALIGN_MODE => fret::align_name(fret::align_of(v)).to_string(),
        k::DELAY => format!("{:+.2} ms", fret::delay_ms(v)),
        k::ALL_PASS_FREQ => format!("{:.0} Hz", fret::all_pass_hz(v)),
        k::ALL_PASS_Q => format!("{:.2}", fret::all_pass_q_of(v)),
        k::ALL_PASS_ORDER => if on(v) { "2nd".into() } else { "1st".into() },
        k::HPF => {
            if v <= 0.0 {
                "Off".into()
            } else {
                format!("{:.0} Hz", fret::hpf_hz(v))
            }
        }
        k::LPF => {
            if v >= 0.9999 {
                "Off".into()
            } else {
                format!("{:.1} kHz", fret::lpf_khz(v))
            }
        }
        k::LOW_GAIN | k::MID_GAIN | k::HIGH_GAIN => format!("{:+.1} dB", fret::shelf_db(v)),
        k::MID_FREQ => format!("{:.2} kHz", fret::mid_khz(v)),
        k::COMP_THRESHOLD => format!("{:.1} dB", fret::threshold_db(v)),
        k::COMP_MODE => fret::mode_name(fret::mode_of(v)).to_string(),
        k::DRIVE_MODEL => if on(v) { "Bass amp".into() } else { "Guitar amp".into() },
        k::PRE_AMP => format!("{:+.1} dB", fret::pre_amp_db(v)),
        k::GUITAR_DRIVE | k::BASS_DRIVE => format!("{:.2}", fret::amp_drive(v)),
        k::GUITAR_BOOST | k::GUITAR_PUNCH | k::BASS_PUNCH => format!("{:+.0} %", fret::voice_pct(v)),
        k::GUITAR_EDGE | k::BASS_SHAPE => format!("{:.2}", fret::voice_steps(v)),
        k::EQ_PRE_POST => if on(v) { "Post".into() } else { "Pre".into() },
        _ => if v >= 0.5 { "On".into() } else { "Off".into() },
    }
}

// ------------------------------------------------------------------------------------------------------------- Shell

/// The Shell Channel parameter indices (the C++ `shell::Param` order).
pub mod shell_param {
    pub const INPUT: usize = 0;
    pub const GATE_ON: usize = 1;
    pub const GATE_ATTACK: usize = 2;
    pub const GATE_HOLD: usize = 3;
    pub const GATE_RELEASE: usize = 4;
    pub const GATE_OPEN: usize = 5;
    pub const GATE_CLOSE: usize = 6;
    pub const GATE_RANGE: usize = 7;
    pub const TS_GAIN: usize = 8;
    pub const TS_SPEED: usize = 9;
    pub const TS_AMOUNT: usize = 10;
    pub const TS_ON: usize = 11;
    pub const TS_INVERT: usize = 12;
    pub const TS_LISTEN: usize = 13;
    pub const HF_ON: usize = 14;
    pub const HF_FREQ: usize = 15;
    pub const HF_DRIVE: usize = 16;
    pub const HF_AMOUNT: usize = 17;
    pub const LF_ON: usize = 18;
    pub const LF_FREQ: usize = 19;
    pub const LF_DRIVE: usize = 20;
    pub const LF_AMOUNT: usize = 21;
    pub const LMC_ON: usize = 22;
    pub const LMC_NARROW: usize = 23;
    pub const LMC_COMP: usize = 24;
    pub const LMC_MAKEUP: usize = 25;
    pub const LMC_MIX: usize = 26;
    pub const OUTPUT: usize = 27;
    pub const OUTPUT_MIX: usize = 28;
    pub const PROCESS_ORDER: usize = 29;
}

/// Shell Channel's parameter text (C++ `shellParamText`).
pub fn shell_param_text(param: usize, v: f32) -> String {
    use shell_param as k;
    match param {
        k::INPUT | k::OUTPUT | k::TS_GAIN | k::LMC_MAKEUP => format!("{:+.1} dB", shell::gain_db(v)),
        k::GATE_ATTACK => format!("{:.3} s", shell::attack_s(v)),
        k::GATE_HOLD => format!("{:.0} ms", shell::hold_ms(v)),
        k::GATE_RELEASE => format!("{:.2} s", shell::release_s(v)),
        k::GATE_OPEN | k::GATE_CLOSE => format!("{:.1} dB", shell::threshold_db(v)),
        k::GATE_RANGE => format!("{:.1} dB", shell::range_db(v)),
        k::TS_SPEED => format!("{:.2}", v as f64),
        k::TS_AMOUNT | k::HF_AMOUNT | k::LF_AMOUNT | k::LMC_COMP | k::LMC_MIX | k::OUTPUT_MIX => {
            format!("{:.1} %", v as f64 * 100.0)
        }
        k::HF_FREQ => format!("{:.0} Hz", shell::hf_hz(v)),
        k::LF_FREQ => format!("{:.0} Hz", shell::lf_hz(v)),
        k::HF_DRIVE | k::LF_DRIVE => format!("{:.2}", shell::drive_steps(v)),
        k::PROCESS_ORDER => shell::order_text(shell::order_index(v)),
        _ => if v >= 0.5 { "On".into() } else { "Off".into() },
    }
}

// ------------------------------------------------------------------------------------------------------------- Ember

/// The Ember parameter indices (the C++ `ember::Param` order in MixSuite.h).
/// Note: these follow the C++ enum; `lynx_dsp::mixsuite_ember`'s named constants
/// for the round-152+ tail (EFFECT_LAW onward) sit one past the C++ indices, so
/// the text dispatch here uses the C++ numbering throughout.
pub mod ember_param {
    pub const DRIVE: usize = 0;
    pub const STYLE: usize = 1;
    pub const TONE: usize = 2;
    pub const LOW_CUT: usize = 3;
    pub const HIGH_CUT: usize = 4;
    pub const MIX: usize = 5;
    pub const OUTPUT: usize = 6;
    pub const AUTO_GAIN: usize = 7;
    pub const QUALITY: usize = 8;
    pub const BANDS: usize = 9;
    pub const XOVER1: usize = 10;
    pub const XOVER2: usize = 11;
    pub const XOVER3: usize = 12;
    pub const XOVER_SLOPE: usize = 13;
    pub const BAND1_MIX: usize = 14;
    pub const BAND1_LEVEL: usize = 15;
    pub const BAND2_STYLE: usize = 16;
    pub const BAND2_DRIVE: usize = 17;
    pub const BAND2_MIX: usize = 18;
    pub const BAND2_LEVEL: usize = 19;
    pub const BAND3_STYLE: usize = 20;
    pub const BAND3_DRIVE: usize = 21;
    pub const BAND3_MIX: usize = 22;
    pub const BAND3_LEVEL: usize = 23;
    pub const BAND4_STYLE: usize = 24;
    pub const BAND4_DRIVE: usize = 25;
    pub const BAND4_MIX: usize = 26;
    pub const BAND4_LEVEL: usize = 27;
    pub const INPUT_GAIN: usize = 28;
    /// Bands 1..4 round-128 fields (9 per band: on, state, bass, mid, treble,
    /// presence, feedback, feedback freq, dynamics), then bands 5..6 ditto.
    pub const BAND1_ON: usize = 29;
    pub const BAND1_STATE: usize = 30;
    pub const BAND1_BASS: usize = 31;
    pub const BAND1_MID: usize = 32;
    pub const BAND1_TREBLE: usize = 33;
    pub const BAND1_PRESENCE: usize = 34;
    pub const BAND1_FEEDBACK: usize = 35;
    pub const BAND1_FEEDBACK_FREQ: usize = 36;
    pub const BAND1_DYNAMICS: usize = 37;
    pub const BAND2_ON: usize = 38;
    pub const BAND2_STATE: usize = 39;
    pub const BAND2_BASS: usize = 40;
    pub const BAND2_MID: usize = 41;
    pub const BAND2_TREBLE: usize = 42;
    pub const BAND2_PRESENCE: usize = 43;
    pub const BAND2_FEEDBACK: usize = 44;
    pub const BAND2_FEEDBACK_FREQ: usize = 45;
    pub const BAND2_DYNAMICS: usize = 46;
    pub const BAND3_ON: usize = 47;
    pub const BAND3_STATE: usize = 48;
    pub const BAND3_BASS: usize = 49;
    pub const BAND3_MID: usize = 50;
    pub const BAND3_TREBLE: usize = 51;
    pub const BAND3_PRESENCE: usize = 52;
    pub const BAND3_FEEDBACK: usize = 53;
    pub const BAND3_FEEDBACK_FREQ: usize = 54;
    pub const BAND3_DYNAMICS: usize = 55;
    pub const BAND4_ON: usize = 56;
    pub const BAND4_STATE: usize = 57;
    pub const BAND4_BASS: usize = 58;
    pub const BAND4_MID: usize = 59;
    pub const BAND4_TREBLE: usize = 60;
    pub const BAND4_PRESENCE: usize = 61;
    pub const BAND4_FEEDBACK: usize = 62;
    pub const BAND4_FEEDBACK_FREQ: usize = 63;
    pub const BAND4_DYNAMICS: usize = 64;
    pub const BAND5_ON: usize = 103;
    pub const BAND5_STATE: usize = 104;
    pub const BAND5_BASS: usize = 105;
    pub const BAND5_MID: usize = 106;
    pub const BAND5_TREBLE: usize = 107;
    pub const BAND5_PRESENCE: usize = 108;
    pub const BAND5_FEEDBACK: usize = 109;
    pub const BAND5_FEEDBACK_FREQ: usize = 110;
    pub const BAND5_DYNAMICS: usize = 111;
    pub const BAND6_ON: usize = 112;
    pub const BAND6_STATE: usize = 113;
    pub const BAND6_BASS: usize = 114;
    pub const BAND6_MID: usize = 115;
    pub const BAND6_TREBLE: usize = 116;
    pub const BAND6_PRESENCE: usize = 117;
    pub const BAND6_FEEDBACK: usize = 118;
    pub const BAND6_FEEDBACK_FREQ: usize = 119;
    pub const BAND6_DYNAMICS: usize = 120;
    pub const PUNISH: usize = 65;
    pub const THUMP: usize = 66;
    pub const STEEP: usize = 67;
    pub const VOICE: usize = 68;
    pub const WIDE_CUTS: usize = 69;
    pub const LOW_CUT_WIDE: usize = 70;
    pub const HIGH_CUT_WIDE: usize = 71;
    pub const VOICING: usize = 72;
    pub const CLASSIC_STYLE: usize = 73;
    pub const CLASSIC_DRIVE: usize = 74;
    pub const CLASSIC_PUNISH: usize = 75;
    pub const CLASSIC_LOW_CUT: usize = 76;
    pub const CLASSIC_THUMP: usize = 77;
    pub const CLASSIC_TONE: usize = 78;
    pub const CLASSIC_HIGH_CUT: usize = 79;
    pub const CLASSIC_STEEP: usize = 80;
    pub const CLASSIC_MIX: usize = 81;
    pub const CLASSIC_OUTPUT: usize = 82;
    pub const CHANNEL_MODE: usize = 83;
    pub const BAND1_DRIVE_PAN: usize = 84;
    pub const BAND2_DRIVE_PAN: usize = 85;
    pub const BAND3_DRIVE_PAN: usize = 86;
    pub const BAND4_DRIVE_PAN: usize = 87;
    pub const BAND1_PAN: usize = 88;
    pub const BAND2_PAN: usize = 89;
    pub const BAND3_PAN: usize = 90;
    pub const BAND4_PAN: usize = 91;
    pub const BANDS_MORE: usize = 92;
    pub const XOVER4: usize = 93;
    pub const XOVER5: usize = 94;
    pub const BAND5_STYLE: usize = 95;
    pub const BAND5_DRIVE: usize = 96;
    pub const BAND5_MIX: usize = 97;
    pub const BAND5_LEVEL: usize = 98;
    pub const BAND6_STYLE: usize = 99;
    pub const BAND6_DRIVE: usize = 100;
    pub const BAND6_MIX: usize = 101;
    pub const BAND6_LEVEL: usize = 102;
    pub const BAND5_DRIVE_PAN: usize = 121;
    pub const BAND6_DRIVE_PAN: usize = 122;
    pub const BAND5_PAN: usize = 123;
    pub const BAND6_PAN: usize = 124;
    pub const INPUT_PAN: usize = 125;
    pub const OUTPUT_PAN: usize = 126;
    pub const BAND1_CHARACTER: usize = 127;
    pub const BAND2_CHARACTER: usize = 128;
    pub const BAND3_CHARACTER: usize = 129;
    pub const BAND4_CHARACTER: usize = 130;
    pub const BAND5_CHARACTER: usize = 131;
    pub const BAND6_CHARACTER: usize = 132;
    pub const CROSS_SLOPE1: usize = 133;
    pub const CROSS_SLOPE2: usize = 134;
    pub const CROSS_SLOPE3: usize = 135;
    pub const CROSS_SLOPE4: usize = 136;
    pub const CROSS_SLOPE5: usize = 137;
    pub const PROCESSING: usize = 138;
    pub const LFO1_RATE: usize = 139;
    pub const LFO1_SHAPE: usize = 140;
    pub const LFO2_RATE: usize = 141;
    pub const LFO2_SHAPE: usize = 142;
    pub const ENV_ATTACK: usize = 143;
    pub const ENV_RELEASE: usize = 144;
    pub const MOD1_SOURCE: usize = 145;
    pub const MOD1_TARGET: usize = 146;
    pub const MOD1_AMOUNT: usize = 147;
    pub const MOD2_SOURCE: usize = 148;
    pub const MOD2_TARGET: usize = 149;
    pub const MOD2_AMOUNT: usize = 150;
    pub const MOD3_SOURCE: usize = 151;
    pub const MOD3_TARGET: usize = 152;
    pub const MOD3_AMOUNT: usize = 153;
    pub const MOD4_SOURCE: usize = 154;
    pub const MOD4_TARGET: usize = 155;
    pub const MOD4_AMOUNT: usize = 156;
    pub const EFFECT_LAW: usize = 157;
    pub const CLASSIC_AUTO: usize = 158;
    pub const CLASSIC_LAW: usize = 159;
    pub const CLASSIC_HOT: usize = 160;
    pub const LAW: usize = 161;
    pub const TAPE_SPEED: usize = 162;
}

fn ember_style_name(s: ember::Style) -> &'static str {
    match s {
        ember::Style::Tube | ember::Style::TubeBiased => "tube",
        ember::Style::Tape => "tape",
        ember::Style::Transistor => "transistor",
        ember::Style::Fuzz => "fuzz",
        ember::Style::Console => "console",
    }
}

/// Ember's parameter text (C++ `paramText (EffectKind::ember, …)` in MixSuite.cpp).
/// The band style/drive/mix/level, character, slope, modulation and Classic laws
/// are reused from `lynx_dsp::{mixsuite_ember, ember_classic}`.
pub fn ember_param_text(param: usize, v: f32) -> String {
    use ember_param as k;
    match param {
        k::DRIVE => format!("{:+.1} dB ({:.1})", ember::drive_db(v), ember::drive_steps(v)),
        k::PUNISH | k::THUMP | k::WIDE_CUTS => on_off(v),
        k::STEEP => if on(v) { "30 dB/oct".into() } else { "gentle".into() },
        k::VOICE => ember::voice_name(ember::voice_index(v)).into(),
        k::LOW_CUT_WIDE => if v <= 0.0 { "off".into() } else { hz_text(ember::low_cut_wide_hz(v)) },
        k::HIGH_CUT_WIDE => if v >= 1.0 { "off".into() } else { hz_text(ember::high_cut_wide_hz(v)) },
        k::STYLE | k::BAND2_STYLE | k::BAND3_STYLE | k::BAND4_STYLE | k::BAND5_STYLE | k::BAND6_STYLE => {
            ember_style_name(ember::style_of(v)).into()
        }
        k::TONE => format!("{:+.0}%", ember::tone_tilt(v) * 100.0),
        k::LOW_CUT => if v <= 0.0 { "off".into() } else { hz_text(ember::low_cut_hz(v)) },
        k::HIGH_CUT => if v >= 1.0 { "off".into() } else { hz_text(ember::high_cut_hz(v)) },
        k::MIX | k::CLASSIC_MIX => format!("{:.0}%", v as f64 * 100.0),
        k::OUTPUT => format!("{:+.1} dB", lin(v, -18.0, 18.0)),
        k::AUTO_GAIN => on_off(v),
        k::QUALITY => format!("{}x", ember::oversampling(v)),
        k::BANDS => {
            let n = ember::band_count(v);
            if n == 1 { "1 band".into() } else { format!("{n} bands") }
        }
        k::XOVER1 | k::XOVER2 | k::XOVER3 | k::XOVER4 | k::XOVER5 => hz_text(ember::crossover_hz(v)),
        k::BANDS_MORE => {
            let m = (v.clamp(0.0, 1.0) as f64 * 2.0).round() as i32;
            if m == 0 { "off".into() } else { format!("{} bands", ember::FIRST_BANDS as i32 + m) }
        }
        k::BAND1_CHARACTER | k::BAND2_CHARACTER | k::BAND3_CHARACTER | k::BAND4_CHARACTER | k::BAND5_CHARACTER
        | k::BAND6_CHARACTER => ember::character_name(ember::character_index(v)).into(),
        k::XOVER_SLOPE => format!("{} dB/oct", ember::slope_db_oct(v)),
        k::CROSS_SLOPE1 | k::CROSS_SLOPE2 | k::CROSS_SLOPE3 | k::CROSS_SLOPE4 | k::CROSS_SLOPE5 => {
            let s = ember::own_slope_db_oct(v);
            if s == 0 { "global".into() } else { format!("{s} dB/oct") }
        }
        k::PROCESSING => if on(v) { "Linear phase".into() } else { "Minimum phase".into() },
        k::LFO1_RATE | k::LFO2_RATE => {
            let hz = ember::lfo_rate_hz(v);
            if hz < 10.0 { format!("{hz:.2} Hz") } else { format!("{hz:.1} Hz") }
        }
        k::LFO1_SHAPE | k::LFO2_SHAPE => match ember::lfo_shape_of(v) {
            ember::LfoShape::Sine => "Sine".into(),
            ember::LfoShape::Triangle => "Triangle".into(),
            ember::LfoShape::Square => "Square".into(),
            ember::LfoShape::EaseIn => "Ease in".into(),
            ember::LfoShape::EaseOut => "Ease out".into(),
        },
        k::ENV_ATTACK => format!("{:.1} ms", ember::env_attack_ms(v)),
        k::ENV_RELEASE => {
            let ms = ember::env_release_ms(v);
            if ms < 1000.0 { format!("{ms:.0} ms") } else { format!("{:.2} s", ms / 1000.0) }
        }
        k::MOD1_SOURCE | k::MOD2_SOURCE | k::MOD3_SOURCE | k::MOD4_SOURCE => match ember::mod_source_of(v) {
            ember::ModSource::Off => "Off".into(),
            ember::ModSource::Lfo1 => "LFO 1".into(),
            ember::ModSource::Lfo2 => "LFO 2".into(),
            ember::ModSource::Envelope => "Envelope".into(),
        },
        k::MOD1_TARGET | k::MOD2_TARGET | k::MOD3_TARGET | k::MOD4_TARGET => {
            ember::mod_target_name(ember::mod_target_of(v)).into()
        }
        k::MOD1_AMOUNT | k::MOD2_AMOUNT | k::MOD3_AMOUNT | k::MOD4_AMOUNT => {
            format!("{:+.3}", ember::mod_amount(v))
        }
        k::EFFECT_LAW => if on(v) { "measured".into() } else { "static".into() },
        k::CLASSIC_AUTO => on_off(v),
        k::CLASSIC_LAW => if on(v) { "measured".into() } else { "round 136".into() },
        k::CLASSIC_HOT => if on(v) { "measured".into() } else { "round 187".into() },
        k::LAW => if on(v) { "Measured".into() } else { "Classic".into() },
        k::TAPE_SPEED => ember::tape_speed_name(ember::tape_speed_index(v)).into(),
        k::BAND2_DRIVE | k::BAND3_DRIVE | k::BAND4_DRIVE | k::BAND5_DRIVE | k::BAND6_DRIVE => {
            format!("{:+.1} dB", ember::drive_db(v))
        }
        k::BAND1_MIX | k::BAND2_MIX | k::BAND3_MIX | k::BAND4_MIX | k::BAND5_MIX | k::BAND6_MIX => {
            format!("{:.0}%", v as f64 * 100.0)
        }
        k::BAND1_LEVEL | k::BAND2_LEVEL | k::BAND3_LEVEL | k::BAND4_LEVEL | k::BAND5_LEVEL | k::BAND6_LEVEL => {
            format!("{:+.1} dB", ember::band_level_db(v))
        }
        k::INPUT_GAIN => format!("{:+.1} dB", ember::input_db(v)),
        k::VOICING => if on(v) { "Classic".into() } else { "Ember".into() },
        k::CLASSIC_STYLE => ["A", "E", "N", "T", "P"][ember_classic::style_of(v).clamp(0, 4) as usize].into(),
        k::CLASSIC_DRIVE => format!("{:.1}", ember_classic::drive_units(v)),
        k::CLASSIC_PUNISH | k::CLASSIC_THUMP => on_off(v),
        k::CLASSIC_STEEP => if on(v) { "steep".into() } else { "gentle".into() },
        k::CLASSIC_LOW_CUT => hz_text(ember_classic::low_cut_hz(v)),
        k::CLASSIC_TONE => format!("{:+.1} dB", ember_classic::tone_db(v)),
        k::CLASSIC_HIGH_CUT => hz_text(ember_classic::high_cut_hz(v)),
        k::CLASSIC_OUTPUT => format!("{:+.1} dB", ember_classic::output_db(v)),
        k::CHANNEL_MODE => if on(v) { "Mid/Side".into() } else { "Left/Right".into() },
        k::BAND1_DRIVE_PAN | k::BAND2_DRIVE_PAN | k::BAND3_DRIVE_PAN | k::BAND4_DRIVE_PAN | k::BAND5_DRIVE_PAN
        | k::BAND6_DRIVE_PAN => {
            let pan = ember::pan_of(v);
            if pan.abs() < 0.005 {
                "centre".into()
            } else {
                format!("{:.0}% {}", pan.abs() * 100.0, if pan < 0.0 { "L/M" } else { "R/S" })
            }
        }
        k::BAND1_PAN | k::BAND2_PAN | k::BAND3_PAN | k::BAND4_PAN | k::BAND5_PAN | k::BAND6_PAN | k::INPUT_PAN
        | k::OUTPUT_PAN => {
            let pan = ember::pan_of(v);
            if pan.abs() < 0.005 {
                "centre".into()
            } else {
                let (a, b) = ember::pan_scales(pan);
                let db = |g: f32| if g <= 0.0 { "-inf".to_string() } else { format!("{:.1}", gain_to_db(g as f64)) };
                format!("{} / {} dB", db(a), db(b))
            }
        }
        _ => {
            // Round-128 per-band fields, as in the C++ default arm.
            let first = k::BAND1_ON..k::BAND1_ON + 4 * ember::EXTRA_FIELDS as usize;
            let rest = k::BAND5_ON..k::BAND5_ON + (ember::MAX_BANDS - ember::FIRST_BANDS) * ember::EXTRA_FIELDS as usize;
            if first.contains(&param) || rest.contains(&param) {
                let base = if rest.contains(&param) { k::BAND5_ON } else { k::BAND1_ON };
                match (param - base) % ember::EXTRA_FIELDS as usize {
                    0 => on_off(v),
                    1 => match ember::band_state(v) {
                        ember::BandState::Normal => "normal".into(),
                        ember::BandState::Solo => "solo".into(),
                        ember::BandState::Mute => "mute".into(),
                    },
                    2 | 3 | 4 | 5 => format!("{:+.1} dB", ember::tone_db(v)),
                    6 => format!("{:.0}%", ember::feedback_amount(v) * 100.0),
                    7 => hz_text(ember::feedback_hz(v)),
                    _ => format!("{:+.2}", ember::dynamics_amount(v)),
                }
            } else {
                format!("{v:.2}")
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use ridge_param as k;

    #[test]
    fn aether_texts() {
        use aether_param as a;
        assert_eq!(aether_param_text(a::AIR, 0.0), "+0.0 dB");
        assert_eq!(aether_param_text(a::AIR, 1.0), "+15.0 dB");
        assert_eq!(aether_param_text(a::AIR_FREQ, 0.0), "5.00 kHz");
        assert_eq!(aether_param_text(a::EXCITER_FREQ, 0.0), "1.00 kHz");
        assert_eq!(aether_param_text(a::CHARACTER, 0.0), "even");
        assert_eq!(aether_param_text(a::CHARACTER, 0.5), "50% odd");
        assert_eq!(aether_param_text(a::CHARACTER, 1.0), "odd");
        assert_eq!(aether_param_text(a::OUTPUT, 0.5), "+0.0 dB");
        assert_eq!(aether_param_text(a::OUTPUT, 0.0), "-12.0 dB");
        assert_eq!(aether_param_text(a::DYNAMIC, 1.0), "on");
        assert_eq!(aether_param_text(a::DYNAMIC, 0.0), "off");
        assert_eq!(aether_param_text(a::MIX, 0.5), "50%");
        assert_eq!(param_text(StripKind::Aether, a::AIR, 0.5), "+7.5 dB");
    }

    #[test]
    fn kiln_texts() {
        use kiln_param as k;
        // Tp172cTests.inc (kiln_channel_tp172c7): console step 2 and the group read-out
        assert_eq!(kiln_param_text(k::CONSOLE, kiln::console_value(2)), "American A");
        assert_eq!(kiln_param_text(k::GROUP, 0.0), "None");
        assert_eq!(kiln_param_text(k::GROUP, 0.5), "4");
        assert_eq!(kiln_param_text(k::INPUT, 0.5), "+0.0 dB");
        assert_eq!(kiln_param_text(k::OUTPUT, 1.0), "+18.0 dB");
        assert_eq!(kiln_param_text(k::MAIN_IN, 0.0), "-24.0 dB");
        assert_eq!(kiln_param_text(k::DRIVE, 0.0), "0.0 dB");
        assert_eq!(kiln_param_text(k::DRIVE, 1.0), "18.0 dB");
        assert_eq!(kiln_param_text(k::NOISE_REDUCTION, 1.0), "On");
        assert_eq!(kiln_param_text(k::NOISE_REDUCTION, 0.0), "Off");
        assert_eq!(param_text(StripKind::Kiln, k::CONSOLE, 0.0), "British E");
    }

    #[test]
    fn strike_texts() {
        use strike_param as s;
        assert_eq!(strike_param_text(s::ATTACK, 0.5), "+0.0 dB");
        assert_eq!(strike_param_text(s::ATTACK, 1.0), "+15.0 dB");
        assert_eq!(strike_param_text(s::ATTACK, 0.0), "-15.0 dB");
        assert_eq!(strike_param_text(s::SUSTAIN, 1.0), "+24.0 dB");
        assert_eq!(strike_param_text(s::SUSTAIN, 0.0), "-24.0 dB");
        assert_eq!(strike_param_text(s::OUTPUT, 0.5), "+0.0 dB");
        assert_eq!(strike_param_text(s::MIX, 0.5), "50%");
        assert_eq!(strike_param_text(s::DETECT_HP, 0.0), "off");
        assert_eq!(strike_param_text(s::DETECT_HP, 1.0), "1.00 kHz");
        assert_eq!(strike_param_text(s::GUARD, 1.0), "On");
        assert_eq!(strike_param_text(s::GUARD, 0.0), "Off");
        assert_eq!(strike_param_text(s::LINK, 0.25), "Off");
        assert_eq!(param_text(StripKind::Strike, s::ATTACK, 0.5), "+0.0 dB");
    }

    #[test]
    fn diptych_texts() {
        use diptych_param as k;
        assert_eq!(diptych_param_text(k::MODE, 0.0), "1");
        assert_eq!(diptych_param_text(k::MODE, diptych::mode_value(1)), "2");
        assert_eq!(diptych_param_text(k::MODE, 1.0), "3+4");
        assert_eq!(diptych_param_text(k::INPUT, 0.0), "-12.0 dB");
        assert_eq!(diptych_param_text(k::INPUT, 0.5), "+6.0 dB");
        assert_eq!(diptych_param_text(k::INPUT, 1.0), "+24.0 dB");
        assert_eq!(diptych_param_text(k::OUTPUT, 0.5), "+0.0 dB");
        assert_eq!(diptych_param_text(k::INPUT_MODE, 0.0), "Stereo");
        assert_eq!(diptych_param_text(k::INPUT_MODE, 1.0), "Mono");
        assert_eq!(diptych_param_text(k::MIX, 0.5), "50%");
        assert_eq!(param_text(StripKind::Diptych, k::OUTPUT, 0.0), "-12.0 dB");
    }

    #[test]
    fn corrode_texts() {
        use corrode_param as k;
        assert_eq!(corrode_param_text(k::AMOUNT, 0.3), "30%");
        assert_eq!(corrode_param_text(k::FREQUENCY, 0.0), "20 Hz");
        assert_eq!(corrode_param_text(k::FREQUENCY, 1.0), "18.00 kHz");
        assert_eq!(corrode_param_text(k::WIDTH, 0.5), "1.30 oct");
        assert_eq!(corrode_param_text(k::NOISE, 1.0), "100%");
        assert_eq!(corrode_param_text(99, 0.5), "");
    }

    #[test]
    fn soundboard_texts() {
        use soundboard_param as k;
        assert_eq!(soundboard_param_text(k::TYPE, 0.0), "Beam");
        assert_eq!(soundboard_param_text(k::TYPE, 0.5), "Membrane");
        assert_eq!(soundboard_param_text(k::TYPE, 1.0), "Tube");
        assert_eq!(soundboard_param_text(k::QUALITY, 0.0), "Eco");
        assert_eq!(soundboard_param_text(k::QUALITY, 1.0), "Full");
        assert_eq!(soundboard_param_text(k::DECAY, 0.5), "1.25 s");
        assert_eq!(soundboard_param_text(k::MATERIAL, 0.5), "+0%");
        assert_eq!(soundboard_param_text(k::SPREAD, 1.0), "+1.00 st");
        assert_eq!(soundboard_param_text(k::GAIN, 0.5), "+15.0 dB");
        assert_eq!(soundboard_param_text(k::FILTER_ON, 1.0), "On");
        assert_eq!(soundboard_param_text(k::FILTER_HZ, 0.0), "50 Hz");
        assert_eq!(soundboard_param_text(k::FILTER_WIDTH, 0.0), "0.5 oct");
        assert_eq!(soundboard_param_text(k::DRY_WET, 0.5), "50%");
    }

    #[test]
    fn platter_texts() {
        use platter_param as k;
        assert_eq!(platter_param_text(k::TRACING_ON, 1.0), "On");
        assert_eq!(platter_param_text(k::MONO, 0.0), "Off");
        assert_eq!(platter_param_text(k::HARD, 0.0), "Soft");
        assert_eq!(platter_param_text(k::HARD, 1.0), "Hard");
        assert_eq!(platter_param_text(k::TRACING_FREQ, 0.0), "50 Hz");
        assert_eq!(platter_param_text(k::PINCH_WIDTH, 0.0), "0.10");
        assert_eq!(platter_param_text(k::CRACKLE_DENSITY, 0.2), "10.0");
        assert_eq!(platter_param_text(k::DRIVE, 0.33), "33%");
    }

    #[test]
    fn timeprism_texts() {
        use timeprism_param as k;
        assert_eq!(timeprism_param_text(k::FREEZER_ON, 1.0), "On");
        assert_eq!(timeprism_param_text(k::FREEZE_MODE, 0.0), "Manual");
        assert_eq!(timeprism_param_text(k::FREEZE_MODE, 1.0), "Retrigger");
        assert_eq!(timeprism_param_text(k::RETRIGGER, 1.0), "Sync");
        assert_eq!(timeprism_param_text(k::FADE_TYPE, 0.0), "Crossfade");
        assert_eq!(timeprism_param_text(k::ORDER, 0.0), "Frz > Dly");
        assert_eq!(timeprism_param_text(k::INTERVAL, 0.0), "20 ms");
        assert_eq!(timeprism_param_text(k::TIME, 0.0), "10 ms");
        assert_eq!(timeprism_param_text(k::TIME_UNIT, 0.0), "Time");
        assert_eq!(timeprism_param_text(k::TIME_UNIT, 1.0), "16th D");
        assert_eq!(timeprism_param_text(k::SIXTEENTHS, 0.0), "1");
        assert_eq!(timeprism_param_text(k::TILT, 0.5), "+0.00");
        assert_eq!(timeprism_param_text(k::SHIFT, 0.5), "+0.0 Hz");
        assert_eq!(timeprism_param_text(k::MASK, 0.5), "+0%");
        assert_eq!(timeprism_param_text(k::RESOLUTION, 0.0), "Low");
        assert_eq!(timeprism_param_text(k::RESOLUTION, 1.0), "Ultra");
        assert_eq!(timeprism_param_text(k::FEEDBACK, 0.5), "50%");
    }

    #[test]
    fn harmonia_texts() {
        use harmonia_param as k;
        assert_eq!(harmonia_param_text(k::FREQUENCY, 0.0), "8 Hz");
        assert_eq!(harmonia_param_text(k::SHIFT, 0.5), "+0.0 st");
        assert_eq!(harmonia_param_text(k::STRETCH, 0.5), "+0%");
        assert_eq!(harmonia_param_text(k::DECAY, 0.0), "1 ms");
        assert_eq!(harmonia_param_text(k::DECAY, 1.0), "20.00 s");
        assert_eq!(harmonia_param_text(k::MOD_MODE, 0.0), "None");
        assert_eq!(harmonia_param_text(k::MOD_MODE, 1.0), "Granular");
        assert_eq!(harmonia_param_text(k::PITCH_MOD, 0.0), "0.00 st");
        assert_eq!(harmonia_param_text(k::HARMONICS, 0.0), "1");
        assert_eq!(harmonia_param_text(k::HARMONICS, 1.0), "256");
        assert_eq!(harmonia_param_text(k::UNISON, 0.0), "1");
        assert_eq!(harmonia_param_text(k::UNISON, 1.0), "9");
        assert_eq!(harmonia_param_text(k::INPUT, 0.5), "+0.0 dB");
        assert_eq!(harmonia_param_text(k::MIX, 0.5), "50%");
    }

    #[test]
    fn fret_texts() {
        use fret_param as k;
        assert_eq!(fret_param_text(k::INPUT, 0.5), "+0.0 dB");
        assert_eq!(fret_param_text(k::OUTPUT_MIX, 0.5), "50.0 %");
        assert_eq!(fret_param_text(k::ALIGN_MODE, 0.0), "Side chain");
        assert_eq!(fret_param_text(k::ALIGN_MODE, 1.0), "Right");
        assert_eq!(fret_param_text(k::DELAY, 0.5), "+0.00 ms");
        assert_eq!(fret_param_text(k::ALL_PASS_FREQ, 0.0), "20 Hz");
        assert_eq!(fret_param_text(k::ALL_PASS_ORDER, 1.0), "2nd");
        assert_eq!(fret_param_text(k::ALL_PASS_ORDER, 0.0), "1st");
        assert_eq!(fret_param_text(k::HPF, 0.0), "Off");
        assert_eq!(fret_param_text(k::HPF, 1.0), "300 Hz");
        assert_eq!(fret_param_text(k::LPF, 1.0), "Off");
        assert_eq!(fret_param_text(k::LOW_GAIN, 0.5), "+0.0 dB");
        assert_eq!(fret_param_text(k::MID_FREQ, 1.0), "7.00 kHz");
        assert_eq!(fret_param_text(k::COMP_THRESHOLD, 0.5), "-18.0 dB");
        assert_eq!(fret_param_text(k::COMP_MODE, 0.0), "Fastest");
        assert_eq!(fret_param_text(k::COMP_MODE, 1.0), "Slowest");
        assert_eq!(fret_param_text(k::DRIVE_MODEL, 1.0), "Bass amp");
        assert_eq!(fret_param_text(k::DRIVE_MODEL, 0.0), "Guitar amp");
        assert_eq!(fret_param_text(k::PRE_AMP, 0.0), "-6.0 dB");
        assert_eq!(fret_param_text(k::GUITAR_DRIVE, 1.0), "11.00");
        assert_eq!(fret_param_text(k::GUITAR_BOOST, 0.5), "+0 %");
        assert_eq!(fret_param_text(k::GUITAR_EDGE, 0.5), "5.00");
        assert_eq!(fret_param_text(k::EQ_PRE_POST, 1.0), "Post");
        assert_eq!(fret_param_text(k::EQ_IN, 1.0), "On");
    }

    #[test]
    fn shell_texts() {
        use shell_param as k;
        assert_eq!(shell_param_text(k::INPUT, 0.5), "+0.0 dB");
        assert_eq!(shell_param_text(k::GATE_ATTACK, 0.5), "0.050 s");
        assert_eq!(shell_param_text(k::GATE_HOLD, 0.5), "2000 ms");
        assert_eq!(shell_param_text(k::GATE_RELEASE, 0.0), "0.01 s");
        assert_eq!(shell_param_text(k::GATE_OPEN, 0.5), "-15.0 dB");
        assert_eq!(shell_param_text(k::GATE_RANGE, 0.5), "40.0 dB");
        assert_eq!(shell_param_text(k::TS_SPEED, 0.5), "0.50");
        assert_eq!(shell_param_text(k::TS_AMOUNT, 0.5), "50.0 %");
        assert_eq!(shell_param_text(k::HF_FREQ, 0.0), "2000 Hz");
        assert_eq!(shell_param_text(k::LF_FREQ, 1.0), "250 Hz");
        assert_eq!(shell_param_text(k::HF_DRIVE, 0.5), "5.00");
        assert_eq!(shell_param_text(k::LMC_MAKEUP, 1.0), "+20.0 dB");
        assert_eq!(shell_param_text(k::GATE_ON, 1.0), "On");
        assert_eq!(shell_param_text(k::PROCESS_ORDER, 0.0), shell::order_text(0));
    }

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

    #[test]
    fn ember_texts() {
        use ember_param as k;
        // MixSuite.cpp paramText (EffectKind::ember), MixSuiteTests96.inc's ember laws
        assert_eq!(ember_param_text(k::DRIVE, 0.0), "+0.0 dB (0.0)");
        assert_eq!(ember_param_text(k::DRIVE, 0.5), "+18.0 dB (5.0)");
        assert_eq!(ember_param_text(k::DRIVE, 1.0), "+36.0 dB (10.0)");
        assert_eq!(ember_param_text(k::STYLE, 0.0), "tube");
        assert_eq!(ember_param_text(k::STYLE, 0.5), "transistor");
        assert_eq!(ember_param_text(k::STYLE, 1.0), "fuzz");
        assert_eq!(ember_param_text(k::BAND4_STYLE, 0.5), "transistor");
        assert_eq!(ember_param_text(k::TONE, 0.0), "-100%");
        assert_eq!(ember_param_text(k::TONE, 0.5), "+0%");
        assert_eq!(ember_param_text(k::TONE, 1.0), "+100%");
        assert_eq!(ember_param_text(k::LOW_CUT, 0.0), "off");
        assert_eq!(ember_param_text(k::LOW_CUT, 1.0), "500 Hz");
        assert_eq!(ember_param_text(k::HIGH_CUT, 1.0), "off");
        assert_eq!(ember_param_text(k::HIGH_CUT, 0.0), "2.00 kHz");
        assert_eq!(ember_param_text(k::LOW_CUT_WIDE, 1.0), "1.00 kHz");
        assert_eq!(ember_param_text(k::HIGH_CUT_WIDE, 0.0), "1.00 kHz");
        assert_eq!(ember_param_text(k::MIX, 0.5), "50%");
        assert_eq!(ember_param_text(k::OUTPUT, 0.5), "+0.0 dB");
        assert_eq!(ember_param_text(k::OUTPUT, 0.0), "-18.0 dB");
        assert_eq!(ember_param_text(k::AUTO_GAIN, 1.0), "on");
        assert_eq!(ember_param_text(k::QUALITY, 0.0), "2x");
        assert_eq!(ember_param_text(k::QUALITY, 0.5), "4x");
        assert_eq!(ember_param_text(k::QUALITY, 1.0), "8x");
        assert_eq!(ember_param_text(k::BANDS, 0.0), "1 band");
        assert_eq!(ember_param_text(k::BANDS, 1.0), "4 bands");
        assert_eq!(ember_param_text(k::BANDS_MORE, 0.0), "off");
        assert_eq!(ember_param_text(k::BANDS_MORE, 0.5), "5 bands");
        assert_eq!(ember_param_text(k::BANDS_MORE, 1.0), "6 bands");
        assert_eq!(ember_param_text(k::XOVER1, 0.0), "30 Hz");
        assert_eq!(ember_param_text(k::XOVER5, 1.0), "18.00 kHz");
        assert_eq!(ember_param_text(k::XOVER_SLOPE, 0.0), "12 dB/oct");
        assert_eq!(ember_param_text(k::XOVER_SLOPE, 1.0), "48 dB/oct");
        assert_eq!(ember_param_text(k::CROSS_SLOPE3, 0.0), "global");
        assert_eq!(ember_param_text(k::CROSS_SLOPE3, 1.0), "48 dB/oct");
        assert_eq!(ember_param_text(k::PROCESSING, 0.0), "Minimum phase");
        assert_eq!(ember_param_text(k::PROCESSING, 1.0), "Linear phase");
        assert_eq!(ember_param_text(k::PUNISH, 1.0), "on");
        assert_eq!(ember_param_text(k::THUMP, 0.0), "off");
        assert_eq!(ember_param_text(k::WIDE_CUTS, 1.0), "on");
        assert_eq!(ember_param_text(k::STEEP, 1.0), "30 dB/oct");
        assert_eq!(ember_param_text(k::STEEP, 0.0), "gentle");
        assert_eq!(ember_param_text(k::VOICE, 0.0), "Off");
        assert_eq!(ember_param_text(k::VOICE, 1.0), "Pentode");
        assert_eq!(ember_param_text(k::INPUT_GAIN, 0.5), "+0.0 dB");
        assert_eq!(ember_param_text(k::INPUT_GAIN, 0.0), "-24.0 dB");
        assert_eq!(ember_param_text(k::BAND1_CHARACTER, 0.0), "Off");
        assert_eq!(ember_param_text(k::BAND6_CHARACTER, 1.0), "Wreck");
        assert_eq!(ember_param_text(k::BAND2_DRIVE, 0.5), "+18.0 dB");
        assert_eq!(ember_param_text(k::BAND3_MIX, 0.25), "25%");
        assert_eq!(ember_param_text(k::BAND4_LEVEL, 1.0), "+18.0 dB");
        assert_eq!(ember_param_text(k::LFO1_RATE, 0.0), "0.02 Hz");
        assert_eq!(ember_param_text(k::LFO2_RATE, 1.0), "500.0 Hz");
        assert_eq!(ember_param_text(k::LFO1_SHAPE, 0.0), "Sine");
        assert_eq!(ember_param_text(k::LFO2_SHAPE, 1.0), "Ease out");
        assert_eq!(ember_param_text(k::ENV_ATTACK, 0.0), "1.0 ms");
        assert_eq!(ember_param_text(k::ENV_RELEASE, 0.0), "50 ms");
        assert_eq!(ember_param_text(k::ENV_RELEASE, 1.0), "5.00 s");
        assert_eq!(ember_param_text(k::MOD1_SOURCE, 0.0), "Off");
        assert_eq!(ember_param_text(k::MOD4_SOURCE, 1.0), "Envelope");
        assert_eq!(ember_param_text(k::MOD2_TARGET, 0.0), "None");
        assert_eq!(ember_param_text(k::MOD2_TARGET, 1.0), "Crossover 5");
        assert_eq!(ember_param_text(k::MOD3_AMOUNT, 0.0), "-1.000");
        assert_eq!(ember_param_text(k::MOD3_AMOUNT, 0.5), "+0.000");
        assert_eq!(ember_param_text(k::MOD3_AMOUNT, 1.0), "+1.000");
        assert_eq!(ember_param_text(k::EFFECT_LAW, 1.0), "measured");
        assert_eq!(ember_param_text(k::EFFECT_LAW, 0.0), "static");
        assert_eq!(ember_param_text(k::LAW, 1.0), "Measured");
        assert_eq!(ember_param_text(k::LAW, 0.0), "Classic");
        assert_eq!(ember_param_text(k::TAPE_SPEED, 0.0), "30 ips");
        assert_eq!(ember_param_text(k::TAPE_SPEED, 1.0), "1.875 ips");
        // Classic voicing (round 136/165/190ar)
        assert_eq!(ember_param_text(k::VOICING, 0.0), "Ember");
        assert_eq!(ember_param_text(k::VOICING, 1.0), "Classic");
        assert_eq!(ember_param_text(k::CLASSIC_STYLE, 0.0), "A");
        assert_eq!(ember_param_text(k::CLASSIC_STYLE, 1.0), "P");
        assert_eq!(ember_param_text(k::CLASSIC_DRIVE, 0.5), "5.0");
        assert_eq!(ember_param_text(k::CLASSIC_PUNISH, 1.0), "on");
        assert_eq!(ember_param_text(k::CLASSIC_THUMP, 0.0), "off");
        assert_eq!(ember_param_text(k::CLASSIC_STEEP, 1.0), "steep");
        assert_eq!(ember_param_text(k::CLASSIC_STEEP, 0.0), "gentle");
        assert_eq!(ember_param_text(k::CLASSIC_LOW_CUT, 0.0), "20 Hz");
        assert_eq!(ember_param_text(k::CLASSIC_TONE, 0.5), "+0.0 dB");
        assert_eq!(ember_param_text(k::CLASSIC_HIGH_CUT, 0.0), "1.00 kHz");
        assert_eq!(ember_param_text(k::CLASSIC_MIX, 0.5), "50%");
        assert_eq!(ember_param_text(k::CLASSIC_OUTPUT, 0.5), "-12.0 dB");
        assert_eq!(ember_param_text(k::CLASSIC_OUTPUT, 1.0), "+0.0 dB");
        assert_eq!(ember_param_text(k::CLASSIC_AUTO, 1.0), "on");
        assert_eq!(ember_param_text(k::CLASSIC_LAW, 0.0), "round 136");
        assert_eq!(ember_param_text(k::CLASSIC_LAW, 1.0), "measured");
        assert_eq!(ember_param_text(k::CLASSIC_HOT, 0.0), "round 187");
        assert_eq!(ember_param_text(k::CHANNEL_MODE, 0.0), "Left/Right");
        assert_eq!(ember_param_text(k::CHANNEL_MODE, 1.0), "Mid/Side");
        assert_eq!(ember_param_text(k::BAND1_DRIVE_PAN, 0.5), "centre");
        assert_eq!(ember_param_text(k::BAND5_DRIVE_PAN, 0.0), "100% L/M");
        assert_eq!(ember_param_text(k::BAND6_DRIVE_PAN, 1.0), "100% R/S");
        assert_eq!(ember_param_text(k::BAND1_PAN, 0.5), "centre");
        assert_eq!(ember_param_text(k::INPUT_PAN, 1.0), "-inf / 0.0 dB");
        assert_eq!(ember_param_text(k::OUTPUT_PAN, 0.0), "0.0 / -inf dB");
        assert_eq!(ember_param_text(k::BAND2_PAN, 0.75), "-6.0 / 0.0 dB");
        // round-128 band fields through the default arm
        assert_eq!(ember_param_text(k::BAND1_ON, 1.0), "on");
        assert_eq!(ember_param_text(k::BAND1_STATE, 0.0), "normal");
        assert_eq!(ember_param_text(k::BAND2_STATE, 0.5), "solo");
        assert_eq!(ember_param_text(k::BAND3_STATE, 1.0), "mute");
        assert_eq!(ember_param_text(k::BAND1_BASS, 0.5), "+0.0 dB");
        assert_eq!(ember_param_text(k::BAND4_PRESENCE, 1.0), "+18.0 dB");
        assert_eq!(ember_param_text(k::BAND1_FEEDBACK, 0.5), "50%");
        assert_eq!(ember_param_text(k::BAND2_FEEDBACK_FREQ, 0.0), "10 Hz");
        assert_eq!(ember_param_text(k::BAND1_DYNAMICS, 0.5), "+0.00");
        assert_eq!(ember_param_text(k::BAND5_ON, 0.0), "off");
        assert_eq!(ember_param_text(k::BAND6_ON + 8, 1.0), "+1.00");
        // hidden revision/lawRate and unknown indices take the %.2f default
        assert_eq!(ember_param_text(163, 0.5), "0.50");
        assert_eq!(ember_param_text(999, 0.25), "0.25");
        assert_eq!(param_text(StripKind::Ember, k::DRIVE, 0.5), "+18.0 dB (5.0)");
    }
}
