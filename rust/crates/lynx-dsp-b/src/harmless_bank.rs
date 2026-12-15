//! LYNX's own Harmless preset bank (`src/core/HarmlessBank.cpp`): the preset
//! names, categories and tags, and the model parameter values each one sets on
//! FL's untouched patch. The `ChannelDef` apply step of the C++ is not needed
//! here: `apply_preset` writes the same values into the default parameter
//! vector of `crate::harmless`.
//!
//! See `PORTING.md`.

use crate::harmless::{harmless_default_model_params, HARMLESS_COMBO_INDEX, HARMLESS_PARAM_COUNT};

// The raw parameter indices (C++ HarmlessBank.cpp's enum).
pub const PHASE_RAND: usize = 0;
pub const LOW_PROTECT: usize = 1;
pub const SUB1: usize = 2;
pub const SUB3: usize = 3;
pub const SUB4: usize = 4;
pub const EQ1: usize = 5;
pub const MASK1: usize = 11;
pub const MASK_MIX: usize = 23;
pub const MASK_LFO: usize = 24;
pub const TREM: usize = 25;
pub const ATT: usize = 26;
pub const DEC: usize = 27;
pub const REL: usize = 28;
pub const VEL_ATT: usize = 29;
pub const PLUCK: usize = 31;
pub const PLUCK_VEL: usize = 32;
pub const PLUCK_ALT: usize = 33;
pub const PLUCK_MASK: usize = 34;
pub const VOL: usize = 36;
pub const VEL_VOL: usize = 37;
pub const PITCH: usize = 38;
pub const DETUNE: usize = 39;
pub const GRIT: usize = 40;
pub const VIB: usize = 41;
pub const PITCH_LFO: usize = 42;
pub const PORTA: usize = 43;
pub const MONO: usize = 44;
pub const PORTA_TIME: usize = 45;
pub const ADAPTIVE: usize = 47;
pub const F_ATT: usize = 48;
pub const F_DEC: usize = 49;
pub const F_ATT_SLOPE: usize = 50;
pub const F_DEC_SLOPE: usize = 51;
pub const F_ENV: usize = 52;
pub const VEL_F_ENV: usize = 53;
pub const FREQ: usize = 54;
pub const WIDTH: usize = 56;
pub const KEY_TRACK: usize = 57;
pub const F_LFO: usize = 58;
pub const RES: usize = 59;
pub const RES_OFS: usize = 61;
pub const SELF_OSC: usize = 62;
pub const UNI_ORDER: usize = 65;
pub const UNI_PAN: usize = 66;
pub const UNI_PITCH: usize = 67;
pub const UNI_PHASE: usize = 68;
pub const UNI_VAR: usize = 69;
pub const UNI_TYPE: usize = 70;
pub const PH_MIX: usize = 71;
pub const PH_WIDTH: usize = 73;
pub const PH_WIDTH_LFO: usize = 74;
pub const PH_OFS: usize = 75;
pub const PH_OFS_LFO: usize = 76;
pub const PH_SPEED: usize = 77;
pub const HZ_MIX: usize = 79;
pub const HZ_WIDTH: usize = 80;
pub const HZ_STRENGTH: usize = 83;
pub const HZ_TYPE: usize = 84;
pub const HZ_POS: usize = 85;
pub const LFO_SHAPE: usize = 86;
pub const LFO_GLOBAL: usize = 87;
pub const LFO_ATT: usize = 88;
pub const LFO_SPEED: usize = 89;
pub const CH_TYPE: usize = 90;
pub const CH_MIX: usize = 91;
pub const DEL_TYPE: usize = 92;
pub const DEL_VOL: usize = 93;
pub const DEL_FB: usize = 94;
pub const DEL_TIME: usize = 95;
pub const REV_TYPE: usize = 96;
pub const REV_WET: usize = 97;
pub const FILTER_TYPE: usize = HARMLESS_COMBO_INDEX;
pub const RES_TYPE: usize = HARMLESS_COMBO_INDEX + 1;
pub const PHASER_TYPE: usize = HARMLESS_COMBO_INDEX + 2;
pub const COLOUR: usize = HARMLESS_COMBO_INDEX + 4;

