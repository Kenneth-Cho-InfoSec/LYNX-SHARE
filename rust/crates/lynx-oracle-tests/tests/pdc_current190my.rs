//! Translation of `details190my_current_track_pdc` from `tests/Details190myTests.inc`, against the
//! public `compute_pdc` plan. The C++ fixture is `latency165::impulses (2, false)` (MixerLatency165
//! Tests.inc) plus `mixerops::addCurrentTrack`; both are rebuilt here from the public song model.
//! Skipped: nothing else in that file (its one case is translated whole). The C++ computePdc
//! overloads without a source / in-between default to no source, passed as -1 here.

use lynx_core::cowvector::CowVector;
use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_core::song::mixerops::add_current_track;
use lynx_core::song::pdc::{compute_pdc, insert_effects_latency};
use lynx_core::song::{ChannelDef, InstrumentKind, Song};

#[test]
fn details190my_current_track_pdc() {
    // latency165::impulses (2, false): channel c -> insert c + 1, all to the Master
    let mut s = Song::default();
    s.mixer = CowVector::from_vec(Song::default_mixer(2));
    for i in 0..2 {
        s.channels.push(ChannelDef {
            instrument: InstrumentKind::Sampler,
            sample_path: "impulse".to_string(),
            volume: 1.0,
            mixer_track: i + 1,
            ..Default::default()
        });
    }
    let c = add_current_track(&mut s);
    assert_eq!(c, 3);
    s.mixer.edit()[c as usize].effects.push(EffectSlot { kind: EffectKind::Eq, ..Default::default() });
    let slots: Vec<Vec<i32>> = vec![vec![], vec![], vec![], vec![64]];

    let plan = compute_pdc(&s, &[0, 0], &slots, 48000.0, -1); // (no source)
    assert_eq!(plan.current_latency, 64);
    assert_eq!(plan.total, 0);
    assert_eq!(plan.out_lat[1], 0);
    assert_eq!(plan.send_delay[2][0], 0);

    let plan = compute_pdc(&s, &[0, 0], &slots, 48000.0, 1); // insert 1 selected
    assert_eq!(plan.out_lat[1], 64);
    assert_eq!(plan.in_align[0], 64);
    assert_eq!(plan.total, 64);
    assert_eq!(plan.send_delay[1][0], 0);
    assert_eq!(plan.send_delay[2][0], 64);
    assert_eq!(plan.level_lag[1], 0);
    assert_eq!(insert_effects_latency(&plan, &s, 1, 48000.0), 0);
    assert_eq!(plan.slot_input[c as usize].len(), 1);
    assert_eq!(plan.slot_input[c as usize][0], 0);

    let plan = compute_pdc(&s, &[0, 0], &slots, 48000.0, 0); // the Master (or C itself) selected
    assert_eq!(plan.total, 64);
    assert_eq!(plan.out_lat[1], 0);
    assert_eq!(plan.send_delay[2][0], 0);
    assert_eq!(plan.send_delay[1][0], 0);

    let plan = compute_pdc(&s, &[0, 0], &slots, 48000.0, c); // (never C on itself)
    assert_eq!(plan.total, 0);

    // bypassed: no latency
    s.mixer.edit()[c as usize].effects.edit()[0].enabled = false;
    let plan = compute_pdc(&s, &[0, 0], &slots, 48000.0, 1);
    assert_eq!(plan.total, 0);
    assert_eq!(plan.current_latency, 0);
}
