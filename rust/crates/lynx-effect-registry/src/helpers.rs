//! Pure-logic helpers and sub-namespaces ported from `src/core/Effects.h` and `src/core/Effects.cpp`.

use std::sync::atomic::{AtomicBool, Ordering};

/// The basic Filter's second stage at 24 dB/oct (C++ `filterSecondStageQ`).
///
/// `Q2 = 0.5 + x / (1 + x)` for `x = clamp((q - 0.5) / (q + 1.5), 0, 0.999)`.
pub fn filter_second_stage_q(q: f64) -> f64 {
    let x = ((q - 0.5) / (q + 1.5)).clamp(0.0, 0.999);
    0.5 + x / (1.0 + x)
}

static DECLARED_TAILS_FLAG: AtomicBool = AtomicBool::new(true);

/// Whether smart disable uses each built-in effect's declared tail instead of the fixed 1 s hold
/// (C++ `setDeclaredTails`).
pub fn set_declared_tails(on: bool) {
    DECLARED_TAILS_FLAG.store(on, Ordering::Relaxed);
}

/// Current declared-tails flag (C++ `declaredTails`).
pub fn declared_tails() -> bool {
    DECLARED_TAILS_FLAG.load(Ordering::Relaxed)
}

/// Samples for a biquad's free response to fall by `db` (C++ `biquadTailSamples`).
///
/// Returns `f64::INFINITY` for an unstable section (`radius >= 1.0`).
pub fn biquad_tail_samples(a1: f64, a2: f64, db: f64) -> f64 {
    let disc = a1 * a1 - 4.0 * a2;
    let radius = if disc < 0.0 {
        a2.max(0.0).sqrt()
    } else {
        let s = disc.sqrt();
        0.5 * (-a1 + s).abs().max((-a1 - s).abs())
    };
    if !(radius < 1.0) {
        return f64::INFINITY;
    }
    if radius < 1.0e-9 {
        return 4.0;
    }
    let tau = -1.0 / radius.ln();
    db / 8.685_889_638_065_035 * tau + 8.0 * tau + 4.0
}

fn format_g(x: f64, digits: usize) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    let exp = x.abs().log10().floor() as i32;
    if exp < -4 || exp >= digits as i32 {
        format!("{x:.prec$e}", prec = digits.saturating_sub(1))
    } else {
        let prec = (digits as i32 - 1 - exp).max(0) as usize;
        format!("{x:.prec$}")
    }
}

/// A parameter value as written to a file (C++ `savedEffectParamValue`): rounded to 4 decimals when
/// that reads back as the same `f32`, else the shortest decimal (6..=9 significant digits) that does.
pub fn saved_effect_param_value(v: f32) -> f64 {
    let rounded = ((v as f64) * 10000.0).round() / 10000.0;
    if (rounded as f32) == v {
        return rounded;
    }
    for digits in 6..=9 {
        let text = format_g(v as f64, digits);
        if let Ok(d) = text.parse::<f64>() {
            if (d as f32) == v {
                return d;
            }
        }
    }
    v as f64
}

/// FL's mode-0 pan law as a 2x2 matrix `(ll, rl, lr, rr)` where
/// `outL = ll*inL + rl*inR`, `outR = lr*inL + rr*inR` (C++ `flPanMatrix`).
pub fn fl_pan_matrix(pan: f64) -> (f32, f32, f32, f32) {
    let angle = (1.0 + pan) * std::f64::consts::PI / 4.0;
    let gl = std::f64::consts::SQRT_2 * angle.cos();
    let gr = std::f64::consts::SQRT_2 * angle.sin();
    let mut ll = gl as f32;
    let mut rr = gr as f32;
    let mut rl = 0.0f32;
    let mut lr = 0.0f32;
    if pan < 0.0 {
        let f = 1.0 - gr;
        ll = (gl * (1.0 - f / 2.0)) as f32;
        rl = (gl * f / 2.0) as f32;
    } else if pan > 0.0 {
        let f = 1.0 - gl;
        rr = (gr * (1.0 - f / 2.0)) as f32;
        lr = (gr * f / 2.0) as f32;
    }
    (ll, rl, lr, rr)
}

