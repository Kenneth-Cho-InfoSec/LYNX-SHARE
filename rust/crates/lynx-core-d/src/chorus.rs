//! FL's chorus family front ends — the pure part of `src/core/ChorusFx.{h,cpp}`: Fruity Chorus,
//! Hyper Chorus and Vintage Chorus saved states, their control ↔ slot-parameter laws, parameter
//! names/texts, the FL import (`chorusFromFl`) and Hyper Chorus's slot-state instance numbering
//! helpers. The audio engines stay in the DSP crates.
//!
//! Every parameter is FL's control over its range (value = (raw − min) / (max − min), the
//! divide in float as FL's; `fromParams` rounds half away from zero in double).

use lynx_core::song::mixer::{EffectKind, EffectSlot};

fn i32_at(d: &[u8], at: usize) -> Option<i32> {
    if at + 4 > d.len() {
        return None;
    }
    Some(i32::from_le_bytes(d[at..at + 4].try_into().unwrap()))
}

/// FL: clamp((raw − lo) / (hi − lo), 0, 1) — float arithmetic.
fn norm(raw: i32, lo: i32, hi: i32) -> f32 {
    ((raw - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0)
}

/// FL: lo + lround(clamp(v01, 0, 1) · (hi − lo)) — the product in double.
fn raw_from(v01: f32, lo: i32, hi: i32) -> i32 {
    lo + ((v01 as f64).clamp(0.0, 1.0) * (hi - lo) as f64).round() as i32
}

/// FL's control value: (raw − min) · (1 / (max − min)) in double, clamped, as float.
pub fn fl_value(raw: i32, lo: i32, hi: i32) -> f32 {
    (((raw - lo) as f64) * (1.0 / (hi - lo) as f64)).clamp(0.0, 1.0) as f32
}

fn parse_range(d: &[u8], n: usize, reject: &dyn Fn(i32) -> bool) -> Option<Vec<i32>> {
    if d.len() < 4 + 4 * n || reject(i32_at(d, 0)?) {
        return None;
    }
    let mut s = Vec::with_capacity(n);
    for i in 0..n {
        s.push(i32_at(d, 4 + 4 * i)?);
    }
    Some(s)
}

fn to_params_range(s: &[i32], lo: &[i32], hi: &[i32], p: &mut [f32]) {
    for i in 0..s.len() {
        p[i] = norm(s[i], lo[i], hi[i]);
    }
}
fn from_params_range(p: &[f32], lo: &[i32], hi: &[i32]) -> Vec<i32> {
    (0..lo.len()).map(|i| raw_from(p[i], lo[i], hi[i])).collect()
}

// ================================================================================================ Fruity Chorus

pub mod fruity {
    use super::*;

    pub const PARAMS: usize = 12;
    pub type State = [i32; PARAMS];
    pub const DEFAULTS: State = [512, 2250, 341, 1500, 2500, 3500, 23, 0, 0, 0, 2500, 0];
    pub const RAW_MAX: State = [1024, 5000, 1024, 5000, 5000, 5000, 1024, 1024, 1024, 100, 5000, 1024];
    const ZERO: State = [0; PARAMS];

    /// FL's saved state: i32 version (FL writes 1; above 1 is not read), then twelve i32.
    pub fn parse(d: &[u8]) -> Option<State> {
        let v = parse_range(d, PARAMS, &|ver| ver > 1)?;
        let mut s = ZERO;
        s.copy_from_slice(&v);
        Some(s)
    }
    pub fn to_params(s: &State, p: &mut [f32]) {
        to_params_range(s, &ZERO, &RAW_MAX, p);
    }
    pub fn from_params(p: &[f32]) -> State {
        let mut s = ZERO;
        s.copy_from_slice(&from_params_range(p, &ZERO, &RAW_MAX));
        s
    }
    pub fn param_name(param: i32) -> &'static str {
        const NAMES: [&str; PARAMS] = [
            "Delay", "Depth", "Stereo", "LFO 1 freq", "LFO 2 freq", "LFO 3 freq", "LFO 1 wave", "LFO 2 wave",
            "LFO 3 wave", "Cross type", "Cross cutoff", "Wet only",
        ];
        if (0..PARAMS as i32).contains(&param) {
            NAMES[param as usize]
        } else {
            ""
        }
    }
    pub fn param_text(param: i32, value01: f32) -> String {
        let p = param.clamp(0, PARAMS as i32 - 1) as usize;
        let raw = raw_from(value01, 0, RAW_MAX[p]);
        let x = raw as f64 / RAW_MAX[p] as f64;
        match p {
            0 => format!("{:.2} ms", x * 29.95 + 0.05),
            1 => format!("{:.2} ms", x * 5.0 * 4.096 / 64.0 * 32766.0 / 512.0),
            3 | 4 | 5 => format!("{:.3} Hz", x * x * 5.0),
            6 | 7 | 8 => ["parabola", "sharp", "sine", "sharp sine"][((x * 3.0) as i32).clamp(0, 3) as usize].to_string(),
            9 => if x > 0.25 { "low".to_string() } else { "high".to_string() },
            10 => format!("{:.0} Hz", 440.0 * ((127.0 * x - 69.0) / 12.0).exp2()),
            11 => if x > 0.25 { "on".to_string() } else { "off".to_string() },
            _ => format!("{}%", (100.0 * x).round() as i32),
        }
    }
}

