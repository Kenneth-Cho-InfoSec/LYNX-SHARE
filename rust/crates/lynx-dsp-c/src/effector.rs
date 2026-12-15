//! Port of `src/core/Effector.{h,cpp}`, the pure control-law slice: the 12 effect types and their
//! names (`typeOf` / `typeName`), the LFO period in beats (`rateBeats`) and the parameter texts
//! (`formatParam`), with the modulation-amount law they share.
//!
//! Documented boundary: the audio engine (the 12 algorithms, the reverb tank and the Kilohearts
//! snap-in laws of `KiloheartsDsp.h`) is not in this crate yet. Nothing here is a stub: this slice
//! is complete on its own.

pub const TYPE_COUNT: usize = 12;

// The parameter indices of `EffectParams` (FL's 12 raw controls).
pub const TYPE: usize = 0;
pub const BYPASS: usize = 1;
pub const WET_MIX: usize = 2;
pub const PARAM_X: usize = 3;
pub const PARAM_Y: usize = 4;
pub const MOD_RATE: usize = 5;
pub const TEMPO_REDUCE: usize = 6;
pub const MOD_X: usize = 7;
pub const MOD_Y: usize = 8;
pub const MOD_SHAPE: usize = 9;
pub const INPUT_LEVEL: usize = 10;
pub const OUTPUT_GAIN: usize = 11;

// Mod Rate values (labels "1/8" ... "8/1"), in beats.
const RATES: [f64; 9] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0];
const RATE_NAMES: [&str; 9] = ["1/8", "1/4", "3/8", "1/2", "3/4", "1/1", "2/1", "4/1", "8/1"];

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// `trunc(11v + 0.5)` clamped to the 12 types.
pub fn type_of(v: f32) -> i32 {
    ((11.0 * v + 0.5) as i32).clamp(0, TYPE_COUNT as i32 - 1)
}

pub fn type_name(t: i32) -> &'static str {
    const NAMES: [&str; TYPE_COUNT] = [
        "Distort", "Lo-fi", "Flanger", "Phaser", "Filter", "Delay", "Reverb", "Stereo", "Trancer",
        "Stutter", "Vowel", "Ring",
    ];
    NAMES[t.clamp(0, TYPE_COUNT as i32 - 1) as usize]
}

fn rate_index(v: f32) -> usize {
    ((8.0 * v + 0.5) as i32).clamp(0, 8) as usize
}

/// Modulation amount: `sign·(2v − 1)²`.
pub fn mod_amount(v: f32) -> f32 {
    let m = 2.0 * v - 1.0;
    if m < 0.0 {
        -m * m
    } else {
        m * m
    }
}

/// The LFO period in beats.
pub fn rate_beats(mod_rate: f32, tempo_reduce: f32) -> f64 {
    let reduce = 1.0 - clamp01(tempo_reduce) as f64;
    (RATES[rate_index(mod_rate)] * reduce * reduce).max(1e-3)
}

/// The display text of one parameter (FL's raw value 0..1).
pub fn format_param(param: usize, v: f32, bpm: f64) -> String {
    match param {
        TYPE => type_name(type_of(v)).to_string(),
        BYPASS => if v != 0.0 { "on" } else { "off" }.to_string(),
        MOD_RATE => {
            let i = rate_index(v);
            format!("{} ({:.0} ms)", RATE_NAMES[i], RATES[i] * 60000.0 / bpm.max(20.0))
        }
        MOD_X | MOD_Y => format!("{:+.0}%", mod_amount(v) * 100.0),
        MOD_SHAPE => {
            const SHAPES: [&str; 3] = ["Sine", "Saw", "Square"];
            SHAPES[((2.0 * v + 0.5) as i32).clamp(0, 2) as usize].to_string()
        }
        INPUT_LEVEL => format!("{:.1} dB", 40.0 * (v.max(1e-4).log10() as f64)),
        OUTPUT_GAIN => format!("{:+.1} dB", (v - 0.5) * 48.0),
        _ => format!("{:.0}%", v * 100.0),
    }
}

/// Distort's saturation cascade (REA_rodada19 §1.5).
pub fn distort_curve(s: f64, k: f64) -> f64 {
    let mut s = s / (1.0 + k * s.abs());
    s = s / (1.0 + k * s * s);
    s = s / (1.0 + k * (s * s * s).abs());
    let s2 = s * s;
    s / (1.0 + k * s2 * s2)
}

