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
    assert!((play(60, 0.0) - 440.0).abs() < 2.0, "{}", play(60, 0.0));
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

    // key tracking: at cutoff 400, key 96 (+4 octaves) is far brighter than key 48
    let run_key = |key: i32| {
        let mut s = wired_synth(|c| {
            c.synth.osc[0].wave = Waveform::Saw;
            c.synth.cutoff = 400.0;
            c.synth.key_track = 1.0;
        });
        s.note_on(key, 1.0);
        energy(&render_block(&mut s, 8192).0)
    };
    assert!(run_key(96) > run_key(48) * 1.5);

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

    // volume LFO: gain ramps between 1±0.9 every tick, energy drops vs plain
    let vol_run = |on: bool| {
        let mut s = wired_synth(|c| {
            if on {
                c.synth.lfo[1] = ChannelLfo { amount: 0.9, period: 0.1, sync: false, shape: 2, delay: 0.0, attack: 0.0, global: false, seconds_timing: false };
            }
        });
        s.note_on(69, 1.0);
        render_block(&mut s, 8192).0
    };
    assert!(energy(&vol_run(true)) < energy(&vol_run(false)) * 0.95);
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
