//! FL's EQUO front end — the pure part of `src/core/EquoFx.{h,cpp}`: FL's saved state
//! (versions 3 and 4: per-band target values/modes, the 9 × 31 × 3 normalised band table,
//! the five knobs, oversampling, bandwidth, send track and the send-only/add-mode bytes),
//! the knob ↔ slot-parameter laws, the send-insert accessors and the parameter texts.
//! The slot keeps FL's own state bytes; the audio engine stays in the DSP crates.
//!
//! Slot parameters (`EffectKind::Equo`):
//!   [0] band shift (FL −12000…12000), [1] band mix (−128…128), [2] morph (0…7000),
//!   [3] motion smoothness (0…1024), [4] output volume (0…256): each (raw − min) / range;
//!   [5] bandwidth (80…500, (raw − 80) / 420), [6] 2× oversampling, [7] add mode,
//!   [8] send only (on ≥ 0.5).

use lynx_core::song::mixer::{EffectKind, EffectSlot};

pub const NUM_BANDS: usize = 31;
pub const NUM_TARGETS: usize = 3; // volume, panning, send
pub const NUM_BANKS: usize = 9; // bank 8 = master
pub const NUM_PARAMS: usize = 9;

/// The knob ranges (shift, mix, morph, smoothness, volume), min…max.
pub const KNOB_RANGE: [(i32, i32); 5] = [(-12000, 12000), (-128, 128), (0, 7000), (0, 1024), (0, 256)];
pub const BANDWIDTH_RANGE: (i32, i32) = (80, 500);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub value: f32,
    /// 0 = on (drawn banks), 1 = off, 2 = locked to `value`.
    pub mode: i32,
}
impl Default for Target {
    fn default() -> Self {
        Self { value: 1.0, mode: 0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub version: i32,
    pub target: [[Target; NUM_TARGETS]; NUM_BANDS],
    /// [bank][band][target], normalised 0…2.
    pub table: [f32; NUM_BANKS * NUM_BANDS * NUM_TARGETS],
    /// shift, mix, morph, smoothness, volume (raw).
    pub knob: [i32; 5],
    pub oversample: i32, // ×2^oversample around the whole EQ
    pub bandwidth: i32,  // percent of an octave (raw 80…500)
    /// The "send" levels' mixer insert minus 1 (−1 = none).
    pub send_track: i32,
    pub send_only: bool,
    pub add_mode: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 4,
            target: [[Target::default(); NUM_TARGETS]; NUM_BANDS],
            table: [0.0; NUM_BANKS * NUM_BANDS * NUM_TARGETS],
            knob: [0, 128, 0, 170, 128],
            oversample: 0,
            bandwidth: 150,
            send_track: -1,
            send_only: false,
            add_mode: false,
        }
    }
}

impl State {
    /// The table cell at (bank, band, target).
    pub fn cell(&self, bank: usize, band: usize, t: usize) -> f32 {
        self.table[(bank * NUM_BANDS + band) * NUM_TARGETS + t]
    }
    pub fn cell_mut(&mut self, bank: usize, band: usize, t: usize) -> &mut f32 {
        &mut self.table[(bank * NUM_BANDS + band) * NUM_TARGETS + t]
    }
}

