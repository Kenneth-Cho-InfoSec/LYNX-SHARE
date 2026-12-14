//! Tests ported from `tests/Slicer180cTests.inc`, `tests/Issue160Tests.inc`,
//! `tests/Rea167hTests.inc`, `tests/Rea167lTests.inc` and the Pitch Shifter's
//! parameter checks.

use lynx_core::song::{ChannelDef, SamplerSettings};
use lynx_instruments::fslicer::{self, Slice, State};
use lynx_instruments::precompute;
use lynx_instruments::{detect_slices, KeepPitchShifter, Noise, PitchShifterState, SampleData};

fn ramp(frames: usize, rate: f64, stereo: bool) -> SampleData {
    let mut d = SampleData::new();
    d.sample_rate = rate;
    for i in 0..frames {
        d.left.push(0.25 + 0.5 * (0.01 * i as f32).sin());
        if stereo {
            d.right.push(-0.1 + 0.3 * (0.013 * i as f32).cos());
        }
    }
    d
}

fn three_slices() -> State {
    let mut s = fslicer::fresh("C:\\loops\\beat.wav", 44100);
    s.slices.clear();
    for p in [0, 4410, 8820] {
        s.slices.push(Slice { position: p, ..Slice::default() });
    }
    s.slices[1].name = "Snare".into();
    s
}

fn flat(n: usize) -> SampleData {
    let mut d = SampleData::new();
    d.sample_rate = 1000.0;
    d.left = vec![1.0; n];
    d
}

// ---------------------------------------------------------------------------
// Slicer

#[test]
fn slicer_detects_hits() {
    let mut loop_data = SampleData::new();
    loop_data.sample_rate = 48000.0;
    loop_data.left = vec![0.0; 48000];
    let mut noise = Noise::new();
    for hit in 0..4 {
        for i in 0..6000 {
            loop_data.left[hit * 12000 + i] = noise.next() * 0.8 * (-(i as f32) / 1500.0).exp();
        }
    }
    let slices = detect_slices(&loop_data, 0.5, 64);
    assert_eq!(slices.len(), 4);
    for (i, s) in slices.iter().enumerate() {
        assert!((*s - 0.25 * i as f32).abs() < 0.01, "{slices:?}");
    }
}

// ---------------------------------------------------------------------------
// Fruity Slicer state and edits

#[test]
fn slicer_state_round_trip() {
    let mut s = three_slices();
    s.fade_in_ms = 3;
    s.fade_out_ms = 40;
    s.declick = 1;
    s.play_to_end = 1;
    s.first_note = 48;
    s.slices[2].flags = 1;
    s.voice_block = vec![7; 364];
    let bytes = fslicer::write(&s);
    let back = fslicer::parse(&bytes).expect("state");
    assert_eq!(back, s);
    assert_eq!(fslicer::write(&back), bytes);
    assert_eq!(back.slices[1].name, "Snare");
    assert!(back.slices[2].reversed());
    assert_eq!(bytes[0x20] as usize, s.path.len());
    assert!(fslicer::parse(&[1, 2, 3]).is_none());
}

#[test]
fn slicer_slice_lengths_and_sampler_table() {
    let s = three_slices();
    assert_eq!(fslicer::slice_lengths(&s, 20000), vec![4410, 4410, 20000 - 8820]);
    let mut def = ChannelDef::default();
    let mut t = s;
    t.first_note = 48;
    t.play_to_end = 1;
    fslicer::configure_sampler(&mut def, &t, 20000);
    assert_eq!(def.sampler.slices.len(), 3);
    assert_eq!(def.sampler.slices[1], 4410.0 / 20000.0);
    assert_eq!(def.sampler.slice_first_key, 60);
    assert!(def.sampler.slices_to_end);
    t.slices.resize(100, Slice::default());
    assert_eq!(fslicer::first_note(&t), 24);
}

