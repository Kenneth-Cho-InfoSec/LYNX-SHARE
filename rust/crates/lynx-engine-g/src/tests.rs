//! Tests derived from the C++ suites (`tests/*Tests.inc`): `AudioEdit190stTests`, `Warp190dbTests`,
//! `Warp190cgTests`, `WarpModes190fmTests`, `WaveAnalysisTests`, `AlsImport175aTests`, `Warp190ikTests` and
//! `WarpLive190gxTests`.

use std::sync::atomic::AtomicBool;

use lynx_core::song::clip::Clip;
use lynx_core::song::meter::PPQ;
use lynx_core::song::project::{ClipGrid, ClipGridSlot};
use lynx_core::song::{ChannelDef, ClipKind, InstrumentKind, SamplerSettings, Song, StretchMethod, WarpModeSettings, WarpPoint};
use lynx_engine::time_stretch::{self as ts, SampleData, StretchOptions, warp_stretch_map};

use crate::{auto_warp, clip_sample, clip_warp, fake_rack, stretch_grip, warp_edit, warp_modes, warp_tools, warp_view, wave_analysis};

fn wp(seconds: f64, beats: f64) -> WarpPoint {
    WarpPoint { seconds, beats }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1.0e-9
}

fn four_seconds() -> SamplerSettings {
    // a 4 s file at 120 bpm with its start and end markers: 8 beats
    let mut s = SamplerSettings::default();
    warp_edit::ensure_markers(&mut s, 4.0, 120.0);
    s
}

// ---- StretchGrip (AudioEdit190stTests) ---------------------------------------------------------------------------

#[test]
fn audioedit190st_stretch_grip_lengths() {
    use stretch_grip::*;
    // a 16-beat clip; its beat 4 (3840 ticks) dropped on beat 3.875: the clip shortens by the same ratio
    assert_eq!(length_for(16 * PPQ, 4.0 * PPQ as f64, 3.875 * PPQ as f64, 1.0), 15 * PPQ + 480);
    assert_eq!(length_for(16 * PPQ, 4.0 * PPQ as f64, 0.0, 1.0), 0);
    assert_eq!(length_for(0, 1.0, 1.0, 1.0), 0);
    // within the clip stretch's range (0.01..100 overall, the clip's stretch already counted)
    assert_eq!(length_for(1000, 10.0, 1.0e9, 50.0), 2000);
    // Shift: a tenth of the mouse move
    assert!((drag_target(3840.0, 3840.0, 3840.0 + 960.0, true) - (3840.0 + 96.0)).abs() < 1e-9);
    // the wheel: one grid step (240) at beat 4 of 16 -> the point moves 240 ticks, the length by 16/4 of it
    assert_eq!(length_for_steps(16 * PPQ, 4.0 * PPQ as f64, 240.0, 1.0, 1.0), 16 * PPQ + 960);
    // the keys: one step at the end
    assert_eq!(length_for_steps(16 * PPQ, 16.0 * PPQ as f64, 240.0, -1.0, 1.0), 16 * PPQ - 240);
    assert!(!pattern_on() && other_on() && !enabled(true) && enabled(false));
}

// ---- WarpEdit -----------------------------------------------------------------------------------------------------

#[test]
fn warpedit_markers_edit_and_share_a_channel() {
    let mut s = four_seconds();
    assert_eq!(warp_edit::add_marker(&mut s, 1.0), 1);
    assert_eq!(warp_edit::add_marker(&mut s, 2.0), 2);
    assert_eq!(warp_edit::add_marker(&mut s, 3.0), 3);
    assert!(warp_edit::remove_marker(&mut s, 2));
    assert!(!warp_edit::remove_marker(&mut s, 0));
    let last = s.warp.len() as i32 - 1;
    assert!(!warp_edit::remove_marker(&mut s, last));
    warp_edit::clear_markers(&mut s);
    assert_eq!(s.warp.len(), 2);

    // editable markers normalise the channel's own markers; played markers stay empty while they keep one tempo
    s.keep_pitch = true;
    s.stretch_beats = 8.0;
    assert!(warp_edit::played_markers(&s, 4.0).is_empty());
    assert_eq!(warp_edit::editable_markers(&s, 4.0).len(), 2);
    assert_eq!(warp_edit::add_marker(&mut s, 1.0), 1);
    warp_edit::move_marker(&mut s, 1, 3.0, 4.0);
    assert_eq!(warp_edit::editable_markers(&s, 4.0).len(), 3);

    // a clip on a shared channel gets its own copy; a non-audio clip has none
    let mut song = Song::default();
    let mut ch = ChannelDef::default();
    ch.name = "Loop".into();
    ch.instrument = InstrumentKind::AudioClip;
    song.channels.push(ch);
    let mut c = Clip::default();
    c.kind = ClipKind::Audio;
    c.channel = 0;
    song.playlist.push(c.clone());
    song.playlist.push(c);
    let own = warp_edit::channel_for_clip_edit(&mut song, 0);
    assert_eq!(own, 1);
    assert_eq!(song.playlist[0].channel, 1);
    assert_eq!(song.playlist[1].channel, 0);
    let mut pattern = Clip::default();
    pattern.kind = ClipKind::Pattern;
    song.playlist.push(pattern);
    assert_eq!(warp_edit::channel_for_clip_edit(&mut song, 2), -1);
}

// AlsImport175aTests.inc: als175a_warp_markers_as_played
#[test]
fn als175a_warp_markers_as_played() {
    let mut s = SamplerSettings::default();
    s.keep_pitch = true;
    s.stretch_beats = 8.0;
    s.warp = vec![wp(0.0, 0.0), wp(1.0, 2.0), wp(2.0, 8.0)];
    let p = warp_edit::played_markers(&s, 2.0);
    assert_eq!(p.len(), 3);
    assert!(near(p[1].beats, 2.0));
    assert!(near(warp_edit::seconds_at(&p, 5.0), 1.5));
    // a straight line, or no keep-pitch stretch: nothing to show
    s.warp[1].beats = 4.0;
    assert!(warp_edit::played_markers(&s, 2.0).is_empty());
    s.warp[1].beats = 2.0;
    s.keep_pitch = false;
    assert!(warp_edit::played_markers(&s, 2.0).is_empty());
    // beat 2 of a clip that starts at bar 2 (tick 3840) with its content from beat 1 (offset 960)
    let mut c = Clip::default();
    c.start = 3840;
    c.offset = 960;
    assert!(near(warp_edit::clip_tick_of_beat(&c, 2.0), 4800.0));
}

// ---- WarpTools (Warp190cgTests) -----------------------------------------------------------------------------------

#[test]
fn warp190cg_segment_tempo_and_x2() {
    let mut s = four_seconds();
    assert!(near(warp_tools::segment_bpm(&s.warp, 0), 120.0));
    let marker = warp_edit::add_marker(&mut s, 1.0);
    warp_edit::move_marker(&mut s, marker, 3.0, 4.0);
    assert!(near(warp_tools::segment_bpm(&s.warp, 0), 180.0) && near(warp_tools::segment_bpm(&s.warp, 1), 100.0));
    assert!(near(warp_tools::segment_bpm(&s.warp, 2), 100.0));
    assert!(warp_tools::segment_at(&s.warp, 0.5) == 0 && warp_tools::segment_at(&s.warp, 1.0) == 1 && warp_tools::segment_at(&s.warp, 9.0) == 1);
    assert_eq!(warp_tools::segment_bpm(&[], 0), 0.0);

    assert!(warp_tools::scale_tempo(&mut s, 2.0));
    warp_edit::sync_length(&mut s, 4.0);
    assert!(near(warp_tools::segment_bpm(&s.warp, 0), 360.0) && near(s.warp[1].beats, 6.0) && s.stretch_beats == 16.0);
    assert!(warp_tools::scale_tempo(&mut s, 0.5));
    warp_edit::sync_length(&mut s, 4.0);
    assert!(near(s.warp[1].beats, 3.0) && s.stretch_beats == 8.0);
    assert!(!warp_tools::scale_tempo(&mut s, 0.0));

    assert!(warp_tools::set_segment_bpm(&mut s, 0, 120.0));
    assert!(near(s.warp[1].beats, 2.0) && near(warp_tools::segment_bpm(&s.warp, 1), 100.0) && near(s.warp[2].beats, 7.0));
    assert!(!warp_tools::set_segment_bpm(&mut s, 2, 120.0) && !warp_tools::set_segment_bpm(&mut s, 0, 0.0));
}

#[test]
fn warp190cg_set_1_1_1_here() {
    let mut s = four_seconds();
    assert!(near(warp_tools::set_one_one_one(&mut s, 0.5), 1.0));
    assert!(near(s.warp[0].beats, -1.0) && near(s.warp[1].beats, 7.0) && near(warp_tools::segment_bpm(&s.warp, 0), 120.0));
    assert!(near(warp_edit::beat_at(&s.warp, 0.5), 0.0));
    warp_edit::sync_length(&mut s, 4.0);
    assert_eq!(s.stretch_beats, 8.0);
    assert!(near(warp_tools::played_beat_of_zero(&s, 4.0), 1.0));
}

#[test]
fn warp190cg_warp_from_here() {
    let mut s = four_seconds();
    s.warp = vec![wp(0.0, 0.0), wp(1.0, 3.0), wp(2.0, 5.0), wp(4.0, 8.0)];
    assert!(warp_tools::warp_tempo_from_here(&mut s, 1.5, 4.0, 90.0));
    assert!(s.warp.len() == 4 && s.warp[1] == wp(1.0, 3.0) && near(s.warp[2].seconds, 1.5) && near(s.warp[2].beats, 4.0));
    assert!(near(s.warp[3].seconds, 4.0) && near(s.warp[3].beats, 7.75) && near(warp_tools::segment_bpm(&s.warp, 2), 90.0));
    assert!(warp_tools::warp_tempo_from_here(&mut s, 1.0, 4.0, 120.0) && s.warp.len() == 3 && near(s.warp[2].beats, 9.0));
    assert!(warp_tools::warp_tempo_from_here(&mut s, 0.0, 4.0, 60.0) && s.warp.len() == 2 && near(s.warp[1].beats, 4.0));
    assert!(!warp_tools::warp_tempo_from_here(&mut s, 4.0, 4.0, 60.0) && !warp_tools::warp_tempo_from_here(&mut s, -1.0, 4.0, 60.0));

    s.warp = vec![wp(0.0, 0.0), wp(1.0, 3.0), wp(2.0, 5.0), wp(4.0, 8.0)];
    let tail = [wp(0.1, 0.0), wp(0.7, 1.0), wp(1.3, 2.0)];
    assert!(warp_tools::warp_tail_from_here(&mut s, 1.0, 4.0, &tail));
    assert!(s.warp.len() == 5 && near(s.warp[1].beats, 3.0));
    assert!(near(s.warp[2].seconds, 1.1) && near(s.warp[2].beats, 3.0 + 0.1 / 0.6));
    assert!(near(s.warp[4].seconds, 2.3) && near(warp_tools::segment_bpm(&s.warp, 3), 100.0));
    assert!(!warp_tools::warp_tail_from_here(&mut s, 1.0, 4.0, &[wp(0.0, 0.0)]));
}

#[test]
fn warp190cg_warp_as_loop_and_insert_markers() {
    assert!(warp_tools::loop_bars(3.7, 120.0, 4.0) == 2.0 && warp_tools::loop_bars(7.0, 120.0, 4.0) == 4.0);
    assert!(warp_tools::loop_bars(0.5, 120.0, 4.0) == 1.0 && warp_tools::loop_bars(4.5, 120.0, 3.0) == 4.0);
    let mut s = SamplerSettings::default();
    assert!(warp_tools::warp_as_loop(&mut s, 3.7, 8.0) && s.keep_pitch && s.warp.len() == 2);
    assert!(near(warp_tools::segment_bpm(&s.warp, 0), 8.0 * 60.0 / 3.7));
    assert!(!warp_tools::warp_as_loop(&mut s, 0.0, 8.0));

    let mut t = four_seconds();
    assert_eq!(warp_tools::insert_markers(&mut t, &[1.0, 3.0, 1.0002, 9.0]), 2);
    assert!(t.warp.len() == 4 && near(t.warp[1].beats, 2.0) && near(t.warp[2].beats, 6.0));
    assert!(warp_stretch_map(&t.warp, 4.0 * 48000.0, 48000.0, 4.0 * 48000.0).is_empty());
}

#[test]
fn warp190cg_quantize_puts_the_attacks_on_the_grid() {
    let at = [0.27, 0.48, 0.79, 1.02, 1.23, 1.52];
    let grid = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5];
    let mut s = SamplerSettings::default();
    warp_edit::ensure_markers(&mut s, 2.0, 120.0);
    assert_eq!(warp_tools::quantize(&mut s, &at, 0.0, 2.0, 0.5, 1.0), 6);
    warp_edit::sync_length(&mut s, 2.0);
    assert!(s.warp.len() == 8 && s.stretch_beats == 4.0);
    for k in 0..at.len() {
        assert!(near(warp_edit::beat_at(&s.warp, at[k]), grid[k] * 2.0));
    }
    assert_eq!(warp_edit::played_markers(&s, 2.0).len(), 8);

    let mut half = SamplerSettings::default();
    warp_edit::ensure_markers(&mut half, 2.0, 120.0);
    assert_eq!(warp_tools::quantize(&mut half, &at, 0.7, 1.1, 0.5, 0.5), 2);
    assert!(
        half.warp.len() == 4
            && near(warp_edit::beat_at(&half.warp, 0.79), 0.5 * (1.58 + 1.5))
            && near(warp_edit::beat_at(&half.warp, 1.02), 0.5 * (2.04 + 2.0))
    );
    let mut two = SamplerSettings::default();
    warp_edit::ensure_markers(&mut two, 2.0, 120.0);
    assert_eq!(warp_tools::quantize(&mut two, &[0.45, 0.52], 0.0, 2.0, 0.5, 1.0), 1);
    assert!(two.warp.len() == 3 && near(two.warp[1].seconds, 0.52) && near(two.warp[1].beats, 1.0));
    let m = warp_edit::add_marker(&mut two, 1.5);
    warp_edit::move_marker(&mut two, m, 3.2, 2.0);
    assert_eq!(warp_tools::quantize(&mut two, &[], 1.2, 1.8, 1.0, 1.0), 1);
    assert!(near(warp_edit::beat_at(&two.warp, 1.5), 3.0) && near(two.warp[1].beats, 1.0));
    assert_eq!(warp_tools::quantize(&mut two, &at, 0.0, 2.0, 0.0, 1.0), 0);
}

#[test]
fn warp190cy_halve_and_double_scale_the_clip_with_the_markers() {
    let mut s = four_seconds();
    let mut c = Clip { kind: ClipKind::Audio, length: 8 * PPQ, offset: PPQ, fade_out: 6 * PPQ, ..Default::default() };
    assert!(warp_tools::scale_tempo(&mut s, 0.5));
    warp_edit::sync_length(&mut s, 4.0);
    warp_tools::scale_clip(&mut c, 0.5);
    assert!(near(warp_tools::segment_bpm(&s.warp, 0), 60.0) && s.stretch_beats == 4.0);
    assert!(c.length == 4 * PPQ && c.offset == PPQ / 2 && c.offset_fraction == 0.0);
    assert!(c.fade_out == 4 * PPQ);
    assert!(warp_tools::scale_tempo(&mut s, 2.0));
    warp_tools::scale_clip(&mut c, 2.0);
    assert!(c.length == 8 * PPQ && c.offset == PPQ);
    c.offset = 3;
    c.offset_fraction = 0.25;
    warp_tools::scale_clip(&mut c, 0.5);
    assert!(c.offset == 2 && (c.offset_fraction - (-0.375)).abs() < 1.0e-6);
    let before = c.clone();
    warp_tools::scale_clip(&mut c, 0.0);
    assert!(c == before);
    let mut tiny = Clip { length: 1, ..Default::default() };
    warp_tools::scale_clip(&mut tiny, 0.5);
    assert_eq!(tiny.length, 1);
}

#[test]
fn warp190cy_marker_drag_stretches_and_shift_drag_slides() {
    let mut s = four_seconds();
    let m = warp_edit::add_marker(&mut s, 2.0);
    assert!(m == 1 && near(s.warp[1].beats, 4.0));
    let before = s.warp.clone();
    let beat = warp_tools::stretch_drag_beat(&before, 3.0);
    assert!(near(beat, 6.0));
    warp_edit::move_marker(&mut s, m, beat, 4.0);
    assert!(near(s.warp[1].seconds, 2.0) && near(s.warp[1].beats, 6.0));
    assert!(near(warp_tools::segment_bpm(&s.warp, 0), 180.0) && near(warp_tools::segment_bpm(&s.warp, 1), 60.0));
    assert!(near(s.warp.last().unwrap().beats, 8.0));
    assert!(warp_tools::slide_marker(&mut s, m, 1.0));
    assert!(near(s.warp[1].seconds, 1.0) && near(s.warp[1].beats, 6.0));
    assert!(warp_tools::slide_marker(&mut s, m, 9.0) && s.warp[1].seconds < s.warp[2].seconds);
    assert!(!warp_tools::slide_marker(&mut s, 0, 1.0) && !warp_tools::slide_marker(&mut s, 7, 1.0));
}

// ---- WarpView (Warp190dbTests) ------------------------------------------------------------------------------------

fn bent() -> Vec<WarpPoint> {
    vec![wp(0.0, 0.0), wp(0.4, 1.0), wp(1.0, 2.0), wp(2.0, 4.0)]
}
fn even() -> Vec<WarpPoint> {
    vec![wp(0.0, 0.0), wp(0.5, 1.0), wp(1.0, 2.0), wp(2.0, 4.0)]
}

#[test]
fn warp190db_beat_axis_maps_file_time_through_the_markers() {
    let w = bent();
    let axis = warp_view::make_axis(&w, 2000.0, 1000.0);
    assert!(axis.valid());
    assert!(near(axis.beat0, 0.0));
    assert!(near(axis.units_per_beat, 500.0));
    assert!(near(axis.unit_of_frame(0.0), 0.0));
    assert!(near(axis.unit_of_frame(2000.0), 2000.0));
    assert!(near(axis.unit_of_frame(400.0), 500.0));
    assert!(near(axis.unit_of_frame(700.0), 750.0));
    assert!(near(axis.unit_of_frame(200.0), 250.0));
    assert!(near(axis.frame_of_unit(750.0), 700.0));
    assert!(near(axis.beat_of_frame(2500.0), 5.0));
    for k in -50..=2600 {
        let seconds = k as f64 / 1000.0;
        assert!(near(warp_view::beat_at(&w, seconds), warp_edit::beat_at(&w, seconds)));
        let beats = k as f64 / 500.0;
        assert!(near(warp_view::seconds_at(&w, beats), warp_edit::seconds_at(&w, beats)));
        assert!((axis.frame_of_unit(axis.unit_of_frame(k as f64)) - k as f64).abs() <= 1.0e-6);
    }
    let mut shifted = w.clone();
    for m in &mut shifted {
        m.beats -= 1.0;
    }
    let later = warp_view::make_axis(&shifted, 2000.0, 1000.0);
    assert!(near(later.beat0, -1.0));
    assert!(near(later.unit_of_frame(400.0), 500.0));
    assert_eq!(warp_view::beat_label(later.beat_of_unit(0.0), 4), "0.4");
    assert!(!warp_view::make_axis(&[wp(0.0, 0.0)], 2000.0, 1000.0).valid());
    assert!(!warp_view::make_axis(&[wp(0.0, 1.0), wp(2.0, 1.0)], 2000.0, 1000.0).valid());
}