// The 12 algorithms' control laws (Effector.cpp). They are the pure part of each engine; the
// per-sample processing stays the boundary. Inputs are FL's raw 0..1 controls, already clamped.

/// 0 Distort: low-part coefficient `d`, cascade `k`, low-pass `c`, make-up `g`.
pub fn distort_laws(x: f32, y: f32) -> (f64, f64, f64, f64) {
    let d = (0.95 * x as f64 + 0.05).clamp(0.0, 1.0);
    let k = 2048.0 * d * d;
    let c = (0.9 * y as f64 + 0.1).powf(4.0);
    let g = 0.5 / distort_curve(0.5, k);
    (d, k, c, g)
}

/// 1 Lo-fi: hold length in samples and quantisation step.
pub fn lofi_laws(x: f32, y: f32) -> (i32, f32) {
    let hold = (128.0f32 * x * x * x) as i32 + 1;
    let step = (2.0 * (2048.0 * (y as f64) * (y as f64) + 1.0) / 65536.0) as f32;
    (hold, step)
}

/// 2 Flanger: read speed of a normalised position `d` (0..1) over a `length`-sample tape,
/// the target speed of `d = X² + LFO·ModX` and the feedback.
pub fn flanger_speed(d: f64, length: f64) -> f64 {
    1.0 / ((d * (1.0 - 2.0 / length) + 2.0 / length) * length)
}
pub fn flanger_laws(x: f32, lfo_x: f32, y: f32, fs: f64) -> (f64, f64) {
    let length = (fs * 0.005).floor();
    let d = ((x as f64) * (x as f64) + lfo_x as f64).clamp(0.0, 1.0);
    (flanger_speed(d, length), -0.96 * y as f64)
}

/// 3 Phaser: the swept target, the feedback and the all-pass coefficient `a` for a sweep value.
pub fn phaser_laws(x: f32, lfo_x: f32, y: f32) -> (f64, f64) {
    let xm = ((x as f64) + lfo_x as f64).clamp(0.0, 1.0);
    ((xm * xm).max(1e-5), 0.98 * (0.6 * y as f64).cbrt())
}
pub fn phaser_coef(sweep: f64, xm: f64, fs: f64) -> f64 {
    let g = (sweep * (1.0 + 0.5 * xm) * (20000.0 - 50.0) / fs + 50.0 / fs).clamp(0.001, 0.499);
    (1.0 - g) / (1.0 + g)
}

/// 4 Filter: shape `s`, high-pass flag, coefficient `c`, resonance `k`, section gain and the
/// high-pass feedback amount.
pub fn filter_laws(x: f32, y: f32) -> (f64, bool, f64, f64, f64, f64) {
    let s = 2.0 * (0.8 * x as f64 + 0.1);
    let hp = s > 1.0;
    let c = if hp { 0.5 * (s - 1.0).powf(3.0) } else { s * s * s };
    let mut k = 0.7 * y as f64 + 0.2;
    if !hp && s > 0.845 {
        let fade = 1.0 - (s - 0.845) * 6.451613903045654;
        k *= fade * fade;
    }
    (s, hp, c, k, 1.0 + 0.6 * k, 6.2568 * y as f64)
}

/// 5 Delay: the period halved into 1.5 s (at least 1.5 ms), the delay in samples, the feedback
/// `X²` and the echo filter's low / high coefficients.
pub fn echo_laws(x: f32, y: f32, period_seconds: f64, fs: f64, buffer_size: usize) -> (f64, usize, f64, f64, f64) {
    let mut seconds = period_seconds;
    while seconds > 1.5 {
        seconds *= 0.5;
    }
    seconds = seconds.max(0.0015);
    let delay = ((seconds * fs) as usize).min(buffer_size - 2);
    let fb = (x as f64) * (x as f64);
    let low = if y < 0.5 { 0.99 * 2.0 * y as f64 + 0.01 } else { 1.0 };
    let high = if y > 0.5 { 0.225 * (2.0 * y as f64 - 1.0) } else { 0.0 };
    (seconds, delay, fb, low, high)
}

