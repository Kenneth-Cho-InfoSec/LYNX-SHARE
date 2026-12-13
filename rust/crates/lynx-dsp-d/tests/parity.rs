//! DSP parity harness for the engines ported in `lynx-dsp`, `lynx-dsp-b`,
//! `lynx-fx` and `lynx-physmod`.
//!
//! Each case renders a deterministic stimulus (impulse, sine sweep or seeded
//! noise) through one Rust engine and compares the result with a stored golden
//! vector. `fixtures/cpp.txt` holds vectors from the C++ reference
//! (`build-cpp/physmodrender`); `fixtures/rust.txt` holds regression vectors
//! captured from the Rust ports where no matching C++ tool is buildable in this
//! workspace.
//!
//! A mismatch reports the engine name, the first differing sample and the
//! maximum absolute error, and fails the test when it is beyond the fixture's
//! documented tolerance.
//!
//! Regenerate the regression vectors with:
//! `cargo test -p lynx-dsp-d --test parity -- --ignored generate_regression_fixtures`

use std::fmt::Write as _;

use lynx_dsp::apex_limiter::{self, ApexLimiterEffect};
use lynx_dsp::effects::Effect;
use lynx_dsp::biquad::Biquad;
use lynx_dsp::block_convolver::BlockConvolver;
use lynx_dsp::complex::C32;
use lynx_dsp::corrode;
use lynx_dsp::crossfader::{self, CrossfadeAssign};
use lynx_dsp::dither::Dither;
use lynx_dsp::ember_classic;
use lynx_dsp::ember_tape::Hysteresis;
use lynx_dsp::fast_math;
use lynx_dsp::fixed_block::FixedBlock;
use lynx_dsp::half_band_block::Stage as HalfBandStage;
use lynx_dsp::harmonia;
use lynx_dsp::ildsp_math;
use lynx_dsp::layout_style;
use lynx_dsp::lr_crossover::LrSplit;
use lynx_dsp::meter_ballistics::{self, PeakHold};
use lynx_dsp::meter_scale::{self, Law};
use lynx_dsp::minphase;
use lynx_dsp::mixsuite::OnePoleHp;
use lynx_dsp::peak_shapes;
use lynx_dsp::physmod::modal_bank::{ModalBank, modal_energy, run_modes};
use lynx_dsp::plate_reverb::{LINES as PLATE_LINES, PlateReverb, TAPS_L, TAPS_R};
use lynx_dsp::platter;
use lynx_dsp::soft_clip;
use lynx_dsp::soundboard;
use lynx_dsp::spectral_core::{Fft, Stft};
use lynx_dsp::strike_shaper::Shaper;
use lynx_dsp::vitamin_law;
use lynx_dsp::vox_strip;
use lynx_dsp_b::host_slide;
use lynx_dsp_b::morphine;
use lynx_dsp_b::poi_zone;

use lynx_fx::chorus_fx::{fruitychorusfx, hyperchorusfx, vintagechorusfx};
use lynx_fx::fl_legacy_fx::{BassBoostEngine, BassBoostState, Delay1Engine, Eq7Engine};
use lynx_physmod::lynx_model as lm;

const RATE: f64 = 48000.0;

// --------------------------------------------------------------------------- deterministic stimuli

/// A one-sample impulse followed by silence.
fn impulse(n: usize) -> Vec<f32> {
    let mut v = vec![0.0f32; n];
    if n > 0 {
        v[0] = 1.0;
    }
    v
}

/// An exponential sine sweep from 20 Hz to 0.45 * rate.
fn sweep(n: usize) -> Vec<f32> {
    let f0 = 20.0f64;
    let f1 = 0.45 * RATE;
    let k = (f1 / f0).ln();
    (0..n)
        .map(|i| {
            let t = i as f64 / RATE;
            let phase = 2.0 * std::f64::consts::PI * f0 * t * (k * t * RATE / (n.max(1) as f64)).exp() / k;
            (0.5 * phase.sin()) as f32
        })
        .collect()
}

/// A fixed-seed xorshift noise source, scaled to about -12 dBFS.
fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed | 1;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            ((s as f64 / u32::MAX as f64) * 2.0 - 1.0) as f32 * 0.25
        })
        .collect()
}

/// Stereo test signal: sweep on the left, seeded noise on the right.
fn stereo(n: usize) -> (Vec<f32>, Vec<f32>) {
    (sweep(n), noise(n, 0x1234_5678))
}

/// Small arithmetic probe shared with the C++ driver (`tests/fixtures/dsp_driver.cpp`):
/// no libm calls, so both sides do the same f32 operations.
fn probe(n: usize) -> Vec<f32> {
    let mut x = 0.0f32;
    (0..n)
        .map(|i| {
            x = x * 0.9 + ((i % 17) as i32 - 8) as f32 * 0.03;
            x
        })
        .collect()
}

fn probe_r(n: usize) -> Vec<f32> {
    let mut x = 0.1f32;
    (0..n)
        .map(|i| {
            x = x * 0.8 + ((i % 13) as i32 - 6) as f32 * 0.02;
            x
        })
        .collect()
}

fn interleave(l: &[f32], r: &[f32]) -> Vec<f32> {
    let mut v = Vec::with_capacity(2 * l.len());
    for i in 0..l.len() {
        v.push(l[i]);
        v.push(r[i]);
    }
    v
}

// --------------------------------------------------------------------------- fixture format

#[derive(Clone, Debug)]
struct Fixture {
    name: String,
    tolerance: f32,
    basis: String,
    stride: usize,
    samples: Vec<f32>,
}

fn parse_fixtures(text: &str) -> Vec<Fixture> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut f = line.split('|');
        let name = f.next().expect("fixture name").trim().to_string();
        let tolerance: f32 = f.next().expect("fixture tolerance").trim().parse().expect("tolerance");
        let basis = f.next().expect("fixture basis").trim().to_string();
        let stride: usize = f.next().expect("fixture stride").trim().parse().expect("stride");
        let samples = f
            .next()
            .expect("fixture samples")
            .split(',')
            .map(|h| f32::from_bits(u32::from_str_radix(h.trim(), 16).expect("sample bits")))
            .collect();
        out.push(Fixture { name, tolerance, basis, stride, samples });
    }
    out
}

