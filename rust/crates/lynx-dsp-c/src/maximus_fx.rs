//! Port of the pure-logic slice of `src/core/MaximusFx.{h,cpp}` (`lynx::maximusfx`):
//! FL Studio's Maximus and Soundgoodizer as LYNX mixer effects. The effect slot
//! carries everything in `EffectSlot::state` as LYNX's own small container:
//! `"LXMX"`, u8 container version (1), u8 build (0 = Maximus, 1 = Soundgoodizer),
//! i32 band-mix parameter (−1 = the state's own parameter 5), then the Maximus
//! state bytes.
//!
//! Ported here: the container (`pack`/`unpack`), `parseSoundgoodizer` /
//! `soundgoodizerPresetFile`, the 59 state parameters with their raw accessors
//! and editor texts, the curve-editor point gestures (`addCurvePoint` /
//! `moveCurvePoint` / `removeCurvePoint`, `Maximus168xTests.inc`), `curveLevelText`
//! and `selectedBand`.
//!
//! Boundary: the audio engine and the preset/curve-state surgery (`presetOf`,
//! `make`, `curvePoints`, `curveForEditing`, `withCurve`, `curveShape`) live on
//! `hlfx` (`core/HarmlessFx.h`, ported in `lynx-core-d`), which this crate does
//! not depend on. `withStateParam`'s raw write is `hlfx::withMaximusParams`
//! (write the i32 at `4 + 4·index` when it fits), reproduced locally.

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaximusBuild {
    Shared = 0,
    Soundgoodizer = 1,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blob {
    pub build: MaximusBuild,
    /// Parameter 5; −1 = the state's own value.
    pub mix: i32,
    pub state: Vec<u8>,
}

const MAGIC: [u8; 4] = *b"LXMX";
const HEADER_SIZE: usize = 4 + 1 + 1 + 4;

pub fn pack(blob: &Blob) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.push(1);
    out.push(blob.build as u8);
    out.extend_from_slice(&blob.mix.to_le_bytes());
    out.extend_from_slice(&blob.state);
    out
}

pub fn unpack(bytes: &[u8]) -> Option<Blob> {
    if bytes.len() < HEADER_SIZE || bytes[0..4] != MAGIC || bytes[4] != 1 || bytes[5] > 1 {
        return None;
    }
    Some(Blob {
        build: if bytes[5] == 1 { MaximusBuild::Soundgoodizer } else { MaximusBuild::Shared },
        mix: i32::from_le_bytes([bytes[6], bytes[7], bytes[8], bytes[9]]),
        state: bytes[HEADER_SIZE..].to_vec(),
    })
}

/// Soundgoodizer's state (0xD5, 12 bytes): version, preset 0…3, amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundgoodizerState {
    pub preset: i32,
    pub amount: i32,
}

pub fn parse_soundgoodizer(state: &[u8]) -> Option<SoundgoodizerState> {
    if state.len() < 12 {
        return None;
    }
    let v = |i: usize| i32::from_le_bytes([state[4 * i], state[4 * i + 1], state[4 * i + 2], state[4 * i + 3]]);
    if v(0) < 1 || !(0..=3).contains(&v(1)) {
        return None;
    }
    Some(SoundgoodizerState { preset: v(1), amount: v(2) })
}

pub fn soundgoodizer_preset_file(preset: i32) -> &'static str {
    const NAMES: [&str; 4] = ["a.dat", "b.dat", "c.dat", "d.dat"];
    NAMES[if (0..=3).contains(&preset) { preset as usize } else { 0 }]
}

// -------------------------------------------------------------------------------------------------- state parameters

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateParam {
    pub name: String,
    pub minimum: i32,
    pub maximum: i32,
    pub default_value: i32,
}

