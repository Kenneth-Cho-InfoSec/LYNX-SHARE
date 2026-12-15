//! Port of `src/core/HarmlessBank.cpp`: LYNX's own Harmless presets on Harmless's engine. Values are the
//! plugin's raw parameter numbers; every preset starts from FL's untouched patch (saw, open filter, no
//! modulation, effects off) and sets what it changes.

#![allow(dead_code)] // the C++ enum names every parameter; a preset uses a subset

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_dsp_b::harmless::{harmless_default_model_params, HARMLESS_COMBO_INDEX};
use lynx_platform::lynx_banks;

use super::{BankPreset, ParamTable};

const PHASE_RAND: i32 = 0;
const LOW_PROTECT: i32 = 1;
const SUB1: i32 = 2;
const SUB3: i32 = 3;
const SUB4: i32 = 4;
const EQ1: i32 = 5;
const MASK1: i32 = 11;
const MASK_MIX: i32 = 23;
const MASK_LFO: i32 = 24;
const TREM: i32 = 25;
const ATT: i32 = 26;
const DEC: i32 = 27;
const REL: i32 = 28;
const VEL_ATT: i32 = 29;
const PLUCK: i32 = 31;
const PLUCK_VEL: i32 = 32;
const PLUCK_ALT: i32 = 33;
const PLUCK_MASK: i32 = 34;
const VOL: i32 = 36;
const VEL_VOL: i32 = 37;
const PITCH: i32 = 38;
const DETUNE: i32 = 39;
const GRIT: i32 = 40;
const VIB: i32 = 41;
const PITCH_LFO: i32 = 42;
const PORTA: i32 = 43;
const MONO: i32 = 44;
const PORTA_TIME: i32 = 45;
const ADAPTIVE: i32 = 47;
const F_ATT: i32 = 48;
const F_DEC: i32 = 49;
const F_ATT_SLOPE: i32 = 50;
const F_DEC_SLOPE: i32 = 51;
const F_ENV: i32 = 52;
const VEL_F_ENV: i32 = 53;
const FREQ: i32 = 54;
const WIDTH: i32 = 56;
const KEY_TRACK: i32 = 57;
const F_LFO: i32 = 58;
const RES: i32 = 59;
const RES_OFS: i32 = 61;
const SELF_OSC: i32 = 62;
const UNI_ORDER: i32 = 65;
const UNI_PAN: i32 = 66;
const UNI_PITCH: i32 = 67;
const UNI_PHASE: i32 = 68;
const UNI_VAR: i32 = 69;
const UNI_TYPE: i32 = 70;
const PH_MIX: i32 = 71;
const PH_WIDTH: i32 = 73;
const PH_WIDTH_LFO: i32 = 74;
const PH_OFS: i32 = 75;
const PH_OFS_LFO: i32 = 76;
const PH_SPEED: i32 = 77;
const HZ_MIX: i32 = 79;
const HZ_WIDTH: i32 = 80;
const HZ_STRENGTH: i32 = 83;
const HZ_TYPE: i32 = 84;
const HZ_POS: i32 = 85;
const LFO_SHAPE: i32 = 86;
const LFO_GLOBAL: i32 = 87;
const LFO_ATT: i32 = 88;
const LFO_SPEED: i32 = 89;
const CH_TYPE: i32 = 90;
const CH_MIX: i32 = 91;
const DEL_TYPE: i32 = 92;
const DEL_VOL: i32 = 93;
const DEL_FB: i32 = 94;
const DEL_TIME: i32 = 95;
const REV_TYPE: i32 = 96;
const REV_WET: i32 = 97;

const FILTER_TYPE: i32 = HARMLESS_COMBO_INDEX as i32;
const RES_TYPE: i32 = HARMLESS_COMBO_INDEX as i32 + 1;
const PHASER_TYPE: i32 = HARMLESS_COMBO_INDEX as i32 + 2;
const COLOUR: i32 = HARMLESS_COMBO_INDEX as i32 + 4;