#[test]
fn warp190db_ruler_labels_and_steps_as_live() {
    assert_eq!(warp_view::beat_label(0.0, 4), "1");
    assert_eq!(warp_view::beat_label(1.0, 4), "1.2");
    assert_eq!(warp_view::beat_label(3.0, 4), "1.4");
    assert_eq!(warp_view::beat_label(4.0, 4), "2");
    assert_eq!(warp_view::beat_label(1.75, 4), "1.2.4");
    assert_eq!(warp_view::beat_label(5.25, 4), "2.2.2");
    assert_eq!(warp_view::beat_label(3.0, 3), "2");
    assert_eq!(warp_view::beat_label(-1.0, 4), "0.4");
    assert_eq!(warp_view::beat_label(0.9999999, 4), "1.2");
    assert!(near(warp_view::ruler_step(300.0, 4, 72.0), 0.25));
    assert!(near(warp_view::ruler_step(150.0, 4, 72.0), 0.5));
    assert!(near(warp_view::ruler_step(140.0, 4, 72.0), 1.0));
    assert!(near(warp_view::ruler_step(60.0, 4, 72.0), 4.0));
    assert!(near(warp_view::ruler_step(20.0, 4, 72.0), 4.0));
    assert!(near(warp_view::ruler_step(5.0, 4, 72.0), 16.0));
    let a = warp_view::make_axis(&even(), 2000.0, 1000.0);
    let mut longer = even();
    longer.last_mut().unwrap().beats = 5.0;
    let b = warp_view::make_axis(&longer, 2000.0, 1000.0);
    let mut view_start = 600.0;
    let mut upp = 2.0;
    let left_beat = a.beat_of_unit(view_start);
    let beats_per_pixel = upp / a.units_per_beat;
    warp_view::keep_view(&a, &b, &mut view_start, &mut upp);
    assert!(near(b.beat_of_unit(view_start), left_beat));
    assert!(near(upp / b.units_per_beat, beats_per_pixel));
}

#[test]
fn warp190db_drags_draw_stretch_and_slide_as_live() {
    let before = even();
    let axis = warp_view::make_axis(&before, 2000.0, 1000.0);
    let stretched = warp_view::with_scale_of(&axis, &warp_view::stretch_preview(&before, 1, 1.5));
    assert!(near(stretched.unit_of_frame(500.0), 750.0));
    assert!(near(stretched.unit_of_frame(250.0), 375.0));
    assert!(near(stretched.unit_of_frame(750.0), 875.0));
    assert!(near(stretched.unit_of_frame(1000.0), 1000.0));
    assert!(near(stretched.unit_of_frame(1500.0), 1500.0));
    assert!(near(stretched.beat_of_unit(750.0), axis.beat_of_unit(750.0)));
    {
        let mut s = SamplerSettings { warp: before.clone(), keep_pitch: true, ..Default::default() };
        warp_edit::move_marker(&mut s, 1, 1.5, 2.0);
        assert_eq!(s.warp, stretched.markers);
    }
    assert!(near(warp_view::stretch_preview(&before, 1, 9.0)[1].beats, 2.0 - warp_edit::MIN_BEAT_GAP));
    assert!(near(warp_view::stretch_preview(&before, 1, -3.0)[1].beats, warp_edit::MIN_BEAT_GAP));

    let seconds = warp_view::slide_drag_seconds(&before, 1, 1.0, 1.25);
    assert!(near(seconds, 0.375));
    let slid = warp_view::with_scale_of(&axis, &warp_view::slide_preview(&before, 1, seconds));
    assert!(near(slid.unit_of_frame(375.0), 500.0));
    assert!(near(slid.unit_of_frame(500.0), 500.0 + 500.0 * 0.125 / 0.625));
    assert!(slid.unit_of_frame(500.0) > axis.unit_of_frame(500.0));
    assert!(near(slid.unit_of_frame(250.0), 500.0 * 0.25 / 0.375));
    assert!(near(slid.unit_of_frame(1000.0), 1000.0));
    {
        let mut s = SamplerSettings { warp: before.clone(), keep_pitch: true, ..Default::default() };
        warp_tools::slide_marker(&mut s, 1, seconds);
        assert_eq!(s.warp, slid.markers);
    }
    let left = warp_view::with_scale_of(&axis, &warp_view::slide_preview(&before, 1, warp_view::slide_drag_seconds(&before, 1, 1.0, 0.75)));
    assert!(left.unit_of_frame(500.0) < axis.unit_of_frame(500.0));
    assert!(near(warp_view::slide_drag_seconds(&before, 1, 1.0, 9.0), warp_edit::MIN_SECOND_GAP));
    assert!(warp_view::stretch_preview(&before, 0, 3.0) == before);
    assert!(warp_view::slide_preview(&before, 0, 0.3) == before);
}

#[test]
fn warp190db_drag_redraw_on_a_long_clip_is_cheap() {
    use std::time::Instant;
    // five minutes at 44.1 kHz with an attack on every beat, warped with a marker on each of its 600 beats
    let rate = 44100.0;
    let frames = (300.0 * rate) as usize;
    let mut audio = vec![0.0f32; frames];
    for (i, a) in audio.iter_mut().enumerate() {
        let in_beat = (i % 22050) as f64 / rate;
        *a = ((i as f64 * 0.07).sin() * (-in_beat * 12.0).exp() * 0.8) as f32;
    }
    let summary = wave_analysis::analyse(&audio, None, frames, rate, None);
    let mut w = Vec::new();
    for beat in 0..=600 {
        w.push(wp(beat as f64 * 0.5 + if beat % 2 == 1 { 0.012 } else { 0.0 }, beat as f64));
    }
    w.last_mut().unwrap().seconds = 300.0;
    // the editor's choice: the summary for wide stretches, else the samples
    let peak = |from: f64, to: f64, lo: &mut f32, hi: &mut f32| {
        if to <= 0.0 || from >= frames as f64 {
            return false;
        }
        if to - from > 256.0 {
            let p = summary.query(from, to, -1);
            *lo = p.lo;
            *hi = p.hi;
            return p.valid;
        }
        let a = (from.floor() as i64).clamp(0, frames as i64 - 1) as usize;
        let b = (to.ceil() as i64).clamp(a as i64 + 1, frames as i64) as usize;
        *lo = audio[a];
        *hi = audio[a];
        for &v in &audio[a + 1..b] {
            *lo = lo.min(v);
            *hi = hi.max(v);
        }
        true
    };
    let base = warp_view::make_axis(&w, frames as f64, rate);
    assert!(base.valid());
    let width = 1600;
    let views = [("whole", 0.0, frames as f64 / width as f64, 300usize), ("8 beats", base.unit_of_beat(296.0), base.units_per_beat * 8.0 / width as f64, 299)];
    for (name, view_start, upp, marker) in views {
        for slides in [false, true] {
            let mut cached = warp_view::Columns::default();
            let t0 = Instant::now();
            let cold = warp_view::column_peaks(&base, view_start, upp, width, 1, &mut cached, peak);
            let cold_ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(cold, width, "{name}");
            let mut worst = 0;
            let mut inside = true;
            let m = w[marker];
            let span_columns = (base.unit_of_beat(w[marker + 1].beats) - base.unit_of_beat(w[marker - 1].beats)) / upp;
            let mut shown = base.clone();
            let t0 = Instant::now();
            for step in 0..60 {
                let pointer_beat = m.beats - 0.6 + 1.2 * step as f64 / 59.0;
                let preview = if slides {
                    warp_view::slide_preview(&w, marker as i32, warp_view::slide_drag_seconds(&w, marker as i32, m.beats, pointer_beat))
                } else {
                    warp_view::stretch_preview(&w, marker as i32, pointer_beat)
                };
                shown = warp_view::with_scale_of(&base, &preview);
                let measured = warp_view::column_peaks(&shown, view_start, upp, width, 1, &mut cached, peak);
                worst = worst.max(measured);
                inside = inside && measured <= span_columns.ceil() as i32 + 2;
            }
            let drag_ms = t0.elapsed().as_secs_f64() * 1000.0 / 60.0;
            // only the two segments around the marker are measured again, and a move costs well under a frame
            assert!(inside, "{name}: at most {worst} of {width} columns measured again");
            assert!(drag_ms < 4.0, "{name} {}: {drag_ms:.3} ms per drag move", if slides { "Shift+drag" } else { "drag" });
            assert!(cold_ms < 40.0, "{name}: cold {cold_ms:.2} ms");
            // the kept columns are what a fresh measurement gives
            let mut fresh = warp_view::Columns::default();
            warp_view::column_peaks(&shown, view_start, upp, width, 1, &mut fresh, peak);
            assert!(fresh.lo == cached.lo && fresh.hi == cached.hi && fresh.valid == cached.valid, "{name}");
        }
    }
}

// ---- WarpModes (WarpModes190fmTests) ------------------------------------------------------------------------------

#[test]
fn warp190fm_lynx_list_round_trip() {
    let w = WarpModeSettings {
        beats_preserve: 3,
        beats_loop: 1,
        beats_envelope: 47.5,
        tones_grain: 12.0,
        texture_grain: 80.0,
        texture_flux: 60.0,
        pro_formants: 30.0,
        pro_envelope: 64.0,
        complex_pro: true,
        ..Default::default()
    };
    let list = warp_modes::to_list(&w);
    assert_eq!(warp_modes::from_list(&list), w);
    assert_eq!(warp_modes::from_list(&list[..8]), WarpModeSettings::default());
    let wild = [99.0, -4.0, 400.0, 0.0, 1000.0, -1.0, 101.0, 1.0, 0.0];
    let c = warp_modes::from_list(&wild);
    assert!(c.beats_preserve == 6 && c.beats_loop == 0 && c.beats_envelope == 100.0 && c.tones_grain == 12.0 && c.texture_grain == 263.0);
    assert!(c.texture_flux == 0.0 && c.pro_formants == 100.0 && c.pro_envelope == 8.0 && !c.complex_pro);
}

#[test]
fn warp190fm_clip_view_edit_copies_a_shared_channel() {
    let mut song = Song::default();
    let mut ch = ChannelDef::default();
    ch.name = "Loop".into();
    ch.instrument = InstrumentKind::AudioClip;
    ch.sampler.keep_pitch = true;
    ch.sampler.stretch_method = StretchMethod::Beats;
    ch.sampler.stretch_beats = 8.0;
    song.channels.push(ch);
    song.clip_grid = Some(ClipGrid::default());
    {
        let grid = song.clip_grid.as_mut().unwrap();
        grid.scenes.resize(2, Default::default());
        for sc in 0..2 {
            grid.slots.push(ClipGridSlot { scene: sc, ..Default::default() });
            grid.clips.push(Clip {
                kind: ClipKind::Audio,
                channel: 0,
                track: 0,
                length: 8 * PPQ,
                grid_slot: sc as i16,
                ..Default::default()
            });
        }
    }
    song.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, length: 8 * PPQ, ..Default::default() });
    assert_eq!(warp_modes::clips_of_channel(&song, 0), 3);

    let own = warp_modes::own_channel_for_grid_clip(&mut song, 0, 0);
    assert_eq!(own, 1);
    assert!(song.channels.size() == 2 && song.channels[1].name == "Loop #2");
    let grid = song.clip_grid.as_ref().unwrap();
    assert!(grid.clips[0].channel == 1 && grid.clips[1].channel == 0 && song.playlist[0].channel == 0);
    assert!(
        warp_modes::set_preserve(&mut song, own, 4)
            && warp_modes::set_loop_mode(&mut song, own, 0)
            && warp_modes::set_envelope(&mut song, own, 250.0)
    );
    assert!(
        song.channels[1].sampler.warp_modes.beats_preserve == 4
            && song.channels[1].sampler.warp_modes.beats_loop == 0
            && song.channels[1].sampler.warp_modes.beats_envelope == 100.0
    );
    assert_eq!(song.channels[0].sampler.warp_modes, WarpModeSettings::default());
    assert!(warp_modes::own_channel_for_grid_clip(&mut song, 0, 0) == 1 && song.channels.size() == 2);
    assert!(!warp_modes::set_grain(&mut song, 1, 40.0));
    assert!(warp_modes::set_mode(&mut song, 1, StretchMethod::Texture as i32) && warp_modes::set_grain(&mut song, 1, 40.0));
    assert!(song.channels[1].sampler.warp_modes.texture_grain == 40.0 && song.channels[1].sampler.warp_modes.tones_grain == 30.0);
    assert!(warp_modes::set_mode(&mut song, 1, -1) && !song.channels[1].sampler.keep_pitch);
    assert_eq!(warp_modes::own_channel_for_grid_clip(&mut song, 5, 0), -1);
}

// ---- WaveAnalysis (WaveAnalysisTests) -----------------------------------------------------------------------------

fn wave_sine(hz: f64, amplitude: f32, frames: usize, rate: f64) -> Vec<f32> {
    (0..frames).map(|i| amplitude * (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin() as f32).collect()
}

fn wave_noise(amplitude: f32, frames: usize) -> Vec<f32> {
    let mut x = 0x1234_5678u32;
    (0..frames)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            amplitude * ((x & 0xffffff) as f32 / 0x800000 as f32 - 1.0)
        })
        .collect()
}

fn wave_mix_of(v: &[f32]) -> wave_analysis::BandMix {
    let s = wave_analysis::analyse(v, None, v.len(), 48000.0, None);
    // skip the first 0.1 s (filter settling)
    let p = s.query(4800.0, v.len() as f64, -1);
    wave_analysis::band_mix(p.low, p.mid, p.high)
}

#[test]
fn wave_band_mix_follows_the_spectrum() {
    let frames = 48000;
    let low = wave_mix_of(&wave_sine(60.0, 0.8, frames, 48000.0));
    let mid = wave_mix_of(&wave_sine(1000.0, 0.8, frames, 48000.0));
    let high = wave_mix_of(&wave_sine(9000.0, 0.8, frames, 48000.0));
    let noise = wave_mix_of(&wave_noise(0.8, frames));
    assert!(low.low > 0.95 && low.mid < 0.05 && low.high < 0.01);
    assert!(mid.mid > 0.95 && mid.low < 0.05 && mid.high < 0.05);
    assert!(high.high > 0.9 && high.low < 0.01);
    // white noise: energy grows with bandwidth, so mostly "high", some "mid", little "low"
    assert!(noise.high > noise.mid && noise.mid > noise.low && noise.mid > 0.05 && noise.low < 0.1);
    assert!((noise.low + noise.mid + noise.high - 1.0).abs() < 1.0e-4);

    // bass + hats mixed at musical levels: both colours present
    let mut mix = wave_sine(55.0, 0.6, frames, 48000.0);
    let hats = wave_noise(0.08, frames);
    for (m, h) in mix.iter_mut().zip(&hats) {
        *m += h;
    }
    let both = wave_mix_of(&mix);
    assert!(both.low > 0.6 && both.high > 0.1 && both.high < 0.3);

    // silence is neutral, never NaN
    let silent = wave_analysis::band_mix(0.0, 0.0, 0.0);
    assert!(silent.mid == 1.0 && silent.low == 0.0 && silent.high == 0.0);
}

#[test]
fn wave_spectral_colours_are_warm_to_cool() {
    use wave_analysis::*;
    let warm = spectral_colour(&BandMix { low: 1.0, mid: 0.0, high: 0.0 });
    let neutral = spectral_colour(&BandMix { low: 0.0, mid: 1.0, high: 0.0 });
    let cool = spectral_colour(&BandMix { low: 0.0, mid: 0.0, high: 1.0 });
    assert!(warm.r > 0.9 && warm.r > warm.g && warm.g > warm.b);
    assert!(neutral.g > neutral.r && neutral.g > neutral.b);
    assert!(cool.b > 0.9 && cool.b > cool.r);
    // a blend stays bright and between its anchors
    let half = spectral_colour(&BandMix { low: 0.5, mid: 0.0, high: 0.5 });
    assert!(half.r.max(half.g).max(half.b) >= 0.89);
    assert!(half.r < warm.r + 1e-6 && half.b > warm.b && half.b < cool.b + 1e-6);
    let mut l = 0.0f32;
    while l <= 1.0 {
        let mut h = 0.0f32;
        while l + h <= 1.0 {
            let c = spectral_colour(&BandMix { low: l, mid: 1.0 - l - h, high: h });
            assert!(c.r >= 0.0 && c.r <= 1.0 && c.g >= 0.0 && c.g <= 1.0 && c.b >= 0.0 && c.b <= 1.0);
            h += 0.1;
        }
        l += 0.1;
    }
}

#[test]
fn wave_peaks_rms_and_levels() {
    use wave_analysis::*;
    let frames = 200000;
    let v = wave_sine(440.0, 0.5, frames, 48000.0);
    let s = analyse(&v, None, frames, 48000.0, None);
    assert!(s.channels == 1 && s.frames == frames && s.bucket == MIN_BUCKET && s.scale == 1.0);
    assert!((s.peak - 0.5).abs() < 1e-3);
    assert!(s.levels.len() > 5 && s.levels.last().unwrap().len() == 1);
    assert_eq!(s.levels[0].len(), frames.div_ceil(MIN_BUCKET));
    for l in 1..s.levels.len() {
        assert_eq!(s.levels[l].len(), s.levels[l - 1].len().div_ceil(LEVEL_FACTOR));
    }

    // any zoom: min/max/RMS of a sine (RMS = A / sqrt 2)
    for span in [1000.0, 5000.0, 60000.0, 190000.0] {
        let p = s.query(1000.0, 1000.0 + span, 0);
        assert!(p.valid);
        assert!((p.hi - 0.5).abs() < 0.01 && (p.lo + 0.5).abs() < 0.01);
        assert!((p.rms - 0.5 / std::f32::consts::SQRT_2).abs() < 0.01);
    }

    // closer than one column: interpolated, still within the sine's range and continuous
    let mut previous = -1.0f32;
    let mut f = 50000.0;
    while f < 50000.0 + 4.0 * MIN_BUCKET as f64 {
        let p = s.query(f, f + 4.0, 0);
        assert!(p.valid && p.hi <= 0.51 && p.lo >= -0.51 && p.rms > 0.3);
        if previous >= 0.0 {
            assert!((p.rms - previous).abs() < 0.02);
        }
        previous = p.rms;
        f += 4.0;
    }

    // past the end: invalid; a range overlapping the end is clamped
    assert!(!s.query(frames as f64, frames as f64 + 100.0, 0).valid);
    assert!(s.query(frames as f64 - 10.0, frames as f64 + 1000.0, 0).valid);
    assert!(!analyse(&[], None, 0, 48000.0, None).query(0.0, 10.0, -1).valid);
    assert!(s.memory_bytes() < frames / MIN_BUCKET * std::mem::size_of::<Column>() * 3 / 2 + 4096);
}

#[test]
fn wave_stereo_and_loud_float_files() {
    use wave_analysis::*;
    let frames = 20000;
    let silent = vec![0.0f32; frames];
    let loud = wave_sine(100.0, 2.0, frames, 44100.0); // float file over 0 dBFS
    let s = analyse(&silent, Some(&loud), frames, 44100.0, None);
    assert!(s.channels == 2 && (s.scale - 2.0).abs() < 0.01);
    let (l, r, both) = (s.query(0.0, frames as f64, 0), s.query(0.0, frames as f64, 1), s.query(0.0, frames as f64, -1));
    assert!(l.rms < 1e-3 && l.hi < 1e-3);
    assert!((r.hi - 2.0).abs() < 0.02 && (r.lo + 2.0).abs() < 0.02);
    assert!((both.hi - 2.0).abs() < 0.02 && both.rms > l.rms && both.rms < r.rms);

    // the same pointer twice is mono
    assert!(analyse(&loud, Some(&loud), frames, 44100.0, None).channels == 1);

    // cancelled: empty
    let cancel = AtomicBool::new(true);
    assert!(analyse(&loud, None, frames, 44100.0, Some(&cancel)).levels.is_empty());
}

