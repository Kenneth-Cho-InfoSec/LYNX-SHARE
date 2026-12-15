//! Tests ported from `tests/LynxModel190niTests.inc`, `LynxModel190nlTests.inc`,
//! `LynxModel190nmTests.inc` and `LynxModel190nnTests.inc`, plus golden vectors
//! rendered with the C++ reference (`build-cpp/physmodrender`).
//!
//! The C++ tests' instrument / bank / catalog sections need the engine plumbing
//! (`Instrument`, `ChannelDef`, ...) that lives outside this crate; here they are
//! reduced to the parameter table they exercise.

use lynx_physmod::lynx_model as lm;

const FS: f64 = 48000.0;
const PI: f64 = std::f64::consts::PI;

fn hz(key: f64) -> f64 {
    440.0 * 2.0f64.powf((key - 69.0) / 12.0)
}

fn state(model: i32) -> Vec<f64> {
    lm::preset_values(model).to_vec()
}

fn render(s: &[f64], key: i32, seconds: f64, vel: f32, hold: f64, rate: f64) -> Vec<f32> {
    let n = lm::RefNote {
        start: 0,
        key,
        velocity: vel,
        release: if hold > 0.0 { (hold * rate) as i32 } else { -1 },
        cents: 0.0,
    };
    lm::render_reference(s, &[n], rate, (seconds * rate) as i32, 256, None)
}

fn rms(x: &[f32], t0: f64, t1: f64, rate: f64) -> f64 {
    let mut s = 0.0;
    let mut n = 0;
    let mut i = (t0 * rate) as usize;
    while i < (t1 * rate) as usize && 2 * i < x.len() {
        s += x[2 * i] as f64 * x[2 * i] as f64;
        i += 1;
        n += 1;
    }
    if n > 0 { (s / n as f64).sqrt() } else { 0.0 }
}

// the amplitude of the partial at hz (one-bin DFT), left channel; the phasor is
// advanced by rotation so the tests stay fast in a debug build
fn partial(x: &[f32], t0: f64, t1: f64, hz: f64, rate: f64) -> f64 {
    let a = (t0 * rate) as usize;
    let b = (t1 * rate) as usize;
    if b <= a {
        return 0.0;
    }
    let step = -2.0 * PI * hz / rate;
    let (wr, wi) = (step.cos(), step.sin());
    let (mut zr, mut zi) = ((step * a as f64).cos(), (step * a as f64).sin());
    let (mut ar, mut ai) = (0.0, 0.0);
    for (n, i) in (a..b).enumerate() {
        let v = x[2 * i] as f64;
        ar += v * zr;
        ai += v * zi;
        let nr = zr * wr - zi * wi;
        zi = zr * wi + zi * wr;
        zr = nr;
        if n % 256 == 255 {
            let m = (zr * zr + zi * zi).sqrt();
            zr /= m;
            zi /= m;
        }
    }
    2.0 * (ar * ar + ai * ai).sqrt() / (b - a) as f64
}

fn peak_near(x: &[f32], t0: f64, t1: f64, hz: f64, rate: f64) -> f64 {
    let mut best = 0.0;
    let mut best_hz = hz;
    let mut c = -60.0;
    while c <= 60.0 {
        let f = hz * 2.0f64.powf(c / 1200.0);
        let a = partial(x, t0, t1, f, rate);
        if a > best {
            best = a;
            best_hz = f;
        }
        c += 0.5;
    }
    best_hz
}

fn centroid(x: &[f32], t0: f64, t1: f64) -> f64 {
    let mut num = 0.0;
    let mut den = 0.0;
    let mut f = 100.0;
    while f < 16000.0 {
        let a = partial(x, t0, t1, f, FS);
        num += a * a * f;
        den += a * a;
        f += 100.0;
    }
    if den > 0.0 { num / den } else { 0.0 }
}

fn finite(x: &[f32]) -> bool {
    x.iter().all(|&v| v.is_finite() && (v == 0.0 || v.abs() > 1e-30))
}

fn put16(d: &mut [u8], o: usize, v: u16) {
    d[o..o + 2].copy_from_slice(&v.to_le_bytes());
}

