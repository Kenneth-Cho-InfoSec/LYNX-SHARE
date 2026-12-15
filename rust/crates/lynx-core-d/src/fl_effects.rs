//! Saved state of FL's native effects -> parameters of LYNX's built-in effects. Port of the
//! self-contained model part of `src/core/FlEffects.cpp` (the exact DSP engines and their
//! state parsers live in the DSP crates).

use std::collections::BTreeMap;

use lynx_core::cowvector::CowVector;
use lynx_core::song::mixer::{EffectBranch, EffectKind, EffectSlot};

use crate::{distructor, fl_exact, hlfx};

fn i32_at(d: &[u8], offset: usize) -> i32 {
    if offset + 4 <= d.len() {
        i32::from_le_bytes(d[offset..offset + 4].try_into().unwrap())
    } else {
        0
    }
}

fn f32_at(d: &[u8], offset: usize) -> f32 {
    f32::from_bits(i32_at(d, offset) as u32)
}

fn f64_at(d: &[u8], offset: usize) -> f64 {
    if offset + 8 <= d.len() {
        f64::from_le_bytes(d[offset..offset + 8].try_into().unwrap())
    } else {
        0.0
    }
}

// Lk(x) = (k^x − 1)/(k − 1): the gain curves of the Fruity plugins
fn curve(k: f64, x: f64) -> f64 {
    (k.powf(x.max(0.0)) - 1.0) / (k - 1.0)
}

fn to_db(gain: f64) -> f64 {
    20.0 * gain.max(1.0e-6).log10()
}

// inverse of logRange (lo·(hi/lo)^v)
fn from_log(value: f64, lo: f64, hi: f64) -> f32 {
    ((value.max(lo) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0) as f32
}

fn clamp01(v: f64) -> f32 {
    v.clamp(0.0, 1.0) as f32
}

// Q of a peak/band-pass from the width in octaves (cookbook)
fn q_from_octaves(octaves: f64) -> f64 {
    1.0 / (2.0 * (2.0f64.ln() / 2.0 * octaves.max(0.01)).sinh())
}

/// C++ `makeEffectSlot`: the kind's default parameters (and its hidden-parameter
/// switches), a Patcher their one pass-through wire, a Visualizer its default scene.
pub fn make_effect_slot(kind: EffectKind) -> EffectSlot {
    let mut slot = EffectSlot::default();
    slot.kind = kind;
    slot.enabled = true;
    for (i, p) in crate::effectinfo::effect_info(kind).params.iter().enumerate().take(slot.params.len()) {
        slot.params[i] = p.default_value;
    }
    for &(k, i, v) in crate::effectinfo::SLOT_OVERRIDES {
        if k == kind && i < slot.params.len() {
            slot.params[i] = v;
        }
    }
    if kind == EffectKind::Patcher {
        slot.patcher.wires.push(Default::default());
    }
    if kind == EffectKind::Visualizer {
        slot.state = CowVector::from_vec(crate::visualfx::scene::to_state(&crate::visualfx::scene::default_scene()));
    }
    slot
}

pub mod peq {
    pub const BANDS: usize = 7;
    pub const OUTPUT_PARAM: usize = 28;
    pub const SLOPE_PARAM: usize = 29;
    pub const BAND_TYPES: i32 = 8;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
    pub enum BandType {
        #[default]
        Off,
        Peak,
        LowShelf,
        HighShelf,
        LowCut,
        HighCut,
        BandPass,
        Notch,
    }

    pub fn param(band: usize, field: usize) -> usize {
        band * 4 + field
    }
    pub fn type_value(t: BandType) -> f32 {
        t as i32 as f32 / (BAND_TYPES - 1) as f32
    }
    pub fn hz(v: f32) -> f64 {
        20.0 * 1000.0f64.powf(v.clamp(0.0, 1.0) as f64)
    }
    pub fn hz_value(f: f64) -> f32 {
        ((f.max(1.0) / 20.0).ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
    }
    pub fn gain_db(v: f32) -> f64 {
        (v.clamp(0.0, 1.0) as f64 - 0.5) * 36.0
    }
    pub fn gain_value(db: f64) -> f32 {
        (db / 36.0 + 0.5).clamp(0.0, 1.0) as f32
    }
    pub fn q(v: f32) -> f64 {
        0.1 * 180.0f64.powf(v.clamp(0.0, 1.0) as f64)
    }
    pub fn q_value(value: f64) -> f32 {
        ((value.max(0.01) / 0.1).ln() / 180.0f64.ln()).clamp(0.0, 1.0) as f32
    }
    pub fn slope_value(stages: i32) -> f32 {
        (stages.clamp(1, 4) - 1) as f32 / 3.0
    }
    pub fn type_name(t: BandType) -> &'static str {
        ["Off", "Peak", "Low shelf", "High shelf", "Low cut", "High cut", "Band-pass", "Notch"][t as usize]
    }
}

// --- converters ---------------------------------------------------------------

fn parametric_eq2(d: &[u8], slot: &mut EffectSlot) -> bool {
    // FL's own engine (REA_rodada50): the slot keeps FL's values
    if let Some(exact) = fl_exact::peqfl::parse_peq2(d) {
        fl_exact::peqfl::to_params(&exact, &mut slot.params);
        return true;
    }
    // older approximation (REA_rodada7), for states too short to be FL's
    if d.len() < 4 + 36 * 4 {
        return false;
    }
    let version = i32_at(d, 0);
    let mask = if version >= 4 && d.len() >= 0x142 { i32_at(d, 0x13E) as u32 } else { 0x7F };
    let param = |i: usize| i32_at(d, 4 + 4 * i);

    for b in 0..peq::BANDS {
        let gain_db = (param(b) as f64 / 100.0).clamp(-18.0, 18.0);
        let hz = 20.0 * 1000.0f64.powf(param(7 + b).clamp(0, 65536) as f64 / 65536.0);
        let w = param(14 + b).clamp(0, 65536) as f64 / 65536.0;
        let kind = param(21 + b);
        let order = param(28 + b).clamp(-3, 3);
        let on = (mask & (1u32 << b)) != 0;
        let mut t = peq::BandType::Off;
        let mut q = 1.0;
        match if on { kind } else { 0 } {
            1 => {
                t = peq::BandType::HighCut;
                q = 0.1 + 9.9 * (1.0 - w).powi(3);
            }
            2 => {
                t = peq::BandType::BandPass;
                q = q_from_octaves((0.1 + 4.9 * w) * 0.708 * ((order.abs() + 1) as f64).sqrt());
            }
            3 => {
                t = peq::BandType::LowCut;
                q = 0.1 + 9.9 * (1.0 - w).powi(3);
            }
            4 => {
                t = peq::BandType::Notch;
                q = q_from_octaves((0.1 + 4.9 * w) / (0.708 * ((order.abs() + 1) as f64).sqrt()));
            }
            5 => {
                t = peq::BandType::LowShelf;
                q = 1.0 / 3.0 + 1.7193 * (1.0 - w);
            }
            6 => {
                t = peq::BandType::Peak;
                q = q_from_octaves(0.1 + 4.9 * w);
            }
            7 => {
                t = peq::BandType::HighShelf;
                q = 1.0 / 3.0 + 1.7193 * (1.0 - w);
            }
            _ => {}
        }
        slot.params[peq::param(b, 0)] = peq::type_value(t);
        slot.params[peq::param(b, 1)] = peq::hz_value(hz);
        slot.params[peq::param(b, 2)] = peq::gain_value(gain_db);
        slot.params[peq::param(b, 3)] = peq::q_value(q);
        slot.params[peq::SLOPE_PARAM + b] = peq::slope_value(order.abs() + 1);
    }
    slot.params[peq::OUTPUT_PARAM] = peq::gain_value((param(35) as f64 / 100.0).clamp(-18.0, 18.0));
    true
}

fn limiter(d: &[u8], slot: &mut EffectSlot, force_compressor: bool) -> bool {
    if d.len() < 4 + 18 * 4 {
        return false;
    }
    let param = |i: usize| i32_at(d, 4 + 4 * i);
    let time_ms = |v: i32| 2.0 * (501.0f64.powf(v.clamp(0, 10000) as f64 / 10000.0) - 1.0);
    let gain_db = to_db(curve(7.0, param(0) as f64 / 1000.0));
    let ceiling_db = to_db(curve(3.0, param(2) as f64 / 1000.0));
    let comp_threshold_db = to_db(curve(7.0, param(8) as f64 / 1000.0));
    let ratio_raw = param(9);
    let ratio = if ratio_raw > 0 { 1.0 + 0.38 * (51.0f64.powf(ratio_raw as f64 / 1000.0) - 1.0) } else { 1.0 };

    if force_compressor || (ceiling_db > -0.1 && ratio > 1.05 && comp_threshold_db < -0.5) {
        *slot = make_effect_slot(EffectKind::Compressor);
        slot.params[0] = clamp01((comp_threshold_db + 60.0) / 60.0);
        slot.params[1] = clamp01((ratio.min(20.0) - 1.0) / 19.0);
        slot.params[2] = from_log(time_ms(param(11)).max(0.1), 0.1, 100.0);
        slot.params[3] = from_log(2.0 * time_ms(param(12)), 10.0, 1000.0);
        slot.params[4] = clamp01(gain_db.max(0.0) / 24.0);
        return true;
    }
    *slot = make_effect_slot(EffectKind::Limiter);
    slot.params[0] = clamp01((ceiling_db.min(0.0) + 12.0) / 12.0);
    slot.params[1] = clamp01(gain_db.max(0.0) / 24.0);
    slot.params[2] = from_log(2.0 * time_ms(param(5)), 10.0, 1000.0);
    true
}

fn reeverb2_approx(d: &[u8], slot: &mut EffectSlot, bpm: f64) -> bool {
    let version = i32_at(d, 0);
    let count = if version == 10001 { 15 } else if version == 10000 { 13 } else { 0 };
    if count == 0 || d.len() < 4 + count * 4 {
        return false;
    }
    let param = |i: usize| i32_at(d, 4 + 4 * i);
    let decay = (param(5) as f64 / 10.0).clamp(0.1, 20.0);
    let damping_khz = if param(6) >= 221 { 22.0 } else { (param(6) as f64 / 10.0).clamp(0.5, 22.0) };
    let separation = (param(9) as f64 / 64.0).clamp(-1.0, 1.0);
    let dry = curve(11.0, param(10) as f64 / 128.0);
    let wet = curve(11.0, param(12) as f64 / 256.0);

    let feedback = 10.0f64.powf(-3.0 * 0.03 / decay);
    slot.params[0] = clamp01((feedback - 0.7) / 0.28);
    slot.params[1] = clamp01(1.0 - (damping_khz / 0.5).ln() / (22.0f64 / 0.5).ln());
    slot.params[2] = clamp01(1.0 + separation.min(0.0));
    slot.params[3] = clamp01(wet / 0.25);
    slot.params[4] = clamp01(dry);

    let low_cut_hz = param(0);
    slot.params[5] = if low_cut_hz < 20 { 0.0 } else { from_log(low_cut_hz as f64, 20.0, 3000.0).max(0.002) };
    slot.params[6] = if param(1) >= 221 { 1.0 } else { from_log(param(1) as f64 * 100.0, 500.0, 22000.0).min(0.998) };
    let tempo_predelay = d.len() > 4 + count * 4 && d[4 + count * 4] != 0;
    let predelay_ms = if tempo_predelay {
        param(2) as f64 / 48.0 * 60000.0 / bpm.max(1.0)
    } else {
        param(2) as f64 * 1000.0 / 384.0
    };
    slot.params[7] = clamp01(predelay_ms / 1000.0);
    true
}

pub fn delay_time_value(beats: f64) -> f32 {
    const DIVISIONS: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0];
    let mut best = 0;
    for i in 1..8 {
        if (DIVISIONS[i] / beats).ln().abs() < (DIVISIONS[best] / beats).ln().abs() {
            best = i;
        }
    }
    (best as f32 + 0.5) / 8.0
}

fn delay2(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 32 {
        return false;
    }
    slot.params[0] = delay_time_value(i32_at(d, 0x10).clamp(1, 768) as f64 / 48.0);
    slot.params[1] = clamp01(i32_at(d, 0x0C) as f64 / 127.0 * 0.9);
    slot.params[2] = clamp01(curve(11.0, i32_at(d, 0x04) as f64 / 128.0) * 0.5);
    slot.params[3] = if i32_at(d, 0x18) == 2 { 1.0 } else { 0.0 };
    slot.params[4] = clamp01(1.0 - i32_at(d, 0x1C) as f64 / 128.0);
    true
}

fn delay3(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 4 + 26 * 4 {
        return false;
    }
    let param = |i: usize| i32_at(d, 4 + 4 * i);
    let synced = param(2) != 0;
    slot.params[0] = delay_time_value(if synced { param(4).clamp(1, 768) as f64 / 96.0 } else { 1.0 });
    slot.params[1] = clamp01(param(14) as f64 / 6000.0 * 0.9);
    slot.params[2] = clamp01(param(23) as f64 / 6000.0 * 0.5);
    slot.params[3] = if param(1) == 2 { 1.0 } else { 0.0 };
    slot.params[4] = clamp01(1.0 - param(16) as f64 / 6000.0);
    true
}

fn compressor(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 4 + 6 * 4 {
        return false;
    }
    let param = |i: usize| i32_at(d, 4 + 4 * i);
    slot.params[0] = clamp01(((param(0) as f64 / 10.0).clamp(-60.0, 0.0) + 60.0) / 60.0);
    slot.params[1] = clamp01(((param(1) as f64 / 10.0).clamp(1.0, 20.0) - 1.0) / 19.0);
    slot.params[4] = clamp01((param(2) as f64 / 10.0).clamp(0.0, 24.0) / 24.0);
    slot.params[2] = from_log((param(3) as f64 / 10.0).max(0.1), 0.1, 100.0);
    slot.params[3] = from_log((param(4) as f64).max(10.0), 10.0, 1000.0);
    true
}

fn time_ms(v: i32) -> f64 {
    2.0 * (501.0f64.powf(v.clamp(0, 10000) as f64 / 10000.0) - 1.0)
}
fn compressor_attack_value(ms: f64) -> f32 {
    from_log(ms.max(0.1), 0.1, 100.0)
}
fn compressor_release_value(ms: f64) -> f32 {
    from_log(ms.max(10.0), 10.0, 1000.0)
}
fn limiter_release_value(ms: f64) -> f32 {
    from_log(ms.max(10.0), 10.0, 1000.0)
}
pub fn utility_gain_value(gain: f64) -> f32 {
    clamp01(to_db(gain) / 48.0 + 0.5)
}
pub fn utility_matrix_value(m: f64) -> f32 {
    clamp01((m + 2.0) / 4.0)
}

