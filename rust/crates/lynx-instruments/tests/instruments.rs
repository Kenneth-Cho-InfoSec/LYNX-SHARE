//! Engine tests ported from `tests/LynxDrums190syTests.inc`,
//! `tests/EnvController162Tests.inc`, `tests/Sampler162Tests.inc` and
//! `tests/SynthLanes190gpTests.inc` (the parts that cover these engines).

use std::sync::Arc;

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::{ChannelDef, SampleZone};
use lynx_instruments::*;

fn energy(a: &[f32]) -> f64 {
    a.iter().map(|x| (*x as f64) * (*x as f64)).sum()
}

fn freq_est(x: &[f32], sr: f64) -> f64 {
    // zero crossings in the second quarter, x2 for sine-like waves
    let start = x.len() / 4;
    let end = x.len() / 2;
    let mut crossings = 0usize;
    for i in (start + 1)..end {
        if (x[i - 1] < 0.0 && x[i] >= 0.0) || (x[i - 1] > 0.0 && x[i] <= 0.0) {
            crossings += 1;
        }
    }
    crossings as f64 * sr / ((end - start) as f64) * 0.5
}

fn render_block(inst: &mut dyn Instrument, n: usize) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    inst.render(&mut l.clone(), &mut r.clone(), 0, 1.0, 1.0);
    inst.render(&mut l, &mut r, n, 1.0, 1.0);
    (l, r)
}

// ---------------------------------------------------------------------------
// tests/LynxDrums190syTests.inc

const HITS: [(usize, f32, f32, f32); 8] = [
    (0, 1.0, 0.0, 0.0),
    (3000, 0.6, 0.0, 0.0),
    (3100, 0.8, -0.5, 0.0),
    (9000, 0.9, 0.3, 250.0),
    (9050, 0.4, 0.0, -700.0),
    (9100, 1.0, 0.0, 0.0),
    (9150, 0.7, 1.0, 0.0),
    (30000, 1.0, 0.0, 0.0),
];

fn drum_render(kind: InstrumentKind, rate: f64, length: usize, block: usize, channel: Option<&ChannelDef>) -> Vec<f32> {
    let mut d = DrumInstrument::new(kind);
    if let Some(c) = channel {
        d.configure(c, 120.0);
    }
    d.prepare(rate);
    let mut out = vec![0.0; length * 2];
    let mut next = 0;
    let mut pos = 0;
    while pos < length {
        let n = block.min(length - pos);
        while next < HITS.len() && HITS[next].0 < pos + n {
            let (_, vel, pan, cents) = HITS[next];
            d.set_next_note_expression(pan, cents, false);
            d.note_on(60, vel);
            next += 1;
        }
        let mut l = vec![0.0; block];
        let mut r = vec![0.0; block];
        d.render(&mut l, &mut r, n, 0.8, 0.7);
        for i in 0..n {
            out[2 * (pos + i)] = l[i];
            out[2 * (pos + i) + 1] = r[i];
        }
        pos += block;
    }
    out
}

#[test]
fn drums190sy_tables_ranges_and_exact_defaults() {
    assert_eq!(drum_params(InstrumentKind::Kick).len(), 5);
    assert_eq!(drum_params(InstrumentKind::Snare).len(), 8);
    assert_eq!(drum_params(InstrumentKind::Clap).len(), 5);
    assert_eq!(drum_params(InstrumentKind::Hat).len(), 3);
    assert!(drum_params(InstrumentKind::Synth).is_empty());
    assert!(!is_drum(InstrumentKind::Fruitkick));
    for kind in [InstrumentKind::Kick, InstrumentKind::Snare, InstrumentKind::Clap, InstrumentKind::Hat] {
        let mut c = ChannelDef { instrument: kind, ..Default::default() };
        let mut previous = -1;
        for p in drum_params(kind) {
            assert!(p.index > previous && (p.index as usize) < PARAM_COUNT);
            previous = p.index;
            let d = default_value(kind, p.index);
            assert!(d.is_finite() && d >= p.low && d <= p.high, "{kind:?} param {}", p.index);
            assert_eq!(drum_value(&c, p.index), d); // empty reads as the default
        }
        for p in drum_params(kind) {
            assert!(set_drum_value(&mut c, p.index, p.high * 10.0));
            assert_eq!(drum_value(&c, p.index), p.high); // clamped
        }
        assert_eq!(c.model_params.len(), PARAM_COUNT);
        for i in 0..PARAM_COUNT as i32 {
            if !default_value(kind, i).is_finite() {
                assert!(!set_drum_value(&mut c, i, 1.0));
            }
        }
    }
    let s = settings_of(InstrumentKind::Snare, &[]);
    assert_eq!(s.max_hz - s.min_hz, 60.0);
    assert_eq!(s.min_hz, 180.0);
    assert_eq!(s.amp_decay_ms / 1000.0, 0.22);
    assert_eq!(s.pitch_decay_ms / 1000.0, 0.03);
    assert_eq!((s.body, s.snap, s.high_pass, s.level), (0.5, 0.7, 0.85, 1.0));
    let k = settings_of(InstrumentKind::Kick, &[]);
    assert_eq!(k.max_hz - k.min_hz, 110.0);
    assert_eq!(k.min_hz, 45.0);
    assert_eq!(k.amp_decay_ms / 1000.0, 0.45);
    assert_eq!(k.pitch_decay_ms / 1000.0, 0.08);
    let c = settings_of(InstrumentKind::Clap, &[]);
    assert_eq!(c.snaps as f64 * c.spread_ms, 30.0);
    assert_eq!(c.spread_ms, 10.0);
    assert_eq!(c.amp_decay_ms / 1000.0, 0.3);
    assert_eq!(settings_of(InstrumentKind::Hat, &[]).amp_decay_ms / 1000.0, 0.06);
}

#[test]
fn drums190sy_defaults_play_and_parameters_move_the_sound() {
    for kind in [InstrumentKind::Kick, InstrumentKind::Snare, InstrumentKind::Clap, InstrumentKind::Hat] {
        for rate in [44100.0, 48000.0, 96000.0] {
            for block in [64usize, 512] {
                assert!(energy(&drum_render(kind, rate, 48000, block, None)) > 1.0, "{kind:?} {rate} {block}");
                // configured from an empty channel (mode 1) and with defaults written (mode 2): identical
                let empty = ChannelDef { instrument: kind, ..Default::default() };
                let plain = drum_render(kind, rate, 48000, block, None);
                assert_eq!(plain, drum_render(kind, rate, 48000, block, Some(&empty)));
                let mut written = ChannelDef { instrument: kind, ..Default::default() };
                for p in drum_params(kind) {
                    assert!(set_drum_value(&mut written, p.index, default_value(kind, p.index)));
                }
                assert_eq!(plain, drum_render(kind, rate, 48000, block, Some(&written)));
            }
        }
        let base = drum_render(kind, 44100.0, 30000, 256, None);
        for p in drum_params(kind) {
            let d = default_value(kind, p.index);
            let mut c = ChannelDef { instrument: kind, ..Default::default() };
            let moved = if (d - p.high).abs() > (d - p.low).abs() { p.high } else { p.low };
            assert!(set_drum_value(&mut c, p.index, moved));
            assert_ne!(base, drum_render(kind, 44100.0, 30000, 256, Some(&c)), "{kind:?} param {}", p.index);
        }
        let mut silent = ChannelDef { instrument: kind, ..Default::default() };
        assert!(set_drum_value(&mut silent, param::LEVEL, 0.0));
        assert_eq!(energy(&drum_render(kind, 44100.0, 30000, 256, Some(&silent))), 0.0);
        let mut longer = ChannelDef { instrument: kind, ..Default::default() };
        assert!(set_drum_value(&mut longer, param::AMP_DECAY, default_value(kind, param::AMP_DECAY) * 3.0));
        let tail = |v: &[f32]| energy(&v[2 * 2205..2 * 3000]);
        assert!(tail(&drum_render(kind, 44100.0, 3000, 256, Some(&longer))) > tail(&drum_render(kind, 44100.0, 3000, 256, None)));
    }
}

#[test]
fn drums190sy_automation_moves_the_engine_live() {
    let mut kick = make_instrument(InstrumentKind::Kick, None).unwrap();
    kick.prepare(44100.0);
    kick.note_on(60, 1.0);
    let (l, _) = render_block(&mut *kick, 256);
    assert!(energy(&l) > 0.0);
    kick.set_parameter(param::LEVEL, 0.0); // Level 0 %
    let (l, _) = render_block(&mut *kick, 256);
    assert!(l.iter().all(|x| *x == 0.0));
    kick.set_parameter(param::SNAPS, 1.0); // not a kick parameter: ignored
    kick.set_parameter(param::LEVEL, 0.5); // 100 %
    let (l, _) = render_block(&mut *kick, 256);
    assert!(l.iter().any(|x| *x != 0.0));
    kick.all_notes_off();
    assert!(kick.idle());
}

// ---------------------------------------------------------------------------
// tests/EnvController162Tests.inc

fn line(a: f32, b: f32) -> ControllerCurve {
    let mut c = ControllerCurve::default();
    c.count = 2;
    c.time[0] = 0.0;
    c.time[1] = 1.0;
    c.level[0] = a;
    c.level[1] = b;
    c
}

fn near(x: f64, want: f64, tol: f64) -> bool {
    (x - want).abs() <= tol
}

#[test]
fn envelope_controller_velocity_input_and_lfo_rate() {
    assert!(near(controller_velocity_input(0.0) as f64, 0.0, 1e-6));
    assert!(near(controller_velocity_input(1.0) as f64, 0.9918, 2e-3));
    assert!(near(controller_velocity_input(100.0 / 128.0) as f64, 0.775, 2e-3));
    assert!(controller_velocity_input(0.3) < controller_velocity_input(0.6));
    let mut a = ControllerArticulator::default();
    a.lfo_speed = 40898;
    assert!(near(1.0 / controller_lfo_rate(&a), 2.0, 2e-3));
    a.lfo_speed = 65536;
    assert!(near(1.0 / controller_lfo_rate(&a), 0.0625, 1e-4));
}

#[test]
fn envelope_controller_lfo_wave_shapes() {
    let mut a = ControllerArticulator::default();
    assert!(near(controller_lfo_wave(&a, 0.0) as f64, 1.0, 1e-6));
    assert!(near(controller_lfo_wave(&a, 0.25) as f64, 0.0, 1e-6));
    assert!(near(controller_lfo_wave(&a, 0.5) as f64, -1.0, 1e-3));
    assert!(near(controller_lfo_wave(&a, 0.75) as f64, 0.0, 1e-6));
    assert!(near(controller_lfo_wave(&a, 1.25) as f64, 0.0, 1e-6));
    let start = controller_lfo_start_phase(&a);
    assert!(near(controller_lfo_wave(&a, start) as f64, 0.0, 1e-3));
    assert!(controller_lfo_wave(&a, start + 0.05) > 0.1);
    a.lfo_skew = 64;
    assert!(near(controller_lfo_wave(&a, 0.25) as f64, -1.0, 1e-3));
    assert!(near(controller_lfo_wave(&a, 0.125) as f64, 0.0, 1e-3));
    assert!(controller_lfo_wave(&a, 0.5) > -0.5);
    a.lfo_skew = 0;
    a.lfo_pulse_width = 64;
    assert!(near(controller_lfo_wave(&a, 0.9) as f64, 1.0, 1e-6));
    assert!(near(controller_lfo_wave(&a, 0.25) as f64, -1.0, 1e-3));
    a.lfo_pulse_width = 0;
    a.lfo_tension = 64;
    let bent = controller_lfo_wave(&a, 0.125);
    assert!(bent > 0.6 && bent < 1.0);
    a.lfo_tension = -64;
    let pulled = controller_lfo_wave(&a, 0.125);
    assert!(pulled > 0.0 && pulled < 0.4);
    assert!(near(controller_lfo_wave(&a, 0.375) as f64, -pulled as f64, 1e-4));
}