fn fixtures() -> Vec<Fixture> {
    let mut v = parse_fixtures(include_str!("fixtures/cpp.txt"));
    v.extend(parse_fixtures(include_str!("fixtures/rust.txt")));
    v
}

// --------------------------------------------------------------------------- cases

struct Case {
    name: &'static str,
    /// Default tolerance used when the regression fixture is regenerated.
    tolerance: f32,
    render: Box<dyn Fn() -> Vec<f32>>,
}

fn case(name: &'static str, tolerance: f32, render: impl Fn() -> Vec<f32> + 'static) -> Case {
    Case { name, tolerance, render: Box::new(render) }
}

fn lynx_model_case(model: i32, key: i32) -> Vec<f32> {
    let state = lm::preset_values(model).to_vec();
    let note = lm::RefNote { start: 0, key, velocity: 0.8, release: -1, cents: 0.0 };
    let out = lm::render_reference(&state, &[note], RATE, 24000, 256, None);
    out.chunks_exact(2).map(|s| s[0]).collect() // the C++ tool writes the mono left channel
}

fn cases() -> Vec<Case> {
    let mut v = Vec::new();

    v.push(case("dsp.biquad", 1e-9, || {
        let mut b = Biquad::default();
        b.set(0.2, 0.4, 0.2, 1.0, -0.4, 0.1);
        let (l, r) = stereo(256);
        let mut out = Vec::with_capacity(512);
        for i in 0..256 {
            out.push(b.process(l[i], 0));
            out.push(b.process(r[i], 1));
        }
        out
    }));

    v.push(case("dsp.dither", 0.0, || {
        let mut d = Dither::new(16, true);
        let mut x = sweep(256);
        d.process(&mut x, 256, 0);
        x
    }));

    v.push(case("dsp.corrode", 1e-6, || {
        let mut e = corrode::Engine::new();
        e.prepare(RATE);
        let (mut l, mut r) = stereo(256);
        let p = [0.6f32, 0.5, 0.4, 0.3, 0.2];
        e.process(&mut l, &mut r, 256, &p);
        interleave(&l, &r)
    }));

    v.push(case("dsp.diptych", 1e-6, || {
        let mut e = lynx_dsp::diptych::Engine::new();
        e.prepare(RATE);
        let (mut l, mut r) = stereo(256);
        let mut p = [0.0f32; lynx_dsp::diptych::COUNT];
        p[lynx_dsp::diptych::MODE] = 0.3;
        p[lynx_dsp::diptych::INPUT] = 0.5;
        p[lynx_dsp::diptych::MIX] = 0.5;
        p[lynx_dsp::diptych::CROSS] = 0.4;
        p[lynx_dsp::diptych::NOISE] = 0.2;
        p[lynx_dsp::diptych::OUTPUT] = 0.5;
        e.process(&mut l, &mut r, 256, &p);
        interleave(&l, &r)
    }));

    v.push(case("dsp.timeprism", 1e-6, || {
        let mut e = lynx_dsp::timeprism::Engine::new();
        e.prepare(RATE);
        let n = 8192;
        let (mut l, mut r) = stereo(n);
        let mut p = [0.0f32; lynx_dsp::timeprism::COUNT];
        p[lynx_dsp::timeprism::TIME] = 0.3;
        p[lynx_dsp::timeprism::FEEDBACK] = 0.4;
        p[lynx_dsp::timeprism::MIX] = 0.5;
        p[lynx_dsp::timeprism::INPUT] = 0.8;
        p[lynx_dsp::timeprism::DELAY_ON] = 1.0;
        p[lynx_dsp::timeprism::RESOLUTION] = 0.2;
        e.process(&mut l, &mut r, n, &p, 120.0);
        interleave(&l, &r)
    }));

    v.push(case("dsp.platter", 1e-6, || {
        let mut e = platter::Engine::new();
        e.prepare(RATE);
        let (mut l, mut r) = stereo(256);
        let mut p = [0.0f32; platter::COUNT];
        p[platter::DRIVE] = 0.6;
        p[platter::TRACING_DRIVE] = 0.4;
        p[platter::PINCH_DRIVE] = 0.3;
        e.process(&mut l, &mut r, 256, &p);
        interleave(&l, &r)
    }));

    v.push(case("dsp.soundboard", 1e-6, || {
        let mut e = soundboard::Engine::new();
        e.prepare(RATE);
        let (mut l, mut r) = stereo(256);
        let mut p = [0.0f32; soundboard::COUNT];
        p[soundboard::TYPE] = 0.5;
        p[soundboard::QUALITY] = 0.6;
        p[soundboard::TUNE] = 0.5;
        p[soundboard::DECAY] = 0.5;
        p[soundboard::MATERIAL] = 0.5;
        e.process(&mut l, &mut r, 256, &p);
        interleave(&l, &r)
    }));

    v.push(case("dsp.harmonia", 1e-6, || {
        let mut e = harmonia::Engine::new();
        e.prepare(RATE);
        let (mut l, mut r) = stereo(1024);
        let mut p = [0.0f32; harmonia::COUNT];
        p[harmonia::param::FREQUENCY] = 0.5;
        p[harmonia::param::DECAY] = 0.5;
        p[harmonia::param::STRETCH] = 0.5;
        e.process(&mut l, &mut r, 1024, &p);
        interleave(&l, &r)
    }));

    v.push(case("dsp.ember_classic", 1e-6, || {
        let mut e = ember_classic::Engine::new();
        e.prepare(RATE);
        let (mut l, mut r) = stereo(256);
        e.process(&mut l, &mut r, 256);
        interleave(&l, &r)
    }));

    v.push(case("dsp.vox_strip", 1e-6, || {
        let mut e = vox_strip::Engine::new();
        e.prepare(RATE);
        let (mut l, mut r) = stereo(256);
        e.process(&mut l, &mut r, 256);
        interleave(&l, &r)
    }));

    v.push(case("dsp.strike_shaper", 1e-6, || {
        let mut e = Shaper::new();
        e.prepare(RATE);
        let (mut l, mut r) = stereo(256);
        let p = [0.5f32; 8];
        e.process(&mut l, &mut r, 256, &p);
        interleave(&l, &r)
    }));

    v.push(case("dsp.ember_tape", 1e-6, || {
        let mut h = Hysteresis::new();
        sweep(256).into_iter().map(|x| h.process(x as f64) as f32).collect()
    }));

    v.push(case("dsp.mixsuite_onepole", 1e-12, || {
        let mut f = OnePoleHp::new();
        f.set(RATE, 200.0);
        sweep(256).into_iter().map(|x| f.process(x, 0)).collect()
    }));

    v.push(case("dsp.lr_crossover", 1e-9, || {
        let mut x = LrSplit::new();
        x.design(RATE, 1000.0, 24);
        let mut out = Vec::new();
        for s in sweep(256) {
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            x.run(s, 0, &mut lo, &mut hi);
            out.push(lo);
            out.push(hi);
        }
        out
    }));

    v.push(case("dsp.block_convolver", 1e-6, || {
        let mut c = BlockConvolver::new();
        c.set_kernel(&impulse(16), 64);
        sweep(256).into_iter().map(|x| c.push(x)).collect()
    }));

    v.push(case("dsp.modal_bank", 0.0, || {
        let mut b = ModalBank::default();
        b.groups = 3;
        for k in 0..24 {
            let w = 0.05 + 0.01 * k as f32;
            b.pr[k] = 0.999 * w.cos();
            b.pi[k] = 0.999 * w.sin();
            b.drive[k] = 0.001 * (k as f32 + 1.0);
            b.re[k] = 0.5;
            b.im[k] = -0.25;
        }
        let force = noise(128, 0xABCD_1234);
        let mut out = vec![0.0f32; 128];
        run_modes(&mut b, Some(&force), &mut out, 128);
        out.push(modal_energy(&b));
        out
    }));

    v.push(case("dsp.spectral_fft", 1e-6, || {
        let mut fft = Fft::default();
        fft.prepare(64);
        let mut a: Vec<C32> = sweep(64).into_iter().map(|x| C32::new(x, 0.0)).collect();
        fft.run(&mut a, false);
        a.into_iter().flat_map(|c| [c.re, c.im]).collect()
    }));

    v.push(case("dsp.soft_clip", 1e-6, || {
        let x: Vec<f32> = probe(256).into_iter().map(|v| v * 3.0).collect();
        let mut a = x.clone();
        soft_clip::clip_overs(&mut a);
        let mut b = x;
        soft_clip::legacy_soft_clip(&mut b);
        a.extend(b);
        a
    }));

    v.push(case("dsp.fast_math", 1e-6, || {
        let mut out = Vec::new();
        for i in 0..64 {
            let f = i as f32 * 0.031 - 0.9;
            let d = i as f64 * 0.017 - 0.5;
            out.push(fast_math::expf(f));
            out.push(fast_math::tanh(f));
            out.push(fast_math::exp2(d) as f32);
            out.push(fast_math::exp(d) as f32);
            let b = 0.1 + i as f64 * 0.07;
            out.push(fast_math::log2(b) as f32);
            out.push(fast_math::log10(b) as f32);
            out.push(fast_math::log(b) as f32);
            out.push(fast_math::sin2pi(d) as f32);
            out.push(fast_math::pow(b, d) as f32);
        }
        out
    }));

    v.push(case("dsp.crossfader", 0.0, || {
        let mut out = Vec::new();
        for c in 0..crossfader::CURVE_COUNT {
            for i in 0..=16 {
                out.push(crossfader::curve_gain(c, i as f32 / 16.0));
            }
        }
        for i in 0..=16 {
            let p = i as f32 / 8.0 - 1.0;
            out.push(crossfader::fraction_for(CrossfadeAssign::A, p));
            out.push(crossfader::fraction_for(CrossfadeAssign::B, p));
            out.push(crossfader::gain(2, CrossfadeAssign::A, p));
            out.push(crossfader::gain(2, CrossfadeAssign::B, p));
        }
        for i in 0..=16 {
            let p = i as f32 / 8.0 - 1.0;
            out.push(crossfader::value_of(p));
            out.push(crossfader::position_of(i as f32 / 16.0));
        }
        out
    }));

    v.push(case("dsp.meter_scale", 1e-6, || {
        let mut out = Vec::new();
        for law in [Law::Straight, Law::FlNormal, Law::FlAlternate] {
            for i in 0..=16 {
                let pos = i as f32 / 16.0;
                out.push(meter_scale::db_at_position(pos, law));
                out.push(meter_scale::position_of_db(-60.0 + i as f32 * 4.0, law));
            }
        }
        out
    }));

    v.push(case("dsp.peak_shapes", 1e-6, || {
        let mut out = Vec::new();
        for id in 1..=peak_shapes::COUNT {
            for i in 0..16 {
                out.push(peak_shapes::wave(id, i as f64 / 16.0, 32) as f32);
            }
        }
        out
    }));

    v.push(case("dsp.half_band", 0.0, || {
        let mut s = HalfBandStage::new(5, 1, vec![0.25, 0.5, 0.5, 0.5, 0.25]);
        let input = probe(64);
        let mut up = vec![0.0f32; 128];
        s.up_block(&input, 64, &mut up);
        let mut down = vec![0.0f32; 64];
        s.down_block(&up, 64, &mut down);
        up.extend(down);
        up
    }));

    v.push(case("dsp.fixed_block", 0.0, || {
        let mut fb = FixedBlock::new(64, 2);
        let (mut l, mut r) = (probe(256), probe_r(256));
        {
            let mut io: [&mut [f32]; 2] = [&mut l, &mut r];
            fb.run(&mut io, 256, true, |ch, _done| {
                for (c, chan) in ch.iter_mut().enumerate() {
                    for x in chan.iter_mut() {
                        *x = *x * 0.5 + 0.1 * (c as f32 + 1.0);
                    }
                }
            });
        }
        interleave(&l, &r)
    }));

    v.push(case("dsp.spectral_fft_cpp", 1e-6, || {
        let mut fft = Fft::default();
        fft.prepare(64);
        let mut a: Vec<C32> = probe(64).into_iter().map(|x| C32::new(x, 0.0)).collect();
        fft.run(&mut a, false);
        a.into_iter().flat_map(|c| [c.re, c.im]).collect()
    }));

    v.push(case("dsp.minphase_band", 1e-6, || {
        let mut b = minphase::Band::default();
        b.design(200.0, 4000.0, 2, 1.0);
        probe(256).into_iter().map(|x| b.process(x as f64) as f32).collect()
    }));

    v.push(case("dsp.plate_reverb", 0.0, || {
        let mut p = PlateReverb::new();
        for i in 0..12 {
            p.l[i] = PLATE_LINES[i] + 3;
        }
        p.tl = TAPS_L;
        p.tr = TAPS_R;
        p.c_hc = 0.5;
        p.c_lc = 0.2;
        p.c_damp = 0.4;
        p.c_in = 0.5;
        p.c1 = 0.5;
        p.c2 = 0.5;
        p.g = 0.8;
        p.c48 = 0.6;
        p.c44 = 0.5;
        p.allocate(64);
        let x = probe(512);
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        p.process(&x, &mut l, &mut r, 512);
        interleave(&l, &r)
    }));

    v.push(case("dsp.stft", 1e-6, || {
        let mut st = Stft::default();
        st.prepare(64);
        let (mut l, mut r) = (probe(256), probe_r(256));
        st.process(&mut l, &mut r, 256, |sl, sr| {
            for (x, y) in sl.iter_mut().zip(sr.iter_mut()) {
                *x = *x * 0.5;
                *y = *y * 0.5;
            }
        });
        interleave(&l, &r)
    }));

    v.push(case("dsp.ildsp_math", 0.0, || {
        let mut out = Vec::new();
        for i in 0..64 {
            let x = i as f64 * 0.03 - 0.4;
            out.push(ildsp_math::sin_poly(x, false) as f32);
            out.push(ildsp_math::cos_poly(x, false, false) as f32);
            out.push(ildsp_math::tan_poly(x, false) as f32);
            let (mut n, mut er) = (0i32, 0i32);
            out.push(ildsp_math::reduce_nf(x.abs(), &mut n, &mut er) as f32);
            out.push(n as f32);
            out.push(er as f32);
            out.push(ildsp_math::d2f(x));
            out.push(ildsp_math::cvt_d2i(x * 10.0) as f32);
            out.push(ildsp_math::cvtt_d2i(x * 10.0) as f32);
            // the fused paths: chosen explicitly, so the vector does not depend on the CPU's FMA
            out.push(ildsp_math::pow_exp_tail(x, false) as f32);
            out.push(ildsp_math::pow_exp_tail(x, true) as f32);
            out.push(ildsp_math::sin_poly(x, true) as f32);
            out.push(ildsp_math::cos_poly(x, true, true) as f32);
            out.push(ildsp_math::tan_poly(x, true) as f32);
        }
        out
    }));

    v.push(case("dsp.layout_style", 0.0, || {
        let styles = [layout_style::Style::Pattern, layout_style::Style::ClipLaunch, layout_style::Style::Simple];
        let mut out = Vec::new();
        for s in styles {
            out.push(layout_style::combo_id(s) as f32);
            out.push(layout_style::legacy_clip_launch_flag(s) as i32 as f32);
            out.push(layout_style::from_id(layout_style::id(s)) as i32 as f32);
            out.push(layout_style::from_combo_id(layout_style::combo_id(s)) as i32 as f32);
        }
        out
    }));

    v.push(case("dsp.apex_limiter", 1e-6, || {
        let mut e = ApexLimiterEffect::new();
        e.prepare(RATE);
        let mut p = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        for (i, info) in apex_limiter::info().params.iter().enumerate() {
            p[i] = info.default_value;
        }
        let (mut l, mut r) = (probe(512), probe_r(512));
        e.process(&mut l, &mut r, 512, &p, 120.0);
        interleave(&l, &r)
    }));

    v.push(case("dspb.morphine", 1e-6, || {
        let state = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../lynx-dsp-b/tests/data/morphine_default.bin"))
            .expect("morphine default state");
        let note = morphine::RefNote { release: 400, ..Default::default() };
        morphine::render_reference(&state, &[note], RATE, 512, "", 128, 120.0, false)
            .into_iter()
            .take(256)
            .collect()
    }));

    v.push(case("dspb.host_slide", 0.0, || {
        host_slide::set_pending_glide(host_slide::GlideIn { from_cents: 100.0, samples: 480.0, taken: false });
        host_slide::set_pending_steps(host_slide::Steps::default());
        let mut h = host_slide::HostSlide::default();
        h.anchor(0.0, 1.0);
        let out: Vec<f32> = (0..64).map(|_| h.advance(8.0)).collect();
        host_slide::set_pending_glide(host_slide::GlideIn::default());
        out
    }));

    v.push(case("dspb.poi_tape", 1e-6, || {
        let mut t = poi_zone::Tape::default();
        t.init(1024, 0.0);
        t.set_time(0.35);
        t.set_depth(0.4);
        t.set_lfo(1.0, RATE);
        t.set_lp(8000.0, RATE);
        t.set_hp(200.0, RATE);
        probe(256).into_iter().map(|x| t.tick(x)).collect()
    }));

    v.push(case("dspb.poi_chorus", 1e-6, || {
        let mut c = poi_zone::Chorus::default();
        c.set_rate(RATE);
        c.on = true;
        c.set_rate_param(0.3);
        c.set_depth(0.4);
        c.set_wet(0.5);
        let (mut l, mut r) = stereo(256);
        c.run(&mut l, &mut r, 256);
        interleave(&l, &r)
    }));

    v.push(case("dspb.poi_delay", 1e-6, || {
        let mut d = poi_zone::Delay::default();
        d.set_rate(RATE);
        d.on = true;
        d.set_time(0, 0.25);
        d.set_time(1, 0.3);
        d.set_fb(0.3);
        d.set_mod(0.2);
        d.set_wet(0.5);
        d.set_hpf(0.2);
        d.set_lpf(0.8);
        let (mut l, mut r) = stereo(512);
        d.run(&mut l, &mut r, 512);
        interleave(&l, &r)
    }));

    v.push(case("fx.fl_legacy_bass_boost", 0.0, || {
        let mut e = BassBoostEngine::default();
        e.prepare(48000);
        e.set(&BassBoostState::default());
        let (mut l, mut r) = stereo(256);
        e.process(&mut l, &mut r, 256);
        interleave(&l, &r)
    }));

    v.push(case("fx.hyper_chorus", 1e-6, || {
        let mut e = hyperchorusfx::Engine::new(1);
        e.set_rate(RATE);
        for i in 0..8 {
            e.set_param(i, 0.4);
        }
        let (l, r) = (probe(256), probe_r(256));
        let input = interleave(&l, &r);
        let mut output = vec![0.0f32; input.len()];
        e.render(&input, &mut output, 256);
        output
    }));

    v.push(case("fx.vintage_chorus", 1e-6, || {
        let mut e = vintagechorusfx::Engine::new(1);
        e.set_rate(RATE);
        for i in 0..8 {
            e.set_param(i, 0.4);
        }
        let (l, r) = (probe(256), probe_r(256));
        let input = interleave(&l, &r);
        let mut output = vec![0.0f32; input.len()];
        e.render(&input, &mut output, 256, 120.0, 0.0, true);
        output
    }));

    // The C++ oracle for this case is `tests/fixtures/poizone_gate_driver.cpp`,
    // which includes the internal PoiZone engine source (`src/core/PoiZone.cpp`)
    // and drives `Engine` with this same stimulus; the fixture stores every
    // 16th interleaved sample (stride 16) so 4096 frames cover a gate step.
    v.push(case("dspb.poi_gate", 1e-6, || {
        let state = poi_zone::default_state();
        let mut e = poi_zone::Engine::new();
        e.construct();
        e.load_state(&state);
        e.set_rate(RATE);
        e.set_param(47, 0.8);
        e.set_param(48, 0.5);
        for i in 0..16 {
            e.set_param(49 + i, (i % 2) as f32);
        }
        e.set_param(79, 0.5);
        e.note_on(60, 100);
        e.note_on(67, 90);
        // host level tables as Plugin::tables() computes them for Final.Vol 1,
        // Final.Pan 0 (law A); without them the voices render silence
        let t = 0.78539816339744831f64;
        for k in [60usize, 67] {
            e.host_tl[k] = t.cos() as f32;
            e.host_tr[k] = t.sin() as f32;
        }
        let (mut out_l, mut out_r) = (vec![0.0f32; 4096], vec![0.0f32; 4096]);
        let mut c0 = 0;
        while c0 < 4096 {
            let c = 64.min(4096 - c0);
            let (mut l, mut r) = (vec![0.0f32; c], vec![0.0f32; c]);
            e.process(&mut l, &mut r, c);
            out_l[c0..c0 + c].copy_from_slice(&l);
            out_r[c0..c0 + c].copy_from_slice(&r);
            c0 += c;
        }
        interleave(&out_l, &out_r).into_iter().take(8192).collect()
    }));

    v.push(case("dspb.poi_plugin", 1e-6, || {
        let state = poi_zone::default_state();
        let mut p = poi_zone::Plugin::default();
        p.init(&state, RATE, 64);
        p.note_on(60, 1.0, 0.9, -0.3, 10.0);
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        p.render(&mut l, &mut r, 512, -1.0);
        interleave(&l, &r).into_iter().take(256).collect()
    }));

    v.push(case("tables.crossfader", 0.0, || {
        let mut out = Vec::new();
        for row in lynx_dsp::crossfader_tables::CROSSFADER_TABLE {
            for i in (0..row.len()).step_by(32) {
                out.push(row[i]);
            }
        }
        out
    }));

    v.push(case("tables.ildsp", 0.0, || {
        use lynx_dsp::ildsp_tables as t;
        let mut out = Vec::new();
        for i in (0..t::EXP2T.len()).step_by(7) {
            out.push(t::EXP2T[i] as f32);
        }
        for i in (0..t::RCPT.len()).step_by(17) {
            out.push(t::RCPT[i] as f32);
        }
        for i in (0..t::LNT.len()).step_by(17) {
            out.push(t::LNT[i] as f32);
        }
        for arr in [&t::LGRCP[..], &t::LGHI[..], &t::LGLO[..], &t::LNHIT[..], &t::LNLOT[..]] {
            for i in (0..arr.len()).step_by(11) {
                out.push(arr[i]);
            }
        }
        for i in (0..t::EXPHIT.len()).step_by(7) {
            out.push(t::EXPHIT[i] as f32);
        }
        for i in (0..t::EXPLOT.len()).step_by(7) {
            out.push(t::EXPLOT[i] as f32);
        }
        out
    }));

    v.push(case("dspb.poi_zone", 1e-6, || {
        let state = poi_zone::default_state();
        let note = poi_zone::RefNote { release: 400, ..Default::default() };
        let out = poi_zone::render_reference(&state, &[note], RATE, 512, 128, 120.0, 64, true);
        out.into_iter().take(256).collect()
    }));

    v.push(case("fx.fl_legacy_eq7", 0.0, || {
        let mut e = Eq7Engine::new();
        for (b, g) in [300, -200, 100, -400, 200, -100, 500].into_iter().enumerate() {
            e.set_band(b as i32, g);
        }
        let (mut l, mut r) = stereo(256);
        e.process(&mut l, &mut r, 256);
        interleave(&l, &r)
    }));

    v.push(case("fx.fl_legacy_delay1", 0.0, || {
        let mut e = Delay1Engine::default();
        e.prepare(48000, 512);
        e.set_host_tempo(120.0);
        let (mut l, mut r) = stereo(512);
        e.process(&mut l, &mut r, 512);
        interleave(&l, &r)
    }));

    v.push(case("fx.chorus_fruity", 1e-6, || {
        let mut e = fruitychorusfx::Engine::new();
        e.set_rate(48000);
        for i in 0..8 {
            e.set_param(i, 512);
        }
        let (l, r) = (probe(256), probe_r(256));
        let input = interleave(&l, &r);
        let mut output = vec![0.0f32; input.len()];
        e.render(&input, &mut output, 256);
        output
    }));

    v.push(case("dsp.pitcher", 1e-6, || {
        let mut e = lynx_dsp::pitcher::Pitcher::new();
        e.prepare(RATE);
        let (mut l, mut r) = stereo(512);
        let p = lynx_dsp::pitcher::Params::default();
        e.process(&mut l, &mut r, 512, &p);
        interleave(&l, &r)
    }));

    v.push(case("dsp.ren_dynamics_vox", 1e-6, || {
        let mut e = lynx_dsp::ren_dynamics::Vox::new();
        e.prepare(RATE);
        let (mut l, mut r) = stereo(512);
        let st = lynx_dsp::ren_dynamics::VoxSettings::default();
        e.process(&mut l, &mut r, 512, &st);
        interleave(&l, &r)
    }));

    v.push(case("dsp.loudness_meter", 1e-6, || {
        let mut m = lynx_dsp::loudness::Meter::new();
        m.prepare(RATE);
        let (l, r) = stereo(4096);
        m.process(&l, &r, 4096);
        vec![
            m.momentary() as f32,
            m.short_term_loudness() as f32,
            m.integrated_loudness() as f32,
            m.true_peak_db() as f32,
            m.sample_peak_db() as f32,
        ]
    }));

    v.push(case("dsp.oversampler", 1e-6, || {
        let mut e = lynx_dsp::oversampler::Oversampler::new();
        let mut x = sweep(256);
        e.process(&mut x, 256, |v| (v * 0.8).tanh());
        x
    }));

    v.push(case("fx.convolver", 1e-6, || {
        let kernel = lynx_fx::convolver_fx::Kernel { l: probe(256), r: probe_r(256), tail: 256 };
        let mut e = lynx_fx::convolver_fx::Engine::new();
        e.set_rate(48000);
        e.set_kernel(&kernel);
        e.set_params(&[500, 700, 200, -300]);
        e.reset(false);
        let (mut l, mut r) = (probe(256), probe_r(256));
        e.process(&mut l, &mut r);
        interleave(&l, &r)
    }));

    v.push(case("dsp.parametric_eq_fl", 1e-6, || {
        let mut s = lynx_dsp::parametric_eq_fl::Settings::default();
        s.type_[0] = 6;
        s.freq[0] = 37085;
        s.width[0] = 16384;
        s.gain[0] = 600;
        let mut e = lynx_dsp::parametric_eq_fl::Engine::new();
        e.prepare(RATE);
        e.set(s);
        let (mut l, mut r) = (probe(512), probe_r(512));
        e.process(&mut l, &mut r);
        interleave(&l, &r)
    }));

    v.push(case("dsp.space_verb", 1e-6, || {
        let mut e = lynx_dsp::space_verb::Engine::new();
        e.prepare(RATE);
        e.set(&lynx_dsp::space_verb::Settings::default());
        let (mut l, mut r) = (probe(512), probe_r(512));
        e.process(&mut l, &mut r, 512);
        interleave(&l, &r)
    }));

    v.push(case("dsp.vitamin_law", 1e-6, || {
        let mut e = vitamin_law::Engine::new();
        e.prepare(RATE, vitamin_law::Fit::default());
        let st = vitamin_law::Settings {
            cross_hz: [90.0, 500.0, 2594.0, 9310.0],
            band_gain_db: [2.0, -3.0, 4.0, -6.0, 1.5],
            direct_db: -6.0,
            in_db: 0.0,
            out_db: 0.0,
        };
        let (mut l, mut r) = (probe(256), probe_r(256));
        e.process(&mut l, &mut r, 256, &st);
        interleave(&l, &r)
    }));

    v.push(case("dsp.meter_ballistics", 0.0, || {
        let mut out = Vec::new();
        // tick sequence
        let mut m = PeakHold::default();
        for p in [0.0f32, 0.2, 0.9, 0.5, 0.1, 0.0, 0.0, 0.0, 1.2, 0.0] {
            m.tick(p, 0.86, 45, 0.92);
            out.push(m.level);
            out.push(m.peak);
            out.push(m.hold_left as f32);
            out.push(if m.clipped { 1.0 } else { 0.0 });
        }
        // advance
        let mut a = PeakHold::default();
        a.advance(0.8, 33.3, 0.86, 45, 0.92);
        out.push(a.level); out.push(a.peak); out.push(a.hold_ms_left as f32);
        a.advance(0.1, 33.3, 0.86, 45, 0.92);
        out.push(a.level); out.push(a.peak); out.push(a.hold_ms_left as f32);
        a.advance(0.0, 3000.0, 0.86, 45, 0.92);
        out.push(a.level); out.push(a.peak); out.push(a.hold_ms_left as f32);
        // advance_fl
        let mut f = PeakHold::default();
        f.advance_fl(1.0, 16.0, 0.86);
        out.push(f.level); out.push(f.peak); out.push(f.held_ms as f32);
        f.advance_fl(0.0, 3000.0, 0.86);
        out.push(f.level); out.push(f.peak); out.push(f.held_ms as f32);
        f.advance_fl(0.0, 2000.0, 0.86);
        out.push(f.level); out.push(f.peak); out.push(f.held_ms as f32);
        // fl_peak_fall_db
        for ms in [0.0, 1000.0, 2600.0, 3000.0, 4000.0, 6000.0] {
            out.push(meter_ballistics::fl_peak_fall_db(ms) as f32);
        }
        // reset_clip
        let mut r = PeakHold::default();
        r.tick(1.5, 0.86, 45, 0.92);
        out.push(if r.clipped { 1.0 } else { 0.0 });
        r.reset_clip();
        out.push(if r.clipped { 1.0 } else { 0.0 });
        out.push(r.peak);
        out.push(r.hold_left as f32);
        out
    }));

    v.push(case("fx.fl_legacy_center", 0.0, || {
        let mut e = lynx_fx::fl_legacy_fx::CenterEngine::default();
        e.prepare(48000);
        e.set(&lynx_fx::fl_legacy_fx::CenterState::default());
        let (mut l, mut r) = stereo(256);
        e.process(&mut l, &mut r, 256);
        interleave(&l, &r)
    }));

    v.push(case("physmod.lynx_model.marimba", 1e-5, || lynx_model_case(lm::model::MARIMBA, 60)));
    v.push(case("physmod.lynx_model.vibraphone", 1e-5, || lynx_model_case(lm::model::VIBRAPHONE, 72)));
    v.push(case("physmod.lynx_model.xylophone", 1e-5, || lynx_model_case(lm::model::XYLOPHONE, 72)));
    v.push(case("physmod.lynx_model.glockenspiel", 1e-5, || lynx_model_case(lm::model::GLOCKENSPIEL, 84)));
    v.push(case("physmod.lynx_model.tubularbells", 1e-5, || lynx_model_case(lm::model::TUBULAR_BELLS, 60)));
    v.push(case("physmod.lynx_model.kalimba", 1e-5, || lynx_model_case(lm::model::KALIMBA, 69)));

    v
}

