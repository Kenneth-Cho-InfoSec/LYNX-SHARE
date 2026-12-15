//! FL's Multiband Delay front end — the pure part of `src/core/MultibandDelayFx.{h,cpp}`:
//! FL's saved state (versions 1…7: the 396 engine parameters — 8 banks × (16 delays, 16 volumes,
//! 16 pans) at ×2^30 plus the 12 global controls — the editor's selected target/bank, the flag
//! bytes from version 4, and the per-band editor modes), its serialisation, the engine values,
//! the global slot-parameter laws and the parameter texts. The slot keeps FL's own state bytes;
//! the audio engine stays in the DSP crates.
//!
//! Slot parameters (`EffectKind::MultibandDelay`), the twelve globals as (raw − min) / range:
//!   [0] delay scale (−6000…6000)  [1] delay ×0.1 (0/1)  [2] feedback (0…6000)
//!   [3] smoothing time (0…6000)   [4] filter mode (0 gentle, 1 steep, 2 linear phase)
//!   [5] keep pitch (0/1)          [6] morph (0…7000)   [7] wet/dry mix (−128…128)
//!   [8] harmonic scale (0/1)      [9] weighted feedback (0/1)
//!   [10] high-pass frequency (1000…100000)  [11] wet saturation (0 comp, 1 saturate, 2 clip)

use lynx_core::song::mixer::{EffectKind, EffectSlot};

pub const NUM_BANDS: usize = 16;
pub const NUM_BANKS: usize = 8;
pub const NUM_ENGINE_PARAMS: usize = 396;
pub const NUM_GLOBALS: usize = 12;
pub const GLOBAL_RANGE: [(i32, i32); NUM_GLOBALS] = [
    (-6000, 6000),
    (0, 1),
    (0, 6000),
    (0, 6000),
    (0, 2),
    (0, 1),
    (0, 7000),
    (-128, 128),
    (0, 1),
    (0, 1),
    (1000, 100000),
    (0, 2),
];
/// A control's value when a state does not store it (FL's editor defaults).
pub const GLOBAL_DEFAULT: [i32; NUM_GLOBALS] = [0, 0, 0, 1500, 0, 0, 0, 128, 0, 0, 1000, 0];

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub version: i32,
    /// Bank cells (×2^30) then the 12 globals in their own ranges.
    pub raw: [i32; NUM_ENGINE_PARAMS],
    pub target_sel: i32,
    pub bank: i32,
    pub flag_a: u8,
    pub flag_b: u8,
    pub flag_c: u8,
    /// Per band and target (delay, volume, pan): editor mode, 0 = on.
    pub mode: [[i32; 3]; NUM_BANDS],
}

impl Default for State {
    fn default() -> Self {
        let mut raw = [0; NUM_ENGINE_PARAMS];
        for b in 0..NUM_BANKS {
            for k in 0..NUM_BANDS {
                raw[b * 48 + k] = 0;
                raw[b * 48 + 16 + k] = 1 << 30;
                raw[b * 48 + 32 + k] = 1 << 29;
            }
        }
        for g in 0..NUM_GLOBALS {
            raw[384 + g] = GLOBAL_DEFAULT[g];
        }
        Self {
            version: 7,
            raw,
            target_sel: 0,
            bank: 7,
            flag_a: 1,
            flag_b: 1,
            flag_c: 1,
            mode: [[0; 3]; NUM_BANDS],
        }
    }
}

fn i32_at(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

/// FL's saved state (versions 1…7 are read). Version 1 carries no parameter count (393 are
/// assumed); later versions carry their count. Missing tail bytes (flags/modes of the newer
/// versions) keep the defaults, and a state cut short inside the mode table still parses.
pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 {
        return None;
    }
    let mut s = State::default();
    let mut o = 0usize;
    let ver = i32_at(d, o);
    o += 4;
    if !(1..=7).contains(&ver) {
        return None;
    }
    let mut count: i32 = 393;
    if ver != 1 {
        if d.len() < 8 {
            return None;
        }
        count = i32_at(d, o);
        o += 4;
        if count < 1 {
            return None;
        }
    }
    if d.len() < o + 4 * count as usize + 8 {
        return None;
    }
    for i in 0..count {
        if i < NUM_ENGINE_PARAMS as i32 {
            s.raw[i as usize] = i32_at(d, o);
        }
        o += 4;
    }
    s.version = ver;
    s.target_sel = i32_at(d, o);
    s.bank = i32_at(d, o + 4);
    o += 8;
    if ver >= 4 {
        if d.len() < o + 1 {
            return None;
        }
        s.flag_a = d[o];
        o += 1;
        if ver > 4 && o < d.len() {
            s.flag_b = d[o];
            o += 1;
        }
        if ver > 5 && o < d.len() {
            s.flag_c = d[o];
            o += 1;
        }
        for band in s.mode.iter_mut() {
            for v in band.iter_mut() {
                if o + 4 > d.len() {
                    return Some(s);
                }
                *v = i32_at(d, o);
                o += 4;
            }
        }
    }
    Some(s)
}

