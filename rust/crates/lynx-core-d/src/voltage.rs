//! FL's Fruity Voltage Controller, model side: its saved settings and the laws that turn a
//! source value into an output voltage. Port of the pure part of `src/core/VoltageController.{h,cpp}`
//! (the audio instrument itself stays with the instruments).
//!
//! Eight outputs — the main stereo pair (the channel's own audio) and three more pairs added
//! to chosen mixer inserts — each carry one source (pitch, gate, trigger, velocity, volume,
//! pan, Mod X, Mod Y, clock or nothing) with its offset, scale and polarity:
//! `out = range(scale * (source + offset))`; full scale 1.0 = 10 V.

pub const SOURCE_COUNT: usize = 10;
pub const OUTPUTS: usize = 8; // L main, R main, L out 2, R out 2, … L out 4, R out 4
pub const PARAM_COUNT: i32 = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Source {
    Pitch = 0,
    Gate = 1,
    Trigger = 2,
    Velocity = 3,
    Volume = 4,
    Pan = 5,
    ModX = 6,
    ModY = 7,
    Clock = 8,
    #[default]
    None = 9,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    // FL's parameters: 0…7 offsets (0…65536, default 32768), 8…15 scales (0…65536, default 65536 = × 1)
    pub params: [i32; 16],
    pub source: [Source; OUTPUTS],
    pub enabled: bool, // FL's default: off (silence) until switched on
    pub range: i32,    // 0 = ±10 V, 1 = ±5 V, 2 = 0…10 V
    pub pitch_standard: i32, // 0 = 1 V / octave, 1 = 1.2 V / octave
    pub unipolar: [bool; OUTPUTS],
    pub tracks: [i32; 3], // mixer inserts of outputs 2…4 (0 = off)
    pub clock_ppq: i32,   // clock pulses per quarter note
    pub pulse_length: i32, // trigger / clock pulse length, samples (1…500)
    pub pitch_factor: f64, // pitch scaling (calibration)
    pub voice: [u8; OUTPUTS], // FL v3 "mod source" per output (kept; LYNX follows the last note)
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            params: [32768, 32768, 32768, 32768, 32768, 32768, 32768, 32768, 65536, 65536, 65536, 65536, 65536, 65536, 65536, 65536],
            source: [Source::Pitch, Source::Gate, Source::Velocity, Source::Pan, Source::ModX, Source::ModY, Source::None, Source::None],
            enabled: false,
            range: 0,
            pitch_standard: 0,
            unipolar: [false; OUTPUTS],
            tracks: [0; 3],
            clock_ppq: 24,
            pulse_length: 15,
            pitch_factor: 1.0,
            voice: [0; OUTPUTS],
        }
    }
}

fn read_i32(d: &[u8], at: usize) -> i32 {
    if at + 4 <= d.len() {
        i32::from_le_bytes(d[at..at + 4].try_into().unwrap())
    } else {
        0
    }
}
fn read_f64(d: &[u8], at: usize) -> f64 {
    if at + 8 <= d.len() {
        f64::from_le_bytes(d[at..at + 8].try_into().unwrap())
    } else {
        0.0
    }
}
fn byte_at(d: &[u8], at: usize) -> u8 {
    d.get(at).copied().unwrap_or(0)
}

