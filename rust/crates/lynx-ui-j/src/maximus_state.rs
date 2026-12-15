//! Maximus' FL state layout and parameter table, from `src/core/MaximusFx.cpp` and `src/core/HarmlessFx.cpp`.
//!
//! Boundary: `MaximusFx` is still not in `lynx-dsp` (checked), so the layout lives here as data. When it lands,
//! this module moves there. The slot state is LYNX's packed blob: "LXM X", version 1, build byte, mix `i32`, then
//! FL's own Maximus state.
//!
//! Envelope layout (FL's state): a header whose low 16 bits (or whole value) are the version, a fixed block, then
//! eight envelope maps. Each map is 12 bytes (kind, version, point count at +8), 24 bytes per point
//! (`f64 dx`, `f64 y`, `f32 tension`, `u8 type`, 2 bytes, `i8 direction`) and a 20-byte trailer.

use crate::curve_editor::CurvePoint;

pub const MAGIC: [u8; 4] = [b'L', b'X', b'M', b'X'];
pub const HEADER_SIZE: usize = 4 + 1 + 1 + 4;
pub const STATE_PARAM_COUNT: i32 = 59;

fn i32_at(d: &[u8], at: usize) -> i32 {
    if at + 4 <= d.len() {
        i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
    } else {
        0
    }
}

fn f64_at(d: &[u8], at: usize) -> f64 {
    f64::from_le_bytes(d[at..at + 8].try_into().unwrap())
}

fn f32_at(d: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}

/// FL's Maximus state with LYNX's build / mix header.
#[derive(Clone, Debug, PartialEq)]
pub struct Blob {
    /// 1: Soundgoodizer's build.
    pub build: u8,
    pub mix: i32,
    pub state: Vec<u8>,
}

pub fn pack(blob: &Blob) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_SIZE + blob.state.len());
    out.extend_from_slice(&MAGIC);
    out.push(1);
    out.push(if blob.build == 1 { 1 } else { 0 });
    out.extend_from_slice(&blob.mix.to_le_bytes());
    out.extend_from_slice(&blob.state);
    out
}

pub fn unpack(bytes: &[u8]) -> Option<Blob> {
    if bytes.len() < HEADER_SIZE || bytes[..4] != MAGIC || bytes[4] != 1 || bytes[5] > 1 {
        return None;
    }
    Some(Blob { build: bytes[5], mix: i32_at(bytes, 6), state: bytes[HEADER_SIZE..].to_vec() })
}

/// Where envelope `envelope` (0…7) starts (its map header) and ends (after its trailer).
pub fn envelope_span(d: &[u8], envelope: i32) -> Option<(usize, usize)> {
    if !(0..=7).contains(&envelope) || d.len() < 0x1fe + 12 {
        return None;
    }
    let header = i32_at(d, 0) as u32;
    let version = if header > 0xFFFF { (header >> 16) as i32 } else { header as i32 };
    if version < 3 {
        return None;
    }
    let block = match version {
        v if v >= 7 => 0x1fa,
        6 => 0x1f9,
        5 => 0x1f5,
        4 => 0x1f1,
        _ => 0x1ee,
    };
    let mut pos = 4 + block;
    if version >= 14 {
        pos += 9 + 20;
    }
    if version >= 15 {
        pos += 4;
    }
    let mut start = pos;
    for _ in 0..=envelope {
        start = pos;
        let n = i32_at(d, pos + 8);
        if n < 1 || n > 4096 || pos + 12 + 24 * n as usize + 20 > d.len() {
            return None;
        }
        pos += 12 + 24 * n as usize + 20;
    }
    Some((start, pos))
}

/// One stored point: a relative x, the level, the tension and FL's segment type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaximusCurvePoint {
    pub dx: f64,
    pub y: f32,
    pub tension: f32,
    pub mode: i32,
}

