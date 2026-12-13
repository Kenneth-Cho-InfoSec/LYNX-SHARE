//! The unified effect schema: the effect registry's parameter table merged
//! with this crate's state-backed controls.
//!
//! `lynx-effect-registry` owns the effect names, parameter names, ranges and
//! defaults. `effectstate` owns the state controls (FL's saved-state
//! parameters). `EffectSchema` presents both for one `EffectKind` and looks
//! either up by name. Repeated parameter names exist (e.g. EQ's two "Mid"), so
//! a name lookup returns the first one, as the C++ `paramNamed` does.

use lynx_core::song::mixer::EffectKind;
use lynx_effect_registry as registry;

pub use crate::pluginlayout::StateParam;

/// A parameter of the effect's own table (all values are 0..1 in the model).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectParam {
    pub name: &'static str,
    pub minimum: f32,
    pub maximum: f32,
    pub default: f32,
}

/// Everything the editor knows about one effect kind.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectSchema {
    pub kind: EffectKind,
    pub name: &'static str,
    pub parameters: Vec<EffectParam>,
    pub state: &'static [StateParam],
}

impl EffectSchema {
    /// The first own parameter with this name.
    pub fn parameter(&self, name: &str) -> Option<&EffectParam> {
        self.parameters.iter().find(|param| param.name == name)
    }

    pub fn parameter_index(&self, name: &str) -> Option<usize> {
        self.parameters.iter().position(|param| param.name == name)
    }

    /// The first state control with this name.
    pub fn state_control(&self, name: &str) -> Option<&StateParam> {
        self.state.iter().find(|param| param.name == name)
    }

    pub fn state_control_index(&self, name: &str) -> Option<usize> {
        self.state.iter().position(|param| param.name == name)
    }
}

/// The merged schema of `kind`.
pub fn effect_schema(kind: EffectKind) -> EffectSchema {
    let count = registry::param_count(kind);
    let mut parameters = Vec::with_capacity(count);
    for index in 0..count {
        let name = registry::param_name(kind, index).unwrap_or("");
        let (minimum, maximum) = registry::param_range(kind, index).unwrap_or((0.0, 1.0));
        let default = registry::param_default(kind, index).unwrap_or(0.0);
        parameters.push(EffectParam { name, minimum, maximum, default });
    }
    EffectSchema {
        kind,
        name: registry::effect_name(kind),
        parameters,
        state: crate::effectstate::state_params(kind),
    }
}

/// Look a parameter up by name without keeping the whole schema.
pub fn parameter_by_name(kind: EffectKind, name: &str) -> Option<EffectParam> {
    effect_schema(kind).parameter(name).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_merges_registry_and_state() {
        let schema = effect_schema(EffectKind::Maximus);
        assert_eq!(schema.name, "Maximus");
        assert_eq!(schema.parameters.len(), registry::param_count(EffectKind::Maximus));
        assert!(!schema.state.is_empty());
        assert!(schema.parameter("Master release").is_none());
        assert!(schema.state_control("Master release").is_some());
        assert!(schema.parameter("no such parameter").is_none());
        assert!(schema.state_control("no such control").is_none());

        let schema = effect_schema(EffectKind::Eq);
        assert_eq!(schema.name, "EQ");
        assert!(schema.state.is_empty());
        assert_eq!(schema.parameter_index("Mid"), Some(1));
        assert_eq!(schema.parameter("Mid").unwrap().name, "Mid");
    }
}