#[test]
fn wave_disk_cache_round_trip() {
    use wave_analysis::*;
    let v = wave_noise(0.7, 77777);
    let s = analyse(&v, None, v.len(), 44100.0, None);
    let bytes = serialise(&s);
    let back = deserialise(&bytes).expect("round trip");
    assert!(back.frames == s.frames && back.channels == s.channels && back.bucket == s.bucket && back.sample_rate == s.sample_rate);
    assert_eq!(back.levels.len(), s.levels.len());
    for l in 0..s.levels.len() {
        assert_eq!(back.levels[l], s.levels[l]);
    }
    let (a, b) = (s.query(100.0, 30000.0, 0), back.query(100.0, 30000.0, 0));
    assert!(a.hi == b.hi && a.rms == b.rms && a.high == b.high);

    // damaged files are rejected (truncated, extra bytes, other version, wrong magic)
    assert!(deserialise(&bytes[..bytes.len() - 1]).is_none());
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(deserialise(&longer).is_none());
    let mut other = bytes.clone();
    other[4] ^= 0xff;
    assert!(deserialise(&other).is_none());
    other = bytes.clone();
    other[0] ^= 0xff;
    assert!(deserialise(&other).is_none());
    assert!(deserialise(&[]).is_none());
}

// ---- AutoWarp (AlsImport175aTests) --------------------------------------------------------------------------------

fn performance(beat_at: &[f64], seconds: f64, lead: f64) -> SampleData {
    let mut s = SampleData { sample_rate: 44100.0, ..Default::default() };
    s.left = vec![0.0f32; ((seconds + lead) * 44100.0).round() as usize];
    let mut noise = 7u32;
    for (k, &b) in beat_at.iter().enumerate() {
        let at = ((b + lead) * 44100.0).round() as i64;
        let mut i = 0i64;
        while i < 3528 && at + i < s.left.len() as i64 {
            s.left[(at + i) as usize] += (if k % 4 == 0 { 0.8 } else { 0.45 } * (-(i as f64) / 530.0).exp()
                * (2.0 * std::f64::consts::PI * if k % 2 == 0 { 60.0 } else { 180.0 } * i as f64 / 44100.0).sin()) as f32;
            i += 1;
        }
        if k + 1 < beat_at.len() {
            let hat = ((0.5 * (beat_at[k] + beat_at[k + 1]) + lead) * 44100.0).round() as i64;
            let mut i = 0i64;
            while i < 882 && hat + i < s.left.len() as i64 {
                noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                s.left[(hat + i) as usize] +=
                    (0.15 * (-(i as f64) / 132.0).exp() * ((noise >> 8) as f64 / 8388608.0 - 1.0)) as f32;
                i += 1;
            }
        }
    }
    s
}

fn marker_time(m: &[WarpPoint], beat: f64) -> f64 {
    let map: ts::StretchMap = m.iter().map(|p| (p.beats, p.seconds)).collect();
    ts::stretch_map_output(&map, beat)
}

#[test]
fn als175a_auto_warp_tempo_in_names() {
    use auto_warp::bpm_in_name;
    assert_eq!(bpm_in_name("Clapping Flamenco 120 bpm.aif"), 120.0);
    assert_eq!(bpm_in_name("loop_128BPM.wav"), 128.0);
    assert_eq!(bpm_in_name("Break-87.5-bpm"), 87.5);
    assert_eq!(bpm_in_name("90bpm groove"), 90.0);
    assert_eq!(bpm_in_name("Vocal Demo Lead Takes.aif"), 0.0);
    assert_eq!(bpm_in_name("bpm only"), 0.0);
    assert_eq!(bpm_in_name("take 2 bpm"), 0.0); // out of range
}

#[test]
fn als175a_auto_warp_loops() {
    let beats: Vec<f64> = (0..8).map(|k| k as f64 * 0.5).collect();
    let named = auto_warp::analyse(&performance(&beats, 4.0, 0.0), auto_warp::Options { known_bpm: 120.0, ..Default::default() });
    assert!(named.markers.len() == 2 && !named.tracked && named.bpm == 120.0);
    assert!(named.markers[0] == wp(0.0, 0.0) && (named.markers[1].seconds - 4.0).abs() < 1e-9 && named.markers[1].beats == 8.0);
    // no name: a power of two of beats nearest the song's tempo (4.2 s at a 120 bpm song: 8 beats, 114.29 bpm)
    let odd = performance(&beats, 4.2, 0.0);
    let unnamed = auto_warp::analyse(&odd, auto_warp::Options { song_bpm: 120.0, ..Default::default() });
    assert!((unnamed.bpm - 8.0 * 60.0 / 4.2).abs() < 1e-6);
    assert!(unnamed.markers.len() == 2 && unnamed.markers.last().unwrap().beats == 8.0);
}

#[test]
fn als175a_auto_warp_follows_a_drifting_performance() {
    // 70 s that speed up from 118 to 124 bpm, after 1 s of silence
    let mut beats = Vec::new();
    let mut t = 0.0;
    while t < 70.0 {
        beats.push(t);
        t += 60.0 / (118.0 + 6.0 * t / 70.0);
    }
    let s = performance(&beats, 70.5, 1.0);
    let r = auto_warp::analyse(&s, auto_warp::Options::default());
    assert!(r.tracked && r.markers.len() > 20);
    assert!((r.first_beat - 1.0).abs() < 0.01);
    if r.markers.len() < 2 {
        return;
    }
    let last = r.markers.last().unwrap().beats;
    let mut err: Vec<f64> = Vec::new();
    for (k, &b) in beats.iter().enumerate() {
        if k as f64 > last {
            break;
        }
        err.push((marker_time(&r.markers, k as f64) - (b + 1.0)).abs());
    }
    err.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert!(err.len() > 100);
    assert!(err[err.len() / 2] < 0.005);
    assert!(err[err.len() * 95 / 100] < 0.015);
}

// ---- ClipWarp (AudioEdit190stTests) -------------------------------------------------------------------------------

#[test]
fn audioedit190st_stretch_marker_clip_edits() {
    use clip_warp::*;
    let mut song = Song::default();
    song.bpm = 128.0;
    let mut ch = ChannelDef::default();
    ch.instrument = InstrumentKind::AudioClip;
    ch.sample_path = "loop.wav".into();
    song.channels.push(ch);
    let c = Clip { kind: ClipKind::Audio, channel: 0, length: 8 * PPQ, ..Default::default() };
    song.playlist.push(c.clone());
    let seconds = 4.0;
    // Edit stretch markers: start and end at its timing, nothing moves
    assert!(begin_edit(&mut song, 0, seconds));
    {
        let s = &song.channels[0].sampler;
        assert!(s.keep_pitch && s.warp.len() == 2 && ((s.stretch_beats as f64) - seconds * 128.0 / 60.0).abs() < 1e-5);
        assert_eq!(((seconds * 44100.0 * ((s.stretch_beats as f64) * 60.0 / 128.0 / seconds)).round()) as i64, (seconds * 44100.0) as i64);
        assert_eq!(warp_edit::editable_markers(s, seconds).len(), 2);
    }
    // a marker at 1 s on the beat it plays, then moved to beat 2: both sides change speed
    assert_eq!(add_marker(&mut song, 0, 1.0, seconds), 1);
    assert!(move_marker(&mut song, 0, 1, 2.0, seconds));
    let m = warp_edit::editable_markers(&song.channels[0].sampler, seconds);
    assert!(m.len() == 3 && (m[1].beats - 2.0).abs() < 1e-6);
    let sp = speeds(&m, 128.0, 1.0);
    assert!(sp.len() == 2 && sp[0] > 1.0 && sp[1] < 1.0);
    // Shift + drag: the audio under the marker slides to 1.25 s, the marker stays on beat 2
    assert!(slide_marker(&mut song, 0, 1, 1.25, seconds));
    let m = warp_edit::editable_markers(&song.channels[0].sampler, seconds);
    assert!(m.len() == 3 && (m[1].seconds - 1.25).abs() < 1e-9 && (m[1].beats - 2.0).abs() < 1e-6);
    // a flag's menu: remove it; the end marker can't be removed; Remove all: one speed again
    assert!(remove_marker(&mut song, 0, 1, seconds) && warp_edit::editable_markers(&song.channels[0].sampler, seconds).len() == 2);
    assert!(!remove_marker(&mut song, 0, 1, seconds));
    assert!(remove_all(&mut song, 0) && song.channels[0].sampler.warp.is_empty() && song.channels[0].sampler.keep_pitch);
    assert!(!remove_all(&mut song, 0));
    // a shared channel: the edited clip gets its own
    song.playlist.push(c);
    assert!(begin_edit(&mut song, 1, seconds) && song.playlist[1].channel != song.playlist[0].channel);
}

// ---- ALS import / export round trip (WarpModes190fmTests, the part lynx-formats carries) ---------------------------

#[test]
fn als_import_export_round_trip_keeps_the_session() {
    use lynx_formats::als_export::export_als;
    use lynx_formats::als_import::import_als;
    use lynx_formats::gzip;
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" MinorVersion="12.0_12117" Creator="test">
 <LiveSet>
  <Tracks>
   <MidiTrack Id="1">
    <Name><UserName Value="Synth"/></Name>
    <DeviceChain>
     <DeviceChain><Devices><Operator><UserName Value="Bass"/></Operator></Devices></DeviceChain>
     <Mixer><Volume><Manual Value="0.6"/></Volume><Pan><Manual Value="0.5"/></Pan><Speaker><Manual Value="true"/></Speaker></Mixer>
     <MainSequencer><ClipTimeable><ArrangerAutomation><Events>
      <MidiClip><Name Value="Clip"/><CurrentStart Value="0"/><CurrentEnd Value="4"/>
       <Loop><LoopStart Value="0"/><LoopEnd Value="4"/><LoopOn Value="true"/><OutMarker Value="4"/></Loop>
       <Notes><KeyTracks><KeyTrack><MidiKey Value="36"/><Notes>
        <MidiNoteEvent Time="0" Duration="1" Velocity="100" OffVelocity="64"/>
       </Notes></KeyTrack></KeyTracks></Notes>
      </MidiClip>
     </Events></ArrangerAutomation></ClipTimeable></MainSequencer>
    </DeviceChain>
   </MidiTrack>
   <AudioTrack Id="2">
    <Name><UserName Value="Audio"/></Name>
    <DeviceChain>
     <DeviceChain><Devices/></DeviceChain>
     <MainSequencer><Sample><ArrangerAutomation><Events>
      <AudioClip><CurrentStart Value="4"/><CurrentEnd Value="8"/>
       <SampleRef><FileRef><Path Value="/tmp/x.wav"/><DefaultSampleRate Value="44100"/></FileRef></SampleRef>
      </AudioClip>
     </Events></ArrangerAutomation></Sample></MainSequencer>
    </DeviceChain>
   </AudioTrack>
  </Tracks>
  <MainTrack><DeviceChain>
   <Mixer><Tempo><Manual Value="128"/></Tempo><TimeSignature><Manual Value="200"/></TimeSignature></Mixer>
  </DeviceChain></MainTrack>
  <Locators><Locators><Locator><Time Value="8"/><Name Value="Chorus"/></Locator></Locators></Locators>
  <Transport><LoopStart Value="0"/><LoopLength Value="8"/><LoopOn Value="true"/></Transport>
 </LiveSet>
</Ableton>"#;
    let (song, _report) = import_als(&gzip::compress_stored(xml.as_bytes())).expect("import");
    assert_eq!(song.info.bpm, 128.0);
    assert_eq!(song.tracks.len(), 2);
    assert_eq!(song.clips.len(), 2);
    assert_eq!(song.markers.len(), 1);

    let bytes = export_als(&song);
    let (back, _report) = import_als(&bytes).expect("export parses");
    assert_eq!(back.info.bpm, song.info.bpm);
    assert_eq!(back.info.numerator, song.info.numerator);
    assert_eq!(back.tracks.len(), song.tracks.len());
    assert_eq!(back.clips.len(), song.clips.len());
    assert_eq!(back.markers.len(), song.markers.len());
    assert_eq!(back.channels.len(), song.channels.len());
}

// ---- rendered audio: WarpLive190gx (Beats' fill laws) --------------------------------------------------------------

fn warp190gx_pieces() -> SampleData {
    let rate = 44100.0;
    let (piece, lead) = (22050i64, 4410i64);
    let mut input = SampleData { sample_rate: rate, ..Default::default() };
    input.left = vec![0.0f32; (lead + 4 * piece) as usize];
    for k in 0..4i64 {
        for i in 0..piece {
            input.left[(lead + k * piece + i) as usize] = (0.8
                * (-3.0 * i as f64 / piece as f64).exp()
                * (2.0 * std::f64::consts::PI * 330.0 * i as f64 / rate).sin()) as f32;
        }
    }
    input.right = input.left.clone();
    input
}

#[test]
fn warp190gx_transient_envelope_law() {
    use ts::beats_envelope_gain;
    let sr = 48000.0;
    // unity up to the piece's own end, and with the knob at 100
    assert!(beats_envelope_gain(0.0, 0, sr) == 1.0 && beats_envelope_gain(0.0, -100, sr) == 1.0);
    assert!(beats_envelope_gain(100.0, 48000, sr) == 1.0);
    // Live's slopes: 0 → 0.5604 dB/ms, 50 → 0.0886 dB/ms
    let db_per_ms = |e: f32| -20.0 * (beats_envelope_gain(e, 4800, sr) as f64).log10() / 100.0;
    assert!((db_per_ms(0.0) - 0.5604).abs() < 0.002);
    assert!((db_per_ms(50.0) - 0.0886).abs() < 0.0005);
    // monotonic in the knob, any rate
    assert!(beats_envelope_gain(25.0, 4800, sr) > beats_envelope_gain(0.0, 4800, sr));
    assert!(beats_envelope_gain(75.0, 4800, sr) > beats_envelope_gain(50.0, 4800, sr));
    assert!((beats_envelope_gain(0.0, 441, 44100.0) - beats_envelope_gain(0.0, 480, 48000.0)).abs() < 1e-6);
}

#[test]
fn warp190gx_beats_fill_laws() {
    let input = warp190gx_pieces();
    let attacks = ts::beats_cuts(&input.left, input.sample_rate, true);
    assert_eq!(attacks.len(), 4);
    if attacks.len() != 4 {
        return;
    }
    let sr = input.sample_rate;
    let (a, length) = (attacks[1], attacks[2] - attacks[1]);
    let o0 = (a as f64 * 1.5).round() as i64;
    let turn = length - (sr * ts::BEATS_TURN_SECONDS).round() as i64;
    let mid = turn / 2;
    let mut off = StretchOptions::default();
    off.modes.beats_loop = 0;
    let mut fwd = StretchOptions::default();
    fwd.modes.beats_loop = 1;
    let mut env = StretchOptions::default();
    env.modes.beats_envelope = 0.0;
    let def = StretchOptions::default();
    let back_forth = ts::time_stretch(&input, 1.5, StretchMethod::Beats, 0.0, &def).unwrap();
    let silent = ts::time_stretch(&input, 1.5, StretchMethod::Beats, 0.0, &off).unwrap();
    let forward = ts::time_stretch(&input, 1.5, StretchMethod::Beats, 0.0, &fwd).unwrap();
    let faded = ts::time_stretch(&input, 1.5, StretchMethod::Beats, 0.0, &env).unwrap();
    let at = |s: &SampleData, i: i64| s.left[i as usize] as f64;
    let src = |i: i64| input.left[i as usize] as f64;
    let mut err = 0.0f64;
    // Back-and-forth: straight up to the turn, then the reading mirrors there
    for m in 0..4000 {
        err = err.max((at(&back_forth, o0 + turn + m) - src(a + turn - 1 - m)).abs());
    }
    assert!(err < 1e-6);
    err = 0.0;
    for i in (2000..turn).step_by(7) {
        err = err.max((at(&back_forth, o0 + i) - src(a + i)).abs());
    }
    assert!(err < 1e-6);
    // Forward: after a 5 ms crossfade the second half again from its middle
    let xf = (sr * 0.005).round() as i64;
    err = 0.0;
    for m in xf..4000 {
        err = err.max((at(&forward, o0 + turn + m) - src(a + mid + m)).abs());
    }
    assert!(err < 1e-6);
    // Loop Off: a linear fade over the piece's last 10 ms, silence from its end to the next piece
    let fade_off = (sr * 0.010).round() as i64;
    err = 0.0;
    for i in length - fade_off..length {
        err = err.max((at(&silent, o0 + i) - src(a + i) * (length - i) as f64 / fade_off as f64).abs());
    }
    assert!(err < 1e-6);
    let next = (attacks[2] as f64 * 1.5).round() as i64;
    let mut gap = 0.0;
    for i in o0 + length..next {
        gap += at(&silent, i) * at(&silent, i);
    }
    assert_eq!(gap, 0.0);
    err = 0.0;
    for i in 0..200 {
        err = err.max((at(&silent, next + i) - src(attacks[2] + i)).abs());
    }
    assert!(err < 1e-6);
    // Transient Envelope 0: unchanged up to the piece's end, then Live's 15.5 ms decay on the fill
    err = 0.0;
    let mut i = (sr * 0.016).round() as i64;
    while i < length {
        err = err.max((at(&faded, o0 + i) - at(&back_forth, o0 + i)).abs());
        i += 3;
    }
    assert!(err < 1e-6);
    let after = (sr * 0.010).round() as i64; // 10 ms into the fill: −5.6 dB
    let ratio = at(&faded, o0 + length + after) / at(&back_forth, o0 + length + after);
    assert!((20.0 * ratio.abs().log10() + 5.604).abs() < 0.05);
}

#[test]
fn warp190gx_grid_pieces_turn_at_their_end() {
    // Preserve 1/2 (grid cuts): Live fills from the piece's very end (no turn before it)
    let input = warp190gx_pieces();
    let mut half = StretchOptions::default();
    half.modes.beats_preserve = 1;
    half.source_beats = input.frames() as f64 / 44100.0 * 2.0;
    let slow = ts::time_stretch(&input, 1.5, StretchMethod::Beats, 0.0, &half).unwrap();
    let to_source = |y: f64| y * input.frames() as f64 / slow.frames() as f64;
    let grid = ts::grid_cuts(input.frames(), slow.frames(), half.source_beats, 2.0, &to_source);
    assert!(grid.len() >= 2);
    if grid.len() < 2 {
        return;
    }
    let (a, length) = (grid[0], grid[1] - grid[0]);
    let o0 = (a as f64 * slow.frames() as f64 / input.frames() as f64).round() as i64;
    let mut err = 0.0f64;
    for m in 0..3000 {
        err = err.max((slow.left[(o0 + length + m) as usize] as f64 - input.left[(a + length - 1 - m) as usize] as f64).abs());
    }
    assert!(err < 0.02); // (the mirror sample by sample, within one frame's step of the tone)
}

// ---- rendered audio: Warp190ik (Complex Pro) ----------------------------------------------------------------------

