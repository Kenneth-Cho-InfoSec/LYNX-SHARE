//! Port of `src/core/SimSynthBank.cpp`: LYNX's own SimSynth presets. Each preset starts from the plugin as FL creates
//! it (`simsynth::defaultState`) and sets FL's 58 host parameters; the editor's knob laws are the front-end's
//! (`hostParam` / `setHostParam`). The engine itself is not in this workspace, so the state reader / writer used by
//! the bank is ported here from `src/core/SimSynth.cpp`'s front-end section.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

use super::{set_plugin_state, BankPreset, ParamTable};

const NUM_P: usize = 45;
const NUM_S: usize = 19;
const STATE_BYTES: usize = 564;
const S_OFFSET: usize = 0x168 + NUM_S * 4;

struct HostParam {
    kind: i32, // 1 knob, 0 switch, 2 wave selector
    index: usize,
    scale: i32,
}

const K: i32 = 1;
const SW: i32 = 0;
const WV: i32 = 2;
const HOST_PARAMS: [HostParam; 58] = [
    HostParam { kind: K, index: 3, scale: 65535 }, HostParam { kind: K, index: 4, scale: 65535 },
    HostParam { kind: K, index: 5, scale: 65535 }, HostParam { kind: K, index: 10, scale: 65535 },
    HostParam { kind: K, index: 11, scale: 65535 }, HostParam { kind: K, index: 12, scale: 65535 },
    HostParam { kind: K, index: 17, scale: 65535 }, HostParam { kind: K, index: 18, scale: 65535 },
    HostParam { kind: K, index: 19, scale: 65535 }, HostParam { kind: K, index: 21, scale: 65535 },
    HostParam { kind: K, index: 22, scale: 65535 }, HostParam { kind: K, index: 26, scale: 65535 },
    HostParam { kind: K, index: 27, scale: 65535 }, HostParam { kind: K, index: 28, scale: 65535 },
    HostParam { kind: K, index: 29, scale: 65535 }, HostParam { kind: K, index: 32, scale: 65535 },
    HostParam { kind: K, index: 33, scale: 65535 }, HostParam { kind: K, index: 35, scale: 65535 },
    HostParam { kind: K, index: 36, scale: 65535 }, HostParam { kind: K, index: 37, scale: 65535 },
    HostParam { kind: K, index: 38, scale: 65535 }, HostParam { kind: K, index: 39, scale: 65535 },
    HostParam { kind: K, index: 41, scale: 65535 }, HostParam { kind: K, index: 42, scale: 65535 },
    HostParam { kind: K, index: 43, scale: 65535 }, HostParam { kind: K, index: 44, scale: 65535 },
    HostParam { kind: K, index: 0, scale: 65535 }, HostParam { kind: K, index: 1, scale: 20160 },
    HostParam { kind: K, index: 2, scale: 65535 }, HostParam { kind: K, index: 7, scale: 65535 },
    HostParam { kind: K, index: 8, scale: 20160 }, HostParam { kind: K, index: 9, scale: 65535 },
    HostParam { kind: K, index: 14, scale: 65535 }, HostParam { kind: K, index: 15, scale: 20160 },
    HostParam { kind: K, index: 16, scale: 65535 }, HostParam { kind: K, index: 30, scale: 65535 },
    HostParam { kind: SW, index: 18, scale: 0 }, HostParam { kind: SW, index: 13, scale: 0 },
    HostParam { kind: SW, index: 16, scale: 0 }, HostParam { kind: SW, index: 12, scale: 0 },
    HostParam { kind: SW, index: 14, scale: 0 }, HostParam { kind: SW, index: 0, scale: 0 },
    HostParam { kind: SW, index: 4, scale: 0 }, HostParam { kind: SW, index: 8, scale: 0 },
    HostParam { kind: SW, index: 17, scale: 0 }, HostParam { kind: SW, index: 1, scale: 0 },
    HostParam { kind: SW, index: 2, scale: 0 }, HostParam { kind: SW, index: 3, scale: 0 },
    HostParam { kind: SW, index: 5, scale: 0 }, HostParam { kind: SW, index: 6, scale: 0 },
    HostParam { kind: SW, index: 7, scale: 0 }, HostParam { kind: SW, index: 9, scale: 0 },
    HostParam { kind: SW, index: 10, scale: 0 }, HostParam { kind: SW, index: 11, scale: 0 },
    HostParam { kind: WV, index: 6, scale: 65535 }, HostParam { kind: WV, index: 13, scale: 65535 },
    HostParam { kind: WV, index: 20, scale: 65535 }, HostParam { kind: WV, index: 24, scale: 65535 },
];

