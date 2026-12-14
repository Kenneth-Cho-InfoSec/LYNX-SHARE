//! The saved-state offset decoders of the generator windows: where parameter `k` lives in a channel's
//! `pluginState`, and its name. Port of `gmsParamOffset`, `sawerParamOffset`, `beepMapParamOffset`,
//! `dx10Param`, `threeOscParam`, `granulizerParam`, `fruitKickParam`, `harmorParamOffset`,
//! `morphineParamOffset`, `miniSynthParamOffset`, `poizoneParamOffset`, `bassDrumParamOffset`,
//! `toxicParamOffset`, `keplerPanelOffset`, `ogunParam` / `ogunSetParam` and `sytrus::settingValue` /
//! `setSetting` (and the small state checks they use) from `src/core/*.cpp`.
//!
//! The parameter tables are data; the state checks are the C++ ones. Reading / writing the bytes is
//! [`param`] / [`set_param`] (raw i32 bits), [`param_f32`] / [`set_param_f32`] for the float states and
//! [`simsynth_param`] / [`simsynth_set_param`] for SimSynth's doubles. Sytrus and Ogun keep their state
//! zlib-packed, so they have no fixed byte offset in the channel state: [`sytrus_body_offset`] /
//! [`ogun_body_offset`] give the offset inside the inflated body, and [`sytrus_setting_value`] /
//! [`sytrus_set_setting`] / [`ogun_param`] / [`ogun_set_param`] do the inflate-edit-deflate round trip.

use lynx_core::song::channel::InstrumentKind;

/// One generator's decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoder {
    Sawer,
    Dx10,
    Gms,
    BeepMap,
    ThreeOsc,
    Granulizer,
    FruitKick,
    Harmor,
    Morphine,
    MiniSynth,
    PoiZone,
    BassDrum,
    Toxic,
    Kepler,
    SimSynth,
    Slayer,
    Plucked,
    FlKeys,
    Drumaxx,
    Sytrus,
    Ogun,
}

pub const SAWER_PARAM_COUNT: i32 = 96;
pub const GMS_PARAM_COUNT: i32 = 212;
pub const DX10_PARAM_COUNT: i32 = 22;
pub const BEEPMAP_SETTING_COUNT: i32 = 15;
pub const THREE_OSC_STATE_SIZE: usize = 0x60 + 364;
pub const GRANULIZER_STATE_SIZE: usize = 4 + 48 + 12 + 364;
pub const GRANULIZER_STATE_VERSION: i32 = 7;
pub const MORPHINE_PARAM_COUNT: i32 = 40;
pub const MINI_SYNTH_PARAM_COUNT: i32 = 43;
pub const POIZONE_PARAM_COUNT: i32 = 156;
pub const BASS_DRUM_PARAM_COUNT: i32 = 23;
pub const TOXIC_PARAM_COUNT: i32 = 340;
/// Toxic's parameters start here ("SSLF", size, tag, CC header, spectra).
pub const TOXIC_PARAMS_AT: usize = 8 + 4 + 0x40 + 8192;
pub const SIM_SYNTH_PARAM_COUNT: i32 = 45;
pub const SIM_SYNTH_STATE_SIZE: usize = 564;
pub const SLAYER_PARAM_COUNT: i32 = 29;
pub const PLUCKED_PARAM_COUNT: i32 = 5;
pub const FL_KEYS_PARAM_COUNT: i32 = 15;
pub const DRUMAXX_PARAM_COUNT: i32 = 720;
/// Harmor: per part 386 parameters, FL's numbering is A (0…385), B (386…771), global (772…824).
pub const HARMOR_PART_PARAMS: i32 = 386;
pub const HARMOR_GLOBAL_PARAMS: i32 = 59;
pub const HARMOR_FL_PARAM_COUNT: i32 = 825;

/// The (part, index) of FL's Harmor parameter `k` (part −1 = global); None outside 0…824.
pub fn harmor_fl_slot(k: i32) -> Option<(i32, i32)> {
    if (0..HARMOR_PART_PARAMS).contains(&k) {
        Some((0, k))
    } else if (HARMOR_PART_PARAMS..2 * HARMOR_PART_PARAMS).contains(&k) {
        Some((1, k - HARMOR_PART_PARAMS))
    } else if (2 * HARMOR_PART_PARAMS..HARMOR_FL_PARAM_COUNT).contains(&k) && k - 2 * HARMOR_PART_PARAMS < HARMOR_GLOBAL_PARAMS {
        Some((-1, k - 2 * HARMOR_PART_PARAMS))
    } else {
        None
    }
}

/// The decoder of a generator (None: its state layout is not in this crate).
pub fn decoder(kind: InstrumentKind) -> Option<Decoder> {
    match kind {
        InstrumentKind::Sawer => Some(Decoder::Sawer),
        InstrumentKind::Dx10 => Some(Decoder::Dx10),
        InstrumentKind::Gms => Some(Decoder::Gms),
        InstrumentKind::Beepmap => Some(Decoder::BeepMap),
        InstrumentKind::Threeosc => Some(Decoder::ThreeOsc),
        InstrumentKind::Granulizer => Some(Decoder::Granulizer),
        InstrumentKind::Fruitkick => Some(Decoder::FruitKick),
        InstrumentKind::Harmor => Some(Decoder::Harmor),
        InstrumentKind::Morphine => Some(Decoder::Morphine),
        InstrumentKind::Minisynth => Some(Decoder::MiniSynth),
        InstrumentKind::Poizone => Some(Decoder::PoiZone),
        InstrumentKind::Bassdrum => Some(Decoder::BassDrum),
        InstrumentKind::Toxic => Some(Decoder::Toxic),
        InstrumentKind::Kepler | InstrumentKind::KeplerExo => Some(Decoder::Kepler),
        InstrumentKind::Simsynth => Some(Decoder::SimSynth),
        InstrumentKind::Slayer => Some(Decoder::Slayer),
        InstrumentKind::Plucked => Some(Decoder::Plucked),
        InstrumentKind::Flkeys => Some(Decoder::FlKeys),
        InstrumentKind::Drumaxx => Some(Decoder::Drumaxx),
        InstrumentKind::Sytrus => Some(Decoder::Sytrus),
        InstrumentKind::Ogun | InstrumentKind::Autogun => Some(Decoder::Ogun),
        _ => None,
    }
}

/// The number of parameters the page lists.
pub fn param_count(kind: InstrumentKind) -> i32 {
    match decoder(kind) {
        Some(Decoder::Sawer) => SAWER_PARAM_COUNT,
        Some(Decoder::Dx10) => DX10_PARAM_COUNT,
        Some(Decoder::Gms) => GMS_PARAM_COUNT,
        Some(Decoder::BeepMap) => BEEPMAP_SETTING_COUNT,
        Some(Decoder::ThreeOsc) => 26,
        Some(Decoder::Granulizer) => 12,
        Some(Decoder::FruitKick) => 6,
        Some(Decoder::Harmor) => HARMOR_FL_PARAM_COUNT,
        Some(Decoder::Morphine) => MORPHINE_PARAM_COUNT,
        Some(Decoder::MiniSynth) => MINI_SYNTH_PARAM_COUNT,
        Some(Decoder::PoiZone) => POIZONE_PARAM_COUNT,
        Some(Decoder::BassDrum) => BASS_DRUM_PARAM_COUNT,
        Some(Decoder::Toxic) => TOXIC_PARAM_COUNT,
        // Kepler's panel count is the state's own `n`; 155 (0x9b) is the most a panel ever lists.
        Some(Decoder::Kepler) => 0x9b,
        Some(Decoder::SimSynth) => SIM_SYNTH_PARAM_COUNT,
        Some(Decoder::Slayer) => SLAYER_PARAM_COUNT,
        Some(Decoder::Plucked) => PLUCKED_PARAM_COUNT,
        Some(Decoder::FlKeys) => FL_KEYS_PARAM_COUNT,
        Some(Decoder::Drumaxx) => DRUMAXX_PARAM_COUNT,
        Some(Decoder::Sytrus) => (SYTRUS_MAIN_SETTINGS.len() + SYTRUS_MATRIX_CELLS) as i32,
        Some(Decoder::Ogun) => OGUN_PARAM_COUNT,
        None => 0,
    }
}

