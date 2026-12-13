//! Port of `src/core/BankStates.{h,cpp}`: channel states built from parameter
//! values for LYNX's own preset banks of FL's drum and physical-model engines.
//! No FL preset is copied or converted.

use lynx_core::cowvector::CowVector;
use lynx_core::song::channel::{ChannelDef, InstrumentKind};

// Minimal views of constants from core/DrumSynthLive.h and core/PhysicalModels.h.
pub const DRUM_SYNTH_PATCHES: i32 = 120;
pub const DRUM_SYNTH_PATCH_PARAMS: i32 = 38;
pub const DRUM_SYNTH_PARAM_COUNT: i32 = DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS + 2;
pub const DRUM_SYNTH_EDITOR_KEY_INDEX: i32 = DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS;
pub const DRUMPAD_PARAM_COUNT: usize = 38;
pub const SAKURA_PARAM_COUNT: usize = 146;

fn put32(state: &mut Vec<u8>, value: u32) {
    for i in 0..4 {
        state.push((value >> (8 * i)) as u8);
    }
}

fn put_float(state: &mut Vec<u8>, value: f32) {
    put32(state, value.to_bits());
}

/// Key → DrumSynth Live patch slot (FL repeats its kit over the 120 keys).
pub fn drum_synth_key_to_slot(key: i32) -> i32 {
    let slot = if (48..=71).contains(&key) {
        key - 48
    } else if key < 48 {
        key + 24
    } else {
        key
    };
    if (0..DRUM_SYNTH_PATCHES).contains(&slot) { slot } else { -1 }
}

pub fn fruit_kick_state(params: &[i32]) -> Vec<u8> {
    let mut state = Vec::new();
    put32(&mut state, 0); // version 0: six parameters, no envelope snapshot
    for i in 0..6 {
        put32(&mut state, params.get(i).copied().unwrap_or(0) as u32);
    }
    state
}

pub fn plucked_state(params: &[i32]) -> Vec<u8> {
    let mut state = Vec::new();
    for i in 0..5 {
        put32(&mut state, params.get(i).copied().unwrap_or(0) as u32);
    }
    state
}

/// A Drumaxx pad: its Drumpad-style voice and the pad's own settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumaxxPad {
    pub name: String,
    /// 38 values as Drumpad's (index 0/1: retriggers, 30…33: morph targets, raw)
    pub voice: Vec<f32>,
    pub volume: f32,
    pub pan: f32,
    pub key: i32,
    pub mute: bool,
}

impl DrumaxxPad {
    pub fn new() -> Self {
        Self { volume: 0.8, pan: 0.5, key: 36, ..Default::default() }
    }
}

/// A Drumaxx kit state (DMS4 stream): name, 720 parameters, 16 empty patterns,
/// pad names, cut groups and output buses.
pub fn drumaxx_state(
    kit_name: &str,
    pads: &[DrumaxxPad],
    master: f32,
    limiter: bool,
    limiter_drive: f32,
    eq: &[f32],
) -> Vec<u8> {
    const PAD_COUNT: usize = 16;
    const PAD_PARAMS: usize = 44;
    const PARAM_COUNT: usize = 720;
    let mut params = vec![0.0f32; PARAM_COUNT];
    for pad in 0..PAD_COUNT {
        let p = &mut params[pad * PAD_PARAMS..(pad + 1) * PAD_PARAMS];
        p[1] = 0.5; // pan centre
        p[4] = 0.0; // key: an unused pad is on key 0, as in FL's Default Kit
        let Some(settings) = pads.get(pad) else { continue };
        p[0] = settings.volume;
        p[1] = settings.pan;
        p[2] = if settings.mute { 1.0 } else { 0.0 };
        p[4] = settings.key as f32;
        for i in 0..38.min(settings.voice.len()) {
            p[5 + i] = settings.voice[i];
        }
    }
    params[0x2c1] = master;
    params[0x2c3] = if eq.is_empty() { 0.0 } else { 1.0 };
    for band in 0..8 {
        params[0x2c4 + band] = eq.get(band).copied().unwrap_or(0.5);
    }
    params[0x2cc] = if limiter { 1.0 } else { 0.0 };
    params[0x2cd] = limiter_drive;
    params[0x2ce] = 0.5;

    let mut body = Vec::new();
    body.extend_from_slice(b"4SMD"); // tag DMS4 (little-endian 0x444d5334)
    let mut name = [0u8; 256];
    let bytes = kit_name.as_bytes();
    name[..bytes.len().min(255)].copy_from_slice(&bytes[..bytes.len().min(255)]);
    body.extend_from_slice(&name);
    for value in &params {
        put_float(&mut body, *value);
    }
    for _ in 0..PAD_COUNT {
        let mut pattern = vec![0u8; 0x402];
        pattern[0x400] = 16;
        pattern[0x401] = 100;
        body.extend_from_slice(&pattern);
    }
    let mut names = [0u8; 0x800];
    for pad in 0..PAD_COUNT.min(pads.len()) {
        let bytes = pads[pad].name.as_bytes();
        let length = bytes.len().min(127);
        names[128 * pad..128 * pad + length].copy_from_slice(&bytes[..length]);
    }
    body.extend_from_slice(&names);
    body.extend(std::iter::repeat_n(0u8, PAD_COUNT)); // cut groups
    body.extend(std::iter::repeat_n(0u8, PAD_COUNT)); // output buses

    let mut state = b"SSLF".to_vec();
    put32(&mut state, body.len() as u32);
    state.extend_from_slice(&body);
    state
}