// --------------------------------------------------------------------------- comparison

fn max_error(case: &Case, fixture: &Fixture) -> (f32, usize) {
    let got = (case.render)();
    let mut max_err = 0.0f32;
    for (i, &want) in fixture.samples.iter().enumerate() {
        let idx = i * fixture.stride;
        let g = got.get(idx).copied().unwrap_or(f32::NAN);
        let err = (g - want).abs();
        if !(err <= max_err) {
            max_err = err;
        }
    }
    (max_err, fixture.samples.len())
}

fn check(case: &Case, fixture: &Fixture) {
    let got = (case.render)();
    let mut first: Option<(usize, f32, f32)> = None;
    let mut max_err = 0.0f32;
    for (i, &want) in fixture.samples.iter().enumerate() {
        let idx = i * fixture.stride;
        let g = got.get(idx).copied().unwrap_or(f32::NAN);
        let err = (g - want).abs();
        if !(err <= max_err) {
            max_err = err;
        }
        if first.is_none() && (!(err <= fixture.tolerance) || g.is_nan() != want.is_nan()) {
            first = Some((idx, g, want));
        }
    }
    if let Some((idx, g, w)) = first {
        panic!(
            "{} ({}): first differing sample {}: got {:e}, want {:e}; max abs error {:e} > tolerance {:e}",
            case.name, fixture.basis, idx, g, w, max_err, fixture.tolerance
        );
    }
    assert!(
        max_err <= fixture.tolerance,
        "{} ({}): max abs error {:e} > tolerance {:e}",
        case.name,
        fixture.basis,
        max_err,
        fixture.tolerance
    );
}

