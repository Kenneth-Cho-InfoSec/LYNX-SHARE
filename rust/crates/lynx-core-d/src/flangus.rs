//! FL's Fruity Fast Dist, Fruity Flangus and Fruity Flanger front ends — the pure part of
//! `src/core/FlangusFastDist.{h,cpp}`: FL's saved states (Fast Dist and Flangus: raw controls
//! only, no version; Flanger: i32 version < 2, then twelve controls), the control ↔
//! slot-parameter laws, parameter names/texts, Fast Dist's level law and gains, and the FL
//! import. The audio engines (and Fast Dist's host waveshaper curve tables) stay in the DSP crates.
//!
//! Every parameter is FL's control over its range (value = (raw − min) / (max − min)).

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

/// FL's "L11" level law of a control (float steps, the exp in double; ln 11 as a float):
/// 1 at n = 1, else (exp(n · 2.39789534) − 1) · 0.1.
pub fn level_law(n: f32) -> f32 {
    if n == 1.0 {
        return 1.0;
    }
    ((((n * 2.39789534f32) as f64).exp() - 1.0) * (0.1f32 as f64)) as f32
}

/// FL's signed dB text: "-inf dB" at gain ≤ 0, else "%+.1f dB" of 20·log10(gain).
pub fn db_text(g: f64) -> String {
    if g <= 0.0 {
        "-inf dB".to_string()
    } else {
        format!("{:+.1} dB", 20.0 * g.log10())
    }
}

/// FL's signed control gain of a raw −128…128-style control: level_law(|raw|/128) with the
/// raw value's sign (0 at raw 0, both zeros included).
pub fn control_gain(raw: i32) -> f32 {
    let x = raw as f32 * 0.0078125f32;
    let g = level_law(x.abs());
    let b = x.to_bits();
    let sign = if (b << 1) == 0 {
        0
    } else if (b >> 31) != 0 {
        -1
    } else {
        1
    };
    g * sign as f32
}

// ================================================================================================ Fast Dist

pub mod fastdist {
    use super::*;