/// FL's state (versions 1…3): `None` when it does not parse. Layout: version, 16 × i32 params,
/// 8 source bytes, enable, range, pitch standard, 8 polarities, 3 × i32 mixer tracks, i32 clock
/// PPQ (103 bytes); v2 + i32 pulse length, f64 pitch factor (115); v3 + 8 voice bytes.
pub fn parse(d: &[u8]) -> Option<Settings> {
    let version = read_i32(d, 0);
    if !(1..=3).contains(&version) || d.len() < 103 || (version >= 2 && d.len() < 115) {
        return None;
    }
    let mut s = Settings::default();
    let mut at = 4usize;
    for p in &mut s.params {
        *p = read_i32(d, at).clamp(0, 65536);
        at += 4;
    }
    for src in &mut s.source {
        let v = (byte_at(d, at) as usize).min(SOURCE_COUNT - 1);
        *src = source_from_raw(v as u8);
        at += 1;
    }
    s.enabled = byte_at(d, at) != 0;
    at += 1;
    s.range = (byte_at(d, at) as i32).min(2);
    at += 1;
    s.pitch_standard = (byte_at(d, at) as i32).min(1);
    at += 1;
    for u in &mut s.unipolar {
        *u = byte_at(d, at) != 0;
        at += 1;
    }
    for t in &mut s.tracks {
        *t = read_i32(d, at).clamp(0, 125);
        at += 4;
    }
    s.clock_ppq = read_i32(d, at).clamp(1, 960);
    at += 4;
    if version >= 2 {
        s.pulse_length = read_i32(d, at).clamp(1, 500);
        let factor = read_f64(d, at + 4);
        s.pitch_factor = if factor.is_finite() && factor > 0.0 && factor < 10.0 { factor } else { 1.0 };
        at += 12;
    }
    if version >= 3 && at + 8 <= d.len() {
        for v in &mut s.voice {
            *v = byte_at(d, at);
            at += 1;
        }
    }
    Some(s)
}

fn source_from_raw(v: u8) -> Source {
    match v {
        0 => Source::Pitch,
        1 => Source::Gate,
        2 => Source::Trigger,
        3 => Source::Velocity,
        4 => Source::Volume,
        5 => Source::Pan,
        6 => Source::ModX,
        7 => Source::ModY,
        8 => Source::Clock,
        _ => Source::None,
    }
}

/// LYNX writes version 3 (123 bytes), which reads back the same.
pub fn write(s: &Settings) -> Vec<u8> {
    let mut d = Vec::with_capacity(123);
    d.extend_from_slice(&3i32.to_le_bytes());
    for p in s.params {
        d.extend_from_slice(&p.to_le_bytes());
    }
    for src in s.source {
        d.push(src as u8);
    }
    d.push(if s.enabled { 1 } else { 0 });
    d.push(s.range as u8);
    d.push(s.pitch_standard as u8);
    for u in s.unipolar {
        d.push(if u { 1 } else { 0 });
    }
    for t in s.tracks {
        d.extend_from_slice(&t.to_le_bytes());
    }
    d.extend_from_slice(&s.clock_ppq.to_le_bytes());
    d.extend_from_slice(&s.pulse_length.to_le_bytes());
    d.extend_from_slice(&s.pitch_factor.to_le_bytes());
    d.extend_from_slice(&s.voice);
    d
}

/// One output's offset: params[output]/65536, centred (−1…1) unless the output is unipolar
/// (0…1). The output index is clamped to 0…7.
pub fn offset_of(s: &Settings, output: i32) -> f32 {
    let o = output.clamp(0, OUTPUTS as i32 - 1) as usize;
    let p = s.params[o] as f32 / 65536.0;
    if s.unipolar[o] { p } else { p * 2.0 - 1.0 }
}

/// One output's scale: params[8 + output]/65536 × 2 − 1 (−1…1, 1 = ×1).
pub fn scale_of(s: &Settings, output: i32) -> f32 {
    let o = output.clamp(0, OUTPUTS as i32 - 1) as usize;
    s.params[8 + o] as f32 / 65536.0 * 2.0 - 1.0
}

/// The range transform (±10 V: clip to ±1; ±5 V: half, clip; 0…10 V: half, + 0.5, clip to 0…1).
pub fn apply_range(range: i32, v: f32) -> f32 {
    match range {
        1 => (0.5 * v).clamp(-1.0, 1.0),
        2 => (0.5 * v + 0.5).clamp(0.0, 1.0),
        _ => v.clamp(-1.0, 1.0),
    }
}

