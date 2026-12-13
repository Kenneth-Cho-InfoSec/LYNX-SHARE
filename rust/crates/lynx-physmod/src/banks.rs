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
