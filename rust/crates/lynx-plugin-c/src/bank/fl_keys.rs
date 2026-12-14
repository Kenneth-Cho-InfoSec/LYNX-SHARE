//! Port of `src/core/FlKeysBank.cpp`: LYNX's own FL Keys bank (14 presets) on the plugin's documented
//! state (the wavetable's name and 15 knobs). The wavetables are the ones of `core/NativeKeys.h`.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_core_d::flkeys;
use lynx_platform::lynx_banks;

use super::{own_data_path, set_plugin_state, BankPreset, ParamTable};

/// The knob indices of the C++ `Knob` enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Knob {
    Decay = 0,
    Release,
    Hardness,
    VelHard,
    Muffle,
    VelMuffle,
    VelSens,
    Stereo,
    Tune,
    Detune,
    Stretch,
    Treble,
    PanTrem,
    LfoRate,
    Overdrive,
}

impl Knob {
    pub const ALL: [Knob; 15] = [
        Knob::Decay,
        Knob::Release,
        Knob::Hardness,
        Knob::VelHard,
        Knob::Muffle,
        Knob::VelMuffle,
        Knob::VelSens,
        Knob::Stereo,
        Knob::Tune,
        Knob::Detune,
        Knob::Stretch,
        Knob::Treble,
        Knob::PanTrem,
        Knob::LfoRate,
        Knob::Overdrive,
    ];
}

fn make(name: &str, category: &str, wavetable: &str, values: &[(Knob, i32)], tags: &[&str]) -> BankPreset {
    // the knobs' middle (a centred knob at 0), the muffle half open, the stereo spread at its middle, a slow LFO
    let mut knobs = [0, 0, 0, 0, 500, 1000, 0, 1000, 0, 0, 0, 0, 0, 20000, 0];
    for &(k, v) in values {
        knobs[k as usize] = v;
    }
    let state = flkeys::write_state(&flkeys::State { wavetable: wavetable.to_owned(), knobs });
    let params = ParamTable::from_pairs(knobs.iter().enumerate().map(|(i, &v)| (i as i32, v as f32)));
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.zones.clear();
        c.model_params.clear();
        c.sample_path = own_data_path(InstrumentKind::Flkeys);
    })
}

/// The knob table of a saved FL Keys state.
pub fn table_of_state(state: &[u8]) -> Option<ParamTable> {
    let s = flkeys::parse_state(state)?;
    Some(ParamTable::from_pairs(s.knobs.iter().enumerate().map(|(i, &v)| (i as i32, v as f32))))
}

/// `lynx::banks::flKeysBank`.
pub fn bank() -> Vec<BankPreset> {
    use Knob::*;
    vec![
        make("Tine Piano", "Electric piano", "Rhodes", &[], &[]),
        make("Soft Tines", "Electric piano", "Rhodes", &[(Hardness, -400), (Muffle, 300), (Treble, -300)], &["mellow"]),
        make("Bark Piano", "Electric piano", "Rhodes", &[(Hardness, 500), (VelHard, 400), (Overdrive, 350)], &["driven"]),
        make("Tremolo Keys", "Electric piano", "Rhodes", &[(PanTrem, -600), (LfoRate, 30000)], &["tremolo"]),
        make("Auto-pan Keys", "Electric piano", "Rhodes", &[(PanTrem, 600), (LfoRate, 26000), (Stereo, 1500)], &["pan"]),
        make("Bright Ballad", "Electric piano", "Rhodes", &[(Muffle, 800), (Treble, 300), (Decay, 300)], &[]),
        make("Upright", "Piano", "Grand Piano", &[], &[]),
        make("Soft Upright", "Piano", "Grand Piano", &[(Hardness, -300), (Muffle, 350), (Treble, -250)], &["mellow"]),
        make("Bright Upright", "Piano", "Grand Piano", &[(Muffle, 850), (Treble, 350), (Stereo, 1400)], &[]),
        make("Full Organ", "Organ", "Roto Organ", &[], &[]),
        make("Slow Rotor", "Organ", "Roto Organ", &[(PanTrem, 500), (LfoRate, 16000)], &["rotary"]),
        make("Fast Rotor", "Organ", "Roto Organ", &[(PanTrem, 700), (LfoRate, 42000)], &["rotary"]),
        make("Dark Organ", "Organ", "Roto Organ", &[(Muffle, 250), (Treble, -500)], &[]),
        make("Dirty Organ", "Organ", "Roto Organ", &[(Overdrive, 500), (PanTrem, 500), (LfoRate, 36000)], &["driven"]),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers FL Keys' bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Flkeys, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 14);
        let mut names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), bank.len());
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Flkeys, ..ChannelDef::default() };
            preset.apply(&mut channel);
            assert_eq!(table_of_state(channel.plugin_state.vec()).unwrap(), preset.params, "{}", preset.name);
            assert_eq!(channel.sample_path, "lynxdata:flkeys/1");
            assert!(channel.zones.is_empty());
        }
    }

    #[test]
    fn a_known_preset_keeps_its_wavetable_and_knobs() {
        let preset = bank().into_iter().find(|p| p.name == "Bright Upright").unwrap();
        let mut channel = ChannelDef::default();
        preset.apply(&mut channel);
        let state = flkeys::parse_state(channel.plugin_state.vec()).unwrap();
        assert_eq!(state.wavetable, "Grand Piano");
        assert_eq!(state.knobs[Knob::Muffle as usize], 850);
        assert_eq!(state.knobs[Knob::Treble as usize], 350);
        assert_eq!(state.knobs[Knob::Stereo as usize], 1400);
    }

    #[test]
    fn a_bad_state_has_no_table() {
        assert!(table_of_state(&[]).is_none());
        assert!(table_of_state(&[2, 0, 0, 0]).is_none());
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Flkeys));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Flkeys, "FL Keys").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Flkeys);
    }
}