fn ik_sine(hz: f64, seconds: f64, rate: f64, level: f64) -> SampleData {
    let mut d = SampleData { sample_rate: rate, ..Default::default() };
    for i in 0..(seconds * rate) as i64 {
        d.left.push((level * (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin()) as f32);
    }
    d.right = d.left.clone();
    d
}

fn ik_vowel(seconds: f64, rate: f64) -> SampleData {
    let mut d = SampleData { sample_rate: rate, ..Default::default() };
    let envelope = |f: f64| 1.0 / (1.0 + ((f - 700.0) / 60.0).powi(2)) + 0.5 / (1.0 + ((f - 1200.0) / 70.0).powi(2)) + 0.01;
    for i in 0..(seconds * rate) as i64 {
        let mut v = 0.0;
        let mut k = 1;
        while (k as f64) * 200.0 < 5000.0 {
            v += envelope(k as f64 * 200.0) * (2.0 * std::f64::consts::PI * 200.0 * k as f64 * i as f64 / rate).sin();
            k += 1;
        }
        d.left.push((0.2 * v) as f32);
    }
    d.right = d.left.clone();
    d
}

fn ik_pro(formants: f32, envelope: f32) -> StretchOptions {
    let mut o = StretchOptions::default();
    o.modes.complex_pro = true;
    o.modes.pro_formants = formants;
    o.modes.pro_envelope = envelope;
    o
}

fn ik_frequency(x: &[f32], from: i64, to: i64, rate: f64) -> f64 {
    let (mut first, mut last, mut crossings) = (-1.0f64, -1.0f64, 0);
    for i in from + 1..to {
        if x[(i - 1) as usize] < 0.0 && x[i as usize] >= 0.0 {
            let t = (i - 1) as f64 + x[(i - 1) as usize] as f64 / (x[(i - 1) as usize] - x[i as usize]) as f64;
            if first < 0.0 {
                first = t;
            }
            last = t;
            crossings += 1;
        }
    }
    if crossings > 1 { (crossings - 1) as f64 * rate / (last - first) } else { 0.0 }
}

fn ik_cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

fn ik_roughness(x: &[f32], from: i64, to: i64, hz: f64, rate: f64, level: f64) -> f64 {
    let mut worst = 0.0f64;
    for i in from + 1..to {
        worst = worst.max((x[i as usize] - x[(i - 1) as usize]).abs() as f64);
    }
    worst / (level * 2.0 * std::f64::consts::PI * hz / rate)
}

fn ik_centroid(x: &[f32], from: i64, n: i64, f0: f64, rate: f64) -> f64 {
    let (mut num, mut den) = (0.0f64, 0.0f64);
    let mut k = 1;
    while (k as f64) * f0 < 5000.0 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for i in 0..n {
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
            let ph = 2.0 * std::f64::consts::PI * k as f64 * f0 * i as f64 / rate;
            re += w * x[(from + i) as usize] as f64 * ph.cos();
            im += w * x[(from + i) as usize] as f64 * ph.sin();
        }
        let p = re * re + im * im;
        num += k as f64 * f0 * p;
        den += p;
        k += 1;
    }
    if den > 0.0 { num / den } else { 0.0 }
}

#[test]
fn warp190ik_complex_pro_length_pitch_and_no_clicks() {
    for rate in [44100.0, 48000.0] {
        for ratio in [0.8, 1.0, 1.5] {
            for st in [-5.0, 7.0] {
                let input = ik_sine(330.0, 2.0, rate, 0.5);
                let out = ts::time_stretch(&input, ratio, StretchMethod::Complex, st, &ik_pro(100.0, 128.0)).unwrap();
                let expected = (input.frames() as f64 * ratio).round() as i64;
                assert_eq!(out.frames(), expected);
                let n = out.frames();
                let f = ik_frequency(&out.left, n / 4, 3 * n / 4, rate);
                let want = 330.0 * 2f64.powf(st / 12.0);
                assert!(ik_cents(f, want).abs() < 3.0);
                assert!(ik_roughness(&out.left, (0.1 * rate) as i64, n - (0.1 * rate) as i64, want, rate, 0.5) < 1.6);
            }
        }
    }
}

#[test]
fn warp190ik_complex_pro_keeps_the_formants_by_the_formants_amount() {
    let input = ik_vowel(2.0, 44100.0);
    let rate = input.sample_rate;
    let (from, n) = (22050i64, 22050i64);
    let source = ik_centroid(&input.left, from, n, 200.0, rate);
    let up = 2f64.powf(7.0 / 12.0);
    let kept = ts::time_stretch(&input, 1.0, StretchMethod::Complex, 7.0, &ik_pro(100.0, 128.0)).unwrap();
    let moved = ts::time_stretch(&input, 1.0, StretchMethod::Complex, 7.0, &ik_pro(0.0, 128.0)).unwrap();
    let half = ts::time_stretch(&input, 1.0, StretchMethod::Complex, 7.0, &ik_pro(50.0, 128.0)).unwrap();
    let c_kept = ik_centroid(&kept.left, from, n, 200.0 * up, rate);
    let c_moved = ik_centroid(&moved.left, from, n, 200.0 * up, rate);
    let c_half = ik_centroid(&half.left, from, n, 200.0 * up, rate);
    assert!((c_kept / source - 1.0).abs() < 0.15); // Formants 100: the envelope stays
    assert!(c_moved / source > 1.35); // Formants 0: it moves with the pitch (×1.5)
    assert!(c_half > c_kept && c_half < c_moved); // 50: between
    // a coarse Envelope (8) keeps less of the formants than the default
    let coarse = ts::time_stretch(&input, 1.0, StretchMethod::Complex, 7.0, &ik_pro(100.0, 8.0)).unwrap();
    assert!(ik_centroid(&coarse.left, from, n, 200.0 * up, rate) > c_kept);
}

#[test]
fn warp190ik_complex_pro_is_deterministic_and_mapped() {
    let input = ik_vowel(1.5, 44100.0);
    let a = ts::time_stretch(&input, 1.3, StretchMethod::Complex, 4.0, &ik_pro(100.0, 128.0)).unwrap();
    let b = ts::time_stretch(&input, 1.3, StretchMethod::Complex, 4.0, &ik_pro(100.0, 128.0)).unwrap();
    assert!(a.left == b.left && a.right == b.right);
    // along a warp map: the map's length, and the same pitch
    let frames = input.frames() as f64;
    let map: ts::StretchMap = vec![(0.0, 0.0), (frames * 0.5, frames * 0.4), (frames, frames * 1.2)];
    let m = ts::time_stretch_mapped(&input, &map, StretchMethod::Complex, 4.0, &ik_pro(100.0, 128.0)).unwrap();
    assert_eq!(m.frames(), (frames * 1.2).round() as i64);
    let pure = ts::time_stretch_mapped(&ik_sine(330.0, 1.5, 44100.0, 0.5), &map, StretchMethod::Complex, 4.0, &ik_pro(100.0, 128.0)).unwrap();
    assert!(ik_cents(ik_frequency(&pure.left, 20000, 50000, 44100.0), 330.0 * 2f64.powf(4.0 / 12.0)).abs() < 5.0);
}

#[test]
fn warp190ik_complex_pro_classic_law_is_complex_with_the_old_real_time_pitch() {
    let input = ik_vowel(1.0, 44100.0);
    let mut classic = ik_pro(100.0, 128.0);
    classic.modes.warp_law = WarpModeSettings::WARP_LAW_CLASSIC;
    // Classic: the transposition is not rendered offline
    assert!(!ts::stretch_bakes_pitch(StretchMethod::Complex, &classic.modes));
    assert!(ts::stretch_bakes_pitch(StretchMethod::Complex, &ik_pro(100.0, 128.0).modes));
    assert!(!ts::stretch_bakes_pitch(StretchMethod::Complex, &StretchOptions::default().modes));
    assert!(ts::time_stretch(&input, 1.25, StretchMethod::Complex, 5.0, &classic).unwrap().left == ts::time_stretch(&input, 1.25, StretchMethod::Complex, 0.0, &StretchOptions::default()).unwrap().left);
    // no transposition: Complex Pro stretches as Complex
    assert!(
        ts::time_stretch(&input, 1.25, StretchMethod::Complex, 0.0, &ik_pro(100.0, 128.0)).unwrap().left
            == ts::time_stretch(&input, 1.25, StretchMethod::Complex, 0.0, &StretchOptions::default()).unwrap().left
    );
}

// ---- ClipWarp: the warp switch, auto-warp and quantize (LiveScr190dr, ClipEnv190gi, Als190ug) -------------

fn beat_loop(seconds: f64) -> SampleData {
    let mut s = SampleData { sample_rate: 44100.0, ..Default::default() };
    s.left = vec![0.0f32; (seconds * 44100.0) as usize];
    let mut t = 0.0;
    while t + 0.03 < seconds {
        for i in 0..882 {
            s.left[(t * 44100.0).round() as usize + i] = (0.7 * (-(i as f64) / 300.0).exp()
                * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / 44100.0).sin()) as f32;
        }
        t += 0.5;
    }
    s.right = s.left.clone();
    s
}

fn song_with_audio(bpm: f64, seconds: f64) -> Song {
    let mut s = Song::default();
    s.bpm = bpm;
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::AudioClip;
    c.sample_path = "loop.wav".into();
    s.channels.push(c);
    s.playlist.push(Clip {
        kind: ClipKind::Audio,
        channel: s.channels.size() as i32 - 1,
        length: (seconds * bpm / 60.0 * PPQ as f64) as i64,
        ..Default::default()
    });
    s
}

#[test]
fn live190dr_warp_switch_follows_the_tempo_and_keeps_the_region() {
    use clip_warp::{is_warped, set_warp};
    let mut s = Song::default();
    s.bpm = 120.0;
    let mut ch = ChannelDef::default();
    ch.instrument = InstrumentKind::AudioClip;
    s.channels.push(ch);
    s.channels[0].sampler.stretch_beats = 16.0; // a 4 s file warped to 16 beats
    s.channels[0].sampler.keep_pitch = true;
    s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, offset: 4 * PPQ, length: 8 * PPQ, ..Default::default() });
    assert!(is_warped(&s.channels[0].sampler));
    assert!(set_warp(&mut s, 0, false, 4.0));
    assert!(!is_warped(&s.channels[0].sampler));
    assert!(s.playlist[0].offset == 2 * PPQ && s.playlist[0].length == 4 * PPQ); // still seconds 1..3, now at its own speed
    assert!(!set_warp(&mut s, 0, false, 4.0));
    // on again, no markers: the file's length at the song tempo
    assert!(set_warp(&mut s, 0, true, 4.0));
    assert!(s.channels[0].sampler.stretch_beats == 8.0 && s.playlist[0].offset == 2 * PPQ && s.playlist[0].length == 4 * PPQ);
    // with warp markers: they stay while Warp is off and give the length back when it is on
    s.channels[0].sampler.warp = vec![wp(0.0, 0.0), wp(2.0, 6.0), wp(4.0, 10.0)];
    warp_edit::sync_length(&mut s.channels[0].sampler, 4.0);
    assert!(s.channels[0].sampler.stretch_beats == 10.0);
    assert!(set_warp(&mut s, 0, false, 4.0) && s.channels[0].sampler.warp.len() == 3 && s.channels[0].sampler.stretch_beats == 0.0);
    assert!(set_warp(&mut s, 0, true, 4.0) && s.channels[0].sampler.stretch_beats == 10.0);
    assert!(!set_warp(&mut s, 5, true, 4.0) && !set_warp(&mut s, 0, false, 0.0));
}

#[test]
fn live190dr_set_start_and_end_at_the_play_position() {
    use clip_sample::*;
    let mut c = Clip::default();
    c.offset = PPQ;
    c.length = 8 * PPQ;
    c.fade_in = 6 * PPQ;
    assert_eq!(play_position(&c, 0.0), PPQ);
    assert_eq!(play_position(&c, 0.5), 5 * PPQ);
    assert_eq!(play_position(&c, 2.0), 9 * PPQ);
    let mut start = c.clone();
    assert!(set_start_at(&mut start, 5 * PPQ));
    assert_eq!(start.offset, 5 * PPQ);
    assert_eq!(start.offset + start.length, 9 * PPQ);
    assert_eq!(start.fade_in, 4 * PPQ);
    assert!(!set_start_at(&mut start, 9 * PPQ));
    assert!(!set_start_at(&mut start, -1));
    let mut end = c.clone();
    assert!(set_end_at(&mut end, 3 * PPQ));
    assert_eq!((end.offset, end.length, end.fade_in), (PPQ, 2 * PPQ, 2 * PPQ));
    assert!(!set_end_at(&mut end, PPQ));
}

#[test]
fn live190dr_sample_title_reads_like_the_reference() {
    use clip_sample::*;
    assert_eq!(info_text("loop16.wav", 48000.0, 16, 2), "loop16.wav  48.0 kHz · 16-Bit · 2 Ch");
    assert_eq!(info_text("take.flac", 44100.0, 24, 1), "take.flac  44.1 kHz · 24-Bit · 1 Ch");
    assert_eq!(info_text("x.mp3", 44100.0, 0, 2), "x.mp3  44.1 kHz · 2 Ch");
    assert_eq!(info_text("missing.wav", 0.0, 0, 0), "missing.wav");
}

#[test]
fn live190dr2_fields_read_bars_beats_sixteenths_like_the_reference() {
    use clip_sample::*;
    use lynx_core::song::meter::Meter;
    let meter = Meter::new(4, 4);
    let bar = 4 * PPQ;
    assert_eq!(position_text(0, meter, false), "1. 1. 1");
    assert_eq!(position_text(8 * bar, meter, false), "9. 1. 1");
    assert_eq!(position_text(8 * bar, meter, true), "8. 0. 0");
    assert_eq!(position_text(bar + 2 * PPQ + PPQ / 4 * 3, meter, false), "2. 3. 4");
    assert_eq!(position_text(7 * PPQ, Meter::new(3, 4), false), "3. 2. 1"); // 3/4: a bar is three beats
    assert_eq!(parse_position("9. 1. 1", meter, false), 8 * bar);
    assert_eq!(parse_position("9.1.1", meter, false), 8 * bar);
    assert_eq!(parse_position("9", meter, false), 8 * bar);
    assert_eq!(parse_position("2. 3. 4", meter, false), bar + 2 * PPQ + PPQ / 4 * 3);
    assert_eq!(parse_position("8. 0. 0", meter, true), 8 * bar);
    assert_eq!(parse_position("0. 2", meter, true), 2 * PPQ);
    assert_eq!(parse_position("0. 1. 1", meter, false), -1);
    assert_eq!(parse_position("abc", meter, false), -1);
    assert_eq!(parse_position("", meter, false), -1);
    assert_eq!(parse_position("-1", meter, true), -1);
    // unwarped audio: seconds at the song tempo (120 BPM: one beat = 0.5 s)
    assert_eq!(seconds_text(0, 120.0), "0:00:000");
    assert_eq!(seconds_text(3 * PPQ, 120.0), "0:01:500");
    assert_eq!(seconds_text(250 * PPQ, 120.0), "2:05:000");
    assert_eq!(parse_seconds("0:01:500", 120.0), 3 * PPQ);
    assert_eq!(parse_seconds("1.5", 120.0), 3 * PPQ);
    assert_eq!(parse_seconds("01:500", 120.0), 3 * PPQ);
    assert_eq!(parse_seconds("x", 120.0), -1);
}

#[test]
fn live190dr2_position_moves_the_loop_keeping_its_length() {
    use clip_sample::*;
    let mut c = Clip::default();
    c.offset = PPQ;
    c.length = 8 * PPQ;
    assert!(set_position_at(&mut c, 4 * PPQ));
    assert_eq!((c.offset, c.length), (4 * PPQ, 8 * PPQ));
    assert!(!set_position_at(&mut c, -1));
}

#[test]
fn live190dr2_bpm_box_and_halve_double_scale_the_clip() {
    use clip_sample::*;
    use lynx_core::song::cliplauncher::{clip_at, set_clip};
    let mut s = Song::default();
    s.bpm = 120.0;
    let mut ch = ChannelDef::default();
    ch.instrument = InstrumentKind::AudioClip;
    s.channels.push(ch);
    s.channels[0].sampler.stretch_beats = 8.0; // a 4 s file read at 120 BPM
    let clip = Clip { kind: ClipKind::Audio, channel: 0, length: 8 * PPQ, ..Default::default() };
    set_clip(&mut s, 0, 0, clip);
    assert!((file_bpm(&s.channels[0].sampler, 4.0) - 120.0).abs() < 1.0e-9);
    // ÷2 (120 -> 60 BPM, the 2-bar clip becomes one bar)
    assert!(scale_warped_tempo(&mut s, 0, 0, 0, 4.0, 0.5));
    assert!((file_bpm(&s.channels[0].sampler, 4.0) - 60.0).abs() < 1.0e-9);
    assert_eq!(clip_at(s.clip_grid.as_ref().unwrap(), 0, 0).unwrap().length, 4 * PPQ);
    assert!(set_file_bpm(&mut s, 0, 0, 0, 4.0, 120.0)); // the box typed back to 120
    assert_eq!(s.channels[0].sampler.stretch_beats, 8.0);
    assert_eq!(clip_at(s.clip_grid.as_ref().unwrap(), 0, 0).unwrap().length, 8 * PPQ);
    // with warp markers: they scale, the length follows them
    s.channels[0].sampler.warp = vec![wp(0.0, 0.0), wp(2.0, 3.0), wp(4.0, 8.0)];
    assert!(scale_warped_tempo(&mut s, 0, 0, 0, 4.0, 2.0));
    assert_eq!(s.channels[0].sampler.warp[1].beats, 6.0);
    assert_eq!(s.channels[0].sampler.stretch_beats, 16.0);
    s.channels[0].sampler.stretch_beats = 0.0; // unwarped: no BPM, no ÷2
    assert_eq!(file_bpm(&s.channels[0].sampler, 4.0), 0.0);
    assert!(!scale_warped_tempo(&mut s, 0, 0, 0, 4.0, 0.5));
}

#[test]
fn live190dr2_fade_switch_sets_short_edge_fades() {
    use clip_sample::*;
    let mut c = Clip::default();
    c.length = 8 * PPQ;
    assert!(!has_edge_fades(&c));
    set_edge_fades(&mut c, true, 120.0);
    let expect = (EDGE_FADE_MS / 1000.0 * 2.0 * PPQ as f64).round() as i64;
    assert!(has_edge_fades(&c));
    assert_eq!(c.fade_in, expect.max(1));
    assert_eq!(c.fade_out, c.fade_in);
    set_edge_fades(&mut c, false, 120.0);
    assert!(!has_edge_fades(&c));
}

#[test]
fn c164p_stretch_panel_rules() {
    // tests/ClipPitch164Tests.inc (applyFlStretchPanel, src/core/FlpImport.cpp)
    let mut s = SamplerSettings::default();
    clip_sample::apply_fl_stretch_panel(&mut s, 0, 700, 0, 0.0, 2.0, 120.0); // Resample: nothing changes
    assert_eq!(s.pitch, 0.0);
    assert!(!s.keep_pitch && s.stretch_beats == 0.0);
    clip_sample::apply_fl_stretch_panel(&mut s, 0, 0, -10000, 0.0, 2.0, 120.0); // MUL x0.5: 1 s = 2 beats at 120 BPM
    assert!((s.stretch_beats - 2.0).abs() < 1e-5 && !s.keep_pitch);
    assert_eq!(s.stretch_mul, -10000);
    let mut t = SamplerSettings::default();
    t.pitch = 20.0;
    clip_sample::apply_fl_stretch_panel(&mut t, 5, 1200, 0, 0.0, 0.0, 120.0); // clamped to LYNX's ±24 semitones
    assert_eq!(t.pitch, 24.0);
    assert!(t.keep_pitch);
    assert_eq!(t.fl_stretch_mode, 5);
    assert_eq!(t.fl_stretch_pitch, 1200);
    assert_eq!(t.stretch_method, StretchMethod::General); // Auto (5)
    let mut u = SamplerSettings::default();
    clip_sample::apply_fl_stretch_panel(&mut u, -1, 0, 5000, 384.0, 2.0, 120.0); // with a TIME the MUL belongs to it (set by the caller)
    assert_eq!(u.stretch_beats, 0.0);
    assert!(u.keep_pitch);
    let mut v = SamplerSettings::default();
    clip_sample::apply_fl_stretch_panel(&mut v, -1, 0, 5000, 0.0, 0.0, 120.0); // unknown sample length: no stretch
    assert_eq!(v.stretch_beats, 0.0);
}