#[test]
fn envelope_controller_maps_modes_and_lfo_combine() {
    let mut a = ControllerArticulator::default();
    a.bipolar = true;
    a.base = 0.5;
    a.maps[MAP_MOD_X] = line(0.0, 1.0);
    assert!(near(controller_resting_value(&a, 0.2, 0.5) as f64, 0.2, 1e-6));
    assert!(near(controller_resting_value(&a, 0.9, 0.5) as f64, 0.9, 1e-6));
    a.bipolar = false;
    a.base = 1.0;
    a.maps[MAP_MOD_X] = line(1.0, 0.0);
    a.maps[MAP_MOD_Y] = line(0.0, 1.0);
    assert!(near(controller_resting_value(&a, 0.25, 0.5) as f64, 0.375, 1e-6));
    let mut plain = ControllerArticulator::default();
    plain.base = 0.3;
    assert!(near(controller_resting_value(&plain, 0.0, 1.0) as f64, 0.3, 1e-6));
    plain.bipolar = true;
    assert!(near(controller_resting_value(&plain, 0.0, 1.0) as f64, 0.3, 1e-6));

    let mut gate = ControllerArticulator::default();
    gate.base = 0.0;
    gate.env_on = true;
    gate.count = 2;
    gate.time[0] = 0.0;
    gate.time[1] = 0.2;
    gate.level[0] = 1.0;
    gate.level[1] = 1.0;
    let mut key = ControllerCurve::default();
    key.count = 4;
    key.time[..4].copy_from_slice(&[0.0, 0.1917, 0.2, 0.2083]);
    key.level[..4].copy_from_slice(&[0.0, 0.0, 1.0, 0.0]);
    gate.maps[MAP_KEYBOARD] = key;
    let mut note = ControllerNote::default();
    note.key = 24.0;
    assert!(near(controller_value(&gate, 0.1, -1.0, 0.0, &note, 0.5, 0.5) as f64, 1.0, 1e-3));
    note.key = 26.0;
    assert!(near(controller_value(&gate, 0.1, -1.0, 0.0, &note, 0.5, 0.5) as f64, 0.0, 1e-3));
    gate.maps[MAP_KEYBOARD] = ControllerCurve::default();
    gate.maps[MAP_VELOCITY] = line(0.0, 1.0);
    note.key = 60.0;
    note.velocity = 0.5;
    assert!(near(controller_value(&gate, 0.1, -1.0, 0.0, &note, 0.5, 0.5) as f64, controller_velocity_input(0.5) as f64, 1e-3));
    gate.maps[MAP_RANDOM] = line(0.0, 1.0);
    note.random = 0.5;
    assert!(near(controller_value(&gate, 0.1, -1.0, 0.0, &note, 0.5, 0.5) as f64, 0.5 * controller_velocity_input(0.5) as f64, 1e-3));

    let mut xs = ControllerArticulator::default();
    xs.bipolar = true;
    xs.base = 0.5;
    xs.maps[MAP_MOD_X] = line(0.0, 1.0);
    let mut note = ControllerNote::default();
    note.mod_x = 0.7;
    assert!(near(controller_value(&xs, 0.0, -1.0, 0.0, &note, 0.4, 0.5) as f64, 0.6, 1e-3));

    // LFO combine by mode (envelope_controller_lfo_combines_by_mode)
    let mut a = ControllerArticulator::default();
    a.lfo_on = true;
    a.lfo_level = 0.5;
    let note = ControllerNote::default();
    assert!(near(controller_value(&a, 0.0, -1.0, 0.0, &note, 0.5, 0.5) as f64, 1.0, 1e-6));
    a.bipolar = true;
    assert!(near(controller_value(&a, 0.0, -1.0, 0.0, &note, 0.5, 0.5) as f64, 1.0, 1e-6));
    assert!(near(controller_value(&a, 0.0, -1.0, 0.5, &note, 0.5, 0.5) as f64, 0.0, 1e-3));
    a.bipolar = false;
    a.base = 0.4;
    assert!(near(controller_value(&a, 0.0, -1.0, 0.0, &note, 0.5, 0.5) as f64, 0.8, 1e-3));
    assert!(!controller_voice_finished(&a, 0.5, -1.0));
}

#[test]
fn envelope_controller_adsr_knobs() {
    let a = default_envelope_controller().articulators[0];
    assert_eq!(controller_with_knobs(&a), a);
    let mut a = a;
    a.adsr = [256, 64, 0, 128];
    let k = controller_with_knobs(&a);
    assert!(near(k.time[1] as f64, 0.04, 1e-6));
    assert!(near(k.time[2] as f64, 0.04 + 0.28 * 0.5, 1e-6));
    assert!(near(k.time[3] as f64, k.time[2] as f64 + 0.5, 1e-6));
    a.adsr = [128, 128, 26, 128];
    let s = controller_with_knobs(&a);
    assert!(near(s.level[2] as f64, 0.6 + 26.0 / 128.0, 1e-6));
    assert!(near(s.level[0] as f64, 0.0, 1e-6));
    assert!(near(s.level[3] as f64, 0.0, 1e-6));
}

#[test]
fn envelope_controller_lyec_versions_round_trip() {
    // version 1 (envelopes only)
    let mut v1 = Vec::new();
    v1.extend_from_slice(&0x4345_594Ci32.to_le_bytes());
    v1.extend_from_slice(&1i32.to_le_bytes());
    for _ in 0..8 {
        v1.extend_from_slice(&3i32.to_le_bytes()); // flags: bipolar | envOn
        v1.extend_from_slice(&0.25f32.to_le_bytes());
        v1.extend_from_slice(&0.5f32.to_le_bytes());
        for v in [-1i32, 10, 256, 2] {
            v1.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0.0f32, 0.0, 0.0, 0.5, 1.0, 0.3] {
            v1.extend_from_slice(&v.to_le_bytes());
        }
    }
    let old = parse_envelope_controller(&v1).unwrap();
    let a3 = &old.articulators[3];
    assert!(a3.bipolar && a3.env_on && a3.low_key == 10 && a3.count == 2 && near(a3.tension[1] as f64, 0.3, 1e-6));
    assert!(!a3.lfo_on && a3.maps[0].count == 0 && !old.continuous && near(old.mod_x as f64, 0.5, 1e-6));

    let mut d = default_envelope_controller();
    d.mod_x = 0.3;
    d.mod_y = 0.8;
    d.continuous = true;
    d.articulators[2].lfo_on = true;
    d.articulators[2].lfo_tempo = true;
    d.articulators[2].lfo_global = true;
    d.articulators[2].lfo_speed = 12345;
    d.articulators[2].lfo_tension = -40;
    d.articulators[2].lfo_skew = 20;
    d.articulators[2].lfo_pulse_width = 100;
    d.articulators[2].lfo_level = -0.25;
    d.articulators[2].lfo_amp = line(0.0, 1.0);
    d.articulators[2].lfo_amp.sustain = 1;
    d.articulators[2].adsr = [100, 200, -30, 50];
    d.articulators[5].maps[MAP_RANDOM] = line(0.2, 0.9);
    d.articulators[5].maps[MAP_MOD_Y] = line(0.1, 0.6);
    d.articulators[5].maps[MAP_MOD_Y].tension[0] = 0.5;
    let back = parse_envelope_controller(&write_envelope_controller(&d)).unwrap();
    assert!(near(back.mod_x as f64, 0.3, 1e-6) && near(back.mod_y as f64, 0.8, 1e-6) && back.continuous);
    assert_eq!(back.articulators, d.articulators);
}

#[test]
fn controller_instrument_keyboard_and_envelope() {
    // Keyboard Controller: output 0 = the key's value, note-off value with auto release
    let mut ch = ChannelDef { instrument: InstrumentKind::Controller, ..Default::default() };
    ch.controller_state = default_keyboard_controller();
    let mut c = ControllerInstrument::new();
    c.prepare(44100.0);
    c.configure(&ch, 120.0);
    assert!(c.is_keyboard());
    c.note_on(60, 0.8);
    assert!(near(c.control_output(0) as f64, 60.0 / 127.0, 1e-6));
    assert_eq!(c.control_output(8), 60.0);
    assert_eq!(c.control_output(9), 0.8);
    c.note_off(60);
    assert_eq!(c.control_output(0), 0.0);

    // Envelope Controller: a note drives output 0 through its envelope, then holds
    let mut ch = ChannelDef { instrument: InstrumentKind::Controller, ..Default::default() };
    ch.controller_state = write_envelope_controller(&default_envelope_controller());
    let mut c = ControllerInstrument::new();
    c.prepare(44100.0);
    c.configure(&ch, 120.0);
    c.note_on(60, 1.0);
    let mut l = vec![0.0; 4410];
    let mut r = vec![0.0; 4410];
    c.render(&mut l, &mut r, 4410, 1.0, 1.0); // 0.1 s: past the 1.0 peak, on the way to sustain
    let v = c.control_output(0);
    assert!(v > 0.6 && v <= 1.0, "output {v}");
    assert!(c.control_sent(0));
    c.note_off(60);
    c.render(&mut l, &mut r, 44100, 1.0, 1.0);
    assert!(near(c.control_output(0) as f64, 0.0, 1e-3));
}

// ---------------------------------------------------------------------------
// tests/Sampler162Tests.inc (the parts the generic sampler covers) + synth

fn sine_sample(freq: f64, sr: f64, seconds: f64) -> Arc<SampleData> {
    let n = (sr * seconds) as usize;
    let mut s = SampleData::new();
    s.sample_rate = sr;
    s.left = (0..n).map(|i| (2.0 * std::f64::consts::PI * freq * i as f64 / sr).sin() as f32).collect();
    Arc::new(s)
}

#[test]
fn sampler162_transposes_and_fine_tunes() {
    let sample = sine_sample(440.0, 44100.0, 1.0);
    let play = |key: i32, cents: f32| -> f64 {
        let mut s = SamplerInstrument::new(Some(sample.clone()), false);
        s.prepare(44100.0);
        s.set_next_note_expression(0.0, cents, false);
        s.note_on(key, 1.0);
        let (l, _) = render_block(&mut s, 44100);
        freq_est(&l, 44100.0)
    };
    // freq_est resolves 2 Hz per counted crossing; an exact (unfiltered) sine
    // can lose one crossing at the window edge, so allow one step
    assert!((play(60, 0.0) - 440.0).abs() < 2.5, "{}", play(60, 0.0));
    assert!((play(72, 0.0) - 880.0).abs() < 4.0);
    assert!((play(60, -25.0) - 440.0 * 2f64.powf(-0.25 / 12.0)).abs() < 2.0);
}

#[test]
fn sampler_keep_pitch_transposes_without_changing_the_length() {
    let sample = sine_sample(440.0, 44100.0, 1.0);
    let render = |key: i32, keep: bool, frames: usize| -> (f64, bool) {
        let mut s = SamplerInstrument::new(Some(sample.clone()), false);
        s.prepare(44100.0);
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::Sampler;
        c.sampler.keep_pitch = keep;
        s.configure(&c, 120.0);
        s.note_on(key, 1.0);
        let (l, _) = render_block(&mut s, frames);
        (freq_est(&l, 44100.0), s.idle())
    };
    // the key still sets the pitch (an octave up sounds 880), by shifting instead of reading faster
    let (keep_up, _) = render(72, true, 44100);
    assert!((keep_up - 880.0).abs() < 12.0, "keep pitch up: {keep_up}");
    let (resampled_up, _) = render(72, false, 44100);
    assert!((resampled_up - 880.0).abs() < 10.0, "resample up: {resampled_up}");
    let (keep_down, _) = render(48, true, 44100);
    assert!((keep_down - 220.0).abs() < 8.0, "keep pitch down: {keep_down}");
    // the length: an octave up normally ends halfway through the second; with keep pitch the whole file plays
    assert!(render(72, false, 30000).1, "resampled octave-up ends early");
    assert!(!render(72, true, 30000).1, "keep-pitch octave-up still plays at 30k frames");
}

#[test]
fn sampler_zones_round_robin_and_gain() {
    let mk = |root: i32, low_vel: i32, high_vel: i32| LoadedZone {
        zone: SampleZone { root_key: root, low_velocity: low_vel, high_velocity: high_vel, ..Default::default() },
        sample: Some(sine_sample(440.0, 44100.0, 0.5)),
    };
    let mut s = SamplerInstrument::new(None, false);
    s.set_zones(vec![mk(60, 0, 127), mk(60, 0, 127), mk(72, 100, 127)]);
    // two matching zones take turns; the last-zone pick rotates
    let first = s.zone_for(60, 0.5).unwrap().zone.root_key;
    let _ = s.zone_for(60, 0.5);
    assert_eq!(first, 60);
    assert_eq!(s.zones().len(), 3);
    // a high-velocity note reaches only the third zone
    assert_eq!(s.zone_for(60, 0.99).unwrap().zone.root_key, 72);
    // no match at all: the nearest root wins
    let mut s2 = SamplerInstrument::new(None, false);
    let mut narrow = mk(60, 0, 127);
    narrow.zone.low_key = 0;
    narrow.zone.high_key = 10;
    s2.set_zones(vec![narrow]);
    assert_eq!(s2.zone_for(100, 0.5).unwrap().zone.root_key, 60);

    // gain knob: -6.0206 dB halves the render
    let render_with_gain = |db: f32| -> f64 {
        let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 0.5)), false);
        s.prepare(44100.0);
        let mut ch = ChannelDef::default();
        ch.sampler.gain_db = db;
        s.configure(&ch, 120.0);
        s.note_on(60, 1.0);
        let (l, _) = render_block(&mut s, 4410);
        energy(&l)
    };
    let full = render_with_gain(0.0);
    assert!(full > 0.0);
    assert!((render_with_gain(-6.0206) / full - 0.25).abs() < 0.02);
}

#[test]
fn sampler_note_ids_own_their_voices() {
    let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 1.0)), false);
    s.prepare(44100.0);
    s.set_next_note_id(7);
    s.note_on(60, 1.0);
    s.set_next_note_id(8);
    s.note_on(60, 1.0);
    s.set_next_note_off_id(7);
    s.note_off(60); // ends only the first voice
    let (l, _) = render_block(&mut s, 4410);
    assert!(energy(&l) > 0.0); // the second voice still sounds
    s.set_next_note_off_id(8);
    s.note_off(60);
    s.set_parameter(0, f32::NAN); // ignored, no panic
    assert!(!s.play_position().is_nan());
}

#[test]
fn sampler_transport_reset_keeps_voices_but_panic_stops() {
    let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 1.0)), false);
    s.prepare(44100.0);
    s.note_on(69, 1.0);
    let (l, _) = render_block(&mut s, 4410);
    assert!(energy(&l) > 0.0);
    assert!(!s.idle());

    // FL's Sampler/audio-clip channels are not plugins: transport reset leaves voices alone.
    s.transport_reset();
    assert!(!s.idle());
    let (l2, _) = render_block(&mut s, 4410);
    assert!(energy(&l2) > 0.0);

    s.panic();
    assert!(s.idle());
}