#[test]
fn slicer_key_table_is_fls() {
    let mut s = fslicer::fresh("C:\\loops\\steps.wav", 44100);
    s.slices.clear();
    for i in 0..4 {
        s.slices.push(Slice { name: format!("s{}", i + 1), position: i * 11025, ..Slice::default() });
    }
    let table = fslicer::key_table(&s);
    assert_eq!(table.len(), 125);
    assert_eq!((table[60], table[61], table[62], table[63]), (0, 1, 2, 3));
    assert_eq!((table[59], table[64], table[0], table[124]), (-1, -1, -1, -1));
    s.slices[2].key = 72;
    s.slices[3].key = 60;
    let table = fslicer::key_table(&s);
    assert_eq!((table[72], table[62], table[60], table[61]), (2, -1, 3, 1));
    let mut def = ChannelDef::default();
    fslicer::configure_sampler(&mut def, &s, 4 * 11025);
    assert_eq!(def.sampler.slices.len(), 4);
    assert_eq!(def.sampler.slice_keys, table);
}

#[test]
fn slicer_fades_follow_fl() {
    let mut a = flat(100);
    fslicer::fade_region(&mut a, 0, 99, true);
    assert!((a.left[0] - 1.0 / 101.0).abs() < 1e-6);
    assert!((a.left[99] - 100.0 / 101.0).abs() < 1e-6);

    let mut b = flat(100);
    fslicer::fade_region(&mut b, 0, 99, false);
    // FL: ((e^(t·ln 11) − 1)/10) in single precision, with t running backwards
    let w = |t: f64| ((11.0f64.powf(1.0 - t) - 1.0) / 10.0) as f32;
    assert!((b.left[0] - w(1.0 / 101.0)).abs() < 1e-5, "{} {}", b.left[0], w(1.0 / 101.0));
    assert!((b.left[50] - w(51.0 / 101.0)).abs() < 1e-5);
    assert!(b.left[99] < 0.02 && b.left[0] > 0.97);

    let mut c = flat(20);
    fslicer::fade_region(&mut c, 0, 19, true);
    let cosine = |t: f64| ((1.0 - t) * std::f64::consts::PI).cos().mul_add(1.0, 1.0) * 0.5;
    assert!((c.left[9] as f64 - cosine(10.0 / 21.0)).abs() < 1e-6);
}

#[test]
fn slicer_prepare_reverses_declicks_and_fades() {
    let mut s = three_slices();
    s.declick = 0;
    s.fade_out_ms = 0;
    let sample = ramp(13230, 44100.0, true);

    let same = fslicer::prepare(&sample, &s);
    assert_eq!(same.left, sample.left);
    assert_eq!(same.right, sample.right);

    s.slices[1].flags = 1;
    let rev = fslicer::prepare(&sample, &s);
    assert_eq!(rev.left[4410], sample.left[8819]);
    assert_eq!(rev.left[8819], sample.left[4410]);
    assert_eq!(rev.left[100], sample.left[100]);
    assert_eq!(rev.left[9000], sample.left[9000]);
    s.slices[1].flags = 0;

    s.declick = 1;
    let dc = fslicer::prepare(&sample, &s);
    assert!(dc.left[4409].abs() < 1e-4);
    assert!(dc.left[13229].abs() < 1e-4);
    assert_eq!(dc.left[0], sample.left[0]);
    assert_eq!(dc.left[4410], sample.left[4410]);
    assert_eq!(dc.left[3000], sample.left[3000]);
    s.declick = 0;

    s.fade_in_ms = 10;
    s.fade_out_ms = 60;
    let fd = fslicer::prepare(&sample, &s);
    assert!(fd.left[0] < 0.001);
    assert!(fd.left[4410] < 0.001);
    assert_eq!(fd.left[441], sample.left[441]);
    assert!(fd.left[4409] < 0.01);
}