pub fn maximus_curve(d: &[u8], envelope: i32) -> Vec<MaximusCurvePoint> {
    let Some((start, _)) = envelope_span(d, envelope) else {
        return Vec::new();
    };
    let n = i32_at(d, start + 8);
    let mut out = Vec::new();
    for k in 0..n.max(0) as usize {
        let at = start + 12 + 24 * k;
        let mut dx = f64_at(d, at);
        if !dx.is_finite() || dx < 0.0 {
            dx = 0.0;
        }
        let y = f64_at(d, at + 8);
        let mut tension = f32_at(d, at + 16);
        if !tension.is_finite() {
            tension = 0.0;
        }
        out.push(MaximusCurvePoint { dx, y: if y.is_finite() { y as f32 } else { 0.0 }, tension, mode: d[at + 20] as i32 });
    }
    out
}

/// The state with envelope `envelope`'s curve replaced. Points read and given back unchanged keep their stored
/// record bit for bit.
pub fn with_maximus_curve(d: &[u8], envelope: i32, points: &[MaximusCurvePoint]) -> Vec<u8> {
    let Some((start, _)) = envelope_span(d, envelope) else {
        return d.to_vec();
    };
    if points.is_empty() || points.len() > 4096 {
        return d.to_vec();
    }
    let n = i32_at(d, start + 8).max(0) as usize;
    let mut out = d[..start + 8].to_vec();
    out.extend_from_slice(&(points.len() as i32).to_le_bytes());
    let mut next = 0usize;
    let unchanged = |p: &MaximusCurvePoint, next: &mut usize| -> Option<usize> {
        for j in *next..n {
            let rec = start + 12 + 24 * j;
            let dx = f64_at(d, rec);
            let y = f64_at(d, rec + 8);
            let tension = f32_at(d, rec + 16);
            if dx == p.dx && y as f32 == p.y && tension == p.tension && d[rec + 20] as i32 == p.mode {
                *next = j + 1;
                return Some(rec);
            }
        }
        None
    };
    for (k, p) in points.iter().enumerate() {
        if let Some(rec) = unchanged(p, &mut next) {
            out.extend_from_slice(&d[rec..rec + 24]);
            continue;
        }
        out.extend_from_slice(&p.dx.to_le_bytes());
        out.extend_from_slice(&(p.y as f64).to_le_bytes());
        out.extend_from_slice(&p.tension.to_le_bytes());
        out.push(p.mode as u8);
        out.push(0);
        out.push(0);
        // FL's direction cache: 2 = straight (types 0 / 7 without tension), else the tension's sign
        let mut dir: u8 = if p.tension == 0.0 { 0 } else if p.tension < 0.0 { 0xff } else { 1 };
        if k > 0 && (p.mode == 0 || p.mode == 7) && p.tension == 0.0 {
            dir = 2;
        }
        out.push(dir);
    }
    let trailer = start + 12 + 24 * n;
    out.extend_from_slice(&d[trailer..]);
    out
}

/// Band `band`'s curve for the editor: absolute x, cumulative from the stored Δx.
pub fn curve_for_editing(slot_state: &[u8], band: i32) -> Vec<CurvePoint> {
    let Some(blob) = unpack(slot_state) else {
        return Vec::new();
    };
    if !(0..=3).contains(&band) {
        return Vec::new();
    }
    let mut x = 0.0;
    maximus_curve(&blob.state, 2 * band)
        .into_iter()
        .map(|p| {
            x += p.dx;
            CurvePoint { x, y: p.y, tension: p.tension, mode: p.mode }
        })
        .collect()
}

/// The slot state with band `band`'s curve replaced (FL's layout).
pub fn with_curve(slot_state: &[u8], band: i32, points: &[CurvePoint]) -> Vec<u8> {
    let Some(blob) = unpack(slot_state) else {
        return slot_state.to_vec();
    };
    if !(0..=3).contains(&band) || points.is_empty() {
        return slot_state.to_vec();
    }
    let old = maximus_curve(&blob.state, 2 * band);
    let mut old_x = Vec::with_capacity(old.len());
    let mut x = 0.0;
    for p in &old {
        x += p.dx;
        old_x.push(x);
    }
    let mut pts = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        let prev = if i == 0 { 0.0 } else { points[i - 1].x };
        let mut dx = (p.x - prev).max(0.0);
        // a segment whose two ends did not move keeps its stored Δx (no rounding drift on write → read → write)
        if i < old.len() && p.x == old_x[i] && (i == 0 || points[i - 1].x == old_x[i - 1]) {
            dx = old[i].dx;
        }
        pts.push(MaximusCurvePoint {
            dx,
            y: p.y.clamp(0.0, 1.0),
            tension: p.tension.clamp(-1.0, 1.0),
            mode: p.mode,
        });
    }
    let state = with_maximus_curve(&blob.state, 2 * band, &pts);
    pack(&Blob { build: blob.build, mix: blob.mix, state })
}