/// FL: `serialize` — version 7, the full parameter count, flags and modes (1795 bytes).
pub fn serialize(s: &State) -> Vec<u8> {
    let mut d = Vec::with_capacity(1795);
    let put = |d: &mut Vec<u8>, v: i32| d.extend_from_slice(&v.to_le_bytes());
    put(&mut d, 7);
    put(&mut d, NUM_ENGINE_PARAMS as i32);
    for v in s.raw {
        put(&mut d, v);
    }
    put(&mut d, s.target_sel);
    put(&mut d, s.bank);
    d.push(s.flag_a);
    d.push(s.flag_b);
    d.push(s.flag_c);
    for band in s.mode {
        for v in band {
            put(&mut d, v);
        }
    }
    d
}

/// The value FL's front end hands the engine for parameter `i` after a state load: bank cells
/// raw / 2^30, with the selected bank's on-cells clamped to 0…2 (in raw / 2^29 units) and
/// re-rounded ties-to-even; globals (raw − min) / range clamped. Out of range reads 0.
pub fn engine_value(s: &State, i: i32) -> f32 {
    if !(0..NUM_ENGINE_PARAMS as i32).contains(&i) {
        return 0.0;
    }
    let raw = s.raw[i as usize];
    if i < 384 {
        let bank = (i / 48) as usize;
        let target = ((i % 48) / 16) as usize;
        let band = (i % 16) as usize;
        if bank as i32 == s.bank && s.mode[band][target] == 0 {
            let mut v = (raw as f64 / 536870912.0) as f32;
            v = if v < 0.0 {
                0.0
            } else if v > 2.0 {
                2.0
            } else {
                v
            };
            let r = (v as f64 * 536870912.0).round_ties_even();
            return (r / 1073741824.0) as f32;
        }
        return (raw as f64 / 1073741824.0) as f32;
    }
    let (lo, hi) = GLOBAL_RANGE[(i - 384) as usize];
    let v = ((raw - lo) as f64) * (1.0 / (hi - lo) as f64);
    v.clamp(0.0, 1.0) as f32
}

