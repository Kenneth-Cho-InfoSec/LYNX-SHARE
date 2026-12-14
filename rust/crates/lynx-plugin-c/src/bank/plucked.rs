//! Port of `src/core/DrumBanks.cpp`'s Plucked! bank and the Plucked! part of `src/core/BankStates.cpp`: a preset is
//! five raw integers written as the plugin state (no version prefix). The engine is not in the Rust workspace yet;
//! the values are checked against the C++ bank's own table.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

use super::{set_plugin_state, BankPreset, ParamTable};

const PARAM_COUNT: usize = 5;

/// `lynx::bankstates::pluckedState`.
fn plucked_state(p: &[i32; PARAM_COUNT]) -> Vec<u8> {
    let mut s = Vec::with_capacity(4 * PARAM_COUNT);
    for &v in p {
        s.extend_from_slice(&v.to_le_bytes());
    }
    s
}

fn make(name: &str, category: &str, values: [i32; PARAM_COUNT], tags: &[&str]) -> BankPreset {
    let params = ParamTable::from_pairs(values.iter().enumerate().map(|(i, &v)| (i as i32, v as f32)));
    let state = plucked_state(&values);
    let mut all_tags = vec![category.to_ascii_lowercase()];
    all_tags.extend(tags.iter().map(|t| (*t).to_owned()));
    BankPreset::new(name, category, all_tags, params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params.clear();
    })
}

/// `lynx::banks::pluckedBank`.
pub fn bank() -> Vec<BankPreset> {
    vec![
        make("Init", "Pluck", [128, 64, 1, 0, 1], &["string", "pluck"]),
        make("Nylon", "Pluck", [150, 40, 1, 0, 1], &["string", "pluck"]),
        make("Bright Steel", "Pluck", [190, 100, 1, 0, 1], &["string", "pluck"]),
        make("Harp", "Pluck", [220, 70, 1, 0, 1], &["string", "pluck"]),
        make("Koto", "Pluck", [120, 90, 1, 0, 0], &["string", "pluck"]),
        make("Muted Pick", "Pluck", [60, 50, 1, 1, 0], &["string", "pluck"]),
        make("Dark Bass", "Bass", [140, 15, 0, 0, 0], &["string", "pluck"]),
        make("Kalimba", "Keys", [100, 10, 1, 0, 0], &["string", "pluck"]),
        make("Wide Shimmer", "Pad", [240, 120, 1, 0, 1], &["string", "pluck"]),
        make("Staccato", "Pluck", [90, 80, 1, 1, 1], &["string", "pluck"]),
        make("Lute", "Pluck", [170, 55, 1, 0, 0], &["string", "pluck"]),
        make("Noise Burst", "FX", [30, 128, 0, 1, 1], &["string", "pluck"]),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Plucked!'s bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Plucked, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_params(state: &[u8]) -> Vec<i32> {
        (0..PARAM_COUNT).map(|i| i32::from_le_bytes(state[4 * i..4 * i + 4].try_into().unwrap())).collect()
    }

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 12);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Plucked, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let state = channel.plugin_state.vec();
            assert_eq!(state.len(), 4 * PARAM_COUNT, "{}", preset.name);
            for (index, value) in preset.params.iter() {
                assert_eq!(state_params(&state)[index as usize] as f32, value, "{} param {index}", preset.name);
            }
            assert!(channel.model_params.is_empty(), "{}", preset.name);
        }
    }

    #[test]
    fn a_known_preset_keeps_the_cpp_values() {
        let bank = bank();
        let nylon = bank.iter().find(|p| p.name == "Nylon").unwrap();
        assert_eq!(nylon.category, "Pluck");
        assert_eq!(nylon.tags, vec!["pluck".to_owned(), "string".to_owned(), "pluck".to_owned()]);
        let mut channel = ChannelDef::default();
        nylon.apply(&mut channel);
        assert_eq!(state_params(channel.plugin_state.vec()), vec![150, 40, 1, 0, 1]);
        let names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names.iter().collect::<std::collections::BTreeSet<_>>().len(), names.len());
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Plucked));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Plucked, "Plucked!").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Plucked);
        assert_eq!(default.plugin_state.vec().len(), 4 * PARAM_COUNT);
    }
}