const WAVE_SELECTOR: [f64; 5] = [0.2, 0.1, 0.0, 0.4, 0.3];

const FRONT_DEFAULTS: [f64; NUM_P] = [
    0.49999237048905165, 0.5, 0.52343022812237738, 0.49999237048905165, 0.49999237048905165, 0.49999237048905165, 0.1,
    0.49999237048905165, 0.25, 0.48825818265049209, 0.49999237048905165, 0.49999237048905165, 0.49999237048905165, 0.1,
    0.77343404287785156, 0.0, 0.49999237048905165, 0.63279163805600058, 0.49999237048905165, 0.49999237048905165, 0.2, 0.0,
    0.49999237048905165, 0.5, 0.0, 0.0, 0.20543221179522392, 0.19790951400015258, 0.68494697489890899, 0.49999237048905165,
    0.36719310292210272, 0.0, 0.0, 0.0, 0.0, 0.0, 0.65624475471122301, 0.82420080872816048, 0.12108033875028611,
    0.57419699397268631, 1.0, 0.093736171511406119, 0.22262912947280078, 0.3632715342946517, 0.11326771953917754,
];
const FRONT_DEFAULT_S: [i32; NUM_S] = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

fn f64_at(state: &[u8], at: usize) -> f64 {
    f64::from_le_bytes(state[at..at + 8].try_into().unwrap())
}
fn i32_at(state: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(state[at..at + 4].try_into().unwrap())
}
fn put_f64(state: &mut [u8], at: usize, v: f64) {
    state[at..at + 8].copy_from_slice(&v.to_le_bytes());
}
fn put_i32(state: &mut [u8], at: usize, v: i32) {
    state[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// `parseState` succeeds: the bytes exist and every stored double is finite.
fn usable(state: &[u8]) -> bool {
    state.len() >= STATE_BYTES && (0..NUM_P).all(|i| f64_at(state, 8 * i).is_finite())
}

/// `simsynth::defaultState`: a complete state for a new LYNX instance, version 14.
pub fn default_state() -> Vec<u8> {
    let mut out = vec![0u8; STATE_BYTES];
    for (i, v) in FRONT_DEFAULTS.iter().enumerate() {
        put_f64(&mut out, 8 * i, *v);
    }
    for (i, v) in FRONT_DEFAULT_S.iter().enumerate() {
        put_i32(&mut out, S_OFFSET + 4 * i, *v);
    }
    put_i32(&mut out, STATE_BYTES - 4, 14);
    out
}

/// `simsynth::hostParam`: the value of host parameter `h` as FL's editor shows it.
pub fn host_param(state: &[u8], h: i32) -> Option<i32> {
    if !usable(state) || !(0..58).contains(&h) {
        return None;
    }
    let hp = &HOST_PARAMS[h as usize];
    if hp.kind == SW {
        return Some(if i32_at(state, S_OFFSET + 4 * hp.index) != 0 { 1 } else { 0 });
    }
    let x = f64_at(state, 8 * hp.index).clamp(0.0, 1.0);
    if hp.kind == WV {
        return Some(if x == 0.0 { 2 } else if x == 0.4 { 3 } else if x == 0.2 { 0 } else if x == 0.3 { 4 } else { 1 });
    }
    let v = (hp.scale as f64 * x).floor() as i32;
    Some(if hp.scale == 20160 { ((v as f64) / 420.0).round_ties_even() as i32 } else { v })
}

/// `simsynth::setHostParam`: writes host parameter `h`, clamped to its range.
pub fn set_host_param(state: &mut [u8], h: i32, value: i32) -> bool {
    if !usable(state) || !(0..58).contains(&h) {
        return false;
    }
    let hp = &HOST_PARAMS[h as usize];
    if hp.kind == SW {
        put_i32(state, S_OFFSET + 4 * hp.index, if value != 0 { 1 } else { 0 });
        return true;
    }
    let x = if hp.kind == WV {
        WAVE_SELECTOR[value.clamp(0, if h == 57 { 3 } else { 4 }) as usize]
    } else if hp.scale == 20160 {
        (420 * value.clamp(0, 48)) as f64 / 20160.0
    } else {
        value.clamp(0, 65535) as f64 / 65535.0
    };
    put_f64(state, 8 * hp.index, x);
    true
}

// the host parameter numbers of SimSynthBank.cpp
const LVL1: i32 = 0;
const LFO1: i32 = 1;
const ENV1: i32 = 2;
const LVL2: i32 = 3;
const LFO2: i32 = 4;
const ENV2: i32 = 5;
const LVL3: i32 = 6;
const LFO3: i32 = 7;
const ENV3: i32 = 8;
const LFO_DELAY: i32 = 9;
const LFO_RATE: i32 = 10;
const CUTOFF: i32 = 11;
const EMPHASIS: i32 = 12;
const F_ENV: i32 = 13;
const F_LFO: i32 = 14;
const HIGH: i32 = 15;
const BAND: i32 = 16;
const ATT: i32 = 17;
const DEC: i32 = 18;
const SUS: i32 = 19;
const REL: i32 = 20;
const VEL: i32 = 21;
const F_ATT: i32 = 22;
const F_DEC: i32 = 23;
const F_SUS: i32 = 24;
const F_REL: i32 = 25;
const SHAPE1: i32 = 26;
const COARSE1: i32 = 27;
const FINE1: i32 = 28;
const SHAPE2: i32 = 29;
const COARSE2: i32 = 30;
const FINE2: i32 = 31;
const SHAPE3: i32 = 32;
const COARSE3: i32 = 33;
const FINE3: i32 = 34;
const KEY_TRACK: i32 = 35;
const CHORUS: i32 = 36;
const RETRIGGER: i32 = 37;
const TRACK_AMP: i32 = 38;
const LFO_ON: i32 = 39;
const FILTER_ON: i32 = 40;
const ON1: i32 = 41;
const ON2: i32 = 42;
const ON3: i32 = 43;
const RING: i32 = 44;
const OCT1A: i32 = 45;
const OCT1B: i32 = 46;
const WARM1: i32 = 47;
const OCT2A: i32 = 48;
const OCT2B: i32 = 49;
const WARM2: i32 = 50;
const OCT3A: i32 = 51;
const OCT3B: i32 = 52;
const WARM3: i32 = 53;
const WAVE1: i32 = 54;
const WAVE2: i32 = 55;
const WAVE3: i32 = 56;
const LFO_SHAPE: i32 = 57;

fn is_knob(h: i32) -> bool {
    h < 36 && h != COARSE1 && h != COARSE2 && h != COARSE3
}

fn lround(v: f32) -> i32 {
    v.round() as i32
}

fn make(name: &str, category: &str, tags: &[&str], values: &[(i32, f32)]) -> BankPreset {
    let mut state = default_state();
    // a clean start: the three oscillators centred, the filter open and on, no modulation
    for &(h, v) in &[
        (LVL1, 0.7f32), (LVL2, 0.0), (LVL3, 0.0), (LFO1, 0.5), (LFO2, 0.5), (LFO3, 0.5), (ENV1, 0.5), (ENV2, 0.5),
        (ENV3, 0.5), (FINE1, 0.5), (FINE2, 0.5), (FINE3, 0.5), (F_ENV, 0.5), (F_LFO, 0.5), (HIGH, 0.0), (BAND, 0.0),
        (CUTOFF, 1.0), (EMPHASIS, 0.0), (KEY_TRACK, 0.0), (VEL, 0.5),
    ] {
        set_host_param(&mut state, h, lround(v * 65535.0));
    }
    for h in [COARSE1, COARSE2, COARSE3] {
        set_host_param(&mut state, h, 24);
    }
    for &(h, v) in &[(ON1, 1), (ON2, 0), (ON3, 0), (FILTER_ON, 1), (LFO_ON, 0), (CHORUS, 0)] {
        set_host_param(&mut state, h, v);
    }
    for &(h, v) in values {
        if is_knob(h) {
            set_host_param(&mut state, h, lround(v * 65535.0));
        } else if h == COARSE1 || h == COARSE2 || h == COARSE3 {
            set_host_param(&mut state, h, 24 + lround(v));
        } else {
            set_host_param(&mut state, h, lround(v));
        }
    }
    let params = ParamTable::from_pairs((0..58).filter_map(|h| host_param(&state, h).map(|v| (h, v as f32))));
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
    })
}

