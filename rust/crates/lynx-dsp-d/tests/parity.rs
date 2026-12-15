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

use lynx_dsp::aether;
use lynx_dsp::apex_limiter::{self, ApexLimiterEffect};
use lynx_dsp::effects::{Effect, EffectInfo, EffectParams};
use lynx_dsp::biquad::Biquad;
use lynx_dsp::block_convolver::BlockConvolver;
use lynx_dsp::complex::C32;
use lynx_dsp::corrode;
use lynx_dsp::crossfader::{self, CrossfadeAssign};
use lynx_dsp::dynamics_suite;
use lynx_dsp::fruity_multiband;
use lynx_dsp::glow;
use lynx_dsp::hush;
use lynx_dsp::voicematch;
use lynx_dsp::dither::Dither;
use lynx_dsp::ember_classic;
use lynx_dsp::ember_tape::Hysteresis;
use lynx_dsp::fast_math;
use lynx_dsp::fixed_block::FixedBlock;
use lynx_dsp::fruity_dynamics;
use lynx_dsp::love_philter;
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
use lynx_dsp::vintage_phaser;
use lynx_dsp::vitamin_law;
use lynx_dsp::vox_strip;
use lynx_dsp_b::harmless;
use lynx_dsp_b::harmless_fx;
use lynx_dsp_b::harmor_patch;
use lynx_dsp_b::harmor_resynth;
use lynx_dsp_b::host_slide;
use lynx_dsp_b::il_fx_kit;
use lynx_dsp_b::morphine;
use lynx_dsp_b::poi_zone;
use lynx_dsp_b::sawer;
use lynx_dsp_b::sytrus;
use lynx_dsp_b::sytrus_engine;
use lynx_dsp_b::toxic;

use lynx_fx::channel_misc_fx;
use lynx_fx::chorus_fx::{fruitychorusfx, hyperchorusfx, vintagechorusfx};
use lynx_fx::delphi_math;
use lynx_fx::effect_response;
use lynx_fx::emphasizer_fx;
use lynx_fx::equo_fx;
use lynx_fx::fl_legacy_fx::{BassBoostEngine, BassBoostState, Delay1Engine, Eq7Engine};
use lynx_fx::multiband_delay_fx;
use lynx_fx::{
    flm_fx, mixsuite as fx_mixsuite, phaserfx, pocket_fx, pocket_fx_a, pocket_fx_b, pocket_fx_c, pocket_fx_d,
    pocket_fx_e, pocket_multi_fx, pocket_reverb, pocket_super_saw,
};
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

/// The effect's default parameter array (what the C++ driver sets from `info()`).
fn default_params(info: &EffectInfo) -> EffectParams {
    let mut p = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
    for (i, param) in info.params.iter().enumerate() {
        p[i] = param.default_value;
    }
    p
}

/// Renders the probe pair through an effect and returns the interleaved output.
fn render_effect(e: &mut dyn Effect, p: &EffectParams, n: usize) -> Vec<f32> {
    let (mut l, mut r) = (probe(n), probe_r(n));
    e.process(&mut l, &mut r, n, p, 120.0);
    interleave(&l, &r)
}

