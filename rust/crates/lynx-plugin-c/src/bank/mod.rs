//! The shape of LYNX's own preset banks (`src/core/*Bank.cpp`): a factory preset is a name, a menu folder, search
//! words and an engine parameter table, plus what writes it into a channel. Registered through `lynx-platform`'s
//! `lynx_banks` registry (`Preset::apply`), one bank per engine kind.
//!
//! The bank *data* of an engine is here only when its state type is in this Rust workspace (PoiZone in
//! `lynx-dsp-b`) or its state is a plain LYNX encoding (DX10). LYNX Model's bank is with its engine in
//! `lynx-physmod`; the other banks' state encoders live with their engines, which are not ported yet, and stay in
//! `PORTING.md`'s remaining list.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use lynx_core::cowvector::CowVector;
use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

pub mod bass_drum;
pub mod drum_synth;
pub mod dx10;
pub mod gms;
pub mod kepler;
pub mod mini_synth;
pub mod morphine;
pub mod poi_zone;
pub mod sawer;
pub mod slayer;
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