#[test]
fn c164p_stretch_panel_modes_and_clamps() {
    // stretchMethodForFlMode (src/core/TimeStretch.cpp): E3/E2 mono, slice/E2-transient, else general
    for (mode, method) in [(-2, StretchMethod::General), (-1, StretchMethod::General), (1, StretchMethod::General), (5, StretchMethod::General), (6, StretchMethod::General), (2, StretchMethod::Mono), (8, StretchMethod::Mono), (9, StretchMethod::Mono), (3, StretchMethod::Transients), (4, StretchMethod::Transients), (7, StretchMethod::Transients)] {
        let mut s = SamplerSettings::default();
        clip_sample::apply_fl_stretch_panel(&mut s, mode, 0, 0, 0.0, 0.0, 120.0);
        assert_eq!(s.stretch_method, method, "mode {mode}");
        assert!(s.keep_pitch && s.fl_stretch_mode == mode);
    }
    // the panel pitch clamps to ±4800 cents before it folds into the channel pitch
    let mut s = SamplerSettings::default();
    clip_sample::apply_fl_stretch_panel(&mut s, -1, 9999, 0, 0.0, 0.0, 120.0);
    assert_eq!(s.fl_stretch_pitch, 4800);
    assert_eq!(s.pitch, 24.0);
    let mut s = SamplerSettings::default();
    s.pitch = -20.0;
    clip_sample::apply_fl_stretch_panel(&mut s, -1, -9999, 0, 0.0, 0.0, 120.0);
    assert_eq!(s.fl_stretch_pitch, -4800);
    assert_eq!(s.pitch, -24.0);
    // MUL: beats use the unclamped mul, the stored mul clamps, beats clamp to 4096; no mul / bad tempo records nothing
    let mut s = SamplerSettings::default();
    clip_sample::apply_fl_stretch_panel(&mut s, 0, 0, 30000, 0.0, 2.0, 120.0); // x8: 2 s * 8 * 2 = 32 beats
    assert!((s.stretch_beats - 32.0).abs() < 1e-4);
    assert_eq!(s.stretch_mul, 20000);
    let mut s = SamplerSettings::default();
    clip_sample::apply_fl_stretch_panel(&mut s, 0, 0, 20000, 0.0, 10000.0, 120.0);
    assert_eq!(s.stretch_beats, 4096.0);
    let mut s = SamplerSettings::default();
    clip_sample::apply_fl_stretch_panel(&mut s, 0, 0, 10000, 0.0, 2.0, 0.0); // no tempo: nothing recorded
    assert_eq!(s.stretch_beats, 0.0);
    assert_eq!(s.stretch_mul, 0);
    // a mode's pitch folds on top of each call (the import applies it once per channel)
    let mut s = SamplerSettings::default();
    clip_sample::apply_fl_stretch_panel(&mut s, -1, 700, 0, 0.0, 0.0, 120.0);
    assert!((s.pitch - 7.0).abs() < 1e-6);
}

#[test]
fn c164p_fl_stretch_time_rows() {
    // tests/ClipPitch164Tests.inc's TIME rows (the channel conversion in src/core/FlpImport.cpp)
    let mut s = SamplerSettings::default();
    clip_sample::apply_fl_stretch_time(&mut s, 192.0, 0, 0, false); // TIME 1 beat, Resample
    assert!((s.stretch_beats - 1.0).abs() < 1e-6 && !s.keep_pitch);
    clip_sample::apply_fl_stretch_time(&mut s, 192.0, 0, -1, false); // TIME 1 beat, Stretch
    assert!((s.stretch_beats - 1.0).abs() < 1e-6 && s.keep_pitch);
    let mut s = SamplerSettings::default();
    clip_sample::apply_fl_stretch_time(&mut s, 192.0, 10000, 0, false); // TIME 1 beat × MUL x2
    assert!((s.stretch_beats - 2.0).abs() < 1e-6 && !s.keep_pitch && s.stretch_mul == 10000);
    clip_sample::apply_fl_stretch_time(&mut s, 384.0, -10000, -1, false); // TIME 2 beats × MUL x0.5, Stretch
    assert!((s.stretch_beats - 1.0).abs() < 1e-6 && s.keep_pitch && s.stretch_mul == -10000);
    // the stored MUL clamps; the beats use the unclamped one
    let mut s = SamplerSettings::default();
    clip_sample::apply_fl_stretch_time(&mut s, 192.0, 30000, 0, false);
    assert!((s.stretch_beats - 8.0).abs() < 1e-5 && s.stretch_mul == 20000);
    // Fruity Granulizer: TIME as the beat count, without MUL (its mode still sets keepPitch / method)
    let mut s = SamplerSettings::default();
    clip_sample::apply_fl_stretch_time(&mut s, 192.0, 10000, 2, true);
    assert!((s.stretch_beats - 1.0).abs() < 1e-6 && s.stretch_mul == 0 && s.keep_pitch);
    assert_eq!(s.stretch_method, StretchMethod::Mono);
    // no TIME: nothing recorded
    let mut s = SamplerSettings::default();
    clip_sample::apply_fl_stretch_time(&mut s, 0.0, 10000, -1, false);
    assert_eq!(s.stretch_beats, 0.0);
    assert!(!s.keep_pitch && s.stretch_mul == 0);
}

#[test]
fn clipenv190gi_auto_warp_quantize_and_a_marker() {
    use clip_warp::*;
    let mut song = Song::default();
    song.bpm = 120.0;
    let mut ch = ChannelDef::default();
    ch.instrument = InstrumentKind::AudioClip;
    ch.sample_path = "clicks.wav".into();
    song.channels.push(ch);
    song.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, length: 4 * PPQ, ..Default::default() });
    let mut clicks = SampleData { sample_rate: 48000.0, ..Default::default() };
    clicks.left = vec![0.0f32; 48000 * 4]; // 4 s, a click every 0.5 s, slightly late every other beat
    for b in 0..8i64 {
        let at = b * 24000 + if b % 2 == 1 { 1200 } else { 0 };
        for i in 0..400usize {
            clicks.left[(at + i as i64) as usize] = if i % 2 == 0 { 0.9 } else { -0.9 } * (1.0 - i as f32 / 400.0);
        }
    }
    let mut second = song.playlist[0].clone();
    second.start = PPQ * 8;
    song.playlist.push(second); // (two clips of one channel)

    let placed = auto_warp(&mut song, 1, &clicks, "clicks 120 bpm");
    assert!(placed >= 2);
    assert!(song.channels.size() == 2 && song.playlist[1].channel == 1 && song.playlist[0].channel == 0); // its own channel
    assert!(
        song.channels[1].sampler.warp.len() >= 2 && song.channels[1].sampler.keep_pitch && song.channels[0].sampler.warp.is_empty()
    );
    let quantized = quantize(&mut song, 1, &clicks, 0.25, 1.0);
    assert!(quantized > 0);
    // one-tempo markers: none "played", but the Playlist shows and edits them
    let mut straight = SamplerSettings::default();
    warp_edit::ensure_markers(&mut straight, 4.0, 120.0);
    assert!(warp_edit::played_markers(&straight, 4.0).is_empty() && warp_edit::editable_markers(&straight, 4.0).len() == 2);
    assert!(warp_edit::editable_markers(&SamplerSettings::default(), 4.0).is_empty());
    let before = song.channels[1].sampler.warp.len();
    let added = add_marker(&mut song, 1, 0.73, 4.0);
    assert!(added > 0 && song.channels[1].sampler.warp.len() == before + 1);
    // nothing to read a tempo from (a file of 8 frames): nothing changed
    let silence = SampleData { sample_rate: 48000.0, left: vec![0.0; 8], ..Default::default() };
    assert_eq!(auto_warp(&mut song, 0, &silence, "x"), 0);
}

#[test]
fn als190ug_dropped_loop_follows_the_tempo() {
    use clip_warp::*;
    use lynx_core::layoutstyle::Style;
    assert!(drop_auto_warp_clip_launch() && !drop_auto_warp_pattern());
    assert!(drop_auto_warps(Style::ClipLaunch));
    assert!(!drop_auto_warps(Style::Pattern));
    assert!(!drop_auto_warps(Style::Simple));
    // a 4-second 120 BPM loop dropped in a 100 BPM project: 8 beats, and its clip lasts 8 beats
    let loop_ = beat_loop(4.0);
    let mut s = song_with_audio(100.0, 4.0);
    assert!(auto_warp_dropped(&mut s, 0, &loop_, "drum loop"));
    assert!((s.channels[0].sampler.stretch_beats - 8.0).abs() < 0.05);
    assert!(s.channels[0].sampler.keep_pitch);
    assert!(((s.playlist[0].length as f64) - 8.0 * PPQ as f64).abs() < 0.05 * PPQ as f64);
    // a tempo in the name wins
    let mut named = song_with_audio(100.0, 4.0);
    assert!(auto_warp_dropped(&mut named, 0, &loop_, "loop 90 bpm"));
    assert!((named.channels[0].sampler.stretch_beats - 6.0).abs() < 0.05);
    // a one-shot (under 2 s, no tempo in its name) keeps its own speed
    let mut shot = song_with_audio(100.0, 0.6);
    assert!(!auto_warp_dropped(&mut shot, 0, &beat_loop(0.6), "kick"));
    assert!(shot.channels[0].sampler.stretch_beats == 0.0);

    // the attacks of a click file are found (Insert warp markers / Quantize audio)
    assert!(!attacks(&loop_).is_empty());
}

// ---- rendered audio: Warp190ik Texture (an efficient DFT for the pitch readouts) ------------------------------------

// Power of x[from, to) at hz (Hann window, every other sample, as the C++ helper): the phase is a rotating phasor,
// renormalised every 1024 steps, so the inner loop has no trigonometry.
fn ik_power(x: &[f32], window: &[f64], from: i64, rate: f64, hz: f64) -> f64 {
    let n = window.len();
    let step = 2.0 * std::f64::consts::PI * hz * 2.0 / rate; // two samples per iteration
    let (sw, cw) = (step.sin(), step.cos());
    let (mut c, mut s) = (1.0f64, 0.0f64);
    let (mut re, mut im) = (0.0f64, 0.0f64);
    let mut i = 0usize;
    while i < n {
        if i % 2048 == 0 {
            let phase = 2.0 * std::f64::consts::PI * hz * i as f64 / rate;
            c = phase.cos();
            s = phase.sin();
        }
        let v = window[i] * x[(from + i as i64) as usize] as f64;
        re += v * c;
        im -= v * s;
        let nc = c * cw - s * sw;
        let ns = s * cw + c * sw;
        c = nc;
        s = ns;
        i += 2;
    }
    re * re + im * im
}

fn ik_window(n: usize) -> Vec<f64> {
    (0..n).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()).collect()
}

fn ik_mean_frequency(x: &[f32], from: i64, to: i64, rate: f64, lo: f64, hi: f64) -> f64 {
    let window = ik_window((to - from) as usize);
    let (mut num, mut den) = (0.0f64, 0.0f64);
    let mut f = lo;
    while f <= hi {
        let p = ik_power(x, &window, from, rate, f);
        num += f * p;
        den += p;
        f += 0.25;
    }
    if den > 0.0 { num / den } else { 0.0 }
}

fn ik_peak_frequency(x: &[f32], from: i64, to: i64, rate: f64, lo: f64, hi: f64) -> f64 {
    let window = ik_window((to - from) as usize);
    let (mut best, mut best_p) = (lo, -1.0f64);
    let mut f = lo;
    while f <= hi {
        let p = ik_power(x, &window, from, rate, f);
        if p > best_p {
            best_p = p;
            best = f;
        }
        f += 0.05;
    }
    best
}

fn ik_texture(grain: f32, flux: f32) -> StretchOptions {
    let mut o = StretchOptions::default();
    o.modes.texture_grain = grain;
    o.modes.texture_flux = flux;
    o
}

#[test]
fn warp190ik_texture_grains_flux_and_determinism() {
    use lynx_engine::warp_engines::{texture_flux_spread_ms, texture_grain_period_ms};
    for rate in [44100.0, 48000.0] {
        // at the source's speed with no flux the grains read where they play: the source back, its level raised by the
        // two sine windows' sum (1 … √2, as Live's renders: power kept for uncorrelated grains)
        let input = ik_sine(440.0, 1.0, rate, 0.5);
        let same = ts::time_stretch(&input, 1.0, StretchMethod::Texture, 0.0, &ik_texture(65.0, 0.0)).unwrap();
        assert_eq!(same.frames(), input.frames());
        let mut worst = 0.0f64;
        let period = 0.065 * rate;
        let mut i = period as i64;
        while (i as f64) < input.left.len() as f64 - period {
            let u = (i as f64 % period) / (2.0 * period); // (where the later of the two grains is)
            let gain = (std::f64::consts::PI * u).sin() + (std::f64::consts::PI * u).cos();
            worst = worst.max((same.left[i as usize] as f64 - gain * input.left[i as usize] as f64).abs());
            i += 1;
        }
        assert!(worst < 1e-3);
        for ratio in [0.5, 1.5] {
            for grain in [10.0f32, 65.0, 263.0] {
                let out = ts::time_stretch(&input, ratio, StretchMethod::Texture, 0.0, &ik_texture(grain, 50.0)).unwrap();
                let n = out.frames();
                assert_eq!(n, (input.frames() as f64 * ratio).round() as i64);
                // the pitch stays (short grains add their own buzz: the pitch is read on the longer ones)
                if grain >= 65.0 {
                    assert!(ik_cents(ik_mean_frequency(&out.left, n / 4, 3 * n / 4, rate, 380.0, 500.0), 440.0).abs() < 20.0);
                }
                assert!(ik_roughness(&out.left, 0, n, 440.0, rate, 0.5) < 1.6);
                let again = ts::time_stretch(&input, ratio, StretchMethod::Texture, 0.0, &ik_texture(grain, 50.0)).unwrap();
                assert!(again.left == out.left);
            }
        }
    }
    // a transposition resamples each grain: the pitch moves, the length stays
    let input = ik_sine(440.0, 1.0, 44100.0, 0.5);
    let up = ts::time_stretch(&input, 1.25, StretchMethod::Texture, 7.0, &ik_texture(65.0, 0.0)).unwrap();
    let n = up.frames();
    assert_eq!(n, (input.frames() as f64 * 1.25).round() as i64);
    assert!(ik_cents(ik_peak_frequency(&up.left, n / 4, 3 * n / 4, 44100.0, 640.0, 680.0), 440.0 * 2f64.powf(7.0 / 12.0)).abs() < 4.0);
    assert!(ts::stretch_bakes_pitch(StretchMethod::Texture, &ik_texture(65.0, 25.0).modes));
    // Flux scatters the grains (another render), Grain Size changes them
    let vowel = ik_vowel(1.0, 44100.0);
    let f0 = ts::time_stretch(&vowel, 1.5, StretchMethod::Texture, 0.0, &ik_texture(65.0, 0.0)).unwrap();
    let f100 = ts::time_stretch(&vowel, 1.5, StretchMethod::Texture, 0.0, &ik_texture(65.0, 100.0)).unwrap();
    let g30 = ts::time_stretch(&vowel, 1.5, StretchMethod::Texture, 0.0, &ik_texture(30.0, 0.0)).unwrap();
    assert!(f0.left != f100.left && f0.left != g30.left);
    assert!((texture_grain_period_ms(65.0) - 65.0).abs() < 1e-9 && texture_flux_spread_ms(65.0, 0.0) == 0.0);
}

#[test]
fn warp190ik_texture_classic_law_is_the_spectral_stretch_as_before() {
    // tests/Warp190ikTests.inc. The C++ compares against stretchdetail::stretchWith (private there too in
    // spirit); here the same law is pinned through the public draws it implies: under the Classic law the
    // render is the spectral stretch at presetFor(texture, modes) — grain scales the preset, flux plays no
    // part — while the Measured law takes the granular engine instead.
    let input = ik_vowel(1.0, 44100.0);
    let mut classic = ik_texture(80.0, 60.0);
    classic.modes.warp_law = WarpModeSettings::WARP_LAW_CLASSIC;
    // presetFor(texture, classic.modes): the 80 ms grain scales block and interval alike (190fm's preset)
    let preset = ts::preset_for_modes(StretchMethod::Texture, &classic.modes);
    let block: f64 = (0.06f64 * 80.0 / 65.0).clamp(0.010, 0.250);
    assert!((preset.block_seconds - block).abs() < 1e-12);
    assert!((preset.interval_seconds - 0.01 * block / 0.06).abs() < 1e-12);
    let out = ts::time_stretch(&input, 1.3, StretchMethod::Texture, 0.0, &classic).unwrap();
    assert_eq!(out.frames(), (input.frames() as f64 * 1.3).round() as i64);
    let mut no_flux = ik_texture(80.0, 0.0);
    no_flux.modes.warp_law = WarpModeSettings::WARP_LAW_CLASSIC;
    assert_eq!(ts::time_stretch(&input, 1.3, StretchMethod::Texture, 0.0, &no_flux).unwrap().left, out.left); // flux is silent under Classic
    let measured = ik_texture(80.0, 60.0); // (the default Measured law takes the granular engine)
    assert_ne!(ts::time_stretch(&input, 1.3, StretchMethod::Texture, 0.0, &measured).unwrap().left, out.left);
    // keys: the Classic law keeps 190fm's, the Measured one keys grain and flux; Complex Pro its Formants / Envelope
    let mut old_default = StretchOptions::default();
    old_default.modes.warp_law = WarpModeSettings::WARP_LAW_CLASSIC;
    assert_eq!(ts::stretch_options_key(&old_default, StretchMethod::Texture), "");
    assert_eq!(ts::stretch_options_key(&StretchOptions::default(), StretchMethod::Texture), "|gx65f25");
    assert_eq!(ts::stretch_options_key(&ik_pro(30.0, 64.0), StretchMethod::Complex), "|pro30,64");
    assert_eq!(ts::stretch_options_key(&StretchOptions::default(), StretchMethod::Complex), "");
}

// ---- ALS warp-mode extension (WarpModes190fmTests' warp190fm_als_round_trip) ---------------------------------------