/// A DrumSynth Live patch on a key (38 raw integers).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumSynthPatch {
    pub key: i32,
    pub values: Vec<i32>,
}

/// Patches on keys → modelParams (patch slots for the keys, the others silent).
pub fn drum_synth_params(patches: &[DrumSynthPatch]) -> Vec<f32> {
    let mut model = vec![0.0f32; DRUM_SYNTH_PARAM_COUNT as usize];
    for slot in 0..DRUM_SYNTH_PATCHES as usize {
        let p = &mut model[slot * DRUM_SYNTH_PATCH_PARAMS as usize..(slot + 1) * DRUM_SYNTH_PATCH_PARAMS as usize];
        p[4] = 500.0;
        p[10] = 500.0;
        p[15] = -1.0;
        for index in [5, 6, 7, 8, 9, 11, 12, 13, 14, 17, 19, 20, 21] {
            p[index] = 64.0;
        }
        p[35] = 50.0;
        p[37] = 64.0;
    }
    let put = |model: &mut [f32], patch: &DrumSynthPatch, key: i32| {
        let slot = drum_synth_key_to_slot(key);
        if slot < 0 {
            return;
        }
        let base = DRUM_SYNTH_PATCH_PARAMS as usize * slot as usize;
        for i in 0..DRUM_SYNTH_PATCH_PARAMS as usize {
            if let Some(value) = patch.values.get(i) {
                model[base + i] = *value as f32;
            }
        }
    };
    let mut editor_key = 60;
    // LYNX's kits are one-octave kits, repeated every 12 keys.
    for key in 0..DRUM_SYNTH_PATCHES {
        for patch in patches {
            if patch.key.rem_euclid(12) == key.rem_euclid(12) {
                put(&mut model, patch, key);
                break;
            }
        }
    }
    for (index, patch) in patches.iter().enumerate() {
        if drum_synth_key_to_slot(patch.key) < 0 {
            continue;
        }
        if index == 0 {
            editor_key = patch.key;
        }
        put(&mut model, patch, patch.key);
    }
    model[DRUM_SYNTH_EDITOR_KEY_INDEX as usize] = editor_key as f32;
    model[DRUM_SYNTH_EDITOR_KEY_INDEX as usize + 1] = 4.0; // state version
    model
}