/// Pitch source for a note (key + cents): 0 at C5 (key 60). Full scale 1.0 = 10 V and
/// 0.1 full scale (1 V) per semitone at the "1.2 V / octave" standard FL renders with —
/// 10 × the 0.01 the name says, as FL's code computes it.
pub fn pitch_value(s: &Settings, key: f64) -> f32 {
    let semitones = key - 60.0;
    (s.pitch_factor * if s.pitch_standard == 1 { semitones * 0.1 } else { semitones / 120.0 }) as f32
}

/// Its own parameters as automation / link targets (FL's numbers, which .flp links use):
/// 0…7 the outputs' offsets, 8…15 their scales. Empty for an out-of-range parameter.
pub fn param_name(param: i32) -> String {
    if param < 0 || param >= PARAM_COUNT {
        return String::new();
    }
    let kind = if param < OUTPUTS as i32 { " offset" } else { " scale" };
    format!("{}{}", output_name(param % OUTPUTS as i32), kind)
}

/// The parameter as a 0…1 value (FL's 0…65536); 0 for an out-of-range parameter.
pub fn param_value(s: &Settings, param: i32) -> f32 {
    if (0..PARAM_COUNT).contains(&param) {
        s.params[param as usize] as f32 / 65536.0
    } else {
        0.0
    }
}

pub fn set_param_value(s: &mut Settings, param: i32, value: f32) {
    if (0..PARAM_COUNT).contains(&param) && value.is_finite() {
        s.params[param as usize] = (value.clamp(0.0, 1.0) as f64 * 65536.0).round_ties_even() as i32;
    }
}

pub fn source_name(source: Source) -> &'static str {
    match source {
        Source::Pitch => "Pitch",
        Source::Gate => "Gate",
        Source::Trigger => "Trigger",
        Source::Velocity => "Velocity",
        Source::Volume => "Volume",
        Source::Pan => "Pan",
        Source::ModX => "Mod X",
        Source::ModY => "Mod Y",
        Source::Clock => "Clock",
        Source::None => "None",
    }
}

