//! Framework tests for `lynx-instruments`: the ported `tests/*Tests.inc`
//! checks that cover framework types (sampler gain, host timeline, hosted
//! keys) and unit tests of the other framework pieces.

use std::sync::Arc;

use lynx_instruments::*;

// ---------------------------------------------------------------------------
// A stand-in engine, to exercise the trait's default methods

#[derive(Default)]
struct Spy {
    identity: NoteIdentity,
    ons: Vec<(i32, f32)>,
    offs: Vec<i32>,
    all_offs: i32,
    live_pitch: Option<f32>,
    prop: Option<(Prop, f32)>,
    renders: usize,
}

impl Instrument for Spy {
    fn prepare(&mut self, _sample_rate: f64) {}
    fn note_on(&mut self, key: i32, velocity: f32) {
        self.ons.push((key, velocity));
    }
    fn note_off(&mut self, key: i32) {
        self.offs.push(key);
    }
    fn all_notes_off(&mut self) {
        self.all_offs += 1;
    }
    fn render(&mut self, _l: &mut [f32], _r: &mut [f32], _n: usize, _gl: f32, _gr: f32) {
        self.renders += 1;
    }
    fn note_identity(&self) -> &NoteIdentity {
        &self.identity
    }
    fn note_identity_mut(&mut self) -> &mut NoteIdentity {
        &mut self.identity
    }
    fn set_live_pitch(&mut self, cents: f32) {
        self.live_pitch = Some(cents);
    }
    fn voice_property(&mut self, _key: i32, prop: Prop, value: f32) {
        self.prop = Some((prop, value));
    }
}

#[test]
fn instrument_defaults_match_the_cpp() {
    let mut s = Spy::default();
    s.note_on_at(60, 0.5, 1.0); // the default ignores the start and plays a note
    assert_eq!(s.ons, vec![(60, 0.5)]);
    s.note_on_midi(61, 0.4, 3);
    s.note_off_midi(61, 3);
    s.note_on_port(2, 62, 0.3, 4);
    s.note_off_port(2, 62, 4);
    assert_eq!(s.ons, vec![(60, 0.5), (61, 0.4), (62, 0.3)]);
    assert_eq!(s.offs, vec![61, 62]);

    s.cut();
    s.transport_stopped();
    s.panic();
    s.transport_reset();
    assert_eq!(s.all_offs, 4);

    s.pitch_bend(2.0);
    assert_eq!(s.wheel_cents(), 200.0);
    s.pitch_bend(f32::NAN);
    assert_eq!(s.wheel_cents(), 0.0);

    s.set_channel_pitch_now(30.0, -10.0);
    assert_eq!(s.live_pitch, Some(20.0));

    s.note_expression(60, Prop::Pitch, 10.0, 5.0);
    assert_eq!(s.prop, Some((Prop::Pitch, 15.0)));
    s.note_expression(60, Prop::ModX, 10.0, 5.0);
    assert_eq!(s.prop, Some((Prop::ModX, 10.0)));
}

#[test]
fn note_ids_own_their_voices() {
    let mut s = Spy::default();
    s.set_next_note_id(7);
    assert_eq!(s.starting_note_id(), 7);
    s.set_next_note_off_id(7);
    assert_eq!(s.ending_note_id(), 7);
    assert!(s.ends_voice(60, 7, 60));
    assert!(!s.ends_voice(60, 7, 61)); // another key
    assert!(!s.ends_voice(60, 8, 60)); // an earlier note of the key
    s.set_next_note_off_id(0);
    assert!(s.ends_voice(60, 8, 60)); // no id: every voice of the key ends
}

#[test]
fn key_owners_keep_the_last_note() {
    let mut k = KeyOwners::default();
    assert!(k.ends(60, 0)); // nothing known: any off ends it
    k.start(60, 11);
    assert!(!k.ends(60, 9));
    assert!(k.ends(60, 11));
    k.start(60, 12); // a second note takes the key over
    assert!(!k.ends(60, 11));
    assert!(k.ends(60, 12));
    assert!(k.ends(60, 0));
    k.start(-1, 5); // out of range: ignored, no panic
    k.start(128, 5);
    assert!(k.ends(-1, 9) && k.ends(128, 9));
}

// ---------------------------------------------------------------------------
// tests/Feat132Tests.inc: feat132_sampler_gain_factor