fn noise_sample(sr: f64, frames: usize) -> Arc<SampleData> {
    // the C++ test's seeded white noise (1664525/1013904223, seed 7)
    let mut s = SampleData::new();
    s.sample_rate = sr;
    let mut seed: u32 = 7;
    s.left = (0..frames)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) as f32) / 16777216.0 - 0.5
        })
        .collect();
    s.right = s.left.clone();
    Arc::new(s)
}

#[test]
fn sampler_channel_filter_darkens_and_bypasses_when_open() {
    // ported from tests/tests.cpp `sampler_channel_filter_darkens_and_bypasses_when_open`
    let data = noise_sample(48000.0, 48000);
    let energy = |cutoff: f32, filter_type: i32| -> (f64, Vec<f32>) {
        let mut inst = SamplerInstrument::new(Some(data.clone()), false);
        inst.prepare(48000.0);
        let mut c = ChannelDef::default();
        c.sampler.cutoff = cutoff;
        c.sampler.filter_type = filter_type;
        inst.configure(&c, 120.0);
        inst.note_on(60, 1.0);
        let mut l = vec![0.0; 24000];
        let mut r = vec![0.0; 24000];
        inst.render(&mut l, &mut r, 24000, 1.0, 1.0);
        (energy(&l), l)
    };
    let (open, _) = energy(20000.0, 0);
    let (dark, _) = energy(300.0, 0);
    assert!(open > 100.0, "{open}");
    assert!(dark < open * 0.05, "{dark} vs {open}");

    // high-pass at 10 kHz: also removes most of the noise energy, from the other side
    let (e, hp) = energy(10000.0, 2);
    let (mut lp, mut low_e) = (0.0f32, 0.0f64);
    for v in &hp {
        lp += 0.01 * (v - lp);
        low_e += lp as f64 * lp as f64;
    }
    assert!(e > 10.0 && e < 0.7 * open, "{e} vs {open}");
    assert!(low_e < e * 0.01, "{low_e} vs {e}");

    // +12 st pitch envelope with sustain 1: the sample runs at double speed
    // and ends in half the time (1 s of sample -> 0.5 s)
    let mut inst = SamplerInstrument::new(Some(data.clone()), false);
    inst.prepare(48000.0);
    let mut c = ChannelDef::default();
    c.sampler.pitch_env = ModEnvelope { amount: 12.0, attack: 0.0, hold: 0.0, decay: 0.1, sustain: 1.0, release: 0.1, shape: 0 };
    inst.configure(&c, 120.0);
    inst.note_on(60, 1.0);
    let mut l = vec![0.0; 48000];
    let mut r = vec![0.0; 48000];
    inst.render(&mut l, &mut r, 48000, 1.0, 1.0);
    let body = l[20000..23000].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let tail = l[25000..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(body > 0.1, "{body}");
    assert_eq!(tail, 0.0);
}

#[test]
fn sampler_filter_env_volume_pan_and_cutoff_lfos() {
    let noise = noise_sample(44100.0, 44100);
    let run = |mutate: &dyn Fn(&mut ChannelDef), blocks: &[usize]| {
        let mut s = SamplerInstrument::new(Some(noise.clone()), false);
        s.prepare(44100.0);
        let mut c = ChannelDef::default();
        mutate(&mut c);
        s.configure(&c, 120.0);
        s.note_on(60, 1.0);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        for &n in blocks {
            let (bl, br) = render_block(&mut s, n);
            l.extend(bl);
            r.extend(br);
        }
        (l, r)
    };
    // filter envelope: +5 octaves held opens a 200 Hz cutoff right up
    let dark = run(&|c| c.sampler.cutoff = 200.0, &[8192]).0;
    let bright = run(
        &|c| {
            c.sampler.cutoff = 200.0;
            c.sampler.filter_env = ModEnvelope { amount: 5.0, attack: 0.0005, hold: 10.0, decay: 0.1, sustain: 1.0, release: 0.1, shape: 0 };
        },
        &[8192],
    )
    .0;
    assert!(energy(&bright) > energy(&dark) * 1.5, "{} vs {}", energy(&bright), energy(&dark));

    // cutoff LFO (square, 20 Hz) moves the filter: differs from static, finite,
    // and the control-tick countdown makes it block-size invariant
    let lfo = |c: &mut ChannelDef| {
        c.sampler.cutoff = 1000.0;
        c.sampler.lfo[2] = ChannelLfo { amount: 1.0, period: 0.05, sync: false, shape: 2, delay: 0.0, attack: 0.0, global: false, seconds_timing: false };
    };
    let (lfo_out, _) = run(&lfo, &[512]);
    let (plain, _) = run(&|c: &mut ChannelDef| c.sampler.cutoff = 1000.0, &[512]);
    assert!(lfo_out.iter().all(|x| x.is_finite()) && energy(&lfo_out) > 0.0);
    let diff: f32 = lfo_out.iter().zip(&plain).map(|(a, b)| (a - b).abs()).sum();
    assert!(diff > 0.01, "cutoff LFO should move the sound: {diff}");
    assert_eq!(run(&lfo, &[512]).0, run(&lfo, &[1, 7, 16, 64, 424]).0);

    // volume / pan LFOs ramp on the control tick (sine sample, open filter)
    let sine_run = |lfo_index: usize| {
        let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 1.0)), false);
        s.prepare(44100.0);
        let mut c = ChannelDef::default();
        c.sampler.lfo[lfo_index] = ChannelLfo { amount: if lfo_index == 0 { 1.0 } else { 0.9 }, period: 0.1, sync: false, shape: 2, delay: 0.0, attack: 0.0, global: false, seconds_timing: false };
        s.configure(&c, 120.0);
        s.note_on(60, 1.0);
        render_block(&mut s, 8192)
    };
    let (on, _) = sine_run(1);
    let mut plain_s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 1.0)), false);
    plain_s.prepare(44100.0);
    plain_s.configure(&ChannelDef::default(), 120.0);
    plain_s.note_on(60, 1.0);
    let (off, _) = render_block(&mut plain_s, 8192);
    assert!(energy(&on) > energy(&off) * 1.5, "{} vs {}", energy(&on), energy(&off));
    let win = |x: &[f32], w: usize| energy(&x[w * 1024..(w + 1) * 1024]);
    let plain_win = energy(&off) / 8.0;
    let (lo, hi) = (0..8).map(|w| win(&on, w)).fold((f64::INFINITY, 0.0f64), |(lo, hi), e| (lo.min(e), hi.max(e)));
    assert!(hi > plain_win * 2.0, "{hi} vs plain window {plain_win}");
    assert!(lo < plain_win * 0.1, "{lo} vs plain window {plain_win}");

    // pan LFO: full right in the square's first half, full left in the second
    let (pl, pr) = sine_run(0);
    assert!(energy(&pr[0..2048]) > energy(&pl[0..2048]) * 20.0);
    assert!(energy(&pl[2560..4096]) > energy(&pr[2560..4096]) * 20.0);
}

#[test]
fn sampler_note_mod_xy_own_filter() {
    // issue #63: the note's Mod X moves its own filter from the channel's
    let run = |mod_x: f32| {
        let mut s = SamplerInstrument::new(Some(noise_sample(44100.0, 44100)), false);
        s.prepare(44100.0);
        let mut c = ChannelDef::default();
        c.sampler.cutoff = 300.0;
        s.configure(&c, 120.0);
        s.set_next_note_modulation(mod_x, 0.5);
        s.note_on(60, 1.0);
        render_block(&mut s, 8192).0
    };
    let centre = run(0.5);
    let open = run(1.0);
    assert!(energy(&open) > energy(&centre) * 10.0, "{} vs {}", energy(&open), energy(&centre));
}

fn dc_sample(value: f32, frames: usize) -> Arc<SampleData> {
    let mut s = SampleData::new();
    s.sample_rate = 44100.0;
    s.left = vec![value; frames];
    s.right = vec![value; frames];
    Arc::new(s)
}

fn clip_inst(sample: Arc<SampleData>, mutate: impl Fn(&mut ChannelDef)) -> SamplerInstrument {
    let mut s = SamplerInstrument::new(Some(sample), true);
    s.prepare(44100.0);
    let mut c = ChannelDef::default();
    mutate(&mut c);
    s.configure(&c, 120.0);
    s
}

#[test]
fn sampler_clip_fades_gain() {
    // straight fade-in: gain = elapsed/fade-in, then 1 (DC sample, ratios cancel its scale)
    let mut s = clip_inst(dc_sample(0.5, 44100), |_| {});
    s.set_next_clip_fades(0.0, 44100.0, 4410.0, 0.0, 0, 0.0, 0.0);
    s.note_on(128, 1.0);
    let (l, _) = render_block(&mut s, 8820);
    assert!(l[0].abs() < l[5000] * 0.01, "{} vs {}", l[0], l[5000]);
    assert!((l[2205] / l[5000] - 0.5).abs() < 0.02, "{}", l[2205] / l[5000]);
    assert!((l[4410] / l[5000] - 1.0).abs() < 0.02, "{}", l[4410] / l[5000]);

    // S-curve fade-in follows clipops::crossfade_curve((elapsed+1)/(in+1))
    let mut s = clip_inst(dc_sample(0.5, 44100), |_| {});
    s.set_next_clip_fades(0.0, 44100.0, 4410.0, 0.0, 1, 0.0, 0.0);
    s.note_on(128, 1.0);
    let (l, _) = render_block(&mut s, 8820);
    let want = lynx_core::song::clipops::crossfade_curve(1103.0 / 4411.0);
    assert!((l[1102] / l[5000] - want).abs() < 0.02, "{} vs {want}", l[1102] / l[5000]);

    // equal-power comp crossfade (shape bit 3): sin(pi/2 * elapsed/in)
    let mut s = clip_inst(dc_sample(0.5, 44100), |_| {});
    s.set_next_clip_fades(0.0, 44100.0, 4410.0, 0.0, 8, 0.0, 0.0);
    s.note_on(128, 1.0);
    let (l, _) = render_block(&mut s, 8820);
    assert!((l[2205] / l[5000] - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.02, "{}", l[2205] / l[5000]);

    // straight fade-out from the remaining count set by the rack
    let mut s = clip_inst(dc_sample(0.5, 44100), |_| {});
    s.set_next_clip_fades(0.0, 1000.0, 0.0, 1000.0, 0, 0.0, 0.0);
    s.note_on(128, 1.0);
    let (l, _) = render_block(&mut s, 4410);
    assert!((l[500] / l[0] - 0.5).abs() < 0.02, "{}", l[500] / l[0]);
}

#[test]
fn sampler_clip_attack_and_hard_end() {
    // declick mode 3: 20 ms raised-cosine attack (shape 3), no fades
    let mut s = clip_inst(dc_sample(0.5, 44100), |c| c.sampler.declick_mode = 3);
    s.note_on(128, 1.0);
    let (l, _) = render_block(&mut s, 4410);
    assert!(l[0].abs() < l[2000] * 0.01, "{} vs {}", l[0], l[2000]);
    assert!((l[441] / l[2000] - 0.5).abs() < 0.03, "{}", l[441] / l[2000]);
    assert!((l[1000] / l[2000] - 1.0).abs() < 0.02, "{}", l[1000] / l[2000]);

    // mode 1: 4 ms transient attack (shape 2: x - x0*T[k] on a DC sample)
    let mut s = clip_inst(dc_sample(0.5, 44100), |c| c.sampler.declick_mode = 1);
    s.note_on(128, 1.0);
    let (l, _) = render_block(&mut s, 4410);
    assert!(l[0].abs() < l[1000] * 0.05, "{} vs {}", l[0], l[1000]);
    assert!((l[500] / l[1000] - 1.0).abs() < 0.02, "{}", l[500] / l[1000]);

    // mode 0 ends a clip hard at note-off; mode 3 releases it over 20 ms
    let mut s = clip_inst(dc_sample(0.5, 44100), |_| {});
    s.note_on(128, 1.0);
    let _ = render_block(&mut s, 441);
    s.note_off(128);
    let (l, _) = render_block(&mut s, 441);
    assert!(l.iter().all(|&x| x == 0.0) && s.idle());

    let mut s = clip_inst(dc_sample(0.5, 44100), |c| c.sampler.declick_mode = 3);
    s.note_on(128, 1.0);
    let _ = render_block(&mut s, 4410);
    s.note_off(128);
    assert!(!s.idle());
    let (l, _) = render_block(&mut s, 4410);
    assert!(energy(&l[..441]) > 0.0 && s.idle());
}

#[test]
fn sampler_clip_region_pitch_and_legacy_law() {
    // ramp sample: a clip plays the whole file from frame 0, a (legacy-off)
    // sampler note of the channel starts at the region knob
    let ramp = {
        let mut s = SampleData::new();
        s.sample_rate = 44100.0;
        s.left = (0..44100).map(|i| i as f32 / 44100.0).collect();
        Arc::new(s)
    };
    let run = |key: i32, legacy: bool| {
        let mut s = clip_inst(ramp.clone(), |c| {
            c.sampler.region_start = 0.5;
            c.sampler.clip_note_legacy = legacy;
        });
        s.note_on(key, 1.0);
        render_block(&mut s, 4410).0
    };
    let clip = run(128, false);
    assert!(clip[100] / clip[4100] < 0.1, "{} vs {}", clip[100], clip[4100]);
    let legacy = run(60, true);
    assert!(legacy[100] / legacy[4100] < 0.1, "{} vs {}", legacy[100], legacy[4100]);
    let note = run(60, false);
    assert!(note[100] / note[4100] > 0.4, "{} vs {}", note[100], note[4100]);

    // the channel pitch transposes a clip (it has no key of its own)
    let mut s = clip_inst(sine_sample(220.0, 44100.0, 1.0), |c| c.sampler.pitch = 12.0);
    s.note_on(128, 1.0);
    let (l, _) = render_block(&mut s, 44100);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 4.0, "{}", freq_est(&l, 44100.0));
}

