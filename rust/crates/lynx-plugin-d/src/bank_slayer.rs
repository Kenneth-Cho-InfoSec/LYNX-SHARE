//! Port of `src/core/SlayerBank.cpp`: LYNX's own FL Slayer bank (round 190rh), designed for LYNX on the plugin's 29
//! documented parameters. A preset writes them as the state the engine reads (`Slayer.cpp`: int version 1, then the
//! 29 parameter integers, each clamped to its control range).

use crate::native_data;
use lynx_core::cowvector::CowVector;
use lynx_core::song::InstrumentKind;
use lynx_platform::lynx_banks::Preset;

#[derive(Clone, Copy)]
#[allow(dead_code)] // the full parameter table of the C++ enum, as documented
enum Param {
    Strings = 0,
    Coils,
    Pickup,
    Tone,
    Slap,
    Fret,
    Harmonic,
    Damp,
    VelVolume,
    VelDamp,
    P10,
    P11,
    AmpType,
    Drive,
    Presence,
    Feedback,
    Low,
    Mid,
    High,
    Cabinet,
    Effect,
    Fx1,
    Fx2,
    Volume,
    Mode,
    Timing,
    Latch,
    Glissando,
    Wheel,
    Count,
}

const COUNT: usize = Param::Count as usize;
const HALF: i32 = 32768;

/// `slayerParamMax` (`Slayer.cpp`): each parameter's maximum (the stepped controls: strings 6, coils 2, amp type 3,
/// cabinet 3, effect 15, mode 5, latch/glissando 1, wheel 127; the rest the 16-bit range).
const PARAM_MAX: [i32; COUNT] = [
    6, 2, 65535, 65535, 65535, 65535, 65535, 65535, 65535, 65535, 65535, 65535, 3, 65535, 65535, 65535, 65535, 65535,
    65535, 3, 15, 65535, 65535, 65535, 5, 65535, 1, 1, 127,
];

/// The maximum of parameter `index`; 1 outside the table, as in the C++.
pub fn slayer_param_max(index: i32) -> i32 {
    if (0..COUNT as i32).contains(&index) {
        PARAM_MAX[index as usize]
    } else {
        1
    }
}

fn make(name: &str, category: &str, values: &[(Param, i32)], tags: &[&str]) -> Preset {
    let mut p = [0i32; COUNT];
    p[Param::Strings as usize] = 1;
    p[Param::Coils as usize] = 1;
    p[Param::Pickup as usize] = 20000;
    p[Param::Tone as usize] = 22000;
    p[Param::Slap as usize] = 5000;
    p[Param::Fret as usize] = 10000;
    p[Param::Harmonic as usize] = 30000;
    p[Param::Damp as usize] = 12000;
    p[Param::VelVolume as usize] = HALF;
    p[Param::VelDamp as usize] = 16000;
    p[Param::P10 as usize] = HALF;
    p[Param::P11 as usize] = HALF;
    p[Param::Drive as usize] = 5000;
    p[Param::Presence as usize] = 30000;
    p[Param::Low as usize] = HALF;
    p[Param::Mid as usize] = HALF;
    p[Param::High as usize] = HALF;
    p[Param::Cabinet as usize] = 1;
    p[Param::Fx1 as usize] = HALF;
    p[Param::Fx2 as usize] = HALF;
    p[Param::Volume as usize] = 22000;
    p[Param::Timing as usize] = HALF;
    for (i, v) in values {
        p[*i as usize] = *v;
    }
    // int version 1, then the clamped parameter integers, little-endian (the C++ `put`)
    let mut state = Vec::with_capacity(4 * (COUNT + 1));
    let put = |s: &mut Vec<u8>, v: i32| s.extend_from_slice(&v.to_le_bytes());
    put(&mut state, 1);
    for (i, v) in p.iter().enumerate() {
        put(&mut state, (*v).clamp(0, slayer_param_max(i as i32)));
    }
    Preset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), move |c| {
        c.plugin_state = CowVector::from_vec(state.clone());
        c.model_params = vec![0.0];
        if c.sample_path.is_empty() {
            c.sample_path = native_data::own_path(InstrumentKind::Slayer);
        }
    })
}

