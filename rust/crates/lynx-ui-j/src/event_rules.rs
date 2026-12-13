//! The event editor's target rules that `lynx-platform::event_editor` only partly carries, from `EventEditor.cpp`:
//! a target is bipolar when its range goes both ways (the baseline is the middle).

use lynx_core::midicontrols as midictl;
use lynx_core::song::automation::{leveladjust, AutomationTarget, AutomationTargetKind};

/// `bipolarTarget` of `src/ui/EventEditor.cpp`: pan, the Levels adjustment offsets (all but volume) and pitch bend.
pub fn bipolar_target(t: &AutomationTarget) -> bool {
    match t.kind {
        AutomationTargetKind::ChannelPan | AutomationTargetKind::MixerPan => true,
        AutomationTargetKind::ChannelAdjust => t.param != leveladjust::VOLUME,
        AutomationTargetKind::ChannelParam | AutomationTargetKind::EffectParam => midictl::is_pitch_bend(t.param),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(kind: AutomationTargetKind, param: i32) -> AutomationTarget {
        AutomationTarget { kind, param, ..Default::default() }
    }

    #[test]
    fn the_cpp_rule() {
        assert!(bipolar_target(&target(AutomationTargetKind::ChannelPan, 0)));
        assert!(bipolar_target(&target(AutomationTargetKind::MixerPan, 0)));
        assert!(bipolar_target(&target(AutomationTargetKind::ChannelAdjust, leveladjust::PAN)));
        assert!(bipolar_target(&target(AutomationTargetKind::ChannelAdjust, leveladjust::MOD_X)));
        assert!(!bipolar_target(&target(AutomationTargetKind::ChannelAdjust, leveladjust::VOLUME)));
        assert!(bipolar_target(&target(AutomationTargetKind::ChannelParam, midictl::PITCH_BEND_BASE)));
        assert!(bipolar_target(&target(AutomationTargetKind::EffectParam, midictl::PITCH_BEND_BASE + 3)));
        assert!(!bipolar_target(&target(AutomationTargetKind::ChannelParam, midictl::CC_BASE + 1)));
        assert!(!bipolar_target(&target(AutomationTargetKind::ChannelVolume, 0)));
    }

    #[test]
    fn the_ported_event_editor_diverges_on_adjust_and_pitch_bend() {
        // lynx-platform::event_editor::bipolar only matches pan; the C++ rule above is wider. If this test starts
        // failing because that crate was fixed, move it there and drop this note.
        for t in [
            target(AutomationTargetKind::ChannelAdjust, leveladjust::PAN),
            target(AutomationTargetKind::ChannelAdjust, leveladjust::MOD_Y),
            target(AutomationTargetKind::ChannelParam, midictl::PITCH_BEND_BASE),
            target(AutomationTargetKind::EffectParam, midictl::PITCH_BEND_BASE + 15),
        ] {
            assert!(bipolar_target(&t), "{t:?} is bipolar in the C++ rule");
            assert!(
                !lynx_platform::event_editor::bipolar(&t),
                "{t:?}: lynx-platform now matches the C++ rule; move this regression test there"
            );
        }
        // both agree on pan and on volume
        for t in [
            target(AutomationTargetKind::ChannelPan, 0),
            target(AutomationTargetKind::MixerPan, 2),
            target(AutomationTargetKind::ChannelAdjust, leveladjust::VOLUME),
            target(AutomationTargetKind::ChannelVolume, 0),
        ] {
            assert_eq!(bipolar_target(&t), lynx_platform::event_editor::bipolar(&t), "{t:?}");
        }
    }
}
