//! Port of the Harmless parameter-time conversions of `src/core/Harmless.cpp`
//! (`Patch::build`): the envelope, filter-envelope, LFO-attack and pluck times
//! (and the bank's delay time in beats), with the sample rate as an argument.
//!
//! Not ported: the rest of `Patch::build` (it needs the whole engine state).
//! See `PORTING.md`.

/// `milli` (Harmless.cpp): float32 0.001.
const MILLI: f64 = 0.001f32 as f64;

/// Round to float32 (the DLL's `f32(x)` marks).
fn f32v(x: f64) -> f64 {
    (x as f32) as f64
}

/// The knob value in 0…1 units: `X(i)` = float32 (p[i] · float32 (0.001)).
pub fn x_of(value: i32) -> f64 {
    f32v(value as f64 * MILLI)
}

/// Volume-envelope attack time in seconds (volume attack knob).
pub fn env_attack(value: i32, fs: f64) -> f64 {
    f32v(f32v(fs) * f32v((x_of(value) * 101.0f64.ln()).exp() - 1.0)) * 0.05
}

/// Volume-envelope decay time in seconds; −1 when the knob is 1000 or more (hold).
pub fn env_decay(value: i32, fs: f64) -> f64 {
    if value >= 1000 {
        -1.0
    } else {
        fs * (f32v((x_of(value) * 1001.0f64.ln()).exp() - 1.0) * 0.11995 + 0.05)
    }
}

/// Volume-envelope release time in seconds.
pub fn env_release(value: i32, fs: f64) -> f64 {
    fs * (f32v((x_of(value) * 101.0f64.ln()).exp() - 1.0) * 0.024900000000000002 + 0.01)
}

/// Filter-envelope attack coefficient (0 when the knob is 1000 or more).
pub fn filter_env_attack(value: i32, fs: f64) -> f64 {
    if value >= 1000 {
        0.0
    } else {
        f32v(1.0 / (fs * f32v((x_of(value) * 1001.0f64.ln()).exp() - 1.0) * 0.12 + 1.0))
    }
}

/// Filter-envelope decay coefficient, negative (0 when the knob is 1000 or more).
pub fn filter_env_decay(value: i32, fs: f64) -> f64 {
    if value >= 1000 {
        0.0
    } else {
        f32v(-1.0 / (fs * f32v((x_of(value) * 1001.0f64.ln()).exp() - 1.0) * 0.12 + 1.0))
    }
}

/// LFO attack coefficient.
pub fn lfo_attack(value: i32, fs: f64) -> f64 {
    f32v(1.0 / (fs * f32v((x_of(value) * 101.0f64.ln()).exp() - 1.0) * 0.05 + 1.0))
}

/// Pluck time in seconds; −1 when the knob is 1000 or more (off).
pub fn pluck_time(value: i32) -> f64 {
    if value >= 1000 {
        -1.0
    } else {
        f32v((x_of(value) * 1001.0f64.ln()).exp() - 1.0) * 0.11975
    }
}

/// Delay time in beats (the bank's comment: p95 / 192).
pub fn delay_beats(value: i32) -> f64 {
    value as f64 / 192.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(got: f64, want: f64) {
        assert!((got - want).abs() <= 1e-8 * want.abs().max(1.0), "{got} != {want}");
    }

    #[test]
    fn time_conversions_match_the_cpp() {
        // C++ Patch::build at 44.1 kHz, for knob values 0, 1, 250, 500, 750, 999, 1000, 1500
        let cases = [
            (0, 0.0, 2205.0, 441.0, 1.0, -1.0, 1.0, 0.0),
            (1, 10.1998604, 2241.67243, 446.07953, 0.0265338421, -0.0265338421, 0.0892868266, 0.000830187932),
            (250, 4785.18906, 26669.3434, 2824.02425, 4.08571141e-05, -4.08571141e-05, 0.000208934493, 0.553822052),
            (500, 19954.975, 164276.829, 10378.5775, 6.16749503e-06, -6.16749503e-06, 5.01103059e-05, 3.66897045),
            (750, 68045.55, 938294.342, 34327.6853, 1.06782784e-06, -1.06782784e-06, 1.46958218e-05, 21.1911234),
            (999, 219474.625, 5255546.13, 109739.367, 1.90275699e-07, -1.90275699e-07, 4.55631425e-06, 118.92476),
            (1000, 220500.0, -1.0, 110250.0, 0.0, 0.0, 4.53512666e-06, -1.0),
            (1500, 2235953.8, -1.0, 1113946.01, 0.0, 0.0, 4.47236232e-07, -1.0),
        ];
        for (v, att, dec, rel, fea, fed, lfo, plk) in cases {
            near(env_attack(v, 44100.0), att);
            near(env_decay(v, 44100.0), dec);
            near(env_release(v, 44100.0), rel);
            near(filter_env_attack(v, 44100.0), fea);
            near(filter_env_decay(v, 44100.0), fed);
            near(lfo_attack(v, 44100.0), lfo);
            near(pluck_time(v), plk);
        }
        near(env_attack(500, 48000.0), 21719.7);
        near(env_decay(500, 48000.0), 178804.712);
        near(env_release(500, 48000.0), 11296.4109);
        near(delay_beats(96), 0.5);
        near(delay_beats(144), 0.75);
        near(delay_beats(384), 2.0);
    }
}