/// 7 Stereo: pan `2X − 1`, the Haas delay in samples, the level difference and the two gains.
pub fn stereo_laws(x: f32, y: f32, fs: f64) -> (f32, f64, f32, f32, f32) {
    let pan = 2.0f32 * x - 1.0f32;
    let delay = pan.abs() as f64 * 0.002 * fs;
    let level = y * pan;
    (pan, delay, level, (1.0f32 - level).clamp(0.0, 1.0), (1.0f32 + level).clamp(0.0, 1.0))
}

/// 8 Trancer: the recovery shape `k`, the depth and the phase step per sample.
pub fn trance_laws(x: f32, y: f32, beats: f64, bpm: f64, fs: f64) -> (f64, f64, f64) {
    let k = 50.0 * (1.0 - x as f64) * (1.0 - x as f64) + 1.0;
    let depth = 1.0 - y as f64 * y as f64;
    let step = 1.0 / (beats * 60.0 / bpm.max(20.0) * fs).max(1.0);
    (k, depth, step)
}

/// 9 Stutter: the repeat phase step per sample.
pub fn stutter_step(period_seconds: f64, fs: f64) -> f64 {
    1.0 / (period_seconds * fs).max(1.0)
}

/// 10 Vowel: the set pair and blend, the scale, the eight band frequencies and the output level.
pub fn vowel_laws(x: f32, y: f32) -> (usize, usize, f64, f64, [f64; 8], f64) {
    const SETS: [[f64; 4]; 3] = [[250.0, 700.0, 2500.0, 3500.0], [700.0, 1250.0, 2500.0, 3500.0], [250.0, 2500.0, 2700.0, 3500.0]];
    const UPPER: [f64; 4] = [4200.0, 8500.0, 10000.0, 12000.0];
    let pos = 3.0 * x as f64;
    let index = 2.min(pos as i32);
    let frac = if x >= 1.0 { 0.0 } else { pos - index as f64 };
    let from = if x >= 1.0 { 0 } else { index as usize };
    let to = (from + 1) % 3;
    let scale = 2.0f64.powf(2.0 * 0.93 * y as f64 - 1.0);
    let mut hz = [0.0f64; 8];
    for b in 0..8 {
        hz[b] = if b < 4 { SETS[from][b] + frac * (SETS[to][b] - SETS[from][b]) } else { UPPER[b - 4] };
    }
    let level = 1.0 - 0.125 * (if x >= 1.0 { 0 } else { index }) as f64;
    (from, to, frac, scale, hz, level)
}

