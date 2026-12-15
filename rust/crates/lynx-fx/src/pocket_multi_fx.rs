//! The parameter texts and routing/param laws of `src/core/PocketMultiFx.cpp`
//! (Pocket MultiFX).
//!
//! The C++ dispatches on the parameter index inside `multiFxParamText`; this port
//! keeps the same indices and the same integer truncation of the dial values.
//! Also ported here, as pure laws: the kind → sub-effect type routing, the
//! `setParams` reading of the six slot parameters, the song-locked LFO step,
//! and each kind's derived coefficients (delay loop filter and tap length,
//! the reverb plate settings, the LP/HP biquad law, flanger/phaser/panner
//! coefficients and the Vox formant blend). The eight audio engines
//! themselves are not ported here.

/// The other texts' kind names (C++ `multiFxKindName`).
pub fn kind_name(kind: i32) -> &'static str {
    const NAMES: [&str; 8] = ["Delay", "Reverb", "LP Filter", "HP Filter", "Flanger", "Phaser", "Panner", "Vox"];
    NAMES[kind.clamp(0, 7) as usize]
}

/// The selected kind from the selector value (C++ `multiFxKind`).
pub fn kind(v: f32) -> i32 {
    ((v * 7.0) as i32).clamp(0, 7)
}

/// The axis names of a MultiFX kind (C++ `multiFxAxisName`): x = `false`, y = `true`.
pub fn axis_name(kind: i32, y_axis: bool) -> &'static str {
    const XS: [&str; 8] = ["Feedback", "Decay", "Frequency", "Frequency", "Frequency", "Frequency", "Panning", "Vowel"];
    const YS: [&str; 8] = ["Filter", "Filter", "Resonance", "Resonance", "Feedback", "Feedback", "Distance", "Size"];
    let k = kind.clamp(0, 7) as usize;
    if y_axis { YS[k] } else { XS[k] }
}

/// Pocket MultiFX's parameter text (C++ `multiFxParamText`).
pub fn param_text(param: i32, v: f32) -> String {
    match param {
        0 => kind_name(kind(v)).into(),
        3 => {
            const RATES: [&str; 10] = ["1/8", "1/4", "3/8", "1/2", "3/4", "beat", "2 beats", "bar", "2 bars", "4 bars"];
            RATES[((v * 9.0) as i32).clamp(0, 9) as usize].into()
        }
        5 => {
            const SHAPES: [&str; 3] = ["Sine", "Saw", "Square"];
            SHAPES[((v * 2.0) as i32).clamp(0, 2) as usize].into()
        }
        _ => format!("{}", (v * 100.0) as i32),
    }
}

// -----------------------------------------------------------------------------------------------------
// Routing and parameter laws (the `MultiFx` class in PocketMultiFx.cpp).

/// The sub-effect engine types (C++ `enum Type`; 8, the ring modulator, is
/// never selectable in MultiFX).
pub const TYPE_FLANGER: i32 = 1;
pub const TYPE_PHASER: i32 = 2;
pub const TYPE_LOW_PASS: i32 = 3;
pub const TYPE_HIGH_PASS: i32 = 4;
pub const TYPE_DELAY: i32 = 5;
pub const TYPE_REVERB: i32 = 6;
pub const TYPE_PANNER: i32 = 7;
pub const TYPE_VOX: i32 = 9;

/// Kind → engine type (the effects run in type order, not kind order).
pub fn kind_to_type(kind: i32) -> i32 {
    const TYPES: [i32; 8] = [TYPE_DELAY, TYPE_REVERB, TYPE_LOW_PASS, TYPE_HIGH_PASS, TYPE_FLANGER, TYPE_PHASER, TYPE_PANNER, TYPE_VOX];
    TYPES[kind.clamp(0, 7) as usize]
}

/// The LFO rate table in beats (C++ `beatsTable`), indexed by param 3.
pub const BEATS_TABLE: [f64; 10] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0, 16.0];

/// The slot parameters as `MultiFx::setParams` reads them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub kind: i32,
    pub x: f32,
    pub y: f32,
    pub rate_beats: f64,
    pub amount: f32,
    pub shape: i32,
}

/// `setParams`: kind from p[0], the clamped X/Y pad from p[1]/p[2], the rate
/// beats from p[3], amount p[4]² (unclamped), shape from p[5] clamped to 0…3.
pub fn set_params(p: &[f32]) -> Params {
    let at = |i: usize, d: f32| p.get(i).copied().unwrap_or(d);
    Params {
        kind: kind(at(0, 0.0)),
        x: at(1, 0.5).clamp(0.0, 1.0),
        y: at(2, 0.5).clamp(0.0, 1.0),
        rate_beats: BEATS_TABLE[((at(3, 0.0) * 9.0) as i32).clamp(0, 9) as usize] as f32 as f64,
        amount: at(4, 0.0) * at(4, 0.0),
        shape: ((at(5, 0.0) * 2.0) as i32).clamp(0, 3),
    }
}