#[test]
fn slicer_fill_gaps_stretch() {
    let n = 4410;
    let grown = 6000;
    let mut tone = vec![0i16; n];
    for (i, v) in tone.iter_mut().enumerate() {
        *v = (8000.0 * (i as f64 * 0.05).sin()).round() as i16;
    }
    let mut out = vec![0i16; grown];
    fslicer::fill_gaps(&tone, &mut out, n as i32, grown as i32, 1, 44100, 0);
    assert_eq!(&tone[..n / 2 - 900], &out[..n / 2 - 900]);
    let beyond = out[n..].iter().map(|v| v.abs() as i32).max().unwrap();
    assert!(beyond > 100 && beyond < 8001);

    let mut quiet = tone.clone();
    quiet[n - 600..].fill(0);
    let mut padded = vec![7i16; grown];
    fslicer::fill_gaps(&quiet, &mut padded, n as i32, grown as i32, 1, 44100, 0);
    assert_eq!(&quiet[..], &padded[..n]);
    assert!(padded[n..].iter().all(|v| *v == 0));

    let mut s = three_slices();
    s.stretch = 5000;
    let sample = ramp(13230, 44100.0, false);
    let out2 = fslicer::prepare(&sample, &s);
    let f = fslicer::stretch_factor(5000);
    assert!((f - 1.41421356).abs() < 1e-5);
    assert_eq!(out2.frames() as i64, (13230.0 * f as f64).round_ties_even() as i64);
    let starts = fslicer::played_starts(&s, 13230);
    assert_eq!(starts[1], (4410.0 * f as f64).round_ties_even() as i32);
    s.method = 4;
    assert_eq!(fslicer::prepare(&sample, &s).frames(), 13230);
}

#[test]
fn slicer_dump_modes() {
    let mut s = three_slices();
    s.length_beats = 3.0;
    let none = |_: i32| 0;
    let normal = fslicer::dump_notes(&s, 0, 13230, 44100.0, 120.0, 96, &none);
    assert_eq!(normal.len(), 3);
    assert_eq!((normal[1].start, normal[1].length), (96, 96));
    assert_eq!((normal[2].length, normal[2].key), (96, 62));
    let reversed = fslicer::dump_notes(&s, 1, 13230, 44100.0, 120.0, 96, &none);
    assert_eq!((reversed[0].key, reversed[2].key), (62, 60));
    let flat_notes = fslicer::dump_notes(&s, 5, 13230, 44100.0, 120.0, 96, &none);
    assert_eq!((flat_notes[1].key, flat_notes[2].key), (60, 60));
    let up = fslicer::dump_notes(&s, 10, 13230, 44100.0, 120.0, 96, &none);
    assert_eq!((up[0].key, up[1].key), (62, 60));
    let stereo = fslicer::dump_notes(&s, 8, 13230, 44100.0, 120.0, 96, &none);
    assert_eq!((stereo[0].pan, stereo[1].pan), (-16, 16));
    let stutter = fslicer::dump_notes(&s, 14, 13230, 44100.0, 120.0, 96, &none);
    assert_eq!(stutter.len(), 12);
    assert_eq!((stutter[1].start, stutter[1].length), (24, 24));
    let real = fslicer::dump_notes(&s, 9, 13230, 44100.0, 120.0, 96, &none);
    assert_eq!((real[1].start, real[2].start), (19, 38));
    let accent = fslicer::dump_notes(&s, 6, 13230, 44100.0, 120.0, 96, &none);
    assert_eq!(accent[0].velocity, 0.859375);
    assert_eq!(accent[1].velocity, 0.859375);
}

// ---------------------------------------------------------------------------
// Sampler precomputed effects

#[test]
fn precompute_fade_normalize_dc_polarity_swap() {
    let input = ramp(2000, 44100.0, true);
    let n = 2000usize;
    let mut s = SamplerSettings::default();
    assert!(!precompute::needed(&s));
    assert!(precompute::apply(&input, &s).is_none());

    s.precompute.fade_in = 280;
    let out = precompute::apply(&input, &s).expect("fade");
    assert_eq!(out.frames(), n);
    assert!(out.cropped);
    for i in [0usize, 100, 1000, 1999] {
        let g = (1.0 - (n - 1 - i) as f64 * 280.0 / (256.0 * (n - 1) as f64)).max(0.0);
        assert!((out.left[i] as f64 - input.left[i] as f64 * g).abs() < 1e-6);
    }

    s.precompute = Default::default();
    s.precompute.fade_out = 1024;
    let out = precompute::apply(&input, &s).unwrap();
    assert_eq!(out.left[600], 0.0);
    assert!((out.left[100] - input.left[100] * (1.0 - 100.0 * 4.0 / 1999.0) as f32).abs() < 1e-6);

    s.precompute = Default::default();
    s.precompute.normalize = true;
    let out = precompute::apply(&input, &s).unwrap();
    let peak = (0..n).fold(0.0f32, |a, i| a.max(out.left[i].abs()).max(out.right[i].abs()));
    assert!((peak - 1.0).abs() < 1e-6);

    s.precompute = Default::default();
    s.precompute.remove_dc = true;
    s.precompute.reverse_polarity = true;
    let out = precompute::apply(&input, &s).unwrap();
    let mean_l: f64 = out.left.iter().map(|v| *v as f64).sum::<f64>() / n as f64;
    let mean_r: f64 = out.right.iter().map(|v| *v as f64).sum::<f64>() / n as f64;
    assert!(mean_l.abs() < 1e-6 && mean_r.abs() < 1e-6);
    assert!(out.left[5] < 0.0);

    s.precompute = Default::default();
    s.precompute.swap_stereo = true;
    let out = precompute::apply(&input, &s).unwrap();
    assert_eq!((out.left[10], out.right[10]), (input.right[10], input.left[10]));

    s.precompute = Default::default();
    s.precompute.fade_stereo = true;
    let mono = ramp(2000, 44100.0, false);
    let out = precompute::apply(&mono, &s).unwrap();
    assert!(out.is_stereo());
    let a = std::f64::consts::FRAC_PI_2 / 1999.0;
    assert!((out.left[500] as f64 - mono.left[500] as f64 * (500.0 * a).cos()).abs() < 1e-6);
    assert!((out.right[500] as f64 - mono.left[500] as f64 * (1499.0 * a).cos()).abs() < 1e-6);
}