fn le32(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn i32_at(d: &[u8], at: usize) -> i32 {
    le32(d, at) as i32
}

/// "SSLF" + u32 n + preset; preset = tag "Syn4"|"Syn3" + 7 × 512 path slots + (Syn4: 3 × i32 UI)
/// + 212 × f32 + 512 name.
fn gms_param_base(s: &[u8]) -> Option<usize> {
    if s.len() < 8 || &s[..4] != b"SSLF" {
        return None;
    }
    let n = le32(s, 4) as usize;
    if s.len() < 8 + n {
        return None;
    }
    let b = &s[8..];
    let tag = if n >= 4 { le32(b, 0) } else { 0 };
    if tag != 0x5379_6E34 && tag != 0x5379_6E33 {
        return None;
    }
    let mut o = 4 + 7 * 512;
    if tag == 0x5379_6E34 {
        o += 12;
    }
    if n < o + 4 * GMS_PARAM_COUNT as usize {
        return None;
    }
    Some(8 + o)
}

/// "SSLF" + u32 size + "1rwS" (or the demo tag "DrwS") + 96 floats [+ the modulation block + name].
fn sawer_state_usable(s: &[u8]) -> bool {
    if s.len() < 12 + 4 * SAWER_PARAM_COUNT as usize || &s[..4] != b"SSLF" {
        return false;
    }
    let tag = le32(s, 8);
    if tag != 0x5377_7231 && tag != 0x5377_7244 {
        return false;
    }
    let size = le32(s, 4) as usize;
    !(size < 4 + 4 * SAWER_PARAM_COUNT as usize || size > s.len() - 8)
}

fn dx10_state_usable(d: &[u8]) -> bool {
    if d.len() < 4 + 4 * DX10_PARAM_COUNT as usize {
        return false;
    }
    let version = i32_at(d, 0); // any version below 3 (signed) except 0x7fffffff
    version != 0x7fffffff && version < 3
}

fn fruit_kick_state_usable(d: &[u8]) -> bool {
    let v = if d.len() >= 4 { i32_at(d, 0) } else { -1 };
    (v == 0 || v == 1) && d.len() >= 4 + 6 * 4
}

fn three_osc_state_usable(d: &[u8]) -> bool {
    d.len() >= THREE_OSC_STATE_SIZE && i32_at(d, 0) == 14
}

fn granulizer_state_usable(d: &[u8]) -> bool {
    d.len() == GRANULIZER_STATE_SIZE && i32_at(d, 0) == GRANULIZER_STATE_VERSION
}

fn f64_at(d: &[u8], at: usize) -> f64 {
    f64::from_le_bytes(d[at..at + 8].try_into().unwrap())
}

fn u32_at(d: &[u8], at: usize) -> u32 {
    le32(d, at)
}

/// Harmor's current layout: version + part mask, then per present part a u32 size + 386 i32 parameters
/// (+ order/misc/articulators the offset walk skips by size), then the global block. Returns
/// (part offsets, global offset); a part is None when the mask bit is clear.
/// shortcut: old-layout states need the host's upgrade first (the C++ upgrades, then parses current).
fn harmor_layout(s: &[u8]) -> Option<([Option<usize>; 2], usize)> {
    if s.len() < 8 {
        return None;
    }
    let mut v = u32_at(s, 0);
    if v > 0xffff {
        v >>= 16;
    }
    let mask = u32_at(s, 4);
    if (v as i32) < 16 || mask & 3 == 0 {
        return None;
    }
    let mut parts = [None, None];
    let mut o = 8usize;
    for part in 0..2 {
        if mask >> part & 1 == 0 {
            continue;
        }
        if o + 4 > s.len() {
            return None;
        }
        let sz = u32_at(s, o) as usize;
        let end = o + 4 + sz;
        if end > s.len() || sz < 4 * HARMOR_PART_PARAMS as usize + 0x30 + 0x4b {
            return None;
        }
        parts[part] = Some(o + 4);
        o = end;
    }
    if mask & 4 == 0 || o + 0xd4 + 0x18 + 0x3d > s.len() {
        return None;
    }
    Some((parts, o))
}

/// `harmorParamOffset`: part 0/1 parameter 0…385, or part −1 (global) 0…58 (53…58: the rack order).
pub fn harmor_param_offset(state: &[u8], part: i32, index: i32) -> Option<usize> {
    let (parts, global) = harmor_layout(state)?;
    if part < 0 {
        if !(0..HARMOR_GLOBAL_PARAMS).contains(&index) {
            return None;
        }
        return Some(global + 4 * index as usize);
    }
    if part > 1 || index < 0 || index >= HARMOR_PART_PARAMS {
        return None;
    }
    parts[part as usize].map(|b| b + 4 * index as usize)
}

/// Morphine's global block follows 4 generator blocks + the morph-line and morph-data blocks, each a
/// tagged block with a u32 size (`morphineParamOffset`); the walk needs only the sizes.
/// shortcut: the blocks' innards are not revalidated (the engine's parser does that).
fn morphine_global_base(s: &[u8]) -> Option<usize> {
    if s.len() < 8 || &s[..4] != b"SSLF" {
        return None;
    }
    let n = u32_at(s, 4) as usize;
    if s.len() < 8 + n || &s[8..12] != b"0roM" || &s[12..16] != b"0RPM" {
        return None;
    }
    let mut o = 8usize; // relative to the body at s[8..]
    let skip = |o: &mut usize| -> Option<()> {
        if 8 + *o + 4 > 8 + n {
            return None;
        }
        let sz = i32_at(s, 8 + *o);
        if sz < 0 {
            return None;
        }
        *o += 4 + sz as usize;
        (*o <= n).then_some(())
    };
    for _ in 0..6 {
        skip(&mut o)?;
    }
    if 8 + o + 4 > 8 + n {
        return None;
    }
    Some(o + 8 + 4) // == 8 (header) + o + 4 (this block's tag/size) .. A[0] sits 4 into the block body
}

/// MiniSynth's float array ("DATA" + "0rev" + floats), after the optional CcnK wrapper and preset name.
fn mini_synth_floats_at(s: &[u8]) -> Option<usize> {
    if s.len() < 8 || &s[..4] != b"SSLF" {
        return None;
    }
    let mut body = 8usize;
    if s.len() > body + 60 && &s[body..body + 4] == b"CcnK" && &s[body + 8..body + 12] == b"FPCh" {
        body += 60;
    }
    if s.len() < body + 0x16 {
        return None;
    }
    let name_len = (s[body + 0x14] as usize) | ((s[body + 0x15] as usize) << 8);
    let at = body + 0x16 + 2 * name_len;
    if at + 12 > s.len() || i32_at(s, at + 4) < 4 {
        return None;
    }
    Some(at + 12)
}

fn poizone_count(s: &[u8]) -> Option<usize> {
    if s.len() < 16 || &s[..4] != b"SSLF" {
        return None;
    }
    if ![0x5665_7234, 0x5665_7233, 0x5634_4445, 0x5633_4445].contains(&u32_at(s, 8)) {
        return None;
    }
    Some(((s.len() - 12) / 4).min(POIZONE_PARAM_COUNT as usize))
}

fn bass_drum_usable(s: &[u8]) -> bool {
    s.len() >= 0x50C + 4 * BASS_DRUM_PARAM_COUNT as usize
        && &s[..4] == b"SSLF"
        && matches!(u32_at(s, 8), 0x4b69_6b31 | 0x4b69_6b32)
}

fn toxic_usable(s: &[u8]) -> bool {
    s.len() >= TOXIC_PARAMS_AT + 4 * TOXIC_PARAM_COUNT as usize
        && &s[..4] == b"SSLF"
        && [&b"2iBT"[..], b"oiBT", b"DiBT"].contains(&&s[8..12])
}

fn simsynth_usable(s: &[u8]) -> bool {
    s.len() >= SIM_SYNTH_STATE_SIZE && (0..SIM_SYNTH_PARAM_COUNT as usize).all(|i| f64_at(s, 8 * i).is_finite())
}

/// Kepler's panel base: the Exo wrapper is 16 bytes when present; the panel count is the state's own n.
/// shortcut: the Exo float scan / Kepler-1 trailer checks are the engine parser's; the header law is kept.
fn kepler_base(s: &[u8]) -> Option<(usize, usize)> {
    let exo_wrapper = s.len() >= 16 + 0x1d
        && u32_at(s, 0) == 1
        && u32_at(s, 4) == 1
        && u32_at(s, 12) == 0
        && 16 + u32_at(s, 8) as usize <= s.len()
        && u32_at(s, 16 + 12) == 9
        && &s[32..41] == b"Kepler-2\0";
    let w = if exo_wrapper { 16 } else { 0 };
    if w == 0 {
        if s.len() >= 0x21 && u32_at(s, 12) == 9 && &s[16..25] == b"Kepler-1\0" {
            let version = u32_at(s, 0x19);
            let n = u32_at(s, 0x1d);
            if (2..=4).contains(&version) && (1..=64).contains(&n) && 0x21 + 4 * n as usize <= s.len() {
                return Some((0x21, n as usize));
            }
            return None;
        }
        if !(s.len() >= 0x21 && u32_at(s, 12) == 9 && &s[16..25] == b"Kepler-2\0") {
            return None;
        }
    }
    if s.len() < w + 0x21 {
        return None;
    }
    let n = u32_at(s, w + 0x1d) as usize;
    let version = u32_at(s, w + 0x19);
    if version == 0 || n > 4096 || w + 0x21 + 4 * n > s.len() {
        return None;
    }
    Some((w + 0x21, n))
}

fn slayer_count(s: &[u8]) -> Option<usize> {
    if s.len() < 4 {
        return None;
    }
    let count = match i32_at(s, 0) {
        0 => 28,
        1 => 29,
        _ => return None,
    };
    (s.len() >= 4 + 4 * count).then_some(count)
}

fn flkeys_knobs_at(s: &[u8]) -> Option<usize> {
    if s.len() < 5 || u32_at(s, 0) >= 2 {
        return None;
    }
    let n = s[4] as usize;
    (s.len() >= 5 + n + 60).then_some(5 + n)
}

/// shortcut: the header + size law only (the pattern walk that follows in `parseState` is the engine's).
fn drumaxx_usable(s: &[u8]) -> bool {
    if s.len() < 12 || &s[..4] != b"SSLF" {
        return false;
    }
    let size = u32_at(s, 4) as usize;
    if size <= 0x104 || 8 + size > s.len() {
        return false;
    }
    let tag = u32_at(s, 8);
    tag.wrapping_add(0xbbb2_accd) < 3 || tag.wrapping_add(0xbbb2_bbcd) < 3
}

/// The settings block of a BeepMap state: version 0 = 15 int32 settings; version 1 = the same + the
/// 364-byte channel snapshot, then the bitmap (int32 size + a BMP file).
fn beepmap_settings_at(d: &[u8]) -> Option<usize> {
    if d.len() < 4 {
        return None;
    }
    let version = i32_at(d, 0);
    if !(0..=1).contains(&version) {
        return None;
    }
    let at = 4usize;
    let body = if version == 0 { 0x3c } else { 0x1a8 };
    if d.len() < at + body + 4 {
        return None;
    }
    let len = i32_at(d, at + body);
    if len <= 0 || len as usize > d.len() - (at + body + 4) {
        return None;
    }
    // shortcut: the offset does not need the decoded image, so only the BMP signature is checked here;
    // the full decode stays with the host.
    let img = at + body + 4;
    if d.len() < img + 2 || &d[img..img + 2] != b"BM" {
        return None;
    }
    Some(at)
}

/// Where parameter `index` of a generator's state is, or None when the state is not usable or the index
/// is out of range.
pub fn param_offset(kind: InstrumentKind, state: &[u8], index: i32) -> Option<usize> {
    if index < 0 || index >= param_count(kind) {
        return None;
    }
    let i = index as usize;
    match decoder(kind)? {
        Decoder::Sawer => sawer_state_usable(state).then_some(12 + 4 * i),
        Decoder::Dx10 => dx10_state_usable(state).then_some(4 + 4 * i),
        Decoder::FruitKick => fruit_kick_state_usable(state).then_some(4 + 4 * i),
        Decoder::Gms => gms_param_base(state).map(|b| b + 4 * i),
        Decoder::BeepMap => beepmap_settings_at(state).map(|b| b + 4 * i),
        Decoder::ThreeOsc => {
            if !three_osc_state_usable(state) || index > 20 {
                return None; // 21…25 are the invert / AM / HQ flags, not raw fields
            }
            Some(4 + 4 * i)
        }
        Decoder::Granulizer => granulizer_state_usable(state).then_some(4 + 4 * i),
        Decoder::Harmor => harmor_fl_slot(index).and_then(|(p, k)| harmor_param_offset(state, p, k)),
        Decoder::Morphine => morphine_global_base(state).filter(|b| b + 4 * i + 4 <= state.len()).map(|b| b + 4 * i),
        Decoder::MiniSynth => mini_synth_floats_at(state).filter(|b| b + 4 * i + 4 <= state.len()).map(|b| b + 4 * i),
        Decoder::PoiZone => poizone_count(state).filter(|&n| i < n).map(|_| 12 + 4 * i),
        Decoder::BassDrum => bass_drum_usable(state).then_some(0x50C + 4 * i),
        Decoder::Toxic => toxic_usable(state).then_some(TOXIC_PARAMS_AT + 4 * i),
        Decoder::Kepler => kepler_base(state).and_then(|(b, n)| (i < n).then_some(b + 4 * i)),
        Decoder::SimSynth => simsynth_usable(state).then_some(8 * i),
        Decoder::Slayer => slayer_count(state).filter(|&n| i < n).map(|_| 4 + 4 * i),
        Decoder::Plucked => (state.len() >= 20).then_some(4 * i),
        Decoder::FlKeys => flkeys_knobs_at(state).map(|b| b + 4 * i),
        Decoder::Drumaxx => drumaxx_usable(state).then_some(0x10C + 4 * i),
        // zlib-packed states have no fixed offset in the channel state (see sytrus_*/ogun_* below)
        Decoder::Sytrus | Decoder::Ogun => None,
    }
}

/// Reads parameter `index` of a generator's state.
pub fn param(kind: InstrumentKind, state: &[u8], index: i32) -> Option<i32> {
    if kind == InstrumentKind::Threeosc && (21..26).contains(&index) {
        // the flags `parseNormalised` reads: invert ×3 at body 84…86, AM at 87, HQ at 88 (bit 0)
        if !three_osc_state_usable(state) {
            return None;
        }
        return Some(match index {
            21..=23 => (state[88 + (index - 21) as usize] != 0) as i32,
            24 => (state[91] != 0) as i32,
            _ => (state[92] & 1) as i32,
        });
    }
    let at = param_offset(kind, state, index)?;
    if at + 4 > state.len() {
        return None;
    }
    Some(i32_at(state, at))
}

/// Writes parameter `index`, clamped to its range, when the state is usable.
pub fn set_param(kind: InstrumentKind, state: &mut [u8], index: i32, value: i32, low: i32, high: i32) -> bool {
    let Some(at) = param_offset(kind, state, index) else { return false };
    if at + 4 > state.len() {
        return false;
    }
    state[at..at + 4].copy_from_slice(&value.clamp(low, high).to_le_bytes());
    true
}

/// Reads parameter `index` as a float (the float states: GMS, Sawer, Morphine, ...); the raw bits stand.
pub fn param_f32(kind: InstrumentKind, state: &[u8], index: i32) -> Option<f32> {
    let at = param_offset(kind, state, index)?;
    if at + 4 > state.len() {
        return None;
    }
    Some(f32::from_le_bytes(state[at..at + 4].try_into().unwrap()))
}

/// Writes parameter `index` as a float.
pub fn set_param_f32(kind: InstrumentKind, state: &mut [u8], index: i32, value: f32) -> bool {
    let Some(at) = param_offset(kind, state, index) else { return false };
    if at + 4 > state.len() {
        return false;
    }
    state[at..at + 4].copy_from_slice(&value.to_le_bytes());
    true
}

/// SimSynth's parameter `index` (its 45 doubles at the state's start).
pub fn simsynth_param(state: &[u8], index: i32) -> Option<f64> {
    if index < 0 || index >= SIM_SYNTH_PARAM_COUNT || !simsynth_usable(state) {
        return None;
    }
    Some(f64_at(state, 8 * index as usize))
}

/// Writes a SimSynth parameter.
pub fn simsynth_set_param(state: &mut [u8], index: i32, value: f64) -> bool {
    if index < 0 || index >= SIM_SYNTH_PARAM_COUNT || !simsynth_usable(state) {
        return false;
    }
    let at = 8 * index as usize;
    state[at..at + 8].copy_from_slice(&value.to_le_bytes());
    true
}

// ---- Sytrus / Ogun (zlib states) ------------------------------------------------------------------------------

/// One Sytrus "Main settings" control: name, main-block index (−1 = the PORTA flag byte), low…high.
/// (`sytrus::settings()` in `src/core/SytrusEngine.cpp`, then the modulation matrix below.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SytrusSetting {
    pub name: &'static str,
    pub index: i32,
    pub low: i32,
    pub high: i32,
}

