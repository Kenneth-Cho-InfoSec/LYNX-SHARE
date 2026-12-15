//! The shape of LYNX's own preset banks (`src/core/*Bank.cpp`): a factory preset is a name, a menu folder, search
//! words and an engine parameter table, plus what writes it into a channel. Registered through `lynx-platform`'s
//! `lynx_banks` registry (`Preset::apply`), one bank per engine kind.
//!
//! The bank *data* of an engine is here only when its state type is in this Rust workspace (PoiZone in
//! `lynx-dsp-b`, Harmless and Toxic in `lynx-dsp-b`, FL Keys in `lynx-core-d`) or its state is a plain LYNX encoding
//! (DX10, BeepMap, Kepler, ...). LYNX Model's bank is with its engine in `lynx-physmod`; the other banks' state
//! encoders live with their engines, which are not ported yet, and stay in `PORTING.md`'s remaining list.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use lynx_core::cowvector::CowVector;
use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

pub mod bank_states;
pub mod bass_drum;
pub mod beep_map;
pub mod drum_synth;
pub mod drumaxx;
pub mod drumpad;
pub mod dx10;
pub mod fl_keys;
pub mod fruit_kick;
pub mod gms;
pub mod granulizer;
pub mod harmless;
pub mod harmor;
pub mod helix;
pub mod kepler;
pub mod lynx_drums;
pub mod mini_synth;
pub mod morphine;
pub mod ogun;
pub mod plucked;
pub mod poi_zone;
pub mod sakura;
pub mod sawer;
pub mod sim_synth;
pub mod slayer;
pub mod sytrus;
pub mod toxic;
pub mod transistor_bass;
pub mod trims;

/// A preset's engine parameter table: parameter index -> value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParamTable {
    values: BTreeMap<i32, f32>,
}

impl ParamTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_pairs(pairs: impl IntoIterator<Item = (i32, f32)>) -> Self {
        Self { values: pairs.into_iter().collect() }
    }

    pub fn set(&mut self, index: i32, value: f32) {
        self.values.insert(index, value);
    }

    pub fn get(&self, index: i32) -> Option<f32> {
        self.values.get(&index).copied()
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (i32, f32)> + '_ {
        self.values.iter().map(|(&i, &v)| (i, v))
    }
}

impl FromIterator<(i32, f32)> for ParamTable {
    fn from_iter<T: IntoIterator<Item = (i32, f32)>>(iter: T) -> Self {
        Self::from_pairs(iter)
    }
}

/// One factory preset.
#[derive(Clone)]
pub struct BankPreset {
    pub name: String,
    /// the folder in the menus: "Bass", "Lead", "Pad", "Pluck", "Keys", "FX", "Init"...
    pub category: String,
    pub tags: Vec<String>,
    /// the engine parameter table the preset stands for
    pub params: ParamTable,
    apply: Arc<dyn Fn(&mut ChannelDef) + Send + Sync>,
}

impl BankPreset {
    pub fn new(
        name: impl Into<String>,
        category: impl Into<String>,
        tags: Vec<String>,
        params: ParamTable,
        apply: impl Fn(&mut ChannelDef) + Send + Sync + 'static,
    ) -> Self {
        Self { name: name.into(), category: category.into(), tags, params, apply: Arc::new(apply) }
    }

    /// Writes the preset into a channel (the C++ `Preset::apply`).
    pub fn apply(&self, channel: &mut ChannelDef) {
        (self.apply)(channel);
    }

    /// The preset as `lynx-platform`'s bank registry takes it.
    pub fn as_platform_preset(&self) -> lynx_banks::Preset {
        let apply = self.apply.clone();
        lynx_banks::Preset::new(self.name.clone(), self.category.clone(), self.tags.clone(), move |c| apply(c))
    }
}

impl fmt::Debug for BankPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BankPreset")
            .field("name", &self.name)
            .field("category", &self.category)
            .field("tags", &self.tags)
            .field("params", &self.params)
            .finish_non_exhaustive()
    }
}

/// A bank as the registry's factory returns it.
pub fn platform_presets(presets: &[BankPreset]) -> Vec<lynx_banks::Preset> {
    presets.iter().map(BankPreset::as_platform_preset).collect()
}

/// Registers a bank's factory function with `lynx_banks` for `kind`.
pub fn register(kind: InstrumentKind, factory: fn() -> Vec<lynx_banks::Preset>) {
    lynx_banks::register_bank(kind, Some(factory));
}

pub(crate) fn set_plugin_state(channel: &mut ChannelDef, state: Vec<u8>) {
    channel.plugin_state = CowVector::from_vec(state);
}

