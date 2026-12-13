//! Translation of the three RangeEdit cases of `tests/AutoModes190paTests.inc`
//! (`rangeedit190pa_delete_on_chosen_tracks`, `..._copy_paste_duplicate`, `..._split_move_lane_render`)
//! against the public RangeEdit API.
//! Skipped: the render-plan half of the third case (`quickrender` is not ported).

use lynx_core::cowvector::CowVector;
use lynx_core::song::automation::{Automation, AutomationPoint, AutomationTarget, AutomationTargetKind};
use lynx_core::song::links::AutomationLane;
use lynx_core::song::meter::PPQ;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::rangeedit::{
    clear_range, copy_range, cut_range, duplicate_range, from_corners, lane_automations, move_range, paste_range,
    pasted_range, split_at_range, Range,
};
use lynx_core::song::{Clip, Song};

const BAR: i64 = 4 * PPQ as i64;

fn clip_on(track: i32, start: i64, length: i64, pattern: i32) -> Clip {
    Clip { kind: lynx_core::song::ClipKind::Pattern, pattern, track, start, length, ..Default::default() }
}

// Four tracks with one 16-bar clip each; tracks 1 and 3 each own an automation lane (a ramp 0 -> 1 over
// 16 bars, with a point on it at bar 6).
fn range_song() -> Song {
    let mut s = Song::default();
    s.patterns.resize(4, Pattern::default());
    for t in 0..4 {
        s.playlist.push(clip_on(t, 0, 16 * BAR, t));
    }
    s.playlist_tracks.resize(4, Default::default());
    for t in [1, 3] {
        let mut a = Automation::default();
        a.name = format!("Lane {t}");
        a.target = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: t + 1, ..Default::default() };
        a.points = CowVector::from_vec(vec![
            AutomationPoint { tick: 0, value: 0.0, ..Default::default() },
            AutomationPoint { tick: 6 * BAR, value: 0.375, ..Default::default() }, // (a point on the ramp at bar 6)
            AutomationPoint { tick: 16 * BAR, value: 1.0, ..Default::default() },
        ]);
        s.automations.push(a);
        s.playlist_tracks[t as usize].lanes.push(AutomationLane { automation: (s.automations.size() - 1) as i32, height: 0 });
    }
    s
}

fn clips_of(s: &Song, track: i32) -> Vec<Clip> {
    s.playlist.iter().filter(|c| c.track == track).cloned().collect()
}

#[test]
fn rangeedit190pa_delete_on_chosen_tracks() {
    let mut s = range_song();
    let before = s.clone();
    let r = from_corners(8 * BAR, 4 * BAR, 2, 1, -1);
    assert_eq!((r.from, r.to), (4 * BAR, 8 * BAR));
    assert_eq!(r.tracks, vec![1, 2]);
    assert_eq!(r.lane_automation, -1);
    assert_eq!(lane_automations(&s, &r), vec![0]);
    assert_eq!(clear_range(&mut s, &r), 3); // (two clips and one lane)
    assert_eq!(clips_of(&s, 0), clips_of(&before, 0));
    assert_eq!(clips_of(&s, 3), clips_of(&before, 3));
    assert_eq!(s.automations[1].points, before.automations[1].points);
    for t in [1, 2] {
        let c = clips_of(&s, t);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].start, c[0].length, c[0].offset, c[0].pattern), (0, 4 * BAR, 0, t));
        assert_eq!((c[1].start, c[1].length, c[1].offset, c[1].pattern), (8 * BAR, 8 * BAR, 8 * BAR, t));
    }
    // the lane: the ramp outside the range as it was, a straight line between its edge values inside
    let lane = &s.automations[0];
    assert!((lane.value_at(2.0 * BAR as f64) - 0.125).abs() < 1.0e-5);
    assert!((lane.value_at(12.0 * BAR as f64) - 0.75).abs() < 1.0e-5);
    assert!((lane.value_at(6.0 * BAR as f64) - 0.375).abs() < 1.0e-5);
    assert!(!lane.points.vec().iter().any(|p| p.tick > 4 * BAR && p.tick < 8 * BAR));
    // a range that holds nothing changes nothing
    let mut t = range_song();
    assert_eq!(clear_range(&mut t, &from_corners(20 * BAR, 24 * BAR, 0, 3, -1)), 0);
    assert_eq!(t.playlist, range_song().playlist);
    assert_eq!(clear_range(&mut t, &Range::default()), 0);
}