fn maximus(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 4 + 59 * 4 {
        return false;
    }
    let header = i32_at(d, 0) as u32;
    let version = if header > 0xFFFF { (header >> 16) as i32 } else { header as i32 };
    let param = |i: usize| i32_at(d, 4 + 4 * i);
    const MASTER: usize = 7 + 13 * 3;
    let mode = param(MASTER);
    let pre_db = to_db(curve(7.0, param(MASTER + 1) as f64 / 1000.0));
    let post_db = to_db(curve(7.0, param(MASTER + 2) as f64 / 1000.0));

    if mode == 3 {
        *slot = make_effect_slot(EffectKind::Utility);
        return true;
    }
    if mode != 0 {
        *slot = make_effect_slot(EffectKind::Utility);
        slot.params[0] = utility_gain_value(10.0f64.powf((pre_db + post_db) / 20.0));
        return true;
    }

    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut pos = if version >= 15 { 0x21F } else if version >= 14 { 0x21B } else { 0x1FE };
    for env in 0..8 {
        if pos + 12 > d.len() {
            break;
        }
        let count = i32_at(d, pos + 8).max(0) as usize;
        if count > 512 || pos + 12 + 24 * count + 20 > d.len() {
            break;
        }
        if env == 6 {
            let mut x = 0.0;
            for k in 0..count {
                let dx = f64_at(d, pos + 12 + 24 * k);
                let y = f64_at(d, pos + 12 + 24 * k + 8);
                x += dx;
                if x.is_finite() && y.is_finite() {
                    points.push((x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)));
                }
            }
        }
        pos += 12 + 24 * count + 20;
    }
    if points.len() < 2 {
        points = vec![(0.0, 0.0), (0.5, 0.5), (1.0, 0.5)];
    }
    let curve_at = |c: f64| -> f64 {
        if c <= points[0].0 {
            return points[0].1;
        }
        for k in 1..points.len() {
            if c <= points[k].0 {
                let span = points[k].0 - points[k - 1].0;
                let t = if span > 0.0 { (c - points[k - 1].0) / span } else { 1.0 };
                return points[k - 1].1 + t * (points[k].1 - points[k - 1].1);
            }
        }
        points.last().unwrap().1
    };
    let level_db = |c: f64, scale: f64| to_db((3.0f64.powf(2.0 * c) - 1.0) / 2.0 * scale);

    let mut ceiling_db: f64 = -120.0;
    let mut knee_db = 0.0;
    let mut knee_out = 0.0;
    let mut knee = false;
    for k in 1..=400 {
        let c = k as f64 / 400.0;
        let input = level_db(c, 1.0);
        let output = level_db(curve_at(c), 0.975);
        ceiling_db = ceiling_db.max(output);
        if !knee && output < input - 0.5 {
            knee = true;
            knee_db = input;
            knee_out = output;
        }
    }
    let top_in = level_db(1.0, 1.0);
    let top_out = level_db(curve_at(1.0), 0.975);
    let ratio = if knee && top_out - knee_out > 0.05 { (top_in - knee_db) / (top_out - knee_out) } else { 100.0 };

    if knee && knee_db < -0.5 && ratio < 8.0 {
        *slot = make_effect_slot(EffectKind::Compressor);
        slot.params[0] = clamp01((knee_db + 60.0) / 60.0);
        slot.params[1] = clamp01((ratio.clamp(1.0, 20.0) - 1.0) / 19.0);
        slot.params[2] = compressor_attack_value(time_ms(param(MASTER + 6)));
        slot.params[3] = compressor_release_value(2.0 * time_ms(param(MASTER + 9)));
        slot.params[4] = clamp01((pre_db + post_db).max(0.0) / 24.0);
        return true;
    }
    *slot = make_effect_slot(EffectKind::Limiter);
    slot.params[0] = clamp01(((ceiling_db + post_db).min(0.0) + 12.0) / 12.0);
    slot.params[1] = clamp01(pre_db.max(0.0) / 24.0);
    slot.params[2] = limiter_release_value(2.0 * time_ms(param(MASTER + 9)));
    true
}

// Soundgoodizer's state: u32 version (> 0), preset (0…3) and amount, read raw.
pub fn parse_soundgoodizer(state: &[u8]) -> Option<(i32, i32)> {
    if state.len() < 12 {
        return None;
    }
    let v = [i32_at(state, 0), i32_at(state, 4), i32_at(state, 8)];
    if v[0] < 1 || !(0..=3).contains(&v[1]) {
        return None;
    }
    Some((v[1], v[2]))
}

pub fn soundgoodizer_preset_file(preset: i32) -> &'static str {
    ["a.dat", "b.dat", "c.dat", "d.dat"][if (0..=3).contains(&preset) { preset } else { 0 } as usize]
}

fn soundgoodizer(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 12 {
        return false;
    }
    struct Preset {
        threshold: f64,
        ratio: f64,
        makeup: f64,
    }
    const PRESETS: [Preset; 4] = [
        Preset { threshold: -6.0, ratio: 2.5, makeup: 5.3 },
        Preset { threshold: -10.5, ratio: 2.2, makeup: 6.6 },
        Preset { threshold: -10.8, ratio: 2.5, makeup: 7.9 },
        Preset { threshold: -14.0, ratio: 1.9, makeup: 8.5 },
    ];
    let p = &PRESETS[i32_at(d, 4).clamp(0, 3) as usize];
    let amount = i32_at(d, 8).clamp(0, 1000) as f64 / 1000.0;
    let scale = amount / 0.6;
    *slot = make_effect_slot(EffectKind::Compressor);
    slot.params[0] = clamp01((p.threshold + 60.0) / 60.0);
    slot.params[1] = clamp01((1.0 + (p.ratio - 1.0) * scale - 1.0) / 19.0);
    slot.params[2] = compressor_attack_value(2.0);
    slot.params[3] = compressor_release_value(85.0);
    slot.params[4] = clamp01(p.makeup * scale / 24.0);
    true
}

fn fast_dist(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 20 {
        return false;
    }
    let pre = curve(11.0, i32_at(d, 0).clamp(64, 192) as f64 / 128.0);
    let t = i32_at(d, 4).clamp(1, 10) as usize;
    let type_b = i32_at(d, 8) != 0;
    let mix = curve(11.0, i32_at(d, 12).clamp(0, 128) as f64 / 128.0);
    let post = curve(11.0, i32_at(d, 16).clamp(0, 128) as f64 / 128.0);
    const DRIVE_A: [f64; 11] = [0.0, 0.0, 0.0, 0.0, 2.2, 4.5, 6.8, 9.2, 12.8, 17.8, 22.8];
    let curve_db = if type_b { (0.8 + (t as f64 - 6.0) * 0.85).max(0.0) * if t >= 6 { 1.0 } else { 0.0 } } else { DRIVE_A[t] };
    let wet = mix * post;
    let dry = (post - wet) * pre * post;
    let level = if type_b { 1.0 } else { 10.0f64.powf(-0.9 * (t as f64 - 1.0) / 20.0) };
    let total = wet * level + dry;
    slot.params[0] = clamp01((to_db(pre) + curve_db) / 36.0);
    slot.params[1] = 1.0;
    slot.params[2] = if total > 1.0e-6 { clamp01(wet * level / total) } else { 1.0 };
    slot.params[3] = clamp01(0.5 + to_db(total.max(1.0e-6)) / 24.0);
    true
}

fn fruity_filter(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 4 + 6 * 4 {
        return false;
    }
    let param = |i: usize| i32_at(d, 4 + 4 * i);
    let lp = curve(11.0, param(2).clamp(0, 1024) as f64 / 1024.0);
    let bp = curve(11.0, param(3).clamp(0, 1024) as f64 / 1024.0);
    let hp = curve(11.0, param(4).clamp(0, 1024) as f64 / 1024.0);
    let mut kind = 0.0f32;
    if hp > lp && hp >= bp && !(lp >= 0.5 && hp >= 0.5) {
        kind = 0.4;
    } else if bp > lp && bp > hp {
        kind = 0.7;
    }
    let f = (1.0f64).min((26.0f64.powf(param(0).clamp(0, 1024) as f64 / 1024.0) - 1.0) * 0.04);
    let hz = (44100.0 / std::f64::consts::PI * (f / 2.0).asin()).max(20.0);
    let mut q = 1.0 / (1.0 - 0.8 * param(1).clamp(0, 1024) as f64 / 1024.0);
    if param(5) != 0 {
        q *= 1.3;
    }
    slot.params[0] = kind;
    slot.params[1] = from_log(hz, 20.0, 20000.0);
    slot.params[2] = from_log(q, 0.5, 12.0);
    slot.params[3] = 1.0;
    true
}

fn flangus(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 32 {
        return false;
    }
    let param = |i: usize| i32_at(d, 4 * i);
    let depth_ms = 24.8 * curve(11.0, param(1).clamp(0, 1024) as f64 / 1024.0);
    let voice_depth = depth_ms * 44.1 + 10.0;
    let period = 75000.0 * (101.0f64.powf(1.0 - param(2).clamp(0, 1024) as f64 / 1024.0) - 1.0) + 50000.0;
    let hz = 250.0 * 44100.0 / (period * voice_depth);
    let dry_gain = curve(11.0, param(6).clamp(-128, 128).abs() as f64 / 128.0);
    let wet_gain = curve(11.0, param(7).clamp(-128, 128).abs() as f64 / 128.0);
    let r = if dry_gain > 1.0e-6 { wet_gain / dry_gain } else { 1000.0 };
    slot.params[0] = from_log(hz.max(0.05), 0.05, 5.0);
    slot.params[1] = clamp01(2.0 * depth_ms / 8.0);
    slot.params[2] = clamp01(2.0 * r / (1.0 + r));
    slot.params[3] = 0.0;
    true
}

fn soft_clipper(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 8 {
        return false;
    }
    let t = i32_at(d, 0).clamp(1, 127);
    let post_db = to_db(curve(11.0, i32_at(d, 4).clamp(0, 160) as f64 / 128.0));
    let drop = if t >= 100 {
        1.5
    } else if t >= 64 {
        2.0 - (t - 64) as f64 / 36.0 * 0.5
    } else {
        3.8 - (t - 1) as f64 / 63.0 * 1.8
    };
    slot.params[0] = 0.0;
    slot.params[1] = 1.0;
    slot.params[2] = 1.0;
    slot.params[3] = clamp01(0.5 + (post_db - drop) / 24.0);
    true
}

fn balance(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 8 {
        return false;
    }
    slot.params[1] = clamp01(i32_at(d, 0).clamp(-128, 128) as f64 / 256.0 + 0.5);
    slot.params[0] = utility_gain_value(curve(11.0, i32_at(d, 4) as f64 / 256.0));
    true
}

fn pan_o_matic(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 8 {
        return false;
    }
    slot.params[1] = clamp01(i32_at(d, 0).clamp(0, 256) as f64 / 256.0);
    slot.params[0] = utility_gain_value(curve(11.0, i32_at(d, 4) as f64 / 256.0));
    true
}

fn stereo_shaper(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 4 + 4 * 4 {
        return false;
    }
    let param = |i: usize| i32_at(d, 4 + 4 * i) as f64 / 12800.0;
    slot.params[3] = utility_matrix_value(param(0));
    slot.params[2] = utility_matrix_value(param(1));
    slot.params[5] = utility_matrix_value(param(2));
    slot.params[4] = utility_matrix_value(param(3));
    true
}

fn gross_beat(d: &[u8], slot: &mut EffectSlot) -> bool {
    for i in 0..32 {
        slot.params[i] = 1.0;
    }
    if d.len() < 64 {
        return false;
    }
    let mut version = i32_at(d, 0) as u32;
    if version > 0xffff {
        version >>= 16;
    }
    if !(3..=9).contains(&version) {
        return false;
    }
    const PARAM_COUNT: usize = 9;
    let param = |i: usize| i32_at(d, 4 + 4 * i);
    let mut pos = 4 + 4 * PARAM_COUNT + if version >= 5 { 9 } else { 8 };
    let volume_slot = 36 + param(1).clamp(0, 35) as usize;

    let mut chosen: Vec<(f64, f64)> = Vec::new();
    let mut curves: Vec<u8> = Vec::new();
    for slot_index in 0..72 {
        if pos >= d.len() {
            return false;
        }
        pos += 1 + d[pos] as usize + 15;
        if pos + 12 > d.len() {
            return false;
        }
        let n = i32_at(d, pos + 8);
        if n < 0 || n > 5000 || pos + 12 + n as usize * 24 + 20 > d.len() {
            return false;
        }
        pos += 12;
        let mut x = 0.0;
        for _ in 0..n {
            if slot_index == volume_slot {
                let dx = f64_at(d, pos);
                let y = f64_at(d, pos + 8);
                x += if dx.is_finite() { dx.max(0.0) } else { 0.0 };
                chosen.push((x, if y.is_finite() { y.clamp(0.0, 1.0) } else { 1.0 }));
                curves.push(d[pos + 20]);
            }
            pos += 24;
        }
        pos += 20;
    }
    if chosen.is_empty() {
        return true;
    }
    for i in 0..32 {
        let t = (i as f64 + 0.5) / 32.0 * 4.0;
        let mut value = chosen.last().unwrap().1;
        if t <= chosen[0].0 {
            value = chosen[0].1;
        } else {
            for k in 1..chosen.len() {
                if t < chosen[k].0 {
                    let (x0, y0) = chosen[k - 1];
                    let (x1, y1) = chosen[k];
                    value = if curves[k] == 2 || x1 <= x0 { y0 } else { y0 + (y1 - y0) * (t - x0) / (x1 - x0) };
                    break;
                }
            }
        }
        slot.params[i] = value as f32;
    }
    slot.params[32] = clamp01(param(3) as f64 / 256.0);
    slot.params[33] = clamp01(param(4) as f64 / 10000.0);
    slot.params[34] = clamp01(param(5) as f64 / 10000.0);
    true
}

fn frequency_splitter(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 15 * 4 {
        return false;
    }
    let word = |i: usize| i32_at(d, 4 * i);
    let hz = |v: i32| 30.0 * (16000.0f64 / 30.0).powf(v.clamp(0, 65536) as f64 / 65536.0);
    let db = |v: i32| (v as f64 / 100.0).clamp(-18.0, 18.0);
    let three_bands = word(6) != 0;
    let (low, mid, high) = (db(word(12)), db(word(13)), db(word(14)));
    for b in 0..peq::BANDS {
        slot.params[peq::param(b, 0)] = peq::type_value(peq::BandType::Off);
    }
    let mut shelf = |band: usize, t: peq::BandType, f: f64, gain: f64| {
        slot.params[peq::param(band, 0)] = peq::type_value(t);
        slot.params[peq::param(band, 1)] = peq::hz_value(f);
        slot.params[peq::param(band, 2)] = peq::gain_value(gain);
        slot.params[peq::param(band, 3)] = peq::q_value(1.0);
    };
    if three_bands {
        shelf(0, peq::BandType::LowShelf, hz(word(1)), low - mid);
        shelf(6, peq::BandType::HighShelf, hz(word(2)), high - mid);
    } else {
        shelf(0, peq::BandType::LowShelf, hz(word(1)), low - mid);
    }
    slot.params[peq::OUTPUT_PARAM] = peq::gain_value(mid);
    true
}

