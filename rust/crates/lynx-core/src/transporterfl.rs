//! FL Studio's Transporter (Fruity Transporter, a transient looper) as a LYNX mixer effect: the plug-in's
//! front end — FL's 22 controls over their raw ranges, the saved state's parse, the parameter laws the front
//! end sends the engine, and their texts.
//!
//! Parameters (EffectKind::flTransporter): FL's 22 controls over their range, value = (raw − min) / (max − min),
//!   [0] Dry level 0…12800  [1] Loop A level  [2] Loop B level  [3] Reverse probability 0…10000  [4] Octave shift
//!   probability  [5] Octave down/up probability  [6] Spread / auto-pan 0…1024  [7] Minimum length A 20…2000 (ms)
//!   [8] A/B ratio 0…36  [9] Transient sensitivity 0…1024  [10] Bouncing rate 0…1024  [11] Freeze 0/1  [12] Flush 0/1
//!   [13] Loop mode 0…3 (Auto, Bouncing, Adaptive, Tempo)  [14] Bypass 0/1  [15] Update loop A  [16] Update loop B
//!   [17] Update loops A/B  [18] Deterministic 0/1  [19] Tempo length 0…20  [20] Tempo trigger 0…21 (21 = off)
//!   [21] Ignore probability 0…10000
//! then the state's settings: [22] Source 0…2 (left, right, both)  [23] Stereo 0/1  [24] Send to insert 0…500 (0 = none).
//!
//! Boundary: the Faust DSP engine (`Engine` in `core/TransporterFl.cpp`, the transient looper itself) is not
//! ported here; it belongs with the effect engines, not the state/parameter front end.
//!
//! Port of the front-end half of `core/TransporterFl.{h,cpp}`.

pub const NUM_CONTROLS: usize = 22;
pub const NUM_PARAMS: usize = 25;
pub const SOURCE_PARAM: usize = 22;
pub const STEREO_PARAM: usize = 23;
pub const SEND_PARAM: usize = 24;

pub const RAW_MIN: [i32; NUM_PARAMS] = [
    0, 0, 0, 0, 0, 0, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
pub const RAW_MAX: [i32; NUM_PARAMS] = [
    12800, 12800, 12800, 10000, 10000, 10000, 1024, 2000, 36, 1024, 1024, 1, 1, 3, 1, 1, 1, 1, 1, 20, 21, 10000, 2, 1, 500,
];

/// The note values of the tempo lengths / triggers (whole, half, … 1/32; dotted; triplets; quintuplets; none),
/// as the parameter texts spell them.
pub const NOTE_NAME: [&str; 22] = [
    "1/1", "1/2", "1/4", "1/8", "1/16", "1/32", "1/1 dotted", "1/2 dotted", "1/4 dotted", "1/8 dotted",
    "1/16 dotted", "1/1 triplet", "1/2 triplet", "1/4 triplet", "1/8 triplet", "1/16 triplet",
    "1/1 quint.", "1/2 quint.", "1/4 quint.", "1/8 quint.", "1/16 quint.", "Off",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// FL's "Default" preset
    pub raw: [i32; NUM_CONTROLS],
    pub source: i32,
    pub stereo: i32,
    pub send_track: i32,
    pub input_track: i32,
    pub flush_when_disabled: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            raw: [12800, 12800, 12800, 0, 0, 0, 512, 500, 8, 512, 512, 0, 0, 0, 0, 0, 0, 0, 0, 0, 21, 0],
            source: 2,
            stereo: 1,
            send_track: 0,
            input_track: 0,
            flush_when_disabled: true,
        }
    }
}

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

/// FL's state: i32 version (≤ 8), 22 × i32 controls (version < 8: 20, then [21] = 0), u8 flush-when-disabled,
/// u8 look-ahead (unused), i32 source, i32 stereo, i32 send track, i32 input track (missing fields keep
/// their defaults).
pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 {
        return None;
    }
    let v = i32_at(d, 0);
    if !(1..=8).contains(&v) {
        return None;
    }
    let controls = if v >= 8 { 22 } else { 20 };
    if d.len() < 4 + 4 * controls {
        return None;
    }
    let mut s = State::default();
    for k in 0..controls {
        s.raw[k] = i32_at(d, 4 + 4 * k).clamp(RAW_MIN[k], RAW_MAX[k]);
    }
    if controls < 22 {
        s.raw[21] = 0; // older states: the ignore probability is reset, the tempo trigger keeps its default
    }
    let mut o = 4 + 4 * controls;
    if o < d.len() {
        s.flush_when_disabled = d[o] != 0;
    }
    o += 2; // the second byte (look-ahead) is read but not used
    let mut field = |o: &mut usize, f: &mut i32| {
        if *o + 4 <= d.len() {
            *f = i32_at(d, *o);
        }
        *o += 4;
    };
    field(&mut o, &mut s.source);
    field(&mut o, &mut s.stereo);
    field(&mut o, &mut s.send_track);
    field(&mut o, &mut s.input_track);
    s.source = s.source.clamp(0, 2);
    s.stereo = s.stereo.clamp(0, 1);
    Some(s)
}