#[test]
fn parity() {
    let fixtures = fixtures();
    let cases = cases();
    let mut failures = String::new();
    for case in &cases {
        let Some(fixture) = fixtures.iter().find(|f| f.name == case.name) else {
            writeln!(failures, "{}: no fixture", case.name).unwrap();
            continue;
        };
        if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(case, fixture))) {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "panic".into());
            writeln!(failures, "{msg}").unwrap();
        }
    }
    assert!(failures.is_empty(), "parity mismatches:\n{failures}");
}

/// Prints the measured maximum absolute error of every case against its
/// fixture (documentation for the tolerances in `PORTING.md`).
#[test]
#[ignore]
fn report_max_errors() {
    for case in cases() {
        let fixtures = fixtures();
        let Some(fixture) = fixtures.iter().find(|f| f.name == case.name) else {
            println!("{}: no fixture", case.name);
            continue;
        };
        let (err, _) = max_error(&case, fixture);
        println!(
            "{:<40} max abs error {:e} (tolerance {:e}, {})",
            case.name, err, fixture.tolerance, fixture.basis
        );
    }
}

/// Writes the machine-readable tolerance/error report.
#[test]
#[ignore]
fn write_report() {
    let mut text = String::from(
        "| engine | basis | tolerance | max error | samples |\n\
         | --- | --- | --- | --- | --- |\n",
    );
    let fixtures = fixtures();
    for case in cases() {
        let Some(fixture) = fixtures.iter().find(|f| f.name == case.name) else {
            continue;
        };
        let (err, samples) = max_error(&case, fixture);
        writeln!(
            text,
            "| {} | {} | {:e} | {:e} | {} |",
            case.name, fixture.basis, fixture.tolerance, err, samples
        )
        .unwrap();
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/report.md");
    std::fs::write(path, text).expect("write report");
}

/// The checked-in report must still match what the engines render and every
/// entry must be within its tolerance (a regression fails here too).
#[test]
fn report_matches_measurements() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/report.md");
    let text = std::fs::read_to_string(path).expect("read report.md");
    let fixtures = fixtures();
    let mut checked = 0;
    for line in text.lines().filter(|l| l.starts_with("| ") && !l.starts_with("| engine") && !l.starts_with("| ---")) {
        let cols: Vec<&str> = line.split('|').map(str::trim).collect();
        // ["", engine, basis, tolerance, max error, samples, ""]
        let name = cols[1];
        let basis = cols[2];
        let tolerance: f32 = cols[3].parse().expect("tolerance");
        let stored: f32 = cols[4].parse().expect("max error");
        let case = cases().into_iter().find(|c| c.name == name).unwrap_or_else(|| panic!("{name}: report entry without a case"));
        let fixture = fixtures.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("{name}: report entry without a fixture"));
        assert_eq!(fixture.basis, basis, "{name}: basis changed");
        assert_eq!(fixture.tolerance, tolerance, "{name}: tolerance changed");
        let (err, _) = max_error(&case, fixture);
        assert!(
            err <= tolerance,
            "{name}: max abs error {err:e} > tolerance {tolerance:e}"
        );
        assert!((err - stored).abs() <= 1e-12, "{name}: report says {stored:e}, measured {err:e}");
        checked += 1;
    }
    assert_eq!(checked, cases().len(), "report covers every case");
}

