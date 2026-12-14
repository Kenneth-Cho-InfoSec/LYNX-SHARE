//! The parameter texts of `src/core/PocketReverb.cpp`: Pocket Reverb Classic,
//! Pocket Reverb 2 and Pocket Reverb.
//!
//! The C++ shares one integer control table per plug-in and formats the values in
//! FLM's units; this port keeps the tables, the control quantisation and the texts.

/// A control's range (C++ `Range`): only the ends are used by the texts.
struct Range {
    lo: f32,
    hi: f32,
}

const fn r(lo: f32, hi: f32) -> Range {
    Range { lo, hi }
}

// The C++ `enum Control` order.
const INPUT: usize = 0;
const LOW_CUT: usize = 1;
const HIGH_CUT: usize = 2;
const PREDELAY: usize = 3;
const ROOM: usize = 4;
const DIFFUSION: usize = 5;
const BASS: usize = 6;
const CROSSOVER: usize = 7;
const DECAY: usize = 8;
const DAMPING: usize = 9;
const SEPARATION: usize = 10;
const DRY: usize = 11;
const EARLY: usize = 12;
const WET: usize = 13;

// The legacy Reverb's table (also Reverb Classic's); Reverb 2's differs in the
// predelay and the four level maxima (C++ `legacyTable` / `reverb2Table`).
const LEGACY: [Range; 18] = [
    r(-361.0, 60.0), r(19.0, 3000.0), r(5.0, 221.0), r(0.0, 250.0), r(1.0, 100.0), r(0.0, 100.0),
    r(2.0, 30.0), r(25.0, 2000.0), r(1.0, 200.0), r(5.0, 221.0), r(0.0, 200.0), r(-361.0, 60.0),
    r(-361.0, 60.0), r(-361.0, 60.0), r(0.0, 1.0), r(0.0, 1.0), r(0.0, 1.0), r(0.0, 1.0),
];
const REVERB2: [Range; 18] = [
    r(-361.0, 0.0), r(19.0, 3000.0), r(5.0, 221.0), r(0.0, 1000.0), r(1.0, 100.0), r(0.0, 100.0),
    r(2.0, 30.0), r(25.0, 2000.0), r(1.0, 200.0), r(5.0, 221.0), r(0.0, 200.0), r(-361.0, 0.0),
    r(-361.0, 0.0), r(-361.0, 0.0), r(0.0, 1.0), r(0.0, 1.0), r(0.0, 1.0), r(0.0, 1.0),
];

/// FLM's integer control from a 0…1 value (C++ `control`): ⌊(hi − lo)·v + lo + ½⌋ in single precision.
fn ctl(table: &[Range; 18], k: usize, v: f32) -> i32 {
    let v = v.clamp(0.0, 1.0);
    let r = &table[k];
    ((r.hi - r.lo) * v + r.lo + 0.5).floor() as i32
}

fn seconds(tenths: i32) -> String {
    format!("{:.1} s", tenths as f64 * 0.1)
}
fn tenths_db(t: i32) -> String {
    if t <= -361 { "-inf dB".into() } else { format!("{:.1} dB", t as f64 * 0.1) }
}
fn cut_khz(c: i32, off_at_top: bool) -> String {
    if off_at_top && c >= 221 { "Off".into() } else { format!("{:.1} kHz", c as f64 * 0.1) }
}
fn on_off(v: f32) -> String {
    if v >= 0.5 { "On".into() } else { "Off".into() }
}
fn percent(v: f32) -> String {
    format!("{:.0}%", v as f64 * 100.0)
}
fn pan_text(v: f32) -> String {
    let p = ((2.0 * v - 1.0) * 100.0).round() as i32;
    if p == 0 {
        "Centre".into()
    } else if p < 0 {
        format!("{:.0}% L", (p as f64).abs())
    } else {
        format!("{:.0}% R", p as f64)
    }
}

/// Pocket Reverb Classic's parameter text (C++ `reverbClassicParamText`).
pub fn classic_param_text(param: i32, v: f32) -> String {
    let t = &LEGACY;
    match param {
        0 => seconds(ctl(t, DECAY, v * v * v)),
        1 => cut_khz(ctl(t, DAMPING, v), true),
        2 => tenths_db(ctl(t, WET, v)),
        3 => format!("{:.0} ms", ctl(t, PREDELAY, v) as f64),
        4 => format!("{:.0}", ctl(t, ROOM, v) as f64),
        5 => format!("{:.0}%", ctl(t, DIFFUSION, v) as f64),
        6 => format!("{:.0}%", ctl(t, SEPARATION, v) as f64),
        7 => {
            let c = ctl(t, LOW_CUT, v);
            if c <= 19 { "Off".into() } else { format!("{c:.0} Hz") }
        }
        8 => cut_khz(ctl(t, HIGH_CUT, v), true),
        9 => tenths_db(ctl(t, INPUT, v)),
        10 => tenths_db(ctl(t, EARLY, v)),
        11 => tenths_db(ctl(t, DRY, v)),
        12..=15 => if v >= 0.5 { "Muted".into() } else { "On".into() },
        16 => format!("x{:.1}", ctl(t, BASS, v) as f64 * 0.1),
        17 => format!("{:.0} Hz", ctl(t, CROSSOVER, v) as f64),
        18 => format!("{:.2} Hz", (v * 9.9 + 0.1) as f64),
        _ => percent(v),
    }
}

