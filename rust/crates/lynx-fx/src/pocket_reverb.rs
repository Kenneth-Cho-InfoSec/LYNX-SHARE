//! The parameter texts of `src/core/PocketReverb.cpp`: Pocket Reverb Classic,
//! Pocket Reverb 2 and Pocket Reverb, plus the modules' pure routing laws.
//!
//! The C++ shares one integer control table per plug-in and formats the values in
//! FLM's units; this port keeps the tables, the control quantisation and the texts.
//! Also ported here: each module's parameter → plate setter-id map (`*_target`),
//! the DECAY shaping, Reverb 2's tempo-synced DELAY law, and the plate's
//! `idControl` / `scaled` helpers. The plate `Plate`/`Gate` audio engines
//! themselves are not ported here.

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

// -----------------------------------------------------------------------------------------------------
// The modules' routing laws (the `Base` subclasses in PocketReverb.cpp): module
// parameter k (FLM's k + 1) → plate setter id; −1 = the module uses it itself.

// Parameter counts (PocketFx.h `reverbClassicParams` / `reverb2Params` / `reverbParams`).
pub const CLASSIC_PARAMS: i32 = 20;
pub const REVERB2_PARAMS: i32 = 18;
pub const REVERB_PARAMS: i32 = 15;

/// Inner setter id → control (ids 0…9 and 14…17 are the control itself; 10 dry,
/// 11 early reflections, 12 wet, 13 width/separation). Ids 18 (mod amount) and
/// 19 (mod speed) are not controls and map to themselves.
pub fn id_control(id: i32) -> i32 {
    match id {
        10 => DRY as i32,
        11 => EARLY as i32,
        12 => WET as i32,
        13 => SEPARATION as i32,
        _ => id,
    }
}

/// Inner setter ids that reach the plate's modulation, not a control.
pub const ID_MOD_AMOUNT: i32 = 18;
pub const ID_MOD_SPEED: i32 = 19;

/// A room length × one of FLM's line / tap constants / 20000, in 64 bits (at
/// device rates above ~480 kHz the 32-bit product wrapped; round 190eb).
pub fn scaled(room: i32, n: i32) -> i32 {
    (room as i64 * n as i64 / 20000) as i32
}

/// Reverb Classic (module 12): FLM 1 DECAY … 20 MOD AMOUNT → plate ids
/// (21 is unused, hence the trailing −1).
pub fn classic_target(k: i32) -> i32 {
    const IDS: [i32; 21] = [8, 9, 12, 3, 4, 5, 13, 1, 2, 0, 11, 10, 14, 15, 16, 17, 6, 7, 19, 18, -1];
    if (0..21).contains(&k) { IDS[k as usize] } else { -1 }
}

/// Reverb 2 (module 35): 1 HIGH CUT, 2 LOW CUT, 3 SIZE, 4 DECAY, 5 DIFFUSION,
/// 6 DAMPING, 13 MOD, 14 BASS, 16 SPEED, 17 CROSS reach the plate; 7 DRY, 8 ER,
/// 9 WET, 10 SIDE, 12 TEMPO, 15 SEPARATION, 18 PAN are the module's; 11 DELAY
/// is set by `synced_delay`.
pub fn reverb2_target(k: i32) -> i32 {
    const IDS: [i32; 18] = [2, 1, 4, 8, 5, 9, -1, -1, -1, -1, -1, -1, 18, 6, -1, 19, 7, -1];
    if (0..18).contains(&k) { IDS[k as usize] } else { -1 }
}

/// Reverb (module 32): 1 DECAY, 2 HIGH DAMP, 6 PREDELAY, 7 ROOM, 8 DIFFUSION,
/// 9 WIDTH, 10 LO-CUT, 11 HI-CUT, 12 MOD SPEED, 13 MOD AMOUNT reach the plate;
/// 3 MIX, 4 PAN, 5 EARLY REFL., 14 wet level, 15 dry level are the module's.
pub fn reverb_target(k: i32) -> i32 {
    const IDS: [i32; 15] = [8, 9, -1, -1, -1, 3, 4, 5, 13, 1, 2, 19, 18, -1, -1];
    if (0..15).contains(&k) { IDS[k as usize] } else { -1 }
}

/// Reverb Classic/Reverb shaping: DECAY (k = 0) is cubed, everything else passes.
pub fn classic_shape(k: i32, v: f32) -> f32 {
    if k == 0 { v * v * v } else { v }
}

