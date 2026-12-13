//! Port of `src/core/LynxBanks.{h,cpp}`: LYNX's own preset banks for the engines it reproduces. The bank *data* lives
//! in the engine's bank files (each a factory of presets that write a channel); the registry, the presets' paths, and
//! the with-preset / default-channel rules are here, against `lynx-core`'s `ChannelDef` and `InstrumentKind`.
//!
//! The bank factories of `src/core/*Bank.cpp` are not in this crate: a preset writes engine parameter tables
//! (`ModelParams` / `SynthParams`, in the engine crates) through `modelparams::tableOf`. [`Preset::apply`] is that
//! boundary; a bank can be registered at run time with [`register_bank`].

use lynx_core::song::{ChannelDef, InstrumentKind};
use std::sync::{Arc, Mutex, OnceLock};

/// One preset: its name (English, shown as is), its menu folder, search words, and what writes its sound into a
/// channel of the engine.
#[derive(Clone)]
pub struct Preset {
    pub name: String,
    /// the folder in the menus: "Bass", "Lead", "Pad", "Pluck", "Keys", "FX", "Init"...
    pub category: String,
    pub tags: Vec<String>,
    pub apply: Arc<dyn Fn(&mut ChannelDef) + Send + Sync>,
}

impl std::fmt::Debug for Preset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Preset").field("name", &self.name).field("category", &self.category).field("tags", &self.tags).finish_non_exhaustive()
    }
}

impl Preset {
    pub fn new(name: impl Into<String>, category: impl Into<String>, tags: Vec<String>, apply: impl Fn(&mut ChannelDef) + Send + Sync + 'static) -> Self {
        Self { name: name.into(), category: category.into(), tags, apply: Arc::new(apply) }
    }
}

/// A bank factory (`lynx::banks::toxicBank` in the C++).
pub type Factory = fn() -> Vec<Preset>;

struct Registry {
    factories: Vec<(InstrumentKind, Factory)>,
    built: Vec<(InstrumentKind, Arc<Vec<Preset>>)>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry { factories: Vec::new(), built: Vec::new() }))
}

/// Registers (or, with None, removes) an engine's bank at run time; it replaces a listed one (tests).
pub fn register_bank(kind: InstrumentKind, factory: Option<Factory>) {
    let mut r = registry().lock().unwrap();
    r.factories.retain(|(k, _)| *k != kind);
    r.built.retain(|(k, _)| *k != kind);
    if let Some(f) = factory {
        r.factories.push((kind, f));
    }
}

/// The bank of an engine (None = none), built once in the factory's order.
pub fn bank_of(kind: InstrumentKind) -> Option<Arc<Vec<Preset>>> {
    {
        let r = registry().lock().unwrap();
        if let Some((_, bank)) = r.built.iter().find(|(k, _)| *k == kind) {
            return Some(bank.clone());
        }
    }
    let factory = {
        let r = registry().lock().unwrap();
        r.factories.iter().find(|(k, _)| *k == kind).map(|(_, f)| *f)
    }?;
    let built = Arc::new(factory());
    let mut r = registry().lock().unwrap();
    if let Some((_, existing)) = r.built.iter().find(|(k, _)| *k == kind) {
        return Some(existing.clone());
    }
    r.built.push((kind, built.clone()));
    Some(built)
}

pub fn has_bank(kind: InstrumentKind) -> bool {
    bank_of(kind).is_some_and(|b| !b.is_empty())
}

/// The engines that have a bank.
pub fn kinds_with_banks() -> Vec<InstrumentKind> {
    let kinds: Vec<InstrumentKind> = {
        let r = registry().lock().unwrap();
        r.factories.iter().map(|(k, _)| *k).collect()
    };
    kinds.into_iter().filter(|k| has_bank(*k)).collect()
}

/// `current` with preset `index` of its engine's bank: the sound from the preset, the channel's own settings kept,
/// the channel named after the preset (as FL's arrows name it). None for a bad index.
pub fn with_preset(current: &ChannelDef, index: i32) -> Option<ChannelDef> {
    let bank = bank_of(current.instrument)?;
    let preset = bank.get(usize::try_from(index).ok()?)?;
    let mut out = current.clone();
    (preset.apply)(&mut out);
    out.instrument = current.instrument;
    out.name = preset.name.clone();
    Some(out)
}