pub const SYTRUS_MAIN_SETTINGS: [SytrusSetting; 25] = [
    SytrusSetting { name: "Master level", index: 0, low: 0, high: 160 },
    SytrusSetting { name: "Master LFO", index: 1, low: -128, high: 128 },
    SytrusSetting { name: "Master pitch", index: 2, low: -24, high: 24 },
    SytrusSetting { name: "Vol attack", index: 165, low: 0, high: 256 },
    SytrusSetting { name: "Vol decay", index: 166, low: 0, high: 256 },
    SytrusSetting { name: "Vol sustain", index: 167, low: -128, high: 128 },
    SytrusSetting { name: "Vol release", index: 168, low: 0, high: 256 },
    SytrusSetting { name: "Flt attack", index: 169, low: 0, high: 256 },
    SytrusSetting { name: "Flt decay", index: 170, low: 0, high: 256 },
    SytrusSetting { name: "Flt sustain", index: 171, low: -128, high: 128 },
    SytrusSetting { name: "Flt release", index: 172, low: 0, high: 256 },
    SytrusSetting { name: "Unison", index: 173, low: 1, high: 9 },
    SytrusSetting { name: "Uni pan", index: 174, low: 0, high: 128 },
    SytrusSetting { name: "Uni volume", index: 175, low: 16, high: 128 },
    SytrusSetting { name: "Uni pitch", index: 176, low: 0, high: 256 },
    SytrusSetting { name: "Uni sub", index: 177, low: 0, high: 96 },
    SytrusSetting { name: "Uni phase", index: 178, low: 0, high: 128 },
    SytrusSetting { name: "Uni env var", index: 179, low: 0, high: 192 },
    SytrusSetting { name: "Mod X", index: 190, low: 0, high: 512 },
    SytrusSetting { name: "Mod Y", index: 191, low: 0, high: 512 },
    SytrusSetting { name: "Porta", index: -1, low: 0, high: 1 },
    SytrusSetting { name: "Live oversampling", index: 195, low: 0, high: 4 },
    SytrusSetting { name: "Export oversampling", index: 196, low: 0, high: 4 },
    SytrusSetting { name: "Live env accuracy", index: 193, low: 0, high: 1 },
    SytrusSetting { name: "Export env accuracy", index: 194, low: 0, high: 1 },
];