/// FL: `toParams` — clamp((raw − min) / range) in float.
pub fn to_params(s: &State, p: &mut [f32]) {
    for g in 0..NUM_GLOBALS {
        let (lo, hi) = GLOBAL_RANGE[g];
        p[g] = ((s.raw[384 + g] - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0);
    }
}

/// FL: min + lround(clamp(v) · range) — the multiply in float.
fn raw_of(v: f32, range: (i32, i32)) -> i32 {
    range.0 + (v.clamp(0.0, 1.0) * (range.1 - range.0) as f32).round() as i32
}

/// FL: `applyParams`.
pub fn apply_params(p: &[f32], s: &mut State) {
    for g in 0..NUM_GLOBALS {
        s.raw[384 + g] = raw_of(p[g], GLOBAL_RANGE[g]);
    }
}

/// FL: `paramText` over the twelve globals.
pub fn param_text(param: i32, v: f32) -> String {
    if !(0..NUM_GLOBALS as i32).contains(&param) {
        return String::new();
    }
    let g = param as usize;
    let raw = raw_of(v, GLOBAL_RANGE[g]);
    match param {
        0 => format!("{:+.1}%", raw as f64 / 60.0),
        1 | 5 | 8 | 9 => {
            if raw != 0 {
                "on".to_string()
            } else {
                "off".to_string()
            }
        }
        2 => format!("{:.1}%", raw as f64 * 95.0 / 6000.0),
        3 => format!("{:.0} ms", raw as f64 / 6.0),
        4 => match raw {
            0 => "gentle".to_string(),
            1 => "steep".to_string(),
            _ => "linear phase".to_string(),
        },
        6 => format!("bank {:.2}", 1.0 + raw as f64 * 0.001),
        7 => format!("{}% wet", ((raw + 128) as f64 * 100.0 / 256.0).round() as i32),
        10 => {
            let x = (raw - 1000) as f64 / 99000.0;
            format!("{:.0} Hz", 10.0 * (10.0f64).powf(2.0 * x))
        }
        11 => match raw {
            0 => "comp".to_string(),
            1 => "saturate".to_string(),
            _ => "clip".to_string(),
        },
        _ => String::new(),
    }
}

/// FL's import (REA_rodada71): "Multiband Delay" on its exact kind, FL's own state bytes kept
/// in the slot, when the state is readable (the caller keeps its generic delay otherwise).
pub fn from_fl(plugin_name: &str, state: &[u8]) -> Option<EffectSlot> {
    if plugin_name != "Multiband Delay" {
        return None;
    }
    let s = parse(state)?;
    let mut slot = crate::fl_effects::make_effect_slot(EffectKind::MultibandDelay);
    slot.state = lynx_core::cowvector::CowVector::from_vec(state.to_vec());
    to_params(&s, &mut slot.params);
    Some(slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FL's test-state builder (tests.cpp `multibandDelayTestState`, REA_rodada71).
    fn test_state(globals: [i32; 12], seed: u64) -> Vec<u8> {
        let mut b = Vec::new();
        let put = |b: &mut Vec<u8>, v: i32| b.extend_from_slice(&v.to_le_bytes());
        put(&mut b, 7);
        put(&mut b, 396);
        let mut s = seed;
        for _ in 0..384 {
            s = (s.wrapping_mul(1103515245).wrapping_add(12345)) & 0x7fff_ffff;
            let cell = (((s % 100001) as u32).wrapping_mul(1u32 << 30) / 100000) as i32;
            put(&mut b, cell);
        }
        for v in globals {
            put(&mut b, v);
        }
        put(&mut b, 0);
        put(&mut b, 3);
        for v in [1u8, 1, 0] {
            b.push(v);
        }
        b.extend(std::iter::repeat(0u8).take(192));
        b
    }

    #[test]
    fn parse_serialize_roundtrip_like_the_cpp_test() {
        // tests.cpp (multiband_delay_exact): parse, serialise, parse — the raw parameters survive,
        // and toParams/applyParams round-trip the globals.
        let st = test_state([2000, 0, 3000, 600, 1, 1, 3500, 64, 0, 1, 30000, 0], 777);
        assert_eq!(st.len(), 1795);
        let s = parse(&st).unwrap();
        assert_eq!(s.version, 7);
        assert_eq!(s.bank, 3);
        assert_eq!(s.raw[384..396], [2000, 0, 3000, 600, 1, 1, 3500, 64, 0, 1, 30000, 0]);
        assert_eq!(serialize(&s), st);
        assert_eq!(parse(&serialize(&s)).unwrap().raw, s.raw);
        let mut p = [0.0f32; NUM_GLOBALS];
        to_params(&s, &mut p);
        let mut back = s.clone();
        apply_params(&p, &mut back);
        assert_eq!(back.raw, s.raw);
        // tests.cpp: the mix global's engine value is (64 + 128) / 256
        assert_eq!(engine_value(&s, 384 + 7), 192.0 / 256.0);
        // importing keeps FL's bytes in the slot
        let slot = from_fl("Multiband Delay", &st).unwrap();
        assert_eq!(slot.kind, EffectKind::MultibandDelay);
        assert_eq!(slot.state.as_slice(), st.as_slice());
        assert!((slot.params[7] - 0.75).abs() < 1e-7);
    }

    #[test]
    fn defaults_match_the_editor_defaults() {
        let s = State::default();
        assert_eq!(s.version, 7);
        assert_eq!(s.bank, 7);
        assert_eq!(s.target_sel, 0);
        assert_eq!((s.flag_a, s.flag_b, s.flag_c), (1, 1, 1));
        for b in 0..NUM_BANKS {
            assert_eq!(s.raw[b * 48], 0);
            assert_eq!(s.raw[b * 48 + 16], 1 << 30);
            assert_eq!(s.raw[b * 48 + 32], 1 << 29);
        }
        assert_eq!(s.raw[384..396], GLOBAL_DEFAULT);
        assert!(s.mode.iter().all(|band| band.iter().all(|&m| m == 0)));
    }

    #[test]
    fn parse_versions_and_truncation() {
        assert!(parse(&[]).is_none());
        assert!(parse(&[0u8; 3]).is_none());
        // version 1: no count word, 393 parameters assumed, no flags/modes tail
        let mut v1 = Vec::new();
        v1.extend_from_slice(&1i32.to_le_bytes());
        for i in 0..393 {
            v1.extend_from_slice(&(i as i32).to_le_bytes());
        }
        v1.extend_from_slice(&5i32.to_le_bytes());
        v1.extend_from_slice(&2i32.to_le_bytes());
        let s = parse(&v1).unwrap();
        assert_eq!(s.version, 1);
        assert_eq!(s.raw[392], 392);
        assert_eq!(s.raw[393], GLOBAL_DEFAULT[9]); // past the stored count: the editor default
        assert_eq!((s.target_sel, s.bank), (5, 2));
        assert_eq!((s.flag_a, s.flag_b, s.flag_c), (1, 1, 1));
        // bad versions and a zero/negative count are not Multiband Delay states
        for ver in [0i32, 8] {
            let mut d = v1.clone();
            d[0..4].copy_from_slice(&ver.to_le_bytes());
            assert!(parse(&d).is_none(), "version {ver}");
        }
        let mut d = v1.clone();
        d[0] = 2; // version 2 expects a count word where v1 has raw 0
        assert!(parse(&d).is_none());
        // cut short inside the mode table (version ≥ 4): still parses, the rest default
        let st = test_state([0; 12], 1);
        let cut = &st[..st.len() - 100];
        let s = parse(cut).expect("a partial mode tail still parses");
        assert_eq!(s.raw[384], 0);
        // cut short before the parameters: unreadable
        assert!(parse(&st[..1000]).is_none());
    }

    #[test]
    fn engine_values() {
        let mut s = State::default();
        s.bank = 0;
        // selected bank, mode on: volumes pass through the 0…2 clamp and ties-to-even rounding
        s.raw[16] = 1 << 30; // volume cell of band 0, bank 0 -> 1.0
        assert_eq!(engine_value(&s, 16), 1.0);
        s.raw[16] = 3 << 29; // 3 in /2^29 units, clamped to 2 -> 1.0 of /2^30
        assert_eq!(engine_value(&s, 16), 1.0);
        s.raw[16] = 1 << 29; // 1 in /2^29 units -> 0.5 of /2^30
        assert_eq!(engine_value(&s, 16), 0.5);
        s.raw[16] = -(1 << 30);
        assert_eq!(engine_value(&s, 16), 0.0); // clamped at 0
        s.raw[16] = 1 << 31 - 1;
        assert_eq!(engine_value(&s, 16), 1.0); // clamped at 2 (/2^29) = 1 (/2^30)
        // a cell of another bank, or with its mode off, reads raw / 2^30 unclamped
        s.raw[16 + 48] = -(1 << 30);
        assert_eq!(engine_value(&s, 64), -1.0);
        s.mode[0][1] = 1;
        s.raw[16] = -(1 << 30);
        assert_eq!(engine_value(&s, 16), -1.0);
        // globals and out-of-range
        assert_eq!(engine_value(&s, 384 + 7), 1.0); // mix default 128 of −128…128
        assert_eq!(engine_value(&s, -1), 0.0);
        assert_eq!(engine_value(&s, 396), 0.0);
    }

    #[test]
    fn param_texts() {
        assert_eq!(param_text(0, 0.5), "+0.0%");
        assert_eq!(param_text(0, 1.0), "+100.0%"); // raw 6000 / 60
        assert_eq!(param_text(1, 0.0), "off");
        assert_eq!(param_text(1, 1.0), "on");
        assert_eq!(param_text(2, 1.0), "95.0%");
        assert_eq!(param_text(3, 1.0), "1000 ms"); // raw 6000 / 6
        assert_eq!(param_text(4, 0.0), "gentle");
        assert_eq!(param_text(4, 0.5), "steep");
        assert_eq!(param_text(4, 1.0), "linear phase");
        assert_eq!(param_text(6, 0.0), "bank 1.00");
        assert_eq!(param_text(6, 1.0), "bank 8.00");
        assert_eq!(param_text(7, 1.0), "100% wet");
        assert_eq!(param_text(7, 0.0), "0% wet");
        assert_eq!(param_text(10, 0.0), "10 Hz"); // raw 1000: x = 0
        assert_eq!(param_text(10, 1.0), "1000 Hz"); // raw 100000: x = 1
        assert_eq!(param_text(11, 0.0), "comp");
        assert_eq!(param_text(11, 0.5), "saturate");
        assert_eq!(param_text(11, 1.0), "clip");
        assert_eq!(param_text(12, 0.5), "");
        assert_eq!(param_text(-1, 0.5), "");
    }
}