#[test]
fn warpmode_als_extension_round_trips() {
    use crate::als_warp_modes::{read, write};
    use lynx_formats::als_export::export_als;
    use lynx_formats::als_import::import_als;
    use lynx_formats::gzip;
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" MinorVersion="12.0_12117" Creator="test">
 <LiveSet>
  <Tracks>
   <AudioTrack Id="2">
    <Name><UserName Value="Audio"/></Name>
    <DeviceChain>
     <DeviceChain><Devices/></DeviceChain>
     <MainSequencer><Sample><ArrangerAutomation><Events>
      <AudioClip Id="0"><CurrentStart Value="0"/><CurrentEnd Value="8"/>
       <WarpMode Value="6" /><GranularityTones Value="12" /><GranularityTexture Value="80" />
       <FluctuationTexture Value="60" /><TransientResolution Value="3" /><TransientLoopMode Value="1" />
       <TransientEnvelope Value="40" /><ComplexProFormants Value="30" /><ComplexProEnvelope Value="64" />
        <PitchCoarse Value="2" /><PitchFine Value="25" />
       <SampleRef><FileRef><Path Value="/tmp/x.wav"/><DefaultSampleRate Value="44100"/></FileRef></SampleRef>
      </AudioClip>
     </Events></ArrangerAutomation></Sample></MainSequencer>
    </DeviceChain>
   </AudioTrack>
  </Tracks>
  <MainTrack><DeviceChain><Mixer><Tempo><Manual Value="128"/></Tempo><TimeSignature><Manual Value="200"/></TimeSignature></Mixer></DeviceChain></MainTrack>
 </LiveSet>
</Ableton>"#;
    let fields = read(xml);
    assert_eq!(fields.len(), 1);
    let (path, f) = &fields[0];
    assert_eq!(path, "/tmp/x.wav");
    assert!(f.warp_mode == 6 && f.settings.complex_pro);
    assert!(f.settings.beats_preserve == 3 && f.settings.beats_loop == 1 && f.settings.beats_envelope == 40.0);
    assert!(f.settings.tones_grain == 12.0 && f.settings.texture_grain == 80.0 && f.settings.texture_flux == 60.0);
    assert!(f.settings.pro_formants == 30.0 && f.settings.pro_envelope == 64.0);
    assert!(f.pitch_coarse == 2.0 && f.pitch_fine == 25.0);

    // lynx-formats imports and exports the session, but drops the warp-mode fields: the extension writes them back
    let (song, _report) = import_als(&gzip::compress_stored(xml.as_bytes())).expect("import");
    let exported = export_als(&song);
    let text = String::from_utf8(lynx_formats::als::decode(&exported).unwrap()).unwrap();
    assert!(!text.contains("GranularityTones") && !text.contains("ComplexProFormants"));
    let injected = write(&text, &fields);
    assert_eq!(read(&injected), fields);
}

#[test]
fn als_extension_round_trips_every_field_on_every_clip() {
    use crate::als_warp_modes::{WarpModeFields, apply, read, write};
    // three clips: a Complex Pro with every field fractional/distinct, a Beats clip with most fields omitted
    // (Live's defaults), and a Texture clip keyed by its relative path
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" MinorVersion="12.0_12117" Creator="test">
 <LiveSet><Tracks>
  <AudioTrack Id="2"><DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>
   <AudioClip Id="0"><CurrentStart Value="0"/><CurrentEnd Value="8"/>
    <WarpMode Value="6" /><GranularityTones Value="12.5" /><GranularityTexture Value="80.5" />
    <FluctuationTexture Value="60.25" /><TransientResolution Value="3" /><TransientLoopMode Value="1" />
    <TransientEnvelope Value="47.5" /><ComplexProFormants Value="30.5" /><ComplexProEnvelope Value="64.5" />
    <PitchCoarse Value="-3" /><PitchFine Value="25" />
    <SampleRef><FileRef><Path Value="/tmp/a.wav"/></FileRef></SampleRef>
   </AudioClip>
   <AudioClip Id="1"><CurrentStart Value="8"/><CurrentEnd Value="16"/>
    <WarpMode Value="0" /><TransientResolution Value="2" /><PitchCoarse Value="4" />
    <SampleRef><FileRef><Path Value="/tmp/b.wav"/></FileRef></SampleRef>
   </AudioClip>
   <AudioClip Id="2"><CurrentStart Value="16"/><CurrentEnd Value="24"/>
    <WarpMode Value="2" /><GranularityTexture Value="120" /><FluctuationTexture Value="10" />
    <SampleRef><FileRef><RelativePath Value="rel/c.wav"/></FileRef></SampleRef>
   </AudioClip>
  </Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain></AudioTrack>
 </Tracks></LiveSet>
</Ableton>"#;
    let d = WarpModeSettings::default();
    let expected: Vec<(String, WarpModeFields)> = vec![
        ("/tmp/a.wav".into(), WarpModeFields {
            warp_mode: 6,
            settings: WarpModeSettings {
                beats_preserve: 3, beats_loop: 1, beats_envelope: 47.5, tones_grain: 12.5,
                texture_grain: 80.5, texture_flux: 60.25, pro_formants: 30.5, pro_envelope: 64.5,
                complex_pro: true, ..d.clone()
            },
            pitch_coarse: -3.0, pitch_fine: 25.0,
        }),
        ("/tmp/b.wav".into(), WarpModeFields {
            warp_mode: 0,
            settings: WarpModeSettings { beats_preserve: 2, ..d.clone() },
            pitch_coarse: 4.0, pitch_fine: 0.0,
        }),
        ("rel/c.wav".into(), WarpModeFields {
            warp_mode: 2,
            settings: WarpModeSettings { texture_grain: 120.0, texture_flux: 10.0, ..d },
            pitch_coarse: 0.0, pitch_fine: 0.0,
        }),
    ];
    let fields = read(xml);
    assert_eq!(fields, expected);
    // write back over the same XML (tags duplicated) and over a fields-less export shape: both read back identical
    assert_eq!(read(&write(xml, &fields)), fields);
    let stripped: String = ["GranularityTones", "GranularityTexture", "FluctuationTexture", "TransientResolution",
        "TransientLoopMode", "TransientEnvelope", "ComplexProFormants", "ComplexProEnvelope", "WarpMode",
        "PitchCoarse", "PitchFine"]
        .iter()
        .fold(xml.to_string(), |acc, tag| {
            // drop each `<Tag Value="..." />` element (the tags above are all written self-closing in this XML)
            let mut out = String::with_capacity(acc.len());
            let mut rest = acc.as_str();
            while let Some(at) = rest.find(&format!("<{tag} ")) {
                let (before, from) = rest.split_at(at);
                out.push_str(before);
                match from.find("/>") {
                    Some(end) => rest = &from[end + 2..],
                    None => { out.push_str(from); rest = ""; break; }
                }
            }
            out.push_str(rest);
            out
        });
    assert_eq!(read(&write(&stripped, &fields)), fields);
    // a clip whose path is not in the list is left alone
    let only_a = &fields[..1];
    let partial = read(&write(&stripped, only_a));
    assert_eq!(partial[0].1, fields[0].1);
    assert_eq!(partial[1].1, WarpModeFields { warp_mode: 0, settings: WarpModeSettings::default(), pitch_coarse: 0.0, pitch_fine: 0.0 });
    assert_eq!(partial[2].1, WarpModeFields { warp_mode: 0, settings: WarpModeSettings::default(), pitch_coarse: 0.0, pitch_fine: 0.0 });

    // apply(): Complex Pro bakes the transposition (coarse + fine/100), Beats too; Complex/Re-Pitch leave it on the clip
    let mut s = SamplerSettings::default();
    assert_eq!(apply(&mut s, &fields[0].1), 0.0);
    assert!(s.keep_pitch && s.stretch_method == StretchMethod::Complex && s.warp_modes.complex_pro && s.bakes_pitch());
    assert!(s.stretch_pitch == -2.75 && s.warp_modes.pro_formants == 30.5 && s.warp_modes.pro_envelope == 64.5);
    assert!(s.warp_modes.beats_preserve == 3 && s.warp_modes.beats_loop == 1 && s.warp_modes.beats_envelope == 47.5);
    assert!(s.warp_modes.tones_grain == 12.5 && s.warp_modes.texture_grain == 80.5 && s.warp_modes.texture_flux == 60.25);
    let mut s = SamplerSettings::default();
    assert_eq!(apply(&mut s, &fields[1].1), 0.0);
    assert!(s.stretch_method == StretchMethod::Beats && s.stretch_pitch == 4.0 && s.warp_modes.beats_preserve == 2);
    let plain_complex = WarpModeFields { warp_mode: 4, pitch_coarse: 3.0, ..fields[0].1.clone() };
    let mut s = SamplerSettings::default();
    assert_eq!(apply(&mut s, &plain_complex), 3.25); // (3 coarse + the inherited 25 fine)
    assert!(s.stretch_method == StretchMethod::Complex && !s.warp_modes.complex_pro && s.stretch_pitch == 0.0);
    let repitch = WarpModeFields { warp_mode: 3, pitch_coarse: 2.0, ..fields[0].1.clone() };
    let mut s = SamplerSettings::default();
    assert_eq!(apply(&mut s, &repitch), 2.25);
    assert!(!s.keep_pitch && s.stretch_pitch == 0.0);
}

#[test]
fn als_warp_markers_read_write_and_export_points() {
    use crate::als_warp_modes::{export_warp_points, read_warp_markers, write_warp_markers};
    let xml = r#"<Ableton><LiveSet><Tracks>
     <AudioTrack><DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>
      <AudioClip><WarpMarkers><WarpMarker Id="1" SecTime="2" BeatTime="8" /><WarpMarker Id="0" SecTime="0" BeatTime="0" /></WarpMarkers><SampleRef><FileRef><Path Value="/tmp/a.wav"/></FileRef></SampleRef></AudioClip>
      <AudioClip><SampleRef><FileRef><Path Value="/tmp/b.wav"/></FileRef></SampleRef></AudioClip>
     </Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain></AudioTrack>
    </Tracks></LiveSet></Ableton>"#;
    // read: sorted by (seconds, beats), a clip without markers reads empty, paths keyed in clip order
    let marks = read_warp_markers(xml);
    assert_eq!(marks.len(), 2);
    assert_eq!(marks[0].0, "/tmp/a.wav");
    assert_eq!(marks[0].1, vec![wp(0.0, 0.0), wp(2.0, 8.0)]);
    assert_eq!(marks[1], ("/tmp/b.wav".to_string(), Vec::new()));
    assert!(read_warp_markers("<not xml").is_empty());
    assert!(read_warp_markers("").is_empty());
    // write: replaces the existing element (no duplicate), appends where there was none, leaves the rest alone
    let new_a = vec![wp(0.0, 0.0), wp(0.55, 2.0), wp(2.0, 8.0)];
    let new_b = vec![wp(0.0, 0.0), wp(1.0, 4.0)];
    let out = write_warp_markers(xml, &[("/tmp/a.wav".into(), &new_a), ("/tmp/b.wav".into(), &new_b)]);
    assert_eq!(out.matches("<WarpMarkers>").count(), 2);
    assert!(out.contains("SecTime=\"0.55\" BeatTime=\"2\""));
    let back = read_warp_markers(&out);
    assert_eq!(back[0].1, new_a);
    assert_eq!(back[1].1, new_b);
    // a path not in the list is left alone; a self-closing element is replaced whole
    let out = write_warp_markers(xml, &[("/tmp/nope.wav".into(), &new_a[..])]);
    assert_eq!(read_warp_markers(&out), marks);
    let self_closing = xml.replace("<WarpMarkers><WarpMarker Id=\"1\" SecTime=\"2\" BeatTime=\"8\" /><WarpMarker Id=\"0\" SecTime=\"0\" BeatTime=\"0\" /></WarpMarkers>", "<WarpMarkers />");
    let out = write_warp_markers(&self_closing, &[("/tmp/a.wav".into(), &new_b)]);
    assert_eq!(read_warp_markers(&out)[0].1, new_b);
    // export points: a one-tempo channel writes just the ends (at its stretch \u00b7 the clip's stretch)
    let mut s = SamplerSettings::default();
    warp_edit::ensure_markers(&mut s, 2.0, 240.0);
    assert_eq!(export_warp_points(&s, 2.0, 120.0, 1.0), vec![wp(0.0, 0.0), wp(2.0, 8.0)]);
    assert_eq!(export_warp_points(&s, 0.0, 120.0, 2.0), vec![wp(0.0, 0.0), wp(1.0, 4.0)]); // no file length: 1 s at the song tempo \u00b7 stretch
}

#[test]
fn warp190cg_als_keeps_quantized_warp_markers() {
    // tests/Warp190cgTests.inc, through the als_warp_modes stopgap (lynx-formats does not carry warp markers yet):
    // the 2 s clip's markers, quantized in LYNX, written out, read back: the same marked beats
    use crate::als_warp_modes::{export_warp_points, read_warp_markers, write_warp_markers};
    let xml = r#"<Ableton><LiveSet><Tracks>
     <AudioTrack><DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>
      <AudioClip><WarpMarkers><WarpMarker Id="0" SecTime="0" BeatTime="0" /><WarpMarker Id="1" SecTime="2" BeatTime="8" /></WarpMarkers><SampleRef><FileRef><Path Value="/tmp/x.wav"/><DefaultDuration Value="96000" /><DefaultSampleRate Value="48000" /></FileRef></SampleRef></AudioClip>
     </Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain></AudioTrack>
    </Tracks></LiveSet></Ableton>"#;
    let marks = read_warp_markers(xml);
    assert_eq!(marks.len(), 1);
    let mut s = SamplerSettings::default();
    s.warp = marks[0].1.clone();
    s.stretch_beats = 8.0;
    s.keep_pitch = true;
    assert!(warp_edit::ensure_markers(&mut s, 2.0, 240.0) && (s.stretch_beats - 8.0).abs() < 1e-5);
    // attacks at 0.55 s and 1.4 s (beats 2.2 and 5.6) go to beats 2 and 6
    assert_eq!(warp_tools::quantize(&mut s, &[0.55, 1.4], 0.0, 2.0, 1.0, 1.0), 2);
    warp_edit::sync_length(&mut s, 2.0);
    assert_eq!(s.warp.len(), 4);
    let points = export_warp_points(&s, 2.0, 120.0, 1.0);
    assert_eq!(points, vec![wp(0.0, 0.0), wp(0.55, 2.0), wp(1.4, 6.0), wp(2.0, 8.0)]);
    let stripped = xml.replace("<WarpMarkers><WarpMarker Id=\"0\" SecTime=\"0\" BeatTime=\"0\" /><WarpMarker Id=\"1\" SecTime=\"2\" BeatTime=\"8\" /></WarpMarkers>", "");
    let out = write_warp_markers(&stripped, &[("/tmp/x.wav".into(), &points)]);
    assert!(out.contains("SecTime=\"0.55\" BeatTime=\"2\""));
    assert!(out.contains("SecTime=\"1.4\" BeatTime=\"6\""));
    let back = read_warp_markers(&out);
    assert_eq!(back.len(), 1);
    let kept = &back[0].1;
    assert!((warp_edit::beat_at(kept, 0.55) - 2.0).abs() < 1e-6 && (warp_edit::beat_at(kept, 1.4) - 6.0).abs() < 1e-6);
    assert!((warp_edit::beat_at(kept, 2.0) - warp_edit::beat_at(kept, 0.0) - 8.0).abs() < 1e-6);
}

#[test]
fn beatslaw190gx_defaults_lists_and_cache_keys() {
    // tests/BeatsLaw190gxTests.inc
    let fresh = WarpModeSettings::default();
    assert_eq!(fresh.beats_law, WarpModeSettings::BEATS_LAW_PITCH_AWARE);
    let nine = [6.0, 2.0, 100.0, 30.0, 65.0, 25.0, 100.0, 128.0, 0.0];
    assert_eq!(warp_modes::from_list(&nine).beats_law, WarpModeSettings::BEATS_LAW_CLASSIC); // a 190fm list had nine numbers
    let mut list = warp_modes::to_list(&fresh);
    assert_eq!(list.len(), 11);
    assert_eq!(list[9], 2.0);
    assert_eq!(list[10], 1.0);
    assert_eq!(warp_modes::from_list(&list), fresh);
    list[9] = 1.0;
    assert_eq!(warp_modes::from_list(&list).beats_law, WarpModeSettings::BEATS_LAW_MEASURED);
    list[9] = 0.0;
    assert_eq!(warp_modes::from_list(&list).beats_law, WarpModeSettings::BEATS_LAW_CLASSIC);
    // the stretch caches tell the laws apart (Beats only); Measured keeps the empty key it had as the default
    let mut measured = StretchOptions::default();
    measured.modes.beats_law = WarpModeSettings::BEATS_LAW_MEASURED;
    let mut classic = StretchOptions::default();
    classic.modes.beats_law = WarpModeSettings::BEATS_LAW_CLASSIC;
    assert_eq!(ts::stretch_options_key(&StretchOptions::default(), StretchMethod::Beats), "|pa");
    assert_eq!(ts::stretch_options_key(&measured, StretchMethod::Beats), "");
    assert_eq!(ts::stretch_options_key(&classic, StretchMethod::Beats), "|classic");
    assert_eq!(ts::stretch_options_key(&classic, StretchMethod::Complex), "");
    // a Classic channel switched by the Clip View
    let mut song = Song::default();
    song.channels.push(ChannelDef::default());
    song.channels[0].sampler.warp_modes.beats_law = WarpModeSettings::BEATS_LAW_CLASSIC;
    assert!(warp_modes::set_beats_law(&mut song, 0, 1) && song.channels[0].sampler.warp_modes.beats_law == WarpModeSettings::BEATS_LAW_MEASURED);
    assert!(warp_modes::set_beats_law(&mut song, 0, 2) && song.channels[0].sampler.warp_modes.beats_law == WarpModeSettings::BEATS_LAW_PITCH_AWARE);
    assert!(warp_modes::set_beats_law(&mut song, 0, 0) && song.channels[0].sampler.warp_modes.beats_law == WarpModeSettings::BEATS_LAW_CLASSIC);
    assert!(!warp_modes::set_beats_law(&mut song, 5, 1));
}

#[test]
fn beatslaw190gx_other_methods_ignore_the_law() {
    let input = ik_sine(330.0, 1.0, 44100.0, 0.5);
    let mut classic = StretchOptions::default();
    classic.modes.beats_law = WarpModeSettings::BEATS_LAW_CLASSIC;
    for m in [StretchMethod::Tones, StretchMethod::Complex] {
        assert_eq!(ts::time_stretch(&input, 1.25, m, 0.0, &classic).unwrap().left, ts::time_stretch(&input, 1.25, m, 0.0, &StretchOptions::default()).unwrap().left);
    }
}

#[test]
fn beatslaw190gx_als_import_gets_the_newest_law() {
    // Live has no Beats law: an imported Beats clip gets the newest one (through the als_warp_modes stopgap,
    // since lynx-formats' import does not carry warpModes yet)
    use crate::als_warp_modes::{apply, read};
    let xml = r#"<Ableton><LiveSet><Tracks><AudioTrack><DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>
     <AudioClip><WarpMode Value="0" /><SampleRef><FileRef><Path Value="/tmp/x.wav"/></FileRef></SampleRef></AudioClip>
    </Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#;
    let fields = read(xml);
    assert_eq!(fields.len(), 1);
    let mut s = SamplerSettings::default();
    s.keep_pitch = true;
    s.stretch_method = StretchMethod::Beats;
    s.warp_modes.beats_law = WarpModeSettings::BEATS_LAW_CLASSIC; // whatever LYNX had
    apply(&mut s, &fields[0].1);
    assert_eq!(s.warp_modes.beats_law, WarpModeSettings::BEATS_LAW_PITCH_AWARE);
    assert_eq!(s.stretch_method, StretchMethod::Beats);
}

