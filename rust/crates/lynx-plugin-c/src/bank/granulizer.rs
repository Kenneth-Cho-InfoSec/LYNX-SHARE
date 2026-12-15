//! Port of `src/core/GranulizerBank.cpp`: LYNX's own Fruity Granulizer bank. The granulizer plays the channel's own
//! sample, so a preset is settings only (the 12 knobs and the editor's three modes) written into a normalised
//! version-7 state, keeping the channel's snapshot. The state helpers are the pure-logic part of
//! `src/core/Granulizer.cpp`; the voice engine is not in this workspace.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_dsp_e::fl_voice_processor;
use lynx_platform::lynx_banks;

use super::{set_plugin_state, BankPreset, ParamTable};

const PARAM_COUNT: usize = 12;
const SNAPSHOT_SIZE: usize = 364;
const STATE_VERSION: i32 = 7;
const STATE_SIZE: usize = 4 + 48 + 12 + SNAPSHOT_SIZE; // 428

const RANGES: [(i32, i32); PARAM_COUNT] = [
    (50, 500), (0, 500), (125, 1000), (-1000, 1000), (0, 384), (4, 200),
    (0, 256), (0, 64), (0, 1), (0, 1), (0, 4096), (0, 500),
];
// the plugin's defaults (parameter 11 is 0xf8 when a short state leaves it out)
const DEFAULTS: [i32; PARAM_COUNT] = [204, 50, 611, 611, 0, 180, 0, 0, 0, 0, 0, 228];

fn i32_at(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}
fn put_i32(d: &mut [u8], at: usize, v: i32) {
    d[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

#[derive(Clone)]
struct Params {
    p: [i32; PARAM_COUNT],
    slice_mode: i32,
    key_mode: i32,
    sync: i32,
}

impl Default for Params {
    fn default() -> Self {
        Self { p: DEFAULTS, slice_mode: 0, key_mode: 0, sync: 2 }
    }
}

/// `parse` (SaveRestoreState): versions 1…7, a short stream keeping what it does not reach.
fn parse(d: &[u8], snapshot: Option<&mut Vec<u8>>) -> Option<Params> {
    if d.len() < 8 {
        return None;
    }
    let ver = i32_at(d, 0);
    if !(1..=7).contains(&ver) {
        return None;
    }
    let mut p = Params::default();
    p.p[11] = 0xf8;
    let body = 48.min(d.len() - 4);
    for k in 0..body / 4 {
        p.p[k] = i32_at(d, 4 + 4 * k);
    }
    let mut o = 52;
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
        if let Some(out) = snapshot {
            if d.len() >= o + SNAPSHOT_SIZE {
                *out = d[o..o + SNAPSHOT_SIZE].to_vec();
            }
        }
    }
    // the editor's key-mode combo on every state load: "slices" keys without a slice mode turn on auto slicing
    if p.key_mode == 3 && p.slice_mode == 0 {
        p.slice_mode = 2;
    }
    Some(p)
}

fn parse_normalised(d: &[u8]) -> Option<Params> {
    if d.len() != STATE_SIZE || i32_at(d, 0) != STATE_VERSION {
        return None;
    }
    parse(d, None)
}

/// `granulizerNormalisedState`: version 7 with `snapshot`, or the state's own, or the processor defaults.
pub fn normalised_state(state: &[u8], snapshot: &[u8]) -> Vec<u8> {
    let mut own = Vec::new();
    let Some(mut p) = parse(state, Some(&mut own)) else { return Vec::new() };
    let _ = &mut p;
    let mut out = vec![0u8; STATE_SIZE];
    put_i32(&mut out, 0, STATE_VERSION);
    for k in 0..PARAM_COUNT {
        put_i32(&mut out, 4 + 4 * k, p.p[k]);
    }
    put_i32(&mut out, 52, p.slice_mode);
    put_i32(&mut out, 56, p.key_mode);
    put_i32(&mut out, 60, if p.sync == 1 { 1 } else { 0 });
    let snap = if snapshot.len() == SNAPSHOT_SIZE {
        snapshot.to_vec()
    } else if own.len() == SNAPSHOT_SIZE {
        own
    } else {
        fl_voice_processor::default_snapshot().to_vec()
    };
    out[64..64 + SNAPSHOT_SIZE].copy_from_slice(&snap);
    out
}

/// `granulizerDefaultState`: version 7, the knobs' defaults, no slicing, key to pitch, tempo lock off.
pub fn default_state() -> Vec<u8> {
    let mut out = vec![0u8; STATE_SIZE];
    put_i32(&mut out, 0, STATE_VERSION);
    for k in 0..PARAM_COUNT {
        put_i32(&mut out, 4 + 4 * k, DEFAULTS[k]);
    }
    let snap = fl_voice_processor::default_snapshot();
    out[64..64 + SNAPSHOT_SIZE].copy_from_slice(&snap);
    out
}

pub fn param(state: &[u8], index: i32) -> Option<i32> {
    if index < 0 || index >= PARAM_COUNT as i32 {
        return None;
    }
    parse_normalised(state).map(|p| p.p[index as usize])
}

pub fn set_param(state: &mut [u8], index: i32, value: i32) -> bool {
    if index < 0 || index >= PARAM_COUNT as i32 || parse_normalised(state).is_none() {
        return false;
    }
    let (lo, hi) = RANGES[index as usize];
    put_i32(state, 4 + 4 * index as usize, value.clamp(lo, hi));
    true
}

pub fn set_mode(state: &mut [u8], which: i32, value: i32) -> bool {
    if !(0..3).contains(&which) || parse_normalised(state).is_none() {
        return false;
    }
    let offset = [52, 56, 60][which as usize];
    let high = [2, 3, 1][which as usize];
    put_i32(state, offset, value.clamp(0, high));
    true
}

const ATTACK: i32 = 0;
const HOLD: i32 = 1;
const GRAIN_SPACING: i32 = 2;
const WAVE_SPACING: i32 = 3;
const DEPTH: i32 = 4;
const SPEED: i32 = 5;
const RANDOMNESS: i32 = 6;
const STEREO: i32 = 7;
const LOOP: i32 = 8;
const FREEZE: i32 = 9;
const START: i32 = 10;
const TRANSIENT_HOLD: i32 = 11;

fn make(name: &str, category: &str, tags: &[&str], values: &[(i32, i32)], modes: (i32, i32, i32)) -> BankPreset {
    let mut state = default_state();
    for k in 0..PARAM_COUNT as i32 {
        set_param(&mut state, k, param(&default_state(), k).unwrap());
    }
    for &(k, v) in values {
        set_param(&mut state, k, v);
    }
    set_mode(&mut state, 0, modes.0);
    set_mode(&mut state, 1, modes.1);
    set_mode(&mut state, 2, modes.2);
    let params = ParamTable::from_pairs(
        (0..PARAM_COUNT as i32).map(|k| (k, param(&state, k).unwrap() as f32)).chain(
            (0..3).map(|m| {
                let at = [52, 56, 60][m as usize];
                (PARAM_COUNT as i32 + m, i32_at(&state, at) as f32)
            }),
        ),
    );
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
    })
}