#[test]
fn sampler_clip_envelope_ramps_gain_and_pan() {
    // C++ tests/ClipEnv190giTests.inc (clipenv190gi_render_follows_the_volume_envelope):
    // rendered with / without the envelope = the envelope's gain at each sample
    // (16-sample ramps between reads); a clip's pan lane moves the voice's pan.
    let point = |tick: i64, value: f32| lynx_core::song::automation::AutomationPoint { tick, value, ..Default::default() };
    let tps = 0.5;
    let plain = {
        let mut s = clip_inst(dc_sample(0.5, 48000), |_| {});
        s.note_on(128, 1.0);
        render_block(&mut s, 48000).0
    };

    let mut volume = ClipEnvelope::default();
    volume.volume = vec![point(0, 1.0), point(24000, 0.4)];
    let mut s = clip_inst(dc_sample(0.5, 48000), |_| {});
    s.set_clip_envelopes(std::slice::from_ref(&volume), tps);
    s.set_next_clip_envelope(0, 0.0);
    s.note_on(128, 1.0);
    let (l, r) = render_block(&mut s, 48000);
    let (mut worst_gain, mut checked) = (0.0f32, 0);
    for i in (1000..47000).step_by(997) {
        if plain[i].abs() < 1.0e-3 {
            continue;
        }
        let g = lynx_core::song::clipenv::gain_at(&volume, i as f64 * tps);
        worst_gain = worst_gain.max((l[i] / plain[i] - g).abs()).max((r[i] / plain[i] - g).abs());
        checked += 1;
    }
    assert!(checked > 40);
    assert!(worst_gain < 0.002, "gain {worst_gain}");
    // a quarter way (sample 12000 = tick 6000): v = 1 − 0.6 / 4 = 0.85 → (11^0.85 − 1) / 10
    let i = 12000;
    assert!((l[i] / plain[i] - (11.0f32.powf(0.85) - 1.0) / 10.0).abs() < 0.003);

    let mut pan = ClipEnvelope::default();
    pan.pan = vec![point(0, 0.5), point(24000, 1.0)];
    let mut s = clip_inst(dc_sample(0.5, 48000), |_| {});
    s.set_clip_envelopes(std::slice::from_ref(&pan), tps);
    s.set_next_clip_envelope(0, 0.0);
    s.note_on(128, 1.0);
    let (l, r) = render_block(&mut s, 48000);
    let mut worst_ratio = 0.0f32;
    for i in (1000..47000).step_by(997) {
        if l[i].abs() < 1.0e-4 || r[i].abs() < 1.0e-4 {
            continue;
        }
        let (el, er) = lynx_instruments::voice::voice_pan(lynx_core::song::clipenv::pan_at(&pan, i as f64 * tps));
        worst_ratio = worst_ratio.max((r[i] / l[i] - er / el).abs());
    }
    assert!(worst_ratio < 0.01, "pan {worst_ratio}");
    assert!(r[24000] > l[24000] * 2.0, "{} vs {}", l[24000], r[24000]);

    // a Sampler note (not a clip) ignores the next clip's envelope
    let plain_note = {
        let mut s = clip_inst(dc_sample(0.5, 48000), |_| {});
        s.note_on(60, 1.0);
        render_block(&mut s, 4800).0
    };
    let mut s = clip_inst(dc_sample(0.5, 48000), |_| {});
    s.set_clip_envelopes(std::slice::from_ref(&volume), tps);
    s.set_next_clip_envelope(0, 0.0);
    s.note_on(60, 1.0);
    assert_eq!(render_block(&mut s, 4800).0, plain_note);
}

#[test]
fn sampler_clip_stretch_lane() {
    // C++ Instruments.cpp noteOnAt (round 167l): a clip reads its file
    // `stretch` times slower. FL's render of a 2 s clip: ×2 lasts 4 s at
    // 220 Hz in Resample, 4 s at 440 Hz in a stretch mode (keep pitch).
    let ramp = {
        let mut s = SampleData::new();
        s.sample_rate = 44100.0;
        s.left = (0..44100).map(|i| i as f32 / 44100.0).collect();
        Arc::new(s)
    };
    let run = |stretch: f32, keep: bool| -> Vec<f32> {
        let mut s = clip_inst(ramp.clone(), |c| c.sampler.keep_pitch = keep);
        s.set_next_clip_stretch(stretch);
        s.note_on(128, 1.0);
        render_block(&mut s, 44100).0
    };
    // Resample: ×2 reads half as fast (half the ramp after 1 s); ×0.5 twice
    // as fast (twice the ramp after 0.5 s).
    let plain = run(1.0, false);
    let half = run(2.0, false);
    let double = run(0.5, false);
    assert!((half[44099] / plain[44099] - 0.5).abs() < 0.01, "{}", half[44099] / plain[44099]);
    assert!((double[22049] / plain[22049] - 2.0).abs() < 0.02, "{}", double[22049] / plain[22049]);
    // an invalid stretch is 1 (C++ setNextClipStretch)
    assert_eq!(run(0.0, false), plain);

    // stretch mode (keep pitch): ×2 still sounds 440 Hz, not 220
    let sine = sine_sample(440.0, 44100.0, 1.0);
    let pitch = |stretch: f32, keep: bool| -> f64 {
        let mut s = clip_inst(sine.clone(), |c| c.sampler.keep_pitch = keep);
        s.set_next_clip_stretch(stretch);
        s.note_on(128, 1.0);
        let (l, _) = render_block(&mut s, 30000);
        freq_est(&l, 44100.0)
    };
    let resampled = pitch(2.0, false);
    let shifted = pitch(2.0, true);
    assert!((resampled - 220.0).abs() < 5.0, "{resampled}");
    assert!((shifted / resampled - 2.0).abs() < 0.1, "{shifted} vs {resampled}");
}

fn sine220_sample() -> Arc<SampleData> {
    let mut s = SampleData::new();
    s.sample_rate = 48000.0;
    s.left = (0..96000).map(|i| (0.5 * (6.283185307 * 220.0 * i as f64 / 48000.0).sin()) as f32).collect();
    Arc::new(s)
}

fn crossings(x: &[f32], from: usize, to: usize) -> i32 {
    (from + 1..to).filter(|&i| (x[i - 1] < 0.0) != (x[i] < 0.0)).count() as i32
}

#[test]
fn sampler_porta_glides_from_previous_note() {
    // ported from tests/tests.cpp `sampler_porta_glides_from_previous_note`
    let run = |porta_beats: f32, keep_pitch: bool| -> (i32, i32, bool) {
        let mut inst = SamplerInstrument::new(Some(sine220_sample()), false);
        inst.prepare(48000.0);
        let mut c = ChannelDef::default();
        c.sampler.cut = true;
        c.sampler.porta = true;
        c.sampler.porta_beats = porta_beats; // 1.0 beat = 0.5 s at 120 BPM
        c.sampler.keep_pitch = keep_pitch;
        inst.configure(&c, 120.0);
        let (mut l, mut r) = (vec![0.0; 24000], vec![0.0; 24000]);
        inst.note_on(60, 1.0);
        inst.render(&mut l, &mut r, 2400, 1.0, 1.0);
        inst.note_on(72, 1.0); // one octave up: starts at 220 Hz and rises
        l.fill(0.0);
        inst.render(&mut l, &mut r, 24000, 1.0, 1.0);
        // 37.5 ms still near 220 Hz: ~17 crossings (440 Hz would give 33)
        let start = crossings(&l, 600, 2400);
        // 50 ms at the end of the glide: near 440 Hz (~44; 220 Hz would give 22)
        let end = crossings(&l, 21600, 24000);
        (start, end, inst.idle())
    };
    let (start, end, _) = run(1.0, false);
    assert!(start < 22, "{start}");
    assert!(end > 36, "{end}");

    // with keep pitch the transposition glides instead of the speed: the
    // pitch trajectory is the same and the voice is still sounding after
    // 24000 samples (the sample's length is kept)
    let (start, end, idle) = run(1.0, true);
    assert!(start < 22, "{start}");
    assert!(end > 36, "{end}");
    assert!(!idle);

    // a Slide time under one tick never glides: the note starts at its pitch
    let (start, _, _) = run(0.0, false);
    assert!(start > 28, "{start}");
}

#[test]
fn sampler_stretch_beats_sets_read_speed() {
    // ported from tests/tests.cpp `cut_groups_stretch_and_envelope_import`
    // (the resampling-stretch part): 1 s of sample stretched to 4 beats at
    // 120 BPM lasts 2 s, so after 1 s half the ramp has been read.
    let mut ramp = SampleData::new();
    ramp.sample_rate = 48000.0;
    ramp.left = (0..48000).map(|i| i as f32 / 48000.0).collect();
    let mut inst = SamplerInstrument::new(Some(Arc::new(ramp)), false);
    inst.prepare(48000.0);
    let mut c = ChannelDef::default();
    c.sampler.stretch_beats = 4.0;
    inst.configure(&c, 120.0);
    inst.note_on(60, 1.0);
    let (mut l, mut r) = (vec![0.0; 48000], vec![0.0; 48000]);
    inst.render(&mut l, &mut r, 48000, 1.0, 1.0);
    assert!((l[47999] - 0.5).abs() < 0.01, "{}", l[47999]);

    // FL's Resample: the key still transposes, like tape: an octave up
    // reads twice as fast, so 24000 samples read the same half.
    let mut ramp = SampleData::new();
    ramp.sample_rate = 48000.0;
    ramp.left = (0..48000).map(|i| i as f32 / 48000.0).collect();
    let mut inst = SamplerInstrument::new(Some(Arc::new(ramp)), false);
    inst.prepare(48000.0);
    inst.configure(&c, 120.0);
    inst.note_on(72, 1.0);
    let (mut l, mut r) = (vec![0.0; 24000], vec![0.0; 24000]);
    inst.render(&mut l, &mut r, 24000, 1.0, 1.0);
    assert!((l[23999] - 0.5).abs() < 0.01, "{}", l[23999]);
}

#[test]
fn sampler_slide_to_doubles_read_speed() {
    // ported from tests/tests.cpp `slide_notes_glide_without_retrigger` (sampler part)
    let mut ramp = SampleData::new();
    ramp.sample_rate = 48000.0;
    ramp.left = (0..96000).map(|i| i as f32 / 96000.0).collect();
    let mut inst = SamplerInstrument::new(Some(Arc::new(ramp)), false);
    inst.prepare(48000.0);
    assert!(inst.follows_slides());
    inst.note_on(60, 1.0);
    let (mut l, mut r) = (vec![0.0; 2000], vec![0.0; 2000]);
    inst.render(&mut l, &mut r, 1000, 1.0, 1.0);
    let step_before = l[999] - l[998];
    inst.slide_to(72, 0.0, 100.0);
    l.fill(0.0);
    inst.render(&mut l, &mut r, 1000, 1.0, 1.0);
    let step_after = l[999] - l[998];
    assert!((step_after / step_before - 2.0).abs() < 0.01, "{} vs {}", step_after / step_before, step_before);
}

#[test]
fn synth_renders_at_pitch_and_bends() {
    let mut s = SynthInstrument::new();
    s.prepare(44100.0);
    assert!(s.idle());
    s.note_on(69, 1.0);
    let (l, _) = render_block(&mut s, 44100);
    assert!(energy(&l) > 0.0);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 3.0, "{}", freq_est(&l, 44100.0));
    assert!(s.follows_slides());

    let mut bent = SynthInstrument::new();
    bent.prepare(44100.0);
    bent.pitch_bend(2.0);
    bent.note_on(69, 1.0);
    let (l, _) = render_block(&mut bent, 44100);
    let want = 440.0 * 2f64.powf(2.0 / 12.0);
    assert!((freq_est(&l, 44100.0) - want).abs() < 4.0, "{} vs {want}", freq_est(&l, 44100.0));

    // a cutoff parameter changes the render; note-off + release ends the voice
    let mut s2 = SynthInstrument::new();
    s2.prepare(44100.0);
    s2.set_parameter(lynx_core::song::synthparams::CUTOFF, 200.0);
    s2.note_on(69, 1.0);
    let (dark, _) = render_block(&mut s2, 22050);
    assert!(energy(&dark) > 0.0);
    s2.note_off(69);
    let mut l = vec![0.0; 44100];
    let mut r = vec![0.0; 44100];
    s2.render(&mut l, &mut r, 44100, 1.0, 1.0);
    assert!(s2.idle());
}

// ---------------------------------------------------------------------------
// The spectral oscillator (Instruments.cpp fftInPlace / fillTables /
// updateFrames / buildWavetables)

fn spectral_synth(spectrum: &[(usize, f32)], decay: Option<(usize, f32)>) -> SynthInstrument {
    use lynx_core::song::Waveform;
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Synth;
    c.synth.osc[0].wave = Waveform::Spectral;
    c.synth.osc[0].level = 1.0;
    c.synth.osc[1].level = 0.0;
    c.synth.osc[2].level = 0.0;
    c.synth.cutoff = 20000.0;
    c.synth.attack = 0.0;
    c.synth.decay = 0.0;
    c.synth.sustain = 1.0;
    c.synth.release = 0.01;
    for &(h, a) in spectrum {
        c.synth.spectrum[h] = a;
    }
    if let Some((h, t)) = decay {
        c.synth.spectrum_decay[h] = t;
    }
    let mut s = SynthInstrument::new();
    s.prepare(44100.0);
    s.configure(&c, 120.0);
    s
}