#[test]
fn feat132_sampler_gain_factor() {
    assert_eq!(sampler_gain(0.0), 1.0);
    assert!((sampler_gain(6.0206) - 2.0).abs() < 1e-3);
    assert!((sampler_gain(-6.0206) - 0.5).abs() < 1e-3);
    assert_eq!(sampler_gain(60.0), sampler_gain(24.0));
    assert_eq!(sampler_gain(-99.0), sampler_gain(-24.0));
    assert_eq!(sampler_gain(f32::NAN), 1.0);
    assert_eq!(lynx_core::song::SamplerSettings::default().gain_db, 0.0);
}

// ---------------------------------------------------------------------------
// tests/Latency356teTests.inc: latency356te_tick_late

#[test]
fn latency356te_tick_late() {
    let t = HostTimeline::default();
    t.tick.store(100.0);
    t.ticks_per_sample.store(0.04);
    assert_eq!(t.tick_late(0, 0), t.tick_at(0));
    assert_eq!(t.tick_late(17, 0), t.tick_at(17));
    assert_eq!(t.tick_late(17, -5), t.tick_at(17));
    assert!((t.tick_late(0, 500) - 80.0).abs() < 1e-9);
    assert!((t.tick_late(100, 500) - 84.0).abs() < 1e-9);
    t.ticks_per_sample.store(0.0);
    assert_eq!(t.tick_late(0, 500), 100.0);
    t.ticks_per_sample.store(0.04);
    t.tick.store(4.0);
    assert!((t.tick_late(0, 500) + 16.0).abs() < 1e-9);
    t.wrap_at.store(960.0);
    t.wrap_to.store(0.0);
    assert!((t.tick_late(0, 500) + 16.0).abs() < 1e-9);
    t.passed_wrap.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!((t.tick_late(0, 500) - 944.0).abs() < 1e-9);
    assert!((t.tick_late(0, 50) - 2.0).abs() < 1e-9);
    t.tick.store(950.0);
    t.passed_wrap.store(false, std::sync::atomic::Ordering::Relaxed);
    assert!((t.tick_late(300, 100) - 958.0).abs() < 1e-9);
    assert!((t.tick_late(400, 100) - 2.0).abs() < 1e-9);
    assert!((t.tick_at(400) - 6.0).abs() < 1e-9);
    t.tick.store(490.0);
    t.wrap_to.store(480.0);
    t.passed_wrap.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!((t.tick_late(0, 500) - 950.0).abs() < 1e-9);
    assert_eq!(t.tick_late(0, 20000), 480.0);
}

// ---------------------------------------------------------------------------
// tests/Issues190llTests.inc: the wrap in tickAt

#[test]
fn tick_at_follows_a_wrap() {
    let t = HostTimeline::default();
    let length = 3840.0;
    let tps = 0.1;
    t.ticks_per_sample.store(tps);
    t.tick.store(length - 79.0 * tps);
    t.wrap_at.store(length);
    t.wrap_to.store(0.0);
    assert!((t.tick_at(78) - (length - tps)).abs() < 1e-6);
    assert!(t.tick_at(79).abs() < 1e-6);
    assert!((t.tick_at(512) - 433.0 * tps).abs() < 1e-6);
    t.wrap_at.store(0.0);
    assert!((t.tick_at(79) - length).abs() < 1e-6);
}

#[test]
fn host_block_clock_counts_within_a_chunk() {
    let mut c = HostBlockClock::new();
    assert_eq!(c.start(5), 0);
    c.advance(128);
    assert_eq!(c.start(5), 128);
    assert_eq!(c.start(6), 0); // a new chunk starts over
    c.advance(7);
    assert_eq!(c.offset, 7);
}

// ---------------------------------------------------------------------------
// tests/Issue32cTests.inc: issue32c_hosted_keys_release_each_held_key_once

#[test]
fn issue32c_hosted_keys_release_each_held_key_once() {
    let mut keys = HostedKeys::default();
    keys.set(0, 60, true);
    keys.set(0, 64, true);
    keys.set(3, 127, true);
    keys.set(0, 64, false);
    keys.set(16, 10, true); // out of range: ignored
    keys.set(0, 128, true);
    assert!(keys.held(0, 60) && !keys.held(0, 64) && keys.held(3, 127) && keys.any());
    let mut offs = Vec::new();
    keys.release_all(|ch, key| offs.push((ch, key)));
    assert_eq!(offs, vec![(0, 60), (3, 127)]);
    assert!(!keys.any());
    offs.clear();
    keys.release_all(|ch, key| offs.push((ch, key)));
    assert!(offs.is_empty()); // nothing twice
}

