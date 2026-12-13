//! Slice of `src/ui/PluginEditors.cpp`: which effect kinds get a native editor window. The windows
//! (knob grids from `PluginLayout`, presets bar, steppers) stay host glue.

use lynx_core::song::mixer::EffectKind;

/// Whether this kind can be edited in a native editor window: everything except a hosted plugin
/// (its own window) and the Patcher container (its node-graph editor).
pub fn can_open(kind: EffectKind) -> bool {
    kind != EffectKind::Plugin && kind != EffectKind::Parallel
}

/// The same for a slot: a Soundgoodizer approximation container opens the Soundgoodizer page too
/// (the approximation test itself is `core/FlEffects`' `isSoundgoodizerApprox`, supplied here).
pub fn can_open_slot(kind: EffectKind, is_soundgoodizer_approx: bool) -> bool {
    can_open(kind) || is_soundgoodizer_approx
}

/// The kind whose editor a Soundgoodizer approximation shows (its page drives the Maximus engine).
pub const SOUNDGOODIZER_PAGE_KIND: EffectKind = EffectKind::Maximus;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_editor_kinds() {
        assert!(!can_open(EffectKind::Plugin));
        assert!(!can_open(EffectKind::Parallel));
        for k in [EffectKind::Eq, EffectKind::Maximus, EffectKind::GrossBeat, EffectKind::Patcher, EffectKind::FruityLimiter] {
            assert!(can_open(k), "{k:?}");
        }
        assert!(can_open_slot(EffectKind::Plugin, true), "an approximation container opens its page");
        assert!(!can_open_slot(EffectKind::Plugin, false));
        assert_eq!(SOUNDGOODIZER_PAGE_KIND, EffectKind::Maximus);
    }
}
