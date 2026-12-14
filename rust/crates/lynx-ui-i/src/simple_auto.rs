//! Port of the Simple layout's automation rows and the region loop of `src/ui/PlaylistComponent.cpp`
//! (rounds 190jr / 190cg): the shown / stored lane value, the header's automation target, its lane and
//! current value, whether the row shows its automation, and whether a region clip is continued.
//! No drawing and no JUCE: the header widgets and the repaint are the host.

use lynx_core::song::automation::{tempo_from_value, value_from_tempo};
use lynx_core::song::mixer::MAX_EFFECT_PARAMS;
use lynx_core::song::{AutomationTarget, AutomationTargetKind, Clip, Song};

/// A lane value as the fraction of the lane's height the lane shows (`laneShown`): a tempo lane
/// with a view range shows that range, every other lane (and a tempo lane without one) shows 0..1.
pub fn lane_shown(song: &Song, automation: i32, value: f32) -> f32 {
    let Some(a) = usize::try_from(automation).ok().and_then(|i| song.automations.get(i)) else {
        return value;
    };
    if a.target.kind != AutomationTargetKind::Tempo || !(song.tempo_view_high > song.tempo_view_low) {
        return value;
    }
    let bpm = tempo_from_value(value);
    (((bpm - song.tempo_view_low) / (song.tempo_view_high - song.tempo_view_low)).clamp(0.0, 1.0)) as f32
}

/// The stored lane value of a shown height fraction (`laneValueOf`), the inverse of [`lane_shown`].
pub fn lane_value_of(song: &Song, automation: i32, shown: f32) -> f32 {
    let Some(a) = usize::try_from(automation).ok().and_then(|i| song.automations.get(i)) else {
        return shown;
    };
    if a.target.kind != AutomationTargetKind::Tempo || !(song.tempo_view_high > song.tempo_view_low) {
        return shown;
    }
    let bpm = song.tempo_view_low + shown as f64 * (song.tempo_view_high - song.tempo_view_low);
    value_from_tempo(bpm).clamp(0.0, 1.0)
}

/// The parameter a Simple header's automation row shows (`simpleAutoTarget`): the remembered target
/// when it still belongs to `insert` (an effect parameter only while its slot exists), else the
/// insert's volume. `cached` is (target, insert it was resolved for).
pub fn simple_auto_target(
    cached: Option<(AutomationTarget, i32)>,
    insert: i32,
    mixer_len: usize,
    effect_count: impl FnOnce(i32) -> usize,
) -> AutomationTarget {
    if let Some((t, cached_insert)) = cached {
        if cached_insert == insert
            && (t.kind != AutomationTargetKind::EffectParam
                || (insert > 0 && (insert as usize) < mixer_len && t.slot >= 0 && (t.slot as usize) < effect_count(insert)))
        {
            return t;
        }
    }
    AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: insert, slot: 0, param: 0 }
}

/// The lane of `track` that automates `target` (`simpleAutoLane`), or -1.
pub fn simple_auto_lane(song: &Song, track: i32, target: AutomationTarget) -> i32 {
    let Some(t) = usize::try_from(track).ok().and_then(|i| song.playlist_tracks.get(i)) else {
        return -1;
    };
    for (i, lane) in t.lanes.iter().enumerate() {
        if let Some(a) = usize::try_from(lane.automation).ok().and_then(|a| song.automations.get(a)) {
            if a.target == target {
                return i as i32;
            }
        }
    }
    -1
}

/// The target's value now, 0..1, for the header's flat line (`simpleAutoCurrent`).
pub fn simple_auto_current(song: &Song, target: &AutomationTarget) -> f32 {
    if target.index <= 0 || target.index as usize >= song.mixer.len() {
        return 0.5;
    }
    let m = &song.mixer[target.index as usize];
    match target.kind {
        AutomationTargetKind::MixerVolume => m.volume,
        AutomationTargetKind::MixerPan => ((m.pan + 1.0) * 0.5).clamp(0.0, 1.0),
        AutomationTargetKind::EffectParam => {
            if target.slot >= 0
                && (target.slot as usize) < m.effects.len()
                && target.param >= 0
                && (target.param as usize) < MAX_EFFECT_PARAMS
            {
                m.effects[target.slot as usize].params[target.param as usize]
            } else {
                0.5
            }
        }
        _ => 0.5,
    }
}