/// The own-data path of `core/NativeData` for the engines this crate's banks name
/// (`lynxdata:<engine>/<revision>`); the full table lives with the plugin-hosting crates.
pub(crate) fn own_data_path(kind: InstrumentKind) -> String {
    let engine = match kind {
        InstrumentKind::Transistorbass => "transistorbass",
        InstrumentKind::Minisynth => "minisynth",
        InstrumentKind::Sawer => "sawer",
        InstrumentKind::Bassdrum => "bassdrum",
        InstrumentKind::Gms => "gms",
        InstrumentKind::Morphine => "morphine",
        InstrumentKind::Kepler => "kepler",
        InstrumentKind::Toxic => "toxic",
        InstrumentKind::Drumsynth => "drumsynth",
        InstrumentKind::Boobass => "boobass",
        InstrumentKind::Slayer => "slayer",
        InstrumentKind::KeplerExo => "keplerexo",
        InstrumentKind::Flkeys => "flkeys",
        _ => return String::new(),
    };
    format!("lynxdata:{engine}/1")
}

/// Sets the own-data path when the channel has none yet (the C++ banks' `if (samplePath.empty())`).
pub(crate) fn own_path_if_empty(channel: &mut ChannelDef, kind: InstrumentKind) {
    if channel.sample_path.is_empty() {
        channel.sample_path = own_data_path(kind);
    }
}

/// "SSLF" + body size + a 4-byte tag + little-endian f32s: several engines' saved-state shape.
pub(crate) fn sslf_floats(tag: &[u8; 4], floats: &[f32]) -> Vec<u8> {
    let mut s = b"SSLF".to_vec();
    s.extend_from_slice(&((4 + 4 * floats.len()) as u32).to_le_bytes());
    s.extend_from_slice(tag);
    for v in floats {
        s.extend_from_slice(&v.to_le_bytes());
    }
    s
}

