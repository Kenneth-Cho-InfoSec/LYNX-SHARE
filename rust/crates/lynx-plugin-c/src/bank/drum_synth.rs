//! Port of `src/core/DrumBanks.cpp`'s DrumSynth Live kits and the DrumSynth part of `src/core/BankStates.cpp`: a kit
//! is patches of 38 raw integers on keys; `drum_synth_params` lays them over the 120 patch slots (one-octave kits
//! repeated every 12 keys), as FL's own kits repeat theirs. The engine is `lynx-dsp-f`'s `drum_synth_live`.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_dsp_f::drum_synth_live::{
    key_to_slot, DRUM_SYNTH_EDITOR_KEY_INDEX, DRUM_SYNTH_PATCHES, DRUM_SYNTH_PATCH_PARAMS, DRUM_SYNTH_PARAM_COUNT,
};
use lynx_platform::lynx_banks;

use super::{BankPreset, ParamTable};

const ANALOG_KIT: &[(i32, [i32; 38])] = &[
    (48, [128, 0, 0, 0, 170, 96, 40, 84, 80, 64, 500, 64, 0, 64, 0, -1, 0, 64, 0, 64, 64, 64, 0, 20, 1, 0, 8, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (50, [128, 0, 0, 0, 330, 80, 30, 66, 66, 40, 640, 90, 0, 72, 76, -1, 0, 64, 0, 64, 64, 64, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (51, [128, 0, 0, 0, 0, 64, 64, 64, 0, 64, 600, 80, 0, 68, 84, -1, 0, 64, 4, 40, 50, 64, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (52, [128, 8, 0, 0, 500, 64, 64, 64, 0, 64, 880, 110, 0, 56, 78, -1, 0, 64, 0, 64, 64, 64, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (54, [128, 8, 0, 0, 500, 64, 64, 64, 0, 64, 860, 110, 0, 84, 72, -1, 0, 64, 0, 64, 64, 64, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (53, [128, 0, 0, 0, 260, 90, 45, 78, 88, 64, 500, 64, 0, 64, 0, -1, 0, 64, 0, 64, 64, 64, 0, 10, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (55, [128, 0, 0, 0, 320, 90, 45, 74, 88, 64, 500, 64, 0, 64, 0, -1, 0, 64, 0, 64, 64, 64, 0, 10, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (56, [128, 0, 0, 0, 520, 64, 10, 48, 80, 64, 760, 70, 0, 44, 60, -1, 0, 64, 0, 64, 64, 64, 0, 40, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (57, [128, 0, 0, 0, 575, 64, 64, 74, 78, 64, 640, 20, 0, 72, 60, -1, 0, 64, 0, 64, 64, 64, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 60, -1, 0, 0, 0]),
];

const DEEP_ELECTRO: &[(i32, [i32; 38])] = &[
    (48, [128, 0, 0, 0, 150, 100, 48, 96, 82, 64, 500, 64, 0, 64, 0, -1, 0, 64, 0, 64, 64, 90, 0, 10, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (50, [128, 0, 0, 0, 380, 96, 24, 52, 58, 64, 700, 100, 0, 56, 80, -1, 0, 64, 0, 64, 64, 64, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (52, [128, 0, 0, 0, 500, 64, 64, 64, 0, 64, 900, 118, 0, 26, 80, -1, 0, 64, 0, 64, 64, 64, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (54, [128, 0, 0, 0, 500, 64, 64, 64, 0, 64, 900, 118, 0, 72, 70, -1, 0, 64, 0, 64, 64, 64, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (51, [128, 0, 0, 0, 500, 64, 64, 64, 0, 64, 560, 90, 0, 46, 82, -1, 0, 64, 4, 18, 26, 64, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
    (57, [128, 0, 0, 0, 600, 64, 70, 80, 60, 64, 500, 64, 0, 64, 0, -1, 0, 64, 0, 64, 64, 64, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0]),
];

fn put(m: &mut [f32], patch: &(i32, [i32; 38]), key: i32) {
    let slot = key_to_slot(key);
    if slot < 0 {
        return;
    }
    let at = DRUM_SYNTH_PATCH_PARAMS * slot as usize;
    for (i, v) in patch.1.iter().enumerate().take(DRUM_SYNTH_PATCH_PARAMS) {
        m[at + i] = *v as f32;
    }
}

/// `lynx::bankstates::drumSynthParams`.
pub fn drum_synth_params(patches: &[(i32, [i32; 38])]) -> Vec<f32> {
    let mut m = vec![0.0f32; DRUM_SYNTH_PARAM_COUNT];
    for slot in 0..DRUM_SYNTH_PATCHES {
        let p = &mut m[DRUM_SYNTH_PATCH_PARAMS * slot..DRUM_SYNTH_PATCH_PARAMS * (slot + 1)];
        p[4] = 500.0;
        p[10] = 500.0;
        p[15] = -1.0;
        for i in [5, 6, 7, 8, 9, 11, 12, 13, 14, 17, 19, 20, 21] {
            p[i] = 64.0;
        }
        p[35] = 50.0;
        p[37] = 64.0;
    }
    let mut editor_key = 60;
    // one-octave kits are repeated every 12 keys, as FL's 24-patch kit repeats over the 120 keys
    for key in 0..DRUM_SYNTH_PATCHES as i32 {
        for patch in patches {
            if ((patch.0 % 12) + 12) % 12 == ((key % 12) + 12) % 12 {
                put(&mut m, patch, key);
                break;
            }
        }
    }
    for (n, patch) in patches.iter().enumerate() {
        // (a patch on its own key wins over a repeat)
        if key_to_slot(patch.0) < 0 {
            continue;
        }
        if n == 0 {
            editor_key = patch.0;
        }
        put(&mut m, patch, patch.0);
    }
    m[DRUM_SYNTH_EDITOR_KEY_INDEX] = editor_key as f32;
    m[DRUM_SYNTH_EDITOR_KEY_INDEX + 1] = 4.0; // state version (informational)
    m
}

fn make(name: &str, patches: &[(i32, [i32; 38])]) -> BankPreset {
    let state = drum_synth_params(patches);
    let params = ParamTable::from_pairs(state.iter().enumerate().map(|(i, v)| (i as i32, *v)));
    BankPreset::new(name, "Kit", vec!["kit".to_owned(), "analog".to_owned()], params, move |c: &mut ChannelDef| {
        c.model_params = state.clone();
    })
}

/// `lynx::banks::drumSynthBank`.
pub fn bank() -> Vec<BankPreset> {
    vec![make("Analog Kit", ANALOG_KIT), make("Deep Electro", DEEP_ELECTRO)]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers DrumSynth Live's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Drumsynth, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 2);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Drumsynth, ..ChannelDef::default() };
            preset.apply(&mut channel);
            assert_eq!(channel.model_params.len(), DRUM_SYNTH_PARAM_COUNT);
            for (index, value) in preset.params.iter() {
                assert_eq!(channel.model_params[index as usize], value, "{} param {index}", preset.name);
            }
            assert_eq!(channel.model_params[DRUM_SYNTH_EDITOR_KEY_INDEX + 1], 4.0);
        }
    }

    #[test]
    fn a_kit_lands_on_its_keys_and_repeats_every_octave() {
        let m = drum_synth_params(ANALOG_KIT);
        let at = |key: i32, i: usize| m[DRUM_SYNTH_PATCH_PARAMS * key_to_slot(key) as usize + i];
        // the first patch is on key 48 and repeats on 60 (its C one octave up)
        assert_eq!(at(48, 0), ANALOG_KIT[0].1[0] as f32);
        assert_eq!(at(60, 0), ANALOG_KIT[0].1[0] as f32);
        assert_eq!(m[DRUM_SYNTH_EDITOR_KEY_INDEX], 48.0);
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Drumsynth));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Drumsynth, "DrumSynth").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Drumsynth);
        assert_eq!(default.model_params.len(), DRUM_SYNTH_PARAM_COUNT);
    }
}