#[test]
fn warp190ik_als_complex_pro_transposes_offline_and_round_trips() {
    use crate::als_warp_modes::{apply, read, write};
    use lynx_formats::als_export::export_als;
    use lynx_formats::als_import::import_als;
    use lynx_formats::gzip;
    // the C++ case: WarpMode 6, PitchCoarse 2, Formants 40, Envelope 96, FluctuationTexture 70
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" MinorVersion="12.0_12117" Creator="test">
 <LiveSet>
  <Tracks>
   <AudioTrack Id="2">
    <Name><UserName Value="Vocal"/></Name>
    <DeviceChain>
     <DeviceChain><Devices/></DeviceChain>
     <MainSequencer><Sample><ArrangerAutomation><Events>
      <AudioClip Id="0"><CurrentStart Value="0"/><CurrentEnd Value="8"/>
       <WarpMode Value="6" /><PitchCoarse Value="2" />
       <ComplexProFormants Value="40" /><ComplexProEnvelope Value="96" /><FluctuationTexture Value="70" />
       <WarpMarkers><WarpMarker Id="0" SecTime="0" BeatTime="0" /><WarpMarker Id="1" SecTime="2" BeatTime="8" /></WarpMarkers>
       <SampleRef><FileRef><Path Value="/tmp/vocal.wav"/><DefaultDuration Value="96000" /><DefaultSampleRate Value="48000" /></FileRef></SampleRef>
      </AudioClip>
     </Events></ArrangerAutomation></Sample></MainSequencer>
    </DeviceChain>
   </AudioTrack>
  </Tracks>
  <MainTrack><DeviceChain><Mixer><Tempo><Manual Value="128"/></Tempo><TimeSignature><Manual Value="200"/></TimeSignature></Mixer></DeviceChain></MainTrack>
 </LiveSet>
</Ableton>"#;
    let fields = read(xml);
    assert_eq!(fields.len(), 1);
    let (path, f) = &fields[0];
    assert_eq!(path, "/tmp/vocal.wav");
    assert!(f.warp_mode == 6 && f.pitch_coarse == 2.0);
    assert!(f.settings.pro_formants == 40.0 && f.settings.pro_envelope == 96.0 && f.settings.texture_flux == 70.0);

    let (song, _report) = import_als(&gzip::compress_stored(xml.as_bytes())).expect("import");
    assert!(song.clips.iter().any(|c| c.kind == lynx_formats::model::ClipKind::Audio));
    // lynx-formats' model has no sampler: apply the fields to the core Song the clip becomes (the channel the
    // Clip View edits). The transposition is the channel's offline one (formants kept), the clip plays untransposed.
    let mut core = Song::default();
    let mut ch = ChannelDef::default();
    ch.instrument = InstrumentKind::AudioClip;
    ch.sample_path = "/tmp/vocal.wav".into();
    core.channels.push(ch);
    core.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, length: 8 * PPQ, ..Default::default() });
    let clip_pitch = apply(&mut core.channels[0].sampler, f);
    core.playlist[0].pitch = clip_pitch;
    let s = &core.channels[0].sampler;
    assert!(s.warp_modes.complex_pro && s.warp_modes.warp_law == WarpModeSettings::WARP_LAW_MEASURED);
    assert!(s.stretch_pitch == 2.0 && core.playlist[0].pitch == 0.0 && s.bakes_pitch());
    assert!(s.warp_modes.pro_formants == 40.0 && s.warp_modes.pro_envelope == 96.0 && s.warp_modes.texture_flux == 70.0);

    let exported = export_als(&song);
    let text = String::from_utf8(lynx_formats::als::decode(&exported).unwrap()).unwrap();
    let injected = write(&text, &fields);
    for member in ["<WarpMode Value=\"6\"", "<PitchCoarse Value=\"2\"", "<ComplexProFormants Value=\"40\"",
                   "<ComplexProEnvelope Value=\"96\"", "<FluctuationTexture Value=\"70\""] {
        assert!(injected.contains(member), "missing {member}");
    }
    assert_eq!(read(&injected), fields);
}

// ---- Warp190ik Clip View transposition (real warp modes, no ALS needed) -------------------------------------------

#[test]
fn warp190ik_clip_view_transposes_complex_pro_offline() {
    use lynx_engine::clip_launcher::{ensure_grid, set_clip};
    let mut song = Song::default();
    let mut ch = ChannelDef::default();
    ch.instrument = InstrumentKind::AudioClip;
    ch.sampler.keep_pitch = true;
    ch.sampler.stretch_beats = 8.0;
    song.channels.push(ch);
    let clip = Clip { kind: ClipKind::Audio, channel: 0, length: 8 * PPQ, ..Default::default() };
    set_clip(&mut song, 0, 0, clip);
    ensure_grid(&mut song).scenes.resize(1, Default::default());
    assert!(warp_modes::grid_audio_clip(&song, 0, 0).is_some());
    assert!(warp_modes::set_complex_pro(&mut song, 0));
    assert!(warp_modes::set_clip_transpose(&mut song, 0, 0, 0, 5.0));
    assert!(song.channels[0].sampler.stretch_pitch == 5.0 && song.clip_grid.as_ref().unwrap().clips[0].pitch == 0.0);
    // back to Classic (a project saved before 190ik): the transposition plays in real time again (the Pitch knob)
    assert!(warp_modes::set_warp_law(&mut song, 0, 0) && song.channels[0].sampler.stretch_pitch == 0.0 && song.channels[0].sampler.pitch == 5.0);
    assert!(warp_modes::set_clip_transpose(&mut song, 0, 0, 0, 3.0) && song.clip_grid.as_ref().unwrap().clips[0].pitch == 3.0);
    // Texture transposes offline too; a mode that does not (Tones) gets the transposition on its knob
    assert!(warp_modes::set_warp_law(&mut song, 0, 1) && warp_modes::set_clip_transpose(&mut song, 0, 0, 0, 4.0) && song.channels[0].sampler.stretch_pitch == 4.0);
    assert!(warp_modes::set_mode(&mut song, 0, StretchMethod::Texture as i32) && song.channels[0].sampler.stretch_pitch == 4.0);
    assert!(warp_modes::set_mode(&mut song, 0, StretchMethod::Tones as i32) && song.channels[0].sampler.stretch_pitch == 0.0);
}

// ---- issue187 through the documented test double (src/fake_rack.rs) ------------------------------------------------

fn click_sample(at: &[f64]) -> SampleData {
    let mut d = SampleData { sample_rate: 44100.0, ..Default::default() };
    d.left = vec![0.0; 44100 * 4];
    for &t in at {
        for i in 0..132 {
            d.left[(t * 44100.0) as usize + i] = (0.8 * (2.0 * std::f64::consts::PI * 3000.0 * i as f64 / 44100.0).sin()
                * (-(i as f64) / 40.0).exp()) as f32;
        }
    }
    d.right = d.left.clone();
    d
}

fn tone_sample(hz: f64) -> SampleData {
    let mut d = SampleData { sample_rate: 44100.0, ..Default::default() };
    d.left = (0..44100 * 4).map(|i| (0.4 * (2.0 * std::f64::consts::PI * hz * i as f64 / 44100.0).sin()) as f32).collect();
    d.right = d.left.clone();
    d
}

fn ramp_song(beats: f64, keep_pitch: bool, warp: &[WarpPoint]) -> Song {
    let mut song = Song::default();
    song.bpm = 120.0;
    let mut c = ChannelDef::default();
    c.name = "warped".into();
    c.instrument = InstrumentKind::AudioClip;
    c.sample_path = "a.wav".into();
    c.sampler.keep_pitch = keep_pitch;
    c.sampler.stretch_method = StretchMethod::Complex;
    c.sampler.stretch_beats = beats as f32;
    c.sampler.warp = warp.to_vec();
    song.channels.push(c);
    song.playlist.push(Clip {
        kind: ClipKind::Audio,
        channel: 0,
        track: 0,
        start: 0,
        length: (beats * PPQ as f64).round() as i64,
        ..Default::default()
    });
    song
}

/// `ramp_to` = the tempo the ramp ends at (120 → ramp_to over the clip), 0 = fixed tempo.
fn fake_render(song: Song, sample: &SampleData, seconds: f64, ramp_to: f64, tempofollow: bool) -> fake_rack::Rendered {
    let over = song.playlist[0].length as f64;
    let r = if ramp_to > 0.0 { Some(fake_rack::Ramp { start_bpm: 120.0, end_bpm: ramp_to, over_ticks: over }) } else { None };
    let state = fake_rack::State::new(song, sample.clone(), r);
    fake_rack::Renderer::new(44100.0, 64, 0).process(&state, seconds, tempofollow)
}

fn click_at(x: &[f32], around: i64) -> i64 {
    let mut best = -1i64;
    let mut best_e = 0.0f64;
    let from = (around - 2646).max(0);
    let to = (around + 2646).min(x.len() as i64 - 44);
    let mut i = from;
    while i < to {
        let mut e = 0.0f64;
        for j in i..i + 44 {
            e += x[j as usize] as f64 * x[j as usize] as f64;
        }
        if e > best_e {
            best_e = e;
            best = i;
        }
        i += 4;
    }
    best
}

#[test]
fn issue187_warped_clip_stays_beat_locked_under_a_tempo_ramp() {
    // one click per beat of the file's own 120 BPM; the song ramps 120 → 90 BPM over the clip's 8 beats
    let beats_at: Vec<f64> = (0..8).map(|b| 0.5 * b as f64).collect();
    let data = click_sample(&beats_at);
    let ref_shift = click_at(&fake_render(ramp_song(8.0, true, &[]), &data, 4.2, 0.0, true).left, 0);
    for keep_pitch in [true, false] {
        let r = fake_render(ramp_song(8.0, keep_pitch, &[]), &data, 5.2, 90.0, true);
        assert!(r.sample_of_tick(8.0 * PPQ as f64) > 44100.0 * 4.3);
        let mut locked = 0;
        for b in 1..8 {
            let want = r.sample_of_tick(b as f64 * PPQ as f64).round() as i64 + ref_shift;
            let got = click_at(&r.left, want);
            locked += ((got - want).abs() <= 265) as i32;
        }
        assert_eq!(locked, 7, "keepPitch {keep_pitch}");
    }
}

#[test]
fn issue187_warp_markers_land_on_the_bar_lines_under_a_tempo_ramp() {
    // a file whose tempo drifts: its warp markers put 0 / 0.9 / 2.1 / 3.0 s on beats 0 / 2 / 4 / 6 (bar lines at 0 and 4);
    // clicks sit on the markers. Under a 120 → 90 ramp each marker's click plays on its beat.
    let warp = [wp(0.0, 0.0), wp(0.9, 2.0), wp(2.1, 4.0), wp(3.0, 6.0)];
    let beats = 6.0 + 2.0 / 0.9; // (the file's 4 s, the last segment's tempo to its end)
    let data = click_sample(&[0.0, 0.9, 2.1, 3.0]);
    let ref_shift = click_at(&fake_render(ramp_song(beats, true, &warp), &data, 4.5, 0.0, true).left, 0);
    let r = fake_render(ramp_song(beats, true, &warp), &data, 5.8, 90.0, true);
    let mut on_beat = 0;
    for b in [2.0, 4.0, 6.0] {
        let want = r.sample_of_tick(b * PPQ as f64).round() as i64 + ref_shift;
        on_beat += ((click_at(&r.left, want) - want).abs() <= 265) as i32;
    }
    assert_eq!(on_beat, 3);
    // the bar line (beat 4) is where the tempo automation has already slowed down: later than at a fixed 120 BPM
    assert!(r.sample_of_tick(4.0 * PPQ as f64) > 2.0 * 44100.0 + 4410.0);
}

#[test]
fn issue187_a_warped_clip_keeps_its_pitch_under_a_tempo_ramp() {
    let tone = tone_sample(440.0);
    let keep = fake_render(ramp_song(8.0, true, &[]), &tone, 5.0, 80.0, true);
    let resampled = fake_render(ramp_song(8.0, false, &[]), &tone, 5.0, 80.0, true);
    // late in the ramp (about 85 BPM): the pitch-keeping clip stays at 440 Hz, the resampling one follows the tempo down
    let at = keep.sample_of_tick(7.0 * PPQ as f64) as i64;
    assert!(ik_cents(ik_peak_frequency(&keep.left, at - 8000, at + 8000, 44100.0, 300.0, 500.0), 440.0).abs() < 15.0);
    let bpm_there = 120.0 + (80.0 - 120.0) * 7.0 / 8.0;
    let at_r = resampled.sample_of_tick(7.0 * PPQ as f64) as i64;
    assert!(ik_cents(ik_peak_frequency(&resampled.left, at_r - 8000, at_r + 8000, 44100.0, 300.0, 500.0), 440.0 * bpm_there / 120.0).abs() < 30.0);
}

#[test]
fn issue187_fixed_tempo_renders_bit_identical_to_the_renderer_without_tempo_following() {
    // at the song's own fixed tempo the tempo hook changes nothing: the same samples with it on and off, for a
    // warped clip that keeps its pitch, one that resamples and a warped-marker one
    let mut tone = SampleData { sample_rate: 44100.0, ..Default::default() };
    for i in 0..44100 * 4 {
        tone.left.push((0.4 * (2.0 * std::f64::consts::PI * 330.0 * i as f64 / 44100.0).sin()
            * (-((i % 22050) as f64) / 6000.0).exp()) as f32);
    }
    tone.right = tone.left.clone();
    let warp = [wp(0.0, 0.0), wp(0.9, 2.0), wp(2.1, 4.0), wp(3.0, 6.0)];
    for song in [ramp_song(8.0, true, &[]), ramp_song(8.0, false, &[]), ramp_song(6.0 + 2.0 / 0.9, true, &warp)] {
        let warped = !song.channels[song.playlist[0].channel as usize].sampler.warp.is_empty();
        let before = fake_render(song.clone(), &tone, 4.2, 0.0, false);
        let after = fake_render(song, &tone, 4.2, 0.0, true);
        assert_eq!(before.left, after.left);
        assert!((after.sample_of_tick(8.0 * PPQ as f64) - 4.0 * 44100.0).abs() < 64.0 || warped);
    }
    // under the ramp the hook is what makes the difference
    let off = fake_render(ramp_song(8.0, true, &[]), &tone, 4.0, 90.0, false);
    let on = fake_render(ramp_song(8.0, true, &[]), &tone, 4.0, 90.0, true);
    assert!(off.left != on.left);
}

#[test]
fn warp190ik_render_ahead_is_bit_exact_with_complex_pro_and_texture() {
    // Render-ahead stays bit-exact in the part rendered ahead: a Complex Pro channel with an offline
    // transposition and a granular Texture channel, stretched through the engine's stretchers. The double's
    // render-ahead only changes when blocks are computed, never their samples (the real RenderAhead's guarantee).
    let decaying = |hz: f64| {
        let mut d = SampleData { sample_rate: 44100.0, ..Default::default() };
        for i in 0..44100 * 3 {
            d.left.push((0.5 * (2.0 * std::f64::consts::PI * hz * i as f64 / 44100.0).sin()
                * (-((i % 11025) as f64) / 4000.0).exp()) as f32);
        }
        d.right = d.left.clone();
        d
    };
    let mut pro_song = ramp_song(8.0, true, &[]);
    {
        let s = &mut pro_song.channels[0].sampler;
        s.stretch_method = StretchMethod::Complex;
        s.warp_modes.complex_pro = true;
        s.stretch_pitch = 5.0;
    }
    let mut tex_song = ramp_song(8.0, true, &[]);
    tex_song.channels[0].sampler.stretch_method = StretchMethod::Texture;
    for (song, sample, hz) in [(pro_song, decaying(220.0), 220.0), (tex_song, decaying(330.0), 330.0)] {
        let state = fake_rack::State::new(song, sample, None);
        let plain = fake_rack::Renderer::new(44100.0, 64, 0);
        let ahead = fake_rack::Renderer::new(44100.0, 64, 8);
        let a = plain.process(&state, 2.0, true);
        let b = ahead.process(&state, 2.0, true);
        assert_eq!(a.left, b.left);
        assert!(ahead.engagements.get() >= 1);
        assert!(a.left.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() > 1.0);
        // the Complex Pro channel's transposition is in the samples (the Texture channel simply stays at its pitch)
        if hz == 220.0 {
            let f = ik_frequency(&a.left, 20000, 60000, 44100.0);
            assert!(ik_cents(f, 220.0 * 2f64.powf(5.0 / 12.0)).abs() < 15.0);
        }
    }
}

// ---- WarpModes190fm (ported cases) -------------------------------------------------------------------------------

fn warp190fm_pieces() -> SampleData {
    // four 0.5 s pieces after a 0.1 s lead, each a 330 Hz tone that starts loud and decays
    let rate = 44100.0;
    let piece: usize = 22050;
    let lead: usize = 4410;
    let mut left = vec![0.0f32; lead + 4 * piece];
    for k in 0..4usize {
        for i in 0..piece {
            left[lead + k * piece + i] = (0.8 * (-3.0 * i as f64 / piece as f64).exp()
                * (2.0 * std::f64::consts::PI * 330.0 * i as f64 / rate).sin()) as f32;
        }
    }
    SampleData { sample_rate: rate, left: left.clone(), right: left, ..Default::default() }
}

fn same_audio(a: &SampleData, b: &SampleData) -> bool {
    a.left == b.left && a.right == b.right
}

#[test]
fn warp190fm_defaults_render_as_before() {
    let input = warp190fm_pieces();
    // Live's defaults are the render before 190fm: every method, with and without a source length in beats
    let mut then = StretchOptions::default();
    then.modes.beats_law = WarpModeSettings::BEATS_LAW_MEASURED;
    then.modes.warp_law = WarpModeSettings::WARP_LAW_CLASSIC;
    let mut with_beats = then.clone();
    with_beats.source_beats = 8.0;
    for method in [
        StretchMethod::General,
        StretchMethod::Transients,
        StretchMethod::Mono,
        StretchMethod::Beats,
        StretchMethod::Tones,
        StretchMethod::Texture,
        StretchMethod::Complex,
    ] {
        assert!(ts::stretch_options_key(&then, method).is_empty());
        assert!(ts::stretch_options_key(&with_beats, method).is_empty());
        let p0 = ts::preset_for(method);
        let p1 = ts::preset_for_modes(method, &WarpModeSettings::default());
        assert!(p0.block_seconds == p1.block_seconds && p0.interval_seconds == p1.interval_seconds);
    }
    for ratio in [1.25, 0.8] {
        let before = ts::time_stretch(&input, ratio, StretchMethod::Beats, 0.0, &then).unwrap();
        let after = ts::time_stretch(&input, ratio, StretchMethod::Beats, 0.0, &with_beats).unwrap();
        assert!(same_audio(&before, &after));
    }
    let up = ts::time_stretch(&input, 1.25, StretchMethod::Beats, 3.0, &then).unwrap();
    assert!(same_audio(&up, &ts::time_stretch(&input, 1.25, StretchMethod::Beats, 3.0, &with_beats).unwrap()));
    // a sampler that never touched its settings asks for exactly the default options (PitchAware key)
    let s = SamplerSettings::default();
    assert_eq!(s.warp_modes, WarpModeSettings::default());
    assert_eq!(ts::stretch_options_key(&ts::stretch_options_of(&s), StretchMethod::Beats), "|pa");
}

#[test]
fn warp190fm_beats_preserve_grid() {
    // Preserve 1/4 on a source of 4 beats stretched 2x: a cut at every beat of the output
    let n: i64 = 40000;
    let out: i64 = 80000;
    let cuts = ts::grid_cuts(n, out, 4.0, ts::preserve_division_beats(2), &|y| y / 2.0);
    assert_eq!(cuts, vec![10000, 20000, 30000]);
    assert_eq!(ts::preserve_division_beats(0), 4.0);
    assert_eq!(ts::preserve_division_beats(5), 0.125);
    assert_eq!(ts::preserve_division_beats(6), 0.0); // Transients
    // 1/32 on the same source: 31 cuts; the key carries the division and the source length
    assert_eq!(ts::grid_cuts(n, out, 4.0, 0.125, &|y| y / 2.0).len(), 31);
    let mut o = StretchOptions::default();
    o.modes.beats_preserve = 2;
    o.source_beats = 4.0;
    assert_eq!(ts::stretch_options_key(&o, StretchMethod::Beats), "|pa|bp2@4"); // (PitchAware law's key first)
    assert_eq!(ts::stretch_options_key(&o, StretchMethod::Tones), ""); // (Beats only)

    // the pieces start on the grid: output and source agree sample for sample inside each piece
    let input = warp190fm_pieces();
    let mut half = StretchOptions::default();
    half.modes.beats_preserve = 1;
    half.source_beats = input.frames() as f64 / 44100.0 * 2.0; // 120 BPM
    let slow = ts::time_stretch(&input, 1.25, StretchMethod::Beats, 0.0, &half).unwrap();
    let grid = ts::grid_cuts(input.frames(), slow.frames(), half.source_beats, 2.0, &|y| y * input.frames() as f64 / slow.frames() as f64);
    assert!(!grid.is_empty());
    let mut exact = 0i32;
    for k in 0..grid.len().saturating_sub(1) {
        let a = grid[k];
        let o0 = ((a as f64) * slow.frames() as f64 / input.frames() as f64).round() as i64;
        let mut err = 0.0f64;
        let mut i: i64 = 800;
        while i < 4000 {
            let sv = slow.left[(o0 + i) as usize] as f64;
            let iv = input.left[(a + i) as usize] as f64;
            err = err.max((sv - iv).abs());
            i += 1;
        }
        if err < 1e-6 { exact += 1; }
    }
    assert_eq!(exact, grid.len() as i32 - 1);
}