fn peak_controller(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 40 {
        return false;
    }
    slot.params[0] = clamp01(i32_at(d, 0) as f64 / 65536.0);
    slot.params[1] = clamp01((i32_at(d, 4).clamp(-256, 256) as f64 / 256.0 + 1.0) / 2.0);
    slot.params[2] = clamp01((i32_at(d, 8).clamp(-128, 128) as f64 / 128.0 + 1.0) / 2.0);
    slot.params[3] = clamp01((i32_at(d, 12).clamp(5, 128) - 5) as f64 / 123.0);
    slot.params[4] = clamp01(i32_at(d, 16) as f64 / 65536.0);
    slot.params[5] = clamp01((i32_at(d, 20).clamp(-256, 256) as f64 / 256.0 + 1.0) / 2.0);
    slot.params[6] = clamp01((i32_at(d, 24).clamp(-128, 128) as f64 / 128.0 + 1.0) / 2.0);
    slot.params[7] = clamp01((i32_at(d, 28).clamp(200, 65536) - 200) as f64 / 65336.0);
    slot.params[8] = clamp01(i32_at(d, 32).clamp(0, 4) as f64 / 4.0);
    slot.params[9] = clamp01(i32_at(d, 36).clamp(0, 65535) as f64 / 65536.0);
    slot.params[10] = if d.len() > 40 && d[40] != 0 { 1.0 } else { 0.0 };
    slot.params[11] = if d.len() > 41 && d[41] != 0 { 1.0 } else { 0.0 };
    true
}

fn pitch_shifter(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 4 + 13 * 4 {
        return false;
    }
    let param = |i: usize| i32_at(d, 4 + 4 * i);
    let cents = param(0).clamp(-1200, 1200);
    let semis = (cents as f64 / 100.0).round() as i32;
    slot.params[0] = clamp01(0.5 + semis as f64 / 48.0);
    slot.params[1] = clamp01(0.5 + (cents - semis * 100) as f64 / 200.0);
    slot.params[2] = clamp01(param(3).clamp(0, 2400) as f64 / 2400.0);
    let granular = d.len() >= 65 && i32_at(d, 61) == 1;
    let grain_ms = if granular { 20.0 + 130.0 * (param(4).clamp(2000, 15000) - 2000) as f64 / 13000.0 } else { 60.0 };
    slot.params[3] = clamp01((grain_ms - 20.0) / 100.0);
    true
}

fn frequency_shifter(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 4 + 10 * 4 {
        return false;
    }
    let param = |i: usize| i32_at(d, 4 + 4 * i);
    let s = param(2).clamp(-70000, 70000) as f64 / 70000.0;
    let k = if param(8) == 0 { 17.6096 } else { 10.9658 };
    let hz = if s == 0.0 { 0.0 } else { (if s < 0.0 { -1.0 } else { 1.0 }) * 0.1 * 2.0f64.powf(k * s.abs()) };
    let x = ((if hz < 0.0 { -1.0 } else { 1.0 }) * (1.0f64.min(hz.abs() / 2000.0)).sqrt()).clamp(-1.0, 1.0);
    slot.params[0] = clamp01(0.5 + x / 2.0);
    slot.params[1] = clamp01(param(0).clamp(0, 10000) as f64 / 10000.0);
    slot.params[2] = 0.0;
    true
}

fn emphasis_approx(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 4 + 13 * 4 {
        return false;
    }
    let x = |i: usize| i32_at(d, 4 + 4 * i).clamp(0, 10000) as f64 / 10000.0;
    let ceiling_db = to_db(curve(11.0, x(9)));
    slot.params[0] = clamp01((ceiling_db.min(0.0) + 12.0) / 12.0);
    slot.params[1] = clamp01(x(6));
    slot.enabled = i32_at(d, 4) == 0;
    true
}

fn low_lifter(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 4 + 15 * 4 {
        return false;
    }
    let x = |i: usize| i32_at(d, 4 + 4 * i).clamp(0, 10000) as f64 / 10000.0;
    let hz = |v: f64| 20.0 + 100.0 * v * v;
    let mix = x(1);
    let low_db = ((x(2) - 0.5) * 24.0).clamp(-18.0, 12.0);
    let high_db = (100.0 * x(9).max(1e-3).log10()).clamp(-18.0, 0.0);
    for b in 0..peq::BANDS {
        slot.params[peq::param(b, 0)] = peq::type_value(peq::BandType::Off);
    }
    if hz(x(11)) > 21.0 {
        slot.params[peq::param(0, 0)] = peq::type_value(peq::BandType::LowCut);
        slot.params[peq::param(0, 1)] = peq::hz_value(hz(x(11)));
        slot.params[peq::param(0, 3)] = peq::q_value(0.707);
    }
    slot.params[peq::param(1, 0)] = peq::type_value(peq::BandType::LowShelf);
    slot.params[peq::param(1, 1)] = peq::hz_value(hz(x(10)));
    slot.params[peq::param(1, 2)] = peq::gain_value(((low_db - high_db) * mix).clamp(-18.0, 18.0));
    slot.params[peq::param(1, 3)] = peq::q_value(1.0);
    slot.params[peq::OUTPUT_PARAM] = peq::gain_value(high_db * mix);
    slot.enabled = i32_at(d, 4) != 0;
    true
}

fn fruity_send(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 12 {
        return false;
    }
    slot.params[0] = utility_gain_value(i32_at(d, 8).clamp(0, 256) as f64 / 256.0);
    slot.params[1] = 0.5;
    true
}

pub const SQUEEZE_MAX: [f32; 12] = [160.0, 128.0, 32768.0, 1.0, 4.0, 65536.0, 65536.0, 1.0, 3.0, 44100.0, 44100.0, 65536.0];

fn squeeze(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 4 + 12 * 4 {
        return false;
    }
    *slot = make_effect_slot(EffectKind::Squeeze);
    for i in 0..12 {
        slot.params[i] = clamp01(i32_at(d, 4 + 4 * i).clamp(0, SQUEEZE_MAX[i] as i32) as f64 / SQUEEZE_MAX[i] as f64);
    }
    true
}

fn transporter_approx(d: &[u8], slot: &mut EffectSlot) -> bool {
    if d.len() < 8 {
        return false;
    }
    slot.params[0] = utility_gain_value(curve(11.0, i32_at(d, 4).clamp(0, 16000) as f64 / 12800.0));
    true
}

fn effector(d: &[u8]) -> Option<EffectSlot> {
    if d.len() < 12 + 76 * 4 || &d[0..4] != b"SSLF" {
        return None;
    }
    let mut slot = make_effect_slot(EffectKind::Effector);
    for i in 0..12 {
        let p = f32_at(d, 12 + 64 * 4 + 4 * i);
        slot.params[i] = if p.is_finite() { p.clamp(0.0, 1.0) } else { 0.0 };
    }
    slot.enabled = slot.params[1] == 0.0; // bypass = any value ≠ 0
    slot.params[1] = 0.0;
    slot.mix = 1.0;
    Some(slot)
}

// --- the plugin name -> built-in effect table (FlpImport.cpp) -------------------

pub fn effect_for_fl_plugin(name: &str) -> Option<EffectKind> {
    let wanted = name.to_lowercase();
    for (plugin, kind) in FL_EFFECT_TABLE {
        if wanted == plugin.to_lowercase() {
            return Some(*kind);
        }
    }
    None
}

pub fn canonical_fl_effect_name(name: &str) -> String {
    let wanted = name.to_lowercase();
    for (plugin, _) in FL_EFFECT_TABLE {
        if wanted == plugin.to_lowercase() {
            return (*plugin).to_string();
        }
    }
    name.to_string()
}

const FL_EFFECT_TABLE: &[(&str, EffectKind)] = &[
    ("Fruity Parametric EQ 2", EffectKind::ParametricEq),
    ("Fruity Parametric EQ", EffectKind::ParametricEq),
    ("Fruity 7 Band EQ", EffectKind::ParametricEq),
    ("Fruity Limiter", EffectKind::Limiter),
    ("Maximus", EffectKind::Limiter),
    ("Fruity Soft Clipper", EffectKind::Distortion),
    ("Fruity Reeverb 2", EffectKind::Reverb),
    ("Fruity Reeverb", EffectKind::Reverb),
    ("LuxeVerb", EffectKind::Reverb),
    ("Fruity Delay 3", EffectKind::Delay),
    ("Fruity Delay 2", EffectKind::Delay),
    ("Fruity Delay Bank", EffectKind::Delay),
    ("Fruity Delay", EffectKind::Delay),
    ("Fruity Compressor", EffectKind::Compressor),
    ("Fruity Multiband Compressor", EffectKind::Compressor),
    ("Soundgoodizer", EffectKind::Compressor),
    ("Fruity WaveShaper", EffectKind::Distortion),
    ("Fruity Fast Dist", EffectKind::Distortion),
    ("Fruity Blood Overdrive", EffectKind::Distortion),
    ("Distructor", EffectKind::Distortion),
    ("Fruity Flangus", EffectKind::Chorus),
    ("Fruity Chorus", EffectKind::Chorus),
    ("Hyper Chorus", EffectKind::Chorus),
    ("Vintage Chorus", EffectKind::Chorus),
    ("Fruity Flanger", EffectKind::Chorus),
    ("Fruity Balance", EffectKind::Utility),
    ("Fruity PanOMatic", EffectKind::Utility),
    ("Fruity Stereo Shaper", EffectKind::Utility),
    ("Fruity Center", EffectKind::Utility),
    ("Fruity Phase Inverter", EffectKind::Utility),
    ("Fruity Stereo Enhancer", EffectKind::Utility),
    ("Fruity Convolver", EffectKind::Reverb),
    ("EQUO", EffectKind::ParametricEq),
    ("Spreader", EffectKind::Utility),
    ("Transient Processor", EffectKind::Utility),
    ("Fruity Phaser", EffectKind::Chorus),
    ("Fruity Bass Boost", EffectKind::Eq),
    ("Fruity Free Filter", EffectKind::Filter),
    ("Fruity Love Philter", EffectKind::Filter),
    ("Fruity Filter", EffectKind::Filter),
    ("Fruity Fast LP", EffectKind::Filter),
    ("Gross Beat", EffectKind::VolumeGate),
    ("Frequency Splitter", EffectKind::ParametricEq),
    ("Fruity Peak Controller", EffectKind::PeakController),
    ("Fruity Formula Controller", EffectKind::FormulaController),
    ("Pitch Shifter", EffectKind::PitchShift),
    ("Frequency Shifter", EffectKind::FreqShift),
    ("Emphasis", EffectKind::Limiter),
    ("Low Lifter", EffectKind::ParametricEq),
    ("Fruity Send", EffectKind::Utility),
    ("Transporter", EffectKind::Utility),
    ("Vintage Phaser", EffectKind::VintagePhaser),
    ("Fruity Squeeze", EffectKind::Squeeze),
    ("Hardcore", EffectKind::Hardcore),
    ("Multiband Delay", EffectKind::Delay),
    ("Emphasizer", EffectKind::Emphasizer),
    ("Wave Candy", EffectKind::WaveCandy),
    ("ZGameEditor Visualizer", EffectKind::Visualizer),
    ("Fruity Mute 2", EffectKind::FruityMute2),
    ("Fruity Big Clock", EffectKind::BigClock),
    ("Tuner", EffectKind::Tuner),
    ("Fruity HTML NoteBook", EffectKind::HtmlNotebook),
    ("Fruity Scratcher", EffectKind::Scratcher),
    ("Transmitter", EffectKind::Transmitter),
    ("Edison", EffectKind::Edison),
    ("Newtone", EffectKind::Newtone),
    ("Newtime", EffectKind::Newtime),
    ("Fruity dB Meter", EffectKind::WaveCandy),
    ("Fruity Spectroman", EffectKind::WaveCandy),
];

// --- the public conversions ----------------------------------------------------