/// The `count` f32s at `at` as a parameter table (the read-back of `sslf_floats`-shaped states).
pub(crate) fn floats_at(state: &[u8], at: usize, count: usize) -> Option<ParamTable> {
    if state.len() < at + 4 * count {
        return None;
    }
    Some(ParamTable::from_pairs((0..count).map(|i| {
        (i as i32, f32::from_le_bytes(state[at + 4 * i..at + 4 * i + 4].try_into().unwrap()))
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_param_table_keeps_the_last_value_per_index_in_order() {
        let mut t = ParamTable::new();
        assert!(t.is_empty());
        t.set(2, 0.5);
        t.set(0, 1.0);
        t.set(2, 0.25); // overwritten
        assert_eq!(t.len(), 2);
        assert_eq!(t.get(2), Some(0.25));
        assert_eq!(t.get(9), None);
        assert_eq!(t.iter().collect::<Vec<_>>(), vec![(0, 1.0), (2, 0.25)]);
        let built: ParamTable = [(3, 3.0), (3, 4.0)].into_iter().collect();
        assert_eq!(built.get(3), Some(4.0));
    }

    #[test]
    fn sslf_floats_round_trip_through_floats_at() {
        let state = sslf_floats(b"Syn4", &[0.5, -1.0, 2.0]);
        assert_eq!(&state[0..4], b"SSLF");
        assert_eq!(u32::from_le_bytes(state[4..8].try_into().unwrap()), 4 + 12);
        assert_eq!(&state[8..12], b"Syn4");
        let table = floats_at(&state, 12, 3).unwrap();
        assert_eq!(table.iter().collect::<Vec<_>>(), vec![(0, 0.5), (1, -1.0), (2, 2.0)]);
        assert!(floats_at(&state, 12, 4).is_none()); // past the end
        assert!(floats_at(&state, 100, 1).is_none());
        assert_eq!(floats_at(&state, 12, 0).unwrap().len(), 0);
    }

    #[test]
    fn the_own_data_paths_are_the_nativedata_table() {
        // core/NativeData.cpp setOf: 13 engines, revision 1
        for (kind, engine) in [
            (InstrumentKind::Transistorbass, "transistorbass"),
            (InstrumentKind::Minisynth, "minisynth"),
            (InstrumentKind::Sawer, "sawer"),
            (InstrumentKind::Bassdrum, "bassdrum"),
            (InstrumentKind::Gms, "gms"),
            (InstrumentKind::Morphine, "morphine"),
            (InstrumentKind::Kepler, "kepler"),
            (InstrumentKind::Toxic, "toxic"),
            (InstrumentKind::Drumsynth, "drumsynth"),
            (InstrumentKind::Boobass, "boobass"),
            (InstrumentKind::Slayer, "slayer"),
            (InstrumentKind::KeplerExo, "keplerexo"),
            (InstrumentKind::Flkeys, "flkeys"),
        ] {
            assert_eq!(own_data_path(kind), format!("lynxdata:{engine}/1"), "{kind:?}");
        }
        assert_eq!(own_data_path(InstrumentKind::Dx10), "");

        // a bank fills an empty path only: the channel's own file is kept (tests/Design168pTests.inc:230)
        let mut c = ChannelDef::default();
        own_path_if_empty(&mut c, InstrumentKind::Sawer);
        assert_eq!(c.sample_path, "lynxdata:sawer/1");
        let mut c = ChannelDef { sample_path: "keep".to_owned(), ..ChannelDef::default() };
        own_path_if_empty(&mut c, InstrumentKind::Sawer);
        assert_eq!(c.sample_path, "keep");
    }

    #[test]
    fn dispatch_keeps_the_channels_own_settings_and_names_the_preset() {
        // core/LynxBanks.cpp withPreset: the sound from the preset, the channel named after it, its own settings kept
        fruit_kick::register();
        assert!(lynx_banks::has_bank(InstrumentKind::Fruitkick));
        let bank = lynx_banks::bank_of(InstrumentKind::Fruitkick).unwrap();
        let mut mine = ChannelDef {
            instrument: InstrumentKind::Fruitkick,
            name: "Mine".to_owned(),
            sample_path: "keep".to_owned(),
            ..ChannelDef::default()
        };
        let loaded = lynx_banks::with_preset(&mine, 1).expect("a bank preset");
        assert_eq!(loaded.instrument, InstrumentKind::Fruitkick);
        assert_eq!(loaded.sample_path, "keep");
        assert_eq!(loaded.name, bank[1].name);
        assert!(lynx_banks::with_preset(&mine, -1).is_none());
        assert!(lynx_banks::with_preset(&mine, bank.len() as i32).is_none());
        // defaultChannel: the first preset under the engine's name
        let def = lynx_banks::default_channel(InstrumentKind::Fruitkick, "Fruit Kick").unwrap();
        assert_eq!(def.name, "Fruit Kick");
        (bank[0].apply)(&mut mine);
        assert_eq!(mine.plugin_state.vec().len(), 4 + 4 * 6);
        assert_eq!(def.plugin_state.vec(), mine.plugin_state.vec());
    }

    #[test]
    fn every_cpp_generator_bank_has_a_rust_registration() {
        // core/LynxBankList.inc: one line per engine (LYNX Model is ported with its engine in lynx-physmod).
        use lynx_core::song::InstrumentKind as K;
        toxic::register();
        poi_zone::register();
        fruit_kick::register();
        plucked::register();
        drumpad::register();
        sakura::register();
        drumaxx::register();
        drum_synth::register();
        harmless::register();
        dx10::register();
        sim_synth::register();
        beep_map::register();
        granulizer::register();
        helix::register();
        mini_synth::register();
        sawer::register();
        bass_drum::register();
        gms::register();
        sytrus::register();
        ogun::register();
        ogun::register_autogun();
        morphine::register();
        kepler::register();
        kepler::register_exo();
        harmor::register();
        slayer::register();
        transistor_bass::register();
        fl_keys::register();
        lynx_drums::register();
        for kind in [
            K::Toxic, K::Poizone, K::Fruitkick, K::Plucked, K::Drumpad, K::Sakura, K::Drumaxx, K::Drumsynth,
            K::Harmless, K::Dx10, K::Simsynth, K::Beepmap, K::Granulizer, K::Helix, K::Minisynth, K::Sawer,
            K::Bassdrum, K::Gms, K::Sytrus, K::Ogun, K::Autogun, K::Morphine, K::Kepler, K::KeplerExo,
            K::Harmor, K::Slayer, K::Transistorbass, K::Flkeys, K::Kick, K::Snare, K::Clap, K::Hat,
        ] {
            assert!(lynx_banks::has_bank(kind), "{kind:?}");
        }
    }

    #[test]
    fn platform_presets_carry_name_category_and_tags() {
        let presets = platform_presets(&fruit_kick::bank());
        let deep = presets.iter().find(|p| p.name == "Deep 808").unwrap();
        assert_eq!(deep.category, "Kick");
        assert_eq!(deep.tags, vec!["kick".to_owned(), "analog".to_owned()]);
        let mut c = ChannelDef::default();
        (deep.apply)(&mut c);
        assert_eq!(c.plugin_state.vec().len(), 4 + 4 * 6);
    }
}

