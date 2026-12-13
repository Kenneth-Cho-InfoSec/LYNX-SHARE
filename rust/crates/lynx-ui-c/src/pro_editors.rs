//! Slice of `src/ui/ProEditors.cpp`: which effect kinds the display-first Pro editors handle
//! (dynamics / saturation engines whose window is the display). The displays stay host glue.

use lynx_core::song::mixer::EffectKind;

/// Whether a Pro editor (scrolling levels / gain reduction, spectrum with draggable bands, the main
/// knobs floating over the display) handles this kind.
pub fn handles(kind: EffectKind) -> bool {
    use EffectKind::*;
    matches!(
        kind,
        ApexLimiter | HushDeEsser | CrestCompressor | SentryGate | PrismMultiband | Ember | Aether | KilnChannel
            | FretChannel | ShellChannel | StrikeShaper | PocketDistortion | PocketLimiterClassic | PocketLimiter
            | PocketTranceDelay | PocketLeveller | PocketGate | PocketTapeDelay | PocketMultiFx
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pro_editor_kinds() {
        for k in [EffectKind::ApexLimiter, EffectKind::Ember, EffectKind::PrismMultiband, EffectKind::PocketGate, EffectKind::StrikeShaper] {
            assert!(handles(k), "{k:?}");
        }
        // the classic PluginEditors windows and the pocket tape-stop keep theirs
        for k in [EffectKind::Eq, EffectKind::Maximus, EffectKind::PocketTapeStop, EffectKind::FruityLimiter, EffectKind::Plugin] {
            assert!(!handles(k), "{k:?}");
        }
    }
}