/// A channel of `kind` from a list of parameter values (the bank audit tool's
/// text format); `None` for another kind or too few values.
pub fn channel_for(kind: &str, values: &[f32], name: &str) -> Option<ChannelDef> {
    let ints = || values.iter().map(|value| *value as i32).collect::<Vec<_>>();
    let mut def = ChannelDef::default();
    if kind == "fruitkick" && values.len() >= 6 {
        def.instrument = InstrumentKind::Fruitkick;
        def.plugin_state = CowVector::from_vec(fruit_kick_state(&ints()));
    } else if kind == "plucked" && values.len() >= 5 {
        def.instrument = InstrumentKind::Plucked;
        def.plugin_state = CowVector::from_vec(plucked_state(&ints()));
    } else if kind == "drumpad" && values.len() >= DRUMPAD_PARAM_COUNT {
        def.instrument = InstrumentKind::Drumpad;
        def.model_params = values[..DRUMPAD_PARAM_COUNT].to_vec();
    } else if kind == "sakura" && values.len() >= 114 {
        def.instrument = InstrumentKind::Sakura;
        def.model_params = vec![0.0; SAKURA_PARAM_COUNT];
        def.model_params[..114].copy_from_slice(&values[..114]);
    } else if kind == "drumaxx" && !values.is_empty() && values.len() % 41 == 0 {
        let mut pads = Vec::new();
        for at in (0..values.len()).step_by(41) {
            if pads.len() >= 16 {
                break;
            }
            pads.push(DrumaxxPad {
                key: values[at] as i32,
                volume: values[at + 1],
                pan: values[at + 2],
                voice: values[at + 3..at + 41].to_vec(),
                ..Default::default()
            });
        }
        def.instrument = InstrumentKind::Drumaxx;
        def.plugin_state = CowVector::from_vec(drumaxx_state(
            if name.is_empty() { "LYNX" } else { name },
            &pads,
            0.38,
            true,
            0.3,
            &[],
        ));
    } else if kind == "drumsynth" && !values.is_empty() && values.len() % 39 == 0 {
        let mut patches = Vec::new();
        for at in (0..values.len()).step_by(39) {
            patches.push(DrumSynthPatch {
                key: values[at] as i32,
                values: values[at + 1..at + 39]
                    .iter()
                    .map(|value| value.round() as i32)
                    .collect(),
            });
        }
        def.instrument = InstrumentKind::Drumsynth;
        def.model_params = drum_synth_params(&patches);
    } else {
        return None;
    }
    Some(def)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(bytes: &[u8]) -> Vec<u32> {
        bytes
            .chunks(4)
            .map(|chunk| u32::from_le_bytes(chunk.try_into().unwrap()))
            .collect()
    }

    #[test]
    fn fruit_kick_and_plucked_states() {
        let kick = fruit_kick_state(&[100, -500, 70, 130, 20, 5]);
        assert_eq!(kick.len(), 4 + 6 * 4);
        assert_eq!(words(&kick), vec![0, 100, -500i32 as u32, 70, 130, 20, 5]);
        assert_eq!(fruit_kick_state(&[1, 2]), {
            let mut expected = vec![0u8; 4];
            for value in [1u32, 2, 0, 0, 0, 0] {
                expected.extend_from_slice(&value.to_le_bytes());
            }
            expected
        });
        let pluck = plucked_state(&[200, 30, 1, 0, 1]);
        assert_eq!(words(&pluck), vec![200, 30, 1, 0, 1]);
    }

    #[test]
    fn drumaxx_state_is_a_dms4_stream() {
        let mut pads = vec![DrumaxxPad::new(); 3];
        pads[2].name = "Pad 3".into();
        pads[2].voice = vec![0.25; 38];
        pads[2].voice[29] = 0.75;
        let state = drumaxx_state("LYNX test", &pads, 0.38, true, 0.3, &[0.4, 0.6]);
        assert_eq!(&state[..4], b"SSLF");
        let body_size = u32::from_le_bytes(state[4..8].try_into().unwrap()) as usize;
        assert_eq!(body_size, state.len() - 8);
        assert_eq!(&state[8..12], b"4SMD");
        assert_eq!(&state[12..21], b"LYNX test");
        // pad 2's voice starts at pad·44 + 5, after the 256-byte name and 720 floats.
        let params = 12 + 256;
        let voice = params + 4 * (2 * 44 + 5 + 29);
        assert_eq!(f32::from_le_bytes(state[voice..voice + 4].try_into().unwrap()), 0.75);
        let names = params + 4 * 720 + 16 * 0x402;
        assert_eq!(&state[names + 2 * 128..names + 2 * 128 + 5], b"Pad 3");
    }

    #[test]
    fn drum_synth_slots_and_repeats() {
        assert_eq!(drum_synth_key_to_slot(48), 0);
        assert_eq!(drum_synth_key_to_slot(71), 23);
        assert_eq!(drum_synth_key_to_slot(72), 72);
        assert_eq!(drum_synth_key_to_slot(47), 71);
        assert_eq!(drum_synth_key_to_slot(-25), -1);

        let patches = vec![
            DrumSynthPatch { key: 48, values: vec![10; 38] },
            DrumSynthPatch { key: 60, values: vec![20; 38] },
        ];
        let model = drum_synth_params(&patches);
        let level = |key: i32| model[DRUM_SYNTH_PATCH_PARAMS as usize * drum_synth_key_to_slot(key) as usize];
        assert_eq!(level(48), 10.0);
        assert_eq!(level(60), 20.0);
        assert_eq!(level(36), 10.0);
        assert_eq!(level(72), 10.0);
        assert_eq!(level(49), 0.0);
        assert_eq!(model[DRUM_SYNTH_EDITOR_KEY_INDEX as usize], 48.0);
    }

    #[test]
    fn channels_from_values() {
        let kick = channel_for("fruitkick", &[100.0, -500.0, 70.0, 130.0, 20.0, 5.0], "").unwrap();
        assert_eq!(kick.instrument, InstrumentKind::Fruitkick);
        assert_eq!(kick.plugin_state.as_slice().len(), 28);
        assert!(channel_for("fruitkick", &[1.0], "").is_none());
        assert!(channel_for("unknown", &[1.0; 40], "").is_none());

        let pad = channel_for("drumpad", &[0.5; 38], "").unwrap();
        assert_eq!(pad.instrument, InstrumentKind::Drumpad);
        assert_eq!(pad.model_params.len(), 38);

        let sakura = channel_for("sakura", &[0.25; 114], "").unwrap();
        assert_eq!(sakura.instrument, InstrumentKind::Sakura);
        assert_eq!(sakura.model_params.len(), SAKURA_PARAM_COUNT);
        assert_eq!(sakura.model_params[0], 0.25);
        assert_eq!(sakura.model_params[120], 0.0);

        let maxx = channel_for("drumaxx", &[0.5; 82], "Kit").unwrap();
        assert_eq!(maxx.instrument, InstrumentKind::Drumaxx);
        assert_eq!(&maxx.plugin_state.as_slice()[..4], b"SSLF");

        let dsl = channel_for("drumsynth", &[0.0; 39], "").unwrap();
        assert_eq!(dsl.instrument, InstrumentKind::Drumsynth);
        assert_eq!(dsl.model_params.len(), DRUM_SYNTH_PARAM_COUNT as usize);
    }
}