/// "Main L", "Out 2 R"… (the output index is clamped to 0…7).
pub fn output_name(output: i32) -> &'static str {
    const NAMES: [&str; OUTPUTS] = ["Main L", "Main R", "Out 2 L", "Out 2 R", "Out 3 L", "Out 3 R", "Out 4 L", "Out 4 R"];
    NAMES[output.clamp(0, OUTPUTS as i32 - 1) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    // FL's state of the Voltage Controller in the render test (tests/Layer164Tests.inc,
    // REA_rodada164a §6): version 2, on, main L = pitch, main R = gate × 0.5 (scale 49152),
    // clock 24 PPQ, pulses of 15 samples.
    const FL_STATE: &[u8] = &[
        0x02, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00,
        0x00, 0x80, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x01, 0x03, 0x05, 0x06, 0x07, 0x09, 0x09, 0x01, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x18,
        0x00, 0x00, 0x00, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xf0, 0x3f,
    ];

    #[test]
    fn voltage164_fl_state() {
        let s = parse(FL_STATE).expect("FL state parses");
        assert!(s.enabled && s.range == 0 && s.pitch_standard == 0 && s.clock_ppq == 24 && s.pulse_length == 15);
        assert_eq!(s.source[0], Source::Pitch);
        assert_eq!(s.source[1], Source::Gate);
        assert_eq!(s.source[2], Source::Velocity);
        assert_eq!(s.source[7], Source::None);
        assert_eq!(s.params[9], 49152);
        assert_eq!(s.params[8], 65536);
        assert_eq!(s.params[0], 32768);
        assert!((scale_of(&s, 1) - 0.5).abs() < 1e-6);
        assert!(offset_of(&s, 0).abs() < 1e-6);
        // LYNX writes version 3, which reads back the same
        let again = parse(&write(&s)).expect("written state parses");
        assert_eq!(again, s);
        assert!(parse(&[0x07, 0x00]).is_none());
    }

    #[test]
    fn defaults_match_fl() {
        let s = Settings::default();
        assert_eq!(s.params[0], 32768);
        assert_eq!(s.params[15], 65536);
        assert_eq!(s.source, [Source::Pitch, Source::Gate, Source::Velocity, Source::Pan, Source::ModX, Source::ModY, Source::None, Source::None]);
        assert!(!s.enabled && s.clock_ppq == 24 && s.pulse_length == 15 && s.pitch_factor == 1.0);
        assert_eq!(parse(&write(&s)), Some(s));
        assert_eq!(write(&Settings::default()).len(), 123);
    }

    #[test]
    fn parse_clamps_and_versions() {
        // versions and sizes
        assert!(parse(&[]).is_none());
        let mut v = write(&Settings::default());
        v[0..4].copy_from_slice(&0i32.to_le_bytes());
        assert!(parse(&v).is_none());
        v[0..4].copy_from_slice(&4i32.to_le_bytes());
        assert!(parse(&v).is_none());
        // a v2 state cut below 115 bytes does not parse; exactly 115 does
        assert!(parse(&FL_STATE[..114]).is_none());
        assert!(parse(&FL_STATE[..115]).is_some());
        // a v1 state is the first 103 bytes, the v2 fields keeping their defaults
        let mut v1 = FL_STATE[..103].to_vec();
        v1[0..4].copy_from_slice(&1i32.to_le_bytes());
        let s1 = parse(&v1).expect("v1 parses");
        assert_eq!(s1.pulse_length, 15);
        assert_eq!(s1.pitch_factor, 1.0);
        assert_eq!(s1.clock_ppq, 24);
        assert_eq!(s1.voice, [0; 8]);

        // clamps on every field
        let mut d = write(&Settings::default());
        d[4..8].copy_from_slice(&70000i32.to_le_bytes()); // param 0 above range
        d[8..12].copy_from_slice(&(-5i32).to_le_bytes()); // param 1 below range
        d[68] = 200; // source 0 byte
        d[76] = 1; // enabled
        d[77] = 9; // range
        d[78] = 7; // pitch standard
        d[79] = 1; // unipolar 0
        d[87..91].copy_from_slice(&999i32.to_le_bytes()); // track 0
        d[99..103].copy_from_slice(&9999i32.to_le_bytes()); // clock PPQ
        d[103..107].copy_from_slice(&999i32.to_le_bytes()); // pulse length
        d[107..115].copy_from_slice(&f64::NAN.to_le_bytes());
        let s = parse(&d).expect("clamped state parses");
        assert_eq!(s.params[0], 65536);
        assert_eq!(s.params[1], 0);
        assert_eq!(s.source[0], Source::None);
        assert!(s.enabled && s.range == 2 && s.pitch_standard == 1 && s.unipolar[0]);
        assert_eq!(s.tracks[0], 125);
        assert_eq!(s.clock_ppq, 960);
        assert_eq!(s.pulse_length, 500);
        assert_eq!(s.pitch_factor, 1.0);
        // a valid pitch factor survives; the boundaries 0 and 10 do not
        for (factor, want) in [(2.5, 2.5), (0.0, 1.0), (10.0, 1.0), (-1.0, 1.0), (f64::INFINITY, 1.0)] {
            let mut d = write(&Settings::default());
            d[107..115].copy_from_slice(&factor.to_le_bytes());
            assert_eq!(parse(&d).unwrap().pitch_factor, want, "factor {factor}");
        }
        // clock PPQ / pulse length floors
        let mut d = write(&Settings::default());
        d[99..103].copy_from_slice(&0i32.to_le_bytes());
        d[103..107].copy_from_slice(&0i32.to_le_bytes());
        let s = parse(&d).unwrap();
        assert_eq!((s.clock_ppq, s.pulse_length), (1, 1));
        // v3 voice bytes are kept
        let mut s = Settings::default();
        s.voice = [1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(parse(&write(&s)).unwrap().voice, s.voice);
    }

    #[test]
    fn offset_scale_range_and_pitch_laws() {
        let mut s = Settings::default();
        assert_eq!(offset_of(&s, 0), 0.0); // centred default
        assert_eq!(scale_of(&s, 0), 1.0);
        s.unipolar[0] = true;
        assert_eq!(offset_of(&s, 0), 0.5);
        s.params[0] = 0;
        assert_eq!(offset_of(&s, -3), 0.0); // output clamped to 0, unipolar 0
        s.params[15] = 0;
        assert_eq!(scale_of(&s, 99), -1.0); // output clamped to 7

        assert_eq!(apply_range(0, 2.0), 1.0);
        assert_eq!(apply_range(0, -2.0), -1.0);
        assert_eq!(apply_range(1, 2.0), 1.0);
        assert_eq!(apply_range(1, 0.4), 0.2);
        assert_eq!(apply_range(2, -1.0), 0.0);
        assert_eq!(apply_range(2, 1.0), 1.0);
        assert_eq!(apply_range(2, 0.0), 0.5);
        assert_eq!(apply_range(9, 2.0), 1.0); // unknown range = ±10 V

        // pitch: 0 at C5; the FL render steps 0.1 per octave at the 1.2 V/oct standard
        let s = Settings::default();
        assert_eq!(pitch_value(&s, 60.0), 0.0);
        assert!((pitch_value(&s, 72.0) - 0.1).abs() < 1e-7);
        assert!((pitch_value(&s, 48.0) + 0.1).abs() < 1e-7);
        let mut s = Settings::default();
        s.pitch_standard = 1;
        s.pitch_factor = 2.0;
        assert!((pitch_value(&s, 61.0) - 0.2).abs() < 1e-7);
        assert!((pitch_value(&s, 72.5) - 2.5).abs() < 1e-7); // cents keys are doubles
    }

    #[test]
    fn param_accessors_match_dash165() {
        let s = parse(FL_STATE).unwrap();
        assert!((param_value(&s, 9) - 0.75).abs() < 1e-6); // 49152 / 65536
        assert_eq!(param_value(&s, 16), 0.0);
        assert_eq!(param_value(&s, -1), 0.0);
        assert_eq!(param_name(0), "Main L offset");
        assert_eq!(param_name(7), "Out 4 R offset");
        assert_eq!(param_name(8), "Main L scale");
        assert_eq!(param_name(15), "Out 4 R scale");
        assert_eq!(param_name(16), "");
        assert_eq!(param_name(-1), "");

        let mut s = Settings::default();
        set_param_value(&mut s, 0, 0.25);
        assert_eq!(s.params[0], 16384);
        set_param_value(&mut s, 0, 2.0); // clamped to 1
        assert_eq!(s.params[0], 65536);
        set_param_value(&mut s, 0, f32::NAN); // ignored
        assert_eq!(s.params[0], 65536);
        set_param_value(&mut s, 16, 0.5); // out of range: ignored
        set_param_value(&mut s, -1, 0.5);
        assert_eq!(parse(&write(&s)).unwrap().params[0], 65536);
    }

    #[test]
    fn names() {
        assert_eq!(source_name(Source::Pitch), "Pitch");
        assert_eq!(source_name(Source::ModX), "Mod X");
        assert_eq!(source_name(Source::Clock), "Clock");
        assert_eq!(source_name(Source::None), "None");
        assert_eq!(output_name(0), "Main L");
        assert_eq!(output_name(1), "Main R");
        assert_eq!(output_name(7), "Out 4 R");
        assert_eq!(output_name(-2), "Main L");
        assert_eq!(output_name(42), "Out 4 R");
    }
}
