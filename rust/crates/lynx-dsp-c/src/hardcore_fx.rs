//! Port of `src/core/HardcoreFx.{h,cpp}`'s pure state / parameter slice: FL's 50 parameters
//! (input/output levels, the 8-band EQ, the cabinet selector and the five pedal boxes), the
//! saved-state layout (`SSLF` record with the `1RCH` chunk and the preset name), the slot
//! parameter conversions, names and texts, the cabinet impulse paths, and the `LXHC` packing
//! of the cabinet files a slot carries.
//!
//! The audio engine (the pedal processors, the cabinet convolution, `Engine` and the
//! `HardcoreEffect` wrapper) is the documented boundary, as are `info()` / `fromFl()` / `make()`,
//! which build `EffectSlot`s. Nothing here is a stub.

pub const NUM_PARAMS: usize = 50;
pub const NUM_BOXES: usize = 5;
pub const PARAMS_PER_BOX: usize = 5;
pub const NUM_CABINETS: i32 = 20;
pub const NUM_PEDAL_TYPES: i32 = 11;
/// FL's parameter indices.
pub const P_IN_LEVEL: i32 = 0;
pub const P_OUT_LEVEL: i32 = 1;
pub const P_EQ_ON: i32 = 2;
pub const P_EQ_BAND: i32 = 3; // 3..=10
pub const P_CABINET: i32 = 11;
pub const P_BOX_PARAM: i32 = 13; // 13 + 5*box + k
pub const P_BOX_ON: i32 = 39; // 39..=43
pub const P_BOX_TYPE: i32 = 45; // 45..=49

/// The pedal types (FL's box type values; 0 = empty box).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Pedal {
    None = 0,
    DistModelA = 1,
    Chorus = 2,
    Flanger = 3,
    Phaser = 4,
    Reverb = 5,
    Delay = 6,
    NoiseGate = 7,
    Equalizer = 8,
    Compressor = 9,
    Modulator = 10,
    TubeDrive = 11,
}

impl Pedal {
    pub fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::DistModelA,
            2 => Self::Chorus,
            3 => Self::Flanger,
            4 => Self::Phaser,
            5 => Self::Reverb,
            6 => Self::Delay,
            7 => Self::NoiseGate,
            8 => Self::Equalizer,
            9 => Self::Compressor,
            10 => Self::Modulator,
            11 => Self::TubeDrive,
            _ => Self::None,
        }
    }
}

/// FL's saved state: the raw parameter values (cabinet 0..20, types 0..11, the rest 0..1) and
/// the preset name trailing the chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub values: [f32; NUM_PARAMS],
    pub preset_name: String,
}

impl Default for State {
    fn default() -> Self {
        Self { values: [0.0; NUM_PARAMS], preset_name: String::new() }
    }
}

/// FL's default values (what the plug-in sets on creation).
pub fn default_values() -> [f32; NUM_PARAMS] {
    let mut d = [0.0f32; NUM_PARAMS];
    for i in 0..NUM_PARAMS {
        let ii = i as i32;
        d[i] = if (P_BOX_ON..P_BOX_ON + NUM_BOXES as i32).contains(&ii) {
            1.0
        } else if ii == P_EQ_ON || ii >= P_BOX_TYPE {
            0.0
        } else {
            0.5
        };
    }
    d
}

/// `parse`: the plug-in record (`SSLF`, size, then the `1RCH` chunk); `None` = not a Hardcore state.
pub fn parse(d: &[u8]) -> Option<State> {
    let mut o = 0usize;
    if d.len() >= 8 && &d[..4] == b"SSLF" {
        o = 8;
    }
    if d.len() < o + 4 + 4 * NUM_PARAMS {
        return None;
    }
    if &d[o..o + 4] != b"1RCH" && &d[o..o + 4] != b"DRCH" {
        return None;
    }
    let mut s = State::default();
    for i in 0..NUM_PARAMS {
        let at = o + 4 + 4 * i;
        let x = f32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]);
        s.values[i] = if x.is_finite() { x } else { 0.0 };
    }
    let name_at = o + 4 + 4 * NUM_PARAMS;
    let mut i = name_at;
    while i < d.len() && i < name_at + 256 && d[i] != 0 {
        s.preset_name.push(d[i] as char);
        i += 1;
    }
    Some(s)
}