#[test]
fn precompute_trim_and_reverse_order() {
    let mut padded = SampleData::new();
    padded.sample_rate = 44100.0;
    padded.left = vec![0.001; 300];
    padded.left.extend(std::iter::repeat(0.5).take(500));
    padded.left.extend(std::iter::repeat(0.0).take(200));
    let mut s = SamplerSettings::default();
    s.precompute.trim = 256;
    let out = precompute::apply(&padded, &s).unwrap();
    assert_eq!(out.frames(), 500);
    assert_eq!((out.left[0], out.left[499]), (0.5, 0.5));

    let input = ramp(2000, 44100.0, true);
    let mut s = SamplerSettings::default();
    s.reverse = true;
    s.precompute.fade_in = 1024;
    let out = precompute::apply(&input, &s).unwrap();
    assert_eq!(out.left[1990], 0.0);
    assert!((out.left[100] - input.left[100] * (1.0 - 100.0 * 4.0 / 1999.0) as f32).abs() < 1e-6);
}

#[test]
fn precompute_ping_pong_and_crossfade() {
    let mut looped = ramp(1000, 44100.0, false);
    looped.loop_start = 200;
    looped.loop_end = 601;
    let mut s = SamplerSettings::default();
    s.precompute.ping_pong = true;
    let out = precompute::apply(&looped, &s).unwrap();
    assert_eq!(out.frames(), 1000 + 399);
    assert_eq!(out.left[601], looped.left[599]);
    assert_eq!(out.left[999], looped.left[201]);
    assert_eq!((out.loop_start, out.loop_end), (200, 600 + 399 + 1));

    let mut s = SamplerSettings::default();
    s.precompute.crossfade = 1024;
    let out = precompute::apply(&looped, &s).unwrap();
    let c = (401 * 1024) / 2048;
    assert_eq!((out.loop_start, out.loop_end), (200 + c, 601));
    let i = 600 - c + 1 + 50;
    let expect = looped.left[i as usize] * (1.0 - 50.0 / c as f32) + looped.left[250] * (50.0 / c as f32);
    assert!((out.left[i as usize] - expect).abs() < 1e-6);
    s.use_loop_points = false;
    let out = precompute::apply(&looped, &s).unwrap();
    assert_eq!((out.loop_start, out.loop_end), (500, 1000));
}

#[test]
fn precompute_region_crop() {
    let mut input = SampleData::new();
    input.sample_rate = 44100.0;
    input.left = vec![0.5; 4410];
    let mut s = SamplerSettings::default();
    s.region_start = 0.25;
    s.region_end = 0.75;
    assert!(!precompute::needed(&s));
    s.fl_channel = vec![0; 90];
    assert!(precompute::needed(&s));
    let out = precompute::apply(&input, &s).unwrap();
    let s0 = (0.25 * 4409.0f64).round_ties_even() as i64;
    let s1 = s0 + (0.5 * 4409.0f64).round_ties_even() as i64;
    assert_eq!(out.frames() as i64, s1 - s0 + 1);
    assert!((out.crop_from - s0 as f64 / 4409.0).abs() < 1e-9);
    assert!((out.crop_to - s1 as f64 / 4409.0).abs() < 1e-9);
    assert!(out.left[0].abs() < 0.05);
    assert_eq!(out.left[22], 0.5);
    assert_eq!(out.left[1000], 0.5);
    assert!(out.left[out.frames() - 1].abs() < 0.05);
    assert_eq!(out.left[out.frames() - 177], 0.5);
}