// ================================================================================================ Hyper Chorus

pub mod hyper {
    use super::*;

    pub const PARAMS: usize = 11;
    pub type State = [i32; PARAMS];
    pub const DEFAULTS: State = [400, 500, 400, 400, 300, 300, 0, 22000, 120, 500, 100];
    pub const RAW_MIN: State = [0, 0, 0, 0, 0, 0, 0, 7140, 120, 0, 0];
    pub const RAW_MAX: State = [1000, 1000, 1000, 1000, 1000, 1000, 1, 22000, 10900, 1000, 1000];

    /// FL's saved state: i32 version (FL writes 2; 3 and above are not read), eleven i32,
    /// then one i32 of the editor (no effect on the sound; not part of the state).
    pub fn parse(d: &[u8]) -> Option<State> {
        let v = parse_range(d, PARAMS, &|ver| ver >= 3)?;
        let mut s = [0; PARAMS];
        s.copy_from_slice(&v);
        Some(s)
    }
    pub fn to_params(s: &State, p: &mut [f32]) {
        to_params_range(s, &RAW_MIN, &RAW_MAX, p);
    }
    pub fn from_params(p: &[f32]) -> State {
        let mut s = [0; PARAMS];
        s.copy_from_slice(&from_params_range(p, &RAW_MIN, &RAW_MAX));
        s
    }
    pub fn param_name(param: i32) -> &'static str {
        const NAMES: [&str; PARAMS] = [
            "Delay", "Feedback", "Mod rate", "Mod amount", "Movement", "Movement speed", "ArachnaChor mode",
            "Low pass", "High pass", "Dry/wet", "LFO phase difference",
        ];
        if (0..PARAMS as i32).contains(&param) {
            NAMES[param as usize]
        } else {
            ""
        }
    }
    pub fn param_text(param: i32, value01: f32) -> String {
        let p = param.clamp(0, PARAMS as i32 - 1) as usize;
        let raw = raw_from(value01, RAW_MIN[p], RAW_MAX[p]);
        let x = (raw - RAW_MIN[p]) as f64 / (RAW_MAX[p] - RAW_MIN[p]) as f64;
        match p {
            6 => if x >= 0.5 { "on".to_string() } else { "off".to_string() },
            7 => format!("{:.0} Hz", 714.0 * (4.9454355 * x).exp2()),
            8 => {
                if x == 0.0 {
                    "off".to_string()
                } else {
                    format!("{:.0} Hz", 12.0 * (6.50515 * x).exp2())
                }
            }
            9 => format!("{:.1}% wet", x * 100.0),
            _ => format!("{:.1}", x * 100.0),
        }
    }

    /// The C runtime `rand()` step behind FL's instance phases: s · 214013 + 2531011.
    pub fn rand_step(s: u32) -> u32 {
        s.wrapping_mul(214013).wrapping_add(2531011)
    }
    /// `randState(calls)`: the rand state after `calls` calls from seed 1.
    pub fn rand_state(calls: i32) -> u32 {
        let mut s = 1u32;
        for _ in 0..calls {
            s = rand_step(s);
        }
        s
    }
    /// The Hyper Chorus instance number held in a slot's state (0 when it holds none):
    /// a 4-byte state holding the number, clamped to 0…1<<20.
    pub fn instance_of(slot_state: &[u8]) -> i32 {
        if slot_state.len() == 4 {
            i32_at(slot_state, 0).unwrap_or(0).clamp(0, 1 << 20)
        } else {
            0
        }
    }
    /// The slot state holding `instance`.
    pub fn instance_state(instance: i32) -> Vec<u8> {
        instance.to_le_bytes().to_vec()
    }
}