    pub const PARAMS: usize = 5;
    /// min…max per control: pre amp, threshold, type, mix, post.
    pub const RANGE: [(i32, i32); PARAMS] = [(64, 192), (1, 10), (0, 1), (0, 128), (0, 128)];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub pre: i32,
        pub threshold: i32,
        pub type_: i32,
        pub mix: i32,
        pub post: i32,
    }
    impl Default for State {
        fn default() -> Self {
            Self { pre: 128, threshold: 10, type_: 0, mix: 128, post: 128 }
        }
    }
    impl State {
        fn as_array(&self) -> [i32; PARAMS] {
            [self.pre, self.threshold, self.type_, self.mix, self.post]
        }
    }

    /// FL's saved state: five i32 in control order, no version.
    pub fn parse(d: &[u8]) -> Option<State> {
        if d.len() < 20 {
            return None;
        }
        Some(State {
            pre: i32_at(d, 0)?,
            threshold: i32_at(d, 4)?,
            type_: i32_at(d, 8)?,
            mix: i32_at(d, 12)?,
            post: i32_at(d, 16)?,
        })
    }
    pub fn to_params(s: &State, p: &mut [f32]) {
        for i in 0..PARAMS {
            p[i] = norm(s.as_array()[i], RANGE[i].0, RANGE[i].1);
        }
    }
    pub fn from_params(p: &[f32]) -> State {
        let a: Vec<i32> = (0..PARAMS).map(|i| raw_from(p[i], RANGE[i].0, RANGE[i].1)).collect();
        State { pre: a[0], threshold: a[1], type_: a[2], mix: a[3], post: a[4] }
    }
    pub fn param_name(param: i32) -> &'static str {
        const NAMES: [&str; PARAMS] = ["Pre amp", "Threshold", "Type", "Mix", "Post gain"];
        if (0..PARAMS as i32).contains(&param) {
            NAMES[param as usize]
        } else {
            ""
        }
    }
    pub fn param_text(param: i32, v: f32) -> String {
        match param {
            0 => db_text(level_law(raw_from(v, 64, 192) as f32 * 0.0078125f32) as f64),
            1 => format!("{}", raw_from(v, 1, 10)),
            2 => if raw_from(v, 0, 1) != 0 { "B".to_string() } else { "A".to_string() },
            3 => format!("{}%", (100.0 * raw_from(v, 0, 128) as f64 / 128.0).round() as i32),
            4 => db_text(level_law(raw_from(v, 0, 128) as f32 * 0.0078125f32) as f64),
            _ => String::new(),
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Gains {
        pub dry: f32,
        pub wet: f32,
        pub drive: f32,
    }
    /// FL's gain law: wet = mix·post, dry = (post − wet)·pre·post (post enters the dry path
    /// twice, as in FL), drive = pre — all through the level law.
    pub fn gains(s: &State) -> Gains {
        let pre = level_law(s.pre as f32 * 0.0078125f32);
        let post = level_law(s.post as f32 * 0.0078125f32);
        let mix = level_law(s.mix as f32 * 0.0078125f32);
        let wet = mix * post;
        Gains { dry: ((post - wet) * pre) * post, wet, drive: pre }
    }
}

// ================================================================================================ Flangus

pub mod flangus {
    use super::*;

    pub const PARAMS: usize = 8;
    pub const MAX_ORDER: i32 = 9;
    pub type State = [i32; PARAMS]; // order, depth, speed, delay, spread, cross, dry, wet (raw)
    pub const DEFAULTS: State = [4, 512, 768, 8, 128, -32, 96, 96];
    pub const RAW_MIN: State = [1, 0, 0, 0, 0, -128, -128, -128];
    pub const RAW_MAX: State = [9, 1024, 1024, 128, 128, 128, 128, 128];

    /// FL's saved state: eight i32 in control order, no version.
    pub fn parse(d: &[u8]) -> Option<State> {
        if d.len() < 32 {
            return None;
        }
        let mut s = [0; PARAMS];
        for i in 0..PARAMS {
            s[i] = i32_at(d, 4 * i)?;
        }
        Some(s)
    }
    pub fn to_params(s: &State, p: &mut [f32]) {
        for i in 0..PARAMS {
            p[i] = norm(s[i], RAW_MIN[i], RAW_MAX[i]);
        }
    }
    pub fn from_params(p: &[f32]) -> State {
        let mut s = [0; PARAMS];
        for i in 0..PARAMS {
            s[i] = raw_from(p[i], RAW_MIN[i], RAW_MAX[i]);
        }
        s
    }
    pub fn param_name(param: i32) -> &'static str {
        const NAMES: [&str; PARAMS] = ["Order", "Depth", "Speed", "Delay", "Spread", "Cross", "Dry", "Wet"];
        if (0..PARAMS as i32).contains(&param) {
            NAMES[param as usize]
        } else {
            ""
        }
    }
    pub fn param_text(param: i32, v: f32) -> String {
        let k = param.clamp(0, PARAMS as i32 - 1) as usize;
        let raw = raw_from(v, RAW_MIN[k], RAW_MAX[k]);
        match param {
            0 => format!("{raw}"),
            1 => format!("{:.1} ms", (11.0f64.powf(raw as f64 / 1024.0) - 1.0) * 109.25 / 44.1),
            3 => format!("{:.1} ms", (11.0f64.powf(raw as f64 / 128.0) - 1.0) * 441.0 / 44.1),
            6 | 7 => {
                let g = control_gain(raw);
                let sign = if g < 0.0 { "-" } else { "" };
                format!("{sign}{}", db_text((g as f64).abs()))
            }
            2 => format!("{}%", (100.0 * raw as f64 / 1024.0).round() as i32),
            _ => format!("{}%", (100.0 * raw as f64 / 128.0).round() as i32),
        }
    }
}

// ================================================================================================ Flanger

pub mod flanger {
    use super::*;

    pub const PARAMS: usize = 12;
    pub type State = [i32; PARAMS]; // raw controls, all from 0
    pub const DEFAULTS: State = [0, 2000, 2000, 118, 0, 0, 23, 0, 1024, 3500, 3000, 2500];
    pub const RAW_MAX: State = [1024, 5000, 5000, 360, 5000, 1024, 100, 1024, 1024, 5000, 5000, 5000];

    /// The plug-in's curve of a normalised control: ((k + 1)·v) / (k·v + 1) (in double, as f32).
    pub fn law(v: f32, k: f32) -> f32 {
        ((((k as f64) + 1.0) * (v as f64)) / ((k as f64 * v as f64) + 1.0)) as f32
    }

