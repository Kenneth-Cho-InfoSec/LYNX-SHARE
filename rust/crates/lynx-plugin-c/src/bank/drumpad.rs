//! Port of `src/core/DrumBanks.cpp`'s Drumpad bank and the Drumpad part of `src/core/BankStates.cpp` (`channelFor`):
//! a preset is Drumpad's 38 voice values, written as the channel's model parameters. The engine is not in the Rust
//! workspace yet; the values are checked against the C++ bank's own table.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

use super::{set_plugin_state, BankPreset, ParamTable};

/// `drumpadParamCount` (`core/PhysicalModels.h`).
const PARAM_COUNT: usize = 38;

const INIT: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.4f32, 0.2f32, 0.0f32, 0.85f32, 0.6f32, 0.5f32, 0.5f32,
        0.5f32, 0.4f32, 0.05f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.4f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const ROUND_KICK: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.45f32, 0.05f32, 0.0f32, 0.86f32, 0.55f32, 0.2f32, 0.5f32,
        0.5f32, 0.68f32, 0.02f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.45f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const DEEP_FLOOR: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.5f32, 0.02f32, 0.0f32, 0.9f32, 0.45f32, 0.1f32, 0.5f32,
        0.5f32, 0.82f32, 0.03f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.12f32, 0.85f32,
        0.4f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.55f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const LOW_TOM: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.4f32, 0.1f32, 0.0f32, 0.88f32, 0.6f32, 0.3f32, 0.5f32,
        0.5f32, 0.42f32, 0.04f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.45f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const HIGH_TOM: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.4f32, 0.1f32, 0.0f32, 0.86f32, 0.65f32, 0.3f32, 0.5f32,
        0.5f32, 0.28f32, 0.04f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.4f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const BODY_SNARE: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.3f32, 0.85f32, 0.0f32, 0.7f32, 0.7f32, 0.6f32, 0.5f32,
        0.6f32, 0.2f32, 0.55f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.6f32, 0.65f32, 0.5f32, 0.0f32, 0.3f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const RIM_KNOCK: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.15f32, 0.3f32, 0.0f32, 0.55f32, 0.85f32, 0.7f32, 0.5f32,
        0.5f32, 0.07f32, 0.1f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.12f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const CONGA: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.35f32, 0.15f32, 0.0f32, 0.9f32, 0.7f32, 0.45f32, 0.3f32,
        0.5f32, 0.2f32, 0.05f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const BONGO: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.3f32, 0.12f32, 0.0f32, 0.86f32, 0.75f32, 0.5f32, 0.3f32,
        0.5f32, 0.12f32, 0.05f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.35f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const TABLA_RING: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.45f32, 0.05f32, 0.0f32, 0.95f32, 0.95f32, 0.5f32, 0.5f32,
        0.5f32, 0.16f32, 0.02f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.55f32, 0.85f32,
        0.5f32, 0.62f32, 0.5f32, 0.4f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.6f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const CLOSED_HAT: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.2f32, 1.0f32, 0.0f32, 0.5f32, 0.95f32, 0.5f32, 0.5f32,
        0.5f32, 0.01f32, 1.0f32, 0.6f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.7f32, 0.5f32, 0.0f32, 0.18f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const OPEN_HAT: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.2f32, 1.0f32, 0.0f32, 0.75f32, 0.95f32, 0.5f32, 0.5f32,
        0.5f32, 0.01f32, 1.0f32, 0.62f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.7f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const WOOD_BLOCK: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.1f32, 0.05f32, 0.0f32, 0.7f32, 0.9f32, 0.5f32, 0.5f32,
        0.5f32, 0.05f32, 0.02f32, 0.3f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.2f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const METAL_CLANK: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.2f32, 0.2f32, 0.0f32, 0.93f32, 0.9f32, 0.9f32, 0.5f32,
        0.8f32, 0.09f32, 0.35f32, 0.4f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.55f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const COWBELL_TONE: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.25f32, 0.0f32, 0.0f32, 0.92f32, 1.0f32, 0.15f32, 0.5f32,
        0.5f32, 0.07f32, 0.03f32, 0.35f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.62f32, 0.9f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.35f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const LO_FI_THUD: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.45f32, 0.3f32, 0.0f32, 0.85f32, 0.5f32, 0.5f32, 0.5f32,
        0.5f32, 0.55f32, 0.08f32, 0.0f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.55f32, 0.4f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

