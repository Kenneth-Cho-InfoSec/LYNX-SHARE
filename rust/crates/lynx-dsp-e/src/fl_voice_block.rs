//! Port of `src/core/FlVoiceBlock.h` (round 190rt): the generators whose plugin state carries
//! Image-Line's plugin voice processor block (the 364-byte channel-settings snapshot of
//! `FlVoiceSettings.h`) — 3x Osc, Fruity DX10, Fruity Granulizer and BeepMap. Fruity Slicer keeps
//! its own block and FL-project Samplers theirs, so neither appears here.
//!
//! `has` / `set_bytes` need the four generators' own state laws (the usable-state checks and the
//! normalised-state builders of `ThreeOsc.cpp`, `Dx10.cpp`, `Granulizer.cpp` and `BeepMap.cpp`);
//! those live here as private helpers, byte for byte as the C++ reads them, since the crates that
//! own the engines are outside this crate's dependency set.

use lynx_core::cowvector::CowVector;
use lynx_core::song::channel::{ChannelDef, InstrumentKind};

use crate::fl_voice_processor;
use crate::fl_voice_settings::{self, Settings};

pub const BLOCK_SIZE: usize = fl_voice_settings::SNAPSHOT_SIZE;

fn i32_at(d: &[u8], at: usize) -> i32 {
    let mut b = [0u8; 4];
    b.copy_from_slice(&d[at..at + 4]);
    i32::from_le_bytes(b)
}

