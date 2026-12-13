//! Translation of three cases of `tests/AudioEditToolsTests.inc`:
//! `audioedittools_envelope_eval_and_point_tools_round165l`, `audioedittools_smooth_filter_sequence_round165l`
//! and `eventedit_to_automation_points_round165l`.
//! Skipped: the rendering / spectral cases (they need sample documents and DSP fixtures beyond a simple setup).

use lynx_core::song::automation::{PatternEvent, PatternEvents};
use lynx_core::song::eventedit::to_automation_points;
use lynx_engine::audio_edit::{EnvPoint, Envelope};
use lynx_engine::audio_edit_tools::{
    create_sequence, decimate_points, filter_envelope, flip_levels, normalize_levels, scale_levels, smooth_up,
    SequenceSettings,
};

fn point(x: f64, y: f64) -> EnvPoint {
    EnvPoint { x, y, tension: 0.0 }
}

#[test]
fn audioedittools_envelope_eval_and_point_tools_round165l() {
    let mut e = Envelope { points: vec![point(0.0, 0.0), point(0.5, 1.0), point(1.0, 0.0)] };
    assert!((e.at(0.25) - 0.5).abs() < 1e-9);
    assert!((e.at(0.75) - 0.5).abs() < 1e-9);
    e.points[1].tension = 0.5; // slow start on the rising segment
    assert!(e.at(0.25) < 0.5);

    let mut f = Envelope::flat(0.5);
    scale_levels(&mut f, 0.0, 2.0, 0.0, 0.0); // multiply x2 around 0
    assert!((f.points[0].y - 1.0).abs() < 1e-9);
    scale_levels(&mut f, 0.0, 1.0, -0.25, 0.0);
    assert!((f.points[0].y - 0.75).abs() < 1e-9);
    flip_levels(&mut f);
    assert!((f.points[0].y - 0.25).abs() < 1e-9);

    let mut g = Envelope { points: vec![point(0.0, 0.2), point(0.5, 0.4), point(1.0, 0.6)] };
    normalize_levels(&mut g);
    assert!(g.points[0].y.abs() < 1e-9 && (g.points[2].y - 1.0).abs() < 1e-9);

    // decimation removes the collinear middle point but keeps the corner
    let mut h = Envelope { points: vec![point(0.0, 0.0), point(0.25, 0.25), point(0.5, 0.5), point(0.75, 0.0), point(1.0, 0.0)] };
    decimate_points(&mut h, 0.5);
    assert_eq!(h.points.len(), 4);
    assert!((h.points[1].x - 0.5).abs() < 1e-9);
    decimate_points(&mut h, 0.0); // threshold 0 keeps everything
    assert_eq!(h.points.len(), 4);
}

#[test]
fn audioedittools_smooth_filter_sequence_round165l() {
    // a step 0 -> 1 at x = 0.5: smooth up with a long attack rises gradually
    let step = Envelope { points: vec![point(0.0, 0.0), point(0.5, 0.0), point(0.5, 1.0), point(1.0, 1.0)] };
    let mut s = step.clone();
    smooth_up(&mut s, 0.5, 0.5, 0.5, 0.5, 0.0, 0.2);
    assert!(s.at(0.52) < 0.5);
    assert!(s.at(0.99) > 0.9);
    assert!(s.at(0.4) < 0.01);

    let mut f = step.clone();
    filter_envelope(&mut f, &Envelope::default(), 0.3, 0.0, 0.1);
    assert!(f.at(0.45) > 0.02 && f.at(0.55) < 0.98); // blurred around the step
    assert!(f.at(0.05) < 0.01 && f.at(0.95) > 0.99);

    let mut q = SequenceSettings::new();
    q.levels = vec![1.0, 0.5];
    q.breaks = vec![false, true];
    q.steps_per_unit = 2;
    let seq = create_sequence(&q, 2.0); // 4 steps of 1/4
    assert!(seq.at(0.125 * 0.3) > 0.5); // inside step 0's gate
    assert!(seq.at(0.25 + 0.05) < 1e-6); // step 1 is a break
    assert!(seq.at(0.5 + 0.05) > 0.5); // step 2 = level 1 again
}

#[test]
fn eventedit_to_automation_points_round165l() {
    let mut lane = PatternEvents::default();
    // a ramp of events (0, 0.1, ..., 0.9) every 24 ticks, then a hold
    for i in 0..10 {
        lane.events.push(PatternEvent { tick: i * 24, value: i as f32 * 0.1 });
    }
    let exact = to_automation_points(&lane, 1.0);
    assert_eq!(exact.len(), 19); // a step (two points) per change, plus the first
    assert_eq!((exact.first().unwrap().tick, exact.last().unwrap().tick), (0, 9 * 24));
    let simple = to_automation_points(&lane, 0.4);
    assert!(simple.len() < 6);
    assert!((simple.last().unwrap().value - 0.9).abs() < 1e-6);
}