const LASER_TOM: [f32; 38] = [
        0.0f32, 0.0f32, 0.88f32, 0.4f32, 0.0f32, 0.0f32, 0.92f32, 0.6f32, 0.5f32, 0.5f32,
        0.5f32, 0.3f32, 0.02f32, 0.0f32, 0.5f32, 0.75f32, 0.35f32, 0.8f32, 0.5f32, 0.5f32,
        0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.5f32, 0.0f32, 0.5f32, 0.5f32,
        1.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32,
    ];

fn make(name: &str, category: &str, values: &[f32; PARAM_COUNT], tags: &[&str]) -> BankPreset {
    let params = ParamTable::from_pairs(values.iter().enumerate().map(|(i, &v)| (i as i32, v)));
    let values = *values;
    let mut all_tags = vec![category.to_ascii_lowercase()];
    all_tags.extend(tags.iter().map(|t| (*t).to_owned()));
    BankPreset::new(name, category, all_tags, params, move |c: &mut ChannelDef| {
        set_plugin_state(c, Vec::new());
        c.model_params = values.to_vec();
    })
}

/// `lynx::banks::drumpadBank`.
pub fn bank() -> Vec<BankPreset> {
    vec![
        make("Init", "Init", &INIT, &["drum", "physical"]),
        make("Round Kick", "Kick", &ROUND_KICK, &["drum", "physical"]),
        make("Deep Floor", "Kick", &DEEP_FLOOR, &["drum", "physical"]),
        make("Low Tom", "Tom", &LOW_TOM, &["drum", "physical"]),
        make("High Tom", "Tom", &HIGH_TOM, &["drum", "physical"]),
        make("Body Snare", "Snare", &BODY_SNARE, &["drum", "physical"]),
        make("Rim Knock", "Snare", &RIM_KNOCK, &["drum", "physical"]),
        make("Conga", "Hand", &CONGA, &["drum", "physical"]),
        make("Bongo", "Hand", &BONGO, &["drum", "physical"]),
        make("Tabla Ring", "Hand", &TABLA_RING, &["drum", "physical"]),
        make("Closed Hat", "HiHat", &CLOSED_HAT, &["drum", "physical"]),
        make("Open Hat", "HiHat", &OPEN_HAT, &["drum", "physical"]),
        make("Wood Block", "Perc", &WOOD_BLOCK, &["drum", "physical"]),
        make("Metal Clank", "Perc", &METAL_CLANK, &["drum", "physical"]),
        make("Cowbell Tone", "Perc", &COWBELL_TONE, &["drum", "physical"]),
        make("Lo-Fi Thud", "FX", &LO_FI_THUD, &["drum", "physical"]),
        make("Laser Tom", "FX", &LASER_TOM, &["drum", "physical"]),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Drumpad's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Drumpad, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 17);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Drumpad, ..ChannelDef::default() };
            preset.apply(&mut channel);
            assert!(channel.plugin_state.vec().is_empty(), "{}", preset.name);
            assert_eq!(channel.model_params.len(), PARAM_COUNT, "{}", preset.name);
            for (index, value) in preset.params.iter() {
                assert_eq!(channel.model_params[index as usize], value, "{} param {index}", preset.name);
            }
        }
    }

    #[test]
    fn a_known_preset_keeps_the_cpp_values() {
        let bank = bank();
        let kick = bank.iter().find(|p| p.name == "Round Kick").unwrap();
        assert_eq!(kick.category, "Kick");
        assert_eq!(kick.tags, vec!["kick".to_owned(), "drum".to_owned(), "physical".to_owned()]);
        let mut channel = ChannelDef::default();
        kick.apply(&mut channel);
        assert_eq!(channel.model_params[2], 0.88);
        assert_eq!(channel.model_params[6], 0.86);
        assert_eq!(channel.model_params[11], 0.68);
        assert_eq!(channel.model_params[30], 1.0);
        let names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names.iter().collect::<std::collections::BTreeSet<_>>().len(), names.len());
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Drumpad));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Drumpad, "Drumpad").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Drumpad);
        assert_eq!(default.model_params.len(), PARAM_COUNT);
    }
}
