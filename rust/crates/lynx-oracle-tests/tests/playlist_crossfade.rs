//! Translation of five cases of `tests/Playlist189nTests.inc`: crossfade neighbours, creating
//! crossfades, crossfades on a selection, "Crossfade selected" and Normalize gains, against the
//! public ClipOps API.
//! Skipped: `pianoroll189o_monophonic_painting_option_inverts_shift` and `editors189o_limit_closes_the_oldest_past_25`
//! (piano-roll paint mode / editor slots live in the UI layer).

use lynx_core::song::clipops::{
    can_create_crossfade, create_crossfades, crossfade_neighbour, fl_crossfade_pair, group_normalize_gain,
    manual_fade, normalize_gain, set_manual_fade, show_crossfade_selected, NORMALIZE_GAIN_MAX, NORMALIZE_GAIN_MIN,
};
use lynx_core::song::{Clip, ClipKind};

fn audio189n(start: i64, length: i64, track: i32) -> Clip {
    Clip { kind: ClipKind::Audio, start, length, track, ..Default::default() }
}

#[test]
fn playlist189n_crossfade_neighbour_follows_fl() {
    // 0: 0..1000, 1: 800..1800 (overlaps 0 by 200), 2: 1800..2400 (touches 1), 3: other track, 4: 3000..3500 (alone)
    let mut clips = vec![audio189n(0, 1000, 0), audio189n(800, 1000, 0), audio189n(1800, 600, 0), audio189n(900, 500, 1), audio189n(3000, 500, 0)];
    assert_eq!(crossfade_neighbour(&clips, 1, 0), 0);
    assert_eq!(crossfade_neighbour(&clips, 0, 1), 1);
    assert_eq!(crossfade_neighbour(&clips, 0, 0), -1);
    // touching without fades: FL's FUN_00cf7580 counts it as a crossfade pair (the menu item is enabled, nothing changes)
    assert_eq!(crossfade_neighbour(&clips, 1, 1), 2);
    assert_eq!(crossfade_neighbour(&clips, 2, 0), 1);
    assert_eq!(crossfade_neighbour(&clips, 4, 0), -1);
    assert_eq!(crossfade_neighbour(&clips, 4, 1), -1);
    assert_eq!(crossfade_neighbour(&clips, 3, 0), -1); // another track never counts
    // a manual fade out on 1 breaks the touching pair
    set_manual_fade(&mut clips[1], 1, true);
    assert_eq!(crossfade_neighbour(&clips, 1, 1), -1);
}

#[test]
fn playlist189n_create_crossfade_sets_the_overlap_on_both_sides() {
    let mut clips = vec![audio189n(0, 1000, 0), audio189n(800, 1000, 0), audio189n(1800, 600, 0)];
    clips[0].fade_in = 300;
    clips[1].fade_out = 100;
    set_manual_fade(&mut clips[0], 1, true);
    set_manual_fade(&mut clips[1], 0, true);
    clips[0].fade_out = 50;
    clips[1].fade_in = 70;

    // clicked clip 1's fade in, not selected: crosses with the clip before it
    assert_eq!(create_crossfades(&mut clips, 1, 0, &[]), 1);
    assert_eq!((clips[0].fade_out, clips[1].fade_in), (200, 200));
    assert!(!manual_fade(&clips[0], 1) && !manual_fade(&clips[1], 0));
    assert_eq!((clips[0].fade_in, clips[1].fade_out), (300, 100)); // the other sides stay
    assert!(fl_crossfade_pair(&clips[0], &clips[1])); // FL's FUN_00cf7580 now sees a crossfade
    // touching clips (overlap 0): nothing to do
    assert_eq!(create_crossfades(&mut clips, 1, 1, &[]), 0);
    assert_eq!(clips[2].fade_in, 0);

    // the other fade keeps priority: a's fade in 900 of 1000 leaves 100 for the crossfade's fade out
    let mut tight = vec![audio189n(0, 1000, 0), audio189n(700, 1000, 0)];
    tight[0].fade_in = 900;
    assert_eq!(create_crossfades(&mut tight, 0, 1, &[]), 1);
    assert_eq!((tight[0].fade_out, tight[1].fade_in), (100, 300));

    // an overlap longer than the shorter clip (a clip inside another): no crossfade
    let mut inside = vec![audio189n(0, 1000, 0), audio189n(200, 300, 0)];
    assert_eq!(create_crossfades(&mut inside, 1, 0, &[]), 0);
    assert_eq!((inside[0].fade_out, inside[1].fade_in), (0, 0));

    // pattern clips get no fades
    let mut mixed = vec![audio189n(0, 1000, 0), audio189n(800, 1000, 0)];
    mixed[0].kind = ClipKind::Pattern;
    assert_eq!(create_crossfades(&mut mixed, 1, 0, &[]), 0);
    assert_eq!((mixed[0].fade_out, mixed[1].fade_in), (0, 0));
}