/// One bank preset: its menu entry and the parameter values it sets.
#[derive(Debug, Clone, PartialEq)]
pub struct BankPreset {
    pub name: &'static str,
    pub category: &'static str,
    pub tags: &'static [&'static str],
    pub values: &'static [(usize, f32)],
}

/// The bank in the C++ factory's order (`harmlessBank`).
pub const HARMLESS_BANK: &[BankPreset] = &[
    BankPreset { name: "Init Saw", category: "Init", tags: &["init", "saw"], values: &[(28, 250.0)] },
    BankPreset { name: "Round Sub Bass", category: "Bass", tags: &["sub", "mono", "dark"], values: &[(2, 900.0), (28, 180.0), (36, 900.0), (37, 1.0), (43, 1.0), (44, 1.0), (45, 300.0), (49, 260.0), (52, 300.0), (54, 2600.0), (56, 600.0)] },
    BankPreset { name: "Rubber Pluck Bass", category: "Bass", tags: &["pluck", "punchy"], values: &[(27, 420.0), (28, 160.0), (31, 380.0), (36, 1200.0), (44, 1.0), (49, 230.0), (51, -400.0), (52, 700.0), (53, 1.0), (54, 2200.0), (59, 300.0)] },
    BankPreset { name: "Square Growl", category: "Bass", tags: &["square", "gritty"], values: &[(28, 200.0), (40, 350.0), (44, 1.0), (49, 300.0), (52, 450.0), (54, 3000.0), (59, 450.0), (104, 5.0)] },
    BankPreset { name: "Acid Squelch", category: "Bass", tags: &["acid", "resonant"], values: &[(27, 1000.0), (28, 120.0), (36, 760.0), (43, 1.0), (44, 1.0), (45, 200.0), (49, 280.0), (52, 820.0), (53, 1.0), (54, 1900.0), (56, 350.0), (59, 780.0), (62, 300.0)] },
    BankPreset { name: "Supersaw Lead", category: "Lead", tags: &["unison", "bright"], values: &[(28, 300.0), (36, 1100.0), (41, 120.0), (54, 6400.0), (65, 7.0), (66, 128.0), (67, 150.0), (90, 1.0), (91, 300.0), (92, 2.0), (93, 300.0), (94, 350.0), (95, 144.0)] },
    BankPreset { name: "Glide Mono Lead", category: "Lead", tags: &["mono", "portamento"], values: &[(28, 260.0), (41, 220.0), (43, 1.0), (44, 1.0), (45, 380.0), (49, 400.0), (52, 300.0), (54, 5200.0), (59, 250.0), (89, 3800.0), (92, 1.0), (93, 250.0), (94, 300.0), (95, 96.0), (104, 1.0)] },
    BankPreset { name: "Hollow Square Lead", category: "Lead", tags: &["square", "mask"], values: &[(23, 700.0), (28, 280.0), (41, 160.0), (54, 5600.0), (59, 200.0), (96, 2.0), (97, 250.0), (104, 6.0)] },
    BankPreset { name: "Velvet Pad", category: "Pad", tags: &["warm", "unison", "slow"], values: &[(26, 560.0), (28, 700.0), (36, 690.0), (48, 520.0), (49, 640.0), (52, 250.0), (54, 4300.0), (56, 650.0), (65, 5.0), (67, 130.0), (90, 1.0), (91, 450.0), (96, 3.0), (97, 380.0)] },
    BankPreset { name: "Phaser Choir", category: "Pad", tags: &["phaser", "airy"], values: &[(26, 420.0), (28, 650.0), (36, 615.0), (65, 3.0), (67, 110.0), (71, 850.0), (73, 2600.0), (75, 300.0), (77, 1600.0), (96, 2.0), (97, 350.0), (102, 1.0)] },
    BankPreset { name: "Harmonized Air", category: "Pad", tags: &["harmonizer", "bright", "wide"], values: &[(26, 380.0), (28, 720.0), (36, 545.0), (54, 5800.0), (79, 650.0), (80, 420.0), (83, 700.0), (84, 1.0), (90, 2.0), (91, 500.0), (96, 4.0), (97, 400.0)] },
    BankPreset { name: "Shimmer Mask", category: "Pad", tags: &["mask", "moving"], values: &[(11, 1000.0), (12, 300.0), (13, 900.0), (14, 200.0), (15, 800.0), (16, 150.0), (17, 700.0), (18, 150.0), (19, 600.0), (20, 100.0), (21, 500.0), (22, 100.0), (23, 900.0), (24, 500.0), (26, 500.0), (28, 750.0), (36, 715.0), (65, 3.0), (67, 120.0), (89, 1500.0), (96, 3.0), (97, 420.0)] },
    BankPreset { name: "Dark Drone", category: "Pad", tags: &["dark", "drone", "resonant"], values: &[(2, 600.0), (26, 650.0), (28, 800.0), (36, 595.0), (54, 2500.0), (58, 350.0), (59, 600.0), (65, 3.0), (67, 90.0), (89, 600.0), (96, 3.0), (97, 450.0), (104, 3.0)] },
    BankPreset { name: "Glass Pluck", category: "Pluck", tags: &["pluck", "bright"], values: &[(27, 380.0), (28, 300.0), (31, 330.0), (36, 1250.0), (54, 7000.0), (92, 2.0), (93, 260.0), (94, 320.0), (95, 144.0), (96, 2.0), (97, 300.0)] },
    BankPreset { name: "Soft Mallet", category: "Pluck", tags: &["mallet", "soft"], values: &[(27, 330.0), (28, 260.0), (31, 280.0), (33, 1.0), (36, 1250.0), (49, 200.0), (52, 350.0), (53, 1.0), (54, 4400.0), (96, 6.0), (97, 280.0), (104, 6.0)] },
    BankPreset { name: "Echo Pluck", category: "Pluck", tags: &["delay", "rhythmic"], values: &[(27, 300.0), (28, 220.0), (31, 300.0), (36, 1200.0), (49, 220.0), (52, 400.0), (54, 4800.0), (59, 300.0), (92, 2.0), (93, 450.0), (94, 500.0), (95, 96.0)] },
    BankPreset { name: "Tine Keys", category: "Keys", tags: &["electric", "tremolo"], values: &[(25, 350.0), (27, 500.0), (28, 260.0), (31, 450.0), (34, 1.0), (36, 485.0), (37, 1.0), (54, 5000.0), (90, 1.0), (91, 300.0), (104, 7.0)] },
    BankPreset { name: "Drawbar Organ", category: "Keys", tags: &["organ", "mask"], values: &[(11, 1000.0), (12, 250.0), (13, 1000.0), (14, 200.0), (15, 800.0), (16, 150.0), (17, 700.0), (18, 100.0), (19, 500.0), (20, 80.0), (21, 400.0), (22, 60.0), (23, 1000.0), (28, 120.0), (36, 390.0), (41, 140.0), (54, 6000.0), (89, 4200.0), (90, 9.0), (91, 500.0), (96, 6.0), (97, 220.0)] },
    BankPreset { name: "Slow Sweep", category: "FX", tags: &["sweep", "lfo"], values: &[(26, 300.0), (28, 600.0), (36, 800.0), (54, 2400.0), (58, 700.0), (59, 650.0), (86, 6.0), (89, -2000.0), (96, 3.0), (97, 400.0)] },
    BankPreset { name: "Noise Wind", category: "FX", tags: &["noise", "wind"], values: &[(26, 450.0), (28, 700.0), (36, 900.0), (54, 3800.0), (58, 500.0), (59, 900.0), (61, 0.0), (89, 900.0), (96, 4.0), (97, 450.0), (101, 8.0)] },
    BankPreset { name: "Grit Riser", category: "FX", tags: &["riser", "gritty"], values: &[(26, 600.0), (28, 500.0), (36, 1400.0), (40, 600.0), (48, 700.0), (49, 1000.0), (52, 700.0), (54, 1500.0), (59, 500.0), (65, 5.0), (67, 180.0), (96, 4.0), (97, 400.0)] },
];