/// The 25 normalised parameters (0…1) of a state.
pub fn to_params(s: &State) -> [f32; NUM_PARAMS] {
    let mut params = [0.0f32; NUM_PARAMS];
    let put = |params: &mut [f32; NUM_PARAMS], k: usize, raw: i32| {
        params[k] = ((raw - RAW_MIN[k]) as f64 / (RAW_MAX[k] - RAW_MIN[k]) as f64) as f32;
    };
    for k in 0..NUM_CONTROLS {
        put(&mut params, k, s.raw[k]);
    }
    put(&mut params, SOURCE_PARAM, s.source);
    put(&mut params, STEREO_PARAM, s.stereo);
    put(&mut params, SEND_PARAM, s.send_track.clamp(0, RAW_MAX[SEND_PARAM]));
    params
}

pub fn raw_of(param: i32, v01: f32) -> i32 {
    let k = (param.clamp(0, NUM_PARAMS as i32 - 1)) as usize;
    RAW_MIN[k] + (v01.clamp(0.0, 1.0) * (RAW_MAX[k] - RAW_MIN[k]) as f32).round() as i32
}

/// The value the front end sends the engine for control k at raw value v (dB, probabilities, seconds, …).
pub fn engine_value(k: i32, raw: i32) -> f32 {
    let kc = k.clamp(0, NUM_PARAMS as i32 - 1) as usize;
    let (lo, hi) = (RAW_MIN[kc], RAW_MAX[kc]);
    let norm = (((raw - lo) as f64 * (1.0 / (hi - lo) as f64)).clamp(0.0, 1.0)) as f32;
    match k {
        0 | 1 | 2 => {
            // FL's level law: 0 dB at the top, −∞ at 0
            if norm == 1.0 {
                return 0.0;
            }
            let c = (((norm * 2.3978953f32) as f64).exp() - 1.0) * (0.1f32 as f64);
            let c = c as f32;
            if c <= 0.0 {
                f32::NEG_INFINITY
            } else {
                ((c as f64).log10() * 20.0) as f32
            }
        }
        3 | 4 | 5 | 9 | 21 => norm,
        6 | 10 => ((norm as f64 - 0.5) * 2.0) as f32,
        7 => (norm as f64 * 1.98 + 0.02) as f32,
        8 => norm * 9.0 + 1.0,
        _ => raw as f32,
    }
}

/// The song position the front end gives the engine: the beat within the bar (0…4), from the host's tick position.
pub fn beat_of(ticks: f64, ppq: i32) -> f32 {
    let beats = ((ticks as i32) as f32 * (1.0f32 / ppq as f32)) / 4.0;
    (beats - beats.trunc()) * 4.0
}

fn fmt_1dp(v: f64) -> String {
    format!("{v:.1}")
}
fn fmt_0dp(v: f64) -> String {
    format!("{v:.0}")
}
fn fmt_2dp(v: f64) -> String {
    format!("{v:.2}")
}