/// The modulation matrix cells after the main settings: FM layer 9×9 (main 3…) then RM layer 9×6 (main 84…), ±256.
pub const SYTRUS_MATRIX_CELLS: usize = 81 + 54;

/// All Sytrus settings (main page, then the matrix): name, main-block index, range.
pub fn sytrus_setting(setting: i32) -> Option<SytrusSetting> {
    if setting < 0 {
        return None;
    }
    let s = setting as usize;
    if s < SYTRUS_MAIN_SETTINGS.len() {
        return Some(SYTRUS_MAIN_SETTINGS[s]);
    }
    let k = s - SYTRUS_MAIN_SETTINGS.len();
    if k >= SYTRUS_MATRIX_CELLS {
        return None;
    }
    // names are generated (layer/row/column); the index law is the C++ one
    let (layer, k) = if k < 81 { (0, k) } else { (1, k - 81) };
    let (row, col) = (k / 9, k % 9);
    let index = 3 + 81 * layer + 9 * row as i32 + col as i32;
    Some(SytrusSetting { name: "", index, low: -256, high: 256 })
}

/// The name of a Sytrus setting ("" for a matrix cell is avoided: names are built like the C++).
pub fn sytrus_setting_name(setting: i32) -> String {
    match sytrus_setting(setting) {
        Some(s) if !s.name.is_empty() => s.name.to_owned(),
        Some(_) => {
            let k = setting as usize - SYTRUS_MAIN_SETTINGS.len();
            let (layer, k) = if k < 81 { (0, k) } else { (1, k - 81) };
            let (row, col) = (k / 9, k % 9);
            let unit = |r: usize| if r < 6 { format!("op {}", r + 1) } else { format!("filter {}", r - 5) };
            let mut u0 = unit(row);
            u0[..1].make_ascii_uppercase();
            if col < 6 {
                format!("{} op {} to {}", if layer == 0 { "FM" } else { "RM" }, col + 1, unit(row))
            } else {
                format!("{}{}", u0, [" pan", " FX", " out"][col - 6])
            }
        }
        None => String::new(),
    }
}

/// Where a Sytrus setting sits in the inflated body: 4·index, or the PORTA flag byte (962+4+3+1).
pub fn sytrus_body_offset(main_index: i32) -> usize {
    if main_index == -1 { 962 + 4 + 3 + 1 } else { 4 * main_index.max(0) as usize }
}

fn inflated_body(state: &[u8], min: usize) -> Option<Vec<u8>> {
    if state.len() < 8 {
        return None;
    }
    let body = lynx_formats::inflate::inflate_zlib(&state[4..], false, 16 << 20)?;
    (body.len() >= min).then_some(body)
}

fn repack(state: &mut Vec<u8>, body: &[u8]) {
    state.truncate(4); // the version word stays
    state.extend_from_slice(&lynx_formats::inflate::zlib_stored(body));
}

/// `sytrus::settingValue`.
pub fn sytrus_setting_value(state: &[u8], setting: i32) -> Option<i32> {
    let s = sytrus_setting(setting)?;
    let body = inflated_body(state, 971)?;
    let at = sytrus_body_offset(s.index);
    if s.index == -1 {
        return Some((body[at] != 0) as i32);
    }
    if at + 4 > body.len() {
        return None;
    }
    Some(i32_at(&body, at))
}