    /// FL's saved state: i32 version (FL writes 1; 2 and above are not read), then twelve i32.
    pub fn parse(d: &[u8]) -> Option<State> {
        if d.len() < 4 + 4 * PARAMS || i32_at(d, 0)? >= 2 {
            return None;
        }
        let mut s = [0; PARAMS];
        for i in 0..PARAMS {
            s[i] = i32_at(d, 4 + 4 * i)?;
        }
        Some(s)
    }
    pub fn to_params(s: &State, p: &mut [f32]) {
        for i in 0..PARAMS {
            p[i] = norm(s[i], 0, RAW_MAX[i]);
        }
    }
    pub fn from_params(p: &[f32]) -> State {
        let mut s = [0; PARAMS];
        for i in 0..PARAMS {
            s[i] = raw_from(p[i], 0, RAW_MAX[i]);
        }
        s
    }
    pub fn param_name(param: i32) -> &'static str {
        const NAMES: [&str; PARAMS] = [
            "Delay", "Depth", "Rate", "Phase", "Damp", "Shape", "Feed", "Invert feed", "Invert wet", "Dry", "Wet",
            "Cross",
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
        let x = raw as f32 / RAW_MAX[p] as f32;
        match param {
            0 | 1 => format!("{:.2} ms", law(x, -0.8) as f64 * 20.0),
            2 => format!("{:.3} Hz", law(x, -0.9) as f64 * 5.0),
            3 => format!("{raw}°"),
            7 | 8 => if x > 0.5 { "on".to_string() } else { "off".to_string() },
            _ => format!("{}%", (100.0 * x as f64).round() as i32),
        }
    }
}

// ================================================================================================ FL import

