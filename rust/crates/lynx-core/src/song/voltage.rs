//! FL's Fruity Voltage Controller: its saved settings and their parameter mapping. Port of
//! `core/VoltageController.{h,cpp}` (the engine-facing instrument is not in this crate).
//!
//! Eight outputs each carry one source (pitch, gate, trigger, velocity, volume, pan, Mod X, Mod Y,
//! clock or nothing) with an offset, scale and polarity: out = range (scale · (source + offset));
//! full scale 1.0 = 10 V. LYNX keeps FL's state bytes as the channel's settings.

pub const SOURCE_COUNT: i32 = 10;
pub const OUTPUTS: i32 = 8; // L main, R main, L out 2, R out 2, … L out 4, R out 4
pub const PARAM_COUNT: i32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Source {
    #[default]
    Pitch,
    Gate,
    Trigger,
    Velocity,
    Volume,
    Pan,
    ModX,
    ModY,
    Clock,
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    // FL's parameters: 0…7 offsets (0…65536, default 32768), 8…15 scales (default 65536 = × 1)
    pub params: [i32; 16],
    pub source: [Source; 8],
    pub enabled: bool, // FL's default: off (silence) until switched on
    pub range: i32,    // 0 = ±10 V, 1 = ±5 V, 2 = 0…10 V
    pub pitch_standard: i32, // 0 = 1 V / octave, 1 = 1.2 V / octave
    pub unipolar: [bool; 8],
    pub tracks: [i32; 3], // mixer inserts of outputs 2…4 (0 = off)
    pub clock_ppq: i32,
    pub pulse_length: i32,
    pub pitch_factor: f64,
    pub voice: [u8; 8],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            params: [32768, 32768, 32768, 32768, 32768, 32768, 32768, 32768, 65536, 65536, 65536, 65536, 65536, 65536, 65536, 65536],
            source: [
                Source::Pitch,
                Source::Gate,
                Source::Velocity,
                Source::Pan,
                Source::ModX,
                Source::ModY,
                Source::None,
                Source::None,
            ],
            enabled: false,
            range: 0,
            pitch_standard: 0,
            unipolar: [false; 8],
            tracks: [0; 3],
            clock_ppq: 24,
            pulse_length: 15,
            pitch_factor: 1.0,
            voice: [0; 8],
        }
    }
}

fn read_i32(d: &[u8], at: usize) -> i32 {
    if at + 4 <= d.len() {
        i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
    } else {
        0
    }
}

fn read_f64(d: &[u8], at: usize) -> f64 {
    if at + 8 <= d.len() {
        let mut b = [0; 8];
        b.copy_from_slice(&d[at..at + 8]);
        f64::from_le_bytes(b)
    } else {
        0.0
    }
}

// FL's state (versions 1…3; LYNX writes 3): None when it does not parse.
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
        *src = match d[at].min((SOURCE_COUNT - 1) as u8) {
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
        };
        at += 1;
    }
    s.enabled = d[at] != 0;
    at += 1;
    s.range = i32::from(d[at]).min(2);
    at += 1;
    s.pitch_standard = i32::from(d[at]).min(1);
    at += 1;
    for u in &mut s.unipolar {
        *u = d[at] != 0;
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
            *v = d[at];
            at += 1;
        }
    }
    Some(s)
}