pub fn effect_from_fl(plugin_name: &str, state: &[u8], bpm: f64) -> Option<EffectSlot> {
    let lower = plugin_name.to_lowercase();
    let is = |n: &str| lower == n.to_lowercase();

    // Formula Controller (REA_rodada133 §3): the knobs as parameters, the formula in the slot's state
    if is("Fruity Formula Controller") {
        if let Some(parsed) = crate::formula::parse_state(state) {
            let mut slot = make_effect_slot(EffectKind::FormulaController);
            slot.params[0] = parsed.a;
            slot.params[1] = parsed.b;
            slot.params[2] = parsed.c;
            slot.state = CowVector::from_vec(state.to_vec());
            return Some(slot);
        }
    }

    // X-Y / X-Y-Z Controller (REA_rodada164a): live controllers with FL's settings
    if is("Fruity X-Y Controller") {
        if let Some(slot) = crate::xy::from_fl("Fruity X-Y Controller", state) {
            return Some(slot);
        }
    }
    if is("Fruity X-Y-Z Controller") {
        if let Some(slot) = crate::xy::from_fl("Fruity X-Y-Z Controller", state) {
            return Some(slot);
        }
    }
    // Control Surface (REA_rodada164a): live controllers with FL's settings
    // (the FL state parser and param sync live in lynx-core::song::controlsurface)
    if is("Control Surface") {
        if let Some(controls) = lynx_core::song::controlsurface::parse_fl_control_surface(state) {
            let mut slot = make_effect_slot(EffectKind::ControlSurface);
            slot.patcher.surface = controls;
            lynx_core::song::controlsurface::sync_params(&mut slot);
            slot.state = CowVector::from_vec(state.to_vec());
            return Some(slot);
        }
    }

    // Edison (round 190cd): the slot stays an Edison with its switches; its audio is the WAV image in the state
    if is("Edison") {
        let mut slot = make_effect_slot(EffectKind::Edison);
        if let Some(parsed) = crate::edison::parse_fl_state(state) {
            crate::edison::to_params(&parsed, &mut slot.params);
            slot.state = CowVector::from_vec(state.to_vec());
        }
        return Some(slot);
    }

    // Newtone / Newtime (REA_rodada73): FL's state kept as it is; the source sample is resolved by the project import
    if is("Newtone") || is("Newtime") {
        let mut slot = make_effect_slot(if is("Newtone") { EffectKind::Newtone } else { EffectKind::Newtime });
        if let Some(parsed) = crate::newtone::parse(state) {
            crate::newtone::to_params(&parsed, &mut slot.params);
            slot.state = CowVector::from_vec(state.to_vec());
        }
        return Some(slot);
    }

    // Wave Candy / legacy meters (REA_rodada164c/167f): LYNX's analyser in its role, in the display mode FL's state shows
    if is("Wave Candy") {
        let mut slot = make_effect_slot(EffectKind::WaveCandy);
        crate::visualfx::wavecandy::from_fl(state, &mut slot.params);
        return Some(slot);
    }
    if is("Fruity dB Meter") || is("Fruity Spectroman") {
        let mut slot = make_effect_slot(EffectKind::WaveCandy);
        slot.params[0] = crate::visualfx::wavecandy::mode_value(if is("Fruity dB Meter") {
            crate::visualfx::wavecandy::Mode::PeakMeter
        } else {
            crate::visualfx::wavecandy::Mode::Spectrum
        });
        return Some(slot);
    }
    // ZGameEditor Visualizer (REA_rodada164c): its layers mapped to LYNX Visualizer layers
    if is("ZGameEditor Visualizer") {
        let mut slot = make_effect_slot(EffectKind::Visualizer);
        if let Some(scene) = crate::visualfx::scene::from_zge(state, None) {
            slot.state = CowVector::from_vec(crate::visualfx::scene::to_state(&scene));
        }
        return Some(slot);
    }

    // FL's own engines (REA_rodada 48-63): the exact state parsers, when the state is readable
    if is("Fruity Limiter") {
        if let Some(st) = fl_exact::fldyn::parse_limiter(state) {
            let mut slot = make_effect_slot(EffectKind::FruityLimiter);
            fl_exact::fldyn::limiter_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Fruity Compressor") {
        if let Some(st) = fl_exact::fldyn::parse_compressor(state) {
            let mut slot = make_effect_slot(EffectKind::FruityCompressor);
            fl_exact::fldyn::compressor_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Fruity WaveShaper") {
        if let Some(st) = fl_exact::flshape::parse_wave_shaper(state) {
            let mut slot = make_effect_slot(EffectKind::FruityWaveShaper);
            fl_exact::flshape::wave_shaper_to_params(&st, &mut slot.params);
            slot.state = CowVector::from_vec(state.to_vec());
            return Some(slot);
        }
    }
    if is("Fruity Soft Clipper") {
        if let Some(st) = fl_exact::flshape::parse_soft_clipper(state) {
            let mut slot = make_effect_slot(EffectKind::FruitySoftClipper);
            fl_exact::flshape::soft_clipper_to_params(&st, &mut slot.params);
            return Some(slot);
        }
        let mut slot = make_effect_slot(EffectKind::Distortion);
        soft_clipper(state, &mut slot);
        return Some(slot);
    }
    if is("Fruity Fast LP") {
        if let Some(st) = fl_exact::flfilter::parse_fast_lp(state) {
            let mut slot = make_effect_slot(EffectKind::FruityFastLP);
            fl_exact::flfilter::fast_lp_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Fruity Free Filter") {
        if let Some(st) = fl_exact::flfilter::parse_free_filter(state) {
            let mut slot = make_effect_slot(EffectKind::FruityFreeFilter);
            fl_exact::flfilter::free_filter_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Fruity Filter") {
        if let Some(st) = fl_exact::flfilter::parse_filter(state) {
            let mut slot = make_effect_slot(EffectKind::FruityFilter);
            fl_exact::flfilter::filter_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Fruity PanOMatic") {
        if let Some(st) = fl_exact::flbasic::parse_pan_o_matic(state) {
            let mut slot = make_effect_slot(EffectKind::FruityPanOMatic);
            fl_exact::flbasic::pan_o_matic_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Fruity Balance") {
        if let Some(st) = fl_exact::flbasic::parse_balance(state) {
            let mut slot = make_effect_slot(EffectKind::FruityBalance);
            fl_exact::flbasic::balance_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Fruity Send") {
        if let Some(st) = fl_exact::flbasic::parse_send(state) {
            let mut slot = make_effect_slot(EffectKind::FruitySend);
            fl_exact::flbasic::send_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Fruity Blood Overdrive") {
        if let Some(st) = fl_exact::flbasic::parse_blood_overdrive(state) {
            let mut slot = make_effect_slot(EffectKind::FruityBloodOverdrive);
            fl_exact::flbasic::blood_overdrive_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Fruity Delay 2") {
        if let Some(st) = fl_exact::fldelay::parse_delay2(state) {
            let mut slot = make_effect_slot(EffectKind::FruityDelay2);
            fl_exact::fldelay::delay2_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Fruity Delay 3") {
        if let Some(st) = fl_exact::fldelay::parse_delay3(state) {
            let mut slot = make_effect_slot(EffectKind::FruityDelay3);
            fl_exact::fldelay::delay3_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Frequency Splitter") {
        if let Some(st) = fl_exact::fsplit::parse_state(state) {
            let mut slot = make_effect_slot(EffectKind::FrequencySplitter);
            fl_exact::fsplit::to_params(&st, &mut slot.params, 0);
            return Some(slot);
        }
    }
    if is("Vocodex") {
        if let Some(st) = fl_exact::vocodex::parse_state(state) {
            let mut slot = make_effect_slot(EffectKind::Vocodex);
            fl_exact::vocodex::controls_to_params(&st, &mut slot.params);
            slot.state = CowVector::from_vec(state.to_vec());
            return Some(slot);
        }
    }
    if is("Hardcore") {
        if let Some(st) = fl_exact::hardcore::parse(state) {
            let mut slot = make_effect_slot(EffectKind::Hardcore);
            fl_exact::hardcore::to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    // Emphasizer (REA_rodada154): the exact engine's front end
    if is("Emphasizer") {
        if let Some(st) = crate::emphasis::emphasizer::parse(state) {
            let mut slot = make_effect_slot(EffectKind::Emphasizer);
            crate::emphasis::emphasizer::to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    // Emphasis (REA_rodada167f): FL's own engine (an unreadable state keeps the limiter approximation below)
    if is("Emphasis") {
        if let Some(st) = crate::emphasis::parse(state) {
            let mut slot = make_effect_slot(EffectKind::FlEmphasis);
            crate::emphasis::to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    // Fruity Mute 2 (round 165g): the switch and selector from FL's state
    if is("Fruity Mute 2") {
        let mut slot = make_effect_slot(EffectKind::FruityMute2);
        crate::flextra::mute2::from_fl(state, &mut slot);
        return Some(slot);
    }
    // Tuner (round 165g): reference, reactivity, bass and visual from FL's state
    if is("Tuner") {
        let mut slot = make_effect_slot(EffectKind::Tuner);
        crate::flextra::tuner::from_fl(state, &mut slot);
        return Some(slot);
    }
    // Fruity HTML NoteBook (round 165g): the slot's state is the page's address in LYNX's own layout
    if is("Fruity HTML NoteBook") {
        let mut slot = make_effect_slot(EffectKind::HtmlNotebook);
        slot.state = CowVector::from_vec(crate::flextra::htmlnotebook::state_for(&crate::flextra::htmlnotebook::address(state)));
        return Some(slot);
    }
    // Legacy Fruity Phase Inverter / Center / Bass Boost / 7 Band EQ / Delay (v1) (REA_rodada165k):
    // FL's own engines on their exact kinds when the state is readable (generic approximations remain below)
    if let Some(slot) = crate::fllegacy::from_fl(plugin_name, state) {
        return Some(slot);
    }
    // Low Lifter (REA_rodada154 §5) and Frequency Shifter (REA_rodada154 §4): FL's own engines
    // on their exact kinds when the state is readable (generic approximations remain below)
    if let Some(slot) = crate::lowlifter::from_fl(plugin_name, state) {
        return Some(slot);
    }
    if let Some(slot) = crate::freqshifter::from_fl(plugin_name, state) {
        return Some(slot);
    }
    // EQUO (REA_rodada61): FL's own engine, FL's state bytes kept in the slot
    if let Some(slot) = crate::equo::from_fl(plugin_name, state) {
        return Some(slot);
    }
    // The chorus family (REA_rodada59): the exact choruses; the generic chorus remains below
    if let Some(slot) = crate::chorus::from_fl(plugin_name, state) {
        return Some(slot);
    }
    // Fruity Fast Dist / Flangus / Flanger (REA_rodada55): FL's own engines from the saved
    // controls; the approximations remain below for unreadable states
    if let Some(slot) = crate::flangus::from_fl(plugin_name, state) {
        return Some(slot);
    }
    // Fruity Phaser (REA_rodada105_phaser): the exact engine; the generic chorus otherwise
    if let Some(slot) = crate::phaser::from_fl(plugin_name, state) {
        return Some(slot);
    }
    // Pitch Shifter (REA_rodada61): the exact engines; the generic pitch shifter otherwise
    if let Some(slot) = crate::pitchshifter::from_fl(plugin_name, state) {
        return Some(slot);
    }
    // Multiband Delay (REA_rodada71): FL's own engine, FL's state bytes kept in the slot
    if let Some(slot) = crate::mbdelay::from_fl(plugin_name, state) {
        return Some(slot);
    }
    if is("Distructor") {
        if let Some(s) = distructor::parse(state) {
            let mut slot = make_effect_slot(EffectKind::Distructor);
            slot.state = CowVector::from_vec(distructor::pack_blob(state, &BTreeMap::new()));
            distructor::to_params(&s, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Maximus") {
        if let Some(slot) = maximus_exact(state) {
            return Some(slot);
        }
    }
    if is("Fruity Stereo Shaper") {
        if let Some(st) = fl_exact::stereofx::parse_stereo_shaper(state) {
            let mut slot = make_effect_slot(EffectKind::StereoShaper);
            fl_exact::stereofx::stereo_shaper_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Fruity Stereo Enhancer") {
        if let Some(st) = fl_exact::stereofx::parse_stereo_enhancer(state) {
            let mut slot = make_effect_slot(EffectKind::StereoEnhancer);
            fl_exact::stereofx::stereo_enhancer_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Transient Processor") {
        if let Some(st) = fl_exact::stereofx::parse_transient_processor(state) {
            let mut slot = make_effect_slot(EffectKind::TransientProcessor);
            fl_exact::stereofx::transient_processor_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Spreader") {
        if let Some(st) = fl_exact::stereofx::parse_spreader(state) {
            let mut slot = make_effect_slot(EffectKind::Spreader);
            fl_exact::stereofx::spreader_to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }
    if is("Fruity Parametric EQ") {
        if let Some(st) = fl_exact::peqfl::parse_peq1(state) {
            let mut slot = make_effect_slot(EffectKind::ParametricEq);
            fl_exact::peqfl::to_params(&st, &mut slot.params);
            return Some(slot);
        }
    }

    if is("Effector") {
        return effector(state);
    }
    if is("Fruity Soft Clipper") {
        let mut slot = make_effect_slot(EffectKind::Distortion);
        soft_clipper(state, &mut slot);
        return Some(slot);
    }

    let kind = effect_for_fl_plugin(plugin_name)?;
    let mut slot = make_effect_slot(kind);
    if kind == EffectKind::Filter {
        slot.params[1] = 1.0; // open: without FL's settings, better not to muffle
    }

    if is("Fruity Parametric EQ 2") {
        parametric_eq2(state, &mut slot);
    } else if is("Fruity Limiter") {
        limiter(state, &mut slot, false);
    } else if is("Fruity Reeverb 2") {
        reeverb2_approx(state, &mut slot, bpm);
    } else if is("Fruity Delay 2") {
        delay2(state, &mut slot);
    } else if is("Fruity Delay 3") {
        delay3(state, &mut slot);
    } else if is("Fruity Compressor") {
        compressor(state, &mut slot);
    } else if is("Fruity Balance") {
        balance(state, &mut slot);
    } else if is("Fruity PanOMatic") {
        pan_o_matic(state, &mut slot);
    } else if is("Fruity Stereo Shaper") {
        stereo_shaper(state, &mut slot);
    } else if is("Maximus") {
        maximus(state, &mut slot);
    } else if is("Soundgoodizer") {
        if let Some((preset, amount)) = parse_soundgoodizer(state) {
            slot = soundgoodizer_approx_slot(preset, amount);
        }
    } else if is("Fruity Fast Dist") {
        fast_dist(state, &mut slot);
    } else if is("Fruity Filter") {
        fruity_filter(state, &mut slot);
    } else if is("Fruity Flangus") {
        flangus(state, &mut slot);
    } else if is("Gross Beat") {
        gross_beat(state, &mut slot);
    } else if is("Fruity Peak Controller") {
        peak_controller(state, &mut slot);
    } else if is("Pitch Shifter") {
        pitch_shifter(state, &mut slot);
    } else if is("Frequency Shifter") {
        frequency_shifter(state, &mut slot);
    } else if is("Emphasis") {
        emphasis_approx(state, &mut slot);
    } else if is("Low Lifter") {
        low_lifter(state, &mut slot);
    } else if is("Fruity Send") {
        fruity_send(state, &mut slot);
    } else if is("Transporter") {
        transporter_approx(state, &mut slot);
    } else if is("Fruity Squeeze") {
        squeeze(state, &mut slot);
    } else if is("Frequency Splitter") {
        frequency_splitter(state, &mut slot);
    } else if is("Fruity Phase Inverter") {
        slot.params[2] = utility_matrix_value(-1.0);
        slot.params[5] = utility_matrix_value(-1.0);
    }

    Some(slot)
}

pub fn fruity_limiter_compressor(state: &[u8]) -> Option<EffectSlot> {
    let mut slot = make_effect_slot(EffectKind::Compressor);
    if !limiter(state, &mut slot, true) {
        return None;
    }
    Some(slot)
}

pub fn maximus_exact(state: &[u8]) -> Option<EffectSlot> {
    let blob = fl_exact::maximusfx::Blob {
        build: fl_exact::maximusfx::MaximusBuild::Shared,
        mix: 1000,
        state: hlfx::maximus_state_as_v3(state),
    };
    fl_exact::maximusfx::preset_of(&blob)?;
    let mut slot = make_effect_slot(EffectKind::Maximus);
    slot.state = CowVector::from_vec(fl_exact::maximusfx::pack(&blob));
    Some(slot)
}

pub fn soundgoodizer_exact(state: &[u8], preset_file: &[u8]) -> Option<EffectSlot> {
    let sg = fl_exact::maximusfx::parse_soundgoodizer(state)?;
    let blob = fl_exact::maximusfx::Blob {
        build: fl_exact::maximusfx::MaximusBuild::Soundgoodizer,
        mix: sg.amount,
        state: preset_file.to_vec(),
    };
    fl_exact::maximusfx::preset_of(&blob)?;
    let mut slot = make_effect_slot(EffectKind::Maximus);
    slot.state = CowVector::from_vec(fl_exact::maximusfx::pack(&blob));
    Some(slot)
}

pub fn effect_from_fl_with_data(plugin_name: &str, state: &[u8], bpm: f64, data: &dyn Fn(&str) -> Vec<u8>) -> Option<EffectSlot> {
    if plugin_name.eq_ignore_ascii_case("Distructor") {
        if let Some(s) = distructor::parse(state) {
            let mut files = BTreeMap::new();
            for i in distructor::impulses_used(&s) {
                let bytes = data(&distructor::impulse_path(i));
                if !bytes.is_empty() {
                    files.insert(i, bytes);
                }
            }
            let mut slot = make_effect_slot(EffectKind::Distructor);
            slot.state = CowVector::from_vec(distructor::pack_blob(state, &files));
            distructor::to_params(&s, &mut slot.params);
            return Some(slot);
        }
    }
    if plugin_name.eq_ignore_ascii_case("Soundgoodizer") {
        let path = soundgoodizer_preset_path(state);
        if !path.is_empty() {
            let bytes = data(&path);
            if !bytes.is_empty() {
                if let Some(exact) = soundgoodizer_exact(state, &bytes) {
                    return Some(exact);
                }
            }
        }
    }
    effect_from_fl(plugin_name, state, bpm)
}

pub fn effect_from_fl_preset(bytes: &[u8], bpm: f64) -> Option<EffectSlot> {
    let project = lynx_formats::flp::parse_project(bytes, true).ok()?;
    let ch = project.channels.first()?;
    if ch.plugin_state.is_empty() {
        return None;
    }
    let name = canonical_fl_effect_name(&ch.plugin_name);
    effect_from_fl(&name, &ch.plugin_state, bpm)
}

pub fn effect_from_fl_preset_with_data(bytes: &[u8], bpm: f64, data: &dyn Fn(&str) -> Vec<u8>) -> Option<EffectSlot> {
    let project = lynx_formats::flp::parse_project(bytes, true).ok()?;
    let ch = project.channels.first()?;
    if ch.plugin_state.is_empty() {
        return None;
    }
    let name = canonical_fl_effect_name(&ch.plugin_name);
    effect_from_fl_with_data(&name, &ch.plugin_state, bpm, data)
}

pub fn soundgoodizer_approximation(preset: i32, amount: i32) -> Vec<EffectSlot> {
    let mut state = vec![0u8; 12];
    state[0..4].copy_from_slice(&1i32.to_le_bytes());
    state[4..8].copy_from_slice(&preset.to_le_bytes());
    state[8..12].copy_from_slice(&amount.to_le_bytes());
    let mut chain = vec![make_effect_slot(EffectKind::Compressor)];
    soundgoodizer(&state, &mut chain[0]);
    let mut limiter_slot = make_effect_slot(EffectKind::Limiter);
    limiter_slot.params[0] = clamp01((-0.2 + 12.0) / 12.0);
    limiter_slot.params[1] = 0.0;
    limiter_slot.params[2] = limiter_release_value(86.0);
    chain.push(limiter_slot);
    chain
}

pub fn soundgoodizer_approx_slot(preset: i32, amount: i32) -> EffectSlot {
    let preset = preset.clamp(0, 3);
    let amount = amount.clamp(0, 1000);
    let mut slot = make_effect_slot(EffectKind::Parallel);
    slot.branches.push(EffectBranch { chain: soundgoodizer_approximation(preset, amount), gain: 1.0 });
    let mut state = vec![0u8; 12];
    state[0..4].copy_from_slice(&1i32.to_le_bytes());
    state[4..8].copy_from_slice(&preset.to_le_bytes());
    state[8..12].copy_from_slice(&amount.to_le_bytes());
    slot.state = CowVector::from_vec(state);
    slot
}

pub fn is_soundgoodizer_approx(slot: &EffectSlot) -> bool {
    slot.kind == EffectKind::Parallel
        && slot.state.size() == 12
        && slot.branches.len() == 1
        && parse_soundgoodizer(slot.state.as_slice()).is_some()
}

pub fn soundgoodizer_preset_path(state: &[u8]) -> String {
    match parse_soundgoodizer(state) {
        Some((preset, _)) => format!("Plugins\\Fruity\\Effects\\Soundgoodizer\\Data\\Presets\\{}", soundgoodizer_preset_file(preset)),
        None => String::new(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct FlParamMap {
    pub param: i32,
    pub convert: Option<fn(f32) -> f32>,
}

pub fn effect_param_from_fl(plugin_name: &str, k: i32) -> Option<FlParamMap> {
    let is = |n: &str| plugin_name == n;
    let identity = || FlParamMap { param: k, convert: Some(|v| v.clamp(0.0, 1.0)) };

    if (is("Fruity Limiter") && (0..fl_exact::fldyn::LIMITER_CONTROLS as i32).contains(&k))
        || (is("Fruity Compressor") && (0..fl_exact::fldyn::COMPRESSOR_CONTROLS as i32).contains(&k))
        || (is("Fruity WaveShaper") && (0..3).contains(&k))
        || (is("Fruity Soft Clipper") && (0..2).contains(&k))
        || (is("Fruity PanOMatic") && (0..fl_exact::flbasic::PAN_O_MATIC_PARAMS as i32).contains(&k))
        || (is("Fruity Balance") && (0..fl_exact::flbasic::BALANCE_PARAMS as i32).contains(&k))
        || (is("Fruity Blood Overdrive") && (0..fl_exact::flbasic::BLOOD_OVERDRIVE_PARAMS as i32).contains(&k))
        || (is("Fruity Send") && (0..3).contains(&k))
        || (is("Fruity Fast LP") && (0..2).contains(&k))
        || (is("Fruity Free Filter") && (0..4).contains(&k))
        || (is("Fruity Filter") && (0..6).contains(&k))
        || (is("Fruity Delay 2") && (0..fl_exact::fldelay::DELAY2_CONTROLS as i32).contains(&k))
        || (is("Fruity Delay 3") && (0..fl_exact::fldelay::DELAY3_CONTROLS as i32).contains(&k))
        || (is("Fruity Stereo Enhancer") && (0..6).contains(&k))
        || (is("Transient Processor") && (0..9).contains(&k))
        || (is("Spreader") && (0..5).contains(&k))
    {
        return Some(identity());
    }
    if is("Vocodex") && (0..fl_exact::vocodex::PARAM_COUNT as i32).contains(&k) {
        return Some(identity());
    }
    if is("Hardcore") && (0..fl_exact::hardcore::NUM_PARAMS as i32).contains(&k) {
        return Some(FlParamMap { param: k, convert: Some(fl_exact::hardcore::convert_for(k as usize)) });
    }
    if is("Distructor")
        && k >= 0
        && k < 4 * distructor::MODULE_PARAMS as i32
        && k % distructor::MODULE_PARAMS as i32 >= 36
        && k % distructor::MODULE_PARAMS as i32 <= 38
    {
        let mp = distructor::MODULE_PARAMS as i32;
        return Some(FlParamMap { param: 3 * (k / mp) + k % mp - 36, convert: Some(|v| v.clamp(0.0, 1.0)) });
    }
    if is("Fruity Stereo Shaper") && ((0..6).contains(&k) || k == 7) {
        return Some(FlParamMap { param: if k == 7 { 6 } else { k }, convert: Some(|v| v.clamp(0.0, 1.0)) });
    }

    if is("Fruity Parametric EQ 2") {
        if (0..7).contains(&k) {
            return Some(FlParamMap { param: peq::param(k as usize, 2) as i32, convert: Some(|v| peq::gain_value(36.0 * v as f64 - 18.0)) });
        }
        if (7..14).contains(&k) {
            return Some(FlParamMap {
                param: peq::param((k - 7) as usize, 1) as i32,
                convert: Some(|v| peq::hz_value(20.0 * 1000.0f64.powf(v as f64))),
            });
        }
        if (14..21).contains(&k) {
            return Some(FlParamMap { param: peq::param((k - 14) as usize, 3) as i32, convert: Some(|v| v.clamp(0.0, 1.0)) });
        }
        if k == 35 {
            return Some(FlParamMap { param: peq::OUTPUT_PARAM as i32, convert: Some(|v| peq::gain_value(36.0 * v as f64 - 18.0)) });
        }
        return None;
    }
    if is("Fruity Filter") {
        if k == 0 {
            return Some(FlParamMap {
                param: 1,
                convert: Some(|v| {
                    let f = (1.0f64).min((26.0f64.powf(v as f64) - 1.0) * 0.04);
                    from_log((44100.0 / std::f64::consts::PI * (f / 2.0).asin()).max(20.0), 20.0, 20000.0)
                }),
            });
        }
        if k == 1 {
            return Some(FlParamMap { param: 2, convert: Some(|v| from_log(1.0 / (1.0 - 0.8 * v as f64), 0.5, 12.0)) });
        }
        return None;
    }
    if is("Fruity Balance") || is("Fruity PanOMatic") {
        if k == 0 {
            return Some(FlParamMap { param: 1, convert: Some(|v| v) });
        }
        if k == 1 {
            return Some(FlParamMap { param: 0, convert: Some(|v| utility_gain_value(curve(11.0, 1.25 * v as f64))) });
        }
        return None;
    }
    if is("Fruity Fast LP") && (k == 0 || k == 1) {
        return Some(FlParamMap { param: k + 1, convert: Some(|v| v) });
    }
    if is("Fruity Reeverb 2") {
        if k == 5 {
            return Some(FlParamMap {
                param: 0,
                convert: Some(|v| {
                    let decay = 0.1 + 19.9 * v as f64;
                    clamp01((10.0f64.powf(-3.0 * 0.03 / decay) - 0.7) / 0.28)
                }),
            });
        }
        if k == 10 {
            return Some(FlParamMap { param: 4, convert: Some(|v| clamp01(curve(11.0, v as f64))) });
        }
        if k == 12 {
            return Some(FlParamMap { param: 3, convert: Some(|v| clamp01(curve(11.0, v as f64) / 0.25)) });
        }
        return None;
    }
    if is("Fruity Delay 2") && k == 1 {
        return Some(FlParamMap { param: 2, convert: Some(|v| clamp01(curve(11.0, v as f64) * 0.5)) });
    }
    if is("Fruity Delay 3") {
        if k == 14 {
            return Some(FlParamMap { param: 1, convert: Some(|v| clamp01(v as f64 * 0.9)) });
        }
        if k == 23 {
            return Some(FlParamMap { param: 2, convert: Some(|v| clamp01(v as f64 * 0.5)) });
        }
        if k == 16 {
            return Some(FlParamMap { param: 4, convert: Some(|v| clamp01(1.0 - v as f64)) });
        }
    }
    if is("Fruity Formula Controller") && (0..3).contains(&k) {
        return Some(identity());
    }
    // X-Y-Z Controller (round 190pt): FL's parameters 0…2 are the X / Y / Z levels, LYNX's level (axis) = 4 × axis
    if is("Fruity X-Y-Z Controller") && (0..3).contains(&k) {
        return Some(FlParamMap {
            param: crate::xy::level(k) as i32,
            convert: Some(|v| v.clamp(0.0, 1.0)),
        });
    }
    None
}

pub fn controller_constant_output(plugin_name: &str, d: &[u8], output: i32) -> Option<f32> {
    if plugin_name == "Fruity X-Y Controller" {
        if d.len() < 44 || !(0..=1).contains(&output) {
            return None;
        }
        let param = |i: usize| i32_at(d, 4 + 4 * i).clamp(-65536, 65536) as f64 / 65536.0;
        let axis = (output * 4) as usize;
        let level = param(axis).clamp(0.0, 1.0);
        let t = i32_at(d, 4 + 4 * (axis + 3)).clamp(-128, 128);
        let mut shaped = level;
        if t != 0 {
            let k = 0.1 * (1001.0f64.powf(t.abs() as f64 / 128.0) - 1.0);
            shaped = if t > 0 { 1.0 - ((k + 1.0).powf(1.0 - level) - 1.0) / k } else { ((k + 1.0).powf(level) - 1.0) / k };
        }
        return Some((param(axis + 1) + (param(axis + 2) - param(axis + 1)) * shaped).clamp(0.0, 1.0) as f32);
    }
    if plugin_name == "Control Surface" {
        if d.len() < 16 {
            return None;
        }
        // chunks u32 id + u64 size (id 0 = group); 0x836 = a control's value and the published output
        fn walk(d: &[u8], pos: usize, end: usize, output: i32) -> Option<f32> {
            let mut pos = pos;
            while pos + 12 <= end {
                let id = i32_at(d, pos) as u32;
                let size = u64::from_le_bytes(d[pos + 4..pos + 12].try_into().unwrap()) as usize;
                if size > end - pos - 12 {
                    return None;
                }
                let body = pos + 12;
                if id == 0 {
                    if let Some(v) = walk(d, body, body + size, output) {
                        return Some(v);
                    }
                } else if id == 0x836 && size >= 12 && i32_at(d, body + 8) == output {
                    let v = f32_at(d, body);
                    if v.is_finite() {
                        return Some(v.clamp(0.0, 1.0));
                    }
                }
                pos = body + size;
            }
            None
        }
        return walk(d, 4, d.len(), output);
    }
    None
}

#[derive(Clone, Debug, Default)]
pub struct PatcherBranchHead {
    pub valid: bool,
    pub slot: Option<EffectSlot>,
    pub gain: f32,
    pub note: String,
}

pub fn patcher_branch_head(plugin: &str, d: &[u8], bus: i32) -> PatcherBranchHead {
    let mut head = PatcherBranchHead { gain: 1.0, ..Default::default() };
    let name = plugin.to_lowercase();
    if name == "frequency splitter" {
        if d.len() < 18 * 4 {
            return head;
        }
        let word = |i: usize| i32_at(d, 4 * i);
        if bus == 0 {
            let mut slot = make_effect_slot(EffectKind::ParametricEq);
            if frequency_splitter(d, &mut slot) {
                head.valid = true;
                head.slot = Some(slot);
            }
            return head;
        }
        let mut band = -1i32;
        for i in 0..3usize {
            if word(15 + i) == bus {
                band = i as i32;
            }
        }
        if band < 0 {
            return head;
        }
        head.valid = true;
        let three_bands = word(6) != 0;
        if !three_bands && band == 1 {
            head.gain = 0.0;
            return head;
        }
        let mut slot = make_effect_slot(EffectKind::Crossover);
        let value = |v: i32| (v.clamp(0, 65536) as f64 / 65536.0) as f32;
        let combo = |c: i32| c.clamp(0, 7) as f32 / 7.0;
        let mut approximate = false;
        let high_pass = |freq_word: usize, combo_word: usize, slot: &mut EffectSlot, approximate: &mut bool| {
            slot.params[0] = 1.0;
            slot.params[1] = value(word(freq_word));
            slot.params[2] = combo(word(combo_word));
            *approximate = *approximate || word(combo_word) == 2;
        };
        let low_pass = |freq_word: usize, combo_word: usize, slot: &mut EffectSlot, approximate: &mut bool| {
            slot.params[3] = 1.0;
            slot.params[4] = value(word(freq_word));
            slot.params[5] = combo(word(combo_word));
            *approximate = *approximate || word(combo_word) == 2;
        };
        if band == 0 {
            low_pass(1, 3, &mut slot, &mut approximate);
        } else if band == 1 {
            high_pass(1, 3, &mut slot, &mut approximate);
            low_pass(2, 4, &mut slot, &mut approximate);
        } else if three_bands {
            high_pass(2, 4, &mut slot, &mut approximate);
        } else {
            high_pass(1, 3, &mut slot, &mut approximate);
        }
        head.slot = Some(slot);
        head.gain = 10.0f64.powf(word(9 + band as usize).clamp(-6000, 1800) as f64 / 100.0 / 20.0) as f32;
        if approximate {
            head.note = "Frequency Splitter: 18 dB/oct slope approximated".to_string();
        }
        return head;
    }
    if name == "fruity stereo shaper" {
        if d.len() < 4 + 8 * 4 {
            return head;
        }
        let param = |i: usize| i32_at(d, 4 + 4 * i);
        let mut slot = make_effect_slot(EffectKind::Utility);
        if bus == 0 {
            stereo_shaper(d, &mut slot);
            head.valid = true;
            head.slot = Some(slot);
            return head;
        }
        if bus != param(6) || param(4) != 0 || param(5) != 0 {
            return head; // with delay/phase the difference is not a matrix: skip
        }
        let rl = param(0) as f64 / 12800.0;
        let l = param(1) as f64 / 12800.0;
        let r = param(2) as f64 / 12800.0;
        let lr = param(3) as f64 / 12800.0;
        slot.params[2] = utility_matrix_value(1.0 - l);
        slot.params[3] = utility_matrix_value(-rl);
        slot.params[5] = utility_matrix_value(1.0 - r);
        slot.params[4] = utility_matrix_value(-lr);
        head.valid = true;
        head.slot = Some(slot);
    }
    head
}

// FL plugins whose presets map to this built-in effect (for listing the preset folders).
pub fn fl_plugins_for_effect(kind: EffectKind) -> Vec<&'static str> {
    match kind {
        EffectKind::ParametricEq => vec!["Fruity Parametric EQ 2"],
        EffectKind::FruityLimiter => vec!["Fruity Limiter"],
        EffectKind::FruityCompressor => vec!["Fruity Compressor"],
        EffectKind::FruityWaveShaper => vec!["Fruity WaveShaper"],
        EffectKind::FruitySoftClipper => vec!["Fruity Soft Clipper"],
        EffectKind::FruityChorus => vec!["Fruity Chorus"],
        EffectKind::HyperChorus => vec!["Hyper Chorus"],
        EffectKind::VintageChorus => vec!["Vintage Chorus"],
        EffectKind::FruityPanOMatic => vec!["Fruity PanOMatic"],
        EffectKind::FruityBalance => vec!["Fruity Balance"],
        EffectKind::FruitySend => vec!["Fruity Send"],
        EffectKind::FruityBloodOverdrive => vec!["Fruity Blood Overdrive"],
        EffectKind::FruityFastDist => vec!["Fruity Fast Dist"],
        EffectKind::FruityFlangus => vec!["Fruity Flangus"],
        EffectKind::FruityFlanger => vec!["Fruity Flanger"],
        EffectKind::FruityPhaser => vec!["Fruity Phaser"],
        EffectKind::FruityFastLP => vec!["Fruity Fast LP"],
        EffectKind::FruityFreeFilter => vec!["Fruity Free Filter"],
        EffectKind::FruityFilter => vec!["Fruity Filter"],
        EffectKind::GrossBeat => vec!["Gross Beat"],
        EffectKind::Newtone => vec!["Newtone"],
        EffectKind::Newtime => vec!["Newtime"],
        EffectKind::FormulaController => vec!["Fruity Formula Controller"],
        EffectKind::Emphasizer => vec!["Emphasizer"],
        EffectKind::FlEmphasis => vec!["Emphasis"],
        EffectKind::FlFrequencyShifter => vec!["Frequency Shifter"],
        EffectKind::FlLowLifter => vec!["Low Lifter"],
        EffectKind::FlPhaseInverter => vec!["Fruity Phase Inverter"],
        EffectKind::FlCenter => vec!["Fruity Center"],
        EffectKind::FlBassBoost => vec!["Fruity Bass Boost"],
        EffectKind::Fl7BandEq => vec!["Fruity 7 Band EQ"],
        EffectKind::FlDelay1 => vec!["Fruity Delay"],
        EffectKind::WaveCandy => vec!["Wave Candy"],
        EffectKind::FruityMute2 => vec!["Fruity Mute 2"],
        EffectKind::BigClock => vec!["Fruity Big Clock"],
        EffectKind::Tuner => vec!["Tuner"],
        EffectKind::HtmlNotebook => vec!["Fruity HTML NoteBook"],
        EffectKind::Scratcher => vec!["Fruity Scratcher"],
        EffectKind::Transmitter => vec!["Transmitter"],
        EffectKind::Edison => vec!["Edison"],
        EffectKind::FlTransporter => vec!["Transporter"],
        EffectKind::Visualizer => vec!["ZGameEditor Visualizer"],
        EffectKind::XyController => vec!["Fruity X-Y Controller"],
        EffectKind::ControlSurface => vec!["Control Surface"],
        EffectKind::Limiter | EffectKind::Compressor => vec!["Fruity Limiter", "Fruity Compressor"],
        EffectKind::Reverb | EffectKind::Reeverb2 => vec!["Fruity Reeverb 2"],
        EffectKind::Reeverb1 => vec!["Fruity Reeverb"],
        EffectKind::LuxeVerb => vec!["LuxeVerb"],
        EffectKind::Maximus => vec!["Maximus"],
        EffectKind::Convolver => vec!["Fruity Convolver"],
        EffectKind::Delay => vec!["Fruity Delay 3", "Fruity Delay 2"],
        EffectKind::FruityDelay2 => vec!["Fruity Delay 2"],
        EffectKind::FruityDelay3 => vec!["Fruity Delay 3"],
        EffectKind::Utility | EffectKind::StereoShaper => vec!["Fruity Stereo Shaper"],
        EffectKind::StereoEnhancer => vec!["Fruity Stereo Enhancer"],
        EffectKind::TransientProcessor => vec!["Transient Processor"],
        EffectKind::Spreader => vec!["Spreader"],
        EffectKind::FruityDelayBank => vec!["Fruity Delay Bank"],
        EffectKind::FruityMultiband => vec!["Fruity Multiband Compressor"],
        EffectKind::Equo => vec!["EQUO"],
        EffectKind::Hardcore => vec!["Hardcore"],
        EffectKind::Distructor => vec!["Distructor"],
        EffectKind::FlPitchShifter => vec!["Pitch Shifter"],
        EffectKind::MultibandDelay => vec!["Multiband Delay"],
        EffectKind::Vocoder => vec!["Fruity Vocoder"],
        EffectKind::Vocodex => vec!["Vocodex"],
        EffectKind::LovePhilter => vec!["Fruity Love Philter"],
        EffectKind::Squeeze => vec!["Fruity Squeeze"],
        EffectKind::VintagePhaser => vec!["Vintage Phaser"],
        EffectKind::PeakController => vec!["Fruity Peak Controller"],
        EffectKind::Effector => vec!["Effector"],
        EffectKind::FrequencySplitter => vec!["Frequency Splitter"],
        _ => vec![],
    }
}

// FL's mode-0 pan law as a 2×2 matrix (outL = ll·inL + rl·inR, outR = lr·inL + rr·inR), unit volume
pub fn fl_pan_matrix(pan: f64, ll: &mut f32, rl: &mut f32, lr: &mut f32, rr: &mut f32) {
    let angle = (1.0 + pan) * std::f64::consts::PI / 4.0;
    let gl = std::f64::consts::SQRT_2 * angle.cos();
    let gr = std::f64::consts::SQRT_2 * angle.sin();
    *ll = gl as f32;
    *rr = gr as f32;
    *rl = 0.0;
    *lr = 0.0;
    if pan < 0.0 {
        let f = 1.0 - gr;
        *ll = (gl * (1.0 - f / 2.0)) as f32;
        *rl = (gl * f / 2.0) as f32;
    } else if pan > 0.0 {
        let f = 1.0 - gl;
        *rr = (gr * (1.0 - f / 2.0)) as f32;
        *lr = (gr * f / 2.0) as f32;
    }
}

fn scurve11(x: f64) -> f64 {
    (if x < 0.0 { -1.0 } else { 1.0 }) * (11.0f64.powf(x.abs()) - 1.0) / 10.0
}

#[derive(Clone, Debug, Default)]
struct PhilterBand {
    kind: peq::BandType,
    hz: f64,
    q: f64,
    gain_db: f64,
    stages: i32,
    ok: bool,
    stage_hz: Vec<f64>,
}

fn philter_band(u: &crate::flsynths::LovePhilterUnit, c: f64, r: f64) -> PhilterBand {
    let mut b = PhilterBand { hz: 1000.0, q: 0.707, ..Default::default() };
    let c = c.clamp(0.0, 1.0);
    let r = r.clamp(0.0, 1.0);
    let mode = u.mode.clamp(0, 5);
    if mode == 0 {
        return b; // the unit does not filter
    }
    b.stages = if mode == 4 { 2 } else if mode == 5 { 3 } else { mode };
    let lp_q = |rr: f64| 0.1 + 0.02495 * (2001.0f64.powf(rr) - 1.0);
    let low_gain = scurve11(u.params[3].clamp(0, 128) as f64 / 128.0);
    let band_gain = scurve11(u.params[4].clamp(0, 128) as f64 / 128.0);
    let high_gain = scurve11(u.params[5].clamp(0, 128) as f64 / 128.0);
    let mut x = 0.0;
    let hz_of: Option<fn(f64) -> f64>;

    match u.kind {
        0 => {
            // Chamberlin SVF: fc = (x + 0.005)·44100/π; output = L·LP + B·BP + H·HP
            x = (51.0f64.powf(c) - 1.0) * 0.0159;
            hz_of = Some(|v| (v + 0.005) * 44100.0 / std::f64::consts::PI);
            b.hz = hz_of.unwrap()(x);
            let mut dd = if r <= 0.0 { 1.0 } else if r >= 1.0 { 0.2 } else { 1.0 - 0.9 * r };
            if u.alt {
                dd *= dd;
            }
            b.q = 1.0 / dd.max(0.05);
            let l = low_gain.abs() > 1e-6;
            let bp = band_gain.abs() > 1e-6;
            let h = high_gain.abs() > 1e-6;
            if l && !bp && !h {
                b.kind = peq::BandType::HighCut;
                b.gain_db = 20.0 * low_gain.abs().log10();
            } else if h && !l && !bp {
                b.kind = peq::BandType::LowCut;
                b.gain_db = 20.0 * high_gain.abs().log10();
            } else if bp && !l && !h {
                b.kind = peq::BandType::BandPass;
                b.gain_db = 20.0 * band_gain.abs().log10();
            } else if l && h && !bp && (low_gain - high_gain).abs() < 1e-6 {
                b.kind = peq::BandType::Notch;
                b.gain_db = 20.0 * low_gain.abs().log10();
            } else {
                return b;
            }
            b.ok = true;
        }
        1 | 2 => {
            // Lime: ω = (x + 0.007)·π/2 -> fc = (x + 0.007)·44100/4
            x = ((76.0f64.powf(c) - 1.0) * 0.01324).min(1.6);
            hz_of = Some(|v| (v + 0.007) * 44100.0 / 4.0);
            b.hz = hz_of.unwrap()(x);
            b.q = 1001.0f64.powf(r).min(50.0);
            b.kind = if u.kind == 1 { peq::BandType::HighCut } else { peq::BandType::LowCut };
            b.ok = true;
        }
        3 => {
            // Vanilla LP: fc = (x + 0.003)·44100
            x = (1501.0f64.powf(c) - 1.0) * 0.000664667;
            hz_of = Some(|v| (v + 0.003) * 44100.0);
            b.hz = hz_of.unwrap()(x);
            b.q = lp_q(r);
            b.kind = peq::BandType::HighCut;
            b.ok = true;
        }
        6 | 8 | 9 | 10 => {
            // Vanilla 4…10 family: fc = (x + 0.0001)·44100
            x = ((1501.0f64.powf(c) - 1.0) * 0.00039993).min(1.0001);
            if u.kind == 6 {
                x = x.min(0.6001);
            }
            hz_of = Some(|v| (v + 0.0001) * 44100.0);
            b.hz = hz_of.unwrap()(x);
            if u.kind == 6 {
                b.kind = peq::BandType::LowCut;
                b.q = lp_q(r);
            } else if u.kind == 9 {
                b.kind = peq::BandType::Peak;
                b.q = 0.1 + 0.04995 * (2001.0f64.powf(1.0 - r) - 1.0);
                b.gain_db = 20.0 * low_gain.abs().max(1e-6).log10();
            } else {
                b.kind = if u.kind == 8 { peq::BandType::LowShelf } else { peq::BandType::HighShelf };
                b.q = 0.1 + 0.45 * (3.0f64.powf(1.0 - r) - 1.0);
                b.gain_db = 20.0 * low_gain.abs().max(1e-6).log10();
            }
            b.ok = true;
        }
        4 | 5 => {
            // Vanilla band-pass / band-reject: width in octaves
            x = ((1501.0f64.powf(c) - 1.0) * 0.00039993).min(1.0001);
            hz_of = Some(|v| (v + 0.0001) * 44100.0);
            b.hz = hz_of.unwrap()(x);
            let n = mode.max(1) as f64;
            let mut bw = 0.01 + 0.1199 * (101.0f64.powf(if u.alt { r * (c + 1.0) * 0.5 } else { r }) - 1.0);
            bw = if u.kind == 4 { bw * n } else { bw / n };
            let w = (2.0 * std::f64::consts::PI * b.hz / 44100.0).clamp(1e-4, 2.8495);
            b.q = (1.0 / (2.0 * (2.0f64.ln() / 2.0 * bw * w / w.sin()).sinh())).clamp(0.1, 18.0);
            b.kind = if u.kind == 4 { peq::BandType::BandPass } else { peq::BandType::Notch };
            b.ok = true;
            if b.stages > 1 {
                b.hz = b.hz.clamp(20.0, 20000.0);
                return b;
            }
        }
        7 => {
            // all-pass: only changes phase; alone in the unit, the magnitude is 1
            b.kind = peq::BandType::Off;
            b.ok = true;
            return b;
        }
        11 => {
            // Mango: 4 poles with feedback; the cutoff in Hz is inferred from the pole
            x = ((201.0f64.powf(c) - 1.0) * 0.01495).min(3.0);
            hz_of = Some(|v| {
                let w = ((v + 0.01) * 0.5).min(0.65);
                22050.0 * w * (1.873 * w * w * w + 0.4955 * w * w - 0.649 * w + 0.9988)
            });
            b.hz = hz_of.unwrap()(x);
            b.q = lp_q(r);
            b.kind = peq::BandType::HighCut;
            b.stages = (2 * b.stages).min(4);
            b.ok = true;
        }
        _ => return b,
    }
    if b.stages > 1 {
        b.q = b.q.powf(1.0 / b.stages as f64);
    }
    if (mode == 4 || mode == 5) && hz_of.is_some() {
        let e = if mode == 4 { 0.5 } else { 0.75 };
        let mut stage_x = x;
        for _ in 0..b.stages {
            b.stage_hz.push(hz_of.unwrap()(stage_x).clamp(20.0, 20000.0));
            stage_x = stage_x.max(0.0).powf(e);
        }
    }
    b.hz = b.hz.clamp(20.0, 20000.0);
    b
}

fn philter_slot(band: &PhilterBand, unit_gain: f64) -> EffectSlot {
    let mut slot = make_effect_slot(EffectKind::ParametricEq);
    for i in 0..peq::BANDS {
        slot.params[peq::param(i, 0)] = peq::type_value(peq::BandType::Off);
    }
    let mut output_db = 20.0 * unit_gain.max(1e-6).log10();
    if band.ok {
        let cut = band.kind == peq::BandType::HighCut || band.kind == peq::BandType::LowCut;
        let alternate = !band.stage_hz.is_empty();
        let copies = if cut && !alternate { 1 } else { (band.stages as usize).min(peq::BANDS) };
        for i in 0..copies {
            slot.params[peq::param(i, 0)] = peq::type_value(band.kind);
            slot.params[peq::param(i, 1)] = peq::hz_value(if alternate { band.stage_hz[i] } else { band.hz });
            slot.params[peq::param(i, 2)] = peq::gain_value(band.gain_db.clamp(-18.0, 18.0));
            slot.params[peq::param(i, 3)] = peq::q_value(band.q);
            slot.params[peq::SLOPE_PARAM + i] = peq::slope_value(if cut && !alternate { band.stages.clamp(1, 4) } else { 1 });
        }
        if cut {
            output_db += band.gain_db;
        }
    }
    slot.params[peq::OUTPUT_PARAM] = peq::gain_value(output_db.clamp(-18.0, 18.0));
    slot
}

#[derive(Clone, Debug, Default)]
pub struct LovePhilterLink {
    pub branch: i32,
    pub source: i32,
    pub target: i32,
    pub param: i32,
    pub curve: Vec<f32>,
}

pub type PhilterParamConverter = Box<dyn Fn(f32) -> f32>;

pub struct LovePhilterConversion {
    pub slots: Vec<EffectSlot>,
    pub param_map: Option<Box<dyn Fn(i32) -> Option<(usize, usize, PhilterParamConverter)>>>,
    pub notes: Vec<String>,
    pub links: Vec<LovePhilterLink>,
}

impl Default for LovePhilterConversion {
    fn default() -> Self {
        Self { slots: Vec::new(), param_map: None, notes: Vec::new(), links: Vec::new() }
    }
}

fn volume_factor(unit: &crate::flsynths::LovePhilterUnit, x: f64, y: f64) -> f64 {
    let a = &unit.articulators[1];
    let base = if a.base.is_finite() { a.base.clamp(0.0, 4.0) as f64 } else { 1.0 };
    (base * crate::flsynths::love_philter_map_at(&a.map_x, x) * crate::flsynths::love_philter_map_at(&a.map_y, y)).max(0.0)
}

fn maps_neutral(m: &crate::flsynths::LovePhilterMap) -> bool {
    m.points.iter().all(|p| (p.1 - 1.0).abs() < 1e-6)
}

fn unit_effects(
    unit: &crate::flsynths::LovePhilterUnit,
    master: f64,
    mod_x: f64,
    mod_y: f64,
    notes: &mut Vec<String>,
) -> Vec<EffectSlot> {
    let band = philter_band(unit, unit.params[1].clamp(0, 256) as f64 / 256.0, unit.params[2].clamp(0, 256) as f64 / 256.0);
    if unit.mode != 0 && !band.ok {
        notes.push(format!("Love Philter: filter type {} has no equivalent", unit.kind));
    }
    let gain = scurve11(unit.params[9].clamp(0, 160) as f64 / 128.0)
        * master
        * scurve11(unit.params[10].clamp(-160, 160) as f64 / 128.0).abs();
    let mut chain = vec![philter_slot(&band, gain)];
    let vol = &unit.articulators[1];
    if !maps_neutral(&vol.map_x) || !maps_neutral(&vol.map_y) || (vol.base - 1.0).abs() > 1e-6 {
        let mut utility = make_effect_slot(EffectKind::Utility);
        utility.params[0] = utility_gain_value(volume_factor(unit, mod_x, mod_y));
        chain.push(utility);
    }
    // pattern envelope on volume, in beats and looped
    if vol.pattern.on {
        let mut period = 0.0;
        for k in 1..vol.pattern.points.len() {
            period += vol.pattern.points[k].dt;
        }
        let mut gate_points: Vec<(f64, f64, f64)> = Vec::new();
        let depth = vol.env_depth.clamp(0.0, 1.0) as f64;
        let mut x = 0.0;
        for (k, pt) in vol.pattern.points.iter().enumerate() {
            let level = pt.y * depth;
            if k > 0 && pt.curve == 5 && !gate_points.is_empty() {
                let t = pt.tension as f64;
                let steps = 2 * ((0.001 * (1000001.0f64.powf(1.0 - 0.6 * t.abs()) - 1.0)).round() as i32 + 1);
                if steps <= 22 {
                    let from = gate_points.last().unwrap().1;
                    let eps = 1e-6 * pt.dt;
                    let value_at = |j: i32| -> f64 {
                        if (j % 2 == 0) == (t >= 0.0) { from } else { level }
                    };
                    if value_at(0) != from {
                        gate_points.push((x + eps, value_at(0), 0.5));
                    }
                    for j in 1..steps {
                        let at = x + pt.dt * j as f64 / steps as f64;
                        gate_points.push((at - eps, value_at(j - 1), 0.5));
                        gate_points.push((at, value_at(j), 0.5));
                    }
                    if value_at(steps - 1) != level {
                        gate_points.push((x + pt.dt - eps, value_at(steps - 1), 0.5));
                    }
                } else {
                    notes.push("Love Philter: pulse curve with too many cycles treated as simple".into());
                }
            } else if k > 0 && pt.curve != 0 {
                notes.push(format!("Love Philter: envelope curve of type {} treated as simple", pt.curve));
            }
            x += if k > 0 { pt.dt } else { 0.0 };
            gate_points.push((x, level, (pt.tension as f64 + 1.0) / 2.0));
        }
        if !vol.pattern.tempo || period <= 1e-6 || gate_points.len() > 12 || gate_points.is_empty() {
            notes.push("Love Philter: volume envelope outside the supported format".into());
        } else {
            let mut gate = make_effect_slot(EffectKind::RhythmGain);
            gate.params[0] = (period / 64.0).min(1.0) as f32;
            gate.params[1] = gate_points.len() as f32 / 12.0;
            for (k, &(gx, gy, gt)) in gate_points.iter().enumerate() {
                gate.params[2 + 3 * k] = clamp01(gx / period);
                gate.params[3 + 3 * k] = clamp01(gy);
                gate.params[4 + 3 * k] = clamp01(gt);
            }
            chain.push(gate);
        }
    }

    let pan = unit.params[8].clamp(-128, 128) as f64 / 128.0;
    let lfo = &unit.articulators[0].lfo;
    if lfo.on && !lfo.frozen && lfo.tempo {
        let mut auto_pan = make_effect_slot(EffectKind::AutoPan);
        let period = 625.0 / (10001.0f64.powf(lfo.speed.clamp(1, 65536) as f64 / 65536.0) - 1.0);
        let depth = (2.0 * lfo.amplitude as f64 * unit.articulators[0].lfo_depth as f64).clamp(-1.0, 1.0);
        auto_pan.params[0] = (period / 64.0).clamp(1e-4, 1.0) as f32;
        auto_pan.params[1] = clamp01(depth * 0.5 + 0.5);
        auto_pan.params[2] = (lfo.phase as f64 / 4294967296.0) as f32;
        auto_pan.params[3] = clamp01(pan * 0.5 + 0.5);
        auto_pan.params[5] = 1.0;
        auto_pan.params[6] = clamp01((lfo.tension.clamp(-128, 128) + 128) as f64 / 256.0);
        chain.push(auto_pan);
        if lfo.skew != 0 || lfo.width != 0 {
            notes.push("Love Philter: pan LFO shape approximated by a triangle".into());
        }
    } else if pan.abs() > 1e-3 {
        let (mut ll, mut rl, mut lr, mut rr) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        fl_pan_matrix(pan, &mut ll, &mut rl, &mut lr, &mut rr);
        let mut utility = make_effect_slot(EffectKind::Utility);
        utility.params[2] = utility_matrix_value(ll as f64);
        utility.params[3] = utility_matrix_value(rl as f64);
        utility.params[4] = utility_matrix_value(lr as f64);
        utility.params[5] = utility_matrix_value(rr as f64);
        chain.push(utility);
    }
    chain
}

fn modulate_unit(
    unit: &crate::flsynths::LovePhilterUnit,
    chain: &mut Vec<EffectSlot>,
    notes: &mut Vec<String>,
    mut record_link: impl FnMut(i32, i32, Vec<f32>),
) {
    let cut0 = unit.params[1].clamp(0, 256) as f64 / 256.0;
    let res0 = unit.params[2].clamp(0, 256) as f64 / 256.0;
    let mut modulate = |art: &crate::flsynths::LovePhilterArticulator, cutoff: bool, env_depth: f64| {
        if !(art.pattern.on || art.lfo.on) || chain.is_empty() || chain[0].kind != EffectKind::ParametricEq {
            return;
        }
        let mut add_link = |control: EffectSlot, value_of: &dyn Fn(f64) -> f64| {
            let mut curve = Vec::new();
            for i in 0..=32 {
                let v = value_of(i as f64 / 32.0).clamp(0.0, 1.0);
                let band = if cutoff { philter_band(unit, v, res0) } else { philter_band(unit, cut0, v) };
                curve.push(if cutoff { peq::hz_value(band.hz) } else { peq::q_value(band.q) });
            }
            record_link(chain.len() as i32, peq::param(0, if cutoff { 1 } else { 3 }) as i32, curve);
            chain.push(control);
        };
        let start = if cutoff { cut0 } else { res0 };
        let env = &art.pattern;
        let mut period = 0.0;
        for k in 1..env.points.len() {
            period += env.points[k].dt;
        }
        if env.on && env.tempo && period > 1e-6 && env.points.len() <= 12 {
            let mut control = make_effect_slot(EffectKind::RhythmGain);
            control.params[0] = (period / 64.0).min(1.0) as f32;
            control.params[1] = env.points.len() as f32 / 12.0;
            let mut x = 0.0;
            for (k, pt) in env.points.iter().enumerate() {
                if k > 0 {
                    x += pt.dt;
                }
                control.params[2 + 3 * k] = clamp01(x / period);
                control.params[3 + 3 * k] = clamp01(pt.y);
                control.params[4 + 3 * k] = clamp01((pt.tension as f64 + 1.0) / 2.0);
            }
            control.params[38] = 1.0;
            add_link(control, &|y| start + (y - 0.5) * env_depth);
        } else if env.on {
            notes.push(format!("Love Philter: {} envelope outside the supported format", if cutoff { "cutoff" } else { "resonance" }));
        }
        let lfo = &art.lfo;
        if lfo.on && lfo.tempo && !lfo.frozen {
            let mut control = make_effect_slot(EffectKind::AutoPan);
            let period = 625.0 / (10001.0f64.powf(lfo.speed.clamp(1, 65536) as f64 / 65536.0) - 1.0);
            control.params[0] = (period / 64.0).clamp(1e-4, 1.0) as f32;
            control.params[2] = (lfo.phase as f64 / 4294967296.0) as f32;
            control.params[4] = 1.0;
            let amount = lfo.amplitude as f64 * art.lfo_depth as f64;
            add_link(control, &|v| start + amount * (2.0 * v - 1.0));
        }
    };
    modulate(&unit.articulators[2], true, unit.params[0].clamp(-128, 128) as f64 / 128.0 * unit.articulators[2].env_depth as f64);
    modulate(&unit.articulators[3], false, unit.articulators[3].env_depth as f64);
}

pub fn love_philter_effects(state_bytes: &[u8]) -> Option<LovePhilterConversion> {
    let state = crate::flsynths::parse_love_philter(state_bytes)?;
    let master = scurve11(state.globals[0].clamp(0, 160) as f64 / 128.0);
    let mut active: Vec<usize> = Vec::new();
    for u in 0..8 {
        if state.units[u].enabled && (state.solo_unit < 0 || state.solo_unit == u as i32) {
            active.push(u);
        }
    }
    let mut out = LovePhilterConversion::default();
    let mod_x = state.mod_x.clamp(0, 1024) as f64 / 1024.0;
    let mod_y = state.mod_y.clamp(0, 1024) as f64 / 1024.0;

    for &u in &active {
        if u + 1 < 8 && state.units[u + 1].enabled && state.units[u].params[11] != 0 {
            out.notes.push("Love Philter: chained units (NEXT) play in parallel".into());
            break;
        }
    }

    if active.is_empty() {
        out.slots.push(philter_slot(&PhilterBand::default(), 0.0)); // no unit enabled: silent
        return Some(out);
    }

    if active.len() == 1 {
        let u = active[0];
        out.slots = unit_effects(&state.units[u], master, mod_x, mod_y, &mut out.notes);
        let mut links = std::mem::take(&mut out.links);
        modulate_unit(&state.units[u], &mut out.slots, &mut out.notes, |source, param, curve| {
            links.push(LovePhilterLink { branch: 0, source, target: 0, param, curve });
        });
        out.links = links;
        let unit = state.units[u].clone();
        let base = 8 + 44 * u as i32;
        let master_gain = master;
        let mod_slot: i32 = if out.slots.len() >= 2 && out.slots[1].kind == EffectKind::Utility && out.slots[1].params[1] == 0.5 {
            1
        } else {
            -1
        };
        out.param_map = Some(Box::new(move |k: i32| -> Option<(usize, usize, PhilterParamConverter)> {
            if (k == 6 || k == 7) && mod_slot >= 0 {
                let unit = unit.clone();
                return Some((
                    mod_slot as usize,
                    0,
                    Box::new(move |v: f32| {
                        utility_gain_value(if k == 6 { volume_factor(&unit, v as f64, mod_y) } else { volume_factor(&unit, mod_x, v as f64) })
                    }),
                ));
            }
            if k == base + 1 {
                let unit = unit.clone();
                return Some((
                    0,
                    peq::param(0, 1),
                    Box::new(move |v: f32| {
                        let b = philter_band(&unit, v as f64, unit.params[2].clamp(0, 256) as f64 / 256.0);
                        peq::hz_value(b.hz)
                    }),
                ));
            }
            if k == base + 2 {
                let unit = unit.clone();
                return Some((
                    0,
                    peq::param(0, 3),
                    Box::new(move |v: f32| {
                        let b = philter_band(&unit, unit.params[1].clamp(0, 256) as f64 / 256.0, v as f64);
                        peq::q_value(b.q)
                    }),
                ));
            }
            if k == base + 9 {
                return Some((
                    0,
                    peq::OUTPUT_PARAM,
                    Box::new(move |v: f32| {
                        let g = scurve11(160.0 * v as f64 / 128.0) * master_gain;
                        peq::gain_value((20.0 * g.max(1e-6).log10()).clamp(-18.0, 18.0))
                    }),
                ));
            }
            None
        }));
        return Some(out);
    }

    let mut container = make_effect_slot(EffectKind::Parallel);
    let mut links: Vec<LovePhilterLink> = Vec::new();
    for &u in &active {
        let mut chain = unit_effects(&state.units[u], master, mod_x, mod_y, &mut out.notes);
        let branch = container.branches.len() as i32;
        modulate_unit(&state.units[u], &mut chain, &mut out.notes, |source, param, curve| {
            links.push(LovePhilterLink { branch, source, target: 0, param, curve });
        });
        container.branches.push(EffectBranch { chain, gain: 1.0 });
    }
    out.links = links;
    out.slots.push(container);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peq_laws_roundtrip() {
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let hz = peq::hz(v);
            assert!((peq::hz_value(hz) - v).abs() < 1e-5);
            let q = peq::q(v);
            assert!((peq::q_value(q) - v).abs() < 1e-5);
        }
        assert_eq!(peq::gain_db(0.5), 0.0);
        assert_eq!(peq::gain_db(1.0), 18.0);
        assert_eq!(peq::type_name(peq::BandType::Peak), "Peak");
    }

    #[test]
    fn delay_time_picks_the_closest_division() {
        assert_eq!(delay_time_value(0.25), 0.0625);
        assert_eq!(delay_time_value(1.0), 0.4375);
        assert_eq!(delay_time_value(4.0), 0.9375);
    }

    #[test]
    fn plugin_table_is_case_insensitive() {
        assert_eq!(effect_for_fl_plugin("Fruity Parametric EQ 2"), Some(EffectKind::ParametricEq));
        assert_eq!(effect_for_fl_plugin("fruity delay 2"), Some(EffectKind::Delay));
        assert_eq!(effect_for_fl_plugin("No such plugin"), None);
        assert_eq!(canonical_fl_effect_name("fruity delay 2"), "Fruity Delay 2");
    }

    #[test]
    fn limiter_becomes_compressor_when_ceiling_is_open() {
        // ceiling, comp threshold and ratio high
        let mut d = vec![0u8; 4 + 18 * 4];
        let put = |d: &mut Vec<u8>, i: usize, v: i32| d[4 + 4 * i..8 + 4 * i].copy_from_slice(&v.to_le_bytes());
        put(&mut d, 2, 1000);
        put(&mut d, 8, 0);
        put(&mut d, 9, 1000);
        let mut slot = make_effect_slot(EffectKind::Limiter);
        assert!(limiter(&d, &mut slot, false));
        assert_eq!(slot.kind, EffectKind::Compressor);
    }

    #[test]
    fn reeverb2_approximation_needs_a_known_version() {
        let mut d = 10001i32.to_le_bytes().to_vec();
        d.extend(std::iter::repeat(0i32).take(15).flat_map(|v| v.to_le_bytes()));
        let mut slot = make_effect_slot(EffectKind::Reverb);
        assert!(reeverb2_approx(&d, &mut slot, 120.0));
        let mut bad = 999i32.to_le_bytes().to_vec();
        bad.extend(std::iter::repeat(0i32).take(15).flat_map(|v| v.to_le_bytes()));
        assert!(!reeverb2_approx(&bad, &mut slot, 120.0));
    }

    #[test]
    fn effector_reads_12_parameters() {
        let mut d = b"SSLF".to_vec();
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(b"10XF");
        d.extend(std::iter::repeat(0.0f32).take(64).flat_map(|v| v.to_le_bytes()));
        for i in 0..12 {
            d.extend_from_slice(&((i as f32) / 12.0).to_le_bytes());
        }
        let slot = effector(&d).unwrap();
        assert_eq!(slot.kind, EffectKind::Effector);
        assert_eq!(slot.params[0], 0.0);
        assert_eq!(slot.mix, 1.0);
    }

    #[test]
    fn soundgoodizer_roundtrip_helpers() {
        let state = [1i32.to_le_bytes(), 2i32.to_le_bytes(), 600i32.to_le_bytes()].concat();
        assert_eq!(parse_soundgoodizer(&state), Some((2, 600)));
        assert_eq!(soundgoodizer_preset_file(2), "c.dat");
        assert!(soundgoodizer_preset_path(&state).ends_with("c.dat"));
        let slot = soundgoodizer_approx_slot(2, 600);
        assert!(is_soundgoodizer_approx(&slot));
        assert_eq!(slot.branches[0].chain.len(), 2);
        let not = make_effect_slot(EffectKind::Parallel);
        assert!(!is_soundgoodizer_approx(&not));
    }

    #[test]
    fn squeeze_scales_to_its_maxima() {
        let mut d = 1i32.to_le_bytes().to_vec();
        for i in 0..12 {
            d.extend_from_slice(&(SQUEEZE_MAX[i] as i32).to_le_bytes());
        }
        let mut slot = make_effect_slot(EffectKind::Squeeze);
        assert!(squeeze(&d, &mut slot));
        assert_eq!(slot.params[0], 1.0);
        assert_eq!(slot.params[11], 1.0);
    }

    #[test]
    fn gross_beat_without_state_is_transparent() {
        let mut slot = make_effect_slot(EffectKind::VolumeGate);
        assert!(!gross_beat(&[], &mut slot));
        assert_eq!(slot.params[0], 1.0);
    }

    #[test]
    fn xy_controller_constant_output() {
        let mut d = vec![0u8; 44];
        d[4..8].copy_from_slice(&65536i32.to_le_bytes()); // X level
        d[8..12].copy_from_slice(&0i32.to_le_bytes()); // Y min
        d[12..16].copy_from_slice(&32768i32.to_le_bytes()); // Y max
        let v = controller_constant_output("Fruity X-Y Controller", &d, 0).unwrap();
        assert!((v - 0.5).abs() < 1e-6);
        assert_eq!(controller_constant_output("Fruity X-Y Controller", &d, 2), None);
        // effectFromFl wiring (XyController.cpp fromFl) + round-190pt param map
        let mut d2 = vec![0u8; 44];
        d2[4..8].copy_from_slice(&16384i32.to_le_bytes());
        let slot = effect_from_fl("Fruity X-Y Controller", &d2, 120.0).unwrap();
        assert_eq!(slot.kind, EffectKind::XyController);
        assert!((slot.params[0] - 0.25).abs() < 1e-4);
        assert_eq!(slot.state.as_slice(), d2.as_slice());
        assert!(effect_from_fl("Fruity X-Y Controller", &[], 120.0).is_none());
        let m = effect_param_from_fl("Fruity X-Y-Z Controller", 1).unwrap();
        assert_eq!(m.param, crate::xy::level(1) as i32);
        assert_eq!(m.convert.unwrap()(0.3), 0.3);
        assert!(effect_param_from_fl("Fruity X-Y-Z Controller", 3).is_none());
    }

    #[test]
    fn effect_param_maps_parametric_eq() {
        let m = effect_param_from_fl("Fruity Parametric EQ 2", 0).unwrap();
        assert_eq!(m.param, 2);
        assert_eq!(m.convert.unwrap()(0.5), peq::gain_value(0.0));
        assert!(effect_param_from_fl("Fruity Parametric EQ 2", 22).is_none());
    }

    #[test]
    fn patcher_branch_heads() {
        // a Stereo Shaper on bus 0 becomes a utility
        let mut d = vec![0u8; 4 + 8 * 4];
        d[4..8].copy_from_slice(&12800i32.to_le_bytes());
        let head = patcher_branch_head("Fruity Stereo Shaper", &d, 0);
        assert!(head.valid);
        assert_eq!(head.slot.unwrap().kind, EffectKind::Utility);
        // bus 0 of a Frequency Splitter is the summed parametric EQ
        let mut f = vec![0u8; 18 * 4];
        f[24..28].copy_from_slice(&1i32.to_le_bytes()); // three bands on
        let head = patcher_branch_head("Frequency Splitter", &f, 0);
        assert!(head.valid);
        assert_eq!(head.slot.unwrap().kind, EffectKind::ParametricEq);
    }

    #[test]
    fn pan_matrix_and_philter_bands() {
        let (mut ll, mut rl, mut lr, mut rr) = (0.0, 0.0, 0.0, 0.0);
        fl_pan_matrix(0.0, &mut ll, &mut rl, &mut lr, &mut rr);
        assert!((ll - 1.0).abs() < 1e-6 && (rr - 1.0).abs() < 1e-6 && rl == 0.0 && lr == 0.0);
        fl_pan_matrix(-1.0, &mut ll, &mut rl, &mut lr, &mut rr);
        assert!(ll > rr);

        let mut unit = crate::flsynths::LovePhilterUnit::default();
        assert!(!philter_band(&unit, 0.5, 0.5).ok); // mode 0 does not filter
        unit.mode = 1;
        unit.kind = 3; // Vanilla LP
        unit.params[3] = 128; // low gain
        let band = philter_band(&unit, 1.0, 0.0);
        assert!(band.ok);
        assert_eq!(band.kind, peq::BandType::HighCut);
        let slot = philter_slot(&band, 1.0);
        assert_eq!(slot.kind, EffectKind::ParametricEq);
        assert!(slot.params[peq::param(0, 0)] > 0.0);
    }

    #[test]
    fn love_philter_effects_end_to_end() {
        fn env0() -> Vec<u8> {
            vec![0u8; 32] // kind 0, version 0, no point, then the envelope's five words
        }
        let mut body = vec![0u8; 24]; // six globals
        body.extend_from_slice(&[0u8; 0x21]); // Mod X/Y, solo (all 0)
        body.push(0); // version >= 2: a byte
        body.extend_from_slice(&0i32.to_le_bytes());
        body.push(0); // version >= 6: no unit list
        let unit_start = body.len();
        body.extend_from_slice(&[0u8; 12 * 4]); // 12 unit parameters
        body.extend_from_slice(&1i32.to_le_bytes()); // mode 1 (one stage)
        body.extend_from_slice(&3i32.to_le_bytes()); // type 3
        body.push(0); // alt
        body.push(1); // enabled
        body.push(0); // waveshaper
        body.extend_from_slice(&env0()); // waveshaper curve
        body.push(0);
        for _ in 0..8 {
            body.extend_from_slice(&0i32.to_le_bytes()); // articulator version
            body.extend_from_slice(&1.0f32.to_le_bytes()); // base
            body.extend_from_slice(&0.0f32.to_le_bytes()); // env depth
            body.extend_from_slice(&0.0f32.to_le_bytes()); // lfo depth
            for _ in 0..10 {
                body.extend_from_slice(&env0());
                body.extend_from_slice(&[0u8; 16]);
            }
            body.extend_from_slice(&env0()); // LFO envelope
            body.extend_from_slice(&[0u8; 16]); // LFO knobs
            for _ in 0..3 {
                body.extend_from_slice(&env0()); // X, Y, envelope follower
            }
        }
        // all of unit 0's 12 parameters are 0: cutoff at the bottom, resonance 0
        body[unit_start + 4..unit_start + 8].copy_from_slice(&65536i32.to_le_bytes()); // cutoff
        for _ in 1..8 {
            body.extend_from_slice(&[0u8; 48 + 8 + 3 + 32 + 1 + 8 * (4 + 12 + 480 + 32 + 16 + 96)]);
        }
        body.push(0); // version >= 12
        let mut blob = 12u32.to_le_bytes().to_vec();
        blob.extend_from_slice(&lynx_formats::inflate::zlib_stored(&body));
        let state = crate::flsynths::parse_love_philter(&blob).unwrap();
        assert_eq!(state.units[0].mode, 1);
        assert!(state.units[0].enabled);
        assert_eq!(state.units[1].enabled, false);
        let conv = love_philter_effects(&blob).unwrap();
        assert_eq!(conv.slots[0].kind, EffectKind::ParametricEq);
        assert!(conv.param_map.is_some());
        let (slot, param, convert) = conv.param_map.as_ref().unwrap()(8 + 9).unwrap();
        assert_eq!(slot, 0);
        assert_eq!(param, peq::OUTPUT_PARAM);
        assert!(convert(0.5) >= 0.0);
        assert!(love_philter_effects(&[]).is_none());
    }

    #[test]
    fn effect_lists() {
        assert_eq!(fl_plugins_for_effect(EffectKind::GrossBeat), vec!["Gross Beat"]);
        assert!(fl_plugins_for_effect(EffectKind::ApexLimiter).is_empty());
    }

    #[test]
    fn effect_from_fl_maps_and_converts() {
        let slot = effect_from_fl("Fruity Balance", &[0u8; 8], 120.0).unwrap();
        assert_eq!(slot.kind, EffectKind::FruityBalance);
        let slot = effect_from_fl("Fruity Balance", &[], 120.0).unwrap();
        assert_eq!(slot.kind, EffectKind::Utility);
        assert!(effect_from_fl("No such plugin", &[], 120.0).is_none());
        let slot = effect_from_fl("Fruity Phase Inverter", &[], 120.0).unwrap();
        assert_eq!(slot.params[2], utility_matrix_value(-1.0));
        // Formula Controller (Feat133Tests): knobs as params, FL state kept in the slot
        let bytes = crate::formula::write_state(&crate::formula::State {
            a: 0.5,
            b: 1.0,
            formula: "a*b+c".to_string(),
            ..crate::formula::State::default()
        });
        let slot = effect_from_fl("Fruity Formula Controller", &bytes, 120.0).unwrap();
        assert_eq!(slot.kind, EffectKind::FormulaController);
        assert_eq!(slot.params[0], 0.5);
        assert_eq!(slot.params[1], 1.0);
        assert_eq!(slot.state.as_slice(), bytes.as_slice());
    }

    #[test]
    fn exact_maximus_soundgoodizer_distructor_and_limiter_comp() {
        // Soundgoodizer exact vs empty preset
        let sg_state = [3u8, 0, 0, 0, 2, 0, 0, 0, 0x78, 2, 0, 0];
        assert!(soundgoodizer_exact(&sg_state, &[]).is_none());

        // Valid Maximus v3 state: version 3, fixed block 0x1EE, then 8 curves
        // (C++ HarmlessFx.cpp makeMaximusPreset rejects < 0x1FE+12 bytes).
        let mut max_v3 = vec![0u8; 4 + 0x1EE];
        max_v3[0..4].copy_from_slice(&3i32.to_le_bytes());
        for _ in 0..8 {
            max_v3.extend_from_slice(&0i32.to_le_bytes()); // kind
            max_v3.extend_from_slice(&3i32.to_le_bytes()); // map version
            max_v3.extend_from_slice(&2i32.to_le_bytes()); // n points
            for (dx, y) in [(0.0f64, 0.0f64), (1.0, 0.5)] {
                max_v3.extend_from_slice(&dx.to_le_bytes());
                max_v3.extend_from_slice(&y.to_le_bytes());
                max_v3.extend_from_slice(&0.0f32.to_le_bytes());
                max_v3.extend_from_slice(&[0, 0, 0, 0]);
            }
            max_v3.extend_from_slice(&[0u8; 20]);
        }
        assert!(maximus_exact(&[3u8, 0, 0, 0]).is_none());
        let mx = maximus_exact(&max_v3).unwrap();
        assert_eq!(mx.kind, EffectKind::Maximus);
        let sgz = soundgoodizer_exact(&sg_state, &max_v3).unwrap();
        assert_eq!(sgz.kind, EffectKind::Maximus);
        let blob = fl_exact::maximusfx::unpack(sgz.state.as_slice()).unwrap();
        assert_eq!(blob.build, fl_exact::maximusfx::MaximusBuild::Soundgoodizer);
        assert_eq!(blob.mix, 632);

        // With data callback Soundgoodizer upgrades to Maximus
        let sgz_data = effect_from_fl_with_data("Soundgoodizer", &sg_state, 120.0, &|_| max_v3.clone()).unwrap();
        assert_eq!(sgz_data.kind, EffectKind::Maximus);

        // Distructor exact + param map
        let dist_state = distructor::serialize(&distructor::State::default());
        let dslot = effect_from_fl("Distructor", &dist_state, 120.0).unwrap();
        assert_eq!(dslot.kind, EffectKind::Distructor);
        let pmap = effect_param_from_fl("Distructor", 49 * 2 + 37).unwrap();
        assert_eq!(pmap.param, 3 * 2 + 1);
        assert!(effect_param_from_fl("Distructor", 10).is_none());

        // Fruity Limiter forced compressor
        let mut lim = vec![0u8; 4 + 28 * 4];
        lim[0..4].copy_from_slice(&1i32.to_le_bytes());
        let cslot = fruity_limiter_compressor(&lim).unwrap();
        assert_eq!(cslot.kind, EffectKind::Compressor);

        // Preset parser rejects empty/invalid bytes
        assert!(effect_from_fl_preset(&[], 120.0).is_none());
    }
}