/// `toSlot`: FL's raw value → the slot's 0..1 parameter. The cabinet and the box types are read
/// by truncation, as FL's plug-in does (a stored 0.5 is an empty box).
pub fn to_slot(param: i32, raw: f32) -> f32 {
    if param == P_CABINET {
        return (raw as i32 as f32 / NUM_CABINETS as f32).clamp(0.0, 1.0);
    }
    if (P_BOX_TYPE..P_BOX_TYPE + NUM_BOXES as i32).contains(&param) {
        return (raw as i32 as f32 / NUM_PEDAL_TYPES as f32).clamp(0.0, 1.0);
    }
    raw.clamp(0.0, 1.0)
}

/// `fromSlot`: the slot's 0..1 parameter → FL's raw value.
pub fn from_slot(param: i32, v01: f32) -> f32 {
    if param == P_CABINET {
        return (v01.clamp(0.0, 1.0) * NUM_CABINETS as f32).round() as i32 as f32;
    }
    if (P_BOX_TYPE..P_BOX_TYPE + NUM_BOXES as i32).contains(&param) {
        return (v01.clamp(0.0, 1.0) * NUM_PEDAL_TYPES as f32).round() as i32 as f32;
    }
    v01
}

/// `toParams`: the state's slot parameters fill the first `NUM_PARAMS` entries.
pub fn to_params(s: &State, params: &mut [f32]) {
    for i in 0..NUM_PARAMS {
        params[i] = to_slot(i as i32, s.values[i]);
    }
}

pub fn pedal_name(pedal_type: i32) -> &'static str {
    const NAMES: [&str; 12] = [
        "Empty", "Distortion", "Chorus", "Flanger", "Phaser", "Reverb", "Delay", "Noise Gate", "Equalizer",
        "Compressor", "Modulator", "Tubedrive",
    ];
    if (0..=11).contains(&pedal_type) {
        NAMES[pedal_type as usize]
    } else {
        "Empty"
    }
}

pub fn param_name(i: i32) -> String {
    if i == P_IN_LEVEL {
        return "Input level".to_string();
    }
    if i == P_OUT_LEVEL {
        return "Output level".to_string();
    }
    if i == P_EQ_ON {
        return "EQ on".to_string();
    }
    if (P_EQ_BAND..P_EQ_BAND + 8).contains(&i) {
        return format!("EQ band {}", i - P_EQ_BAND + 1);
    }
    if i == P_CABINET {
        return "Cabinet".to_string();
    }
    if (P_BOX_PARAM..P_BOX_PARAM + (NUM_BOXES * PARAMS_PER_BOX) as i32).contains(&i) {
        let k = i - P_BOX_PARAM;
        return format!("Box {} knob {}", k / PARAMS_PER_BOX as i32 + 1, k % PARAMS_PER_BOX as i32 + 1);
    }
    if (P_BOX_ON..P_BOX_ON + NUM_BOXES as i32).contains(&i) {
        return format!("Box {} on", i - P_BOX_ON + 1);
    }
    if (P_BOX_TYPE..P_BOX_TYPE + NUM_BOXES as i32).contains(&i) {
        return format!("Box {} pedal", i - P_BOX_TYPE + 1);
    }
    format!("(unused {i})") // FL's parameters 12, 38 and 44 do nothing
}

pub fn param_text(i: i32, v01: f32) -> String {
    let raw = from_slot(i, v01);
    if i == P_IN_LEVEL || i == P_OUT_LEVEL {
        format!("{:+.1} dB", 48.0 * raw as f64 - 24.0)
    } else if (P_EQ_BAND..P_EQ_BAND + 8).contains(&i) {
        let y = (raw as f64 - 0.5) * 2.0;
        let g = if y < 0.0 { -y * y } else { y * y };
        format!("{:+.1} dB", g * 18.0)
    } else if i == P_EQ_ON || (P_BOX_ON..P_BOX_ON + NUM_BOXES as i32).contains(&i) {
        if raw != 0.0 { "On".to_string() } else { "Off".to_string() }
    } else if i == P_CABINET {
        let c = raw as i32;
        if c <= 0 {
            "None".to_string()
        } else {
            format!("Model {}", (b'A' + (c - 1) as u8) as char)
        }
    } else if (P_BOX_TYPE..P_BOX_TYPE + NUM_BOXES as i32).contains(&i) {
        pedal_name(raw as i32).to_string()
    } else {
        format!("{:.0}%", raw as f64 * 100.0)
    }
}

/// The cabinet impulse file FL loads for a cabinet value (1..20), relative to
/// `%FLStudioFactoryData%`; empty for 0 (and out of range).
pub fn cabinet_path(cabinet: i32) -> String {
    if !(1..=NUM_CABINETS).contains(&cabinet) {
        return String::new();
    }
    // the installation's file names (two of them carry a space before the extension)
    let mut name = format!("Model {}", (b'A' + (cabinet - 1) as u8) as char);
    if cabinet == 9 || cabinet == 10 {
        name.push(' ');
    }
    format!("Plugins\\Fruity\\Effects\\Hardcore\\Imp\\{name}.wav")
}