/// `lynx::banks::granulizerBank`.
pub fn bank() -> Vec<BankPreset> {
    vec![
        make("Init Grains", "Init", &["default"], &[], (0, 0, 0)),
        make("Smooth Stretch", "Stretch", &["slow", "smooth"], &[(ATTACK, 380), (HOLD, 160), (GRAIN_SPACING, 420), (WAVE_SPACING, 140), (STEREO, 24), (LOOP, 1)], (0, 0, 0)),
        make("Half Time", "Stretch", &["half speed"], &[(ATTACK, 260), (HOLD, 120), (GRAIN_SPACING, 600), (WAVE_SPACING, 300), (LOOP, 1)], (0, 0, 0)),
        make("Double Time", "Stretch", &["fast"], &[(ATTACK, 120), (HOLD, 60), (GRAIN_SPACING, 480), (WAVE_SPACING, 960)], (0, 0, 0)),
        make("Frozen Pad", "Pad", &["freeze", "drone"], &[(ATTACK, 500), (HOLD, 300), (GRAIN_SPACING, 350), (WAVE_SPACING, 40), (RANDOMNESS, 60), (STEREO, 48), (FREEZE, 1), (LOOP, 1)], (0, 0, 0)),
        make("Shimmer Cloud", "Pad", &["random", "wide"], &[(ATTACK, 440), (HOLD, 200), (GRAIN_SPACING, 300), (WAVE_SPACING, 220), (DEPTH, 160), (SPEED, 40), (RANDOMNESS, 200), (STEREO, 64), (LOOP, 1)], (0, 0, 0)),
        make("Tape Wobble", "Texture", &["wobble", "lo-fi"], &[(ATTACK, 300), (HOLD, 150), (GRAIN_SPACING, 500), (WAVE_SPACING, 500), (DEPTH, 300), (SPEED, 16), (STEREO, 12), (LOOP, 1)], (0, 0, 0)),
        make("Backwards", "Texture", &["reverse"], &[(ATTACK, 300), (HOLD, 120), (GRAIN_SPACING, 611), (WAVE_SPACING, -611), (STEREO, 16), (START, 4000), (LOOP, 1)], (0, 0, 0)),
        make("Stutter Glitch", "Rhythm", &["stutter", "glitch"], &[(ATTACK, 50), (HOLD, 300), (GRAIN_SPACING, 1000), (WAVE_SPACING, 250), (RANDOMNESS, 120), (STEREO, 40)], (0, 0, 0)),
        make("Grain Spray", "Texture", &["spray", "random"], &[(ATTACK, 80), (HOLD, 0), (GRAIN_SPACING, 160), (WAVE_SPACING, 120), (RANDOMNESS, 256), (STEREO, 64), (LOOP, 1)], (0, 0, 0)),
        make("Key Scrub", "Keys", &["scrub", "percent"], &[(ATTACK, 220), (HOLD, 100), (GRAIN_SPACING, 400), (WAVE_SPACING, 60), (STEREO, 20), (LOOP, 1)], (0, 1, 0)),
        make("Slice Player", "Rhythm", &["slices", "transients"], &[(ATTACK, 60), (HOLD, 60), (GRAIN_SPACING, 611), (WAVE_SPACING, 611), (TRANSIENT_HOLD, 320)], (2, 3, 0)),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Fruity Granulizer's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Granulizer, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_state_is_version_seven() {
        let s = default_state();
        assert_eq!(s.len(), STATE_SIZE);
        assert_eq!(i32_at(&s, 0), 7);
        assert_eq!(&s[4..52], &DEFAULTS.map(|v| v.to_le_bytes()).concat());
        assert_eq!(&s[64..], &fl_voice_processor::default_snapshot());
        assert_eq!(i32_at(&s, 60), 0);
    }

    #[test]
    fn the_state_parser_keeps_what_a_short_stream_has() {
        let mut short = vec![0u8; 8];
        put_i32(&mut short, 0, 3);
        put_i32(&mut short, 4, 111);
        let p = parse(&short, None).unwrap();
        assert_eq!(p.p[0], 111);
        assert_eq!(p.p[11], 0xf8);
        assert_eq!((p.slice_mode, p.key_mode), (0, 0));
        // key-mode 3 without a slice mode turns on auto slicing
        let mut s = default_state();
        put_i32(&mut s, 56, 3);
        assert_eq!(parse_normalised(&s).unwrap().slice_mode, 2);
    }

    #[test]
    fn knobs_clamp_to_their_ranges_and_modes_to_their_lists() {
        let mut s = default_state();
        assert!(set_param(&mut s, WAVE_SPACING, -9999));
        assert_eq!(param(&s, WAVE_SPACING), Some(-1000));
        assert!(set_param(&mut s, ATTACK, 9999));
        assert_eq!(param(&s, ATTACK), Some(500));
        assert!(set_mode(&mut s, 1, 99));
        assert_eq!(i32_at(&s, 56), 3);
        assert!(!set_param(&mut s, 12, 0));
        assert!(!set_mode(&mut s, 3, 0));
        assert_eq!(param(&s, -1), None);
    }

    #[test]
    fn a_normalised_state_keeps_the_channels_snapshot() {
        let snap = vec![7u8; SNAPSHOT_SIZE];
        let mut own = default_state();
        own[64..].copy_from_slice(&snap);
        let out = normalised_state(&own, &[]);
        assert_eq!(&out[64..], &snap[..]);
        let given = vec![9u8; SNAPSHOT_SIZE];
        let out = normalised_state(&own, &given);
        assert_eq!(&out[64..], &given[..]);
        assert!(normalised_state(b"junk", &[]).is_empty());
    }

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 12);
        for preset in &bank {
            let mut c = ChannelDef { instrument: InstrumentKind::Granulizer, ..ChannelDef::default() };
            preset.apply(&mut c);
            let state = c.plugin_state.vec();
            assert_eq!(state.len(), STATE_SIZE, "{}", preset.name);
            assert_eq!(i32_at(state, 0), 7);
            for (index, value) in preset.params.iter() {
                let got = if index < PARAM_COUNT as i32 {
                    param(state, index)
                } else {
                    Some(i32_at(state, [52, 56, 60][index as usize - PARAM_COUNT]))
                };
                assert_eq!(got.unwrap() as f32, value, "{} param {index}", preset.name);
            }
        }
    }

    #[test]
    fn init_grains_is_the_plugins_defaults() {
        let mut c = ChannelDef::default();
        bank()[0].apply(&mut c);
        let s = c.plugin_state.vec();
        for (k, v) in DEFAULTS.iter().enumerate() {
            assert_eq!(param(s, k as i32), Some(*v));
        }
        assert_eq!((i32_at(s, 52), i32_at(s, 56), i32_at(s, 60)), (0, 0, 0));
    }

    #[test]
    fn the_special_presets_keep_their_values() {
        let find = |name: &str| bank().into_iter().find(|p| p.name == name).unwrap();
        let mut c = ChannelDef::default();
        find("Backwards").apply(&mut c);
        let s = c.plugin_state.vec();
        assert_eq!(param(s, WAVE_SPACING), Some(-611));
        assert_eq!(param(s, START), Some(4000));
        find("Slice Player").apply(&mut c);
        let s = c.plugin_state.vec();
        assert_eq!((i32_at(s, 52), i32_at(s, 56), i32_at(s, 60)), (2, 3, 0));
        assert_eq!(param(s, TRANSIENT_HOLD), Some(320));
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_banks::has_bank(InstrumentKind::Granulizer));
        assert_eq!(lynx_banks::bank_of(InstrumentKind::Granulizer).unwrap().len(), 12);
    }
}