/// The denormal scopes are control-word dependent, so this checks their
/// invariants instead of a golden vector: the mode is flushed inside a scope
/// and restored when it ends.
#[test]
fn denormals_scopes_restore_the_control_word() {
    use lynx_dsp::denormals::{FloatMode, KeepFloatMode, ScopedExtendedPrecision, ScopedFlushDenormals};

    let before = FloatMode::current();
    {
        let _scope = ScopedFlushDenormals::new();
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        assert_eq!(f32::from_bits(1) * 1.0, 0.0, "FTZ/DAZ flushes a denormal input");
    }
    before.apply_here();
    {
        let _keep = KeepFloatMode::new();
        let _scope = ScopedFlushDenormals::new();
    }
    before.apply_here();
    assert_eq!(ScopedExtendedPrecision::control_word(), 0x037F);
    assert!(!ScopedExtendedPrecision::leave_default());
}

/// Every engine in the harness has either an oracle vector or a documented
/// regression-only reason in `tests/fixtures/coverage.md`.
#[test]
fn coverage_manifest_is_complete() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/coverage.md");
    let text = std::fs::read_to_string(path).expect("read coverage.md");
    let (cases_text, modules_text) = text.split_once("## Module inventory").unwrap_or((&text, ""));
    let fixtures = fixtures();
    let all = cases();
    let mut seen = Vec::new();
    for line in cases_text.lines().filter(|l| l.starts_with("| ") && !l.starts_with("| engine") && !l.starts_with("| ---")) {
        let cols: Vec<&str> = line.split('|').map(str::trim).collect();
        let name = cols[1];
        let reference = cols[2];
        let reason = cols[3];
        assert!(!seen.iter().any(|n| n == name), "{name}: listed twice");
        seen.push(name.to_string());
        let Some(fixture) = fixtures.iter().find(|f| f.name == name) else {
            panic!("{name}: no fixture");
        };
        if reference == "oracle" {
            assert_eq!(fixture.basis, "cpp", "{name}: oracle entry without a C++ fixture");
        } else {
            assert_eq!(reference, "regression", "{name}: unknown reference kind");
            assert_eq!(fixture.basis, "regression", "{name}: regression entry without a regression fixture");
            assert!(!reason.is_empty(), "{name}: regression entry needs a reason");
        }
    }
    for case in &all {
        assert!(seen.iter().any(|n| n.as_str() == case.name), "{}: missing from coverage.md", case.name);
    }

    // every top-level public module of the four DSP crates is inventoried
    let mut modules = Vec::new();
    for line in modules_text.lines().filter(|l| l.starts_with("| ") && !l.starts_with("| module") && !l.starts_with("| ---")) {
        let cols: Vec<&str> = line.split('|').map(str::trim).collect();
        assert!(!modules.contains(&cols[1]), "{}: module listed twice", cols[1]);
        modules.push(cols[1]);
    }
    for crate_name in ["lynx-dsp", "lynx-dsp-b", "lynx-fx", "lynx-physmod"] {
        let lib = std::fs::read_to_string(format!(
            "{}/../{crate_name}/src/lib.rs",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap_or_else(|_| panic!("read {crate_name} lib.rs"));
        for line in lib.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("pub mod ") {
                if let Some(m) = rest.strip_suffix(';') {
                    let name = format!("{crate_name}::{}", m.trim());
                    assert!(modules.contains(&name.as_str()), "{name}: missing from the module inventory");
                }
            }
        }
    }
} 

