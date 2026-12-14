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