/// Whether a track's header row shows its own automation line (`simpleAutoOn`): the Simple layout's
/// automation view on, a Simple header, a real track with an insert, and the track not folded away.
pub fn simple_auto_on(
    simple_automation: bool,
    simple_headers: bool,
    track: i32,
    track_count: usize,
    simple_insert: i32,
    folded_away: bool,
) -> bool {
    simple_automation
        && simple_headers
        && track >= 0
        && (track as usize) < track_count
        && simple_insert > 0
        && !folded_away
}

/// Whether another clip continues `clip`'s region (`regionLoopContinues`): the next one on the
/// same track starts where this ends and plays the same thing.
pub fn region_loop_continues(song: &Song, clip: i32) -> bool {
    let Some(c) = usize::try_from(clip).ok().and_then(|i| song.playlist.get(i)) else {
        return false;
    };
    song.playlist.iter().any(|o: &Clip| {
        o.track == c.track
            && o.start == c.end()
            && o.kind == c.kind
            && o.pattern == c.pattern
            && o.channel == c.channel
            && o.offset == c.offset
            && o.length <= c.length
            && o.grid_slot < 0
            && o.gain == c.gain
            && o.pitch == c.pitch
            && o.muted == c.muted
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::links::AutomationLane;
    use lynx_core::song::mixer::MixerTrack;
    use lynx_core::song::{Automation, ClipKind, PlaylistTrack};

    fn tempo_song(low: f64, high: f64) -> Song {
        let mut s = Song::default();
        s.automations.assign(vec![Automation {
            target: AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() },
            ..Default::default()
        }]);
        s.tempo_view_low = low;
        s.tempo_view_high = high;
        s
    }

    #[test]
    fn tempo_lane_shows_its_view_range() {
        let s = tempo_song(60.0, 200.0);
        // 130 BPM is the middle of 60..200, and 0.5 is (130 - 10) / 512 in the stored value.
        let stored = ((130.0 - 10.0) / 512.0) as f32;
        assert!((lane_shown(&s, 0, stored) - 0.5).abs() < 1e-6);
        assert!((lane_value_of(&s, 0, 0.5) - stored).abs() < 1e-6);
        assert_eq!(lane_shown(&s, 0, 0.0), 0.0); // 10 BPM: below the range
        assert_eq!(lane_shown(&s, 0, 1.0), 1.0); // 522 BPM: above it
        assert_eq!(lane_value_of(&s, 0, -1.0), 0.0);
        // above the view range it is still the stored value of that BPM (340), not 1.0
        assert!((lane_value_of(&s, 0, 2.0) - (340.0 - 10.0) as f32 / 512.0).abs() < 1e-6);
        // no view range, another target kind or a bad index: the value passes through
        let flat = tempo_song(0.0, 0.0);
        assert_eq!(lane_shown(&flat, 0, 0.3), 0.3);
        assert_eq!(lane_value_of(&flat, 0, 0.3), 0.3);
        assert_eq!(lane_shown(&s, 7, 0.3), 0.3);
    }

    #[test]
    fn simple_auto_target_keeps_a_live_effect() {
        let vol = AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 3, slot: 1, param: 2 };
        assert_eq!(simple_auto_target(Some((vol, 3)), 3, 5, |_| 2), vol);
        // a slot that no longer exists falls back to the insert's volume
        assert_eq!(simple_auto_target(Some((vol, 3)), 3, 5, |_| 1).kind, AutomationTargetKind::MixerVolume);
        // another insert, or no cache at all
        assert_eq!(simple_auto_target(Some((vol, 4)), 3, 5, |_| 2).kind, AutomationTargetKind::MixerVolume);
        assert_eq!(simple_auto_target(None, 3, 5, |_| 2).index, 3);
        // a non-effect target needs no slot check
        let pan = AutomationTarget { kind: AutomationTargetKind::MixerPan, index: 3, ..Default::default() };
        assert_eq!(simple_auto_target(Some((pan, 3)), 3, 5, |_| 0), pan);
    }

    #[test]
    fn simple_auto_lane_finds_the_target() {
        let mut s = Song::default();
        s.automations.assign(vec![
            Automation { target: AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 2, ..Default::default() }, ..Default::default() },
            Automation { target: AutomationTarget { kind: AutomationTargetKind::MixerPan, index: 2, ..Default::default() }, ..Default::default() },
        ]);
        let mut t = PlaylistTrack::default();
        t.lanes.push(AutomationLane { automation: 1, ..Default::default() });
        t.lanes.push(AutomationLane { automation: 0, ..Default::default() });
        t.lanes.push(AutomationLane { automation: 9, ..Default::default() }); // no such automation
        s.playlist_tracks.resize(3, PlaylistTrack::default());
        s.playlist_tracks[1] = t;
        let volume = s.automations[0].target;
        assert_eq!(simple_auto_lane(&s, 1, volume), 1);
        assert_eq!(simple_auto_lane(&s, 1, s.automations[1].target), 0);
        assert_eq!(simple_auto_lane(&s, 1, AutomationTarget::default()), -1);
        assert_eq!(simple_auto_lane(&s, 2, volume), -1); // no lanes
        assert_eq!(simple_auto_lane(&s, -1, volume), -1);
        assert_eq!(simple_auto_lane(&s, 9, volume), -1);
    }

    #[test]
    fn simple_auto_current_reads_the_mixer() {
        let mut s = Song::default();
        s.mixer.resize(3, MixerTrack::default());
        s.mixer[1].volume = 0.7;
        s.mixer[1].pan = -1.0;
        s.mixer[1].effects.push(Default::default());
        s.mixer[1].effects[0].params[4] = 0.25;
        let at = |kind, slot, param| AutomationTarget { kind, index: 1, slot, param };
        assert_eq!(simple_auto_current(&s, &at(AutomationTargetKind::MixerVolume, 0, 0)), 0.7);
        assert_eq!(simple_auto_current(&s, &at(AutomationTargetKind::MixerPan, 0, 0)), 0.0);
        assert_eq!(simple_auto_current(&s, &at(AutomationTargetKind::EffectParam, 0, 4)), 0.25);
        assert_eq!(simple_auto_current(&s, &at(AutomationTargetKind::EffectParam, 1, 4)), 0.5); // no such slot
        assert_eq!(simple_auto_current(&s, &at(AutomationTargetKind::EffectParam, 0, -1)), 0.5);
        assert_eq!(simple_auto_current(&s, &at(AutomationTargetKind::Tempo, 0, 0)), 0.5); // not a mixer control
        assert_eq!(simple_auto_current(&s, &AutomationTarget { index: 0, ..at(AutomationTargetKind::MixerVolume, 0, 0) }), 0.5);
        assert_eq!(simple_auto_current(&s, &AutomationTarget { index: 9, ..at(AutomationTargetKind::MixerVolume, 0, 0) }), 0.5);
    }

    #[test]
    fn simple_auto_on_needs_every_condition() {
        assert!(simple_auto_on(true, true, 2, 5, 3, false));
        assert!(!simple_auto_on(false, true, 2, 5, 3, false));
        assert!(!simple_auto_on(true, false, 2, 5, 3, false));
        assert!(!simple_auto_on(true, true, -1, 5, 3, false));
        assert!(!simple_auto_on(true, true, 5, 5, 3, false));
        assert!(!simple_auto_on(true, true, 2, 5, 0, false));
        assert!(!simple_auto_on(true, true, 2, 5, 3, true));
    }

    #[test]
    fn region_loop_needs_the_same_next_clip() {
        let mut s = Song::default();
        let c = Clip { track: 3, start: 0, length: 96, kind: ClipKind::Pattern, pattern: 2, ..Default::default() };
        s.playlist.push(c.clone());
        assert!(!region_loop_continues(&s, 0)); // alone
        assert!(!region_loop_continues(&s, -1));
        assert!(!region_loop_continues(&s, 1));
        let next = Clip { start: 96, ..c.clone() };
        s.playlist.push(next.clone());
        assert!(region_loop_continues(&s, 0));
        // each field must match
        for changed in [
            Clip { track: 4, ..next.clone() },
            Clip { start: 100, ..next.clone() },
            Clip { kind: ClipKind::Audio, ..next.clone() },
            Clip { pattern: 3, ..next.clone() },
            Clip { offset: 1, ..next.clone() },
            Clip { length: 200, ..next.clone() },
            Clip { grid_slot: 0, ..next.clone() },
            Clip { gain: 0.5, ..next.clone() },
            Clip { pitch: 1.0, ..next.clone() },
            Clip { muted: true, ..next.clone() },
        ] {
            s.playlist[1] = changed;
            assert!(!region_loop_continues(&s, 0));
        }
        // a shorter continuation still counts
        s.playlist[1] = Clip { length: 48, ..next };
        assert!(region_loop_continues(&s, 0));
    }
}