fn frac(x: f64) -> f64 {
    x - x.trunc()
}

/// One LFO step (C++ `lfo`): sine reads the phase then advances; saw advances
/// then reads 1 − 2·phase; square (shape ≥ 2) reads ±1 by phase > ½, then
/// advances. Returns (value × amount, new phase).
pub fn lfo_step(shape: i32, ph: f64, inc: f64, amount: f32) -> (f32, f64) {
    let (v, ph) = if shape == 0 {
        ((6.283185307179586 * ph).sin(), frac(ph + inc))
    } else if shape == 1 {
        let ph = frac(ph + inc);
        (1.0 - 2.0 * ph, ph)
    } else {
        (if ph > 0.5 { -1.0 } else { 1.0 }, frac(ph + inc))
    };
    (v as f32 * amount, ph)
}

/// A sub-effect's fade level step: 0.5 % of the way to its target per sample.
pub fn fade_level(a: f32, target: f32) -> f32 {
    a + (target - a) * 0.005
}

/// The delay line length in samples: about 1.5 s at the device rate.
pub fn delay_buffer_len(fs: f64) -> i32 {
    i32::max((fs * 1.5) as i32, 2)
}

/// The panner's delay line length: about 2 ms at the device rate.
pub fn pan_buffer_len(fs: f64) -> i32 {
    i32::max((fs * 0.002) as i32, 5)
}

/// Delay loop laws: feedback = X²; Y below ½ sets the one-pole low-pass
/// coefficient (Y→1 at ½), above ½ opens the high-pass instead. Returns
/// (feedback, c_lp, c_hp).
pub fn delay_coeffs(x: f32, y: f32) -> (f32, f32, f32) {
    let mut yy = 2.0 * y;
    let mut hp_amount = 0.0f32;
    if yy > 1.0 {
        hp_amount = yy - 1.0;
        yy = 1.0;
    }
    (x * x, yy * 0.99 + 0.01, hp_amount * 0.45)
}

/// The delay tap: a third of the LFO period (the doubled delay rate), halved
/// until it fits 1 s, as a fraction of the line. Returns (length, clamped dc).
pub fn delay_tap(period_sec: f32, delay_len: i32) -> (i32, i32) {
    let mut d = (period_sec * 0.33333334) as f64;
    while d > 1.0 {
        d *= 0.5;
    }
    let length = ((delay_len - 1) as f64 * d) as i32;
    (length, length.clamp(1, (delay_len - 1).max(1)))
}

fn raw_control(v: f32, lo: i32, hi: i32) -> i32 {
    ((hi - lo) as f32 * v.clamp(0.0, 1.0) + lo as f32 + 0.5).floor() as i32
}

/// Reverb kind: the plate settings (the `st.p` array of `runReverb`): decay
/// 0.75·X³ (0.1…15 s in tenths), damping Y², wet level 0.5 + 0.2·decay mapped
/// to the plate's wet parameter, a full room and diffusion, low cut 317 Hz.
pub fn reverb_plate_params(x: f32, y: f32) -> [i32; 15] {
    let dv = 0.75 * x * x * x;
    let wet_tenths = raw_control(0.5 + 0.2 * dv, -361, 60);
    let gain = if wet_tenths <= -361 { 0.0 } else { (10.0f64).powf(wet_tenths as f64 / 200.0) * 0.3 };
    let wet = if gain <= 0.0 { 0 } else { (256.0 * (10.0 * gain + 1.0).ln() / 2.3978953).round() as i32 }.clamp(0, 160);
    [
        raw_control(0.1, 19, 3000),
        221,
        0,
        100,
        100,
        raw_control(dv, 1, 200),
        raw_control(y * y, 5, 221),
        100,
        500,
        0,
        0,
        0,
        wet,
        684,
        0,
    ]
}

/// LP/HP filter frequency: LP 2^(8.28v + 6) Hz, HP 2^(7.424v + 5) Hz.
pub fn filter_hz(v: f32, high: bool) -> f32 {
    if high { (2.0f32).powf(7.424 * v + 5.0) } else { (2.0f32).powf(8.28 * v + 6.0) }
}

/// Filter Q = 2Y² + 1.
pub fn filter_q(y: f32) -> f32 {
    2.0 * y * y + 1.0
}

