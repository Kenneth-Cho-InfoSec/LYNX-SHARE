//! The hosts the automation windows and editors need: the Song, the plugin parameters, the effect names and the
//! windows. The app implements them with its engine and JUCE components; this crate's models stay testable with
//! plain structs.

use lynx_core::song::automation::AutomationTarget;
use lynx_core::song::mixer::EffectKind;
use lynx_core::song::Song;

/// The Song behind an editor.
pub trait SongHost {
    fn song(&self) -> &Song;
    fn edit_song(&mut self, edit: &mut dyn FnMut(&mut Song));
}

/// A hosted plugin's parameters, by target (the JUCE `AudioProcessorParameter` side).
pub trait PluginParams {
    /// The parameter's value as text at `value` (JUCE's `getText`).
    fn text(&self, target: &AutomationTarget, value: f32) -> Option<String>;
    /// The parameter's unit label.
    fn label(&self, target: &AutomationTarget) -> String;
    /// The parameter's text at its current value (JUCE's `getCurrentValueAsText`).
    fn current_text(&self, target: &AutomationTarget) -> Option<String>;
    /// The parameter's current value (JUCE's `getValue`), when the host has one.
    fn current_value(&self, _target: &AutomationTarget) -> Option<f32> {
        None
    }
    /// A LYNX control's value as text (the app's `lasttweak::valueText`), when it has one.
    fn control_text(&self, _song: &Song, _target: &AutomationTarget, _value: f32) -> Option<String> {
        None
    }
}

/// The display name of an effect kind (the effect registry lives in the app).
pub trait EffectNamer {
    fn effect_name(&self, kind: EffectKind) -> String;
}

/// A readable name from the `EffectKind` variant ("FruityLimiter" → "Fruity Limiter") for hosts without the
/// registry.
#[derive(Clone, Copy, Debug, Default)]
pub struct VariantEffectNames;

impl EffectNamer for VariantEffectNames {
    fn effect_name(&self, kind: EffectKind) -> String {
        let name = format!("{kind:?}");
        let mut out = String::with_capacity(name.len() + 4);
        let mut prev: Option<char> = None;
        for ch in name.chars() {
            if ch.is_ascii_uppercase() && matches!(prev, Some(p) if p.is_ascii_lowercase() || p.is_ascii_digit()) {
                out.push(' ');
            }
            out.push(ch);
            prev = Some(ch);
        }
        out
    }
}

/// The effect names of the plugin layout registry (`lynx-pluginmodel::pluginlayout`), falling back to the variant name
/// for effects without an FL layout.
#[derive(Clone, Copy, Debug, Default)]
pub struct PluginModelEffectNames;

impl EffectNamer for PluginModelEffectNames {
    fn effect_name(&self, kind: EffectKind) -> String {
        let fl = lynx_pluginmodel::pluginlayout::layout_for(kind).fl;
        if fl.is_empty() { VariantEffectNames.effect_name(kind) } else { fl.to_string() }
    }
}

/// The automation windows an editor opens.
pub trait AutomationWindows {
    fn open_automation_editor(&mut self, automation: i32);
    fn open_remote_control_settings(&mut self, target: AutomationTarget, global: bool);
    fn locate_target(&mut self, target: &AutomationTarget);
    fn select_automation_clips(&mut self, automation: i32);
    fn open_event_editor(&mut self, target: &AutomationTarget);
}

/// A control's current value and the engine's live writes.
pub trait TargetValueHost {
    fn current_target_value(&self, target: &AutomationTarget) -> Option<f32>;
    fn apply_target_values(&mut self, values: &[(AutomationTarget, f32)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_names_effects() {
        assert_eq!(PluginModelEffectNames.effect_name(EffectKind::FruityLimiter), "Fruity Limiter");
        assert_eq!(
            PluginModelEffectNames.effect_name(EffectKind::FruityLimiter),
            lynx_pluginmodel::pluginlayout::layout_for(EffectKind::FruityLimiter).fl
        );
        assert_eq!(PluginModelEffectNames.effect_name(EffectKind::PeakController), "Fruity Peak Controller");
    }

    #[test]
    fn variant_names_read_as_words() {
        assert_eq!(VariantEffectNames.effect_name(EffectKind::FruityLimiter), "Fruity Limiter");
        assert_eq!(VariantEffectNames.effect_name(EffectKind::PeakController), "Peak Controller");
        assert_eq!(VariantEffectNames.effect_name(EffectKind::XyzController), "Xyz Controller");
        assert_eq!(VariantEffectNames.effect_name(EffectKind::Eq), "Eq");
        assert_eq!(VariantEffectNames.effect_name(EffectKind::ParametricEq), "Parametric Eq");
    }
}
