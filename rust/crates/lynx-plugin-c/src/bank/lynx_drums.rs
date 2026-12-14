//! Port of the preset banks of `src/core/LynxDrums.cpp`: a few starts per built-in drum, LYNX's own; "Init" is
//! the engine's defaults (no values, as a new channel). The engine is `lynx-dsp-f`'s `lynx_drums`.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_dsp_f::lynx_drums::{param, set_value, DrumKind};
use lynx_platform::lynx_banks;

use super::{BankPreset, ParamTable};

type Values = &'static [(usize, f32)];

fn make(kind: DrumKind, category: &str, name: &str, values: Values, tags: &[&str]) -> BankPreset {
    let params = ParamTable::from_pairs(values.iter().map(|&(i, v)| (i as i32, v)));
    let tags = tags.iter().map(|t| (*t).to_owned()).collect();
    BankPreset::new(name, category, tags, params, move |c: &mut ChannelDef| {
        c.model_params.clear();
        for &(index, value) in values {
            set_value(&mut c.model_params, kind, index, value);
        }
    })
}

const KICK: DrumKind = DrumKind::Kick;
const SNARE: DrumKind = DrumKind::Snare;
const CLAP: DrumKind = DrumKind::Clap;
const HAT: DrumKind = DrumKind::Hat;

/// `lynx::banks::kickBank`.
pub fn kick_bank() -> Vec<BankPreset> {
    vec![
        make(KICK, "Init", "Init", &[], &["kick"]),
        make(KICK, "Kick", "Long 808", &[(param::MAX_FREQ, 120.0), (param::MIN_FREQ, 42.0), (param::PITCH_DECAY, 110.0), (param::AMP_DECAY, 1800.0)], &["kick", "808", "sub"]),
        make(KICK, "Kick", "Punchy", &[(param::MAX_FREQ, 320.0), (param::MIN_FREQ, 55.0), (param::PITCH_DECAY, 40.0), (param::AMP_DECAY, 320.0), (param::LEVEL, 110.0)], &["kick", "punch"]),
        make(KICK, "Kick", "Tight", &[(param::MAX_FREQ, 220.0), (param::MIN_FREQ, 60.0), (param::PITCH_DECAY, 25.0), (param::AMP_DECAY, 170.0)], &["kick", "short"]),
        make(KICK, "Kick", "Deep", &[(param::MAX_FREQ, 110.0), (param::MIN_FREQ, 38.0), (param::PITCH_DECAY, 140.0), (param::AMP_DECAY, 900.0)], &["kick", "sub"]),
        make(KICK, "Perc", "Low Tom", &[(param::MAX_FREQ, 160.0), (param::MIN_FREQ, 95.0), (param::PITCH_DECAY, 160.0), (param::AMP_DECAY, 500.0)], &["tom"]),
        make(KICK, "Perc", "High Tom", &[(param::MAX_FREQ, 300.0), (param::MIN_FREQ, 180.0), (param::PITCH_DECAY, 150.0), (param::AMP_DECAY, 420.0)], &["tom"]),
    ]
}

/// `lynx::banks::snareBank`.
pub fn snare_bank() -> Vec<BankPreset> {
    vec![
        make(SNARE, "Init", "Init", &[], &["snare"]),
        make(SNARE, "Snare", "Tight", &[(param::AMP_DECAY, 140.0), (param::PITCH_DECAY, 20.0), (param::SNAP, 80.0), (param::TONE, 25.0)], &["snare", "short"]),
        make(SNARE, "Snare", "Fat", &[(param::MAX_FREQ, 200.0), (param::MIN_FREQ, 150.0), (param::PITCH_DECAY, 60.0), (param::AMP_DECAY, 320.0), (param::BODY, 75.0)], &["snare", "body"]),
        make(SNARE, "Snare", "Noisy", &[(param::BODY, 25.0), (param::SNAP, 90.0), (param::AMP_DECAY, 260.0), (param::TONE, 30.0)], &["snare", "noise"]),
        make(SNARE, "Snare", "Rim", &[(param::MAX_FREQ, 900.0), (param::MIN_FREQ, 700.0), (param::PITCH_DECAY, 12.0), (param::AMP_DECAY, 60.0), (param::BODY, 90.0), (param::SNAP, 20.0)], &["rim"]),
    ]
}