fn u32_at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn put_u32(out: &mut Vec<u8>, x: u32) {
    out.extend_from_slice(&x.to_le_bytes());
}

/// The slot state's cabinet files (`LXHC`, u32 count, then per file: u32 index, u32 size, bytes).
pub fn unpack_files(s: &[u8]) -> Vec<(i32, Vec<u8>)> {
    let mut out = Vec::new();
    if s.len() < 8 || &s[..4] != b"LXHC" {
        return out;
    }
    let count = u32_at(s, 4);
    let mut o = 8usize;
    for _ in 0..count {
        if o + 8 > s.len() {
            break;
        }
        let idx = u32_at(s, o) as i32;
        let size = u32_at(s, o + 4) as usize;
        o += 8;
        if o + size > s.len() {
            break;
        }
        out.push((idx, s[o..o + size].to_vec()));
        o += size;
    }
    out
}

/// `packCabinets`: index 1..20 → impulse bytes, in the slot state's `LXHC` packing.
pub fn pack_cabinets(files: &[(i32, Vec<u8>)]) -> Vec<u8> {
    let mut out: Vec<u8> = b"LXHC".to_vec();
    put_u32(&mut out, files.len() as u32);
    for (idx, bytes) in files {
        put_u32(&mut out, *idx as u32);
        put_u32(&mut out, bytes.len() as u32);
        out.extend_from_slice(bytes);
    }
    out
}

