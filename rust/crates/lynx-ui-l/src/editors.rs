//! Port of the JUCE-free logic of `src/ui/PluginEditors.cpp`: whether a slot's effect can be
//! edited in a native editor window. Building and driving the editors is host glue.

use lynx_core::song::mixer::EffectKind;

/// Not external plugins and not the Patcher container (the C++ also opens the Soundgoodizer
/// approximation, a core slot check that lives with `src/core/FlEffects.h`).
pub fn can_open(kind: EffectKind) -> bool {
    kind != EffectKind::Plugin && kind != EffectKind::Parallel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_native_effects_open() {
        assert!(can_open(EffectKind::Eq));
        assert!(can_open(EffectKind::FacetEq));
        assert!(!can_open(EffectKind::Plugin));
        assert!(!can_open(EffectKind::Parallel));
    }
}
