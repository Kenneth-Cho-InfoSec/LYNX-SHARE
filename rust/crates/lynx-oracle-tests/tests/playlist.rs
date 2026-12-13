//! Translation of the first three cases of `tests/Playlist189eTests.inc`:
//! `playlist189e_slice_insert_space_cuts_the_crossing_clips`, `..._trim_keeps_only_the_time_selection_at_the_start`
//! and the time-shift half of `..._shift_moves_by_snap_and_by_track_held_in_range`.
//! Skipped: the track-shift half (`clipops::shift_clips_track` is not ported), source selection
//! (`clips_of_source` is not ported) and the header-drop cases (track modes are a separate API).

use lynx_core::song::clipops::shift_clips_in_time;
use lynx_core::song::marker::Marker;
use lynx_core::song::noteedit::{insert_time, slice_insert_time, trim_time};
use lynx_core::song::{Clip, ClipKind};

fn clip189e(pattern: i32, track: i32, start: i64, length: i64) -> Clip {
    Clip { kind: ClipKind::Pattern, pattern, track, start, length, ..Default::default() }
}

#[test]
fn playlist189e_slice_insert_space_cuts_the_crossing_clips() {
    let mut clips = vec![clip189e(0, 0, 0, 400), clip189e(0, 1, 100, 100), clip189e(0, 2, 500, 100)];
    let mut markers = vec![Marker { tick: 300, ..Default::default() }];
    slice_insert_time(&mut clips, &mut markers, 200, 1000);
    assert_eq!(clips.len(), 4);
    assert_eq!((clips[0].start, clips[0].length), (0, 200)); // the head stays
    assert_eq!((clips[1].start, clips[1].length), (100, 100)); // ends at the cut: not moved
    assert_eq!(clips[2].start, 1500); // after the cut: moved
    assert_eq!((clips[3].start, clips[3].length, clips[3].offset, clips[3].track), (1200, 200, 200, 0)); // the tail moved
    assert_eq!(markers[0].tick, 1300);

    // plain Insert space keeps a crossing clip whole and in place
    let mut plain = vec![clip189e(0, 0, 0, 400)];
    insert_time(&mut plain, &mut markers, 200, 1000);
    assert_eq!(plain.len(), 1);
    assert_eq!((plain[0].start, plain[0].length), (0, 400));
}

#[test]
fn playlist189e_trim_keeps_only_the_time_selection_at_the_start() {
    let mut clips = vec![clip189e(0, 0, 0, 100), clip189e(1, 0, 150, 200), clip189e(2, 1, 400, 100)];
    let mut markers = Vec::new();
    trim_time(&mut clips, &mut markers, 200, 300);
    assert_eq!(clips.len(), 1);
    assert_eq!((clips[0].pattern, clips[0].start, clips[0].length, clips[0].offset), (1, 0, 100, 50));
}

#[test]
fn playlist189e_shift_moves_by_snap() {
    let mut clips = vec![clip189e(0, 0, 96, 100), clip189e(0, 3, 400, 100), clip189e(0, 5, 0, 100)];
    assert_eq!(shift_clips_in_time(&mut clips, &[0, 1], 96), 96);
    assert_eq!((clips[0].start, clips[1].start, clips[2].start), (192, 496, 0));
    assert_eq!(shift_clips_in_time(&mut clips, &[0, 1], -384), -192); // (not before 0)
    assert_eq!((clips[0].start, clips[1].start), (0, 304));
}