fn put_i32(d: &mut [u8], at: usize, v: i32) {
    d[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

// ---------------------------------------------------------------------------------------------------
// 3x Osc (`ThreeOsc.cpp`): versions below 10 (4 fields per oscillator, the version word doubling
// as osc 1's shape), 10 and 11 (20 parameters, no phase randomness; version 10 without the
// invert/AM bytes), 12 and 13 (21 parameters + invert, AM and the HQ byte), 14 and above (the
// same + the 364-byte snapshot).

const THREEOSC_PARAMS: usize = 21;
const THREEOSC_STATE_SIZE: usize = 0x60 + BLOCK_SIZE; // version 14

struct ThreeOscParams {
    p: [i32; THREEOSC_PARAMS],
    inv: [u8; 3],
    am: bool,
    hq: bool,
}

fn three_osc_parse(d: &[u8], snapshot: Option<&mut Vec<u8>>) -> Option<ThreeOscParams> {
    if d.len() < 4 {
        return None;
    }
    let version = i32_at(d, 0);
    let body = &d[4..];
    let size = body.len();
    let body_int = |i: usize| -> i32 {
        if 4 * i + 4 <= size {
            i32_at(body, 4 * i)
        } else {
            0
        }
    };
    let mut p = ThreeOscParams {
        p: [0; THREEOSC_PARAMS],
        inv: [0; 3],
        am: false,
        hq: false,
    };
    if version < 10 {
        let mut loc = [0i32; 11];
        loc[0] = version;
        for i in 0..10 {
            loc[i + 1] = body_int(i);
        }
        for i in 0..3 {
            if i > 0 {
                p.p[7 * i - 1] = loc[4 * i - 1];
            }
            p.p[7 * i + 1] = loc[4 * i];
            p.p[7 * i + 2] = loc[4 * i + 1];
            p.p[7 * i + 3] = loc[4 * i + 2];
        }
    } else if version < 12 {
        for i in 0..20 {
            p.p[i] = body_int(i);
        }
        if version >= 11 {
            for k in 0..4 {
                let b = if 80 + k < size { body[80 + k] } else { 0 };
                if k < 3 {
                    p.inv[k] = b;
                } else {
                    p.am = b != 0;
                }
            }
        }
    } else {
        for i in 0..21 {
            p.p[i] = body_int(i);
        }
        let byte = |at: usize| -> u8 {
            if at < size {
                body[at]
            } else {
                0
            }
        };
        for k in 0..3 {
            p.inv[k] = byte(84 + k);
        }
        p.am = byte(87) != 0;
        p.hq = (byte(88) & 1) != 0; // (a state without this byte: 0, not confirmed — the plugin's stack holds garbage)
        if version >= 14 && size >= 0x1c8 {
            if let Some(snap) = snapshot {
                snap.assign_from_slice(&body[0x5c..0x5c + BLOCK_SIZE]);
            }
        }
    }
    Some(p)
}

trait AssignFromSlice {
    fn assign_from_slice(&mut self, src: &[u8]);
}
impl AssignFromSlice for Vec<u8> {
    fn assign_from_slice(&mut self, src: &[u8]) {
        self.clear();
        self.extend_from_slice(src);
    }
}

fn three_osc_is_flm(c: &ChannelDef) -> bool {
    c.instrument == InstrumentKind::Threeosc && c.model_params.len() > 1 && c.model_params[1] >= 0.5
}

fn three_osc_state_usable(state: &[u8]) -> bool {
    three_osc_parse(state, None).is_some()
}

fn three_osc_normalised_state(state: &[u8], snapshot: &[u8]) -> Vec<u8> {
    let mut own = Vec::new();
    let p = match three_osc_parse(state, Some(&mut own)) {
        Some(p) => p,
        None => return Vec::new(),
    };
    let mut out = vec![0u8; THREEOSC_STATE_SIZE];
    put_i32(&mut out, 0, 14);
    for (k, v) in p.p.iter().enumerate() {
        put_i32(&mut out, 4 + 4 * k, *v);
    }
    for k in 0..3 {
        out[0x58 + k] = p.inv[k];
    }
    out[0x5b] = if p.am { 1 } else { 0 };
    out[0x5c] = if p.hq { 1 } else { 0 };
    if snapshot.len() >= BLOCK_SIZE {
        out[0x60..0x60 + BLOCK_SIZE].copy_from_slice(&snapshot[..BLOCK_SIZE]);
    } else if own.len() == BLOCK_SIZE {
        out[0x60..0x60 + BLOCK_SIZE].copy_from_slice(&own);
    } else {
        out[0x60..0x60 + BLOCK_SIZE].copy_from_slice(&fl_voice_processor::default_snapshot());
    }
    out
}

// ---------------------------------------------------------------------------------------------------
// Fruity DX10 (`Dx10.cpp`): version 1 or 2 read as the 22 parameters.

const DX10_PARAMS: usize = 22;
const DX10_STATE_WITH_SNAPSHOT: usize = 4 + 0x5c + BLOCK_SIZE;

fn dx10_parse_state_ok(d: &[u8]) -> bool {
    if d.len() < 4 + 4 * DX10_PARAMS {
        return false;
    }
    let version = i32_at(d, 0); // FUN_00734940: any version below 3 (signed) except 0x7fffffff
    version != i32::MAX && version < 3
}

fn dx10_state_with_snapshot(state: &[u8], snapshot: &[u8], replace: bool) -> Vec<u8> {
    if !dx10_parse_state_ok(state) || snapshot.len() < BLOCK_SIZE {
        return Vec::new();
    }
    if state.len() >= DX10_STATE_WITH_SNAPSHOT && !replace {
        return state.to_vec();
    }
    let mut out = state[..4 + 4 * DX10_PARAMS].to_vec();
    put_i32(&mut out, 0, 2);
    out.resize(96, 0);
    out.extend_from_slice(&snapshot[..BLOCK_SIZE]);
    out
}

// ---------------------------------------------------------------------------------------------------
// Fruity Granulizer (`Granulizer.cpp`): int version, 12 ints (a short stream keeps what it does
// not reach: parameter 11 = 0xf8), version ≥ 4 the slice mode, ≥ 5 the key mode, ≥ 7 the sync
// byte (an int) and the 364-byte snapshot.

const GRAN_PARAMS: usize = 12;
const GRAN_STATE_VERSION: i32 = 7;
const GRAN_STATE_SIZE: usize = 4 + 48 + 12 + BLOCK_SIZE; // version 7: 428 bytes
const GRAN_DEFAULTS: [i32; GRAN_PARAMS] = [204, 50, 611, 611, 0, 180, 0, 0, 0, 0, 0, 228];

struct GranParams {
    p: [i32; GRAN_PARAMS],
    slice_mode: i32,
    key_mode: i32,
    sync: i32,
}

fn granulizer_parse(d: &[u8], snapshot: Option<&mut Vec<u8>>) -> Option<GranParams> {
    if d.len() < 8 {
        return None;
    }
    let ver = i32_at(d, 0);
    if ver < 1 || ver > GRAN_STATE_VERSION {
        return None;
    }
    let mut p = GranParams {
        p: GRAN_DEFAULTS,
        slice_mode: 0,
        key_mode: 0,
        sync: 2,
    };
    p.p[11] = 0xf8;
    let body = core::cmp::min(48, d.len() - 4);
    for k in 0..body / 4 {
        p.p[k] = i32_at(d, 4 + 4 * k);
    }
    let mut o = 52usize;
    if ver >= 4 {
        p.slice_mode = if d.len() >= o + 4 { i32_at(d, o) } else { 0 };
        o += 4;
    }
    if ver >= 5 {
        p.key_mode = if d.len() >= o + 4 { i32_at(d, o) } else { 0 };
        o += 4;
    }
    if ver > 6 && d.len() >= o + 4 {
        p.sync = i32_at(d, o) & 0xff;
        o += 4;
        if let Some(snap) = snapshot {
            if d.len() >= o + BLOCK_SIZE {
                snap.assign_from_slice(&d[o..o + BLOCK_SIZE]);
            }
        }
    }
    // the editor's key-mode combo (0x758050, run on every state load): "slices" keys without a slice mode turn on auto
    // slicing [DECOMP + EXEC: such a state plays the auto slices]
    if p.key_mode == 3 && p.slice_mode == 0 {
        p.slice_mode = 2;
    }
    Some(p)
}

fn granulizer_normalised_state(state: &[u8], snapshot: &[u8]) -> Vec<u8> {
    let mut own = Vec::new();
    let p = match granulizer_parse(state, Some(&mut own)) {
        Some(p) => p,
        None => return Vec::new(),
    };
    let mut out = vec![0u8; GRAN_STATE_SIZE];
    put_i32(&mut out, 0, GRAN_STATE_VERSION);
    for k in 0..GRAN_PARAMS {
        put_i32(&mut out, 4 + 4 * k, p.p[k]);
    }
    put_i32(&mut out, 52, p.slice_mode);
    put_i32(&mut out, 56, p.key_mode);
    put_i32(&mut out, 60, if p.sync == 1 { 1 } else { 0 }); // what the plugin saves: whether sync is on
    let defaults = fl_voice_processor::default_snapshot();
    let snap: &[u8] = if snapshot.len() == BLOCK_SIZE {
        snapshot
    } else if own.len() == BLOCK_SIZE {
        &own
    } else {
        &defaults
    };
    out[64..64 + BLOCK_SIZE].copy_from_slice(snap);
    out
}

// ---------------------------------------------------------------------------------------------------
// BeepMap (`BeepMap.cpp`): version 0 = 15 int32 settings; version 1 = the same + the 364-byte
// channel snapshot (taken only when complete); then the bitmap as a stream (int32 size + a BMP
// file). Usability needs the bitmap to decode (uncompressed 24/32-bit BMP), taller than 2 rows
// and, after FL's Max-height scaling, no taller than 1024 rows.

const BEEP_SETTINGS: usize = 15;
const BEEP_MAX_ROWS: i32 = 1024;

fn beepmap_bmp_height(b: &[u8]) -> Option<i32> {
    if b.len() < 54 || b[0] != b'B' || b[1] != b'M' {
        return None;
    }
    let offset = i32_at(b, 10) as u32 as usize;
    let hdr = i32_at(b, 14) as u32 as usize;
    if hdr < 40 || 14 + hdr > b.len() {
        return None;
    }
    let w = i32_at(b, 18);
    let h_raw = i32_at(b, 22);
    let bpp = (b[28] as i32) | ((b[29] as i32) << 8);
    let compression = i32_at(b, 30) as u32;
    if w <= 0
        || w > 1 << 16
        || h_raw == 0
        || (h_raw as i64).abs() > 1 << 16
        || (bpp != 24 && bpp != 32)
        || !(compression == 0 || (compression == 3 && bpp == 32))
    {
        return None;
    }
    let h = (h_raw as i64).abs();
    let stride = (((w as usize) * (bpp as usize) + 31) / 32) * 4;
    if offset > b.len() || stride * (h as usize) > b.len() - offset {
        return None;
    }
    Some(h as i32)
}

fn beep_map_state_usable(d: &[u8]) -> bool {
    if d.len() < 4 {
        return false;
    }
    let version = i32_at(d, 0);
    if version < 0 || version > 1 {
        return false;
    }
    let body = if version == 0 { 0x3c } else { 0x1a8 };
    if d.len() < 4 + body + 4 {
        return false;
    }
    let max_h = i32_at(d, 4 + 4 * (BEEP_SETTINGS - 1));
    let at = 4 + body;
    let len = i32_at(d, at);
    let at = at + 4;
    if len <= 0 || (len as usize) > d.len() - at {
        return false;
    }
    let height = match beepmap_bmp_height(&d[at..at + len as usize]) {
        Some(h) => h,
        None => return false,
    };
    if height <= 2 {
        return false;
    }
    // FUN_007300d0: taller than "Max height": FL scales the image down (its image scaler) — LYNX keeps every row by
    // nearest neighbour, so the resulting height is the Max height knob's.
    let height = if height > max_h && max_h > 2 { max_h } else { height };
    height <= BEEP_MAX_ROWS
}

// ---------------------------------------------------------------------------------------------------
// The block in a channel (`FlVoiceBlock.h`).

/// Where the block sits in a state of this kind that already carries one (3x Osc v14, DX10 v2,
/// Granulizer v7 normalised, BeepMap v1); none for a state without it (the plugin then plays its
/// defaults).
pub fn offset_in(kind: InstrumentKind, state: &[u8]) -> Option<usize> {
    let at = match kind {
        InstrumentKind::Threeosc => 0x60,
        InstrumentKind::Dx10 => 96,
        InstrumentKind::Granulizer => 64,
        InstrumentKind::Beepmap => {
            if state.len() < 4 {
                return None;
            }
            if i32_at(state, 0) != 1 {
                return None;
            }
            0x40
        }
        _ => return None,
    };
    if state.len() < at + BLOCK_SIZE {
        return None;
    }
    Some(at)
}

/// The channel has the tab: one of these generators with a state its engine reads (a .flm 3x Osc
/// keeps FLM's own module).
pub fn has(c: &ChannelDef) -> bool {
    let state = c.plugin_state.vec();
    match c.instrument {
        InstrumentKind::Threeosc => three_osc_state_usable(state) && !three_osc_is_flm(c),
        InstrumentKind::Dx10 => dx10_parse_state_ok(state),
        InstrumentKind::Granulizer => granulizer_parse(state, None).is_some(),
        InstrumentKind::Beepmap => beep_map_state_usable(state),
        _ => false,
    }
}

/// The block's bytes (the plugin's defaults when the state carries none).
pub fn bytes(c: &ChannelDef) -> Vec<u8> {
    if let Some(at) = offset_in(c.instrument, c.plugin_state.vec()) {
        return c.plugin_state.vec()[at..at + BLOCK_SIZE].to_vec();
    }
    fl_voice_processor::default_snapshot().to_vec()
}

pub fn read(c: &ChannelDef) -> Option<Settings> {
    if !has(c) {
        return None;
    }
    Some(fl_voice_settings::read(&bytes(c)))
}

/// The state with `block` as its channel settings (a state without one gains it: DX10 v2,
/// Granulizer v7, BeepMap v1).
pub fn set_bytes(c: &mut ChannelDef, block: &[u8]) -> bool {
    if !has(c) || block.len() != BLOCK_SIZE {
        return false;
    }
    if let Some(at) = offset_in(c.instrument, c.plugin_state.vec()) {
        let mut out = c.plugin_state.vec().to_vec();
        out[at..at + BLOCK_SIZE].copy_from_slice(block);
        c.plugin_state = CowVector::from_vec(out);
        return true;
    }
    let state = c.plugin_state.vec().to_vec();
    let mut out: Vec<u8> = Vec::new();
    match c.instrument {
        InstrumentKind::Threeosc => out = three_osc_normalised_state(&state, block),
        InstrumentKind::Dx10 => out = dx10_state_with_snapshot(&state, block, true),
        InstrumentKind::Granulizer => out = granulizer_normalised_state(&state, block),
        InstrumentKind::Beepmap => {
            // version 0 → 1: the block after the 15 settings (FUN_0072ebc0 reads it there), the bitmap stream as it was
            if state.len() >= 0x40 {
                out.assign_from_slice(&state[..0x40]);
                put_i32(&mut out, 0, 1);
                out.extend_from_slice(block);
                out.extend_from_slice(&state[0x40..]);
            }
        }
        _ => {}
    }
    if out.is_empty() || offset_in(c.instrument, &out).is_none() {
        return false;
    }
    c.plugin_state = CowVector::from_vec(out);
    true
}

pub fn write(c: &mut ChannelDef, s: &Settings) -> bool {
    let mut block = bytes(c);
    fl_voice_settings::write(&mut block, s);
    set_bytes(c, &block)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fl_voice_settings::Target;

    fn channel(kind: InstrumentKind, state: Vec<u8>) -> ChannelDef {
        let mut c = ChannelDef::default();
        c.instrument = kind;
        c.plugin_state = CowVector::from_vec(state);
        c
    }

    fn state_i32s(version: i32, ints: &[i32], extra: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&version.to_le_bytes());
        for x in ints {
            v.extend_from_slice(&x.to_le_bytes());
        }
        v.extend_from_slice(extra);
        v
    }

    // LYNX's default 3x Osc state (FlpExport::defaultThreeOscState): a version-13 state of zeros,
    // normalised.
    fn three_osc_channel() -> ChannelDef {
        let mut zero = vec![0u8; 4 + 21 * 4 + 8];
        zero[0] = 13;
        channel(
            InstrumentKind::Threeosc,
            three_osc_normalised_state(&zero, &[]),
        )
    }

    // issue311::pluck: FL's pluck on the volume envelope, plus the cutoff envelope closing the
    // filter after the attack.
    fn pluck(mut s: Settings) -> Settings {
        let v = &mut s.articulators[Target::Volume as usize];
        v.envelope = true;
        v.delay = 100;
        v.attack = 100;
        v.hold = 100;
        v.decay = 12345;
        v.sustain = 0;
        v.release = 6789;
        s.mod_x = 160;
        let x = &mut s.articulators[Target::Cutoff as usize];
        x.envelope = true;
        x.delay = 100;
        x.attack = 100;
        x.hold = 100;
        x.decay = 11111;
        x.sustain = 0;
        x.amount = 96;
        s
    }

    #[test]
    fn three_osc_default_has_tab_and_write_back_is_byte_identical() {
        // issue311_three_osc_envelope_tab_makes_a_pluck: has, read defaults (volume envelope off),
        // writing the read settings back changes no byte.
        let c = three_osc_channel();
        assert!(has(&c));
        assert_eq!(offset_in(c.instrument, c.plugin_state.vec()), Some(0x60));
        let before = read(&c).expect("settings");
        assert!(!before.articulators[Target::Volume as usize].envelope);
        let mut same = c.clone();
        assert!(write(&mut same, &before));
        assert_eq!(same.plugin_state.vec(), c.plugin_state.vec());

        // the pluck: size unchanged, volume envelope on, Mod X = 160 at the block's offset
        let mut plucked = c.clone();
        assert!(write(&mut plucked, &pluck(before.clone())));
        assert_eq!(plucked.plugin_state.vec().len(), c.plugin_state.vec().len());
        let got = read(&plucked).expect("settings");
        assert!(got.articulators[Target::Volume as usize].envelope);
        assert_eq!(got.mod_x, 160);
        assert_eq!(bytes(&plucked), {
            let def = fl_voice_processor::default_snapshot();
            let mut b = def.to_vec();
            fl_voice_settings::write(&mut b, &pluck(before));
            b
        });
    }

    #[test]
    fn three_osc_flm_and_short_states_have_no_tab() {
        let mut c = three_osc_channel();
        c.model_params = vec![0.0, 1.0];
        assert!(!has(&c));
        assert!(read(&c).is_none());
        let short = channel(InstrumentKind::Threeosc, vec![14, 0, 0]);
        assert!(!has(&short));
    }

    #[test]
    fn three_osc_normalised_state_maps_old_versions() {
        // version < 10: the version word doubles as osc 1's shape (loc[0]); 4 fields per osc.
        let ints: Vec<i32> = (0..10).map(|i| 100 + i as i32).collect();
        let v = state_i32s(5, &ints, &[]);
        let out = three_osc_normalised_state(&v, &[]);
        assert_eq!(out.len(), THREEOSC_STATE_SIZE);
        assert_eq!(i32_at(&out, 0), 14);
        // osc 1 (i=0): P[1..4] = loc[0..3] = version, 100, 101
        assert_eq!(i32_at(&out, 4 + 4), 5);
        assert_eq!(i32_at(&out, 4 + 8), 100);
        assert_eq!(i32_at(&out, 4 + 12), 101);
        // osc 2 (i=1): P[6] = loc[3] = 102; P[8..11] = loc[4..7] = 103, 104, 105
        assert_eq!(i32_at(&out, 4 + 24), 102);
        assert_eq!(i32_at(&out, 4 + 32), 103);
        // own snapshot absent (pre-14) and none given: the defaults land at 0x60
        assert_eq!(&out[0x60..0x60 + BLOCK_SIZE], &fl_voice_processor::default_snapshot()[..]);
    }

    #[test]
    fn dx10_v1_gains_a_v2_state_and_keeps_the_bytes() {
        // issue311_other_generators_with_the_voice_block: the tab reads, writes back (bytes equal),
        // a pluck turns the volume envelope on.
        let raw: Vec<i32> = (0..DX10_PARAMS).map(|i| i as i32 * 7).collect();
        let v1 = state_i32s(1, &raw, &[]);
        let c = channel(InstrumentKind::Dx10, v1.clone());
        assert!(has(&c));
        assert_eq!(offset_in(c.instrument, c.plugin_state.vec()), None);
        let before = read(&c).expect("defaults");
        let mut same = c.clone();
        assert!(write(&mut same, &before));
        assert_eq!(bytes(&same), bytes(&c));
        assert_eq!(offset_in(same.instrument, same.plugin_state.vec()), Some(96));
        assert_eq!(same.plugin_state.vec().len(), 96 + BLOCK_SIZE);
        assert_eq!(i32_at(same.plugin_state.vec(), 0), 2);
        assert_eq!(&same.plugin_state.vec()[4..92], &v1[4..92]);

        let mut plucked = c.clone();
        assert!(write(&mut plucked, &pluck(before)));
        assert!(read(&plucked).expect("s").articulators[Target::Volume as usize].envelope);

        // unusable: version 3, the 0x7fffffff sentinel, and a short state
        assert!(!has(&channel(InstrumentKind::Dx10, state_i32s(3, &raw, &[]))));
        assert!(!has(&channel(InstrumentKind::Dx10, state_i32s(i32::MAX, &raw, &[]))));
        assert!(!has(&channel(InstrumentKind::Dx10, state_i32s(1, &raw[..4], &[]))));
    }

    #[test]
    fn granulizer_gains_a_v7_state_at_offset_64() {
        // 12 parameter ints, no slice/key/sync (version 3)
        let raw: Vec<i32> = (0..GRAN_PARAMS as i32).map(|i| 1000 + i).collect();
        let c = channel(InstrumentKind::Granulizer, state_i32s(3, &raw, &[]));
        assert!(has(&c));
        assert_eq!(offset_in(c.instrument, c.plugin_state.vec()), None);
        let before = read(&c).expect("defaults");
        let mut same = c.clone();
        assert!(write(&mut same, &before));
        assert_eq!(bytes(&same), bytes(&c));
        let st = same.plugin_state.vec();
        assert_eq!(st.len(), GRAN_STATE_SIZE);
        assert_eq!(i32_at(&st, 0), 7);
        assert_eq!(i32_at(&st, 4), 1000);
        assert_eq!(i32_at(&st, 4 + 4 * 11), 1011);
        assert_eq!(offset_in(same.instrument, st), Some(64));

        // versions 0 and 8 and a state under 8 bytes are unusable
        assert!(!has(&channel(InstrumentKind::Granulizer, state_i32s(0, &raw, &[]))));
        assert!(!has(&channel(InstrumentKind::Granulizer, state_i32s(8, &raw, &[]))));
        assert!(!has(&channel(InstrumentKind::Granulizer, vec![7, 0, 0, 0])));
    }

    #[test]
    fn granulizer_normalised_applies_the_key_mode_fixup() {
        // version 5: slice mode (0) then key mode ints follow the 12 parameters; key mode 3
        // ("slices") with no slice mode turns auto slicing on (slice = 2) in the parse.
        let mut ints: Vec<i32> = (0..12).map(|i| 2000 + i).collect();
        ints.push(0); // slice mode
        ints.push(3); // key mode
        let out = granulizer_normalised_state(&state_i32s(5, &ints, &[]), &[]);
        assert_eq!(i32_at(&out, 52), 2);
        assert_eq!(i32_at(&out, 56), 3);
        // sync never read (version < 7): the plugin saves 0
        assert_eq!(i32_at(&out, 60), 0);
    }

    fn bmp_24bpp(w: i32, h: i32) -> Vec<u8> {
        // BITMAPINFOHEADER, bottom-up (h > 0), uncompressed; rows padded to 4 bytes
        let stride = (((w as usize) * 24 + 31) / 32) * 4;
        let pixels = stride * h.unsigned_abs() as usize;
        let mut b = vec![0u8; 54 + pixels];
        b[0] = b'B';
        b[1] = b'M';
        put_i32(&mut b, 10, 54);
        put_i32(&mut b, 14, 40);
        put_i32(&mut b, 18, w);
        put_i32(&mut b, 22, h);
        b[28] = 24;
        put_i32(&mut b, 30, 0);
        for i in 54..b.len() {
            b[i] = (i as u8).wrapping_mul(7);
        }
        b
    }

    fn beepmap_state(version: i32, bmp: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&version.to_le_bytes());
        for k in 0..BEEP_SETTINGS {
            v.extend_from_slice(&(k as i32).to_le_bytes()); // P[14] (Max height) = 14
        }
        if version == 1 {
            v.extend_from_slice(&fl_voice_processor::default_snapshot());
        }
        v.extend_from_slice(&(bmp.len() as i32).to_le_bytes());
        v.extend_from_slice(bmp);
        v
    }

    #[test]
    fn beepmap_v0_gains_a_v1_block_behind_the_settings() {
        let bmp = bmp_24bpp(2, 3);
        let v0 = beepmap_state(0, &bmp);
        let c = channel(InstrumentKind::Beepmap, v0.clone());
        assert!(has(&c));
        assert_eq!(offset_in(c.instrument, c.plugin_state.vec()), None);
        let before = read(&c).expect("defaults");
        let mut same = c.clone();
        assert!(write(&mut same, &before));
        assert_eq!(bytes(&same), bytes(&c));
        let st = same.plugin_state.vec();
        assert_eq!(i32_at(&st, 0), 1); // version 0 → 1
        assert_eq!(&st[4..0x40], &v0[4..0x40]); // settings kept
        assert_eq!(&st[0x40..0x40 + BLOCK_SIZE], &bytes(&c)[..]);
        assert_eq!(&st[0x40 + BLOCK_SIZE..], &v0[0x40..]); // bitmap stream as it was
        assert_eq!(offset_in(same.instrument, st), Some(0x40));

        let mut plucked = c.clone();
        assert!(write(&mut plucked, &pluck(before)));
        assert!(read(&plucked).expect("s").articulators[Target::Volume as usize].envelope);
    }

    #[test]
    fn beepmap_unusable_states_have_no_tab() {
        let good = bmp_24bpp(2, 3);
        // wrong version, a 2-row bitmap, a non-BMP payload, a truncated bitmap length
        assert!(!has(&channel(InstrumentKind::Beepmap, beepmap_state(2, &good))));
        assert!(!has(&channel(InstrumentKind::Beepmap, beepmap_state(0, &bmp_24bpp(2, 2)))));
        assert!(!has(&channel(InstrumentKind::Beepmap, beepmap_state(0, b"not a bmp"))));
        let mut short = beepmap_state(0, &good);
        short.truncate(short.len() - 3);
        assert!(!has(&channel(InstrumentKind::Beepmap, short)));
        // a v1 state carries its block at 0x40
        let v1 = beepmap_state(1, &good);
        let c1 = channel(InstrumentKind::Beepmap, v1);
        assert!(has(&c1));
        assert_eq!(offset_in(c1.instrument, c1.plugin_state.vec()), Some(0x40));
    }

    #[test]
    fn other_kinds_and_wrong_sized_blocks_are_refused() {
        let mut other = channel(InstrumentKind::Sampler, Vec::new());
        assert!(!has(&other));
        assert!(read(&other).is_none());
        // bytes() of a channel without the block is the plugin defaults, as in the C++
        assert_eq!(bytes(&other), fl_voice_processor::default_snapshot().to_vec());
        assert!(!write(&mut other, &Settings::default()));

        let mut c = three_osc_channel();
        let before = c.plugin_state.vec().to_vec();
        assert!(!set_bytes(&mut c, &[0u8; 10]));
        assert_eq!(c.plugin_state.vec(), &before[..]);
        assert_eq!(offset_in(InstrumentKind::Sampler, &before), None);
        assert_eq!(offset_in(InstrumentKind::Dx10, &before[..50]), None);
    }
}
