//! Port of `src/core/DrumBanks.cpp`'s Fruit Kick bank and the Fruit Kick part of `src/core/BankStates.cpp`: a preset
//! is six raw integers (Max freq, Min freq, Freq decay, Amp decay, Click, Distortion) written as a version-0 state
//! (the six parameters, no envelope snapshot: the channel's own envelope applies). The engine is `lynx-dsp-f`'s
//! `fruit_kick`.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_dsp_f::fruit_kick;
use lynx_platform::lynx_banks;

use super::{set_plugin_state, BankPreset, ParamTable};

const PARAM_COUNT: usize = 6;

/// `lynx::bankstates::fruitKickState`.
fn fruit_kick_state(p: &[i32; PARAM_COUNT]) -> Vec<u8> {
    let mut s = Vec::with_capacity(4 + 4 * PARAM_COUNT);
    s.extend_from_slice(&0i32.to_le_bytes()); // version 0
    for &v in p {
        s.extend_from_slice(&v.to_le_bytes());
    }
    s
}

fn make(name: &str, category: &str, values: [i32; PARAM_COUNT], tags: &[&str]) -> BankPreset {
    let params = ParamTable::from_pairs(values.iter().enumerate().map(|(i, &v)| (i as i32, v as f32)));
    let state = fruit_kick_state(&values);
    let mut all_tags = vec![category.to_ascii_lowercase()];
    all_tags.extend(tags.iter().map(|t| (*t).to_owned()));
    BankPreset::new(name, category, all_tags, params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params.clear();
    })
}

/// `lynx::banks::fruitKickBank`.
pub fn bank() -> Vec<BankPreset> {
    const ANALOG: &[&str] = &["analog"];
    vec![
        make("Init", "Kick", [0, -600, 64, 128, 32, 0], ANALOG),
        make("Deep 808", "Kick", [-1200, -850, 110, 200, 0, 0], ANALOG),
        make("Punchy House", "Kick", [0, -465, 64, 120, 32, 10], ANALOG),
        make("Tight Techno", "Kick", [300, -300, 48, 96, 48, 30], ANALOG),
        make("Boom Bap", "Kick", [-600, -650, 128, 165, 16, 0], ANALOG),
        make("Clicky Trance", "Kick", [1200, -300, 40, 100, 64, 20], ANALOG),
        make("Hardstyle Drive", "Kick", [600, -400, 80, 150, 40, 110], ANALOG),
        make("Short Electro", "Kick", [0, -150, 56, 70, 40, 40], ANALOG),
        make("Sub Thump", "Kick", [-2400, -1000, 150, 150, 0, 0], ANALOG),
        make("Room Rock", "Kick", [-300, -300, 72, 90, 60, 15], ANALOG),
        make("Dub Long", "Kick", [-1800, -850, 180, 215, 0, 5], ANALOG),
        make("Gabber", "Kick", [900, -500, 60, 160, 64, 128], ANALOG),
        make("Lo-Fi Knock", "Kick", [-900, -200, 60, 80, 20, 60], ANALOG),
        make("Low Tom", "Perc", [-1200, 200, 180, 120, 8, 0], ANALOG),
        make("High Tom", "Perc", [-600, 800, 190, 110, 8, 0], ANALOG),
        make("Laser Zap", "FX", [3000, -1200, 170, 110, 0, 0], ANALOG),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Fruit Kick's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Fruitkick, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 16);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Fruitkick, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let state = channel.plugin_state.vec();
            assert!(fruit_kick::state_usable(state), "{}", preset.name);
            assert_eq!(state.len(), 4 + 4 * PARAM_COUNT);
            for (index, value) in preset.params.iter() {
                assert_eq!(fruit_kick::param(state, index), value as i32, "{} param {index}", preset.name);
            }
            assert!(channel.model_params.is_empty());
        }
    }

    #[test]
    fn a_known_preset_keeps_the_cpp_values() {
        let bank = bank();
        let deep = bank.iter().find(|p| p.name == "Deep 808").unwrap();
        assert_eq!(deep.category, "Kick");
        assert_eq!(deep.tags, vec!["kick".to_owned(), "analog".to_owned()]);
        let mut channel = ChannelDef::default();
        deep.apply(&mut channel);
        let state = channel.plugin_state.vec();
        assert_eq!(&state[..4], &0i32.to_le_bytes());
        assert_eq!((0..6).map(|i| fruit_kick::param(state, i)).collect::<Vec<_>>(), vec![-1200, -850, 110, 200, 0, 0]);
        let names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names.iter().collect::<std::collections::BTreeSet<_>>().len(), names.len());
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Fruitkick));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Fruitkick, "Fruit Kick").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Fruitkick);
        assert!(fruit_kick::state_usable(default.plugin_state.vec()));
    }
}