/// Decibels to linear gain (C++ `dbToGain`).
pub fn db_to_gain(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

/// Linear gain to decibels, floored at -180 dB (C++ `gainToDb`).
pub fn gain_to_db(g: f32) -> f32 {
    20.0 * g.max(1e-9).log10()
}

/// Cheap saturating tanh approximation (Padé), exact at ±1 beyond ±3 (C++ `fastTanh`).
pub fn fast_tanh(x: f32) -> f32 {
    if x > 3.0 {
        return 1.0;
    }
    if x < -3.0 {
        return -1.0;
    }
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// Sine of a phase in turns (0..1) via a refined parabola, error < 0.1% (C++ `sinTurns`).
pub fn sin_turns(phase: f64) -> f32 {
    let x = (if phase < 0.5 { phase } else { phase - 1.0 }) as f32 * 2.0;
    let y = 4.0 * x * (1.0 - x.abs());
    0.225 * (y * y.abs() - y) + y
}

/// 0..1 mapped to a logarithmic range `[lo, hi]` (C++ `logRange`).
pub fn log_range(v: f32, lo: f32, hi: f32) -> f32 {
    lo * (hi / lo).powf(v.clamp(0.0, 1.0))
}

/// Parameters to their real units, shared by the DSP and the UI text (C++ anonymous namespace in
/// `Effects.cpp`).
pub mod param_map {
    /// EQ gain: -18..+18 dB.
    pub fn eq_gain_db(v: f32) -> f32 {
        (v - 0.5) * 36.0
    }

    /// EQ mid frequency: 200..5000 Hz (log).
    pub fn eq_mid_hz(v: f32) -> f32 {
        super::log_range(v, 200.0, 5000.0)
    }

    pub fn comp_threshold_db(v: f32) -> f32 {
        -60.0 + v * 60.0
    }

    pub fn comp_ratio(v: f32) -> f32 {
        1.0 + v * 19.0
    }

    pub fn comp_attack_ms(v: f32) -> f32 {
        super::log_range(v, 0.1, 100.0)
    }

    pub fn comp_release_ms(v: f32) -> f32 {
        super::log_range(v, 10.0, 1000.0)
    }

    pub fn comp_makeup_db(v: f32) -> f32 {
        v * 24.0
    }

    /// Renaissance Compressor's ratio: 50 … 1 … 0.5 (log-linear; below 1 it expands).
    pub fn rc_ratio(v: f32) -> f32 {
        let x = v.clamp(0.0, 1.0) as f64;
        (if x <= 0.625 {
            (50.0f64.ln() * (1.0 - x / 0.625)).exp()
        } else {
            (0.5f64.ln() * (x - 0.625) / 0.375).exp()
        }) as f32
    }

    /// The inverse of [`rc_ratio`].
    pub fn rc_ratio_value(ratio: f64) -> f32 {
        let r = ratio.clamp(0.5, 50.0);
        (if r >= 1.0 {
            0.625 * (1.0 - r.ln() / 50.0f64.ln())
        } else {
            0.625 + 0.375 * r.ln() / 0.5f64.ln()
        }) as f32
    }

    pub fn rc_attack_ms(v: f32) -> f32 {
        super::log_range(v, 0.5, 500.0)
    }

    pub fn rc_release_ms(v: f32) -> f32 {
        super::log_range(v, 5.0, 5000.0)
    }

    pub fn rc_gain_db(v: f32) -> f32 {
        -30.0 + 60.0 * v.clamp(0.0, 1.0)
    }

    /// BPM-synced Delay divisions, in beats (quarter notes).
    pub const DELAY_DIVISIONS: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0];
    pub const DELAY_NAMES: [&str; 8] =
        ["1/16", "1/8", "1/8 dot.", "1/4", "1/4 dot.", "1/2", "1/2 dot.", "1 bar"];

    pub fn delay_index(v: f32) -> usize {
        ((v * DELAY_DIVISIONS.len() as f32) as i32)
            .clamp(0, DELAY_DIVISIONS.len() as i32 - 1) as usize
    }

    /// Reverb low cut: 20..3000 Hz (0 = off).
    pub fn reverb_low_cut_hz(v: f32) -> f32 {
        super::log_range(v, 20.0, 3000.0)
    }

    /// Reverb high cut: 500..22000 Hz (1 = off).
    pub fn reverb_high_cut_hz(v: f32) -> f32 {
        super::log_range(v, 500.0, 22000.0)
    }

    pub fn limiter_ceiling_db(v: f32) -> f32 {
        -12.0 + v * 12.0
    }

    pub fn limiter_gain_db(v: f32) -> f32 {
        v * 24.0
    }

    pub fn limiter_release_ms(v: f32) -> f32 {
        super::log_range(v, 10.0, 1000.0)
    }

    pub const FILTER_NAMES: [&str; 3] = ["Low-pass", "High-pass", "Band-pass"];

    /// Low-pass, high-pass or band-pass.
    pub fn filter_type(v: f32) -> usize {
        ((v * 3.0) as i32).clamp(0, 2) as usize
    }

    pub fn filter_hz(v: f32) -> f32 {
        super::log_range(v, 20.0, 20000.0)
    }

    pub fn filter_q(v: f32) -> f32 {
        super::log_range(v, 0.5, 12.0)
    }

    /// The appended Slope (round 190da): 0 = 12 dB/oct, 1 = 24.
    pub fn filter_steep(v: f32) -> bool {
        v >= 0.5
    }

    pub fn distortion_drive_db(v: f32) -> f32 {
        v * 36.0
    }

    pub fn distortion_tone_hz(v: f32) -> f32 {
        super::log_range(v, 800.0, 20000.0)
    }

    pub fn chorus_rate_hz(v: f32) -> f32 {
        super::log_range(v, 0.05, 5.0)
    }

    pub fn chorus_depth_ms(v: f32) -> f32 {
        v * 8.0
    }

    /// Utility gain: ±24 dB.
    pub fn utility_gain_db(v: f32) -> f32 {
        (v - 0.5) * 48.0
    }

    /// Utility stereo-matrix cell: -2..2 (0.75 = 1.0).
    pub fn utility_matrix(v: f32) -> f32 {
        v * 4.0 - 2.0
    }

    /// A declared tail in whole samples, or half of `INT_MAX` when it never decays.
    pub fn tail_of_samples(samples: f64) -> i32 {
        if samples < 1.0e9 {
            samples.ceil() as i32
        } else {
            i32::MAX / 2
        }
    }
}

/// Pitch Correction's port and range laws (`Effects.cpp` `namespace pcorr`).
pub mod pcorr {
    pub const MIDI_PORT_PARAM: usize = 42;
    pub const PORT_ROUTING_PARAM: usize = 43;

    pub const MIN_HZ: [f64; 6] = [220.0, 170.0, 110.0, 80.0, 55.0, 25.0];

    /// FL's raw MIDI port (0..1) as a port number, -1 for none.
    pub fn midi_port(v: f32) -> i32 {
        if v > 0.0 {
            ((v * 256.0) as i32 - 1).min(255)
        } else {
            -1
        }
    }

    /// The inverse of [`midi_port`], clamped to 0..1.
    pub fn midi_port_value(port: i32) -> f32 {
        if port < 0 {
            0.0
        } else {
            ((port as f32 + 1.5) / 256.0).min(1.0)
        }
    }

    /// Range index, 0..5.
    pub fn range(v: f32) -> usize {
        ((v * 5.0).round() as i32).clamp(0, 5) as usize
    }

    /// The lowest note of a range as A, ×8 = A 440 at v = 0.5.
    pub fn note_a(v: f32) -> f64 {
        55.0 * 2.0f64.powf((2.0 * v as f64 - 1.0) / 12.0)
    }
}

/// Volume gate: 32 steps per 4-beat bar, with attack/release smoothing (`Effects.cpp` `namespace gate`).
pub mod gate {
    pub const STEPS: usize = 32;
    pub const MIX_PARAM: usize = 32;
    pub const ATTACK_PARAM: usize = 33;
    pub const RELEASE_PARAM: usize = 34;

    pub fn attack_ms(v: f32) -> f64 {
        501.0f64.powf(v as f64) - 1.0
    }

    pub fn release_ms(v: f32) -> f64 {
        2.0 * (501.0f64.powf(v as f64) - 1.0)
    }
}

/// Real-time pitch shifter's parameter mapping (`Effects.cpp` `namespace pitch`).
pub mod pitch {
    /// Whole semitones, ±24.
    pub fn semitones(v: f32) -> f64 {
        ((v.clamp(0.0, 1.0) as f64 - 0.5) * 48.0).round()
    }

    /// Fine cents, ±100.
    pub fn cents(v: f32) -> f64 {
        (v.clamp(0.0, 1.0) as f64 - 0.5) * 200.0
    }

    /// Window length, 20..120 ms.
    pub fn window_ms(v: f32) -> f64 {
        20.0 + 100.0 * v.clamp(0.0, 1.0) as f64
    }
}

/// Frequency shifter: ±2 kHz on a quadratic curve around the centre (`Effects.cpp` `namespace fshift`).
pub mod fshift {
    pub fn hz(v: f32) -> f64 {
        let x = (v.clamp(0.0, 1.0) as f64 - 0.5) * 2.0;
        2000.0 * x * x.abs()
    }
}

/// Lo-fi: sample-and-hold length and quantisation levels (`Effects.cpp` `namespace lofi`).
pub mod lofi {
    pub fn hold_samples(v: f32) -> i32 {
        (128.0 * v * v * v) as i32 + 1
    }

    pub fn levels(v: f32) -> f64 {
        65536.0 / (2048.0 * v * v + 1.0) as f64
    }
}

/// Crossover band design (`Effects.cpp` `namespace xover`).
pub mod xover {
    /// Cutoff, 30 Hz .. 30 Hz · 2^9.0589 (~16 kHz).
    pub fn hz(v: f32) -> f64 {
        30.0 * 2.0f64.powf(9.0589 * v.clamp(0.0, 1.0) as f64)
    }

    /// Slope combo, 0..7.
    pub fn combo(v: f32) -> usize {
        ((v * 7.0).round() as i32).clamp(0, 7) as usize
    }

    pub const DB_PER_OCTAVE: [i32; 8] = [6, 12, 18, 24, 36, 48, 72, 96];

    /// One slope's biquad Qs, first-order flag and inverted high-pass flag.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Design {
        pub qs: Vec<f64>,
        pub first_order: bool,
        pub invert_high_pass: bool,
    }

    pub fn design(c: usize) -> Design {
        let (qs, first_order, invert_high_pass): (&[f64], bool, bool) = match c {
            0 => (&[], true, false),
            1 => (&[0.5], false, true),
            2 => (&[1.0], true, false),
            3 => (&[0.7071, 0.7071], false, false),
            4 => (&[0.5412, 1.3066, 0.7070], false, true),
            5 => (&[0.5412, 1.3066, 0.5412, 1.3066], false, false),
            6 => (&[0.5176, 0.7071, 1.9319, 0.5176, 0.7071, 1.9319], false, false),
            _ => (
                &[0.5098, 0.6013, 0.9000, 2.5629, 0.5098, 0.6013, 0.9000, 2.5629],
                false,
                false,
            ),
        };
        Design { qs: qs.to_vec(), first_order, invert_high_pass }
    }
}

/// Rhythmic envelope: up to 12 points (position, level, tension) per period (`Effects.cpp`
/// `namespace rhythm`).
pub mod rhythm {
    pub const MAX_POINTS: usize = 12;

    pub fn curve(x: f64, t: f64) -> f64 {
        if t.abs() < 1e-6 {
            return x;
        }
        let q = 1000001.0f64.powf(t.abs()) - 1.0;
        if t > 0.0 {
            1.0 - ((1.0 + q).powf(1.0 - x) - 1.0) / q
        } else {
            ((1.0 + q).powf(x) - 1.0) / q
        }
    }

    /// The envelope at `u` (0..1 in the period); 1.0 without points.
    pub fn value_at(p: &[f32], u: f64) -> f64 {
        let get = |i: usize| p.get(i).copied().unwrap_or(0.0) as f64;
        let count = (get(1) * MAX_POINTS as f64).round() as i32;
        let count = count.clamp(0, MAX_POINTS as i32);
        if count == 0 {
            return 1.0;
        }
        let (mut prev_x, mut prev_y) = (0.0, get(3));
        for k in 0..count as usize {
            let x = get(2 + 3 * k);
            let y = get(3 + 3 * k);
            if u < x {
                let f = if x > prev_x { (u - prev_x) / (x - prev_x) } else { 1.0 };
                return prev_y + (y - prev_y) * curve(f, 2.0 * get(4 + 3 * k) - 1.0);
            }
            prev_x = x;
            prev_y = y;
        }
        prev_y
    }
}

/// The rack chain mixer and Live's chain-volume taper (`src/core/Rack.h` / `Rack.cpp` `namespace rack`).
pub mod rack {
    pub const MIXER_VOLUME: usize = 0;
    pub const MIXER_PAN: usize = 1;
    pub const MIXER_SELECT: usize = 2;
    /// 0 dB on Live's chain volume taper.
    pub const UNITY_VOLUME: f32 = 0.85;

    const TAPER_T: [f32; 7] = [0.0, 0.143, 0.22, 0.282, 0.329, 0.36, 0.4];
    const TAPER_DB: [f32; 7] = [-70.0, -42.0, -32.0, -25.69, -22.0, -20.0, -18.0];

    /// Live's chain-volume taper: 0..1 -> linear gain (0 = silence) (`rack::volumeGain`).
    pub fn volume_gain(v: f32) -> f32 {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.0 {
            return 0.0;
        }
        let mut db = 0.0f32;
        if v >= 0.4 {
            db = 40.0 * (v - UNITY_VOLUME);
        } else {
            for i in 1..TAPER_T.len() {
                if v <= TAPER_T[i] {
                    let f = (v - TAPER_T[i - 1]) / (TAPER_T[i] - TAPER_T[i - 1]);
                    db = TAPER_DB[i - 1] + (TAPER_DB[i] - TAPER_DB[i - 1]) * f;
                    break;
                }
            }
        }
        10.0f32.powf(db / 20.0)
    }

    /// The inverse of [`volume_gain`] (`rack::volumeValue`).
    pub fn volume_value(gain: f32) -> f32 {
        if !(gain > 0.000_316_3) {
            // (Live's floor, -70 dB, is the bottom)
            return 0.0;
        }
        let db = 20.0 * gain.log10();
        if db >= -18.0 {
            return (UNITY_VOLUME + db / 40.0).clamp(0.0, 1.0);
        }
        for i in 1..TAPER_DB.len() {
            if db <= TAPER_DB[i] {
                return TAPER_T[i - 1]
                    + (TAPER_T[i] - TAPER_T[i - 1]) * (db - TAPER_DB[i - 1])
                        / (TAPER_DB[i] - TAPER_DB[i - 1]);
            }
        }
        0.4
    }

