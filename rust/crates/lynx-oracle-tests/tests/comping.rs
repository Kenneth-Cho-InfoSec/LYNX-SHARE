//! Translation of `comp177_groups_and_loop_takes` and `comp177_swipe_crossfades_and_back` from
//! `tests/Comp177Tests.inc`, against the public Comping / TakeRecording API.
//! The other cases in that file need renders, the FLP/ALS importers or the undo labels of the app.

use lynx_core::song::{Clip, Song};
use lynx_engine::comping as comp;
use lynx_engine::take_recording::{loop_passes, place, place_take_clips, TakeFile, TakeOptions};

fn on_track(song: &Song, track: i32) -> Vec<Clip> {
    let mut out: Vec<Clip> = song.playlist.iter().filter(|c| c.track == track).cloned().collect();
    out.sort_by_key(|c| c.start);
    out
}

fn alignment(c: &Clip) -> i64 {
    c.offset - c.start
}

// three passes of a loop recording over [1000, 2000) on insert 2 ("Vox"), after "Comp these takes":
// comp track 0, lanes 1..3 (take 1..3)
fn loop_takes() -> Song {
    let mut song = Song::default();
    song.mode = lynx_core::song::project::PlayMode::Song;
    song.bpm = 120.0; // 5 ms = 10 ticks
    song.playlist.clear();
    while song.mixer.size() < 4 {
        song.mixer.push(Default::default());
    }
    song.mixer.edit()[2].name = "Vox".into();
    song.loop_start = 1000;
    song.loop_end = 2000;
    let parts = loop_passes(&place(1000.0, 2900.0, 0.04, 0), 1000, 2000, 0, Vec::new());
    place_take_clips(
        &mut song,
        &[TakeFile { path: "/rec/Vox_Take1.wav".into(), name: "Vox_Take1".into(), insert: 2, recorded_on: -1 }],
        &parts,
        TakeOptions::default(),
    );
    comp::comp_takes(&mut song, 0);
    song
}

#[test]
fn comp177_groups_and_loop_takes() {
    let mut song = loop_takes();
    let g = comp::group_of(&song, 2);
    assert!(g.valid() && g.comp == 0 && g.first == 1 && g.last == 3 && g.lanes() == 3);
    assert_eq!(comp::group_of(&song, 0).comp, 0);
    assert!(comp::group_of(&song, 0).is_lane(3) && !comp::group_of(&song, 0).is_lane(0));
    assert!(!comp::group_of(&song, 4).valid() && !comp::group_of(&song, -1).valid());
    assert_eq!(comp::crossfade_ticks(&song), 10);
    song.comp_crossfade_ms = 0.0;
    assert_eq!(comp::crossfade_ticks(&song), 0);
    song.comp_crossfade_ms = Song::DEFAULT_COMP_CROSSFADE_MS;

    // every pass on a lane (oldest first), the last one also on the comp; the comp plays the last pass
    let c = on_track(&song, 0);
    assert_eq!(c.len(), 1);
    assert!(!c[0].muted && c[0].offset == 2000);
    assert_eq!(on_track(&song, 3).len(), 1);
    assert_eq!(on_track(&song, 3)[0].offset, 2000);
    assert!(on_track(&song, 3)[0].muted);
    assert_eq!(on_track(&song, 1).len(), 1);
    assert_eq!(on_track(&song, 1)[0].offset, 0);
    let used = comp::used_ranges(&song, &g);
    assert_eq!(used.len(), 1);
    assert_eq!((used[0].lane, used[0].from, used[0].to), (3, 1000, 1900));
}

#[test]
fn comp177_swipe_crossfades_and_back() {
    let mut song = loop_takes();
    let original = on_track(&song, 0);

    // take 1 (lane 1) for [1200, 1500): three comp pieces, equal-power crossfades of 10 ticks centred on 1200 and 1500
    assert!(comp::swipe(&mut song, 1, 1200, 1500));
    let c = on_track(&song, 0);
    assert_eq!(c.len(), 3);
    assert_eq!((c[0].start, c[0].end(), c[0].fade_out, c[0].fade_curve, alignment(&c[0])), (1000, 1205, 10, 2, 1000));
    assert_eq!(
        (c[1].start, c[1].end(), c[1].fade_in, c[1].fade_out, c[1].fade_curve, alignment(&c[1]), c[1].muted),
        (1195, 1505, 10, 10, 3, -1000, false)
    );
    assert_eq!((c[2].start, c[2].end(), c[2].fade_in, c[2].fade_curve, alignment(&c[2])), (1495, 1900, 10, 1, 1000));
    let g = comp::group_of(&song, 0);
    let mut used = comp::used_ranges(&song, &g);
    used.sort_by_key(|u| u.from);
    assert_eq!(used.len(), 3);
    assert_eq!((used[0].lane, used[0].to), (3, 1200));
    assert_eq!((used[1].lane, used[1].from, used[1].to), (1, 1200, 1500));
    assert_eq!((used[2].lane, used[2].from, used[2].to), (3, 1500, 1900));

    // the same swipe again changes nothing; a swipe across a switch moves it
    assert!(!comp::swipe(&mut song, 1, 1200, 1500));
    assert!(comp::swipe(&mut song, 2, 1400, 1600)); // take 2 over the second switch
    let c = on_track(&song, 0);
    assert_eq!(c.len(), 4);
    assert_eq!(c[1].end(), 1405);
    assert_eq!((c[2].start, c[2].end(), alignment(&c[2])), (1395, 1605, 0));
    assert_eq!((c[3].start, alignment(&c[3])), (1595, 1000));

    // another crossfade length re-applies to every switch; 0 = hard cuts
    comp::apply_crossfades(&mut song, 0, 0);
    let c = on_track(&song, 0);
    assert_eq!(c.len(), 4);
    assert_eq!((c[0].end(), c[1].start, c[1].fade_in, c[0].fade_curve, c[3].start), (1200, 1200, 0, 0, 1600));
    comp::apply_crossfades(&mut song, 0, 40);
    let c = on_track(&song, 0);
    assert_eq!(c.len(), 4);
    assert_eq!((c[0].end(), c[1].start, c[1].fade_in, c[1].fade_curve), (1220, 1180, 40, 3));

    // the last take over the whole range: back to the original comp
    assert!(comp::swipe(&mut song, 3, 1000, 1900));
    let c = on_track(&song, 0);
    assert_eq!(c.len(), 1);
    assert_eq!((c[0].start, c[0].length, c[0].offset, c[0].fade_curve), (original[0].start, original[0].length, original[0].offset, 0));

    // invalid: the comp track itself, an empty range, a track outside any group
    assert!(!comp::swipe(&mut song, 0, 1000, 1200));
    assert!(!comp::swipe(&mut song, 3, 1500, 1500));
    assert!(!comp::swipe(&mut song, 7, 1000, 1200));
}