/// The text a parameter shows.
pub fn param_text(param: i32, v01: f32) -> String {
    let raw = raw_of(param, v01);
    match param {
        0 | 1 | 2 => {
            let db = engine_value(param, raw);
            if db.is_infinite() {
                return "-inf".to_owned();
            }
            format!("{} dB", fmt_1dp(db as f64))
        }
        3 | 4 | 5 | 9 | 21 => format!("{}%", fmt_0dp(engine_value(param, raw) as f64 * 100.0)),
        6 => {
            let v = engine_value(param, raw);
            if v < 0.0 {
                format!("Auto-pan {}%", fmt_0dp(v.abs() as f64 * 100.0))
            } else {
                format!("{}%", fmt_0dp(v.abs() as f64 * 100.0))
            }
        }
        7 => format!("{} ms", fmt_0dp(engine_value(param, raw) as f64 * 1000.0)),
        8 | 10 => fmt_2dp(engine_value(param, raw) as f64),
        13 => ["Auto", "Bouncing", "Adaptive", "Tempo"][raw.clamp(0, 3) as usize].to_owned(),
        18 => if raw != 0 { "Deterministic" } else { "Probabilistic" }.to_owned(),
        19 | 20 => NOTE_NAME[raw.clamp(0, 21) as usize].to_owned(),
        x if x == SOURCE_PARAM as i32 => ["Left", "Right", "Left + right"][raw.clamp(0, 2) as usize].to_owned(),
        x if x == STEREO_PARAM as i32 => if raw != 0 { "Stereo" } else { "Mono" }.to_owned(),
        x if x == SEND_PARAM as i32 => {
            if raw <= 0 {
                "None".to_owned()
            } else {
                format!("Insert {raw}")
            }
        }
        _ => if raw != 0 { "On" } else { "Off" }.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_bytes(version: i32, controls: &[i32], tail: bool, source: i32, stereo: i32, send: i32, input: i32) -> Vec<u8> {
        // tp167f::state (Transporter167fTests.inc)
        let mut out = Vec::new();
        let mut put = |out: &mut Vec<u8>, x: i32| out.extend_from_slice(&x.to_le_bytes());
        put(&mut out, version);
        for &c in controls {
            put(&mut out, c);
        }
        out.push(1); // flush when disabled
        if tail {
            out.push(1); // look-ahead (unused)
            put(&mut out, source);
            put(&mut out, stereo);
            if version >= 8 {
                put(&mut out, send);
                put(&mut out, input);
            }
        }
        out
    }

    fn bits(x: f32) -> u32 {
        x.to_bits()
    }

    // tp167f_state_parsing_and_params (Transporter167fTests.inc, the parse/params half)
    #[test]
    fn state_parsing_and_params() {
        // version 8 (a demo song's): 22 controls, the flags, source, stereo, send and input tracks
        let v8 = parse(&state_bytes(8, &[11000, 5362, 5675, 4969, 0, 0, 499, 2000, 12, 1024, 512, 0, 0, 1, 0, 0, 0, 0, 0, 1, 21, 0], true, 2, 1, 0, 0)).unwrap();
        assert_eq!((v8.raw[0], v8.raw[7], v8.raw[13], v8.raw[20]), (11000, 2000, 1, 21));
        assert_eq!((v8.source, v8.stereo), (2, 1));
        // version 4: 20 controls ([21] = 0), source / stereo, no tracks
        let v4 = parse(&state_bytes(4, &[12800, 8086, 8086, 5001, 10000, 0, 869, 2000, 2, 510, 512, 0, 0, 2, 0, 0, 0, 0, 1, 5], true, 1, 0, 0, 0)).unwrap();
        assert_eq!((v4.raw[18], v4.raw[19], v4.raw[21]), (1, 5, 0));
        assert_eq!((v4.source, v4.stereo, v4.send_track), (1, 0, 0));
        // version 3: the controls and one flag only (source / stereo keep their defaults)
        let v3 = parse(&state_bytes(3, &[12800, 12800, 12800, 0, 0, 0, 512, 500, 8, 512, 512, 0, 0, 0, 0, 0, 0, 0, 0, 0], false, 2, 1, 0, 0)).unwrap();
        assert_eq!(v3.raw[8], 8);
        assert_eq!((v3.source, v3.stereo), (2, 1));
        assert!(parse(&[]).is_none());
        assert!(parse(&state_bytes(9, &[0], false, 2, 1, 0, 0)).is_none());

        // parameters: raw over the range, and back
        let p = to_params(&v8);
        for k in 0..NUM_CONTROLS {
            assert_eq!(raw_of(k as i32, p[k]), v8.raw[k], "control {k}");
        }
        assert_eq!(raw_of(SOURCE_PARAM as i32, p[SOURCE_PARAM]), 2);
        assert_eq!(raw_of(STEREO_PARAM as i32, p[STEREO_PARAM]), 1);
        assert_eq!(p[7], 1.0);
        assert_eq!(p[SEND_PARAM], 0.0);
    }

    // tp167f_control_values_match_fl (Transporter167fTests.inc)
    #[test]
    fn control_values_match_fl() {
        // the values FL's front end sends its engine (logged from the plug-in, float bits)
        assert_eq!(bits(engine_value(0, 11000)), 0xc05233ea);
        assert_eq!(bits(engine_value(1, 5362)), 0xc173c87f);
        assert_eq!(bits(engine_value(2, 5675)), 0xc1672269);
        assert_eq!(bits(engine_value(0, 1)), 0xc2bd17f4);
        assert_eq!(bits(engine_value(0, 640)), 0xc21797a7);
        assert_eq!(bits(engine_value(0, 6400)), 0xc14b3f05);
        assert_eq!(bits(engine_value(0, 12799)), 0xbaea9c6e);
        assert_eq!(bits(engine_value(3, 4969)), 0x3efe69ad);
        assert_eq!(bits(engine_value(3, 1)), 0x38d1b717);
        assert_eq!(bits(engine_value(3, 3333)), 0x3eaaa64c);
        assert_eq!(bits(engine_value(3, 9999)), 0x3f7ff972);
        assert_eq!(bits(engine_value(6, 499)), 0xbcd00000);
        assert_eq!(bits(engine_value(6, 0)), 0xbf800000);
        assert_eq!(bits(engine_value(6, 300)), 0xbed40000);
        assert_eq!(bits(engine_value(6, 511)), 0xbb000000);
        assert_eq!(bits(engine_value(6, 513)), 0x3b000000);
        assert_eq!(bits(engine_value(6, 1024)), 0x3f800000);
        assert_eq!(bits(engine_value(7, 20)), 0x3ca3d70a);
        assert_eq!(bits(engine_value(7, 21)), 0x3cac0831);
        assert_eq!(bits(engine_value(7, 999)), 0x3f7fbe76);
        assert_eq!(bits(engine_value(7, 1980)), 0x3ffd70a4);
        assert_eq!(engine_value(7, 2000), 2.0);
        assert_eq!(bits(engine_value(8, 1)), 0x3fa00000);
        assert_eq!(bits(engine_value(8, 7)), 0x40300000);
        assert_eq!(bits(engine_value(8, 35)), 0x411c0000);
        assert_eq!(engine_value(8, 12), 4.0);
        assert_eq!(engine_value(9, 1024), 1.0);
        assert_eq!(bits(engine_value(9, 3)), 0x3b400000);
        assert_eq!(bits(engine_value(9, 700)), 0x3f2f0000);
        // the beat within the bar from the host's ticks
        assert_eq!(beat_of(0.0, 96), 0.0);
        assert_eq!(beat_of(96.0 * 5.0, 96), 1.0);
        assert_eq!(beat_of(96.0 * 4.0 + 48.0, 96), 0.5);
        assert_eq!(beat_of(96.0 * 7.0, 96), 3.0);
    }

    #[test]
    fn param_texts_and_edges() {
        let at = |param: i32, raw: i32| {
            let v = (raw - RAW_MIN[param as usize]) as f32 / (RAW_MAX[param as usize] - RAW_MIN[param as usize]) as f32;
            param_text(param, v)
        };
        assert_eq!(at(0, 12800), "0.0 dB");
        assert_eq!(at(0, 0), "-inf");
        assert_eq!(at(3, 5000), "50%");
        assert_eq!(at(6, 0), "Auto-pan 100%");
        assert_eq!(at(6, 1024), "100%");
        assert_eq!(at(7, 20), "20 ms");
        assert_eq!(at(7, 2000), "2000 ms");
        assert_eq!(at(8, 12), "4.00");
        assert_eq!(at(13, 0), "Auto");
        assert_eq!(at(13, 3), "Tempo");
        assert_eq!(at(18, 1), "Deterministic");
        assert_eq!(at(18, 0), "Probabilistic");
        assert_eq!(at(19, 0), "1/1");
        assert_eq!(at(20, 21), "Off");
        assert_eq!(at(SOURCE_PARAM as i32, 1), "Right");
        assert_eq!(at(STEREO_PARAM as i32, 0), "Mono");
        assert_eq!(at(SEND_PARAM as i32, 0), "None");
        assert_eq!(at(SEND_PARAM as i32, 7), "Insert 7");
        assert_eq!(at(11, 1), "On");
        assert_eq!(at(11, 0), "Off");
        // out-of-range parameters clamp for the raw conversion; engine levels clamp the norm
        assert_eq!(raw_of(-3, 0.5), raw_of(0, 0.5));
        assert_eq!(raw_of(999, 2.0), RAW_MAX[NUM_PARAMS - 1]);
        assert_eq!(engine_value(8, 9999), engine_value(8, 36));
        assert_eq!(engine_value(3, -50), 0.0);
        // a truncated state is refused; a short tail keeps the defaults it cannot read
        assert!(parse(&[8, 0, 0]).is_none());
        let short = parse(&state_bytes(8, &[0; 22], false, 0, 0, 0, 0)).unwrap();
        assert_eq!((short.source, short.stereo), (2, 1));
    }
}