    /// The chain mixer's pan law: -1..1 -> left / right gains (`rack::panGains`).
    pub fn pan_gains(pan: f32) -> (f32, f32) {
        if pan.abs() < 1.0e-6 {
            return (1.0, 1.0);
        }
        let theta = (pan.clamp(-1.0, 1.0) + 1.0) * 0.785_398_16f32;
        (1.414_213_56 * theta.cos(), 1.414_213_56 * theta.sin())
    }
}

/// Auto-pan's "Rhythm" voicing parameter laws (`src/core/RhythmPan.h` / `RhythmPan.cpp` `namespace rhythmpan`).
pub mod rhythmpan {
    pub const MAX_STEPS: usize = 8;

    pub fn rate_hz(v: f32) -> f64 {
        0.01 * 1000.0f64.powf((v as f64).clamp(0.0, 1.0))
    }

    pub fn rate_value(hz: f64) -> f32 {
        ((hz.max(1e-6) / 0.01).log10() / 3.0).clamp(0.0, 1.0) as f32
    }

    /// 1/16 .. 64 beats (log2).
    pub fn beats(v: f32) -> f64 {
        2.0f64.powf(-4.0 + 10.0 * (v as f64).clamp(0.0, 1.0))
    }

    pub fn beats_value(b: f64) -> f32 {
        ((b.max(1e-6).log2() + 4.0) / 10.0).clamp(0.0, 1.0) as f32
    }
}

/// Gross Beat's raw FL parameter mapping (`src/core/GrossBeat.h` / `GrossBeat.cpp` `namespace grossbeat`).
pub mod grossbeat {
    pub const PARAM_COUNT: usize = 9;
    pub const SCRATCH_PARAM: usize = 8;
    pub const SLOTS_PER_KIND: usize = 36;

    pub const RAW_MIN: [i32; PARAM_COUNT] = [0, 0, 0, 0, 0, 0, -256, 0, 0];
    pub const RAW_MAX: [i32; PARAM_COUNT] = [35, 35, 256, 256, 10000, 10000, 256, 1, 65536];