#[test]
fn playlist189n_create_crossfade_on_a_selection() {
    // three overlapping clips, all selected: each crosses with the one after it, the last with the one before it
    let mut clips = vec![audio189n(0, 1000, 0), audio189n(900, 1000, 0), audio189n(1700, 1000, 0)];
    let selection = vec![0, 1, 2];
    assert!(can_create_crossfade(&clips, &selection, 0, &selection));
    assert_eq!(create_crossfades(&mut clips, 1, 0, &selection), 3);
    assert_eq!(
        (clips[0].fade_out, clips[1].fade_in, clips[1].fade_out, clips[2].fade_in),
        (100, 100, 200, 200)
    );

    // enabled only when the neighbour is as selected as the clip
    let two = vec![audio189n(0, 1000, 0), audio189n(900, 1000, 0)];
    assert!(!can_create_crossfade(&two, &[1], 0, &[1]));
    assert!(can_create_crossfade(&two, &[1], 0, &[]));
    assert!(!can_create_crossfade(&two, &[1], 1, &[]));
}

#[test]
fn playlist189o_crossfade_selected_follows_fl() {
    // 0: 0..1000, 1: 800..1800 (overlaps 0 by 200), 2: 1700..2300 (overlaps 1 by 100), 3: 5000..5500 (alone)
    let clips = vec![audio189n(0, 1000, 0), audio189n(800, 1000, 0), audio189n(1700, 600, 0), audio189n(5000, 500, 0)];
    // shown only when the clicked clip is selected...
    assert!(!show_crossfade_selected(&clips, 1, &[]));
    assert!(!show_crossfade_selected(&clips, 1, &[0, 2]));
    assert!(show_crossfade_selected(&clips, 1, &[0, 1, 2]));
    // ...and a selected clip has a selected neighbour: alone, or next to unselected clips only, it is hidden
    assert!(!show_crossfade_selected(&clips, 3, &[3]));
    assert!(!show_crossfade_selected(&clips, 0, &[0]));
    // FL looks before first: clip 1's neighbour before is 0 (unselected), so 1 alone doesn't count; 2's (1) does
    assert!(!can_create_crossfade(&clips, &[1], -1, &[1, 2]));
    assert!(show_crossfade_selected(&clips, 1, &[1, 2]));
    assert!(show_crossfade_selected(&clips, 0, &[0, 1])); // 0 has none before, 1 after it is selected

    // the action: every selected clip with the clip after it, else the one before it
    let mut clips = clips;
    assert_eq!(create_crossfades(&mut clips, 1, 0, &[0, 1, 2]), 3); // pairs 0|1, 1|2 and (2 has none after) 1|2 again
    assert_eq!((clips[0].fade_out, clips[1].fade_in), (200, 200));
    assert_eq!((clips[1].fade_out, clips[2].fade_in), (100, 100));
    assert_eq!((clips[3].fade_in, clips[3].fade_out), (0, 0));
}

#[test]
fn playlist189n_normalize_gains_follow_fl() {
    assert!((normalize_gain(0.5, 1.0) - 2.0).abs() < 1e-6);
    assert_eq!(normalize_gain(0.0, 0.7), 0.7); // silent: unchanged
    assert_eq!(normalize_gain(1.0e-6, 1.0), NORMALIZE_GAIN_MAX); // +36 dB at most (LYNX had +24)
    assert_eq!(normalize_gain(1.0e6, 1.0), NORMALIZE_GAIN_MIN);
    assert!((20.0 * NORMALIZE_GAIN_MAX.log10() - 36.0).abs() < 0.001);
    assert!((20.0 * NORMALIZE_GAIN_MIN.log10() + 96.1).abs() < 0.01);
    // group: one gain from the loudest clip, no limit
    assert!((group_normalize_gain(&[0.25, 0.5, 0.1]) - 2.0).abs() < 1e-6);
    assert_eq!(group_normalize_gain(&[0.0, 0.0]), 0.0);
    assert!((group_normalize_gain(&[1.0e-6]) - 1.0e6).abs() < 1.0);
}