#[test]
fn warp190fm_beats_loop_modes_and_envelope() {
    let input = warp190fm_pieces();
    let attacks = ts::beats_cuts(&input.left, input.sample_rate, true);
    assert_eq!(attacks.len(), 4);
    let fade = (input.sample_rate * 0.016).round() as i64;
    let a = attacks[1];
    let length = attacks[2] - a;
    let o0 = ((a as f64) * 1.5).round() as i64;
    let gap_energy = |s: &SampleData| -> f64 {
        let mut e = 0.0f64;
        let start = length + fade;
        let end = ((attacks[2] as f64) * 1.5).round() as i64 - o0 - fade;
        let mut i = start;
        while i < end {
            let v = s.left[(o0 + i) as usize] as f64;
            e += v * v;
            i += 1;
        }
        e
    };
    let mut off = StretchOptions::default();
    off.modes.beats_loop = 0;
    let mut fwd = StretchOptions::default();
    fwd.modes.beats_loop = 1;
    let mut env = StretchOptions::default();
    env.modes.beats_envelope = 0.0;
    let back_forth = ts::time_stretch(&input, 1.5, StretchMethod::Beats, 0.0, &StretchOptions::default()).unwrap();
    let silent = ts::time_stretch(&input, 1.5, StretchMethod::Beats, 0.0, &off).unwrap();
    let forward = ts::time_stretch(&input, 1.5, StretchMethod::Beats, 0.0, &fwd).unwrap();
    let faded = ts::time_stretch(&input, 1.5, StretchMethod::Beats, 0.0, &env).unwrap();
    // Loop Off: nothing after the piece's end (its fade into the following audio aside)
    assert!(gap_energy(&back_forth) > 1.0);
    assert!(gap_energy(&silent) < 1e-9);
    // Loop Forward: the gap plays the piece's second half again
    let turn = length - (input.sample_rate * 0.020).round() as i64; // beatsTurnSeconds
    let xf = (input.sample_rate * 0.005).round() as i64;
    let mut err = 0.0f64;
    let mut j = xf;
    while j < length / 4 {
        let lv = forward.left[(o0 + turn + j) as usize] as f64;
        let rv = input.left[(a + turn / 2 + j) as usize] as f64;
        err = err.max((lv - rv).abs());
        j += 1;
    }
    assert!(err < 1e-6);
    // Transient Envelope 0: each piece's fill dies away quickly
    assert!(gap_energy(&faded) < 0.05 * gap_energy(&back_forth));
    assert_eq!(ts::beats_envelope_gain(100.0, 500, 44100.0), 1.0);
    assert_eq!(ts::stretch_options_key(&off, StretchMethod::Beats), "|pa|bl0");
    assert_eq!(ts::stretch_options_key(&env, StretchMethod::Beats), "|pa|be0");
    // transposed Beats honours them too (each piece read faster, then silence)
    let up_off = ts::time_stretch(&input, 1.5, StretchMethod::Beats, 5.0, &off).unwrap();
    let up_back = ts::time_stretch(&input, 1.5, StretchMethod::Beats, 5.0, &StretchOptions::default()).unwrap();
    assert!(gap_energy(&up_off) < 0.2 * gap_energy(&up_back));
}

#[test]
fn warp190fm_grain_sizes() {
    let mut w = WarpModeSettings::default();
    w.tones_grain = 60.0;
    let t = ts::preset_for_modes(StretchMethod::Tones, &w);
    assert!((t.block_seconds - 0.08).abs() < 1e-12);
    assert!((t.interval_seconds - 0.08 / 6.0).abs() < 1e-12); // (the overlap stays 6)
    w.texture_grain = 2.0;
    assert_eq!(ts::preset_for_modes(StretchMethod::Texture, &w).block_seconds, 0.010); // (clamped)
    // a grain only changes its own mode
    let c_def = ts::preset_for(StretchMethod::Complex);
    let c_w = ts::preset_for_modes(StretchMethod::Complex, &w);
    assert_eq!(c_def.block_seconds, c_w.block_seconds);
    let mut o = StretchOptions::default();
    o.modes = w;
    assert_eq!(ts::stretch_options_key(&o, StretchMethod::Tones), "|tg60");
    assert_eq!(ts::stretch_options_key(&o, StretchMethod::Texture), "|gx2f25"); // (granular engine)
    o.modes.warp_law = WarpModeSettings::WARP_LAW_CLASSIC;
    assert_eq!(ts::stretch_options_key(&o, StretchMethod::Texture), "|xg2");
    o.modes.warp_law = WarpModeSettings::WARP_LAW_MEASURED;
    // the render follows: another block, the same length
    let input = warp190fm_pieces();
    let a = ts::time_stretch(&input, 1.25, StretchMethod::Tones, 0.0, &StretchOptions::default()).unwrap();
    let b = ts::time_stretch(&input, 1.25, StretchMethod::Tones, 0.0, &o).unwrap();
    assert_eq!(a.frames(), b.frames());
    assert!(!same_audio(&a, &b));
}

#[test]
fn warp190ik_beats_pitch_aware_law_cuts_a_legato_step() {
    // one held tone that steps a fifth up at 0.6 s: the Measured law hears no attack there, PitchAware cuts it
    let rate = 44100.0;
    let mut x = vec![0.0f32; (1.2 * rate) as usize];
    let mut phase = 0.0f64;
    for i in 0..x.len() {
        let t = i as f64 / rate;
        let hz = if t < 0.6 { 220.0 } else { 330.0 };
        phase += 2.0 * std::f64::consts::PI * hz / rate;
        let mut v = 0.0f64;
        for k in 1..=8 {
            v += (k as f64 * phase).sin() / k as f64;
        }
        x[i] = (0.2 * v * (t / 0.01).min(1.0)) as f32;
    }
    let measured = ts::beats_cuts_of_law(&x, rate, WarpModeSettings::BEATS_LAW_MEASURED);
    let aware = ts::beats_cuts_of_law(&x, rate, WarpModeSettings::BEATS_LAW_PITCH_AWARE);
    let near = |cuts: &[i64]| cuts.iter().any(|&c| ((c as f64 / rate) - 0.6).abs() < 0.025);
    assert!(!near(&measured));
    assert!(near(&aware));
    // the Beats render follows its law's cuts: the two laws differ only on such material
    let input = SampleData { sample_rate: rate, left: x.clone(), right: x, ..Default::default() };
    let mut m = StretchOptions::default();
    m.modes.beats_law = WarpModeSettings::BEATS_LAW_MEASURED;
    let a_def = ts::time_stretch(&input, 1.3, StretchMethod::Beats, 0.0, &StretchOptions::default()).unwrap();
    let a_m = ts::time_stretch(&input, 1.3, StretchMethod::Beats, 0.0, &m).unwrap();
    assert!(a_m.left != a_def.left);
}

// ---- ScheduleIndex (SchedIndex190gpTests) ------------------------------------------------------------------------

struct SchedRng {
    s: u32,
}

impl SchedRng {
    fn next(&mut self) -> u32 {
        self.s = self.s.wrapping_mul(1664525).wrapping_add(1013904223);
        self.s
    }
    fn below(&mut self, n: i32) -> i32 {
        ((self.next() >> 8) % (n as u32)) as i32
    }
    fn chance(&mut self, percent: i32) -> bool {
        self.below(100) < percent
    }
}

fn sched_random_song(g: &mut SchedRng) -> Song {
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::project::PlayMode;
    use lynx_core::song::Note;

    let mut song = Song::default();
    song.patterns.clear();
    song.playlist.clear();
    song.bpm = 90.0 + g.below(80) as f64;
    let channels = 1 + g.below(6);
    for c in 0..channels {
        let mut ch = ChannelDef::default();
        ch.instrument = if c % 3 == 2 { InstrumentKind::AudioClip } else { InstrumentKind::Synth };
        ch.sample_path = "/x.wav".to_string();
        song.channels.push(ch);
    }
    let patterns = 1 + g.below(5);
    for _ in 0..patterns {
        let mut pat = Pattern::default();
        let notes = g.below(40);
        for _ in 0..notes {
            let mut n = Note::default();
            n.channel = g.below(channels);
            n.start = (g.below(16) as i64) * PPQ / 4 + if g.chance(20) { g.below(50) as i64 } else { 0 };
            n.length = 1 + g.below(4 * PPQ as i32) as i64;
            n.key = 40 + g.below(40);
            n.velocity = 0.8;
            pat.notes.push(n);
        }
        pat.notes.edit().sort_by_key(|n| n.start);
        song.patterns.push(pat);
    }
    let clips = g.below(120);
    for _ in 0..clips {
        let mut c = Clip::default();
        let audio = g.chance(30);
        c.kind = if audio { ClipKind::Audio } else { ClipKind::Pattern };
        c.pattern = g.below(patterns);
        c.channel = g.below(channels);
        c.track = g.below(8);
        c.start = (g.below(64) as i64) * PPQ + if g.chance(10) { -(g.below(2 * PPQ as i32) as i64) } else { 0 };
        c.length = if g.chance(15) {
            1 + g.below(40 * 4 * PPQ as i32) as i64
        } else {
            1 + g.below(8 * PPQ as i32) as i64
        };
        c.offset = if g.chance(20) { g.below(2 * PPQ as i32) as i64 } else { 0 };
        c.muted = g.chance(8);
        song.playlist.push(c);
    }
    song.pattern_clip_takeover = g.chance(50);
    song.mode = PlayMode::Song;
    song
}

fn sched_same_events(a: &lynx_engine::scheduler::EventBuffer, b: &lynx_engine::scheduler::EventBuffer) -> bool {
    if a.size() != b.size() {
        return false;
    }
    for i in 0..a.size() {
        let x = a.get(i);
        let y = b.get(i);
        if x.sample_offset != y.sample_offset
            || x.r#type != y.r#type
            || x.channel != y.channel
            || x.key != y.key
            || x.velocity != y.velocity
            || x.start_seconds != y.start_seconds
            || x.clip_elapsed != y.clip_elapsed
            || x.clip_remaining != y.clip_remaining
            || x.length_ticks != y.length_ticks
            || x.slide_samples != y.slide_samples
            || x.pan != y.pan
            || x.cents != y.cents
        {
            return false;
        }
    }
    true
}

#[test]
fn s190gp_schedule_buckets_same_events() {
    use lynx_core::song::PlaylistTrack;
    use lynx_engine::scheduler::{make_schedule_index, schedule_song, ticks_per_sample, EventBuffer};

    let mut blocks = 0usize;
    let mut with_events = 0usize;
    let mut mismatches = 0usize;
    let sizes = [64, 256, 512, 1024, 4096];
    for seed in 1u32..=120 {
        let mut g = SchedRng { s: seed.wrapping_mul(40503) };
        let mut song = sched_random_song(&mut g);
        if g.chance(20) {
            song.playlist_tracks.resize(8, PlaylistTrack::default());
            let idx = g.below(8) as usize;
            song.playlist_tracks[idx].muted = true;
        }
        let index = make_schedule_index(&song);
        let mut walk = index.clone();
        walk.bucket_ticks = 0; // (every clip, as before)
        assert!(song.playlist.is_empty() || index.bucket_ticks > 0);
        let tps = ticks_per_sample(song.bpm, 44100.0);
        let length = (index.song_length.max(1)) as f64;
        let mut events = EventBuffer::new();
        let mut expected = EventBuffer::new();
        let mut tick = 0.0;
        while tick < 2.0 * length && blocks < 4_000_000 {
            let n = sizes[g.below(5) as usize];
            let resume = g.chance(3);
            let chase = g.chance(3);
            let wrap = !g.chance(5);
            events.clear();
            expected.clear();
            schedule_song(&song, tick, n, tps, &mut events, resume, Some(&index), wrap, chase, false);
            schedule_song(&song, tick, n, tps, &mut expected, resume, Some(&walk), wrap, chase, false);
            if !sched_same_events(&events, &expected) {
                mismatches += 1;
            }
            if !expected.is_empty() {
                with_events += 1;
            }
            blocks += 1;
            tick += (n as f64) * tps * if g.chance(2) { 37.0 } else { 1.0 };
        }
    }
    assert!(with_events > 1000, "with_events={with_events}");
    assert_eq!(mismatches, 0, "mismatches={mismatches} in {blocks} blocks");
}

// ---- ALS warp-mode extension edges (als_warp_modes) ---------------------------------------------------------

#[test]
fn als_warp_modes_read_defaults_paths_and_malformed() {
    use crate::als_warp_modes::read;
    let xml = r#"<Ableton><LiveSet><Tracks><AudioTrack><DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>
     <AudioClip Id="0"><FileRef><Path Value="a.wav"/></FileRef></AudioClip>
     <AudioClip Id="1"><WarpMode Value="6"/><FileRef><RelativePath Value="rel/b.wav"/></FileRef></AudioClip>
    </Events></ArrangerAutomation></Sample></MainSequencer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#;
    let fields = read(xml);
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].0, "a.wav");
    assert_eq!(fields[0].1.warp_mode, 0);
    assert_eq!(fields[0].1.settings, WarpModeSettings::default(), "omitted fields take warpModesOf's defaults");
    assert_eq!(fields[0].1.pitch_coarse, 0.0);
    assert_eq!(fields[1].0, "rel/b.wav", "RelativePath when Path is absent");
    assert!(fields[1].1.warp_mode == 6 && fields[1].1.settings.complex_pro);

    assert!(read("not xml <<<").is_empty());
    assert!(read("").is_empty());
    assert!(read("<Ableton><LiveSet/></Ableton>").is_empty());
}

#[test]
fn als_warp_modes_apply_clamps_maps_and_bakes() {
    use crate::als_warp_modes::{WarpModeFields, apply};
    let fields = |warp_mode: i32, pitch_coarse: f32, pitch_fine: f32, settings: WarpModeSettings| WarpModeFields {
        warp_mode,
        settings,
        pitch_coarse,
        pitch_fine,
    };
    let wild = WarpModeSettings {
        beats_preserve: 200,
        beats_loop: 9,
        beats_envelope: 150.0,
        tones_grain: 5.0,
        texture_grain: 1000.0,
        texture_flux: -5.0,
        pro_formants: 150.0,
        pro_envelope: 4.0,
        ..Default::default()
    };

    // Re-Pitch (3): resamples, keep_pitch off, the clip keeps its transposition
    let mut s = SamplerSettings::default();
    assert_eq!(apply(&mut s, &fields(3, 3.0, 50.0, wild.clone())), 3.5);
    assert!(!s.keep_pitch && s.stretch_method == StretchMethod::Complex && s.stretch_pitch == 0.0);
    // every kept setting clamped to what LYNX keeps (warpModesOf)
    assert_eq!(s.warp_modes.beats_preserve, 6);
    assert_eq!(s.warp_modes.beats_loop, 2);
    assert_eq!(s.warp_modes.beats_envelope, 100.0);
    assert_eq!(s.warp_modes.tones_grain, 12.0);
    assert_eq!(s.warp_modes.texture_grain, 263.0);
    assert_eq!(s.warp_modes.texture_flux, 0.0);
    assert_eq!(s.warp_modes.pro_formants, 100.0);
    assert_eq!(s.warp_modes.pro_envelope, 8.0);

    // Beats bakes the transposition offline; the clip's own pitch comes back 0
    let mut s = SamplerSettings::default();
    assert_eq!(apply(&mut s, &fields(0, 2.0, 25.0, WarpModeSettings::default())), 0.0);
    assert!(s.keep_pitch && s.stretch_method == StretchMethod::Beats && s.stretch_pitch == 2.25);

    // Tones never bakes: the transposition stays on the clip
    let mut s = SamplerSettings::default();
    assert_eq!(apply(&mut s, &fields(1, 2.0, 25.0, WarpModeSettings::default())), 2.25);
    assert_eq!(s.stretch_pitch, 0.0);

    // Texture bakes only under the Measured law
    let mut classic = WarpModeSettings::default();
    classic.warp_law = WarpModeSettings::WARP_LAW_CLASSIC;
    let mut s = SamplerSettings::default();
    assert_eq!(apply(&mut s, &fields(2, 2.0, 25.0, classic)), 2.25);
    assert_eq!(s.stretch_pitch, 0.0);
    let mut s = SamplerSettings::default();
    assert_eq!(apply(&mut s, &fields(2, 2.0, 25.0, WarpModeSettings::default())), 0.0);
    assert_eq!(s.stretch_pitch, 2.25);

    // an unknown mode number maps to Complex (applyWarpMode's fallthrough), transposition clamped to +-48
    let mut s = SamplerSettings::default();
    assert_eq!(apply(&mut s, &fields(99, 60.0, 0.0, WarpModeSettings::default())), 48.0);
    assert!(s.stretch_method == StretchMethod::Complex && !s.warp_modes.complex_pro);
    let mut s = SamplerSettings::default();
    assert_eq!(apply(&mut s, &fields(6, -60.0, 0.0, WarpModeSettings::default())), 0.0);
    assert!(s.warp_modes.complex_pro && s.stretch_pitch == -48.0);
}

#[test]
fn als_warp_modes_write_matches_once_and_leaves_the_rest() {
    use crate::als_warp_modes::{WarpModeFields, write};
    let f = WarpModeFields { warp_mode: 6, settings: WarpModeSettings::default(), pitch_coarse: 2.0, pitch_fine: 25.0 };
    let clip = r#"<AudioClip Id="0"><FileRef><Path Value="a.wav"/></FileRef></AudioClip>"#;
    let xml = format!("<Ableton>{clip}{clip}</Ableton>");

    // no matching path: the XML is byte-identical
    assert_eq!(write(&xml, &[("nope.wav".to_string(), f.clone())]), xml);

    // one entry writes one clip (the first with that path); the second is left alone
    let out = write(&xml, &[("a.wav".to_string(), f)]);
    assert_eq!(out.matches("<WarpMode").count(), 1);
    assert!(out.contains("<PitchCoarse Value=\"2\" />") && out.contains("<PitchFine Value=\"25\" />"));

    // an empty path matches the first clip that has none
    let pathless = "<Ableton><AudioClip Id=\"0\"></AudioClip></Ableton>".to_string();
    let out = write(&pathless, &[("".to_string(), WarpModeFields { warp_mode: 0, settings: WarpModeSettings::default(), pitch_coarse: 0.0, pitch_fine: 0.0 })]);
    assert!(out.contains("<WarpMode Value=\"0\" />"), "{out}");

    // unterminated clips are preserved verbatim, not duplicated or dropped
    for broken in ["<Ableton><AudioClip", "<Ableton><AudioClip Id=\"0\"><FileRef>"] {
        assert_eq!(write(broken, &[("a.wav".to_string(), WarpModeFields { warp_mode: 0, settings: WarpModeSettings::default(), pitch_coarse: 0.0, pitch_fine: 0.0 })]), broken);
    }
    assert_eq!(write("<Ableton/>", &[]), "<Ableton/>");
}
