//! Port of `src/core/FlKeysBank.cpp` (round 190sn): LYNX's own FL Keys bank, designed for
//! LYNX on the plugin's documented state (the wavetable's name and 15 knobs). The wavetables
//! are the ones of `core/NativeKeys.h` (the mda ePiano, VCSL's upright piano, LYNX's organ);
//! a channel on a computer with FL keeps them (its path says LYNX's set).

use crate::native_data;
use lynx_core::cowvector::CowVector;
use lynx_core::song::InstrumentKind;
use lynx_core_d::flkeys;
use lynx_platform::lynx_banks::Preset;

#[derive(Clone, Copy)]
#[allow(dead_code)] // the full knob table of the C++ enum, as documented
enum Knob {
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

fn make(name: &str, category: &str, wavetable: &str, values: &[(Knob, i32)], tags: &[&str]) -> Preset {
    let mut s = flkeys::State { wavetable: wavetable.to_owned(), knobs: [0; 15] };
    // The knobs' middle (a centred knob at 0), the muffle half open, the stereo spread at its
    // middle, a slow LFO.
    s.knobs = [0, 0, 0, 0, 500, 1000, 0, 1000, 0, 0, 0, 0, 0, 20000, 0];
    for (k, v) in values {
        s.knobs[*k as usize] = *v;
    }
    let state = flkeys::write_state(&s);
    Preset::new(name, category, tags.iter().map(|t| (*t).to_owned()).collect(), move |c| {
        c.plugin_state = CowVector::from_vec(state.clone());
        c.zones.clear();
        c.model_params.clear();
        c.sample_path = native_data::own_path(InstrumentKind::Flkeys);
    })
}

/// `flKeysBank()`.
pub fn fl_keys_bank() -> Vec<Preset> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::ChannelDef;

    fn applied(bank: &[Preset], i: usize) -> ChannelDef {
        // Pre-fill the fields the C++ `apply` clears/overwrites, so the clearing is tested.
        let mut c = ChannelDef::default();
        c.zones.push(Default::default());
        c.model_params = vec![1.0, 2.0];
        c.sample_path = "old/path.wav".to_owned();
        (bank[i].apply)(&mut c);
        c
    }

    fn state_of(c: &ChannelDef) -> flkeys::State {
        flkeys::parse_state(c.plugin_state.as_slice()).expect("preset state parses")
    }

    // src/core/FlKeysBank.cpp: names, categories and tags, in order.
    #[test]
    fn bank_table() {
        let bank = fl_keys_bank();
        let names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "Tine Piano", "Soft Tines", "Bark Piano", "Tremolo Keys", "Auto-pan Keys", "Bright Ballad",
                "Upright", "Soft Upright", "Bright Upright", "Full Organ", "Slow Rotor", "Fast Rotor",
                "Dark Organ", "Dirty Organ"
            ]
        );
        assert_eq!(bank[0].category, "Electric piano");
        assert_eq!(bank[6].category, "Piano");
        assert_eq!(bank[9].category, "Organ");
        assert_eq!(bank[1].tags, vec!["mellow"]);
        assert_eq!(bank[2].tags, vec!["driven"]);
        assert_eq!(bank[3].tags, vec!["tremolo"]);
        assert_eq!(bank[4].tags, vec!["pan"]);
        assert_eq!(bank[10].tags, vec!["rotary"]);
        assert_eq!(bank[13].tags, vec!["driven"]);
        assert!(bank[0].tags.is_empty() && bank[5].tags.is_empty() && bank[8].tags.is_empty() && bank[12].tags.is_empty());
    }

    // A preset writes the documented state (0xD5: u32 1, wavetable name, 15 knobs), clears the
    // zones and model parameters, and points the channel at LYNX's own wavetable set.
    #[test]
    fn presets_write_the_documented_state() {
        let bank = fl_keys_bank();
        let c = applied(&bank, 0);
        assert!(c.zones.is_empty() && c.model_params.is_empty());
        assert_eq!(c.sample_path, native_data::own_path(InstrumentKind::Flkeys));
        let s = state_of(&c);
        assert_eq!(s.wavetable, "Rhodes");
        // The knobs' middle, as in the C++ `make`.
        assert_eq!(s.knobs, [0, 0, 0, 0, 500, 1000, 0, 1000, 0, 0, 0, 0, 0, 20000, 0]);

        let s = state_of(&applied(&bank, 1)); // Soft Tines
        assert_eq!(s.knobs[Knob::Hardness as usize], -400);
        assert_eq!(s.knobs[Knob::Muffle as usize], 300);
        assert_eq!(s.knobs[Knob::Treble as usize], -300);
        assert_eq!(s.knobs[Knob::VelMuffle as usize], 1000); // untouched default

        let s = state_of(&applied(&bank, 4)); // Auto-pan Keys
        assert_eq!(s.wavetable, "Rhodes");
        assert_eq!(s.knobs[Knob::PanTrem as usize], 600);
        assert_eq!(s.knobs[Knob::LfoRate as usize], 26000);
        assert_eq!(s.knobs[Knob::Stereo as usize], 1500);

        let s = state_of(&applied(&bank, 8)); // Bright Upright
        assert_eq!(s.wavetable, "Grand Piano");
        assert_eq!(s.knobs[Knob::Muffle as usize], 850);
        assert_eq!(s.knobs[Knob::Treble as usize], 350);
        assert_eq!(s.knobs[Knob::Stereo as usize], 1400);

        let s = state_of(&applied(&bank, 13)); // Dirty Organ
        assert_eq!(s.wavetable, "Roto Organ");
        assert_eq!(s.knobs[Knob::Overdrive as usize], 500);
        assert_eq!(s.knobs[Knob::PanTrem as usize], 500);
        assert_eq!(s.knobs[Knob::LfoRate as usize], 36000);
    }

    // Every written knob is inside its documented range (`knobRange`).
    #[test]
    fn every_knob_is_in_range() {
        let bank = fl_keys_bank();
        for (i, preset) in bank.iter().enumerate() {
            let mut c = ChannelDef::default();
            (preset.apply)(&mut c);
            let s = state_of(&c);
            for (k, v) in s.knobs.iter().enumerate() {
                let r = flkeys::KNOB_RANGE[k];
                assert!((r.min..=r.max).contains(v), "{} knob {} = {v} outside {}..={}", preset.name, r.name, r.min, r.max);
            }
            assert_eq!(s.wavetable.is_empty(), false, "{i}");
        }
    }
}