/// The bank as a vector (`harmlessBank`).
pub fn harmless_bank() -> Vec<BankPreset> {
    HARMLESS_BANK.to_vec()
}

/// The preset's parameters: FL's untouched patch with the preset's values set
/// (the C++ `apply` lambda; out-of-range indices are ignored as there).
pub fn apply_preset(p: &BankPreset) -> Vec<f32> {
    let mut params = harmless_default_model_params();
    for &(index, value) in p.values {
        if index < HARMLESS_PARAM_COUNT {
            params[index] = value;
        }
    }
    params
}

/// The menu path of a preset: `LYNX/<category>/<name>`, or `LYNX/<name>` for
/// an empty category (`relativeOf`).
pub fn relative_of(p: &BankPreset) -> String {
    if p.category.is_empty() {
        format!("LYNX/{}", p.name)
    } else {
        format!("LYNX/{}/{}", p.category, p.name)
    }
}

/// The pseudo path of a bank preset in the arrows' list (`pathOf`).
pub fn path_of(index: i32) -> String {
    format!("lynxbank:{index}")
}

/// The preset index of a pseudo path, −1 for any other path (`indexOfPath`).
pub fn index_of_path(path: &str) -> i32 {
    const PREFIX: &str = "lynxbank:";
    if path.len() <= PREFIX.len() || !path.starts_with(PREFIX) {
        return -1;
    }
    let mut v: i32 = 0;
    for b in path[PREFIX.len()..].bytes() {
        if !b.is_ascii_digit() || v > 1000000 {
            return -1;
        }
        v = v * 10 + (b - b'0') as i32;
    }
    v
}