/// Pocket Reverb 2's parameter text (C++ `reverb2ParamText`).
pub fn reverb2_param_text(param: i32, v: f32) -> String {
    let t = &REVERB2;
    match param {
        0 => cut_khz(ctl(t, HIGH_CUT, v), true),
        1 => {
            let c = ctl(t, LOW_CUT, v);
            if c <= 19 { "Off".into() } else { format!("{c:.0} Hz") }
        }
        2 => format!("{:.0}", ctl(t, ROOM, v) as f64),
        3 => seconds(ctl(t, DECAY, v)),
        4 => format!("{:.0}%", ctl(t, DIFFUSION, v) as f64),
        5 => cut_khz(ctl(t, DAMPING, v), true),
        6..=8 => format!("{:.0}%", v as f64 * 125.0),
        9 | 11 => on_off(v),
        10 => format!("{:.0} ms", ctl(t, PREDELAY, v) as f64),
        13 => format!("x{:.1}", ctl(t, BASS, v) as f64 * 0.1),
        14 => format!("{:.0}%", v as f64 * 200.0),
        15 => format!("{:.2} Hz", (v * v * v * 9.9 + 0.1) as f64),
        16 => format!("{:.0} Hz", ctl(t, CROSSOVER, v) as f64),
        17 => pan_text(v),
        _ => percent(v),
    }
}

/// Pocket Reverb's parameter text (C++ `reverbParamText`).
pub fn reverb_param_text(param: i32, v: f32) -> String {
    let t = &LEGACY;
    match param {
        0 => seconds(ctl(t, DECAY, v * v * v)),
        1 => cut_khz(ctl(t, DAMPING, v), true),
        3 => pan_text(v),
        4 => percent(v * v),
        5 => format!("{:.0} ms", ctl(t, PREDELAY, v) as f64),
        6 => format!("{:.0}", ctl(t, ROOM, v) as f64),
        7 => format!("{:.0}%", ctl(t, DIFFUSION, v) as f64),
        8 => format!("{:.0}%", ctl(t, SEPARATION, v) as f64),
        9 => {
            let c = ctl(t, LOW_CUT, v);
            if c <= 19 { "Off".into() } else { format!("{c:.0} Hz") }
        }
        10 => cut_khz(ctl(t, HIGH_CUT, v), true),
        11 => format!("{:.2} Hz", (v * 9.9 + 0.1) as f64),
        _ => percent(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // C++ oracle: lynx::pocket::{reverbClassicParamText,reverb2ParamText,reverbParamText}
    // (PocketReverb.cpp, liblynx_core.a)
    #[test]
    fn classic_oracle_texts() {
        for (p, v, want) in [
            (0, 0.5, "2.6 s"), (0, 1.0, "20.0 s"), (1, 0.5, "11.3 kHz"), (1, 1.0, "Off"),
            (2, 0.5, "-15.0 dB"), (3, 0.5, "125 ms"), (4, 0.5, "51"), (5, 0.5, "50%"),
            (6, 0.5, "100%"), (7, 0.0, "Off"), (7, 0.5, "1510 Hz"), (8, 0.5, "11.3 kHz"),
            (9, 0.5, "-15.0 dB"), (10, 0.5, "-15.0 dB"), (11, 0.5, "-15.0 dB"),
            (12, 0.5, "Muted"), (13, 0.0, "On"), (16, 0.5, "x1.6"), (17, 0.5, "1013 Hz"),
            (18, 0.5, "5.05 Hz"),
        ] {
            assert_eq!(classic_param_text(p, v), want, "param {p} at {v}");
        }
    }

    #[test]
    fn reverb2_oracle_texts() {
        for (p, v, want) in [
            (0, 0.5, "11.3 kHz"), (1, 0.5, "1510 Hz"), (2, 0.5, "51"), (3, 0.5, "10.1 s"),
            (4, 0.5, "50%"), (5, 0.5, "11.3 kHz"), (6, 0.5, "62%"), (9, 0.5, "On"),
            (10, 0.5, "500 ms"), (11, 0.0, "Off"), (13, 0.5, "x1.6"), (14, 0.5, "100%"),
            (15, 0.5, "1.34 Hz"), (16, 0.5, "1013 Hz"), (17, 0.5, "Centre"), (18, 0.5, "50%"),
        ] {
            assert_eq!(reverb2_param_text(p, v), want, "param {p} at {v}");
        }
    }

    #[test]
    fn reverb_oracle_texts() {
        for (p, v, want) in [
            (0, 0.5, "2.6 s"), (1, 0.5, "11.3 kHz"), (3, 0.5, "Centre"), (4, 0.5, "25%"),
            (5, 0.5, "125 ms"), (6, 0.5, "51"), (7, 0.5, "50%"), (8, 0.5, "100%"),
            (9, 0.5, "1510 Hz"), (10, 0.5, "11.3 kHz"), (11, 0.5, "5.05 Hz"), (12, 0.5, "50%"),
        ] {
            assert_eq!(reverb_param_text(p, v), want, "param {p} at {v}");
        }
    }
}