#[test]
fn precompute_legacy_delay_boost_eq_ring() {
    let impulse = |frames: usize, stereo: bool, level: f32| {
        let mut d = SampleData::new();
        d.sample_rate = 44100.0;
        d.left = vec![0.0; frames];
        d.left[0] = level;
        if stereo {
            d.right = d.left.clone();
        }
        d
    };
    let mut s = SamplerSettings::default();
    s.precompute.stereo_delay = 2148;
    let out = precompute::apply(&impulse(500, false, 0.5), &s).unwrap();
    assert!(out.is_stereo() && out.frames() == 600);
    assert_eq!((out.right[0], out.left[0], out.left[100]), (0.5, 0.0, 0.5));
    s.precompute.stereo_delay = 1748;
    let out = precompute::apply(&impulse(500, true, 0.5), &s).unwrap();
    assert_eq!(out.frames(), 800);
    assert_eq!((out.left[0], out.right[300], out.right[0]), (0.5, 0.5, 0.0));

    s.precompute = Default::default();
    s.precompute.boost = 64;
    let input = impulse(100, false, 0.3);
    let out = precompute::apply(&input, &s).unwrap();
    assert!((out.left[0] - 1.5).abs() < 1e-6);
    s.precompute.clip = true;
    let out = precompute::apply(&input, &s).unwrap();
    assert_eq!(out.left[0], 1.0);

    s.precompute = Default::default();
    s.precompute.eq = 200;
    let out = precompute::apply(&impulse(100, false, 1.0), &s).unwrap();
    let k = 54.0f32 / 128.0;
    assert_eq!(out.left[0], 1.0);
    assert!((out.left[1] - k).abs() < 1e-6);
    assert!((out.left[3] - k * k * k).abs() < 1e-6);

    s.precompute = Default::default();
    s.precompute.ring_mix = 256;
    s.precompute.ring_freq = 200;
    let mut input = SampleData::new();
    input.sample_rate = 44100.0;
    input.left = vec![1.0; 400];
    input.right = vec![1.0; 400];
    let out = precompute::apply(&input, &s).unwrap();
    let step = 208.0 * 16384.0 / 5760.0;
    for i in [0usize, 1, 77, 399] {
        let ph = (step * i as f64) % 16384.0;
        let expect = (2.0 * std::f64::consts::PI * ph.floor() / 16384.0).sin() as f32;
        assert!((out.left[i] - expect).abs() < 1e-5, "{i}: {} {expect}", out.left[i]);
        let ph2 = (4096.0 + step * i as f64) % 16384.0;
        let expect = (2.0 * std::f64::consts::PI * ph2.floor() / 16384.0).sin() as f32;
        assert!((out.right[i] - expect).abs() < 1e-5);
    }
}

#[test]
fn precompute_lowpass_pogo_reverb() {
    let mut step = SampleData::new();
    step.sample_rate = 44100.0;
    step.left = vec![0.5; 20000];
    let mut s = SamplerSettings::default();
    s.precompute.cutoff = 600;
    let slow = precompute::apply(&step, &s).unwrap();
    s.precompute.cutoff = 900;
    let fast = precompute::apply(&step, &s).unwrap();
    assert!(slow.left[20] < fast.left[20] && fast.left[20] < 0.5);
    assert!((slow.left[19999] - 0.5).abs() < 1e-3);

    let mut ramp_data = SampleData::new();
    ramp_data.sample_rate = 44100.0;
    for i in 0..1001 {
        ramp_data.left.push(i as f32 / 1000.0);
    }
    s.precompute = Default::default();
    s.precompute.pogo = 512;
    let out = precompute::apply(&ramp_data, &s).unwrap();
    assert_eq!(out.frames(), 1001);
    assert!((out.left[500] - (0.5 * std::f64::consts::FRAC_PI_2).sin() as f32).abs() < 1e-4);
    assert!((out.left[1000] - 1.0).abs() < 1e-4 && out.left[0] == 0.0);

    for kind in [0, 1] {
        s.precompute = Default::default();
        s.precompute.reverb = 128;
        s.precompute.reverb_type = kind;
        let mut input = SampleData::new();
        input.sample_rate = 44100.0;
        input.left = vec![0.0; 2000];
        input.left[0] = 1.0;
        let out = precompute::apply(&input, &s).unwrap();
        assert!(out.is_stereo());
        assert!(out.frames() > 2000 && out.frames() <= 2000 + 22050);
        let last = out.frames() - 1;
        assert!(out.left[last].abs().max(out.right[last].abs()) >= 0.001953125);
    }
}