fn i32_at(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}
fn f32_at(d: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

/// FL: min + lround(clamp(v) · (max − min)) — the multiply in float, as FL's.
fn raw_of(v: f32, range: (i32, i32)) -> i32 {
    range.0 + (v.clamp(0.0, 1.0) * (range.1 - range.0) as f32).round() as i32
}

/// FL's saved state (versions 3 and 4 are read; shorter states are not EQUO states).
pub fn parse(b: &[u8]) -> Option<State> {
    // 4 + targets(31·3·8) + table(0xD14) + knobs and options(0x14) + tail bytes(0x17)
    let body = 4 + NUM_BANDS * NUM_TARGETS * 8 + 0xD14 + 0x14 + 0x17;
    if b.len() < body {
        return None;
    }
    let version = i32_at(b, 0);
    if !(3..=4).contains(&version) {
        return None;
    }
    let mut s = State { version, ..State::default() };
    let mut o = 4usize;
    for band in s.target.iter_mut() {
        for t in band.iter_mut() {
            t.value = f32_at(b, o);
            t.mode = i32_at(b, o + 4);
            o += 8;
        }
    }
    for v in s.table.iter_mut() {
        *v = f32_at(b, o);
        o += 4;
    }
    for k in s.knob.iter_mut() {
        *k = i32_at(b, o);
        o += 4;
    }
    s.oversample = i32_at(b, o);
    s.bandwidth = i32_at(b, o + 4);
    s.send_track = i32_at(b, o + 8);
    s.send_only = b[o + 20] != 0;
    s.add_mode = b[o + 21] != 0;
    Some(s)
}

/// Offset of the send-track i32 in FL's state.
pub const SEND_TRACK_AT: usize = 4 + NUM_BANDS * NUM_TARGETS * 8 + NUM_BANKS * NUM_BANDS * NUM_TARGETS * 4 + 5 * 4 + 8;

/// FL: the state's send track as a mixer insert (1…; 0 = none / not an EQUO state).
pub fn send_insert(state: &[u8]) -> i32 {
    match parse(state) {
        Some(s) if s.send_track >= 0 => s.send_track + 1,
        _ => 0,
    }
}

/// FL: write the send insert (insert − 1, or −1 for none) into `state`; false when the state
/// is not readable as EQUO (and then nothing is written).
pub fn set_send_insert(state: &mut [u8], insert: i32) -> bool {
    if parse(state).is_none() {
        return false;
    }
    let v = if insert > 0 { insert - 1 } else { -1 };
    state[SEND_TRACK_AT..SEND_TRACK_AT + 4].copy_from_slice(&v.to_le_bytes());
    true
}

/// FL: `toParams`.
pub fn to_params(s: &State, p: &mut [f32]) {
    for i in 0..5 {
        p[i] = (s.knob[i] - KNOB_RANGE[i].0) as f32 / (KNOB_RANGE[i].1 - KNOB_RANGE[i].0) as f32;
    }
    p[5] = (s.bandwidth - 80) as f32 / 420.0f32;
    p[6] = if s.oversample > 0 { 1.0 } else { 0.0 };
    p[7] = if s.add_mode { 1.0 } else { 0.0 };
    p[8] = if s.send_only { 1.0 } else { 0.0 };
}

/// FL: `applyParams` — the slot parameters back onto a state's knobs and options
/// (oversampling only ever toggles between off and ×2).
pub fn apply_params(p: &[f32], s: &mut State) {
    for i in 0..5 {
        s.knob[i] = raw_of(p[i], KNOB_RANGE[i]);
    }
    s.bandwidth = raw_of(p[5], BANDWIDTH_RANGE);
    let ovs = p[6] >= 0.5;
    if ovs != (s.oversample > 0) {
        s.oversample = if ovs { 1 } else { 0 };
    }
    s.add_mode = p[7] >= 0.5;
    s.send_only = p[8] >= 0.5;
}

/// FL: `paramText`.
pub fn param_text(param: i32, v: f32) -> String {
    if (0..5).contains(&param) {
        let raw = raw_of(v, KNOB_RANGE[param as usize]);
        return match param {
            0 => format!("{:+.2} bands", raw as f64 * 0.0025),
            1 => format!("{}%", (raw as f64 * 100.0 / 128.0).round() as i32),
            2 => format!("bank {:.2}", 1.0 + raw as f64 * 0.001),
            3 => format!("{}%", (raw as f64 * 100.0 / 1024.0).round() as i32),
            _ => {
                let x = raw as f32 * 0.0078125f32;
                let g = if x == 1.0f32 {
                    1.0
                } else {
                    (((x * 2.39789534f32) as f64).exp() - 1.0) * 0.1
                };
                if g <= 0.0 {
                    "-inf dB".to_string()
                } else {
                    format!("{:+.1} dB", 20.0 * g.log10())
                }
            }
        };
    }
    if param == 5 {
        return format!("{}%", raw_of(v, BANDWIDTH_RANGE));
    }
    if (6..=8).contains(&param) {
        return if v >= 0.5 { "on".to_string() } else { "off".to_string() };
    }
    String::new()
}

/// FL's import (REA_rodada61): "EQUO" on its exact kind, FL's own state bytes kept in the slot,
/// when the state is readable (the caller keeps its flat parametric EQ otherwise).
pub fn from_fl(plugin_name: &str, state: &[u8]) -> Option<EffectSlot> {
    if plugin_name != "EQUO" {
        return None;
    }
    let s = parse(state)?;
    let mut slot = crate::fl_effects::make_effect_slot(EffectKind::Equo);
    slot.state = lynx_core::cowvector::CowVector::from_vec(state.to_vec());
    to_params(&s, &mut slot.params);
    Some(slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FL's own test-state builder (tests.cpp `equoTestState`, REA_rodada61): an LCG curve set
    /// with knobs 1500, 90, 2600, 170, 150 and no send track.
    fn equo_test_state(ovs: i32, bw: i32, add: bool) -> Vec<u8> {
        let mut b: Vec<u8> = Vec::new();
        let mut seed: u32 = 12345;
        let mut rnd = move || {
            seed = ((seed as u64 * 1103515245u64 + 12345) & 0x7fff_ffff) as u32;
            (seed % 20001) as f32 / 10000.0
        };
        let put_i = |b: &mut Vec<u8>, v: i32| b.extend_from_slice(&v.to_le_bytes());
        let put_f = |b: &mut Vec<u8>, v: f32| b.extend_from_slice(&v.to_le_bytes());
        put_i(&mut b, 4);
        for k in 0..93 {
            let v = rnd();
            put_f(&mut b, v);
            put_i(&mut b, if k % 11 == 0 { 1 } else if k % 13 == 0 { 2 } else { 0 });
        }
        for bank in 0..9 {
            for _ in 0..93 {
                let v = rnd();
                put_f(&mut b, if bank == 8 { 0.75 + v * 0.25 } else { v });
            }
        }
        for v in [1500, 90, 2600, 170, 150, ovs, bw, -1, 0, 0] {
            put_i(&mut b, v);
        }
        b.push(0);
        b.push(if add { 1 } else { 0 });
        b.push(0);
        put_i(&mut b, 1);
        b
    }

    #[test]
    fn parse_reads_the_fl_test_state() {
        let plain = equo_test_state(0, 150, false);
        let s = parse(&plain).unwrap();
        assert_eq!(s.version, 4);
        assert_eq!(s.knob, [1500, 90, 2600, 170, 150]);
        assert_eq!(s.bandwidth, 150);
        assert_eq!(s.oversample, 0);
        assert_eq!(s.send_track, -1);
        assert!(!s.send_only && !s.add_mode);
        // target modes: the builder writes 1 at k%11==0, 2 at k%13==0 (1 wins at multiples of both)
        assert_eq!(s.target[0][0].mode, 1); // k = 0: k % 11 == 0
        assert_eq!(s.target[0][1].mode, 0); // k = 1
        assert_eq!(s.target[4][1].mode, 2); // k = 13: k % 13 == 0 (and not a multiple of 11)
        let s2 = parse(&equo_test_state(1, 300, true)).unwrap();
        assert_eq!(s2.oversample, 1);
        assert_eq!(s2.bandwidth, 300);
        assert!(s2.add_mode);
        assert!(!s2.send_only);
        // versions 3 reads, 2 and 5 do not; a truncated body does not
        let mut v3 = plain.clone();
        v3[0..4].copy_from_slice(&3i32.to_le_bytes());
        assert!(parse(&v3).is_some());
        let mut v2 = plain.clone();
        v2[0..4].copy_from_slice(&2i32.to_le_bytes());
        assert!(parse(&v2).is_none());
        let mut v5 = plain.clone();
        v5[0..4].copy_from_slice(&5i32.to_le_bytes());
        assert!(parse(&v5).is_none());
        // the builder's trailing word is past the body FL reads, so only a real truncation fails
        assert!(parse(&plain[..plain.len() - 1]).is_some());
        assert!(parse(&plain[..4138]).is_none());
        assert!(parse(&[]).is_none());
    }

    #[test]
    fn params_roundtrip_like_the_cpp_test() {
        // tests.cpp (equo_exact): import, then applyParams back onto the parsed state leaves
        // the knobs, bandwidth and oversampling unchanged.
        let plain = equo_test_state(0, 150, false);
        let orig = parse(&plain).unwrap();
        let mut p = [0.0f32; NUM_PARAMS];
        to_params(&orig, &mut p);
        let mut back = orig.clone();
        apply_params(&p, &mut back);
        assert_eq!(back.knob, orig.knob);
        assert_eq!(back.bandwidth, 150);
        assert_eq!(back.oversample, 0);
        // and the parameter values themselves
        assert!((p[0] - 13500.0 / 24000.0).abs() < 1e-7);
        assert!((p[1] - 218.0 / 256.0).abs() < 1e-7);
        assert!((p[4] - 150.0 / 256.0).abs() < 1e-7);
        assert!((p[5] - 70.0 / 420.0).abs() < 1e-7);
        // toggling oversampling through the params
        let mut on = orig.clone();
        let mut p2 = p;
        p2[6] = 1.0;
        apply_params(&p2, &mut on);
        assert_eq!(on.oversample, 1);
        let mut p3 = p2;
        p3[6] = 0.0;
        apply_params(&p3, &mut on);
        assert_eq!(on.oversample, 0);
    }

    #[test]
    fn send_insert_accessors() {
        let mut plain = equo_test_state(0, 150, false);
        assert_eq!(send_insert(&plain), 0); // sendTrack -1 = none
        assert!(set_send_insert(&mut plain, 5));
        assert_eq!(send_insert(&plain), 5);
        assert_eq!(parse(&plain).unwrap().send_track, 4);
        assert!(set_send_insert(&mut plain, 0));
        assert_eq!(send_insert(&plain), 0);
        assert_eq!(parse(&plain).unwrap().send_track, -1);
        // unreadable states: reads as none, writes refused
        assert_eq!(send_insert(&plain[..100]), 0);
        assert!(!set_send_insert(&mut plain[..100].to_vec(), 3));
    }

    #[test]
    fn param_texts() {
        assert_eq!(param_text(0, 0.5625), "+3.75 bands"); // raw 1500
        assert_eq!(param_text(0, 0.0), "-30.00 bands"); // raw -12000
        assert_eq!(param_text(1, 0.5), "0%"); // raw 0
        assert_eq!(param_text(1, 1.0), "100%"); // raw 128
        assert_eq!(param_text(2, 0.0), "bank 1.00");
        assert_eq!(param_text(2, 1.0), "bank 8.00"); // raw 7000 -> 1 + 7
        assert_eq!(param_text(3, 1.0), "100%");
        assert_eq!(param_text(4, 0.0), "-inf dB"); // g = 0
        assert_eq!(param_text(4, 0.5), "+0.0 dB"); // raw 128: x = 1, unity gain
        assert_eq!(param_text(5, 0.0), "80%");
        assert_eq!(param_text(5, 1.0), "500%");
        assert_eq!(param_text(6, 0.5), "on");
        assert_eq!(param_text(7, 0.49), "off");
        assert_eq!(param_text(8, 1.0), "on");
        assert_eq!(param_text(9, 0.5), "");
        assert_eq!(param_text(-1, 0.5), "");
    }

    #[test]
    fn from_fl_keeps_fl_state() {
        // tests.cpp (equo_exact): kind equo and slot.state == the FL bytes.
        let plain = equo_test_state(0, 150, false);
        let slot = from_fl("EQUO", &plain).unwrap();
        assert_eq!(slot.kind, EffectKind::Equo);
        assert_eq!(slot.state.as_slice(), plain.as_slice());
        assert!((slot.params[4] - 150.0 / 256.0).abs() < 1e-7);
        assert!(from_fl("equo", &plain).is_none()); // FL matches the spelling exactly
        assert!(from_fl("EQUO", &plain[..64]).is_none());
    }
}
