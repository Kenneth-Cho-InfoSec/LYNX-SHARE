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

/// Fruity Pan-O-Matic / Balance / Send / Blood Overdrive parameter laws and texts
/// (`src/core/FruityBasicFx.cpp` `namespace flbasic`, param-text half only; engines not ported here).
pub mod flbasic {
    pub const PAN_O_MATIC_PARAMS: usize = 6;
    pub const BALANCE_PARAMS: usize = 2;
    pub const BLOOD_OVERDRIVE_PARAMS: usize = 6;
    pub const SEND_PARAMS: usize = 4;
    /// `maxMixerTracks` (`Song.h`): Send's "Send to" spans 0..500 (0 = none).
    pub const MAX_MIXER_TRACKS: i32 = 501;
    /// Span of pre-round-166d files (issue #14: 500 inserts).
    pub const LEGACY_SEND_SPAN: i32 = 127;

    const POM_LO: [i32; PAN_O_MATIC_PARAMS] = [0; PAN_O_MATIC_PARAMS];
    const POM_HI: [i32; PAN_O_MATIC_PARAMS] = [256, 320, 2, 2, 128, 55000];

    /// 0..1 -> FL raw control (`rawFrom`): `lo + lround(clamp(v, 0, 1) * (hi - lo))`.
    pub fn raw_from_param(v: f32, lo: i32, hi: i32) -> i32 {
        lo + ((v as f64).clamp(0.0, 1.0) * (hi - lo) as f64).round() as i32
    }

    /// FL raw control -> 0..1 (`norm`).
    pub fn param_from_raw(raw: i32, lo: i32, hi: i32) -> f32 {
        (((raw - lo) as f64 / (hi - lo) as f64).clamp(0.0, 1.0)) as f32
    }

    /// FL's level law L11 (volume 0..320, 256 = unity; `volumeGain`).
    pub fn volume_gain(raw: i32) -> f32 {
        let f = raw as f32 * 0.003_906_25f32;
        if f == 1.0 {
            return f;
        }
        ((((f * 2.397_895_34f32) as f64).exp() - 1.0) * 0.1f32 as f64) as f32
    }

    fn db_text(g: f32) -> String {
        if g <= 0.0 {
            "-inf dB".to_string()
        } else {
            format!("{:+.1} dB", 20.0 * (g as f64).log10())
        }
    }

    fn pan_text(v: i32, centre: i32, half: i32) -> String {
        if v == centre {
            "Centre".to_string()
        } else {
            format!(
                "{}% {}",
                ((v - centre).abs() as f64 * 100.0 / half as f64).round() as i32,
                if v < centre { "L" } else { "R" }
            )
        }
    }

    /// Pan-O-Matic LFO period in seconds at 44.1 kHz (`lfoPeriodSeconds`).
    pub fn lfo_period_seconds(speed: i32) -> f64 {
        let s = 65536 - speed;
        let x = ((s as f64 / 65536.0) as f32 as f64) * 50001.0f64.ln();
        let per = (((x.exp() - 1.0) as f32 * s as f32) * (2048.0 / 44100.0) as f32) as f64;
        per.round() / 44100.0
    }

    /// `panOMaticParamText`.
    pub fn pan_o_matic_param_text(param: i32, v: f32) -> String {
        if !(0..PAN_O_MATIC_PARAMS as i32).contains(&param) {
            return String::new();
        }
        let p = param as usize;
        let raw = raw_from_param(v, POM_LO[p], POM_HI[p]);
        match param {
            0 => pan_text(raw, 128, 128),
            1 => db_text(volume_gain(raw)),
            2 => match raw {
                0 => "Sine".to_string(),
                1 => "Triangle".to_string(),
                _ => "Square".to_string(),
            },
            3 => match raw {
                0 => "Off".to_string(),
                1 => "Pan".to_string(),
                _ => "Volume".to_string(),
            },
            4 => format!("{}%", (raw as f64 * 100.0 / 128.0).round() as i32),
            _ => format!("{:.2} s", lfo_period_seconds(raw)),
        }
    }

    /// `balanceParamText` (any parameter other than 0 is the volume).
    pub fn balance_param_text(param: i32, v: f32) -> String {
        if param == 0 {
            pan_text(raw_from_param(v, -128, 128), 0, 128)
        } else {
            db_text(volume_gain(raw_from_param(v, 0, 320)))
        }
    }

    /// `sendTrackValue`: the insert (0 = none) as a 0..1 parameter over today's span.
    pub fn send_track_value(track: i32) -> f32 {
        param_from_raw(track.clamp(0, MAX_MIXER_TRACKS - 1), 0, MAX_MIXER_TRACKS - 1)
    }

    /// `sendTrack`: back to the insert number.
    pub fn send_track(value: f32) -> i32 {
        raw_from_param(value, 0, MAX_MIXER_TRACKS - 1)
    }

    /// `rescaleSendTrackValue`: a legacy-span value onto today's span (same insert).
    pub fn rescale_send_track_value(value: f32, saved_span: i32) -> f32 {
        if saved_span <= 0 || saved_span == MAX_MIXER_TRACKS - 1 {
            value
        } else {
            send_track_value(raw_from_param(value, 0, saved_span))
        }
    }

    /// `sendTrackValueInSpan`: today's value written over `span`.
    pub fn send_track_value_in_span(value: f32, span: i32) -> f32 {
        if span <= 0 || span == MAX_MIXER_TRACKS - 1 {
            value
        } else {
            param_from_raw(send_track(value).clamp(0, span), 0, span)
        }
    }

    /// `saveSendSpanOf` over a value range: today's span iff some value's insert passes the legacy span.
    pub fn save_send_span(values: &[f32]) -> i32 {
        if values.iter().any(|&v| send_track(v) > LEGACY_SEND_SPAN) {
            MAX_MIXER_TRACKS - 1
        } else {
            LEGACY_SEND_SPAN
        }
    }

    /// `sendParamText`.
    pub fn send_param_text(param: i32, v: f32) -> String {
        match param {
            0 => pan_text(raw_from_param(v, -128, 128), 0, 128),
            1 => db_text(volume_gain(raw_from_param(v, 0, 320))),
            2 => format!("{:.0}%", raw_from_param(v, 0, 256) as f64 * 100.0 / 256.0),
            3 => {
                let track = send_track(v);
                if track <= 0 {
                    "None".to_string()
                } else {
                    format!("Insert {track}")
                }
            }
            _ => String::new(),
        }
    }

    /// `bloodOverdriveParamText`.
    pub fn blood_overdrive_param_text(param: i32, v: f32) -> String {
        if param == 3 {
            if v >= 0.5 {
                "On".to_string()
            } else {
                "Off".to_string()
            }
        } else {
            format!("{:.0}%", (v as f64).clamp(0.0, 1.0) * 100.0)
        }
    }
}

/// Edison parameters, record-mode and maximum-time laws, and texts
/// (`src/core/EdisonFx.h` / `EdisonFx.cpp` `namespace edisonfx`, param-text half only;
/// Gate/Processor/Session and FL-state parsing are not ported here).
pub mod edison {
    pub const RECORD_MODE: usize = 0;
    pub const APPEND: usize = 1;
    pub const MUTE_INPUT: usize = 2;
    pub const SLAVE: usize = 3;
    pub const LOOP_PLAY: usize = 4;
    pub const MAX_TIME: usize = 5;
    pub const NOISE_THRESHOLD: usize = 6;
    pub const IGNORE_OWN_SELECTION: usize = 7;
    pub const PARAM_COUNT: usize = 8;

    pub const MODE_COUNT: usize = 4;
    /// Maximum recording time choices in minutes, 0 = forever (`maxMinutes`).
    pub const MAX_MINUTES: [i32; 7] = [0, 1, 3, 5, 10, 30, 60];
    pub const MAX_TIME_COUNT: usize = 7;
    pub const DEFAULT_NOISE_THRESHOLD: f32 = 0.02;

    /// Record mode (`Mode`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Mode {
        Now = 0,
        OnInput = 1,
        Input = 2,
        OnPlay = 3,
    }

    pub fn mode_name(mode: Mode) -> &'static str {
        match mode {
            Mode::Now => "Now",
            Mode::OnInput => "On input",
            Mode::Input => "Input",
            Mode::OnPlay => "On play",
        }
    }

    pub fn mode_hint(mode: Mode) -> &'static str {
        match mode {
            Mode::Now => "Recording starts at once",
            Mode::OnInput => "Recording starts with the first sound above the threshold",
            Mode::Input => "Records only while there is sound above the threshold",
            Mode::OnPlay => "Records only while the song is playing",
        }
    }

    /// Record mode of a raw 0..1 value (`modeOf` on a one-parameter view).
    pub fn mode_of_value(v: f32) -> Mode {
        match (v * 3.0).round() as i32 {
            0 => Mode::Now,
            1 => Mode::OnInput,
            2 => Mode::Input,
            _ => Mode::OnPlay,
        }
    }

    /// Record mode of a slot's parameters (`modeOf`).
    pub fn mode_of(params: &[f32]) -> Mode {
        mode_of_value(params.get(RECORD_MODE).copied().unwrap_or(0.0))
    }

    /// The 0..1 value of a record mode (`modeValue`).
    pub fn mode_value(mode: Mode) -> f32 {
        mode as i32 as f32 / 3.0
    }

    /// FL's "Open audio editor and record" settings (`setOpenAndRecord`): On play, 5 min,
    /// Append off, Slave on; every other parameter stays as it was.
    pub fn set_open_and_record(params: &mut [f32]) {
        let set = |params: &mut [f32], index: usize, v: f32| {
            if let Some(slot) = params.get_mut(index) {
                *slot = v;
            }
        };
        set(params, RECORD_MODE, mode_value(Mode::OnPlay));
        set(params, MAX_TIME, 3.0 / (MAX_TIME_COUNT - 1) as f32);
        set(params, APPEND, 0.0);
        set(params, SLAVE, 1.0);
    }

    /// Index into [`MAX_MINUTES`] of a raw 0..1 value (`maxTimeIndexOf` on a one-parameter view).
    pub fn max_time_index_of_value(v: f32) -> usize {
        ((v * (MAX_TIME_COUNT - 1) as f32).round() as i32).clamp(0, (MAX_TIME_COUNT - 1) as i32)
            as usize
    }

    /// Index into [`MAX_MINUTES`] of a slot's parameters (`maxTimeIndexOf`).
    pub fn max_time_index_of(params: &[f32]) -> usize {
        max_time_index_of_value(params.get(MAX_TIME).copied().unwrap_or(0.0))
    }

    /// Frames a take may hold at `sample_rate`, 0 = no limit (`maxFramesOf`).
    pub fn max_frames_of(params: &[f32], sample_rate: f64) -> i64 {
        (MAX_MINUTES[max_time_index_of(params)] as f64 * 60.0 * sample_rate).round() as i64
    }

    /// `paramText`.
    pub fn param_text(param: i32, v: f32) -> String {
        match param {
            x if x == RECORD_MODE as i32 => mode_name(mode_of_value(v)).to_string(),
            x if x == MAX_TIME as i32 => {
                let minutes = MAX_MINUTES[max_time_index_of_value(v)];
                if minutes == 0 {
                    "Forever".to_string()
                } else {
                    format!("{minutes} min")
                }
            }
            x if x == NOISE_THRESHOLD as i32 => {
                if v <= 0.0 {
                    "-inf dB".to_string()
                } else {
                    format!("{:.1} dB", 20.0 * (v as f64).log10())
                }
            }
            x if x == APPEND as i32
                || x == MUTE_INPUT as i32
                || x == SLAVE as i32
                || x == LOOP_PLAY as i32
                || x == IGNORE_OWN_SELECTION as i32 =>
            {
                if v >= 0.5 {
                    "on".to_string()
                } else {
                    "off".to_string()
                }
            }
            _ => String::new(),
        }
    }
}

/// Effector's algorithm type, mod-rate and modulation laws, and texts
/// (`src/core/Effector.h` / `Effector.cpp` `namespace effector`, param-text half only;
/// the 12 algorithm engines and the Kilohearts laws are not ported here).
pub mod effector {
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
    pub const PARAM_COUNT: usize = 12;

    pub const TYPE_COUNT: usize = 12;
    pub const TYPE_NAMES: [&str; TYPE_COUNT] = [
        "Distort",
        "Lo-fi",
        "Flanger",
        "Phaser",
        "Filter",
        "Delay",
        "Reverb",
        "Stereo",
        "Trancer",
        "Stutter",
        "Vowel",
        "Ring",
    ];

    /// Mod-rate choices in beats (`rates`).
    pub const RATES: [f64; 9] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0];
    pub const RATE_NAMES: [&str; 9] = ["1/8", "1/4", "3/8", "1/2", "3/4", "1/1", "2/1", "4/1", "8/1"];
    pub const SHAPES: [&str; 3] = ["Sine", "Saw", "Square"];

    /// Algorithm of a raw value: `clamp(trunc(11v + 0.5), 0, 11)` (`typeOf`).
    pub fn type_of(v: f32) -> usize {
        ((11.0f32 * v + 0.5) as i32).clamp(0, (TYPE_COUNT - 1) as i32) as usize
    }

    /// Algorithm name, clamped (`typeName`).
    pub fn type_name(t: i32) -> &'static str {
        TYPE_NAMES[t.clamp(0, (TYPE_COUNT - 1) as i32) as usize]
    }

    /// Mod-rate choice of a raw value: `clamp(trunc(8v + 0.5), 0, 8)` (`rateIndex`).
    pub fn rate_index(v: f32) -> usize {
        ((8.0f32 * v + 0.5) as i32).clamp(0, 8) as usize
    }

    /// Modulation amount: `sign(2v - 1) * (2v - 1)^2` (`modAmount`).
    pub fn mod_amount(v: f32) -> f32 {
        let m = 2.0f32 * v - 1.0;
        if m < 0.0 {
            -m * m
        } else {
            m * m
        }
    }

    /// LFO period in beats (`rateBeats`): the rate squared down by the tempo-reduce amount.
    pub fn rate_beats(mod_rate: f32, tempo_reduce: f32) -> f64 {
        let reduce = 1.0 - tempo_reduce.clamp(0.0, 1.0) as f64;
        (RATES[rate_index(mod_rate)] * reduce * reduce).max(1e-3)
    }

    /// `formatParam` (raw port: `bpm` is floored at 20 here, as in the C++; the registry
    /// dispatch normalizes a bad tempo before calling).
    pub fn format_param(param: i32, v: f32, bpm: f64) -> String {
        match param {
            x if x == TYPE as i32 => type_name(type_of(v) as i32).to_string(),
            x if x == BYPASS as i32 => {
                if v != 0.0 {
                    "on".to_string()
                } else {
                    "off".to_string()
                }
            }
            x if x == MOD_RATE as i32 => {
                let index = rate_index(v);
                format!(
                    "{} ({:.0} ms)",
                    RATE_NAMES[index],
                    RATES[index] * 60000.0 / bpm.max(20.0)
                )
            }
            x if x == MOD_X as i32 || x == MOD_Y as i32 => {
                format!("{:+.0}%", mod_amount(v) * 100.0)
            }
            x if x == MOD_SHAPE as i32 => {
                SHAPES[((2.0f32 * v + 0.5) as i32).clamp(0, 2) as usize].to_string()
            }
            x if x == INPUT_LEVEL as i32 => {
                format!("{:.1} dB", 40.0 * v.max(1e-4).log10() as f64)
            }
            x if x == OUTPUT_GAIN as i32 => format!("{:+.1} dB", (v - 0.5) * 48.0),
            _ => format!("{:.0}%", v * 100.0),
        }
    }
}

/// Fruity Reeverb 2 / Fruity Reeverb texts and raw-parameter mappings
/// (`src/core/Reeverb2.h` / `Reeverb2.cpp`, param-text half only; plate engines and
/// FL-state parsing are not ported here).
pub mod reeverb {
    /// Fruity Reeverb 2 (`reeverb2ParamText`, `reeverb2::fromParams/toParams`).
    pub mod v2 {
        pub const PARAM_COUNT: usize = 17;
        /// Hidden direct-path law switch (`reeverb2DirectLaw`, saved while non-zero).
        pub const DIRECT_LAW: usize = PARAM_COUNT;
        /// FL control ranges (`ranges`): 15 controls plus the two option bytes.
        pub const RANGES: [(i32, i32); PARAM_COUNT] = [
            (19, 3000),
            (5, 221),
            (0, 384),
            (1, 100),
            (0, 100),
            (1, 200),
            (5, 221),
            (20, 300),
            (25, 2000),
            (-64, 64),
            (0, 160),
            (0, 160),
            (0, 160),
            (0, 2048),
            (0, 2048),
            (0, 1),
            (0, 1),
        ];

        /// FL's controls and option flags (`Settings`).
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct Settings {
            pub p: [i32; 15],
            pub tempo_predelay: bool,
            pub mid_side: bool,
        }

        impl Default for Settings {
            fn default() -> Self {
                Settings {
                    p: [75, 40, 0, 50, 100, 15, 40, 100, 500, 0, 128, 64, 64, 684, 0],
                    tempo_predelay: false,
                    mid_side: false,
                }
            }
        }

        /// `fromParams`: 0..1 -> FL integers (`nearbyint`, ties to even).
        pub fn from_params(params: &[f32]) -> Settings {
            let raw = |k: usize| {
                let (lo, hi) = RANGES[k];
                lo + (params.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0)
                    * (hi - lo) as f32)
                    .round_ties_even() as i32
            };
            let mut p = [0i32; 15];
            for (k, slot) in p.iter_mut().enumerate() {
                *slot = raw(k);
            }
            Settings {
                p,
                tempo_predelay: raw(15) != 0,
                mid_side: raw(16) != 0,
            }
        }

        /// `toParams`: FL integers -> 0..1.
        pub fn to_params(settings: &Settings, params: &mut [f32]) {
            let mut put = |k: usize, v: i32, params: &mut [f32]| {
                let (lo, hi) = RANGES[k];
                if let Some(slot) = params.get_mut(k) {
                    *slot = (v.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32;
                }
            };
            for k in 0..15 {
                put(k, settings.p[k], params);
            }
            put(15, settings.tempo_predelay as i32, params);
            put(16, settings.mid_side as i32, params);
        }

        /// `reeverb2ParamText` (raw value via `lround`, unlike `from_params`).
        pub fn param_text(param: i32, value01: f32) -> String {
            let (lo, hi) = RANGES[param.clamp(0, (PARAM_COUNT - 1) as i32) as usize];
            let v = lo
                + (value01.clamp(0.0, 1.0) * (hi - lo) as f32).round() as i32;
            match param {
                0 => {
                    if v < 20 {
                        "off".to_string()
                    } else {
                        format!("{v} Hz")
                    }
                }
                1 | 6 => {
                    if v >= 221 {
                        "off".to_string()
                    } else {
                        format!("{:.1} kHz", v as f64 / 10.0)
                    }
                }
                2 => format!("{} ms / {}:{:02} beats", v * 1000 / 384, v / 48, v % 48),
                3 | 4 => format!("{v}"),
                5 => format!("{:.1} s", v as f64 / 10.0),
                7 => format!("x{:.2}", v as f64 / 100.0),
                8 => format!("{v} Hz"),
                9 => format!("{v}"),
                10 | 11 | 12 => format!("{:.0}%", v as f64 / 1.28),
                13 | 14 => format!("{:.0}%", v as f64 / 20.48),
                _ => {
                    if v != 0 {
                        "on".to_string()
                    } else {
                        "off".to_string()
                    }
                }
            }
        }
    }

    /// Fruity Reeverb, first version (`reeverb1ParamText`, `reeverb1::fromParams`).
    pub mod v1 {
        pub const PARAM_COUNT: usize = 10;
        /// FL's control maxima (all start at 0; `reeverb1::maxima`).
        pub const MAXIMA: [i32; PARAM_COUNT] =
            [65536, 65536, 250, 65536, 65536, 40, 65536, 65536, 65536, 65536];
        pub const COLOR_NAMES: [&str; 5] = ["Brighter", "Bright", "Flat", "Warm", "Warmer"];

        /// `fromParams`: 0..1 -> FL integers (`nearbyint`, ties to even).
        pub fn from_params(params: &[f32]) -> [i32; PARAM_COUNT] {
            let mut raw = [0i32; PARAM_COUNT];
            for (k, slot) in raw.iter_mut().enumerate() {
                *slot = (params.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0)
                    * MAXIMA[k] as f32)
                    .round_ties_even() as i32;
            }
            raw
        }

        /// FL integer -> 0..1 for a control (`raw / maxima`, clamped; the engine's `x(k)` law).
        pub fn param_from_raw(index: usize, raw: i32) -> f32 {
            match MAXIMA.get(index) {
                Some(&max) => (raw as f64 / max as f64).clamp(0.0, 1.0) as f32,
                None => 0.0,
            }
        }

        /// `reeverb1ParamText`.
        pub fn param_text(param: i32, value01: f32) -> String {
            let v = value01.clamp(0.0, 1.0);
            match param {
                0 => {
                    let hz = (v * 2981.0f32 + 19.0) as i32;
                    if hz <= 19 {
                        "off".to_string()
                    } else {
                        format!("{hz} Hz")
                    }
                }
                1 | 7 => {
                    let k = (v * 216.0f32 + 5.0) as i32;
                    if k >= 221 {
                        "off".to_string()
                    } else {
                        format!("{:.1} kHz", k as f64 / 10.0)
                    }
                }
                2 => format!("{} ms", (v * 250.0f32).round_ties_even() as i32),
                3 => format!("{}", (v * 99.0f32 + 1.0) as i32),
                4 => format!("{}", (v * 100.0f32) as i32),
                5 => {
                    let c = ((v * 40.0f32).round_ties_even() * 0.1f32).round_ties_even() as i32;
                    COLOR_NAMES.get(c as usize).copied().unwrap_or("Flat").to_string()
                }
                6 => format!("{:.1} s", (v * 199.0f32 + 1.0) as i32 as f64 / 10.0),
                _ => format!("{:.0}%", 100.0 * v as f64),
            }
        }
    }
}

/// LuxeVerb texts, engine-value mapping and the Space engine's parameter laws
/// (`src/core/LuxeVerb.h` / `LuxeVerb.cpp` `namespace luxeverb`, param-text half only;
/// engines, FL-state parsing and the hidden Space ducking/revision laws are not ported here).
pub mod luxeverb {
    pub const CONTROL_COUNT: usize = 49;
    pub const PARAM_COUNT: usize = CONTROL_COUNT + 4; // + sync switches
    pub const SPACE_FIRST: usize = PARAM_COUNT;
    pub const SPACE_COUNT: usize = 15;
    pub const ALL_PARAM_COUNT: usize = SPACE_FIRST + SPACE_COUNT;
    /// Hidden Space parameters (`luxeVerbSpaceDucking` and following).
    pub const SPACE_DUCKING: usize = ALL_PARAM_COUNT;
    pub const SPACE_REVISION: usize = SPACE_DUCKING + 1;
    pub const SPACE_WIDTH_EXT: usize = SPACE_DUCKING + 2;

    /// FL control ranges (`ranges`).
    pub const RANGES: [(i32, i32); CONTROL_COUNT] = [
        (-600, 1500),
        (40, 20000),
        (20, 5000),
        (0, 1),
        (250, 20000),
        (0, 5000),
        (1, 768),
        (0, 1000),
        (0, 100),
        (1, 100),
        (0, 1000),
        (0, 100),
        (0, 1000),
        (0, 2),
        (0, 1),
        (0, 1),
        (-120, 120),
        (10, 5000),
        (1, 768),
        (0, 1000),
        (20, 5000),
        (20, 5000),
        (0, 1000),
        (-1000, 1000),
        (-6000, 0),
        (50, 1000),
        (50, 1000),
        (0, 100),
        (0, 2),
        (0, 1),
        (20, 2000),
        (10, 1000),
        (-600, 1500),
        (-600, 1500),
        (40, 10000),
        (-1800, 1800),
        (25, 5000),
        (0, 200),
        (0, 1),
        (0, 1),
        (0, 1000),
        (-24, 24),
        (-24, 24),
        (0, 1000),
        (0, 1000),
        (10, 5000),
        (1, 768),
        (0, 1000),
        (1, 768),
    ];

    /// Control names (`names`).
    pub const NAMES: [&str; PARAM_COUNT] = [
        "Input wet gain",
        "Input high cut",
        "Input low cut",
        "Reverb",
        "Decay",
        "Pre-delay",
        "Pre-delay (sync)",
        "Brightness",
        "Character",
        "Size",
        "Mod frequency",
        "Mod amount",
        "Diffusion",
        "Freeze mode",
        "High quality",
        "Feedback",
        "Feedback pitch",
        "Feedback delay",
        "Feedback delay (sync)",
        "Feedback gain",
        "Feedback high cut",
        "Feedback low cut",
        "Feedback reverb mix",
        "Envelope scale",
        "Envelope threshold",
        "Envelope attack",
        "Envelope decay",
        "Envelope offset",
        "Envelope mode",
        "Envelope sidechain",
        "Envelope low cut",
        "Envelope smoothing",
        "Dry level",
        "Wet level",
        "Peak frequency",
        "Peak gain",
        "Peak Q",
        "Stereo width",
        "Limiter",
        "Pitch type",
        "Feed-forward unpitched",
        "Feed-forward pitch 1",
        "Feed-forward pitch 2",
        "Feed-forward amount 1",
        "Feed-forward amount 2",
        "Feed-forward delay 1",
        "Feed-forward delay 1 (sync)",
        "Feed-forward delay 2",
        "Feed-forward delay 2 (sync)",
        "Pre-delay sync",
        "Feedback delay sync",
        "Feed-forward delay 1 sync",
        "Feed-forward delay 2 sync",
    ];

    /// A new plugin's control values (`defaultRaw`).
    pub const DEFAULT_RAW: [i32; CONTROL_COUNT] = [
        746, 12991, 20, 1, 13105, 1, 192, 850, 50, 20, 100, 10, 1000, 0, 1, 1, 0, 1000, 192, 700, 1719,
        20, 1000, 0, -4000, 50, 400, 50, 1, 0, 301, 10, 746, 746, 7726, 0, 1859, 125, 1, 0, 0, 0, 20,
        0, 20, 1000, 192, 1000, 192,
    ];

    /// FL's controls and sync switches (`Settings`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Settings {
        pub raw: [i32; CONTROL_COUNT],
        pub sync: [bool; 4], // predelay, feedback delay, feed-forward delay 1, feed-forward delay 2
    }

    impl Default for Settings {
        fn default() -> Self {
            Settings { raw: DEFAULT_RAW, sync: [false; 4] }
        }
    }

    /// `fromParams`: 0..1 -> FL integers (`lround`).
    pub fn from_params(params: &[f32]) -> Settings {
        let mut raw = [0i32; CONTROL_COUNT];
        for (k, slot) in raw.iter_mut().enumerate() {
            let (lo, hi) = RANGES[k];
            *slot = lo
                + (params.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0) * (hi - lo) as f32).round()
                    as i32;
        }
        let mut sync = [false; 4];
        for (j, slot) in sync.iter_mut().enumerate() {
            *slot = params.get(CONTROL_COUNT + j).copied().unwrap_or(0.0) >= 0.5;
        }
        Settings { raw, sync }
    }

    /// `toParams`: FL integers -> 0..1.
    pub fn to_params(settings: &Settings, params: &mut [f32]) {
        for (k, slot) in params.iter_mut().take(CONTROL_COUNT).enumerate() {
            let (lo, hi) = RANGES[k];
            *slot = (settings.raw[k].clamp(lo, hi) - lo) as f32 / (hi - lo) as f32;
        }
        for (j, slot) in params.iter_mut().skip(CONTROL_COUNT).take(4).enumerate() {
            *slot = if settings.sync[j] { 1.0 } else { 0.0 };
        }
    }

    fn curve(x: f32, lo: f64, hi: f64, k: f64) -> f32 {
        let v = if x > 0.0 { ((x as f64).ln() / k).exp() } else { 0.0 };
        (lo + (hi - lo) * v) as f32
    }

    /// The plugin's mapping of a control's integer to the engine parameter it sends (`engineValue`).
    pub fn engine_value(k: i32, v: i32) -> f32 {
        if !(0..CONTROL_COUNT as i32).contains(&k) {
            return 0.0;
        }
        let (lo, hi) = RANGES[k as usize];
        let scale = if k == 13 || k == 28 {
            0.0
        } else {
            1.0 / (hi - lo) as f64
        };
        let x = ((v - lo) as f64 * scale).clamp(0.0, 1.0) as f32;
        match k {
            0 | 32 | 33 => curve(x, -60.0, 15.0, 2.0),
            1 => curve(x, lo as f64, hi as f64, 1.5),
            2 | 20 | 21 | 30 | 34 => curve(x, lo as f64, hi as f64, 0.5),
            4 => curve(x, 0.25, 20.0, 0.4),
            5 => curve(x, 0.0, 500.0, 0.5),
            6 | 18 | 46 | 48 => x * 16.0,
            8 | 11 => (v as f64 * 0.01) as f32,
            9 | 31 => x * 99.0 + 1.0,
            13 | 28 => (v + 1) as f32,
            16 => (((x as f64) - 0.5) * 24.0) as f32,
            17 | 45 | 47 => x * 499.0 + 1.0,
            23 => x * 2.0 - 1.0,
            24 | 35 | 37 => v as f32 * 0.01f32,
            25 | 26 | 38 | 41 | 42 => v as f32,
            27 => ((x as f64) - 0.5) as f32,
            36 => ((x as f64) * 4.75 + 0.25) as f32,
            _ => x,
        }
    }

    /// `luxeVerbParamText`.
    pub fn param_text(param: i32, value01: f32) -> String {
        if param >= SPACE_FIRST as i32 {
            return sp::text(param - SPACE_FIRST as i32, value01);
        }
        if param >= CONTROL_COUNT as i32 {
            return if value01 >= 0.5 {
                "on".to_string()
            } else {
                "off".to_string()
            };
        }
        if param < 0 {
            return String::new();
        }
        let (lo, hi) = RANGES[param as usize];
        let raw = lo
            + (value01.clamp(0.0, 1.0) * (hi - lo) as f32).round() as i32;
        let v = engine_value(param, raw);
        match param {
            0 | 32 | 33 => format!("{v:.1} dB"),
            1 | 2 | 20 | 21 | 30 | 34 => format!("{v:.0} Hz"),
            4 => format!("{v:.2} s"),
            5 | 17 | 45 | 47 => format!("{v:.1} ms"),
            31 => format!("{v:.1} ms"),
            6 | 18 | 46 | 48 => format!("{v:.2} / 16"),
            9 => format!("{v:.0} m"),
            10 => format!("{v:.2} Hz"),
            13 => match raw {
                0 => "normal".to_string(),
                1 => "freeze".to_string(),
                _ => "sustain".to_string(),
            },
            28 => match raw {
                0 => "env → off".to_string(),
                1 => "env → wet".to_string(),
                _ => "env → decay".to_string(),
            },
            16 | 41 | 42 => format!("{v:+.1} st"),
            24 => format!("{v:.2} dB"),
            25 | 26 => format!("{v:.0} ms"),
            3 | 14 | 15 | 29 | 38 => {
                if raw != 0 {
                    "on".to_string()
                } else {
                    "off".to_string()
                }
            }
            39 => {
                if raw != 0 {
                    "feed-forward".to_string()
                } else {
                    "feedback".to_string()
                }
            }
            _ => format!("{v:.2}"),
        }
    }

    /// The Space engine's parameters and laws (`namespace luxeverb::sp`).
    pub mod sp {
        use super::SPACE_COUNT;

        pub const ENGINE: i32 = 0;
        pub const STYLE: i32 = 1;
        pub const SPACE: i32 = 2;
        pub const RATE: i32 = 3;
        pub const DISTANCE: i32 = 4;
        pub const BRIGHTNESS: i32 = 5;
        pub const CHARACTER: i32 = 6;
        pub const THICKNESS: i32 = 7;
        pub const WIDTH: i32 = 8;
        pub const PREDELAY: i32 = 9;
        pub const MIX: i32 = 10;
        pub const LOW_MULT: i32 = 11;
        pub const LOW_FREQ: i32 = 12;
        pub const HIGH_MULT: i32 = 13;
        pub const HIGH_FREQ: i32 = 14;

        pub const NAMES: [&str; SPACE_COUNT] = [
            "Space engine",
            "Space style",
            "Space",
            "Decay rate",
            "Distance",
            "Space brightness",
            "Space character",
            "Thickness",
            "Space width",
            "Space pre-delay",
            "Space mix",
            "Low decay",
            "Low decay freq.",
            "High decay",
            "High decay freq.",
        ];

        /// The reference's defaults (Space off).
        pub const DEFAULTS: [f32; SPACE_COUNT] = [
            0.0, 0.0, 0.5, 0.5, 0.5, 0.5, 0.3, 0.5, 0.7, 0.0, 0.3, 0.5, 0.5, 0.5, 0.563_70,
        ];

        const KNOTS: [(f64, f64); 7] = [
            (0.0, 0.3),
            (0.1286, 0.5),
            (0.25, 1.0),
            (0.5, 2.5),
            (0.7, 4.0),
            (0.8444, 6.0),
            (1.0, 10.0),
        ];

        /// "Space" knob -> seconds (`decaySeconds`, piecewise linear through the reference's knots).
        pub fn decay_seconds(v: f32) -> f64 {
            let x = (v as f64).clamp(0.0, 1.0);
            for i in 1..KNOTS.len() {
                if x <= KNOTS[i].0 {
                    let (x0, y0) = KNOTS[i - 1];
                    let (x1, y1) = KNOTS[i];
                    return y0 + (y1 - y0) * (x - x0) / (x1 - x0);
                }
            }
            KNOTS[KNOTS.len() - 1].1
        }

        /// Seconds -> "Space" knob (`decayValue`).
        pub fn decay_value(seconds: f64) -> f32 {
            let y = seconds.clamp(KNOTS[0].1, KNOTS[KNOTS.len() - 1].1);
            for i in 1..KNOTS.len() {
                if y <= KNOTS[i].1 {
                    let (x0, y0) = KNOTS[i - 1];
                    let (x1, y1) = KNOTS[i];
                    return (x0 + (x1 - x0) * (y - y0) / (y1 - y0)) as f32;
                }
            }
            1.0
        }

        /// Decay-rate law: 25..400 % (`rateOf`, also `multOf`).
        pub fn rate_of(v: f32) -> f64 {
            4.0f64.powf(2.0 * (v as f64).clamp(0.0, 1.0) - 1.0)
        }

        pub fn mult_of(v: f32) -> f64 {
            rate_of(v)
        }

        /// Space pre-delay: 0..500 ms, cubic (`predelayMs`).
        pub fn predelay_ms(v: f32) -> f64 {
            let x = (v as f64).clamp(0.0, 1.0);
            500.0 * x * x * x
        }

        /// Low-band frequency: 20..2000 Hz (`lowHz`).
        pub fn low_hz(v: f32) -> f64 {
            20.0 * 100.0f64.powf((v as f64).clamp(0.0, 1.0))
        }

        /// High-band frequency: 500..20000 Hz (`highHz`).
        pub fn high_hz(v: f32) -> f64 {
            500.0 * 40.0f64.powf((v as f64).clamp(0.0, 1.0))
        }

        /// Space parameter text (`sp::text`).
        pub fn text(index: i32, v: f32) -> String {
            let pct = |x: f64| format!("{x:.0}%");
            match index {
                x if x == ENGINE => {
                    if v >= 0.5 {
                        "Space".to_string()
                    } else {
                        "LuxeVerb".to_string()
                    }
                }
                x if x == STYLE => {
                    if v < 0.25 {
                        "Modern".to_string()
                    } else if v < 0.75 {
                        "Vintage".to_string()
                    } else {
                        "Plate".to_string()
                    }
                }
                x if x == SPACE => format!("{:.2} s", decay_seconds(v)),
                x if x == RATE => pct(100.0 * rate_of(v)),
                x if x == DISTANCE || x == CHARACTER || x == WIDTH || x == MIX => {
                    pct(100.0 * v.clamp(0.0, 1.0) as f64)
                }
                x if x == BRIGHTNESS || x == THICKNESS => {
                    pct(100.0 * (2.0 * v.clamp(0.0, 1.0) as f64 - 1.0))
                }
                x if x == PREDELAY => {
                    let ms = predelay_ms(v);
                    if ms < 10.0 {
                        format!("{ms:.1} ms")
                    } else {
                        format!("{ms:.0} ms")
                    }
                }
                x if x == LOW_MULT || x == HIGH_MULT => format!("x{:.2}", mult_of(v)),
                x if x == LOW_FREQ => format!("{:.0} Hz", low_hz(v)),
                x if x == HIGH_FREQ => {
                    let hz = high_hz(v);
                    if hz < 1000.0 {
                        format!("{hz:.0} Hz")
                    } else {
                        format!("{:.1} kHz", hz / 1000.0)
                    }
                }
                _ => String::new(),
            }
        }
    }
}

/// Fruity Fast Dist texts, control mapping and gains
/// (`src/core/FlangusFastDist.h` / `FlangusFastDist.cpp` `namespace fastdistfx`, param-text
/// half only; waveshaper curves/kernels and state parsing are not ported here).
pub mod fastdist {
    pub const PARAM_COUNT: usize = 5;
    /// FL control ranges (pre amp, threshold, type A/B, mix, post).
    pub const RANGES: [(i32, i32); PARAM_COUNT] = [(64, 192), (1, 10), (0, 1), (0, 128), (0, 128)];
    pub const PARAM_NAMES: [&str; PARAM_COUNT] = ["Pre amp", "Threshold", "Type", "Mix", "Post gain"];

    /// FL's raw controls (`State`; defaults are a new instance's).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub pre: i32,
        pub threshold: i32,
        pub ty: i32,
        pub mix: i32,
        pub post: i32,
    }

    impl Default for State {
        fn default() -> Self {
            State { pre: 128, threshold: 10, ty: 0, mix: 128, post: 128 }
        }
    }

    /// Dry/wet/drive gains of a state (`Gains`).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Gains {
        pub dry: f32,
        pub wet: f32,
        pub drive: f32,
    }

    /// 0..1 -> FL raw control (`rawFrom`): `lo + lround(clamp(v, 0, 1) * (hi - lo))` in double.
    pub fn raw_from_param(v: f32, lo: i32, hi: i32) -> i32 {
        lo + ((v as f64).clamp(0.0, 1.0) * (hi - lo) as f64).round() as i32
    }

    fn value_from_raw(raw: i32, lo: i32, hi: i32) -> f32 {
        ((raw - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0)
    }

    /// `toParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        let raw = [state.pre, state.threshold, state.ty, state.mix, state.post];
        for (k, slot) in params.iter_mut().take(PARAM_COUNT).enumerate() {
            *slot = value_from_raw(raw[k], RANGES[k].0, RANGES[k].1);
        }
    }

    /// `fromParams`.
    pub fn from_params(params: &[f32]) -> State {
        let raw = |k: usize| {
            raw_from_param(params.get(k).copied().unwrap_or(0.0), RANGES[k].0, RANGES[k].1)
        };
        State {
            pre: raw(0),
            threshold: raw(1),
            ty: raw(2),
            mix: raw(3),
            post: raw(4),
        }
    }

    /// `paramName` ("" outside the controls).
    pub fn param_name(param: i32) -> &'static str {
        if (0..PARAM_COUNT as i32).contains(&param) {
            PARAM_NAMES[param as usize]
        } else {
            ""
        }
    }

    /// FL's "L11" level law of a normalized control (`levelLaw`).
    pub fn level_law(n: f32) -> f32 {
        if n == 1.0 {
            return 1.0;
        }
        ((((n * 2.397_895_34f32) as f64).exp() - 1.0) * 0.1f32 as f64) as f32
    }

    /// Dry/wet/drive gains of a state (`gains`; post enters the dry path twice, as in FL).
    pub fn gains(state: &State) -> Gains {
        let pre = level_law(state.pre as f32 * 0.007_812_5f32);
        let post = level_law(state.post as f32 * 0.007_812_5f32);
        let mix = level_law(state.mix as f32 * 0.007_812_5f32);
        let wet = mix * post;
        Gains {
            dry: ((post - wet) * pre) * post,
            wet,
            drive: pre,
        }
    }

    pub(crate) fn db_text(g: f64) -> String {
        if g <= 0.0 {
            "-inf dB".to_string()
        } else {
            format!("{:+.1} dB", 20.0 * g.log10())
        }
    }

    /// `paramText`.
    pub fn param_text(param: i32, v: f32) -> String {
        match param {
            0 => db_text(level_law(raw_from_param(v, 64, 192) as f32 * 0.007_812_5f32) as f64),
            1 => format!("{}", raw_from_param(v, 1, 10)),
            2 => {
                if raw_from_param(v, 0, 1) != 0 {
                    "B".to_string()
                } else {
                    "A".to_string()
                }
            }
            3 => format!("{}%", (100.0 * raw_from_param(v, 0, 128) as f64 / 128.0).round() as i32),
            4 => db_text(level_law(raw_from_param(v, 0, 128) as f32 * 0.007_812_5f32) as f64),
            _ => String::new(),
        }
    }
}

/// Fruity Flangus texts and control mapping
/// (`src/core/FlangusFastDist.h` / `FlangusFastDist.cpp` `namespace flangusfx`, param-text
/// half only; the engine is not ported here).
pub mod flangus {
    pub const PARAM_COUNT: usize = 8;
    pub const MAX_ORDER: i32 = 9;
    pub const DEFAULTS: [i32; PARAM_COUNT] = [4, 512, 768, 8, 128, -32, 96, 96];
    pub const RAW_MIN: [i32; PARAM_COUNT] = [1, 0, 0, 0, 0, -128, -128, -128];
    pub const RAW_MAX: [i32; PARAM_COUNT] = [9, 1024, 1024, 128, 128, 128, 128, 128];
    pub const PARAM_NAMES: [&str; PARAM_COUNT] =
        ["Order", "Depth", "Speed", "Delay", "Spread", "Cross", "Dry", "Wet"];

    pub type State = [i32; PARAM_COUNT];

    /// 0..1 -> FL raw control (`rawFrom`): `lo + lround(clamp(v, 0, 1) * (hi - lo))` in double.
    pub fn raw_from_param(v: f32, lo: i32, hi: i32) -> i32 {
        lo + ((v as f64).clamp(0.0, 1.0) * (hi - lo) as f64).round() as i32
    }

    /// FL raw control -> 0..1 (`norm`).
    pub fn param_from_raw(raw: i32, lo: i32, hi: i32) -> f32 {
        ((raw - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0)
    }

    /// `toParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        for (k, slot) in params.iter_mut().take(PARAM_COUNT).enumerate() {
            *slot = param_from_raw(state[k], RAW_MIN[k], RAW_MAX[k]);
        }
    }

    /// `fromParams`.
    pub fn from_params(params: &[f32]) -> State {
        let mut state = [0; PARAM_COUNT];
        for (k, slot) in state.iter_mut().enumerate() {
            *slot = raw_from_param(
                params.get(k).copied().unwrap_or(0.0),
                RAW_MIN[k],
                RAW_MAX[k],
            );
        }
        state
    }

    /// `paramName` ("" outside the controls).
    pub fn param_name(param: i32) -> &'static str {
        if (0..PARAM_COUNT as i32).contains(&param) {
            PARAM_NAMES[param as usize]
        } else {
            ""
        }
    }

    /// `controlGain`: the L11 level law of |x| with FL's sign rule (signed zero reads as 0).
    pub fn control_gain(raw: i32) -> f32 {
        let x = raw as f32 * 0.007_812_5f32;
        let g = super::fastdist::level_law((x as f64).abs() as f32);
        let b = x.to_bits();
        let sign = if b << 1 == 0 {
            0
        } else if b >> 31 != 0 {
            -1
        } else {
            1
        };
        g * sign as f32
    }

    /// `paramText`.
    pub fn param_text(param: i32, v: f32) -> String {
        let p = param.clamp(0, PARAM_COUNT as i32 - 1) as usize;
        let raw = raw_from_param(v, RAW_MIN[p], RAW_MAX[p]);
        match param {
            0 => format!("{raw}"),
            1 => format!(
                "{:.1} ms",
                (11.0f64.powf(raw as f64 / 1024.0) - 1.0) * 109.25 / 44.1
            ),
            3 => format!(
                "{:.1} ms",
                (11.0f64.powf(raw as f64 / 128.0) - 1.0) * 441.0 / 44.1
            ),
            6 | 7 => {
                let g = control_gain(raw);
                format!(
                    "{}{}",
                    if g < 0.0 { "-" } else { "" },
                    super::fastdist::db_text(g.abs() as f64)
                )
            }
            2 => format!("{}%", (100.0 * raw as f64 / 1024.0).round() as i32),
            _ => format!("{}%", (100.0 * raw as f64 / 128.0).round() as i32),
        }
    }
}

/// Fruity Flanger texts and control mapping
/// (`src/core/FlangusFastDist.h` / `FlangusFastDist.cpp` `namespace flangerfx`, param-text
/// half only; the engine is not ported here).
pub mod flanger {
    pub const PARAM_COUNT: usize = 12;
    /// A new instance's raw controls (all from 0).
    pub const DEFAULTS: [i32; PARAM_COUNT] =
        [0, 2000, 2000, 118, 0, 0, 23, 0, 1024, 3500, 3000, 2500];
    pub const RAW_MAX: [i32; PARAM_COUNT] =
        [1024, 5000, 5000, 360, 5000, 1024, 100, 1024, 1024, 5000, 5000, 5000];
    pub const PARAM_NAMES: [&str; PARAM_COUNT] = [
        "Delay",
        "Depth",
        "Rate",
        "Phase",
        "Damp",
        "Shape",
        "Feed",
        "Invert feed",
        "Invert wet",
        "Dry",
        "Wet",
        "Cross",
    ];

    pub type State = [i32; PARAM_COUNT];

    /// 0..1 -> FL raw control (`rawFrom`): `lo + lround(clamp(v, 0, 1) * (hi - lo))` in double.
    pub fn raw_from_param(v: f32, lo: i32, hi: i32) -> i32 {
        lo + ((v as f64).clamp(0.0, 1.0) * (hi - lo) as f64).round() as i32
    }

    /// FL raw control -> 0..1 (`norm`).
    pub fn param_from_raw(raw: i32, lo: i32, hi: i32) -> f32 {
        ((raw - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0)
    }

    /// The plugin's curve of a normalised control: `((k + 1)·v) / (k·v + 1)`.
    pub fn law(v: f32, k: f32) -> f32 {
        (((k as f64 + 1.0) * v as f64) / ((k * v) as f64 + 1.0)) as f32
    }

    /// `toParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        for (k, slot) in params.iter_mut().take(PARAM_COUNT).enumerate() {
            *slot = param_from_raw(state[k], 0, RAW_MAX[k]);
        }
    }

    /// `fromParams`.
    pub fn from_params(params: &[f32]) -> State {
        let mut state = [0; PARAM_COUNT];
        for (k, slot) in state.iter_mut().enumerate() {
            *slot = raw_from_param(params.get(k).copied().unwrap_or(0.0), 0, RAW_MAX[k]);
        }
        state
    }

    /// `paramName` ("" outside the controls).
    pub fn param_name(param: i32) -> &'static str {
        if (0..PARAM_COUNT as i32).contains(&param) {
            PARAM_NAMES[param as usize]
        } else {
            ""
        }
    }

    /// `paramText`.
    pub fn param_text(param: i32, v: f32) -> String {
        let p = param.clamp(0, PARAM_COUNT as i32 - 1) as usize;
        let raw = raw_from_param(v, 0, RAW_MAX[p]);
        let x = (raw as f64 / RAW_MAX[p] as f64) as f32;
        match param {
            0 | 1 => format!("{:.2} ms", (law(x, -0.8) * 20.0) as f64),
            2 => format!("{:.3} Hz", (law(x, -0.9) * 5.0) as f64),
            3 => format!("{raw}°"),
            7 | 8 => {
                if x > 0.5 {
                    "on".to_string()
                } else {
                    "off".to_string()
                }
            }
            _ => format!("{}%", (100.0 * x as f64).round() as i32),
        }
    }
}

/// Fruity Free Filter texts (`src/core/FruityFilters.cpp` `flfilter::freeFilterParamText`,
/// text half only; the engine is not ported here).
pub mod free_filter {
    pub const PARAM_COUNT: usize = 5;
    /// The seven filter types, in FL's control order.
    pub const TYPES: [&str; 7] =
        ["Low pass", "Band pass", "High pass", "Notch", "Low shelf", "Peaking", "High shelf"];

    /// `freeFreqHz`.
    pub fn freq_hz(x: f32) -> f32 {
        let e = ((x as f64) * 101.0f64.ln()).exp();
        (((e - 1.0) as f32) as f64 * 159.9 + 10.0) as f32
    }

    /// `freeFilterParamText`.
    pub fn param_text(param: i32, v: f32) -> String {
        let x = v.clamp(0.0, 1.0);
        match param {
            0 => {
                let t = (((x * 7.0) as f64 - 0.5).round_ties_even() as i32 + 1).clamp(1, 7);
                TYPES[(t - 1) as usize].to_string()
            }
            1 => format!("{} Hz", (freq_hz(x) as f64).round() as i32),
            2 => format!("{}%", ((x * 100.0) as f64).round() as i32),
            3 => format!("{:+.1} dB", (x * 36.0 - 18.0) as f64),
            4 => {
                if x >= 0.5 {
                    "On".to_string()
                } else {
                    "Off".to_string()
                }
            }
            _ => String::new(),
        }
    }
}

/// Fruity Limiter texts and control mapping
/// (`src/core/FruityDynamics.h` / `FruityDynamics.cpp` `namespace fldyn`, param-text half only;
/// the engine is not ported here).
pub mod limiter {
    pub const CONTROLS: usize = 18;
    /// The 18 controls plus the "ceiling exactly" menu option.
    pub const PARAM_COUNT: usize = CONTROLS + 1;
    pub const MIN: [i32; CONTROLS] =
        [0, 0, 0, 0, 1, 0, 1, 0, 0, -1000, -1000, 0, 0, 1, 0, 0, 0, 0];
    pub const MAX: [i32; CONTROLS] =
        [2000, 1000, 2000, 10000, 8, 10000, 8, 10000, 1000, 1000, 1000, 10000, 10000, 8, 10000, 1000, 1000, 10000];
    pub const DEFAULTS: [i32; CONTROLS] =
        [1000, 1000, 1000, 1115, 3, 5000, 3, 2882, 1000, 0, 0, 0, 6666, 1, 650, 1000, 0, 4187];
    pub const PARAM_NAMES: [&str; PARAM_COUNT] = [
        "Gain",
        "Saturation",
        "Ceiling",
        "Attack",
        "Attack curve",
        "Release",
        "Release curve",
        "Sustain",
        "Comp. threshold",
        "Ratio",
        "Knee",
        "Comp. attack",
        "Comp. release",
        "Comp. curve",
        "RMS window",
        "Gate gain",
        "Gate threshold",
        "Gate release",
        "Exact ceiling",
    ];

    /// FL's raw controls plus the "ceiling exactly" option.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub p: [i32; CONTROLS],
        pub exact_ceiling: bool,
    }

    impl Default for State {
        fn default() -> Self {
            State { p: DEFAULTS, exact_ceiling: false }
        }
    }

    /// FL raw control -> 0..1 (`normalised`).
    pub fn normalised(raw: i32, min: i32, max: i32) -> f32 {
        if max > min {
            (raw.clamp(min, max) - min) as f32 / (max - min) as f32
        } else {
            0.0
        }
    }

    /// 0..1 -> FL raw control (`raw`): `min + lround(clamp(v, 0, 1) * (max - min))`.
    pub fn raw(v: f32, min: i32, max: i32) -> i32 {
        min + ((v as f64).clamp(0.0, 1.0) * (max - min) as f64).round() as i32
    }

    /// `limiterToParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        for k in 0..CONTROLS {
            params[k] = normalised(state.p[k], MIN[k], MAX[k]);
        }
        params[CONTROLS] = if state.exact_ceiling { 1.0 } else { 0.0 };
    }

    /// The slot parameters back to a state (`readLimiter`).
    pub fn from_params(params: &[f32]) -> State {
        let mut state = State::default();
        for (k, slot) in state.p.iter_mut().enumerate() {
            *slot = raw(params.get(k).copied().unwrap_or(0.0), MIN[k], MAX[k]);
        }
        state.exact_ceiling = params.get(CONTROLS).copied().unwrap_or(0.0) >= 0.5;
        state
    }

    /// `limiterParamName` ("" outside the parameters).
    pub fn param_name(param: i32) -> &'static str {
        if (0..PARAM_COUNT as i32).contains(&param) {
            PARAM_NAMES[param as usize]
        } else {
            ""
        }
    }

    /// FL's normalised exponential law on a raw control (scale 1000), base 7 (`law7`).
    pub fn law7(v: i32) -> f32 {
        let x = v as f32 * 0.001f32;
        if x == 1.0 {
            return 1.0;
        }
        let ln7 = (7.0f64).ln() as f32;
        ((((x * ln7) as f64).exp() - 1.0) * (1.0f32 / 6.0) as f64) as f32
    }

    /// Same law with base 3 (`law3`).
    pub fn law3(v: i32) -> f32 {
        let x = v as f32 * 0.001f32;
        if x == 1.0 {
            return 1.0;
        }
        let ln3 = (3.0f64).ln() as f32;
        ((((x * ln3) as f64).exp() - 1.0) * 0.5f32 as f64) as f32
    }

    fn db_text(g: f32) -> String {
        if g <= 0.0 {
            "-inf dB".to_string()
        } else {
            format!("{:+.1} dB", 20.0 * (g as f64).log10())
        }
    }

    /// `limiterParamText`.
    pub fn param_text(param: i32, v: f32) -> String {
        if param == CONTROLS as i32 {
            return if v >= 0.5 { "on" } else { "off" }.to_string();
        }
        if param < 0 || param > CONTROLS as i32 {
            return String::new();
        }
        let r = raw(v, MIN[param as usize], MAX[param as usize]);
        let ms = |factor: f64| factor * 2.0 * (501.0f64.powf(r as f64 / 10000.0) - 1.0);
        match param {
            0 | 8 | 15 | 16 => db_text(law7(r)),
            1 | 2 => db_text(law3(r)),
            3 | 7 | 11 | 14 => format!("{:.1} ms", ms(1.0)),
            5 | 12 | 17 => format!("{:.1} ms", ms(2.0)),
            4 | 6 | 13 => format!("{r}"),
            9 if r > 0 => format!("{:.1}:1", 1.0 + 0.38 * (51.0f64.powf(r as f64 / 1000.0) - 1.0)),
            9 => format!("1:{:.2}", 1.0 + 0.06 * (51.0f64.powf(-r as f64 / 1000.0) - 1.0)),
            10 => format!("{:.1}%", r as f64 / 10.0),
            _ => String::new(),
        }
    }
}

/// Fruity Compressor texts and control mapping
/// (`src/core/FruityDynamics.h` / `FruityDynamics.cpp` `namespace fldyn`, param-text half only;
/// the engine is not ported here).
pub mod compressor {
    use super::limiter::{normalised, raw};

    pub const CONTROLS: usize = 6;
    /// The 6 controls plus the look-ahead flag (latency report only).
    pub const PARAM_COUNT: usize = CONTROLS + 1;
    pub const MIN: [i32; CONTROLS] = [-600, 4, -300, 0, 1, 0];
    pub const MAX: [i32; CONTROLS] = [0, 300, 300, 4000, 4000, 7];
    pub const DEFAULTS: [i32; CONTROLS] = [0, 10, 0, 150, 200, 0];
    pub const PARAM_NAMES: [&str; PARAM_COUNT] =
        ["Threshold", "Ratio", "Gain", "Attack", "Release", "Type", "Look-ahead"];
    /// The eight release modes of `Type`.
    pub const TYPES: [&str; 8] =
        ["Hard", "Medium", "Vintage", "Soft", "Hard/R", "Medium/R", "Vintage/R", "Soft/R"];

    /// FL's raw controls plus the look-ahead flag.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub p: [i32; CONTROLS],
        pub lookahead: bool,
    }

    impl Default for State {
        fn default() -> Self {
            State { p: DEFAULTS, lookahead: true }
        }
    }

    /// `compressorToParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        for k in 0..CONTROLS {
            params[k] = normalised(state.p[k], MIN[k], MAX[k]);
        }
        params[CONTROLS] = if state.lookahead { 1.0 } else { 0.0 };
    }

    /// The slot parameters back to a state (the engine's read path).
    pub fn from_params(params: &[f32]) -> State {
        let mut state = State::default();
        for (k, slot) in state.p.iter_mut().enumerate() {
            *slot = raw(params.get(k).copied().unwrap_or(0.0), MIN[k], MAX[k]);
        }
        state.lookahead = params.get(CONTROLS).copied().unwrap_or(0.0) >= 0.5;
        state
    }

    /// `compressorParamName` ("" outside the parameters).
    pub fn param_name(param: i32) -> &'static str {
        if (0..PARAM_COUNT as i32).contains(&param) {
            PARAM_NAMES[param as usize]
        } else {
            ""
        }
    }

    /// `compressorParamText`.
    pub fn param_text(param: i32, v: f32) -> String {
        if param == CONTROLS as i32 {
            return if v >= 0.5 { "on" } else { "off" }.to_string();
        }
        if param < 0 || param > CONTROLS as i32 {
            return String::new();
        }
        let r = raw(v, MIN[param as usize], MAX[param as usize]);
        match param {
            0 | 2 => format!("{:+.1} dB", r as f64 / 10.0),
            1 => format!("{:.1}:1", r as f64 / 10.0),
            3 => format!("{:.1} ms", r as f64 / 10.0),
            4 => format!("{r} ms"),
            5 => TYPES[r.clamp(0, 7) as usize].to_string(),
            _ => String::new(),
        }
    }
}

/// Fruity WaveShaper texts and control mapping
/// (`src/core/FruityShapers.h` / `FruityShapers.cpp` `namespace flshape`, param-text half
/// only; the curve table and engine are not ported here).
pub mod wave_shaper {
    use super::limiter::{normalised, raw};

    pub const PARAM_COUNT: usize = 8;
    /// FL control ranges of the first four parameters (the rest are switches).
    pub const RANGES: [(i32, i32); 4] = [(64, 192), (0, 128), (0, 128), (0, 4)];
    pub const PARAM_NAMES: [&str; PARAM_COUNT] = [
        "Pre amp",
        "Mix",
        "Post gain",
        "Oversampling",
        "HQ",
        "Smooth",
        "Center",
        "Unipolar",
    ];

    /// FL's raw controls of the four knobs plus the four switches.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub p: [i32; 4],
        pub hq: bool,
        pub smooth: bool,
        pub center: bool,
        pub unipolar: bool,
    }

    impl Default for State {
        fn default() -> Self {
            State { p: [128, 128, 128, 0], hq: false, smooth: false, center: false, unipolar: false }
        }
    }

    /// `waveShaperToParams` (the curve's points are not part of the controls).
    pub fn to_params(state: &State, params: &mut [f32]) {
        for k in 0..4 {
            params[k] = normalised(state.p[k], RANGES[k].0, RANGES[k].1);
        }
        params[4] = if state.hq { 1.0 } else { 0.0 };
        params[5] = if state.smooth { 1.0 } else { 0.0 };
        params[6] = if state.center { 1.0 } else { 0.0 };
        params[7] = if state.unipolar { 1.0 } else { 0.0 };
    }

    /// The slot parameters back to a state.
    pub fn from_params(params: &[f32]) -> State {
        let mut state = State::default();
        for (k, slot) in state.p.iter_mut().enumerate() {
            *slot = raw(params.get(k).copied().unwrap_or(0.0), RANGES[k].0, RANGES[k].1);
        }
        let on = |k: usize| params.get(k).copied().unwrap_or(0.0) >= 0.5;
        state.hq = on(4);
        state.smooth = on(5);
        state.center = on(6);
        state.unipolar = on(7);
        state
    }

    /// `waveShaperParamName` ("" outside the parameters).
    pub fn param_name(param: i32) -> &'static str {
        if (0..PARAM_COUNT as i32).contains(&param) {
            PARAM_NAMES[param as usize]
        } else {
            ""
        }
    }

    /// `waveShaperParamText`.
    pub fn param_text(param: i32, v: f32) -> String {
        match param {
            0 => {
                let s0 = raw(v, 64, 192) as f32 * 0.007_812_5f32;
                let g = (((s0 as f64) * 4.0f64.ln()).exp() - 1.0) / 3.0;
                format!("{:+.1} dB", 20.0 * g.log10())
            }
            1 => format!("{}%", (raw(v, 0, 128) as f64 * 100.0 / 128.0).round() as i32),
            2 => {
                let g = super::fastdist::level_law(raw(v, 0, 128) as f32 * 0.007_812_5f32);
                if g <= 0.0 {
                    "-inf dB".to_string()
                } else {
                    format!("{:+.1} dB", 20.0 * (g as f64).log10())
                }
            }
            3 => {
                let k = raw(v, 0, 4);
                if k == 0 {
                    "Off".to_string()
                } else {
                    format!("x{}", 1 << k)
                }
            }
            _ => {
                if v >= 0.5 {
                    "On".to_string()
                } else {
                    "Off".to_string()
                }
            }
        }
    }
}

/// Fruity Soft Clipper texts and control mapping
/// (`src/core/FruityShapers.h` / `FruityShapers.cpp` `namespace flshape`, param-text half
/// only; the engine is not ported here).
pub mod soft_clipper {
    use super::limiter::{normalised, raw};

    pub const PARAM_COUNT: usize = 2;
    pub const RANGES: [(i32, i32); PARAM_COUNT] = [(1, 127), (0, 160)];
    pub const PARAM_NAMES: [&str; PARAM_COUNT] = ["Threshold", "Post"];

    /// FL's raw controls (defaults of a new instance).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub threshold: i32,
        pub post: i32,
    }

    impl Default for State {
        fn default() -> Self {
            State { threshold: 100, post: 128 }
        }
    }

    /// `softClipperToParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        params[0] = normalised(state.threshold, RANGES[0].0, RANGES[0].1);
        params[1] = normalised(state.post, RANGES[1].0, RANGES[1].1);
    }

    /// `softClipperFromParams`.
    pub fn from_params(params: &[f32]) -> State {
        State {
            threshold: raw(params.first().copied().unwrap_or(0.0), RANGES[0].0, RANGES[0].1),
            post: raw(params.get(1).copied().unwrap_or(0.0), RANGES[1].0, RANGES[1].1),
        }
    }

    /// `softClipperParamName` ("" outside the parameters).
    pub fn param_name(param: i32) -> &'static str {
        if (0..PARAM_COUNT as i32).contains(&param) {
            PARAM_NAMES[param as usize]
        } else {
            ""
        }
    }

    /// `softClipperParamText`.
    pub fn param_text(param: i32, v: f32) -> String {
        if param == 0 {
            let r = raw(v, RANGES[0].0, RANGES[0].1);
            format!("{:.1} dB", 20.0 * (r as f64 / 128.0).log10())
        } else {
            let g = super::fastdist::level_law(raw(v, RANGES[1].0, RANGES[1].1) as f32 * 0.007_812_5f32);
            if g <= 0.0 {
                "-inf dB".to_string()
            } else {
                format!("{:+.1} dB", 20.0 * (g as f64).log10())
            }
        }
    }
}

/// Fruity Multiband Compressor texts and control mapping
/// (`src/core/FruityMultiband.h` / `FruityMultiband.cpp` `namespace flmb`, param-text half
/// only; the engine is not ported here).
pub mod multiband {
    use super::limiter::{normalised, raw};

    pub const PARAM_COUNT: usize = 28;
    pub const MIN: [i32; PARAM_COUNT] = [
        0, 0, 0, 0, 20, 0, 0, 0, 1, 100, 0, 0, 20, 20, 0, 0, 0, 1, 100, 0, 0, 20, 0, 0, 0, 1, 100, 0,
    ];
    pub const MAX: [i32; PARAM_COUNT] = [
        65536, 1, 1, 2, 20000, 65536, 65536, 65536, 1000, 10000, 65536, 2, 20000, 20000, 65536, 65536,
        65536, 1000, 10000, 65536, 2, 20000, 65536, 65536, 65536, 1000, 10000, 65536,
    ];
    pub const DEFAULTS: [i32; PARAM_COUNT] = [
        32768, 0, 0, 0, 17000, 21845, 45875, 32768, 100, 1000, 52429, 0, 17000, 6500, 21845, 48875,
        32768, 100, 1000, 52429, 0, 6500, 21845, 45875, 32768, 100, 1000, 52429,
    ];
    pub const PARAM_NAMES: [&str; PARAM_COUNT] = [
        "Output gain", "Limiter", "Linear phase",
        "High mode", "High crossover", "High gain", "High threshold", "High ratio",
        "High attack", "High release", "High knee",
        "Mid mode", "Mid upper crossover", "Mid lower crossover", "Mid gain",
        "Mid threshold", "Mid ratio", "Mid attack", "Mid release", "Mid knee",
        "Low mode", "Low crossover", "Low gain", "Low threshold", "Low ratio",
        "Low attack", "Low release", "Low knee",
    ];

    /// FL's 28 raw controls.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub c: [i32; PARAM_COUNT],
    }

    impl Default for State {
        fn default() -> Self {
            State { c: DEFAULTS }
        }
    }

    /// `toParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        for k in 0..PARAM_COUNT {
            params[k] = normalised(state.c[k], MIN[k], MAX[k]);
        }
    }

    /// The slot parameters back to a state.
    pub fn from_params(params: &[f32]) -> State {
        let mut state = State::default();
        for (k, slot) in state.c.iter_mut().enumerate() {
            *slot = raw(params.get(k).copied().unwrap_or(0.0), MIN[k], MAX[k]);
        }
        state
    }

    /// `paramName` ("" outside the parameters).
    pub fn param_name(param: i32) -> &'static str {
        if (0..PARAM_COUNT as i32).contains(&param) {
            PARAM_NAMES[param as usize]
        } else {
            ""
        }
    }

    fn db_text(g: f64) -> String {
        if g <= 0.0 {
            "-inf dB".to_string()
        } else {
            format!("{:+.1} dB", 20.0 * g.log10())
        }
    }

    /// `paramText`.
    pub fn param_text(param: i32, v: f32) -> String {
        if param < 0 || param >= PARAM_COUNT as i32 {
            return String::new();
        }
        let r = raw(v, MIN[param as usize], MAX[param as usize]);
        let x = (r - MIN[param as usize]) as f64 / (MAX[param as usize] - MIN[param as usize]) as f64;
        match param {
            0 => db_text(4.0f64.powf(x) - 1.0),
            1 | 2 => if r != 0 { "on" } else { "off" }.to_string(),
            3 | 11 | 20 => match r {
                0 => "compress",
                1 => "off",
                _ => "bypass",
            }
            .to_string(),
            4 | 12 | 13 | 21 => format!("{:.0} Hz", 19981.0f64.powf(x.sqrt()) + 19.0),
            5 | 14 | 22 => db_text(8.0f64.powf(x) - 1.0),
            6 | 15 | 23 => format!("{:.1} dB", 60.0 * x - 60.0),
            7 | 16 | 24 => format!("{:.0}%", 100.0 * x),
            8 | 17 | 25 => format!("{:.1} ms", 1000.0 * (x * 0.1 + 5.882_352_941_176_471e-05)),
            9 | 18 | 26 => format!("{:.0} ms", 1000.0 * (x * 0.99 + 0.01)),
            10 | 19 | 27 => format!("{:.0}%", 100.0 * x),
            _ => String::new(),
        }
    }

    /// The "Output gain" text alone: FL's `db(4^v − 1)` law.
    pub fn output_gain_text(v: f32) -> String {
        param_text(0, v)
    }
}

/// Fruity Delay Bank global-control texts
/// (`src/core/FruityDelayBank.h` / `FruityDelayBank.cpp` `namespace fldbank`,
/// `globalText` half only; the banks' state controls and the engine are not ported here).
pub mod delay_bank {
    pub const PARAM_COUNT: usize = 4;
    pub const RAW_MAX: i32 = 128;
    pub const PARAM_NAMES: [&str; PARAM_COUNT] = ["Dry", "Output", "Input", "Feedback"];

    /// FL's four global raw controls.
    pub type State = [i32; PARAM_COUNT];

    /// 0..1 -> FL raw control: `clamp(lround(v * 128), 0, 128)`.
    pub fn raw_from_param(v: f32) -> i32 {
        ((v * 128.0).round() as i32).clamp(0, RAW_MAX)
    }

    /// FL raw control -> 0..1 (the slot stores `raw / 128`).
    pub fn param_from_raw(raw: i32) -> f32 {
        raw.clamp(0, RAW_MAX) as f32 / RAW_MAX as f32
    }

    pub fn to_params(state: &State, params: &mut [f32]) {
        for (k, slot) in params.iter_mut().take(PARAM_COUNT).enumerate() {
            *slot = param_from_raw(state[k]);
        }
    }

    pub fn from_params(params: &[f32]) -> State {
        let mut state = [0; PARAM_COUNT];
        for (k, slot) in state.iter_mut().enumerate() {
            *slot = raw_from_param(params.get(k).copied().unwrap_or(0.0));
        }
        state
    }

    /// `globalName` ("" outside the four controls).
    pub fn param_name(param: i32) -> &'static str {
        if (0..PARAM_COUNT as i32).contains(&param) {
            PARAM_NAMES[param as usize]
        } else {
            ""
        }
    }

    /// FL's volume law: the L11 level law at `raw / 128`.
    pub fn volume(raw: i32) -> f32 {
        super::fastdist::level_law(raw as f32 * 0.007_812_5f32)
    }

    /// `globalText`.
    pub fn param_text(param: i32, v: f32) -> String {
        let raw = raw_from_param(v);
        if param == 3 {
            format!("{}%", (raw as f64 * 100.0 / 128.0).round() as i32)
        } else {
            let g = volume(raw);
            if g <= 0.0 {
                "-inf dB".to_string()
            } else {
                format!("{:.1} dB", 20.0 * (g as f64).log10())
            }
        }
    }
}

/// Hardcore texts and slot mapping
/// (`src/core/HardcoreFx.h` / `HardcoreFx.cpp` `namespace hardcore`, param-text half only;
/// pedals, cabinet and engine are not ported here).
pub mod hardcore {
    pub const PARAM_COUNT: usize = 50;
    pub const NUM_BOXES: usize = 5;
    pub const PARAMS_PER_BOX: usize = 5;
    pub const NUM_CABINETS: i32 = 20;
    pub const NUM_PEDAL_TYPES: i32 = 11;
    pub const P_IN_LEVEL: i32 = 0;
    pub const P_OUT_LEVEL: i32 = 1;
    pub const P_EQ_ON: i32 = 2;
    pub const P_EQ_BAND: i32 = 3;
    pub const P_CABINET: i32 = 11;
    pub const P_BOX_PARAM: i32 = 13;
    pub const P_BOX_ON: i32 = 39;
    pub const P_BOX_TYPE: i32 = 45;
    pub const PEDAL_NAMES: [&str; 12] = [
        "Empty",
        "Distortion",
        "Chorus",
        "Flanger",
        "Phaser",
        "Reverb",
        "Delay",
        "Noise Gate",
        "Equalizer",
        "Compressor",
        "Modulator",
        "Tubedrive",
    ];

    /// `pedalName`.
    pub fn pedal_name(ty: i32) -> &'static str {
        if (0..=11).contains(&ty) {
            PEDAL_NAMES[ty as usize]
        } else {
            "Empty"
        }
    }

    /// FL's raw value -> the slot parameter (`toSlot`).
    pub fn to_slot(param: i32, raw: f32) -> f32 {
        if param == P_CABINET {
            ((raw as i32) as f32 / NUM_CABINETS as f32).clamp(0.0, 1.0)
        } else if (P_BOX_TYPE..P_BOX_TYPE + NUM_BOXES as i32).contains(&param) {
            ((raw as i32) as f32 / NUM_PEDAL_TYPES as f32).clamp(0.0, 1.0)
        } else {
            raw.clamp(0.0, 1.0)
        }
    }

    /// The slot parameter -> FL's raw value (`fromSlot`).
    pub fn from_slot(param: i32, v: f32) -> f32 {
        if param == P_CABINET {
            (v.clamp(0.0, 1.0) * NUM_CABINETS as f32).round()
        } else if (P_BOX_TYPE..P_BOX_TYPE + NUM_BOXES as i32).contains(&param) {
            (v.clamp(0.0, 1.0) * NUM_PEDAL_TYPES as f32).round()
        } else {
            v
        }
    }

    /// `paramName`.
    pub fn param_name(param: i32) -> String {
        if param == P_IN_LEVEL {
            "Input level".to_string()
        } else if param == P_OUT_LEVEL {
            "Output level".to_string()
        } else if param == P_EQ_ON {
            "EQ on".to_string()
        } else if (P_EQ_BAND..P_EQ_BAND + 8).contains(&param) {
            format!("EQ band {}", param - P_EQ_BAND + 1)
        } else if param == P_CABINET {
            "Cabinet".to_string()
        } else if (P_BOX_PARAM..P_BOX_PARAM + (NUM_BOXES * PARAMS_PER_BOX) as i32).contains(&param) {
            format!(
                "Box {} knob {}",
                (param - P_BOX_PARAM) / PARAMS_PER_BOX as i32 + 1,
                (param - P_BOX_PARAM) % PARAMS_PER_BOX as i32 + 1
            )
        } else if (P_BOX_ON..P_BOX_ON + NUM_BOXES as i32).contains(&param) {
            format!("Box {} on", param - P_BOX_ON + 1)
        } else if (P_BOX_TYPE..P_BOX_TYPE + NUM_BOXES as i32).contains(&param) {
            format!("Box {} pedal", param - P_BOX_TYPE + 1)
        } else {
            format!("(unused {param})")
        }
    }

    /// `paramText`.
    pub fn param_text(param: i32, v: f32) -> String {
        let raw = from_slot(param, v);
        if param == P_IN_LEVEL || param == P_OUT_LEVEL {
            format!("{:+.1} dB", 48.0 * raw as f64 - 24.0)
        } else if (P_EQ_BAND..P_EQ_BAND + 8).contains(&param) {
            let y = (raw as f64 - 0.5) * 2.0;
            format!("{:+.1} dB", (if y < 0.0 { -y * y } else { y * y }) * 18.0)
        } else if param == P_EQ_ON || (P_BOX_ON..P_BOX_ON + NUM_BOXES as i32).contains(&param) {
            if raw != 0.0 { "On" } else { "Off" }.to_string()
        } else if param == P_CABINET {
            let c = raw as i32;
            if c <= 0 {
                "None".to_string()
            } else {
                format!("Model {}", (b'A' + (c - 1) as u8) as char)
            }
        } else if (P_BOX_TYPE..P_BOX_TYPE + NUM_BOXES as i32).contains(&param) {
            pedal_name(raw as i32).to_string()
        } else {
            format!("{:.0}%", raw as f64 * 100.0)
        }
    }
}

/// Emphasis texts, raw mapping and engine values
/// (`src/core/EmphasisFx.h` / `EmphasisFx.cpp` `namespace emphasis`, param-text half only;
/// the limiter engine is not ported here).
pub mod emphasis {
    pub const PARAM_COUNT: usize = 16;
    pub const RAW_MIN: [i32; PARAM_COUNT] = [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    pub const RAW_MAX: [i32; PARAM_COUNT] =
        [1, 1, 4, 1, 1, 3, 10000, 10000, 10000, 10000, 1, 4, 9, 1, 1, 1];
    /// FL's "Default" preset.
    pub const RAW_DEFAULT: [i32; PARAM_COUNT] =
        [0, 0, 1, 0, 0, 0, 0, 10000, 10000, 9912, 0, 2, 7, 0, 1, 1];
    pub const MODES: [&str; 4] = ["Versatile", "Loud", "Transient", "Steady"];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub raw: [i32; PARAM_COUNT],
    }

    impl Default for State {
        fn default() -> Self {
            State { raw: RAW_DEFAULT }
        }
    }

    /// `rawValue`: the parameter's raw control, clamped to its range.
    pub fn raw_value(param: i32, v: f32) -> i32 {
        let k = param.clamp(0, PARAM_COUNT as i32 - 1) as usize;
        RAW_MIN[k] + (v.clamp(0.0, 1.0) * (RAW_MAX[k] - RAW_MIN[k]) as f32).round() as i32
    }

    /// `toParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        for k in 0..PARAM_COUNT {
            let (lo, hi) = (RAW_MIN[k], RAW_MAX[k]);
            params[k] = (((state.raw[k] - lo) as f64 / (hi - lo) as f64).clamp(0.0, 1.0)) as f32;
        }
    }

    pub fn from_params(params: &[f32]) -> State {
        let mut state = State::default();
        for (k, slot) in state.raw.iter_mut().enumerate() {
            *slot = raw_value(k as i32, params.get(k).copied().unwrap_or(0.0));
        }
        state
    }

    /// `engineValue`: what the front end sends to the engine for control `k` at raw `raw`.
    pub fn engine_value(k: i32, raw: i32) -> f32 {
        let k = k.clamp(0, PARAM_COUNT as i32 - 1) as usize;
        let raw = raw.clamp(RAW_MIN[k], RAW_MAX[k]);
        let x = (raw as f64 * (1.0 / 10000.0)) as f32;
        match k {
            2 => (raw - 1) as f32,
            6 => (x as f64 * 24.0) as f32,
            7 | 8 => x,
            9 => {
                let v = if x == 1.0 {
                    1.0
                } else {
                    ((((x * 2.397_895_34f32) as f64).exp() - 1.0) * 0.1f32 as f64) as f32
                };
                if !(v > 0.0) {
                    f32::NEG_INFINITY
                } else {
                    ((v as f64).ln() * 0.434_294_481_903_251_8 * 20.0) as f32
                }
            }
            _ => raw as f32,
        }
    }

    /// `paramText`.
    pub fn param_text(param: i32, v: f32) -> String {
        let raw = raw_value(param, v);
        match param {
            0 | 1 | 3 | 10 | 13 | 14 | 15 => {
                if raw != 0 { "On" } else { "Off" }.to_string()
            }
            2 | 12 => format!("{raw}"),
            4 => if raw != 0 { "M/S" } else { "L/R" }.to_string(),
            5 => MODES[raw.clamp(0, 3) as usize].to_string(),
            6 => format!("{:+.1} dB", engine_value(6, raw) as f64),
            7 => format!("{:.0}%", raw as f64 / 100.0),
            8 => {
                if raw == 0 {
                    "Off".to_string()
                } else {
                    format!("{:.0}%", raw as f64 / 100.0)
                }
            }
            9 => {
                let db = engine_value(9, raw);
                if !db.is_finite() {
                    "-inf dB".to_string()
                } else {
                    format!("{:.2} dB", db as f64)
                }
            }
            11 => {
                if raw == 0 {
                    "Off".to_string()
                } else {
                    format!("{}x", 1 << raw)
                }
            }
            _ => String::new(),
        }
    }
}

/// Transmitter texts, raw mapping and engine values
/// (`src/core/Transmitter.h` / `Transmitter.cpp` `namespace transmitter`, param-text half
/// only; the engine is not ported here).
pub mod transmitter {
    pub const PARAM_COUNT: usize = 42;
    // FL's parameter indices.
    pub const SENSITIVITY: i32 = 0;
    pub const HOLD: i32 = 1;
    pub const RELEASE: i32 = 2;
    pub const TRANSIENT_LEVEL: i32 = 3;
    pub const SUSTAIN_LEVEL: i32 = 4;
    pub const TRANSIENT_TILT: i32 = 5;
    pub const SUSTAIN_TILT: i32 = 6;
    pub const T_DIFF_MIX: i32 = 7;
    pub const T_DIFF_FEEDBACK: i32 = 8;
    pub const T_DIFF_DELAY: i32 = 9;
    pub const S_DIFF_MIX: i32 = 10;
    pub const S_DIFF_FEEDBACK: i32 = 11;
    pub const S_DIFF_DELAY: i32 = 12;
    pub const T_SAT_MIX: i32 = 13;
    pub const T_SAT_DRIVE: i32 = 14;
    pub const T_SAT_WARMTH: i32 = 15;
    pub const S_SAT_MIX: i32 = 16;
    pub const S_SAT_DRIVE: i32 = 17;
    pub const S_SAT_WARMTH: i32 = 18;
    pub const T_BOUNCE_MIX: i32 = 19;
    pub const T_BOUNCE_AMP_CURVE: i32 = 20;
    pub const T_BOUNCE_DELAY_CURVE: i32 = 21;
    pub const S_BOUNCE_MIX: i32 = 22;
    pub const S_BOUNCE_AMP_CURVE: i32 = 23;
    pub const S_BOUNCE_DELAY_CURVE: i32 = 24;
    pub const T_DELAY_MIX: i32 = 25;
    pub const T_DELAY_TIME: i32 = 26;
    pub const T_DELAY_SYNCED: i32 = 27;
    pub const T_DELAY_FEEDBACK: i32 = 28;
    pub const S_DELAY_MIX: i32 = 29;
    pub const S_DELAY_TIME: i32 = 30;
    pub const S_DELAY_SYNCED: i32 = 31;
    pub const S_DELAY_FEEDBACK: i32 = 32;
    pub const LOOKAHEAD: i32 = 33;
    pub const STEREO_LINK: i32 = 34;
    pub const MODE: i32 = 35;
    pub const TRANSIENT_ON: i32 = 36;
    pub const SUSTAIN_ON: i32 = 37;
    pub const TRANSIENT_EFFECT: i32 = 38;
    pub const SUSTAIN_EFFECT: i32 = 39;
    pub const T_DELAY_SYNC: i32 = 40;
    pub const S_DELAY_SYNC: i32 = 41;

    pub const RAW_DEFAULTS: [i32; PARAM_COUNT] = [
        7475, 1968, 1968, 8743, 8743, 5000, 5000, 10000, 9112, 0, 5000, 5051, 5000, 10000, 3333, 0,
        10000, 3342, 0, 10000, 5320, 5275, 10000, 4443, 4642, 10000, 3531, 144, 0, 10000, 3156, 240,
        0, 1, 1, 1, 1, 1, 0, 2, 0, 0,
    ];
    pub const SECTIONS: [&str; 6] = ["Saturation", "Bounce", "Diffusion", "Blur", "Delay", "Off"];
    pub const MODES: [&str; 3] = ["Smooth", "Balanced", "Dense"];

    /// `controlRange`: FL's raw range of control `k`.
    pub fn control_range(k: i32) -> (i32, i32) {
        if k < LOOKAHEAD {
            (0, 10000)
        } else if k == MODE {
            (0, 2)
        } else if k == TRANSIENT_EFFECT || k == SUSTAIN_EFFECT {
            (0, 5)
        } else {
            (0, 1)
        }
    }

    /// `rawFromParam`: LYNX 0..1 -> FL's raw control.
    pub fn raw_from_param(k: i32, v: f32) -> i32 {
        let (lo, hi) = control_range(k);
        lo + (v.clamp(0.0, 1.0) * (hi - lo) as f32).round() as i32
    }

    /// `paramFromRaw`: FL's raw control -> LYNX 0..1.
    pub fn param_from_raw(k: i32, raw: i32) -> f32 {
        let (lo, hi) = control_range(k);
        (raw.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32
    }

    fn curve(x: f64, lo: f64, hi: f64, c: f64) -> f64 {
        if x <= 0.0 {
            lo
        } else {
            lo + (hi - lo) * (x.ln() / c).exp()
        }
    }

    /// `engineValue`: FL's front-end mapping from a raw control to the engine's value.
    pub fn engine_value(k: i32, raw: i32) -> f32 {
        if k >= LOOKAHEAD {
            return raw as f32;
        }
        let x = raw.clamp(0, 10000) as f64 * 0.0001;
        match k {
            HOLD | RELEASE => curve(x, 1.0, 250.0, 1.0) as f32,
            TRANSIENT_LEVEL | SUSTAIN_LEVEL => curve(x, -120.0, 12.0, 4.0) as f32,
            TRANSIENT_TILT | SUSTAIN_TILT => curve(x, -6.0, 6.0, 1.0) as f32,
            T_DIFF_FEEDBACK | S_DIFF_FEEDBACK => curve(x, 0.0, 0.99, 1.0) as f32,
            T_DIFF_DELAY | S_DIFF_DELAY => 10.0f64.powf(x * 2.0 - 1.0) as f32,
            T_SAT_DRIVE | S_SAT_DRIVE => curve(x, 0.0, 18.0, 1.0) as f32,
            T_BOUNCE_AMP_CURVE | T_BOUNCE_DELAY_CURVE | S_BOUNCE_AMP_CURVE | S_BOUNCE_DELAY_CURVE => {
                curve(x, -1.0, 1.0, 1.0) as f32
            }
            T_DELAY_TIME | S_DELAY_TIME => curve(x, 0.001, 2.0, 0.5) as f32,
            T_DELAY_SYNCED | S_DELAY_SYNCED => (x * 16.0) as f32,
            _ => x as f32,
        }
    }

    /// FL's Default preset as slot parameters.
    pub fn defaults() -> [f32; PARAM_COUNT] {
        let mut p = [0.0f32; PARAM_COUNT];
        for (k, slot) in p.iter_mut().enumerate() {
            *slot = param_from_raw(k as i32, RAW_DEFAULTS[k]);
        }
        p
    }

    /// `syncedText`: the tempo-synced delay time as `steps:ticks`.
    pub fn synced_text(raw: i32) -> String {
        let x = raw.clamp(0, 10000) as f64 * 0.0001;
        let i = (x * 767.0 + 0.5).floor() as i32 + 1;
        format!("{}:{}", i / 48, i % 48)
    }

    /// `paramText`.
    pub fn param_text(k: i32, v: f32) -> String {
        let raw = raw_from_param(k, v);
        let e = engine_value(k, raw);
        match k {
            HOLD | RELEASE => format!("{:.1} ms", e),
            TRANSIENT_LEVEL | SUSTAIN_LEVEL | TRANSIENT_TILT | SUSTAIN_TILT | T_SAT_DRIVE
            | S_SAT_DRIVE => format!("{:.1} dB", e),
            T_DIFF_DELAY | S_DIFF_DELAY => format!("{:.2} s", e),
            T_DELAY_TIME | S_DELAY_TIME => format!("{:.3} s", e),
            T_DELAY_SYNCED | S_DELAY_SYNCED => synced_text(raw),
            MODE => MODES[raw.clamp(0, 2) as usize].to_string(),
            TRANSIENT_EFFECT | SUSTAIN_EFFECT => SECTIONS[raw.clamp(0, 5) as usize].to_string(),
            LOOKAHEAD | STEREO_LINK | TRANSIENT_ON | SUSTAIN_ON | T_DELAY_SYNC | S_DELAY_SYNC => {
                if raw != 0 { "On" } else { "Off" }.to_string()
            }
            _ => format!("{}%", (e as f64 * 100.0).round() as i32),
        }
    }
}

/// Fruity Delay 2 texts and control mapping
/// (`src/core/FruityDelay.h` / `FruityDelay.cpp` `namespace fldelay`, param-text half
/// only; the engine and state parsing are not ported here).
pub mod delay2 {
    pub const PARAM_COUNT: usize = 8;
    pub const MIN: [i32; PARAM_COUNT] = [-128, 0, 0, 0, 1, -512, 0, 0];
    pub const MAX: [i32; PARAM_COUNT] = [128, 160, 160, 127, 768, 512, 2, 128];
    pub const DEFAULTS: [i32; PARAM_COUNT] = [0, 128, 128, 64, 144, 0, 0, 128];
    pub const PARAM_NAMES: [&str; PARAM_COUNT] = [
        "Input pan",
        "Input volume",
        "Dry",
        "Feedback",
        "Time",
        "Stereo offset",
        "Mode",
        "Cutoff",
    ];

    /// FL's raw controls.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub v: [i32; PARAM_COUNT],
    }

    impl Default for State {
        fn default() -> Self {
            State { v: DEFAULTS }
        }
    }

    /// `rawOf`: 0..1 -> FL's raw control, rounded then clamped.
    pub fn raw_of(v: f32, lo: i32, hi: i32) -> i32 {
        ((v as f64 * (hi - lo) as f64 + lo as f64).round() as i32).clamp(lo, hi)
    }

    /// `delay2ToParams` (a plain range division, no clamp).
    pub fn to_params(state: &State, params: &mut [f32]) {
        for k in 0..PARAM_COUNT {
            params[k] = (state.v[k] - MIN[k]) as f32 / (MAX[k] - MIN[k]) as f32;
        }
    }

    pub fn from_params(params: &[f32]) -> State {
        let mut state = State::default();
        for (k, slot) in state.v.iter_mut().enumerate() {
            *slot = raw_of(params.get(k).copied().unwrap_or(0.0), MIN[k], MAX[k]);
        }
        state
    }

    /// `delay2ParamName` ("" outside the controls).
    pub fn param_name(param: i32) -> &'static str {
        if (0..PARAM_COUNT as i32).contains(&param) {
            PARAM_NAMES[param as usize]
        } else {
            ""
        }
    }

    /// `delay2ParamText`.
    pub fn param_text(param: i32, v: f32) -> String {
        let k = param.clamp(0, PARAM_COUNT as i32 - 1) as usize;
        let raw = raw_of(v, MIN[k], MAX[k]);
        match param {
            0 | 7 => format!("{}%", (raw as f64 / 1.28).round() as i32),
            1 | 2 => format!("{}%", (raw as f64 / 1.6 * 1.25).round() as i32),
            3 => format!("{}%", (raw as f64 / 1.27).round() as i32),
            4 => format!("{}:{:02}", raw / 48, raw % 48),
            5 => format!(
                "{:.1} ms",
                0.5 * (1001.0f64.powf(raw.abs() as f64 / 512.0) - 1.0)
                    * if raw < 0 { -1.0 } else { 1.0 }
            ),
            6 => match raw {
                0 => "Normal".to_string(),
                1 => "Invert".to_string(),
                _ => "Ping pong".to_string(),
            },
            _ => String::new(),
        }
    }
}

/// Frequency Splitter texts and derived control laws
/// (`src/core/FrequencySplitter.h` / `FrequencySplitter.cpp` `namespace fsplit`,
/// param-text half only; the engine and state parsing are not ported here).
pub mod frequency_splitter {
    pub const ENGINE_PARAMS: usize = 26;
    pub const OUTPUT_LOW: usize = 26;
    pub const OUTPUT_MID: usize = 27;
    pub const OUTPUT_HIGH: usize = 28;
    pub const SLOT_PARAMS: usize = 29;
    pub const SLOPES: [i32; 8] = [6, 12, 18, 24, 36, 48, 72, 96];
    pub const FFT_QUALITY_NAMES: [&str; 6] =
        ["Lowest", "Low", "Medium", "High", "Higher", "Highest"];

    /// `frequencyOf`: 30·2^(9.0589·v) Hz.
    pub fn frequency_of(v: f32) -> f32 {
        (2.0f64.powf((v * 9.058_894_157f32) as f64) as f32) * 30.0
    }

    /// `slopeOf`: the first 0.125 step above `v`, else 96 dB/oct.
    pub fn slope_of(v: f32) -> i32 {
        let mut edge = 0.0f32;
        for slope in SLOPES {
            edge += 0.125;
            if v < edge {
                return slope;
            }
        }
        96
    }

    /// `levelOf`: 0.5 = unity, 1 = +18 dB.
    pub fn level_of(v: f32) -> f32 {
        if v < 0.5 { v + v } else { (v - 0.5) * 13.886_564_255 + 1.0 }
    }

    /// `fftSize`.
    pub fn fft_size(quality: i32, rate: f32) -> i32 {
        let base = 512i32 << quality.clamp(0, 7);
        if rate < 44100.0 {
            return base / 2;
        }
        let e = ((rate as f64 * 2.267_573_696_145_124_8e-05).ln() * 1.442_695_040_888_963_4
            + 0.5) as i32;
        (base << e.clamp(0, 7)).min(65536)
    }

    /// `paramText`.
    pub fn param_text(param: i32, v: f32) -> String {
        if param == 0 || param == 1 {
            format!("{:.1} Hz", frequency_of(v))
        } else if param == 2 || param == 3 {
            format!("{} dB/oct", slope_of(v))
        } else if param == 4 {
            if (v * 1.998) as i32 == 0 { "Normal" } else { "FFT" }.to_string()
        } else if param == 5 {
            if v < 0.5 { "2" } else { "3" }.to_string()
        } else if param == 6 {
            let q = ((v * 5.994) as i32).clamp(0, 5);
            format!("{} ({} samples)", FFT_QUALITY_NAMES[q as usize], fft_size(q, 44100.0))
        } else if param == 7 {
            format!("{:.1} ms", (10.0f32.powf(v + v) * 2.0f32) as f64)
        } else if (8..14).contains(&param) {
            let g = level_of(v);
            if g == 0.0 {
                "-inf dB".to_string()
            } else {
                format!("{:.1} dB", 20.0 * (g as f64).log10())
            }
        } else {
            if v >= 0.5 { "On" } else { "Off" }.to_string()
        }
    }
}

/// Transporter texts, raw mapping and engine values
/// (`src/core/TransporterFl.h` / `TransporterFl.cpp` `namespace transporter`, param-text
/// half only; the engine and state parsing are not ported here).
pub mod transporter {
    pub const NUM_CONTROLS: usize = 22;
    pub const PARAM_COUNT: usize = 25;
    pub const SOURCE_PARAM: i32 = 22;
    pub const STEREO_PARAM: i32 = 23;
    pub const SEND_PARAM: i32 = 24;
    pub const RAW_MIN: [i32; PARAM_COUNT] =
        [0, 0, 0, 0, 0, 0, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    pub const RAW_MAX: [i32; PARAM_COUNT] = [
        12800, 12800, 12800, 10000, 10000, 10000, 1024, 2000, 36, 1024, 1024, 1, 1, 3, 1, 1, 1, 1,
        1, 20, 21, 10000, 2, 1, 500,
    ];
    pub const NOTE_NAMES: [&str; 22] = [
        "1/1", "1/2", "1/4", "1/8", "1/16", "1/32", "1/1 dotted", "1/2 dotted", "1/4 dotted",
        "1/8 dotted", "1/16 dotted", "1/1 triplet", "1/2 triplet", "1/4 triplet", "1/8 triplet",
        "1/16 triplet", "1/1 quint.", "1/2 quint.", "1/4 quint.", "1/8 quint.", "1/16 quint.", "Off",
    ];

    /// FL's 22 controls plus the state's source, stereo and send settings.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub raw: [i32; NUM_CONTROLS],
        pub source: i32,
        pub stereo: i32,
        pub send_track: i32,
    }

    impl Default for State {
        fn default() -> Self {
            State {
                raw: [12800, 12800, 12800, 0, 0, 0, 512, 500, 8, 512, 512, 0, 0, 0, 0, 0, 0, 0, 0, 0, 21, 0],
                source: 2,
                stereo: 1,
                send_track: 0,
            }
        }
    }

    /// `toParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        let put = |k: usize, raw: i32, params: &mut [f32]| {
            params[k] = ((raw - RAW_MIN[k]) as f64 / (RAW_MAX[k] - RAW_MIN[k]) as f64) as f32;
        };
        for k in 0..NUM_CONTROLS {
            put(k, state.raw[k], params);
        }
        put(SOURCE_PARAM as usize, state.source, params);
        put(STEREO_PARAM as usize, state.stereo, params);
        put(SEND_PARAM as usize, state.send_track.clamp(0, RAW_MAX[SEND_PARAM as usize]), params);
    }

    /// `rawOf`: 0..1 -> FL's raw control.
    pub fn raw_of(param: i32, v: f32) -> i32 {
        let k = param.clamp(0, PARAM_COUNT as i32 - 1) as usize;
        RAW_MIN[k] + (v.clamp(0.0, 1.0) * (RAW_MAX[k] - RAW_MIN[k]) as f32).round() as i32
    }

    pub fn from_params(params: &[f32]) -> State {
        let mut state = State::default();
        for (k, slot) in state.raw.iter_mut().enumerate() {
            *slot = raw_of(k as i32, params.get(k).copied().unwrap_or(0.0));
        }
        state.source = raw_of(SOURCE_PARAM, params.get(22).copied().unwrap_or(0.0));
        state.stereo = raw_of(STEREO_PARAM, params.get(23).copied().unwrap_or(0.0));
        state.send_track = raw_of(SEND_PARAM, params.get(24).copied().unwrap_or(0.0));
        state
    }

    /// `engineValue`.
    pub fn engine_value(k: i32, raw: i32) -> f32 {
        let i = k.clamp(0, PARAM_COUNT as i32 - 1) as usize;
        let (lo, hi) = (RAW_MIN[i], RAW_MAX[i]);
        let norm =
            (((raw - lo) as f64 * (1.0 / (hi - lo) as f64)).clamp(0.0, 1.0)) as f32;
        match k {
            0..=2 => {
                if norm == 1.0 {
                    return 0.0;
                }
                let c = (((norm * 2.397_895_3f32) as f64).exp() - 1.0) * 0.1f32 as f64;
                if c <= 0.0 {
                    f32::NEG_INFINITY
                } else {
                    (c.log10() * 20.0) as f32
                }
            }
            3..=5 | 9 | 21 => norm,
            6 | 10 => ((norm as f64 - 0.5) * 2.0) as f32,
            7 => (norm as f64 * 1.98 + 0.02) as f32,
            8 => norm * 9.0 + 1.0,
            _ => raw as f32,
        }
    }

    /// `paramText`.
    pub fn param_text(param: i32, v: f32) -> String {
        let raw = raw_of(param, v);
        match param {
            0..=2 => {
                let db = engine_value(param, raw);
                if db.is_infinite() {
                    "-inf".to_string()
                } else {
                    format!("{:.1} dB", db)
                }
            }
            3..=5 | 9 | 21 => format!("{:.0}%", engine_value(param, raw) as f64 * 100.0),
            6 => {
                let x = engine_value(param, raw);
                if x < 0.0 {
                    format!("Auto-pan {:.0}%", x.abs() as f64 * 100.0)
                } else {
                    format!("{:.0}%", x.abs() as f64 * 100.0)
                }
            }
            7 => format!("{:.0} ms", engine_value(param, raw) as f64 * 1000.0),
            8 | 10 => format!("{:.2}", engine_value(param, raw)),
            13 => {
                const MODES: [&str; 4] = ["Auto", "Bouncing", "Adaptive", "Tempo"];
                MODES[raw.clamp(0, 3) as usize].to_string()
            }
            18 => if raw != 0 { "Deterministic" } else { "Probabilistic" }.to_string(),
            19 | 20 => NOTE_NAMES[raw.clamp(0, 21) as usize].to_string(),
            22 => {
                const SOURCES: [&str; 3] = ["Left", "Right", "Left + right"];
                SOURCES[raw.clamp(0, 2) as usize].to_string()
            }
            23 => if raw != 0 { "Stereo" } else { "Mono" }.to_string(),
            24 => {
                if raw <= 0 {
                    "None".to_string()
                } else {
                    format!("Insert {raw}")
                }
            }
            _ => if raw != 0 { "On" } else { "Off" }.to_string(),
        }
    }
}

/// Fruity Fast LP texts and control mapping
/// (`src/core/FruityFilters.h` / `FruityFilters.cpp` `namespace flfilter`, param-text half
/// only; the engine and state parsing are not ported here).
pub mod fast_lp {
    pub const PARAM_COUNT: usize = 2;
    pub const RAW_MAX: i32 = 1024;
    pub const PARAM_NAMES: [&str; PARAM_COUNT] = ["Cutoff", "Resonance"];

    /// FL's raw controls (a new instance: fully open, no resonance).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub cutoff: i32,
        pub reso: i32,
    }

    impl Default for State {
        fn default() -> Self {
            State { cutoff: 1024, reso: 0 }
        }
    }

    /// `fastLPToParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        params[0] = (state.cutoff.clamp(0, RAW_MAX) as f64 / RAW_MAX as f64) as f32;
        params[1] = (state.reso.clamp(0, RAW_MAX) as f64 / RAW_MAX as f64) as f32;
    }

    /// `fastLPFromParams`.
    pub fn from_params(params: &[f32]) -> State {
        let raw = |v: f32| (v.clamp(0.0, 1.0) as f64 * RAW_MAX as f64).round() as i32;
        State {
            cutoff: raw(params.first().copied().unwrap_or(0.0)),
            reso: raw(params.get(1).copied().unwrap_or(0.0)),
        }
    }

    /// `fastLPParamText`.
    pub fn param_text(param: i32, v: f32) -> String {
        if param == 0 || param == 1 {
            format!("{}%", (v.clamp(0.0, 1.0) * 100.0).round() as i32)
        } else {
            String::new()
        }
    }
}

/// Fruity Delay 3 texts, engine values and control mapping
/// (`src/core/FruityDelay.h` / `FruityDelay.cpp` `namespace fldelay`, param-text half
/// only; the engine and state parsing are not ported here).
pub mod delay3 {
    pub const PARAM_COUNT: usize = 26;
    pub const MIN: [i32; PARAM_COUNT] =
        [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, -3000, 0];
    pub const MAX: [i32; PARAM_COUNT] = [
        6000, 3, 1, 1, 768, 6000, 1000, 6000, 6000, 6000, 6000, 6000, 6000, 1, 6000, 3, 6000,
        6000, 6000, 6000, 6000, 60000, 6000, 6000, 3000, 6000,
    ];
    pub const DEFAULTS: [i32; PARAM_COUNT] = [
        6000, 1, 1, 0, 192, 3000, 500, 6000, 3000, 0, 0, 0, 0, 1, 3000, 0, 6000, 0, 0, 0, 0,
        60000, 6000, 6000, 0, 6000,
    ];
    pub const PARAM_NAMES: [&str; PARAM_COUNT] = [
        "Send", "Delay type", "Tempo sync", "Keep pitch", "Time", "Time R / pan", "Time smoothing",
        "Stereo spread", "Mod rate", "Mod amount", "Cutoff mod", "Diffusion", "Diffusion spread",
        "Saturation type", "Feedback", "Filter mode", "Cutoff", "Resonance", "Distortion", "Hardness",
        "Symmetry", "Rate reduce", "Bit reduce", "Wet", "Colour", "Dry",
    ];

    /// FL's raw controls.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub v: [i32; PARAM_COUNT],
    }

    impl Default for State {
        fn default() -> Self {
            State { v: DEFAULTS }
        }
    }

    /// `delay3EngineValue`: 0..1, except controls 2, 3 and 13, which go through raw.
    pub fn engine_value(control: i32, raw: i32) -> f32 {
        if control == 2 || control == 3 || control == 13 {
            return raw as f32;
        }
        if !(0..PARAM_COUNT as i32).contains(&control) {
            return 0.0;
        }
        let k = control as usize;
        let u = (raw - MIN[k]) as f64 * (1.0 / (MAX[k] - MIN[k]) as f64);
        u.clamp(0.0, 1.0) as f32
    }

    /// `delay3ToParams` (the raw control is clamped first).
    pub fn to_params(state: &State, params: &mut [f32]) {
        for k in 0..PARAM_COUNT {
            params[k] = (state.v[k].clamp(MIN[k], MAX[k]) - MIN[k]) as f32
                / (MAX[k] - MIN[k]) as f32;
        }
    }

    pub fn from_params(params: &[f32]) -> State {
        let mut state = State::default();
        for (k, slot) in state.v.iter_mut().enumerate() {
            *slot = super::delay2::raw_of(
                params.get(k).copied().unwrap_or(0.0),
                MIN[k],
                MAX[k],
            );
        }
        state
    }

    /// `delay3ParamName` ("" outside the controls).
    pub fn param_name(param: i32) -> &'static str {
        if (0..PARAM_COUNT as i32).contains(&param) {
            PARAM_NAMES[param as usize]
        } else {
            ""
        }
    }

    /// `delay3ParamText` (the bpm argument is unused).
    pub fn param_text(param: i32, v: f32) -> String {
        if param < 0 || param >= PARAM_COUNT as i32 {
            return String::new();
        }
        let raw = super::delay2::raw_of(v, MIN[param as usize], MAX[param as usize]);
        let u = engine_value(param, raw) as f64;
        match param {
            1 => match raw {
                0 => "Fake stereo".to_string(),
                1 => "True stereo".to_string(),
                2 => "Ping pong".to_string(),
                _ => "Off".to_string(),
            },
            2 | 3 => if raw != 0 { "On" } else { "Off" }.to_string(),
            4 => {
                let x = u * 0.94 + 0.06;
                let ms = ((x * x * x - 0.000216) * 1.000_216_046_666_079_9 * 0.999 + 0.001)
                    * 1000.0;
                let n = (767.0 * u + 0.5) as i32 + 1;
                format!("{}:{:02} ({:.0} ms unsynced)", n / 48, n % 48, ms)
            }
            13 => if raw != 0 { "Saturate" } else { "Limit" }.to_string(),
            15 => match raw {
                0 => "Low pass".to_string(),
                1 => "High pass".to_string(),
                2 => "Band pass".to_string(),
                _ => "Off".to_string(),
            },
            24 => format!("{:.0}%", u * 200.0 - 100.0),
            _ => format!("{:.0}%", u * 100.0),
        }
    }
}

/// Stereo Shaper texts and control mapping
/// (`src/core/StereoFx.h` / `StereoFx.cpp` `namespace stereofx`, param-text half only;
/// the engine and state parsing are not ported here).
pub mod stereo_shaper {
    pub const PARAM_COUNT: usize = 8;
    pub const MATRIX_RANGE: (i32, i32) = (-25600, 25600);
    pub const DELAY_RANGE: (i32, i32) = (-4096, 4096);

    /// FL's raw controls (a new instance).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub v: [i32; PARAM_COUNT],
    }

    impl Default for State {
        fn default() -> Self {
            State { v: [0, 12800, 12800, 0, 0, 0, 0, 0] }
        }
    }

    /// `toUnit`: clamp to the range, then divide.
    pub fn to_unit(raw: i32, lo: i32, hi: i32) -> f32 {
        (raw.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32
    }

    /// `fromUnit`: clamp 0..1, scale, round.
    pub fn from_unit(v: f32, lo: i32, hi: i32) -> i32 {
        lo + ((v as f64).clamp(0.0, 1.0) * (hi - lo) as f64).round() as i32
    }

    /// The knob law of the matrix gains: |g| = (3^|x| − 1)/2, exactly 1 at |x| = 1, with x's sign.
    pub fn matrix_gain(raw: i32) -> f32 {
        let x = (raw as f64 * 7.8125e-05) as f32;
        let a = x.abs();
        let g = if a != 1.0 {
            let ln3 = (3.0f64).ln() as f32;
            ((((a * ln3) as f64).exp() - 1.0) * 0.5f32 as f64) as f32
        } else {
            a
        };
        let s = if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 };
        g * s
    }

    /// The shared delay knob law: time in units of 10 µs, (1001^x − 1)·50.
    pub fn delay_units(x: f64) -> f32 {
        let xf = x as f32;
        let e = (((xf as f64) * 1001.0f64.ln()).exp() - 1.0) as f32;
        (e as f64 * 50.0) as f32
    }

    /// `shaperDelayUnits`.
    pub fn shaper_delay_units(raw: i32) -> f32 {
        delay_units(raw.abs() as f64 * 0.000_244_140_625)
    }

    /// `shaperPhaseHz`: all-pass frequency, 22 kHz … 10 Hz.
    pub fn shaper_phase_hz(raw: i32) -> f32 {
        let x = (1.0 - raw.abs() as f64 * 0.000_244_140_625) as f32;
        let e = (((x as f64) * 5001.0f64.ln()).exp() - 1.0) as f32;
        (e as f64 * 4.398 + 10.0) as f32
    }

    /// `stereoShaperToParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        for k in 0..4 {
            params[k] = to_unit(state.v[k], MATRIX_RANGE.0, MATRIX_RANGE.1);
        }
        for k in 4..6 {
            params[k] = to_unit(state.v[k], DELAY_RANGE.0, DELAY_RANGE.1);
        }
        params[6] = if state.v[7] > 0 { 1.0 } else { 0.0 };
        params[7] = 0.0;
    }

    /// `stereoShaperFromParams` (the send control has no slot parameter).
    pub fn from_params(params: &[f32]) -> State {
        let get = |k: usize| params.get(k).copied().unwrap_or(0.0);
        let mut v = [0; PARAM_COUNT];
        for (k, slot) in v.iter_mut().take(4).enumerate() {
            *slot = from_unit(get(k), MATRIX_RANGE.0, MATRIX_RANGE.1);
        }
        for k in 4..6 {
            v[k] = from_unit(get(k), DELAY_RANGE.0, DELAY_RANGE.1);
        }
        v[7] = if get(6) >= 0.5 { 1 } else { 0 };
        State { v }
    }

    /// `stereoShaperParamText`.
    pub fn param_text(param: i32, v: f32) -> String {
        let s = from_params(&[v; PARAM_COUNT]);
        match param {
            0..=3 => {
                let raw = s.v[param as usize];
                format!("{}%", (matrix_gain(raw) * 100.0).round() as i32)
            }
            4 => {
                if s.v[4] == 0 {
                    "off".to_string()
                } else {
                    format!(
                        "{} {:.1} ms",
                        if s.v[4] > 0 { "R" } else { "L" },
                        shaper_delay_units(s.v[4]) / 100.0
                    )
                }
            }
            5 => {
                if s.v[5] == 0 {
                    "off".to_string()
                } else {
                    format!(
                        "{} {:.0} Hz",
                        if s.v[5] > 0 { "R" } else { "L" },
                        shaper_phase_hz(s.v[5])
                    )
                }
            }
            6 => if s.v[7] != 0 { "post" } else { "pre" }.to_string(),
            7 => if v >= 0.5 { "difference" } else { "output" }.to_string(),
            _ => String::new(),
        }
    }
}

/// Stereo Enhancer texts and control mapping
/// (`src/core/StereoFx.h` / `StereoFx.cpp` `namespace stereofx`, param-text half only;
/// the engine and state parsing are not ported here).
pub mod stereo_enhancer {
    use super::stereo_shaper::{delay_units, from_unit, to_unit};

    pub const PARAM_COUNT: usize = 6;

    /// FL's raw controls (a new instance).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub pan: i32,
        pub volume: i32,
        pub separation: i32,
        pub delay: i32,
        pub post: i32,
        pub invert: i32,
    }

    impl Default for State {
        fn default() -> Self {
            State { pan: 0, volume: 256, separation: 0, delay: 0, post: 1, invert: 0 }
        }
    }

    /// `stereoEnhancerToParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        params[0] = to_unit(state.pan, -128, 128);
        params[1] = to_unit(state.volume, 0, 320);
        params[2] = to_unit(state.separation, -96, 96);
        params[3] = to_unit(state.delay, -512, 512);
        params[4] = if state.post > 0 { 1.0 } else { 0.0 };
        params[5] = to_unit(state.invert, 0, 2);
    }

    /// `stereoEnhancerFromParams`.
    pub fn from_params(params: &[f32]) -> State {
        let get = |k: usize| params.get(k).copied().unwrap_or(0.0);
        State {
            pan: from_unit(get(0), -128, 128),
            volume: from_unit(get(1), 0, 320),
            separation: from_unit(get(2), -96, 96),
            delay: from_unit(get(3), -512, 512),
            post: if get(4) >= 0.5 { 1 } else { 0 },
            invert: from_unit(get(5), 0, 2),
        }
    }

    /// The volume knob law: L11 at `raw / 256`, exactly 1 at the top.
    pub fn enhancer_volume(raw: i32) -> f32 {
        let x = raw as f32 * 0.003_906_25f32;
        if x == 1.0 {
            1.0
        } else {
            ((((x * 2.397_895_34f32) as f64).exp() - 1.0) * 0.1f32 as f64) as f32
        }
    }

    /// `enhancerDelayUnits`.
    pub fn enhancer_delay_units(raw: i32) -> f32 {
        delay_units(raw.abs() as f64 * 0.001_953_125)
    }

    /// `stereoEnhancerParamText`.
    pub fn param_text(param: i32, v: f32) -> String {
        let s = from_params(&[v; PARAM_COUNT]);
        match param {
            0 => format!(
                "{}% {}",
                s.pan.abs() * 100 / 128,
                if s.pan < 0 { "L" } else if s.pan > 0 { "R" } else { "" }
            ),
            1 => format!(
                "{:.1} dB",
                20.0 * (enhancer_volume(s.volume).max(1e-9f32) as f64).log10()
            ),
            2 => format!("{}%", s.separation * 100 / 96),
            3 => {
                if s.delay == 0 {
                    "off".to_string()
                } else {
                    format!(
                        "{} {:.1} ms",
                        if s.delay > 0 { "R" } else { "L" },
                        enhancer_delay_units(s.delay) / 100.0
                    )
                }
            }
            4 => if s.post != 0 { "post" } else { "pre" }.to_string(),
            5 => match s.invert {
                1 => "invert L".to_string(),
                2 => "invert R".to_string(),
                _ => "none".to_string(),
            },
            _ => String::new(),
        }
    }
}

/// Transient Processor texts and control mapping
/// (`src/core/StereoFx.h` / `StereoFx.cpp` `namespace stereofx`, param-text half only;
/// the engine and state parsing are not ported here).
pub mod transient_processor {
    use super::stereo_shaper::{from_unit, to_unit};

    pub const PARAM_COUNT: usize = 9;
    pub const MAX: [i32; PARAM_COUNT] = [160, 160, 160, 160, 2, 2, 160, 160, 1];

    /// FL's raw controls (a new instance).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub attack: i32,
        pub drive: i32,
        pub release: i32,
        pub gain: i32,
        pub attack_shape: i32,
        pub release_shape: i32,
        pub split: i32,
        pub balance: i32,
        pub on: i32,
    }

    impl Default for State {
        fn default() -> Self {
            State {
                attack: 80,
                drive: 0,
                release: 80,
                gain: 80,
                attack_shape: 1,
                release_shape: 1,
                split: 80,
                balance: 80,
                on: 1,
            }
        }
    }

    impl State {
        pub fn raw(&self) -> [i32; PARAM_COUNT] {
            [
                self.attack,
                self.drive,
                self.release,
                self.gain,
                self.attack_shape,
                self.release_shape,
                self.split,
                self.balance,
                self.on,
            ]
        }
    }

    /// `transientProcessorToParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        for (k, raw) in state.raw().into_iter().enumerate() {
            params[k] = to_unit(raw, 0, MAX[k]);
        }
    }

    /// `transientProcessorFromParams`.
    pub fn from_params(params: &[f32]) -> State {
        let raw = |k: usize| from_unit(params.get(k).copied().unwrap_or(0.0), 0, MAX[k]);
        State {
            attack: raw(0),
            drive: raw(1),
            release: raw(2),
            gain: raw(3),
            attack_shape: raw(4),
            release_shape: raw(5),
            split: raw(6),
            balance: raw(7),
            on: raw(8),
        }
    }

    /// `transientProcessorParamText`.
    pub fn param_text(param: i32, v: f32) -> String {
        if param < 0 || param > 8 {
            return String::new();
        }
        let k = param as usize;
        let raw = from_unit(v, 0, MAX[k]);
        let x = (raw as f64 / MAX[k] as f64) as f32 as f64;
        match param {
            0 | 2 => format!("{:.1}%", x * 200.0 - 100.0),
            1 => format!("{:.1} %", x * 100.0),
            3 => format!("{:.1} dB", (x - 0.5) * 18.0),
            4 | 5 => match raw {
                0 => "Sharp".to_string(),
                1 => "Mid".to_string(),
                _ => "Slow".to_string(),
            },
            6 => format!("{:.1} Hz", x * x * 995.0 + 5.0),
            7 => {
                let dry = (2.0 * (1.0 - x)).min(1.0);
                let wet = (2.0 * x).min(1.0);
                format!("{}% Dry/{}% Wet", (dry * 100.0) as i32, (wet * 100.0) as i32)
            }
            8 => if raw != 0 { "on" } else { "off" }.to_string(),
            _ => String::new(),
        }
    }
}

/// Spreader texts and control mapping
/// (`src/core/StereoFx.h` / `StereoFx.cpp` `namespace stereofx`, param-text half only;
/// the engine and state parsing are not ported here).
pub mod spreader {
    use super::stereo_shaper::{from_unit, to_unit};

    pub const PARAM_COUNT: usize = 5;
    pub const LO: [i32; PARAM_COUNT] = [0, -10000, 1000, 0, 0];
    pub const HI: [i32; PARAM_COUNT] = [10000, 10000, 1000000, 1, 1];

    /// FL's raw controls (a new instance).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub width: i32,
        pub separation: i32,
        pub low_bypass: i32,
        pub mono_bass: i32,
        pub enable: i32,
    }

    impl Default for State {
        fn default() -> Self {
            State { width: 5000, separation: 0, low_bypass: 10990, mono_bass: 0, enable: 1 }
        }
    }

    impl State {
        pub fn raw(&self) -> [i32; PARAM_COUNT] {
            [self.width, self.separation, self.low_bypass, self.mono_bass, self.enable]
        }
    }

    /// FL's normalised control value (double, clamped).
    pub fn spreader_unit(raw: i32, i: usize) -> f64 {
        ((raw - LO[i]) as f64 * (1.0 / (HI[i] - LO[i]) as f64)).clamp(0.0, 1.0)
    }

    /// The low-bypass control in Hz: 0…500 Hz over the first half, 500 Hz…10 kHz over the second, at least 10 Hz.
    pub fn spreader_low_hz(unit: f32) -> f32 {
        let mut x = unit as f64;
        let (mut lo, mut hi) = (0.0, 1000.0);
        if !(0.5 >= x) {
            x = (x - 0.5) * 2.0;
            lo = 500.0;
            hi = 10000.0;
        }
        let v = if x > 0.0 { x.ln().exp() } else { 0.0 };
        let hz = (lo + (hi - lo) * v) as f32;
        if hz.is_nan() || hz < 10.0 { 10.0 } else { hz }
    }

    /// `spreaderToParams`.
    pub fn to_params(state: &State, params: &mut [f32]) {
        for (k, raw) in state.raw().into_iter().enumerate() {
            params[k] = to_unit(raw, LO[k], HI[k]);
        }
    }

    /// `spreaderFromParams`.
    pub fn from_params(params: &[f32]) -> State {
        let raw = |k: usize| from_unit(params.get(k).copied().unwrap_or(0.0), LO[k], HI[k]);
        State {
            width: raw(0),
            separation: raw(1),
            low_bypass: raw(2),
            mono_bass: raw(3),
            enable: raw(4),
        }
    }

    /// `spreaderParamText`.
    pub fn param_text(param: i32, v: f32) -> String {
        if param < 0 || param > 4 {
            return String::new();
        }
        let k = param as usize;
        let raw = from_unit(v, LO[k], HI[k]);
        match param {
            0 | 1 => format!("{:.0}%", raw as f64 / 100.0),
            2 => format!("{:.0} Hz", spreader_low_hz(spreader_unit(raw, 2) as f32) as f64),
            _ => if raw != 0 { "on" } else { "off" }.to_string(),
        }
    }
}

/// Facet EQ texts and value laws
/// (`src/core/FacetEq.h` / `FacetEq.cpp` `namespace facet`, param-text half only; the
/// engine and state parsing are not ported here).
pub mod facet {
    pub const BANDS: i32 = 8;
    pub const FIELDS_PER_BAND: i32 = 5;
    pub const OUTPUT_PARAM: i32 = 40;
    pub const SCALE_PARAM: i32 = 41;
    pub const RANGE_PARAM0: i32 = 42;
    pub const THRESHOLD_PARAM0: i32 = 50;
    pub const ATTACK_PARAM: i32 = 58;
    pub const RELEASE_PARAM: i32 = 59;
    pub const PHASE_PARAM: i32 = 60;
    pub const SOLO_PARAM: i32 = 61;
    pub const DETECTOR_PARAM: i32 = 62;
    pub const ANALYZER_PARAM: i32 = 63;
    pub const POWER_PARAM0: i32 = 64;
    pub const PLACEMENT_PARAM0: i32 = 72;
    pub const AUTO_GAIN_PARAM: i32 = 80;
    pub const INVERT_PARAM: i32 = 81;
    pub const PAN_PARAM: i32 = 82;
    pub const PAN_MODE_PARAM: i32 = 83;
    pub const SPEC_RANGE_PARAM: i32 = 84;
    pub const SPEC_SPEED_PARAM: i32 = 85;
    pub const SPEC_TILT_PARAM: i32 = 86;
    pub const DISPLAY_RANGE_PARAM: i32 = 87;
    pub const CHARACTER_PARAM: i32 = 88;
    pub const RESOLUTION_PARAM: i32 = 89;
    pub const SPECTRAL_PARAM0: i32 = 90;
    pub const DENSITY_PARAM0: i32 = 98;
    pub const SPECTRAL_TILT_PARAM0: i32 = 106;
    pub const LISTEN_PARAM: i32 = 114;
    pub const TARGET_LEVEL_PARAM: i32 = 115;
    pub const CUT_LAW_PARAM: i32 = 116;
    pub const PARAM_COUNT: i32 = 117;

    pub const SHAPE_NAMES: [&str; 11] = [
        "Off", "Bell", "Low Shelf", "High Shelf", "Low Cut", "High Cut", "Notch", "Band Pass",
        "Tilt Shelf", "Flat Tilt", "All Pass",
    ];
    pub const SLOPES: [i32; 9] = [6, 12, 18, 24, 30, 36, 48, 72, 96];
    pub const PHASE_NAMES: [&str; 3] = ["Zero Latency", "Natural Phase", "Linear Phase"];
    pub const PLACEMENT_NAMES: [&str; 5] = ["Stereo", "Left", "Right", "Mid", "Side"];
    pub const RESOLUTION_NAMES: [&str; 5] = ["Low", "Medium", "High", "Very High", "Maximum"];
    pub const CHARACTER_NAMES: [&str; 3] = ["Clean", "Subtle", "Warm"];
    pub const ANALYZER_NAMES: [&str; 4] = ["Off", "Pre", "Post", "Pre + Post"];
    pub const SPEED_NAMES: [&str; 5] = ["Very slow", "Slow", "Medium", "Fast", "Very fast"];

    /// The band parameter index (`param`).
    pub fn param(band: i32, field: i32) -> i32 {
        band * FIELDS_PER_BAND + field
    }

    /// The shape index 0…10 (`shape`).
    pub fn shape_index(v: f32) -> usize {
        let k = (v * 16.0).round().clamp(0.0, 16.0) as i32;
        if k % 2 == 0 {
            return (k / 2) as usize;
        }
        if k == 1 && (v - 1.0 / 16.0).abs() < 0.02 {
            return 9;
        }
        if k == 3 && (v - 3.0 / 16.0).abs() < 0.02 {
            return 10;
        }
        (v * 8.0).round().clamp(0.0, 8.0) as usize
    }

    pub fn shape_name(v: f32) -> &'static str {
        SHAPE_NAMES[shape_index(v)]
    }

    pub fn hz(v: f32) -> f64 {
        10.0 * 3000.0f64.powf(v.clamp(0.0, 1.0) as f64)
    }

    pub fn gain_db(v: f32) -> f64 {
        (v as f64 - 0.5) * 60.0
    }

    pub fn q(v: f32) -> f64 {
        0.025 * 1600.0f64.powf(v.clamp(0.0, 1.0) as f64)
    }

    pub fn slope_db(v: f32) -> i32 {
        SLOPES[(v * 8.0).round().clamp(0.0, 8.0) as usize]
    }

    pub fn output_db(v: f32) -> f64 {
        (v as f64 - 0.5) * 48.0
    }

    pub fn gain_scale(v: f32) -> f64 {
        v as f64 * 2.0
    }

    pub fn range_db(v: f32) -> f64 {
        (v.clamp(0.0, 1.0) as f64 - 0.5) * 60.0
    }

    pub fn threshold_db(v: f32) -> f64 {
        -80.0 + 80.0 * v.clamp(0.0, 1.0) as f64
    }

    pub fn attack_ms(v: f32) -> f64 {
        0.25 * 200.0f64.powf(v.clamp(0.0, 1.0) as f64)
    }

    pub fn release_ms(v: f32) -> f64 {
        20.0 * 200.0f64.powf(v.clamp(0.0, 1.0) as f64)
    }

    pub fn phase_name(v: f32) -> &'static str {
        PHASE_NAMES[((v * 2.0).round() as i32).clamp(0, 2) as usize]
    }

    pub fn solo_band(v: f32) -> i32 {
        ((v * BANDS as f32).round() as i32).clamp(0, BANDS) - 1
    }

    pub fn placement_name(v: f32) -> &'static str {
        PLACEMENT_NAMES[((v * 4.0).round() as i32).clamp(0, 4) as usize]
    }

    pub fn pan_amount(v: f32) -> f64 {
        (v as f64 * 2.0 - 1.0).clamp(-1.0, 1.0)
    }

    pub fn analyzer_range_db(v: f32) -> f64 {
        60.0 + 30.0 * ((v * 2.0).round() as i32).clamp(0, 2) as f64
    }

    pub fn analyzer_speed(v: f32) -> i32 {
        ((v * 4.0).round() as i32).clamp(0, 4)
    }

    pub fn analyzer_tilt_db(v: f32) -> f64 {
        1.5 * ((v * 4.0).round() as i32).clamp(0, 4) as f64
    }

    pub fn display_range_db(v: f32) -> f64 {
        [3.0, 6.0, 12.0, 30.0][((v * 3.0).round() as i32).clamp(0, 3) as usize]
    }

    pub fn character_name(v: f32) -> &'static str {
        CHARACTER_NAMES[((v * 2.0).round() as i32).clamp(0, 2) as usize]
    }

    pub fn resolution_name(v: f32) -> &'static str {
        RESOLUTION_NAMES[((v.clamp(0.0, 1.0) * 4.0).round() as i32).clamp(0, 4) as usize]
    }

    pub fn listen_name(v: f32) -> &'static str {
        if v < 0.25 { "EQ" } else if v < 0.75 { "Source" } else { "Target" }
    }

    pub fn density(v: f32) -> f64 {
        (v as f64).clamp(0.0, 1.0)
    }

    /// `paramText`.
    pub fn param_text(p: i32, v: f32) -> String {
        if p == OUTPUT_PARAM {
            return format!("{:+.2} dB", output_db(v));
        }
        if p == SCALE_PARAM {
            return format!("{:.0}%", gain_scale(v) * 100.0);
        }
        if (RANGE_PARAM0..RANGE_PARAM0 + BANDS).contains(&p) {
            return format!("{:+.2} dB", range_db(v));
        }
        if (THRESHOLD_PARAM0..THRESHOLD_PARAM0 + BANDS).contains(&p) {
            return format!("{:.1} dB", threshold_db(v));
        }
        if p == ATTACK_PARAM {
            let ms = attack_ms(v);
            return if ms < 10.0 {
                format!("{ms:.2} ms")
            } else {
                format!("{ms:.1} ms")
            };
        }
        if p == RELEASE_PARAM {
            let ms = release_ms(v);
            return if ms < 1000.0 {
                format!("{ms:.0} ms")
            } else {
                format!("{:.2} s", ms / 1000.0)
            };
        }
        if p == PHASE_PARAM {
            return phase_name(v).to_string();
        }
        if p == SOLO_PARAM {
            let b = solo_band(v);
            return if b < 0 { "Off".to_string() } else { format!("Band {}", b + 1) };
        }
        if p == DETECTOR_PARAM {
            return if v >= 0.5 { "Sidechain" } else { "Input" }.to_string();
        }
        if p == ANALYZER_PARAM {
            return ANALYZER_NAMES[((v * 3.0).round() as i32).clamp(0, 3) as usize].to_string();
        }
        if (POWER_PARAM0..POWER_PARAM0 + BANDS).contains(&p) {
            return if v >= 0.5 { "Off" } else { "On" }.to_string();
        }
        if (PLACEMENT_PARAM0..PLACEMENT_PARAM0 + BANDS).contains(&p) {
            return placement_name(v).to_string();
        }
        if p == AUTO_GAIN_PARAM {
            return if v >= 0.5 { "On" } else { "Off" }.to_string();
        }
        if p == INVERT_PARAM {
            return if v >= 0.5 { "Inverted" } else { "Normal" }.to_string();
        }
        if p == PAN_PARAM {
            let a = pan_amount(v);
            return if a.abs() < 0.005 {
                "Centre".to_string()
            } else {
                format!("{} {:.0}%", if a < 0.0 { "L" } else { "R" }, a.abs() * 100.0)
            };
        }
        if p == PAN_MODE_PARAM {
            return if v >= 0.5 { "Mid/Side" } else { "Left/Right" }.to_string();
        }
        if p == SPEC_RANGE_PARAM {
            return format!("{:.0} dB", analyzer_range_db(v));
        }
        if p == SPEC_SPEED_PARAM {
            return SPEED_NAMES[analyzer_speed(v) as usize].to_string();
        }
        if p == SPEC_TILT_PARAM {
            return format!("{:.1} dB/oct", analyzer_tilt_db(v));
        }
        if p == DISPLAY_RANGE_PARAM {
            return format!("{:.0} dB", display_range_db(v));
        }
        if p == CHARACTER_PARAM {
            return character_name(v).to_string();
        }
        if p == RESOLUTION_PARAM {
            return resolution_name(v).to_string();
        }
        if (SPECTRAL_PARAM0..SPECTRAL_PARAM0 + BANDS).contains(&p) {
            return if v >= 0.5 { "Spectral" } else { "Off" }.to_string();
        }
        if (DENSITY_PARAM0..DENSITY_PARAM0 + BANDS).contains(&p) {
            return format!("{:.0}%", density(v) * 100.0);
        }
        if (SPECTRAL_TILT_PARAM0..SPECTRAL_TILT_PARAM0 + BANDS).contains(&p) {
            return if v >= 0.5 { "On" } else { "Off" }.to_string();
        }
        if p == LISTEN_PARAM {
            return listen_name(v).to_string();
        }
        if p == TARGET_LEVEL_PARAM {
            return if v >= 0.5 { "Matched" } else { "As is" }.to_string();
        }
        if p == CUT_LAW_PARAM {
            return if v >= 0.5 { "All sections" } else { "Top section" }.to_string();
        }
        match p % FIELDS_PER_BAND {
            0 => shape_name(v).to_string(),
            1 => {
                let f = hz(v);
                if f < 1000.0 {
                    format!("{f:.1} Hz")
                } else {
                    format!("{:.2} kHz", f / 1000.0)
                }
            }
            2 => format!("{:+.2} dB", gain_db(v)),
            3 => format!("{:.3}", q(v)),
            _ => format!("{} dB/oct", slope_db(v)),
        }
    }
}

/// Apex Limiter texts and value laws
/// (`src/core/ApexLimiter.h` / `ApexLimiter.cpp` `namespace apex`, param-text half only;
/// the limiter engine is not ported here).
pub mod apex {
    pub const PARAM_COUNT: i32 = 24;
    pub const P_GAIN: i32 = 0;
    pub const P_CEILING: i32 = 1;
    pub const P_LOOKAHEAD: i32 = 2;
    pub const P_RELEASE: i32 = 3;
    pub const P_STYLE: i32 = 4;
    pub const P_TRUE_PEAK: i32 = 5;
    pub const P_LINK: i32 = 6;
    pub const P_ATTACK: i32 = 7;
    pub const P_LINK_RELEASE: i32 = 8;
    pub const P_DITHER: i32 = 9;
    pub const P_SHAPING: i32 = 10;
    pub const P_UNITY: i32 = 11;
    pub const P_AUDITION: i32 = 12;
    pub const P_DC_FILTER: i32 = 13;
    pub const P_METER_SCALE: i32 = 14;
    pub const P_OVERSAMPLING: i32 = 15;
    pub const P_PEAK_METER: i32 = 16;
    pub const P_DISPLAY_MODE: i32 = 17;
    pub const P_LOUDNESS_RESET: i32 = 18;
    pub const P_SIDECHAIN: i32 = 19;
    pub const P_LOUDNESS_SHOWN: i32 = 20;
    pub const P_LOUDNESS_TARGET: i32 = 21;
    pub const P_LEVEL_THRESHOLD: i32 = 22;
    pub const P_LEVEL_ATTACK: i32 = 23;
    pub const MAX_LOOKAHEAD_MS: f64 = 5.0;
    pub const STYLE_NAMES: [&str; 8] =
        ["Clean", "Glue", "Punch", "Dynamic", "Dense", "Loud", "Bus", "Safe"];
    pub const DISPLAY_NAMES: [&str; 5] = ["Fast", "Slow", "Slow down", "Infinite", "Off"];
    pub const SHAPING_NAMES: [&str; 4] = ["None", "Basic", "Optimized", "Weighted"];
    pub const METER_SCALE_NAMES: [&str; 6] =
        ["-16 dB", "-32 dB", "-48 dB", "K-12", "K-14", "K-20"];

    pub fn gain_db(v: f32) -> f64 {
        v.clamp(0.0, 1.0) as f64 * 30.0
    }

    pub fn ceiling_db(v: f32) -> f64 {
        (v.clamp(0.0, 1.0) as f64 - 1.0) * 30.0
    }

    pub fn lookahead_ms(v: f32) -> f64 {
        v.clamp(0.0, 1.0) as f64 * MAX_LOOKAHEAD_MS
    }

    pub fn release_ms(v: f32) -> f64 {
        1000.0f64.powf(v.clamp(0.0, 1.0) as f64)
    }

    pub fn release_value(ms: f64) -> f32 {
        (ms.ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
    }

    pub fn style_name(v: f32) -> &'static str {
        STYLE_NAMES[((v * 7.0).round() as i32).clamp(0, 7) as usize]
    }

    pub fn attack_ms(v: f32) -> f64 {
        let x = v.clamp(0.0, 1.0) as f64;
        10000.0 * x * x * x * x
    }

    pub fn level_threshold_db(v: f32) -> f64 {
        -36.0 * v.clamp(0.0, 1.0) as f64
    }

    pub fn level_attack_ms(v: f32) -> f64 {
        0.1 * 1000.0f64.powf(v.clamp(0.0, 1.0) as f64)
    }

    pub fn dither_bits(v: f32) -> i32 {
        [0, 16, 18, 20, 22, 24][((v * 5.0).round() as i32).clamp(0, 5) as usize]
    }

    pub fn noise_shaping(v: f32) -> i32 {
        ((v * 3.0).round() as i32).clamp(0, 3)
    }

    pub fn meter_scale(v: f32) -> i32 {
        ((v * 5.0).round() as i32).clamp(0, 5)
    }

    pub fn oversampling_factor(v: f32) -> i32 {
        1 << ((v * 3.0).round() as i32).clamp(0, 3)
    }

    pub fn display_mode(v: f32) -> i32 {
        ((v * 4.0).round() as i32).clamp(0, 4)
    }

    pub fn loudness_target(v: f32) -> f64 {
        [-23.0, -18.0, -16.0, -14.0, -11.0, -9.0]
            [((v * 5.0).round() as i32).clamp(0, 5) as usize]
    }

    /// `paramText`.
    pub fn param_text(p: i32, v: f32) -> String {
        match p {
            P_GAIN => format!("+{:.1} dB", gain_db(v)),
            P_CEILING => format!("{:.1} dB", ceiling_db(v)),
            P_LOOKAHEAD => format!("{:.2} ms", lookahead_ms(v)),
            P_RELEASE => {
                let ms = release_ms(v);
                if ms >= 999.5 {
                    format!("{:.2} s", ms / 1000.0)
                } else if ms < 100.0 {
                    format!("{ms:.1} ms")
                } else {
                    format!("{ms:.0} ms")
                }
            }
            P_STYLE => style_name(v).to_string(),
            P_TRUE_PEAK | P_UNITY | P_AUDITION | P_DC_FILTER | P_SIDECHAIN | P_LOUDNESS_SHOWN => {
                if v >= 0.5 { "On" } else { "Off" }.to_string()
            }
            P_OVERSAMPLING => {
                let f = oversampling_factor(v);
                if f == 1 { "Off".to_string() } else { format!("{f}x") }
            }
            P_PEAK_METER => if v >= 0.5 { "True peak" } else { "Sample peak" }.to_string(),
            P_DISPLAY_MODE => DISPLAY_NAMES[display_mode(v) as usize].to_string(),
            P_LOUDNESS_RESET => "Reset".to_string(),
            P_LOUDNESS_TARGET => format!("{:.0} LUFS", loudness_target(v)),
            P_LEVEL_THRESHOLD => {
                let db = level_threshold_db(v);
                if db > -0.05 { "Off".to_string() } else { format!("{db:.1} dB") }
            }
            P_LEVEL_ATTACK => {
                let ms = level_attack_ms(v);
                if ms < 10.0 { format!("{ms:.2} ms") } else { format!("{ms:.1} ms") }
            }
            P_ATTACK => {
                let ms = attack_ms(v);
                if ms < 0.05 {
                    "0 ms".to_string()
                } else if ms < 10.0 {
                    format!("{ms:.2} ms")
                } else if ms < 1000.0 {
                    format!("{ms:.0} ms")
                } else {
                    format!("{:.2} s", ms / 1000.0)
                }
            }
            P_DITHER => {
                let bits = dither_bits(v);
                if bits == 0 { "Off".to_string() } else { format!("{bits} bits") }
            }
            P_SHAPING => SHAPING_NAMES[noise_shaping(v) as usize].to_string(),
            P_METER_SCALE => METER_SCALE_NAMES[meter_scale(v) as usize].to_string(),
            _ => format!("{:.0}%", v * 100.0),
        }
    }
}

/// Newtone / Newtime parameter text
/// (`src/core/NewtoneFx.h` / `NewtoneFx.cpp` `namespace newtonefx`, param-text half only;
/// the editors and engines are not ported here).
pub mod newtone {
    pub const PARAM_COUNT: usize = 1;

    /// `paramText`: [0] slave to host playback, on/off; "" outside.
    pub fn param_text(param: i32, v: f32) -> String {
        if param == 0 {
            if v >= 0.5 { "on" } else { "off" }.to_string()
        } else {
            String::new()
        }
    }

    /// `toParams`: the slave switch as the slot value.
    pub fn to_param(slave: bool) -> f32 {
        if slave { 1.0 } else { 0.0 }
    }

    pub fn from_param(v: f32) -> bool {
        v >= 0.5
    }
}

/// Fruity Filter texts and control mapping
/// (`src/core/FruityFilters.h` / `FruityFilters.cpp` `namespace flfilter`, param-text half
/// only; the engine and state parsing are not ported here).
pub mod fruity_filter {
    pub const PARAM_COUNT: usize = 7;

    /// FL's raw controls plus the CENTER option.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub raw: [i32; 6],
        pub center: bool,
    }

    impl Default for State {
        fn default() -> Self {
            State { raw: [1024, 205, 1024, 0, 512, 0], center: false }
        }
    }

    /// `filterToParams` (raw -> 0..1, no clamp beyond the stored range).
    pub fn to_params(state: &State, params: &mut [f32]) {
        for k in 0..5 {
            params[k] = (state.raw[k].clamp(0, 1024) as f64 / 1024.0) as f32;
        }
        params[5] = if state.raw[5] == 1 { 1.0 } else { 0.0 };
        params[6] = if state.center { 1.0 } else { 0.0 };
    }

    /// `filterFromParams`.
    pub fn from_params(params: &[f32]) -> State {
        let raw = |k: usize| {
            ((params.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0) as f64) * 1024.0).round() as i32
        };
        State {
            raw: [
                raw(0),
                raw(1),
                raw(2),
                raw(3),
                raw(4),
                if params.get(5).copied().unwrap_or(0.0) >= 0.5 { 1 } else { 0 },
            ],
            center: params.get(6).copied().unwrap_or(0.0) >= 0.5,
        }
    }

    /// `filterParamText`.
    pub fn param_text(param: i32, v: f32) -> String {
        let x = v.clamp(0.0, 1.0);
        if param == 0 {
            // the SVF coefficient f gives fc = fs/π · asin(f/2), shown at 44.1 kHz
            let a = ((x as f64 * 26.0f64.ln()).exp() - 1.0) as f32;
            let f = (a as f64 * 0.04) as f32 as f64;
            let hz = (44100.0 / std::f64::consts::PI * (f / 2.0).min(1.0).asin()).round() as i32;
            return format!("{hz} Hz");
        }
        if param == 1 || (2..=4).contains(&param) {
            return format!("{}%", (x * 100.0).round() as i32);
        }
        if param == 5 || param == 6 {
            return if x >= 0.5 { "On" } else { "Off" }.to_string();
        }
        String::new()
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

/// DVS timecode list/format tables (`src/core/Dvs.h` / `Dvs.cpp`, the pure-logic half:
/// the combo list, the five decoder formats and the register step; the position-table
/// `warm` and the streaming `Decoder` are not ported here).
pub mod dvs {
    pub const COMBO_COUNT: i32 = 9;
    pub const COMBO_NAMES: [&str; COMBO_COUNT as usize] = [
        "Off",
        "Serato Mk2, Side A",
        "Serato Mk2, Side B",
        "Serato CD",
        "Traktor Skratch Mk1, Side A",
        "Traktor Skratch Mk1, Side B",
        "Traktor Skratch Mk2, Side A",
        "Traktor Skratch Mk2, Side B",
        "Timecode CD",
    ];
    /// One sine-and-amplitude decoder format (`Dvs.h` `Format`).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Format {
        pub bits: i32,
        pub seed: u32,
        pub taps: u32,
        pub length: u32,
        pub resolution: i32,
        pub offset: f64,
        pub flags: u8,
    }
    const SERATO_A: Format = Format { bits: 20, seed: 0xa5411, taps: 0xa786c, length: 710000, resolution: 1000, offset: 25.7, flags: 0x00 };
    const SERATO_B: Format = Format { bits: 20, seed: 0xd76c6, taps: 0x9b0f2, length: 940000, resolution: 1000, offset: 8.5, flags: 0x00 };
    const SERATO_CD: Format = Format { bits: 20, seed: 0x30aef, taps: 0x34d54, length: 982000, resolution: 1000, offset: 0.0, flags: 0x00 };
    const TRAKTOR_A: Format = Format { bits: 23, seed: 0x759c41, taps: 0x410410, length: 1500001, resolution: 2000, offset: 0.0, flags: 0x70 };
    const TRAKTOR_B: Format = Format { bits: 23, seed: 0x53e4f7, taps: 0x410410, length: 2109993, resolution: 2000, offset: 0.0, flags: 0x70 };
    /// FL's list entry -> the state's timecode index (Off -> -1, Timecode CD -> 0).
    pub fn state_of_combo(combo: i32) -> i32 {
        if combo <= 0 || combo >= COMBO_COUNT { -1 } else if combo == COMBO_COUNT - 1 { 0 } else { combo }
    }
    pub fn combo_of_state(state: i32) -> i32 {
        if state == 0 { COMBO_COUNT - 1 } else if state >= 1 && state < COMBO_COUNT - 1 { state } else { 0 }
    }
    pub fn combo_name(combo: i32) -> &'static str {
        if combo >= 0 && combo < COMBO_COUNT { COMBO_NAMES[combo as usize] } else { COMBO_NAMES[0] }
    }
    /// The format of a state's timecode index (`None` when LYNX has no decoder for it).
    pub fn format(state: i32) -> Option<Format> {
        match state { 1 => Some(SERATO_A), 2 => Some(SERATO_B), 3 => Some(SERATO_CD), 4 => Some(TRAKTOR_A), 5 => Some(TRAKTOR_B), _ => None }
    }
    pub fn supported(state: i32) -> bool { format(state).is_some() }
    fn parity(mut x: u32) -> u32 { let mut p = 0u32; while x != 0 { p ^= x & 1; x >>= 1; } p }
    /// The register's next value (forwards), as the record spells it.
    pub fn next_state(state: u32, f: &Format) -> u32 {
        let mask = (1u32 << f.bits) - 1;
        ((state << 1) & mask) | parity(state & f.taps)
    }
}

/// Hardware insert texts and value laws (`src/core/HardwareInsert.h` `hwinsert::`,
/// pure-logic half only; the device engine, ping and `Song`-based routing scans are
/// not ported here).
pub mod hwinsert {
    pub const SEND: i32 = 0;
    pub const RETURN_GAIN: i32 = 1;
    pub const DRY_WET: i32 = 2;
    pub const INVERT: i32 = 3;
    pub const OUTPUT: i32 = 4;
    pub const OUTPUT_MONO: i32 = 5;
    pub const INPUT: i32 = 6;
    pub const INPUT_STEREO: i32 = 7;
    pub const ROUND_TRIP: i32 = 8;
    pub const PING: i32 = 9;
    pub const PARAM_COUNT: i32 = 10;
    pub const MAX_CHANNEL: i32 = 126;
    pub const MAX_ROUND_TRIP: i32 = 65535;
    /// Meter outputs (`controlOutput` indices).
    pub const SEND_PEAK: i32 = 2;
    pub const RETURN_PEAK: i32 = 3;
    pub const PING_STATE: i32 = 4;
    pub const PING_SAMPLES: i32 = 5;
    pub const PING_SERIAL: i32 = 6;
    pub const STATUS: i32 = 7;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum OutputMode { Stereo, MonoSum }
    pub fn db_of(v: f32) -> f32 { -24.0f32 + 48.0f32 * v.clamp(0.0, 1.0) }
    pub fn gain_of(v: f32) -> f32 { 10.0f32.powf(db_of(v) / 20.0) }
    pub fn db_value(db: f32) -> f32 { ((db + 24.0f32) / 48.0f32).clamp(0.0, 1.0) }
    pub fn channel_of(v: f32) -> i32 { ((v * 128.0f32).round() as i32).clamp(0, MAX_CHANNEL + 1) - 1 }
    pub fn channel_value(channel: i32) -> f32 {
        if channel < 0 { 0.0 } else { (channel.min(MAX_CHANNEL) + 1) as f32 / 128.0f32 }
    }
    pub fn round_trip_of(v: f32) -> i32 { ((v * 65536.0f32).round() as i32).clamp(0, MAX_ROUND_TRIP) }
    pub fn round_trip_value(samples: i32) -> f32 { samples.clamp(0, MAX_ROUND_TRIP) as f32 / 65536.0f32 }
    fn at(params: &[f32], i: i32) -> f32 { params.get(i as usize).copied().unwrap_or(0.0) }
    /// Routed both ways (an output and an input chosen).
    pub fn is_routed(params: &[f32]) -> bool { channel_of(at(params, OUTPUT)) >= 0 && channel_of(at(params, INPUT)) >= 0 }
    pub fn output_mode_of(params: &[f32]) -> OutputMode {
        if at(params, OUTPUT_MONO) >= 0.5 { OutputMode::MonoSum } else { OutputMode::Stereo }
    }
    /// The device setup key the round trip was measured for, kept in the slot's state bytes
    /// (`setup=` prefix; empty when absent).
    pub fn measured_setup(state: &[u8]) -> String {
        match state.strip_prefix(b"setup=") { Some(rest) => String::from_utf8_lossy(rest).into_owned(), None => String::new() }
    }
    pub fn set_measured_setup(state: &mut Vec<u8>, key: &str) {
        state.clear();
        state.extend_from_slice(b"setup=");
        state.extend_from_slice(key.as_bytes());
    }
    pub fn param_text(param: i32, v: f32) -> String {
        match param {
            SEND | RETURN_GAIN => format!("{:+.1} dB", db_of(v) as f64),
            DRY_WET => format!("{}%", (v * 100.0f32).round() as i32),
            INVERT => if v >= 0.5 { "Inverted" } else { "Normal" }.to_string(),
            OUTPUT | INPUT => {
                let c = channel_of(v);
                if c >= 0 { format!("{} {}", if param == OUTPUT { "Out" } else { "In" }, c + 1) } else { "None".to_string() }
            }
            OUTPUT_MONO => if v >= 0.5 { "Mono" } else { "Stereo" }.to_string(),
            INPUT_STEREO => if v >= 0.5 { "Stereo" } else { "Mono" }.to_string(),
            ROUND_TRIP => format!("{} smp", round_trip_of(v)),
            _ => String::new(),
        }
    }
}

/// Fruity Scratcher texts, control laws, FL state and sample preparation
/// (`src/core/Scratcher.cpp` `scratcher::`, pure-logic half only; the turntable
/// engine and DVS decoder are not ported here).
pub mod scratcher {
    pub const WAVE_POS: i32 = 0;
    pub const MUTE: i32 = 1;
    pub const SPEED: i32 = 2;
    pub const ACCEL: i32 = 3;
    pub const PAN: i32 = 4;
    pub const VOLUME: i32 = 5;
    pub const HOLD: i32 = 6;
    pub const SENSITIVITY: i32 = 7;
    pub const TRANSPORT: i32 = 8;
    pub const SMOOTH1: i32 = 9;
    pub const SMOOTH2: i32 = 10;
    pub const SMOOTH3: i32 = 11;
    pub const SMOOTH4: i32 = 12;
    pub const ROTATIONS: i32 = 13;
    pub const COUNT: i32 = 14;
    pub const TIMECODE_TYPE: i32 = 14;
    pub const RIAA_PREAMP: i32 = 15;
    pub const PARAM_COUNT: i32 = 16;
    pub const RANGES: [(i32, i32); COUNT as usize] = [
        (0, 30000), (0, 1), (0, 100), (0, 100), (-128, 128), (0, 255), (0, 1), (0, 100),
        (-1, 1), (0, 1000), (0, 1000), (0, 1000), (0, 1000), (0, 18),
    ];
    fn delphi_round(x: f64) -> i64 { x.round_ties_even() as i64 }
    pub fn control_range(param: i32) -> (i32, i32) {
        if param >= 0 && param < COUNT { RANGES[param as usize] } else { (0, 1) }
    }
    pub fn value_of_raw(param: i32, raw: i32) -> f32 {
        let (lo, hi) = control_range(param);
        let raw = raw.clamp(lo, hi);
        ((raw - lo) as f64 * (1.0 / (hi - lo) as f64)) as f32
    }
    pub fn raw_of_value(param: i32, value: f32) -> i32 {
        let (lo, hi) = control_range(param);
        let r = lo as i64 + delphi_round(value as f64 * (hi - lo) as f64);
        r.clamp(lo as i64, hi as i64) as i32
    }
    pub fn quantize(param: i32, value: f32) -> f32 { value_of_raw(param, raw_of_value(param, value.clamp(0.0, 1.0))) }
    pub fn transport_of(value: f32) -> i32 { raw_of_value(TRANSPORT, value) }
    pub fn transport_value(direction: i32) -> f32 { value_of_raw(TRANSPORT, direction) }
    pub fn rotations_of(value: f32) -> i32 { raw_of_value(ROTATIONS, value) }
    pub fn defaults() -> [f32; COUNT as usize] {
        let raw = [690, 0, 50, 25, 0, 199, 0, 50, 0, 500, 908, 999, 400, 9];
        core::array::from_fn(|i| value_of_raw(i as i32, raw[i]))
    }
    pub fn timecode_of(value: f32) -> i32 {
        super::dvs::state_of_combo((value.clamp(0.0, 1.0) * (super::dvs::COMBO_COUNT - 1) as f32).round() as i32)
    }
    pub fn timecode_value(state: i32) -> f32 { super::dvs::combo_of_state(state) as f32 / (super::dvs::COMBO_COUNT - 1) as f32 }
    pub fn param_text(param: i32, value: f32) -> String {
        if param == TIMECODE_TYPE { return super::dvs::combo_name(super::dvs::combo_of_state(timecode_of(value))).to_string(); }
        if param == RIAA_PREAMP { return if value >= 0.5 { "On" } else { "Off" }.to_string(); }
        let raw = raw_of_value(param, value);
        match param {
            WAVE_POS => format!("{:.1}%", 100.0 * raw as f64 / 30000.0),
            MUTE | HOLD => if raw != 0 { "On" } else { "Off" }.to_string(),
            SPEED => format!("{:.2}x", 2.0 * raw as f64 / 100.0),
            ACCEL | SENSITIVITY => format!("{raw}%"),
            PAN => {
                if raw == 0 { "Centered".to_string() }
                else { format!("{}% {}", (raw.abs() as f64 * 100.0 / 128.0).round() as i32, if raw < 0 { "left" } else { "right" }) }
            }
            VOLUME => {
                let g = raw as f64 / 255.0;
                if g <= 0.0 { "-inf dB".to_string() } else { format!("{:.1} dB", 20.0 * g.log10()) }
            }
            TRANSPORT => if raw < 0 { "Backwards" } else if raw > 0 { "Forwards" } else { "Stopped" }.to_string(),
            SMOOTH1..=SMOOTH4 => format!("{:.1}%", raw as f64 / 10.0),
            ROTATIONS => format!("{:+}", raw - 9),
            _ => String::new(),
        }
    }
    /// FL's RIAA preamp coefficients (poles 3180/75 us, zero 318 us, gain 20).
    pub fn riaa_coefficients(sample_rate: f64) -> [f64; 4] {
        let p1 = (-1.0 / (sample_rate * 0.00318)).exp();
        let p2 = (-1.0 / (sample_rate * 7.5e-5)).exp();
        let z1 = (-1.0 / (sample_rate * 3.18e-4)).exp();
        [20.0, -20.0 * z1, -(p1 + p2), p1 * p2]
    }
    /// FL's saved state (record 0xD5) as `parse` reads it back.
    #[derive(Clone, Debug, PartialEq)]
    pub struct State { pub version: u32, pub values: [f32; COUNT as usize], pub sample_path: String, pub timecode: i32, pub riaa: bool }
    fn u32_at(s: &[u8], at: usize) -> Option<u32> { s.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())) }
    pub fn parse(s: &[u8]) -> Option<State> {
        let version = u32_at(s, 0)?;
        if version < 0xF4628 || s.len() < 64 { return None; }
        let mut st = State { version, values: [0.0; COUNT as usize], sample_path: String::new(), timecode: -1, riaa: false };
        for i in 0..COUNT as usize {
            let v = f32::from_le_bytes(s[4 + 4 * i..8 + 4 * i].try_into().unwrap());
            st.values[i] = match i as i32 {
                MUTE => if (v as i32) == 0 { 1.0 } else { 0.0 },
                HOLD => if (v as i32) != 0 { 1.0 } else { 0.0 },
                TRANSPORT | ROTATIONS => value_of_raw(i as i32, v as i32),
                _ => value_of_raw(i as i32, raw_of_value(i as i32, v.clamp(0.0, 1.0))),
            };
        }
        let mut at = 4 + COUNT as usize * 4;
        let len = u32_at(s, at)? as i32;
        at += 4;
        if len > 0 {
            if at + len as usize > s.len() { return None; }
            st.sample_path = String::from_utf8_lossy(&s[at..at + len as usize]).into_owned();
            at += len as usize;
        }
        if version > 0xF4628 { at += 1; }
        if version >= 0xF462A {
            if let Some(tc) = u32_at(s, at) {
                st.timecode = (tc as i32).clamp(-1, super::dvs::COMBO_COUNT - 2);
                if at + 4 < s.len() { st.riaa = s[at + 4] != 0; }
            }
        }
        Some(st)
    }
    pub fn to_fl(values: &[f32; COUNT as usize], sample_path: &str, timecode: i32, riaa: bool) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&0xF462Au32.to_le_bytes());
        for i in 0..COUNT as usize {
            let v = values[i];
            let fl = match i as i32 {
                MUTE => if raw_of_value(i as i32, v) != 0 { 0.0 } else { 1.0 },
                HOLD | TRANSPORT | ROTATIONS => raw_of_value(i as i32, v) as f32,
                _ => quantize(i as i32, v),
            };
            out.extend_from_slice(&fl.to_le_bytes());
        }
        out.extend_from_slice(&(sample_path.len() as i32).to_le_bytes());
        out.extend_from_slice(sample_path.as_bytes());
        out.push(0);
        out.extend_from_slice(&timecode.to_le_bytes());
        out.push(if riaa { 1 } else { 0 });
        out
    }
    /// The sample as FL's host hands it to the plugin: 16-bit stereo at 44.1 kHz,
    /// with one extra frame repeating frame 0's right channel.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Turntable { pub frames: Vec<f32>, pub n: i32 }
    pub fn prepare_sample(left: &[f32], right: Option<&[f32]>, sample_rate: f64) -> Option<Turntable> {
        let frames = left.len();
        if frames < 2 { return None; }
        let right_slice: &[f32] = right.unwrap_or(left);
        let at = |s: &[f32], i: usize| s.get(i).copied().unwrap_or(0.0);
        let on_grid = (0..frames).all(|i| {
            let a = left[i] as f64 * 32768.0;
            let b = at(right_slice, i) as f64 * 32768.0;
            a == a.floor() && b == b.floor() && a.abs() <= 32768.0 && b.abs() <= 32768.0
        });
        let to16 = |x: f32| -> f32 {
            if on_grid { x } else { (((x as f64 * 32767.0).round() as i32).clamp(-32768, 32767) as f64 / 32768.0) as f32 }
        };
        let resample = sample_rate > 0.0 && (sample_rate - 44100.0).abs() > 0.5;
        let n = if resample { (frames as f64 * 44100.0 / sample_rate).floor() as usize } else { frames };
        if n < 2 || n > 0x3FFF_FFFF { return None; }
        let mut out = vec![0.0f32; (n + 1) * 2];
        for i in 0..n {
            let (l, r) = if !resample { (left[i], at(right_slice, i)) } else {
                let pos = i as f64 * sample_rate / 44100.0;
                let k = (pos as usize).min(frames - 1);
                let k1 = (k + 1).min(frames - 1);
                let f = (pos - k as f64) as f32;
                (left[k] + (left[k1] - left[k]) * f, at(right_slice, k) + (at(right_slice, k1) - at(right_slice, k)) * f)
            };
            out[2 * i] = to16(l);
            out[2 * i + 1] = to16(r);
        }
        out[2 * n] = out[1];
        out[2 * n + 1] = out[1];
        Some(Turntable { frames: out, n: n as i32 })
    }
}

/// Vocal pitch scale tables (`src/core/VocalPitch.h` / `VocalPitch.cpp`, the scale
/// half only: names, masks, nearest note and note/hz conversion; the YIN detector
/// and TD-PSOLA shifter are not ported here).
pub mod vocal {
    pub const SCALE_COUNT: i32 = 14;
    pub const SCALE_COUNT_ALL: i32 = 16;
    pub const CHROMATIC: i32 = 0;
    pub const MAJOR: i32 = 1;
    pub const MINOR: i32 = 2;
    pub const HARMONIC_MINOR: i32 = 3;
    pub const MELODIC_MINOR: i32 = 4;
    pub const MAJOR_PENTATONIC: i32 = 5;
    pub const MINOR_PENTATONIC: i32 = 6;
    pub const BLUES: i32 = 7;
    pub const DORIAN: i32 = 8;
    pub const MIXOLYDIAN: i32 = 9;
    pub const PHRYGIAN: i32 = 10;
    pub const LYDIAN: i32 = 11;
    pub const LOCRIAN: i32 = 12;
    pub const CUSTOM: i32 = 13;
    pub const WHOLE_TONE: i32 = 14;
    pub const DIMINISHED: i32 = 15;
    pub const SCALE_NAMES: [&str; SCALE_COUNT_ALL as usize] = [
        "Chromatic", "Major", "Minor", "Harmonic minor", "Melodic minor", "Major pentatonic",
        "Minor pentatonic", "Blues", "Dorian", "Mixolydian", "Phrygian", "Lydian", "Locrian",
        "Custom", "Whole tone", "Diminished",
    ];
    pub fn scale_name(scale: i32) -> &'static str {
        if scale >= 0 && scale < SCALE_COUNT_ALL { SCALE_NAMES[scale as usize] } else { SCALE_NAMES[0] }
    }
    fn bits(steps: &[i32]) -> u16 { steps.iter().fold(0u16, |m, &k| m | (1u16 << k)) }
    pub fn scale_mask(scale: i32, key: i32, custom_mask: u16) -> u16 {
        let rel: u16 = match scale {
            CHROMATIC => return 0xfff,
            CUSTOM => return custom_mask & 0xfff,
            MAJOR => bits(&[0, 2, 4, 5, 7, 9, 11]),
            MINOR => bits(&[0, 2, 3, 5, 7, 8, 10]),
            HARMONIC_MINOR => bits(&[0, 2, 3, 5, 7, 8, 11]),
            MELODIC_MINOR => bits(&[0, 2, 3, 5, 7, 9, 11]),
            MAJOR_PENTATONIC => bits(&[0, 2, 4, 7, 9]),
            MINOR_PENTATONIC => bits(&[0, 3, 5, 7, 10]),
            BLUES => bits(&[0, 3, 5, 6, 7, 10]),
            DORIAN => bits(&[0, 2, 3, 5, 7, 9, 10]),
            MIXOLYDIAN => bits(&[0, 2, 4, 5, 7, 9, 10]),
            PHRYGIAN => bits(&[0, 1, 3, 5, 7, 8, 10]),
            LYDIAN => bits(&[0, 2, 4, 6, 7, 9, 11]),
            LOCRIAN => bits(&[0, 1, 3, 5, 6, 8, 10]),
            WHOLE_TONE => bits(&[0, 2, 4, 6, 8, 10]),
            DIMINISHED => bits(&[0, 2, 3, 5, 6, 8, 9, 11]),
            _ => 0xfff,
        };
        let key = ((key % 12) + 12) % 12;
        let mut m = 0u16;
        for k in 0..12 { if rel & (1u16 << k) != 0 { m |= 1u16 << ((k + key) % 12); } }
        m
    }
    pub fn nearest_note(note: f64, mask_in: u16, current: i32, hysteresis: f64) -> i32 {
        let mask = mask_in & 0xfff;
        let allowed = |n: i32| mask == 0 || (mask & (1u16 << (((n % 12) + 12) % 12))) != 0;
        if current >= 0 && allowed(current) && (note - current as f64).abs() < 0.5 + hysteresis { return current; }
        let base = note.round() as i32;
        let mut best = base;
        let mut best_d = f64::MAX;
        for d in -6..=6 {
            let n = base + d;
            if !allowed(n) { continue; }
            let dist = (note - n as f64).abs();
            if dist < best_d - 1e-12 { best_d = dist; best = n; }
        }
        best
    }
    pub fn hz_to_note(hz: f64, a4: f64) -> f64 { 69.0 + 12.0 * (hz / a4).log2() }
    pub fn note_to_hz(note: f64, a4: f64) -> f64 { a4 * ((note - 69.0) / 12.0).exp2() }
}

/// LYNX Tune texts and value laws (`src/core/LynxTune.h` / `LynxTune.cpp`
/// `lynxtune::`, pure-logic half only; the detector/shifter engine, the breath
/// stage, `sendScaleToAll` (needs a `Song`) and the `Effect` wrapper are not
/// ported here).
pub mod lynxtune {
    use std::sync::{Mutex, OnceLock};
    pub const KEY: i32 = 0;
    pub const SCALE: i32 = 1;
    pub const RETUNE: i32 = 2;
    pub const HUMANIZE: i32 = 3;
    pub const FORMANT_PRESERVE: i32 = 4;
    pub const FORMANT_SHIFT: i32 = 5;
    pub const TRANSPOSE: i32 = 6;
    pub const REFERENCE: i32 = 7;
    pub const RANGE: i32 = 8;
    pub const LOW_LATENCY: i32 = 9;
    pub const MIDI_CHANNEL: i32 = 10;
    pub const MIX: i32 = 11;
    pub const TRACKING: i32 = 12;
    pub const NOTE_C: i32 = 13;
    pub const FLEX_TUNE: i32 = NOTE_C + 12;
    pub const NATURAL_VIBRATO: i32 = 26;
    pub const BYPASS_C: i32 = 27;
    pub const IGNORE_VIBRATO: i32 = BYPASS_C + 12;
    pub const VIBRATO_SHAPE: i32 = 40;
    pub const VIBRATO_RATE: i32 = 41;
    pub const VIBRATO_DEPTH: i32 = 42;
    pub const VIBRATO_DELAY: i32 = 43;
    pub const VIBRATO_ONSET: i32 = 44;
    pub const MORE_SCALES: i32 = 45;
    pub const LEARN_MIDI: i32 = 46;
    pub const CLASSIC_MODE: i32 = 47;
    pub const SPEED_LINK: i32 = 48;
    pub const SPEED: i32 = 49;
    pub const TOLERANCE_CENTS: i32 = 50;
    pub const TOLERANCE_TIME: i32 = 51;
    pub const KEEP_VIBRATO: i32 = 52;
    pub const VIBRATO_AMOUNT: i32 = 53;
    pub const CORRECTION: i32 = 54;
    pub const DRIVE_STAGE: i32 = 55;
    pub const DRIVE: i32 = 56;
    pub const WIDE_FORMANT: i32 = 57;
    pub const OUTPUT_TRIM: i32 = 58;
    pub const NOTE_DIR_C: i32 = 59;
    pub const RANGE_LOW: i32 = NOTE_DIR_C + 12;
    pub const RANGE_HIGH: i32 = RANGE_LOW + 1;
    pub const RECEIVE_SCALE: i32 = RANGE_HIGH + 1;
    pub const GROUP_OCTAVES: i32 = RECEIVE_SCALE + 1;
    pub const KEY_MAP1: i32 = GROUP_OCTAVES + 1;
    pub const REFERENCE_TONE: i32 = KEY_MAP1 + 12;
    pub const REFERENCE_TONE_LEVEL: i32 = REFERENCE_TONE + 1;
    pub const THROAT_LENGTH: i32 = REFERENCE_TONE_LEVEL + 1;
    pub const VIBRATO_AMPLITUDE: i32 = THROAT_LENGTH + 1;
    pub const VIBRATO_FORMANT: i32 = VIBRATO_AMPLITUDE + 1;
    pub const VIBRATO_VARIATION: i32 = VIBRATO_FORMANT + 1;
    pub const TRANSPOSE_IN_SCALE: i32 = VIBRATO_VARIATION + 1;
    pub const SCALE_TRANSPOSE: i32 = TRANSPOSE_IN_SCALE + 1;
    pub const BREATHINESS: i32 = SCALE_TRANSPOSE + 1;
    pub const PARAM_COUNT: i32 = BREATHINESS + 1;
    pub const WAVES_LAW: i32 = PARAM_COUNT;
    pub const BREATH_FULL: f64 = 2.0;
    pub const VIBRATO_SHAPES: i32 = 4;
    pub const RANGE_COUNT: i32 = 4;
    pub const KEY_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    const RANGES: [(&str, f64, f64); RANGE_COUNT as usize] = [
        ("Soprano", 150.0, 1200.0), ("Alto / Tenor", 80.0, 1000.0), ("Low male", 55.0, 700.0), ("Instrument", 40.0, 1200.0),
    ];
    pub fn stepped(v: f32, steps: i32) -> i32 { ((v.clamp(0.0, 1.0) * (steps - 1) as f32).round() as i32).clamp(0, steps - 1) }
    pub fn range_name(r: i32) -> &'static str { RANGES[r.clamp(0, RANGE_COUNT - 1) as usize].0 }
    pub fn range_min_hz(r: i32) -> f64 { RANGES[r.clamp(0, RANGE_COUNT - 1) as usize].1 }
    pub fn range_max_hz(r: i32) -> f64 { RANGES[r.clamp(0, RANGE_COUNT - 1) as usize].2 }
    pub fn range_index(v: f32) -> i32 { stepped(v, RANGE_COUNT) }
    pub fn scale_index(v: f32) -> i32 { stepped(v, super::vocal::SCALE_COUNT) }
    pub fn key_index(v: f32) -> i32 { stepped(v, 12) }
    pub fn retune_ms(v: f32) -> f64 { 400.0 * v as f64 * v as f64 }
    pub fn formant_semitones(v: f32) -> f64 { 14.0 * (v.clamp(0.0, 1.0) as f64 - 0.5) }
    pub fn formant_semitones_wide(v: f32, wide: bool) -> f64 { (if wide { 24.0 } else { 14.0 }) * (v.clamp(0.0, 1.0) as f64 - 0.5) }
    pub fn transpose_semitones(v: f32) -> i32 { stepped(v, 25) - 12 }
    pub fn reference_hz(v: f32) -> f64 { 430.0 + 20.0 * v.clamp(0.0, 1.0) as f64 }
    pub fn midi_channel_index(v: f32) -> i32 { let k = (v.clamp(0.0, 1.0) * 128.0f32).round() as i32; if k <= 0 { -1 } else { k - 1 } }
    pub fn natural_vibrato_db(v: f32) -> f64 { 24.0 * (v.clamp(0.0, 1.0) as f64 - 0.5) }
    pub fn vibrato_shape_index(v: f32) -> i32 { stepped(v, VIBRATO_SHAPES) }
    pub fn vibrato_rate_hz(v: f32) -> f64 { 0.1 + 9.9 * v.clamp(0.0, 1.0) as f64 }
    pub fn vibrato_depth_cents(v: f32) -> f64 { 100.0 * v.clamp(0.0, 1.0) as f64 }
    pub fn vibrato_onset_ms(v: f32) -> f64 { 1500.0 * v.clamp(0.0, 1.0) as f64 }
    pub fn throat_percent(v: f32) -> f64 {
        let x = v.clamp(0.0, 1.0) as f64;
        if x < 0.5 { 50.0 * (x / 0.5).exp2() } else { 100.0 * 1.8f64.powf((x - 0.5) / 0.5) }
    }
    pub fn throat_value(percent: f64) -> f32 {
        let p = percent.clamp(50.0, 180.0);
        (if p < 100.0 { 0.5 * (p / 50.0).log2() } else { 0.5 + 0.5 * (p / 100.0).ln() / 1.8f64.ln() }) as f32
    }
    pub fn throat_semitones(percent: f64) -> f64 {
        let p = percent.clamp(50.0, 180.0);
        let st = -12.0 * (p / 100.0).log2();
        st * if p < 100.0 { 1.08 } else { 0.93 }
    }
    pub fn vibrato_amplitude_of(v: f32) -> f64 { 30.0 * v.clamp(0.0, 1.0) as f64 }
    pub fn vibrato_amplitude_depth(amount: f64) -> f64 { amount.clamp(0.0, 30.0) / 100.0 }
    pub fn breath_gain(v: f32) -> f64 { let x = v.clamp(0.0, 1.0) as f64; BREATH_FULL * x * x }
    pub fn scale_transpose_steps(v: f32) -> i32 { stepped(v, 15) - 7 }
    pub fn scale_transpose_value(steps: i32) -> f32 { (steps.clamp(-7, 7) + 7) as f32 / 14.0f32 }
    pub fn transpose_in_scale_note(note: i32, mask_in: u16, steps: i32) -> i32 {
        let mask = mask_in & 0xfff;
        if mask == 0 || steps == 0 { return note; }
        let is_in = |n: i32| (mask >> (((n % 12) + 12) % 12)) & 1 != 0;
        let mut base = note;
        for _ in 0..12 { if is_in(base) { break; } base -= 1; }
        let mut out = base;
        for _ in 0..steps.abs() { loop { out += if steps > 0 { 1 } else { -1 }; if is_in(out) { break; } } }
        out + (note - base)
    }
    pub fn speed_ms(v: f32) -> f64 {
        let x = v.clamp(0.0, 1.0) as f64;
        if x <= 0.5 { 0.1 + 49.9 * x / 0.5 } else if x <= 2.0 / 3.0 { 50.0 + 70.0 * (x - 0.5) / (2.0 / 3.0 - 0.5) } else { 120.0 + 680.0 * (x - 2.0 / 3.0) / (1.0 / 3.0) }
    }
    pub fn speed_value(ms: f64) -> f32 {
        let ms = ms.clamp(0.1, 800.0);
        (if ms <= 50.0 { 0.5 * (ms - 0.1) / 49.9 } else if ms <= 120.0 { 0.5 + (2.0 / 3.0 - 0.5) * (ms - 50.0) / 70.0 } else { 2.0 / 3.0 + (ms - 120.0) / 680.0 / 3.0 }) as f32
    }
    pub fn tolerance_cents_of(v: f32) -> f64 { 40.0 * v.clamp(0.0, 1.0) as f64 }
    pub fn tolerance_time_ms(v: f32) -> f64 { 300.0 * v.clamp(0.0, 1.0) as f64 }
    pub fn vibrato_amount_of(v: f32) -> f64 { 2.0 * v.clamp(0.0, 1.0) as f64 }
    pub fn effective_scale(scale_value: f32, more_scales_value: f32) -> i32 {
        match stepped(more_scales_value, 3) { 1 => super::vocal::WHOLE_TONE, 2 => super::vocal::DIMINISHED, _ => scale_index(scale_value) }
    }
    pub fn latency_for(sample_rate: f64, range: i32, low_latency: bool) -> i32 {
        let pmax = sample_rate / range_min_hz(range);
        ((if low_latency { 0.5 } else { 2.0 }) * pmax).ceil() as i32 + 4
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum NoteDir { Nearest, Up, Down }
    pub fn note_dir(v: f32) -> NoteDir { match stepped(v, 3) { 1 => NoteDir::Up, 2 => NoteDir::Down, _ => NoteDir::Nearest } }
    pub const KEY_MAP_FIRST: i32 = 24;
    pub const KEY_MAP_PER_PARAM: i32 = 8;
    pub const KEY_MAP_PARAMS: i32 = 12;
    pub const KEY_MAP_KEYS: i32 = KEY_MAP_PER_PARAM * KEY_MAP_PARAMS;
    pub const KEY_STATUSES: u32 = 6;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(u32)]
    pub enum KeyStatus { Follow = 0, Legal = 1, Removed = 2, RemovedUp = 3, RemovedDown = 4, Bypass = 5 }
    impl KeyStatus { pub fn from_raw(v: u32) -> Self { match v % KEY_STATUSES { 1 => Self::Legal, 2 => Self::Removed, 3 => Self::RemovedUp, 4 => Self::RemovedDown, 5 => Self::Bypass, _ => Self::Follow } } }
    const KEY_MAP_SCALE: f64 = 16777216.0;
    fn at(params: &[f32], i: i32) -> f32 { params.get(i as usize).copied().unwrap_or(0.0) }
    fn key_map_word(params: &[f32], i: i32) -> u32 { (at(params, KEY_MAP1 + i) as f64 * KEY_MAP_SCALE).round().clamp(0.0, 1679615.0) as u32 }
    pub fn group_octaves_on(params: &[f32]) -> bool { at(params, GROUP_OCTAVES) >= 0.5 }
    pub fn reference_tone_db(v: f32) -> f64 { -18.0 + 36.0 * v.clamp(0.0, 1.0) as f64 }
    pub fn key_override(params: &[f32], note: i32) -> KeyStatus {
        let k = note - KEY_MAP_FIRST;
        if k < 0 || k >= KEY_MAP_KEYS { return KeyStatus::Follow; }
        let mut w = key_map_word(params, k / KEY_MAP_PER_PARAM);
        for _ in 0..k % KEY_MAP_PER_PARAM { w /= KEY_STATUSES; }
        KeyStatus::from_raw(w % KEY_STATUSES)
    }
    pub fn set_key_override(params: &mut [f32], note: i32, status: KeyStatus) {
        let k = note - KEY_MAP_FIRST;
        if k < 0 || k >= KEY_MAP_KEYS { return; }
        let i = k / KEY_MAP_PER_PARAM;
        let idx = (KEY_MAP1 + i) as usize;
        if idx >= params.len() { return; }
        let mut digits = [0u32; KEY_MAP_PER_PARAM as usize];
        let mut w = key_map_word(params, i);
        for d in digits.iter_mut() { *d = w % KEY_STATUSES; w /= KEY_STATUSES; }
        digits[(k % KEY_MAP_PER_PARAM) as usize] = status as u32;
        let mut out = 0u32;
        for j in (0..KEY_MAP_PER_PARAM).rev() { out = out * KEY_STATUSES + digits[j as usize]; }
        params[idx] = (out as f64 / KEY_MAP_SCALE) as f32;
    }
    pub fn any_key_override(params: &[f32]) -> bool { (0..KEY_MAP_PARAMS).any(|i| key_map_word(params, i) != 0) }
    pub fn clear_key_overrides(params: &mut [f32]) { for i in 0..KEY_MAP_PARAMS { let idx = (KEY_MAP1 + i) as usize; if idx < params.len() { params[idx] = 0.0; } } }
    pub fn note_status(params: &[f32], note: i32, mask: u16) -> KeyStatus {
        if !group_octaves_on(params) { let o = key_override(params, note); if o != KeyStatus::Follow { return o; } }
        let pc = ((note % 12) + 12) % 12;
        if (mask >> pc) & 1 == 0 {
            return match note_dir(at(params, NOTE_DIR_C + pc)) { NoteDir::Up => KeyStatus::RemovedUp, NoteDir::Down => KeyStatus::RemovedDown, NoteDir::Nearest => KeyStatus::Removed };
        }
        if at(params, BYPASS_C + pc) >= 0.5 { KeyStatus::Bypass } else { KeyStatus::Legal }
    }
    pub fn target_note_keys(sung: f64, params: &[f32], mask: u16, previous: i32, hysteresis: f64) -> i32 {
        let allowed = |n: i32| matches!(note_status(params, n, mask), KeyStatus::Legal | KeyStatus::Bypass);
        if previous >= 0 && allowed(previous) && (sung - previous as f64).abs() < 0.5 + hysteresis { return previous; }
        let base = sung.round() as i32;
        let own = note_status(params, base, mask);
        if own == KeyStatus::RemovedUp || own == KeyStatus::RemovedDown {
            for k in 1..=24 { let n = base + if own == KeyStatus::RemovedUp { k } else { -k }; if allowed(n) { return n; } }
        }
        let mut best = -1; let mut best_d = 1e9;
        for d in -12..=12 { let n = base + d; if allowed(n) && (sung - n as f64).abs() < best_d - 1e-12 { best_d = (sung - n as f64).abs(); best = n; } }
        if best >= 0 { best } else { base }
    }
    pub fn next_remove_status(c: KeyStatus) -> KeyStatus {
        match c { KeyStatus::Legal | KeyStatus::Bypass | KeyStatus::Follow => KeyStatus::Removed, KeyStatus::Removed => KeyStatus::RemovedUp, KeyStatus::RemovedUp => KeyStatus::RemovedDown, KeyStatus::RemovedDown => KeyStatus::Legal }
    }
    pub fn range_note(v: f32) -> i32 { ((v.clamp(0.0, 1.0) * 127.0f32).round() as i32).clamp(0, 127) }
    pub fn range_note_value(note: i32) -> f32 { note.clamp(0, 127) as f32 / 127.0f32 }
    pub const RANGE_PRESET_NAMES: [&str; 7] = ["Bass", "Baritone", "Tenor", "Alto", "Mezzo", "Soprano", "Generic"];
    pub const RANGE_PRESETS_NOTES: [(i32, i32); 7] = [(36, 68), (41, 73), (44, 76), (49, 81), (53, 85), (56, 88), (0, 127)];
    pub fn range_preset_name(k: i32) -> &'static str { RANGE_PRESET_NAMES[k.clamp(0, 6) as usize] }
    pub fn range_preset_notes(k: i32) -> (i32, i32) { RANGE_PRESETS_NOTES[k.clamp(0, 6) as usize] }
    pub fn target_note(sung: f64, legal_in: u16, previous: i32, hysteresis: f64, dirs: Option<&[NoteDir]>) -> i32 {
        let t = super::vocal::nearest_note(sung, legal_in, previous, hysteresis);
        let legal = legal_in & 0xfff;
        let Some(dirs) = dirs else { return t };
        if legal == 0 || t == previous { return t; }
        let base = sung.round() as i32;
        let pc = ((base % 12) + 12) % 12;
        if (legal >> pc) & 1 != 0 { return t; }
        let Some(&d) = dirs.get(pc as usize) else { return t };
        if d == NoteDir::Nearest { return t; }
        let step = if d == NoteDir::Up { 1 } else { -1 };
        for k in 1..=12 { let n = base + step * k; if (legal >> (((n % 12) + 12) % 12)) & 1 != 0 { return n; } }
        t
    }
    pub const SHARED_SCALE_PARAMS: usize = 54;
    pub fn shared_scale_list() -> [i32; SHARED_SCALE_PARAMS] {
        let mut l = [0i32; SHARED_SCALE_PARAMS]; let mut n = 0usize;
        let mut push = |v: i32| { l[n] = v; n += 1; };
        push(KEY); push(SCALE); push(MORE_SCALES);
        for k in 0..12 { push(NOTE_C + k); }
        for k in 0..12 { push(BYPASS_C + k); }
        for k in 0..12 { push(NOTE_DIR_C + k); }
        push(RANGE_LOW); push(RANGE_HIGH); push(GROUP_OCTAVES);
        for k in 0..KEY_MAP_PARAMS { push(KEY_MAP1 + k); }
        l
    }
    pub type SharedScale = [f32; SHARED_SCALE_PARAMS];
    pub fn capture_scale(params: &[f32]) -> SharedScale { let list = shared_scale_list(); core::array::from_fn(|i| at(params, list[i])) }
    pub fn apply_scale(params: &mut [f32], s: &SharedScale) {
        let list = shared_scale_list();
        for i in 0..SHARED_SCALE_PARAMS { let idx = list[i] as usize; if idx < params.len() { params[idx] = s[i].clamp(0.0, 1.0); } }
    }
    fn published_slot() -> &'static Mutex<Option<SharedScale>> { static SLOT: OnceLock<Mutex<Option<SharedScale>>> = OnceLock::new(); SLOT.get_or_init(|| Mutex::new(None)) }
    pub fn publish_scale(s: &SharedScale) { *published_slot().lock().unwrap() = Some(*s); }
    pub fn published_scale() -> Option<SharedScale> { *published_slot().lock().unwrap() }
    pub fn clear_published_scale() { *published_slot().lock().unwrap() = None; }
    pub fn param_text(param: i32, v: f32) -> String {
        let on_off = || if v >= 0.5 { "On" } else { "Off" }.to_string();
        match param {
            KEY => return KEY_NAMES[key_index(v) as usize].to_string(),
            SCALE => return super::vocal::scale_name(scale_index(v)).to_string(),
            NATURAL_VIBRATO => return format!("{:+.1} dB", natural_vibrato_db(v)),
            IGNORE_VIBRATO => return on_off(),
            VIBRATO_SHAPE => return ["No vibrato", "Sine", "Square", "Sawtooth"][vibrato_shape_index(v) as usize].to_string(),
            VIBRATO_RATE => return format!("{:.1} Hz", vibrato_rate_hz(v)),
            VIBRATO_DEPTH => return format!("{:.0} c", vibrato_depth_cents(v)),
            VIBRATO_DELAY | VIBRATO_ONSET => return format!("{:.0} ms", vibrato_onset_ms(v)),
            MORE_SCALES => return ["Off", "Whole tone", "Diminished"][stepped(v, 3) as usize].to_string(),
            SPEED_LINK | KEEP_VIBRATO => return on_off(),
            SPEED => { let ms = speed_ms(v); return if ms < 10.0 { format!("{ms:.1} ms") } else { format!("{ms:.0} ms") }; }
            TOLERANCE_CENTS => { if v <= 0.0 { return "Off".to_string(); } return format!("{:.0} c", tolerance_cents_of(v)); }
            TOLERANCE_TIME => { if v <= 0.0 { return "Off".to_string(); } return format!("{:.0} ms", tolerance_time_ms(v)); }
            VIBRATO_AMOUNT => return format!("{:.0}%", 100.0 * vibrato_amount_of(v)),
            CORRECTION => return format!("{:.0}%", 100.0 * v as f64),
            RETUNE => return format!("{:.0} ms", retune_ms(v)),
            HUMANIZE | FLEX_TUNE | MIX | TRACKING => return format!("{:.0}%", 100.0 * v as f64),
            FORMANT_PRESERVE | LEARN_MIDI | CLASSIC_MODE | LOW_LATENCY => return on_off(),
            FORMANT_SHIFT => return format!("{:+.1} st", formant_semitones(v)),
            DRIVE_STAGE | WIDE_FORMANT => return on_off(),
            DRIVE => return format!("{:.1}", 10.0 * v as f64),
            OUTPUT_TRIM => return format!("{:+.1} dB", -24.0 + 48.0 * v as f64),
            TRANSPOSE => return format!("{:+} st", transpose_semitones(v)),
            REFERENCE => return format!("{:.1} Hz", reference_hz(v)),
            RANGE => return range_name(range_index(v)).to_string(),
            MIDI_CHANNEL => { let c = midi_channel_index(v); if c < 0 { return "Off".to_string(); } return format!("Channel {}", c + 1); }
            _ => {}
        }
        if (NOTE_C..NOTE_C + 12).contains(&param) || (BYPASS_C..BYPASS_C + 12).contains(&param) { return on_off(); }
        if (NOTE_DIR_C..NOTE_DIR_C + 12).contains(&param) { return ["Nearest", "Up", "Down"][note_dir(v) as usize].to_string(); }
        if param == RECEIVE_SCALE || param == GROUP_OCTAVES || param == REFERENCE_TONE { return on_off(); }
        if param == THROAT_LENGTH { return format!("{:.0}%", throat_percent(v)); }
        if param == VIBRATO_AMPLITUDE { return format!("{:.1}", vibrato_amplitude_of(v)); }
        if param == VIBRATO_FORMANT || param == VIBRATO_VARIATION || param == BREATHINESS { return format!("{:.0}%", 100.0 * v.clamp(0.0, 1.0) as f64); }
        if param == TRANSPOSE_IN_SCALE { return if v >= 0.5 { "In scale" } else { "Ignoring scale" }.to_string(); }
        if param == SCALE_TRANSPOSE { return format!("{:+} steps", scale_transpose_steps(v)); }
        if param == REFERENCE_TONE_LEVEL { return format!("{:+.1} dB", reference_tone_db(v)); }
        if (KEY_MAP1..KEY_MAP1 + KEY_MAP_PARAMS).contains(&param) {
            let lo = KEY_MAP_FIRST + KEY_MAP_PER_PARAM * (param - KEY_MAP1);
            return format!("keys {}-{}", lo, lo + KEY_MAP_PER_PARAM - 1);
        }
        if param == RANGE_LOW || param == RANGE_HIGH {
            let k = range_note(v);
            return format!("{}{}", KEY_NAMES[(k % 12) as usize], k / 12 - 1);
        }
        format!("{:.2}", v as f64)
    }
}

/// Fruity Mute 2 / Big Clock / Tuner / HTML NoteBook (`src/core/FlExtraFx.cpp`
/// `flextra::`, pure-logic half: param texts, FL state conversions, Mute 2 block
/// muting, Big Clock digit formatting given the song position, the tuner YIN
/// analyzer, and the forgiving HTML reader; the song-mode bar lookup in
/// `clockText` is left to the caller (`clock_text_at`), as it needs a `Song`).
pub mod flextra {
    fn i32_at(s: &[u8], at: usize) -> Option<i32> { s.get(at..at + 4).map(|b| i32::from_le_bytes(b.try_into().unwrap())) }
    pub mod mute2 {
        use super::i32_at;
        pub const MUTE: i32 = 0;
        pub const CHANNEL: i32 = 1;
        pub const PARAM_COUNT: i32 = 2;
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(i32)]
        pub enum Channel { Left = 0, Both = 1, Right = 2 }
        pub fn sound_on(mute_value: f32) -> bool { !(mute_value < 0.5) }
        pub fn channel_of(value: f32) -> Channel {
            let k = (value / (1.0f32 / 3.0)).round_ties_even() as i32;
            match k.clamp(0, 2) { 1 => Channel::Both, 2 => Channel::Right, _ => Channel::Left }
        }
        pub fn channel_value(c: Channel) -> f32 { c as i32 as f32 / 3.0f32 }
        pub fn param_text(param: i32, value: f32) -> String {
            if param == MUTE { return if sound_on(value) { "On" } else { "Off" }.to_string(); }
            if param == CHANNEL {
                return match channel_of(value) { Channel::Left => "L", Channel::Both => "L + R", Channel::Right => "R" }.to_string();
            }
            String::new()
        }
        /// FL state (i32 version <= 1, mute raw, channel raw) -> slot params.
        pub fn from_fl(state: &[u8]) -> Option<[f32; 2]> {
            let version = i32_at(state, 0)?;
            let m = i32_at(state, 4)?;
            let c = i32_at(state, 8)?;
            if version > 1 { return None; }
            Some([if m != 0 { 1.0 } else { 0.0 }, channel_value(match c.clamp(0, 2) { 1 => Channel::Both, 2 => Channel::Right, _ => Channel::Left })])
        }
        pub fn process_buffers(left: &mut [f32], right: &mut [f32], mute_value: f32, channel_val: f32) {
            if sound_on(mute_value) { return; }
            let c = channel_of(channel_val);
            if c != Channel::Right { left.fill(0.0); }
            if c != Channel::Left { right.fill(0.0); }
        }
    }
    pub mod bigclock {
        pub const DISPLAY: i32 = 0;
        pub const PARAM_COUNT: i32 = 1;
        pub const DISPLAYS: i32 = 3;
        pub const PPQ: f64 = 960.0;
        pub const TICKS_PER_STEP: f64 = 240.0;
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(i32)]
        pub enum Display { BarBeatTick = 0, MinSecHundredths = 1, BarStepTick = 2 }
        pub fn display_of(value: f32) -> Display {
            match ((value * (DISPLAYS - 1) as f32).round() as i32).clamp(0, DISPLAYS - 1) { 1 => Display::MinSecHundredths, 2 => Display::BarStepTick, _ => Display::BarBeatTick }
        }
        pub fn display_value(d: Display) -> f32 { d as i32 as f32 / (DISPLAYS - 1) as f32 }
        pub fn display_name(d: Display) -> &'static str {
            match d { Display::BarBeatTick => "Bar:Beat:Tick", Display::MinSecHundredths => "Min:Sec:Hundredths", Display::BarStepTick => "Bar:Step:Tick" }
        }
        pub fn param_text(param: i32, value: f32) -> String { if param == DISPLAY { display_name(display_of(value)).to_string() } else { String::new() } }
        /// Format given the bar number and ticks into the bar (song mode supplies its
        /// own bar lookup; `seconds` is only read for Min:Sec:Hundredths).
        pub fn clock_text_at(bar: i64, into_bar: f64, seconds: f64, d: Display) -> String {
            if d == Display::MinSecHundredths {
                let whole = seconds as i64;
                return format!("{}:{:02}:{:02}", whole / 60, whole % 60, (((seconds - whole as f64) * 100.0) as i32).clamp(0, 99));
            }
            let to_fl = 96.0 / PPQ;
            if d == Display::BarBeatTick {
                let beat = (into_bar / PPQ) as i64;
                let tick = ((into_bar - beat as f64 * PPQ) * to_fl) as i64;
                format!("{}:{:02}:{:02}", bar, beat + 1, tick)
            } else {
                let step = (into_bar / TICKS_PER_STEP) as i64;
                let tick = ((into_bar - step as f64 * TICKS_PER_STEP) * to_fl) as i64;
                format!("{}:{:02}:{:02}", bar, step + 1, tick)
            }
        }
        /// Pattern-mode clock text (uniform meter): `per_bar_ticks` is one bar in LYNX ticks.
        pub fn clock_text_pattern(ticks: f64, per_bar_ticks: f64, seconds: f64, d: Display) -> String {
            let ticks = ticks.max(0.0);
            if d == Display::MinSecHundredths { return clock_text_at(1, 0.0, seconds, d); }
            let bar = (ticks / per_bar_ticks) as i64 + 1;
            let into_bar = ticks % per_bar_ticks;
            clock_text_at(bar, into_bar, seconds, d)
        }
    }
    pub mod tuner {
        use super::i32_at;
        pub const REFERENCE: i32 = 0;
        pub const REACTIVITY: i32 = 1;
        pub const BASS: i32 = 2;
        pub const VISUAL: i32 = 3;
        pub const PARAM_COUNT: i32 = 4;
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(i32)]
        pub enum Visual { Basic = 0, Dial = 1 }
        pub fn reference_hz(value: f32) -> f64 { 400.0 + 80.0 * value.clamp(0.0, 1.0) as f64 }
        pub fn reference_value(hz: f64) -> f32 { ((hz - 400.0) / 80.0).clamp(0.0, 1.0) as f32 }
        pub fn bass_on(value: f32) -> bool { value >= 0.5 }
        pub fn visual_of(value: f32) -> Visual { if value >= 0.5 { Visual::Dial } else { Visual::Basic } }
        pub fn param_text(param: i32, value: f32) -> String {
            match param {
                REFERENCE => format!("{:.1} Hz", reference_hz(value)),
                REACTIVITY => {
                    if (value - 0.5).abs() < 0.01 { "Average".to_string() }
                    else { format!("{} {}%", if value < 0.5 { "Slow" } else { "Fast" }, (value - 0.5).abs() * 200.0) }
                }
                BASS => if bass_on(value) { "On" } else { "Off" }.to_string(),
                VISUAL => if visual_of(value) == Visual::Dial { "Dial" } else { "Basic" }.to_string(),
                _ => String::new(),
            }
        }
        pub fn from_fl(state: &[u8]) -> Option<[f32; 4]> {
            let version = i32_at(state, 0)?;
            let rf = i32_at(state, 4)?;
            let react = i32_at(state, 8)?;
            let b = i32_at(state, 12)?;
            let vis = i32_at(state, 16)?;
            if version > 1 { return None; }
            Some([
                (rf as f32 / 6000.0).clamp(0.0, 1.0),
                ((react as f32 + 1.0) * 0.5).clamp(0.0, 1.0),
                if b != 0 { 1.0 } else { 0.0 },
                if vis >= 2 { 1.0 } else { 0.0 },
            ])
        }
        pub fn note_name(midi_note: i32) -> &'static str {
            const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
            NAMES[(((midi_note % 12) + 12) % 12) as usize]
        }
        pub fn octave_of(midi_note: i32) -> i32 { (midi_note as f64 / 12.0).floor() as i32 - 1 }
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Reading { pub valid: bool, pub hz: f64, pub note: i32, pub cents: f64, pub level: f32 }
        impl Default for Reading { fn default() -> Self { Self { valid: false, hz: 0.0, note: 69, cents: 0.0, level: 0.0 } } }
        /// The tuner's YIN detection on the slot's mono signal (`Analyzer::Impl`).
        pub struct Analyzer {
            sr: f64, a4: f64, react: f32, bass: bool,
            ring: Vec<f32>, written: usize, since_last: usize,
            frame: Vec<f32>, d: Vec<f32>,
            smoothed_note: f64, unvoiced: i32, recent: [f64; 5], recent_count: usize,
            shown: Reading,
        }
        impl Analyzer {
            pub fn new() -> Self { let mut a = Self { sr: 48000.0, a4: 440.0, react: 1.0, bass: false, ring: Vec::new(), written: 0, since_last: 0, frame: Vec::new(), d: Vec::new(), smoothed_note: -1.0, unvoiced: 0, recent: [0.0; 5], recent_count: 0, shown: Reading::default() }; a.prepare(48000.0); a }
            pub fn prepare(&mut self, sample_rate: f64) {
                self.sr = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
                self.ring = vec![0.0f32; 1usize << 15];
                self.written = 0; self.since_last = 0; self.smoothed_note = -1.0; self.recent_count = 0;
                self.shown = Reading::default();
            }
            pub fn set_options(&mut self, reference_hz: f64, reactivity: f32, bass: bool) {
                self.a4 = reference_hz; self.react = reactivity.clamp(0.0, 1.0); self.bass = bass;
            }
            pub fn reading(&self) -> Reading { self.shown }
            fn fmin(&self) -> f64 { if self.bass { 21.83 } else { 43.65 } }
            fn fmax(&self) -> f64 { 2637.0 * (8372.0f64 / 2637.0).powf(self.react as f64) }
            fn hop(&self) -> usize { (self.sr * if self.bass { 0.1 } else { 0.0213 + 0.02 * (1.0 - self.react as f64) }).max(256.0) as usize }
            pub fn push(&mut self, mono: &[f32]) {
                let mask = self.ring.len() - 1;
                for (i, &x) in mono.iter().enumerate() { self.ring[(self.written + i) & mask] = x; }
                self.written += mono.len();
                self.since_last += mono.len();
                let hop = self.hop();
                if self.since_last < hop { return; }
                self.since_last = 0;
                let tau_max = (((self.sr / self.fmin()).ceil() as i32) + 2).min((self.ring.len() / 2) as i32 - 4);
                let tau_min = ((self.sr / self.fmax()).floor() as i32).max(2);
                let window = tau_max.clamp(256, 1536);
                let total = (window + tau_max + 2) as usize;
                if self.written < total { return; }
                self.frame.resize(total, 0.0);
                for i in 0..total { self.frame[i] = self.ring[(self.written - total + i) & mask]; }
                let mut energy = 0.0f64;
                for j in 0..window as usize { let v = self.frame[j] as f64; energy += v * v; }
                let rms = (energy / window as f64).sqrt() as f32;
                self.d = vec![1.0f32; tau_max as usize + 2];
                let mut running = 0.0f64;
                let mut best = -1i32;
                let mut best_value = 1.0f32;
                for tau in 1..=tau_max + 1 {
                    let mut sum = 0.0f64;
                    for j in 0..window as usize { let diff = self.frame[j] as f64 - self.frame[j + tau as usize] as f64; sum += diff * diff; }
                    running += sum;
                    self.d[tau as usize] = if running > 0.0 { (sum * tau as f64 / running) as f32 } else { 1.0 };
                }
                let mut tau = tau_min;
                while tau <= tau_max {
                    if self.d[tau as usize] < 0.15 {
                        while tau + 1 <= tau_max && self.d[(tau + 1) as usize] < self.d[tau as usize] { tau += 1; }
                        best = tau; best_value = self.d[tau as usize]; break;
                    }
                    tau += 1;
                }
                if best < 0 {
                    for t in tau_min..=tau_max { if self.d[t as usize] < best_value { best_value = self.d[t as usize]; best = t; } }
                }
                let voiced = best > 0 && best_value < 0.3 && rms > 0.0005;
                if !voiced {
                    self.unvoiced += 1;
                    if self.unvoiced as f64 * hop as f64 / self.sr > 0.35 { self.shown.valid = false; self.smoothed_note = -1.0; self.recent_count = 0; }
                    self.shown.level = rms;
                    return;
                }
                self.unvoiced = 0;
                let mut tau_f = best as f64;
                if best > 1 && best < tau_max {
                    let (s0, s1, s2) = (self.d[(best - 1) as usize] as f64, self.d[best as usize] as f64, self.d[(best + 1) as usize] as f64);
                    let den = s0 + s2 - 2.0 * s1;
                    if den.abs() > 1e-12 { tau_f += (0.5 * (s0 - s2) / den).clamp(-1.0, 1.0); }
                }
                if tau_f < 64.0 {
                    let multiple = ((128.0 / tau_f) as i32).min(((tau_max - 2) as f64 / tau_f) as i32);
                    if multiple >= 2 {
                        let mut at = (tau_f * multiple as f64).round() as i32;
                        for k in at - 2..=at + 2 { if k > 1 && k < tau_max && self.d[k as usize] < self.d[at as usize] { at = k; } }
                        let (s0, s1, s2) = (self.d[(at - 1) as usize] as f64, self.d[at as usize] as f64, self.d[(at + 1) as usize] as f64);
                        let den = s0 + s2 - 2.0 * s1;
                        if s1 < 0.3 && den.abs() > 1e-12 { tau_f = ((at as f64 + (0.5 * (s0 - s2) / den).clamp(-1.0, 1.0)) / multiple as f64); }
                    }
                }
                let hz = self.sr / tau_f;
                let note = 69.0 + 12.0 * (hz / self.a4).log2();
                self.recent[self.recent_count % 5] = note;
                self.recent_count += 1;
                let mut target = note;
                if self.react < 0.5 && self.recent_count >= 3 {
                    let count = self.recent_count.min(5);
                    let mut sorted = self.recent;
                    sorted[..count].sort_by(|a, b| a.partial_cmp(b).unwrap());
                    target = sorted[count / 2];
                }
                let time_constant = 0.03 + 0.27 * (1.0 - self.react as f64);
                let alpha = 1.0 - (-(hop as f64) / (self.sr * time_constant)).exp();
                if self.smoothed_note < 0.0 || (target - self.smoothed_note).abs() > 0.75 { self.smoothed_note = target; }
                else { self.smoothed_note += alpha * (target - self.smoothed_note); }
                self.shown.valid = true;
                self.shown.note = self.smoothed_note.round() as i32;
                self.shown.cents = ((self.smoothed_note - self.shown.note as f64) * 100.0).clamp(-50.0, 50.0);
                self.shown.hz = self.a4 * 2.0f64.powf((self.smoothed_note - 69.0) / 12.0);
                self.shown.level = rms;
            }
        }
        impl Default for Analyzer { fn default() -> Self { Self::new() } }
    }
    pub mod htmlnotebook {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum BlockKind { Heading1, Heading2, Heading3, Paragraph, ListItem, Preformatted, Rule }
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct Run { pub text: String, pub bold: bool, pub italic: bool, pub link: String }
        #[derive(Clone, Debug, PartialEq)]
        pub struct Block { pub kind: BlockKind, pub runs: Vec<Run> }
        impl Default for Block { fn default() -> Self { Self { kind: BlockKind::Paragraph, runs: Vec::new() } } }
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct Page { pub title: String, pub blocks: Vec<Block> }
        pub fn address(state: &[u8]) -> String {
            if state.len() < 5 { return String::new(); }
            let n = state[4] as usize;
            if 5 + n > state.len() { return String::new(); }
            String::from_utf8_lossy(&state[5..5 + n]).into_owned()
        }
        pub fn state_for(text: &str) -> Vec<u8> {
            let n = text.len().min(255);
            let mut s = vec![1u8, 0, 0, 0, n as u8];
            s.extend_from_slice(&text.as_bytes()[..n]);
            s
        }
        pub fn is_web_address(a: &str) -> bool {
            let lower = a.to_ascii_lowercase();
            lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www.")
        }
        fn append_utf8(out: &mut String, cp: u32) {
            if let Some(c) = char::from_u32(cp) { out.push(c); }
        }
        pub fn decode_entities(s: &str) -> String {
            const NAMED: [(&str, u32); 15] = [
                ("amp", '&' as u32), ("lt", '<' as u32), ("gt", '>' as u32), ("quot", '"' as u32), ("apos", '\'' as u32),
                ("nbsp", 0xA0), ("copy", 0xA9), ("reg", 0xAE), ("trade", 0x2122), ("mdash", 0x2014),
                ("ndash", 0x2013), ("hellip", 0x2026), ("laquo", 0xAB), ("raquo", 0xBB), ("bull", 0x2022),
            ];
            let bytes = s.as_bytes();
            let mut out = String::new();
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i] != b'&' { let ch_len = utf8_len(bytes[i]); let end = (i + ch_len).min(bytes.len()); out.push_str(&s[i..end]); i = end; continue; }
                let end = match bytes[i..].iter().position(|&b| b == b';') { Some(p) => i + p, None => usize::MAX };
                if end == usize::MAX || end - i > 10 { out.push('&'); i += 1; continue; }
                let name = &s[i + 1..end];
                let mut cp = 0u32;
                if name.starts_with('#') {
                    let (digits, radix) = if name.len() > 1 && (name.as_bytes()[1] == b'x' || name.as_bytes()[1] == b'X') { (&name[2..], 16) } else { (&name[1..], 10) };
                    let take: String = digits.chars().take_while(|c| c.is_digit(radix)).collect();
                    if !take.is_empty() { cp = u32::from_str_radix(&take, radix).unwrap_or(0); }
                } else {
                    for (n, c) in NAMED { if name == n { cp = c; } }
                }
                if cp == 0 { out.push('&'); i += 1; continue; }
                append_utf8(&mut out, if cp == 0xA0 { ' ' as u32 } else { cp });
                i = end + 1;
            }
            out
        }
        fn utf8_len(b: u8) -> usize { if b < 0x80 { 1 } else if b >> 5 == 0b110 { 2 } else if b >> 4 == 0b1110 { 3 } else { 4 } }
        pub fn attribute(tag: &str, name: &str) -> String {
            let lower = tag.to_ascii_lowercase();
            let key = format!("{name}=");
            let mut at = 0usize;
            while let Some(rel) = lower[at..].find(&key) {
                let at = at + rel;
                #[allow(unused_assignments)] let mut at = at;
                if !(at > 0 && !lower.as_bytes()[at - 1].is_ascii_whitespace()) {
                    let v = at + key.len();
                    if v >= tag.len() { return String::new(); }
                    let q = tag.as_bytes()[v] as char;
                    if q == '"' || q == '\'' {
                        return match tag[v + 1..].find(q) { Some(e) => decode_entities(&tag[v + 1..v + 1 + e]), None => decode_entities(&tag[v + 1..]) };
                    }
                    let mut e = v;
                    while e < tag.len() && !tag.as_bytes()[e].is_ascii_whitespace() && tag.as_bytes()[e] != b'>' { e += 1; }
                    return decode_entities(&tag[v..e]);
                }
                at += 1;
            }
            String::new()
        }
        struct HtmlParser { page: Page, current: Block, bold: bool, italic: bool, pre: bool, in_title: bool, skip: bool, link: String }
        impl HtmlParser {
            fn flush(&mut self) {
                if !self.pre {
                    while !self.current.runs.is_empty() && (self.current.runs[0].text.is_empty() || self.current.runs[0].text == " ") { self.current.runs.remove(0); }
                    if !self.current.runs.is_empty() && self.current.runs[0].text.starts_with(' ') { self.current.runs[0].text.remove(0); }
                    while !self.current.runs.is_empty() && self.current.runs.last().unwrap().text.ends_with(' ') { self.current.runs.last_mut().unwrap().text.pop(); }
                }
                if !self.current.runs.is_empty() || self.current.kind == BlockKind::Rule { let cur = std::mem::take(&mut self.current); self.page.blocks.push(cur); }
                self.current = Block::default();
            }
            fn add_text(&mut self, text_in: &str) {
                if text_in.is_empty() { return; }
                if self.in_title { self.page.title.push_str(&decode_entities(text_in)); return; }
                if self.skip { return; }
                let mut text = text_in.to_string();
                if !self.pre {
                    let mut collapsed = String::new();
                    for c in text.chars() {
                        if c == ' ' || c == '\n' || c == '\r' || c == '\t' { if collapsed.is_empty() || !collapsed.ends_with(' ') { collapsed.push(' '); } }
                        else { collapsed.push(c); }
                    }
                    text = collapsed;
                    let last_space = !self.current.runs.is_empty() && self.current.runs.last().unwrap().text.ends_with(' ');
                    if (self.current.runs.is_empty() || last_space) && text.starts_with(' ') { text.remove(0); }
                    if text.is_empty() { return; }
                }
                let text = decode_entities(&text);
                if !self.current.runs.is_empty() { let last = self.current.runs.last().unwrap(); if last.bold == self.bold && last.italic == self.italic && last.link == self.link { self.current.runs.last_mut().unwrap().text.push_str(&text); return; } }
                self.current.runs.push(Run { text, bold: self.bold, italic: self.italic, link: self.link.clone() });
            }
        }
        pub fn parse(html: &str) -> Page {
            let mut st = HtmlParser { page: Page::default(), current: Block::default(), bold: false, italic: false, pre: false, in_title: false, skip: false, link: String::new() };
            let lower_all = html.to_ascii_lowercase();
            let mut i = 0usize;
            while i < html.len() {
                let lt = match html[i..].find('<') { Some(p) => i + p, None => { st.add_text(&html[i..]); break; } };
                st.add_text(&html[i..lt]);
                if html[lt..].starts_with("<!--") {
                    i = match html[lt + 4..].find("-->") { Some(p) => lt + 4 + p + 3, None => html.len() };
                    continue;
                }
                let gt = match html[lt..].find('>') { Some(p) => lt + p, None => break };
                let tag = &html[lt + 1..gt];
                i = gt + 1;
                let closing = tag.starts_with('/');
                let raw_name = if closing { &tag[1..] } else { tag };
                let name_full = raw_name.to_ascii_lowercase();
                let name_end = name_full.find(|c: char| c == ' ' || c == '\t' || c == '\r' || c == '\n' || c == '/').unwrap_or(name_full.len());
                let name = &name_full[..name_end];
                if name == "script" || name == "style" || name == "noscript" {
                    if !closing {
                        let needle = format!("</{name}");
                        i = match lower_all[i..].find(&needle) { Some(p) => match html[i + p..].find('>') { Some(g) => i + p + g + 1, None => html.len() }, None => html.len() };
                    }
                    continue;
                }
                if name == "title" { st.in_title = !closing; continue; }
                match name {
                    "b" | "strong" => st.bold = !closing,
                    "i" | "em" => st.italic = !closing,
                    "a" => st.link = if closing { String::new() } else { attribute(tag, "href") },
                    "br" => if st.pre { st.add_text("\n") } else { st.flush() },
                    "hr" => { st.flush(); st.current.kind = BlockKind::Rule; st.flush(); }
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => { st.flush(); if !closing { st.current.kind = match name { "h1" => BlockKind::Heading1, "h2" => BlockKind::Heading2, _ => BlockKind::Heading3 }; } }
                    "li" => { st.flush(); if !closing { st.current.kind = BlockKind::ListItem; } }
                    "pre" => { st.flush(); st.pre = !closing; if st.pre { st.current.kind = BlockKind::Preformatted; } }
                    "p" | "div" | "ul" | "ol" | "table" | "tr" | "blockquote" | "body" | "section" | "article" | "header" | "footer" | "center" | "dd" | "dt" => st.flush(),
                    "td" | "th" => st.add_text(" "),
                    "img" if !closing => { let alt = attribute(tag, "alt"); if !alt.is_empty() { st.add_text(&format!("[{alt}]")); } }
                    _ => {}
                }
            }
            st.flush();
            st.page
        }
    }
    pub fn inert_plugin_note(fl_plugin_name: &str) -> String {
        match fl_plugin_name {
            "Razer Chroma" => "Razer Chroma (keyboard / mouse lighting; not reproduced, the slot is left out)".to_string(),
            "ReWired" => "ReWired (ReWire is discontinued; the channel is left silent)".to_string(),
            "FL Studio Mobile Rack FX" => "FL Studio Mobile Rack FX (its modules are not reproduced; the slot is left out)".to_string(),
            "FL Studio Mobile" | "FL Studio Mobile Rack" => format!("{fl_plugin_name} (its instruments are not reproduced; played with a LYNX SHARE synth preset)"),
            _ => String::new(),
        }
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
    fn flbasic_send_track_and_span_laws() {
        use flbasic::*;
        // tests/FruitySendTests105.inc:79-85 (volume at unity raw 256, Insert 2 / None)
        assert_eq!(send_param_text(1, param_from_raw(256, 0, 320)), "+0.0 dB");
        assert_eq!(send_param_text(3, send_track_value(2)), "Insert 2");
        assert_eq!(send_param_text(3, 0.0), "None");
        // tests/Left167Tests.inc:28-53 and Feat166dTests.inc:141-154: span round-trips
        assert_eq!(save_send_span(&[send_track_value(127)]), LEGACY_SEND_SPAN);
        assert_eq!(save_send_span(&[send_track_value(128)]), MAX_MIXER_TRACKS - 1);
        assert_eq!(save_send_span(&[]), LEGACY_SEND_SPAN);
        for track in 0..=LEGACY_SEND_SPAN {
            assert_eq!(send_track(send_track_value(track)), track);
            let saved = (send_track_value_in_span(send_track_value(track), LEGACY_SEND_SPAN) as f64
                * 10000.0)
                .round()
                / 10000.0;
            assert_eq!(send_track(rescale_send_track_value(saved as f32, LEGACY_SEND_SPAN)), track);
        }
        assert_eq!(send_track(send_track_value(500)), 500);
        assert_eq!(rescale_send_track_value(0.25, MAX_MIXER_TRACKS - 1), 0.25);
        // Pan-O-Matic volume bay (tests/tests.cpp:12359-12360): shape raw 1, volume unity
        assert_eq!(pan_o_matic_param_text(2, param_from_raw(1, 0, 2)), "Triangle");
        assert_eq!(pan_o_matic_param_text(1, param_from_raw(256, 0, 320)), "+0.0 dB");
        assert_eq!(volume_gain(256), 1.0);
        assert_eq!(volume_gain(0), 0.0);
    }

    #[test]
    fn edison_mode_and_max_time_laws() {
        use edison::*;
        // tests/Edison190cdTests.inc:92-118 (fresh slot: On input, 30 min, threshold 0.02)
        let mut params = [0.0f32; PARAM_COUNT];
        params[RECORD_MODE] = mode_value(Mode::OnInput);
        params[APPEND] = 1.0;
        params[MAX_TIME] = 5.0 / 6.0;
        params[NOISE_THRESHOLD] = DEFAULT_NOISE_THRESHOLD;
        assert_eq!(mode_of(&params), Mode::OnInput);
        assert_eq!(max_time_index_of(&params), 5);
        assert_eq!(MAX_MINUTES[5], 30);
        assert_eq!(max_frames_of(&params, 48000.0), 30 * 60 * 48000);
        let mut forever = params;
        forever[MAX_TIME] = 0.0;
        assert_eq!(max_frames_of(&forever, 48000.0), 0);
        assert_eq!(mode_name(Mode::Now), "Now");
        assert_eq!(mode_name(Mode::OnInput), "On input");
        assert_eq!(mode_name(Mode::Input), "Input");
        assert_eq!(mode_name(Mode::OnPlay), "On play");
        for mode in [Mode::Now, Mode::OnInput, Mode::Input, Mode::OnPlay] {
            assert_eq!(mode_of_value(mode_value(mode)), mode);
        }
        // tests/Edison190cdTests.inc:390 (1 min at 1 kHz) and :750 (fresh max-time text)
        let mut one_minute = params;
        one_minute[MAX_TIME] = 1.0 / 6.0;
        assert_eq!(max_frames_of(&one_minute, 1000.0), 60000);
        assert_eq!(param_text(MAX_TIME as i32, params[MAX_TIME]), "30 min");
        // tests/Edison190cdTests.inc:741-748 (open-and-record preset; rest stays fresh)
        let mut armed = params;
        set_open_and_record(&mut armed);
        assert_eq!(mode_of(&armed), Mode::OnPlay);
        assert_eq!(max_time_index_of(&armed), 3);
        assert_eq!(MAX_MINUTES[3], 5);
        assert!(armed[APPEND] < 0.5 && armed[SLAVE] >= 0.5);
        for index in [MUTE_INPUT, LOOP_PLAY, NOISE_THRESHOLD, IGNORE_OWN_SELECTION] {
            assert_eq!(armed[index], params[index], "param {index} must stay fresh");
        }
        // a slot saved before (5 min, the earlier default) keeps its value
        let mut old = params;
        old[MAX_TIME] = 3.0 / 6.0;
        assert_eq!(max_time_index_of(&old), 3);
    }

    #[test]
    fn effector_type_and_rate_laws() {
        use effector::*;
        // tests/tests.cpp:7875-7878
        assert_eq!(type_of(8.0f32 / 11.0), 8);
        assert_eq!(type_name(11), "Ring");
        assert!((rate_beats(0.5, 0.0) - 0.75).abs() < 1e-9); // trunc(8*0.5 + 0.5) = 4 -> 3/4
        assert!((rate_beats(1.0, 0.5) - 2.0).abs() < 1e-9); // 8 * (1 - 0.5)^2
        assert_eq!(type_name(-1), "Distort");
        assert_eq!(type_name(99), "Ring");
        assert_eq!(rate_index(0.0), 0);
        assert_eq!(rate_index(1.0), 8);
        assert_eq!(mod_amount(0.0), -1.0);
        assert_eq!(mod_amount(0.5), 0.0);
        assert_eq!(mod_amount(1.0), 1.0);
        assert!((mod_amount(0.3) + 0.16).abs() < 1e-6);
        // tempo reduce at its maximum floors the period at 1e-3 beats
        assert_eq!(rate_beats(1.0, 1.0), 1e-3);
    }

    #[test]
    fn reeverb_settings_round_trip() {
        use reeverb::{v1, v2};
        // tests/tests.cpp:11467-11475 (extreme settings map back to FL's integers)
        let settings = v2::Settings {
            p: [3000, 5, 384, 1, 0, 200, 221, 20, 2000, -64, 160, 0, 160, 2048, 1],
            tempo_predelay: true,
            mid_side: false,
        };
        let mut params = [0.0f32; v2::PARAM_COUNT];
        v2::to_params(&settings, &mut params);
        assert_eq!(v2::from_params(&params), settings);
        assert_eq!(v2::param_text(0, 0.0), "off");
        assert_eq!(v2::param_text(5, 1.0), "20.0 s");
        // tests/tests.cpp:11501 (Reeverb 1 texts)
        assert_eq!(v1::param_text(5, 0.0), "Brighter");
        assert_eq!(v1::param_text(0, 0.0), "off");
        // Reeverb 1 raw mapping extremes
        let mut raw_params = [0.0f32; v1::PARAM_COUNT];
        raw_params[2] = 1.0;
        raw_params[5] = 1.0;
        let raw = v1::from_params(&raw_params);
        assert_eq!(raw[2], 250);
        assert_eq!(raw[5], 40);
        assert_eq!(v1::param_from_raw(2, 250), 1.0);
        assert_eq!(v1::param_from_raw(2, 0), 0.0);
        assert_eq!(v2::Settings::default().p[0], 75);
        assert_eq!(v2::Settings::default().p[13], 684);
    }

    #[test]
    fn luxeverb_engine_value_and_settings() {
        use luxeverb::*;
        // tests/LuxeVerbTests.inc:58-72 (DLL bit patterns for the control -> engine mapping)
        let cases: [(i32, i32, u32); 37] = [
            (0, -600, 0xc270_0000),
            (0, 703, 0xbf6c_19af),
            (0, 1500, 0x4170_0000),
            (1, 40, 0x4220_0000),
            (1, 12996, 0x466a_6e22),
            (1, 20000, 0x469c_4000),
            (4, 250, 0x3e80_0000),
            (4, 5757, 0x3f87_c9b8),
            (4, 20000, 0x41a0_0000),
            (5, 156, 0x3ef9_335c),
            (5, 5000, 0x43fa_0000),
            (6, 192, 0x407e_ffab),
            (6, 768, 0x4180_0000),
            (8, 35, 0x3eb3_3333),
            (9, 32, 0x41ff_ffff),
            (9, 100, 0x42c8_0000),
            (16, -120, 0xc140_0000),
            (16, 120, 0x4140_0000),
            (17, 2989, 0x4395_7333),
            (23, -1000, 0xbf80_0000),
            (23, 300, 0x3e99_9998),
            (24, -4002, 0xc220_147b),
            (27, 50, 0x0000_0000),
            (30, 301, 0x426f_8466),
            (31, 10, 0x3f80_0000),
            (31, 1000, 0x42c8_0000),
            (34, 2970, 0x4461_7c03),
            (35, 258, 0x4025_1eb8),
            (36, 486, 0x3f30_adb8),
            (36, 5000, 0x40a0_0000),
            (37, 120, 0x3f99_9999),
            (41, -24, 0xc1c0_0000),
            (41, 7, 0x40e0_0000),
            (13, 2, 0x4040_0000),
            (28, 1, 0x4000_0000),
            (0, -601, 0xc270_0000),
            (49, 100, 0x0000_0000),
        ];
        for &(k, v, bits) in &cases {
            assert_eq!(engine_value(k, v).to_bits(), bits, "engineValue({k}, {v})");
        }
        assert_eq!(engine_value(49, 100), 0.0); // out of range control: 0 (header guard)
        // tests/LuxeVerbTests.inc:93-99 (settings round-trip and texts)
        let mut settings = Settings::default();
        settings.raw[0] = -600;
        settings.raw[16] = -84;
        settings.raw[24] = -4000;
        settings.raw[35] = 1800;
        settings.sync = [true, false, true, false];
        let mut params = [0.0f32; ALL_PARAM_COUNT];
        to_params(&settings, &mut params);
        assert_eq!(from_params(&params), settings);
        assert_eq!(param_text(0, 0.0), "-60.0 dB");
        assert_eq!(param_text(13, 0.5), "freeze");
        assert_eq!(param_text(49, 1.0), "on");
        assert_eq!(param_text(16, 1.0), "+12.0 st");
        // tests/Parity172bTests.inc:163-165 (Space texts and decay round-trip)
        assert_eq!(param_text((SPACE_FIRST + sp::SPACE as usize) as i32, 0.5), "2.50 s");
        assert_eq!(param_text((SPACE_FIRST + sp::STYLE as usize) as i32, 1.0), "Plate");
        assert!((sp::decay_seconds(sp::decay_value(4.0)) - 4.0).abs() < 1e-6);
        assert_eq!(Settings::default().raw[0], 746);
        assert_eq!(sp::DEFAULTS[sp::SPACE as usize], 0.5);
    }

    #[test]
    fn fastdist_state_mapping_and_gains() {
        use fastdist::*;
        // tests/tests.cpp:14343-14351 (an imported FL state becomes these controls/params)
        let state = State { pre: 192, threshold: 4, ty: 1, mix: 77, post: 97 };
        let mut params = [0.0f32; PARAM_COUNT];
        to_params(&state, &mut params);
        assert_eq!(from_params(&params), state);
        assert_eq!(params, [1.0, 1.0 / 3.0, 1.0, 0.601_562_5, 0.757_812_5]);
        assert_eq!(param_name(0), "Pre amp");
        assert_eq!(param_name(4), "Post gain");
        assert_eq!(param_name(5), "");
        assert_eq!(param_name(-1), "");
        assert_eq!(level_law(1.0), 1.0);
        assert_eq!(level_law(0.0), 0.0);
        // default instance: gains at unity dry-off (oracle dump of fastdistfx::gains)
        assert_eq!(gains(&State::default()), Gains { dry: 0.0, wet: 1.0, drive: 1.0 });
        let g = gains(&state);
        assert!((g.dry - 0.638_079_1).abs() < 1e-6, "dry={}", g.dry);
        assert!((g.wet - 0.166_546_17).abs() < 1e-6, "wet={}", g.wet);
        assert!((g.drive - 3.548_287_6).abs() < 1e-6, "drive={}", g.drive);
        assert_eq!(param_text(4, 0.0), "-inf dB");
        assert_eq!(param_text(2, 0.0), "A");
        assert_eq!(param_text(2, 1.0), "B");
    }

    #[test]
    fn fastdist_oracle_texts_and_laws() {
        use fastdist::*;
        // Oracle dump of fastdistfx::paramText from liblynx_core.a (v = 0, .1, .25, .3, .5, .7, .75, .9, 1).
        let texts: [[&str; 9]; PARAM_COUNT] = [
            ["-12.7 dB", "-9.8 dB", "-6.0 dB", "-4.8 dB", "+0.0 dB", "+4.6 dB", "+5.6 dB", "+8.8 dB", "+11.0 dB"],
            ["1", "2", "3", "4", "6", "7", "8", "9", "10"],
            ["A", "A", "A", "A", "B", "B", "B", "B", "B"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["-inf dB", "-31.2 dB", "-21.7 dB", "-19.7 dB", "-12.7 dB", "-7.1 dB", "-6.0 dB", "-2.4 dB", "+0.0 dB"],
        ];
        for v in [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0] {
            let k = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0]
                .iter()
                .position(|&x| x.to_bits() == v.to_bits())
                .unwrap();
            for p in 0..PARAM_COUNT as i32 {
                assert_eq!(param_text(p, v), texts[p as usize][k], "paramText({p}, {v})");
            }
        }
        // Oracle dump of fastdistfx::{toParams,gains,fromParams} for raw states.
        let states = [
            State::default(),
            State { pre: 64, threshold: 1, ty: 0, mix: 0, post: 0 },
            State { pre: 192, threshold: 10, ty: 1, mix: 128, post: 128 },
            State { pre: 192, threshold: 4, ty: 1, mix: 77, post: 97 },
            State { pre: 100, threshold: 7, ty: 0, mix: 40, post: 60 },
            State { pre: 128, threshold: 5, ty: 0, mix: 64, post: 100 },
        ];
        let params: [[u32; PARAM_COUNT]; 6] = [
            [0x3f00_0000, 0x3f80_0000, 0x0000_0000, 0x3f80_0000, 0x3f80_0000],
            [0, 0, 0, 0, 0],
            [0x3f80_0000; PARAM_COUNT],
            [0x3f80_0000, 0x3eaa_aaab, 0x3f80_0000, 0x3f1a_0000, 0x3f42_0000],
            [0x3e90_0000, 0x3f2a_aaab, 0x0000_0000, 0x3ea0_0000, 0x3ef0_0000],
            [0x3f00_0000, 0x3ee3_8e39, 0x0000_0000, 0x3f00_0000, 0x3f48_0000],
        ];
        let gains_bits: [[u32; 3]; 6] = [
            [0x0000_0000, 0x3f80_0000, 0x3f80_0000],
            [0x0000_0000, 0x0000_0000, 0x3e6d_38ef],
            [0x0000_0000, 0x3f80_0000, 0x4063_1725],
            [0x3f23_5927, 0x3e2a_8b14, 0x4063_1725],
            [0x3cad_081e, 0x3cbd_d5b1, 0x3f0d_0f08],
            [0x3e6e_e02c, 0x3e02_b649, 0x3f80_0000],
        ];
        for (s, (want_p, want_g)) in states.iter().zip(params.iter().zip(gains_bits.iter())) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want_p, "toParams({s:?})");
            assert_eq!(from_params(&got), *s);
            let g = gains(s);
            assert_eq!([g.dry.to_bits(), g.wet.to_bits(), g.drive.to_bits()], *want_g, "gains({s:?})");
        }
        assert_eq!(param_name(-1), "");
        assert_eq!(param_name(PARAM_COUNT as i32), "");
        assert_eq!(raw_from_param(-1.0, 64, 192), 64);
        assert_eq!(raw_from_param(2.0, 64, 192), 192);
        assert_eq!(level_law(1.0), 1.0);
        assert_eq!(level_law(0.0), 0.0);
    }

    #[test]
    fn flangus_oracle_texts_and_mapping() {
        use flangus::*;
        // Oracle dump of flangusfx::paramText from liblynx_core.a (v = 0, .1, .25, .3, .5, .7, .75, .9, 1).
        let texts: [[&str; 9]; PARAM_COUNT] = [
            ["1", "2", "3", "3", "5", "7", "7", "8", "9"],
            ["0.0 ms", "0.7 ms", "2.0 ms", "2.6 ms", "5.7 ms", "10.8 ms", "12.5 ms", "19.0 ms", "24.8 ms"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["0.0 ms", "2.8 ms", "8.2 ms", "10.4 ms", "23.2 ms", "44.0 ms", "50.4 ms", "76.2 ms", "100.0 ms"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["-100%", "-80%", "-50%", "-40%", "0%", "40%", "50%", "80%", "100%"],
            ["-+0.0 dB", "--4.8 dB", "--12.7 dB", "--15.9 dB", "-inf dB", "-15.9 dB", "-12.7 dB", "-4.8 dB", "+0.0 dB"],
            ["-+0.0 dB", "--4.8 dB", "--12.7 dB", "--15.9 dB", "-inf dB", "-15.9 dB", "-12.7 dB", "-4.8 dB", "+0.0 dB"],
        ];
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0];
        for (k, &v) in values.iter().enumerate() {
            for p in 0..PARAM_COUNT as i32 {
                assert_eq!(param_text(p, v), texts[p as usize][k], "paramText({p}, {v})");
            }
        }
        // Oracle dump of flangusfx::{toParams,fromParams} for raw states.
        let states: [State; 4] = [
            DEFAULTS,
            [1, 0, 0, 0, 0, -128, -128, -128],
            [9, 1024, 1024, 128, 128, 128, 128, 128],
            [5, 333, 700, 40, 80, -20, 50, 90],
        ];
        let params: [[u32; PARAM_COUNT]; 4] = [
            [0x3ec0_0000, 0x3f00_0000, 0x3f40_0000, 0x3d80_0000, 0x3f80_0000, 0x3ec0_0000, 0x3f60_0000, 0x3f60_0000],
            [0; PARAM_COUNT],
            [0x3f80_0000; PARAM_COUNT],
            [0x3f00_0000, 0x3ea6_8000, 0x3f2f_0000, 0x3ea0_0000, 0x3f20_0000, 0x3ed8_0000, 0x3f32_0000, 0x3f5a_0000],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
            assert_eq!(from_params(&got), *s);
        }
        assert_eq!(param_name(0), "Order");
        assert_eq!(param_name(7), "Wet");
        assert_eq!(param_name(-1), "");
        assert_eq!(param_name(PARAM_COUNT as i32), "");
        assert_eq!(control_gain(0), 0.0);
        assert_eq!(control_gain(-128), -1.0);
        assert_eq!(control_gain(128), 1.0);
    }

    #[test]
    fn flanger_oracle_texts_and_mapping() {
        use flanger::*;
        // Oracle dump of flangerfx::paramText from liblynx_core.a (v = 0, .1, .25, .3, .5, .7, .75, .9, 1).
        let texts: [[&str; 9]; PARAM_COUNT] = [
            ["0.00 ms", "0.43 ms", "1.25 ms", "1.58 ms", "3.33 ms", "6.37 ms", "7.50 ms", "12.88 ms", "20.00 ms"],
            ["0.00 ms", "0.43 ms", "1.25 ms", "1.58 ms", "3.33 ms", "6.36 ms", "7.50 ms", "12.86 ms", "20.00 ms"],
            ["0.000 Hz", "0.055 Hz", "0.161 Hz", "0.205 Hz", "0.455 Hz", "0.946 Hz", "1.154 Hz", "2.368 Hz", "5.000 Hz"],
            ["0°", "36°", "90°", "108°", "180°", "252°", "270°", "324°", "360°"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["off", "off", "off", "off", "off", "on", "on", "on", "on"],
            ["off", "off", "off", "off", "off", "on", "on", "on", "on"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
        ];
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0];
        for (k, &v) in values.iter().enumerate() {
            for p in 0..PARAM_COUNT as i32 {
                assert_eq!(param_text(p, v), texts[p as usize][k], "paramText({p}, {v})");
            }
        }
        // Oracle dump of flangerfx::{toParams,fromParams} for raw states.
        let states: [State; 4] = [
            DEFAULTS,
            [0; PARAM_COUNT],
            RAW_MAX,
            [123, 4321, 777, 200, 1234, 321, 45, 512, 256, 4567, 2345, 4321],
        ];
        let params: [[u32; PARAM_COUNT]; 4] = [
            [0x0000_0000, 0x3ecc_cccd, 0x3ecc_cccd, 0x3ea7_d27d, 0x0000_0000, 0x0000_0000, 0x3e6b_851f, 0x0000_0000, 0x3f80_0000, 0x3f33_3333, 0x3f19_999a, 0x3f00_0000],
            [0; PARAM_COUNT],
            [0x3f80_0000; PARAM_COUNT],
            [0x3df6_0000, 0x3f5d_3c36, 0x3e1f_212d, 0x3f0e_38e4, 0x3e7c_b924, 0x3ea0_8000, 0x3ee6_6666, 0x3f00_0000, 0x3e80_0000, 0x3f69_d495, 0x3ef0_20c5, 0x3f5d_3c36],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
            assert_eq!(from_params(&got), *s);
        }
        assert_eq!(param_name(0), "Delay");
        assert_eq!(param_name(11), "Cross");
        assert_eq!(param_name(-1), "");
        assert_eq!(param_name(PARAM_COUNT as i32), "");
        assert_eq!(law(0.0, -0.8), 0.0);
        assert_eq!(law(1.0, -0.8), 1.0);
    }

    #[test]
    fn limiter_oracle_texts_and_mapping() {
        use limiter::*;
        // Oracle dump of fldyn::limiterParamText from liblynx_core.a (v = 0, .1, .25, .3, .5, .7, .75, .9, 1).
        let texts: [[&str; 9]; PARAM_COUNT] = [
            ["-inf dB", "-22.0 dB", "-11.2 dB", "-8.7 dB", "+0.0 dB", "+7.5 dB", "+9.3 dB", "+14.6 dB", "+18.1 dB"],
            ["-inf dB", "-24.7 dB", "-16.0 dB", "-14.2 dB", "-8.7 dB", "-4.7 dB", "-3.9 dB", "-1.5 dB", "+0.0 dB"],
            ["-inf dB", "-18.2 dB", "-8.7 dB", "-6.6 dB", "+0.0 dB", "+5.2 dB", "+6.4 dB", "+9.9 dB", "+12.0 dB"],
            ["0.0 ms", "1.7 ms", "7.5 ms", "10.9 ms", "42.8 ms", "153.2 ms", "209.8 ms", "536.1 ms", "1000.0 ms"],
            ["1", "2", "3", "3", "5", "6", "6", "7", "8"],
            ["0.0 ms", "3.4 ms", "14.9 ms", "21.8 ms", "85.5 ms", "306.4 ms", "419.6 ms", "1072.3 ms", "2000.0 ms"],
            ["1", "2", "3", "3", "5", "6", "6", "7", "8"],
            ["0.0 ms", "1.7 ms", "7.5 ms", "10.9 ms", "42.8 ms", "153.2 ms", "209.8 ms", "536.1 ms", "1000.0 ms"],
            ["-inf dB", "-28.9 dB", "-19.6 dB", "-17.6 dB", "-11.2 dB", "-6.3 dB", "-5.2 dB", "-2.0 dB", "+0.0 dB"],
            ["1:4.00", "1:2.33", "1:1.37", "1:1.23", "1:1.00", "2.5:1", "3.3:1", "9.4:1", "20.0:1"],
            ["-100.0%", "-80.0%", "-50.0%", "-40.0%", "0.0%", "40.0%", "50.0%", "80.0%", "100.0%"],
            ["0.0 ms", "1.7 ms", "7.5 ms", "10.9 ms", "42.8 ms", "153.2 ms", "209.8 ms", "536.1 ms", "1000.0 ms"],
            ["0.0 ms", "3.4 ms", "14.9 ms", "21.8 ms", "85.5 ms", "306.4 ms", "419.6 ms", "1072.3 ms", "2000.0 ms"],
            ["1", "2", "3", "3", "5", "6", "6", "7", "8"],
            ["0.0 ms", "1.7 ms", "7.5 ms", "10.9 ms", "42.8 ms", "153.2 ms", "209.8 ms", "536.1 ms", "1000.0 ms"],
            ["-inf dB", "-28.9 dB", "-19.6 dB", "-17.6 dB", "-11.2 dB", "-6.3 dB", "-5.2 dB", "-2.0 dB", "+0.0 dB"],
            ["-inf dB", "-28.9 dB", "-19.6 dB", "-17.6 dB", "-11.2 dB", "-6.3 dB", "-5.2 dB", "-2.0 dB", "+0.0 dB"],
            ["0.0 ms", "3.4 ms", "14.9 ms", "21.8 ms", "85.5 ms", "306.4 ms", "419.6 ms", "1072.3 ms", "2000.0 ms"],
            ["off", "off", "off", "off", "on", "on", "on", "on", "on"],
        ];
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0];
        for (k, &v) in values.iter().enumerate() {
            for p in 0..PARAM_COUNT as i32 {
                assert_eq!(param_text(p, v), texts[p as usize][k], "paramText({p}, {v})");
            }
        }
        // Oracle dump of fldyn::limiterToParams for raw states.
        let states: [State; 4] = [
            State::default(),
            State { p: MIN, exact_ceiling: false },
            State { p: MAX, exact_ceiling: true },
            State {
                p: [1234, 432, 777, 2000, 5, 3210, 6, 5555, 400, 321, -500, 4321, 2222, 4, 9876, 750, 250, 3333],
                exact_ceiling: true,
            },
        ];
        let params: [[u32; PARAM_COUNT]; 4] = [
            [0x3f00_0000, 0x3f80_0000, 0x3f00_0000, 0x3de4_5a1d, 0x3e92_4925, 0x3f00_0000, 0x3e92_4925, 0x3e93_8ef3, 0x3f80_0000, 0x3f00_0000, 0x3f00_0000, 0x0000_0000, 0x3f2a_a64c, 0x0000_0000, 0x3d85_1eb8, 0x3f80_0000, 0x0000_0000, 0x3ed6_5fd9, 0x0000_0000],
            [0; PARAM_COUNT],
            [0x3f80_0000; PARAM_COUNT],
            [0x3f1d_f3b6, 0x3edd_2f1b, 0x3ec6_e979, 0x3e4c_cccd, 0x3f12_4925, 0x3ea4_5a1d, 0x3f36_db6e, 0x3f0e_353f, 0x3ecc_cccd, 0x3f29_1687, 0x3e80_0000, 0x3edd_3c36, 0x3e63_8866, 0x3edb_6db7, 0x3f7c_d35b, 0x3f40_0000, 0x3e80_0000, 0x3eaa_a64c, 0x3f80_0000],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
            assert_eq!(from_params(&got), *s);
        }
        assert_eq!(param_name(0), "Gain");
        assert_eq!(param_name(18), "Exact ceiling");
        assert_eq!(param_name(-1), "");
        assert_eq!(param_name(PARAM_COUNT as i32), "");
        assert_eq!(law7(1000), 1.0);
        assert_eq!(law3(1000), 1.0);
        assert_eq!(law7(0), 0.0);
        assert_eq!(law3(0), 0.0);
    }

    #[test]
    fn compressor_oracle_texts_and_mapping() {
        use compressor::*;
        // Oracle dump of fldyn::compressorParamText from liblynx_core.a (v = 0, .1, .25, .3, .5, .7, .75, .9, 1).
        let texts: [[&str; 9]; PARAM_COUNT] = [
            ["-60.0 dB", "-54.0 dB", "-45.0 dB", "-42.0 dB", "-30.0 dB", "-18.0 dB", "-15.0 dB", "-6.0 dB", "+0.0 dB"],
            ["0.4:1", "3.4:1", "7.8:1", "9.3:1", "15.2:1", "21.1:1", "22.6:1", "27.0:1", "30.0:1"],
            ["-30.0 dB", "-24.0 dB", "-15.0 dB", "-12.0 dB", "+0.0 dB", "+12.0 dB", "+15.0 dB", "+24.0 dB", "+30.0 dB"],
            ["0.0 ms", "40.0 ms", "100.0 ms", "120.0 ms", "200.0 ms", "280.0 ms", "300.0 ms", "360.0 ms", "400.0 ms"],
            ["1 ms", "401 ms", "1001 ms", "1201 ms", "2001 ms", "2800 ms", "3000 ms", "3600 ms", "4000 ms"],
            ["Hard", "Medium", "Vintage", "Vintage", "Hard/R", "Medium/R", "Medium/R", "Vintage/R", "Soft/R"],
            ["off", "off", "off", "off", "on", "on", "on", "on", "on"],
        ];
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0];
        for (k, &v) in values.iter().enumerate() {
            for p in 0..PARAM_COUNT as i32 {
                assert_eq!(param_text(p, v), texts[p as usize][k], "paramText({p}, {v})");
            }
        }
        // Oracle dump of fldyn::compressorToParams for raw states.
        let states: [State; 4] = [
            State::default(),
            State { p: MIN, lookahead: false },
            State { p: MAX, lookahead: true },
            State { p: [-321, 45, 123, 2500, 3333, 4], lookahead: true },
        ];
        let params: [[u32; PARAM_COUNT]; 4] = [
            [0x3f80_0000, 0x3ca6_0dd6, 0x3f00_0000, 0x3d19_999a, 0x3d4b_d3b3, 0x0000_0000, 0x3f80_0000],
            [0; PARAM_COUNT],
            [0x3f80_0000; PARAM_COUNT],
            [0x3eee_147b, 0x3e0d_d67d, 0x3f34_7ae1, 0x3f20_0000, 0x3f55_4d24, 0x3f12_4925, 0x3f80_0000],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
            assert_eq!(from_params(&got), *s);
        }
        assert_eq!(param_name(0), "Threshold");
        assert_eq!(param_name(6), "Look-ahead");
        assert_eq!(param_name(-1), "");
        assert_eq!(param_name(PARAM_COUNT as i32), "");
    }

    #[test]
    fn wave_shaper_oracle_texts_and_mapping() {
        use wave_shaper::*;
        // Oracle dump of flshape::waveShaperParamText from liblynx_core.a (v = 0, .1, .25, .3, .5, .7, .75, .9, 1).
        let texts: [[&str; 9]; PARAM_COUNT] = [
            ["-9.5 dB", "-7.2 dB", "-4.3 dB", "-3.4 dB", "+0.0 dB", "+3.1 dB", "+3.8 dB", "+5.9 dB", "+7.4 dB"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["-inf dB", "-31.2 dB", "-21.7 dB", "-19.7 dB", "-12.7 dB", "-7.1 dB", "-6.0 dB", "-2.4 dB", "+0.0 dB"],
            ["Off", "Off", "x2", "x2", "x4", "x8", "x8", "x16", "x16"],
            ["Off", "Off", "Off", "Off", "On", "On", "On", "On", "On"],
            ["Off", "Off", "Off", "Off", "On", "On", "On", "On", "On"],
            ["Off", "Off", "Off", "Off", "On", "On", "On", "On", "On"],
            ["Off", "Off", "Off", "Off", "On", "On", "On", "On", "On"],
        ];
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0];
        for (k, &v) in values.iter().enumerate() {
            for p in 0..PARAM_COUNT as i32 {
                assert_eq!(param_text(p, v), texts[p as usize][k], "paramText({p}, {v})");
            }
        }
        // Oracle dump of flshape::waveShaperToParams.
        let states: [State; 2] = [
            State::default(),
            State { p: [100, 40, 120, 3], hq: true, center: true, ..State::default() },
        ];
        let params: [[u32; PARAM_COUNT]; 2] = [
            [0x3f00_0000, 0x3f80_0000, 0x3f80_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000],
            [0x3e90_0000, 0x3ea0_0000, 0x3f70_0000, 0x3f40_0000, 0x3f80_0000, 0x0000_0000, 0x3f80_0000, 0x0000_0000],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
            assert_eq!(from_params(&got), *s);
        }
        assert_eq!(param_name(0), "Pre amp");
        assert_eq!(param_name(7), "Unipolar");
        assert_eq!(param_name(-1), "");
        assert_eq!(param_name(PARAM_COUNT as i32), "");
    }

    #[test]
    fn soft_clipper_oracle_texts_and_mapping() {
        use soft_clipper::*;
        // Oracle dump of flshape::softClipperParamText from liblynx_core.a (v = 0, .1, .25, .3, .5, .7, .75, .9, 1).
        let texts: [[&str; 9]; PARAM_COUNT] = [
            ["-42.1 dB", "-19.2 dB", "-11.8 dB", "-10.3 dB", "-6.0 dB", "-3.2 dB", "-2.5 dB", "-1.0 dB", "-0.1 dB"],
            ["-inf dB", "-29.1 dB", "-19.0 dB", "-16.7 dB", "-9.2 dB", "-2.9 dB", "-1.4 dB", "+2.8 dB", "+5.6 dB"],
        ];
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0];
        for (k, &v) in values.iter().enumerate() {
            for p in 0..PARAM_COUNT as i32 {
                assert_eq!(param_text(p, v), texts[p as usize][k], "paramText({p}, {v})");
            }
        }
        // Oracle dump of flshape::softClipperToParams / softClipperFromParams.
        let states: [State; 4] = [
            State::default(),
            State { threshold: 1, post: 0 },
            State { threshold: 127, post: 160 },
            State { threshold: 77, post: 97 },
        ];
        let params: [[u32; PARAM_COUNT]; 4] = [
            [0x3f49_2492, 0x3f4c_cccd],
            [0x0000_0000, 0x0000_0000],
            [0x3f80_0000, 0x3f80_0000],
            [0x3f1a_69a7, 0x3f1b_3333],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
            assert_eq!(from_params(&got), *s);
        }
        assert_eq!(param_name(0), "Threshold");
        assert_eq!(param_name(1), "Post");
        assert_eq!(param_name(-1), "");
        assert_eq!(param_name(PARAM_COUNT as i32), "");
    }

    #[test]
    fn multiband_oracle_texts_and_output_gain_law() {
        use multiband::*;
        // Oracle dump of flmb::paramText from liblynx_core.a at the preset value 0.587.
        let at_587 = [
            "+2.0 dB", "on", "on", "off", "1991 Hz", "+7.6 dB", "-24.8 dB", "59%", "58.7 ms",
            "591 ms", "59%", "off", "1991 Hz", "1991 Hz", "+7.6 dB", "-24.8 dB", "59%", "58.7 ms",
            "591 ms", "59%", "off", "1991 Hz", "+7.6 dB", "-24.8 dB", "59%", "58.7 ms", "591 ms",
            "59%",
        ];
        for (p, want) in at_587.iter().enumerate() {
            assert_eq!(param_text(p as i32, 0.587), *want, "paramText({p}, 0.587)");
        }
        // Output gain: FL's db(4^v − 1), the full oracle series.
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.587, 0.7, 0.75, 0.9, 1.0];
        let gain = [
            "-inf dB", "-16.6 dB", "-7.7 dB", "-5.8 dB", "+0.0 dB", "+2.0 dB", "+4.3 dB", "+5.2 dB",
            "+7.9 dB", "+9.5 dB",
        ];
        for (&v, &want) in values.iter().zip(gain.iter()) {
            assert_eq!(output_gain_text(v), want, "Output gain at {v}");
        }
        // Oracle dump of flmb::toParams for FL's defaults.
        let mut got = [0.0f32; PARAM_COUNT];
        to_params(&State::default(), &mut got);
        let want: [u32; PARAM_COUNT] = [
            0x3f00_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x3f59_8fc2, 0x3eaa_aa00, 0x3f33_3300,
            0x3f00_0000, 0x3dca_f478, 0x3dba_2e8c, 0x3f4c_cd00, 0x0000_0000, 0x3f59_8fc2, 0x3ea6_0dd6,
            0x3eaa_aa00, 0x3f3e_eb00, 0x3f00_0000, 0x3dca_f478, 0x3dba_2e8c, 0x3f4c_cd00, 0x0000_0000,
            0x3ea6_0dd6, 0x3eaa_aa00, 0x3f33_3300, 0x3f00_0000, 0x3dca_f478, 0x3dba_2e8c, 0x3f4c_cd00,
        ];
        assert_eq!(got.map(f32::to_bits), want);
        assert_eq!(param_name(0), "Output gain");
        assert_eq!(param_name(27), "Low knee");
        assert_eq!(param_name(-1), "");
        assert_eq!(param_name(PARAM_COUNT as i32), "");
    }

    #[test]
    fn delay_bank_oracle_global_texts() {
        use delay_bank::*;
        // Oracle dump of fldbank::globalText from liblynx_core.a (v = 0, .1, .25, .3, .5, .7, .75, .9, 1).
        let texts: [[&str; 9]; PARAM_COUNT] = [
            ["-inf dB", "-31.2 dB", "-21.7 dB", "-19.7 dB", "-12.7 dB", "-7.1 dB", "-6.0 dB", "-2.4 dB", "0.0 dB"],
            ["-inf dB", "-31.2 dB", "-21.7 dB", "-19.7 dB", "-12.7 dB", "-7.1 dB", "-6.0 dB", "-2.4 dB", "0.0 dB"],
            ["-inf dB", "-31.2 dB", "-21.7 dB", "-19.7 dB", "-12.7 dB", "-7.1 dB", "-6.0 dB", "-2.4 dB", "0.0 dB"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
        ];
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0];
        for (k, &v) in values.iter().enumerate() {
            for p in 0..PARAM_COUNT as i32 {
                assert_eq!(param_text(p, v), texts[p as usize][k], "globalText({p}, {v})");
            }
        }
        for raw in [0, 1, 64, 127, 128] {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(&[raw; PARAM_COUNT], &mut got);
            assert_eq!(from_params(&got), [raw; PARAM_COUNT]);
        }
        assert_eq!(param_name(0), "Dry");
        assert_eq!(param_name(3), "Feedback");
        assert_eq!(param_name(-1), "");
        assert_eq!(param_name(PARAM_COUNT as i32), "");
    }

    #[test]
    fn hardcore_oracle_texts_and_mapping() {
        use hardcore::*;
        // Oracle dump of hardcore::paramText from liblynx_core.a at the edges.
        assert_eq!(param_text(0, 0.0), "-24.0 dB");
        assert_eq!(param_text(0, 1.0), "+24.0 dB");
        assert_eq!(param_text(1, 0.5), "+0.0 dB");
        assert_eq!(param_text(3, 0.0), "-18.0 dB");
        assert_eq!(param_text(3, 0.5), "+0.0 dB");
        assert_eq!(param_text(3, 1.0), "+18.0 dB");
        assert_eq!(param_text(2, 0.0), "Off");
        assert_eq!(param_text(2, 1.0), "On");
        assert_eq!(param_text(11, 0.0), "None");
        assert_eq!(param_text(11, 0.5), "Model J");
        assert_eq!(param_text(11, 1.0), "Model T");
        assert_eq!(param_text(45, 0.0), "Empty");
        assert_eq!(param_text(45, 0.5), "Delay");
        assert_eq!(param_text(45, 1.0), "Tubedrive");
        assert_eq!(param_text(12, 0.5), "50%");
        // FL's truncating slot mapping for the cabinet and the box types.
        assert_eq!(from_slot(11, 0.5), 10.0);
        assert_eq!(to_slot(11, 10.9), 0.5);
        assert_eq!(to_slot(11, 20.0), 1.0);
        assert_eq!(from_slot(45, 0.5), 6.0);
        assert_eq!(to_slot(45, 5.9), 5.0 / 11.0);
        assert_eq!(to_slot(0, 2.0), 1.0);
        // Names come from HardcoreFx.cpp's paramName.
        assert_eq!(param_name(0), "Input level");
        assert_eq!(param_name(2), "EQ on");
        assert_eq!(param_name(3), "EQ band 1");
        assert_eq!(param_name(10), "EQ band 8");
        assert_eq!(param_name(11), "Cabinet");
        assert_eq!(param_name(12), "(unused 12)");
        assert_eq!(param_name(13), "Box 1 knob 1");
        assert_eq!(param_name(38), "(unused 38)");
        assert_eq!(param_name(39), "Box 1 on");
        assert_eq!(param_name(44), "(unused 44)");
        assert_eq!(param_name(45), "Box 1 pedal");
        assert_eq!(param_name(49), "Box 5 pedal");
        assert_eq!(pedal_name(1), "Distortion");
        assert_eq!(pedal_name(11), "Tubedrive");
        assert_eq!(pedal_name(-1), "Empty");
        assert_eq!(pedal_name(12), "Empty");
    }

    #[test]
    fn emphasis_oracle_texts_and_mapping() {
        use emphasis::*;
        // Oracle dump of emphasis::paramText from liblynx_core.a: the ceiling row, v = 0…1.
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0];
        let ceiling = ["-inf dB", "-31.34 dB", "-21.71 dB", "-19.55 dB", "-12.70 dB", "-7.21 dB", "-5.95 dB", "-2.32 dB", "0.00 dB"];
        for (&v, &want) in values.iter().zip(ceiling.iter()) {
            assert_eq!(param_text(9, v), want, "Ceiling at {v}");
        }
        // The reported preset value: FL's default ceiling raw 9912 is −0.20 dB.
        assert_eq!(param_text(9, 9912.0 / 10000.0), "-0.20 dB");
        assert_eq!(param_text(9, 0.5), "-12.70 dB");
        assert_eq!(param_text(6, 0.5), "+12.0 dB");
        assert_eq!(param_text(8, 0.0), "Off");
        assert_eq!(param_text(11, 0.5), "4x");
        assert_eq!(param_text(5, 1.0), "Steady");
        // Oracle dump of emphasis::{rawValue,engineValue} at the range ends and defaults.
        assert_eq!(raw_value(2, 0.0), 1);
        assert_eq!(raw_value(2, 1.0), 4);
        assert_eq!(raw_value(11, 1.0), 4);
        assert_eq!(engine_value(2, 4), 3.0);
        assert_eq!(engine_value(6, 10000), 24.0);
        assert_eq!(engine_value(7, 10000), 1.0);
        assert_eq!(engine_value(9, 0), f32::NEG_INFINITY);
        assert_eq!(engine_value(9, 10000), 0.0);
        assert_eq!(engine_value(11, 4), 4.0);
        assert_eq!(engine_value(12, 9), 9.0);
        // The default state round-trips through the slot mapping.
        let mut params = [0.0f32; PARAM_COUNT];
        to_params(&State::default(), &mut params);
        assert_eq!(from_params(&params), State::default());
    }

    #[test]
    fn transmitter_oracle_texts_and_mapping() {
        use transmitter::*;
        // The reported preset value: sustain effect = Diffusion.
        assert_eq!(param_text(SUSTAIN_EFFECT, 0.3), "Diffusion");
        assert_eq!(param_text(SUSTAIN_EFFECT, 0.0), "Saturation");
        assert_eq!(param_text(SUSTAIN_EFFECT, 1.0), "Off");
        assert_eq!(param_text(MODE, 0.0), "Smooth");
        assert_eq!(param_text(MODE, 1.0), "Dense");
        assert_eq!(param_text(HOLD, 0.0), "1.0 ms");
        assert_eq!(param_text(HOLD, 1.0), "250.0 ms");
        assert_eq!(param_text(TRANSIENT_LEVEL, 1.0), "12.0 dB");
        // Oracle dump of the synced delay text and the engine values.
        assert_eq!(synced_text(0), "0:1");
        assert_eq!(synced_text(3000), "4:39");
        assert_eq!(synced_text(7000), "11:10");
        assert_eq!(synced_text(10000), "16:0");
        assert_eq!(engine_value(HOLD, 0), 1.0);
        assert_eq!(engine_value(HOLD, 10000), 250.0);
        assert_eq!(engine_value(TRANSIENT_LEVEL, 10000), 12.0);
        assert_eq!(engine_value(TRANSIENT_TILT, 0), -6.0);
        assert_eq!(engine_value(TRANSIENT_TILT, 10000), 6.0);
        assert_eq!(engine_value(T_DIFF_DELAY, 5000), 1.0);
        assert_eq!(engine_value(T_DELAY_TIME, 0), 0.001);
        assert_eq!(engine_value(LOOKAHEAD, 1), 1.0);
        // FL's raw ranges and their 0..1 mapping.
        assert_eq!(control_range(0), (0, 10000));
        assert_eq!(control_range(LOOKAHEAD), (0, 1));
        assert_eq!(control_range(MODE), (0, 2));
        assert_eq!(control_range(TRANSIENT_EFFECT), (0, 5));
        assert_eq!(control_range(PARAM_COUNT as i32), (0, 1));
        for k in 0..PARAM_COUNT as i32 {
            let (lo, hi) = control_range(k);
            assert_eq!(raw_from_param(k, 0.0), lo);
            assert_eq!(raw_from_param(k, 1.0), hi);
            assert_eq!(param_from_raw(k, lo), 0.0);
            assert_eq!(param_from_raw(k, hi), 1.0);
        }
        // FL's Default preset, from the C++ dump.
        let d = defaults();
        assert_eq!(d[0].to_bits(), 0x3f3f_5c29);
        assert_eq!(d[3].to_bits(), 0x3f5f_d220);
        assert_eq!(d[27].to_bits(), 0x3c6b_edfa);
        assert_eq!(d[38].to_bits(), 0x0000_0000);
        assert_eq!(d[39].to_bits(), 0x3ecc_cccd);
        assert_eq!(d[41].to_bits(), 0x0000_0000);
    }

    #[test]
    fn delay2_oracle_texts_and_mapping() {
        use delay2::*;
        // Oracle dump of fldelay::delay2ParamText from liblynx_core.a (v = 0, .1, .25, .3, .5, .7, .75, .9, 1).
        let texts: [[&str; 9]; PARAM_COUNT] = [
            ["-100%", "-80%", "-50%", "-40%", "0%", "40%", "50%", "80%", "100%"],
            ["0%", "13%", "31%", "38%", "63%", "88%", "94%", "113%", "125%"],
            ["0%", "13%", "31%", "38%", "63%", "88%", "94%", "113%", "125%"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["0:01", "1:30", "4:01", "4:39", "8:01", "11:10", "12:00", "14:19", "16:00"],
            ["-500.0 ms", "-125.9 ms", "-15.3 ms", "-7.4 ms", "0.0 ms", "7.4 ms", "15.3 ms", "125.9 ms", "500.0 ms"],
            ["Normal", "Normal", "Invert", "Invert", "Invert", "Invert", "Ping pong", "Ping pong", "Ping pong"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
        ];
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0];
        for (k, &v) in values.iter().enumerate() {
            for p in 0..PARAM_COUNT as i32 {
                assert_eq!(param_text(p, v), texts[p as usize][k], "delay2ParamText({p}, {v})");
            }
        }
        // The reported preset value: Time = 1:00.
        assert_eq!(param_text(4, 0.0613), "1:00");
        // Oracle dump of fldelay::delay2ToParams for raw states.
        let states: [State; 4] = [
            State { v: [0; PARAM_COUNT] },
            State { v: MIN },
            State { v: MAX },
            State { v: [-30, 77, 97, 40, 48, -200, 1, 64] },
        ];
        let params: [[u32; PARAM_COUNT]; 4] = [
            [0x3f00_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0xbaaa_e3a1, 0x3f00_0000, 0x0000_0000, 0x0000_0000],
            [0; PARAM_COUNT],
            [0x3f80_0000; PARAM_COUNT],
            [0x3ec4_0000, 0x3ef6_6666, 0x3f1b_3333, 0x3ea1_4285, 0x3d7a_fe55, 0x3e9c_0000, 0x3f00_0000, 0x3f00_0000],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
        }
        for s in [State::default(), State { v: MIN }, State { v: MAX }, states[3]] {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(&s, &mut got);
            assert_eq!(from_params(&got), s);
        }
        assert_eq!(param_name(0), "Input pan");
        assert_eq!(param_name(7), "Cutoff");
        assert_eq!(param_name(-1), "");
        assert_eq!(param_name(PARAM_COUNT as i32), "");
    }

    #[test]
    fn frequency_splitter_oracle_texts_and_laws() {
        use frequency_splitter::*;
        // Oracle dump of fsplit::paramText from liblynx_core.a.
        assert_eq!(param_text(0, 0.0), "30.0 Hz");
        assert_eq!(param_text(0, 0.3), "197.3 Hz");
        assert_eq!(param_text(0, 0.7), "2432.3 Hz");
        assert_eq!(param_text(0, 1.0), "16000.0 Hz");
        assert_eq!(param_text(2, 0.0), "6 dB/oct");
        assert_eq!(param_text(2, 0.3), "18 dB/oct");
        assert_eq!(param_text(2, 0.7), "48 dB/oct");
        assert_eq!(param_text(2, 1.0), "96 dB/oct");
        assert_eq!(param_text(4, 0.3), "Normal");
        assert_eq!(param_text(4, 0.7), "FFT");
        assert_eq!(param_text(5, 0.3), "2");
        assert_eq!(param_text(5, 0.7), "3");
        assert_eq!(param_text(6, 0.0), "Lowest (512 samples)");
        assert_eq!(param_text(6, 0.3), "Low (1024 samples)");
        assert_eq!(param_text(6, 0.7), "Higher (8192 samples)");
        assert_eq!(param_text(6, 1.0), "Highest (16384 samples)");
        assert_eq!(param_text(7, 0.0), "2.0 ms");
        assert_eq!(param_text(7, 0.7), "50.2 ms");
        assert_eq!(param_text(8, 0.0), "-inf dB");
        assert_eq!(param_text(8, 0.3), "-4.4 dB");
        assert_eq!(param_text(8, 0.7), "11.5 dB");
        assert_eq!(param_text(8, 1.0), "18.0 dB");
        assert_eq!(param_text(14, 0.3), "Off");
        assert_eq!(param_text(14, 0.7), "On");
        assert_eq!(param_text(28, 0.3), "Off");
        assert_eq!(param_text(28, 0.7), "On");
        // The level law gives the preset's 3 dB at a v inside its run (the display is "3.0 dB").
        assert_eq!(param_text(11, 0.53), "3.0 dB");
        // The derived laws and the FFT sizes.
        assert_eq!(frequency_of(0.0), 30.0);
        assert_eq!(format!("{:.1}", frequency_of(1.0)), "16000.0");
        assert_eq!(level_of(0.0), 0.0);
        assert_eq!(level_of(0.5), 1.0);
        assert!((level_of(1.0) - 7.943_282).abs() < 1e-5);
        assert_eq!(slope_of(0.0), 6);
        assert_eq!(slope_of(0.125), 12);
        assert_eq!(slope_of(1.0), 96);
        assert_eq!(fft_size(0, 44100.0), 512);
        assert_eq!(fft_size(5, 44100.0), 16384);
        assert_eq!(fft_size(0, 22050.0), 256);
    }

    #[test]
    fn transporter_oracle_texts_and_mapping() {
        use transporter::*;
        // Oracle dump of transporter::paramText from liblynx_core.a.
        assert_eq!(param_text(0, 0.3), "-19.6 dB");
        assert_eq!(param_text(0, 0.7), "-7.2 dB");
        assert_eq!(param_text(0, 0.0), "-inf");
        assert_eq!(param_text(0, 1.0), "0.0 dB");
        assert_eq!(param_text(6, 0.3), "Auto-pan 40%");
        assert_eq!(param_text(6, 0.7), "40%");
        // The reported preset value: Spread / auto-pan = 75 %.
        assert_eq!(param_text(6, 0.875), "75%");
        assert_eq!(param_text(7, 0.3), "614 ms");
        assert_eq!(param_text(8, 0.3), "3.75");
        assert_eq!(param_text(10, 0.3), "-0.40");
        assert_eq!(param_text(13, 0.3), "Bouncing");
        assert_eq!(param_text(13, 0.7), "Adaptive");
        assert_eq!(param_text(18, 0.3), "Probabilistic");
        assert_eq!(param_text(18, 0.7), "Deterministic");
        assert_eq!(param_text(19, 0.3), "1/1 dotted");
        assert_eq!(param_text(20, 0.7), "1/16 triplet");
        assert_eq!(param_text(22, 0.0), "Left");
        assert_eq!(param_text(22, 0.5), "Right");
        assert_eq!(param_text(22, 1.0), "Left + right");
        assert_eq!(param_text(23, 0.3), "Mono");
        assert_eq!(param_text(23, 0.7), "Stereo");
        assert_eq!(param_text(24, 0.0), "None");
        assert_eq!(param_text(24, 0.3), "Insert 150");
        // Oracle dump of transporter::toParams for FL's defaults.
        let mut got = [0.0f32; PARAM_COUNT];
        to_params(&State::default(), &mut got);
        let want: [u32; PARAM_COUNT] = [
            0x3f80_0000, 0x3f80_0000, 0x3f80_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x3f00_0000,
            0x3e78_3e10, 0x3e63_8e39, 0x3f00_0000, 0x3f00_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
            0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x3f80_0000,
            0x0000_0000, 0x3f80_0000, 0x3f80_0000, 0x0000_0000,
        ];
        assert_eq!(got.map(f32::to_bits), want);
        assert_eq!(from_params(&got), State::default());
    }

    #[test]
    fn fast_lp_oracle_texts_and_mapping() {
        use fast_lp::*;
        // Oracle dump of flfilter::fastLPParamText from liblynx_core.a.
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0];
        let texts = ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"];
        for (k, &v) in values.iter().enumerate() {
            for p in 0..PARAM_COUNT as i32 {
                assert_eq!(param_text(p, v), texts[k], "fastLPParamText({p}, {v})");
            }
        }
        assert_eq!(param_text(2, 0.5), "");
        // Oracle dump of flfilter::{fastLPToParams,fastLPFromParams}.
        let states: [State; 4] = [
            State::default(),
            State { cutoff: 0, reso: 0 },
            State { cutoff: 1024, reso: 1024 },
            State { cutoff: 333, reso: 700 },
        ];
        let params: [[u32; PARAM_COUNT]; 4] = [
            [0x3f80_0000, 0x0000_0000],
            [0x0000_0000, 0x0000_0000],
            [0x3f80_0000, 0x3f80_0000],
            [0x3ea6_8000, 0x3f2f_0000],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
            assert_eq!(from_params(&got), *s);
        }
        assert_eq!(PARAM_NAMES[0], "Cutoff");
        assert_eq!(PARAM_NAMES[1], "Resonance");
    }

    #[test]
    fn delay3_oracle_texts_and_mapping() {
        use delay3::*;
        // Oracle dump of fldelay::delay3ParamText from liblynx_core.a.
        assert_eq!(param_text(0, 0.3), "30%");
        assert_eq!(param_text(1, 0.3), "True stereo");
        assert_eq!(param_text(1, 0.7), "Ping pong");
        assert_eq!(param_text(2, 0.3), "Off");
        assert_eq!(param_text(2, 0.7), "On");
        assert_eq!(param_text(4, 0.3), "4:39 (41 ms unsynced)");
        assert_eq!(param_text(4, 0.7), "11:10 (371 ms unsynced)");
        assert_eq!(param_text(13, 0.3), "Limit");
        assert_eq!(param_text(13, 0.7), "Saturate");
        assert_eq!(param_text(15, 0.3), "High pass");
        assert_eq!(param_text(15, 0.7), "Band pass");
        assert_eq!(param_text(24, 0.0), "-100%");
        assert_eq!(param_text(24, 0.5), "0%");
        assert_eq!(param_text(24, 1.0), "100%");
        assert_eq!(param_text(-1, 0.5), "");
        assert_eq!(param_text(PARAM_COUNT as i32, 0.5), "");
        // Controls 2, 3 and 13 bypass the normalisation.
        assert_eq!(engine_value(2, 7), 7.0);
        assert_eq!(engine_value(3, 7), 7.0);
        assert_eq!(engine_value(13, 7), 7.0);
        assert_eq!(engine_value(0, 0), 0.0);
        assert_eq!(engine_value(0, 6000), 1.0);
        // Oracle dump of fldelay::delay3ToParams.
        let states: [State; 4] = [
            State { v: [0; PARAM_COUNT] },
            State { v: MIN },
            State { v: MAX },
            State { v: [3000, 2, 0, 1, 48, 2000, 300, 1000, 2000, 3000, 4000, 5000, 1000, 0, 2500, 1, 500, 2000, 1000, 4, 2000, 20000, 3000, 2000, -1500, 4000] },
        ];
        let params: [[u32; PARAM_COUNT]; 4] = [
            [0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x3f00_0000, 0x0000_0000],
            [0; PARAM_COUNT],
            [0x3f80_0000; PARAM_COUNT],
            [0x3f00_0000, 0x3f2a_aaab, 0x0000_0000, 0x3f80_0000, 0x3d7a_fe55, 0x3eaa_aaab, 0x3e99_999a, 0x3e2a_aaab, 0x3eaa_aaab, 0x3f00_0000, 0x3f2a_aaab, 0x3f55_5555, 0x3e2a_aaab, 0x0000_0000, 0x3ed5_5555, 0x3eaa_aaab, 0x3daa_aaab, 0x3eaa_aaab, 0x3e2a_aaab, 0x3a2e_c33e, 0x3eaa_aaab, 0x3eaa_aaab, 0x3f00_0000, 0x3eaa_aaab, 0x3e80_0000, 0x3f2a_aaab],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
        }
        for s in [State::default(), State { v: MIN }, State { v: MAX }, states[3]] {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(&s, &mut got);
            assert_eq!(from_params(&got), s);
        }
        assert_eq!(param_name(0), "Send");
        assert_eq!(param_name(25), "Dry");
        assert_eq!(param_name(-1), "");
        assert_eq!(param_name(PARAM_COUNT as i32), "");
    }

    #[test]
    fn stereo_shaper_oracle_texts_and_mapping() {
        use stereo_shaper::*;
        // Oracle dump of stereofx::stereoShaperParamText from liblynx_core.a.
        assert_eq!(param_text(0, 0.0), "-400%");
        assert_eq!(param_text(0, 0.3), "-70%");
        assert_eq!(param_text(0, 0.5), "0%");
        assert_eq!(param_text(0, 0.7), "70%");
        assert_eq!(param_text(0, 1.0), "400%");
        assert_eq!(param_text(1, 0.3), "-70%");
        assert_eq!(param_text(2, 0.3), "-70%");
        assert_eq!(param_text(3, 0.3), "-70%");
        assert_eq!(param_text(4, 0.0), "L 500.0 ms");
        assert_eq!(param_text(4, 0.3), "L 7.4 ms");
        assert_eq!(param_text(4, 0.5), "off");
        assert_eq!(param_text(4, 0.7), "R 7.4 ms");
        assert_eq!(param_text(4, 1.0), "R 500.0 ms");
        assert_eq!(param_text(5, 0.0), "L 10 Hz");
        assert_eq!(param_text(5, 0.3), "L 735 Hz");
        assert_eq!(param_text(5, 0.5), "off");
        assert_eq!(param_text(5, 0.7), "R 735 Hz");
        assert_eq!(param_text(5, 1.0), "R 10 Hz");
        assert_eq!(param_text(6, 0.3), "pre");
        assert_eq!(param_text(6, 0.5), "post");
        assert_eq!(param_text(7, 0.3), "output");
        assert_eq!(param_text(7, 0.5), "difference");
        assert_eq!(param_text(-1, 0.5), "");
        assert_eq!(param_text(PARAM_COUNT as i32, 0.5), "");
        assert_eq!(matrix_gain(0), 0.0);
        assert_eq!(matrix_gain(12800), 1.0);
        assert_eq!(matrix_gain(-12800), -1.0);
        // Oracle dump of stereofx::stereoShaperToParams.
        let states: [State; 2] = [
            State::default(),
            State { v: [6400, 3200, -3200, -6400, 1024, -2048, 1, 0] },
        ];
        let params: [[u32; PARAM_COUNT]; 2] = [
            [0x3f00_0000, 0x3f40_0000, 0x3f40_0000, 0x3f00_0000, 0x3f00_0000, 0x3f00_0000, 0x0000_0000, 0x0000_0000],
            [0x3f20_0000, 0x3f10_0000, 0x3ee0_0000, 0x3ec0_0000, 0x3f20_0000, 0x3e80_0000, 0x0000_0000, 0x0000_0000],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
        }
        assert_eq!(from_params(&params[0].map(f32::from_bits)), states[0]);
        assert_eq!(
            from_params(&params[1].map(f32::from_bits)),
            State { v: [6400, 3200, -3200, -6400, 1024, -2048, 0, 0] }
        );
    }

    #[test]
    fn stereo_enhancer_oracle_texts_and_mapping() {
        use stereo_enhancer::*;
        // Oracle dump of stereofx::stereoEnhancerParamText from liblynx_core.a.
        assert_eq!(param_text(0, 0.0), "100% L");
        assert_eq!(param_text(0, 0.3), "39% L");
        assert_eq!(param_text(0, 0.5), "0% ");
        assert_eq!(param_text(0, 0.7), "39% R");
        assert_eq!(param_text(0, 1.0), "100% R");
        assert_eq!(param_text(1, 0.0), "-180.0 dB");
        assert_eq!(param_text(1, 0.3), "-16.7 dB");
        assert_eq!(param_text(1, 0.7), "-2.9 dB");
        assert_eq!(param_text(1, 1.0), "5.6 dB");
        assert_eq!(param_text(2, 0.3), "-39%");
        assert_eq!(param_text(2, 0.7), "39%");
        assert_eq!(param_text(3, 0.0), "L 500.0 ms");
        assert_eq!(param_text(3, 0.3), "L 7.4 ms");
        assert_eq!(param_text(3, 0.5), "off");
        assert_eq!(param_text(3, 0.7), "R 7.4 ms");
        assert_eq!(param_text(4, 0.3), "pre");
        assert_eq!(param_text(4, 0.7), "post");
        assert_eq!(param_text(5, 0.3), "invert L");
        assert_eq!(param_text(5, 0.75), "invert R");
        assert_eq!(param_text(5, 0.0), "none");
        assert_eq!(param_text(-1, 0.5), "");
        assert_eq!(param_text(PARAM_COUNT as i32, 0.5), "");
        // Oracle dump of stereofx::stereoEnhancerToParams.
        let states: [State; 4] = [
            State::default(),
            State { pan: -128, volume: 0, separation: -96, delay: -512, post: 0, invert: 0 },
            State { pan: 128, volume: 320, separation: 96, delay: 512, post: 1, invert: 2 },
            State { pan: -40, volume: 200, separation: 30, delay: 100, post: 1, invert: 1 },
        ];
        let params: [[u32; PARAM_COUNT]; 4] = [
            [0x3f00_0000, 0x3f4c_cccd, 0x3f00_0000, 0x3f00_0000, 0x3f80_0000, 0x0000_0000],
            [0; PARAM_COUNT],
            [0x3f80_0000; PARAM_COUNT],
            [0x3eb0_0000, 0x3f20_0000, 0x3f28_0000, 0x3f19_0000, 0x3f80_0000, 0x3f00_0000],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
            assert_eq!(from_params(&got), *s);
        }
    }

    #[test]
    fn transient_processor_oracle_texts_and_mapping() {
        use transient_processor::*;
        // Oracle dump of stereofx::transientProcessorParamText from liblynx_core.a.
        assert_eq!(param_text(0, 0.0), "-100.0%");
        assert_eq!(param_text(0, 0.3), "-40.0%");
        assert_eq!(param_text(0, 0.5), "0.0%");
        assert_eq!(param_text(0, 0.7), "40.0%");
        assert_eq!(param_text(0, 1.0), "100.0%");
        assert_eq!(param_text(1, 0.3), "30.0 %");
        assert_eq!(param_text(1, 0.7), "70.0 %");
        assert_eq!(param_text(2, 0.3), "-40.0%");
        assert_eq!(param_text(3, 0.3), "-3.6 dB");
        assert_eq!(param_text(3, 0.7), "3.6 dB");
        assert_eq!(param_text(4, 0.25), "Mid");
        assert_eq!(param_text(4, 0.75), "Slow");
        assert_eq!(param_text(5, 0.0), "Sharp");
        assert_eq!(param_text(6, 0.3), "94.6 Hz");
        assert_eq!(param_text(6, 0.7), "492.5 Hz");
        assert_eq!(param_text(7, 0.0), "100% Dry/0% Wet");
        assert_eq!(param_text(7, 0.3), "100% Dry/60% Wet");
        assert_eq!(param_text(7, 0.7), "60% Dry/100% Wet");
        assert_eq!(param_text(7, 1.0), "0% Dry/100% Wet");
        assert_eq!(param_text(8, 0.3), "off");
        assert_eq!(param_text(8, 0.7), "on");
        assert_eq!(param_text(-1, 0.5), "");
        assert_eq!(param_text(PARAM_COUNT as i32, 0.5), "");
        // Oracle dump of stereofx::transientProcessorToParams.
        let states: [State; 4] = [
            State::default(),
            State { attack: 0, drive: 0, release: 0, gain: 0, attack_shape: 0, release_shape: 0, split: 0, balance: 0, on: 0 },
            State { attack: 160, drive: 160, release: 160, gain: 160, attack_shape: 2, release_shape: 2, split: 160, balance: 160, on: 1 },
            State { attack: 40, drive: 100, release: 120, gain: 60, attack_shape: 2, release_shape: 0, split: 33, balance: 140, on: 1 },
        ];
        let params: [[u32; PARAM_COUNT]; 4] = [
            [0x3f00_0000, 0x0000_0000, 0x3f00_0000, 0x3f00_0000, 0x3f00_0000, 0x3f00_0000, 0x3f00_0000, 0x3f00_0000, 0x3f80_0000],
            [0; PARAM_COUNT],
            [0x3f80_0000; PARAM_COUNT],
            [0x3e80_0000, 0x3f20_0000, 0x3f40_0000, 0x3ec0_0000, 0x3f80_0000, 0x0000_0000, 0x3e53_3333, 0x3f60_0000, 0x3f80_0000],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
            assert_eq!(from_params(&got), *s);
        }
    }

    #[test]
    fn spreader_oracle_texts_and_mapping() {
        use spreader::*;
        // Oracle dump of stereofx::spreaderParamText from liblynx_core.a.
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0];
        let width = ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"];
        let separation = ["-100%", "-80%", "-50%", "-40%", "0%", "40%", "50%", "80%", "100%"];
        let low = ["10 Hz", "100 Hz", "250 Hz", "300 Hz", "500 Hz", "4300 Hz", "5250 Hz", "8100 Hz", "10000 Hz"];
        let switch = ["off", "off", "off", "off", "on", "on", "on", "on", "on"];
        for (k, &v) in values.iter().enumerate() {
            assert_eq!(param_text(0, v), width[k]);
            assert_eq!(param_text(1, v), separation[k]);
            assert_eq!(param_text(2, v), low[k]);
            assert_eq!(param_text(3, v), switch[k]);
            assert_eq!(param_text(4, v), switch[k]);
        }
        assert_eq!(param_text(-1, 0.5), "");
        assert_eq!(param_text(PARAM_COUNT as i32, 0.5), "");
        // Oracle dump of stereofx::spreaderToParams.
        let states: [State; 4] = [
            State::default(),
            State { width: 0, separation: -10000, low_bypass: 1000, mono_bass: 0, enable: 0 },
            State { width: 10000, separation: 10000, low_bypass: 1000000, mono_bass: 1, enable: 1 },
            State { width: 3000, separation: 2000, low_bypass: 400000, mono_bass: 1, enable: 0 },
        ];
        let params: [[u32; PARAM_COUNT]; 4] = [
            [0x3f00_0000, 0x3f00_0000, 0x3c23_d70a, 0x0000_0000, 0x3f80_0000],
            [0; PARAM_COUNT],
            [0x3f80_0000; PARAM_COUNT],
            [0x3e99_999a, 0x3f19_999a, 0x3ecc_7e14, 0x3f80_0000, 0x0000_0000],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
            assert_eq!(from_params(&got), *s);
        }
    }

    #[test]
    fn facet_eq_oracle_laws() {
        use facet::*;
        // The shape law's special slots and the even grid.
        assert_eq!(shape_name(0.0), "Off");
        assert_eq!(shape_name(0.5), "Low Cut");
        assert_eq!(shape_name(1.0), "Tilt Shelf");
        assert_eq!(shape_name(1.0 / 16.0), "Flat Tilt");
        assert_eq!(shape_name(3.0 / 16.0), "All Pass");
        // The value laws behind the texts.
        assert_eq!(hz(0.0), 10.0);
        assert!((hz(1.0) - 30000.0).abs() < 1e-6);
        assert!((gain_db(0.3) + 12.0).abs() < 1e-5);
        assert!((q(0.5) - 1.0).abs() < 1e-12);
        assert_eq!(slope_db(0.0), 6);
        assert_eq!(slope_db(1.0), 96);
        assert!((output_db(0.3) + 9.6).abs() < 1e-5);
        assert!((gain_scale(0.3) - 0.6).abs() < 1e-6);
        assert!((range_db(0.3) + 12.0).abs() < 1e-5);
        assert!((threshold_db(0.3) + 56.0).abs() < 1e-5);
        assert_eq!(phase_name(0.3), "Natural Phase");
        assert_eq!(solo_band(0.3), 1);
        assert_eq!(placement_name(0.3), "Left");
        assert!((pan_amount(0.3) + 0.4).abs() < 1e-6);
        assert_eq!(analyzer_range_db(0.3), 90.0);
        assert_eq!(analyzer_speed(0.3), 1);
        assert_eq!(analyzer_tilt_db(0.3), 1.5);
        assert_eq!(display_range_db(0.3), 6.0);
        assert_eq!(character_name(0.3), "Subtle");
        assert_eq!(resolution_name(0.3), "Medium");
        assert_eq!(listen_name(0.3), "Source");
        assert_eq!(listen_name(0.8), "Target");
        assert_eq!(param(0, 0), 0);
        assert_eq!(param(7, 4), 39);
    }

    #[test]
    fn apex_limiter_oracle_texts_and_laws() {
        use apex::*;
        // Oracle dump of apex::paramText from liblynx_core.a.
        assert_eq!(param_text(P_GAIN, 0.3), "+9.0 dB");
        assert_eq!(param_text(P_GAIN, 0.7), "+21.0 dB");
        assert_eq!(param_text(P_CEILING, 0.3), "-21.0 dB");
        assert_eq!(param_text(P_LOOKAHEAD, 0.3), "1.50 ms");
        assert_eq!(param_text(P_RELEASE, 0.3), "7.9 ms");
        assert_eq!(param_text(P_RELEASE, 0.7), "126 ms");
        assert_eq!(param_text(P_RELEASE, 1.0), "1.00 s");
        assert_eq!(param_text(P_STYLE, 0.3), "Punch");
        assert_eq!(param_text(P_STYLE, 0.7), "Loud");
        assert_eq!(param_text(P_ATTACK, 0.3), "81 ms");
        assert_eq!(param_text(P_ATTACK, 0.7), "2.40 s");
        assert_eq!(param_text(P_DITHER, 0.3), "18 bits");
        assert_eq!(param_text(P_DITHER, 0.0), "Off");
        assert_eq!(param_text(P_OVERSAMPLING, 0.0), "Off");
        assert_eq!(param_text(P_OVERSAMPLING, 0.3), "2x");
        assert_eq!(param_text(P_OVERSAMPLING, 0.7), "4x");
        assert_eq!(param_text(P_DISPLAY_MODE, 0.3), "Slow");
        assert_eq!(param_text(P_LOUDNESS_TARGET, 0.3), "-16 LUFS");
        assert_eq!(param_text(P_LEVEL_THRESHOLD, 0.3), "-10.8 dB");
        assert_eq!(param_text(P_LEVEL_THRESHOLD, 0.0), "Off");
        assert_eq!(param_text(P_LEVEL_ATTACK, 0.3), "0.79 ms");
        // The laws behind the texts.
        assert!((gain_db(0.3) - 9.0).abs() < 1e-6);
        assert!((ceiling_db(0.3) + 21.0).abs() < 1e-6);
        assert!((lookahead_ms(0.3) - 1.5).abs() < 1e-6);
        assert!((release_value(release_ms(0.3)) - 0.3).abs() < 1e-6);
        assert!((attack_ms(0.3) - 81.0).abs() < 1e-4);
        assert!((level_threshold_db(0.3) + 10.8).abs() < 1e-6);
        assert_eq!(dither_bits(0.7), 22);
        assert_eq!(noise_shaping(0.3), 1);
        assert_eq!(meter_scale(0.3), 2);
        assert_eq!(oversampling_factor(0.7), 4);
        assert_eq!(display_mode(0.7), 3);
        assert_eq!(loudness_target(0.7), -11.0);
    }

    #[test]
    fn newtone_oracle_text() {
        use newtone::*;
        // Oracle dump of newtonefx::paramText from liblynx_core.a.
        assert_eq!(param_text(0, 0.0), "off");
        assert_eq!(param_text(0, 0.3), "off");
        assert_eq!(param_text(0, 0.5), "on");
        assert_eq!(param_text(0, 0.7), "on");
        assert_eq!(param_text(0, 1.0), "on");
        assert_eq!(param_text(1, 0.5), "");
        assert_eq!(to_param(false), 0.0);
        assert_eq!(to_param(true), 1.0);
        assert!(!from_param(0.3));
        assert!(from_param(0.5));
    }

    #[test]
    fn fruity_filter_oracle_texts_and_mapping() {
        use fruity_filter::*;
        // Oracle dump of flfilter::filterParamText from liblynx_core.a (v = 0, .1, .25, .3, .5, .7, .75, .9, 1).
        let texts: [[&str; 9]; PARAM_COUNT] = [
            ["0 Hz", "108 Hz", "353 Hz", "465 Hz", "1152 Hz", "2479 Hz", "2974 Hz", "5101 Hz", "7350 Hz"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["0%", "10%", "25%", "30%", "50%", "70%", "75%", "90%", "100%"],
            ["Off", "Off", "Off", "Off", "On", "On", "On", "On", "On"],
            ["Off", "Off", "Off", "Off", "On", "On", "On", "On", "On"],
        ];
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.5, 0.7, 0.75, 0.9, 1.0];
        for (k, &v) in values.iter().enumerate() {
            for p in 0..PARAM_COUNT as i32 {
                assert_eq!(param_text(p, v), texts[p as usize][k], "filterParamText({p}, {v})");
            }
        }
        assert_eq!(param_text(-1, 0.5), "");
        assert_eq!(param_text(PARAM_COUNT as i32, 0.5), "");
        // Oracle dump of flfilter::filterToParams.
        let states: [State; 4] = [
            State::default(),
            State { raw: [0; 6], center: false },
            State { raw: [1024, 1024, 1024, 1024, 1024, 1], center: true },
            State { raw: [333, 700, 512, 256, 900, 1], center: false },
        ];
        let params: [[u32; PARAM_COUNT]; 4] = [
            [0x3f80_0000, 0x3e4d_0000, 0x3f80_0000, 0x0000_0000, 0x3f00_0000, 0x0000_0000, 0x0000_0000],
            [0; PARAM_COUNT],
            [0x3f80_0000; PARAM_COUNT],
            [0x3ea6_8000, 0x3f2f_0000, 0x3f00_0000, 0x3e80_0000, 0x3f61_0000, 0x3f80_0000, 0x0000_0000],
        ];
        for (s, want) in states.iter().zip(params.iter()) {
            let mut got = [0.0f32; PARAM_COUNT];
            to_params(s, &mut got);
            assert_eq!(got.map(f32::to_bits), *want, "toParams({s:?})");
            assert_eq!(from_params(&got), *s);
        }
    }

    #[test]
    fn free_filter_oracle_texts() {
        use free_filter::*;
        // Oracle dump of flfilter::freeFilterParamText from liblynx_core.a.
        let values = [0.0f32, 0.1, 0.25, 0.3, 0.35, 0.5, 0.6, 0.65, 0.7, 0.75, 0.9, 1.0];
        let texts: [[&str; 12]; PARAM_COUNT] = [
            ["Low pass", "Low pass", "Band pass", "High pass", "High pass", "Notch", "Low shelf", "Low shelf", "Low shelf", "Peaking", "High shelf", "High shelf"],
            ["10 Hz", "104 Hz", "357 Hz", "489 Hz", "654 Hz", "1457 Hz", "2400 Hz", "3061 Hz", "3895 Hz", "4944 Hz", "10030 Hz", "16000 Hz"],
            ["0%", "10%", "25%", "30%", "35%", "50%", "60%", "65%", "70%", "75%", "90%", "100%"],
            ["-18.0 dB", "-14.4 dB", "-9.0 dB", "-7.2 dB", "-5.4 dB", "+0.0 dB", "+3.6 dB", "+5.4 dB", "+7.2 dB", "+9.0 dB", "+14.4 dB", "+18.0 dB"],
            ["Off", "Off", "Off", "Off", "Off", "On", "On", "On", "On", "On", "On", "On"],
        ];
        for (k, &v) in values.iter().enumerate() {
            for p in 0..PARAM_COUNT as i32 {
                assert_eq!(param_text(p, v), texts[p as usize][k], "paramText({p}, {v})");
            }
        }
        // Every FL type is reachable, including the two the sampled oracle grid never shows.
        let shown: Vec<&str> = [0.0f32, 0.2, 0.3, 0.5, 0.6, 0.75, 1.0]
            .iter()
            .map(|&v| TYPES.iter().find(|&&t| t == param_text(0, v)).copied().unwrap())
            .collect();
        for t in TYPES {
            assert!(shown.contains(&t), "type {t} unreachable: {shown:?}");
        }
        assert_eq!(param_text(5, 0.5), "");
    }

    #[test]
    fn hwinsert_cpp_cases() {
        use hwinsert::*;
        // tests/HwInsert164Tests.inc hw164_params_and_defaults
        assert_eq!(PARAM_COUNT, 10);
        for c in -1..=MAX_CHANNEL { assert_eq!(channel_of(channel_value(c)), c); }
        for s in [0, 1, 64, 371, 4096, 65535] { assert_eq!(round_trip_of(round_trip_value(s)), s); }
        assert_eq!(param_text(OUTPUT, channel_value(2)), "Out 3");
        assert_eq!(param_text(INPUT, channel_value(0)), "In 1");
        assert_eq!(param_text(SEND, db_value(-6.0)), "-6.0 dB");
        assert_eq!(param_text(ROUND_TRIP, round_trip_value(512)), "512 smp");
        // Laws and remaining branches (off-grid values derived from the C++ laws).
        assert!((db_of(0.5)).abs() < 1e-6);
        assert!((gain_of(db_value(-6.0)) - 10f32.powf(-0.3)).abs() < 1e-6);
        assert_eq!(param_text(RETURN_GAIN, 0.3), "-9.6 dB");
        assert_eq!(param_text(DRY_WET, 0.3), "30%");
        assert_eq!(param_text(DRY_WET, 0.7), "70%");
        assert_eq!(param_text(INVERT, 0.3), "Normal");
        assert_eq!(param_text(INVERT, 0.7), "Inverted");
        assert_eq!(param_text(OUTPUT, 0.0), "None");
        assert_eq!(param_text(OUTPUT_MONO, 0.3), "Stereo");
        assert_eq!(param_text(OUTPUT_MONO, 0.7), "Mono");
        assert_eq!(param_text(INPUT_STEREO, 0.3), "Mono");
        assert_eq!(param_text(INPUT_STEREO, 0.7), "Stereo");
        assert_eq!(param_text(PING, 0.7), "");
        assert_eq!(param_text(-1, 0.5), "");
        assert_eq!(param_text(PARAM_COUNT, 0.5), "");
        let mut p = [0.0f32; PARAM_COUNT as usize];
        assert!(!is_routed(&p));
        p[OUTPUT as usize] = channel_value(2);
        p[INPUT as usize] = channel_value(0);
        assert!(is_routed(&p));
        assert_eq!(output_mode_of(&p), OutputMode::Stereo);
        p[OUTPUT_MONO as usize] = 1.0;
        assert_eq!(output_mode_of(&p), OutputMode::MonoSum);
        let mut state = Vec::new();
        set_measured_setup(&mut state, "driverX");
        assert_eq!(measured_setup(&state), "driverX");
        assert_eq!(measured_setup(b"nope"), "");
    }

    #[test]
    fn scratcher_cpp_cases() {
        use scratcher::*;
        // tests/FlScratch165Tests.inc flscr165_controls_and_state + Dvs167Tests.inc dvs167_types_and_state
        assert_eq!(control_range(WAVE_POS).1, 30000);
        assert_eq!(control_range(PAN).0, -128);
        assert_eq!(control_range(VOLUME).1, 255);
        assert_eq!(raw_of_value(VOLUME, 0.78), 199);
        assert_eq!(raw_of_value(WAVE_POS, 0.111), 3330);
        assert_eq!(raw_of_value(PAN, 0.5), 0);
        assert_eq!(value_of_raw(WAVE_POS, 30000), 1.0);
        assert_eq!(value_of_raw(TRANSPORT, -1), 0.0);
        assert_eq!(transport_of(0.0), -1);
        assert_eq!(transport_of(0.5), 0);
        assert_eq!(transport_of(1.0), 1);
        assert_eq!(rotations_of(0.5), 9);
        assert_eq!(quantize(SPEED, 0.504), value_of_raw(SPEED, 50));
        let d = defaults();
        assert_eq!(raw_of_value(WAVE_POS, d[WAVE_POS as usize]), 690);
        assert_eq!(raw_of_value(VOLUME, d[VOLUME as usize]), 199);
        assert_eq!(transport_of(d[TRANSPORT as usize]), 0);
        assert_eq!(param_text(TRANSPORT, 1.0), "Forwards");
        assert_eq!(param_text(TRANSPORT, 0.0), "Backwards");
        assert_eq!(param_text(TRANSPORT, 0.5), "Stopped");
        assert_eq!(param_text(SPEED, 0.5), "1.00x");
        assert_eq!(param_text(ROTATIONS, 0.5), "+0");
        assert_eq!(param_text(ROTATIONS, 0.0), "-9");
        assert_eq!(param_text(WAVE_POS, 0.3), "30.0%");
        assert_eq!(param_text(MUTE, 0.3), "Off");
        assert_eq!(param_text(MUTE, 0.7), "On");
        assert_eq!(param_text(ACCEL, 0.3), "30%");
        assert_eq!(param_text(PAN, 0.5), "Centered");
        assert_eq!(param_text(PAN, 0.0), "100% left");
        assert_eq!(param_text(PAN, 1.0), "100% right");
        assert_eq!(param_text(PAN, 0.75), "50% right");
        assert_eq!(param_text(VOLUME, 0.0), "-inf dB");
        assert_eq!(param_text(VOLUME, 1.0), "0.0 dB");
        assert_eq!(param_text(SMOOTH1, 0.3), "30.0%");
        assert_eq!(param_text(-1, 0.5), "");
        assert_eq!(param_text(PARAM_COUNT, 0.5), "");
        // DVS combo mapping (Dvs167Tests.inc)
        use super::dvs::*;
        assert_eq!(state_of_combo(0), -1);
        assert_eq!(state_of_combo(1), 1);
        assert_eq!(state_of_combo(7), 7);
        assert_eq!(state_of_combo(8), 0);
        for c in 0..COMBO_COUNT { assert_eq!(combo_of_state(state_of_combo(c)), c); }
        assert_eq!(combo_name(3), "Serato CD");
        assert_eq!(combo_name(8), "Timecode CD");
        assert_eq!(combo_name(99), "Off");
        assert!(supported(1) && supported(5) && !supported(0) && !supported(6) && !supported(-1));
        let f1 = format(1).unwrap();
        assert_eq!(f1.length, 710000);
        assert_eq!(f1.offset, 25.7);
        assert_eq!(format(4).unwrap().resolution, 2000);
        assert_eq!(format(5).unwrap().bits, 23);
        assert_eq!(format(5).unwrap().flags, 0x70);
        assert_eq!(format(3).unwrap().taps, 0x34d54);
        // Register maximal-length check (first 20000 states distinct, as in the C++ test).
        let mut seen = std::collections::HashSet::new();
        let mut s = f1.seed;
        for _ in 0..20000 { seen.insert(s); s = next_state(s, &f1); }
        assert_eq!(seen.len(), 20000);
        for st in -1..=7 { assert_eq!(timecode_of(timecode_value(st)), st); }
        assert_eq!(param_text(TIMECODE_TYPE, timecode_value(4)), "Traktor Skratch Mk1, Side A");
        assert_eq!(param_text(RIAA_PREAMP, 1.0), "On");
        assert_eq!(param_text(RIAA_PREAMP, 0.0), "Off");
        // FL state round-trip (FlScratch165Tests.inc)
        let blob = to_fl(&d, "x.wav", 2, true);
        let st = parse(&blob).unwrap();
        assert_eq!(st.version, 0xF462A);
        assert_eq!(st.timecode, 2);
        assert!(st.riaa);
        assert_eq!(st.sample_path, "x.wav");
        assert_eq!(st.values, d);
        let off = parse(&to_fl(&d, "", -1, false)).unwrap();
        assert_eq!(off.timecode, -1);
        assert!(!off.riaa);
        assert!(parse(&[1, 2, 3]).is_none());
        // RIAA coefficients (Scratcher.cpp riaaCoefficients)
        let c = riaa_coefficients(44100.0);
        assert_eq!(c[0], 20.0);
        assert!((c[2] + c[3].abs()).abs() < 1.0); // -(p1+p2), p1*p2 with both poles in (0,1)
        assert!(c[1] < 0.0 && c[2] < 0.0 && c[3] > 0.0);
    }

    #[test]
    fn scratcher_prepare_sample_cpp_cases() {
        use scratcher::*;
        // tests/FlScratch165Tests.inc flscr165_sample_as_fl_hosts_it
        let l = [0.5f32, -0.25, 0.1];
        let r = [0.125f32, 0.0, 0.3];
        let t = prepare_sample(&l, Some(&r), 44100.0).unwrap();
        assert_eq!(t.n, 3);
        assert_eq!(t.frames.len(), 8);
        assert_eq!(t.frames[0], (0.5f64 * 32767.0).round() as f32 / 32768.0);
        assert_eq!(t.frames[1], (0.125f64 * 32767.0).round() as f32 / 32768.0);
        assert_eq!(t.frames[6], t.frames[1]);
        assert_eq!(t.frames[7], t.frames[1]);
        let g = [16384.0f32 / 32768.0, -3.0f32 / 32768.0];
        let grid = prepare_sample(&g, None, 44100.0).unwrap();
        assert_eq!(grid.frames[0], g[0]);
        assert_eq!(grid.frames[1], g[0]);
        assert_eq!(grid.frames[2], g[1]);
        assert_eq!(grid.frames[4], g[0]);
        let long48 = vec![0.0f32; 48000];
        assert_eq!(prepare_sample(&long48, None, 48000.0).unwrap().n, 44100);
        assert!(prepare_sample(&[0.5], None, 44100.0).is_none());
    }

    #[test]
    fn fl_pitch_shifter_offgrid_texts() {
        // Derived from PitchShifterFl.cpp psfl::paramText laws (raw = min + lround(v*(max-min)))
        // through the registry dispatch (lynx-dsp-e pitch_shifter_fl::param_text).
        use crate::EffectKind;
        let f = |p: usize, v: f32| crate::format_effect_param(EffectKind::FlPitchShifter, p, v, 120.0);
        assert_eq!(f(0, 0.0), "-12.00 st");
        assert_eq!(f(0, 0.3), "-4.80 st");
        assert_eq!(f(0, 0.7), "+4.80 st");
        assert_eq!(f(0, 1.0), "+12.00 st");
        assert_eq!(f(2, 0.0), "left");
        assert_eq!(f(2, 0.5), "right");
        assert_eq!(f(2, 1.0), "left + right");
        assert_eq!(f(3, 0.5), "50%");
        assert_eq!(f(4, 0.5), "85 ms");
        assert_eq!(f(5, 0.3), "220%");
        assert_eq!(f(8, 0.0), "1 ms");
        assert_eq!(f(8, 1.0), "1000 ms");
        assert_eq!(f(10, 0.0), "off");
        assert_eq!(f(10, 0.5), "pre");
        assert_eq!(f(11, 1.0), "100%");
        assert_eq!(f(12, 0.0), "relative");
        assert_eq!(f(12, 1.0), "C6");
        assert_eq!(f(13, 0.3), "FFT");
        assert_eq!(f(13, 0.7), "granular");
        assert_eq!(f(14, 0.7), "accurate");
        assert_eq!(f(15, 0.3), "off");
        assert_eq!(f(15, 0.7), "on");
    }

    #[test]
    fn lynxtune_cpp_cases() {
        use lynxtune::*;
        // tests/LynxTuneTests95.inc (format texts) + Parity128c/135w/147b/150a/152 cases
        assert_eq!(PARAM_COUNT, 96);
        assert_eq!(crate::format_effect_param(crate::EffectKind::LynxTune, MIDI_CHANNEL as usize, 3.0 / 128.0, 120.0), "Channel 3");
        assert_eq!(crate::format_effect_param(crate::EffectKind::LynxTune, MIDI_CHANNEL as usize, 0.0, 120.0), "Off");
        assert_eq!(param_text(SCALE, 1.0 / 13.0), "Major");
        assert_eq!(param_text(RETUNE, retune_value_for_test()), "20 ms");
        assert_eq!(param_text(REFERENCE, 0.5), "440.0 Hz");
        assert_eq!(param_text(RANGE, 1.0 / 3.0), "Alto / Tenor");
        assert_eq!(param_text(TRANSPOSE, 1.0), "+12 st");
        assert_eq!(param_text(NATURAL_VIBRATO, 0.75), "+6.0 dB");
        assert_eq!(param_text(VIBRATO_SHAPE, 1.0 / 3.0), "Sine");
        assert_eq!(param_text(MORE_SCALES, 1.0), "Diminished");
        assert_eq!(param_text(MORE_SCALES, 0.5), "Whole tone");
        assert_eq!(param_text(SPEED, speed_value(15.0)), "15 ms");
        assert_eq!(param_text(TOLERANCE_CENTS, 0.0), "Off");
        assert_eq!(param_text(TOLERANCE_TIME, 0.0), "Off");
        assert_eq!(param_text(VIBRATO_AMOUNT, 0.5), "100%");
        assert_eq!(param_text(RANGE_HIGH, range_note_value(60)), "C4");
        assert_eq!(param_text(RANGE_LOW, range_note_value(60)), "C4");
        assert_eq!(param_text(RANGE_LOW, 0.0), "C-1");
        assert_eq!(param_text(NOTE_DIR_C + 3, 0.5), "Up");
        assert_eq!(param_text(NOTE_DIR_C, 0.0), "Nearest");
        assert_eq!(param_text(NOTE_DIR_C, 1.0), "Down");
        assert_eq!(param_text(KEY, 0.0), "C");
        assert_eq!(param_text(KEY, 4.0 / 11.0), "E");
        assert_eq!(param_text(KEY_MAP1, 0.5), "keys 24-31");
        assert_eq!(param_text(KEY_MAP1 + 11, 0.5), "keys 112-119");
        assert_eq!(param_text(THROAT_LENGTH, 0.5), "100%");
        assert_eq!(param_text(THROAT_LENGTH, 0.0), "50%");
        assert_eq!(param_text(THROAT_LENGTH, 1.0), "180%");
        assert_eq!(param_text(VIBRATO_AMPLITUDE, 0.5), "15.0");
        assert_eq!(param_text(TRANSPOSE_IN_SCALE, 0.7), "In scale");
        assert_eq!(param_text(TRANSPOSE_IN_SCALE, 0.3), "Ignoring scale");
        assert_eq!(param_text(SCALE_TRANSPOSE, 0.5), "+0 steps");
        assert_eq!(param_text(SCALE_TRANSPOSE, 1.0), "+7 steps");
        assert_eq!(param_text(REFERENCE_TONE_LEVEL, 0.5), "+0.0 dB");
        assert_eq!(param_text(BREATHINESS, 0.3), "30%");
        assert_eq!(param_text(NOTE_C, 0.7), "On");
        assert_eq!(param_text(BYPASS_C + 2, 0.3), "Off");
        assert_eq!(param_text(999, 0.5), "0.50");
        // Laws (LynxTune.cpp)
        assert!((retune_ms(0.5) - 100.0).abs() < 1e-9);
        assert!((speed_ms(0.5) - 50.0).abs() < 1e-9);
        assert!((speed_ms(speed_value(15.0)) - 15.0).abs() < 1e-4);
        assert!((speed_ms(speed_value(800.0)) - 800.0).abs() < 1e-3);
        assert!((throat_percent(0.5) - 100.0).abs() < 1e-9);
        assert!((throat_value(throat_percent(0.37)) - 0.37).abs() < 1e-6);
        assert!((throat_semitones(200.0) + 12.0 * 1.8f64.log2() * 0.93).abs() < 1e-9); // clamped to 180%
        assert_eq!(midi_channel_index(0.0), -1);
        assert_eq!(midi_channel_index(3.0 / 128.0), 2);
        assert_eq!(transpose_semitones(0.5), 0);
        assert_eq!(effective_scale(1.0 / 13.0, 0.0), super::vocal::MAJOR);
        assert_eq!(effective_scale(0.0, 0.5), super::vocal::WHOLE_TONE);
        assert_eq!(effective_scale(0.0, 1.0), super::vocal::DIMINISHED);
        assert!(latency_for(44100.0, 0, true) < latency_for(44100.0, 3, false));
        assert_eq!(latency_for(48000.0, 1, true), ((0.5f64 * 48000.0 / 80.0).ceil() as i32) + 4);
        assert_eq!(range_preset_notes(6), (0, 127));
        assert_eq!(range_preset_name(0), "Bass");
        // transposeInScaleNote: C major mask 0xAD5? (major from C) -- steps within scale
        let cmaj = super::vocal::scale_mask(super::vocal::MAJOR, 0, 0xfff);
        assert_eq!(transpose_in_scale_note(60, cmaj, 1), 62);
        assert_eq!(transpose_in_scale_note(60, cmaj, -1), 59);
        assert_eq!(transpose_in_scale_note(61, cmaj, 1), 63); // C# moves from C, +1 step to D, keeps distance
        assert_eq!(transpose_in_scale_note(60, 0, 3), 60);
        // Key map (round 152)
        let mut p = [0.0f32; PARAM_COUNT as usize];
        assert!(!any_key_override(&p));
        set_key_override(&mut p, 24, KeyStatus::RemovedUp);
        assert_eq!(key_override(&p, 24), KeyStatus::RemovedUp);
        assert_eq!(key_override(&p, 25), KeyStatus::Follow);
        assert_eq!(key_override(&p, 23), KeyStatus::Follow);
        assert!(any_key_override(&p));
        set_key_override(&mut p, 119, KeyStatus::Bypass);
        assert_eq!(key_override(&p, 119), KeyStatus::Bypass);
        clear_key_overrides(&mut p);
        assert!(!any_key_override(&p));
        // noteStatus / targetNoteKeys / targetNote
        for i in 0..PARAM_COUNT as usize { p[i] = 1.0; }
        p[GROUP_OCTAVES as usize] = 1.0;
        assert_eq!(note_status(&p, 60, 0xfff), KeyStatus::Bypass); // all params 1.0: Bypass C is on
        p[BYPASS_C as usize] = 0.0;
        assert_eq!(note_status(&p, 60, 0xfff), KeyStatus::Legal);
        p[NOTE_DIR_C as usize] = 0.5; // C up
        assert_eq!(note_status(&p, 60, 0x0), KeyStatus::RemovedUp);
        assert_eq!(next_remove_status(KeyStatus::Legal), KeyStatus::Removed);
        assert_eq!(next_remove_status(KeyStatus::Removed), KeyStatus::RemovedUp);
        assert_eq!(next_remove_status(KeyStatus::RemovedUp), KeyStatus::RemovedDown);
        assert_eq!(next_remove_status(KeyStatus::RemovedDown), KeyStatus::Legal);
        assert_eq!(next_remove_status(KeyStatus::Bypass), KeyStatus::Removed);
        assert_eq!(target_note(60.4, 0xfff, -1, 0.0, None), 60);
        assert_eq!(target_note(60.4, 0xfff, 61, 0.03, None), 60);
        assert_eq!(target_note(60.6, 0xfff, 61, 0.03, None), 61); // hysteresis keeps current
    }
    fn retune_value_for_test() -> f32 { (20.0f64 / 400.0).sqrt() as f32 }

    #[test]
    fn flextra_mute2_cpp_cases() {
        use flextra::mute2::*;
        // tests/FlPlugins165Tests.inc fl165g_mute2_channels_and_switch
        assert!(sound_on(0.5) && sound_on(1.0) && !sound_on(0.49) && !sound_on(0.0));
        assert_eq!(channel_of(0.0), Channel::Left);
        assert_eq!(channel_of(1.0 / 3.0), Channel::Both);
        assert_eq!(channel_of(2.0 / 3.0), Channel::Right);
        assert_eq!(channel_of(1.0), Channel::Right);
        assert_eq!(channel_of(0.5), Channel::Right);
        assert_eq!(channel_of(0.16), Channel::Left);
        assert_eq!(param_text(MUTE, 1.0), "On");
        assert_eq!(param_text(MUTE, 0.0), "Off");
        assert_eq!(param_text(CHANNEL, 1.0 / 3.0), "L + R");
        assert_eq!(param_text(CHANNEL, 0.0), "L");
        assert_eq!(param_text(CHANNEL, 1.0), "R");
        assert_eq!(param_text(2, 0.5), "");
        for c in [Channel::Left, Channel::Both, Channel::Right] {
            for m in [0.0f32, 1.0] {
                let mut l = vec![0.5f32; 64];
                let mut r = vec![-0.25f32; 64];
                process_buffers(&mut l, &mut r, m, channel_value(c));
                if m >= 0.5 { assert!(l[10] != 0.0 && r[10] != 0.0 && l[63] == 0.5 && r[0] == -0.25); }
                else { assert_eq!(l[10] != 0.0, c == Channel::Right); assert_eq!(r[10] != 0.0, c == Channel::Left); }
            }
        }
        let ints = |v: &[i32]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
        let p = from_fl(&ints(&[1, 1, 0])).unwrap();
        assert!(sound_on(p[MUTE as usize]) && channel_of(p[CHANNEL as usize]) == Channel::Left);
        let p = from_fl(&ints(&[1, 0, 2])).unwrap();
        assert!(!sound_on(p[0]) && channel_of(p[1]) == Channel::Right);
        assert!(from_fl(&ints(&[1, 0])).is_none());
        assert!(from_fl(&ints(&[7, 0, 0])).is_none());
    }

    #[test]
    fn flextra_bigclock_cpp_cases() {
        use flextra::bigclock::*;
        // tests/FlPlugins165Tests.inc fl165g_big_clock_text (pattern mode, 4/4: per-bar = 4*960)
        let ticks = 11.0 * 4.0 * PPQ + 2.0 * PPQ + TICKS_PER_STEP + 170.0;
        assert_eq!(clock_text_pattern(ticks, 4.0 * PPQ, 0.0, Display::BarBeatTick), "12:03:41");
        assert_eq!(clock_text_pattern(ticks, 4.0 * PPQ, 0.0, Display::BarStepTick), "12:10:17");
        assert_eq!(clock_text_pattern(0.0, 4.0 * PPQ, 0.0, Display::BarBeatTick), "1:01:00");
        assert_eq!(clock_text_pattern(PPQ * 2.0 * 61.5, 4.0 * PPQ, 61.5, Display::MinSecHundredths), "1:01:50");
        assert_eq!(clock_text_at(1, 0.0, 0.0, Display::BarBeatTick), "1:01:00");
        assert_eq!(display_of(display_value(Display::MinSecHundredths)), Display::MinSecHundredths);
        assert_eq!(display_of(0.0), Display::BarBeatTick);
        assert_eq!(display_of(1.0), Display::BarStepTick);
        assert_eq!(param_text(DISPLAY, 1.0), "Bar:Step:Tick");
        assert_eq!(param_text(DISPLAY, 0.0), "Bar:Beat:Tick");
        assert_eq!(param_text(1, 0.5), "");
    }

    #[test]
    fn flextra_tuner_cpp_cases() {
        use flextra::tuner::*;
        // tests/FlPlugins165Tests.inc fl165g_tuner_state_and_detection (state + texts; detection below)
        let ints = |v: &[i32]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
        let p = from_fl(&ints(&[1, 3000, 1, 0, 2])).unwrap();
        assert!((reference_hz(p[REFERENCE as usize]) - 440.0).abs() < 1e-9);
        assert_eq!(p[REACTIVITY as usize], 1.0);
        assert!(!bass_on(p[BASS as usize]));
        assert_eq!(visual_of(p[VISUAL as usize]), Visual::Dial);
        let p = from_fl(&ints(&[1, 3000, 0, 1, 1])).unwrap();
        assert_eq!(p[REACTIVITY as usize], 0.5);
        assert!(bass_on(p[BASS as usize]));
        assert_eq!(visual_of(p[VISUAL as usize]), Visual::Basic);
        assert!(from_fl(&ints(&[2, 0, 0, 0, 0])).is_none());
        assert_eq!(param_text(REFERENCE, 0.5), "440.0 Hz");
        assert_eq!(param_text(REACTIVITY, 0.5), "Average");
        assert_eq!(param_text(REACTIVITY, 1.0), "Fast 100%");
        assert_eq!(param_text(REACTIVITY, 0.0), "Slow 100%");
        assert_eq!(param_text(REACTIVITY, 0.25), "Slow 50%");
        assert_eq!(param_text(VISUAL, 1.0), "Dial");
        assert_eq!(param_text(VISUAL, 0.0), "Basic");
        assert_eq!(param_text(BASS, 0.7), "On");
        assert_eq!(note_name(61), "C#");
        assert_eq!(octave_of(60), 4);
        assert_eq!(octave_of(59), 3);
        assert_eq!(octave_of(0), -1);
        // Detection cases from the C++ test (tones with a harmonic, 2 s at 48 kHz)
        let cases: [(f64, f32, bool, f64, i32, f64); 9] = [
            (440.0, 1.0, false, 440.0, 69, 0.0), (442.3, 1.0, false, 440.0, 69, 9.0),
            (82.41, 0.0, false, 440.0, 40, 0.0), (55.0, 0.5, false, 440.0, 33, 0.0),
            (30.87, 1.0, true, 440.0, 23, 0.0), (2093.0, 0.0, false, 440.0, 96, 0.0),
            (4186.0, 1.0, false, 440.0, 108, 0.0), (432.0, 1.0, false, 432.0, 69, 0.0),
            (261.63, 0.3, false, 440.0, 60, 0.0),
        ];
        for (hz, react, bass, a4, note, cents) in cases {
            let mut a = Analyzer::new();
            a.prepare(48000.0);
            a.set_options(a4, react, bass);
            let mut phase = 0.0f64;
            for _ in 0..48000 * 2 / 256 {
                let block: Vec<f32> = (0..256).map(|_| { let x = (0.3 * phase.sin() + 0.1 * (2.0 * phase).sin()) as f32; phase += 2.0 * std::f64::consts::PI * hz / 48000.0; x }).collect();
                a.push(&block);
            }
            let r = a.reading();
            assert!(r.valid && r.note == note && (r.cents - cents).abs() < 2.0, "{hz} Hz: valid {} note {} cents {}", r.valid as i32, r.note, r.cents);
        }
        let mut a = Analyzer::new();
        a.push(&vec![0.0f32; 48000]);
        assert!(!a.reading().valid);
    }

    #[test]
    fn flextra_htmlnotebook_cpp_cases() {
        use flextra::htmlnotebook::*;
        // tests/FlPlugins165Tests.inc fl165g_html_notebook + inert notes
        let google = "http://www.google.com/";
        let mut state = vec![1u8, 0, 0, 0, 22];
        state.extend_from_slice(google.as_bytes());
        assert_eq!(address(&state), google);
        assert!(is_web_address(google));
        assert!(!is_web_address("C:\\notes\\a.html"));
        assert!(is_web_address("HTTPS://example.com"));
        assert!(is_web_address("www.example.com"));
        assert_eq!(address(&[1, 0, 0, 0, 0]), "");
        assert_eq!(address(&[]), "");
        assert_eq!(address(&[1, 0, 0, 0, 9, b'a']), "");
        assert_eq!(state_for(google), state);
        let page = parse("<html><head><title>My &amp; notes</title><style>p{color:red}</style><script>var a='<p>x</p>';</script></head><body><h1>Title</h1><p>Some   <b>bold</b>\n text &copy; <a href=\"x.html\">link</a></p><ul><li>one</li><li>two</li></ul><!-- hidden --><hr><pre>a  b\nc</pre></body></html>");
        assert_eq!(page.title, "My & notes");
        assert_eq!(page.blocks.len(), 6);
        assert_eq!(page.blocks[0].kind, BlockKind::Heading1);
        assert_eq!(page.blocks[0].runs[0].text, "Title");
        let p = &page.blocks[1];
        assert_eq!(p.kind, BlockKind::Paragraph);
        assert_eq!(p.runs.len(), 4);
        assert_eq!(p.runs[0].text, "Some ");
        assert!(p.runs[1].bold && p.runs[1].text == "bold");
        assert_eq!(p.runs[2].text, " text \u{00a9} ");
        assert_eq!(p.runs[3].link, "x.html");
        assert_eq!(p.runs[3].text, "link");
        assert_eq!(page.blocks[2].kind, BlockKind::ListItem);
        assert_eq!(page.blocks[3].kind, BlockKind::ListItem);
        assert_eq!(page.blocks[3].runs[0].text, "two");
        assert_eq!(page.blocks[4].kind, BlockKind::Rule);
        assert_eq!(page.blocks[5].kind, BlockKind::Preformatted);
        assert_eq!(page.blocks[5].runs[0].text, "a  b\nc");
        assert!(!flextra::inert_plugin_note("Razer Chroma").is_empty());
        assert!(!flextra::inert_plugin_note("ReWired").is_empty());
        assert!(!flextra::inert_plugin_note("FL Studio Mobile Rack FX").is_empty());
        assert_eq!(flextra::inert_plugin_note("Fruity Limiter"), "");
        assert!(flextra::inert_plugin_note("FL Studio Mobile").contains("FL Studio Mobile"));
    }

    #[test]
    fn love_philter_dispatch_matches_dep() {
        // LovePhilter.cpp philter::paramText is ported in lynx-dsp (love_philter::param_text);
        // the registry dispatch must forward every param/value (oracle-sample parity is
        // covered by format_effect_param_samples).
        use crate::EffectKind;
        for param in [0usize, 1, 3, 5, 6, 11, 12, 48, 51, 53, 54, 90] {
            for v in [0.0f32, 0.3, 0.5, 0.7, 1.0] {
                assert_eq!(
                    crate::format_effect_param(EffectKind::LovePhilter, param, v, 120.0),
                    lynx_dsp::love_philter::param_text(param as i32, v),
                    "param {param} v {v}"
                );
            }
        }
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