/// The drawn compression curve of band 0…3 (cumulative x, y; both 0…1).
pub fn curve_points(slot_state: &[u8], band: i32) -> Vec<(f32, f32)> {
    let Some(blob) = unpack(slot_state) else {
        return Vec::new();
    };
    if !(0..=3).contains(&band) {
        return Vec::new();
    }
    let mut x = 0.0;
    maximus_curve(&blob.state, 2 * band)
        .into_iter()
        .map(|p| {
            x += p.dx;
            (x.min(1.0) as f32, p.y.clamp(0.0, 1.0))
        })
        .collect()
}

/// One parameter of FL's Maximus state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateParam {
    pub name: &'static str,
    pub minimum: i32,
    pub maximum: i32,
    pub default: i32,
}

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
const RANGES: [[i32; 3]; 13] = [
    [0, 3, 0],
    [0, 2000, 1000],
    [0, 2000, 1000],
    [-1000, 1000, 0],
    [-1000, 1000, 0],
    [0, 2000, 1000],
    [0, 10000, 1115],
    [0, 10000, 0],
    [1, 8, 2],
    [0, 10000, 5000],
    [1, 8, 3],
    [0, 10000, 2882],
    [0, 1, 0],
];

/// FL's parameter table, in state order: 7 global parameters, then 4 bands × 13 controls.
pub fn state_params() -> &'static [StateParam] {
    static TABLE: std::sync::OnceLock<Vec<StateParam>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = vec![
            StateParam { name: "Low band frequency", minimum: 0, maximum: 65536, default: 19800 },
            StateParam { name: "Low band slope", minimum: 0, maximum: 1, default: 1 },
            StateParam { name: "High band frequency", minimum: 0, maximum: 65536, default: 48065 },
            StateParam { name: "High band slope", minimum: 0, maximum: 1, default: 1 },
            StateParam { name: "LMH lookahead delay", minimum: 0, maximum: 10000, default: 1115 },
            StateParam { name: "LMH mix", minimum: 0, maximum: 1000, default: 1000 },
            StateParam { name: "Low cut", minimum: -1, maximum: 65536, default: 32768 },
        ];
        // The names are FL's composed "<band> <control>"; they leak once per process, as the C++ table does.
        for b in 0..4 {
            for j in 0..13 {
                let name: &'static str = Box::leak(format!("{} {}", BANDS[b], CONTROLS[j]).into_boxed_str());
                let r = RANGES[j];
                t.push(StateParam { name, minimum: r[0], maximum: r[1], default: r[2] });
            }
        }
        t
    })
}

pub fn state_param_index(name: &str) -> i32 {
    state_params().iter().position(|p| p.name == name).map(|i| i as i32).unwrap_or(-1)
}

/// A raw parameter of the state (parameter 5 is the mix when the header has one).
pub fn state_param(slot_state: &[u8], index: i32) -> Option<i32> {
    let blob = unpack(slot_state)?;
    if !(0..STATE_PARAM_COUNT).contains(&index) || blob.state.len() < 4 + 4 * (index as usize + 1) {
        return None;
    }
    if index == 5 && blob.mix >= 0 {
        return Some(blob.mix);
    }
    Some(i32_at(&blob.state, 4 + 4 * index as usize))
}

/// The state with one parameter replaced (clamped to its range).
pub fn with_state_param(slot_state: &[u8], index: i32, raw: i32) -> Vec<u8> {
    let Some(mut blob) = unpack(slot_state) else {
        return slot_state.to_vec();
    };
    if !(0..STATE_PARAM_COUNT).contains(&index) {
        return slot_state.to_vec();
    }
    let p = state_params()[index as usize];
    let raw = raw.clamp(p.minimum, p.maximum);
    let at = 4 + 4 * index as usize;
    if at + 4 <= blob.state.len() {
        blob.state[at..at + 4].copy_from_slice(&raw.to_le_bytes());
    }
    if index == 5 && blob.mix >= 0 {
        blob.mix = raw;
    }
    pack(&blob)
}