/// Whether the slot state's packing carries a non-empty impulse for this cabinet.
pub fn has_cabinet(state: &[u8], cabinet: i32) -> bool {
    unpack_files(state).iter().any(|(idx, bytes)| *idx == cabinet && !bytes.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `hardcoreTestState` of tests/HardcoreTests.inc.
    fn test_state(seed: u32, types: [i32; 5], on: [i32; 5], eq: i32, cab: i32) -> (Vec<u8>, [f32; 50]) {
        let mut v = [0.0f32; 50];
        let mut x = seed;
        for f in &mut v {
            x = x.wrapping_mul(1103515245).wrapping_add(12345) & 0x7fffffff;
            *f = ((x >> 8) & 0x7fffff) as f32 / 8388608.0;
        }
        v[0] = 0.55;
        v[1] = 0.45;
        v[2] = eq as f32;
        v[11] = cab as f32;
        v[12] = 0.5;
        v[38] = 0.5;
        v[44] = 0.5;
        for b in 0..5 {
            v[39 + b] = on[b] as f32;
            v[45 + b] = types[b] as f32;
        }
        let mut s: Vec<u8> = vec![b'S', b'S', b'L', b'F', 0xcc, 0x01, 0, 0];
        s.extend_from_slice(b"1RCH");
        for f in v {
            s.extend_from_slice(&f.to_le_bytes());
        }
        s.extend_from_slice(b"LYNX test");
        s.resize(8 + 0x1cc, 0);
        (s, v)
    }

    #[test]
    fn state_parse_and_slot_round_trip() {
        let (bytes, v) = test_state(1, [1, 2, 3, 4, 5], [1, 1, 1, 1, 1], 1, 7);
        let s = parse(&bytes).expect("the .inc state parses");
        assert_eq!(s.preset_name, "LYNX test");
        assert_eq!(s.values, v);
        // the slot round trip the .inc checks (import without the installation)
        let mut params = [0.0f32; 192];
        to_params(&s, &mut params);
        for i in 0..50 {
            assert_eq!(from_slot(i as i32, params[i]), v[i], "param {i}");
        }
        assert_eq!(param_text(45, params[45]), "Distortion");
        assert_eq!(param_text(11, params[11]), "Model G");
        assert_eq!(pedal_name(1), "Distortion");
        assert_eq!(cabinet_path(9), "Plugins\\Fruity\\Effects\\Hardcore\\Imp\\Model I .wav");
        assert_eq!(cabinet_path(1), "Plugins\\Fruity\\Effects\\Hardcore\\Imp\\Model A.wav");
        assert_eq!(cabinet_path(20), "Plugins\\Fruity\\Effects\\Hardcore\\Imp\\Model T.wav");
        assert_eq!(cabinet_path(0), "");
        assert_eq!(cabinet_path(21), "");
        assert!(!parse(&vec![0u8; 100]).is_some());
    }

    #[test]
    fn defaults_names_texts_and_truncation() {
        let d = default_values();
        for i in 39..44 {
            assert_eq!(d[i], 1.0, "box on {i}");
        }
        assert_eq!(d[P_EQ_ON as usize], 0.0);
        assert_eq!(d[45], 0.0);
        assert_eq!(d[0], 0.5);
        assert_eq!(param_name(0), "Input level");
        assert_eq!(param_name(1), "Output level");
        assert_eq!(param_name(2), "EQ on");
        assert_eq!(param_name(3), "EQ band 1");
        assert_eq!(param_name(10), "EQ band 8");
        assert_eq!(param_name(11), "Cabinet");
        assert_eq!(param_name(12), "(unused 12)");
        assert_eq!(param_name(13), "Box 1 knob 1");
        assert_eq!(param_name(17), "Box 1 knob 5");
        assert_eq!(param_name(18), "Box 2 knob 1");
        assert_eq!(param_name(38), "(unused 38)");
        assert_eq!(param_name(39), "Box 1 on");
        assert_eq!(param_name(44), "(unused 44)");
        assert_eq!(param_name(45), "Box 1 pedal");
        assert_eq!(param_name(49), "Box 5 pedal");
        // truncation read: cabinet 7.9 → 7/20, a 0.5 pedal value is the empty box
        assert_eq!(to_slot(11, 7.9), 7.0 / 20.0);
        assert_eq!(to_slot(45, 0.5), 0.0);
        assert_eq!(to_slot(45, 11.9), 1.0);
        assert_eq!(from_slot(11, 0.35), 7.0);
        assert_eq!(from_slot(45, 1.0), 11.0);
        assert_eq!(from_slot(0, 0.25), 0.25);
        assert_eq!(Pedal::from_i32(10), Pedal::Modulator);
        assert_eq!(Pedal::from_i32(99), Pedal::None);
        assert_eq!(pedal_name(-1), "Empty");
        assert_eq!(pedal_name(12), "Empty");
        assert_eq!(param_text(0, 0.5), "+0.0 dB");
        assert_eq!(param_text(1, 0.0), "-24.0 dB");
        assert_eq!(param_text(1, 1.0), "+24.0 dB");
        assert_eq!(param_text(3, 1.0), "+18.0 dB");
        assert_eq!(param_text(3, 0.0), "-18.0 dB");
        assert_eq!(param_text(3, 0.5), "+0.0 dB");
        assert_eq!(param_text(2, 1.0), "On");
        assert_eq!(param_text(2, 0.0), "Off");
        assert_eq!(param_text(11, 0.0), "None");
        assert_eq!(param_text(11, 1.0), "Model T");
        assert_eq!(param_text(45, 0.0), "Empty");
        assert_eq!(param_text(13, 0.5), "50%");
        assert_eq!(param_text(13, 0.0), "0%");
        assert_eq!(param_text(13, 1.0), "100%");
    }

    #[test]
    fn parse_edges_and_cabinet_packing() {
        // DRCH chunk accepted; SSLF prefix optional; non-finite values read as 0
        let mut d: Vec<u8> = b"DRCH".to_vec();
        for i in 0..50 {
            let f = if i == 0 { f32::NAN } else if i == 1 { f32::INFINITY } else { 0.25 };
            d.extend_from_slice(&f.to_le_bytes());
        }
        d.extend_from_slice(b"AB\0CD");
        let s = parse(&d).expect("bare DRCH chunk parses");
        assert_eq!(s.values[0], 0.0);
        assert_eq!(s.values[1], 0.0);
        assert_eq!(s.values[2], 0.25);
        assert_eq!(s.preset_name, "AB");
        assert!(parse(&d[..100]).is_none());
        let mut bad = d.clone();
        bad[0] = b'X';
        assert!(parse(&bad).is_none());
        // the LXHC packing round trip
        let files = vec![(4, vec![1u8, 2, 3]), (20, vec![9u8]), (7, Vec::new())];
        let packed = pack_cabinets(&files);
        assert_eq!(unpack_files(&packed), files);
        assert!(has_cabinet(&packed, 4));
        assert!(has_cabinet(&packed, 20));
        assert!(!has_cabinet(&packed, 7)); // present but empty
        assert!(!has_cabinet(&packed, 1));
        assert!(!has_cabinet(b"", 4));
        assert!(unpack_files(b"LXHC").is_empty());
        // a truncated entry stops the unpack, keeping what came before
        let mut cut = packed.clone();
        cut.truncate(packed.len() - 2);
        assert_eq!(unpack_files(&cut).len(), 2);
    }
}