/// `slayerBank()`.
pub fn slayer_bank() -> Vec<Preset> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::ChannelDef;

    fn int_at(state: &[u8], index: usize) -> i32 {
        i32::from_le_bytes(state[4 + 4 * index..8 + 4 * index].try_into().unwrap())
    }

    #[test]
    fn the_bank_writes_the_version_1_state() {
        let bank = slayer_bank();
        assert_eq!(bank.len(), 18);
        assert_eq!(bank[0].name, "Clean Single");
        assert_eq!(bank[0].category, "Clean");
        assert_eq!(bank[17].name, "Rotary");
        assert_eq!(bank[4].tags, ["short"]);

        let mut c = ChannelDef::default();
        (bank[0].apply)(&mut c);
        let state = c.plugin_state.as_slice();
        assert_eq!(state.len(), 4 * (29 + 1));
        assert_eq!(i32::from_le_bytes(state[..4].try_into().unwrap()), 1);
        // the defaults the C++ `make` starts from (feedback/effect/mode/latch/glissando/wheel stay 0)
        assert_eq!(int_at(state, Param::Strings as usize), 1);
        assert_eq!(int_at(state, Param::Pickup as usize), 20000);
        assert_eq!(int_at(state, Param::VelVolume as usize), HALF);
        assert_eq!(int_at(state, Param::Feedback as usize), 0);
        assert_eq!(int_at(state, Param::Cabinet as usize), 1);
        assert_eq!(int_at(state, Param::Volume as usize), 22000);
        assert_eq!(c.model_params, [0.0]);
        assert_eq!(c.sample_path, "lynxdata:slayer/1");

        // a preset's overrides land at their parameter slots
        let mut c = ChannelDef::default();
        (bank[10].apply)(&mut c); // Power Chords
        let state = c.plugin_state.as_slice();
        assert_eq!(int_at(state, Param::AmpType as usize), 2);
        assert_eq!(int_at(state, Param::Mode as usize), 2);
        assert_eq!(int_at(state, Param::Cabinet as usize), 2);
        assert_eq!(int_at(state, Param::Tone as usize), 22000); // untouched default
    }

    #[test]
    fn a_preset_replaces_the_state_but_keeps_an_existing_sample_path() {
        let bank = slayer_bank();
        let mut c = ChannelDef::default();
        c.sample_path = "mine/pick.wav".to_owned();
        (bank[1].apply)(&mut c);
        (bank[12].apply)(&mut c); // Solo Fuzz over Bright Twin
        assert_eq!(c.sample_path, "mine/pick.wav");
        let state = c.plugin_state.as_slice();
        assert_eq!(state.len(), 4 * (29 + 1));
        assert_eq!(int_at(state, Param::AmpType as usize), 3);
        assert_eq!(int_at(state, Param::Feedback as usize), 16000);
        // every written value is inside its control range
        for i in 0..COUNT {
            assert!((0..=slayer_param_max(i as i32)).contains(&int_at(state, i)), "param {i}");
        }
    }

    #[test]
    fn param_max_is_the_documented_table() {
        assert_eq!(slayer_param_max(0), 6); // strings
        assert_eq!(slayer_param_max(1), 2); // coils
        assert_eq!(slayer_param_max(2), 65535);
        assert_eq!(slayer_param_max(12), 3); // amp type
        assert_eq!(slayer_param_max(19), 3); // cabinet
        assert_eq!(slayer_param_max(20), 15); // effect
        assert_eq!(slayer_param_max(24), 5); // mode
        assert_eq!(slayer_param_max(26), 1); // latch
        assert_eq!(slayer_param_max(28), 127); // wheel
        assert_eq!(slayer_param_max(-1), 1);
        assert_eq!(slayer_param_max(29), 1);
    }
}