/// FLM's low-/high-pass biquad coefficients (the cookbook's at Q/2, gain
/// normalised for Q): (b0, a1, a2).
pub fn biquad(hz: f64, q: f64, fs: f64, high: bool) -> (f32, f32, f32) {
    let w = (6.283185307179586 * hz / fs) as f32;
    let (s, c) = (w.sin(), w.cos());
    let fq = q as f32;
    let b0 = (if high { 1.0 + c } else { 1.0 - c }) / (s / fq + 2.0);
    let a1 = -2.0 * fq * c / (s + fq);
    let a2 = (fq - s) / (s + fq);
    (b0, a1, a2)
}

/// Flanger tape feedback: −0.96·Y (computed in double, stored single).
pub fn flanger_feedback(y: f32) -> f32 {
    (y as f64 * -0.96) as f32
}

/// Flanger delay fraction: (1 − u)⁴ of the tape, NaN-guarded to 0, capped at 1.
pub fn flanger_dd(u: f32) -> f32 {
    let t = 1.0 - u;
    let dd = t * t * t * t;
    if !(dd >= 0.0) { 0.0 } else { dd.min(1.0) }
}

/// Phaser coefficients: six allpasses swept 50 Hz…20 kHz by X²·(LFO + 1),
/// feedback 0.98·(0.6Y)^⅓. Returns (allpass k, feedback g).
pub fn phaser_coeffs(x: f32, y: f32, lfo: f32, fs: f64) -> (f32, f32) {
    let h = 0.5 / fs;
    let (lo, hi) = ((h * 100.0) as f32, (h * 40000.0) as f32);
    let g = (0.98 * ((0.6 * y).powf(0.33333334) as f64)) as f32;
    let mut p = x * x * (lfo + 1.0) * (hi - lo) + lo;
    if (p as f64) < 0.001 {
        p = 0.001;
    } else if p > 0.499 {
        p = 0.499;
    }
    ((1.0 - p) / (1.0 + p), g)
}

/// Panner distance law: √Y.
pub fn pan_dist(y: f32) -> f32 {
    y.sqrt()
}

/// Panner side gains from the (clamped) pan: (left, right) =
/// (max(1 − 2p, 0), max(2p − 1, 0)).
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let pc = pan.clamp(0.0, 1.0);
    ((1.0 - 2.0 * pc).max(0.0), (2.0 * pc - 1.0).max(0.0))
}

/// Panner delay lengths in samples: each side delays by the *far* side's gain
/// fraction of (pan_len − 4), plus one. Returns (left, right).
pub fn pan_delays(pan_len: i32, pan: f32) -> (f32, f32) {
    let (gl, gr) = pan_gains(pan);
    ((pan_len - 4) as f32 * gr + 1.0, (pan_len - 4) as f32 * gl + 1.0)
}

/// The three Vox vowels' formant tables (Hz), eight band-passes (Q 12) each.
pub const VOWELS: [[f32; 8]; 3] = [
    [250.0, 700.0, 2500.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0],
    [700.0, 1250.0, 2500.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0],
    [250.0, 2500.0, 2700.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0],
];

/// Vox formants for blend position v (X + LFO), scaled by 2^(1.7(Y − ½))
/// ("Size"): returns (the 8 formant Hz, the output gain 1 − seg/8).
pub fn vox_formants(v: f32, y: f32) -> ([f32; 8], f32) {
    let v = v.clamp(0.0, 1.0);
    let sv = 3.0 * v;
    let e = sv as i32;
    let fr = sv - e as f32;
    let seg = if e < 3 { e } else { 0 } as usize;
    let scale = (2.0f32).powf((y - 0.5) * 1.7);
    let mut hz = [0.0f32; 8];
    for k in 0..8 {
        let (from, to) = (VOWELS[seg][k], VOWELS[(seg + 1) % 3][k]);
        hz[k] = (from * (1.0 - fr) + to * fr) * scale;
    }
    (hz, 1.0 - 0.125 * seg as f32)
}