/// A bank factory (`LynxBanks.h` `Factory`): builds an engine's presets.
pub type BankFactory = fn() -> Vec<BankPreset>;

/// The bank registry (`LynxBanks.cpp` `Registry`): factories and built banks
/// per instrument kind (the C++ `InstrumentKind` as its integer).
///
/// A caller view: the C++ keeps one global registry behind a mutex; here the
/// state is owned by the caller (or by the thread-local one below), so tests
/// register without sharing.
#[derive(Default)]
pub struct BankRegistry {
    factories: std::collections::BTreeMap<i32, Option<BankFactory>>,
    built: std::collections::BTreeMap<i32, Vec<BankPreset>>,
}

impl BankRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// The C++ `Registrar`: registers (or, with `None`, removes) a bank and
    /// drops the built copy.
    pub fn register(&mut self, kind: i32, factory: Option<BankFactory>) {
        self.factories.insert(kind, factory);
        self.built.remove(&kind);
    }

    /// The bank of an engine, built once from its factory (`bankOf`).
    pub fn bank_of(&mut self, kind: i32) -> Vec<BankPreset> {
        if let Some(b) = self.built.get(&kind) {
            return b.clone();
        }
        let Some(Some(factory)) = self.factories.get(&kind) else {
            return Vec::new();
        };
        let b = factory();
        self.built.insert(kind, b.clone());
        b
    }

    /// True when the engine has a non-empty bank (`hasBank`).
    pub fn has_bank(&mut self, kind: i32) -> bool {
        !self.bank_of(kind).is_empty()
    }

    /// The engines with a non-empty bank, in kind order (`kindsWithBanks`).
    pub fn kinds_with_banks(&mut self) -> Vec<i32> {
        let kinds: Vec<i32> = self.factories.iter().filter(|(_, f)| f.is_some()).map(|(&k, _)| k).collect();
        kinds.into_iter().filter(|&k| self.has_bank(k)).collect()
    }
}