// ================================================================================================ Vintage Chorus

pub mod vintage {
    use super::*;

    pub const PARAMS: usize = 17;
    pub type State = [i32; PARAMS];
    pub const DEFAULTS: State = [0, 0, 49152, 0, 3000, 60, 3000, 3000, 0, 0, 0, 3000, 0, 3000, 0, 0, 0];
    pub const RAW_MIN: State = [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    pub const RAW_MAX: State = [2, 1, 245760, 1, 6000, 6000, 6000, 6000, 1, 1, 6000, 6000, 6000, 6000, 1, 1, 6000];

    /// FL's saved state: i32 version (FL writes 1; 2 and above are not read), seventeen i32.
    pub fn parse(d: &[u8]) -> Option<State> {
        let v = parse_range(d, PARAMS, &|ver| ver >= 2)?;
        let mut s = [0; PARAMS];
        s.copy_from_slice(&v);
        Some(s)
    }
    pub fn to_params(s: &State, p: &mut [f32]) {
        to_params_range(s, &RAW_MIN, &RAW_MAX, p);
    }
    pub fn from_params(p: &[f32]) -> State {
        let mut s = [0; PARAMS];
        s.copy_from_slice(&from_params_range(p, &RAW_MIN, &RAW_MAX));
        s
    }
    pub fn param_name(param: i32) -> &'static str {
        const NAMES: [&str; PARAMS] = [
            "Mode", "Link Chorus 1&2", "LFO speed", "LFO wave", "LFO L/R phase", "Delay time 1", "Delay time 2",
            "Wet/dry mix", "Mono input", "Wet polarity", "Feedback", "Wet HP freq", "Gain", "Hiss", "Noise gate",
            "LFO sync", "LFO start phase",
        ];
        if (0..PARAMS as i32).contains(&param) {
            NAMES[param as usize]
        } else {
            ""
        }
    }
    pub fn param_text(param: i32, value01: f32) -> String {
        let p = param.clamp(0, PARAMS as i32 - 1) as usize;
        let raw = raw_from(value01, RAW_MIN[p], RAW_MAX[p]);
        let x = (raw - RAW_MIN[p]) as f64 / (RAW_MAX[p] - RAW_MIN[p]) as f64;
        match p {
            0 => ["Chorus 1", "Chorus 2", "custom"][((x * 3.0 * 0.9999) as i32).clamp(0, 2) as usize].to_string(),
            1 | 8 | 14 | 15 => if x >= 0.5 { "on".to_string() } else { "off".to_string() },
            2 => format!("{:.2} Hz", x * x * 10.0),
            3 => if x >= 0.5 { "sine".to_string() } else { "triangle".to_string() },
            5 | 6 => format!("{:.2} ms", x * 9.8 + 0.2),
            7 => format!("{:.0}% wet", x * 100.0),
            9 => if x >= 0.5 { "inverted".to_string() } else { "normal".to_string() },
            11 => format!("{:.0} Hz", x * x * 160.0 + 10.0),
            12 => format!("{:.1} dB", x * 12.0),
            13 => {
                if x == 0.0 {
                    "off".to_string()
                } else {
                    format!("{:.1} dB", x * 50.0 - 90.0)
                }
            }
            _ => format!("{:.2}", x),
        }
    }
}