#[test]
fn spectral_oscillator_plays_the_configured_harmonic() {
    // harmonic 2 only: the oscillator's output is at twice the note's pitch
    let mut s = spectral_synth(&[(1, 1.0)], None);
    s.note_on(69, 1.0);
    let (l, _) = render_block(&mut s, 44100);
    assert!(energy(&l) > 0.0);
    let f = freq_est(&l, 44100.0);
    assert!((f - 880.0).abs() < 6.0, "{f}");

    // harmonic 1 only: the note's own pitch
    let mut s = spectral_synth(&[(0, 1.0)], None);
    s.note_on(69, 1.0);
    let (l, _) = render_block(&mut s, 44100);
    let f = freq_est(&l, 44100.0);
    assert!((f - 440.0).abs() < 4.0, "{f}");
}

#[test]
fn spectral_oscillator_drops_harmonics_above_nyquist() {
    // harmonic 4: audible at C5, band-limited away at G9 (level 9 holds harmonics <= 2)
    let mut low = spectral_synth(&[(3, 1.0)], None);
    low.note_on(60, 1.0);
    let (l, _) = render_block(&mut low, 44100);
    assert!(energy(&l) > 1.0, "{}", energy(&l));

    let mut high = spectral_synth(&[(3, 1.0)], None);
    high.note_on(127, 1.0);
    let (h, _) = render_block(&mut high, 44100);
    assert!(energy(&h) < energy(&l) * 0.01, "{} vs {}", energy(&h), energy(&l));
}

#[test]
fn evolving_spectrum_decays_to_its_target() {
    // harmonic 1 decays 60 dB in 0.1 s to 0: the first frames are loud, the later ones silent
    let mut s = spectral_synth(&[(0, 1.0)], Some((0, 0.1)));
    s.note_on(69, 1.0);
    let (early, _) = render_block(&mut s, 4096);
    // the span is 0.1 s: at 0.2 s the frame index is already at the last (silent) frame
    let (_, _) = render_block(&mut s, 4410 * 2);
    let (late, _) = render_block(&mut s, 4096);
    let e = energy(&early);
    let l = energy(&late);
    assert!(e > 0.0);
    assert!(l < e * 0.01, "early {e}, late {l}");
}

#[test]
fn generator_dispatch_builds_the_builtins() {
    for kind in [
        InstrumentKind::Kick,
        InstrumentKind::Snare,
        InstrumentKind::Hat,
        InstrumentKind::Clap,
        InstrumentKind::Synth,
        InstrumentKind::Sampler,
        InstrumentKind::AudioClip,
        InstrumentKind::Controller,
        InstrumentKind::Fruityslicer,
    ] {
        assert!(has_instrument(kind), "{kind:?}");
        assert!(make_instrument(kind, Some(sine_sample(440.0, 44100.0, 0.1))).is_some(), "{kind:?}");
    }
    // exotics stay an engine-crate boundary
    assert!(make_instrument(InstrumentKind::Sytrus, None).is_none());
    assert!(!has_instrument(InstrumentKind::Sytrus));
}

#[test]
fn sampler190dh_declicking_modes() {
    let fl = [
        "Out only (no bleeding)",
        "Transient (no bleeding)",
        "Transient (bleeding)",
        "Generic (bleeding)",
        "Smooth (bleeding)",
        "Crossfade (bleeding)",
    ];
    assert_eq!(DECLICK_MODE_NAMES, fl);

    let data = Arc::new(SampleData {
        sample_rate: 44100.0,
        left: vec![0.5; 44100],
        ..SampleData::new()
    });
    for mode in 0..6 {
        let mut sampler = make_instrument(InstrumentKind::Sampler, Some(data.clone())).unwrap();
        sampler.prepare(44100.0);
        let mut def = ChannelDef::default();
        def.instrument = InstrumentKind::Sampler;
        def.sampler.declick_mode = mode;
        sampler.configure(&def, 120.0);
        sampler.note_on(60, 1.0);
        let mut l = vec![0.0f32; 12000];
        let mut r = vec![0.0f32; 12000];
        sampler.render(&mut l, &mut r, 1000, 1.0, 1.0);
        sampler.cut();
        l.fill(0.0);
        r.fill(0.0);
        sampler.render(&mut l, &mut r, 12000, 1.0, 1.0);
        let mut frames = 0i32;
        for (i, &sample) in l.iter().enumerate() {
            if sample.abs() > 1.0e-6 {
                frames = i as i32 + 1;
            }
        }
        let expected = (DECLICK_RELEASE_MS[mode as usize] * 44.1).round() as i32;
        if mode == 1 {
            assert!(frames > expected / 2 && frames <= expected + 3, "mode {mode}: {frames} vs {expected}");
        } else {
            assert!((frames - expected).abs() <= 6, "mode {mode}: {frames} vs {expected}");
        }
    }

    // fast declick on cut-group cut (2 ms)
    let mut sampler = SamplerInstrument::new(Some(data), false);
    sampler.prepare(44100.0);
    sampler.set_fast_declick(true);
    let mut def = ChannelDef::default();
    def.instrument = InstrumentKind::Sampler;
    def.sampler.cut = true;
    def.sampler.declick_mode = 4; // 100 ms normally, overridden to 2 ms by fast_declick on cut
    sampler.configure(&def, 120.0);
    sampler.note_on(60, 1.0);
    let mut l = vec![0.0f32; 1000];
    let mut r = vec![0.0f32; 1000];
    sampler.render(&mut l, &mut r, 500, 1.0, 1.0);
    sampler.note_on(60, 0.0); // steals voice 0 with zero-vel new note so only stolen voice sounds
    l.fill(0.0);
    r.fill(0.0);
    sampler.render(&mut l, &mut r, 1000, 1.0, 1.0);
    let frames = l.iter().enumerate().filter(|(_, s)| s.abs() > 1.0e-6).map(|(i, _)| i as i32 + 1).max().unwrap_or(0);
    let expected = (2.0f64 * 44.1).round() as i32;
    assert!((frames - expected).abs() <= 4, "fast declick: {frames} vs {expected}");
}

#[test]
fn sampler_all_notes_off_fades_over_three_ms_whatever_the_release() {
    // C++ (Instruments.cpp, allNotesOff): the voices are stolen, and a voice
    // without a declick cut fades linearly with fadeStep = 1/(0.003·rate).
    // The volume envelope is NOT released: a one-shot stops too, and a long
    // release does not stretch the fade.
    let data = Arc::new(SampleData {
        sample_rate: 44100.0,
        left: vec![0.5; 44100],
        ..SampleData::new()
    });
    for (release, mode) in [(0.0f32, 0), (0.5, 0), (0.0, 5)] {
        let mut sampler = SamplerInstrument::new(Some(data.clone()), false);
        sampler.prepare(44100.0);
        let mut def = ChannelDef::default();
        def.instrument = InstrumentKind::Sampler;
        def.sampler.release = release;
        def.sampler.declick_mode = mode;
        sampler.configure(&def, 120.0);
        sampler.note_on(60, 1.0);
        let mut l = vec![0.0f32; 500];
        let mut r = vec![0.0f32; 500];
        sampler.render(&mut l, &mut r, 500, 1.0, 1.0);
        sampler.all_notes_off();
        l.fill(0.0);
        r.fill(0.0);
        sampler.render(&mut l, &mut r, 2000, 1.0, 1.0);
        let frames = l.iter().enumerate().filter(|(_, s)| s.abs() > 1.0e-6).map(|(i, _)| i as i32 + 1).max().unwrap_or(0);
        // ceil(0.003 · 44100) = 133 audible frames
        assert!((frames - 133).abs() <= 1, "release {release}, mode {mode}: {frames} frames");
        assert!(sampler.idle(), "release {release}, mode {mode}: still playing");
    }
}

#[test]
fn issue309_sampler_plays_the_whole_sample_until_its_envelope_shapes_the_note() {
    let rate = 44100.0;
    let tone = {
        let mut s = sine_sample(220.0, rate, 2.0);
        let data = Arc::make_mut(&mut s);
        for x in &mut data.left {
            *x *= 0.5;
        }
        s
    };

    let peak_after_short_note = |c: &ChannelDef, from: f64, to: f64| -> f32 {
        let mut inst = make_instrument(InstrumentKind::Sampler, Some(tone.clone())).unwrap();
        inst.prepare(rate);
        inst.configure(c, 120.0);
        inst.note_on(60, 0.8);
        let block = 256usize;
        let mut l = vec![0.0f32; block];
        let mut r = vec![0.0f32; block];
        let mut peak = 0.0f32;
        let mut done = 0usize;
        let mut off = false;
        while done < (to * rate) as usize {
            if !off && done >= (0.1 * rate) as usize {
                inst.note_off(60);
                off = true;
            }
            l.fill(0.0);
            r.fill(0.0);
            inst.render(&mut l, &mut r, block, 1.0, 1.0);
            for i in 0..block {
                if (done + i) as f64 >= from * rate {
                    peak = peak.max(l[i].abs()).max(r[i].abs());
                }
            }
            done += block;
        }
        peak
    };

    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Sampler;
    assert_eq!(c.sampler.release, 0.0);
    assert_eq!(c.sampler.attack, 0.0);
    assert_eq!(c.sampler.sustain, 1.0);
    assert!(peak_after_short_note(&c, 1.0, 1.5) > 0.3);

    c.sampler.release = 0.05;
    assert!(peak_after_short_note(&c, 0.0, 0.1) > 0.3);
    assert!(peak_after_short_note(&c, 0.17, 1.5) < 1.0e-4);

    c.sampler.release = 0.5;
    assert!(peak_after_short_note(&c, 0.3, 0.35) > 0.05);
    assert!(peak_after_short_note(&c, 0.62, 1.5) < 1.0e-4);

    c.sampler.decay = 0.05;
    c.sampler.sustain = 0.25;
    c.sampler.release = 0.05;
    assert!(peak_after_short_note(&c, 0.08, 0.1) < 0.2);
    assert!(peak_after_short_note(&c, 0.17, 1.5) < 1.0e-4);
}

#[test]
fn adsr_edge_cases() {
    use lynx_instruments::voice::{Adsr, EnvStage};
    // an attack with no decay still attacks (it used to jump to the sustain)
    let mut e = Adsr::default();
    e.start(0.01, 0.0, 0.5, 1000.0);
    assert_eq!(e.stage, EnvStage::Attack);
    let first = e.next();
    assert!(first > 0.0 && first < 0.2, "{first}");
    for _ in 0..20 {
        e.next();
    }
    assert_eq!((e.stage, e.level), (EnvStage::Sustain, 0.5));
    // no attack, no decay: the sustain at once
    e.start(0.0, 0.0, 0.25, 1000.0);
    assert_eq!((e.stage, e.level), (EnvStage::Sustain, 0.25));
    // release from the current level, to Done
    e.release(0.01, 1000.0);
    for _ in 0..10 {
        e.next();
    }
    assert_eq!((e.stage, e.level), (EnvStage::Done, 0.0));
    assert!(!e.active());
    // a zero release is ignored
    e.start(0.0, 0.0, 1.0, 1000.0);
    e.release(0.0, 1000.0);
    assert_eq!(e.stage, EnvStage::Sustain);
    // a zero attack with decay reaches the sustain
    e.start(0.0, 0.01, 0.2, 1000.0);
    for _ in 0..100 {
        e.next();
    }
    assert_eq!((e.stage, e.level), (EnvStage::Sustain, 0.2));
}

#[test]
fn kepler_chorus_stereo_spread_and_tail() {
    for mode in [1, 2, 3] {
        let mut chorus = KeplerChorus::new();
        chorus.prepare(44100.0);
        let n = 4096;
        let mut l: Vec<f32> = (0..n).map(|i| (2.0 * std::f64::consts::PI * 220.0 * i as f64 / 44100.0).sin() as f32 * 0.5).collect();
        let mut r = l.clone();
        chorus.process(&mut l, &mut r, mode);
        let diff: f64 = l.iter().zip(r.iter()).map(|(a, b)| ((*a - *b) as f64).powi(2)).sum();
        assert!(diff > 1.0e-2, "mode {mode} should produce stereo spread, diff={diff}");
    }

    let mut s = SynthInstrument::new();
    s.prepare(44100.0);
    let mut def = ChannelDef::default();
    def.instrument = InstrumentKind::Synth;
    def.synth.chorus = 1;
    def.synth.release = 0.005;
    s.configure(&def, 120.0);
    s.note_on(69, 1.0);
    let _ = render_block(&mut s, 2048);
    s.note_off(69);
    let _ = render_block(&mut s, 512);
    // Voice is done, but chorus tail keeps the instrument non-idle briefly until rendered out
    assert!(!s.idle());
    let _ = render_block(&mut s, 4096);
    assert!(s.idle());
}

// ---------------------------------------------------------------------------
// Synth modulation wiring (`Instruments.cpp` controlTick/renderVoice): golden
// first samples against an independent reference loop built from the public
// modulation coefficients, plus behavioral checks per modulation source.

fn wired_synth(mutate: impl Fn(&mut ChannelDef)) -> SynthInstrument {
    use lynx_core::song::Waveform;
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Synth;
    c.synth.osc[0].wave = Waveform::Sine;
    c.synth.osc[0].level = 1.0;
    c.synth.osc[1].level = 0.0;
    c.synth.osc[2].level = 0.0;
    c.synth.cutoff = 10000.0;
    c.synth.attack = 0.0;
    c.synth.decay = 0.0;
    c.synth.sustain = 1.0;
    c.synth.release = 0.01;
    mutate(&mut c);
    let mut s = SynthInstrument::new();
    s.prepare(44100.0);
    s.configure(&c, 120.0);
    s
}

