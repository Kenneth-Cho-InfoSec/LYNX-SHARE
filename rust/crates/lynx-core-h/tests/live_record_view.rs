//! Ported from `tests/Rec177dTests.inc` (the `liverec::audioSpan` and `liverec::LivePeaks` checks; the
//! `takes::place` comparison needs the C++ takes module, which is not in this crate).

use lynx_core_h::live_record_view::{audio_span, LivePeaks};

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn audio_span_maps_frames_as_the_placement_does() {
    // linear: the first frame sounds one latency before the transport position it arrived at
    let tps = 0.04; // ticks a sample
    let mut s = audio_span(1000.0, 48000, tps, 480, -1, 0);
    assert!(s.valid());
    assert!(near(s.start, 1000.0 - 480.0 * tps, 1e-9));
    assert!(near(s.length, 48000.0 * tps, 1e-9));
    assert_eq!(s.first_frame, 0.0);

    // a loop pass: from the loop start, from the wrap frame plus the latency
    s = audio_span(1000.0, 48000, tps, 480, 30000, 3840);
    assert!(s.start == 3840.0 && s.first_frame == 30480.0);
    assert!(near(s.length, (48000.0 - 30480.0) * tps, 1e-9));

    // before the song start: cut at 0
    s = audio_span(5.0, 48000, tps, 480, -1, 0);
    assert!(s.start == 0.0 && near(s.first_frame - 480.0 + 5.0 / tps, 0.0, 1e-6));

    // nothing recorded yet: nothing shown
    assert!(!audio_span(-1.0, 100, tps, 0, -1, 0).valid());
    assert!(!audio_span(10.0, 0, tps, 0, -1, 0).valid());
}

#[test]
fn live_peaks_follow_the_take() {
    let p = LivePeaks::new();
    let per = LivePeaks::FRAMES_PER_PEAK as usize;
    let mut l = vec![0.0f32; per * 4];
    let mut r = vec![0.0f32; per * 4];
    l[per + 3] = -0.5; // peak 1, left
    r[per * 3 + 7] = 0.9; // peak 3, right
    let data = [Some(l.as_slice()), Some(r.as_slice())];
    p.append(&data, (per * 4 - 10) as i32); // the last peak is not whole yet
    assert_eq!(p.size(), (per * 4 - 10) as i64);
    let mut out = [0.0f32; 4];
    p.read(0.0, per as f64, 4, &mut out);
    assert!(out[0] == 0.0 && out[1] == 0.5 && out[2] == 0.0 && out[3] == 0.9); // (the newest, still pending, shows)
    // coarser columns take the largest
    let mut two = [0.0f32; 2];
    p.read(0.0, 2.0 * per as f64, 2, &mut two);
    assert!(two[0] == 0.5);
    // past what was recorded: silence
    let mut past = [1.0f32; 1];
    p.read(100.0 * per as f64, per as f64, 1, &mut past);
    assert!(past[0] == 0.0);
    // mono takes, null input: no crash
    let mono = [Some(l.as_slice())];
    p.append(&mono, 10);
    p.append(&[], 10);
    assert_eq!(p.size(), (per * 4) as i64);
}

#[test]
fn live_peaks_max_peak_includes_the_pending_frames() {
    let p = LivePeaks::new();
    let per = LivePeaks::FRAMES_PER_PEAK as usize;
    assert_eq!(p.max_peak(), 0.0);
    // half a peak: only the pending frames hold the value
    let half = vec![0.7f32; per / 2];
    p.append(&[Some(half.as_slice())], (per / 2) as i32);
    assert_eq!(p.max_peak(), 0.7);
    // a whole louder peak, then silence: the loudest stays
    let loud = vec![0.9f32; per];
    p.append(&[Some(loud.as_slice())], per as i32);
    let quiet = vec![0.0f32; per];
    p.append(&[Some(quiet.as_slice())], per as i32);
    assert_eq!(p.max_peak(), 0.9);
}