    /// FL raw value -> LYNX's 0..1 parameter (the scratch/time-offset parameter is stored inverted).
    pub fn param_from_raw(index: i32, raw: i32) -> f32 {
        if !(0..PARAM_COUNT as i32).contains(&index) {
            return 0.0;
        }
        let (lo, hi) = (RAW_MIN[index as usize], RAW_MAX[index as usize]);
        let v = (raw.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32;
        if index as usize == SCRATCH_PARAM { 1.0 - v } else { v }
    }

    /// LYNX's 0..1 parameter -> FL raw value.
    pub fn raw_from_param(index: i32, value: f32) -> i32 {
        if !(0..PARAM_COUNT as i32).contains(&index) {
            return 0;
        }
        let (lo, hi) = (RAW_MIN[index as usize], RAW_MAX[index as usize]);
        let mut v = (value as f64).clamp(0.0, 1.0);
        if index as usize == SCRATCH_PARAM {
            v = 1.0 - v;
        }
        lo + (v * (hi - lo) as f64).round() as i32
    }
}

/// Fruity Squeeze: maximum of each raw control (`Effects.h` / `Effects.cpp` `squeezeMax`).
pub const SQUEEZE_MAX: [f32; 12] = [
    160.0, 128.0, 32768.0, 1.0, 4.0, 65536.0, 65536.0, 1.0, 3.0, 44100.0, 44100.0, 65536.0,
];

// Compressor hidden parameter indices from `Effects.h`.
pub const COMPRESSOR_REN_LAW: usize = 20;
pub const COMPRESSOR_VOX_LAW: usize = 21;
pub const COMPRESSOR_VOX_GATE: usize = 22;
pub const COMPRESSOR_VOX_GATE_RELEASE: usize = 23;
pub const COMPRESSOR_VOX_GAIN: usize = 24;

pub const COMPRESSOR_API_LAW: usize = 25;
pub const COMPRESSOR_API_THRESHOLD: usize = 26;
pub const COMPRESSOR_API_RATIO: usize = 27;
pub const COMPRESSOR_API_ATTACK: usize = 28;
pub const COMPRESSOR_API_RELEASE: usize = 29;
pub const COMPRESSOR_API_VAR: usize = 30;
pub const COMPRESSOR_API_KNEE: usize = 31;
pub const COMPRESSOR_API_THRUST: usize = 32;
pub const COMPRESSOR_API_FEEDBACK: usize = 33;
pub const COMPRESSOR_API_MANUAL: usize = 34;
pub const COMPRESSOR_API_MAKEUP: usize = 35;
pub const COMPRESSOR_API_DRY: usize = 36;
pub const COMPRESSOR_API_TRIM: usize = 37;
pub const COMPRESSOR_API_END: usize = 38;

pub const COMPRESSOR_RVOX_TYPE: usize = 38;

pub const COMPRESSOR_RCH_GATE: usize = 39;
pub const COMPRESSOR_RCH_GATE_THRESHOLD: usize = 40;
pub const COMPRESSOR_RCH_GATE_FLOOR: usize = 41;
pub const COMPRESSOR_RCH_GATE_RELEASE: usize = 42;
pub const COMPRESSOR_RCH_GATE_MODE: usize = 43;

pub const COMPRESSOR_CHANNEL_LAW: usize = 48;
pub const COMPRESSOR_CHANNEL_ROUTING: usize = 49;
pub const COMPRESSOR_CHANNEL_BAND0: usize = 50;

/// Auto-pan's rhythmic-panner parameter helpers (`Effects.h` / `Effects.cpp` `namespace autopan`).
pub mod autopan {
    pub const SOURCE: usize = 7;
    pub const RATE: usize = 8;
    pub const DIRECTION: usize = 9;
    pub const SMOOTHING: usize = 10;
    pub const STEPS_PARAM: usize = 11;
    pub const STEP_NOTE: usize = 12;
    pub const INPUT_GAIN: usize = 13;
    pub const OUTPUT_GAIN: usize = 14;
    pub const ANALOG_STAGE: usize = 15;
    pub const COUNT: usize = 16;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Source {
        Fl = 0,
        Lfo = 1,
        Steps = 2,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Direction {
        Both = 0,
        Right = 1,
        Left = 2,
    }

    pub fn source_of(v: f32) -> Source {
        match (v.clamp(0.0, 1.0) * 2.0).round() as i32 {
            0 => Source::Fl,
            1 => Source::Lfo,
            _ => Source::Steps,
        }
    }

    pub fn direction_of(v: f32) -> Direction {
        match (v.clamp(0.0, 1.0) * 2.0).round() as i32 {
            0 => Direction::Both,
            1 => Direction::Right,
            _ => Direction::Left,
        }
    }

    pub fn rate_hz(v: f32) -> f64 {
        0.01 * 1000.0f64.powf(v.clamp(0.0, 1.0) as f64)
    }

    pub fn rate_value(hz: f64) -> f32 {
        ((hz.max(1e-6) / 0.01).ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
    }

    pub fn step_count(v: f32) -> i32 {
        2 + ((v.clamp(0.0, 1.0) * 6.0).round() as i32).clamp(0, 6)
    }

    pub fn step_beats(v: f32) -> f64 {
        let shift = ((v.clamp(0.0, 1.0) * 5.0).round() as i32).clamp(0, 5);
        4.0 / (1 << shift) as f64
    }

    pub fn input_db(v: f32) -> f64 {
        -24.0 + 48.0 * (v.clamp(0.0, 1.0) as f64)
    }

    pub fn param_text(param: usize, v: f32) -> String {
        match param {
            SOURCE => match source_of(v) {
                Source::Fl => "FL LFO".to_string(),
                Source::Lfo => "LFO".to_string(),
                Source::Steps => "Rhythm steps".to_string(),
            },
            RATE => {
                let hz = rate_hz(v);
                if hz < 1.0 {
                    format!("{:.1} s", 1.0 / hz)
                } else {
                    format!("{hz:.2} Hz")
                }
            }
            DIRECTION => match direction_of(v) {
                Direction::Both => "Back and forth".to_string(),
                Direction::Right => "Left to right".to_string(),
                Direction::Left => "Right to left".to_string(),
            },
            SMOOTHING => format!("{:.0}%", 100.0 * v.clamp(0.0, 1.0) as f64),
            STEPS_PARAM => step_count(v).to_string(),
            STEP_NOTE => {
                const NAMES: [&str; 6] = ["1/1", "1/2", "1/4", "1/8", "1/16", "1/32"];
                let idx = ((v.clamp(0.0, 1.0) * 5.0).round() as usize).min(5);
                NAMES[idx].to_string()
            }
            INPUT_GAIN | OUTPUT_GAIN => format!("{:+.1} dB", input_db(v)),
            ANALOG_STAGE => if v >= 0.5 { "Analog" } else { "Digital" }.to_string(),
            _ => format!("{v:.2}"),
        }
    }
}

/// Fruity Vocoder parameter mapping (`Effects.cpp` `namespace vocoder`).
pub mod vocoder {
    use lynx_dsp_e::fruity_vocoder::{control_max, control_min};

    pub fn bands(v: f32) -> i32 {
        4 << ((v * 5.0).round() as i32).clamp(0, 5)
    }

    pub fn order(v: f32) -> i32 {
        1 + ((v * 2.0).round() as i32).clamp(0, 2)
    }

    /// The raw control a 0…1 knob stands for.
    pub fn raw(v: f32, control: i32) -> i32 {
        let lo = control_min(control);
        let hi = control_max(control);
        lo + (v.clamp(0.0, 1.0) * (hi - lo) as f32).round() as i32
    }

    /// `raw` for a parameter array: control `c` is parameter `4 + c`.
    pub fn raw_params(p: &[f32], control: i32) -> i32 {
        raw(p.get(4 + control as usize).copied().unwrap_or(0.0), control)
    }
}

/// 7-band parametric EQ parameter mapping & text helpers (`Effects.h` / `Effects.cpp` `namespace peq`).
pub mod peq {
    pub const BANDS: usize = 7;
    pub const OUTPUT_PARAM: usize = 28;
    pub const SLOPE_PARAM: usize = 29;
    pub const BAND_TYPES: usize = 8;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum BandType {
        Off = 0,
        Peak = 1,
        LowShelf = 2,
        HighShelf = 3,
        LowCut = 4,
        HighCut = 5,
        BandPass = 6,
        Notch = 7,
    }

    pub const fn param(band: usize, field: usize) -> usize {
        band * 4 + field
    }

    pub fn band_type(v: f32) -> BandType {
        match (v * (BAND_TYPES - 1) as f32).round().clamp(0.0, 7.0) as i32 {
            0 => BandType::Off,
            1 => BandType::Peak,
            2 => BandType::LowShelf,
            3 => BandType::HighShelf,
            4 => BandType::LowCut,
            5 => BandType::HighCut,
            6 => BandType::BandPass,
            _ => BandType::Notch,
        }
    }

    pub fn type_value(t: BandType) -> f32 {
        (t as i32) as f32 / (BAND_TYPES - 1) as f32
    }

    pub fn hz(v: f32) -> f64 {
        20.0 * 1000.0f64.powf((v as f64).clamp(0.0, 1.0))
    }

    pub fn hz_value(f: f64) -> f32 {
        ((f.max(1.0) / 20.0).ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
    }

    pub fn gain_db(v: f32) -> f64 {
        ((v as f64).clamp(0.0, 1.0) - 0.5) * 36.0
    }

    pub fn gain_value(db: f64) -> f32 {
        (db / 36.0 + 0.5).clamp(0.0, 1.0) as f32
    }

    pub fn q(v: f32) -> f64 {
        0.1 * 180.0f64.powf((v as f64).clamp(0.0, 1.0))
    }

    pub fn q_value(value: f64) -> f32 {
        ((value.max(0.01) / 0.1).ln() / 180.0f64.ln()).clamp(0.0, 1.0) as f32
    }

    pub fn slope_stages(v: f32) -> i32 {
        1 + (v.clamp(0.0, 1.0) * 3.0).round() as i32
    }

    pub fn slope_value(stages: i32) -> f32 {
        (stages.clamp(1, 4) - 1) as f32 / 3.0
    }

    pub fn type_name(t: BandType) -> &'static str {
        const NAMES: [&str; 8] = [
            "Off",
            "Peak",
            "Low shelf",
            "High shelf",
            "Low cut",
            "High cut",
            "Band-pass",
            "Notch",
        ];
        NAMES[t as usize]
    }

    // ParametricEqFl.h: lawParam = 36; 0 = LYNX, 0.5 = PEQ 2, 1.0 = PEQ 1.
    const PEQ_FL_LAW_PARAM: usize = 36;

    fn fl_law_kind(params: &[f32]) -> i32 {
        let p = params.get(PEQ_FL_LAW_PARAM).copied().unwrap_or(0.0);
        (p * 2.0).round() as i32
    }

    pub fn fl_law(params: &[f32]) -> bool {
        let k = fl_law_kind(params);
        k == 1 || k == 2
    }

    pub fn order_text(params: &[f32], band: usize) -> String {
        let v = params.get(SLOPE_PARAM + band).copied().unwrap_or(0.0);
        let k = fl_law_kind(params);
        if k != 1 && k != 2 {
            return format!("{} dB/oct", 12 * slope_stages(v));
        }
        if k == 2 {
            return "12 dB/oct".to_string();
        }
        const NAMES: [&str; 7] = [
            "Steep 8", "Steep 6", "Steep 4", "2", "Gentle 4", "Gentle 6", "Gentle 8",
        ];
        let idx = ((v * 6.0).round() as usize).min(6);
        NAMES[idx].to_string()
    }

    pub fn width_text(params: &[f32], band: usize) -> String {
        let v = params.get(param(band, 3)).copied().unwrap_or(0.0);
        if fl_law(params) {
            format!("BW {:.0}%", v as f64 * 100.0)
        } else {
            format!("Q {:.2}", q(v))
        }
    }

    pub fn solo_q(params: &[f32], band: usize) -> f64 {
        let b = band.min(BANDS - 1);
        let v = params.get(param(b, 3)).copied().unwrap_or(0.0);
        let mapped = if fl_law(params) { 1.0 - v } else { v };
        q(mapped).clamp(0.5, 18.0)
    }

    #[derive(Clone, Copy, Default)]
    struct BiquadCoeffs {
        b0: f64,
        b1: f64,
        b2: f64,
        a1: f64,
        a2: f64,
    }

    impl BiquadCoeffs {
        fn set(nb0: f64, nb1: f64, nb2: f64, a0: f64, na1: f64, na2: f64) -> Self {
            Self {
                b0: nb0 / a0,
                b1: nb1 / a0,
                b2: nb2 / a0,
                a1: na1 / a0,
                a2: na2 / a0,
            }
        }

        fn filter(sr: f64, kind: i32, hz: f64, q: f64) -> Self {
            let w = 2.0 * std::f64::consts::PI * hz.min(sr * 0.45) / sr;
            let cw = w.cos();
            let alpha = w.sin() / (2.0 * q);
            if kind == 0 {
                Self::set(
                    (1.0 - cw) / 2.0,
                    1.0 - cw,
                    (1.0 - cw) / 2.0,
                    1.0 + alpha,
                    -2.0 * cw,
                    1.0 - alpha,
                )
            } else if kind == 1 {
                Self::set(
                    (1.0 + cw) / 2.0,
                    -(1.0 + cw),
                    (1.0 + cw) / 2.0,
                    1.0 + alpha,
                    -2.0 * cw,
                    1.0 - alpha,
                )
            } else {
                Self::set(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cw, 1.0 - alpha)
            }
        }

        fn peaking(sr: f64, hz: f64, q: f64, db: f64) -> Self {
            let a = 10.0f64.powf(db / 40.0);
            let w = 2.0 * std::f64::consts::PI * hz / sr;
            let alpha = w.sin() / (2.0 * q);
            Self::set(
                1.0 + alpha * a,
                -2.0 * w.cos(),
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * w.cos(),
                1.0 - alpha / a,
            )
        }

        fn shelf(sr: f64, hz: f64, db: f64, high: bool, slope: f64) -> Self {
            let a = 10.0f64.powf(db / 40.0);
            let w = 2.0 * std::f64::consts::PI * hz / sr;
            let cw = w.cos();
            let alpha =
                w.sin() / 2.0 * ((a + 1.0 / a) * (1.0 / slope - 1.0) + 2.0).max(0.01).sqrt();
            let sq = 2.0 * a.sqrt() * alpha;
            if high {
                Self::set(
                    a * ((a + 1.0) + (a - 1.0) * cw + sq),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cw),
                    a * ((a + 1.0) + (a - 1.0) * cw - sq),
                    (a + 1.0) - (a - 1.0) * cw + sq,
                    2.0 * ((a - 1.0) - (a + 1.0) * cw),
                    (a + 1.0) - (a - 1.0) * cw - sq,
                )
            } else {
                Self::set(
                    a * ((a + 1.0) - (a - 1.0) * cw + sq),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cw),
                    a * ((a + 1.0) - (a - 1.0) * cw - sq),
                    (a + 1.0) + (a - 1.0) * cw + sq,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cw),
                    (a + 1.0) + (a - 1.0) * cw - sq,
                )
            }
        }
    }

    const BUTTERWORTH_Q: [[f64; 4]; 4] = [
        [0.70710678, 0.0, 0.0, 0.0],
        [0.54119610, 1.30656296, 0.0, 0.0],
        [0.51763809, 0.70710678, 1.93185165, 0.0],
        [0.50979558, 0.60134489, 0.89997622, 2.56291545],
    ];

    fn band_stages(params: &[f32], band: usize, sr: f64, out: &mut [BiquadCoeffs; 4]) -> usize {
        let get = |idx: usize| params.get(idx).copied().unwrap_or(0.0);
        let t = band_type(get(param(band, 0)));
        let f = hz(get(param(band, 1))).min(sr * 0.45);
        let db = gain_db(get(param(band, 2)));
        let qv = q(get(param(band, 3)));
        match t {
            BandType::Off => 0,
            BandType::Peak => {
                if db.abs() < 0.01 {
                    return 0;
                }
                out[0] = BiquadCoeffs::peaking(sr, f, qv, db);
                1
            }
            BandType::LowShelf | BandType::HighShelf => {
                if db.abs() < 0.01 {
                    return 0;
                }
                out[0] = BiquadCoeffs::shelf(
                    sr,
                    f,
                    db,
                    t == BandType::HighShelf,
                    qv.clamp(0.1, 4.0),
                );
                1
            }
            BandType::LowCut | BandType::HighCut => {
                let stages = slope_stages(get(SLOPE_PARAM + band)) as usize;
                let qs = &BUTTERWORTH_Q[stages - 1];
                let kind = if t == BandType::LowCut { 1 } else { 0 };
                for s in 0..stages {
                    let stage_q = if stages == 1 {
                        qv
                    } else {
                        qs[s] * qv / 0.70710678
                    };
                    out[s] = BiquadCoeffs::filter(sr, kind, f, stage_q);
                }
                stages
            }
            BandType::BandPass => {
                out[0] = BiquadCoeffs::filter(sr, 2, f, qv);
                1
            }
            BandType::Notch => {
                let w = 2.0 * std::f64::consts::PI * f / sr;
                let alpha = w.sin() / (2.0 * qv);
                let cw = w.cos();
                out[0] = BiquadCoeffs::set(
                    1.0,
                    -2.0 * cw,
                    1.0,
                    1.0 + alpha,
                    -2.0 * cw,
                    1.0 - alpha,
                );
                1
            }
        }
    }