fn fast_sine_ref(phase: f64) -> f32 {
    let x = ((if phase < 0.5 { phase } else { phase - 1.0 }) as f32) * 2.0;
    let y = 4.0 * x * (1.0 - x.abs());
    0.225 * (y * y.abs() - y) + y
}

fn freq_window(x: &[f32], start: usize, end: usize, sr: f64) -> f64 {
    let mut crossings = 0usize;
    for i in start + 1..end {
        if (x[i - 1] < 0.0 && x[i] >= 0.0) || (x[i - 1] > 0.0 && x[i] <= 0.0) {
            crossings += 1;
        }
    }
    crossings as f64 * sr / (end - start) as f64 * 0.5
}

/// Reference scalar loop for a lone sine voice at key 69, vel 1, pan 0, no
/// glide: C++ ADSR + optional pitch-env control tick + shared SVF + 0.3 gain.
fn reference_sine(pitch_env: Option<ModCoefficients>, n: usize) -> Vec<f32> {
    let sr = 44100.0;
    let attack_step = (1.0 / (0.0005 * sr)) as f32;
    let decay_coeff = decay_coefficient_ref(0.001, sr);
    let mut filter = SvfCoefficients::default();
    filter.set(10000.0, 0.0, sr, 0, false);
    let (mut level, mut stage) = (0.0f32, 0);
    let (mut phase, delta) = (0.0f64, 440.0 / sr);
    let (mut low, mut band) = (0.0f32, 0.0f32);
    let mut mod_state = ModState::default();
    let mut countdown = 0i32;
    let mut pitch_mul = 1.0f64;
    let angle = 0.25 * std::f32::consts::PI;
    let pan_l = angle.cos() * 1.41421356;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        match stage {
            0 => {
                level += attack_step;
                if level >= 1.0 {
                    level = 1.0;
                    stage = 1;
                }
            }
            1 => {
                level = 1.0 + (level - 1.0) * decay_coeff;
                if level - 1.0 < 0.001 {
                    level = 1.0;
                    stage = 2;
                }
            }
            _ => {}
        }
        if let Some(env) = pitch_env {
            env.advance(&mut mod_state);
            countdown -= 1;
            if countdown <= 0 {
                countdown = 16;
                let semitones = env.amount * mod_state.level;
                pitch_mul = if semitones != 0.0 { (semitones as f64 / 12.0).exp2() } else { 1.0 };
            }
        }
        let step = (delta * pitch_mul).min(0.49);
        let sum = fast_sine_ref(phase);
        phase += step;
        if phase >= 1.0 {
            phase -= 1.0;
        }
        let filtered = filter.process(sum, &mut low, &mut band);
        out.push(filtered * (0.3 * level) * pan_l);
    }
    out
}

fn decay_coefficient_ref(seconds: f64, sr: f64) -> f32 {
    (0.001f64.ln() / (seconds * sr)).exp() as f32
}

#[test]
fn wired_synth_golden_no_modulation() {
    let mut s = wired_synth(|_| {});
    s.note_on(69, 1.0);
    let (l, _) = render_block(&mut s, 256);
    let want = reference_sine(None, 256);
    for (i, (a, b)) in l.iter().zip(&want).enumerate() {
        assert!((a - b).abs() < 1e-6, "sample {i}: {a} vs {b}");
    }
}

#[test]
fn wired_synth_golden_pitch_env_control_tick() {
    let env = || ModEnvelope { amount: 12.0, attack: 0.001, hold: 10.0, decay: 0.1, sustain: 1.0, release: 0.1, shape: 0 };
    let mut s = wired_synth(|c| c.synth.pitch_env = env());
    s.note_on(69, 1.0);
    let (l, _) = render_block(&mut s, 512);
    let want = reference_sine(Some(ModCoefficients::make(&env(), 44100.0)), 512);
    for (i, (a, b)) in l.iter().zip(&want).enumerate() {
        assert!((a - b).abs() < 1e-6, "sample {i}: {a} vs {b}");
    }
    // sustained pitch envelope holds the octave up (amount 12 semitones)
    let mut s = wired_synth(|c| {
        c.synth.pitch_env = ModEnvelope { attack: 0.005, hold: 10.0, ..env() };
    });
    s.note_on(69, 1.0);
    let (l, _) = render_block(&mut s, 44100);
    let f = freq_window(&l, 2000, 8000, 44100.0);
    assert!((f - 880.0).abs() < 8.0, "{f}");
}

#[test]
fn wired_synth_filter_env_keytrack_and_ladder() {
    use lynx_core::song::Waveform;
    let saw = |mutate: &dyn Fn(&mut ChannelDef)| {
        let mut s = wired_synth(|c| {
            c.synth.osc[0].wave = Waveform::Saw;
            mutate(c);
        });
        s.note_on(69, 1.0);
        render_block(&mut s, 8192).0
    };
    // filter envelope: +5 octaves held opens a 200 Hz cutoff right up
    let dark = saw(&|c| c.synth.cutoff = 200.0);
    let bright = saw(&|c| {
        c.synth.cutoff = 200.0;
        c.synth.filter_env = ModEnvelope { amount: 5.0, attack: 0.0005, hold: 10.0, decay: 0.1, sustain: 1.0, release: 0.1, shape: 0 };
    });
    assert!(energy(&bright) > energy(&dark) * 1.5, "{} vs {}", energy(&bright), energy(&dark));

    // key tracking (C++ `synth_cutoff_keytrack`): same key, tracked vs fixed —
    // at key 96 (+4 octaves from the key-48 reference) the tracked cutoff opens
    // the filter right up, and at the reference key tracking changes nothing.
    // (Comparing different keys' energies cannot work: a saw's total power is
    // pitch-independent, so key 48/cutoff 400 already holds most of its power
    // in the fundamental and first harmonics, while key 96 loses harmonics
    // above Nyquist to the band-limited saw.)
    let run_key = |key: i32, tracked: bool| {
        let mut s = wired_synth(|c| {
            c.synth.osc[0].wave = Waveform::Saw;
            c.synth.cutoff = 400.0;
            if tracked {
                c.synth.key_track = 1.0;
            }
        });
        s.note_on(key, 1.0);
        energy(&render_block(&mut s, 8192).0)
    };
    assert!(run_key(96, true) > run_key(96, false), "{} vs {}", run_key(96, true), run_key(96, false));
    assert!((run_key(48, true) - run_key(48, false)).abs() < 0.05 * run_key(48, false));

    // ladder filter: finite, sounding, and different from the SVF at same cutoff
    let plain = saw(&|c| c.synth.cutoff = 1000.0);
    let ladder = saw(&|c| {
        c.synth.cutoff = 1000.0;
        c.synth.ladder = true;
    });
    assert!(ladder.iter().all(|x| x.is_finite()));
    assert!(energy(&ladder) > 0.0);
    let diff: f32 = plain.iter().zip(&ladder).map(|(a, b)| (a - b).abs()).sum();
    assert!(diff > 0.01, "ladder should differ from SVF: {diff}");
}

#[test]
fn wired_synth_lfo_cutoff_volume_and_block_invariance() {
    use lynx_core::song::Waveform;
    // cutoff LFO (square, 20 Hz) moves the filter: differs from static, finite
    let run = |cutoff_lfo: bool, blocks: &[usize]| {
        let mut s = wired_synth(|c| {
            c.synth.osc[0].wave = Waveform::Saw;
            c.synth.cutoff = 1000.0;
            if cutoff_lfo {
                c.synth.lfo[2] = ChannelLfo { amount: 1.0, period: 0.05, sync: false, shape: 2, delay: 0.0, attack: 0.0, global: false, seconds_timing: false };
            }
            c.synth.pitch_env = ModEnvelope { amount: 3.0, attack: 0.001, hold: 10.0, decay: 0.1, sustain: 1.0, release: 0.1, shape: 0 };
        });
        s.note_on(69, 1.0);
        let mut out = Vec::new();
        for &n in blocks {
            out.extend(render_block(&mut s, n).0);
        }
        out
    };
    let lfo = run(true, &[512]);
    let plain = run(false, &[512]);
    assert!(lfo.iter().all(|x| x.is_finite()) && energy(&lfo) > 0.0);
    let diff: f32 = lfo.iter().zip(&plain).map(|(a, b)| (a - b).abs()).sum();
    assert!(diff > 0.01, "cutoff LFO should move the sound: {diff}");
    // block-size invariance (no vibrato/tremolo): countdown state persists
    assert_eq!(run(true, &[512]), run(true, &[1, 7, 16, 64, 424]));

    // volume LFO (C++ `channel_lfo_vibrato_and_tremolo`): the gain ramps
    // between 1±0.9 on the control tick, so the amplitude envelope swings
    // between ~0.1x and ~1.9x. Mean-square therefore rises (the loud half
    // dominates: ((1.9)^2 + (0.1)^2)/2 = 1.81x), it never drops below plain.
    let vol_run = |on: bool| {
        let mut s = wired_synth(|c| {
            if on {
                c.synth.lfo[1] = ChannelLfo { amount: 0.9, period: 0.1, sync: false, shape: 2, delay: 0.0, attack: 0.0, global: false, seconds_timing: false };
            }
        });
        s.note_on(69, 1.0);
        render_block(&mut s, 8192).0
    };
    let (on, off) = (vol_run(true), vol_run(false));
    assert!(energy(&on) > energy(&off) * 1.5, "{} vs {}", energy(&on), energy(&off));
    // per-1024-sample windows: the loud half is well above plain, the quiet
    // half (gain 0.1) well below it
    let win = |x: &[f32], w: usize| energy(&x[w * 1024..(w + 1) * 1024]);
    let plain_win = energy(&off) / 8.0;
    let (lo, hi) = (0..8).map(|w| win(&on, w)).fold((f64::INFINITY, 0.0f64), |(lo, hi), e| (lo.min(e), hi.max(e)));
    assert!(hi > plain_win * 2.0, "{hi} vs plain window {plain_win}");
    assert!(lo < plain_win * 0.1, "{lo} vs plain window {plain_win}");
}

#[test]
fn wired_synth_sweep_vibrato_and_mono() {
    // sweep + vibrato sound, differ from plain, and the voice still ends
    let mut s = wired_synth(|c| {
        c.synth.sweep = 2.0;
        c.synth.sweep_time = 0.01;
        c.synth.vibrato_cents = 50.0;
    });
    s.note_on(69, 1.0);
    let (l, _) = render_block(&mut s, 4096);
    assert!(l.iter().all(|x| x.is_finite()) && energy(&l) > 0.0);
    s.note_off(69);
    let _ = render_block(&mut s, 44100);
    assert!(s.idle());

    // mono: a second note retakes the sounding voice at its own pitch
    let mut s = wired_synth(|c| c.synth.mono = true);
    s.note_on(60, 1.0);
    let _ = render_block(&mut s, 2048);
    s.note_on(72, 1.0);
    let (l, _) = render_block(&mut s, 8192);
    let f = freq_window(&l, 2000, 8000, 44100.0);
    assert!((f - 523.25).abs() < 8.0, "{f}");
}

fn synth_at(sr: f64, mutate: impl Fn(&mut ChannelDef)) -> SynthInstrument {
    use lynx_core::song::Waveform;
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Synth;
    c.synth.osc[0].wave = Waveform::Sine;
    c.synth.osc[0].level = 1.0;
    c.synth.osc[1].level = 0.0;
    c.synth.osc[2].level = 0.0;
    c.synth.cutoff = 20000.0;
    mutate(&mut c);
    let mut s = SynthInstrument::new();
    s.prepare(sr);
    s.configure(&c, 120.0);
    s
}

#[test]
fn synth_porta_glides_and_am_modulates() {
    // ported from tests/tests.cpp `synth_porta_glides_and_am_modulates` (porta part)
    let mut inst = synth_at(48000.0, |c| {
        c.synth.mono = true;
        c.synth.porta = true;
        c.synth.porta_beats = 1.0;
    });
    let (mut l, mut r) = (vec![0.0f32; 96000], vec![0.0f32; 96000]);
    inst.note_on(57, 1.0);
    inst.render(&mut l, &mut r, 4800, 1.0, 1.0);
    inst.note_on(69, 1.0);
    inst.render(&mut l[4800..], &mut r[4800..], 91200, 1.0, 1.0);
    // mono + 1-beat porta (0.5 s at 120 BPM): from A3 to A4, halfway ~E4 (329.6 Hz)
    let middle = crossings(&l, 4800 + 12000 - 2400, 4800 + 12000 + 2400); // 0.1 s around 0.25 s
    assert!((middle - 66).abs() < 6, "{middle}");
    assert!((crossings(&l, 48000, 96000) - 880).abs() < 4); // reached A4 (1 s = 880 crossings)
}