fn putf(d: &mut [u8], o: usize, v: f32) {
    d[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

// ---------------------------------------------------------------------------
// 190ni

#[test]
fn lynxmodel190ni_tables() {
    for m in 0..lm::MODEL_COUNT as i32 {
        let t = lm::built_in_table(m);
        assert_eq!(t.model, m);
        assert!(t.anchors.len() >= 10);
        assert!(lm::built_in_table_bytes(m) <= 25 * 1024);
        assert!(t.provenance.iter().any(|&b| b != 0));
        for i in 0..t.anchors.len() {
            let a = t.anchors[i];
            assert!(a.count >= 3 && a.count <= 44 && a.contact > 0.0 && a.contact < 0.01);
            assert!(i == 0 || a.key >= t.anchors[i - 1].key);
            let mut main = false;
            for k in 0..a.count as usize {
                main = main || (t.modes[a.first as usize + k].ratio - 1.0).abs() < 0.001;
            }
            assert!(main);
        }
        let mut err = String::new();
        assert!(lm::parse_table(&[], Some(&mut err)).is_none() && !err.is_empty());
        let mut junk = [0u8; 48];
        junk[0..4].copy_from_slice(b"LPM2");
        assert!(lm::parse_table(&junk, None).is_none());
    }
    assert_eq!(lm::model_name(lm::model::TUBULAR_BELLS), "Tubular Bells");
    assert_eq!(lm::model_id(lm::model::KALIMBA), "kalimba");
}

#[test]
fn lynxmodel190ni_parse_rejects_damage() {
    // a minimal valid table: one anchor, two modes
    let mut d = vec![0u8; 40 + 32 + 20];
    d[0..4].copy_from_slice(b"LPM1");
    put16(&mut d, 4, 1);
    put16(&mut d, 6, 0);
    put16(&mut d, 8, 1);
    put16(&mut d, 10, 2);
    putf(&mut d, 16, 0.25);
    putf(&mut d, 20, 0.5);
    putf(&mut d, 24, 0.95);
    putf(&mut d, 28, 0.0);
    putf(&mut d, 40, 60.0);
    putf(&mut d, 44, 1.0);
    putf(&mut d, 48, -20.0);
    putf(&mut d, 52, 0.0005);
    put16(&mut d, 56, 0xd000);
    put16(&mut d, 58, 0x6800);
    put16(&mut d, 60, 0x3c00);
    put16(&mut d, 62, 0x4900);
    put16(&mut d, 64, 0);
    put16(&mut d, 66, 2);
    putf(&mut d, 72, 1.0);
    put16(&mut d, 76, 0x0000);
    put16(&mut d, 78, 0x3c00);
    d[80] = 1;
    putf(&mut d, 82, 4.0);
    put16(&mut d, 86, 0xcc00);
    put16(&mut d, 88, 0x3800);
    d[90] = 2;
    let mut err = String::new();
    let t = lm::parse_table(&d, Some(&mut err));
    assert!(t.is_some());
    if let Some(t) = t {
        assert_eq!(t.anchors.len(), 1);
        assert_eq!(t.modes.len(), 2);
        assert_eq!(t.modes[1].ratio, 4.0);
        assert_eq!(t.modes[1].shape, 2);
        assert!((t.modes[1].amp_db + 16.0).abs() < 1e-3);
        assert!((t.modes[1].t60 - 0.5).abs() < 1e-3);
        assert!((t.anchors[0].noise_hz - 2048.0).abs() < 1.0);
        assert!((t.anchors[0].noise_ms - 10.0).abs() < 0.01);
        let n = lm::interpolate(&t, 60.0, 1.0);
        assert_eq!(n.count, 2);
        assert!((n.hz[0] as f64 - hz(60.0)).abs() < 0.01);
        assert!((n.hz[1] / n.hz[0] - 4.0).abs() < 1e-4);
        assert!((20.0 * (n.amp[1] as f64 / n.amp[0] as f64).log10() + 16.0).abs() < 0.01);
    }
    let mut bad = d.clone();
    bad.pop();
    assert!(lm::parse_table(&bad, None).is_none());
    put16(&mut d, 66, 3);
    assert!(lm::parse_table(&d, None).is_none());
    put16(&mut d, 66, 2);
    putf(&mut d, 72, -1.0);
    assert!(lm::parse_table(&d, None).is_none());
}

#[test]
fn lynxmodel190ni_interpolation() {
    let t = lm::built_in_table(lm::model::MARIMBA);
    let k0 = t.anchors[0].key;
    let a = lm::interpolate(t, k0, 1.0);
    assert!((1200.0 * (a.main_hz as f64 / hz(k0 as f64)).log2()).abs() < 0.5);
    let mid = (t.anchors[0].key + t.anchors[3].key) / 2.0 + 0.5;
    let b = lm::interpolate(t, mid, 0.7);
    assert!(b.count > 4);
    assert!((1200.0 * (b.main_hz as f64 / hz(mid as f64)).log2()).abs() < 1.0);
    for k in 1..b.count {
        assert!(b.hz[k] >= b.hz[k - 1]);
    }
    let soft = lm::interpolate(t, 72.0, 0.3);
    let loud = lm::interpolate(t, 72.0, 1.0);
    let softer = lm::interpolate(t, 72.0, 0.1);
    assert!(loud.gain > soft.gain && soft.gain > softer.gain);
    assert!(softer.contact > soft.contact * 0.99);
    let hi = lm::interpolate(t, t.anchors[t.anchors.len() - 1].key + 5.0, 0.8);
    assert!((1200.0 * (hi.main_hz as f64 / hz((t.anchors[t.anchors.len() - 1].key + 5.0) as f64)).log2()).abs() < 0.5);
    for m in 0..lm::MODEL_COUNT as i32 {
        let tm = lm::built_in_table(m);
        let key = ((tm.anchors[0].key + tm.anchors[tm.anchors.len() - 1].key) / 2.0).round();
        let n = lm::interpolate(tm, key, 0.8);
        assert!(n.count >= 5 && n.count <= lm::MAX_MODES);
        assert!((1200.0 * (n.main_hz as f64 / hz(key as f64)).log2()).abs() < 1.0);
    }
}

#[test]
fn lynxmodel190ni_mode_shapes() {
    assert!((lm::mode_shape(0, 1, 0.2242) as f64).abs() < 0.01);
    assert!((lm::mode_shape(0, 1, 0.7758) as f64).abs() < 0.01);
    assert!((lm::mode_shape(0, 2, 0.5) as f64).abs() < 0.01);
    assert!((lm::mode_shape(0, 1, 0.0) as f64).abs() > 1.9);
    assert!((lm::mode_shape(0, 1, 0.5) as f64).abs() > 1.0);
    assert!((lm::mode_shape(1, 1, 0.0) as f64).abs() < 1e-4);
    assert!((lm::mode_shape(1, 1, 1.0) as f64).abs() > 1.9);
    for k in 1..=14 {
        let s = lm::mode_shape(0, k, 0.37);
        assert!(s.is_finite() && (s as f64).abs() < 2.5);
    }
    assert_eq!(lm::mode_shape(0, 0, 0.3), 1.0);
}

#[test]
fn lynxmodel190ni_simd_paths_same_bits() {
    // The C++ compares the modal core's SSE baseline path with its AVX path
    // bit for bit (and a whole note rendered on both). The Rust port of
    // `ModalBank` (`lynx_dsp::physmod::modal_bank`, re-exported here) has no
    // runtime dispatch: `run_modes` is the baseline loop and
    // `modes_use_avx()` is false, so the two entry points are the same code
    // path. The random-bank comparison below is the C++ test's, with its
    // exact LCG, draws and group counts (6 groups, then one fewer: the AVX
    // path's odd tail).
    let mut r: u32 = 12345;
    let mut rnd = move || {
        r = r.wrapping_mul(1664525).wrapping_add(1013904223);
        ((r >> 8) as f32) / 16777216.0
    };
    for groups in [lm::MAX_MODES / lm::LANE_GROUP, lm::MAX_MODES / lm::LANE_GROUP - 1] {
        let mut a = lm::ModalBank::default();
        a.groups = groups as i32;
        for k in 0..groups * lm::LANE_GROUP {
            let w = 0.02 + 2.5 * rnd() as f64;
            let rr = 0.999 + 0.000999 * rnd() as f64;
            a.pr[k] = (rr * w.cos()) as f32;
            a.pi[k] = (rr * w.sin()) as f32;
            a.drive[k] = rnd() - 0.5;
            a.re[k] = rnd() - 0.5;
            a.im[k] = rnd() - 0.5;
        }
        let mut b = a;
        let mut force = [0.0f32; lm::MAX_BLOCK];
        for x in &mut force {
            *x = rnd();
        }
        let mut out_a = [0.0f32; lm::MAX_BLOCK];
        let mut out_b = [0.0f32; lm::MAX_BLOCK];
        lm::run_modes(&mut a, Some(&force), &mut out_a, lm::MAX_BLOCK);
        lm::run_modes_baseline(&mut b, Some(&force), &mut out_b, lm::MAX_BLOCK);
        lm::run_modes(&mut a, None, &mut out_a, 100);
        lm::run_modes_baseline(&mut b, None, &mut out_b, 100);
        let bits = |xs: &[f32]| xs.iter().map(|x| x.to_bits()).collect::<Vec<u32>>();
        assert_eq!(bits(&out_a), bits(&out_b));
        assert_eq!(bits(&a.re), bits(&b.re));
        assert_eq!(bits(&a.im), bits(&b.im));
        assert!(!lm::modes_use_avx());
    }
    // a whole note on both paths: the same bits (one path in the port, above)
    let s = state(lm::model::VIBRAPHONE);
    assert_eq!(render(&s, 72, 0.5, 0.8, -1.0, FS), render(&s, 72, 0.5, 0.8, -1.0, FS));
}

#[test]
fn lynxmodel190ni_note_physics() {
    for m in 0..lm::MODEL_COUNT as i32 {
        let t = lm::built_in_table(m);
        let key = ((t.anchors[0].key + t.anchors[t.anchors.len() - 1].key) / 2.0).round() as i32;
        let x = render(&state(m), key, 1.5, 0.8, -1.0, FS);
        assert!(finite(&x));
        assert!(rms(&x, 0.0, 0.2, FS) > 1e-3);
        assert!(rms(&x, 1.0, 1.5, FS) < rms(&x, 0.02, 0.3, FS));
        let mut peak = 0.0f32;
        for &v in &x {
            peak = peak.max(v.abs());
        }
        assert!(peak < 1.0);
        if m != lm::model::TUBULAR_BELLS {
            let f = peak_near(&x, 0.05, 0.85, hz(key as f64), FS);
            assert!((1200.0 * (f / hz(key as f64)).log2()).abs() < 3.0);
        }
    }
    let s = state(lm::model::MARIMBA);
    for key in [60, 72, 84] {
        if lm::interpolate(lm::built_in_table(lm::model::MARIMBA), key as f32, 0.8).rise_ms > 2.0 {
            let x = render(&s, key, 0.1, 0.8, -1.0, FS);
            assert!(partial(&x, 0.0005, 0.004, hz(key as f64), FS) < partial(&x, 0.02, 0.04, hz(key as f64), FS));
        }
    }
    assert_eq!(render(&s, 72, 0.4, 0.8, -1.0, FS), render(&s, 72, 0.4, 0.8, -1.0, FS));
    for rate in [44100.0, 96000.0] {
        let x = render(&s, 72, 0.6, 0.8, -1.0, rate);
        assert!(finite(&x));
        assert!((1200.0 * (peak_near(&x, 0.05, 0.55, hz(72.0), rate) / hz(72.0)).log2()).abs() < 3.0);
    }
    let mut e = lm::Engine::new();
    e.prepare(FS);
    e.set_values(&lm::preset_values(lm::model::XYLOPHONE));
    e.note(84, 0.8, 0.0);
    let mut l = vec![0.0f32; 256];
    let mut r = vec![0.0f32; 256];
    let mut blocks = 0;
    while !e.idle() && blocks < 48000 * 30 / 256 {
        l.fill(0.0);
        r.fill(0.0);
        e.render(&mut l, &mut r, 256);
        blocks += 1;
    }
    assert!(e.idle() && blocks < 48000 * 20 / 256);
}

#[test]
fn lynxmodel190ni_knobs_follow_the_physics() {
    let base = state(lm::model::MARIMBA);
    let with = |i: usize, v: f64| {
        let mut s = base.clone();
        s[i] = v;
        s
    };
    let key = 72;
    let reference = render(&base, key, 1.2, 0.8, -1.0, FS);
    let hard = render(&with(lm::p::HARDNESS, 0.9), key, 1.2, 0.8, -1.0, FS);
    let soft = render(&with(lm::p::HARDNESS, 0.1), key, 1.2, 0.8, -1.0, FS);
    assert!(centroid(&hard, 0.0, 0.05) > centroid(&reference, 0.0, 0.05));
    assert!(centroid(&reference, 0.0, 0.05) > centroid(&soft, 0.0, 0.05));
    let damped = render(&with(lm::p::DAMPING, 0.9), key, 1.2, 0.8, -1.0, FS);
    let free = render(&with(lm::p::DAMPING, 0.1), key, 1.2, 0.8, -1.0, FS);
    assert!(rms(&damped, 0.6, 1.0, FS) < 0.5 * rms(&reference, 0.6, 1.0, FS));
    assert!(rms(&free, 0.6, 1.0, FS) > 1.5 * rms(&reference, 0.6, 1.0, FS));
    let t = lm::built_in_table(lm::model::MARIMBA);
    let node = ((0.7758 - t.pos_u0) / (t.pos_u1 - t.pos_u0)) as f64;
    let at_node = render(&with(lm::p::POSITION, node), key, 1.0, 0.8, -1.0, FS);
    let centre = render(&with(lm::p::POSITION, 0.0), key, 1.0, 0.8, -1.0, FS);
    assert!(partial(&at_node, 0.1, 0.6, hz(key as f64), FS) < 0.2 * partial(&centre, 0.1, 0.6, hz(key as f64), FS));
    let res = render(&with(lm::p::RESONATOR, 1.0), key, 1.0, 0.8, -1.0, FS);
    assert!(partial(&res, 0.05, 0.3, hz(key as f64), FS) > 2.0 * partial(&reference, 0.05, 0.3, hz(key as f64), FS));
    let bright = render(&with(lm::p::TONE, 1.0), key, 1.0, 0.8, -1.0, FS);
    assert!(centroid(&bright, 0.0, 0.2) > centroid(&reference, 0.0, 0.2));
    let short_rel = render(&with(lm::p::RELEASE, 0.0), key, 1.0, 0.8, 0.1, FS);
    let ring = render(&with(lm::p::RELEASE, 1.0), key, 1.0, 0.8, 0.1, FS);
    assert!(rms(&short_rel, 0.4, 0.8, FS) < 0.01 * rms(&ring, 0.4, 0.8, FS));
    let flat_soft = render(&with(lm::p::VELOCITY, 0.0), key, 0.5, 0.2, -1.0, FS);
    let flat_loud = render(&with(lm::p::VELOCITY, 0.0), key, 0.5, 1.0, -1.0, FS);
    assert!((20.0 * (rms(&flat_soft, 0.0, 0.4, FS) / rms(&flat_loud, 0.0, 0.4, FS)).log10()).abs() < 0.01);
    assert!(rms(&render(&base, key, 0.5, 0.2, -1.0, FS), 0.0, 0.4, FS) < 0.5 * rms(&render(&base, key, 0.5, 1.0, -1.0, FS), 0.0, 0.4, FS));
    let quiet = render(&with(lm::p::VOLUME, -6.0), key, 0.5, 0.8, -1.0, FS);
    assert!((20.0 * (rms(&quiet, 0.0, 0.4, FS) / rms(&reference, 0.0, 0.4, FS)).log10() + 6.0).abs() < 0.05);
    let quiet_noise = render(&with(lm::p::NOISE, -40.0), key, 0.2, 0.8, -1.0, FS);
    let loud_noise = render(&with(lm::p::NOISE, 12.0), key, 0.2, 0.8, -1.0, FS);
    assert!(rms(&loud_noise, 0.0, 0.02, FS) > rms(&quiet_noise, 0.0, 0.02, FS));
    let mut vib = state(lm::model::VIBRAPHONE);
    vib[lm::p::RELEASE] = 1.0;
    let mut mot = vib.clone();
    mot[lm::p::MOTOR] = 6.0;
    let still = render(&vib, 72, 1.5, 0.8, -1.0, FS);
    let moving = render(&mot, 72, 1.5, 0.8, -1.0, FS);
    let wobble = |x: &[f32]| {
        let mut lv = Vec::new();
        let mut t0 = 0.3;
        while t0 < 1.3 {
            lv.push(20.0 * (partial(x, t0, t0 + 0.02, hz(72.0), FS) + 1e-12).log10());
            t0 += 0.02;
        }
        let mut dev = 0.0;
        for i in 1..lv.len() - 1 {
            dev += (lv[i] - 0.5 * (lv[i - 1] + lv[i + 1])).abs();
        }
        dev / lv.len() as f64
    };
    assert!(wobble(&moving) > 3.0 * wobble(&still) + 0.05);
}

#[test]
fn lynxmodel190ni_voices() {
    let mut e = lm::Engine::new();
    e.prepare(FS);
    e.set_values(&lm::preset_values(lm::model::TUBULAR_BELLS));
    let mut l = vec![0.0f32; 256];
    let mut r = vec![0.0f32; 256];
    for k in 0..40 {
        e.note(60 + k % 24, 0.9, 0.0);
        e.render(&mut l, &mut r, 64);
    }
    assert_eq!(e.active_voices(), lm::MAX_VOICES);
    for k in 0..lm::MAX_VOICES {
        assert!(e.modes_of_voice(k) > 0 && e.modes_of_voice(k) <= lm::MAX_MODES);
    }
    e.all_notes_off();
    e.reset();
    assert!(e.idle());
    assert!(lm::Engine::footprint_bytes() < 128 * 1024);
}

#[test]
fn lynxmodel190ni_instrument_and_catalog() {
    use lynx_core::song::{ChannelDef, InstrumentKind};
    use lynx_physmod::{banks, catalog, genpresets, instrument, model_params, natives};
    // the channel's parameter table: every knob once, unique names, defaults inside their ranges, texts
    let table = lm::engine_params();
    assert_eq!(table.len(), lm::PARAM_COUNT);
    let mut names = std::collections::HashSet::new();
    for i in 0..lm::PARAM_COUNT {
        let prm = &table[i];
        assert_eq!(prm.index, i as i32);
        assert!(prm.high > prm.low && !prm.name.is_empty());
        names.insert(prm.name.clone());
        for m in 0..lm::MODEL_COUNT as i32 {
            let d = lm::preset_values(m)[i];
            assert!(d >= prm.low as f64 && d <= prm.high as f64);
            assert!(!lm::param_text(i, d).is_empty());
        }
    }
    assert_eq!(names.len(), lm::PARAM_COUNT);
    assert_eq!(lm::param_text(lm::p::MOTOR, 0.0), "Off");
    assert_eq!(lm::param_text(lm::p::RELEASE, 1.0), "Ring");
    assert_eq!(lm::param_text(lm::p::MODEL, 4.0), "Tubular Bells");
    assert!(model_params::find(InstrumentKind::LynxModel, lm::p::HARDNESS as i32).is_some());

    // the instrument plays a channel's values
    let mut c = ChannelDef::default();
    c.instrument = InstrumentKind::LynxModel;
    c.model_params = lm::preset(lm::model::GLOCKENSPIEL);
    let mut inst = instrument::make_lynx_model_instrument();
    inst.prepare(FS);
    inst.configure(&c, 120.0);
    inst.note_on(84, 0.8);
    let mut l = vec![0.0f32; 4800];
    let mut r = vec![0.0f32; 4800];
    inst.render(&mut l, &mut r, 4800, 1.0, 1.0);
    let mut s = 0.0f64;
    for x in &l {
        s += *x as f64 * *x as f64;
    }
    assert!(s > 1e-4 && !inst.idle());
    inst.set_parameter(lm::p::VOLUME as i32, 0.0); // (0…1 → −40 dB)
    inst.panic();
    assert!(inst.idle());

    // its bank: the six models first-class, the Marimba first (a new channel)
    let bank = banks::bank_of(InstrumentKind::LynxModel).unwrap();
    assert!(bank.len() >= 6 && bank[0].name == "Marimba");
    let mut models = std::collections::BTreeSet::new();
    for pr in bank {
        let mut x = ChannelDef::default();
        x.instrument = InstrumentKind::LynxModel;
        pr.apply(&mut x);
        assert_eq!(x.model_params.len(), lm::STATE_SIZE);
        models.insert(x.model_params[lm::p::MODEL] as i32);
    }
    assert_eq!(models.len(), lm::MODEL_COUNT);

    // a new channel from FL access with nothing installed: the bank's first preset
    let no_fl = natives::NoFl;
    let fresh = natives::make_channel(InstrumentKind::LynxModel, &no_fl).unwrap();
    assert_eq!(fresh.instrument, InstrumentKind::LynxModel);
    assert_eq!(fresh.model_params.len(), lm::STATE_SIZE);

    // the catalog: a LYNX-own engine in Synth special
    let engine = catalog::instrument_engine(InstrumentKind::LynxModel).unwrap();
    assert_eq!(engine.name, "LYNX Model");
    assert_eq!(catalog::fl_category("LYNX Model", true), "Synth special");

    // the user's presets: a saved LYNX Model sound reads back identically
    let mut saved = ChannelDef::default();
    saved.instrument = InstrumentKind::LynxModel;
    saved.model_params = lm::preset(lm::model::KALIMBA);
    saved.model_params[lm::p::HARDNESS] = 0.73;
    assert_eq!(genpresets::kind_id(InstrumentKind::LynxModel), "lynxmodel");
    assert!(genpresets::can_save(InstrumentKind::LynxModel));
    let back = genpresets::from_text(&genpresets::to_text("Thumb", &saved)).unwrap();
    assert_eq!(back.kind, InstrumentKind::LynxModel);
    assert_eq!(back.sound.model_params, saved.model_params);
}

// ---------------------------------------------------------------------------
// 190nl

struct Ml {
    ratio: f32,
    amp_db: f32,
    family: u8,
}

fn table190nl(anchors: &[(f32, Vec<Ml>)], noise_order: u8, gain_db: f32, noise_db_half: u16) -> Vec<u8> {
    let modes: usize = anchors.iter().map(|a| a.1.len()).sum();
    let mut d = vec![0u8; 40 + 32 * anchors.len() + 10 * modes];
    d[0..4].copy_from_slice(b"LPM1");
    put16(&mut d, 4, 1);
    put16(&mut d, 6, 0);
    put16(&mut d, 8, anchors.len() as u16);
    put16(&mut d, 10, modes as u16);
    d[13] = noise_order;
    putf(&mut d, 16, 0.25);
    putf(&mut d, 20, 0.5);
    putf(&mut d, 24, 0.95);
    putf(&mut d, 28, 0.0);
    let mut first = 0usize;
    let mut mo = 40 + 32 * anchors.len();
    for (i, a) in anchors.iter().enumerate() {
        let o = 40 + 32 * i;
        putf(&mut d, o, a.0);
        putf(&mut d, o + 4, 1.0);
        putf(&mut d, o + 8, gain_db);
        putf(&mut d, o + 12, 0.0002);
        put16(&mut d, o + 16, noise_db_half);
        put16(&mut d, o + 18, 0x6800);
        put16(&mut d, o + 20, 0x3c00);
        put16(&mut d, o + 22, 0x5640);
        put16(&mut d, o + 24, first as u16);
        put16(&mut d, o + 26, a.1.len() as u16);
        for m in &a.1 {
            putf(&mut d, mo, m.ratio);
            let h = if m.amp_db == 0.0 { 0x0000 } else if m.amp_db == -12.0 { 0xca00 } else { 0xd000 };
            put16(&mut d, mo + 4, h);
            put16(&mut d, mo + 6, 0x3c00);
            d[mo + 8] = 0;
            d[mo + 9] = m.family;
            mo += 10;
        }
        first += a.1.len();
    }
    d
}

fn level_near(n: &lm::NoteModes, hz: f64) -> f64 {
    let mut best = 0.0f64;
    for k in 0..n.count {
        if (n.hz[k] as f64 / hz - 1.0).abs() < 0.01 {
            best = best.max(n.amp[k] as f64);
        }
    }
    20.0 * (best.max(1e-12) / (n.gain as f64).max(1e-12)).log10()
}

#[test]
fn lynxmodel190nl_families_pair_across_drift() {
    for fam in [0u8, 7u8] {
        let d = table190nl(
            &[
                (60.0, vec![Ml { ratio: 1.0, amp_db: 0.0, family: 1 }, Ml { ratio: 3.0, amp_db: -12.0, family: fam }]),
                (72.0, vec![Ml { ratio: 1.0, amp_db: 0.0, family: 1 }, Ml { ratio: 3.3, amp_db: -12.0, family: fam }]),
            ],
            0,
            -20.0,
            0xd000,
        );
        let t = lm::parse_table(&d, None);
        assert!(t.is_some());
        let Some(t) = t else { continue };
        assert_eq!(t.modes[1].family, fam);
        assert_eq!(t.modes[0].family, 1);
        let n = lm::interpolate(&t, 66.0, 1.0);
        let base = 440.0 * 2.0f64.powf((66.0 - 69.0) / 12.0);
        let mid = base * (3.0f64 * 3.3).sqrt();
        if fam != 0 {
            assert_eq!(n.count, 2);
            assert!((level_near(&n, mid) + 12.0).abs() < 0.1);
        } else {
            assert_eq!(n.count, 3);
            assert!((level_near(&n, base * 3.0) + 18.02).abs() < 0.1);
            assert!((level_near(&n, base * 3.3) + 18.02).abs() < 0.1);
        }
    }
    let d = table190nl(
        &[
            (60.0, vec![Ml { ratio: 1.0, amp_db: 0.0, family: 1 }, Ml { ratio: 3.0, amp_db: -12.0, family: 2 }]),
            (72.0, vec![Ml { ratio: 1.0, amp_db: 0.0, family: 1 }, Ml { ratio: 3.01, amp_db: -12.0, family: 3 }]),
        ],
        0,
        -20.0,
        0xd000,
    );
    let t = lm::parse_table(&d, None);
    assert!(t.is_some() && lm::interpolate(&t.unwrap(), 66.0, 1.0).count == 3);
}

#[test]
fn lynxmodel190nl_absolute_lines_keep_their_pitch() {
    let line = hz(60.0) * 1.5;
    for fam in [lm::ABSOLUTE_FAMILY, 0u8] {
        let d = table190nl(
            &[
                (60.0, vec![Ml { ratio: 1.0, amp_db: 0.0, family: 1 }, Ml { ratio: 1.5, amp_db: -12.0, family: fam }]),
                (72.0, vec![Ml { ratio: 1.0, amp_db: 0.0, family: 1 }]),
            ],
            0,
            -20.0,
            0xd000,
        );
        let t = lm::parse_table(&d, None);
        assert!(t.is_some());
        let Some(t) = t else { continue };
        for key in [55.0f32, 63.0] {
            let n = lm::interpolate(&t, key, 1.0);
            let want = if fam == lm::ABSOLUTE_FAMILY { line } else { hz(key as f64) * 1.5 };
            assert!(level_near(&n, want) > -40.0);
        }
    }
}

#[test]
fn lynxmodel190nl_noise_two_sections() {
    let mut hi = [0.0f64; 2];
    let mut mid = [0.0f64; 2];
    for s in 0..2 {
        let d = table190nl(&[(60.0, vec![Ml { ratio: 1.0, amp_db: 0.0, family: 0 }])], if s == 0 { 0 } else { 2 }, -120.0, 0xd000);
        let mut t = lm::parse_table(&d, None);
        assert!(t.is_some());
        let Some(ref mut t) = t else { return };
        assert_eq!(t.noise_order, if s == 0 { 1 } else { 2 });
        t.anchors[0].noise_db = 100.0;
        let st = state(lm::model::MARIMBA);
        let x = lm::render_reference(&st, &[lm::RefNote::default()], FS, 9600, 256, Some(t));
        let band = |f0: f64, f1: f64| {
            let mut e = 0.0;
            let mut f = f0;
            while f < f1 {
                e += partial(&x, 0.0, 0.2, f, FS).powi(2);
                f += 25.0;
            }
            e
        };
        mid[s] = band(1800.0, 2300.0);
        hi[s] = band(14400.0, 18400.0);
    }
    let skirt1 = 10.0 * (hi[0] / mid[0]).log10();
    let skirt2 = 10.0 * (hi[1] / mid[1]).log10();
    assert!(skirt1 < -12.0 && skirt1 > -30.0);
    assert!(skirt2 < skirt1 - 12.0);
}

#[test]
fn lynxmodel190nl_tables() {
    let order = [2, 1, 2, 2, 2, 2];
    let tagged = [false, false, true, true, true, true];
    for m in 0..lm::MODEL_COUNT as i32 {
        let t = lm::built_in_table(m);
        assert_eq!(t.model, m);
        assert_eq!(t.noise_order, order[m as usize]);
        let with_family = t.modes.iter().filter(|x| x.family != 0).count();
        assert!(if tagged[m as usize] { with_family > t.modes.len() / 4 } else { with_family == 0 });
        let absolute = t.modes.iter().filter(|x| x.family == lm::ABSOLUTE_FAMILY).count();
        assert!(if m == lm::model::KALIMBA { absolute > 0 } else { absolute == 0 });
        let mut key = t.anchors[0].key;
        while key <= t.anchors[t.anchors.len() - 1].key {
            let n = lm::interpolate(t, key, 0.8);
            assert!(n.count >= 3 && n.count <= lm::MAX_MODES);
            assert!((1200.0 * (n.main_hz as f64 / hz(key as f64)).log2()).abs() < 1.0);
            assert!(n.gain.is_finite() && n.gain > 0.0);
            key += 1.0;
        }
    }
}

// ---------------------------------------------------------------------------
// 190nm

struct Mm {
    ratio: f32,
    shape_byte: u8,
    t60_half: u16,
}

fn table190nm(modes: &[Mm], onset: u8, rise_ms: f32) -> Vec<u8> {
    let mut d = vec![0u8; 40 + 32 + 10 * modes.len()];
    d[0..4].copy_from_slice(b"LPM1");
    put16(&mut d, 4, 1);
    put16(&mut d, 6, lm::model::TUBULAR_BELLS as u16);
    put16(&mut d, 8, 1);
    put16(&mut d, 10, modes.len() as u16);
    d[14] = onset;
    putf(&mut d, 16, 0.0);
    putf(&mut d, 20, 0.02);
    putf(&mut d, 24, 0.35);
    putf(&mut d, 40, 60.0);
    putf(&mut d, 44, 1.0);
    putf(&mut d, 48, -20.0);
    putf(&mut d, 52, 0.0002);
    put16(&mut d, 56, 0xd800);
    put16(&mut d, 58, 0x6800);
    put16(&mut d, 60, 0x3c00);
    put16(&mut d, 62, 0x4900);
    put16(&mut d, 64, 0);
    put16(&mut d, 66, modes.len() as u16);
    putf(&mut d, 68, rise_ms);
    let mut mo = 72;
    for m in modes {
        putf(&mut d, mo, m.ratio);
        put16(&mut d, mo + 4, 0);
        put16(&mut d, mo + 6, m.t60_half);
        d[mo + 8] = m.shape_byte;
        mo += 10;
    }
    d
}

fn render_table(t: &lm::Table, length: i32) -> Vec<f32> {
    let mut s = lm::preset_values(lm::model::TUBULAR_BELLS);
    s[lm::p::NOISE] = -40.0;
    lm::render_reference(&s, &[lm::RefNote { start: 0, key: 60, velocity: 1.0, release: -1, cents: 0.0 }], FS, length, 256, Some(t))
}

fn peak_of(t: &lm::Table, from: usize, to: usize) -> f64 {
    let out = render_table(t, 24000);
    let mut pk = 0.0f64;
    for i in 2 * from..2 * to.min(out.len() / 2) {
        pk = pk.max(out[i].abs() as f64);
    }
    pk
}

#[test]
fn lynxmodel190nm_antiphase_bit() {
    let d = table190nm(&[Mm { ratio: 1.0, shape_byte: 3, t60_half: 0x4000 }, Mm { ratio: 1.0, shape_byte: 0x80 | 3, t60_half: 0x4000 }], 0, 0.0);
    let t = lm::parse_table(&d, None);
    assert!(t.is_some());
    let Some(t) = t else { return };
    assert_eq!(t.modes[0].shape, 3);
    assert!(!t.modes[0].invert);
    assert_eq!(t.modes[1].shape, 3);
    assert!(t.modes[1].invert);
    let n = lm::interpolate(&t, 60.0, 1.0);
    assert_eq!(n.count, 2);
    assert_ne!(n.invert[0], n.invert[1]);
    let same = table190nm(&[Mm { ratio: 1.0, shape_byte: 3, t60_half: 0x4000 }, Mm { ratio: 1.0, shape_byte: 3, t60_half: 0x4000 }], 0, 0.0);
    let ts = lm::parse_table(&same, None);
    assert!(ts.is_some());
    let Some(ts) = ts else { return };
    let loud = peak_of(&ts, 0, 24000);
    let quiet = peak_of(&t, 0, 24000);
    assert!(loud > 1.0e-3);
    assert!(quiet < loud * 1.0e-4);
    let beat = table190nm(&[Mm { ratio: 1.0, shape_byte: 0, t60_half: 0x4900 }, Mm { ratio: 1.0038, shape_byte: 0, t60_half: 0x4900 }], 0, 0.0);
    let tb = lm::parse_table(&beat, None);
    assert!(tb.is_some() && lm::interpolate(&tb.unwrap(), 60.0, 1.0).count == 2);
}

#[test]
fn lynxmodel190nm_onset() {
    let modes = [Mm { ratio: 1.0, shape_byte: 0, t60_half: 0x4000 }, Mm { ratio: 2.76, shape_byte: 0, t60_half: 0x3c00 }, Mm { ratio: 5.4, shape_byte: 0, t60_half: 0x3800 }];
    let plain = table190nm(&modes, 0, 0.0);
    let onset = table190nm(&modes, 1, 2.0);
    let twins = table190nm(&modes, 0, 2.0);
    let tp = lm::parse_table(&plain, None);
    let to = lm::parse_table(&onset, None);
    let tt = lm::parse_table(&twins, None);
    assert!(tp.is_some() && to.is_some() && tt.is_some());
    let (Some(tp), Some(to), Some(tt)) = (tp, to, tt) else { return };
    assert_eq!(tp.onset, 0);
    assert_eq!(to.onset, 1);
    assert_eq!(tt.onset, 0);
    let a = render_table(&tp, 24000);
    let b = render_table(&to, 24000);
    let mut e0a = 0.0;
    let mut e0b = 0.0;
    for i in 0..24 {
        e0a += a[2 * i] as f64 * a[2 * i] as f64;
        e0b += b[2 * i] as f64 * b[2 * i] as f64;
    }
    let mut late_diff = 0.0f64;
    let mut late = 0.0f64;
    for i in 1440..4800 {
        late_diff = late_diff.max((a[2 * i] as f64 - b[2 * i] as f64).abs());
        late = late.max(a[2 * i].abs() as f64);
    }
    assert!(e0a > 0.0 && e0b < e0a * 0.05);
    assert!(late > 0.0 && late_diff < late * 1.0e-5);
    let mut e = lm::Engine::new();
    e.prepare(FS);
    e.set_table(&to);
    e.note(60, 1.0, 0.0);
    assert_eq!(e.modes_of_voice(0), 3);
    e.set_table(&tt);
    e.reset();
    e.note(60, 1.0, 0.0);
    assert_eq!(e.modes_of_voice(0), 4);
}

#[test]
fn lynxmodel190nm_equal_power_fade() {
    for fade in [0u8, 1] {
        let d = table190nm(&[Mm { ratio: 1.0, shape_byte: 0, t60_half: 0x4000 }], 0, 0.0);
        let mut two = vec![0u8; 40 + 64 + 40];
        two[..40].copy_from_slice(&d[..40]);
        put16(&mut two, 8, 2);
        put16(&mut two, 10, 4);
        two[15] = fade;
        for a in 0..2 {
            two[40 + 32 * a..40 + 32 * a + 32].copy_from_slice(&d[40..72]);
            putf(&mut two, 40 + 32 * a, if a == 0 { 60.0 } else { 72.0 });
            put16(&mut two, 40 + 32 * a + 24, 2 * a as u16);
            put16(&mut two, 40 + 32 * a + 26, 2);
        }
        let ratios = [1.0f32, 1.5, 1.0, 1.26];
        for k in 0..4 {
            let o = 104 + 10 * k;
            putf(&mut two, o, ratios[k]);
            put16(&mut two, o + 4, if k % 2 == 0 { 0 } else { 0xca00 });
            put16(&mut two, o + 6, 0x4000);
            two[o + 9] = if k % 2 == 0 { 1 } else { lm::ABSOLUTE_FAMILY };
        }
        let t = lm::parse_table(&two, None);
        assert!(t.is_some());
        let Some(t) = t else { continue };
        assert_eq!(t.fade, fade as i32);
        let n = lm::interpolate(&t, 66.0, 1.0);
        let line = hz(60.0) * 1.5;
        let mut best = 0.0f64;
        for k in 0..n.count {
            if (n.hz[k] as f64 / line - 1.0).abs() < 0.005 {
                best = best.max(n.amp[k] as f64);
            }
        }
        let db = 20.0 * (best.max(1e-12) / (n.gain as f64).max(1e-12)).log10();
        assert!((db - if fade == 1 { -15.01 } else { -18.02 }).abs() < 0.1);
    }
}

#[test]
fn lynxmodel190nm_tables() {
    let bells = lm::built_in_table(lm::model::TUBULAR_BELLS);
    let mut hum = 0;
    for a in &bells.anchors {
        let mut low = false;
        for k in 0..a.count as usize {
            low = low || bells.modes[a.first as usize + k].ratio < 0.4;
        }
        hum += if low { 1 } else { 0 };
    }
    assert!(hum * 2 > bells.anchors.len() as i32);
    let kal = lm::built_in_table(lm::model::KALIMBA);
    assert!(kal.onset != 0 && kal.fade == 1);
    for m in [lm::model::MARIMBA, lm::model::VIBRAPHONE, lm::model::XYLOPHONE, lm::model::GLOCKENSPIEL] {
        let t = lm::built_in_table(m);
        assert!(t.onset == 0 && t.fade == 0);
        assert!(!t.modes.iter().any(|x| x.invert));
    }
    let mut s = lm::preset_values(lm::model::KALIMBA);
    s[lm::p::NOISE] = -40.0;
    let out = lm::render_reference(&s, &[lm::RefNote { start: 0, key: 69, velocity: 0.8, release: -1, cents: 0.0 }], FS, 960, 256, None);
    let mut early = 0.0f64;
    let mut later = 0.0f64;
    for i in 0..960 {
        if i < 14 {
            early = early.max(out[2 * i].abs() as f64);
        } else {
            later = later.max(out[2 * i].abs() as f64);
        }
    }
    assert!(later > 0.0 && early < later * 0.5);
}

// ---------------------------------------------------------------------------
// 190nn

#[test]
fn lynxmodel190nn_s_onset() {
    let modes = [Mm { ratio: 1.0, shape_byte: 0, t60_half: 0x4000 }, Mm { ratio: 2.76, shape_byte: 0, t60_half: 0x3c00 }, Mm { ratio: 5.4, shape_byte: 0, t60_half: 0x3800 }];
    let one = table190nm(&modes, 1, 2.0);
    let two = table190nm(&modes, 2, 2.0);
    let bad = table190nm(&modes, 3, 2.0);
    let t1 = lm::parse_table(&one, None);
    let t2 = lm::parse_table(&two, None);
    let t3 = lm::parse_table(&bad, None);
    assert!(t1.is_some() && t2.is_some() && t3.is_some());
    let (Some(t1), Some(t2), Some(t3)) = (t1, t2, t3) else { return };
    assert_eq!(t1.onset, 1);
    assert_eq!(t2.onset, 2);
    assert_eq!(t3.onset, 0);
    let a = render_table(&t1, 24000);
    let b = render_table(&t2, 24000);
    let mut e0a = 0.0;
    let mut e0b = 0.0;
    for i in 0..24 {
        e0a += a[2 * i] as f64 * a[2 * i] as f64;
        e0b += b[2 * i] as f64 * b[2 * i] as f64;
    }
    assert!(e0a > 0.0 && e0b < e0a * 0.25);
    let mut late_diff = 0.0f64;
    let mut late = 0.0f64;
    for i in 1920..4800 {
        late_diff = late_diff.max((a[2 * i] as f64 - b[2 * i] as f64).abs());
        late = late.max(a[2 * i].abs() as f64);
    }
    assert!(late > 0.0 && late_diff < late * 1.0e-5);
    let mut e = lm::Engine::new();
    e.prepare(FS);
    e.set_table(&t2);
    e.note(60, 1.0, 0.0);
    assert_eq!(e.modes_of_voice(0), 3);
}

#[test]
fn lynxmodel190nn_tables() {
    let kal = lm::built_in_table(lm::model::KALIMBA);
    assert!(kal.onset == 2 && kal.fade == 1);
    let mut low = 0;
    for a in &kal.anchors {
        for k in 0..a.count as usize {
            let m = kal.modes[a.first as usize + k];
            low += if m.family == lm::ABSOLUTE_FAMILY && m.ratio < 0.3 && a.key >= 79.0 { 1 } else { 0 };
        }
    }
    assert!(low >= 4);
    for m in 0..lm::model::KALIMBA {
        assert!(lm::built_in_table(m).onset != 2);
    }
}

// ---------------------------------------------------------------------------
// Golden vectors (C++ reference, build-cpp/physmodrender, 48 kHz, 0.25 s)

fn golden(samples: &[(usize, f64)], got: &[f32]) {
    for &(i, want) in samples {
        let v = got[2 * i] as f64;
        assert!(
            (v - want).abs() <= 1e-8 + 1e-5 * want.abs(),
            "sample {i}: got {v:e}, want {want:e}"
        );
    }
}

#[test]
fn golden_marimba_key60() {
    let x = render(&state(lm::model::MARIMBA), 60, 0.25, 0.8, -1.0, FS);
    golden(
        &[
            (0, 1.0796026117532165e-06),
            (1, 1.1121860552520957e-05),
            (2, 4.3052463297499344e-05),
            (3, 9.12151881493628e-05),
            (10, -0.000288053706753999),
            (50, 0.005213526543229818),
            (100, -0.01855168677866459),
            (500, 0.011729177087545395),
            (1000, -0.037482138723134995),
            (2000, 0.0636245533823967),
            (4000, 0.02889947220683098),
            (8000, -0.03898865357041359),
        ],
        &x,
    );
}

#[test]
fn golden_vibraphone_key72() {
    let x = render(&state(lm::model::VIBRAPHONE), 72, 0.25, 0.8, -1.0, FS);
    golden(
        &[
            (0, 1.3210247743700165e-05),
            (1, 7.792688120389357e-05),
            (2, 0.00021516998822335154),
            (3, 0.00018480766448192298),
            (10, -0.0013478613691404462),
            (50, 0.004825503099709749),
            (100, -0.008616868406534195),
            (500, 0.0724446028470993),
            (1000, -0.114227794110775),
            (2000, -0.1457172930240631),
            (4000, 0.010504569858312607),
            (8000, 0.08030980080366135),
        ],
        &x,
    );
}

#[test]
fn golden_kalimba_key69() {
    let x = render(&state(lm::model::KALIMBA), 69, 0.25, 0.8, -1.0, FS);
    golden(
        &[
            (0, 0.0),
            (1, 3.392245844224817e-07),
            (2, 3.1690362902736524e-06),
            (3, 4.4965363485971466e-06),
            (10, 0.0006840617279522121),
            (50, 0.05526401102542877),
            (100, -0.1169353798031807),
            (500, 0.17929071187973022),
            (1000, 0.007450213190168142),
            (2000, 0.1545475274324417),
            (4000, -0.0041403016075491905),
            (8000, 0.05749399587512016),
        ],
        &x,
    );
}

// ---------------------------------------------------------------------------
// FL .fst preset import for LYNX Model

fn wrapper_blob(state: &[u8]) -> Vec<u8> {
    fn record(b: &mut Vec<u8>, id: u32, data: &[u8]) {
        b.extend_from_slice(&id.to_le_bytes());
        b.extend_from_slice(&(data.len() as u64).to_le_bytes());
        b.extend_from_slice(data);
    }
    let mut b = Vec::new();
    b.extend_from_slice(&9u32.to_le_bytes()); // wrapper version (text is UTF-8 from 9)
    record(&mut b, 0x32, &0u32.to_le_bytes()); // plugin type: VST2
    record(&mut b, 0x36, b"LYNX Model");
    record(&mut b, 0x37, b"lynx_model.dll");
    record(&mut b, 0x35, state); // the plugin's saved state
    b
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

#[test]
fn lynxmodel_fst_preset_round_trip() {
    use lynx_core::song::InstrumentKind;
    use lynx_physmod::fl_preset;
    // exact float-bit tokens, including a negative zero
    let mut params = lm::preset(lm::model::KALIMBA);
    params[lm::p::HARDNESS] = 0.73;
    params[lm::p::NOISE] = -0.0;
    let bytes = fl_preset::fst_bytes(&params, "Thumb");
    let ch = fl_preset::channel_from_fst(&bytes).unwrap();
    assert_eq!(ch.instrument, InstrumentKind::LynxModel);
    assert_eq!(bits(&ch.model_params), bits(&params));
    assert_eq!(ch.name, "Thumb");

    // a bank preset is recognised by its exact sound
    let kal = lm::preset(lm::model::KALIMBA);
    assert_eq!(fl_preset::bank_preset_for_state(&kal).unwrap().name, "Kalimba");
    assert!(fl_preset::bank_preset_for_state(&params).is_none());

    // the same payload inside a Fruity Wrapper record
    let wrapped = fl_preset::fst_bytes_with_state(&wrapper_blob(&fl_preset::encode_model_state(&params)), "Wrapped");
    let ch = fl_preset::channel_from_fst(&wrapped).unwrap();
    assert_eq!(bits(&ch.model_params), bits(&params));

    // and after FL's "SSLF" + size prefix (the non-.fst preset convention)
    let payload = fl_preset::encode_model_state(&params);
    let mut sslf = b"SSLF".to_vec();
    sslf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    sslf.extend_from_slice(&payload);
    let ch = fl_preset::channel_from_fst(&fl_preset::fst_bytes_with_state(&sslf, "Sslf")).unwrap();
    assert_eq!(bits(&ch.model_params), bits(&params));
}

#[test]
fn lynxmodel_fst_via_fl_access() {
    use lynx_core::song::InstrumentKind;
    use lynx_physmod::natives::{self, FlAccess};

    struct OneFile(Vec<u8>);
    impl FlAccess for OneFile {
        fn file_exists(&self, path: &str) -> bool {
            path == "user-default.fst"
        }
        fn read_file(&self, path: &str) -> Vec<u8> {
            if path == "user-default.fst" { self.0.clone() } else { Vec::new() }
        }
        fn list_presets(&self, _folder: &str) -> Vec<String> {
            vec!["user-default.fst".to_owned()]
        }
    }

    let params = lm::preset(lm::model::VIBRAPHONE);
    let fl = OneFile(lynx_physmod::fl_preset::fst_bytes(&params, "Mine"));
    let def = natives::channel_from_preset_file(InstrumentKind::LynxModel, "user-default.fst", &fl).unwrap();
    assert_eq!(def.instrument, InstrumentKind::LynxModel);
    assert_eq!(bits(&def.model_params), bits(&params));
    assert_eq!(def.name, "LYNX Model");
    assert!(natives::channel_from_preset_file(InstrumentKind::LynxModel, "missing.fst", &fl).is_none());
}

#[test]
fn lynxmodel_fst_malformed_is_rejected() {
    use lynx_physmod::fl_preset;
    // not a project, truncated, and valid projects with damaged payloads
    let good = fl_preset::fst_bytes(&lm::preset(lm::model::MARIMBA), "Good");
    let mut truncated = good.clone();
    truncated.truncate(good.len() / 2);
    let mut payload = fl_preset::encode_model_state(&lm::preset(lm::model::MARIMBA));
    payload[10] = 0; // count low byte: zero modes
    let zero = fl_preset::fst_bytes_with_state(&payload, "Zero");
    payload[10] = 12; // more than STATE_SIZE
    let too_many = fl_preset::fst_bytes_with_state(&payload, "Many");
    let mut short = fl_preset::encode_model_state(&lm::preset(lm::model::MARIMBA));
    short.pop();
    let short = fl_preset::fst_bytes_with_state(&short, "Short");
    let mut trailing = fl_preset::encode_model_state(&lm::preset(lm::model::MARIMBA));
    trailing.push(0);
    let trailing = fl_preset::fst_bytes_with_state(&trailing, "Trailing");
    let bad_magic = fl_preset::fst_bytes_with_state(b"LYNXMODEL2\0\0\0\0\0\0\0\0", "Magic");
    for bad in [
        Vec::new(),
        b"FLhd".to_vec(),
        truncated,
        zero,
        too_many,
        short,
        trailing,
        bad_magic,
    ] {
        assert!(fl_preset::channel_from_fst(&bad).is_none());
    }
    // damaged payloads never panic
    for bad in [&b""[..], b"LYNXMODEL1", b"LYNXMODEL1\x01\x00", b"LYNXMODEL1\xff\x00\x00"] {
        assert!(fl_preset::decode_model_state(bad).is_none());
    }
}
