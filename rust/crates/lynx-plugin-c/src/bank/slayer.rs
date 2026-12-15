//! Port of `src/core/SlayerBank.cpp`: LYNX's own FL Slayer bank on the plugin's 29 documented parameters
//! (version 1 state: the integers clamped to their front-end maxima). The engine is not in the Rust workspace yet.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

use super::{own_path_if_empty, set_plugin_state, BankPreset, ParamTable};

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(usize)]
#[allow(dead_code)]
enum Param {
    Strings = 0, Coils, Pickup, Tone, Slap, Fret, Harmonic, Damp, VelVolume, VelDamp, P10, P11, AmpType, Drive,
    Presence, Feedback, Low, Mid, High, Cabinet, Effect, Fx1, Fx2, Volume, Mode, Timing, Latch, Glissando, Wheel,
}
const COUNT: usize = 29;
/// The front-end maxima (`slayerParamMax`).
const PARAM_MAX: [i32; 29] = [
    6, 2, 65535, 65535, 65535, 65535, 65535, 65535, 65535, 65535, 65535, 65535, 3, 65535, 65535, 65535, 65535, 65535,
    65535, 3, 15, 65535, 65535, 65535, 5, 65535, 1, 1, 127,
];

/// The parameter table of a saved Slayer state: version 0 carries 28 integers, version 1 carries 29
/// (`parseState` in `src/core/Slayer.cpp`).
pub fn table_of_state(state: &[u8]) -> Option<ParamTable> {
    if state.len() < 4 {
        return None;
    }
    let version = i32::from_le_bytes(state[0..4].try_into().ok()?);
    let count = match version {
        0 => 28,
        1 => COUNT,
        _ => return None,
    };
    if state.len() < 4 + 4 * count {
        return None;
    }
    let mut p = [0i32; COUNT];
    for (i, slot) in p.iter_mut().enumerate().take(count) {
        *slot = i32::from_le_bytes(state[4 + 4 * i..4 + 4 * i + 4].try_into().unwrap());
    }
    Some(ParamTable::from_pairs(p.iter().copied().enumerate().map(|(i, v)| (i as i32, v as f32))))
}

fn make(name: &str, category: &str, values: &[(Param, i32)], tags: &[&str]) -> BankPreset {
    use Param::*;
    let mut p = [0i32; COUNT];
    p[Strings as usize] = 1;
    p[Coils as usize] = 1;
    p[Pickup as usize] = 20000;
    p[Tone as usize] = 22000;
    p[Slap as usize] = 5000;
    p[Fret as usize] = 10000;
    p[Harmonic as usize] = 30000;
    p[Damp as usize] = 12000;
    p[VelVolume as usize] = 32768;
    p[VelDamp as usize] = 16000;
    p[P10 as usize] = 32768;
    p[P11 as usize] = 32768;
    p[AmpType as usize] = 0;
    p[Drive as usize] = 5000;
    p[Presence as usize] = 30000;
    p[Low as usize] = 32768;
    p[Mid as usize] = 32768;
    p[High as usize] = 32768;
    p[Cabinet as usize] = 1;
    p[Fx1 as usize] = 32768;
    p[Fx2 as usize] = 32768;
    p[Volume as usize] = 22000;
    p[Timing as usize] = 32768;
    for &(i, v) in values {
        p[i as usize] = v;
    }
    for i in 0..COUNT {
        p[i] = p[i].clamp(0, PARAM_MAX[i]);
    }
    let mut state = Vec::new();
    state.extend_from_slice(&1i32.to_le_bytes());
    for v in &p {
        state.extend_from_slice(&v.to_le_bytes());
    }
    let params = ParamTable::from_pairs((0..COUNT).map(|i| (i as i32, p[i] as f32)));
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params = vec![0.0];
        own_path_if_empty(c, InstrumentKind::Slayer);
    })
}