/// Reverb (32) shaping: DECAY (k = 0) is cubed, everything else passes.
pub fn reverb_shape(k: i32, v: f32) -> f32 {
    if k == 0 { v * v * v } else { v }
}

/// Reverb 2's DELAY with TEMPO: a whole number of 1/16 beats (`delay` × 16,
/// rounded), shortened until it fits in 1000 ms. Returns seconds.
pub fn synced_delay(delay: f32, bpm: f64) -> f32 {
    let mut steps = (delay * 16.0).round();
    let mut v = 0.0f32;
    loop {
        v = (1.0f32 / 16.0) * steps;
        steps -= 1.0;
        v = ((v as f64) * (1.0 / bpm) * (1.0 / 1000.0) * 60000.0) as f32;
        if v <= 1.0 || steps < 0.0 {
            break;
        }
    }
    v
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

    // Routing laws, from PocketReverb.cpp's Base subclasses and
    // PocketReverb190dwTests.inc (param counts, the decay law, tempo delay).
    #[test]
    fn routing_target_maps() {
        assert_eq!((CLASSIC_PARAMS, REVERB2_PARAMS, REVERB_PARAMS), (20, 18, 15));
        let classic: Vec<i32> = (0..21).map(classic_target).collect();
        assert_eq!(classic, [8, 9, 12, 3, 4, 5, 13, 1, 2, 0, 11, 10, 14, 15, 16, 17, 6, 7, 19, 18, -1]);
        let reverb2: Vec<i32> = (0..18).map(reverb2_target).collect();
        assert_eq!(reverb2, [2, 1, 4, 8, 5, 9, -1, -1, -1, -1, -1, -1, 18, 6, -1, 19, 7, -1]);
        let reverb: Vec<i32> = (0..15).map(reverb_target).collect();
        assert_eq!(reverb, [8, 9, -1, -1, -1, 3, 4, 5, 13, 1, 2, 19, 18, -1, -1]);
        assert_eq!((classic_target(-1), classic_target(21), reverb2_target(18), reverb_target(15)), (-1, -1, -1, -1));
    }

    #[test]
    fn decay_is_cubed() {
        assert_eq!(classic_shape(0, 0.5), 0.125);
        assert_eq!(reverb_shape(0, 0.5), 0.125);
        assert_eq!(classic_shape(1, 0.5), 0.5);
        assert_eq!(reverb_shape(14, 0.25), 0.25);
        // PocketReverb190dwTests.inc: DECAY ∛(19/199) → control 20 = 2.0 s.
        let dec = (19.0f32 / 199.0).cbrt();
        assert!((reverb_shape(0, dec) - 19.0 / 199.0).abs() < 1e-6);
        assert_eq!(reverb_param_text(0, dec), "2.0 s");
    }

    #[test]
    fn tempo_synced_delay_law() {
        // 4/16 beat at 120 BPM = 125 ms (the test's synced == free 0.125).
        assert!((synced_delay(0.25, 120.0) - 0.125).abs() < 1e-6);
        // 16/16 beat at 30 BPM = 2000 ms → shortened to 8/16 = 1000 ms.
        assert!((synced_delay(1.0, 30.0) - 1.0).abs() < 1e-6);
        assert_eq!(synced_delay(0.0, 120.0), 0.0);
        assert!((synced_delay(0.125, 120.0) - 0.0625).abs() < 1e-6);
        assert!((synced_delay(1.0, 120.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn plate_id_and_room_helpers() {
        assert_eq!(id_control(10), DRY as i32);
        assert_eq!(id_control(11), EARLY as i32);
        assert_eq!(id_control(12), WET as i32);
        assert_eq!(id_control(13), SEPARATION as i32);
        assert_eq!((id_control(0), id_control(9), id_control(18)), (0, 9, ID_MOD_AMOUNT));
        // PocketReverb190dwTests.inc: room 51 at 48 kHz → rs = 66·48000/115 = 27547;
        // the first tank lines rs·142/107/379/277 / 20000.
        let rs = (66 * 48000) / 115;
        assert_eq!(rs, 27547);
        assert_eq!([scaled(rs, 142), scaled(rs, 107), scaled(rs, 379), scaled(rs, 277)], [195, 147, 522, 381]);
        assert_eq!(scaled(768000, 9263), 355699); // 64-bit product, no i32 wrap
    }
}