pub fn write(s: &Settings) -> Vec<u8> {
    let mut d = Vec::new();
    d.extend_from_slice(&3i32.to_le_bytes());
    for p in s.params {
        d.extend_from_slice(&p.to_le_bytes());
    }
    for src in s.source {
        d.push(src as u8);
    }
    d.push(u8::from(s.enabled));
    d.push(s.range as u8);
    d.push(s.pitch_standard as u8);
    for u in s.unipolar {
        d.push(u8::from(u));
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

pub fn offset_of(s: &Settings, output: i32) -> f32 {
    let k = output.clamp(0, OUTPUTS - 1) as usize;
    let p = s.params[k] as f32 / 65536.0;
    if s.unipolar[k] { p } else { p * 2.0 - 1.0 }
}

pub fn scale_of(s: &Settings, output: i32) -> f32 {
    s.params[8 + output.clamp(0, OUTPUTS - 1) as usize] as f32 / 65536.0 * 2.0 - 1.0
}

pub fn apply_range(range: i32, v: f32) -> f32 {
    match range {
        1 => (0.5 * v).clamp(-1.0, 1.0),      // ±5 V
        2 => (0.5 * v + 0.5).clamp(0.0, 1.0), // 0…10 V
        _ => v.clamp(-1.0, 1.0),              // ±10 V
    }
}

// Pitch source for a note (key + cents): 0 at C5 (key 60).
pub fn pitch_value(s: &Settings, key: f64) -> f32 {
    let semitones = key - 60.0;
    (s.pitch_factor * if s.pitch_standard == 1 { semitones * 0.1 } else { semitones / 120.0 }) as f32
}

pub fn param_name(param: i32) -> String {
    if param < 0 || param >= PARAM_COUNT {
        return String::new();
    }
    format!("{} {}", output_name(param % OUTPUTS), if param < OUTPUTS { "offset" } else { "scale" })
}

pub fn param_value(s: &Settings, param: i32) -> f32 {
    if param >= 0 && param < PARAM_COUNT { s.params[param as usize] as f32 / 65536.0 } else { 0.0 }
}

pub fn set_param_value(s: &mut Settings, param: i32, value: f32) {
    if param >= 0 && param < PARAM_COUNT && value.is_finite() {
        s.params[param as usize] = (value.clamp(0.0, 1.0) * 65536.0).round() as i32;
    }
}

pub fn source_name(source: Source) -> &'static str {
    const NAMES: [&str; SOURCE_COUNT as usize] =
        ["Pitch", "Gate", "Trigger", "Velocity", "Volume", "Pan", "Mod X", "Mod Y", "Clock", "None"];
    NAMES[(source as u8 as i32).min(SOURCE_COUNT - 1) as usize]
}

pub fn output_name(output: i32) -> &'static str {
    const NAMES: [&str; OUTPUTS as usize] =
        ["Main L", "Main R", "Out 2 L", "Out 2 R", "Out 3 L", "Out 3 R", "Out 4 L", "Out 4 R"];
    NAMES[output.clamp(0, OUTPUTS - 1) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_round_trips() {
        let s = Settings { enabled: true, range: 2, pitch_standard: 1, params: std::array::from_fn(|i| i as i32 * 100), ..Default::default() };
        let bytes = write(&s);
        assert_eq!(bytes.len(), 123);
        let back = parse(&bytes).unwrap();
        assert_eq!(back, s);
        assert!(parse(&[]).is_none());
        assert!(parse(&[9, 0, 0, 0]).is_none());
        // a v1 state (103 bytes) reads the defaults of the rest
        let mut v1 = bytes.clone();
        v1[0] = 1;
        v1.truncate(103);
        let old = parse(&v1).unwrap();
        assert_eq!(old.pulse_length, Settings::default().pulse_length);
        assert_eq!(old.pitch_factor, 1.0);
    }

    #[test]
    fn ranges_pitch_and_params() {
        assert_eq!(apply_range(0, 2.0), 1.0);
        assert_eq!(apply_range(1, 2.0), 1.0);
        assert_eq!(apply_range(2, 0.0), 0.5);
        assert_eq!(apply_range(2, -2.0), 0.0);
        let s = Settings::default();
        assert_eq!(pitch_value(&s, 60.0), 0.0);
        assert!((pitch_value(&s, 72.0) - 0.1).abs() < 1e-6);
        assert!((pitch_value(&Settings { pitch_standard: 1, ..Default::default() }, 61.0) - 0.1).abs() < 1e-6);
        assert_eq!(offset_of(&s, 0), 0.0); // 32768 → 0
        assert_eq!(scale_of(&s, 0), 1.0); // 65536 → 1
        assert_eq!(param_name(0), "Main L offset");
        assert_eq!(param_name(9), "Main R scale");
        assert_eq!(param_name(-1), "");
        let mut s = Settings::default();
        set_param_value(&mut s, 0, 1.0);
        assert_eq!(s.params[0], 65536);
        assert_eq!(param_value(&s, 0), 1.0);
        assert_eq!(source_name(Source::ModY), "Mod Y");
        assert_eq!(output_name(2), "Out 2 L");
        assert_eq!(output_name(-1), "Main L");
    }
}