/// 11 Ring: the carrier phase increment at `fs`.
pub fn ring_increment(x: f32, fs: f64) -> f64 {
    2.0f64.powf(8.7 * x as f64 + 5.0) / fs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn algorithm_control_laws_match_cpp() {
        // Values printed by the C++ laws (g++ -O2 -std=c++20), fs = 48000.
        fn close(a: f64, b: f64) {
            assert!((a - b).abs() <= 1e-12 * b.abs().max(1.0), "{a} vs {b}");
        }
        let (d, k, c, g) = distort_laws(0.5, 0.5);
        close(d, 0.525);
        close(k, 564.48);
        close(c, 0.091506250000000025);
        close(g, 283.73911269837703);
        let (hold, step) = lofi_laws(0.5, 0.5);
        assert_eq!(hold, 17);
        assert_eq!(step, 0.015655517578125);
        let (speed, fb) = flanger_laws(0.5, 0.25, 0.5, 48000.0);
        close(speed, 0.0082644628099173556);
        close(fb, -0.48);
        close(flanger_speed(0.5, 240.0), 0.0082644628099173556);
        let (target, pfb) = phaser_laws(0.5, 0.25, 0.5);
        close(target, 0.5625);
        close(pfb, 0.65604429108052609);
        close(phaser_coef(0.5, 0.75, 48000.0), 0.55426258537819373);
        let (s, hp, fc, fk, gain, hf) = filter_laws(0.5, 0.5);
        close(s, 1.0);
        assert!(!hp);
        close(fc, 1.0);
        close(fk, 1.3208989472920979e-14);
        close(gain, 1.000000000000008);
        close(hf, 3.1284);
        let (s, hp, fc, fk, gain, _) = filter_laws(1.0, 0.5);
        close(s, 1.8);
        assert!(hp);
        close(fc, 0.25600000000000006);
        close(fk, 0.55000000000000004);
        close(gain, 1.3300000000000001);
        let (sec, delay, efb, low, high) = echo_laws(0.5, 0.5, 2.0, 48000.0, 100000);
        close(sec, 1.0);
        assert_eq!(delay, 48000);
        close(efb, 0.25);
        close(low, 1.0);
        close(high, 0.0);
        let (pan, sdelay, level, gl, gr) = stereo_laws(0.25, 0.5, 48000.0);
        assert_eq!(pan, -0.5);
        close(sdelay, 48.0);
        assert_eq!(level, -0.25);
        assert_eq!(gl, 1.0);
        assert_eq!(gr, 0.75);
        let (tk, depth, tstep) = trance_laws(0.5, 0.5, 1.0, 120.0, 48000.0);
        close(tk, 13.5);
        close(depth, 0.75);
        close(tstep, 4.1666666666666665e-05);
        close(stutter_step(0.5, 48000.0), 4.1666666666666665e-05);
        let (from, to, frac, scale, hz, level) = vowel_laws(0.5, 0.5);
        assert_eq!((from, to), (1, 2));
        close(frac, 0.5);
        close(scale, 0.95263799804393745);
        for (got, want) in hz.iter().zip([475.0, 1875.0, 2600.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0]) {
            close(*got, want);
        }
        close(level, 0.875);
        close(ring_increment(0.5, 48000.0), 0.013595313358072125);
    }

    #[test]
    fn type_dispatch_table() {
        assert_eq!(type_of(0.0), 0);
        assert_eq!(type_of(1.0), 11);
        assert_eq!(type_of(0.5), 6); // Reverb
        assert_eq!(type_of(0.09), 1); // 1.49 truncates
        assert_eq!(type_of(-1.0), 0);
        assert_eq!(type_of(2.0), 11);
        assert_eq!(type_name(0), "Distort");
        assert_eq!(type_name(6), "Reverb");
        assert_eq!(type_name(11), "Ring");
        assert_eq!(type_name(-5), "Distort");
        assert_eq!(type_name(99), "Ring");
    }

    #[test]
    fn rate_table_and_modulation_amount() {
        assert_eq!(rate_index(0.0), 0);
        assert_eq!(rate_index(0.5), 4); // 4.5 truncates -> "3/4"
        assert_eq!(rate_index(1.0), 8);
        assert_eq!(rate_index(3.0), 8);
        assert_eq!(mod_amount(0.5), 0.0);
        assert_eq!(mod_amount(0.0), -1.0);
        assert_eq!(mod_amount(1.0), 1.0);
        assert_eq!(mod_amount(0.25), -0.25);
        assert_eq!(mod_amount(0.75), 0.25);
        assert_eq!(rate_beats(0.0, 0.0), 0.125);
        assert_eq!(rate_beats(0.0, 0.5), 0.03125);
        assert_eq!(rate_beats(0.0, 1.0), 1e-3);
        assert_eq!(rate_beats(1.0, -1.0), 8.0);
    }

    #[test]
    fn parameter_texts() {
        assert_eq!(format_param(TYPE, 0.5, 120.0), "Reverb");
        assert_eq!(format_param(BYPASS, 0.0, 120.0), "off");
        assert_eq!(format_param(BYPASS, 0.2, 120.0), "on");
        assert_eq!(format_param(MOD_RATE, 0.0, 120.0), "1/8 (62 ms)");
        assert_eq!(format_param(MOD_RATE, 1.0, 60.0), "8/1 (8000 ms)");
        assert_eq!(format_param(MOD_X, 0.25, 120.0), "-25%");
        assert_eq!(format_param(MOD_Y, 0.0, 120.0), "-100%");
        assert_eq!(format_param(MOD_SHAPE, 0.0, 120.0), "Sine");
        assert_eq!(format_param(MOD_SHAPE, 0.5, 120.0), "Saw");
        assert_eq!(format_param(MOD_SHAPE, 1.0, 120.0), "Square");
        assert_eq!(format_param(INPUT_LEVEL, 1.0, 120.0), "0.0 dB");
        assert_eq!(format_param(INPUT_LEVEL, 0.0, 120.0), "-160.0 dB");
        assert_eq!(format_param(OUTPUT_GAIN, 0.5, 120.0), "+0.0 dB");
        assert_eq!(format_param(OUTPUT_GAIN, 1.0, 120.0), "+24.0 dB");
        assert_eq!(format_param(OUTPUT_GAIN, 0.0, 120.0), "-24.0 dB");
        assert_eq!(format_param(WET_MIX, 0.37, 120.0), "37%");
    }
}