/// Encodes a parameter text as length + byte values, so text laws can use the
/// same sample-vector fixtures as audio (the C++ driver uses the same shape).
fn push_text(out: &mut Vec<f32>, text: &str) {
    out.push(text.len() as f32);
    out.extend(text.bytes().map(|b| b as f32));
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

    v.push(case("dsp.delphi_math", 1e-6, || {
        let mut out = Vec::new();
        for i in 0..64 {
            let x = i as f64 * 0.031 - 0.9;
            let b = 0.1 + i as f64 * 0.07;
            out.push(delphi_math::exp(x) as f32);
            out.push(delphi_math::ln(b) as f32);
            let (s, c) = delphi_math::sin_cos(x);
            out.push(s as f32);
            out.push(c as f32);
            out.push(delphi_math::sin(x) as f32);
            out.push(delphi_math::cos(x) as f32);
            out.push(delphi_math::expm1(x * 0.25) as f32);
            out.push(delphi_math::int_power(0.9 + i as f64 * 0.01, i as i64 - 5) as f32);
            out.push(delphi_math::power(b, x) as f32);
            out.push(delphi_math::sinh(x) as f32);
            out.push(delphi_math::tanh(x) as f32);
        }
        out
    }));

    v.push(case("dspb.il_fx_kit", 1e-6, || {
        let mut out = Vec::new();
        for i in 0..64 {
            let x = i as f32 * 0.031 - 0.9;
            let y = i as f32 * 0.017 - 0.5;
            out.push(il_fx_kit::powf_crt(0.2 + x.abs(), y));
            out.push(il_fx_kit::expf_crt(x));
            out.push(il_fx_kit::sinf_crt(x * 3.0));
            out.push(il_fx_kit::cosf_crt(x * 3.0));
            out.push(il_fx_kit::tanf_crt(x * 0.5));
            let (mut s, mut c) = (0.0, 0.0);
            il_fx_kit::sincos_k(x, &mut s, &mut c);
            out.push(s);
            out.push(c);
        }
        let mut bq = il_fx_kit::LpBiquad::default();
        bq.design(1000.0, 0.7, 48000.0);
        for v in probe(64) {
            out.push(bq.tick(v));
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

    // the same plate engine, ported a second time in `lynx-dsp-b`
    v.push(case("dspb.plate_reverb", 0.0, || {
        let mut p = lynx_dsp_b::plate_reverb::PlateReverb::default();
        for i in 0..12 {
            p.l[i] = lynx_dsp_b::plate_reverb::PlateReverb::LINES[i] + 3;
        }
        p.tl = lynx_dsp_b::plate_reverb::PlateReverb::TAPS_L;
        p.tr = lynx_dsp_b::plate_reverb::PlateReverb::TAPS_R;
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

    v.push(case("fx.channel_misc", 0.0, || {
        let mut out = Vec::new();
        for v in [0, 1, 64, 256, 512, 1024, 2048, 4096] {
            out.push(channel_misc_fx::fl_time_knob_beats(v) as f32);
        }
        for b in [0.0, 0.25, 1.0, 3.5, 12.0] {
            out.push(channel_misc_fx::fl_time_knob_value(b) as f32);
        }
        let map = "header\nMajor, maj, 0, 4, 7\nMinor, min, 0, 3, 7\nSus4, sus4, 0, 5, 7\nbad, bad, x\n";
        for i in [0, 1, 2, 3, 4] {
            let chord = channel_misc_fx::chord_from_fl_map(map, i);
            out.push(chord.len() as f32);
            for x in chord {
                out.push(x as f32);
            }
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

    v.push(case("dsp.aether", 1e-6, || {
        let mut e = aether::make();
        e.prepare(RATE);
        let p = default_params(&aether::info());
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("dsp.glow", 1e-6, || {
        let mut e = glow::make();
        e.prepare(RATE);
        let p = default_params(&glow::info());
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("dsp.hush", 1e-6, || {
        let mut e = hush::make();
        e.prepare(RATE);
        let p = default_params(&hush::info());
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("dsp.fruity_multiband", 1e-6, || {
        let mut e = fruity_multiband::make(None);
        e.prepare(RATE);
        let p = default_params(&fruity_multiband::info());
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("dsp.prism_multiband", 1e-6, || {
        let mut e = lynx_dsp::prism::make(None);
        e.prepare(RATE);
        let p = default_params(&lynx_dsp::prism::info());
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("dsp.dynamics_sentry", 1e-6, || {
        let mut e = dynamics_suite::sentry::Gate::new(None);
        e.prepare(RATE);
        let p = dynamics_suite::sentry::default_params();
        render_effect(&mut e, &p, 256)
    }));

    v.push(case("dsp.voicematch_opto", 1e-6, || {
        let mut e = voicematch::opto::Leveler::new();
        e.prepare(RATE);
        let (mut l, mut r) = (probe(256), probe_r(256));
        e.process(&mut l, &mut r, 256, &voicematch::opto::Settings::default());
        interleave(&l, &r)
    }));

    v.push(case("dsp.voicematch_deesser", 1e-6, || {
        let mut e = voicematch::deesser::DeEsser::new();
        e.prepare(RATE);
        let (mut l, mut r) = (probe(256), probe_r(256));
        e.process(&mut l, &mut r, 256, &voicematch::deesser::Settings::default());
        interleave(&l, &r)
    }));

    v.push(case("dsp.voicematch_vocalds", 1e-6, || {
        let mut e = voicematch::vocalds::DeEsser::new();
        e.prepare(RATE);
        // a loud 8 kHz tone: the de-esser band, so the gain reduction is exercised
        let tone: Vec<f32> = (0..4096)
            .map(|i| (0.9 * (2.0 * std::f64::consts::PI * 8000.0 * i as f64 / RATE).sin()) as f32)
            .collect();
        let (mut l, mut r) = (tone.clone(), tone);
        e.process(&mut l, &mut r, 4096, &voicematch::vocalds::Settings::default());
        // skip the look-ahead so the stored vector holds processed samples
        interleave(&l, &r)[2048..].to_vec()
    }));

    v.push(case("dspb.sawer", 1e-6, || {
        let table: Vec<f32> = (0..sawer::TABLE_SIZE)
            .map(|i| (i as f32 / sawer::TABLE_SIZE as f32) * 2.0 - 1.0)
            .collect();
        let mut p = sawer::Plugin::default();
        p.init(&sawer::default_state(), &table, RATE, 0);
        p.note_on(60, 1.0, 0.9, 0.0, 0.0);
        let (mut l, mut r) = (vec![0.0f32; 2048], vec![0.0f32; 2048]);
        p.render(&mut l, &mut r, 2048, 0.0);
        // skip the attack so the stored vector holds the steady state
        interleave(&l, &r)[1024..].to_vec()
    }));

    v.push(case("dspb.harmless", 0.0, || {
        // a version-12 state: 100 knobs, 7 combos and a 2-entry custom colour table
        let mut blob = Vec::new();
        let mut put = |v: i32| blob.extend_from_slice(&v.to_le_bytes());
        put(12);
        for i in 0..100 {
            put(if (11..23).contains(&i) { 1000 } else { i as i32 });
        }
        for i in 0..7 {
            put(i);
        }
        put(2);
        for v in [0.5f32, 0.25, 0.75, -2.0] {
            put(v.to_bits() as i32);
        }
        let parsed = harmless::harmless_params(&blob).expect("state parses");
        let mut out: Vec<f32> = parsed[..24].to_vec();
        out.extend_from_slice(&parsed[102..110]);
        // the sine-bank kernel
        let (m, top) = (3usize, 24usize);
        let mut osc0: Vec<f64> = (0..top).map(|i| (i as f64 * 0.37).sin()).collect();
        let mut osc1: Vec<f64> = (0..top).map(|i| (i as f64 * 0.11).cos()).collect();
        let osc_c: Vec<f64> = (0..top).map(|i| 2.0 * (0.02 + 0.001 * i as f64).cos()).collect();
        let t: Vec<f64> = (0..top).map(|i| if i % 5 == 0 { 0.0 } else { 0.1 * i as f64 / top as f64 }).collect();
        let a: Vec<f64> = (0..top).map(|i| 0.5 - 0.02 * i as f64).collect();
        let kp: Vec<f64> = (0..=m).map(|j| 0.9993f64.powi(j as i32)).collect();
        let mut acc = vec![0.0f64; 8 * m];
        assert!(harmless::harmless_bank_kernel_for_test(
            0, &mut osc0, &mut osc1, &osc_c, &t, &a, top, m, &kp, &mut acc
        ));
        for x in osc0.iter().chain(osc1.iter()).chain(acc.iter()) {
            out.push(*x as f32);
        }
        out
    }));

    v.push(case("fx.pocket_fx_distortion", 1e-6, || {
        let mut e = pocket_fx::make_distortion();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_limiter_classic", 1e-6, || {
        let mut e = pocket_fx::make_limiter_classic();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_limiter", 1e-6, || {
        let mut e = pocket_fx::make_limiter();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_leveller", 1e-6, || {
        let mut e = pocket_fx::make_leveller();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_gate", 1e-6, || {
        let mut e = pocket_fx::make_gate();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_trance_delay", 1e-6, || {
        let mut e = pocket_fx::make_trance_delay();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_tape_delay", 1e-6, || {
        let mut e = pocket_fx::make_tape_delay();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_a_autoduck", 1e-6, || {
        let mut e = pocket_fx_a::make_autoduck();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_a_chorus", 1e-6, || {
        let mut e = pocket_fx_a::make_chorus();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_a_spacer", 1e-6, || {
        let mut e = pocket_fx_a::make_spacer();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_a_stereoizer", 1e-6, || {
        let mut e = pocket_fx_a::make_stereoizer();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_b_wow_flutter", 1e-6, || {
        let mut e = pocket_fx_b::make_wow_flutter();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_b_phaser", 1e-6, || {
        let mut e = pocket_fx_b::make_phaser();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_b_flanger", 1e-6, || {
        let mut e = pocket_fx_b::make_flanger();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_b_tremolo", 1e-6, || {
        let mut e = pocket_fx_b::make_tremolo();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_c_waveshaper", 1e-6, || {
        let mut e = pocket_fx_c::make_waveshaper();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_c_compressor", 1e-6, || {
        let mut e = pocket_fx_c::make_compressor();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_c_spreader", 1e-6, || {
        let mut e = pocket_fx_c::make_spreader();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_d_comb", 1e-6, || {
        let mut e = pocket_fx_d::make_comb();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_d_multiband", 1e-6, || {
        let mut e = pocket_fx_d::make_multiband();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_d_tape_stop", 1e-6, || {
        let mut e = pocket_fx_d::make_tape_stop();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_e_eq", 1e-6, || {
        let mut e = pocket_fx_e::make_eq();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_e_graphic_eq", 1e-6, || {
        let mut e = pocket_fx_e::make_graphic_eq();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
    }));

    v.push(case("fx.pocket_fx_e_filter", 1e-6, || {
        let mut e = pocket_fx_e::make_filter();
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        render_effect(e.as_mut(), &p, 256)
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

    v.push(case("fx.equo", 1e-6, || {
        let mut e = equo_fx::Engine::new();
        let mut st = equo_fx::State::default();
        st.table[0][0][0] = 0.75;
        st.table[0][1][0] = 0.5;
        st.table[1][2][1] = 0.3;
        st.target[0][0] = equo_fx::Target { value: 0.5, mode: 0 };
        e.set(&st);
        e.prepare(RATE, false);
        e.set_samples_per_tick(RATE * 60.0 / (120.0 * 96.0));
        let (mut l, mut r) = (probe(256), probe_r(256));
        e.process(&mut l, &mut r, 256, None, None);
        interleave(&l, &r)
    }));

    v.push(case("fx.emphasizer", 1e-6, || {
        let mut e = emphasizer_fx::Engine::new();
        e.init(RATE as f32);
        for (k, v) in [6.0f32, 0.5, 1.0, 0.0, 1.0, 3.0].into_iter().enumerate() {
            e.set_param(k as i32, v);
        }
        let (il, ir) = (probe(256), probe_r(256));
        let (mut ol, mut or) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        e.process(&il, &ir, &mut ol, &mut or, 256);
        interleave(&ol, &or)
    }));

    v.push(case("fx.multiband_delay", 1e-6, || {
        let mut e = multiband_delay_fx::Engine::new();
        e.load(&multiband_delay_fx::State::default());
        e.set_sample_rate(RATE);
        let (mut l, mut r) = (probe(512), probe_r(512));
        e.process(&mut l, &mut r, 512);
        interleave(&l, &r)
    }));

    v.push(case("dspb.harmless_fx", 1e-6, || {
        // the shared Harmless / Harmor rack: chorus, delay and plate reverb on
        let mut p = [0i32; 100];
        p[90] = 1;
        p[91] = 500;
        p[92] = 1;
        p[93] = 200;
        p[94] = 100;
        p[95] = 50;
        p[96] = 1;
        p[97] = 800;
        p[98] = 500;
        let t = [0i32; 7];
        let mut rack = harmless_fx::Rack::new();
        rack.prepare(&p, &t, RATE, 120.0, None);
        let (mut l, mut r) = (probe(512), probe_r(512));
        rack.process(&mut l, &mut r, 512, true);
        interleave(&l, &r)
    }));

    v.push(case("dspb.toxic", 1e-6, || {
        let state = toxic::default_state();
        let patch = toxic::parse_state(&state).expect("the default Toxic state parses");
        let spectra = toxic::builtin_spectra("");
        let mut e = toxic::Engine::new();
        e.init(RATE, &patch, spectra, true);
        e.note_on(60, 100);
        let (mut l, mut r) = (vec![0.0f32; 1024], vec![0.0f32; 1024]);
        let mut at = 0;
        while at < 1024 {
            let n = 128.min(1024 - at);
            e.process(n, &mut l[at..at + n], &mut r[at..at + n]);
            at += n;
        }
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

    // Ember's measured character table (`EmberCharacters.inc`) and the Saturn
    // style laws (`EmberSaturnStyles.inc`), exposed as `ember_tables`.
    v.push(case("dsp.ember", 0.0, || {
        use lynx_dsp::ember_tables as t;
        let mut out = Vec::new();
        out.push(t::CHARACTERS as f32);
        for c in &t::CHARACTER_TABLE {
            push_text(&mut out, c.name);
            out.push(c.family as f32);
            out.push(c.p);
            out.push(c.bias);
            out.extend(c.drive_db);
            out.extend(c.gain_db);
            out.push(c.high_passes as f32);
            out.push(c.low_passes as f32);
            out.push(c.hp_hz);
            out.push(c.hp_q);
            out.push(c.lp_hz);
            out.push(c.lp_q);
            out.extend(c.bell_hz);
            out.extend(c.bell_db);
            out.extend(c.bell_q);
            out.push(c.eq_db);
        }
        for s in &t::SATURN_STYLES {
            out.push(s.curve as f32);
            out.push(s.power);
            out.push(s.neg_scale);
            out.push(s.drive_lo_db);
            out.push(s.drive_hi_db);
            out.push(s.ref_db);
            out.push(s.trim_db);
            out.push(s.dynamic_knee as f32);
            out.push(s.amp as f32);
            out.push(s.pres as f32);
            out.push(s.posts as f32);
            for f in s.pre.iter().chain(s.post.iter()) {
                out.push(f.type_ as f32);
                out.push(f.hz);
                out.push(f.db);
                out.push(f.q);
                out.push(f.slope as f32);
            }
        }
        out
    }));

    // Kilohearts Effector laws (`src/core/KiloheartsDsp.h`): the law code map
    // and a probe render of five laws with the same parameters as the
    // in-module goldens.
    v.push(case("dsp.kilohearts", 1e-6, || {
        use lynx_dsp::kilohearts_dsp as kh;
        let mut out = Vec::new();
        out.push(kh::LAW_PARAM as f32);
        out.push(kh::VALUE_PARAM as f32);
        out.push(kh::LAST_PARAM as f32);
        out.push(kh::MAX_SHAPER_POINTS as f32);
        out.push(kh::MAX_GATE_STEPS as f32);
        let laws = [
            kh::Law::None, kh::Law::RingMod, kh::Law::Reverser, kh::Law::Resonator,
            kh::Law::PhaseDistortion, kh::Law::Shaper, kh::Law::Comb, kh::Law::Chorus,
            kh::Law::TranceGate, kh::Law::Distortion, kh::Law::Bitcrush, kh::Law::FreqShift,
            kh::Law::Phaser, kh::Law::Ensemble, kh::Law::NonlinearFilter, kh::Law::Flanger,
            kh::Law::DualDelay, kh::Law::Ensemble2, kh::Law::RingMod2, kh::Law::Formant,
            kh::Law::Delay, kh::Law::Clipper,
        ];
        for law in laws {
            out.push(kh::law_code(law) as f32);
            out.push(kh::law_value(law));
            out.push(kh::law_latency(law) as f32);
            out.push(kh::law_of(kh::law_value(law)) as i32 as f32);
        }
        for v in [0.0f32, 0.1249, 0.125, 0.625, 0.640625, 0.875, 0.890625, 0.9, 1.0] {
            out.push(kh::law_of(v) as i32 as f32);
        }
        let render = |law: kh::Law, set: &[(usize, f32)]| {
            let mut e = kh::Engine::new();
            e.prepare(RATE, true, law);
            let mut p = [0.0f32; kh::LAST_PARAM];
            for &(i, v) in set {
                p[i] = v;
            }
            let (mut l, mut r) = (probe(512), probe_r(512));
            e.process(law, &mut l, &mut r, 512, &p, 1.0, 120.0);
            interleave(&l, &r)
        };
        out.extend(render(kh::Law::RingMod, &[(13, 0.5), (14, 0.3), (15, 0.2), (16, 0.7)]));
        out.extend(render(kh::Law::Shaper, &[
            (13, 0.5), (14, 1.0), (15, 0.5), (17, 3.0 / 16.0), (18, 0.0), (19, 0.0),
            (20, 0.5), (21, 0.75), (22, 1.0), (23, 1.0),
        ]));
        out.extend(render(kh::Law::Distortion, &[(13, 0.5), (14, 0.3), (15, 0.4), (16, 0.4), (17, 0.5), (18, 1.0)]));
        out.extend(render(kh::Law::Clipper, &[(13, 0.6), (14, 0.4), (15, 0.5), (16, 0.5)]));
        let mut gate: Vec<(usize, f32)> = vec![(13, 0.2), (14, 0.3), (15, 0.5), (16, 0.3), (17, 0.5), (18, 0.5), (19, 0.5)];
        for j in 0..kh::MAX_GATE_STEPS {
            gate.push((kh::GATE_STEP_PARAM + j, if j % 8 < 4 { 1.0 } else { 0.0 }));
        }
        out.extend(render(kh::Law::TranceGate, &gate));
        out
    }));

    // MixSuite Ember strip (`lynx-dsp::mixsuite_ember`, `MixSuite.cpp`'s
    // Saturator classic path): the Classic control mapping, an effect render
    // and the pure character / Saturn laws.
    v.push(case("dsp.mixsuite_ember", 1e-6, || {
        use lynx_dsp::mixsuite_ember as me;
        let mut out = Vec::new();
        out.push(me::VOICING as f32);
        out.push(me::CLASSIC_LAW as f32);
        out.push(me::CHARACTER_COUNT as f32);
        let mut p = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        p[me::CLASSIC_STYLE] = 0.4;
        p[me::CLASSIC_DRIVE] = 0.6;
        p[me::CLASSIC_PUNISH] = 1.0;
        p[me::CLASSIC_LOW_CUT] = 0.3;
        p[me::CLASSIC_THUMP] = 1.0;
        p[me::CLASSIC_TONE] = 0.7;
        p[me::CLASSIC_HIGH_CUT] = 0.6;
        p[me::CLASSIC_STEEP] = 1.0;
        p[me::CLASSIC_MIX] = 0.5;
        p[me::CLASSIC_OUTPUT] = 0.4;
        p[me::CLASSIC_LAW] = 1.0;
        let s = me::classic_settings(&p);
        out.push(s.style as f32);
        out.push(s.drive as f32);
        out.push(if s.punish { 1.0 } else { 0.0 });
        out.push(if s.thump { 1.0 } else { 0.0 });
        out.push(if s.steep { 1.0 } else { 0.0 });
        out.push(s.low_cut_hz as f32);
        out.push(s.tone_db as f32);
        out.push(s.high_cut_hz as f32);
        out.push(s.mix as f32);
        out.push(s.output_db as f32);
        out.push(if s.measured_punish { 1.0 } else { 0.0 });
        out.push(if s.hot_coupling { 1.0 } else { 0.0 });
        let mut e = me::make_ember_classic();
        e.prepare(RATE);
        out.push(e.latency_samples() as f32);
        let (mut l, mut r) = (probe(256), probe_r(256));
        e.process(&mut l, &mut r, 256, &p);
        out.extend(interleave(&l, &r));
        for k in [-1, 0, 1, 5, 10, 11, 14, 28, 29] {
            push_text(&mut out, me::character_name(k));
            out.push(if me::law_character(k) { 1.0 } else { 0.0 });
            out.push(me::character_data(k).map(|c| c.family).unwrap_or(-1) as f32);
        }
        for k in [0, 1, 4, 7, 11, 14, 20, 28] {
            for x in [-0.8f32, -0.25, 0.0, 0.25, 0.8] {
                out.push(me::character_shape(k, 0.5, x));
            }
            out.push(me::saturn_pre_db(k, 0.5) as f32);
            out.push(me::saturn_post_gain(k, 0.5) as f32);
        }
        for st in [0, 1, 4, 11, 13, 17, 20, 21, 22, 27] {
            out.push(if me::saturn_clip_style(st) { 1.0 } else { 0.0 });
            for x in [-1.5f32, -0.5, 0.0, 0.5, 1.5] {
                out.push(me::saturn_curve(st, x));
                out.push(me::saturn_clip(x));
            }
            let style = me::saturn_style(st as usize);
            out.push(style.curve as f32);
            out.push(style.power);
            out.push(style.neg_scale);
        }
        out
    }));

    // MixSuite Fret strip (`lynx-dsp::mixsuite_fret`, `StripSuite.inc`): the
    // parameter laws, Ridge's derived settings and a guitar / bass render tail.
    v.push(case("dsp.mixsuite_fret", 1e-6, || {
        use lynx_dsp::mixsuite_fret as fr;
        let mut out = Vec::new();
        out.push(fr::F_PARAMS as f32);
        out.push(fr::base_delay_samples(RATE) as f32);
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            out.push(fr::gain_db(v) as f32);
            out.push(fr::delay_ms(v) as f32);
            out.push(fr::all_pass_hz(v) as f32);
            out.push(fr::all_pass_q_of(v) as f32);
            out.push(fr::hpf_hz(v) as f32);
            out.push(fr::lpf_khz(v) as f32);
            out.push(fr::shelf_db(v) as f32);
            out.push(fr::mid_khz(v) as f32);
            out.push(fr::threshold_db(v) as f32);
            out.push(fr::pre_amp_db(v) as f32);
            out.push(fr::amp_drive(v) as f32);
            out.push(fr::voice_pct(v) as f32);
            out.push(fr::voice_steps(v) as f32);
            out.push(fr::align_of(v) as f32);
            out.push(fr::mode_of(v) as f32);
            out.push(fr::mode_value(fr::mode_of(v)));
            push_text(&mut out, fr::mode_name(fr::mode_of(v)));
            push_text(&mut out, fr::align_name(fr::align_of(v)));
            out.push(fr::mid_value(fr::mid_khz(v)));
            out.push(fr::hpf_value(fr::hpf_hz(v)));
            out.push(fr::lpf_value(fr::lpf_khz(v)));
        }
        let mut p = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        p[fr::F_INPUT] = 0.6;
        p[fr::F_OUTPUT] = 0.4;
        p[fr::F_OUTPUT_MIX] = 0.8;
        p[fr::F_PHASE_CORRECTION] = 1.0;
        p[fr::F_DELAY_IN] = 1.0;
        p[fr::F_DELAY] = 0.6;
        p[fr::F_ALL_PASS_IN] = 1.0;
        p[fr::F_ALL_PASS_FREQ] = 0.5;
        p[fr::F_ALL_PASS_Q] = 0.5;
        p[fr::F_ALL_PASS_ORDER] = 1.0;
        p[fr::F_HPF] = 0.3;
        p[fr::F_EQ_IN] = 1.0;
        p[fr::F_LPF] = 1.0;
        p[fr::F_LOW_GAIN] = 0.7;
        p[fr::F_MID_FREQ] = 0.3;
        p[fr::F_MID_GAIN] = 0.6;
        p[fr::F_HIGH_GAIN] = 0.4;
        p[fr::F_COMP_IN] = 1.0;
        p[fr::F_COMP_THRESHOLD] = 0.5;
        p[fr::F_COMP_MIX] = 0.7;
        p[fr::F_COMP_MODE] = 0.5;
        p[fr::F_COMP_AUTO_GAIN] = 1.0;
        p[fr::F_DRIVE_IN] = 1.0;
        p[fr::F_GUITAR_DRIVE] = 0.5;
        p[fr::F_GUITAR_BOOST] = 0.3;
        p[fr::F_GUITAR_PUNCH] = 0.3;
        p[fr::F_GUITAR_EDGE] = 0.4;
        p[fr::F_BASS_DRIVE] = 0.5;
        p[fr::F_BASS_PUNCH] = 0.3;
        p[fr::F_BASS_SHAPE] = 0.5;
        p[fr::F_DRIVE_MIX] = 1.0;
        out.push(fr::auto_gain_db(&p) as f32);
        let ridge = fr::ridge_params(&p);
        for x in ridge.iter().step_by(8) {
            out.push(*x);
        }
        let render = |bass: bool| {
            let mut q = p;
            q[fr::F_DRIVE_MODEL] = if bass { 1.0 } else { 0.0 };
            let mut e = fr::make_fret();
            e.prepare(RATE);
            let (mut l, mut r) = (probe(2048), probe_r(2048));
            for s in (0..2048).step_by(512) {
                e.process(&mut l[s..s + 512], &mut r[s..s + 512], 512, &q);
            }
            let mut v = interleave(&l, &r);
            v.drain(..1024);
            v
        };
        out.extend(render(false));
        out.extend(render(true));
        out
    }));

    // MixSuite Kiln channel (`lynx-dsp::mixsuite_kiln`, `MixSuite.cpp`): the
    // console laws, linked edits, drive model laws and a console render.
    v.push(case("dsp.mixsuite_kiln", 1e-6, || {
        use lynx_dsp::mixsuite_kiln as ki;
        let mut out = Vec::new();
        out.push(ki::KILN_PARAMS as f32);
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            out.push(ki::trim_db(v) as f32);
            out.push(ki::main_db(v) as f32);
            out.push(ki::drive_db(v) as f32);
            out.push(ki::console_step(v) as f32);
            out.push(ki::console_value(ki::console_step(v)));
            out.push(ki::group_of(v) as f32);
            out.push(ki::drive_model_index(v) as f32);
            out.push(ki::drive_model_value(ki::drive_model_index(v)));
            push_text(&mut out, ki::drive_model_name(ki::drive_model_index(v)));
            out.push(ki::drive_amount_units(ki::drive_model_index(v), v) as f32);
            out.push(ki::drive_amount_value(ki::drive_model_index(v), ki::drive_amount_units(ki::drive_model_index(v), v)));
        }
        for s in -1..=6 {
            push_text(&mut out, ki::console_name(s));
        }
        for m in -1..=9 {
            push_text(&mut out, ki::drive_model_name(m));
        }
        for v in [0.0f32, 0.4, 1.0] {
            out.push(ki::drive_input_db(v) as f32);
            out.push(ki::drive_trim_db(v) as f32);
        }
        let mut p = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        p[ki::KILN_INPUT] = 0.6;
        p[ki::KILN_OUTPUT] = 0.4;
        p[ki::KILN_CONSOLE] = 0.5;
        p[ki::KILN_DRIVE] = 0.5;
        p[ki::KILN_MAIN_IN] = 0.5;
        p[ki::KILN_MAIN_OUT] = 0.5;
        for link in [0.0f32, 1.0] {
            p[ki::KILN_IO_LINK] = link;
            let edits = ki::linked_edit(&p, ki::KILN_INPUT as i32, 0.5);
            out.push(edits.len() as f32);
            for (i, x) in edits {
                out.push(i as f32);
                out.push(x);
            }
        }
        let mut e = ki::make_kiln();
        e.prepare(RATE);
        out.push(e.latency_samples() as f32);
        for k in 0..ki::KILN_PARAMS {
            out.push(e.control_output(k));
        }
        let (mut l, mut r) = (probe(2048), probe_r(2048));
        for s in (0..2048).step_by(512) {
            e.process(&mut l[s..s + 512], &mut r[s..s + 512], 512, &p);
        }
        out.extend(interleave(&l, &r));
        out
    }));

    // MixSuite Ridge strip (lynx-dsp::mixsuite_ridge, src/core/MixSuite.{h,cpp}):
    // the EQ/dynamics knob laws and a default-voicing render (drive section on
    // in the second half, as in the port's own golden settings).
    v.push(case("dsp.mixsuite_ridge", 1e-6, || {
        use lynx_dsp::mixsuite_ridge as rd;
        let mut out = Vec::new();
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            out.push(rd::hpf_hz(v) as f32);
            out.push(rd::lpf_hz(v) as f32);
            out.push(rd::band_gain_db(v, false) as f32);
            out.push(rd::band_gain_db(v, true) as f32);
            out.push(rd::ratio(v) as f32);
            out.push(rd::comp_threshold_db(v) as f32);
            out.push(rd::trim_db(v) as f32);
        }
        let mut p = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        p[rd::INPUT] = 0.6;
        p[rd::HPF] = 0.5;
        p[rd::LPF] = 0.5;
        p[rd::LF_GAIN] = 0.6;
        p[rd::LF_FREQ] = 0.5;
        p[rd::LMF_GAIN] = 0.4;
        p[rd::LMF_FREQ] = 0.5;
        p[rd::LMF_Q] = 0.5;
        p[rd::HMF_GAIN] = 0.3;
        p[rd::HMF_FREQ] = 0.5;
        p[rd::HMF_Q] = 0.5;
        p[rd::HF_GAIN] = 0.6;
        p[rd::HF_FREQ] = 0.5;
        p[rd::HF_BELL] = 1.0;
        p[rd::CURVE] = 1.0;
        p[rd::EQ_ON] = 1.0;
        p[rd::COMP_RATIO] = 0.5;
        p[rd::COMP_THRESHOLD] = 0.4;
        p[rd::COMP_RELEASE] = 0.5;
        p[rd::COMP_FAST_ATTACK] = 1.0;
        p[rd::GATE_RANGE] = 0.3;
        p[rd::GATE_THRESHOLD] = 0.4;
        p[rd::GATE_RELEASE] = 0.5;
        p[rd::DYN_ON] = 1.0;
        p[rd::OUTPUT] = 0.5;
        p[rd::COMP_MIX] = 0.7;
        p[rd::DRIVE_MODEL] = 0.2;
        p[rd::DRIVE_AMOUNT] = 0.5;
        p[rd::DRIVE_INPUT] = 0.5;
        p[rd::DRIVE_TRIM] = 0.5;
        p[rd::DRIVE_MIX] = 1.0;
        let mut e = rd::make_ridge();
        e.prepare(RATE);
        out.push(e.latency_samples() as f32);
        for drive in [0.0f32, 1.0] {
            p[rd::DRIVE_ON] = drive;
            let (mut l, mut r) = (probe(512), probe_r(512));
            e.process(&mut l, &mut r, 512, &p);
            out.extend(interleave(&l, &r));
        }
        out
    }));

    // MixSuite Omni engine (lynx-dsp::mixsuite_omni with the omni laws in
    // lynx-dsp::mixsuite_ridge, src/core/MixSuite.{h,cpp}): the hidden omni
    // law round trips and a render at the port's golden omni settings.
    v.push(case("dsp.mixsuite_omni", 1e-6, || {
        use lynx_dsp::mixsuite_omni as om;
        use lynx_dsp::mixsuite_ridge as rd;
        let mut out = Vec::new();
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            out.push(rd::omni_db(v) as f32);
            out.push(rd::omni_db_value(rd::omni_db(v)));
            out.push(rd::omni_hz(v) as f32);
            out.push(rd::omni_hz_value(rd::omni_hz(v)));
            out.push(rd::omni_q(v) as f32);
            out.push(rd::omni_ms(v) as f32);
            out.push(rd::omni_ratio(v) as f32);
            out.push(rd::omni_index(v) as f32);
        }
        let order = rd::omni_order_of(0.5);
        out.extend(order.iter().map(|m| *m as f32));
        out.push(rd::omni_order_value(&order));
        out.push(if rd::omni_law_on(&[0.0; 192]) { 1.0 } else { 0.0 });
        let mut p = [0.0f32; 192];
        p[om::OMNI_LAW] = 1.0;
        p[om::OMNI_IN] = 0.6;
        p[om::OMNI_OUT] = 0.5;
        p[110] = 1.0; p[111] = 1.0; p[112] = 0.4; p[113] = 0.5; p[114] = 0.5;
        p[115] = 1.0; p[116] = 0.6; p[117] = 0.5; p[118] = 0.5;
        p[119] = 0.5; p[120] = 1.0; p[121] = 0.3; p[122] = 0.5;
        p[125] = 0.0; p[126] = 0.5; p[127] = 0.3; p[128] = 0.4; p[129] = 0.3; p[130] = 0.4;
        p[140] = 1.0; p[141] = 1.0; p[142] = 0.6; p[143] = 0.3; p[144] = 0.5; p[145] = 0.9;
        p[146] = 1.0; p[147] = 0.6; p[148] = 0.6; p[149] = 0.5; p[150] = 0.9;
        p[151] = 0.5; p[152] = 0.3; p[153] = 0.4;
        p[155] = 1.0;
        for b in 0..4 {
            let base = 156 + 5 * b;
            p[base] = 1.0; p[base + 1] = 0.3; p[base + 2] = 0.3 + 0.1 * b as f32; p[base + 3] = 0.6; p[base + 4] = 0.4;
        }
        p[176] = 1.0; p[177] = 0.3; p[178] = 0.5; p[179] = 0.3; p[180] = 0.4; p[181] = 0.7; p[182] = 1.0; p[183] = 0.5;
        p[184] = 1.0; p[185] = 0.4; p[186] = 1.0; p[187] = 0.5; p[188] = 0.5;
        p[106] = 1.0; p[107] = 0.6;
        let mut e = om::OmniEngine::new();
        e.prepare(RATE);
        let (mut l, mut r) = (probe(512), probe_r(512));
        e.process(&mut l, &mut r, 512, &p);
        out.push(e.comp_gr_db());
        out.push(e.gate_gr_db());
        out.extend(interleave(&l, &r));
        out
    }));

    // MixSuite Shell channel (lynx-dsp::mixsuite_shell, src/core/StripSuite.inc
    // in MixSuite.cpp): the knob laws, the 120 module orders and a render at
    // the port's golden shell settings.
    v.push(case("dsp.mixsuite_shell", 1e-6, || {
        use lynx_dsp::mixsuite_shell as sh;
        let mut out = Vec::new();
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            out.push(sh::gain_db(v) as f32);
            out.push(sh::attack_s(v) as f32);
            out.push(sh::release_s(v) as f32);
            out.push(sh::threshold_db(v) as f32);
            out.push(sh::hf_hz(v) as f32);
            out.push(sh::lf_hz(v) as f32);
        }
        for idx in [-1, 0, 1, 60, 119, 120] {
            let order = sh::order_of(idx);
            out.push(sh::index_of(&order) as f32);
            out.extend(order.iter().map(|m| *m as f32));
        }
        for m in -1..=5 {
            push_text(&mut out, sh::module_name(m));
        }
        push_text(&mut out, &sh::order_text(0));
        push_text(&mut out, &sh::order_text(119));
        out.push(sh::latency_samples(RATE) as f32);
        out.push(sh::order_index(0.5) as f32);
        out.push(sh::order_value(60));
        let mut p = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        p[..sh::S_PARAMS].copy_from_slice(&[
            0.5, 0.0, 0.5, 0.0, 0.494949, 0.5, 0.2, 1.0, 0.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.493109, 0.5, 0.0,
            0.0, 0.496001, 0.5, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 0.5, 1.0, 0.0,
        ]);
        p[sh::S_GATE_ON] = 1.0;
        p[sh::S_GATE_OPEN] = 0.6;
        p[sh::S_GATE_CLOSE] = 0.3;
        p[sh::S_GATE_RANGE] = 0.7;
        p[sh::S_GATE_ATTACK] = 0.4;
        p[sh::S_GATE_HOLD] = 0.2;
        p[sh::S_GATE_RELEASE] = 0.5;
        p[sh::S_TS_ON] = 1.0;
        p[sh::S_TS_GAIN] = 0.6;
        p[sh::S_TS_SPEED] = 0.4;
        p[sh::S_TS_AMOUNT] = 0.5;
        p[sh::S_HF_ON] = 1.0;
        p[sh::S_HF_AMOUNT] = 0.4;
        p[sh::S_HF_FREQ] = 0.5;
        p[sh::S_HF_DRIVE] = 0.6;
        p[sh::S_LF_ON] = 1.0;
        p[sh::S_LF_AMOUNT] = 0.5;
        p[sh::S_LF_FREQ] = 0.5;
        p[sh::S_LF_DRIVE] = 0.7;
        p[sh::S_LMC_ON] = 1.0;
        p[sh::S_LMC_COMP] = 0.5;
        p[sh::S_LMC_MAKEUP] = 0.6;
        p[sh::S_LMC_MIX] = 0.8;
        p[sh::S_LMC_NARROW] = 1.0;
        p[sh::S_OUTPUT] = 0.4;
        p[sh::S_OUTPUT_MIX] = 0.9;
        p[sh::S_PROCESS_ORDER] = 0.3;
        let mut e = sh::make_shell();
        e.prepare(RATE);
        out.push(e.latency_samples() as f32);
        let (mut l, mut r) = (probe(512), probe_r(512));
        e.process(&mut l, &mut r, 512, &p);
        out.extend(interleave(&l, &r));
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
        // dsp_driver.cpp appends the right channel after the left, it does not interleave
        let mut out = l;
        out.extend_from_slice(&r);
        out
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

    // Pocket MultiFX parameter texts (C++ `lynx::pocket::multiFxParamText` /
    // `multiFxAxisName`, PocketMultiFx.cpp via dsp_driver.cpp).
    v.push(case("fx.pocket_multi_fx", 0.0, || {
        let mut out = Vec::new();
        for p in [0, 1, 2, 3, 4, 5, 7] {
            for v in [0.0f32, 0.25, 0.333332986, 0.5, 0.75, 1.0] {
                push_text(&mut out, &pocket_multi_fx::param_text(p, v));
            }
        }
        for k in [-1, 0, 1, 2, 3, 4, 5, 6, 7, 9] {
            push_text(&mut out, pocket_multi_fx::axis_name(k, false));
            push_text(&mut out, pocket_multi_fx::axis_name(k, true));
        }
        out
    }));

    // Pocket Reverb texts (C++ `lynx::pocket::{reverbClassic,reverb2,reverb}ParamText`,
    // PocketReverb.cpp via dsp_driver.cpp).
    v.push(case("fx.pocket_reverb", 0.0, || {
        let mut out = Vec::new();
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            for p in 0..20 {
                push_text(&mut out, &pocket_reverb::classic_param_text(p, v));
            }
            for p in 0..19 {
                push_text(&mut out, &pocket_reverb::reverb2_param_text(p, v));
            }
            for p in 0..13 {
                push_text(&mut out, &pocket_reverb::reverb_param_text(p, v));
            }
        }
        out
    }));

    // Fruity Phaser texts (C++ `lynx::phaserfx::{paramText,sweepHz,sweepText}`,
    // FruityPhaser.cpp via dsp_driver.cpp).
    v.push(case("fx.phaserfx", 0.0, || {
        let mut out = Vec::new();
        for v in phaserfx::DEFAULT_RAW {
            out.push(v as f32);
        }
        for v in phaserfx::RAW_MAX {
            out.push(v as f32);
        }
        out.push(phaserfx::PARAMS as f32);
        out.push(phaserfx::MAX_STAGES as f32);
        for p in [-1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9] {
            for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
                push_text(&mut out, &phaserfx::param_text(p, v));
            }
        }
        for v in [0.0f32, 0.125, 0.25, 0.5, 0.75, 0.875, 1.0] {
            out.push(phaserfx::sweep_hz(v, false));
            out.push(phaserfx::sweep_hz(v, true));
            push_text(&mut out, &phaserfx::sweep_text(v, false));
            push_text(&mut out, &phaserfx::sweep_text(v, true));
        }
        out
    }));

    // MixSuite strip texts and Ridge compressor laws (lynx-fx::mixsuite): pure
    // parameter laws, no render entry in this crate.
    v.push(case("fx.mixsuite", 0.0, || {
        let mut out = Vec::new();
        for kind in [fx_mixsuite::StripKind::Ridge, fx_mixsuite::StripKind::Glow, fx_mixsuite::StripKind::Hush] {
            for p in 0..24 {
                for v in [0.0f32, 0.5, 1.0] {
                    push_text(&mut out, &fx_mixsuite::param_text(kind, p, v));
                }
            }
        }
        for v in [0.0f32, 0.25, 0.5, 0.999, 1.0] {
            out.push(fx_mixsuite::comp_gr_cap_db(v) as f32);
            out.push(fx_mixsuite::comp_attack_fine_seconds(v) as f32);
            out.push(fx_mixsuite::m_ratio(v) as f32);
            out.push(fx_mixsuite::m_ratio_value(fx_mixsuite::m_ratio(v)));
        }
        for input_db in [-30.0, -12.0, -3.0, 0.0, 6.0] {
            out.push(fx_mixsuite::gain_computer(input_db, -12.0, 4.0) as f32);
            out.push(fx_mixsuite::compressor_curve_db(input_db, -12.0, 4.0, 20.0) as f32);
        }
        for order in [[1, 5, 3, 4, 2], [5, 4, 3, 2, 1], [1, 1, 1, 1, 1]] {
            let v = fx_mixsuite::order_value(&order);
            out.push(v);
            out.extend(fx_mixsuite::order_of(v).iter().map(|m| *m as f32));
        }
        out
    }));

    // Harmless front end (wraps harmless_engine): one held note, default patch.
    v.push(case("dspb.harmless_front", 1e-6, || {
        let mut e = lynx_dsp_b::harmless_front::HarmlessInstrument::new();
        e.prepare(RATE);
        e.note_on(60, 0.9);
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        e.render(&mut l, &mut r, 512, 1.0, 1.0);
        interleave(&l, &r)
    }));

    // Emphasis (lynx-dsp::emphasis_fx driving emphasis_engine), default params.
    v.push(case("dsp.emphasis", 1e-6, || {
        let mut e = lynx_dsp::emphasis_fx::make(None);
        e.prepare(RATE);
        let p = default_params(&lynx_dsp::emphasis_fx::info());
        render_effect(e.as_mut(), &p, 256)
    }));

    // Pocket Super Saw laws + texts (lynx-fx::pocket_super_saw): pure knob laws.
    v.push(case("fx.pocket_super_saw", 0.0, || {
        let mut out = Vec::new();
        out.extend(pocket_super_saw::defaults().iter().copied());
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            out.push(pocket_super_saw::envelope_seconds(v));
            out.push(pocket_super_saw::envelope_step(v, 240.0));
            out.push(pocket_super_saw::unison_count(v) as f32);
            out.push(pocket_super_saw::voice_normaliser(4));
            out.push(pocket_super_saw::cutoff_hz(v, 0.5, 0.25, 0.5, 60.0) as f32);
            out.push(pocket_super_saw::lfo_period_seconds(v) as f32);
            out.push(pocket_super_saw::lfo_beat_length(v) as f32);
            out.push(pocket_super_saw::arp_step_beats(v) as f32);
            out.push(pocket_super_saw::delay_beats(v) as f32);
            out.push(pocket_super_saw::transpose_semitones(v) as f32);
            out.push(pocket_super_saw::bend_range_semitones(v) as f32);
            out.push(pocket_super_saw::voice_limit(v) as f32);
            out.push(pocket_super_saw::detune_ratio(1, 4, v, 0.5));
            for p in 0..20 {
                push_text(&mut out, &pocket_super_saw::param_text(p, v));
            }
        }
        out.push(pocket_super_saw::wave_table_harmonics(440.0, RATE) as f32);
        out.push(pocket_super_saw::wave_table_harmonics(20.0, RATE) as f32);
        for x in pocket_super_saw::wave_table(440.0, RATE).iter().step_by(37) {
            out.push(*x);
        }
        out
    }));

    // Anvil Bus (lynx-dsp::anvil_bus, src/core/AnvilBus.h): knob laws + texts
    // (Anvil190fkTests.inc) and a default-parameter render of the Effect.
    v.push(case("dsp.anvil_bus", 1e-6, || {
        use lynx_dsp::anvil_bus as a;
        let mut out = Vec::new();
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            out.push(a::damp_hz(v) as f32);
            out.push(a::damp_value(a::damp_hz(v)));
            out.push(a::trim_db(v) as f32);
            out.push(a::output_db(v) as f32);
            out.push(a::boom_hz(v) as f32);
            out.push(a::transients_amount(v) as f32);
            for p in 0..a::param::COUNT {
                push_text(&mut out, &a::anvil_param_text(p, v));
            }
        }
        for t in [a::Type::Soft, a::Type::Medium, a::Type::Hard] {
            for amt in [0.0, 0.25, 0.5, 0.75, 1.0] {
                out.push(a::drive_gain_db(t, amt) as f32);
            }
        }
        let mut e = a::make_anvil();
        e.prepare(RATE);
        out.extend(render_effect(e.as_mut(), &default_params(&a::anvil_info()), 256));
        out
    }));

    // FacetEq static slice (lynx-dsp::facet_eq, src/core/FacetEq.h): the
    // parameter laws and the magnitude-matched section design per shape.
    v.push(case("dsp.facet_eq", 1e-5, || {
        use lynx_dsp::facet_eq as f;
        let mut out = Vec::new();
        for hz in [10.0, 100.0, 1000.0, 20000.0] {
            out.push(f::hz(f::hz_value(hz)) as f32);
        }
        for db in [-30.0, -6.0, 0.0, 12.0, 30.0] {
            out.push(f::gain_db(f::gain_value(db)) as f32);
        }
        for qq in [0.025, 0.5, 1.0, 10.0, 40.0] {
            out.push(f::q(f::q_value(qq)) as f32);
        }
        for s in [6, 12, 24, 48, 96] {
            out.push(f::slope_db(f::slope_value(s)) as f32);
        }
        let shapes = [
            f::Shape::Bell,
            f::Shape::LowShelf,
            f::Shape::HighShelf,
            f::Shape::LowCut,
            f::Shape::HighCut,
            f::Shape::Notch,
            f::Shape::BandPass,
            f::Shape::TiltShelf,
            f::Shape::FlatTilt,
            f::Shape::AllPass,
            f::Shape::Off,
        ];
        for shape in shapes {
            out.push(f::shape(f::shape_value(shape)) as i32 as f32);
            let mut p: EffectParams = [0.0; lynx_dsp::effects::MAX_EFFECT_PARAMS];
            p[f::SCALE_PARAM] = 0.5;
            p[f::param(0, 0)] = f::shape_value(shape);
            p[f::param(0, 1)] = f::hz_value(1000.0);
            p[f::param(0, 2)] = f::gain_value(12.0);
            p[f::param(0, 3)] = f::q_value(1.0);
            p[f::param(0, 4)] = f::slope_value(24);
            let mut sections = [f::Section::default(); f::MAX_SECTIONS];
            let n = f::design(&p, 0, RATE, &mut sections, 0.0);
            out.push(n as f32);
            for s in &sections[..n] {
                out.extend([s.b0 as f32, s.b1 as f32, s.b2 as f32, s.a1 as f32, s.a2 as f32]);
            }
            for fr in [20.0, 100.0, 1000.0, 10000.0] {
                out.push(f::analog_db(&p, 0, fr, 0.0) as f32);
            }
            out.push(if f::band_power(&p, 0) { 1.0 } else { 0.0 });
        }
        out
    }));

    // ChorusFx (lynx-dsp::chorus_fx, src/core/ChorusFx.{h,cpp}): the three
    // engine Effects at their default parameters.
    v.push(case("dsp.chorus_fx", 1e-6, || {
        use lynx_dsp::chorus_fx::{fruity, hyper, vintage};
        let mut out = Vec::new();
        let mut e = fruity::make();
        e.prepare(RATE);
        out.extend(render_effect(e.as_mut(), &default_params(&fruity::info()), 256));
        let mut e = hyper::make_default();
        e.prepare(RATE);
        out.extend(render_effect(e.as_mut(), &default_params(&hyper::info()), 256));
        let mut e = vintage::make_default();
        e.prepare(RATE);
        out.extend(render_effect(e.as_mut(), &default_params(&vintage::info()), 256));
        out
    }));

    // Fruity Phaser (lynx-dsp::fruity_phaser, src/core/FruityPhaser.{h,cpp}):
    // state laws/texts and a default-state render of the Effect wrapper.
    v.push(case("dsp.fruity_phaser", 1e-6, || {
        use lynx_dsp::fruity_phaser as fp;
        let mut out = Vec::new();
        let mut p = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        fp::to_params(&fp::DEFAULTS, &mut p);
        out.extend(fp::from_params(&p).iter().map(|v| *v as f32));
        let bytes = fp::serialize(&fp::DEFAULTS);
        out.push(fp::parse(&bytes).expect("state round trip")[8] as f32);
        for s in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            out.push(fp::sweep_hz(s, false));
            out.push(fp::sweep_hz(s, true));
            push_text(&mut out, &fp::sweep_text(s, false));
            for prm in 0..fp::PARAMS as i32 {
                push_text(&mut out, fp::param_name(prm));
                push_text(&mut out, &fp::param_text(prm, s));
            }
        }
        let mut e = fp::make();
        e.prepare(RATE);
        out.extend(render_effect(&mut e, &p, 256));
        out
    }));

    // Kepler pure-logic surface (lynx-dsp-b::kepler, src/core/Kepler.{h,cpp}):
    // the 11-point law tables, the panel map, the defaults and the
    // automatable-parameter lists. The engine render itself needs runtime
    // DLL tables and is not ported, so there is no render case.
    v.push(case("dspb.kepler", 0.0, || {
        use lynx_dsp_b::kepler as k;
        let mut out = Vec::new();
        out.push(k::PARAM_COUNT as f32);
        for table in [
            &k::T_DCO_LFO[..],
            &k::T_CUTOFF_LOG2[..],
            &k::T_DECAY[..],
            &k::T_RELEASE[..],
            &k::T_LFO_CUTOFF[..],
            &k::T_ATTACK[..],
            &k::T_SUB_VOL[..],
            &k::T_ENV_CUTOFF[..],
            &k::T_LFO_DELAY[..],
            &k::T_LFO_RATE[..],
            &k::T_ARP_RATE[..],
        ] {
            for x in [0.0f32, 0.25, 0.5, 0.75, 1.0, -0.5, 1.5] {
                let t: &[f32; 11] = table.try_into().unwrap();
                out.push(k::table(t, x));
            }
        }
        for v in k::T_ARP_SYNC {
            out.push(v as f32);
        }
        for i in -2..40 {
            out.push(k::panel_to_internal(i) as f32);
        }
        for i in [0, 3, 8, 11, 14, 0x36, 0x46, 0x71, 0x9a, 0x100, 0x101, -1, 999] {
            out.push(k::default_param(i));
            out.push(k::exo_default_param(i));
            out.push(k::kepler_exo_default(i));
        }
        for (index, name) in k::kepler_params().iter().chain(k::kepler_exo_params().iter()) {
            out.push(*index as f32);
            push_text(&mut out, name);
        }
        let empty: &[u8] = &[];
        out.push(if k::kepler_state_usable(empty) { 1.0 } else { 0.0 });
        out.push(if k::kepler_exo_state(empty) { 1.0 } else { 0.0 });
        out.push(if k::kepler_exo_in_fl_wrapper(empty) { 1.0 } else { 0.0 });
        out.push(k::kepler_panel_offset(empty, 0) as f32);
        out.push(k::kepler_value(empty, 0, false).unwrap_or(-1.0));
        out
    }));

    // Frequency Shifter (lynx-dsp::freq_shifter_fl, src/core/FreqShifterFl.{h,cpp}):
    // state laws/texts and a default-state render of the Effect wrapper.
    v.push(case("dsp.freq_shifter_fl", 1e-6, || {
        use lynx_dsp::freq_shifter_fl as fs;
        let mut out = Vec::new();
        let mut p = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        fs::to_params(&fs::State::default(), &mut p);
        out.extend(fs::State::default().raw.iter().map(|v| *v as f32));
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            for prm in -1..fs::NUM_PARAMS as i32 {
                push_text(&mut out, &fs::param_text(prm, v));
            }
        }
        let mut e = fs::make();
        e.prepare(RATE);
        out.extend(render_effect(&mut e, &p, 256));
        out
    }));

    // Ogun pure-logic surface (lynx-dsp-b::ogun, src/core/Ogun.{h,cpp}): the
    // zlib stored-block round trip and the raw parameter accessors on a
    // synthetic version-14 state. The render engine is not ported there.
    v.push(case("dspb.ogun", 0.0, || {
        use lynx_dsp_b::ogun as o;
        let mut out = Vec::new();
        let body: Vec<u8> = (0..300u32).map(|i| (i % 251) as u8).collect();
        let stored = o::zlib_stored(&body);
        let back = o::inflate_zlib(&stored, false, 4096).expect("stored round trip");
        out.push(back.len() as f32);
        out.extend(back.iter().step_by(37).map(|b| *b as f32));
        out.push(o::inflate_zlib(&stored, false, 16).map(|v| v.len()).unwrap_or(999) as f32);
        let mut state = 14u32.to_le_bytes().to_vec();
        state.extend_from_slice(&stored);
        for i in [0, 1, 53, 63, 64, 65, -1, 66] {
            out.push(o::ogun_param(&state, i).unwrap_or(-999) as f32);
        }
        out.push(o::ogun_set_param(&mut state, 3, 0x1234_5678) as i32 as f32);
        out.push(o::ogun_param(&state, 3).unwrap_or(-999) as f32);
        out.push(o::ogun_current_layout(&state).len() as f32);
        out.push(o::ogun_current_layout(&[]).len() as f32);
        out.push(if o::ogun_state_usable(&[]) { 1.0 } else { 0.0 });
        out.push(if o::autogun_state_usable(&[]) { 1.0 } else { 0.0 });
        out.push(if o::ogun_links_velocity(&[], false) { 1.0 } else { 0.0 });
        out.push(o::OGUN_REVERB_ON_INDEX as f32);
        out.push(o::OGUN_DELAY_TEMPO_INDEX as f32);
        out.push(o::OGUN_DELAY_ON_INDEX as f32);
        out
    }));

    // Slayer pure-logic surface (lynx-dsp-b::slayer, src/core/Slayer.{h,cpp}):
    // the state reader, control maxima and the host-level laws. The render
    // engine needs runtime DLL tables and is not ported there.
    v.push(case("dspb.slayer", 0.0, || {
        use lynx_dsp_b::slayer as s;
        let mut out = Vec::new();
        out.push(s::PARAM_COUNT as f32);
        for i in -2..32 {
            out.push(s::slayer_param_max(i) as f32);
        }
        for version in [0i32, 1, 2] {
            let mut state = version.to_le_bytes().to_vec();
            for i in 0..29i32 {
                state.extend_from_slice(&(i * 37 - 100).to_le_bytes());
            }
            out.push(if s::slayer_state_usable(&state) { 1.0 } else { 0.0 });
            out.extend(s::slayer_state_params(&state).iter().step_by(7).map(|v| *v as f32));
        }
        out.push(if s::slayer_state_usable(&[]) { 1.0 } else { 0.0 });
        for v in [0.0, 0.1, 0.5, 1.0, 2.0] {
            out.push(s::midi_velocity(v) as f32);
        }
        for p in [0.0f32, 5900.0, 6000.0, 6100.0, 20000.0] {
            out.push(s::key_from_pitch(p) as f32);
        }
        for c in [-2400, -1200, -100, 0, 100, 1200, 2400] {
            out.push(s::pitch_bend(c) as f32);
        }
        for pan in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            out.push(s::midi_pan(pan) as f32);
            let (l, r) = s::pan_law(pan as f32, 0.8);
            out.push(l);
            out.push(r);
            let (l, r) = s::host_gains(s::midi_pan(pan), 0.4);
            out.push(l);
            out.push(r);
        }
        out
    }));

    // Fruity Delay Bank (lynx-dsp::fruity_delay_bank, src/core/FruityDelayBank.{h,cpp}):
    // the state round trip, control/global texts and a default render.
    v.push(case("dsp.fruity_delay_bank", 1e-6, || {
        use lynx_dsp::fruity_delay_bank as db;
        let mut out = Vec::new();
        let state = db::default_state();
        out.push(state.version as f32);
        let bytes = db::serialise(&state);
        out.push(bytes.len() as f32);
        let back = db::parse(&bytes).expect("state round trip");
        out.extend(back.p.iter().step_by(17).map(|v| *v as f32));
        for i in [-1, 0, 1, 4, 20, 130, 131, 132, 133] {
            push_text(&mut out, db::control_name(i));
            out.push(db::control_min(i) as f32);
            out.push(db::control_max(i) as f32);
            push_text(&mut out, &db::control_text(&state, i, 64));
        }
        for i in [-1, 0, 1, 2, 3, 4] {
            push_text(&mut out, db::global_name(i));
            push_text(&mut out, &db::global_text(i, 0.5));
        }
        let mut e = db::make(&bytes);
        e.prepare(RATE);
        let p = [0.5f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        out.extend(render_effect(&mut e, &p, 256));
        out
    }));

    // Fruity Dynamics (lynx-dsp::fruity_dynamics, src/core/FruityDynamics.{h,cpp}):
    // a limiter state through parse/to_params/text laws, then the engine render
    // sampled across the whole buffer.
    v.push(case("dsp.fruity_dynamics", 1e-6, || {
        let mut out = Vec::new();
        let mut state = Vec::new();
        state.extend_from_slice(&7i32.to_le_bytes());
        for x in [1300i32, 1000, 800, 1115, 3, 5000, 3, 2882, 1000, 0, 0, 0, 6666, 1, 650, 1000, 0, 4187] {
            state.extend_from_slice(&x.to_le_bytes());
        }
        state.resize(0xA4, 0);
        state.extend_from_slice(&0i32.to_le_bytes());
        state.push(0);
        let parsed = fruity_dynamics::parse_limiter(&state).expect("limiter state parses");
        let mut params: EffectParams = [0.0; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        fruity_dynamics::limiter_to_params(&parsed, &mut params);
        for i in 0..fruity_dynamics::LIMITER_CONTROLS {
            push_text(&mut out, fruity_dynamics::limiter_param_name(i as i32));
            push_text(&mut out, &fruity_dynamics::limiter_param_text(i as i32, params[i]));
        }
        out.push(fruity_dynamics::limiter_comp_transfer(&params, 0.25));
        out.push(fruity_dynamics::normalised(500, 0, 1000));
        out.push(fruity_dynamics::raw(0.5, 0, 1000) as f32);
        let (mut l, mut r) = (probe(2048), probe_r(2048));
        let mut fx = fruity_dynamics::make_limiter(Some(&params));
        fx.prepare(44100.0);
        out.push(fx.latency_samples() as f32);
        for s in (0..2048).step_by(512) {
            fx.process(&mut l[s..s + 512], &mut r[s..s + 512], 512, &params, 120.0);
        }
        for i in (0..2048).step_by(32) {
            out.push(l[i]);
            out.push(r[i]);
        }
        out
    }));

    // Love Philter (lynx-dsp::love_philter, src/core/LovePhilter.{h,cpp}): the
    // parameter index map and texts, the stored-block zlib round trip, and the
    // envelope flattening on a synthetic document envelope.
    v.push(case("dsp.love_philter", 1e-6, || {
        let mut out = Vec::new();
        for i in [0i32, 6, 8, 48, 102] {
            out.push(love_philter::fl_index_of(i) as f32);
            out.push(love_philter::param_of_fl_index(love_philter::fl_index_of(i)) as f32);
            push_text(&mut out, &love_philter::param_text(i, 0.5));
        }
        push_text(&mut out, love_philter::type_short_name(3));
        let data: Vec<u8> = (0..4096u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        let stored = love_philter::zlib_stored(&data);
        out.push(stored.len() as f32);
        let back = love_philter::inflate_zlib(&stored, 1 << 20).expect("stored block inflates");
        out.extend(back.iter().step_by(53).map(|b| *b as f32));
        let mut env = love_philter::DocEnv::default();
        env.pts = vec![
            love_philter::DocPoint { dt: 0.0, y: 0.0, tension: 0.0, mode: 0, pad: [0; 3] },
            love_philter::DocPoint { dt: 0.1, y: 1.0, tension: 0.4, mode: 1, pad: [0; 3] },
            love_philter::DocPoint { dt: 0.2, y: 0.25, tension: -0.5, mode: 0, pad: [0; 3] },
            love_philter::DocPoint { dt: 0.3, y: 0.0, tension: 0.0, mode: 2, pad: [0; 3] },
        ];
        out.extend(love_philter::curve_shape(&env, false, 48, 1.0));
        out.extend(love_philter::curve_shape(&env, true, 48, 1.0));
        out
    }));

    // Harmor patch tables (lynx-dsp-b::harmor_patch, src/core/Harmor.cpp): the
    // g3 law, numpy-style pairwise sums and the phaser type tables.
    v.push(case("dspb.harmor_patch", 1e-6, || {
        let mut out = Vec::new();
        for x in [-2.0, -1.0, -0.5, 0.0, 0.25, 0.5, 1.0, 2.0] {
            out.push(harmor_patch::g3(x) as f32);
        }
        for n in [0usize, 1, 7, 8, 9, 31, 127, 128, 129, 300] {
            let a: Vec<f64> = (0..n).map(|i| ((i * 37 % 101) as f64 - 50.0) / 7.0).collect();
            out.push(harmor_patch::pairwise_sum_f64(&a) as f32);
        }
        for code in [199, 200, 201, 202, 203, 204, 205, 206, 207, 208, 209, 210] {
            let info = harmor_patch::phaser_info(code);
            out.push(info.n as f32);
            out.push(info.f18 as f32);
            out.push(info.f1c as f32);
            let t = harmor_patch::phaser_table(code);
            out.push(t.len() as f32);
            let step = (t.len() / 16).max(1);
            out.extend(t.iter().step_by(step).take(16));
        }
        out
    }));

    // Sytrus state logic (lynx-dsp-b::sytrus, src/core/Sytrus.cpp): the raw
    // accessors, the state round trip, the RTF text, the gain curve and the
    // settings page.
    v.push(case("dspb.sytrus", 1e-6, || {
        let mut out = Vec::new();
        let mut st = sytrus::StateRaw::default();
        st.ver = 25;
        st.main = vec![0u8; 962];
        for (i, x) in [128i32, -3, 256, 77, 1000].into_iter().enumerate() {
            st.main[4 * i..4 * i + 4].copy_from_slice(&x.to_le_bytes());
        }
        st.b4f6 = 1;
        st.b4f7 = vec![3, 1, 4, 1, 5];
        st.units[0].op = (0..64u8).collect();
        for (u, unit) in st.units.iter_mut().enumerate() {
            unit.art = (0..sytrus::K_ARTS[u]).map(|_| sytrus::ArtRaw::default()).collect();
        }
        out.push(st.mget(0) as f32);
        out.push(st.mget(4) as f32);
        out.push(st.mget(-1) as f32);
        out.push(st.cell(0, 1, 2) as f32);
        out.push(st.b4f7at(2) as f32);
        out.push(st.b4f7at(20) as f32);
        out.push(if st.gibbs() { 1.0 } else { 0.0 });
        out.push(sytrus::op_int(&st.units[0], 4) as f32);
        out.push(sytrus::op_int(&st.units[0], 80) as f32);
        let bytes = sytrus::write_state(&st);
        out.push(bytes.len() as f32);
        let back = sytrus::parse_state(&bytes).expect("state round trip");
        out.push(back.ver as f32);
        out.push(back.b500 as f32);
        out.push(back.mget(3) as f32);
        let rtf = b"{\\rtf1\\ansi{\\fonttbl{\\f0 Arial;}}\\f0 Hello\\tab | LYNX\\r\n\\par Line two\\'e9\\r\n\\par }";
        out.extend(sytrus::rtf_plain_text(rtf).iter().map(|c| *c as f32));
        for v in [-256, -128, -1, 0, 1, 64, 128, 256] {
            out.push(sytrus::g_curve(v, 256));
        }
        for s in sytrus::settings().iter().take(6) {
            push_text(&mut out, &s.name);
            out.push(s.index as f32);
            out.push(s.low as f32);
            out.push(s.high as f32);
        }
        for i in [-1, 0, 1, 2, 500] {
            out.push(if sytrus::automatable(i) { 1.0 } else { 0.0 });
        }
        out
    }));

    // Harmor control tables (lynx-dsp-b::harmor, src/core/Harmor.cpp): the
    // channel-window control list, FL's parameter slot/range/state laws and
    // the IPP 11-bit exp/ln models.
    v.push(case("dspb.harmor", 1e-6, || {
        use lynx_dsp_b::harmor as h;
        let mut out = Vec::new();
        out.push(h::PART_PARAM_COUNT as f32);
        out.push(h::GLOBAL_PARAM_COUNT as f32);
        out.push(h::FL_PARAM_COUNT as f32);
        let cs = h::controls();
        out.push(cs.len() as f32);
        for c in cs.iter().step_by(7) {
            out.push(c.part as f32);
            out.push(c.index as f32);
            out.push(c.low as f32);
            out.push(c.high as f32);
            out.push(if c.invert { 1.0 } else { 0.0 });
            push_text(&mut out, &c.name);
        }
        for k in [-1i32, 0, 1, 2, 50, 385, 386, 400, 500, 824, 825] {
            match h::fl_param_slot(k) {
                Some((p, i)) => {
                    out.push(p as f32);
                    out.push(i as f32);
                }
                None => out.push(-999.0),
            }
            match h::fl_param_range(k) {
                Some((lo, hi)) => {
                    out.push(lo as f32);
                    out.push(hi as f32);
                }
                None => out.push(-999.0),
            }
            out.push(if h::fl_param_in_state(k) { 1.0 } else { 0.0 });
            out.push(if h::automatable(k) { 1.0 } else { 0.0 });
            out.push(h::fl_raw_of(k, 0.5) as f32);
        }
        for x in [-90.0f32, -10.0, -1.0, 0.0, 0.5, 1.0, 10.0, 90.0] {
            let e = h::ipp_exp_a11_model(x);
            out.push(e);
            out.push(h::ipp_ln_a11_model(e));
        }
        for (p, i) in [(-1, 0), (0, 0), (0, 1), (1, 4), (0, 81), (0, 999)] {
            match h::control_name(p, i) {
                Some(n) => {
                    out.push(1.0);
                    push_text(&mut out, &n);
                }
                None => out.push(0.0),
            }
        }
        out
    }));

    // Harmor image (lynx-dsp-b::harmor_image, src/core/Harmor.cpp): the stored
    // image object, the plane sampler with its interpolation curves, pixel/gain
    // laws, loop setup and the position state.
    v.push(case("dspb.harmor_image", 1e-6, || {
        use lynx_dsp_b::harmor_image as hi;
        fn put_i32(b: &mut Vec<u8>, v: i32) {
            b.extend_from_slice(&v.to_le_bytes());
        }
        fn put_f32(b: &mut Vec<u8>, v: f32) {
            b.extend_from_slice(&v.to_le_bytes());
        }
        fn put_f64(b: &mut Vec<u8>, v: f64) {
            b.extend_from_slice(&v.to_le_bytes());
        }
        let mut out = Vec::new();
        let mut b = Vec::new();
        put_i32(&mut b, 0);
        put_i32(&mut b, 0);
        put_i32(&mut b, 1);
        put_f32(&mut b, 0.25);
        put_f64(&mut b, -1.0);
        put_f64(&mut b, -1.0);
        put_f64(&mut b, 0.0);
        put_i32(&mut b, 2);
        put_i32(&mut b, 3);
        put_i32(&mut b, 1);
        for v in [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0] {
            put_f32(&mut b, v);
        }
        put_i32(&mut b, 1);
        for i in 0..6 {
            put_f32(&mut b, 0.5 + i as f32 * 0.25);
        }
        put_i32(&mut b, 0);
        let d = hi::parse_image(&b);
        out.push(if d.usable { 1.0 } else { 0.0 });
        out.push(d.cols as f32);
        out.push(d.rows as f32);
        out.push(d.stride as f32);
        out.push(d.loop_mode as f32);
        out.push(d.f100);
        out.extend(d.gain.iter().take(16));
        out.extend(d.freq.iter().take(16));
        out.push(if hi::parse_image(&b[..20]).usable { 1.0 } else { 0.0 });

        let mut im = hi::Image::default();
        im.cols = 4;
        im.rows = 1;
        im.stride = 8;
        im.gain = (0..32).map(|i| (i % 8) as f32 * 10.0).collect();
        im.freq = vec![0.0; 32];
        for pos in [-1.0, 0.0, 0.5, 1.0, 1.5, 2.25, 3.0, 4.0, 9.0] {
            out.push(im.colidx(pos as i64) as f32);
        }
        let mut col = [0.0f32; 1];
        for interp in [0i32, 1, 2, 3, 4, 5, 6] {
            im.column1(&im.gain.clone(), 1.5, interp, 1, &mut col);
            out.push(col[0]);
        }
        let mut pix = [0.0f32; 3];
        im.stride = 3;
        im.pix2amp(&[0.0, 127.5, 255.0], &mut pix);
        out.extend(pix);
        im.k38 = 2.0;
        im.set_gain_scale(0.0);
        out.push(im.k30);
        out.push(im.k34);
        im.set_gain_scale(100.0);
        out.push(im.k30);
        out.push(im.k34);

        im.cols = 10;
        im.stride = 1;
        let d0 = hi::ImageData { loop_mode: 0, e8: 2.0, f0: 8.0, f8: 0.0, ..Default::default() };
        let mut why = String::new();
        out.push(if im.loop_setup(&d0, &mut why) { 1.0 } else { 0.0 });
        for x in [im.s60, im.s68, im.s70, im.s88, im.k90 as f64, im.k94 as f64] {
            out.push(x as f32);
        }
        let d2 = hi::ImageData { loop_mode: 2, e8: 2.0, f0: 8.0, f8: 0.0, ..Default::default() };
        out.push(if im.loop_setup(&d2, &mut why) { 1.0 } else { 0.0 });
        for x in [im.s88, im.s70, im.s68] {
            out.push(x as f32);
        }
        let d3 = hi::ImageData { loop_mode: 0, f100: 1.0, ..Default::default() };
        out.push(if im.loop_setup(&d3, &mut why) { 1.0 } else { 0.0 });
        out.push(why.len() as f32);

        im.lm = 0;
        im.s68 = 4.0;
        let mut p = hi::ImagePos::new();
        p.step(&im, 0.25, 0.0, false, 1.0, 0.0);
        out.push(p.pos as f32);
        out.push(if p.ended { 1.0 } else { 0.0 });
        p.step(&im, 1.0, 0.0, false, 1.0, 0.0);
        out.push(p.pos as f32);
        out.push(if p.ended { 1.0 } else { 0.0 });
        im.lm = 1;
        im.s60 = 1.0;
        im.s70 = 2.0;
        im.k5c = 0;
        let mut p2 = hi::ImagePos::new();
        p2.acc = 5.0;
        p2.step(&im, 0.0, 0.0, false, 1.0, 0.0);
        out.push(p2.pos as f32);
        out
    }));

    // Effect response (lynx-fx::effect_response, src/core/EffectResponse.h):
    // the magnitude response and the input -> output transfer cycle of a
    // default Bass Boost instance.
    v.push(case("fx.effect_response", 1e-4, || {
        let mut out = Vec::new();
        let mut fx = lynx_fx::fl_legacy_fx::make_bass_boost();
        let mut p: EffectParams = [0.0; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        p[0] = 0.5;
        p[1] = 0.75;
        out.extend(effect_response::response_db(&mut *fx, &p, &[20.0, 100.0, 1000.0, 10000.0]));
        out.extend(effect_response::transfer_cycle(&mut *fx, &p, 48));
        out
    }));

    // Vintage Phaser (lynx-dsp::vintage_phaser, src/core/VintagePhaser.{h,cpp}):
    // the LYNX effect at its constructor defaults, rendering the probe pair in
    // stereo so both channels and the oversampled feedback path are covered.
    v.push(case("dsp.vintage_phaser", 1e-6, || {
        let mut fx = vintage_phaser::make();
        fx.prepare(RATE);
        let mut p: EffectParams = [0.0; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        p[0] = 0.4375;
        p[1] = f32::from_bits(0x3f469efc);
        p[2] = 0.5;
        p[4] = 0.5;
        p[5] = 0.5;
        p[6] = 0.5;
        p[15] = 0.5;
        p[21] = 0.5;
        p[30] = 1.0;
        p[31] = 1.0;
        p[33] = 1.0;
        render_effect(&mut fx, &p, 512)
    }));

    // Sytrus engine curves and coefficients (lynx-dsp-b::sytrus_engine,
    // src/core/Sytrus.cpp): the shape split, one period of the base waveform,
    // the tension warp, FL's gain curve and the biquad coefficient codes.
    v.push(case("dspb.sytrus_engine", 1e-6, || {
        let mut out = Vec::new();
        for s in [-256i32, -64, 0, 64, 128, 160, 256, 320, 384, 512] {
            let sp = sytrus_engine::shape_params(s);
            out.push(sp.m as f32);
            out.push(sp.a0 as f32);
            out.push(sp.t as f32);
            out.push(sp.p as f32);
            for i in 0..8 {
                out.push(sytrus_engine::base_shape(i as f64 / 8.0, &sp) as f32);
            }
        }
        for k in [-1.0f64, -0.5, 0.0, 0.5, 1.0] {
            let c = sytrus_engine::TensionCurve::new(k);
            for i in 0..8 {
                out.push(c.at(i as f64 / 8.0) as f32);
            }
        }
        for x in [-1.0f64, 0.0, 0.5, 1.0, 2.0] {
            out.push(sytrus_engine::g11(x) as f32);
        }
        for code in [1i32, 2, 3, 4, 5, 6, 8] {
            let mut o = [0.0f64; 5];
            sytrus_engine::biquad_coefs(code, 1.7, 0.4, 0.6, 0.8, &mut o);
            out.extend(o.iter().map(|x| *x as f32));
        }
        out
    }));

    // API-560 graphic EQ (lynx-dsp::api560, src/core/Api560.h): the band
    // map, the Kaiser FIR tap sums/symmetry, flat-delay and boosted renders.
    v.push(case("dsp.api560", 1e-6, || {
        use lynx_dsp::api560 as api;
        let mut out = Vec::new();
        out.push(api::LATENCY as f32);
        for group in api::BAND_OF {
            out.extend(group.iter().map(|b| *b as f32));
        }
        for gains in [[0.0f64; 10], {
            let mut g = [0.0; 10];
            g[5] = 6.0;
            g[0] = -4.0;
            g
        }] {
            let mut e = api::Engine::new();
            e.prepare(RATE);
            e.set(&gains);
            out.push(e.latency() as f32);
            out.push(e.oversample_factor() as f32);
            out.push(if e.is_flat() { 1.0 } else { 0.0 });
            out.push(if e.is_designed() { 1.0 } else { 0.0 });
            let taps = e.taps();
            out.push(taps.len() as f32);
            out.push(taps.iter().sum::<f64>() as f32);
            if let (Some(first), Some(last)) = (taps.first(), taps.last()) {
                out.push(*first as f32);
                out.push(*last as f32);
            }
            let (mut l, mut r) = (probe(512), probe_r(512));
            e.process(&mut l, &mut r);
            out.extend(interleave(&l, &r));
        }
        out
    }));

    // BusComp2500 (lynx-dsp::buscomp2500, src/core/BusComp2500.h): the fitted
    // constants, the API-2500 settings renders (feed-forward, feedback,
    // ratio-1 makeup/trim, dry mix) and the reported reduction.
    v.push(case("dsp.buscomp2500", 1e-6, || {
        use lynx_dsp::buscomp2500 as bc;
        let mut out = Vec::new();
        let fit = bc::Fit::default();
        out.extend(
            [fit.cal_db, fit.cal_slope, fit.attack_scale, fit.release_scale, fit.detect_ms, fit.thrust_hz, fit.makeup_k, fit.makeup_ref_db, fit.feedback_loop]
                .iter()
                .chain(fit.knee_db.iter())
                .chain(fit.thrust.iter())
                .map(|x| *x as f32),
        );
        let api = bc::Settings { threshold_db: -10.0, ratio: 4.0, attack_ms: 10.0, release_s: 0.2, knee: 1, thrust: 1, ..bc::Settings::default() };
        for st in [
            api,
            bc::Settings { feedback: true, ..api },
            bc::Settings { ratio: 1.0, makeup_db: 6.0, trim_db: -6.0, ..api },
            bc::Settings { mix: 0.0, ..api },
        ] {
            let mut e = bc::Engine::new();
            e.prepare(RATE);
            let (mut l, mut r) = (probe(512), probe_r(512));
            e.process(&mut l, &mut r, &st);
            out.push(e.reduction_db());
            out.extend(interleave(&l, &r));
            e.reset();
            out.push(e.reduction_db());
        }
        out
    }));

    // Spreader (lynx-dsp::spreader_engine, src/core/SpreaderEngine.h +
    // StereoFx.cpp): the state/parameter laws, the low-bypass law and texts,
    // and renders at the default and FL golden settings.
    v.push(case("dsp.spreader_engine", 1e-6, || {
        use lynx_dsp::spreader_engine as sp;
        let mut out = Vec::new();
        let dflt = sp::SpreaderState::default();
        out.extend([dflt.width, dflt.separation, dflt.low_bypass, dflt.mono_bass, dflt.enable].iter().map(|v| *v as f32));
        let mut p5 = [0.0f32; 5];
        sp::spreader_to_params(&dflt, &mut p5);
        out.extend(p5.iter().copied());
        let back = sp::spreader_from_params(&p5);
        out.extend([back.width, back.separation, back.low_bypass, back.mono_bass, back.enable].iter().map(|v| *v as f32));
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            out.push(sp::spreader_low_hz(v));
        }
        for param in [-1, 0, 1, 2, 3, 4, 9] {
            for v in [0.0f32, 1.0] {
                push_text(&mut out, &sp::spreader_param_text(param, v));
            }
        }
        let mut bytes = Vec::new();
        for w in [0x10003i32, 7861, 3215, 106000, 1, 1] {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        let s = sp::parse_spreader(&bytes).expect("spreader state parses");
        out.extend([s.width, s.separation, s.low_bypass, s.mono_bass, s.enable].iter().map(|v| *v as f32));
        out.push(if sp::parse_spreader(&bytes[..12]).is_some() { 1.0 } else { 0.0 });
        let mut p: EffectParams = [0.0; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        sp::spreader_to_params(&s, &mut p);
        out.extend(p[..sp::SPREADER_PARAMS].iter().copied());
        let mut e = sp::make_spreader();
        e.prepare(RATE);
        out.extend(render_effect(&mut e, &p, 512));
        out
    }));

    // Frequency Splitter (lynx-dsp::frequency_splitter,
    // src/core/FrequencySplitter.{h,cpp}): the FL default-preset info, the
    // parameter texts, the saved-state mapping and summed/bus renders.
    v.push(case("dsp.frequency_splitter", 1e-6, || {
        use lynx_dsp::frequency_splitter as fs;
        let mut out = Vec::new();
        let info = fs::info();
        push_text(&mut out, info.name);
        out.extend(info.params.iter().map(|p| p.default_value));
        for param in [-1, 0, 2, 4, 5, 6, 26] {
            for v in [0.0f32, 0.5] {
                push_text(&mut out, &fs::param_text(param, v));
            }
        }
        let words: [i32; 17] = [19800, 48065, 3, 3, 0, 1, 2, 45820, 0, 0, 0, 300, -600, 0, 1, 2, 3];
        let mut ints = vec![4i32];
        ints.extend_from_slice(&words);
        ints.extend_from_slice(&[0, 0, 0, 8]);
        let mut bytes = Vec::new();
        for w in &ints {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        bytes.push(0);
        bytes.resize(bytes.len() + 24, 0);
        let state = fs::parse_state(&bytes).expect("v4 state parses");
        out.extend(state.words.iter().map(|w| *w as f32));
        out.push(state.mute_bits as f32);
        out.extend(state.params.iter().copied());
        out.push(if fs::parse_state(&bytes[..40]).is_some() { 1.0 } else { 0.0 });
        for bus in [0i32, 3] {
            out.push(if fs::bus_used(&state, bus) { 1.0 } else { 0.0 });
            let mut p: EffectParams = [0.0; lynx_dsp::effects::MAX_EFFECT_PARAMS];
            fs::to_params(&state, &mut p, bus);
            out.extend(p[..fs::SLOT_PARAMS].iter().copied());
            let mut e = fs::make();
            e.prepare(RATE);
            out.extend(render_effect(&mut e, &p, 512));
        }
        out
    }));

    // Bass Harmonics (lynx-dsp::bass_harmonics, src/core/BassHarmonics.h): the
    // fitted model defaults and renders at the default (MaxxBass, harmonics
    // off), harmonics-on and reduced-original settings.
    v.push(case("dsp.bass_harmonics", 1e-6, || {
        use lynx_dsp::bass_harmonics as bh;
        let mut out = Vec::new();
        let fit = bh::Fit::default();
        out.extend([
            fit.pre as f32, fit.feedback as f32, fit.limit as f32, fit.level as f32, fit.floor1 as f32,
            fit.pow1 as f32, fit.floor2 as f32, fit.pow2 as f32, fit.attack_ms as f32,
            fit.release_ms as f32, fit.band_ratio as f32,
        ]);
        let dflt = bh::Settings::default();
        out.extend([
            dflt.freq_hz as f32, dflt.input_db as f32, dflt.orig_gain as f32, dflt.harm_db as f32,
            dflt.out_db as f32,
        ]);
        for st in [
            bh::Settings::default(),
            bh::Settings { harm_db: 0.0, ..bh::Settings::default() },
            bh::Settings { freq_hz: 100.0, orig_gain: 10f64.powf(-6.0 / 20.0), ..bh::Settings::default() },
        ] {
            let mut e = bh::Engine::new();
            e.prepare(RATE);
            let (mut l, mut r) = (probe(512), probe_r(512));
            for off in (0..512).step_by(256) {
                e.process(&mut l[off..off + 256], &mut r[off..off + 256], 256, &st);
            }
            out.extend(interleave(&l, &r));
        }
        out
    }));

    // Low Lifter FL (lynx-dsp::low_lifter_fl, src/core/LowLifterFl.{h,cpp}):
    // the FL state round trip, engine-value and parameter-text laws, the bass
    // law's level/frequency laws, and a lookahead render at the FL defaults
    // with the Bass Harmonics law on.
    v.push(case("dsp.low_lifter_fl", 1e-6, || {
        use lynx_dsp::low_lifter_fl as llf;
        let mut out = Vec::new();
        let state = llf::State::default();
        out.extend(state.raw.iter().map(|v| *v as f32));
        let mut bytes = vec![0u8; 82];
        bytes[0..4].copy_from_slice(&6i32.to_le_bytes());
        for k in 0..llf::NUM_PARAMS {
            bytes[4 + 4 * k..8 + 4 * k].copy_from_slice(&state.raw[k].to_le_bytes());
        }
        let parsed = llf::parse(&bytes).expect("v6 state parses");
        out.extend(parsed.raw.iter().map(|v| *v as f32));
        out.push(if llf::parse(&bytes[..63]).is_some() { 1.0 } else { 0.0 });
        let mut p: EffectParams = [0.0; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        llf::to_params(&state, &mut p);
        out.extend(p[..llf::BASS_END].iter().copied());
        for k in -1..=16 {
            for raw in [0, 5000, 10000] {
                out.push(llf::engine_value(k, raw));
            }
        }
        for param in -1..llf::NUM_PARAMS as i32 {
            for v in [0.0f32, 0.5, 1.0] {
                push_text(&mut out, &llf::param_text(param, v));
            }
        }
        for db in [-72.0f64, -6.0, 0.0, 24.0] {
            out.push(llf::bass_level_value(db));
            out.push(llf::bass_level_db(llf::bass_level_value(db)) as f32);
        }
        for hz in [16.0f64, 80.0, 1000.0] {
            out.push(llf::bass_freq_value(hz));
            out.push(llf::bass_freq_hz(llf::bass_freq_value(hz)) as f32);
        }
        p[llf::BASS_LAW] = 1.0;
        p[llf::BASS_FREQ] = llf::bass_freq_value(80.0);
        p[llf::BASS_INPUT] = llf::bass_level_value(0.0);
        p[llf::BASS_ORIG] = 1.0;
        p[llf::BASS_HARM] = 0.0;
        p[llf::BASS_OUT] = llf::bass_level_value(0.0);
        let mut e = llf::make(true);
        e.prepare(RATE);
        out.push(e.latency_samples() as f32);
        out.extend(render_effect(&mut e, &p, 512));
        out
    }));

    // FLM effects pure control laws (lynx-fx::flm_fx, src/core/FlmEffects.{h,cpp}):
    // the Equalizer/Filter frequency and Q laws, the integer raw-control law,
    // Tuned EQ's note/centre/bandwidth laws and Lynx Tune's retune law, swept
    // over their endpoints and the knob values the C++ tests pin. The FLM module
    // mapping (`flmfx::map`/`automate`) is not part of this ported slice.
    v.push(case("fx.flm_fx", 0.0, || {
        let mut out = Vec::new();
        for v in [-0.5f32, 0.0, 0.07, 0.2863, 0.5, 0.75, 1.0, 1.5] {
            out.push(flm_fx::equalizer_hz(v) as f32);
            out.push(flm_fx::filter_hz(v) as f32);
            out.push(flm_fx::filter_q(v) as f32);
            out.push(flm_fx::tuned_eq_octaves(v) as f32);
            out.push(flm_fx::tuned_eq_note(v) as f32);
        }
        for (v, lo, hi) in [
            (0.0187f32, 19.0f32, 3000.0f32),
            (0.16, 5.0, 221.0),
            (0.068, 1.0, 200.0),
            (0.2405, 25.0, 2000.0),
            (0.0, -361.0, 60.0),
            (0.5, -361.0, 60.0),
            (1.0, 0.0, 10.0),
            (2.0, 0.0, 10.0),
            (-1.0, 0.0, 10.0),
        ] {
            out.push(flm_fx::raw_control(v, lo, hi) as f32);
        }
        for note in [0, 5, 9, 11] {
            for band in 0..8 {
                out.push(flm_fx::tuned_eq_hz(note, band) as f32);
            }
        }
        for ms in [-10.0f64, 0.0, 25.0, 100.0, 400.0, 1000.0] {
            out.push(flm_fx::retune_value(ms));
        }
        out
    }));

    // Harmor resynthesis loader (lynx-dsp-b::harmor_resynth,
    // src/core/HarmorResynth.{h,cpp}): the plain RIFF/WAVE reader for every
    // sample width, stereo mixed as FL does, and the rejected headers.
    v.push(case("dspb.harmor_resynth", 1e-6, || {
        fn wav(fmt: u16, ch: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
            let mut b = Vec::new();
            let u32p = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
            let u16p = |b: &mut Vec<u8>, v: u16| b.extend_from_slice(&v.to_le_bytes());
            b.extend_from_slice(b"RIFF");
            u32p(&mut b, 36 + data.len() as u32);
            b.extend_from_slice(b"WAVEfmt ");
            u32p(&mut b, 16);
            u16p(&mut b, fmt);
            u16p(&mut b, ch);
            u32p(&mut b, rate);
            u32p(&mut b, rate * ch as u32 * (bits as u32 / 8));
            u16p(&mut b, ch * (bits / 8));
            u16p(&mut b, bits);
            b.extend_from_slice(b"data");
            u32p(&mut b, data.len() as u32);
            b.extend_from_slice(data);
            b
        }
        let d16: Vec<u8> = [16384i16, -32768, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let d32 = (1i32 << 30).to_le_bytes();
        let dfloat = (-0.25f32).to_le_bytes();
        let mut dstereo = Vec::new();
        for v in [10000i16, -20000, 30000] {
            dstereo.extend_from_slice(&v.to_le_bytes());
            dstereo.extend_from_slice(&(v / 2).to_le_bytes());
        }
        let inputs = [
            wav(1, 1, 44100, 16, &d16),
            wav(1, 1, 8000, 8, &[255, 128, 0]),
            wav(1, 1, 8000, 24, &[0x00, 0x00, 0x40]),
            wav(1, 1, 8000, 32, &d32),
            wav(3, 1, 48000, 32, &dfloat),
            wav(1, 2, 44100, 16, &dstereo),
        ];
        let mut out = Vec::new();
        for bytes in &inputs {
            match harmor_resynth::read_wav_mono(bytes) {
                Some(s) => {
                    out.push(1.0);
                    out.push(s.rate as f32);
                    out.push(s.mono.len() as f32);
                    out.extend_from_slice(&s.mono);
                }
                None => out.push(-1.0),
            }
        }
        for bad in [&b"RIFF"[..], &[][..], &b"wvpk-not-decoded-here"[..]] {
            out.push(if harmor_resynth::read_wav_mono(bad).is_some() { 1.0 } else { 0.0 });
        }
        out
    }));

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

/// `complex::C32` is plain arithmetic: field identities, conjugation and the
/// polar form are checked directly (no golden vector needed).
#[test]
fn complex_arithmetic_invariants() {
    use lynx_dsp::complex::C32;

    let a = C32::new(0.75, -0.5);
    let b = C32::new(-0.25, 2.0);
    assert_eq!(a + b, C32::new(0.5, 1.5));
    assert_eq!(a - b, C32::new(1.0, -2.5));
    assert_eq!((a * b).conj(), a.conj() * b.conj());
    assert_eq!((a * b).re, a.re * b.re - a.im * b.im);
    assert_eq!((a * b).im, a.re * b.im + a.im * b.re);
    assert!((a.norm() * a.norm() - (a.re * a.re + a.im * a.im)).abs() < 1e-6);
    let p0 = C32::polar(2.0, 0.0);
    assert!((p0.re - 2.0).abs() < 1e-6 && p0.im.abs() < 1e-6);
    let p90 = C32::polar(3.0, std::f32::consts::FRAC_PI_2);
    assert!(p90.re.abs() < 1e-6 && (p90.im - 3.0).abs() < 1e-6);
    let mut c = a;
    c += b;
    assert_eq!(c, a + b);
    c -= b;
    assert_eq!(c, a);
    assert_eq!(a * 2.0, C32::new(1.5, -1.0));
    assert_eq!(-a, C32::new(-0.75, 0.5));
    assert_eq!((a.real(), a.imag()), (a.re, a.im));
}

/// The `effects` module is an interface plus the hardware-output routing:
/// the trait defaults and the bus / drain bookkeeping are checked directly.
#[test]
fn effects_interface_and_hardware_output_invariants() {
    use lynx_dsp::effects::{HardwareOutput, LiveInput, NoteMask, SlotConnections, MAX_HW_CHANNELS};

    let s = SlotConnections::default();
    assert!(!s.routed);
    assert_eq!((s.main_source, s.side_source), (-1, -1));
    assert_eq!(s.outputs, [-1; 8]);

    // LiveInput: only channels below num_channels are visible
    let data = [0.5f32; 4];
    let mut live = LiveInput::default();
    live.channels[0] = Some(&data);
    live.num_channels = 1;
    assert_eq!(live.channel(0), Some(&data[..]));
    assert_eq!(live.channel(1), None);
    assert_eq!(live.channel(-1), None);

    // HardwareOutput: a bus is dirty until the callback drains it into its slot
    let mut hw = HardwareOutput::new();
    hw.bus(2, 0, 4).unwrap().copy_from_slice(&[1.0, 2.0, 3.0, 4.0]);
    assert_eq!(hw.dirty_mask(), 1 << 2);
    let (mut a, mut b) = (vec![0.0f32; 4], vec![0.0f32; 4]);
    {
        let mut outs: [&mut [f32]; 2] = [&mut a, &mut b];
        hw.drain_into(&mut outs, 2, |c| c - 2, 4);
    }
    assert_eq!(a, [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(b, [0.0; 4]);
    assert_eq!(hw.dirty_mask(), 0);

    // a closed channel is dropped, and its bus is still cleared
    hw.bus(0, 0, 2).unwrap().copy_from_slice(&[5.0, 6.0]);
    {
        let mut outs: [&mut [f32]; 1] = [&mut a];
        hw.drain_into(&mut outs, 1, |_| -1, 2);
    }
    assert_eq!(a, [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(hw.dirty_mask(), 0);

    // out-of-range buffers are refused
    assert!(hw.bus(MAX_HW_CHANNELS as i32, 0, 1).is_none());
    assert!(hw.bus(0, 8192, 1).is_none());

    hw.set_cue_gain(0.25);
    assert_eq!(hw.cue_gain(), 0.25);

    let _mask: NoteMask = [0u64; 2];
}

/// The `lynx-physmod` plumbing (banks, catalog, presets, model parameters,
/// instruments and the compiled-in tables) is data handling: each entry point
/// is checked for its documented round trip or bound.
#[test]
fn physmod_utility_invariants() {
    use lynx_core::song::InstrumentKind;
    use lynx_physmod::instrument;
    use lynx_physmod::{banks, catalog, fl_preset, genpresets, lynx_model as lm, model_params, natives, tables};

    let kind = InstrumentKind::LynxModel;

    // banks + catalog
    let bank = banks::bank_of(kind).expect("LYNX Model bank");
    assert!(bank.len() >= 6);
    assert!(banks::has_bank(kind));
    assert!(!banks::has_bank(InstrumentKind::Synth));
    let mut ch = banks::default_channel(kind, "LYNX Model").expect("default channel");
    assert_eq!((ch.instrument, ch.name.as_str()), (kind, "LYNX Model"));
    assert_eq!(ch.model_params.len(), lm::STATE_SIZE);
    assert!(bank[0].name == "Marimba");
    assert!(catalog::instrument_engine(kind).is_some());
    assert!(catalog::instrument_engine(InstrumentKind::Synth).is_none());
    assert_eq!(catalog::fl_category("LYNX Model", true), "Synth special");
    assert_eq!(catalog::fl_category("Other", true), "Synth");
    assert_eq!(catalog::fl_category("Other", false), "Effect");

    // fl_preset: the payload round trip and the .fst writer / reader
    let state = fl_preset::encode_model_state(&ch.model_params);
    assert_eq!(fl_preset::decode_model_state(&state).unwrap(), ch.model_params);
    assert!(fl_preset::decode_model_state(b"nope").is_none());
    assert!(fl_preset::bank_preset_for_state(&ch.model_params).is_some());
    let fst = fl_preset::fst_bytes(&ch.model_params, "unit");
    let back = fl_preset::channel_from_fst(&fst).expect("fst round trip");
    assert_eq!(back.instrument, kind);
    assert_eq!(back.model_params, ch.model_params);

    // model_params: raw / normalised access through the parameter table
    let table = model_params::table_of(kind).expect("parameter table");
    assert!(!table.params.is_empty());
    let p0 = &table.params[0];
    let raw = model_params::raw_value(&ch, p0.index).expect("raw value");
    assert_eq!(raw, ch.model_params[p0.index as usize]);
    assert!(model_params::set_raw_value(&mut ch, p0.index, raw + 1.0));
    assert_eq!(model_params::raw_value(&ch, p0.index), Some(raw + 1.0));
    let v01 = model_params::value01(&ch, p0.index).expect("value01");
    assert!((0.0..=1.0).contains(&v01));
    assert!(model_params::set_value01(&mut ch, p0.index, 0.5));
    // the raw value is quantised, so compare with the same round trip
    assert_eq!(model_params::value01(&ch, p0.index).unwrap(), p0.normalised(p0.raw(0.5)));
    assert!(model_params::find_by_name(kind, &p0.name).is_some());

    // genpresets: the text file round trip
    let text = genpresets::to_text("unit test", &ch);
    let preset = genpresets::from_text(&text).expect("preset text");
    assert_eq!((preset.name.as_str(), preset.kind), ("unit test", kind));
    assert_eq!(preset.sound.model_params, ch.model_params);
    assert!(genpresets::from_text("not a preset").is_none());
    assert_eq!(genpresets::kind_from_id(&genpresets::kind_id(kind)), Some(kind));
    assert!(genpresets::can_save(kind));

    // natives
    let channel = natives::make_channel(kind, &natives::NoFl).expect("native channel");
    assert_eq!(channel.instrument, kind);
    assert!(natives::channel_from_preset_file(kind, "/nonexistent.fst", &natives::NoFl).is_none());

    // the instrument wrapper renders silence until a note, then sound
    let mut e = instrument::make_lynx_model_instrument();
    e.prepare(RATE);
    e.configure(&channel, RATE);
    assert!(e.idle());
    let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
    e.render(&mut l, &mut r, 64, 1.0, 1.0);
    assert!(l.iter().chain(r.iter()).all(|x| *x == 0.0));
    e.note_on(60, 0.8);
    assert!(!e.idle());
    e.render(&mut l, &mut r, 64, 1.0, 1.0);
    assert!(l.iter().any(|x| *x != 0.0));
    e.note_off(60);
    e.all_notes_off();

    // editor (lynx-physmod::editor): captions, tints, bar geometry, the
    // page's channel-state edits and the knob position laws
    {
        use lynx_physmod::editor;
        assert_eq!(editor::model_caption(lm::model::MARIMBA), "Marimba");
        assert_eq!(editor::model_caption(lm::model::KALIMBA), lm::model_name(lm::model::KALIMBA));
        assert_eq!(editor::material_tint(lm::model::MARIMBA), Some(0xffb0_703f));
        assert_eq!(editor::material_tint(-1), None);
        assert_eq!(editor::material_tint(99), None);
        assert_eq!(editor::bar_height(lm::model::KALIMBA), 12.0);
        assert_eq!(editor::bar_height(lm::model::TUBULAR_BELLS), 22.0);
        assert_eq!(editor::bar_height(lm::model::MARIMBA), 26.0);
        assert_eq!(editor::segment_for_x(0.0, 600.0), Some(0));
        assert_eq!(editor::segment_for_x(100.0, 600.0), Some(1));
        assert_eq!(editor::segment_for_x(600.0, 600.0), None);
        assert_eq!(editor::segment_for_x(-1.0, 600.0), None);
        assert!(editor::knob_position(0, 0.5).is_some());
        assert_eq!(editor::knob_position(9999, 0.5), None);
        assert_eq!(editor::knob_raw(9999, 0.5), None);
        assert!(editor::knob_default(0, lm::model::MARIMBA).is_some());
        let mut ech = banks::default_channel(kind, "Editor").expect("default channel");
        assert_eq!(editor::page_model(Some(&ech)), lm::model::MARIMBA);
        assert!(editor::set_value(&mut ech, lm::p::POSITION, 0.5));
        assert_eq!(editor::page_value(Some(&ech), lm::p::POSITION), 0.5);
        assert!(!editor::set_value(&mut ech, usize::MAX, 0.5));
        assert!(editor::set_model(&mut ech, lm::model::KALIMBA));
        assert_eq!(editor::page_model(Some(&ech)), lm::model::KALIMBA);
        assert_eq!(editor::page_value(None, usize::MAX), 0.0);
    }

    // tables: six non-empty LPM blobs with the "LPM1" magic
    assert_eq!(tables::BUILT_IN.len(), 6);
    for (i, t) in tables::BUILT_IN.iter().enumerate() {
        assert_eq!(&t[..4], b"LPM1", "table {i}");
        assert!(t.len() > 100, "table {i}");
    }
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

/// Anvil Bus knob laws and measured drive gains from
/// `tests/Anvil190fkTests.inc` (`anvil190fk_knob_laws_round_trip`), checked
/// against the `lynx-dsp` port (`src/core/AnvilBus.h`).
#[test]
fn anvil_knob_laws_match_cpp() {
    use lynx_dsp::anvil_bus as a;
    assert!((a::damp_hz(a::damp_value(1000.0)) - 1000.0).abs() < 0.01);
    assert!((a::damp_hz(0.0) - 500.0).abs() < 1e-9);
    assert!((a::damp_hz(1.0) - 20000.0).abs() < 1e-6);
    assert!((a::trim_db(a::trim_value(-12.0)) + 12.0).abs() < 1e-4);
    assert_eq!(a::trim_db(1.0), 0.0);
    assert!((a::trim_db(0.0) + 70.0).abs() < 1e-9);
    assert!(a::output_db(a::output_value(0.0)).abs() < 1e-5);
    assert!((a::output_db(1.0) - 12.0).abs() < 1e-9);
    assert!((a::output_db(0.0) + 40.0).abs() < 1e-9);
    assert!((a::transients_amount(a::transients_value(-0.5)) + 0.5).abs() < 1e-6);
    assert_eq!(a::transients_amount(0.5), 0.0);
    assert!((a::boom_hz(a::boom_hz_value(80.0)) - 80.0).abs() < 1e-4);
    for t in [a::Type::Soft, a::Type::Medium, a::Type::Hard] {
        assert_eq!(a::type_of(a::type_value(t)), t);
    }
    assert!((a::drive_gain_db(a::Type::Soft, 1.0) - 11.52).abs() < 1e-9);
    assert!((a::drive_gain_db(a::Type::Medium, 0.25) - 5.73).abs() < 1e-9);
    assert!((a::drive_gain_db(a::Type::Hard, 0.75) - (7.75 + 14.23) / 2.0).abs() < 1e-9);
    assert_eq!(a::drive_gain_db(a::Type::Hard, 0.0), 1.97);
}

/// FLM effect knob laws from `tests/FlmImport188fTests.inc`
/// (`flm188f_effect_laws`) and the Tuned EQ laws from
/// `tests/PocketFx190byTests.inc`, checked against the `lynx-fx::flm_fx` port
/// (`src/core/FlmEffects.{h,cpp}`).
#[test]
fn flm_fx_laws_match_cpp() {
    use lynx_fx::flm_fx as f;
    assert!((f::equalizer_hz(0.07) - 50.1).abs() < 0.1);
    assert!((f::equalizer_hz(0.2863) - 200.6).abs() < 0.2);
    assert!((f::filter_hz(0.0) - 16.0).abs() < 1e-9);
    assert!((f::filter_hz(1.0) - 2.0f64.powf(14.3)).abs() < 1e-6);
    assert!((f::filter_q(0.5) - 1.3).abs() < 1e-9);
    assert_eq!(f::raw_control(0.0187, 19.0, 3000.0), 75);
    assert_eq!(f::raw_control(0.16, 5.0, 221.0), 40);
    assert_eq!(f::raw_control(0.068, 1.0, 200.0), 15);
    assert_eq!(f::raw_control(0.2405, 25.0, 2000.0), 500);
    assert_eq!(f::raw_control(0.0, -361.0, 60.0), -361);
    // the control is clamped to 0..1 before the law is applied
    assert_eq!(f::raw_control(2.0, 0.0, 10.0), 10);
    assert_eq!(f::raw_control(-1.0, 0.0, 10.0), 0);
    assert_eq!(f::tuned_eq_note(0.0), 0);
    assert_eq!(f::tuned_eq_note(9.0 / 11.0), 9);
    assert_eq!(f::tuned_eq_note(1.0), 11);
    assert_eq!(f::tuned_eq_note(0.5), 5);
    assert!((f::tuned_eq_hz(9, 0) - 110.0).abs() < 1e-9);
    assert!((f::tuned_eq_hz(9, 7) - 14080.0).abs() < 1e-6);
    assert!((f::tuned_eq_hz(0, 2) - 261.6256).abs() < 1e-3);
    assert!((f::tuned_eq_hz(11, 0) - 123.4708).abs() < 1e-3);
    assert!((f::tuned_eq_octaves(0.6) - 2.26).abs() < 1e-6);
    assert!((f::tuned_eq_octaves(0.0) - 0.1).abs() < 1e-9);
    assert!((f::tuned_eq_octaves(1.0) - 10.1).abs() < 1e-6);
    assert!((f::tuned_eq_octaves(-1.0) - 0.0001).abs() < 1e-9);
    // retuneValue endpoints (FlmEffects.cpp): sqrt(clamp(ms, 0, 400) / 400)
    assert_eq!(f::retune_value(0.0), 0.0);
    assert_eq!(f::retune_value(400.0), 1.0);
    assert_eq!(f::retune_value(1000.0), 1.0);
    assert!((f::retune_value(100.0) - 0.5).abs() < 1e-6);
}

/// `lynx_dsp::limiter_law` constants must match `src/core/LimiterLaw.h`.
#[test]
fn limiter_law_matches_cpp() {
    use lynx_dsp::limiter_law as ll;
    assert_eq!(ll::LAW_PARAM, 3);
    assert_eq!(ll::ARC_PARAM, 4);
    assert_eq!(ll::TRIM_PARAM, 5);
    assert_eq!(ll::L2_LAW_VALUE, 1.0 / 16.0);
    assert!(ll::is_l2(0.5 / 16.0));
    assert!(!ll::is_l2(0.0));
    assert_eq!(ll::WINDOW_AT_48K, 64);
    assert_eq!(ll::BOX_A_AT_48K, 27);
    assert_eq!(ll::BOX_B_AT_48K, 38);
    assert!((ll::CEILING_MAX - 0.999).abs() < 1e-15);
    assert!((ll::MANUAL_TIME_SCALE - 0.43429448190325176).abs() < 1e-15);
    assert!((ll::ARC_FOLLOW_ATTACK_S - 0.10743).abs() < 1e-15);
    assert!((ll::ARC_FOLLOW_RELEASE_S - 0.21765).abs() < 1e-15);
    assert!((ll::ARC_DEPTH_FLOOR - (-2.7631021115928547)).abs() < 1e-15);
    let arc = [9.3181, 9.6655, 6.9906, -6.9001, 0.9427, -1.2230];
    for (a, b) in ll::ARC_LAW.iter().zip(arc) {
        assert!((a - b).abs() < 1e-12);
    }
    assert_eq!(ll::DITHER_BITS_PARAM, 6);
    assert_eq!(ll::DITHER_TYPE_PARAM, 7);
    assert_eq!(ll::DITHER_SHAPE_PARAM, 8);
    assert_eq!(ll::DITHER_TAPS, 48);
    let row0 = [
        -1.347935, 0.992230, -0.116241, -0.279292, 0.316107, 0.102850, -0.157444, 0.087655, 0.132179,
        -0.068916, 0.030200, 0.079960, 0.015810, -0.028028, 0.069495, 0.022048, -0.012503, 0.035305,
        0.031419, -0.006215, 0.017981, 0.026832, 0.003705, 0.007864, 0.019372, 0.005687, 0.008052,
        0.009367, 0.011225, 0.005144, 0.008158, 0.005998, 0.006577, 0.004279, 0.009545, 0.000806,
        0.007997, 0.002974, 0.004263, 0.002318, 0.007274, 0.001397, 0.001150, 0.009072, -0.002451,
        0.002069, 0.007534, -0.001816,
    ];
    for (a, b) in ll::DITHER_SHAPING[0].iter().zip(row0) {
        assert!((a - b).abs() < 1e-9);
    }
    assert!((ll::DITHER_SHAPING[2][47] - (-0.038465)).abs() < 1e-9);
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