/// The 59 parameters of the Maximus state (REA_rodada8 §1.2: 7 globals, then
/// 13 per band low / mid / high / master).
pub fn state_params() -> &'static [StateParam] {
    static TABLE: OnceLock<Vec<StateParam>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t: Vec<StateParam> = [
            ("Low band frequency", 0, 65536, 19800),
            ("Low band slope", 0, 1, 1),
            ("High band frequency", 0, 65536, 48065),
            ("High band slope", 0, 1, 1),
            ("LMH lookahead delay", 0, 10000, 1115),
            ("LMH mix", 0, 1000, 1000),
            ("Low cut", -1, 65536, 32768),
        ]
        .iter()
        .map(|&(name, minimum, maximum, default_value)| StateParam {
            name: name.to_string(),
            minimum,
            maximum,
            default_value,
        })
        .collect();
        const BANDS: [&str; 4] = ["Low", "Mid", "High", "Master"];
        const CONTROLS: [&str; 13] = [
            "mode",
            "pre gain",
            "post gain",
            "stereo separation",
            "saturation threshold",
            "saturation ceiling",
            "attack",
            "release 2",
            "attack curve",
            "release",
            "release curve",
            "sustain",
            "envelope mode",
        ];
        const RANGES: [(i32, i32, i32); 13] = [
            (0, 3, 0),
            (0, 2000, 1000),
            (0, 2000, 1000),
            (-1000, 1000, 0),
            (-1000, 1000, 0),
            (0, 2000, 1000),
            (0, 10000, 1115),
            (0, 10000, 0),
            (1, 8, 2),
            (0, 10000, 5000),
            (1, 8, 3),
            (0, 10000, 2882),
            (0, 1, 0),
        ];
        for b in 0..4 {
            for j in 0..13 {
                let (minimum, maximum, default_value) = RANGES[j];
                t.push(StateParam {
                    name: format!("{} {}", BANDS[b], CONTROLS[j]),
                    minimum,
                    maximum,
                    default_value,
                });
            }
        }
        t
    })
}

pub fn state_param_index(name: &str) -> i32 {
    state_params().iter().position(|p| p.name == name).map(|i| i as i32).unwrap_or(-1)
}

fn i32_at(bytes: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Raw value of state parameter `index` from a slot state.
pub fn state_param(slot_state: &[u8], index: i32) -> Option<i32> {
    let blob = unpack(slot_state)?;
    if !(0..59).contains(&index) || blob.state.len() < 4 + 4 * (index as usize + 1) {
        return None;
    }
    if index == 5 && blob.mix >= 0 {
        return Some(blob.mix);
    }
    Some(i32_at(&blob.state, 4 + 4 * index as usize))
}

/// `hlfx::withMaximusParams` for one parameter: write the i32 when it fits.
fn with_maximus_param(mut state: Vec<u8>, index: i32, value: i32) -> Vec<u8> {
    if (0..59).contains(&index) && 4 + 4 * index as usize + 4 <= state.len() {
        let o = 4 + 4 * index as usize;
        state[o..o + 4].copy_from_slice(&value.to_le_bytes());
    }
    state
}

/// The slot state with one parameter replaced (parameter 5 also updates the
/// container's band mix when it is set).
pub fn with_state_param(slot_state: &[u8], index: i32, raw: i32) -> Vec<u8> {
    let Some(mut blob) = unpack(slot_state) else {
        return slot_state.to_vec();
    };
    if !(0..59).contains(&index) {
        return slot_state.to_vec();
    }
    let p = &state_params()[index as usize];
    let raw = raw.clamp(p.minimum, p.maximum);
    blob.state = with_maximus_param(std::mem::take(&mut blob.state), index, raw);
    if index == 5 && blob.mix >= 0 {
        blob.mix = raw;
    }
    pack(&blob)
}

// time law T(v) = 2·(501^(v/10000) − 1) ms (REA_rodada36 §2.1)
fn time_ms(v: i32) -> f64 {
    2.0 * (501f64.powf(v as f64 / 10000.0) - 1.0)
}

// L7 gain law (7^x − 1)/6, x = v/1000
fn gain_text(v: i32) -> String {
    let g = (7f64.powf(v as f64 / 1000.0) - 1.0) / 6.0;
    if g <= 0.0 {
        return "-inf dB".to_string();
    }
    format!("{:+.1} dB", 20.0 * g.log10())
}

fn ms_text(ms: f64) -> String {
    if ms < 10.0 {
        format!("{ms:.2} ms")
    } else if ms < 100.0 {
        format!("{ms:.1} ms")
    } else {
        format!("{ms:.0} ms")
    }
}

/// The value as the editor shows it.
pub fn state_param_text(index: i32, raw: i32) -> String {
    match index {
        0 | 2 => {
            return format!("{} Hz", (30.0 * 533.33f64.powf(raw as f64 / 65536.0)).round() as i32);
        }
        1 | 3 => return if raw != 0 { "24 dB/oct".to_string() } else { "12 dB/oct".to_string() },
        4 => return ms_text(time_ms(raw)),
        5 => return format!("{:.1}%", raw as f64 / 10.0),
        6 => {
            if raw < 0 {
                return "Off".to_string();
            }
            return format!("{:.1} Hz", 5.0 * 16f64.powf(raw as f64 / 65536.0));
        }
        _ => {}
    }
    if index < 7 || index >= 59 {
        return String::new();
    }
    let band = (index - 7) / 13;
    let j = (index - 7) % 13;
    match j {
        0 => {
            const MODES: [&str; 4] = ["On", "Compression off", "Muted", "Off"];
            MODES[raw.clamp(0, 3) as usize].to_string()
        }
        1 | 2 | 5 => gain_text(raw),
        3 => format!("{:+.0}%", raw as f64 / 10.0),
        4 => {
            if raw == 0 {
                "No saturation".to_string()
            } else {
                format!("{} {:.0}%", if raw < 0 { "Mode A" } else { "Mode B" }, (raw as f64).abs() / 10.0)
            }
        }
        6 => {
            if raw == 0 && band < 3 {
                "Default".to_string()
            } else {
                ms_text(time_ms(raw))
            }
        }
        7 => {
            if raw == 0 {
                "Default".to_string()
            } else {
                ms_text(2.0 * time_ms(raw))
            }
        }
        9 => ms_text(2.0 * time_ms(raw)),
        8 | 10 => format!("{raw}"),
        11 => ms_text(time_ms(raw)),
        12 => if raw != 0 { "RMS".to_string() } else { "Peak".to_string() },
        _ => String::new(),
    }
}

// -------------------------------------------------------------------------------------------------- curve editing

/// A point of a band's curve at its absolute position: x = input 0…1, y =
/// output 0…1, the tension and FL's segment type of the segment ending here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveEditPoint {
    pub x: f64,
    pub y: f32,
    pub tension: f32,
    pub ty: u8,
}