/// FL's import (REA_rodada55): Fast Dist / Flangus / Flanger on their exact kinds when the
/// state is readable (the caller keeps its approximations for unreadable states).
pub fn from_fl(plugin_name: &str, state: &[u8]) -> Option<EffectSlot> {
    if plugin_name == "Fruity Fast Dist" {
        let s = fastdist::parse(state)?;
        let mut slot = crate::fl_effects::make_effect_slot(EffectKind::FruityFastDist);
        fastdist::to_params(&s, &mut slot.params);
        return Some(slot);
    }
    if plugin_name == "Fruity Flangus" {
        let s = flangus::parse(state)?;
        let mut slot = crate::fl_effects::make_effect_slot(EffectKind::FruityFlangus);
        flangus::to_params(&s, &mut slot.params);
        return Some(slot);
    }
    if plugin_name == "Fruity Flanger" {
        let s = flanger::parse(state)?;
        let mut slot = crate::fl_effects::make_effect_slot(EffectKind::FruityFlanger);
        flanger::to_params(&s, &mut slot.params);
        return Some(slot);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use fastdist as fd;
    use flanger as flg;
    use flangus as fg;

    fn ints(words: &[i32]) -> Vec<u8> {
        let mut d = Vec::with_capacity(words.len() * 4);
        for w in words {
            d.extend_from_slice(&w.to_le_bytes());
        }
        d
    }

    #[test]
    fn fastdist_import_matches_fl_test() {
        // tests.cpp (fast_dist/flangus/flanger import): controls 192, 4, 1, 77, 97.
        let d: Vec<u8> = vec![192, 0, 0, 0, 4, 0, 0, 0, 1, 0, 0, 0, 77, 0, 0, 0, 97, 0, 0, 0];
        let slot = from_fl("Fruity Fast Dist", &d).unwrap();
        assert_eq!(slot.kind, EffectKind::FruityFastDist);
        assert_eq!(fd::from_params(&slot.params), fd::State { pre: 192, threshold: 4, type_: 1, mix: 77, post: 97 });
        // a short state keeps the approximation (tests.cpp)
        assert!(from_fl("Fruity Fast Dist", &vec![0u8; 8]).is_none());
        assert!(fd::parse(&ints(&[1, 2, 3, 4])).is_none());
        // defaults round-trip
        let mut p = [0.0f32; fd::PARAMS];
        fd::to_params(&fd::State::default(), &mut p);
        assert_eq!(fd::from_params(&p), fd::State::default());
        assert_eq!(p, [0.5, 1.0, 0.0, 1.0, 1.0]);
        assert_eq!(fd::param_name(0), "Pre amp");
        assert_eq!(fd::param_name(5), "");
    }

    #[test]
    fn flangus_import_matches_fl_test() {
        let v = [7, 300, 900, 40, 30, 100, -60, 128];
        let slot = from_fl("Fruity Flangus", &ints(&v)).unwrap();
        assert_eq!(slot.kind, EffectKind::FruityFlangus);
        assert_eq!(fg::from_params(&slot.params), v);
        assert!(from_fl("Fruity Flangus", &ints(&v[..4])).is_none());
        let mut p = [0.0f32; fg::PARAMS];
        fg::to_params(&fg::DEFAULTS, &mut p);
        assert_eq!(fg::from_params(&p), fg::DEFAULTS);
    }

    #[test]
    fn flanger_import_matches_fl_test() {
        let w = [1, 300, 4000, 4500, 90, 1000, 300, 99, 1024, 1024, 2000, 4000, 1000];
        let slot = from_fl("Fruity Flanger", &ints(&w)).unwrap();
        assert_eq!(slot.kind, EffectKind::FruityFlanger);
        assert_eq!(flg::from_params(&slot.params)[..], w[1..]);
        assert!(from_fl("Fruity Flanger", &ints(&[2, 300, 4000, 4500, 90, 1000, 300, 99, 1024, 1024, 2000, 4000, 1000])).is_none());
        let mut p = [0.0f32; flg::PARAMS];
        flg::to_params(&flg::DEFAULTS, &mut p);
        assert_eq!(flg::from_params(&p), flg::DEFAULTS);
    }

    #[test]
    fn level_law_and_gains() {
        assert_eq!(level_law(1.0), 1.0);
        assert_eq!(level_law(0.0), 0.0);
        assert!((level_law(0.5) - 0.2316).abs() < 0.001); // (exp(0.5·ln11)−1)/10 ≈ 0.23165
        // at full mix/post: wet = 1·1, dry = 0, drive = pre law
        let g = fd::gains(&fd::State::default());
        assert_eq!(g.wet, 1.0);
        assert_eq!(g.dry, 0.0);
        assert_eq!(g.drive, 1.0);
        // with no mix, dry carries pre·post²
        let g = fd::gains(&fd::State { pre: 128, threshold: 10, type_: 0, mix: 0, post: 64 });
        let post = level_law(0.5);
        assert_eq!(g.wet, 0.0);
        assert!((g.dry - post * post).abs() < 1e-6);
        assert_eq!(control_gain(0), 0.0);
        assert!((control_gain(128) - 1.0).abs() < 1e-7);
        assert!((control_gain(-128) + 1.0).abs() < 1e-7);
        assert_eq!(db_text(0.0), "-inf dB");
        assert_eq!(db_text(1.0), "+0.0 dB");
    }

    #[test]
    fn param_texts() {
        // Fast Dist
        assert_eq!(fd::param_text(0, 0.5), "+0.0 dB"); // pre 128 -> level 1
        assert_eq!(fd::param_text(1, 1.0), "10");
        assert_eq!(fd::param_text(1, 0.0), "1");
        assert_eq!(fd::param_text(2, 0.4), "A");
        assert_eq!(fd::param_text(2, 0.6), "B");
        assert_eq!(fd::param_text(3, 1.0), "100%");
        assert_eq!(fd::param_text(4, 0.0), "-inf dB");
        assert_eq!(fd::param_text(9, 0.5), "");
        // Flangus
        assert_eq!(fg::param_text(0, 1.0), "9");
        assert_eq!(fg::param_text(0, 0.0), "1");
        assert_eq!(fg::param_text(2, 1.0), "100%");
        assert_eq!(fg::param_text(6, 0.5), "-inf dB"); // raw 0 -> gain 0
        assert_eq!(fg::param_text(6, 1.0), "+0.0 dB"); // raw 128 -> gain 1
        assert_eq!(fg::param_text(6, 0.0), "-+0.0 dB"); // FL prefixes the sign to the ±-signed dB text
        // Flanger
        assert_eq!(flg::param_text(3, 0.5), "180°");
        assert_eq!(flg::param_text(7, 1.0), "on");
        assert_eq!(flg::param_text(7, 0.5), "off");
        assert_eq!(flg::param_text(9, 1.0), "100%");
        assert_eq!(flg::law(0.0, -0.8), 0.0);
        assert!((flg::law(1.0, -0.8) - 1.0).abs() < 1e-6);
    }
}