/// Regression guard for the `lynx-physmod` parity finding: `prm.index` is an
/// `i32`, so it must be compared against a cast loop index, never a `usize`.
#[test]
fn physmod_parity_index_finding_is_guarded() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../lynx-physmod/tests/parity.rs");
    let text = std::fs::read_to_string(path).expect("read lynx-physmod parity test");
    let line = text
        .lines()
        .find(|l| l.contains("prm.index"))
        .expect("the prm.index assertion exists");
    assert!(
        line.contains("as i32"),
        "prm.index is i32; the comparison must cast the loop index: {line}"
    );
}

/// Writes `tests/fixtures/rust.txt` from the current Rust renders.
///
/// Only cases without a C++ reference are written; the physmod vectors in
/// `fixtures/cpp.txt` come from `build-cpp/physmodrender` and are never
/// overwritten here.
#[test]
#[ignore]
fn generate_regression_fixtures() {
    let mut text = String::from(
        "# Regression fixtures captured from the Rust ports (no matching C++ tool in this build).\n\
         # name|tolerance|basis|stride|f32 bits (hex)\n",
    );
    let cpp_names: Vec<String> = parse_fixtures(include_str!("fixtures/cpp.txt"))
        .into_iter()
        .filter(|f| f.basis == "cpp")
        .map(|f| f.name)
        .collect();
    for case in cases() {
        if cpp_names.iter().any(|n| n == case.name) {
            continue;
        }
        let got = (case.render)();
        let n = got.len().min(128);
        write!(text, "{}|{}|regression|1|", case.name, case.tolerance).unwrap();
        for (i, x) in got[..n].iter().enumerate() {
            if i > 0 {
                text.push(',');
            }
            write!(text, "{:08x}", x.to_bits()).unwrap();
        }
        text.push('\n');
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/rust.txt");
    std::fs::write(path, text).expect("write rust fixtures");
}