/// `lynx::banks::slayerBank`.
pub fn bank() -> Vec<BankPreset> {
    use Param::*;
    vec![
        make("Clean Single", "Clean", &[], &[]),
        make("Bright Twin", "Clean", &[(Coils, 2), (Tone, 34000), (Presence, 48000), (Drive, 3000)], &[]),
        make("Warm Neck", "Clean", &[(Pickup, 50000), (Tone, 12000), (High, 20000)], &[]),
        make("Soft Fingers", "Clean", &[(Strings, 0), (Slap, 2000), (Tone, 24000), (VelDamp, 30000)], &[]),
        make("Muted Funk", "Clean", &[(Damp, 48000), (Slap, 20000), (Tone, 30000)], &["short"]),
        make("Phase Clean", "Clean", &[(Effect, 1), (Fx1, 20000), (Drive, 0), (Tone, 12000), (High, 24000)], &["phaser"]),
        make("Chorus Clean", "Clean", &[(Effect, 9), (Coils, 2), (Drive, 0), (Tone, 18000)], &["chorus"]),
        make("Breakup", "Drive", &[(AmpType, 1), (Drive, 24000)], &[]),
        make("Crunch", "Drive", &[(AmpType, 1), (Drive, 42000), (Cabinet, 2)], &[]),
        make("Wah Lead", "Drive", &[(AmpType, 1), (Drive, 40000), (Effect, 3), (Mode, 5)], &["wah"]),
        make("Power Chords", "Heavy", &[(AmpType, 2), (Drive, 46000), (Mode, 2), (Cabinet, 2), (Volume, 26000)], &["chords"]),
        make("Palm Metal", "Heavy", &[(AmpType, 2), (Drive, 56000), (Damp, 44000), (Low, 44000), (Cabinet, 3), (Volume, 26000)], &[]),
        make("Solo Fuzz", "Heavy", &[(AmpType, 3), (Drive, 50000), (Mode, 5), (Feedback, 16000), (Volume, 24000)], &["mono"]),
        make("Strummed", "Chords", &[(Mode, 3), (Timing, 22000)], &["strum"]),
        make("Auto Chords", "Chords", &[(Mode, 1), (AmpType, 1), (Drive, 4000), (Tone, 14000)], &["chords"]),
        make("Echo Guitar", "Effects", &[(Effect, 13), (Drive, 0), (Tone, 18000)], &["delay"]),
        make("Room Guitar", "Effects", &[(Effect, 14), (Coils, 2)], &["reverb"]),
        make("Rotary", "Effects", &[(Effect, 11), (AmpType, 1), (Drive, 18000)], &["leslie"]),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Slayer's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Slayer, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 18);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Slayer, ..ChannelDef::default() };
            preset.apply(&mut channel);
            assert_eq!(table_of_state(channel.plugin_state.vec()).unwrap(), preset.params, "{}", preset.name);
            assert_eq!(channel.model_params, vec![0.0]);
            assert_eq!(channel.sample_path, "lynxdata:slayer/1");
        }
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Slayer));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Slayer, "FL Slayer").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Slayer);
    }

    fn state_of(version: i32, values: &[i32]) -> Vec<u8> {
        let mut state = version.to_le_bytes().to_vec();
        for v in values {
            state.extend_from_slice(&v.to_le_bytes());
        }
        state
    }

    #[test]
    fn state_reader_follows_the_cpp_parse_state() {
        let v1: Vec<i32> = (0..29).collect();
        let read = table_of_state(&state_of(1, &v1)).unwrap();
        assert_eq!(read.len(), 29);
        assert_eq!(read.get(28), Some(28.0));

        // version 0 is 28 integers; the 29th parameter is the C++ reader's zero fill
        let read = table_of_state(&state_of(0, &v1[..28])).unwrap();
        assert_eq!(read.len(), 29);
        assert_eq!(read.get(27), Some(27.0));
        assert_eq!(read.get(28), Some(0.0));

        assert!(table_of_state(&[]).is_none());
        assert!(table_of_state(&state_of(2, &v1)).is_none());
        assert!(table_of_state(&state_of(-1, &v1)).is_none());
        assert!(table_of_state(&state_of(0, &v1[..27])).is_none());
        assert!(table_of_state(&state_of(1, &v1[..28])).is_none());
    }

    #[test]
    fn preset_values_clamp_to_the_front_end_maxima() {
        // the C++ make clamps every value to slayerParamMax: strings 6, damp 65535, wheel 127
        let preset = make("Clamped", "Clean", &[(Param::Strings, 99), (Param::Damp, 70000), (Param::Wheel, 200)], &[]);
        assert_eq!(preset.params.get(Param::Strings as i32), Some(6.0));
        assert_eq!(preset.params.get(Param::Damp as i32), Some(65535.0));
        assert_eq!(preset.params.get(Param::Wheel as i32), Some(127.0));

        let mut channel = ChannelDef { instrument: InstrumentKind::Slayer, ..ChannelDef::default() };
        preset.apply(&mut channel);
        assert_eq!(table_of_state(channel.plugin_state.vec()).unwrap(), preset.params);

        // negative values clamp to 0
        let preset = make("Floor", "Clean", &[(Param::Drive, -1)], &[]);
        assert_eq!(preset.params.get(Param::Drive as i32), Some(0.0));
    }

    #[test]
    fn every_preset_stays_inside_the_maxima() {
        for preset in bank() {
            for i in 0..COUNT {
                let v = preset.params.get(i as i32).unwrap();
                assert!((0.0..=PARAM_MAX[i] as f32).contains(&v), "{} parameter {i}", preset.name);
            }
        }
    }
}