/// A Vox band-pass's coefficients (Q 12): (b0, a1, a2), with FLM's flush of
/// sub-1e-9 coefficients to zero.
pub fn vox_biquad(hz: f64, fs: f64) -> (f32, f32, f32) {
    let w = 6.283185307179586 * hz / fs;
    let (sn, cs) = (w.sin(), w.cos());
    let norm = 1.0 / (1.0 + sn / 24.0);
    let clean = |c: f64| if c.abs() < 1e-9 { 0.0f32 } else { c as f32 };
    (
        clean((sn / 2.0) as f32 as f64 * norm),
        clean((2.0 * cs) as f32 as f64 * norm),
        clean((1.0 - sn / 24.0) * norm),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // C++ oracle: lynx::pocket::multiFxParamText (PocketMultiFx.cpp, liblynx_core.a)
    #[test]
    fn oracle_texts() {
        for (p, v, want) in [
            (0, 0.0, "Delay"), (0, 0.25, "Reverb"), (0, 0.5, "HP Filter"), (0, 1.0, "Vox"),
            (1, 0.333332986, "33"), (1, 0.5, "50"), (1, 1.0, "100"),
            (3, 0.0, "1/8"), (3, 0.5, "3/4"), (3, 1.0, "4 bars"),
            (5, 0.0, "Sine"), (5, 0.5, "Saw"), (5, 1.0, "Square"),
            (7, 0.618034005, "61"),
        ] {
            assert_eq!(param_text(p, v), want, "param {p} at {v}");
        }
        assert_eq!(axis_name(0, false), "Feedback");
        assert_eq!(axis_name(0, true), "Filter");
        assert_eq!(axis_name(7, false), "Vowel");
        assert_eq!(axis_name(7, true), "Size");
        assert_eq!(axis_name(9, false), "Vowel");
    }

    // Laws from PocketMultiFx.cpp, with the FlmImport188hTests oracle values.
    #[test]
    fn kind_routing_and_set_params() {
        let types: Vec<i32> = (0..8).map(kind_to_type).collect();
        assert_eq!(types, [TYPE_DELAY, TYPE_REVERB, TYPE_LOW_PASS, TYPE_HIGH_PASS, TYPE_FLANGER, TYPE_PHASER, TYPE_PANNER, TYPE_VOX]);
        assert_eq!(kind_to_type(99), TYPE_VOX);

        let p = set_params(&[0.0, 0.7, 0.5, 0.61, 0.0, 0.0]);
        assert_eq!(p.kind, 0);
        assert_eq!(p.x, 0.7);
        assert_eq!(p.rate_beats, 1.0); // p[3] = 0.61 → index 5 = "beat"
        assert_eq!(p.amount, 0.0);
        assert_eq!(p.shape, 0);

        let p = set_params(&[1.0, 1.4, -0.2, 0.0, 0.5, 1.0]);
        assert_eq!((p.kind, p.x, p.y, p.rate_beats, p.amount, p.shape), (7, 1.0, 0.0, 0.125, 0.25, 2));

        let p = set_params(&[]);
        assert_eq!((p.kind, p.x, p.y, p.rate_beats), (0, 0.5, 0.5, 0.125)); // member defaults
    }

    #[test]
    fn lfo_step_shapes() {
        // sine: reads then advances
        let (v, ph) = lfo_step(0, 0.25, 0.01, 0.5);
        assert!((v - 0.5).abs() < 1e-6 && (ph - 0.26).abs() < 1e-12);
        // saw: advances then reads 1 − 2·phase
        let (v, ph) = lfo_step(1, 0.25, 0.01, 1.0);
        assert!((v - (1.0 - 2.0 * 0.26) as f32).abs() < 1e-6 && (ph - 0.26).abs() < 1e-12);
        // square: sign by phase > ½, then advances (wraps)
        let (v, ph) = lfo_step(2, 0.99, 0.02, 0.25);
        assert_eq!(v, -0.25);
        assert!((ph - 0.01).abs() < 1e-12);
        assert_eq!(lfo_step(3, 0.5, 0.0, 1.0).0, 1.0); // shape 3 takes the square branch too
        assert!((fade_level(0.0, 1.0) - 0.005).abs() < 1e-9);
    }

    #[test]
    fn delay_laws_match_the_oracle() {
        // FlmImport188h: rate 1 beat doubled = 1 s at 120 BPM, delay line
        // 72000 at 48 kHz → tap 23999; X 0.7 → feedback/echo 0.49; Y 0.5 open.
        assert_eq!(delay_buffer_len(48000.0), 72000);
        assert_eq!(delay_tap(1.0, delay_buffer_len(48000.0)), (23999, 23999));
        let (fb, clp, chp) = delay_coeffs(0.7, 0.5);
        assert!((fb - 0.49).abs() < 1e-7 && (clp - 1.0).abs() < 1e-7 && chp == 0.0);
        let (fb, clp, chp) = delay_coeffs(0.5, 1.0);
        assert!((fb - 0.25).abs() < 1e-7 && (clp - 1.0).abs() < 1e-7 && (chp - 0.45).abs() < 1e-7);
        let (fb, clp, chp) = delay_coeffs(0.0, 0.0);
        assert_eq!((fb, clp, chp), (0.0, 0.01, 0.0));
        // a long period halves until it fits 1 s: 4 s → d = 4/3 halved to 2/3
        assert_eq!(delay_tap(4.0, 72000).0, (71999.0 * (4.0 * 0.33333334) / 2.0) as i32);
    }

    #[test]
    fn reverb_plate_params_law() {
        // X = 1, Y = 0.5 (the oracle run): decay 0.75 → control 150, damping
        // 0.25 → 59, wet tenths −87 → plate wet 79.
        let st = reverb_plate_params(1.0, 0.5);
        assert_eq!(st, [317, 221, 0, 100, 100, 150, 59, 100, 500, 0, 0, 0, 79, 684, 0]);
        let st = reverb_plate_params(0.0, 0.0);
        assert_eq!(st[5], 1); // decay control at its floor
        assert_eq!(st[6], 5);
    }

    #[test]
    fn filter_flanger_phaser_laws() {
        // LP at v = 0.5: 2^10.14 Hz, Q = 1.5; DC gain per biquad
        // (1 + s/Q)/(1 + s/2Q) (the oracle's dc law, to the fourth power).
        let hz = filter_hz(0.5, false) as f64;
        assert!((hz - 1128.3508).abs() < 0.01);
        assert_eq!(filter_q(0.5), 1.5);
        let (b0, a1, a2) = biquad(hz, 1.5, 48000.0, false);
        let s = (6.283185307179586 * hz / 48000.0).sin();
        let dc = (((1.0 + s / 1.5) / (1.0 + s / 3.0)).powi(4));
        let ours = (b0 as f64 * 4.0 / (1.0 + a1 as f64 + a2 as f64)).powi(4);
        assert!((ours - dc).abs() < 1e-3, "{ours} vs {dc}");

        assert!((flanger_feedback(1.0) + 0.96).abs() < 1e-7);
        assert_eq!(flanger_dd(0.0), 1.0);
        assert_eq!(flanger_dd(1.0), 0.0);
        assert_eq!(flanger_dd(2.0), 1.0); // (−1)⁴, capped
        assert_eq!(flanger_dd(f32::NAN), 0.0);

        // Phaser at X = 0: p sits at lo (50 Hz·h), k = (1−p)/(1+p); g at Y = 0.5.
        let (k, g) = phaser_coeffs(0.0, 0.5, 0.0, 48000.0);
        let p = (0.5f64 / 48000.0 * 100.0) as f32;
        assert!((k - (1.0 - p) / (1.0 + p)).abs() < 1e-7);
        assert!((g - 0.6560443).abs() < 1e-5);
        assert_eq!(phaser_coeffs(1.0, 0.0, 10.0, 48000.0).0, (1.0 - 0.499) / (1.0 + 0.499)); // clamped sweep
    }

    #[test]
    fn panner_and_vox_laws() {
        // Centre: one-sample delay on both sides (the oracle panner run).
        assert_eq!(pan_buffer_len(48000.0), 96);
        assert_eq!(pan_delays(96, 0.5), (1.0, 1.0));
        assert_eq!(pan_gains(0.5), (0.0, 0.0));
        assert_eq!(pan_gains(1.0), (0.0, 1.0));
        assert_eq!(pan_gains(0.25), (0.5, 0.0));
        assert!((pan_dist(0.25) - 0.5).abs() < 1e-7);

        // Vox at v = 0, size 1: the first vowel verbatim, gain 1.
        let (hz, g) = vox_formants(0.0, 0.5);
        assert_eq!(hz, VOWELS[0]);
        assert_eq!(g, 1.0);
        // v = 1 wraps to segment 0 with fr = 0 (e = 3 → seg 0).
        assert_eq!(vox_formants(1.0, 0.5).0, VOWELS[0]);
        // halfway through the pad: segment 1, fr = 0.5, blending vowel 1 → 2;
        // the size scale at Y = 1 is 2^0.85.
        let (hz, g) = vox_formants(0.5, 1.0);
        let scale = (2.0f32).powf(0.85);
        assert!((hz[0] - (700.0 * 0.5 + 250.0 * 0.5) * scale).abs() < 1e-3);
        assert!((hz[1] - (1250.0 * 0.5 + 2500.0 * 0.5) * scale).abs() < 1e-3);
        assert_eq!(g, 0.875); // segment 1

        let (b0, a1, a2) = vox_biquad(250.0, 48000.0);
        assert!(b0 > 0.0 && a1.abs() < 2.0 && a2.abs() < 1.0);
    }
}