#[test]
fn synth_porta_steps_are_unquantized_beats() {
    // C++ `SynthInstrument::glide` counts steps straight from the beat knob
    // (Instruments.cpp:1131) — unlike the sampler/rack, whose FL ticks would
    // stretch a 0.01-beat glide to 0.0208 beats (2 ticks), still rising at
    // 220 samples. 220 samples = the unquantized glide's full length at
    // 120 BPM/44.1 kHz, so by then this voice is already at its target pitch.
    let mut inst = synth_at(44100.0, |c| {
        c.synth.mono = true;
        c.synth.porta = true;
        c.synth.porta_beats = 0.01;
        c.synth.attack = 0.0;
        c.synth.decay = 0.0;
    });
    inst.note_on(84, 1.0);
    let _ = render_block(&mut inst, 4410);
    inst.note_on(96, 1.0);
    let (l, _) = render_block(&mut inst, 4410);
    // during the 220-sample glide from 1046 to 2093 Hz the average pitch is
    // ~1500 Hz (no glide at all would give ~21 crossings here)
    assert!(crossings(&l, 0, 220) <= 17, "{}", crossings(&l, 0, 220));
    // after it, 1000 samples at 2093 Hz: ~95 crossings (a tick-quantized
    // 460-sample glide would still be rising through this window, ~91)
    assert!(crossings(&l, 220, 1220) >= 93, "{}", crossings(&l, 220, 1220));
}

// ---------------------------------------------------------------------------
// Play-position locator (tests/Locator190wTests.inc), the reversed read,
// the pitch wheel and live channel pitch (round 190ud), `voiceProperty`
// (round 164b / issue #63) and `longestVoiceSeconds` (Instruments.cpp)

#[test]
fn locator190w_play_position() {
    let mut data = SampleData::new();
    data.sample_rate = 48000.0;
    data.left = vec![0.25f32; 1001];
    let mut s = SamplerInstrument::new(Some(Arc::new(data)), false);
    s.prepare(48000.0);
    assert!(s.play_position() < 0.0); // silent

    s.note_on(60, 1.0);
    let _ = render_block(&mut s, 250);
    assert!((s.play_position() - 0.25).abs() < 0.01); // 250 of 1000 frames at the original rate
    let _ = render_block(&mut s, 250);
    assert!((s.play_position() - 0.5).abs() < 0.01);
    let _ = render_block(&mut s, 2000); // past its end: the voice is gone
    assert!(s.play_position() < 0.0);

    // the start offset is where the position starts; the reversed sample
    // counts in play order as well (the display draws it mirrored)
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Sampler;
    c.sampler.start_offset = 0.5;
    c.sampler.reverse = true;
    s.configure(&c, 120.0);
    s.note_on(60, 1.0);
    let _ = render_block(&mut s, 100);
    let pos = s.play_position();
    assert!(pos > 0.55 && pos < 0.65, "{pos}");
}

#[test]
fn sampler_reversed_plays_from_the_end_backwards() {
    // C++ reads a reversed voice mirrored (`first + last - position`): it
    // starts at the region's last frame and runs down to its first.
    let mut data = SampleData::new();
    data.sample_rate = 44100.0;
    data.left = (0..1001).map(|i| i as f32 / 1000.0).collect();
    let mut s = SamplerInstrument::new(Some(Arc::new(data)), false);
    s.prepare(44100.0);
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Sampler;
    c.sampler.reverse = true;
    s.configure(&c, 120.0);
    s.note_on(60, 1.0);
    let (l, _) = render_block(&mut s, 441);
    assert!(l[0] > 0.99, "{}", l[0]);
    assert!(l[100] < l[0] - 0.05, "{} vs {}", l[100], l[0]);
}

#[test]
fn sampler_pitch_bend_bends_sounding_notes_but_not_clips() {
    let sample = sine_sample(440.0, 44100.0, 2.0);
    let mut s = SamplerInstrument::new(Some(sample.clone()), false);
    s.prepare(44100.0);
    s.note_on(60, 1.0);
    s.pitch_bend(12.0); // an octave, moved while the note sounds
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 880.0).abs() < 6.0, "{}", freq_est(&l, 44100.0));
    s.pitch_bend(f32::NAN); // non-finite: back to unity
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 6.0, "{}", freq_est(&l, 44100.0));

    // an audio clip has no wheel (C++ `pitchBend`: clipMode forces unity)
    let mut clip = SamplerInstrument::new(Some(sample), true);
    clip.prepare(44100.0);
    clip.pitch_bend(12.0);
    clip.note_on(128, 1.0);
    let (l, _) = render_block(&mut clip, 22050);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 6.0, "{}", freq_est(&l, 44100.0));
}

#[test]
fn sampler_live_channel_pitch_follows_sounding_voices() {
    // round 190ud / issue #375: the channel's PITCH knob retunes held notes
    let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 4.0)), false);
    s.prepare(44100.0);
    s.set_channel_pitch_now(0.0, 0.0);
    s.note_on(60, 1.0);
    s.set_channel_pitch_now(1200.0, 0.0); // +12 semitones of knob
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 880.0).abs() < 6.0, "{}", freq_est(&l, 44100.0));
    s.set_channel_pitch_now(600.0, -600.0); // knob + rest back to the start
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 8.0, "{}", freq_est(&l, 44100.0));

    // a voice started before the first live-pitch call anchors on it instead
    // of jumping (its `liveAnchor`): the first call does not retune it
    let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 4.0)), false);
    s.prepare(44100.0);
    s.note_on(60, 1.0);
    s.set_channel_pitch_now(1200.0, 0.0);
    let (l, _) = render_block(&mut s, 11025);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 6.0, "{}", freq_est(&l, 44100.0));
    s.set_channel_pitch_now(0.0, 0.0);
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 220.0).abs() < 4.0, "{}", freq_est(&l, 44100.0));
}

#[test]
fn sampler_voice_property_pitch_pan_velocity_and_mod() {
    // pitch: absolute cents from the key, applied as a rate ratio (round 164b)
    let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 2.0)), false);
    s.prepare(44100.0);
    s.note_on(60, 1.0);
    s.voice_property(60, Prop::Pitch, 1200.0);
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 880.0).abs() < 6.0, "{}", freq_est(&l, 44100.0));
    s.voice_property(60, Prop::Pitch, 0.0);
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 6.0, "{}", freq_est(&l, 44100.0));
    // a non-finite value and another key's property are ignored
    s.voice_property(60, Prop::Pitch, f32::NAN);
    s.voice_property(70, Prop::Pitch, 2400.0);
    let (l, _) = render_block(&mut s, 11025);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 6.0, "{}", freq_est(&l, 44100.0));

    // pan: hard left silences the right side
    let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 1.0)), false);
    s.prepare(44100.0);
    s.note_on(60, 1.0);
    s.voice_property(60, Prop::Pan, -1.0);
    let (l, r) = render_block(&mut s, 4410);
    assert!(energy(&l) > 0.01 && energy(&r) < 1.0e-6, "{} {}", energy(&l), energy(&r));

    // velocity: a quarter of the note-on velocity is a quarter of the level
    let level = |prop: f32| -> f64 {
        let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 1.0)), false);
        s.prepare(44100.0);
        s.note_on(60, 1.0);
        if prop >= 0.0 {
            s.voice_property(60, Prop::Velocity, prop);
        }
        let (l, _) = render_block(&mut s, 4410);
        energy(&l).sqrt()
    };
    let full = level(-1.0);
    assert!(full > 0.0);
    assert!((level(0.25) / full - 0.25).abs() < 0.02);

    // Mod X (issue #63): the note's own offset opens its filter above the
    // channel's low cutoff, so the same sine comes through louder
    let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 2.0)), false);
    s.prepare(44100.0);
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Sampler;
    c.sampler.cutoff = 400.0;
    s.configure(&c, 120.0);
    s.note_on(60, 1.0);
    let (dark, _) = render_block(&mut s, 4410);
    s.voice_property(60, Prop::ModX, 1.0);
    let (bright, _) = render_block(&mut s, 4410);
    assert!(energy(&bright) > energy(&dark) * 2.0, "{} vs {}", energy(&bright), energy(&dark));
}

#[test]
fn sampler_longest_voice_seconds() {
    // no sample: unbounded
    let mut bare = SamplerInstrument::new(None, false);
    bare.prepare(44100.0);
    assert!(bare.longest_voice_seconds().is_infinite());

    // one pass over a 1 s sample at the original rate, + 0.25 s of end fade
    let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 1.0)), false);
    s.prepare(44100.0);
    assert!((s.longest_voice_seconds() - 1.25).abs() < 1.0e-9, "{}", s.longest_voice_seconds());

    // stretched to 2 beats at 60 BPM = 2 s of audio
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Sampler;
    c.sampler.stretch_beats = 2.0;
    s.configure(&c, 60.0);
    assert!((s.longest_voice_seconds() - 2.25).abs() < 1.0e-6, "{}", s.longest_voice_seconds());

    // a loop inside the region (or zones) can hold a voice indefinitely
    let mut looped = sine_sample(440.0, 44100.0, 1.0).as_ref().clone();
    looped.loop_start = 0;
    looped.loop_end = 1000;
    let mut s = SamplerInstrument::new(Some(Arc::new(looped)), false);
    s.prepare(44100.0);
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Sampler;
    c.sampler.use_loop_points = true;
    s.configure(&c, 120.0);
    assert!(s.longest_voice_seconds().is_infinite());
}

// tests/FlmImport190bsTests.inc `flm190bs_pad_envelope_in_the_sampler`: the
// pad envelope against the law written out here (level += (target − level)·rate
// per sample, attack towards 5 clipped at 1, decay to EG S; Length's release;
// Sample Start into the sample or silence first)
#[test]
fn flm190bs_pad_envelope_in_the_sampler() {
    use lynx_formats::flm_pad::{attack_rate, decay_rate};
    let mut data = SampleData::new();
    data.sample_rate = 44100.0;
    data.left = vec![1.0f32; 44100 * 3];
    let sample = Arc::new(data);
    let play = |pad: &[f32], hold: usize, total: usize, rate: f64, sample: Arc<SampleData>| -> Vec<f32> {
        let mut inst = SamplerInstrument::new(Some(sample), false);
        inst.prepare(rate);
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::Sampler;
        c.sampler.flm_pad = pad.to_vec();
        inst.configure(&c, 120.0);
        inst.note_on(60, 1.0);
        let (mut out, _) = render_block(&mut inst, hold);
        inst.note_off(60);
        if total > hold {
            let (rest, _) = render_block(&mut inst, total - hold);
            out.extend_from_slice(&rest);
        }
        out
    };
    let law = |pad: &[f32], release_at: i32, total: usize| -> Vec<f32> {
        let mut y = vec![0.0f32; total];
        let (mut level, mut target, mut rate) = (0.0f32, 5.0f32, attack_rate(pad[0]));
        for i in 0..total as i32 {
            if i == release_at {
                target = 0.0;
                rate = decay_rate(pad[3]);
            }
            level += (target - level) * rate;
            if level > 1.0 {
                level = 1.0;
                target = pad[2];
                rate = decay_rate(pad[1]);
            }
            y[i as usize] = level;
        }
        y
    };
    let worst = |a: &[f32], b: &[f32], scale: f32| -> f32 {
        a.iter().zip(b).map(|(x, y)| (x - scale * y).abs()).fold(0.0f32, f32::max)
    };
    let unit = play(&[], 100, 200, 44100.0, sample.clone())[150];
    assert!(unit > 0.1, "{unit}");

    // attack, decay to the sustain; a one-shot lane ignores the note's end
    let shaped = [0.1f32, 0.15, 0.4, 0.1, 0.0, 0.5, 0.0];
    let a = play(&shaped, 2000, 30000, 44100.0, sample.clone());
    assert!(worst(&a, &law(&shaped, -1, 30000), unit) < 2e-3 * unit);
    assert!(a[100] < 0.5 * unit && a[29999] < 0.6 * unit && a[29999] > 0.39 * unit);
    // a lane that holds its notes: release at the note's end, silence by −80 dB
    let mut held = shaped;
    held[6] = 1.0;
    let h = play(&held, 2000, 30000, 44100.0, sample.clone());
    assert!(worst(&h, &law(&held, 2001, 30000), unit) < 2e-3 * unit);
    assert!(h[1999] > 0.2 * unit && h[29999] == 0.0);
    // Length: the release without a note end, Length × the sample's frames
    let mut by_len = shaped;
    by_len[4] = 0.05; // 6615 frames of the 3 s sample
    let l = play(&by_len, 100, 30000, 44100.0, sample.clone());
    assert!(worst(&l, &law(&by_len, 6615, 30000), unit) < 2e-3 * unit);
    // the same curve in time at twice the output rate
    let twice = play(&shaped, 4000, 60000, 88200.0, sample.clone());
    let off = (0..30000).step_by(100).map(|i| (twice[2 * i + 1] - a[i]).abs()).fold(0.0f32, f32::max);
    assert!(off < 5e-3 * unit, "{off}");

    // Sample Start: later = into the sample; earlier = silence first
    let mut ramp = SampleData::new();
    ramp.sample_rate = 44100.0;
    ramp.left = (0..44100).map(|i| i as f32 / 44100.0).collect();
    let ramp = Arc::new(ramp);
    let start = |v: f32| play(&[0.0, 1.0, 1.0, 1.0, 0.0, v, 0.0], 8000, 8000, 44100.0, ramp.clone());
    let plain = start(0.5);
    let later = start(0.75);
    let earlier = start(0.25);
    assert!(plain[4410] > 0.0 && (plain[4410] / unit - 0.1).abs() < 2e-3);
    assert!((later[0] / unit - 0.125).abs() < 2e-3); // 0.5·(0.5)² = 0.125 s in
    assert!(earlier[5000] == 0.0 && (earlier[5512 + 441] / unit - 0.01).abs() < 2e-3); // 0.125 s of silence first

    // a pad channel's voice can be held longer than one pass of its sample
    let mut s = SamplerInstrument::new(Some(sample), false);
    s.prepare(44100.0);
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Sampler;
    c.sampler.flm_pad = shaped.to_vec();
    s.configure(&c, 120.0);
    assert!(s.longest_voice_seconds().is_infinite());
}