/// `lynx::banks::clapBank`.
pub fn clap_bank() -> Vec<BankPreset> {
    vec![
        make(CLAP, "Init", "Init", &[], &["clap"]),
        make(CLAP, "Clap", "Wide", &[(param::SNAPS, 4.0), (param::SPREAD, 14.0), (param::AMP_DECAY, 380.0)], &["clap"]),
        make(CLAP, "Clap", "Tight", &[(param::SNAPS, 2.0), (param::SPREAD, 6.0), (param::AMP_DECAY, 160.0), (param::TONE, 25.0)], &["clap", "short"]),
        make(CLAP, "Clap", "Room", &[(param::SNAPS, 3.0), (param::SPREAD, 12.0), (param::AMP_DECAY, 900.0), (param::TONE, 10.0)], &["clap", "room"]),
        make(CLAP, "Perc", "Snap", &[(param::SNAPS, 1.0), (param::AMP_DECAY, 90.0), (param::TONE, 40.0)], &["snap"]),
    ]
}

/// `lynx::banks::hatBank`.
pub fn hat_bank() -> Vec<BankPreset> {
    vec![
        make(HAT, "Init", "Init", &[], &["hat"]),
        make(HAT, "Hat", "Open", &[(param::AMP_DECAY, 450.0)], &["hat", "open"]),
        make(HAT, "Hat", "Tick", &[(param::AMP_DECAY, 30.0), (param::TONE, 40.0)], &["hat", "closed"]),
        make(HAT, "Hat", "Dark", &[(param::AMP_DECAY, 90.0), (param::TONE, 5.0)], &["hat", "closed"]),
        make(HAT, "Cymbal", "Crash", &[(param::AMP_DECAY, 1400.0), (param::TONE, 10.0), (param::LEVEL, 80.0)], &["cymbal", "crash"]),
    ]
}

fn factory_kick() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&kick_bank())
}
fn factory_snare() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&snare_bank())
}
fn factory_clap() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&clap_bank())
}
fn factory_hat() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&hat_bank())
}

/// Registers the four built-in drums' banks with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Kick, factory_kick);
    super::register(InstrumentKind::Snare, factory_snare);
    super::register(InstrumentKind::Clap, factory_clap);
    super::register(InstrumentKind::Hat, factory_hat);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(kind: DrumKind, bank: Vec<BankPreset>) {
        for preset in &bank {
            let mut channel = ChannelDef::default();
            preset.apply(&mut channel);
            if preset.params.is_empty() {
                assert!(channel.model_params.is_empty(), "{}", preset.name);
                continue;
            }
            assert_eq!(channel.model_params.len(), lynx_dsp_f::lynx_drums::PARAM_COUNT, "{}", preset.name);
            for (index, value) in preset.params.iter() {
                assert_eq!(lynx_dsp_f::lynx_drums::value(&channel.model_params, kind, index as usize), value, "{} param {index}", preset.name);
            }
        }
    }

    #[test]
    fn every_bank_applies_its_values() {
        assert_eq!(kick_bank().len(), 7);
        assert_eq!(snare_bank().len(), 5);
        assert_eq!(clap_bank().len(), 5);
        assert_eq!(hat_bank().len(), 5);
        check(KICK, kick_bank());
        check(SNARE, snare_bank());
        check(CLAP, clap_bank());
        check(HAT, hat_bank());
    }

    #[test]
    fn a_known_preset_keeps_the_cpp_values() {
        let bank = kick_bank();
        let long = bank.iter().find(|p| p.name == "Long 808").unwrap();
        assert_eq!(long.category, "Kick");
        assert_eq!(long.tags, vec!["kick".to_owned(), "808".to_owned(), "sub".to_owned()]);
        let mut channel = ChannelDef::default();
        long.apply(&mut channel);
        assert_eq!(channel.model_params[param::MAX_FREQ], 120.0);
        assert_eq!(channel.model_params[param::AMP_DECAY], 1800.0);
        let init = bank.iter().find(|p| p.name == "Init").unwrap();
        let mut channel = ChannelDef::default();
        init.apply(&mut channel);
        assert!(channel.model_params.is_empty());
    }

    #[test]
    fn the_registry_takes_the_banks() {
        register();
        for kind in [InstrumentKind::Kick, InstrumentKind::Snare, InstrumentKind::Clap, InstrumentKind::Hat] {
            assert!(lynx_platform::lynx_banks::has_bank(kind));
            assert!(lynx_platform::lynx_banks::default_channel(kind, "drum").is_some());
        }
    }
}