// time law T(v) = 2·(501^(v/10000) − 1) ms
fn time_ms(v: i32) -> f64 {
    2.0 * (501.0f64.powf(v as f64 / 10000.0) - 1.0)
}

// L7 gain law (7^x − 1)/6, x = v/1000
fn gain_text(v: i32) -> String {
    let g = (7.0f64.powf(v as f64 / 1000.0) - 1.0) / 6.0;
    if g <= 0.0 {
        return "-inf dB".into();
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

/// A parameter's value as FL's editor shows it.
pub fn state_param_text(index: i32, raw: i32) -> String {
    match index {
        0 | 2 => return format!("{} Hz", (30.0 * 533.33f64.powf(raw as f64 / 65536.0)).round() as i64),
        1 | 3 => return if raw != 0 { "24 dB/oct".into() } else { "12 dB/oct".into() },
        4 => return ms_text(time_ms(raw)),
        5 => return format!("{:.1}%", raw as f64 / 10.0),
        6 => {
            return if raw < 0 { "Off".into() } else { format!("{:.1} Hz", 5.0 * 16.0f64.powf(raw as f64 / 65536.0)) };
        }
        _ => {}
    }
    if !(7..STATE_PARAM_COUNT).contains(&index) {
        return String::new();
    }
    let band = (index - 7) / 13;
    let j = (index - 7) % 13;
    match j {
        0 => ["On", "Compression off", "Muted", "Off"][raw.clamp(0, 3) as usize].into(),
        1 | 2 | 5 => gain_text(raw),
        3 => format!("{:+.0}%", raw as f64 / 10.0),
        4 => {
            if raw == 0 {
                "No saturation".into()
            } else {
                format!("{} {:.0}%", if raw < 0 { "Mode A" } else { "Mode B" }, (raw as f64).abs() / 10.0)
            }
        }
        6 => {
            if raw == 0 && band < 3 {
                "Default".into()
            } else {
                ms_text(time_ms(raw))
            }
        }
        7 => {
            if raw == 0 {
                "Default".into()
            } else {
                ms_text(2.0 * time_ms(raw))
            }
        }
        9 => ms_text(2.0 * time_ms(raw)),
        8 | 10 => format!("{raw}"),
        11 => ms_text(time_ms(raw)),
        12 => if raw != 0 { "RMS".into() } else { "Peak".into() },
        _ => String::new(),
    }
}

/// The band FL's editor had selected when the state was saved (UI block +0x1E0), 0…3.
pub fn selected_band(slot_state: &[u8]) -> i32 {
    let Some(blob) = unpack(slot_state) else {
        return 3;
    };
    if blob.state.len() < 0x1e4 {
        return 3;
    }
    let b = i32_at(&blob.state, 0x1e0);
    if (0..=3).contains(&b) { b } else { 3 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A version 3 Maximus state with 8 envelopes of `n` points each and room for the UI block.
    fn state(n: usize) -> Vec<u8> {
        let mut d = vec![0u8; 4 + 0x1ee];
        d[0..4].copy_from_slice(&3u32.to_le_bytes());
        for _ in 0..8 {
            let mut map = vec![0u8; 12];
            map[8..12].copy_from_slice(&(n as i32).to_le_bytes());
            d.extend_from_slice(&map);
            for k in 0..n {
                let dx: f64 = if k == 0 { 0.0 } else { 0.5 };
                let y = k as f64 / (n - 1).max(1) as f64;
                d.extend_from_slice(&dx.to_le_bytes());
                d.extend_from_slice(&y.to_le_bytes());
                d.extend_from_slice(&0.0f32.to_le_bytes());
                d.push(0);
                d.extend_from_slice(&[0, 0, 2]);
            }
            d.extend_from_slice(&[0u8; 20]);
        }
        d.resize(d.len().max(0x1e4), 0);
        d
    }

    fn packed(n: usize) -> Vec<u8> {
        pack(&Blob { build: 0, mix: 900, state: state(n) })
    }

    #[test]
    fn headers_and_envelope_spans_reject_bad_states() {
        // pack keeps only Soundgoodizer's build 1; anything else is 0
        let bytes = pack(&Blob { build: 7, mix: 0, state: vec![] });
        assert_eq!(bytes[5], 0);
        assert_eq!(unpack(&bytes).unwrap().build, 0);
        // a short, wrong-magic, wrong-version or future-build header is refused
        assert!(unpack(&[]).is_none());
        assert!(unpack(b"LXM").is_none());
        let mut bad = bytes.clone();
        bad[0] = b'X';
        assert!(unpack(&bad).is_none());
        let mut bad = bytes.clone();
        bad[4] = 2;
        assert!(unpack(&bad).is_none());
        let mut bad = bytes.clone();
        bad[5] = 2;
        assert!(unpack(&bad).is_none());

        let d = state(3);
        assert!(envelope_span(&d, 0).is_some());
        let (start, end) = envelope_span(&d, 0).unwrap();
        assert_eq!(end - start, 12 + 24 * 3 + 20);
        assert_eq!(envelope_span(&d, 7).unwrap().0, end + 6 * (12 + 24 * 3 + 20));
        assert!(envelope_span(&d, -1).is_none() && envelope_span(&d, 8).is_none());
        // an old state (version < 3), no points, too many points, or a truncated map
        let mut old = d.clone();
        old[0..4].copy_from_slice(&2u32.to_le_bytes());
        assert!(envelope_span(&old, 0).is_none());
        assert!(envelope_span(&state(0), 0).is_none());
        let mut many = d.clone();
        many[4 + 0x1ee + 8..4 + 0x1ee + 12].copy_from_slice(&4097i32.to_le_bytes());
        assert!(envelope_span(&many, 0).is_none());
        assert!(envelope_span(&d[..100], 0).is_none());
    }

    #[test]
    fn curve_reads_and_writes_sanitise_and_refuse_bad_input() {
        let mut d = state(3);
        assert!(maximus_curve(&d, -1).is_empty() && maximus_curve(&d, 8).is_empty());
        // a stored point with a negative Δx, a NaN level and an infinite tension reads back clean
        let (start, _) = envelope_span(&d, 0).unwrap();
        let rec = start + 12;
        d[rec..rec + 8].copy_from_slice(&(-1.5f64).to_le_bytes());
        d[rec + 8..rec + 16].copy_from_slice(&f64::NAN.to_le_bytes());
        d[rec + 16..rec + 20].copy_from_slice(&f32::INFINITY.to_le_bytes());
        assert_eq!(maximus_curve(&d, 0)[0], MaximusCurvePoint { dx: 0.0, y: 0.0, tension: 0.0, mode: 0 });
        // nothing to write: the state is returned as it was
        assert_eq!(with_maximus_curve(&d, 0, &[]), d);
        assert_eq!(with_maximus_curve(&d, -1, &[MaximusCurvePoint { dx: 0.0, y: 0.5, tension: 0.0, mode: 0 }]), d);
        let too_many = vec![MaximusCurvePoint { dx: 0.0, y: 0.0, tension: 0.0, mode: 0 }; 4097];
        assert_eq!(with_maximus_curve(&d, 0, &too_many), d);
    }

    #[test]
    fn parameter_table_limits_mix_and_texts() {
        assert_eq!(state_param_index("Low band frequency"), 0);
        assert_eq!(state_param_index("Master mode"), 46);
        assert_eq!(state_param_index("nope"), -1);
        // out-of-range indexes and short states have no value
        let slot = packed(3);
        assert_eq!(state_param(&slot, -1), None);
        assert_eq!(state_param(&slot, STATE_PARAM_COUNT), None);
        assert_eq!(state_param(&slot[..HEADER_SIZE + 8], 2), None);
        // parameter 5 is the header's mix when it carries one
        assert_eq!(state_param(&slot, 5), Some(900));
        let mut no_mix = unpack(&slot).unwrap();
        no_mix.mix = -1;
        no_mix.state[4 + 4 * 5..4 + 4 * 6].copy_from_slice(&1234i32.to_le_bytes());
        let no_mix = pack(&no_mix);
        assert_eq!(state_param(&no_mix, 5), Some(1234));
        // writes clamp to the table's range, and parameter 5 writes the mix too
        let clamped = with_state_param(&slot, 0, 999_999);
        assert_eq!(state_param(&clamped, 0), Some(65536));
        // parameter 5 is capped by the LMH mix range, and writes the mix too
        let mixed = with_state_param(&slot, 5, 1234);
        assert_eq!(unpack(&mixed).unwrap().mix, 1000);
        assert_eq!(state_param(&mixed, 5), Some(1000));
        assert_eq!(with_state_param(&slot, -1, 0), slot);
        // the value texts
        assert_eq!(state_param_text(-1, 0), "");
        assert_eq!(state_param_text(STATE_PARAM_COUNT, 0), "");
        assert_eq!(state_param_text(0, 0), "30 Hz");
        assert_eq!(state_param_text(1, 0), "12 dB/oct");
        assert_eq!(state_param_text(1, 1), "24 dB/oct");
        assert_eq!(state_param_text(4, 1115), "2.00 ms");
        assert_eq!(state_param_text(5, 1000), "100.0%");
        assert_eq!(state_param_text(6, -1), "Off");
        assert_eq!(state_param_text(6, 0), "5.0 Hz");
        assert_eq!(state_param_text(7, 0), "On");
        assert_eq!(state_param_text(8, 0), "-inf dB");
        assert_eq!(state_param_text(10, 0), "+0%");
        assert_eq!(state_param_text(11, 0), "No saturation");
        assert_eq!(state_param_text(11, 100), "Mode B 10%");
        assert_eq!(state_param_text(11, -100), "Mode A 10%");
        assert_eq!(state_param_text(13, 0), "Default"); // attack, a non-master band
        assert_eq!(state_param_text(13 + 39, 0), "0.00 ms"); // the master band's attack has no default text
        assert_eq!(state_param_text(14, 0), "Default");
        assert_eq!(state_param_text(14, 1115), "4.00 ms");
        assert_eq!(state_param_text(15, 2), "2");
        assert_eq!(state_param_text(16, 0), "0.00 ms");
        assert_eq!(state_param_text(17, 3), "3");
        assert_eq!(state_param_text(18, 0), "0.00 ms");
        assert_eq!(state_param_text(19, 0), "Peak");
        assert_eq!(state_param_text(19, 1), "RMS");
    }

    #[test]
    fn the_header_round_trips() {
        let blob = Blob { build: 1, mix: -3, state: vec![1, 2, 3] };
        let bytes = pack(&blob);
        assert_eq!(bytes.len(), HEADER_SIZE + 3);
        assert_eq!(unpack(&bytes), Some(blob));
        assert!(unpack(b"nope").is_none());
        let mut bad = bytes.clone();
        bad[4] = 2;
        assert!(unpack(&bad).is_none());
        let mut bad = bytes.clone();
        bad[5] = 2;
        assert!(unpack(&bad).is_none());
    }

    #[test]
    fn envelopes_are_read_and_written_bit_for_bit() {
        let slot = packed(3);
        let blob = unpack(&slot).unwrap();
        let (start, end) = envelope_span(&blob.state, 0).unwrap();
        assert_eq!(start, 4 + 0x1ee);
        assert_eq!(end - start, 12 + 24 * 3 + 20);
        let c = maximus_curve(&blob.state, 0);
        assert_eq!(c.len(), 3);
        assert_eq!(c[1].dx, 0.5);
        assert_eq!(c[2].y, 1.0);
        // unchanged: the same bytes
        assert_eq!(with_maximus_curve(&blob.state, 0, &c), blob.state);
        // the other envelopes are untouched
        let mut changed = c.clone();
        changed[1].y = 0.25;
        let edited = with_maximus_curve(&blob.state, 0, &changed);
        assert_eq!(maximus_curve(&edited, 1), maximus_curve(&blob.state, 1));
        assert_eq!(maximus_curve(&edited, 0)[1].y, 0.25);
        // out of range / empty do nothing
        assert_eq!(with_maximus_curve(&blob.state, 8, &c), blob.state);
        assert_eq!(with_maximus_curve(&blob.state, 0, &[]), blob.state);
        assert!(maximus_curve(&blob.state, 8).is_empty());
    }

    #[test]
    fn the_editor_curve_is_cumulative_and_writes_back() {
        let slot = packed(3);
        let c = curve_for_editing(&slot, 3);
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].x, 0.0);
        assert_eq!(c[1].x, 0.5);
        assert_eq!(c[2].x, 1.0);
        assert_eq!(with_curve(&slot, 3, &c), slot); // write → read → write is bit-identical
        let mut edited = c.clone();
        edited[1].y = 0.4;
        edited[1].tension = 0.3;
        let state = with_curve(&slot, 3, &edited);
        assert_ne!(state, slot);
        let back = curve_for_editing(&state, 3);
        assert_eq!(back[1].y, 0.4);
        assert_eq!(back[1].tension, 0.3);
        assert_eq!(back[2].x, 1.0);
        assert_eq!(curve_for_editing(&state, 0).len(), 3); // the other bands' curves untouched
        let pts = curve_points(&state, 3);
        assert_eq!(pts.len(), 3);
        assert_eq!(pts[2], (1.0, 1.0));
        // a bad band does nothing
        assert_eq!(with_curve(&slot, 9, &c), slot);
        assert!(curve_for_editing(&slot, -1).is_empty());
    }

    #[test]
    fn the_parameter_table_is_fls() {
        let t = state_params();
        assert_eq!(t.len(), STATE_PARAM_COUNT as usize);
        assert_eq!(t[0], StateParam { name: "Low band frequency", minimum: 0, maximum: 65536, default: 19800 });
        assert_eq!(t[6].name, "Low cut");
        assert_eq!(t[7].name, "Low mode");
        assert_eq!(t[7 + 12].name, "Low envelope mode");
        assert_eq!(t[7 + 13].name, "Mid mode");
        assert_eq!(t[58].name, "Master envelope mode");
        assert_eq!(t[58].default, 0);
        assert_eq!(state_param_index("Master sustain"), 7 + 3 * 13 + 11);
        assert_eq!(state_param_index("nope"), -1);
    }

    #[test]
    fn parameters_read_and_write_in_the_state() {
        let slot = packed(3);
        assert_eq!(state_param(&slot, 0), Some(0));
        assert_eq!(state_param(&slot, 5), Some(900)); // the header's mix
        let edited = with_state_param(&slot, 0, 19800);
        assert_eq!(state_param(&edited, 0), Some(19800));
        let edited = with_state_param(&edited, 5, 800);
        assert_eq!(state_param(&edited, 5), Some(800));
        assert_eq!(unpack(&edited).unwrap().mix, 800);
        // clamped to the table's range
        assert_eq!(state_param(&with_state_param(&slot, 7, 99), 7), Some(3));
        assert_eq!(state_param(&with_state_param(&slot, 6, -99), 6), Some(-1));
        assert_eq!(state_param(&slot, 59), None);
        assert_eq!(with_state_param(&slot, 59, 1), slot);
    }

    #[test]
    fn parameter_texts() {
        assert_eq!(state_param_text(0, 0), "30 Hz");
        assert_eq!(state_param_text(1, 1), "24 dB/oct");
        assert_eq!(state_param_text(1, 0), "12 dB/oct");
        assert_eq!(state_param_text(4, 0), "0.00 ms");
        assert_eq!(state_param_text(5, 555), "55.5%");
        assert_eq!(state_param_text(6, -1), "Off");
        assert_eq!(state_param_text(7, 2), "Muted");
        assert_eq!(state_param_text(7 + 1, 1000), "+0.0 dB");
        assert_eq!(state_param_text(7 + 1, 0), "-inf dB");
        assert_eq!(state_param_text(7 + 3, 100), "+10%");
        assert_eq!(state_param_text(7 + 4, 0), "No saturation");
        assert_eq!(state_param_text(7 + 4, -100), "Mode A 10%");
        assert_eq!(state_param_text(7 + 4, 100), "Mode B 10%");
        assert_eq!(state_param_text(7 + 6, 0), "Default");
        assert_eq!(state_param_text(7 + 3 * 13 + 6, 0), "0.00 ms"); // the Master band has no Default
        assert_eq!(state_param_text(7 + 7, 0), "Default");
        assert_eq!(state_param_text(7 + 8, 3), "3");
        assert_eq!(state_param_text(7 + 12, 1), "RMS");
        assert_eq!(state_param_text(7 + 12, 0), "Peak");
        assert_eq!(state_param_text(6, 0), "5.0 Hz");
        assert_eq!(state_param_text(3, 0), "12 dB/oct");
        assert_eq!(state_param_text(59, 0), "");
        assert_eq!(state_param_text(7 + 11, 1000), "1.72 ms"); // sustain: time law
    }

    #[test]
    fn curve_points_and_with_curve_edges() {
        use crate::curve_editor::CurvePoint;
        let slot = packed(3);
        assert!(curve_points(b"nope", 0).is_empty());
        assert!(curve_points(&slot, -1).is_empty());
        assert!(curve_points(&slot, 4).is_empty());
        // the drawn curve clamps cumulative x to 1 and y to 0..1
        let mut blob = unpack(&slot).unwrap();
        let (start, _) = envelope_span(&blob.state, 0).unwrap();
        let rec = start + 12 + 24;
        blob.state[rec..rec + 8].copy_from_slice(&2.0f64.to_le_bytes());
        blob.state[rec + 8..rec + 16].copy_from_slice(&2.0f64.to_le_bytes());
        let wide = pack(&blob);
        assert_eq!(curve_points(&wide, 0), vec![(0.0, 0.0), (1.0, 1.0), (1.0, 1.0)]);

        // nothing to write, or no such slot / band: the state comes back as it was
        assert_eq!(with_curve(&slot, 0, &[]), slot);
        assert_eq!(with_curve(b"nope", 0, &[CurvePoint::new(0.0, 0.0)]), b"nope");
        assert_eq!(with_curve(&slot, 4, &[CurvePoint::new(0.0, 0.0)]), slot);
        // a backwards x never makes a negative Δx; y and tension are clamped, the mode is kept
        let pts = vec![
            CurvePoint { x: 0.0, y: 0.2, tension: 0.0, mode: 0 },
            CurvePoint { x: 0.5, y: 2.0, tension: -2.0, mode: 7 },
            CurvePoint { x: 0.4, y: -1.0, tension: 2.0, mode: 0 },
        ];
        let written = with_curve(&slot, 0, &pts);
        let back = curve_for_editing(&written, 0);
        assert_eq!(back.iter().map(|p| p.x).collect::<Vec<_>>(), vec![0.0, 0.5, 0.5]);
        assert_eq!((back[1].y, back[1].tension, back[1].mode), (1.0, -1.0, 7));
        assert_eq!((back[2].y, back[2].tension), (0.0, 1.0));
    }

    #[test]
    fn the_parameter_table_ranges_are_ordered_and_named_once() {
        let table = state_params();
        let mut names = std::collections::HashSet::new();
        for (i, p) in table.iter().enumerate() {
            assert!(names.insert(p.name), "{} is listed twice", p.name);
            assert!(p.minimum <= p.default && p.default <= p.maximum, "{}", p.name);
            assert!(!state_param_text(i as i32, p.default).is_empty(), "{} has no text at its default", p.name);
        }
        assert_eq!(names.len(), STATE_PARAM_COUNT as usize);
    }

    #[test]
    fn the_selected_band_is_clamped() {
        let mut slot = packed(3);
        assert_eq!(selected_band(&slot), 0); // a zero-filled UI block stores band 0
        let at = HEADER_SIZE + 0x1e0;
        slot[at..at + 4].copy_from_slice(&1i32.to_le_bytes());
        assert_eq!(selected_band(&slot), 1);
        slot[at..at + 4].copy_from_slice(&9i32.to_le_bytes());
        assert_eq!(selected_band(&slot), 3);
        slot[at..at + 4].copy_from_slice(&(-1i32).to_le_bytes());
        assert_eq!(selected_band(&slot), 3);
        assert_eq!(selected_band(&slot[..HEADER_SIZE + 0x1e0]), 3); // no UI block
        assert_eq!(selected_band(b"nope"), 3);
    }
}
