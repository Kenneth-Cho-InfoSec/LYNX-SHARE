//! The event editor's target rules that `lynx-platform::event_editor` only partly carries, from `EventEditor.cpp`:
//! a target is bipolar when its range goes both ways (the baseline is the middle), the lane picker's target list,
//! the tempo lane's zoomed view range and its scrollbar, and the LFO period's speed.

use lynx_core::midicontrols as midictl;
use lynx_core::song::automation::{leveladjust, AutomationTarget, AutomationTargetKind};
use lynx_core::song::eventedit;
use lynx_core::song::Song;

use crate::automation::describe_target;

/// `bipolarTarget` of `src/ui/EventEditor.cpp`: pan, the Levels adjustment offsets (all but volume) and pitch bend.
pub fn bipolar_target(t: &AutomationTarget) -> bool {
    match t.kind {
        AutomationTargetKind::ChannelPan | AutomationTargetKind::MixerPan => true,
        AutomationTargetKind::ChannelAdjust => t.param != leveladjust::VOLUME,
        AutomationTargetKind::ChannelParam | AutomationTargetKind::EffectParam => midictl::is_pitch_bend(t.param),
        _ => false,
    }
}

/// One row of the event editor's target box.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorTarget {
    pub target: AutomationTarget,
    pub label: String,
    /// The pattern already has events on this lane (the C++ appends " *").
    pub starred: bool,
}

/// `EventEditor::rebuildTargets`: the shown target, the selected channel's volume and pan, and every lane of the
/// current pattern that has events, each once, in that order.
pub fn editor_targets(song: &Song, target: AutomationTarget, selected_channel: i32) -> Vec<EditorTarget> {
    let mut targets: Vec<AutomationTarget> = Vec::new();
    let mut add = |t: AutomationTarget| {
        if t.kind != AutomationTargetKind::None && !targets.contains(&t) {
            targets.push(t);
        }
    };
    add(target);
    if selected_channel >= 0 && (selected_channel as usize) < song.channels.size() {
        add(AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: selected_channel, ..Default::default() });
        add(AutomationTarget { kind: AutomationTargetKind::ChannelPan, index: selected_channel, ..Default::default() });
    }
    let pattern = song.active_pattern();
    for lane in &pattern.events {
        if !lane.events.is_empty() {
            add(lane.target);
        }
    }
    targets
        .into_iter()
        .map(|t| {
            let starred = eventedit::find_lane(pattern, &t).is_some_and(|lane| !lane.events.is_empty());
            EditorTarget { label: describe_target(song, &t), target: t, starred }
        })
        .collect()
}

/// `EventEditor::targetChanged`: the visible value range. The tempo lane opens zoomed 7x from its bottom
/// (10..83.14 BPM); every other lane shows the whole 0..1 range.
pub fn target_view_range(kind: AutomationTargetKind) -> (f32, f32) {
    (0.0, if kind == AutomationTargetKind::Tempo { 1.0 / 7.0 } else { 1.0 })
}

/// The vertical scrollbar's (start, size) for a visible range.
pub fn view_bar_range(view: (f32, f32)) -> (f64, f64) {
    let (low, high) = view;
    (1.0 - high as f64, (high - low) as f64)
}

/// `EventEditor::scrollBarMoved`: the visible range after the scrollbar moves to `start`, keeping its span.
pub fn scrolled_view(start: f64, view: (f32, f32)) -> (f32, f32) {
    let (low, high) = view;
    let span = high - low;
    let high = 1.0 - start as f32;
    (high - span, high)
}

/// `EventEditor::applyLfo`: FL's speed wheel for a period in beats, beat x 2^(7 - speed/4096). `period_index` is
/// the period box's choice (1, 2, 4, 8, 16 beats).
pub fn lfo_speed_for_period(period_index: i32) -> i32 {
    const PERIOD_BEATS: [f64; 5] = [1.0, 2.0, 4.0, 8.0, 16.0];
    let beats = PERIOD_BEATS[period_index.clamp(0, 4) as usize];
    ((7.0 - beats.log2()) * 4096.0).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::PatternEvents;
    use lynx_core::song::automation::PatternEvent;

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

    #[test]
    fn the_target_list_is_deduped_and_starred() {
        let mut s = Song::default();
        s.patterns.resize(1, Default::default());
        s.channels.resize(2, Default::default());
        let tempo = AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() };
        let volume0 = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, ..Default::default() };
        let pan1 = AutomationTarget { kind: AutomationTargetKind::ChannelPan, index: 1, ..Default::default() };
        s.patterns[0].events.push(PatternEvents {
            target: volume0,
            events: vec![PatternEvent { tick: 0, value: 0.5 }],
        });
        s.patterns[0].events.push(PatternEvents { target: pan1, events: Vec::new() });

        let rows = editor_targets(&s, tempo, 0);
        // tempo first, then the selected channel's volume (already a lane: once) and pan; the empty pan1 lane is not listed
        assert_eq!(
            rows.iter().map(|r| r.target).collect::<Vec<_>>(),
            vec![tempo, volume0, AutomationTarget { kind: AutomationTargetKind::ChannelPan, index: 0, ..Default::default() }]
        );
        // only lanes with events are starred
        assert_eq!(rows.iter().map(|r| r.starred).collect::<Vec<_>>(), vec![false, true, false]);
        // a target of kind none is never listed
        assert_eq!(editor_targets(&s, AutomationTarget::default(), 0).len(), 2);
        // no selected channel: no channel rows
        assert!(editor_targets(&Song::default(), tempo, -1).iter().all(|r| r.target.kind == AutomationTargetKind::Tempo));
    }

    #[test]
    fn the_tempo_lane_opens_zoomed_and_the_scrollbar_keeps_its_span() {
        let tempo = target_view_range(AutomationTargetKind::Tempo);
        assert_eq!(tempo, (0.0, 1.0 / 7.0));
        assert_eq!(target_view_range(AutomationTargetKind::ChannelVolume), (0.0, 1.0));
        let (start, size) = view_bar_range(tempo);
        assert!((start - (1.0 - 1.0 / 7.0)).abs() < 1e-6);
        assert!((size - 1.0 / 7.0).abs() < 1e-6);
        // scrolling to the top shows the top seventh; the span never changes
        let (low, high) = scrolled_view(0.5, tempo);
        assert!((high - low - 1.0 / 7.0).abs() < 1e-6);
        assert!((high - 0.5).abs() < 1e-6);
    }

    #[test]
    fn the_lfo_period_speed_is_fls_wheel() {
        assert_eq!(lfo_speed_for_period(0), 7 * 4096);
        assert_eq!(lfo_speed_for_period(1), 6 * 4096);
        assert_eq!(lfo_speed_for_period(2), 5 * 4096);
        assert_eq!(lfo_speed_for_period(3), 4 * 4096);
        assert_eq!(lfo_speed_for_period(4), 3 * 4096);
        assert_eq!(lfo_speed_for_period(99), 3 * 4096);
    }
}