/// FL inserts behind equal times; a point can't pass its neighbours.
pub fn add_curve_point(points: &mut Vec<CurveEditPoint>, x: f64, y: f32, tension: f32, ty: u8) -> i32 {
    if points.len() < 2 {
        return -1;
    }
    let mut x = x.clamp(0.0, 1.0);
    let mut at = 1usize;
    while at < points.len() - 1 && points[at].x <= x {
        at += 1;
    }
    x = points[at - 1].x.max(points[at].x.min(x));
    points.insert(
        at,
        CurveEditPoint { x, y: y.clamp(0.0, 1.0), tension, ty },
    );
    at as i32
}

/// Move a point: y clamps to 0…1; the first point stays at x = 0, the last
/// stays at the end, a middle point can't pass its neighbours.
pub fn move_curve_point(points: &mut Vec<CurveEditPoint>, index: i32, x: f64, y: f32) -> i32 {
    if index < 0 || index as usize >= points.len() {
        return -1;
    }
    let i = index as usize;
    points[i].y = y.clamp(0.0, 1.0);
    if i == 0 {
        points[i].x = 0.0;
    } else if i == points.len() - 1 {
        points[i].x = points[i].x.max(points[i - 1].x);
    } else {
        points[i].x = points[i - 1].x.max(points[i + 1].x.min(x));
    }
    index
}

/// FL: "The first point of the envelope can't be removed."; the last one
/// holds the curve's end.
pub fn remove_curve_point(points: &mut Vec<CurveEditPoint>, index: i32) -> bool {
    if index <= 0 || index as usize >= points.len().saturating_sub(1) {
        return false;
    }
    points.remove(index as usize);
    true
}

/// The curve's axes as levels: 0.5 = 0 dBFS, 1 = +9.5 dB
/// (level = (3^(2v) − 1) / 2); "-inf" at 0.
pub fn curve_level_text(v: f64) -> String {
    let level = (3f64.powf(2.0 * v.max(0.0)) - 1.0) * 0.5;
    if level <= 1.0e-6 {
        return "-inf dB".to_string();
    }
    let db = 20.0 * level.log10();
    format!("{:+.1} dB", if db.abs() < 0.05 { 0.0 } else { db })
}