fn make(name: &str, category: &str, tags: &[&str], values: &[(i32, f32)]) -> BankPreset {
    let mut params = harmless_default_model_params();
    for &(index, value) in values {
        if index >= 0 && (index as usize) < params.len() {
            params[index as usize] = value;
        }
    }
    preset(name, category, tags, params)
}

fn mask(values: &mut Vec<(i32, f32)>, levels: &[f32]) {
    for (i, &l) in levels.iter().enumerate() {
        values.push((MASK1 + i as i32, l));
    }
}

fn preset(name: &str, category: &str, tags: &[&str], params: Vec<f32>) -> BankPreset {
    let table = ParamTable::from_pairs(params.iter().enumerate().map(|(i, &v)| (i as i32, v)));
    let state = params.clone();
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), table, move |c: &mut ChannelDef| {
        c.model_params = state.clone();
    })
}

/// `lynx::banks::harmlessBank`.
pub fn bank() -> Vec<BankPreset> {
    let mut b = Vec::new();
    b.push(make("Init Saw", "Init", &["init", "saw"], &[(REL, 250.0)]));

    // --- bass
    b.push(make(
        "Round Sub Bass",
        "Bass",
        &["sub", "mono", "dark"],
        &[
            (SUB1, 900.0),
            (FREQ, 2600.0),
            (WIDTH, 600.0),
            (F_ENV, 300.0),
            (F_DEC, 260.0),
            (MONO, 1.0),
            (PORTA, 1.0),
            (PORTA_TIME, 300.0),
            (REL, 180.0),
            (VOL, 900.0),
            (VEL_VOL, 1.0),
        ],
    ));
    b.push(make(
        "Rubber Pluck Bass",
        "Bass",
        &["pluck", "punchy"],
        &[
            (VOL, 1200.0),
            (FREQ, 2200.0),
            (F_ENV, 700.0),
            (F_DEC, 230.0),
            (F_DEC_SLOPE, -400.0),
            (RES, 300.0),
            (PLUCK, 380.0),
            (DEC, 420.0),
            (REL, 160.0),
            (MONO, 1.0),
            (VEL_F_ENV, 1.0),
        ],
    ));
    b.push(make(
        "Square Growl",
        "Bass",
        &["square", "gritty"],
        &[
            (COLOUR, 5.0),
            (FREQ, 3000.0),
            (F_ENV, 450.0),
            (F_DEC, 300.0),
            (RES, 450.0),
            (GRIT, 350.0),
            (REL, 200.0),
            (MONO, 1.0),
        ],
    ));
    b.push(make(
        "Acid Squelch",
        "Bass",
        &["acid", "resonant"],
        &[
            (VOL, 760.0),
            (FREQ, 1900.0),
            (WIDTH, 350.0),
            (F_ENV, 820.0),
            (F_DEC, 280.0),
            (RES, 780.0),
            (SELF_OSC, 300.0),
            (DEC, 1000.0),
            (REL, 120.0),
            (MONO, 1.0),
            (PORTA, 1.0),
            (PORTA_TIME, 200.0),
            (VEL_F_ENV, 1.0),
        ],
    ));
    // --- lead
    b.push(make(
        "Supersaw Lead",
        "Lead",
        &["unison", "bright"],
        &[
            (UNI_ORDER, 7.0),
            (UNI_PITCH, 150.0),
            (UNI_PAN, 128.0),
            (FREQ, 6400.0),
            (REL, 300.0),
            (VIB, 120.0),
            (CH_TYPE, 1.0),
            (CH_MIX, 300.0),
            (DEL_TYPE, 2.0),
            (DEL_VOL, 300.0),
            (DEL_FB, 350.0),
            (DEL_TIME, 144.0),
            (VOL, 1100.0),
        ],
    ));
    b.push(make(
        "Glide Mono Lead",
        "Lead",
        &["mono", "portamento"],
        &[
            (COLOUR, 1.0),
            (FREQ, 5200.0),
            (F_ENV, 300.0),
            (F_DEC, 400.0),
            (RES, 250.0),
            (MONO, 1.0),
            (PORTA, 1.0),
            (PORTA_TIME, 380.0),
            (VIB, 220.0),
            (LFO_SPEED, 3800.0),
            (REL, 260.0),
            (DEL_TYPE, 1.0),
            (DEL_VOL, 250.0),
            (DEL_FB, 300.0),
            (DEL_TIME, 96.0),
        ],
    ));
    b.push(make(
        "Hollow Square Lead",
        "Lead",
        &["square", "mask"],
        &[
            (COLOUR, 6.0),
            (MASK_MIX, 700.0),
            (FREQ, 5600.0),
            (RES, 200.0),
            (VIB, 160.0),
            (REL, 280.0),
            (REV_TYPE, 2.0),
            (REV_WET, 250.0),
        ],
    ));
    // --- pad
    b.push(make(
        "Velvet Pad",
        "Pad",
        &["warm", "unison", "slow"],
        &[
            (UNI_ORDER, 5.0),
            (UNI_PITCH, 130.0),
            (ATT, 560.0),
            (REL, 700.0),
            (FREQ, 4300.0),
            (WIDTH, 650.0),
            (F_ENV, 250.0),
            (F_ATT, 520.0),
            (F_DEC, 640.0),
            (CH_TYPE, 1.0),
            (CH_MIX, 450.0),
            (REV_TYPE, 3.0),
            (REV_WET, 380.0),
            (VOL, 690.0),
        ],
    ));
    b.push(make(
        "Phaser Choir",
        "Pad",
        &["phaser", "airy"],
        &[
            (ATT, 420.0),
            (REL, 650.0),
            (PH_MIX, 850.0),
            (PH_WIDTH, 2600.0),
            (PH_OFS, 300.0),
            (PH_SPEED, 1600.0),
            (PHASER_TYPE, 1.0),
            (UNI_ORDER, 3.0),
            (UNI_PITCH, 110.0),
            (REV_TYPE, 2.0),
            (REV_WET, 350.0),
            (VOL, 615.0),
        ],
    ));
    b.push(make(
        "Harmonized Air",
        "Pad",
        &["harmonizer", "bright", "wide"],
        &[
            (ATT, 380.0),
            (REL, 720.0),
            (HZ_MIX, 650.0),
            (HZ_WIDTH, 420.0),
            (HZ_STRENGTH, 700.0),
            (HZ_TYPE, 1.0),
            (FREQ, 5800.0),
            (CH_TYPE, 2.0),
            (CH_MIX, 500.0),
            (REV_TYPE, 4.0),
            (REV_WET, 400.0),
            (VOL, 545.0),
        ],
    ));
    {
        let mut v = vec![
            (MASK_MIX, 900.0),
            (MASK_LFO, 500.0),
            (LFO_SPEED, 1500.0),
            (ATT, 500.0),
            (REL, 750.0),
            (UNI_ORDER, 3.0),
            (UNI_PITCH, 120.0),
            (REV_TYPE, 3.0),
            (REV_WET, 420.0),
            (VOL, 715.0),
        ];
        mask(&mut v, &[1000.0, 300.0, 900.0, 200.0, 800.0, 150.0, 700.0, 150.0, 600.0, 100.0, 500.0, 100.0]);
        b.push(make("Shimmer Mask", "Pad", &["mask", "moving"], &v));
    }
    b.push(make(
        "Dark Drone",
        "Pad",
        &["dark", "drone", "resonant"],
        &[
            (COLOUR, 3.0),
            (ATT, 650.0),
            (REL, 800.0),
            (FREQ, 2500.0),
            (RES, 600.0),
            (F_LFO, 350.0),
            (LFO_SPEED, 600.0),
            (SUB1, 600.0),
            (UNI_ORDER, 3.0),
            (UNI_PITCH, 90.0),
            (REV_TYPE, 3.0),
            (REV_WET, 450.0),
            (VOL, 595.0),
        ],
    ));
    // --- pluck
    b.push(make(
        "Glass Pluck",
        "Pluck",
        &["pluck", "bright"],
        &[
            (VOL, 1250.0),
            (PLUCK, 330.0),
            (DEC, 380.0),
            (REL, 300.0),
            (FREQ, 7000.0),
            (REV_TYPE, 2.0),
            (REV_WET, 300.0),
            (DEL_TYPE, 2.0),
            (DEL_VOL, 260.0),
            (DEL_FB, 320.0),
            (DEL_TIME, 144.0),
        ],
    ));
    b.push(make(
        "Soft Mallet",
        "Pluck",
        &["mallet", "soft"],
        &[
            (VOL, 1250.0),
            (COLOUR, 6.0),
            (PLUCK, 280.0),
            (PLUCK_ALT, 1.0),
            (DEC, 330.0),
            (REL, 260.0),
            (FREQ, 4400.0),
            (VEL_F_ENV, 1.0),
            (F_ENV, 350.0),
            (F_DEC, 200.0),
            (REV_TYPE, 6.0),
            (REV_WET, 280.0),
        ],
    ));
    b.push(make(
        "Echo Pluck",
        "Pluck",
        &["delay", "rhythmic"],
        &[
            (VOL, 1200.0),
            (PLUCK, 300.0),
            (DEC, 300.0),
            (REL, 220.0),
            (FREQ, 4800.0),
            (F_ENV, 400.0),
            (F_DEC, 220.0),
            (RES, 300.0),
            (DEL_TYPE, 2.0),
            (DEL_VOL, 450.0),
            (DEL_FB, 500.0),
            (DEL_TIME, 96.0),
        ],
    ));
    // --- keys
    b.push(make(
        "Tine Keys",
        "Keys",
        &["electric", "tremolo"],
        &[
            (VOL, 485.0),
            (COLOUR, 7.0),
            (PLUCK, 450.0),
            (PLUCK_MASK, 1.0),
            (DEC, 500.0),
            (REL, 260.0),
            (TREM, 350.0),
            (FREQ, 5000.0),
            (VEL_VOL, 1.0),
            (CH_TYPE, 1.0),
            (CH_MIX, 300.0),
        ],
    ));
    {
        let mut v = vec![
            (VOL, 390.0),
            (MASK_MIX, 1000.0),
            (REL, 120.0),
            (FREQ, 6000.0),
            (VIB, 140.0),
            (LFO_SPEED, 4200.0),
            (CH_TYPE, 9.0),
            (CH_MIX, 500.0),
            (REV_TYPE, 6.0),
            (REV_WET, 220.0),
        ];
        // odd harmonics stronger: a drawbar-like organ colour
        mask(&mut v, &[1000.0, 250.0, 1000.0, 200.0, 800.0, 150.0, 700.0, 100.0, 500.0, 80.0, 400.0, 60.0]);
        b.push(make("Drawbar Organ", "Keys", &["organ", "mask"], &v));
    }
    // --- fx
    b.push(make(
        "Slow Sweep",
        "FX",
        &["sweep", "lfo"],
        &[
            (FREQ, 2400.0),
            (RES, 650.0),
            (F_LFO, 700.0),
            (LFO_SPEED, -2000.0),
            (LFO_SHAPE, 6.0),
            (ATT, 300.0),
            (REL, 600.0),
            (REV_TYPE, 3.0),
            (REV_WET, 400.0),
            (VOL, 800.0),
        ],
    ));
    b.push(make(
        "Noise Wind",
        "FX",
        &["noise", "wind"],
        &[
            (RES_TYPE, 8.0),
            (RES, 900.0),
            (RES_OFS, 0.0),
            (FREQ, 3800.0),
            (F_LFO, 500.0),
            (LFO_SPEED, 900.0),
            (ATT, 450.0),
            (REL, 700.0),
            (REV_TYPE, 4.0),
            (REV_WET, 450.0),
            (VOL, 900.0),
        ],
    ));
    b.push(make(
        "Grit Riser",
        "FX",
        &["riser", "gritty"],
        &[
            (GRIT, 600.0),
            (F_ENV, 700.0),
            (F_ATT, 700.0),
            (F_DEC, 1000.0),
            (FREQ, 1500.0),
            (RES, 500.0),
            (ATT, 600.0),
            (REL, 500.0),
            (UNI_ORDER, 5.0),
            (UNI_PITCH, 180.0),
            (REV_TYPE, 4.0),
            (REV_WET, 400.0),
            (VOL, 1400.0),
        ],
    ));
    b
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Harmless's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Harmless, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 21);
        let mut names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), bank.len());
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Harmless, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let read: ParamTable = channel.model_params.iter().enumerate().map(|(i, &v)| (i as i32, v)).collect();
            assert_eq!(read, preset.params, "{}", preset.name);
        }
    }

    #[test]
    fn a_known_preset_sets_its_parameters_on_the_default_patch() {
        let defaults = harmless_default_model_params();
        let preset = bank().into_iter().find(|p| p.name == "Acid Squelch").unwrap();
        let mut channel = ChannelDef::default();
        preset.apply(&mut channel);
        assert_eq!(channel.model_params.len(), defaults.len());
        assert_eq!(channel.model_params[FREQ as usize], 1900.0);
        assert_eq!(channel.model_params[RES as usize], 780.0);
        assert_eq!(channel.model_params[MONO as usize], 1.0);
        // untouched entries keep FL's default patch
        assert_eq!(channel.model_params[11], defaults[11]);
        assert_eq!(channel.model_params[89], defaults[89]);
    }

    #[test]
    fn init_saw_is_the_default_patch_but_for_release() {
        let defaults = harmless_default_model_params();
        let preset = bank().into_iter().find(|p| p.name == "Init Saw").unwrap();
        assert_eq!(preset.params.len(), defaults.len());
        for (i, &default) in defaults.iter().enumerate() {
            let expected = if i == REL as usize { 250.0 } else { default };
            assert_eq!(preset.params.get(i as i32), Some(expected), "parameter {i}");
        }
    }

    #[test]
    fn a_preset_replaces_the_whole_patch_of_a_dirty_channel() {
        // The C++ lambda assigns a fresh defaultParams() before setting its values.
        let defaults = harmless_default_model_params();
        let preset = bank().into_iter().find(|p| p.name == "Init Saw").unwrap();
        let mut channel = ChannelDef { model_params: vec![-5.0; defaults.len()], ..ChannelDef::default() };
        preset.apply(&mut channel);
        assert_eq!(channel.model_params.len(), defaults.len());
        assert_eq!(channel.model_params[REL as usize], 250.0);
        assert_eq!(channel.model_params[0], defaults[0]);
    }

    #[test]
    fn mask_writes_the_twelve_slots_from_mask1() {
        let bank = bank();
        let cases: [(&str, [f32; 12]); 2] = [
            ("Shimmer Mask", [1000.0, 300.0, 900.0, 200.0, 800.0, 150.0, 700.0, 150.0, 600.0, 100.0, 500.0, 100.0]),
            ("Drawbar Organ", [1000.0, 250.0, 1000.0, 200.0, 800.0, 150.0, 700.0, 100.0, 500.0, 80.0, 400.0, 60.0]),
        ];
        for (name, levels) in cases {
            let preset = bank.iter().find(|p| p.name == name).unwrap();
            for (i, level) in levels.iter().enumerate() {
                assert_eq!(preset.params.get(MASK1 + i as i32), Some(*level), "{name} mask {i}");
            }
            // mask stops after the last level; the next slot is the preset's own mask mix
            assert_eq!(preset.params.get(MASK1 + levels.len() as i32), Some(if name == "Shimmer Mask" { 900.0 } else { 1000.0 }));
        }
    }

    #[test]
    fn make_ignores_out_of_range_parameter_indices() {
        // The C++ guards index >= 0 && index < size.
        let len = harmless_default_model_params().len() as i32;
        let preset = make("Clamp", "Test", &[], &[(-1, 1.0), (0, 123.0), (len, 2.0), (len - 1, 456.0)]);
        assert_eq!(preset.params.len(), len as usize);
        assert_eq!(preset.params.get(-1), None);
        assert_eq!(preset.params.get(len), None);
        assert_eq!(preset.params.get(0), Some(123.0));
        assert_eq!(preset.params.get(len - 1), Some(456.0));
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Harmless));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Harmless, "Harmless").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Harmless);
        assert!(!default.model_params.is_empty());
    }
}