    /// Magnitude response of the LYNX-law 7-band parametric EQ in dB (`Effects.cpp` `peq::responseDb`).
    pub fn response_db_lynx(params: &[f32], sr: f64, f: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * f.clamp(1.0, sr * 0.499) / sr;
        let (z1_im, z1_re) = (-w).sin_cos();
        let (z2_im, z2_re) = (-2.0 * w).sin_cos();
        let mut total = gain_db(params.get(OUTPUT_PARAM).copied().unwrap_or(0.5));
        for b in 0..BANDS {
            let mut st = [BiquadCoeffs::default(); 4];
            let count = band_stages(params, b, sr, &mut st);
            for c in &st[..count] {
                let num_re = c.b0 + c.b1 * z1_re + c.b2 * z2_re;
                let num_im = c.b1 * z1_im + c.b2 * z2_im;
                let den_re = 1.0 + c.a1 * z1_re + c.a2 * z2_re;
                let den_im = c.a1 * z1_im + c.a2 * z2_im;
                let mag = num_re.hypot(num_im) / den_re.hypot(den_im);
                if mag.is_finite() {
                    total += 20.0 * mag.max(1.0e-9).log10();
                }
            }
        }
        total
    }

    /// Magnitude response in dB for LYNX-law EQ slots (`None` when `fl_law(params)` is true, as
    /// `peqfl::responseDb` lives in `lynx-dsp`).
    pub fn response_db(params: &[f32], sr: f64, f: f64) -> Option<f64> {
        (!fl_law(params)).then(|| response_db_lynx(params, sr, f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::MAX_EFFECT_PARAMS;

    #[test]
    fn filter_second_stage_q_cpp_cases() {
        // tests/AlsDevices190cfTests.inc:166
        assert!((filter_second_stage_q(0.5) - 0.5).abs() < 1e-9);
        assert!((filter_second_stage_q(2.5) - (0.5 + 0.5 / 1.5)).abs() < 1e-9);
    }

    #[test]
    fn declared_tails_toggle() {
        let prev = declared_tails();
        set_declared_tails(false);
        assert!(!declared_tails());
        set_declared_tails(true);
        assert!(declared_tails());
        set_declared_tails(prev);
    }

    #[test]
    fn biquad_tail_samples_cases() {
        // Zero poles -> 4.0 samples.
        assert_eq!(biquad_tail_samples(0.0, 0.0, 60.0), 4.0);
        // Unstable poles (radius >= 1.0) -> infinity.
        assert!(biquad_tail_samples(-2.0, 1.0, 60.0).is_infinite());
        assert!(biquad_tail_samples(0.0, 1.2, 60.0).is_infinite());
        // Stable complex poles (radius = 0.5): tau = -1 / ln(0.5)
        let expected_tau = -1.0 / 0.5f64.ln();
        let expected = 60.0 / 8.685_889_638_065_035 * expected_tau + 8.0 * expected_tau + 4.0;
        assert!((biquad_tail_samples(0.0, 0.25, 60.0) - expected).abs() < 1e-12);
        // Stable real poles (a1 = -0.5, a2 = 0 -> radius = 0.5)
        assert!((biquad_tail_samples(-0.5, 0.0, 60.0) - expected).abs() < 1e-12);
    }

    #[test]
    fn saved_effect_param_value_round_trip() {
        // tests/Issues171aTests.inc:82-88
        for raw in (0..=65536).step_by(7) {
            let v = (raw as f64 / 65536.0) as f32;
            assert_eq!(saved_effect_param_value(v) as f32, v, "raw={raw}");
        }
        assert_eq!(saved_effect_param_value(0.25), 0.25);
        assert_eq!(saved_effect_param_value(0.5), 0.5);
        assert_eq!(saved_effect_param_value(0.0), 0.0);
    }

    #[test]
    fn fl_pan_matrix_matches_love_philter_dll() {
        // tests/tests.cpp:8968-8981 (values printed by Love Philter pan routine for vol 0.8)
        let rows: [(f64, f64, f64, f64, f64); 5] = [
            (-1.5, 0.239782482, -0.432956904, 0.805467963, 0.0),
            (-0.5, 0.805467963, 0.432956904, 0.239782482, 0.0),
            (0.0, 0.8, 0.8, 0.0, 0.0),
            (0.75, 0.220719516, 0.707889318, 0.0, 0.401742548),
            (1.0, 0.0, 0.565685451, 0.0, 0.565685451),
        ];
        for (pan, exp_ll, exp_rr, exp_rl, exp_lr) in rows {
            let (ll, rl, lr, rr) = fl_pan_matrix(pan);
            assert!((0.8 * ll as f64 - exp_ll).abs() < 1e-6, "pan={pan} ll");
            assert!((0.8 * rr as f64 - exp_rr).abs() < 1e-6, "pan={pan} rr");
            assert!((0.8 * rl as f64 - exp_rl).abs() < 1e-6, "pan={pan} rl");
            assert!((0.8 * lr as f64 - exp_lr).abs() < 1e-6, "pan={pan} lr");
        }
    }

    #[test]
    fn autopan_helpers_and_text() {
        use autopan::*;
        assert_eq!(source_of(0.0), Source::Fl);
        assert_eq!(source_of(0.5), Source::Lfo);
        assert_eq!(source_of(1.0), Source::Steps);
        assert_eq!(direction_of(0.0), Direction::Both);
        assert_eq!(direction_of(0.5), Direction::Right);
        assert_eq!(direction_of(1.0), Direction::Left);
        // tests/AlsDevices190cfTests.inc:503
        let v2hz = rate_value(2.0);
        assert!((rate_hz(v2hz) - 2.0).abs() < 1e-3);
        assert_eq!(step_count(0.0), 2);
        assert_eq!(step_count(1.0), 8);
        assert_eq!(step_beats(0.0), 4.0);
        assert_eq!(step_beats(1.0), 0.125);
        assert_eq!(input_db(0.0), -24.0);
        assert_eq!(input_db(0.5), 0.0);
        assert_eq!(input_db(1.0), 24.0);
        assert_eq!(param_text(SOURCE, 0.0), "FL LFO");
        assert_eq!(param_text(RATE, v2hz), "2.00 Hz");
        assert_eq!(param_text(RATE, 0.0), "100.0 s");
        assert_eq!(param_text(DIRECTION, 0.5), "Left to right");
        assert_eq!(param_text(SMOOTHING, 0.25), "25%");
        assert_eq!(param_text(STEPS_PARAM, 0.5), "5");
        assert_eq!(param_text(STEP_NOTE, 0.4), "1/4");
        assert_eq!(param_text(INPUT_GAIN, 0.5), "+0.0 dB");
        assert_eq!(param_text(ANALOG_STAGE, 0.0), "Digital");
        assert_eq!(param_text(ANALOG_STAGE, 1.0), "Analog");
    }

    #[test]
    fn peq_param_helpers() {
        use peq::*;
        // tests/tests.cpp:4488-4490
        assert!((hz(hz_value(440.0)) - 440.0).abs() < 0.5);
        assert!((q(q_value(2.5)) - 2.5).abs() < 0.01);
        assert_eq!(band_type(type_value(BandType::Notch)), BandType::Notch);
        assert!((gain_db(gain_value(-12.0)) - (-12.0)).abs() < 1e-4);
        assert_eq!(slope_stages(slope_value(3)), 3);
        assert_eq!(type_name(BandType::LowCut), "Low cut");

        let mut params = [0.0f32; MAX_EFFECT_PARAMS];
        assert!(!fl_law(&params));
        assert_eq!(order_text(&params, 0), "12 dB/oct");
        params[SLOPE_PARAM] = 1.0;
        assert_eq!(order_text(&params, 0), "48 dB/oct");

        // PEQ 2 law (lawParam = 36 -> 0.5)
        params[36] = 0.5;
        params[SLOPE_PARAM] = 0.0;
        assert!(fl_law(&params));
        assert_eq!(order_text(&params, 0), "Steep 8");
        params[param(0, 3)] = 0.5;
        assert_eq!(width_text(&params, 0), "BW 50%");

        // PEQ 1 law (lawParam = 36 -> 1.0)
        params[36] = 1.0;
        assert!(fl_law(&params));
        assert_eq!(order_text(&params, 0), "12 dB/oct");
    }

    #[test]
    fn peq_response_db_lynx_cpp_cases() {
        use peq::*;
        use crate::{make_effect_slot};
        use lynx_core::song::mixer::EffectKind;

        // tests/tests.cpp:4462-4486
        let mut slot = make_effect_slot(EffectKind::ParametricEq);
        assert!(response_db(&slot.params, 48000.0, 1000.0).unwrap().abs() < 0.01);

        // +12 dB peak at 1 kHz on band 4 (index 3)
        slot.params[param(3, 1)] = hz_value(1000.0);
        slot.params[param(3, 2)] = gain_value(12.0);
        assert!((response_db_lynx(&slot.params, 48000.0, 1000.0) - 12.0).abs() < 0.2);
        assert!(response_db_lynx(&slot.params, 48000.0, 100.0).abs() < 1.0);

        // Low cut at 48 dB/oct at 200 Hz (Butterworth)
        let mut cut = make_effect_slot(EffectKind::ParametricEq);
        cut.params[param(0, 0)] = type_value(BandType::LowCut);
        cut.params[param(0, 1)] = hz_value(200.0);
        cut.params[param(0, 3)] = q_value(0.70710678);
        cut.params[SLOPE_PARAM] = 1.0;
        assert!(response_db_lynx(&cut.params, 48000.0, 50.0) < -80.0);
        assert!((response_db_lynx(&cut.params, 48000.0, 200.0) + 3.0).abs() < 0.5);
        assert!(response_db_lynx(&cut.params, 48000.0, 2000.0).abs() < 0.1);

        // tests/CrashFuzzTests111.inc:88-98 (high-gain shelf with steep Q never produces NaN)
        for band_t in [BandType::LowShelf, BandType::HighShelf] {
            for db in [-18.0, 18.0] {
                for q_knob in [0.6f32, 0.8, 1.0] {
                    let mut p = make_effect_slot(EffectKind::ParametricEq).params;
                    p[param(0, 0)] = type_value(band_t);
                    p[param(0, 2)] = gain_value(db);
                    p[param(0, 3)] = q_knob;
                    for freq in [20.0, 1000.0, 20000.0] {
                        assert!(response_db_lynx(&p, 48000.0, freq).is_finite());
                    }
                }
            }
        }

        // FL-law slot returns None from response_db
        slot.params[36] = 0.5;
        assert_eq!(response_db(&slot.params, 48000.0, 1000.0), None);
        // solo_q: FL's bandwidth grows with the value, so its Q is 1 - v; LYNX uses v.
        let mut qp = [0.0f32; MAX_EFFECT_PARAMS];
        qp[36] = 0.5; // FL law
        qp[param(0, 3)] = 0.0;
        assert_eq!(solo_q(&qp, 0), 18.0);
        qp[param(0, 3)] = 1.0;
        assert_eq!(solo_q(&qp, 0), 0.5); // clamp floor
        qp[36] = 0.0; // LYNX law
        qp[param(0, 3)] = 0.0;
        assert_eq!(solo_q(&qp, 0), 0.5);
        qp[param(0, 3)] = 1.0;
        assert_eq!(solo_q(&qp, 0), 18.0);
        // The band is clamped to the last one.
        assert_eq!(solo_q(&qp, 99), solo_q(&qp, 6));
    }

    #[test]
    fn shared_param_mapping_laws() {
        use param_map::*;
        // Exact endpoints and centres of Effects.cpp's mapping helpers.
        assert_eq!(eq_gain_db(0.0), -18.0);
        assert_eq!(eq_gain_db(0.5), 0.0);
        assert_eq!(eq_gain_db(1.0), 18.0);
        assert!((eq_mid_hz(0.0) - 200.0).abs() < 1e-3);
        assert!((eq_mid_hz(1.0) - 5000.0).abs() < 1e-2);
        assert_eq!(comp_threshold_db(0.0), -60.0);
        assert_eq!(comp_threshold_db(1.0), 0.0);
        assert_eq!(comp_ratio(0.0), 1.0);
        assert_eq!(comp_ratio(1.0), 20.0);
        assert_eq!(comp_makeup_db(1.0), 24.0);
        assert!((comp_attack_ms(0.0) - 0.1).abs() < 1e-5);
        assert!((comp_release_ms(1.0) - 1000.0).abs() < 1e-2);
        assert_eq!(utility_gain_db(0.0), -24.0);
        assert_eq!(utility_gain_db(1.0), 24.0);
        assert_eq!(utility_matrix(0.0), -2.0);
        assert_eq!(utility_matrix(0.75), 1.0);
        assert_eq!(utility_matrix(1.0), 2.0);
        // Log range is monotone and clamps its input.
        assert!((log_range(0.5, 0.1, 100.0) - 10.0f32.sqrt()).abs() < 1e-5);
        assert_eq!(log_range(-1.0, 20.0, 20000.0), 20.0);
        assert_eq!(log_range(2.0, 20.0, 20000.0), 20000.0);
        // The Renaissance ratio's three anchors and its inverse.
        assert!((rc_ratio(0.0) - 50.0).abs() < 1e-4);
        assert!((rc_ratio(0.625) - 1.0).abs() < 1e-5);
        assert!((rc_ratio(1.0) - 0.5).abs() < 1e-5);
        for r in [0.5, 1.0, 2.0, 4.0, 10.0, 50.0] {
            assert!((rc_ratio(rc_ratio_value(r)) - r as f32).abs() < 1e-3, "ratio {r}");
        }
        assert_eq!(rc_gain_db(0.0), -30.0);
        assert_eq!(rc_gain_db(1.0), 30.0);
        // Delay divisions and their names are aligned.
        assert_eq!(DELAY_DIVISIONS.len(), DELAY_NAMES.len());
        assert_eq!(DELAY_NAMES[delay_index(0.0)], "1/16");
        assert_eq!(DELAY_NAMES[delay_index(1.0)], "1 bar");
        assert_eq!(delay_index(-1.0), 0);
        assert_eq!(delay_index(0.99), 7);
        // Filter type boundaries: floor(v * 3), clamped.
        assert_eq!(filter_type(0.0), 0);
        assert_eq!(filter_type(0.34), 1);
        assert_eq!(filter_type(1.0), 2);
        assert_eq!(FILTER_NAMES[filter_type(0.5)], "High-pass");
        assert!(!filter_steep(0.49));
        assert!(filter_steep(0.5));
        // The remaining laws at their endpoints.
        assert!((reverb_low_cut_hz(0.0) - 20.0).abs() < 1e-5);
        assert!((reverb_high_cut_hz(1.0) - 22000.0).abs() < 1e-2);
        assert_eq!(limiter_ceiling_db(0.0), -12.0);
        assert_eq!(limiter_ceiling_db(1.0), 0.0);
        assert_eq!(limiter_gain_db(1.0), 24.0);
        assert_eq!(distortion_drive_db(1.0), 36.0);
        assert_eq!(chorus_depth_ms(1.0), 8.0);
        assert_eq!(tail_of_samples(1.2), 2);
        assert_eq!(tail_of_samples(1.0e9), i32::MAX / 2);
    }

    fn check_f32_table(name: &str, f: impl Fn(f32) -> f32, rows: &[(f32, f32)]) {
        for &(v, expected) in rows {
            let got = f(v);
            let tol = 1e-5 * expected.abs().max(1.0);
            assert!((got - expected).abs() <= tol, "{name}({v}) = {got}, want {expected}");
        }
    }

    fn check_f64_table(name: &str, f: impl Fn(f32) -> f64, rows: &[(f32, f64)]) {
        for &(v, expected) in rows {
            let got = f(v);
            let tol = 1e-9 * expected.abs().max(1.0);
            assert!((got - expected).abs() <= tol, "{name}({v}) = {got}, want {expected}");
        }
    }

    #[test]
    fn mapping_law_parity_tables() {
        use param_map::*;
        // Values printed by a C++ oracle compiled from the exact Effects.cpp expressions.
        // v = 0, 0.25, 0.5, 0.75, 1 unless noted.
        check_f32_table("eq_gain_db", eq_gain_db, &[
            (0.0, -18.0), (0.25, -9.0), (0.5, 0.0), (0.75, 9.0), (1.0, 18.0),
        ]);
        check_f32_table("eq_mid_hz", eq_mid_hz, &[
            (0.0, 200.0), (0.25, 447.213593), (0.5, 1000.0), (0.75, 2236.06787), (1.0, 5000.0),
        ]);
        check_f32_table("comp_threshold_db", comp_threshold_db, &[
            (0.0, -60.0), (0.25, -45.0), (0.5, -30.0), (0.75, -15.0), (1.0, 0.0),
        ]);
        check_f32_table("comp_ratio", comp_ratio, &[
            (0.0, 1.0), (0.25, 5.75), (0.5, 10.5), (0.75, 15.25), (1.0, 20.0),
        ]);
        check_f32_table("comp_attack_ms", comp_attack_ms, &[
            (0.0, 0.100000001), (0.25, 0.562341332), (0.5, 3.1622777), (0.75, 17.782795), (1.0, 100.0),
        ]);
        check_f32_table("comp_release_ms", comp_release_ms, &[
            (0.0, 10.0), (0.25, 31.622776), (0.5, 100.0), (0.75, 316.227753), (1.0, 1000.0),
        ]);
        check_f32_table("comp_makeup_db", comp_makeup_db, &[
            (0.0, 0.0), (0.25, 6.0), (0.5, 12.0), (0.75, 18.0), (1.0, 24.0),
        ]);
        check_f32_table("rc_ratio", rc_ratio, &[
            (0.0, 50.0), (0.25, 10.4563951), (0.5, 2.18672419), (0.625, 1.0), (0.75, 0.793700516), (1.0, 0.5),
        ]);
        // Clamps outside 0..1.
        assert_eq!(rc_ratio(-1.0), 50.0);
        assert_eq!(rc_ratio(2.0), 0.5);
        check_f32_table("rc_attack_ms", rc_attack_ms, &[
            (0.0, 0.5), (0.25, 2.81170654), (0.5, 15.811388), (0.75, 88.9139709), (1.0, 500.0),
        ]);
        check_f32_table("rc_release_ms", rc_release_ms, &[
            (0.0, 5.0), (0.25, 28.1170654), (0.5, 158.113876), (0.75, 889.139709), (1.0, 5000.0),
        ]);
        check_f32_table("rc_gain_db", rc_gain_db, &[
            (0.0, -30.0), (0.25, -15.0), (0.5, 0.0), (0.75, 15.0), (1.0, 30.0),
        ]);
        assert_eq!(rc_gain_db(-1.0), -30.0);
        assert_eq!(rc_gain_db(2.0), 30.0);
        // The ratio inverse at the oracle's points.
        for (ratio, expected) in [
            (0.5, 1.0f32),
            (0.75, 0.780639052),
            (1.0, 0.625),
            (2.0, 0.514260113),
            (4.0, 0.403520226),
            (10.0, 0.257130057),
            (20.0, 0.14639017),
            (50.0, 0.0),
        ] {
            let got = rc_ratio_value(ratio);
            assert!((got - expected).abs() < 1e-6, "rc_ratio_value({ratio}) = {got}");
        }
        // Inverse round-trip over the whole knob.
        for i in 0..=100 {
            let v = i as f32 / 100.0;
            let back = rc_ratio_value(rc_ratio(v) as f64);
            assert!((back - v).abs() < 1e-4, "rc ratio round-trip at {v}: {back}");
        }
        for &(v, expected) in &[(0.0, 0usize), (0.25, 2), (0.5, 4), (0.75, 6), (1.0, 7)] {
            assert_eq!(delay_index(v), expected, "delay_index({v})");
        }
        assert_eq!(delay_index(-1.0), 0);
        assert_eq!(delay_index(2.0), 7);
        check_f32_table("reverb_low_cut_hz", reverb_low_cut_hz, &[
            (0.0, 20.0), (0.25, 69.9927063), (0.5, 244.948975), (0.75, 857.232117), (1.0, 3000.0),
        ]);
        check_f32_table("reverb_high_cut_hz", reverb_high_cut_hz, &[
            (0.0, 500.0), (0.25, 1287.75476), (0.5, 3316.625), (0.75, 8541.99902), (1.0, 22000.0),
        ]);
        check_f32_table("limiter_ceiling_db", limiter_ceiling_db, &[
            (0.0, -12.0), (0.25, -9.0), (0.5, -6.0), (0.75, -3.0), (1.0, 0.0),
        ]);
        check_f32_table("limiter_gain_db", limiter_gain_db, &[
            (0.0, 0.0), (0.25, 6.0), (0.5, 12.0), (0.75, 18.0), (1.0, 24.0),
        ]);
        check_f32_table("limiter_release_ms", limiter_release_ms, &[
            (0.0, 10.0), (0.25, 31.622776), (0.5, 100.0), (0.75, 316.227753), (1.0, 1000.0),
        ]);
        for &(v, expected) in &[(0.0, 0usize), (0.25, 0), (0.5, 1), (0.75, 2), (1.0, 2)] {
            assert_eq!(filter_type(v), expected, "filter_type({v})");
        }
        // Floor boundaries of int(v * 3).
        assert_eq!(filter_type(0.3333), 0);
        assert_eq!(filter_type(0.3334), 1);
        assert_eq!(filter_type(0.6666), 1);
        assert_eq!(filter_type(0.6667), 2);
        assert_eq!(filter_type(-1.0), 0);
        assert_eq!(filter_type(2.0), 2);
        check_f32_table("filter_hz", filter_hz, &[
            (0.0, 20.0), (0.25, 112.468262), (0.5, 632.455505), (0.75, 3556.55884), (1.0, 20000.0),
        ]);
        check_f32_table("filter_q", filter_q, &[
            (0.0, 0.5), (0.25, 1.10668194), (0.5, 2.44948983), (0.75, 5.42161179), (1.0, 12.0),
        ]);
        assert!(!filter_steep(0.4999));
        assert!(filter_steep(0.5));
        check_f32_table("distortion_drive_db", distortion_drive_db, &[
            (0.0, 0.0), (0.25, 9.0), (0.5, 18.0), (0.75, 27.0), (1.0, 36.0),
        ]);
        check_f32_table("distortion_tone_hz", distortion_tone_hz, &[
            (0.0, 800.0), (0.25, 1788.85437), (0.5, 4000.0), (0.75, 8944.27148), (1.0, 20000.0),
        ]);
        check_f32_table("chorus_rate_hz", chorus_rate_hz, &[
            (0.0, 0.0500000007), (0.25, 0.158113882), (0.5, 0.5), (0.75, 1.58113885), (1.0, 5.0),
        ]);
        check_f32_table("chorus_depth_ms", chorus_depth_ms, &[
            (0.0, 0.0), (0.25, 2.0), (0.5, 4.0), (0.75, 6.0), (1.0, 8.0),
        ]);
        check_f32_table("utility_gain_db", utility_gain_db, &[
            (0.0, -24.0), (0.25, -12.0), (0.5, 0.0), (0.75, 12.0), (1.0, 24.0),
        ]);
        check_f32_table("utility_matrix", utility_matrix, &[
            (0.0, -2.0), (0.25, -1.0), (0.5, 0.0), (0.75, 1.0), (1.0, 2.0),
        ]);
        // Log range: exact endpoints, geometric midpoint, clamps both sides.
        check_f32_table("log_range", |v| log_range(v, 20.0, 20000.0), &[
            (0.0, 20.0), (0.5, 632.455505), (1.0, 20000.0), (-1.0, 20.0), (2.0, 20000.0),
        ]);

        // xover: f64 cutoff and the rounded slope combo.
        check_f64_table("xover_hz", xover::hz, &[
            (0.0, 30.0), (0.25, 144.168842512), (0.5, 692.821838371), (0.75, 3329.44408349),
            (1.0, 16000.0699908),
        ]);
        assert_eq!(xover::hz(-1.0), 30.0);
        assert_eq!(xover::hz(2.0), xover::hz(1.0));
        for &(v, expected) in &[(0.0, 0usize), (0.25, 2), (0.5, 4), (0.625, 4), (0.75, 5), (0.875, 6), (1.0, 7)] {
            assert_eq!(xover::combo(v), expected, "xover::combo({v})");
        }

        // pcorr: port, range and note.
        for &(v, expected) in &[(0.0, -1i32), (0.25, 63), (0.5, 127), (0.75, 191), (1.0, 255)] {
            assert_eq!(pcorr::midi_port(v), expected, "pcorr::midi_port({v})");
        }
        assert_eq!(pcorr::midi_port(-1.0), -1);
        assert_eq!(pcorr::midi_port_value(0), 1.5 / 256.0);
        assert_eq!(pcorr::midi_port_value(255), 1.0);
        assert_eq!(pcorr::midi_port_value(-1), 0.0);
        for port in 0..=255 {
            assert_eq!(pcorr::midi_port(pcorr::midi_port_value(port)), port, "port {port}");
        }
        for &(v, expected) in &[(0.0, 0usize), (0.25, 1), (0.5, 3), (0.75, 4), (1.0, 5)] {
            assert_eq!(pcorr::range(v), expected, "pcorr::range({v})");
        }
        assert_eq!(pcorr::range(-1.0), 0);
        assert_eq!(pcorr::range(2.0), 5);
        check_f64_table("pcorr_note_a", pcorr::note_a, &[
            (0.0, 51.9130871975), (0.25, 53.4342567634), (0.5, 55.0), (0.75, 56.6116230154),
            (1.0, 58.2704701898),
        ]);

        // rhythm::curve at the oracle's grid.
        for (t, expected) in [
            (-1.0, [0.0, 3.06227845074e-05, 0.0009990005, 0.0316218003188, 1.0]),
            (-0.5, [0.0, 0.00462803968049, 0.0306534226033, 0.177004924111, 1.0]),
            (0.5, [0.0, 0.822995075889, 0.969346577397, 0.99537196032, 1.0]),
            (1.0, [0.0, 0.968378199681, 0.9990009995, 0.999969377215, 1.0]),
        ] {
            for (x, expected) in [0.0f64, 0.25, 0.5, 0.75, 1.0].into_iter().zip(expected) {
                let expected: f64 = expected;
                let got = rhythm::curve(x, t);
                let tol = 1e-9 * expected.abs().max(1.0);
                assert!((got - expected).abs() <= tol, "rhythm::curve({x}, {t}) = {got}, want {expected}");
            }
        }
    }

    #[test]
    fn small_helper_namespaces() {
        // gate: both times span 0..500 ms, release twice attack.
        assert_eq!(gate::attack_ms(0.0), 0.0);
        assert!((gate::attack_ms(1.0) - 500.0).abs() < 1e-9);
        assert!((gate::release_ms(0.5) - 2.0 * gate::attack_ms(0.5)).abs() < 1e-9);
        // pitch: ±24 semitones, ±100 cents, 20..120 ms.
        assert_eq!(pitch::semitones(0.0), -24.0);
        assert_eq!(pitch::semitones(0.5), 0.0);
        assert_eq!(pitch::semitones(1.0), 24.0);
        assert_eq!(pitch::cents(0.0), -100.0);
        assert_eq!(pitch::cents(1.0), 100.0);
        assert_eq!(pitch::window_ms(0.0), 20.0);
        assert_eq!(pitch::window_ms(1.0), 120.0);
        // fshift: quadratic around the centre, symmetric, ±2 kHz at the ends.
        assert_eq!(fshift::hz(0.5), 0.0);
        assert_eq!(fshift::hz(1.0), 2000.0);
        assert_eq!(fshift::hz(0.0), -2000.0);
        assert!((fshift::hz(0.75) - 500.0).abs() < 1e-9);
        // lofi: 1..129 held samples, 65536 down to ~32 levels.
        assert_eq!(lofi::hold_samples(0.0), 1);
        assert_eq!(lofi::hold_samples(1.0), 129);
        assert_eq!(lofi::levels(0.0), 65536.0);
        assert!((lofi::levels(1.0) - 65536.0 / 2049.0).abs() < 1e-9);
    }

    #[test]
    fn xover_design_cpp_cases() {
        use xover::*;
        assert_eq!(DB_PER_OCTAVE.len(), 8);
        assert_eq!(hz(0.0), 30.0);
        assert!(hz(1.0) > 15000.0 && hz(1.0) < 17000.0);
        assert_eq!(combo(0.0), 0);
        assert_eq!(combo(1.0), 7);
        // Each combo's order matches its dB/oct (first order = 6, else 6 per biquad).
        for c in 0..8 {
            let d = design(c);
            let order = (if d.first_order { 6 } else { 0 }) + 12 * d.qs.len() as i32;
            assert_eq!(order, DB_PER_OCTAVE[c], "combo {c}");
        }
        assert!(design(0).first_order && design(0).qs.is_empty());
        assert_eq!(design(1).qs, vec![0.5]);
        assert!(design(1).invert_high_pass);
        assert!(design(2).first_order && !design(2).invert_high_pass);
        assert_eq!(design(3).qs, vec![0.7071, 0.7071]);
        assert_eq!(design(7).qs.len(), 8);
        // Every Q is positive.
        for c in 0..8 {
            assert!(design(c).qs.iter().all(|&q| q > 0.0), "combo {c}");
        }
    }

    #[test]
    fn rhythm_curve_and_envelope() {
        use rhythm::*;
        // Zero tension is the straight line.
        for x in [0.0, 0.25, 0.5, 1.0] {
            assert_eq!(curve(x, 0.0), x);
        }
        // Endpoints stay fixed for any tension, and positive tension bends up.
        for t in [-1.0, -0.5, 0.5, 1.0] {
            assert!(curve(0.0, t).abs() < 1e-12);
            assert!((curve(1.0, t) - 1.0).abs() < 1e-12);
        }
        assert!(curve(0.5, 1.0) > 0.5);
        assert!(curve(0.5, -1.0) < 0.5);
        // No points: full level.
        let empty = [0.0f32; 40];
        assert_eq!(value_at(&empty, 0.5), 1.0);
        // One point at 0.5 with level 0.2: flat before it, 0.2 after.
        let mut p = [0.0f32; 40];
        p[1] = 1.0 / MAX_POINTS as f32;
        p[2] = 0.5;
        p[3] = 0.2;
        p[4] = 0.5; // tension 0
        assert!((value_at(&p, 0.25) - 0.2).abs() < 1e-6);
        assert!((value_at(&p, 0.75) - 0.2).abs() < 1e-6);
        // Two points: interpolation inside the segment, last level after it.
        p[1] = 2.0 / MAX_POINTS as f32;
        p[5] = 1.0;
        p[6] = 0.6;
        p[7] = 0.5;
        assert!((value_at(&p, 0.75) - 0.4).abs() < 1e-5);
        assert!((value_at(&p, 1.0) - 0.6).abs() < 1e-6);
    }

    #[test]
    fn pcorr_port_and_range_laws() {
        use pcorr::*;
        // FL's raw port parameter: none at 0, port = int(256 v) - 1, capped at 255.
        assert_eq!(midi_port(0.0), -1);
        assert_eq!(midi_port(1.0 / 256.0), 0);
        assert_eq!(midi_port(0.5), 127);
        assert_eq!(midi_port(1.0), 255);
        assert_eq!(midi_port_value(-1), 0.0);
        assert_eq!(midi_port_value(255), 1.0);
        for port in -1..=255 {
            assert_eq!(midi_port(midi_port_value(port)), port, "port {port}");
        }
        // Range picks one of six lowest notes.
        assert_eq!(range(0.0), 0);
        assert_eq!(range(0.5), 3);
        assert_eq!(range(1.0), 5);
        assert_eq!(MIN_HZ[range(0.0)], 220.0);
        assert_eq!(MIN_HZ[range(1.0)], 25.0);
        // A note, with ×8 = A 440 at the centre.
        assert!((note_a(0.5) * 8.0 - 440.0).abs() < 1e-9);
        assert!((note_a(0.0) - 55.0 * 2.0f64.powf(-1.0 / 12.0)).abs() < 1e-12);
        assert!(note_a(0.0) < note_a(0.5) && note_a(0.5) < note_a(1.0));
    }

    #[test]
    fn vocoder_bands_order_and_raw() {
        use vocoder::*;
        assert_eq!(bands(0.0), 4);
        assert_eq!(bands(0.5), 32);
        assert_eq!(bands(1.0), 128);
        assert_eq!(order(0.0), 1);
        assert_eq!(order(0.5), 2);
        assert_eq!(order(1.0), 3);
        assert_eq!(raw(0.0, 0), 0);
        assert_eq!(raw(0.5, 0), 32768);
        assert_eq!(raw(1.0, 0), 65536);
        assert_eq!(raw(0.0, 4), -1200);
        assert_eq!(raw(1.0, 4), 1200);
        assert_eq!(raw_params(&[0.0, 0.0, 0.0, 0.0, 1.0], 0), 65536);
    }

    #[test]
    fn fast_tanh_and_sin_turns() {
        assert_eq!(fast_tanh(4.0), 1.0);
        assert_eq!(fast_tanh(-4.0), -1.0);
        assert_eq!(fast_tanh(0.0), 0.0);
        assert!(fast_tanh(1.0) < 1.0 && fast_tanh(1.0) > 0.7);
        assert_eq!(fast_tanh(0.7), -fast_tanh(-0.7));
        assert_eq!(sin_turns(0.0), 0.0);
        assert_eq!(sin_turns(0.5), 0.0);
        assert!((sin_turns(0.25) - 1.0).abs() < 1e-3);
        assert!((sin_turns(0.75) + 1.0).abs() < 1e-3);
        // Odd symmetry and agreement with sin over the whole turn.
        for i in 0..=32 {
            let t = i as f64 / 32.0;
            if t <= 0.5 {
                assert!((sin_turns(-t) + sin_turns(t)).abs() < 1e-6, "turns {t}");
            }
            let exact = (std::f64::consts::TAU * t).sin() as f32;
            assert!((sin_turns(t) - exact).abs() < 2e-3, "turns {t}");
        }
    }

    #[test]
    fn rack_taper_and_pan_laws() {
        // tests/Rack183cTests.inc:115-132
        assert_eq!(rack::pan_gains(0.0), (1.0, 1.0));
        let (l, r) = rack::pan_gains(-0.5);
        assert!((l - 1.3066).abs() < 1e-3 && (r - 0.5412).abs() < 1e-3);
        let (l, r) = rack::pan_gains(1.0);
        assert!(l.abs() < 1e-3 && (r - 1.4142).abs() < 1e-3);
        let db = |v: f32| 20.0 * rack::volume_gain(v).log10();
        assert!((rack::volume_gain(0.85) - 1.0).abs() < 1e-4);
        assert!((db(0.6) + 10.0).abs() < 0.01);
        assert!((db(1.0) - 6.0).abs() < 0.01);
        assert!((db(0.4) + 18.0).abs() < 0.01);
        assert!((db(0.5) + 14.0).abs() < 0.01);
        assert!(db(0.39) < -18.0);
        assert_eq!(rack::volume_gain(0.0), 0.0);
        for v in [0.1f32, 0.3, 0.4, 0.6, 0.85, 1.0] {
            assert!((rack::volume_value(rack::volume_gain(v)) - v).abs() < 1e-4, "v={v}");
        }
    }

    #[test]
    fn grossbeat_raw_mapping_round_trip() {
        use grossbeat::*;
        // tests/Details190oaTests.inc:44-45 and Parity190pyTests.inc:178
        assert_eq!(param_from_raw(SCRATCH_PARAM as i32, 65536), 0.0);
        assert_eq!(raw_from_param(SCRATCH_PARAM as i32, 0.0), 65536);
        assert_eq!(raw_from_param(SCRATCH_PARAM as i32, 0.5), 32768);
        assert_eq!(param_from_raw(SCRATCH_PARAM as i32, 0), 1.0);
        assert_eq!(raw_from_param(0, 1.0), 35);
        assert_eq!(raw_from_param(6, 0.0), -256);
        // tests/FlTails190gkTests.inc:230: every slot of both kinds round-trips
        for kind in 0..2 {
            for s in 0..SLOTS_PER_KIND as i32 {
                assert_eq!(raw_from_param(kind, param_from_raw(kind, s)), s);
            }
        }
        assert_eq!(raw_from_param(9, 0.5), 0);
        assert_eq!(param_from_raw(-1, 5), 0.0);
    }

    #[test]
    fn rhythmpan_rate_and_beats_laws() {
        assert!((rhythmpan::rate_hz(0.0) - 0.01).abs() < 1e-12);
        assert!((rhythmpan::rate_hz(1.0) - 10.0).abs() < 1e-9);
        assert!((rhythmpan::rate_value(rhythmpan::rate_hz(0.37)) - 0.37).abs() < 1e-6);
        assert!((rhythmpan::beats(0.0) - 0.0625).abs() < 1e-12);
        assert!((rhythmpan::beats(1.0) - 64.0).abs() < 1e-9);
        assert!((rhythmpan::beats_value(rhythmpan::beats(0.61)) - 0.61).abs() < 1e-6);
    }
}