/// The band selected in FL's editor when the state was saved (UI block
/// +0x1E0), 0…3; 3 (Master) when unreadable.
pub fn selected_band(slot_state: &[u8]) -> i32 {
    let Some(blob) = unpack(slot_state) else {
        return 3;
    };
    if blob.state.len() < 0x1e4 {
        return 3;
    }
    let b = i32_at(&blob.state, 0x1e0);
    if (0..=3).contains(&b) {
        b
    } else {
        3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(mix: i32, state: Vec<u8>) -> Vec<u8> {
        pack(&Blob { build: MaximusBuild::Shared, mix, state })
    }

    fn state_with(params: &[(usize, i32)], len: usize) -> Vec<u8> {
        let mut s = vec![0u8; len];
        for &(i, v) in params {
            s[4 + 4 * i..8 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        s
    }

    #[test]
    fn container_round_trip_and_refusals() {
        let b = Blob { build: MaximusBuild::Soundgoodizer, mix: 600, state: vec![1, 2, 3] };
        let packed = pack(&b);
        assert_eq!(&packed[0..4], b"LXMX");
        assert_eq!(packed[4], 1);
        assert_eq!(packed[5], 1);
        assert_eq!(unpack(&packed), Some(b));
        assert_eq!(unpack(&packed[..9]), None);
        let mut bad = packed.clone();
        bad[4] = 2;
        assert_eq!(unpack(&bad), None);
        bad = packed.clone();
        bad[5] = 2;
        assert_eq!(unpack(&bad), None);
        bad = packed.clone();
        bad[0] = b'Z';
        assert_eq!(unpack(&bad), None);
        // Header only: empty state is fine.
        assert_eq!(unpack(&blob(-1, vec![])).unwrap().state.len(), 0);
    }

    #[test]
    fn soundgoodizer_parse() {
        let good = [1i32, 2, 750].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        assert_eq!(parse_soundgoodizer(&good), Some(SoundgoodizerState { preset: 2, amount: 750 }));
        assert_eq!(soundgoodizer_preset_file(2), "c.dat");
        assert_eq!(soundgoodizer_preset_file(9), "a.dat");
        assert_eq!(soundgoodizer_preset_file(-1), "a.dat");
        let v0 = [0i32, 0, 0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        assert_eq!(parse_soundgoodizer(&v0), None);
        let p4 = [1i32, 4, 0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        assert_eq!(parse_soundgoodizer(&p4), None);
        assert_eq!(parse_soundgoodizer(&good[..11]), None);
    }

    #[test]
    fn state_params_table() {
        let t = state_params();
        assert_eq!(t.len(), 59);
        assert_eq!(t[0].name, "Low band frequency");
        assert_eq!((t[0].minimum, t[0].maximum, t[0].default_value), (0, 65536, 19800));
        assert_eq!((t[5].minimum, t[5].maximum, t[5].default_value), (0, 1000, 1000));
        assert_eq!(t[6].name, "Low cut");
        assert_eq!(t[7].name, "Low mode");
        assert_eq!(t[19].name, "Low envelope mode");
        assert_eq!(t[20].name, "Mid mode");
        assert_eq!(t[58].name, "Master envelope mode");
        assert_eq!((t[58].minimum, t[58].maximum, t[58].default_value), (0, 1, 0));
        assert_eq!(state_param_index("Master envelope mode"), 58);
        assert_eq!(state_param_index("LMH mix"), 5);
        assert_eq!(state_param_index("no such parameter"), -1);
    }

    #[test]
    fn state_param_access_and_clamped_write() {
        let state = state_with(&[(0, 19800), (5, 777)], 4 + 4 * 59);
        let slot = blob(-1, state.clone());
        assert_eq!(state_param(&slot, 0), Some(19800));
        assert_eq!(state_param(&slot, 5), Some(777)); // state's own when mix = -1
        let slot_mix = blob(123, state.clone());
        assert_eq!(state_param(&slot_mix, 5), Some(123)); // container mix wins
        assert_eq!(state_param(&slot, 59), None);
        assert_eq!(state_param(&slot, -1), None);
        assert_eq!(state_param(&slot[..20], 30), None);

        // Write clamps to the parameter range and (index 5, mix set) updates mix.
        let out = with_state_param(&slot_mix, 5, 99999);
        let back = unpack(&out).unwrap();
        assert_eq!(back.mix, 1000);
        assert_eq!(state_param(&out, 5), Some(1000));
        let out = with_state_param(&slot, 0, -5);
        assert_eq!(state_param(&out, 0), Some(0));
        // Invalid inputs return the slot unchanged.
        assert_eq!(with_state_param(&slot, 59, 1), slot);
        assert_eq!(with_state_param(b"junk", 0, 1), b"junk".to_vec());
    }

    #[test]
    fn state_param_texts() {
        assert_eq!(state_param_text(0, 0), "30 Hz");
        assert_eq!(state_param_text(2, 65536), "16000 Hz");
        assert_eq!(state_param_text(1, 1), "24 dB/oct");
        assert_eq!(state_param_text(3, 0), "12 dB/oct");
        assert_eq!(state_param_text(5, 1000), "100.0%");
        assert_eq!(state_param_text(6, -1), "Off");
        assert_eq!(state_param_text(6, 0), "5.0 Hz");
        // Band controls (index 7 = Low mode).
        assert_eq!(state_param_text(7, 0), "On");
        assert_eq!(state_param_text(7, 5), "Off"); // clamped to modes[3]
        assert_eq!(state_param_text(8, 1000), "+0.0 dB"); // pre gain, L7 law at 1000
        assert_eq!(state_param_text(10, -1000), "-100%"); // j=3 stereo separation
        assert_eq!(state_param_text(13, 0), "Default"); // attack, band < 3
        assert_eq!(state_param_text(52, 0), "0.00 ms"); // Master attack (band 3): no "Default"
        assert_eq!(state_param_text(19, 1), "RMS"); // Low envelope mode = 7 + 12
        assert_eq!(state_param_text(19, 0), "Peak");
        assert_eq!(state_param_text(59, 0), "");
        assert_eq!(state_param_text(-1, 0), "");
    }

    #[test]
    fn curve_edit_gestures() {
        // Maximus168xTests.inc: move can't pass neighbours, ends stay put.
        let mut pts = vec![
            CurveEditPoint { x: 0.0, y: 0.0, tension: 0.0, ty: 0 },
            CurveEditPoint { x: 0.5, y: 0.5, tension: 0.0, ty: 0 },
            CurveEditPoint { x: 0.75, y: 0.6, tension: 0.0, ty: 0 },
            CurveEditPoint { x: 1.0, y: 1.0, tension: 0.0, ty: 0 },
        ];
        assert_eq!(move_curve_point(&mut pts, 1, 0.9, 0.4), 1);
        assert_eq!(pts[1].x, 0.75); // clamped by the next neighbour
        assert_eq!(pts[1].y, 0.4);
        move_curve_point(&mut pts, 0, 0.3, 0.1);
        assert_eq!((pts[0].x, pts[0].y), (0.0, 0.1));
        move_curve_point(&mut pts, 3, 0.2, 0.7);
        assert_eq!((pts[3].x, pts[3].y), (1.0, 0.7)); // last stays at the end
        assert_eq!(move_curve_point(&mut pts, 9, 0.5, 0.5), -1);
        assert!(!remove_curve_point(&mut pts, 0));
        assert!(!remove_curve_point(&mut pts, 3));
        assert!(remove_curve_point(&mut pts, 1));
        assert_eq!(pts.len(), 3);

        let mut pts = vec![
            CurveEditPoint { x: 0.0, y: 0.0, tension: 0.0, ty: 0 },
            CurveEditPoint { x: 1.0, y: 1.0, tension: 0.0, ty: 0 },
        ];
        assert_eq!(add_curve_point(&mut pts, 0.25, 0.45, 0.0, 0), 1);
        assert_eq!(pts[1].y, 0.45);
        let mut one = vec![pts[0]];
        assert_eq!(add_curve_point(&mut one, 0.5, 0.5, 0.0, 0), -1);
    }

    #[test]
    fn curve_level_and_selected_band() {
        assert_eq!(curve_level_text(0.5), "+0.0 dB");
        assert_eq!(curve_level_text(0.0), "-inf dB");
        assert_eq!(curve_level_text(1.0), "+12.0 dB");
        assert_eq!(curve_level_text(-2.0), "-inf dB");
        assert_eq!(selected_band(&blob(-1, vec![0u8; 0x100])), 3);
        let mut state = vec![0u8; 0x1e4];
        state[0x1e0..0x1e4].copy_from_slice(&1i32.to_le_bytes());
        assert_eq!(selected_band(&blob(-1, state.clone())), 1);
        state[0x1e0..0x1e4].copy_from_slice(&9i32.to_le_bytes());
        assert_eq!(selected_band(&blob(-1, state)), 3);
        assert_eq!(selected_band(b"junkjunkjunk"), 3);
    }
}