/// `sytrus::setSetting` (clamped to the control's range).
pub fn sytrus_set_setting(state: &mut Vec<u8>, setting: i32, value: i32) -> bool {
    let Some(s) = sytrus_setting(setting) else { return false };
    let Some(mut body) = inflated_body(state, 971) else { return false };
    let v = value.clamp(s.low, s.high);
    let at = sytrus_body_offset(s.index);
    if s.index == -1 {
        body[at] = (v != 0) as u8;
    } else {
        if at + 4 > body.len() {
            return false;
        }
        body[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    repack(state, &body);
    true
}

/// Ogun/Autogun parameters P0…P65 (64/65: the delay's switch bytes after P; 53: the reverb's low byte).
pub const OGUN_PARAM_COUNT: i32 = 66;
pub const OGUN_REVERB_ON_INDEX: i32 = 53;
pub const OGUN_DELAY_TEMPO_INDEX: i32 = 64;

/// Where Ogun parameter `index` sits in the inflated body.
pub fn ogun_body_offset(index: i32) -> Option<usize> {
    if index < 0 || index >= OGUN_PARAM_COUNT {
        return None;
    }
    Some(if index >= 64 { 256 + (index - 64) as usize } else { 4 * index as usize })
}

/// `ogunParam`.
pub fn ogun_param(state: &[u8], index: i32) -> Option<i32> {
    let at = ogun_body_offset(index)?;
    let body = inflated_body(state, 259)?;
    if index >= 64 {
        return Some(body[at] as i32);
    }
    if index == OGUN_REVERB_ON_INDEX {
        return Some((body[4 * 53] != 0) as i32);
    }
    if at + 4 > body.len() {
        return None;
    }
    Some(i32_at(&body, at))
}

/// `ogunSetParam`.
pub fn ogun_set_param(state: &mut Vec<u8>, index: i32, value: i32) -> bool {
    let Some(at) = ogun_body_offset(index) else { return false };
    let Some(mut body) = inflated_body(state, 259) else { return false };
    if index >= 64 || index == OGUN_REVERB_ON_INDEX {
        body[at] = (value != 0) as u8;
    } else {
        if at + 4 > body.len() {
            return false;
        }
        body[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    repack(state, &body);
    true
}

// ---- names --------------------------------------------------------------------------------------------------

/// Sawer's parameter names by index (94 of its 96 parameters have a caption; 73 and 77 have none).
pub const SAWER_NAMES: [&str; 94] = [
    "Level", "Pan", "Attack", "Decay", "Sustain", "Release", "Transpose", "Fine tune", "Mono", "Glide time mode",
    "Glide key mode", "Glide time", "Octaver", "Unison retrig", "Unison voices", "Unison detune", "Unison pan", "Sub phase",
    "Sub harmonic", "Sub level", "Sub detune", "Sub retrig", "Sub invert", "Sub pulse", "Sync frequency", "Sync on",
    "Noise", "Cutoff", "Resonance", "Key tracking", "Velocity tracking", "Filter mode", "EGF attack", "EGF decay",
    "EGF sustain", "EGF release", "EGF amount", "EGF destination", "LFO shape", "LFO speed", "LFO tempo sync", "LFO attack",
    "LFO release", "LFO retrig", "LFO invert", "LFO amount", "LFO destination", "Chorus on", "Chorus depth", "Chorus rate",
    "Chorus mix", "Phaser on", "Phaser center", "Phaser rate", "Phaser depth", "Phaser feedback", "Phaser mix", "Delay on",
    "Delay left", "Delay right", "Delay feedback", "Delay depth", "Delay low cut", "Delay high cut", "Delay mix", "Reverb on",
    "Reverb decay", "Reverb high cut", "Reverb damp", "Reverb mix", "Arp on", "Arp mode", "Arp range", "Arp division",
    "Polyphony", "Bend range", "Mod 1 amount", "Mod 2 amount", "Mod 3 amount", "Mod 4 amount", "Mod 5 amount",
    "Mod 6 amount", "Mod 1 destination", "Mod 2 destination", "Mod 3 destination", "Mod 4 destination",
    "Mod 5 destination", "Mod 6 destination", "Mod 1 source", "Mod 2 source", "Mod 3 source", "Mod 4 source",
    "Mod 5 source", "Mod 6 source",
];

/// The parameter index of each of [`SAWER_NAMES`].
pub const SAWER_INDEX: [i32; 94] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31,
    32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60,
    61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 74, 75, 76, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91,
    92, 93, 94, 95,
];

/// Fruity DX10's parameter names.
pub const DX10_NAMES: [&str; 22] = [
    "Attack", "Decay", "Release", "Mod 1 coarse", "Mod 1 fine", "Mod 1 init", "Mod 1 time", "Mod 1 sustain",
    "Mod 1 release", "Mod 1 velocity", "Vibrato", "Waveform", "Mod thru", "LFO rate", "Mod 2 coarse", "Mod 2 fine",
    "Mod 2 init", "Mod 2 time", "Mod 2 sustain", "Mod 2 release", "Mod 2 velocity", "Coarse",
];

/// GMS' named parameters; the effect fields are made from [`GMS_FX`] below.
pub const GMS_NAMED: [(i32, &str); 66] = [
    (0, "Master level"), (1, "Panning"), (2, "Pitch"), (4, "Attack"), (5, "Decay"), (6, "Sustain"), (7, "Release"),
    (8, "Amp level"), (10, "Slide time"), (11, "Slide"), (12, "Cutoff"), (13, "Resonance"), (14, "Key tracking"),
    (15, "Filter type"), (16, "Envelope 1 amount"), (17, "Envelope 2 amount"), (18, "Envelope 1 invert"),
    (19, "Envelope 2 invert"), (20, "Envelope 1 attack"), (21, "Envelope 2 attack"), (22, "Envelope 1 decay"),
    (23, "Envelope 2 decay"), (24, "Envelope 1 destination"), (25, "Envelope 2 destination"), (26, "LFO 1 retrigger"),
    (27, "LFO 2 retrigger"), (28, "LFO 1 amount"), (29, "LFO 2 amount"), (30, "LFO 1 invert"), (31, "LFO 2 invert"),
    (32, "LFO 1 shape"), (33, "LFO 2 shape"), (34, "LFO 1 rate"), (35, "LFO 2 rate"), (36, "LFO 1 sync"),
    (37, "LFO 2 sync"), (38, "LFO 1 destination"), (39, "LFO 2 destination"), (40, "Mono"), (41, "Unison voices"),
    (42, "Unison detune"), (43, "Unison stereo"), (44, "Octave"), (45, "Noise mix"), (46, "Unison phase"),
    (47, "Unison phase retrigger"), (48, "Osc 2 mix"), (49, "Osc 3 mix"), (50, "Modulation"), (51, "Modulation kind"),
    (52, "Osc 2 phase offset"), (53, "Osc 2 phase retrigger"), (54, "Osc 2 invert"), (55, "Osc 1 pitch"),
    (56, "Osc 1 detune"), (57, "Osc 2 pitch"), (58, "Osc 2 detune"), (59, "Osc 3 pitch"), (60, "Osc 3 detune"),
    (205, "Pitch bend range"), (206, "Output EQ"), (207, "EQ band 1"), (208, "EQ band 2"), (209, "EQ band 3"),
    (210, "EQ band 4"), (211, "EQ band 5"),
];

/// GMS' ten insert effects (their fields follow the named parameters).
pub const GMS_FX: [&str; 10] = [
    "Distortion", "Crusher", "Flanger", "Phaser", "Low pass", "High pass", "Delay", "Reverb", "Panner", "Trancer",
];
const GMS_FX_FIELDS: [&str; 7] = [" X", " Y", " LFO rate", " on", " LFO shape", " LFO sync", " LFO amount"];

/// BeepMap's settings' names (the rest have none).
pub const BEEPMAP_NAMES: [(i32, &str); 8] =
    [(0, "Frequency"), (1, "Length"), (2, "Scale"), (3, "Use blue"), (4, "Grainy"), (5, "Loop"), (6, "Widen"), (14, "Max height")];

/// Fruity Kick's six knobs.
pub const FRUIT_KICK_NAMES: [&str; 6] = ["Max freq", "Min freq", "Freq decay", "Amp decay", "Click", "Distortion"];

/// Plucked!'s five knobs (index, name, low, high).
pub const PLUCKED_KNOBS: [(i32, &str, i32, i32); 5] =
    [(0, "Decay", 0, 256), (1, "Color", 0, 128), (2, "Normalize", 0, 1), (3, "Gate", 0, 1), (4, "Widen", 0, 1)];

/// FL Keys' fifteen knobs (raw ranges `flkeys::knobRange`).
pub const FLKEYS_KNOBS: [(i32, i32, &str); 15] = [
    (-1000, 1000, "Decay"), (-1000, 1000, "Release"), (-1000, 1000, "Hardness"), (-1000, 1000, "Vel > Hard"),
    (0, 1000, "Muffle"), (0, 2000, "Vel > Muffle"), (-1000, 1000, "Vel sens"), (0, 2000, "Stereo"),
    (-1000, 1000, "Tune"), (0, 500, "Detune"), (-500, 500, "Stretch"), (-1000, 1000, "Treble"),
    (-1000, 1000, "Pan/Trem"), (0, 65536, "LFO rate"), (0, 1000, "Overdrive"),
];

/// Harmor's part controls (base names; the window's knobs prefix "A: "/"B: "), from `core/HarmorControls.h`.
pub const HARMOR_PART_CONTROLS: [(i32, &str, i32, i32, bool); 61] = [
    (0, "Phase start", 0, 1000, false), (1, "Phase randomness", -1000, 1000, false), (4, "Timbre mix", 0, 1000, false),
    (5, "Sub level 1", 0, 1448, false), (6, "Sub level 2", 0, 1448, false), (7, "Sub level 3", 0, 1448, false),
    (8, "Low harmonics protection", 0, 1024, false), (9, "Clip threshold", 0, 1024, false),
    (10, "FX send", -1000, 1000, false), (11, "Volume", 0, 2000, false), (12, "Volume envelope amount", 0, 2000, false),
    (13, "Auto gain", 0, 1000, false), (17, "Tremolo depth", 0, 1000, false), (19, "Tremolo stereo gap", 0, 1000, false),
    (20, "Blur mix", 0, 1000, false), (21, "Time blur attack", 0, 2000, false), (22, "Time blur decay", 0, 2000, false),
    (23, "Harmonic blur", 0, 10000, false), (26, "Prism amount", -1000, 1000, false),
    (27, "Harmonizer amount", 0, 1000, false), (28, "Harmonizer width", 0, 1000, false),
    (29, "Harmonizer strength", 0, 1024, false), (34, "Unison order", 1, 9, false), (35, "Unison type", 0, 4, false),
    (36, "Unison alternate phase", 0, 1, false), (37, "Unison panning", 0, 256, false), (38, "Unison pitch", 0, 256, false),
    (39, "Unison phase", -1000, 1000, false), (45, "Vibrato depth", 0, 1000, false), (46, "Vibrato speed", 0, 1000, true),
    (51, "Filter 1 adaptive envelope", 0, 1, false), (52, "Filter 1 frequency", 0, 8192, false),
    (53, "Filter 1 scale", 0, 1, false), (54, "Filter 1 width", 0, 1000, false),
    (55, "Filter 1 key tracking", -2000, 2000, false), (56, "Filter 1 envelope amount", -1000, 1000, false),
    (57, "Resonance 1 amount", 0, 1000, false), (58, "Resonance 1 scale", 0, 1, false),
    (59, "Resonance 1 width", 0, 1000, false), (60, "Resonance 1 offset", -2400, 2400, false),
    (61, "Resonance 1 adaptive width", 0, 1, false), (62, "Self-oscillation", 0, 1024, false),
    (63, "Filter 2 adaptive envelope", 0, 1, false), (64, "Filter 2 frequency", 0, 8192, false),
    (65, "Filter 2 scale", 0, 1, false), (66, "Filter 2 width", 0, 1000, false),
    (67, "Filter 2 key tracking", -2000, 2000, false), (68, "Filter 2 envelope amount", -1000, 1000, false),
    (69, "Resonance 2 amount", 0, 1000, false), (70, "Resonance 2 scale", 0, 1, false),
    (71, "Resonance 2 width", 0, 1000, false), (72, "Resonance 2 offset", -2400, 2400, false),
    (73, "Resonance 2 adaptive width", 0, 1, false), (74, "Filter 1 / 2 mix", -1000, 1000, false),
    (75, "Pluck time", 0, 1000, false), (76, "Phaser mix", 0, 1000, false), (77, "Phaser scale", 0, 2, false),
    (78, "Phaser width", 0, 10000, false), (79, "Phaser offset", 0, 999, false), (80, "Phaser speed", -8000, 8000, false),
    (81, "Phaser key tracking", -2000, 2000, false),
];

/// Harmor's global controls (index, name, low, high, invert).
pub const HARMOR_GLOBAL_CONTROLS: [(i32, &str, i32, i32, bool); 16] = [
    (0, "Mod X", 0, 512, false), (1, "Mod Y", 0, 512, false), (2, "Mod Z", 0, 512, false),
    (4, "Legato", 0, 1, false), (5, "Portamento", 0, 1, false), (6, "Portamento velocity", 0, 1, false),
    (10, "Part A / B mix", 0, 1000, false), (11, "Volume pre-FX", 0, 2000, false), (12, "Volume post-FX", 0, 2000, false),
    (14, "Global pitch", -2400, 2400, false), (15, "Global LFO amount", 0, 1000, false),
    (39, "Delay on", 0, 1, false), (41, "Delay feedback", 0, 1000, false), (44, "Delay volume", 0, 1000, false),
    (22, "Reverb on", 0, 1, false), (31, "Reverb wet", 0, 1000, false),
];

/// The name of parameter `index` of a generator ("" when it has none).
pub fn param_name(kind: InstrumentKind, index: i32) -> &'static str {
    match decoder(kind) {
        Some(Decoder::Sawer) => SAWER_INDEX.iter().position(|&i| i == index).map_or("", |p| SAWER_NAMES[p]),
        Some(Decoder::Dx10) => DX10_NAMES.get(index.max(0) as usize).copied().unwrap_or(""),
        Some(Decoder::Gms) => gms_name(index),
        Some(Decoder::BeepMap) => BEEPMAP_NAMES.iter().find(|(i, _)| *i == index).map_or("", |(_, n)| n),
        Some(Decoder::ThreeOsc) => crate::model_panel::THREE_OSC_NAMES.get(index.max(0) as usize).copied().unwrap_or(""),
        Some(Decoder::Granulizer) => crate::model_panel::GRANULIZER_NAMES.get(index.max(0) as usize).copied().unwrap_or(""),
        Some(Decoder::FruitKick) => FRUIT_KICK_NAMES.get(index.max(0) as usize).copied().unwrap_or(""),
        Some(Decoder::Harmor) => match harmor_fl_slot(index) {
            Some((-1, k)) => HARMOR_GLOBAL_CONTROLS.iter().find(|c| c.0 == k).map_or("", |c| c.1),
            Some((_, k)) => HARMOR_PART_CONTROLS.iter().find(|c| c.0 == k).map_or("", |c| c.1),
            None => "",
        },
        Some(Decoder::Plucked) => PLUCKED_KNOBS.iter().find(|c| c.0 == index).map_or("", |c| c.1),
        Some(Decoder::FlKeys) => FLKEYS_KNOBS.get(index.max(0) as usize).map_or("", |c| c.2),
        Some(Decoder::Sytrus) => SYTRUS_MAIN_SETTINGS.get(index.max(0) as usize).map_or("", |s| s.name),
        // the remaining decoders' knob names live in model_panel's lists (the window is their only reader)
        Some(_) => "",
        None => "",
    }
}

fn gms_name(index: i32) -> &'static str {
    if let Some((_, name)) = GMS_NAMED.iter().find(|(i, _)| *i == index) {
        return name;
    }
    if (117..187).contains(&index) {
        let k = ((index - 117) % 10) as usize;
        let field = ((index - 117) / 10) as usize;
        return GMS_FX_FIELD_NAMES[field * 10 + k].as_str();
    }
    ""
}

/// The effect fields' names, made as the C++ does (effect × field).
static GMS_FX_FIELD_NAMES: std::sync::LazyLock<[String; 70]> = std::sync::LazyLock::new(|| {
    std::array::from_fn(|i| {
        let field = i / 10;
        let fx = i % 10;
        format!("{}{}", GMS_FX[fx], GMS_FX_FIELDS[field])
    })
});

/// The index of a named parameter (−1 when there is none), as the wrapper's Browse parameters uses it.
pub fn param_index(kind: InstrumentKind, name: &str) -> i32 {
    (0..param_count(kind)).find(|&i| param_name(kind, i) == name).unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_i32(d: &mut [u8], at: usize, v: i32) {
        d[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    #[test]
    fn sawer_offsets_map_to_names() {
        let mut s = vec![0u8; 12 + 4 * SAWER_PARAM_COUNT as usize];
        s[..4].copy_from_slice(b"SSLF");
        set_i32(&mut s, 4, 4 + 4 * SAWER_PARAM_COUNT);
        set_i32(&mut s, 8, 0x5377_7231);
        for (k, value) in [0i32, 13, 95].into_iter().enumerate() {
            set_i32(&mut s, 12 + 4 * value as usize, 100 + k as i32);
        }
        assert_eq!(param_offset(InstrumentKind::Sawer, &s, 13), Some(12 + 4 * 13));
        assert_eq!(param_name(InstrumentKind::Sawer, 13), "Unison retrig");
        assert_eq!(param(InstrumentKind::Sawer, &s, 13), Some(101));
        assert_eq!(param_name(InstrumentKind::Sawer, 73), "");
        assert_eq!(param_name(InstrumentKind::Sawer, 74), "Arp division");
        assert_eq!(param_name(InstrumentKind::Sawer, 75), "Polyphony");
        assert_eq!(param_offset(InstrumentKind::Sawer, &s, 96), None);
        s[0] = b'X';
        assert_eq!(param_offset(InstrumentKind::Sawer, &s, 0), None);
    }

    #[test]
    fn dx10_offsets_map_to_names() {
        let mut s = vec![0u8; 4 + 4 * DX10_PARAM_COUNT as usize];
        set_i32(&mut s, 0, 2);
        set_i32(&mut s, 4 + 4 * 21, -3);
        assert_eq!(param_offset(InstrumentKind::Dx10, &s, 21), Some(4 + 4 * 21));
        assert_eq!(param_name(InstrumentKind::Dx10, 21), "Coarse");
        assert_eq!(param(InstrumentKind::Dx10, &s, 21), Some(-3));
        assert!(set_param(InstrumentKind::Dx10, &mut s, 21, 9, -3, 3));
        assert_eq!(param(InstrumentKind::Dx10, &s, 21), Some(3));
        set_i32(&mut s, 0, 3);
        assert_eq!(param_offset(InstrumentKind::Dx10, &s, 0), None);
    }

    #[test]
    fn gms_offsets_map_to_names() {
        let n = 4 + 7 * 512 + 4 * GMS_PARAM_COUNT as usize;
        let mut s = vec![0u8; 8 + n];
        s[..4].copy_from_slice(b"SSLF");
        set_i32(&mut s, 4, n as i32);
        set_i32(&mut s, 8, 0x5379_6E33);
        let base = 8 + 4 + 7 * 512;
        set_i32(&mut s, base + 4 * 4, 42); // Attack
        assert_eq!(param_offset(InstrumentKind::Gms, &s, 4), Some(base + 16));
        assert_eq!(param_name(InstrumentKind::Gms, 4), "Attack");
        assert_eq!(param(InstrumentKind::Gms, &s, 4), Some(42));
        assert_eq!(param_name(InstrumentKind::Gms, 117), "Distortion X");
        assert_eq!(param_name(InstrumentKind::Gms, 127), "Distortion Y");
        assert_eq!(param_name(InstrumentKind::Gms, 186), "Trancer LFO amount");
        assert_eq!(param_name(InstrumentKind::Gms, 3), "");
        set_i32(&mut s, 8, 0x2121_2121);
        assert_eq!(param_offset(InstrumentKind::Gms, &s, 0), None);
    }

    #[test]
    fn beepmap_offsets_map_to_names() {
        let mut s = vec![0u8; 4 + 0x3c + 4 + 2];
        set_i32(&mut s, 0, 0);
        set_i32(&mut s, 4 + 4, 77);
        set_i32(&mut s, 4 + 0x3c, 2);
        s[4 + 0x3c + 4..].copy_from_slice(b"BM");
        assert_eq!(param_offset(InstrumentKind::Beepmap, &s, 1), Some(4 + 4));
        assert_eq!(param_name(InstrumentKind::Beepmap, 1), "Length");
        assert_eq!(param(InstrumentKind::Beepmap, &s, 1), Some(77));
        set_i32(&mut s, 0, 2);
        assert_eq!(param_offset(InstrumentKind::Beepmap, &s, 0), None);
    }

    #[test]
    fn three_osc_offsets_map_to_names() {
        let mut s = vec![0u8; THREE_OSC_STATE_SIZE];
        set_i32(&mut s, 0, 14);
        set_i32(&mut s, 4 + 4 * 20, 64);
        set_i32(&mut s, 0x60, 1); // invert 1
        assert_eq!(param_offset(InstrumentKind::Threeosc, &s, 20), Some(4 + 80));
        assert_eq!(param_name(InstrumentKind::Threeosc, 20), "Phase rand");
        assert_eq!(param(InstrumentKind::Threeosc, &s, 20), Some(64));
        assert_eq!(param_offset(InstrumentKind::Threeosc, &s, 21), None); // a flag, not a raw field
        assert_eq!(param_name(InstrumentKind::Threeosc, 21), "Invert 1");
        assert_eq!(param(InstrumentKind::Threeosc, &s, 21), Some(0));
        s[88] = 1;
        s[91] = 1;
        s[92] = 3;
        assert_eq!(param(InstrumentKind::Threeosc, &s, 21), Some(1));
        assert_eq!(param(InstrumentKind::Threeosc, &s, 24), Some(1));
        assert_eq!(param(InstrumentKind::Threeosc, &s, 25), Some(1));
        assert_eq!(param_name(InstrumentKind::Threeosc, 25), "HQ");
        set_i32(&mut s, 0, 13);
        assert_eq!(param_offset(InstrumentKind::Threeosc, &s, 0), None);
    }

    #[test]
    fn granulizer_offsets_map_to_names() {
        let mut s = vec![0u8; GRANULIZER_STATE_SIZE];
        set_i32(&mut s, 0, GRANULIZER_STATE_VERSION);
        set_i32(&mut s, 4 + 4 * 11, 228);
        assert_eq!(param_offset(InstrumentKind::Granulizer, &s, 11), Some(4 + 44));
        assert_eq!(param_name(InstrumentKind::Granulizer, 11), "Transient hold");
        assert_eq!(param(InstrumentKind::Granulizer, &s, 11), Some(228));
        let short = vec![0u8; 10];
        assert_eq!(param_offset(InstrumentKind::Granulizer, &short, 0), None);
    }

    #[test]
    fn fruit_kick_offsets_map_to_names() {
        let mut s = vec![0u8; 4 + 6 * 4];
        set_i32(&mut s, 0, 1);
        set_i32(&mut s, 4 + 4 * 2, 55);
        assert_eq!(param_offset(InstrumentKind::Fruitkick, &s, 2), Some(4 + 8));
        assert_eq!(param_name(InstrumentKind::Fruitkick, 2), "Freq decay");
        assert_eq!(param(InstrumentKind::Fruitkick, &s, 2), Some(55));
        set_i32(&mut s, 0, 2);
        assert_eq!(param_offset(InstrumentKind::Fruitkick, &s, 0), None);
    }

    fn harmor_state() -> Vec<u8> {
        // version 16, parts A+B present, global present: A params, B params, global
        let part_sz = 4 * 386 + 0x30 + 0x4b + 100;
        let mut s = vec![0u8; 8 + (4 + part_sz) * 2 + 0xd4 + 0x18 + 0x3d];
        set_i32(&mut s, 0, 16);
        set_i32(&mut s, 4, 7);
        let a = 8;
        set_i32(&mut s, a, part_sz as i32);
        set_i32(&mut s, a + 4 + 4 * 52, 4000); // A filter 1 frequency
        let b = a + 4 + part_sz;
        set_i32(&mut s, b, part_sz as i32);
        set_i32(&mut s, b + 4 + 4 * 11, 1500); // B volume
        let g = b + 4 + part_sz;
        set_i32(&mut s, g + 4 * 14, -1200); // global pitch
        s
    }


    #[test]
    fn harmor_offsets_follow_the_mask() {
        let s = harmor_state();
        let part_sz = 4 * 386 + 0x30 + 0x4b + 100;
        let a_base = 12usize;
        let b_base = 8 + 4 + part_sz + 4;
        let g_base = 8 + 2 * (4 + part_sz);
        assert_eq!(param_offset(InstrumentKind::Harmor, &s, 52), Some(a_base + 4 * 52));
        assert_eq!(param(InstrumentKind::Harmor, &s, 52), Some(4000));
        assert_eq!(param_offset(InstrumentKind::Harmor, &s, 386 + 11), Some(b_base + 4 * 11));
        assert_eq!(param(InstrumentKind::Harmor, &s, 386 + 11), Some(1500));
        assert_eq!(param_offset(InstrumentKind::Harmor, &s, 772 + 14), Some(g_base + 4 * 14));
        assert_eq!(param(InstrumentKind::Harmor, &s, 772 + 14), Some(-1200));
        assert_eq!(param_offset(InstrumentKind::Harmor, &s, 772 + 59), None);
        assert_eq!(param_name(InstrumentKind::Harmor, 52), "Filter 1 frequency");
        assert_eq!(param_name(InstrumentKind::Harmor, 772 + 14), "Global pitch");
        assert_eq!(harmor_fl_slot(824), Some((-1, 52)));
        assert_eq!(harmor_fl_slot(825), None);
        // an old-layout word is not a current state
        let mut old = s.clone();
        set_i32(&mut old, 0, 3);
        assert_eq!(param_offset(InstrumentKind::Harmor, &old, 0), None);
        // part and index bounds
        assert_eq!(harmor_param_offset(&s, 2, 0), None);
        assert_eq!(harmor_param_offset(&s, 0, -1), None);
        assert_eq!(harmor_param_offset(&s, 0, HARMOR_PART_PARAMS), None);
        assert_eq!(harmor_param_offset(&s, -1, -1), None);
        assert_eq!(harmor_param_offset(&s, -1, HARMOR_GLOBAL_PARAMS), None);
        assert_eq!(harmor_param_offset(&[], 0, 0), None);
    }

    #[test]
    fn float_params_round_trip_and_reject_bad_offsets() {
        let mut s = harmor_state();
        assert!(set_param_f32(InstrumentKind::Harmor, &mut s, 52, 1.25));
        assert_eq!(param_f32(InstrumentKind::Harmor, &s, 52), Some(1.25));
        assert!(!set_param_f32(InstrumentKind::Harmor, &mut s, -1, 1.0));
        assert_eq!(param_f32(InstrumentKind::Harmor, &s, -1), None);
        // a state too short for the parameter is refused, not silently written
        let mut tiny = s[..4].to_vec();
        assert!(!set_param_f32(InstrumentKind::Harmor, &mut tiny, 52, 1.0));
        assert_eq!(param_f32(InstrumentKind::Harmor, &tiny, 52), None);
    }

    #[test]
    fn morphine_offset_walks_the_blocks() {
        // SSLF + body: 2 tags, 6 sized blocks, then the global block (its A[0] is 4 in)
        let mut body = Vec::new();
        body.extend_from_slice(b"0roM0RPM");
        let mut rel = 8usize;
        for sz in [40usize, 33, 21, 18, 12, 30] {
            body.extend_from_slice(&(sz as i32).to_le_bytes());
            body.extend(std::iter::repeat(0u8).take(sz));
            rel += 4 + sz;
        }
        body.extend_from_slice(&7i32.to_le_bytes());
        body.extend(std::iter::repeat(0u8).take(4 * MORPHINE_PARAM_COUNT as usize));
        let mut s = Vec::new();
        s.extend_from_slice(b"SSLF");
        s.extend_from_slice(&(body.len() as i32).to_le_bytes());
        s.extend_from_slice(&body);
        let base = rel + 8 + 4 - 8; // absolute: 8 header bytes + rel-to-body + 4 into the block
        let want = 8 + rel + 4;
        let _ = base;
        assert_eq!(param_offset(InstrumentKind::Morphine, &s, 9), Some(want + 4 * 9));
        set_i32(&mut s, want + 4 * 9, 0x3f800000);
        assert_eq!(param_f32(InstrumentKind::Morphine, &s, 9), Some(1.0));
        assert_eq!(param_offset(InstrumentKind::Morphine, &s, 40), None);
        s[8] = b'X';
        assert_eq!(param_offset(InstrumentKind::Morphine, &s, 0), None);
    }

    #[test]
    fn mini_synth_offset_follows_the_name() {
        let mut s = vec![0u8; 8 + 0x16 + 2 * 3 + 12 + 4 * 43];
        s[..4].copy_from_slice(b"SSLF");
        s[8 + 0x14] = 3; // preset name length 3 (u16)
        let at = 8 + 0x16 + 6;
        s[at..at + 4].copy_from_slice(b"DATA");
        set_i32(&mut s, at + 4, 4 * 43);
        let base = at + 12;
        set_i32(&mut s, base + 4 * 8, 0x3f000000);
        assert_eq!(param_offset(InstrumentKind::Minisynth, &s, 8), Some(base + 32));
        assert_eq!(param_f32(InstrumentKind::Minisynth, &s, 8), Some(0.5));
        assert_eq!(param_offset(InstrumentKind::Minisynth, &s, 43), None);
        s[0] = b'X';
        assert_eq!(param_offset(InstrumentKind::Minisynth, &s, 0), None);
    }

    #[test]
    fn poizone_bassdrum_toxic_offsets() {
        let mut pz = vec![0u8; 12 + 4 * 156];
        pz[..4].copy_from_slice(b"SSLF");
        set_i32(&mut pz, 8, 0x5665_7234); // "Ver4" as the engine stores it (little-endian)
        assert_eq!(param_offset(InstrumentKind::Poizone, &pz, 100), Some(12 + 400));
        assert_eq!(param_offset(InstrumentKind::Poizone, &pz, 156), None);
        pz[8] = b'X';
        assert_eq!(param_offset(InstrumentKind::Poizone, &pz, 0), None);

        let mut bd = vec![0u8; 0x50C + 4 * 23];
        bd[..4].copy_from_slice(b"SSLF");
        set_i32(&mut bd, 8, 0x4b69_6b32);
        assert_eq!(param_offset(InstrumentKind::Bassdrum, &bd, 22), Some(0x50C + 88));
        set_i32(&mut bd, 8, 0x4b69_6b33);
        assert_eq!(param_offset(InstrumentKind::Bassdrum, &bd, 0), None);

        let mut tx = vec![0u8; TOXIC_PARAMS_AT + 4 * TOXIC_PARAM_COUNT as usize];
        tx[..4].copy_from_slice(b"SSLF");
        tx[8..12].copy_from_slice(b"2iBT");
        assert_eq!(param_offset(InstrumentKind::Toxic, &tx, 339), Some(TOXIC_PARAMS_AT + 4 * 339));
        assert_eq!(param_offset(InstrumentKind::Toxic, &tx, 340), None);
        tx[8] = b'X';
        assert_eq!(param_offset(InstrumentKind::Toxic, &tx, 0), None);
    }

    #[test]
    fn kepler_simsynth_slayer_offsets() {
        let mut kp = vec![0u8; 0x21 + 4 * 36];
        set_i32(&mut kp, 12, 9);
        kp[16..25].copy_from_slice(b"Kepler-1\0");
        set_i32(&mut kp, 0x19, 3);
        set_i32(&mut kp, 0x1d, 36);
        assert_eq!(param_offset(InstrumentKind::Kepler, &kp, 33), Some(0x21 + 4 * 33));
        assert_eq!(param_offset(InstrumentKind::Kepler, &kp, 36), None);
        set_i32(&mut kp, 0x19, 9); // unsupported version
        assert_eq!(param_offset(InstrumentKind::Kepler, &kp, 0), None);

        let mut ss = vec![0u8; SIM_SYNTH_STATE_SIZE];
        ss[8 * 26..8 * 26 + 8].copy_from_slice(&0.75f64.to_le_bytes());
        assert_eq!(param_offset(InstrumentKind::Simsynth, &ss, 26), Some(8 * 26));
        assert_eq!(simsynth_param(&ss, 26), Some(0.75));
        assert!(simsynth_set_param(&mut ss, 26, 0.25));
        assert_eq!(simsynth_param(&ss, 26), Some(0.25));
        assert_eq!(simsynth_param(&ss, 45), None);

        let mut sl = vec![0u8; 4 + 4 * 29];
        set_i32(&mut sl, 0, 1);
        assert_eq!(param_offset(InstrumentKind::Slayer, &sl, 27), Some(4 + 4 * 27));
        set_i32(&mut sl, 0, 0); // version 0: 28 params
        assert_eq!(param_offset(InstrumentKind::Slayer, &sl, 28), None);
        set_i32(&mut sl, 0, 5);
        assert_eq!(param_offset(InstrumentKind::Slayer, &sl, 0), None);
    }

    #[test]
    fn plucked_flkeys_drumaxx_offsets() {
        let mut pl = vec![0u8; 20];
        set_i32(&mut pl, 4, 99);
        assert_eq!(param_offset(InstrumentKind::Plucked, &pl, 1), Some(4));
        assert_eq!(param(InstrumentKind::Plucked, &pl, 1), Some(99));
        assert_eq!(param_offset(InstrumentKind::Plucked, &pl, 5), None);
        assert_eq!(param_name(InstrumentKind::Plucked, 1), "Color");

        let mut fk = vec![0u8; 5 + 3 + 60];
        set_i32(&mut fk, 0, 1);
        fk[4] = 3;
        fk[5..8].copy_from_slice(b"Pno");
        set_i32(&mut fk, 8 + 4 * 13, 700);
        assert_eq!(param_offset(InstrumentKind::Flkeys, &fk, 13), Some(8 + 52));
        assert_eq!(param(InstrumentKind::Flkeys, &fk, 13), Some(700));
        assert_eq!(param_name(InstrumentKind::Flkeys, 13), "LFO rate");
        set_i32(&mut fk, 0, 2);
        assert_eq!(param_offset(InstrumentKind::Flkeys, &fk, 0), None);

        let mut dx = vec![0u8; 8 + 0x200];
        dx[..4].copy_from_slice(b"SSLF");
        set_i32(&mut dx, 4, 0x200);
        dx[8..12].copy_from_slice(b"3SMD"); // "DMS3" as the engine stores it (little-endian)
        assert_eq!(param_offset(InstrumentKind::Drumaxx, &dx, 0x2c1), Some(0x10C + 4 * 0x2c1));
        assert_eq!(param_offset(InstrumentKind::Drumaxx, &dx, 720), None);
        dx[8] = b'X';
        assert_eq!(param_offset(InstrumentKind::Drumaxx, &dx, 0), None);
    }

    #[test]
    fn sytrus_and_ogun_round_trip_through_zlib() {
        fn packed(body: &[u8]) -> Vec<u8> {
            let mut s = vec![25u8, 0, 0, 0];
            s.extend_from_slice(&lynx_formats::inflate::zlib_stored(body));
            s
        }
        let mut body = vec![0u8; 1200];
        set_i32(&mut body, 4 * 190, 111); // Mod X main int
        body[sytrus_body_offset(-1)] = 1;
        let mut st = packed(&body);
        assert_eq!(sytrus_setting_value(&st, 18), Some(111));
        assert_eq!(sytrus_setting_name(18), "Mod X");
        assert_eq!(sytrus_setting_value(&st, 20), Some(1)); // Porta flag byte
        assert!(sytrus_set_setting(&mut st, 18, 700)); // clamped to 512
        assert_eq!(sytrus_setting_value(&st, 18), Some(512));
        assert_eq!(st[..4], [25, 0, 0, 0]); // version word kept
        assert_eq!(sytrus_setting_value(&st, 9999), None);
        assert_eq!(sytrus_setting_name(25), "FM op 1 to op 1");
        assert_eq!(sytrus_setting(25).unwrap().index, 3);

        let mut obody = vec![0u8; 300];
        set_i32(&mut obody, 4 * 63, 321);
        obody[4 * 53] = 2;
        obody[256] = 1;
        let mut og = packed(&obody);
        assert_eq!(ogun_param(&og, 63), Some(321));
        assert_eq!(ogun_param(&og, 53), Some(1));
        assert_eq!(ogun_param(&og, 64), Some(1));
        assert!(ogun_set_param(&mut og, 63, -5));
        assert_eq!(ogun_param(&og, 63), Some(-5));
        assert!(ogun_set_param(&mut og, 64, 0));
        assert_eq!(ogun_param(&og, 64), Some(0));
        assert_eq!(ogun_param(&og, 66), None);
        assert_eq!(ogun_body_offset(64), Some(256));
    }

    #[test]
    fn counts_and_lookup() {
        assert_eq!(param_count(InstrumentKind::Sawer), 96);
        assert_eq!(param_count(InstrumentKind::Gms), 212);
        assert_eq!(param_count(InstrumentKind::Harmor), 825);
        assert_eq!(decoder(InstrumentKind::Harmor), Some(Decoder::Harmor));
        assert_eq!(param_index(InstrumentKind::Dx10, "Coarse"), 21);
        assert_eq!(param_index(InstrumentKind::Dx10, "Nope"), -1);
        assert_eq!(param_index(InstrumentKind::Sawer, "Polyphony"), 75);
    }
}
