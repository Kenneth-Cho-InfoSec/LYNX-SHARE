//! Port of `src/core/LynxModelBank.cpp` (round 190ni): LYNX Model's presets, one per model
//! type, each starting from its own fitted table's values (the recordings' mallet, strike
//! point and damping, in `lynx-physmod::lynx_model::preset`), plus two variations. The first
//! preset is the Marimba, so a new LYNX Model channel plays the marimba.

use lynx_physmod::lynx_model::{self, p};
use lynx_platform::lynx_banks::Preset;

fn model(name: &str, category: &str, model_type: i32, tags: &[&str], changes: &[(usize, f64)]) -> Preset {
    let name = name.to_owned();
    let category = category.to_owned();
    let tags: Vec<String> = tags.iter().map(|s| (*s).to_owned()).collect();
    let changes: Vec<(usize, f64)> = changes.to_vec();
    Preset::new(name, category, tags, move |c| {
        let v = lynx_model::preset(model_type);
        c.model_params = v;
        for &(index, value) in &changes {
            c.model_params[index] = value as f32;
        }
    })
}

/// `lynxModelBank()`.
pub fn lynx_model_bank() -> Vec<Preset> {
    vec![
        model("Marimba", "Mallets", lynx_model::model::MARIMBA, &["marimba", "mallet", "wood", "physical model"], &[]),
        model("Vibraphone", "Mallets", lynx_model::model::VIBRAPHONE, &["vibraphone", "vibes", "mallet", "metal", "physical model"], &[]),
        model("Xylophone", "Mallets", lynx_model::model::XYLOPHONE, &["xylophone", "mallet", "wood", "physical model"], &[]),
        model("Glockenspiel", "Mallets", lynx_model::model::GLOCKENSPIEL, &["glockenspiel", "bells", "mallet", "metal", "physical model"], &[]),
        model("Tubular Bells", "Bells", lynx_model::model::TUBULAR_BELLS, &["tubular bells", "chimes", "bells", "metal", "physical model"], &[]),
        model("Kalimba", "Pluck", lynx_model::model::KALIMBA, &["kalimba", "mbira", "thumb piano", "pluck", "physical model"], &[]),
        model(
            "Vibraphone Motor",
            "Mallets",
            lynx_model::model::VIBRAPHONE,
            &["vibraphone", "vibes", "tremolo", "motor", "physical model"],
            &[(p::MOTOR, 5.5), (p::RESONATOR, 0.6)],
        ),
        model(
            "Marimba Soft Mallets",
            "Mallets",
            lynx_model::model::MARIMBA,
            &["marimba", "soft", "mallet", "wood", "physical model"],
            &[(p::HARDNESS, 0.25), (p::NOISE, -6.0)],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::ChannelDef;

    fn applied(bank: &[Preset], i: usize) -> ChannelDef {
        let mut c = ChannelDef::default();
        (bank[i].apply)(&mut c);
        c
    }

    // src/core/LynxModelBank.cpp: the bank's names, categories and tags, in order.
    #[test]
    fn bank_table() {
        let bank = lynx_model_bank();
        let names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "Marimba", "Vibraphone", "Xylophone", "Glockenspiel", "Tubular Bells", "Kalimba",
                "Vibraphone Motor", "Marimba Soft Mallets"
            ]
        );
        let categories: Vec<&str> = bank.iter().map(|p| p.category.as_str()).collect();
        assert_eq!(categories, vec!["Mallets", "Mallets", "Mallets", "Mallets", "Bells", "Pluck", "Mallets", "Mallets"]);
        assert_eq!(bank[0].tags, vec!["marimba", "mallet", "wood", "physical model"]);
        assert_eq!(bank[4].tags, vec!["tubular bells", "chimes", "bells", "metal", "physical model"]);
        assert_eq!(bank[5].tags, vec!["kalimba", "mbira", "thumb piano", "pluck", "physical model"]);
        assert_eq!(bank[7].tags, vec!["marimba", "soft", "mallet", "wood", "physical model"]);
    }

    // Each preset starts from its own model's fitted table (`lynxModelPreset`).
    #[test]
    fn presets_start_from_their_model_table() {
        let bank = lynx_model_bank();
        let models = [
            lynx_model::model::MARIMBA,
            lynx_model::model::VIBRAPHONE,
            lynx_model::model::XYLOPHONE,
            lynx_model::model::GLOCKENSPIEL,
            lynx_model::model::TUBULAR_BELLS,
            lynx_model::model::KALIMBA,
        ];
        for (i, m) in models.iter().enumerate() {
            let c = applied(&bank, i);
            assert_eq!(c.model_params, lynx_model::preset(*m), "preset {i}");
            assert_eq!(c.model_params.len(), lynx_model::PARAM_COUNT);
            assert_eq!(c.model_params[p::MODEL], *m as f32);
        }
        // The first preset is the Marimba: a new LYNX Model channel plays the marimba.
        assert_eq!(bank[0].name, "Marimba");
        assert_eq!(applied(&bank, 0).model_params[p::MODEL], 0.0);
    }

    // The two variations: their model's table with only the listed changes.
    #[test]
    fn variations_apply_only_their_changes() {
        let bank = lynx_model_bank();
        let vibes = lynx_model::preset(lynx_model::model::VIBRAPHONE);
        let motor = applied(&bank, 6);
        assert_eq!(motor.model_params[p::MOTOR], 5.5);
        assert_eq!(motor.model_params[p::RESONATOR], 0.6);
        for i in 0..motor.model_params.len() {
            if i != p::MOTOR && i != p::RESONATOR {
                assert_eq!(motor.model_params[i], vibes[i], "param {i}");
            }
        }
        let marimba = lynx_model::preset(lynx_model::model::MARIMBA);
        let soft = applied(&bank, 7);
        assert_eq!(soft.model_params[p::HARDNESS], 0.25);
        assert_eq!(soft.model_params[p::NOISE], -6.0);
        assert_eq!(soft.model_params[p::MODEL], marimba[p::MODEL]);
        assert_eq!(soft.model_params[p::POSITION], marimba[p::POSITION]);
    }
}