// ---------------------------------------------------------------------------
// Keep-pitch shifter

#[test]
fn pitch_shifter_state_and_text() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&7i32.to_le_bytes());
    for v in [500i32, -300, 2, 1900, 8500, 200, 0, 0, 768, 0, 0, 32768, 0] {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    bytes.extend_from_slice(&32768i32.to_le_bytes());
    bytes.push(1);
    bytes.extend_from_slice(&1i32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&1000i32.to_le_bytes());
    bytes.push(1);
    bytes.push(0);
    assert_eq!(bytes.len(), 75);
    let s = PitchShifterState::parse(&bytes).expect("state");
    assert_eq!(s.version, 7);
    assert_eq!(s.params[0], 500);
    assert!(s.tempo_sync);
    assert_eq!(s.engine, 1);
    assert_eq!(s.detector, 0);
    assert!((s.semitones() - 5.0).abs() < 1e-6);
    assert!(PitchShifterState::parse(&bytes[..68]).is_none());
    assert_eq!(PitchShifterState::param_text(0, 0.75), "+6.00 st");
    assert_eq!(PitchShifterState::param_text(2, 0.0), "left");
    assert_eq!(PitchShifterState::param_text(2, 1.0), "left + right");
    assert_eq!(PitchShifterState::param_text(10, 0.0), "off");
    assert_eq!(PitchShifterState::param_text(12, 1.0), "C6");
    assert_eq!(PitchShifterState::param_text(13, 0.0), "FFT");
    assert_eq!(PitchShifterState::param_text(13, 1.0), "granular");
    assert_eq!(PitchShifterState::raw_range(0), (-1200, 1200));
    assert_eq!(PitchShifterState::normalised(0, 0), 0.5);
}

#[test]
fn keep_pitch_shifts_frequency_but_keeps_length() {
    let rate = 44100.0;
    let n = 44100usize;
    let mut input = vec![0.0f32; n];
    for (i, v) in input.iter_mut().enumerate() {
        *v = (2.0 * std::f32::consts::PI * 220.0 * i as f32 / rate as f32).sin() * 0.5;
    }
    let estimate = |x: &[f32]| {
        // magnitude of a windowed DFT at each candidate: the strongest wins
        let start = 10000;
        let len = 16384;
        let mut peaks: Vec<(f64, f64)> = Vec::new();
        let mut f = 50.0;
        while f < 800.0 {
            let mut re = 0.0;
            let mut im = 0.0;
            for i in 0..len {
                let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / len as f64).cos();
                let a = 2.0 * std::f64::consts::PI * f * i as f64 / rate;
                re += x[start + i] as f64 * w * a.cos();
                im += x[start + i] as f64 * w * a.sin();
            }
            let m = re * re + im * im;
            peaks.push((m, f));
            f += 1.0;
        }
        peaks.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        peaks[0].1
    };
    for ratio in [0.5f64, 1.5, 2.0] {
        let mut shifter = KeepPitchShifter::new();
        shifter.prepare(rate);
        shifter.set_ratio(ratio);
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        shifter.process(&input, &input, &mut l, &mut r, n);
        assert_eq!(l.len(), n);
        let f = estimate(&l);
        assert!((f / (220.0 * ratio)).log2().abs() < 0.12, "ratio {ratio}: {f}");
    }
    let mut shifter = KeepPitchShifter::new();
    shifter.set_ratio(100.0);
    assert_eq!(shifter.ratio(), KeepPitchShifter::MAX_RATIO);
}