#[test]
fn rangeedit190pa_copy_paste_duplicate() {
    let mut s = range_song();
    let r = from_corners(4 * BAR, 8 * BAR, 1, 2, -1);
    let copy = copy_range(&s, &r);
    assert_eq!(copy.length, 4 * BAR);
    assert_eq!(copy.track_count, 2);
    assert_eq!(copy.clips.len(), 2);
    assert_eq!(copy.lanes.len(), 1);
    assert_eq!((copy.clips[0].start, copy.clips[0].length), (0, 4 * BAR));
    assert_eq!((copy.lanes[0].track, copy.lanes[0].automation), (0, 0));

    // paste at bar 20 onto the same tracks
    let mut skipped = -1;
    let pasted = paste_range(&mut s, 20 * BAR, 1, &copy, Some(&mut skipped));
    assert_eq!(skipped, 0);
    assert_eq!((pasted.from, pasted.to), (20 * BAR, 24 * BAR));
    assert_eq!(pasted.tracks, vec![1, 2]);
    let s1 = clips_of(&s, 1);
    assert_eq!(s1.len(), 2);
    assert_eq!((s1[1].start, s1[1].offset), (20 * BAR, 4 * BAR));
    assert_eq!(clips_of(&s, 0).len(), 1);
    assert_eq!(clips_of(&s, 3).len(), 1);
    assert!((s.automations[0].value_at(22.0 * BAR as f64) - 0.375).abs() < 1.0e-5); // (the copied ramp: 0.25 -> 0.5)

    // pasted one track lower: the clips move to 2-3, the lane of track 1 has no place there
    let mut t = range_song();
    let mut skipped = -1;
    paste_range(&mut t, 0, 2, &copy, Some(&mut skipped));
    assert_eq!(skipped, 1);
    let on3 = clips_of(&t, 3);
    assert_eq!(on3.len(), 2);
    assert_eq!((on3[0].start, on3[0].pattern, on3[0].length), (0, 2, 4 * BAR));
    assert_eq!((on3[1].pattern, on3[1].start), (3, 4 * BAR));
    assert_eq!(t.automations[0].points, range_song().automations[0].points);

    // duplicate: repeated right after itself, what lay there replaced, nothing after it moves
    let mut d = range_song();
    let next = duplicate_range(&mut d, &r);
    assert_eq!((next.from, next.to), (8 * BAR, 12 * BAR));
    assert_eq!(next.tracks, r.tracks);
    let on1 = clips_of(&d, 1);
    assert_eq!(on1.len(), 3);
    assert_eq!((on1[0].start, on1[0].length), (0, 8 * BAR));
    assert_eq!((on1[1].start, on1[1].offset, on1[1].length), (8 * BAR, 4 * BAR, 4 * BAR));
    assert_eq!((on1[2].start, on1[2].offset), (12 * BAR, 12 * BAR));
    assert_eq!(clips_of(&d, 0), clips_of(&range_song(), 0));
    assert_eq!(clips_of(&d, 3), clips_of(&range_song(), 3));
    assert!((d.automations[0].value_at(10.0 * BAR as f64) - 0.375).abs() < 1.0e-5);
    assert!((d.automations[0].value_at(14.0 * BAR as f64) - 0.875).abs() < 1.0e-5);

    // cut = copy + delete
    let mut c = range_song();
    let cut = cut_range(&mut c, &r);
    assert_eq!(cut.clips.len(), 2);
    assert_eq!(clips_of(&c, 1).len(), 2);
    assert_eq!(clips_of(&c, 0).len(), 1);
}

#[test]
fn rangeedit190pa_split_move_lane() {
    let mut s = range_song();
    let r = from_corners(4 * BAR, 8 * BAR, 1, 2, -1);
    assert_eq!(split_at_range(&mut s, &r), 4);
    assert_eq!(clips_of(&s, 1).len(), 3);
    assert_eq!(clips_of(&s, 0).len(), 1);
    assert_eq!(split_at_range(&mut s, &r), 0); // (already cut there)

    let mut m = range_song();
    let moved = move_range(&mut m, &r, 8 * BAR, 0);
    assert_eq!((moved.from, moved.to), (12 * BAR, 16 * BAR));
    assert_eq!(moved.tracks, r.tracks);
    let on2 = clips_of(&m, 2);
    assert_eq!(on2.len(), 3);
    assert_eq!(on2[0].length, 4 * BAR);
    assert_eq!((on2[1].start, on2[1].length), (8 * BAR, 4 * BAR));
    assert_eq!((on2[2].start, on2[2].offset), (12 * BAR, 4 * BAR));
    assert!((m.automations[0].value_at(14.0 * BAR as f64) - 0.375).abs() < 1.0e-5); // (the lane's piece moved along)

    let mut down = range_song();
    let lower = move_range(&mut down, &r, 0, 1);
    assert_eq!(lower.tracks, vec![2, 3]);
    assert_eq!(down.automations[0].points, range_song().automations[0].points); // (track 1's lane stays)
    assert_eq!(clips_of(&down, 1).len(), 2);
    assert_eq!(clips_of(&down, 3).len(), 3);
    assert_eq!(move_range(&mut down, &lower, 0, -10).tracks[0], 0); // (never above the first track)

    // one lane: only its curve, no clip
    let mut l = range_song();
    let lane_only = from_corners(4 * BAR, 8 * BAR, 3, 3, 1);
    assert_eq!(lane_only.lane_automation, 1);
    assert_eq!(from_corners(4 * BAR, 8 * BAR, 2, 3, 1).lane_automation, -1);
    assert_eq!(clear_range(&mut l, &lane_only), 1);
    assert_eq!(l.playlist, range_song().playlist);
    assert_eq!(l.automations[0].points, range_song().automations[0].points);
    assert_eq!(split_at_range(&mut l, &lane_only), 0);
    let lane_copy = copy_range(&range_song(), &lane_only);
    assert!(lane_copy.clips.is_empty());
    assert_eq!(lane_copy.lanes.len(), 1);
    assert_eq!(pasted_range(&lane_copy, 0, 3).lane_automation, 1);
}