// ---------------------------------------------------------------------------
// Sample views, noise, flags and the registry

#[test]
fn sample_data_views() {
    let mut s = SampleData::new();
    s.left = vec![1.0, 2.0, 3.0];
    assert_eq!(s.frames(), 3);
    assert_eq!(s.left_data(), &[1.0, 2.0, 3.0]);
    assert_eq!(s.right_data(), &[1.0, 2.0, 3.0]); // mono: right is left
    assert!(!s.is_stereo());
    s.right = vec![4.0, 5.0, 6.0];
    assert!(s.is_stereo());
    assert_eq!(s.right_data(), &[4.0, 5.0, 6.0]);

    let mut m = SampleData::new();
    m.mapped_left = Some(Arc::from([7.0f32, 8.0]));
    assert!(m.is_mapped());
    assert_eq!(m.frames(), 2);
    assert_eq!(m.left_data(), &[7.0, 8.0]);
    assert_eq!(m.right_data(), &[7.0, 8.0]);
    assert!(!m.is_stereo());
    m.mapped_right = Some(Arc::from([9.0f32, 10.0]));
    assert!(m.is_stereo());
    assert_eq!(m.right_data(), &[9.0, 10.0]);
}

#[test]
fn noise_is_the_cpp_xorshift() {
    let mut n = Noise::new();
    for want in [-0.940663022454828f64, 0.16684396704658866, 0.5635057408362627, -0.9867042787373066] {
        assert!((n.next() as f64 - want).abs() < 1e-7);
    }
    let mut a = Noise::new();
    let mut b = Noise::new();
    for _ in 0..100 {
        assert_eq!(a.next(), b.next());
    }
}

#[test]
fn render_flags_round_trip() {
    let was_offline = offline_rendering();
    set_offline_rendering(true);
    assert!(offline_rendering());
    set_offline_rendering(false);
    assert!(!offline_rendering());
    set_offline_rendering(was_offline);

    set_hq_for_all_plugins(true);
    assert!(hq_for_all_plugins());
    set_hq_for_all_plugins(false);

    let lanes = synth_voice_lanes();
    set_synth_voice_lanes(!lanes);
    assert_eq!(synth_voice_lanes(), !lanes);
    set_synth_voice_lanes(lanes);

    let accurate = sample_accurate_automation();
    set_sample_accurate_automation(!accurate);
    assert_eq!(sample_accurate_automation(), !accurate);
    set_sample_accurate_automation(accurate);
}

fn spy_factory(_sample: Option<Arc<SampleData>>) -> Option<Box<dyn Instrument>> {
    Some(Box::new(Spy::default()))
}

#[test]
fn registry_builds_framework_instruments_and_engines() {
    use lynx_core::song::InstrumentKind;
    // MIDI Out and Layer are silent by nature, not by a stub
    let midi = make_instrument(InstrumentKind::MidiOut, None).unwrap();
    assert!(midi.idle());
    let layer = make_instrument(InstrumentKind::Layer, None).unwrap();
    assert!(layer.idle());
    // the built-in synth exists without an engine registration
    assert!(make_instrument(InstrumentKind::Synth, None).is_some());
    assert!(has_instrument(InstrumentKind::Synth));
    // a registered engine factory overrides the built-in
    register_instrument(InstrumentKind::Synth, Some(spy_factory));
    let mut synth = make_instrument(InstrumentKind::Synth, None).unwrap();
    synth.note_on(60, 0.5);
    register_instrument(InstrumentKind::Synth, None);
    assert!(has_instrument(InstrumentKind::Synth)); // the built-in is still there
    // an exotic kind without an engine is the documented trait boundary
    assert!(make_instrument(InstrumentKind::Sytrus, None).is_none());
    assert!(!has_instrument(InstrumentKind::Sytrus));

    fn zoned(_zones: Vec<LoadedZone>) -> Option<Box<dyn Instrument>> {
        Some(Box::new(Spy::default()))
    }
    assert!(make_zoned_sampler(Vec::new()).is_some()); // the built-in zoned sampler
    register_zoned_sampler(Some(zoned));
    assert!(make_zoned_sampler(Vec::new()).is_some());
    register_zoned_sampler(None);
    assert!(make_zoned_sampler(Vec::new()).is_some());
}
