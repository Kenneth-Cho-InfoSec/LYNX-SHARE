//! `Instruments.cpp` modulation coefficients (`ModCoefficients`, `LfoCoefficients`,
//! `SvfCoefficients`), pinned against the C++ formulas/constants. The random
//! settings ranges mirror `tests/SynthLanes190gpTests.inc`.

use lynx_core::song::{ChannelLfo, ModEnvelope};
use lynx_instruments::*;

const SR: f64 = 44100.0;

fn approx(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn mod_linear_envelope_stages_and_release() {
    let e = ModEnvelope { amount: 2.0, attack: 0.01, hold: 0.001, decay: 0.2, sustain: 0.5, release: 0.1, shape: 0 };
    let c = ModCoefficients::make(&e, SR);
    assert!(c.active && !c.toxic);
    assert!(approx(c.attack_step, 0.0022675737, 1e-9));
    assert!(approx(c.decay_step, 5.6689342e-05, 1e-10));
    assert!(approx(c.release_per_level, 0.00022675737, 1e-10));
    assert_eq!(c.hold_samples, 44); // (int)(0.001 * 44100)
    assert!(approx(c.sustain, 0.5, 0.0));

    let mut m = ModState::default();
    // attack: 1/attack_step = 441 steps reach 1 (f32 accumulation)
    for _ in 0..440 {
        c.advance(&mut m);
    }
    assert_eq!(m.stage, 0);
    c.advance(&mut m);
    assert!(approx(m.level, 1.0, 1e-5));
    assert_eq!(m.stage, 1);
    // hold
    for _ in 0..43 {
        c.advance(&mut m);
    }
    assert_eq!(m.stage, 1);
    c.advance(&mut m);
    assert_eq!(m.stage, 2);
    // decay to sustain
    for _ in 0..9000 {
        c.advance(&mut m);
    }
    assert_eq!(m.stage, 3);
    assert!(approx(m.level, 0.5, 0.0));
    c.advance(&mut m); // sustain holds
    assert!(approx(m.level, 0.5, 0.0));
    // release from current level in `release` seconds
    c.release(&mut m);
    assert_eq!(m.stage, 4);
    assert!(approx(m.release_step, 0.5 * 0.00022675737, 1e-10));
    for _ in 0..4410 {
        c.advance(&mut m);
    }
    assert!(approx(m.level, 0.0, 0.001));
}

#[test]
fn mod_linear_floors_and_sustain_clamp() {
    let e = ModEnvelope { amount: 1.0, attack: 0.0, hold: -1.0, decay: 0.0, sustain: 2.0, release: 0.0, shape: 0 };
    let c = ModCoefficients::make(&e, SR);
    // floors: attack/decay 0.0005, release 0.002; sustain clamped to 1
    assert!(approx(c.attack_step, 1.0 / (0.0005 * SR) as f32, 1e-9));
    assert_eq!(c.hold_samples, 0);
    assert!(approx(c.sustain, 1.0, 0.0));
    assert!(approx(c.decay_step, 0.0, 0.0)); // (1 - sustain) = 0
    assert!(approx(c.release_per_level, 1.0 / (0.002 * SR) as f32, 1e-9));
    let inactive = ModCoefficients::make(&ModEnvelope { amount: 0.0, ..e }, SR);
    assert!(!inactive.active);
}

#[test]
fn mod_toxic_coefficients_and_blocks() {
    let e = ModEnvelope { amount: 1.0, attack: 0.01, hold: 9.0, decay: 0.2, sustain: 1.5, release: 0.1, shape: 1 };
    let c = ModCoefficients::make(&e, SR);
    assert!(c.toxic && c.active);
    assert!(approx(c.toxic_attack, 0.000507074, 1e-9)); // 8.82 / (0.01 * 39.441975 * sr)
    assert!(approx(c.toxic_decay, 0.001, 1e-9)); // 8.82 / (0.2 * sr)
    assert!(approx(c.toxic_release, 0.002, 1e-9)); // 8.82 / (0.1 * sr)
    assert!(approx(c.attack_step, 0.01, 0.0)); // seconds, unclamped-scaled
    assert!(approx(c.sustain, 1.5, 0.0)); // NOT clamped for Toxic

    let mut m = ModState::default();
    c.advance(&mut m); // first block: attack target 5
    assert_eq!(m.block_left, 127);
    assert!(approx(m.target, 5.0, 0.0));
    assert!(approx(m.coefficient, c.toxic_attack, 0.0));
    assert!((m.elapsed - 128.0 / 44100.0).abs() < 1e-12);
    assert!(approx(m.level, 5.0 * c.toxic_attack, 1e-9));
    // rest of the block keeps the same target/coefficient
    for _ in 0..127 {
        c.advance(&mut m);
    }
    assert_eq!(m.block_left, 0);
    assert!(approx(m.target, 5.0, 0.0));
    // A = 0.01 s: blocks at elapsed 0, 0.0029, 0.0058, 0.0087 attack; next
    // block (elapsed 0.0116) switches to decay -> sustain + 1e-7
    for _ in 0..128 * 3 {
        c.advance(&mut m);
    }
    c.advance(&mut m);
    assert!(approx(m.target, 1.5000001, 1e-7));
    assert!(approx(m.coefficient, c.toxic_decay, 0.0));
    // release picks target 0 with the Toxic release coefficient at a block
    m.level = 0.8;
    m.stage = 4;
    m.block_left = 0;
    c.advance(&mut m);
    assert!(approx(m.target, 0.0, 0.0));
    assert!(approx(m.coefficient, c.toxic_release, 0.0));
    assert!(approx(m.level, 0.8 - 0.8 * c.toxic_release, 1e-7));
    for _ in 0..5000 {
        c.advance(&mut m);
    }
    assert!(m.level >= 0.0 && m.level < 0.01);
}

#[test]
fn lfo_coefficients_sync_seconds_and_clamps() {
    // unsynced: period is seconds
    let l = ChannelLfo { amount: 0.5, period: 0.5, sync: false, shape: 7, delay: 0.0, attack: 0.0, global: false, seconds_timing: false };
    let c = LfoCoefficients::make(&l, SR, 120.0);
    assert!(c.active);
    assert_eq!(c.shape, 2); // clamped 0..2
    assert!((c.increment - 1.0 / (0.5 * SR)).abs() < 1e-15);
    assert!(approx(c.fade_step, 1.0, 0.0));
    // synced: period is beats; beat = 60/bpm seconds
    let l = ChannelLfo { sync: true, ..l };
    let c = LfoCoefficients::make(&l, SR, 120.0);
    assert!((c.increment - 1.0 / (0.5 * 0.5 * SR)).abs() < 1e-15);
    // seconds_timing: delay/attack ignore the beat unit; otherwise they use it
    let l = ChannelLfo { amount: 1.0, period: 1.0, sync: true, shape: 0, delay: 0.1, attack: 0.2, global: false, seconds_timing: false };
    let c = LfoCoefficients::make(&l, SR, 120.0);
    assert!((c.delay_samples - 0.1 * 0.5 * SR).abs() < 1e-3);
    assert!((c.fade_step as f64 - 1.0 / (0.2 * 0.5 * SR)).abs() < 1e-9);
    let l = ChannelLfo { seconds_timing: true, ..l };
    let c = LfoCoefficients::make(&l, SR, 120.0);
    assert!((c.delay_samples - 0.1 * SR).abs() < 1e-3);
    assert!((c.fade_step as f64 - 1.0 / (0.2 * SR)).abs() < 1e-9);
    // period floor 0.005; negative shape clamps to 0; bpm floor 1
    let l = ChannelLfo { amount: 1.0, period: 0.0, sync: false, shape: -3, delay: -1.0, attack: 0.0, global: false, seconds_timing: false };
    let c = LfoCoefficients::make(&l, SR, 0.0);
    assert_eq!(c.shape, 0);
    assert!((c.increment - 1.0 / (0.005 * SR)).abs() < 1e-12);
    assert!(c.delay_samples >= 0.0);
    assert!(!LfoCoefficients::make(&ChannelLfo { amount: 0.0, ..l }, SR, 120.0).active);
}

#[test]
fn lfo_start_global_phase_and_shapes() {
    // global synced, 1 beat period: cyclesPerTick = 1/(1*960)
    let l = ChannelLfo { amount: 1.0, period: 1.0, sync: true, shape: 0, delay: 0.0, attack: 0.0, global: true, seconds_timing: false };
    let c = LfoCoefficients::make(&l, SR, 120.0);
    assert!((c.cycles_per_tick - 1.0 / 960.0).abs() < 1e-15);
    let mut s = LfoState::default();
    c.start(&mut s, 480.0);
    assert!((s.phase - 0.5).abs() < 1e-12);
    assert!(approx(s.fade, 1.0, 0.0)); // fade_step >= 1 starts faded in
    // global unsynced, 2 s period at 120 bpm = 4 beats
    let l = ChannelLfo { period: 2.0, sync: false, ..l };
    let c = LfoCoefficients::make(&l, SR, 120.0);
    assert!((c.cycles_per_tick - 1.0 / (4.0 * 960.0)).abs() < 1e-15);
    c.start(&mut s, 960.0);
    assert!((s.phase - 0.25).abs() < 1e-12);
    // wrap: floor removed
    c.start(&mut s, 960.0 * 9.0);
    assert!((s.phase - 0.25).abs() < 1e-9);

    // shapes at known phases (fade fully in, no delay)
    let mk = |shape: i32, phase: f64| {
        let l = ChannelLfo { amount: 1.0, period: 1.0, sync: false, shape, delay: 0.0, attack: 0.0, global: false, seconds_timing: false };
        let c = LfoCoefficients::make(&l, SR, 120.0);
        let mut s = LfoState { phase, fade: 1.0, delay_left: 0.0 };
        // tick(0) advances nothing but applies shape * fade at current phase
        c.tick(&mut s, 0)
    };
    assert!(approx(mk(0, 0.25), 1.0, 1e-6)); // sine
    assert!(approx(mk(0, 0.0), 0.0, 1e-6));
    assert!(approx(mk(1, 0.125), 0.5, 1e-6)); // triangle up
    assert!(approx(mk(1, 0.5), 0.0, 1e-6));
    assert!(approx(mk(1, 0.875), -0.5, 1e-6));
    assert!(approx(mk(2, 0.49), 1.0, 0.0)); // square
    assert!(approx(mk(2, 0.5), -1.0, 0.0));
}

#[test]
fn lfo_delay_and_fade() {
    let l = ChannelLfo { amount: 1.0, period: 0.5, sync: false, shape: 2, delay: 0.001, attack: 0.01, global: false, seconds_timing: false };
    let c = LfoCoefficients::make(&l, SR, 120.0);
    let mut s = LfoState::default();
    c.start(&mut s, 0.0);
    assert!((s.delay_left - 44.1).abs() < 1e-3);
    assert!(approx(s.fade, 0.0, 0.0)); // fade_step < 1
    assert!(approx(c.tick(&mut s, 16), 0.0, 0.0)); // in delay
    assert!(approx(c.tick(&mut s, 16), 0.0, 0.0));
    assert!(approx(c.tick(&mut s, 16), 0.0, 0.0)); // crosses below 0, still this call returns 0
    let v = c.tick(&mut s, 16);
    assert!(v.abs() <= 1.0 && v != 0.0);
    assert!(s.fade > 0.0 && s.fade < 1.0);
    for _ in 0..1000 {
        c.tick(&mut s, 16);
    }
    assert!(approx(s.fade, 1.0, 0.0));
    assert!(s.phase >= 0.0 && s.phase < 1.0);
}

#[test]
fn svf_coefficients_and_modes() {
    let mut f = SvfCoefficients::default();
    f.set(1000.0, 0.0, SR, 0, false);
    assert!(!f.ladder);
    assert!(approx(f.a1, 0.87122477, 1e-7));
    assert!(approx(f.a2, 0.06216945, 1e-7));
    assert!(approx(f.a3, 0.00443633, 1e-7));
    assert!(approx(f.k, 2.0, 0.0));
    // resonance: k = 2 - 1.9*res; mode clamped 0..3
    f.set(1000.0, 1.0, SR, 9, false);
    assert!(approx(f.k, 0.1, 1e-7));
    assert_eq!(f.mode, 3);
    // cutoff clamped to [20, 0.45*sr]
    f.set(1.0e9, 0.0, SR, 0, false);
    let g = (3.14159265358979 * (SR * 0.45) / SR).tan() as f32;
    assert!(approx(f.a1, 1.0 / (1.0 + g * (g + 2.0)), 1e-6));

    // constant input: LP -> 1, BP -> 0, HP -> 0, BS -> 1; first LP samples pinned
    let firsts: [[f32; 3]; 4] = [
        [0.00443633, 0.02099971, 0.05081682],
        [0.06216945, 0.16994497, 0.24790339],
        [0.87122477, 0.63911006, 0.45337641],
        [0.87566110, 0.66011006, 0.50419323],
    ];
    for mode in 0..4 {
        f.set(1000.0, 0.0, SR, mode, false);
        let (mut low, mut band) = (0.0f32, 0.0f32);
        let mut last = 0.0f32;
        for i in 0..20000 {
            last = f.process(1.0, &mut low, &mut band);
            if i < 3 {
                assert!(approx(last, firsts[mode as usize][i], 1e-6), "mode {mode} i {i}: {last}");
            }
        }
        let expect = if mode == 0 || mode == 3 { 1.0 } else { 0.0 };
        assert!((last - expect).abs() < 1e-4, "mode {mode}: {last}");
        assert!(last.is_finite());
    }
}

#[test]
fn svf_ladder_coefficients_and_response() {
    let mut f = SvfCoefficients::default();
    f.set(1000.0, 0.0, SR, 0, true);
    assert!(f.ladder);
    assert!(approx(f.lp, 0.07998725, 1e-7));
    assert!(approx(f.lk, -0.8400255, 1e-6));
    assert!(approx(f.feedback, 0.0, 0.0)); // res 0
    f.set(1000.0, 0.5, SR, 0, true);
    assert!(approx(f.feedback, 1.9606006, 1e-5)); // 0.5 * R(u), R ~= 3.9212013
    // mode clamped 0..2 for the ladder; cutoff clamped [32, 16384*sr/44100]
    f.set(1.0e9, 0.0, SR, 9, true);
    assert_eq!(f.mode, 2);
    f.set(1.0, 0.0, SR, 0, true);
    assert!(f.lp.is_finite() && f.feedback.is_finite());

    // DC settle: the input saturator maps 1 -> ~0.81718518, LP keeps it,
    // BP/HP settle to 0
    for mode in 0..3 {
        f.set(1000.0, 0.0, SR, mode, true);
        let mut st = [0.0f32; 8];
        let mut last = 0.0f32;
        for _ in 0..5000 {
            last = f.process_ladder(1.0, &mut st);
        }
        let expect = if mode == 0 { 0.81718518 } else { 0.0 };
        assert!((last - expect).abs() < 1e-4, "ladder mode {mode}: {last}");
        assert!(st.iter().all(|x| x.is_finite()));
    }
    // saturation: a huge input is squashed by v*(1-3a+4a^2-2a^3), a=1 -> 0*v
    // leaves the stage inputs bounded and finite
    f.set(1000.0, 1.0, SR, 0, true);
    let mut st = [0.0f32; 8];
    for _ in 0..2000 {
        assert!(f.process_ladder(100.0, &mut st).is_finite());
    }
}