/// A new channel of `kind` from its bank's first preset (None = no bank), named after the engine.
pub fn default_channel(kind: InstrumentKind, engine_name: &str) -> Option<ChannelDef> {
    let bank = bank_of(kind)?;
    let first = bank.first()?;
    let mut def = ChannelDef::default();
    def.instrument = kind;
    (first.apply)(&mut def);
    def.instrument = kind;
    def.name = engine_name.to_owned();
    Some(def)
}

const PATH_PREFIX: &str = "lynxbank:";

/// The pseudo path of a bank preset in the arrows' list ("lynxbank:<index>").
pub fn path_of(index: i32) -> String {
    format!("{PATH_PREFIX}{index}")
}

/// The index of a bank path (-1 = not one).
pub fn index_of_path(path: &str) -> i32 {
    let Some(rest) = path.strip_prefix(PATH_PREFIX) else { return -1 };
    if rest.is_empty() {
        return -1;
    }
    let mut v: i32 = 0;
    for c in rest.chars() {
        if !c.is_ascii_digit() || v > 1_000_000 {
            return -1;
        }
        v = v * 10 + (c as i32 - '0' as i32);
    }
    v
}

/// The relative path shown in the menus: "LYNX/<category>/<name>".
pub fn relative_of(preset: &Preset) -> String {
    if preset.category.is_empty() {
        format!("LYNX/{}", preset.name)
    } else {
        format!("LYNX/{}/{}", preset.category, preset.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn bank() -> Vec<Preset> {
        vec![
            Preset::new("Init", "Init", vec![], |c| {
                c.volume = 0.5;
                c.model_params = vec![1.0];
            }),
            Preset::new("Acid Squelch", "Bass", vec!["analog".into(), "dark".into()], |c| {
                c.volume = 0.8;
                c.model_params = vec![2.0, 3.0];
            }),
        ]
    }

    #[test]
    fn registry_presets_and_paths() {
        let _hold = TEST_LOCK.lock().unwrap();
        let kind = InstrumentKind::Synth;
        register_bank(kind, None);
        assert!(!has_bank(kind));
        assert!(bank_of(kind).is_none());
        assert!(default_channel(kind, "Synth").is_none());
        assert!(with_preset(&ChannelDef::default(), 0).is_none());

        register_bank(kind, Some(bank));
        assert!(has_bank(kind));
        assert!(kinds_with_banks().contains(&kind));
        let b = bank_of(kind).unwrap();
        assert_eq!(b.len(), 2);
        assert_eq!(b[1].name, "Acid Squelch");
        assert!(Arc::ptr_eq(&b, &bank_of(kind).unwrap())); // built once

        let mut current = ChannelDef::default();
        current.name = "mine".into();
        current.pan = 0.25;
        let p = with_preset(&current, 1).unwrap();
        assert_eq!(p.name, "Acid Squelch");
        assert_eq!(p.instrument, kind);
        assert_eq!(p.pan, 0.25); // the channel's own setting kept
        assert_eq!(p.volume, 0.8);
        assert_eq!(p.model_params, vec![2.0, 3.0]);
        assert_eq!(with_preset(&current, -1), None);
        assert_eq!(with_preset(&current, 2), None);

        let d = default_channel(kind, "My Synth").unwrap();
        assert_eq!(d.name, "My Synth");
        assert_eq!(d.instrument, kind);
        assert_eq!(d.volume, 0.5);

        assert_eq!(path_of(3), "lynxbank:3");
        assert_eq!(index_of_path("lynxbank:3"), 3);
        assert_eq!(index_of_path("lynxbank:"), -1);
        assert_eq!(index_of_path("other:3"), -1);
        assert_eq!(index_of_path("lynxbank:-1"), -1);
        assert_eq!(index_of_path("lynxbank:12x"), -1);
        assert_eq!(index_of_path("lynxbank:10000000"), 10_000_000);
        assert_eq!(index_of_path("lynxbank:99999999"), -1); // the guard stops a longer number
        assert_eq!(relative_of(&b[0]), "LYNX/Init/Init");
        assert_eq!(relative_of(&b[1]), "LYNX/Bass/Acid Squelch");

        register_bank(kind, None); // leave the registry as it was
        assert!(!has_bank(kind));
        assert!(!kinds_with_banks().contains(&kind));
    }
}