thread_local! {
    static REGISTRY: std::cell::RefCell<BankRegistry> = std::cell::RefCell::new(BankRegistry::new());
}

/// Registers (or removes) an engine's bank in this thread's registry
/// (the C++ global `Registrar`).
pub fn register_bank(kind: i32, factory: Option<BankFactory>) {
    REGISTRY.with(|r| r.borrow_mut().register(kind, factory));
}

/// The bank of an engine from this thread's registry (`bankOf`).
pub fn bank_of(kind: i32) -> Vec<BankPreset> {
    REGISTRY.with(|r| r.borrow_mut().bank_of(kind))
}

/// True when this thread's registry has a non-empty bank for the engine.
pub fn has_bank(kind: i32) -> bool {
    REGISTRY.with(|r| r.borrow_mut().has_bank(kind))
}

/// The engines with a bank in this thread's registry (`kindsWithBanks`).
pub fn kinds_with_banks() -> Vec<i32> {
    REGISTRY.with(|r| r.borrow_mut().kinds_with_banks())
}

/// The bank factory of `HarmlessBank.cpp` (`LynxBankList.inc`'s entry).
pub fn harmless_factory() -> Vec<BankPreset> {
    HARMLESS_BANK.to_vec()
}

/// The channel fields the bank's apply step touches. The C++ `ChannelDef` has
/// more (volume, pan, mixer insert, Misc tab); `with_preset` keeps everything
/// but these, so the caller's own view stays as it was.
#[derive(Debug, Clone, PartialEq)]
pub struct PresetChannel {
    pub instrument: i32,
    pub name: String,
    pub model_params: Vec<f32>,
}

/// `current` with preset `index` of `bank`: the preset's sound, the channel's
/// instrument kept and the channel named after the preset (`withPreset`).
/// Nothing for a bad index.
pub fn with_preset(current: &PresetChannel, bank: &[BankPreset], index: i32) -> Option<PresetChannel> {
    if index < 0 || index as usize >= bank.len() {
        return None;
    }
    let p = &bank[index as usize];
    Some(PresetChannel {
        instrument: current.instrument,
        name: p.name.to_string(),
        model_params: apply_preset(p),
    })
}