/// `lynx::banks::simSynthBank`.
pub fn bank() -> Vec<BankPreset> {
    vec![
        make("Init Pulse", "Init", &["init"], &[(WAVE1, 0.0), (SHAPE1, 0.5), (LVL1, 0.9), (ATT, 0.0), (DEC, 0.5), (SUS, 0.8), (REL, 0.15)]),
        // --- bass
        make("Analog Bass", "Bass", &["analog", "punchy"], &[
            (WAVE1, 0.0), (SHAPE1, 0.4), (ON2, 1.0), (WAVE2, 0.0), (LVL2, 0.55), (COARSE2, -12.0), (CUTOFF, 0.32),
            (EMPHASIS, 0.35), (F_ENV, 0.82), (F_ATT, 0.0), (F_DEC, 0.28), (F_SUS, 0.1), (F_REL, 0.2), (ATT, 0.0),
            (DEC, 0.4), (SUS, 0.6), (REL, 0.12), (TRACK_AMP, 0.0),
        ]),
        make("Warm Sine Sub", "Bass", &["sub", "round"], &[
            (WAVE1, 4.0), (SHAPE1, 0.2), (LVL1, 0.85), (ON2, 1.0), (WAVE2, 2.0), (LVL2, 0.35), (COARSE2, 12.0),
            (CUTOFF, 0.45), (ATT, 0.0), (DEC, 0.5), (SUS, 0.85), (REL, 0.12),
        ]),
        make("Resonant Squelch", "Bass", &["acid", "resonant"], &[
            (WAVE1, 0.0), (SHAPE1, 0.5), (CUTOFF, 0.2), (EMPHASIS, 0.75), (F_ENV, 0.92), (F_DEC, 0.22),
            (F_SUS, 0.0), (F_REL, 0.15), (ATT, 0.0), (DEC, 0.5), (SUS, 0.75), (REL, 0.1),
        ]),
        // --- lead
        make("Warm Sync Lead", "Lead", &["lead", "warm"], &[
            (WAVE1, 0.0), (SHAPE1, 0.3), (WARM1, 1.0), (ON2, 1.0), (WAVE2, 0.0), (LVL2, 0.6), (FINE2, 0.56),
            (CUTOFF, 0.62), (EMPHASIS, 0.25), (F_ENV, 0.66), (F_DEC, 0.4), (F_SUS, 0.5), (LFO_ON, 1.0),
            (LFO_SHAPE, 2.0), (LFO_RATE, 0.45), (LFO_DELAY, 0.4), (LFO1, 0.53), (LFO2, 0.53), (ATT, 0.02),
            (DEC, 0.5), (SUS, 0.85), (REL, 0.2), (CHORUS, 1.0),
        ]),
        make("Square Chip Lead", "Lead", &["square", "8-bit"], &[
            (WAVE1, 0.0), (SHAPE1, 0.5), (OCT1A, 1.0), (CUTOFF, 0.9), (ATT, 0.0), (DEC, 0.4), (SUS, 0.7),
            (REL, 0.12), (LFO_ON, 1.0), (LFO_SHAPE, 0.0), (LFO_RATE, 0.6), (LFO_DELAY, 0.5), (LFO1, 0.52),
        ]),
        make("Ring Lead", "Lead", &["ring", "metallic"], &[
            (WAVE1, 2.0), (LVL1, 1.0), (ON2, 1.0), (WAVE2, 2.0), (LVL2, 0.95), (COARSE2, 7.0), (RING, 1.0),
            (CUTOFF, 0.7), (EMPHASIS, 0.2), (ATT, 0.0), (DEC, 0.45), (SUS, 0.7), (REL, 0.2),
        ]),
        // --- pad
        make("String Pad", "Pad", &["strings", "slow"], &[
            (WAVE1, 0.0), (SHAPE1, 0.25), (LVL1, 0.6), (WARM1, 1.0), (ON2, 1.0), (WAVE2, 0.0), (SHAPE2, 0.35),
            (WARM2, 1.0), (LVL2, 0.52), (FINE2, 0.53), (CUTOFF, 0.55), (EMPHASIS, 0.1), (ATT, 0.62), (DEC, 0.6),
            (SUS, 0.85), (REL, 0.45), (LFO_ON, 1.0), (LFO_SHAPE, 2.0), (LFO_RATE, 0.3), (LFO1, 0.52), (CHORUS, 1.0),
        ]),
        make("Glass Pad", "Pad", &["airy", "bright"], &[
            (WAVE1, 4.0), (SHAPE1, 0.6), (OCT1A, 1.0), (ON2, 1.0), (WAVE2, 1.0), (LVL2, 0.5), (COARSE2, 12.0),
            (FINE2, 0.54), (CUTOFF, 0.6), (HIGH, 0.25), (ATT, 0.55), (DEC, 0.6), (SUS, 0.8), (REL, 0.5),
            (LFO_ON, 1.0), (LFO_SHAPE, 2.0), (LFO_RATE, 0.25), (F_LFO, 0.6), (CHORUS, 1.0),
        ]),
        make("Sweep Pad", "Pad", &["sweep", "filter"], &[
            (WAVE1, 0.0), (SHAPE1, 0.45), (LVL1, 0.62), (WARM1, 1.0), (ON2, 1.0), (WAVE2, 0.0), (LVL2, 0.5),
            (COARSE2, -12.0), (CUTOFF, 0.3), (EMPHASIS, 0.45), (F_ENV, 0.72), (F_ATT, 0.6), (F_DEC, 0.7),
            (F_SUS, 0.4), (F_REL, 0.5), (ATT, 0.45), (DEC, 0.6), (SUS, 0.9), (REL, 0.45), (CHORUS, 1.0),
        ]),
        // --- pluck / keys
        make("Bright Pluck", "Pluck", &["pluck", "short"], &[
            (WAVE1, 0.0), (SHAPE1, 0.35), (LVL1, 0.95), (ON2, 1.0), (WAVE2, 2.0), (LVL2, 0.7), (COARSE2, 12.0),
            (CUTOFF, 0.3), (EMPHASIS, 0.3), (F_ENV, 0.88), (F_DEC, 0.25), (F_SUS, 0.0), (F_REL, 0.2), (ATT, 0.0),
            (DEC, 0.32), (SUS, 0.0), (REL, 0.25), (CHORUS, 1.0),
        ]),
        make("Soft Keys", "Keys", &["keys", "soft"], &[
            (WAVE1, 1.0), (ON2, 1.0), (WAVE2, 4.0), (LVL2, 0.5), (COARSE2, 12.0), (CUTOFF, 0.55), (F_ENV, 0.66),
            (F_DEC, 0.4), (F_SUS, 0.2), (ATT, 0.0), (DEC, 0.5), (SUS, 0.35), (REL, 0.3), (VEL, 0.7),
        ]),
        make("Toy Organ", "Keys", &["organ", "retro"], &[
            (WAVE1, 2.0), (OCT1A, 1.0), (OCT1B, 1.0), (ON2, 1.0), (WAVE2, 0.0), (SHAPE2, 0.5), (LVL2, 0.4),
            (COARSE2, 19.0), (CUTOFF, 0.75), (ATT, 0.0), (DEC, 0.5), (SUS, 0.9), (REL, 0.1), (LFO_ON, 1.0),
            (LFO_SHAPE, 2.0), (LFO_RATE, 0.55), (LFO1, 0.52), (LFO2, 0.52), (CHORUS, 1.0),
        ]),
        // --- fx
        make("Noise Sweep", "FX", &["noise", "sweep"], &[
            (WAVE1, 3.0), (LVL1, 0.46), (CUTOFF, 0.15), (EMPHASIS, 0.6), (BAND, 0.4), (F_ENV, 0.85), (F_ATT, 0.65),
            (F_DEC, 0.75), (F_SUS, 0.2), (F_REL, 0.6), (ATT, 0.3), (DEC, 0.7), (SUS, 0.8), (REL, 0.55),
        ]),
        make("Random Bleeps", "FX", &["s&h", "random"], &[
            (WAVE1, 2.0), (LVL1, 1.0), (CUTOFF, 0.5), (EMPHASIS, 0.55), (LFO_ON, 1.0), (LFO_SHAPE, 3.0),
            (LFO_RATE, 0.62), (F_LFO, 0.85), (LFO1, 0.62), (ATT, 0.0), (DEC, 0.5), (SUS, 0.8), (REL, 0.3), (CHORUS, 1.0),
        ]),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers SimSynth's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Simsynth, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_state_is_the_cpp_front_end() {
        let s = default_state();
        assert_eq!(s.len(), STATE_BYTES);
        assert_eq!(f64_at(&s, 0), 0.49999237048905165);
        assert_eq!(f64_at(&s, 8 * 44), 0.11326771953917754);
        assert_eq!(i32_at(&s, S_OFFSET), 1);
        assert_eq!(i32_at(&s, STATE_BYTES - 4), 14);
        assert!(usable(&s));
        assert!(!usable(&s[..STATE_BYTES - 1]));
    }

    #[test]
    fn the_host_parameter_law_round_trips() {
        let mut s = default_state();
        for h in 0..58 {
            let before = host_param(&s, h).unwrap();
            assert!(set_host_param(&mut s, h, before));
            assert_eq!(host_param(&s, h), Some(before), "param {h}");
        }
        // a knob clamps to 0…65535, a wave selector to its list, a switch to 0 / 1
        assert!(set_host_param(&mut s, LVL1, 70000));
        assert_eq!(host_param(&s, LVL1), Some(65535));
        assert!(set_host_param(&mut s, WAVE1, 4));
        assert_eq!(host_param(&s, WAVE1), Some(4)); // wave 4 is the sine–sine⁴ mix
        assert!(set_host_param(&mut s, WAVE1, 3));
        assert_eq!(host_param(&s, WAVE1), Some(3));
        assert!(set_host_param(&mut s, ON1, 9));
        assert_eq!(host_param(&s, ON1), Some(1));
        assert!(!set_host_param(&mut s, 58, 0));
        assert_eq!(host_param(&s, -1), None);
    }

    #[test]
    fn the_wave_selector_table_is_the_cpp_one() {
        let mut s = default_state();
        for (value, x) in [(0, 0.2), (1, 0.1), (2, 0.0), (3, 0.4), (4, 0.3)] {
            set_host_param(&mut s, WAVE1, value);
            assert_eq!(f64_at(&s, 8 * HOST_PARAMS[WAVE1 as usize].index), x);
        }
    }

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 15);
        for preset in &bank {
            let mut c = ChannelDef { instrument: InstrumentKind::Simsynth, ..ChannelDef::default() };
            preset.apply(&mut c);
            let state = c.plugin_state.vec();
            assert!(usable(state), "{}", preset.name);
            for (h, v) in preset.params.iter() {
                assert_eq!(host_param(state, h), Some(v.round() as i32), "{} param {h}", preset.name);
            }
        }
    }

    #[test]
    fn init_pulse_has_the_cpp_values() {
        let mut c = ChannelDef::default();
        bank().into_iter().find(|p| p.name == "Init Pulse").unwrap().apply(&mut c);
        let s = c.plugin_state.vec();
        assert_eq!(host_param(s, WAVE1), Some(0)); // wave 0 = pulse, selected by 0.2
        assert_eq!(host_param(s, SHAPE1), Some(32768));
        assert_eq!(host_param(s, LVL1), Some(58982));
        assert_eq!(host_param(s, ATT), Some(0));
        assert_eq!(host_param(s, DEC), Some(32768));
        assert_eq!(host_param(s, SUS), Some(52428));
        assert_eq!(host_param(s, REL), Some(9830));
    }

    #[test]
    fn a_coarse_pitch_is_in_semitones_around_24() {
        let mut c = ChannelDef::default();
        bank().into_iter().find(|p| p.name == "Analog Bass").unwrap().apply(&mut c);
        let s = c.plugin_state.vec();
        assert_eq!(host_param(s, COARSE2), Some(12)); // 24 + (−12)
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_banks::has_bank(InstrumentKind::Simsynth));
        assert_eq!(lynx_banks::bank_of(InstrumentKind::Simsynth).unwrap().len(), 15);
    }
}