// ================================================================================================ FL import

/// FL: `chorusControls` — the number of FL controls each exact chorus maps one to one onto
/// its parameters (0 for other plug-ins).
pub fn controls(plugin_name: &str) -> usize {
    match plugin_name {
        "Fruity Chorus" => fruity::PARAMS,
        "Hyper Chorus" => hyper::PARAMS,
        "Vintage Chorus" => vintage::PARAMS,
        _ => 0,
    }
}

/// FL: `chorusFromFl` (REA_rodada59) — the exact chorus effect for an FL plug-in name and saved
/// state; None for other plug-ins and for states that cannot be read (the caller keeps its
/// generic chorus for those).
pub fn from_fl(plugin_name: &str, state: &[u8]) -> Option<EffectSlot> {
    if plugin_name == "Fruity Chorus" {
        let s = fruity::parse(state)?;
        let mut slot = crate::fl_effects::make_effect_slot(EffectKind::FruityChorus);
        fruity::to_params(&s, &mut slot.params);
        return Some(slot);
    }
    if plugin_name == "Hyper Chorus" {
        let s = hyper::parse(state)?;
        let mut slot = crate::fl_effects::make_effect_slot(EffectKind::HyperChorus);
        hyper::to_params(&s, &mut slot.params);
        return Some(slot);
    }
    if plugin_name == "Vintage Chorus" {
        let s = vintage::parse(state)?;
        let mut slot = crate::fl_effects::make_effect_slot(EffectKind::VintageChorus);
        vintage::to_params(&s, &mut slot.params);
        return Some(slot);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ints(words: &[i32]) -> Vec<u8> {
        let mut d = Vec::with_capacity(words.len() * 4);
        for w in words {
            d.extend_from_slice(&w.to_le_bytes());
        }
        d
    }

    #[test]
    fn fruity_chorus_import_matches_fl_test() {
        // tests.cpp (chorus_engines): the import's controls round-trip through the parameters.
        let st = ints(&[1, 36, 469, 1004, 2832, 293, 3500, 0, 428, 0, 0, 3887, 1024]);
        let slot = from_fl("Fruity Chorus", &st).unwrap();
        assert_eq!(slot.kind, EffectKind::FruityChorus);
        assert_eq!(fruity::from_params(&slot.params)[2], 1004);
        assert_eq!(fruity::param_text(11, 1.0), "on");
        assert_eq!(controls("Fruity Chorus"), 12);
        assert!(fruity::param_name(12).is_empty());
        assert_eq!(fruity::param_name(0), "Delay");
        assert_eq!(fruity::param_name(11), "Wet only");
        // a state FL does not read (version 2), or a truncated one, is not the exact chorus
        assert!(from_fl("Fruity Chorus", &ints(&[2, 512, 2250, 341, 1500, 2500, 3500, 23, 0, 0, 0, 2500, 0])).is_none());
        assert!(from_fl("Fruity Chorus", &ints(&[1, 0, 0, 0])).is_none());
        // defaults round-trip
        let mut p = [0.0f32; fruity::PARAMS];
        fruity::to_params(&fruity::DEFAULTS, &mut p);
        assert_eq!(fruity::from_params(&p), fruity::DEFAULTS);
    }

    #[test]
    fn hyper_chorus_import_and_instance_state() {
        // tests.cpp: the import's Dry/wet control (index 9) is 368 of 1000.
        let st = ints(&[2, 1000, 555, 0, 400, 300, 300, 0, 22000, 120, 368, 750, 0]);
        let slot = from_fl("Hyper Chorus", &st).unwrap();
        assert_eq!(slot.kind, EffectKind::HyperChorus);
        assert_eq!(hyper::from_params(&slot.params)[9], 368);
        assert_eq!(hyper::param_text(8, 0.0), "off");
        assert_eq!(controls("Hyper Chorus"), 11);
        assert!(from_fl("Hyper Chorus", &ints(&[3, 1000, 555, 0, 400, 300, 300, 0, 22000, 120, 368, 750, 0])).is_none());
        // instance numbering helpers (tests.cpp: the third slot in mixer order reads instance 2)
        assert_eq!(hyper::instance_of(&hyper::instance_state(2)), 2);
        assert_eq!(hyper::instance_of(&[]), 0);
        assert_eq!(hyper::instance_of(&ints(&[-5])), 0);
        assert_eq!(hyper::instance_of(&ints(&[99_000_000])), 1 << 20);
        // randState(1) is one MSVC rand() step from seed 1
        assert_eq!(hyper::rand_state(1), 1u32.wrapping_mul(214013).wrapping_add(2531011));
        assert_eq!(hyper::rand_state(0), 1);
        // defaults round-trip (the filter controls sit at their range ends)
        let mut p = [0.0f32; hyper::PARAMS];
        hyper::to_params(&hyper::DEFAULTS, &mut p);
        assert_eq!(hyper::from_params(&p), hyper::DEFAULTS);
    }

    #[test]
    fn vintage_chorus_import_matches_fl_test() {
        // tests.cpp: the LFO speed control (index 2) round-trips at 211046.
        let st = ints(&[1, 2, 0, 211046, 1, 2411, 960, 1985, 5121, 0, 1, 4420, 6000, 273, 0, 0, 0, 0]);
        let slot = from_fl("Vintage Chorus", &st).unwrap();
        assert_eq!(slot.kind, EffectKind::VintageChorus);
        assert_eq!(vintage::from_params(&slot.params)[2], 211046);
        assert_eq!(vintage::param_text(0, 0.0), "Chorus 1");
        assert_eq!(controls("Vintage Chorus"), 17);
        assert!(from_fl("Vintage Chorus", &ints(&[2, 2, 0, 211046, 1, 2411, 960, 1985, 5121, 0, 1, 4420, 6000, 273, 0, 0, 0, 0])).is_none());
        let mut p = [0.0f32; vintage::PARAMS];
        vintage::to_params(&vintage::DEFAULTS, &mut p);
        assert_eq!(vintage::from_params(&p), vintage::DEFAULTS);
    }

    #[test]
    fn param_texts() {
        // Fruity Chorus
        assert_eq!(fruity::param_text(0, 0.0), "0.05 ms");
        assert_eq!(fruity::param_text(9, 0.0), "high");
        assert_eq!(fruity::param_text(9, 1.0), "low");
        assert_eq!(fruity::param_text(11, 0.0), "off");
        assert_eq!(fruity::param_text(6, 0.0), "parabola");
        assert_eq!(fruity::param_text(6, 1.0), "sharp sine");
        assert_eq!(fruity::param_text(2, 0.5), "50%");
        assert_eq!(fruity::param_text(10, 0.54330708), "440 Hz"); // A4: (127x-69)/12 = 0
        // an out-of-range parameter clamps to the last control, as FL's text does
        assert_eq!(fruity::param_text(99, 1.0), "on");
        // Hyper Chorus
        assert_eq!(hyper::param_text(6, 1.0), "on");
        assert_eq!(hyper::param_text(6, 0.0), "off");
        assert_eq!(hyper::param_text(9, 0.5), "50.0% wet");
        assert_eq!(hyper::param_text(0, 0.5), "50.0");
        assert_eq!(hyper::param_text(7, 0.0), "714 Hz");
        // Vintage Chorus
        assert_eq!(vintage::param_text(0, 1.0), "custom");
        assert_eq!(vintage::param_text(0, 0.5), "Chorus 2");
        assert_eq!(vintage::param_text(3, 1.0), "sine");
        assert_eq!(vintage::param_text(3, 0.0), "triangle");
        assert_eq!(vintage::param_text(9, 1.0), "inverted");
        assert_eq!(vintage::param_text(13, 0.0), "off");
        assert_eq!(vintage::param_text(7, 0.5), "50% wet");
        assert_eq!(hyper::param_name(99), "");
        assert_eq!(vintage::param_name(16), "LFO start phase");
        assert_eq!(controls("Fruity Flanger"), 0);
        assert!(from_fl("Fruity Flanger", &ints(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])).is_none());
    }
}