/// A new channel of an engine from its bank's first preset, named after the
/// engine (`defaultChannel`). Nothing for an empty bank.
pub fn default_channel(instrument: i32, engine_name: &str, bank: &[BankPreset]) -> Option<PresetChannel> {
    let first = bank.first()?;
    Some(PresetChannel { instrument, name: engine_name.to_string(), model_params: apply_preset(first) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harmless::{harmless_default_model_params, HARMLESS_PARAM_COUNT};

    fn by_name(name: &str) -> &'static BankPreset {
        HARMLESS_BANK.iter().find(|p| p.name == name).unwrap()
    }

    fn value(p: &BankPreset, index: usize) -> Option<f32> {
        p.values.iter().find(|&&(i, _)| i == index).map(|&(_, v)| v)
    }

    #[test]
    fn bank_matches_the_cpp_factory() {
        // C++ harmlessBank(): 21 presets, in the factory's order, with the C++ names / categories / tags
        assert_eq!(HARMLESS_BANK.len(), 21);
        assert_eq!(harmless_bank().len(), 21);
        let names: Vec<&str> = HARMLESS_BANK.iter().map(|p| p.name).collect();
        assert_eq!(names[0], "Init Saw");
        assert_eq!(names[20], "Grit Riser");
        assert_eq!(&names[1..5], &["Round Sub Bass", "Rubber Pluck Bass", "Square Growl", "Acid Squelch"]);
        let p = by_name("Init Saw");
        assert_eq!((p.category, p.tags), ("Init", &["init", "saw"][..]));
        assert_eq!(by_name("Supersaw Lead").category, "Lead");
        assert_eq!(by_name("Shimmer Mask").tags, &["mask", "moving"][..]);
        assert_eq!(by_name("Noise Wind").category, "FX");
        assert_eq!(relative_of(by_name("Supersaw Lead")), "LYNX/Lead/Supersaw Lead");
    }

    #[test]
    fn preset_values_match_the_cpp() {
        // spot values from the C++ presets (the enum indices of HarmlessBank.cpp)
        let p = by_name("Supersaw Lead");
        for (index, want) in [(UNI_ORDER, 7.0), (UNI_PAN, 128.0), (UNI_PITCH, 150.0), (FREQ, 6400.0), (REL, 300.0),
                              (VIB, 120.0), (CH_TYPE, 1.0), (CH_MIX, 300.0), (DEL_TYPE, 2.0), (DEL_VOL, 300.0),
                              (DEL_FB, 350.0), (DEL_TIME, 144.0), (VOL, 1100.0)] {
            assert_eq!(value(p, index), Some(want), "Supersaw Lead {index}");
        }
        let p = by_name("Round Sub Bass");
        for (index, want) in [(SUB1, 900.0), (FREQ, 2600.0), (WIDTH, 600.0), (F_ENV, 300.0), (F_DEC, 260.0),
                              (MONO, 1.0), (PORTA, 1.0), (PORTA_TIME, 300.0), (REL, 180.0), (VOL, 900.0), (VEL_VOL, 1.0)] {
            assert_eq!(value(p, index), Some(want), "Round Sub Bass {index}");
        }
        // the combos sit after the 100 knobs
        assert_eq!(value(by_name("Square Growl"), COLOUR), Some(5.0));
        assert_eq!(value(by_name("Phaser Choir"), PHASER_TYPE), Some(1.0));
        assert_eq!(value(by_name("Noise Wind"), RES_TYPE), Some(8.0));
        assert_eq!(value(by_name("Slow Sweep"), LFO_SHAPE), Some(6.0));
        // negative values are kept
        assert_eq!(value(by_name("Slow Sweep"), LFO_SPEED), Some(-2000.0));
        assert_eq!(value(by_name("Rubber Pluck Bass"), F_DEC_SLOPE), Some(-400.0));
        // the mask helper writes the 12 mask levels from MASK1 up
        let p = by_name("Shimmer Mask");
        assert_eq!(value(p, MASK_MIX), Some(900.0));
        assert_eq!(value(p, MASK_LFO), Some(500.0));
        for (i, want) in [1000.0, 300.0, 900.0, 200.0, 800.0, 150.0, 700.0, 150.0, 600.0, 100.0, 500.0, 100.0].iter().enumerate() {
            assert_eq!(value(p, MASK1 + i), Some(*want), "Shimmer mask {i}");
        }
        let p = by_name("Drawbar Organ");
        assert_eq!(value(p, CH_TYPE), Some(9.0));
        for (i, want) in [1000.0, 250.0, 1000.0, 200.0, 800.0, 150.0, 700.0, 100.0, 500.0, 80.0, 400.0, 60.0].iter().enumerate() {
            assert_eq!(value(p, MASK1 + i), Some(*want), "Drawbar mask {i}");
        }
        // every index is inside the model parameter vector
        for p in HARMLESS_BANK {
            for &(index, _) in p.values {
                assert!(index < HARMLESS_PARAM_COUNT, "{} {index}", p.name);
            }
        }
    }

    #[test]
    fn bank_registry_matches_the_cpp() {
        // an empty registry: no bank, nothing listed
        let mut r = BankRegistry::new();
        assert!(r.bank_of(3).is_empty());
        assert!(!r.has_bank(3));
        assert!(r.kinds_with_banks().is_empty());
        // registering a factory builds it once; kinds are listed in kind order
        r.register(3, Some(harmless_factory));
        r.register(1, Some(harmless_factory));
        assert_eq!(r.bank_of(3).len(), 21);
        assert_eq!(r.bank_of(3), HARMLESS_BANK.to_vec());
        assert!(r.has_bank(3));
        assert_eq!(r.kinds_with_banks(), vec![1, 3]);
        // an empty bank is registered but not listed
        r.register(2, Some(|| Vec::new()));
        assert!(!r.has_bank(2));
        assert_eq!(r.kinds_with_banks(), vec![1, 3]);
        // re-registering drops the built copy and builds the new factory
        r.register(3, Some(|| vec![BankPreset { name: "Only", category: "X", tags: &[], values: &[] }]));
        assert_eq!(r.bank_of(3).len(), 1);
        // removing it
        r.register(3, None);
        assert!(r.bank_of(3).is_empty());
        assert_eq!(r.kinds_with_banks(), vec![1]);
        // the thread-local registry is the same logic, isolated per thread
        register_bank(5, Some(harmless_factory));
        assert_eq!(bank_of(5).len(), 21);
        assert!(has_bank(5));
        assert!(kinds_with_banks().contains(&5));
        register_bank(5, None);
        assert!(!has_bank(5));
    }

    #[test]
    fn bank_paths_and_channel_plumbing_match_the_cpp() {
        // pathOf / indexOfPath
        assert_eq!(path_of(0), "lynxbank:0");
        assert_eq!(path_of(123), "lynxbank:123");
        for i in [0, 1, 99, 1000000] {
            assert_eq!(index_of_path(&path_of(i)), i);
        }
        for bad in ["", "lynxbank:", "lynxbank", "lynxbank:x", "lynxbank:12x", "xlynxbank:1", "lynxbank:100000000", "lynxbank:-1"] {
            assert_eq!(index_of_path(bad), -1, "{bad}");
        }
        // relativeOf: an empty category has no slash
        let p = BankPreset { name: "Solo", category: "", tags: &[], values: &[] };
        assert_eq!(relative_of(&p), "LYNX/Solo");
        // withPreset: the preset's sound, the channel's instrument, the preset's name
        let cur = PresetChannel { instrument: 7, name: "mine".into(), model_params: vec![1.0; HARMLESS_PARAM_COUNT] };
        let out = with_preset(&cur, HARMLESS_BANK, 2).unwrap();
        assert_eq!(out.instrument, 7);
        assert_eq!(out.name, "Rubber Pluck Bass");
        assert_eq!(out.model_params, apply_preset(by_name("Rubber Pluck Bass")));
        assert_eq!(with_preset(&cur, HARMLESS_BANK, -1), None);
        assert_eq!(with_preset(&cur, HARMLESS_BANK, 21), None);
        assert_eq!(with_preset(&cur, &[], 0), None);
        // defaultChannel: the first preset, named after the engine
        assert_eq!(default_channel(3, "Harmless", &[]), None);
        let d = default_channel(3, "Harmless", HARMLESS_BANK).unwrap();
        assert_eq!((d.instrument, d.name.as_str()), (3, "Harmless"));
        assert_eq!(d.model_params, apply_preset(by_name("Init Saw")));
    }

    #[test]
    fn apply_preset_starts_from_the_untouched_patch() {
        let defaults = harmless_default_model_params();
        let applied = apply_preset(by_name("Init Saw"));
        assert_eq!(applied.len(), HARMLESS_PARAM_COUNT);
        assert_eq!(applied[REL], 250.0);
        for i in 0..HARMLESS_PARAM_COUNT {
            if i != REL {
                assert_eq!(applied[i], defaults[i], "index {i}");
            }
        }
        // out-of-range indices are ignored, as the C++ lambda's bounds test
        let bad = BankPreset { name: "x", category: "x", tags: &[], values: &[(HARMLESS_PARAM_COUNT, 1.0)] };
        assert_eq!(apply_preset(&bad), defaults);
    }
}
