//! Port of `src/core/LynxModelBank.cpp`: LYNX Model's presets, one per model
//! type plus two variations, registered with the bank rules of `LynxBanks.h`.

use lynx_core::song::{ChannelDef, InstrumentKind};

use crate::lynx_model as lm;

/// One preset: its name, menu folder, search words and what writes its sound.
#[derive(Clone)]
pub struct Preset {
    pub name: &'static str,
    pub category: &'static str,
    pub tags: &'static [&'static str],
    model: i32,
    changes: &'static [(usize, f64)],
}

impl Preset {
    /// Applies the preset to a channel (the C++ `Preset::apply`).
    pub fn apply(&self, c: &mut ChannelDef) {
        c.model_params = lm::preset(self.model);
        for &(index, value) in self.changes {
            c.model_params[index] = value as f32;
        }
    }
}

const fn model(
    name: &'static str,
    category: &'static str,
    tags: &'static [&'static str],
    model: i32,
    changes: &'static [(usize, f64)],
) -> Preset {
    Preset { name, category, tags, model, changes }
}

const MOTOR_CHANGES: [(usize, f64); 2] = [(lm::p::MOTOR, 5.5), (lm::p::RESONATOR, 0.6)];
const SOFT_CHANGES: [(usize, f64); 2] = [(lm::p::HARDNESS, 0.25), (lm::p::NOISE, -6.0)];

/// `lynx::banks::lynxModelBank`.
pub static LYNX_MODEL_BANK: [Preset; 8] = [
    model("Marimba", "Mallets", &["marimba", "mallet", "wood", "physical model"], lm::model::MARIMBA, &[]),
    model("Vibraphone", "Mallets", &["vibraphone", "vibes", "mallet", "metal", "physical model"], lm::model::VIBRAPHONE, &[]),
    model("Xylophone", "Mallets", &["xylophone", "mallet", "wood", "physical model"], lm::model::XYLOPHONE, &[]),
    model("Glockenspiel", "Mallets", &["glockenspiel", "bells", "mallet", "metal", "physical model"], lm::model::GLOCKENSPIEL, &[]),
    model("Tubular Bells", "Bells", &["tubular bells", "chimes", "bells", "metal", "physical model"], lm::model::TUBULAR_BELLS, &[]),
    model("Kalimba", "Pluck", &["kalimba", "mbira", "thumb piano", "pluck", "physical model"], lm::model::KALIMBA, &[]),
    model(
        "Vibraphone Motor",
        "Mallets",
        &["vibraphone", "vibes", "tremolo", "motor", "physical model"],
        lm::model::VIBRAPHONE,
        &MOTOR_CHANGES,
    ),
    model(
        "Marimba Soft Mallets",
        "Mallets",
        &["marimba", "soft", "mallet", "wood", "physical model"],
        lm::model::MARIMBA,
        &SOFT_CHANGES,
    ),
];

/// `lynx::banks::bankOf`: this crate registers only LYNX Model's bank.
pub fn bank_of(kind: InstrumentKind) -> Option<&'static [Preset]> {
    if kind == InstrumentKind::LynxModel { Some(&LYNX_MODEL_BANK) } else { None }
}

pub fn has_bank(kind: InstrumentKind) -> bool {
    bank_of(kind).is_some_and(|b| !b.is_empty())
}

const PATH_PREFIX: &str = "lynxbank:";

/// `lynx::banks::pathOf`: the pseudo path of a bank preset ("lynxbank:<index>").
pub fn path_of(index: i32) -> String {
    format!("{PATH_PREFIX}{index}")
}

/// `lynx::banks::indexOfPath` (-1 = not a bank path): digits only after the
/// prefix, with the C++ guard that refuses a value past a million mid-parse.
pub fn index_of_path(path: &str) -> i32 {
    let bytes = path.as_bytes();
    if bytes.len() <= PATH_PREFIX.len() || !path.starts_with(PATH_PREFIX) {
        return -1;
    }
    let mut v: i32 = 0;
    for &b in &bytes[PATH_PREFIX.len()..] {
        if !b.is_ascii_digit() || v > 1_000_000 {
            return -1;
        }
        v = v * 10 + (b - b'0') as i32;
    }
    v
}