// issue #187 (round 190ik) `setTempoRatio` + round 190hq's `setSongTempo`
// step: a warped (stretched-to-beats) sample follows the playing tempo —
// resampled voices change speed, pitch-kept voices keep their pitch and
// change length; an unwarped channel ignores the ratio entirely
#[test]
fn sampler_tempo_ratio_follows_for_warped_voices() {
    let warped = |keep: bool| {
        let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 2.0)), false);
        s.prepare(44100.0);
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::Sampler;
        c.sampler.stretch_beats = 4.0; // the 2 s sample stretched to 4 beats at 120 BPM (base rate 1)
        c.sampler.keep_pitch = keep;
        s.configure(&c, 120.0);
        s
    };
    // resample: the ratio at note on doubles the read speed (and the pitch)
    let mut s = warped(false);
    s.set_tempo_ratio(2.0, true);
    s.note_on(60, 1.0);
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 880.0).abs() < 8.0, "{}", freq_est(&l, 44100.0));
    // ... and a sounding voice steps its speed by the block's ratio
    s.set_tempo_ratio(1.0, true);
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 8.0, "{}", freq_est(&l, 44100.0));
    // a non-finite or non-positive ratio is unity
    s.set_tempo_ratio(f64::NAN, true);
    let (l, _) = render_block(&mut s, 11025);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 8.0, "{}", freq_est(&l, 44100.0));

    // not warped: the ratio does nothing
    let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 2.0)), false);
    s.prepare(44100.0);
    s.set_tempo_ratio(2.0, true);
    s.note_on(60, 1.0);
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 8.0, "{}", freq_est(&l, 44100.0));

    // keep pitch: the pitch stays, the length follows the tempo
    let mut s = warped(true);
    s.set_tempo_ratio(2.0, true);
    s.note_on(72, 1.0); // transposed an octave by its shifter
    let (l, _) = render_block(&mut s, 11025);
    assert!((freq_est(&l, 44100.0) - 880.0).abs() < 16.0, "{}", freq_est(&l, 44100.0));
    let _ = render_block(&mut s, 66150); // 2 s sample read twice as fast: long done
    assert!(s.idle());

    // keep pitch, untransposed: with a moving tempo it still takes a shifter
    // (pitch held, length halved); without `moves` it plays resampled
    let mut s = warped(true);
    s.set_tempo_ratio(2.0, true);
    s.note_on(60, 1.0);
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 16.0, "{}", freq_est(&l, 44100.0));
    let mut s = warped(true);
    s.set_tempo_ratio(2.0, false);
    s.note_on(60, 1.0);
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 880.0).abs() < 16.0, "{}", freq_est(&l, 44100.0));

    // round 190hq fallback (no tempo hook): `setSongTempo` steps the rate
    let mut s = warped(false);
    s.note_on(60, 1.0);
    let _ = render_block(&mut s, 4410);
    s.set_song_tempo(240.0);
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 880.0).abs() < 8.0, "{}", freq_est(&l, 44100.0));
    s.set_song_tempo(120.0);
    let (l, _) = render_block(&mut s, 22050);
    assert!((freq_est(&l, 44100.0) - 440.0).abs() < 8.0, "{}", freq_est(&l, 44100.0));
}

// Fruity Slicer / Slicex slice playback (`sliceMailbox` + the note-on slice
// selection, C++ `Instruments.cpp`): each key from the first key up plays
// its slice at the original pitch, the voice stops at the slice's end
// (or plays to the file's end with `slices_to_end`), a key with no slice
// does not sound, and the 125-key table (issue #160) remaps keys
#[test]
fn sampler_slice_playback_and_key_table() {
    // four quarters, a different pitch in each
    let quarter: usize = 11025;
    let mut s_data = SampleData::new();
    s_data.sample_rate = 44100.0;
    for (q, f) in [200.0, 300.0, 400.0, 500.0].into_iter().enumerate() {
        for i in 0..quarter {
            let t = (q * quarter + i) as f64 / 44100.0;
            s_data.left.push((2.0 * std::f64::consts::PI * f * t).sin() as f32);
        }
    }
    let sample = Arc::new(s_data);
    let sliced = |to_end: bool| {
        let mut s = SamplerInstrument::new(Some(sample.clone()), false);
        s.prepare(44100.0);
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::Sampler;
        c.sampler.slices = vec![0.0, 0.25, 0.5, 0.75];
        c.sampler.slice_first_key = 60;
        c.sampler.slices_to_end = to_end;
        c.sampler.slices_cut_at_end = true;
        s.configure(&c, 120.0);
        s
    };
    // keys 60..63 play slices 0..3 at their own pitches (no transposition)
    for (key, f) in [(60, 200.0), (61, 300.0), (62, 400.0), (63, 500.0)] {
        let mut s = sliced(false);
        s.note_on(key, 1.0);
        let (l, _) = render_block(&mut s, 5512);
        assert!((freq_est(&l, 44100.0) - f).abs() < 12.0, "key {key}: {}", freq_est(&l, 44100.0));
    }
    // a slice voice ends at its slice's end: slice 0 is long done after 0.4 s
    let mut s = sliced(false);
    s.note_on(60, 1.0);
    let _ = render_block(&mut s, 17640);
    assert!(s.idle());
    // ... unless slices play to the end
    let mut s = sliced(true);
    s.note_on(60, 1.0);
    let _ = render_block(&mut s, 33075); // into the last quarter of the file
    assert!(!s.idle());
    let (l, _) = render_block(&mut s, 5512);
    assert!((freq_est(&l, 44100.0) - 500.0).abs() < 16.0, "{}", freq_est(&l, 44100.0));
    // a key below the first or past the last slice does not sound
    for key in [59, 64] {
        let mut s = sliced(false);
        s.note_on(key, 1.0);
        let (l, _) = render_block(&mut s, 4410);
        assert!(l.iter().all(|v| *v == 0.0) && s.idle());
    }
    // the 125-key table: key 60 plays slice 2, any unmapped key is silent
    let mut s = SamplerInstrument::new(Some(sample.clone()), false);
    s.prepare(44100.0);
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Sampler;
    c.sampler.slices = vec![0.0, 0.25, 0.5, 0.75];
    c.sampler.slice_keys = vec![-1; 125];
    c.sampler.slice_keys[60] = 2;
    s.configure(&c, 120.0);
    s.note_on(60, 1.0);
    let (l, _) = render_block(&mut s, 5512);
    assert!((freq_est(&l, 44100.0) - 400.0).abs() < 12.0, "{}", freq_est(&l, 44100.0));
    s.all_notes_off();
    let _ = render_block(&mut s, 44100);
    s.note_on(61, 1.0);
    let (l, _) = render_block(&mut s, 4410);
    assert!(l.iter().all(|v| *v == 0.0) && s.idle());
    // a channel without slices plays whole-sample transposed notes as before
    let mut s = SamplerInstrument::new(Some(sample), false);
    s.prepare(44100.0);
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Sampler;
    s.configure(&c, 120.0);
    s.note_on(72, 1.0);
    let (l, _) = render_block(&mut s, 5512);
    assert!((freq_est(&l, 44100.0) - 400.0).abs() < 12.0, "{}", freq_est(&l, 44100.0));
}

// Fruity Slicer configure (`SamplerInstrument::configure` with `slicer`):
// the slice table comes from the channel's plugin state through
// `fslicer::configure_sampler` on every configure
#[test]
fn fruityslicer_configure_reads_plugin_state() {
    let quarter: usize = 11025;
    let mut s_data = SampleData::new();
    s_data.sample_rate = 44100.0;
    for (q, f) in [200.0, 300.0, 400.0, 500.0].into_iter().enumerate() {
        for i in 0..quarter {
            let t = (q * quarter + i) as f64 / 44100.0;
            s_data.left.push((2.0 * std::f64::consts::PI * f * t).sin() as f32);
        }
    }
    let mut state = fslicer::fresh("loop.wav", 44100);
    state.slices = [0, 11025, 22050, 33075]
        .into_iter()
        .map(|position| fslicer::Slice { position, ..fslicer::Slice::default() })
        .collect();
    let mut s = SamplerInstrument::with_slicer(Some(Arc::new(s_data)), true);
    s.prepare(44100.0);
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::Fruityslicer;
    c.plugin_state = lynx_core::cowvector::CowVector::from_vec(fslicer::write(&state));
    s.configure(&c, 120.0);
    // slice 2 (key 61 in FL's key table) at its own pitch
    s.note_on(61, 1.0);
    let (l, _) = render_block(&mut s, 5512);
    assert!((freq_est(&l, 44100.0) - 300.0).abs() < 12.0, "{}", freq_est(&l, 44100.0));
    // a plain sampler with no plugin state configures untouched
    let mut s = SamplerInstrument::with_slicer(None, true);
    s.prepare(44100.0);
    s.configure(&ChannelDef::default(), 120.0);
    assert!(s.idle());
}

/// A rack stock with a fixed number of shifters to hand out (`take`).
struct TestStock {
    rate: f64,
    left: std::sync::Mutex<i32>,
}

impl ShifterStock for TestStock {
    fn sample_rate(&self) -> f64 {
        self.rate
    }
    fn take(&self, _kind: i32) -> Option<Box<KeepPitchShifter>> {
        let mut left = self.left.lock().unwrap();
        if *left > 0 {
            *left -= 1;
            Some(Box::new(KeepPitchShifter::new()))
        } else {
            None
        }
    }
}

// The shifter pool (`prepareKeyShift` / `useShifterStock`, round 190gn,
// `tests/Ram190gnTests.inc`): without a stock all 8 shifters are made up
// front; with one, only the planned count is, and slots fill from the
// stock as voices reach them — the same sound either way. A stock at
// another sample rate is dropped, and more than 8 transposed voices at
// once play resampled
#[test]
fn sampler_shifter_pool_stock_and_exhaustion() {
    let keep_pitch = |sample: Arc<SampleData>| {
        let mut s = SamplerInstrument::new(Some(sample), false);
        s.prepare(44100.0);
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::Sampler;
        c.sampler.keep_pitch = true;
        s.configure(&c, 120.0);
        s
    };
    // no stock: prepareKeyShift makes all 8
    let mut s = keep_pitch(sine_sample(440.0, 44100.0, 2.0));
    assert_eq!(s.pitch_shifters_held(), 0);
    s.prepare_key_shift(44100.0);
    assert_eq!(s.pitch_shifters_held(), 8);
    s.note_on(72, 1.0);
    let (plain, _) = render_block(&mut s, 11025);
    assert!((freq_est(&plain, 44100.0) - 880.0).abs() < 16.0, "{}", freq_est(&plain, 44100.0));

    // with a stock planned at 0: held grows 0 → 1 at the first shifted
    // note, and the render is identical to the made-up-front pool
    let mut s = keep_pitch(sine_sample(440.0, 44100.0, 2.0));
    s.use_shifter_stock(Some(Arc::new(TestStock { rate: 44100.0, left: std::sync::Mutex::new(4) })), 0);
    s.prepare_key_shift(44100.0);
    assert_eq!(s.pitch_shifters_held(), 0);
    s.note_on(72, 1.0);
    assert_eq!(s.pitch_shifters_held(), 1);
    let (stocked, _) = render_block(&mut s, 11025);
    assert_eq!(plain, stocked);

    // an empty stock: the voice plays resampled (its octave lasts 1 s, not 2)
    let mut s = keep_pitch(sine_sample(440.0, 44100.0, 2.0));
    s.use_shifter_stock(Some(Arc::new(TestStock { rate: 44100.0, left: std::sync::Mutex::new(0) })), 0);
    s.prepare_key_shift(44100.0);
    s.note_on(72, 1.0);
    assert_eq!(s.pitch_shifters_held(), 0);
    let _ = render_block(&mut s, 66150); // 1.5 s: the resampled voice is long done
    assert!(s.idle());

    // a stock at another sample rate is dropped (all 8 made up front)
    let mut s = keep_pitch(sine_sample(440.0, 44100.0, 2.0));
    s.use_shifter_stock(Some(Arc::new(TestStock { rate: 48000.0, left: std::sync::Mutex::new(0) })), 0);
    s.prepare_key_shift(44100.0);
    assert_eq!(s.pitch_shifters_held(), 8);

    // keep pitch off: prepareKeyShift does nothing
    let mut s = SamplerInstrument::new(Some(sine_sample(440.0, 44100.0, 2.0)), false);
    s.prepare(44100.0);
    s.configure(&ChannelDef::default(), 120.0);
    s.use_shifter_stock(Some(Arc::new(TestStock { rate: 44100.0, left: std::sync::Mutex::new(4) })), 3);
    s.prepare_key_shift(44100.0);
    assert_eq!(s.pitch_shifters_held(), 0);

    // exhaustion: 8 shifted voices sounding, the 9th plays resampled —
    // a fourth-down octave resampled outlasts every shifted voice
    let mut s = keep_pitch(sine_sample(440.0, 44100.0, 0.3));
    s.prepare_key_shift(44100.0);
    for key in 65..73 {
        s.note_on(key, 0.5);
    }
    s.note_on(36, 0.5); // −24 st: resampled it lasts 1.2 s, shifted 0.3 s
    let _ = render_block(&mut s, 17640); // 0.4 s
    assert!(!s.idle());
    let (l, _) = render_block(&mut s, 4410);
    assert!(energy(&l) > 0.0);
}