#[test]
fn append_ignores_null_channels_and_empty_input() {
    let p = LivePeaks::new();
    let per = LivePeaks::FRAMES_PER_PEAK;
    p.append(&[], 10);
    p.append(&[None], 0);
    p.append(&[None], -5);
    assert_eq!(p.size(), 0);
    // a null channel is skipped but its frames still count
    p.append(&[None], per);
    assert_eq!(p.size(), per as i64);
    let mut out = [1.0f32; 1];
    p.read(0.0, per as f64, 1, &mut out);
    assert_eq!(out[0], 0.0);
}

#[test]
fn read_windows_are_half_open_and_clamp_to_the_take() {
    let p = LivePeaks::new();
    let per = LivePeaks::FRAMES_PER_PEAK as usize;
    for (i, v) in [0.1f32, 0.2, 0.3, 0.4].iter().enumerate() {
        let mut buf = vec![0.0f32; per];
        buf[i] = *v;
        p.append(&[Some(buf.as_slice())], per as i32);
    }
    let mut all = [0.0f32; 4];
    p.read(0.0, per as f64, 4, &mut all);
    assert_eq!(all, [0.1, 0.2, 0.3, 0.4]);
    // a window across a peak boundary takes both
    let mut across = [0.0f32; 1];
    p.read(per as f64 / 2.0, per as f64, 1, &mut across);
    assert_eq!(across[0], 0.2);
    // a window smaller than a peak still shows that peak
    p.read(0.0, 1.0, 1, &mut across);
    assert_eq!(across[0], 0.1);
    // past the take: silence; a short out slice is left alone past its end
    let mut past = [1.0f32; 1];
    p.read(100.0 * per as f64, per as f64, 1, &mut past);
    assert_eq!(past[0], 0.0);
    let mut short = [1.0f32; 1];
    p.read(0.0, per as f64, 2, &mut short);
    assert_eq!(short[0], 0.1);
}

#[test]
fn the_pending_frames_show_only_in_the_newest_column() {
    let p = LivePeaks::new();
    let per = LivePeaks::FRAMES_PER_PEAK as usize;
    let mut buf = vec![0.0f32; per];
    buf[0] = 0.5;
    p.append(&[Some(buf.as_slice())], per as i32);
    let tail = vec![0.8f32; per / 2];
    p.append(&[Some(tail.as_slice())], (per / 2) as i32);
    let mut out = [0.0f32; 2];
    p.read(per as f64, per as f64, 2, &mut out);
    assert_eq!(out[0], 0.8); // the pending frames, no whole peak in [1, 2)
    assert_eq!(out[1], 0.0); // from 2.0 is not < available + 1
    // a column that stops exactly at the take's end does not include the pending
    let mut exact = [0.0f32; 1];
    p.read(0.0, per as f64, 1, &mut exact);
    assert_eq!(exact[0], 0.5);
}

#[test]
fn audio_span_edges_follow_the_header() {
    let tps = 0.04;
    // an invalid request keeps the ticks and shows nothing
    let s = audio_span(10.0, 100, 0.0, 0, -1, 0);
    assert!(!s.valid() && s.ticks_per_sample == 0.0 && s.start == 0.0);
    assert!(!audio_span(0.0, 100, -tps, 0, -1, 0).valid());
    // start 0 is not "before the song"
    let s = audio_span(0.0, 1000, tps, 0, -1, 0);
    assert_eq!(s.start, 0.0);
    assert!(near(s.length, 1000.0 * tps, 1e-12));
    // a negative latency is not clamped outside the loop branch
    let s = audio_span(1000.0, 1000, tps, -100, -1, 0);
    assert!(near(s.start, 1000.0 + 100.0 * tps, 1e-9));
    // inside it, the frame is at the wrap, never before
    let s = audio_span(1000.0, 1000, tps, -100, 500, 3840);
    assert_eq!(s.first_frame, 500.0);
    // a wrap past the recorded frames: no length, not shown
    let s = audio_span(1000.0, 1000, tps, 0, 2000, 3840);
    assert!(!s.valid() && s.length == 0.0);
    // a loop start before the song is cut like any other start
    let s = audio_span(1000.0, 100000, tps, 0, 0, -100);
    assert_eq!(s.start, 0.0);
    assert!(near(s.first_frame, 100.0 / tps, 1e-6));
    assert!(near(s.length, 100000.0 * tps - 100.0, 1e-6));
}