/// `lynx::banks::relativeOf`: "LYNX/<category>/<name>" (the category segment
/// is dropped when the preset has none).
pub fn relative_of(preset: &Preset) -> String {
    let mut out = String::from("LYNX/");
    if !preset.category.is_empty() {
        out.push_str(preset.category);
        out.push('/');
    }
    out.push_str(preset.name);
    out
}

/// `lynx::banks::withPreset`: `current` with bank preset `index` applied: the
/// preset writes its sound, the channel keeps its instrument (and everything
/// the preset does not touch), and takes the preset's name.
pub fn with_preset(current: &ChannelDef, index: i32) -> Option<ChannelDef> {
    let bank = bank_of(current.instrument)?;
    let preset = if index < 0 { None } else { bank.get(index as usize) }?;
    let mut out = current.clone();
    preset.apply(&mut out);
    out.instrument = current.instrument;
    out.name = preset.name.to_owned();
    Some(out)
}

/// `lynx::banks::defaultChannel`: a new channel of `kind` from its bank's first preset.
pub fn default_channel(kind: InstrumentKind, engine_name: &str) -> Option<ChannelDef> {
    let first = bank_of(kind)?.first()?;
    let mut def = ChannelDef::default();
    def.instrument = kind;
    first.apply(&mut def);
    def.instrument = kind;
    def.name = engine_name.to_owned();
    Some(def)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bank_paths_round_trip_and_refuse_damage() {
        for i in 0..LYNX_MODEL_BANK.len() as i32 {
            assert_eq!(path_of(i), format!("lynxbank:{i}"));
            assert_eq!(index_of_path(&path_of(i)), i);
        }
        assert_eq!(path_of(-1), "lynxbank:-1");
        assert_eq!(index_of_path("lynxbank:1000000"), 1_000_000);
        // the guard only trips before a digit once the running value is past a
        // million, so eight digits still parse (10^7) but nine do not
        assert_eq!(index_of_path("lynxbank:10000000"), 10_000_000);
        for bad in [
            "",
            "lynxbank:",
            "lynxbank:-1",
            "lynxbank:1a",
            "lynxbank: 1",
            "xlynxbank:1",
            "lynxbank:99999999", // the guard trips past a million, mid-parse
            "lynxban\u{00e9}:1",
        ] {
            assert_eq!(index_of_path(bad), -1, "{bad:?}");
        }
    }

    #[test]
    fn relative_paths_and_with_preset() {
        assert_eq!(relative_of(&LYNX_MODEL_BANK[4]), "LYNX/Bells/Tubular Bells");
        assert_eq!(relative_of(&LYNX_MODEL_BANK[5]), "LYNX/Pluck/Kalimba");
        assert_eq!(relative_of(&LYNX_MODEL_BANK[0]), "LYNX/Mallets/Marimba");
        let bare = Preset { name: "Bare", category: "", tags: &[], model: 0, changes: &[] };
        assert_eq!(relative_of(&bare), "LYNX/Bare");

        let mut current = ChannelDef::default();
        current.instrument = InstrumentKind::LynxModel;
        current.name = "Custom".to_owned();
        current.model_params = vec![42.0];
        let out = with_preset(&current, 7).expect("soft mallets preset");
        assert_eq!(out.instrument, InstrumentKind::LynxModel);
        assert_eq!(out.name, "Marimba Soft Mallets");
        assert_eq!(out.model_params.len(), lm::STATE_SIZE);
        assert_eq!(out.model_params[lm::p::MODEL], 0.0);
        assert_eq!(out.model_params[lm::p::HARDNESS], 0.25);
        assert_eq!(out.model_params[lm::p::NOISE], -6.0);
        assert_eq!(with_preset(&current, -1), None);
        assert_eq!(with_preset(&current, LYNX_MODEL_BANK.len() as i32), None);
        let synth = ChannelDef::default();
        assert!(with_preset(&synth, 0).is_none());
    }
}
