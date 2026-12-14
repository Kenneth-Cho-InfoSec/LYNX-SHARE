//! Wave Traveller: the per-key patch model (curves, mutes, speed, envelopes), the curve → table builder and FL's
//! state / preset formats.
//!
//! Port of `src/core/WaveTraveller.h` / `.cpp`. The voice engine (the `Engine`: voices, interpolation, envelopes)
//! is not ported here yet; see `PORTING.md`. No other crate owns the Wave Traveller model (`lynx-core` and `lynx-dsp`
//! only mention the plugin's name), so it is this crate's.

/// The 120 keys (C0 … B9).
pub const KEY_COUNT: usize = 120;
/// FL's tables hold 1024 values; extra room for curves that round past it.
pub const TABLE_CAPACITY: usize = 4096;

/// A spline point (FL's 60-byte record): position, value, the two Bezier handles (relative), the tension and the type
/// of the segment that starts at this point (1 linear, 2 cosine, 3 Bezier, 4 sine, 5 ease-in cosine, 6 tension, 8 zero;
/// others write nothing). The other bytes are kept as they were for the round trip.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub c1x: f32,
    pub c1y: f32,
    pub c2x: f32,
    pub c2y: f32,
    pub tension: f32,
    pub r#type: i32,
    pub raw: [u8; 60],
}

/// Equality is on the fields plus the record bytes FL does not model; the modelled fields' bytes in `raw` are a
/// cache written on save, so a point made or moved in the editor compares equal to its reloaded self.
impl PartialEq for Point {
    fn eq(&self, o: &Self) -> bool {
        const FIELD_BYTES: [usize; 8] = [8, 12, 0x14, 0x18, 0x20, 0x24, 0x28, 0x30];
        self.x == o.x
            && self.y == o.y
            && self.c1x == o.c1x
            && self.c1y == o.c1y
            && self.c2x == o.c2x
            && self.c2y == o.c2y
            && self.tension == o.tension
            && self.r#type == o.r#type
            && (0..60).all(|i| FIELD_BYTES.iter().any(|&at| i >= at && i < at + 4) || self.raw[i] == o.raw[i])
    }
}

impl Default for Point {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            c1x: -0.042,
            c1y: 0.0,
            c2x: 0.042,
            c2y: 0.0,
            tension: 0.5,
            r#type: 1,
            raw: [0; 60],
        }
    }
}

/// A mute switch: its state from `at` on (true = sound).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mute {
    pub on: bool,
    pub at: f32,
}

impl Default for Mute {
    fn default() -> Self {
        Self { on: true, at: 0.0 }
    }
}

/// One key's patch.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    /// Tempo-based length of the curve, in beats (0.125 … 8).
    pub speed_beats: f32,
    /// Absolute speed factor (0.25 … 4).
    pub abs_speed: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    /// The part of the sample the curve spans.
    pub start: f32,
    pub end: f32,
    /// 0 tempo based, 1 absolute speed.
    pub spline_type: i32,
    /// Preset name (the .spln it came from).
    pub name: String,
    pub mutes: Vec<Mute>,
    pub wave: Vec<Point>,
    pub vol: Vec<Point>,
    /// Built from the curves: values 0 … 1, `wave_n` of them.
    pub wave_table: Vec<f32>,
    pub vol_table: Vec<f32>,
    pub wave_n: i32,
    pub vol_n: i32,
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            speed_beats: 4.0,
            abs_speed: 1.0,
            attack_ms: 1.0,
            release_ms: 1.0,
            start: 0.0,
            end: 1.0,
            spline_type: 0,
            name: String::new(),
            mutes: vec![Mute::default()],
            wave: Vec::new(),
            vol: Vec::new(),
            wave_table: vec![0.0; TABLE_CAPACITY],
            vol_table: vec![0.0; TABLE_CAPACITY],
            wave_n: 0,
            vol_n: 0,
        }
    }
}

impl Patch {
    /// Rebuilds both tables from the curves.
    pub fn rebuild(&mut self) {
        let mut wave_n = 0;
        build_table(&self.wave, &mut self.wave_table, &mut wave_n);
        self.wave_n = wave_n;
        let mut vol_n = 0;
        build_table(&self.vol, &mut self.vol_table, &mut vol_n);
        self.vol_n = vol_n;
    }
}

/// Every key's patch, and the editor's key.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub selected_key: i32,
    /// As FL saved it (may hold %FLStudioFactoryData%).
    pub sample_path: String,
    pub patches: Vec<Patch>,
}

impl Default for State {
    fn default() -> Self {
        default_state()
    }
}

fn f32_at(d: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn i32_at(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn put_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// The table writer's clamp, on the bits (sign set → 0; above 1.0, inf and NaN → 1).
fn clamp01(v: f32) -> f32 {
    let b = v.to_bits();
    if b & 0x8000_0000 != 0 { 0.0 } else if b < 0x3f80_0001 { v } else { 1.0 }
}

fn round_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

fn point_from_record(r: &[u8]) -> Point {
    let mut p = Point::default();
    p.raw.copy_from_slice(&r[..60]);
    p.x = f32_at(r, 8);
    p.y = f32_at(r, 12);
    p.c1x = f32_at(r, 0x14);
    p.c1y = f32_at(r, 0x18);
    p.c2x = f32_at(r, 0x20);
    p.c2y = f32_at(r, 0x24);
    p.tension = f32_at(r, 0x28);
    p.r#type = i32_at(r, 0x30);
    p
}

fn write_record(out: &mut Vec<u8>, p: &Point) {
    let mut r = p.raw;
    let mut put = |at: usize, v: &[u8]| r[at..at + 4].copy_from_slice(&v[..4]);
    put(8, &p.x.to_le_bytes());
    put(12, &p.y.to_le_bytes());
    put(0x14, &p.c1x.to_le_bytes());
    put(0x18, &p.c1y.to_le_bytes());
    put(0x20, &p.c2x.to_le_bytes());
    put(0x24, &p.c2y.to_le_bytes());
    put(0x28, &p.tension.to_le_bytes());
    put(0x30, &p.r#type.to_le_bytes());
    out.extend_from_slice(&r);
}

fn make_point(x: f32, y: f32) -> Point {
    let mut p = Point { x, y, ..Point::default() };
    // FL's default points carry 1 in their last field
    p.raw[0x38..0x3c].copy_from_slice(&1i32.to_le_bytes());
    let mut rec = Vec::new();
    write_record(&mut rec, &p);
    p.raw.copy_from_slice(&rec);
    p
}

// one .spln / state point list: count + 60-byte records
fn read_points(p: &mut usize, end: usize, bytes: &[u8], out: &mut Vec<Point>) -> bool {
    if end - *p < 4 {
        return false;
    }
    let n = i32_at(bytes, *p);
    *p += 4;
    if n < 0 || n > 100000 || (end - *p) < n as usize * 60 {
        return false;
    }
    out.clear();
    for _ in 0..n {
        out.push(point_from_record(&bytes[*p..*p + 60]));
        *p += 60;
    }
    true
}

fn read_mutes(p: &mut usize, end: usize, bytes: &[u8], out: &mut Vec<Mute>) -> bool {
    if end - *p < 4 {
        return false;
    }
    let n = i32_at(bytes, *p);
    *p += 4;
    if n < 0 || n > 100000 || (end - *p) < n as usize * 8 {
        return false;
    }
    out.clear();
    for _ in 0..n {
        out.push(Mute { on: bytes[*p] != 0, at: f32_at(bytes, *p + 4) });
        *p += 8;
    }
    true
}

/// The curve → table builder (FL's FUN_007558c0). Values are clamped to 0 … 1; `n` is the table's length.
pub fn build_table(pts: &[Point], table: &mut [f32], n: &mut i32) {
    struct Writer<'a> {
        w: i32, // the writer's index; every segment starts one back, on the previous segment's last value
        table: &'a mut [f32],
    }
    impl Writer<'_> {
        fn put(&mut self, v: f32) {
            if self.w >= 0 && (self.w as usize) < TABLE_CAPACITY {
                self.table[self.w as usize] = v;
            }
            self.w += 1;
        }
    }
    let mut out = Writer { w: 1, table };
    for k in 0..pts.len().saturating_sub(1) {
        let (p0, p1) = (&pts[k], &pts[k + 1]);
        let cnt = round_even(((p1.x - p0.x) * 1023.0f32) as f64) as i32;
        out.w -= 1;
        let (y0, y1) = (p0.y, p1.y);
        match p0.r#type {
            1 => {
                // linear
                let mut y = y0;
                for _ in 0..cnt {
                    out.put(clamp01(y));
                    y += (y1 - y0) / (cnt - 1) as f32;
                }
            }
            2 => {
                // cosine (half period)
                let d = 3.1415926 / (cnt - 1) as f64;
                let dy = (y1 - y0) as f64 * 0.5;
                let mut ph = 0.0f32;
                let mut y = y0;
                for _ in 0..cnt {
                    out.put(clamp01(y));
                    ph += d as f32;
                    y = (y0 as f64 + dy * ((ph as f64 + 3.1415926).cos() + 1.0)) as f32;
                }
            }
            3 => {
                // cubic Bezier through the handles (×3), 256 points, read back at even steps of x
                let c0x = p0.c2x * 3.0 + p0.x;
                let c0y = p0.c2y * 3.0 + p0.y;
                let c1x = p1.c1x * 3.0 + p1.x;
                let c1y = p1.c1y * 3.0 + p1.y;
                let mut bx = [0.0f32; 256];
                let mut by = [0.0f32; 256];
                let dt = 1.0 / 255.0;
                let mut t = 0.0f64;
                for i in 0..256 {
                    let a = 1.0 - t;
                    let a3 = a * a * a;
                    let t3 = t * t * t;
                    let b1 = t * 3.0 * a * a;
                    let b2 = t * 3.0 * t * a;
                    bx[i] = (a3 * p0.x as f64 + b1 * c0x as f64 + b2 * c1x as f64 + t3 * p1.x as f64) as f32;
                    by[i] = (a3 * p0.y as f64 + b1 * c0y as f64 + b2 * c1y as f64 + t3 * p1.y as f64) as f32;
                    t = (i + 1) as f64 * dt;
                }
                let mut at = 0usize;
                let mut y = y0;
                for i in 0..cnt {
                    out.put(clamp01(y));
                    let fx = ((i + 1) as f32 * (p1.x - p0.x)) / (cnt - 1) as f32 + p0.x;
                    if p1.x < fx || fx.is_nan() {
                        break;
                    }
                    if bx[at] == fx {
                        y = by[at];
                    } else {
                        while at < 255 && bx[at] < fx {
                            at += 1;
                        }
                        if bx[at] == fx || at == 0 {
                            y = by[at];
                        } else {
                            let (i1, i0) = (at, at - 1);
                            let slope = (by[i1] - by[i0]) as f64 / (bx[i1] - bx[i0]) as f64;
                            y = (by[i0] as f64 + (fx - bx[i0]) as f64 * slope) as f32;
                        }
                    }
                }
            }
            4 => {
                // sine quarter
                let d = 1.5707963 / (cnt - 1) as f64;
                let mut ph = 0.0f32;
                let mut y = y0;
                for _ in 0..cnt {
                    out.put(clamp01(y));
                    ph += d as f32;
                    y = (y0 as f64 + (y1 - y0) as f64 * (ph as f64).sin()) as f32;
                }
            }
            5 => {
                // cosine quarter (ease in)
                let d = 1.5707963 / (cnt - 1) as f64;
                let mut ph = 0.0f32;
                let mut y = y0;
                for _ in 0..cnt {
                    out.put(clamp01(y));
                    ph += d as f32;
                    y = (y0 as f64 + (y1 - y0) as f64 * ((ph as f64 + 3.1415926).cos() + 1.0)) as f32;
                }
            }
            6 => {
                // tension (exponential)
                let tn = p0.tension;
                let mut y = y0;
                if tn as f64 == 0.5 {
                    for _ in 0..cnt {
                        out.put(clamp01(y));
                        y += (y1 - y0) / (cnt - 2) as f32;
                    }
                    continue;
                }
                let a = (1.0 - tn * 2.0) / (tn * tn);
                let d = 1.0 / (cnt - 1) as f64;
                let lg = (a + 1.0f32).ln() as f64;
                let mut ph = 0.0f32;
                for _ in 0..cnt {
                    ph += d as f32;
                    out.put(clamp01(y));
                    y = (y0 as f64 + ((y1 - y0) / a) as f64 * (((ph as f64) * lg).exp() - 1.0)) as f32;
                }
            }
            8 => {
                // silence
                for _ in 0..cnt {
                    out.put(0.0);
                }
            }
            _ => {} // 0, 7 and others write nothing (the table loses the shared value)
        }
    }
    *n = (out.w - 1).clamp(0, TABLE_CAPACITY as i32 - 1);
}

/// A new point as FL's editor makes one (linear segment, default handles).
pub fn new_point(x: f32, y: f32) -> Point {
    make_point(x, y)
}

pub fn default_patch() -> Patch {
    let mut p = Patch {
        wave: vec![make_point(0.0, 0.0), make_point(1.0, 1.0)],
        vol: vec![make_point(0.0, 1.0), make_point(1.0, 1.0)],
        ..Patch::default()
    };
    p.rebuild();
    p
}

pub fn default_state() -> State {
    State { selected_key: 60, sample_path: String::new(), patches: vec![default_patch(); KEY_COUNT] }
}

/// FL's 0xD5 state (tagged records 1000 / 2000 / 3000); none when it is not a Wave Traveller state.
pub fn parse_state(bytes: &[u8], state: &mut State) -> Option<()> {
    *state = default_state();
    let end = bytes.len();
    let mut p = 0usize;
    let mut header = false;
    while end - p >= 8 {
        let tag = i32_at(bytes, p);
        let size = i32_at(bytes, p + 4);
        p += 8;
        if tag == 3000 {
            return header.then_some(());
        }
        if tag == 1000 {
            if end - p < 12 {
                return None;
            }
            state.selected_key = i32_at(bytes, p + 4);
            let len = i32_at(bytes, p + 8);
            p += 12;
            if len < 0 || (end - p) < len as usize {
                return None;
            }
            let s = &bytes[p..p + len as usize];
            let nul = s.iter().position(|c| *c == 0).unwrap_or(s.len());
            state.sample_path = String::from_utf8_lossy(&s[..nul]).into_owned();
            p += len as usize;
            header = true;
        } else if tag == 2000 {
            if end - p < 4 + 24 + 4 + 4 {
                return None;
            }
            let key = i32_at(bytes, p);
            if key < 0 || key >= KEY_COUNT as i32 {
                return None;
            }
            let mut patch = Patch {
                speed_beats: f32_at(bytes, p + 4),
                abs_speed: f32_at(bytes, p + 8),
                attack_ms: f32_at(bytes, p + 12),
                release_ms: f32_at(bytes, p + 16),
                start: f32_at(bytes, p + 20),
                end: f32_at(bytes, p + 24),
                spline_type: i32_at(bytes, p + 28),
                ..Patch::default()
            };
            let name_len = i32_at(bytes, p + 32);
            p += 36;
            if name_len < 0 || (end - p) < name_len as usize {
                return None;
            }
            patch.name = String::from_utf8_lossy(&bytes[p..p + name_len as usize]).into_owned();
            p += name_len as usize;
            if !read_mutes(&mut p, end, bytes, &mut patch.mutes)
                || !read_points(&mut p, end, bytes, &mut patch.wave)
                || !read_points(&mut p, end, bytes, &mut patch.vol)
            {
                return None;
            }
            patch.rebuild();
            state.patches[key as usize] = patch;
        } else {
            if size < 0 || (end - p) < size as usize {
                return None;
            }
            p += size as usize;
        }
    }
    header.then_some(())
}

pub fn write_state(state: &State) -> Vec<u8> {
    let mut out = Vec::new();
    let len = state.sample_path.len() as i32;
    put_i32(&mut out, 1000);
    put_i32(&mut out, len + 12);
    put_i32(&mut out, 1000005);
    put_i32(&mut out, state.selected_key);
    put_i32(&mut out, len);
    out.extend_from_slice(state.sample_path.as_bytes());
    for (k, pt) in state.patches.iter().enumerate() {
        let name_len = pt.name.len() as i32;
        put_i32(&mut out, 2000);
        // FL's size field counts 8 bytes per point; readers parse the record, not this size
        put_i32(&mut out, name_len + (pt.wave.len() + pt.vol.len()) as i32 * 8 + pt.mutes.len() as i32 * 8 + 0x30);
        put_i32(&mut out, k as i32);
        for v in [pt.speed_beats, pt.abs_speed, pt.attack_ms, pt.release_ms, pt.start, pt.end] {
            put_f32(&mut out, v);
        }
        put_i32(&mut out, pt.spline_type);
        put_i32(&mut out, name_len);
        out.extend_from_slice(pt.name.as_bytes());
        put_i32(&mut out, pt.mutes.len() as i32);
        for m in &pt.mutes {
            put_i32(&mut out, if m.on { 1 } else { 0 });
            put_f32(&mut out, m.at);
        }
        put_i32(&mut out, pt.wave.len() as i32);
        for q in &pt.wave {
            write_record(&mut out, q);
        }
        put_i32(&mut out, pt.vol.len() as i32);
        for q in &pt.vol {
            write_record(&mut out, q);
        }
    }
    put_i32(&mut out, 3000);
    put_i32(&mut out, 0);
    out
}

/// A .spln preset applied to a patch, as the editor's preset menu does.
pub fn apply_preset(spln: &[u8], patch: &mut Patch) -> bool {
    if spln.len() < 40 || i32_at(spln, 0) != 4000 {
        return false;
    }
    let mut p = 8usize; // tag 4000, then the version word the reader skips
    let end = spln.len();
    let mut out = patch.clone();
    out.spline_type = i32_at(spln, p);
    out.speed_beats = speed_from_knob(f32_at(spln, p + 4), false);
    out.abs_speed = speed_from_knob(f32_at(spln, p + 8), true);
    out.attack_ms = attack_from_knob(f32_at(spln, p + 12));
    out.release_ms = release_from_knob(f32_at(spln, p + 16));
    out.start = f32_at(spln, p + 20);
    out.end = f32_at(spln, p + 24);
    p += 28;
    if !read_points(&mut p, end, spln, &mut out.wave) || !read_points(&mut p, end, spln, &mut out.vol) {
        return false;
    }
    let mut mutes = Vec::new();
    if read_mutes(&mut p, end, spln, &mut mutes) {
        out.mutes = mutes;
    } else {
        out.mutes.clear(); // (FL's writer stores one entry fewer than it counts)
    }
    out.rebuild();
    *patch = out;
    true
}

// --- the editor's knobs (0 … 1) and their values ---

pub fn speed_from_knob(k: f32, absolute: bool) -> f32 {
    if absolute { (k as f64 * 3.75 + 0.25) as f32 } else { (k as f64 * 7.875 + 0.125) as f32 }
}

pub fn knob_from_speed(v: f32, absolute: bool) -> f32 {
    if absolute { ((v as f64 - 0.25) / 3.75) as f32 } else { ((v as f64 - 0.125) / 7.875) as f32 }
}

pub fn attack_from_knob(k: f32) -> f32 {
    k * 499.0 + 1.0
}

pub fn release_from_knob(k: f32) -> f32 {
    k * 999.0 + 1.0
}

// --- the engine (WaveTraveller.cpp §4–5) ---

/// The plugin's π (§3, §5).
const PI_D: f64 = 3.1415926;
const RING_SIZE: usize = 256;
const MAX_MUTES: usize = 64;

/// A note's inputs (FL's TVoiceParams as the host fills them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteParams {
    pub key: i32,
    pub init_pan: f32,
    pub final_pan: f32,
    pub final_vol: f32,
    /// Cents, key 60 = 0.
    pub final_pitch: f32,
}

impl Default for NoteParams {
    fn default() -> Self {
        Self { key: 60, init_pan: 0.0, final_pan: 0.0, final_vol: 1.0, final_pitch: 0.0 }
    }
}

/// The sample as the plugin holds it: interleaved L/R float pairs, (length + 1) frames (16-bit as FL hands it,
/// /32768, plus one guard frame).
#[derive(Clone, Debug)]
pub struct Sample {
    pub frames: Vec<f32>,
    pub length: i32,
}

/// `sampleFrom`: the channel sample converted (linearly, [HYP]) to 44.1 kHz as FL hands it; none when empty.
pub fn sample_from(data: &lynx_engine::time_stretch::SampleData) -> Option<std::sync::Arc<Sample>> {
    let frames = data.frames();
    if frames == 0 {
        return None;
    }
    let ratio = if data.sample_rate > 0.0 { data.sample_rate / 44100.0 } else { 1.0 };
    let length = (if ratio == 1.0 { frames as f64 } else { (frames as f64 / ratio).floor() }).max(1.0) as i64;
    let length = length.min(0x7fff_f0) as usize;
    let l = data.left_data();
    let r_src = data.right_data();
    let r = if r_src.is_empty() { l } else { r_src };
    let q16 = |v: f32| -> f32 {
        let x = ((v as f64 * 32768.0).round_ties_even()).clamp(-32768.0, 32767.0);
        (x / 32768.0) as f32
    };
    let mut out = vec![0.0f32; (length + 1) * 2];
    for i in 0..length {
        let (vl, vr) = if ratio == 1.0 {
            (l[i], r[i])
        } else {
            let pos = i as f64 * ratio;
            let j = pos as usize;
            let f = (pos - j as f64) as f32;
            let j1 = (j + 1).min(frames as usize - 1);
            (l[j] + (l[j1] - l[j]) * f, r[j] + (r[j1] - r[j]) * f)
        };
        out[i * 2] = q16(vl);
        out[i * 2 + 1] = q16(vr);
    }
    // the guard frame: the first frame's right value twice
    out[length * 2] = out[1];
    out[length * 2 + 1] = out[1];
    Some(std::sync::Arc::new(Sample { frames: out, length: length as i32 }))
}

/// FL's circular pan law in f64 (the C++ runs it in x87 extended precision; the last bits of a panned gain can
/// differ, as in `pan_law`).
fn pan_law(pan: f32, vol: f32) -> (f32, f32) {
    let pan = pan.clamp(-1.0, 1.0) as f64;
    let t = (1.0 + pan) * std::f64::consts::FRAC_PI_4;
    let quarter = std::f64::consts::FRAC_PI_4;
    let (c, s) = if t > quarter {
        let r = std::f64::consts::FRAC_PI_2 - t;
        (r.sin(), r.cos())
    } else {
        (t.cos(), t.sin())
    };
    ((c * vol as f64) as f32, (s * vol as f64) as f32)
}

/// One sounding key: the copied curve tables, the envelope and gate state, the end-fade ring and the DC blockers.
#[derive(Clone)]
struct Voice {
    used: bool,
    serial: u32,
    note: NoteParams,
    key: i32,
    t: f64,
    last_delta: f64,
    step: f32,
    s0: i32,
    s1: i32,
    wave: Vec<f32>,
    vol: Vec<f32>,
    wave_n: i32,
    vol_n: i32,
    vi: i32,
    cur_vol: f32,
    mode: i32, // 0 attack, 1 sustain, 2 release, 3 end fade
    env: f32,
    att_inc: f32,
    rel_dec: f32,
    last_pos: f32,
    gate: bool,
    mute_active: bool,
    mutes: Vec<Mute>,
    mute_idx: usize,
    gl: f32,
    gr: f32,
    ring_idx: u32,
    fade_cnt: i32,
    ring_l: [f32; RING_SIZE],
    ring_r: [f32; RING_SIZE],
    dc_yl: f32,
    dc_xl: f32,
    dc_yr: f32,
    dc_xr: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            used: false,
            serial: 0,
            note: NoteParams::default(),
            key: 60,
            t: 0.0,
            last_delta: 1.0,
            step: 0.0,
            s0: 0,
            s1: 0,
            wave: vec![0.0; TABLE_CAPACITY],
            vol: vec![0.0; TABLE_CAPACITY],
            wave_n: 0,
            vol_n: 0,
            vi: 0,
            cur_vol: 1.0,
            mode: 0,
            env: 0.0,
            att_inc: 0.0,
            rel_dec: 0.0,
            last_pos: 0.0,
            gate: true,
            mute_active: false,
            mutes: Vec::new(),
            mute_idx: 0,
            gl: 0.0,
            gr: 0.0,
            ring_idx: 0,
            fade_cnt: 0,
            ring_l: [0.0; RING_SIZE],
            ring_r: [0.0; RING_SIZE],
            dc_yl: 0.0,
            dc_xl: 0.0,
            dc_yr: 0.0,
            dc_xr: 0.0,
        }
    }
}

/// The voices: trigger / release / kill, and the block renderer (6-point polynomial live, windowed sinc in render
/// mode). Pan gains use `pan_law` (f64 evaluation of FL's circular law).
pub struct Engine {
    state: Option<std::sync::Arc<State>>,
    sample: Option<std::sync::Arc<Sample>>,
    voices: Vec<Voice>,
    order: Vec<i32>, // active slots, oldest first
    rate: i32,
    samples_per_minute: f32,
    dc_coef: f32,
    tempo: f32,
    rate_conv: f64,
    render_taps: i32,
    serials: u32,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub const MAX_VOICES: usize = 64;

    pub fn new() -> Self {
        Self {
            state: None,
            sample: None,
            voices: (0..Self::MAX_VOICES).map(|_| Voice::default()).collect(),
            order: Vec::new(),
            rate: 44100,
            samples_per_minute: 44100.0 * 60.0,
            dc_coef: 0.99,
            tempo: 0.0,
            rate_conv: 1.0,
            render_taps: 0,
            serials: 0,
        }
    }

    pub fn set_rate(&mut self, sample_rate: i32) {
        self.rate = sample_rate.max(1);
        self.samples_per_minute = (self.rate * 60) as f32;
        self.dc_coef = (1.0 - 126.0 / self.rate as f64) as f32;
        self.rate_conv = 44100.0 / self.rate as f64;
    }

    pub fn set_tempo(&mut self, bpm: f32) {
        self.tempo = bpm;
    }

    /// 0 = live (6-point polynomial); 64 / 128 / 256 = render mode with that many sinc taps per side.
    pub fn set_render_taps(&mut self, taps: i32) {
        self.render_taps = taps;
    }

    pub fn set_state(&mut self, s: Option<std::sync::Arc<State>>) {
        self.state = s;
    }

    pub fn set_sample(&mut self, s: Option<std::sync::Arc<Sample>>) {
        self.sample = s;
    }

    /// Voice slot, −1 when refused (no sample / state, or the key is off the keyboard).
    pub fn trigger(&mut self, note: NoteParams) -> i32 {
        let (Some(state), Some(sample)) = (self.state.clone(), self.sample.clone()) else { return -1 };
        if sample.length <= 0 {
            return -1;
        }
        let key = round_even(((note.key as f32 * 100.0) / 100.0) as f64) as i32;
        if key < 0 || key >= KEY_COUNT as i32 {
            return -1;
        }
        let mut slot = self.voices.iter().position(|v| !v.used).map(|i| i as i32).unwrap_or(-1);
        if slot < 0 {
            slot = self.order[0];
            self.kill(slot);
        }
        let p = &state.patches[key as usize];
        let m = sample.length;
        self.serials += 1;
        let serial = self.serials;
        let (mut gl, mut gr) = (0.0f32, 0.0f32);
        {
            let v = &mut self.voices[slot as usize];
            *v = Voice::default();
            v.used = true;
            v.serial = serial;
            v.note = note;
            v.key = key;
            v.wave_n = p.wave_n;
            v.vol_n = p.vol_n;
            if p.spline_type == 0 {
                v.step = (self.tempo * (v.wave_n - 1) as f32) / (p.speed_beats * self.samples_per_minute);
            } else {
                v.step = ((self.rate_conv * p.abs_speed as f64 * (v.wave_n - 1) as f64)
                    / ((m - 1) as f32 * (p.end - p.start)) as f64) as f32;
            }
            let d = (note.final_pitch - ((key - 60) * 100) as f32) / 1200.0;
            if note.final_pitch < 0.0 {
                v.step /= 1.0 - d;
            } else {
                v.step *= d + 1.0;
            }
            v.wave.copy_from_slice(&p.wave_table);
            v.vol.copy_from_slice(&p.vol_table);
            v.s0 = (p.start as f64 * (m - 1) as f32 as f64) as i32;
            v.s1 = (p.end as f64 * (m - 1) as f32 as f64) as i32;
            v.att_inc = 1000.0 / (p.attack_ms * self.rate as f32);
            v.rel_dec = 1000.0 / (p.release_ms * self.rate as f32);
            v.cur_vol = v.vol[0];
            let (l, r) = pan_law(note.final_pan, note.final_vol * v.cur_vol);
            gl = l;
            gr = r;
            v.mutes = p.mutes.iter().take(MAX_MUTES).copied().collect();
            v.mute_active = !v.mutes.is_empty();
        }
        self.voices[slot as usize].gl = gl;
        self.voices[slot as usize].gr = gr;
        self.order.push(slot);
        slot
    }

    pub fn release(&mut self, slot: i32) {
        if slot < 0 || slot as usize >= Self::MAX_VOICES || !self.voices[slot as usize].used {
            return;
        }
        let v = &mut self.voices[slot as usize];
        if v.mode != 3 {
            v.mode = 2;
        }
    }

    pub fn kill(&mut self, slot: i32) {
        if slot < 0 || slot as usize >= Self::MAX_VOICES {
            return;
        }
        self.voices[slot as usize].used = false;
        if let Some(at) = self.order.iter().position(|&s| s == slot) {
            self.order.remove(at);
        }
    }

    pub fn set_voice_levels(&mut self, slot: i32, final_vol: f32, final_pan: f32) {
        if slot < 0 || slot as usize >= Self::MAX_VOICES || !self.voices[slot as usize].used {
            return;
        }
        self.voices[slot as usize].note.final_vol = final_vol;
        self.voices[slot as usize].note.final_pan = final_pan;
    }

    pub fn kill_all(&mut self) {
        for v in &mut self.voices {
            v.used = false;
        }
        self.order.clear();
    }

    pub fn voice_key(&self, slot: i32) -> i32 {
        if slot < 0 || slot as usize >= Self::MAX_VOICES {
            -1
        } else {
            self.voices[slot as usize].key
        }
    }

    /// Changes when the slot is reused.
    pub fn voice_serial(&self, slot: i32) -> u32 {
        if slot < 0 || slot as usize >= Self::MAX_VOICES || !self.voices[slot as usize].used {
            0
        } else {
            self.voices[slot as usize].serial
        }
    }

    pub fn voice_active(&self, slot: i32) -> bool {
        slot >= 0
            && (slot as usize) < Self::MAX_VOICES
            && self.voices[slot as usize].used
            && self.voices[slot as usize].mode < 2
    }

    pub fn idle(&self) -> bool {
        self.order.is_empty()
    }

    /// Adds `n` frames into the interleaved stereo buffer, newest voice first.
    pub fn render(&mut self, out: &mut [f32]) {
        let n = out.len() / 2;
        if self.sample.is_none() {
            self.kill_all();
            return;
        }
        let sample = self.sample.clone().unwrap();
        let slots: Vec<i32> = self.order.iter().rev().copied().collect(); // newest first
        for slot in slots {
            self.render_voice(slot, &sample, out, n);
            if !self.voices[slot as usize].used {
                self.kill(slot);
            }
        }
    }

    fn render_voice(&mut self, slot: i32, sample: &Sample, out: &mut [f32], n: usize) {
        let m = sample.length;
        let smp = &sample.frames;
        let taps = self.render_taps;
        let dc_coef = self.dc_coef;
        fn dc(x: f32, y: &mut f32, xp: &mut f32, coef: f32) -> f32 {
            *y = (x - *xp) + coef * *y;
            *xp = x;
            if y.to_bits() & 0x7fff_ffff == 0 {
                *y = 0.0;
            }
            *y
        }
        for i in 0..n {
            // take the voice out to work on it (its tables are copied vecs)
            let v = &mut self.voices[slot as usize];
            if v.mute_active {
                let mm = v.mutes[v.mute_idx];
                if mm.at as f64 <= v.t / (v.wave_n - 1).max(1) as f64 {
                    v.gate = mm.on;
                    v.mute_idx += 1;
                    if v.mute_idx == v.mutes.len() {
                        v.mute_active = false;
                    }
                }
            }
            if (v.vi as f64) < v.t {
                v.vi += 1;
                if v.vi < v.vol_n {
                    v.cur_vol = v.vol[v.vi.min(TABLE_CAPACITY as i32 - 1) as usize];
                }
            }
            if v.mode == 0 {
                v.env += v.att_inc;
                if v.env.to_bits() > 0x3f80_0000 {
                    v.env = 1.0;
                    v.mode = 1;
                }
            } else if v.mode == 2 {
                v.env -= v.rel_dec;
                if v.env.to_bits() & 0x8000_0000 != 0 {
                    v.used = false;
                    return;
                }
            } else if v.mode == 3 {
                let r = (v.ring_idx & 0xff) as usize;
                let f = (RING_SIZE as i32 - v.fade_cnt) as f32;
                out[2 * i] = (out[2 * i] as f64 + (f as f64 * v.ring_l[r] as f64) * 0.00390625) as f32;
                out[2 * i + 1] = (out[2 * i + 1] as f64 + (f as f64 * v.ring_r[r] as f64) * 0.00390625) as f32;
                v.fade_cnt += 1;
                v.ring_idx = v.ring_idx.wrapping_sub(1);
                if v.fade_cnt as usize == RING_SIZE {
                    v.used = false;
                    return;
                }
                continue;
            }
            let span = v.s1 - v.s0;
            let i0 = (v.t as i32).clamp(0, TABLE_CAPACITY as i32 - 2) as usize;
            let tab_pos = (v.wave[i0] as f64 + (v.t - i0 as f64) * (v.wave[i0 + 1] - v.wave[i0]) as f64) * span as f64
                + v.s0 as f64;
            let (out_l, out_r);
            if taps <= 0 {
                let ip = tab_pos as i32;
                let (l, r) = pan_law(v.note.final_pan, v.note.final_vol);
                if !v.gate {
                    v.gl = (v.gl as f64 * 0.99) as f32;
                    v.gr = (v.gr as f64 * 0.99) as f32;
                } else {
                    v.gl = (v.gl as f64 * 0.99 + l as f64 * 0.01 * v.cur_vol as f64) as f32;
                    v.gr = (v.gr as f64 * 0.99 + r as f64 * 0.01 * v.cur_vol as f64) as f32;
                }
                let x = tab_pos - ip as f64;
                let at = |j: i32, c: usize| -> f32 {
                    if j < 0 || j > m - 1 {
                        0.0
                    } else {
                        smp[j as usize * 2 + c]
                    }
                };
                let mut outs = [0.0f32; 2];
                for c in 0..2 {
                    let (a, b, s, d, e, f) = (
                        at(ip - 2, c) as f64,
                        at(ip - 1, c) as f64,
                        at(ip, c) as f64,
                        at(ip + 1, c) as f64,
                        at(ip + 2, c) as f64,
                        at(ip + 3, c) as f64,
                    );
                    let aa = (a - f) * 0.08333333333333333 + (e - b) * 0.5833333333333334 + (s - d) * 1.3333333333333333;
                    let bb = ((((b * 1.25 - s * 2.3333333333333335) + d * 1.6666666666666667) - e * 0.5)
                        + f * 0.08333333333333333)
                        - a * 0.16666666666666666;
                    let cc = (a - e) * 0.08333333333333333 + (d - b) * 0.6666666666666666;
                    let y = (((aa * x + bb) * x + cc) * x + s) as f32;
                    outs[c] = y;
                }
                let dl = dc(outs[0], &mut v.dc_yl, &mut v.dc_xl, dc_coef);
                let dr = dc(outs[1], &mut v.dc_yr, &mut v.dc_xr, dc_coef);
                out_l = (v.gl * v.env) * dl;
                out_r = (v.gr * v.env) * dr;
            } else {
                let pos_f = tab_pos as f32;
                let ip_d = (pos_f as i32) as f64;
                let (l, r) =
                    pan_law(v.note.final_pan + v.note.init_pan, v.note.final_vol);
                if !v.gate {
                    v.gl = (v.gl as f64 * 0.99) as f32;
                    v.gr = (v.gr as f64 * 0.99) as f32;
                } else {
                    v.gl = (v.gl as f64 * 0.99 + l as f64 * 0.01) as f32;
                    v.gr = (v.gr as f64 * 0.99 + r as f64 * 0.01) as f32;
                }
                let win = (PI_D / taps as f64) / 2.0;
                let mut fc = 1.0 / v.last_delta.abs();
                if fc > 1.0 {
                    fc = 1.0;
                }
                fc *= PI_D;
                let (mut sl, mut sr) = (0.0f64, 0.0f64);
                let pd = pos_f as f64;
                for kk in 1 - taps..=taps - 1 {
                    let j = (ip_d + kk as f64) as i32;
                    if j < 0 || j >= m {
                        continue;
                    }
                    let mut x = (pd - ip_d) - kk as f64;
                    if x == 0.0 {
                        x = 1e-7;
                    }
                    let w = (x * win).cos();
                    let s = (fc * x).sin();
                    let c = (s / (x * PI_D)) * w * w;
                    sl += smp[j as usize * 2] as f64 * c;
                    sr += smp[j as usize * 2 + 1] as f64 * c;
                }
                let dl = dc(sl as f32, &mut v.dc_yl, &mut v.dc_xl, dc_coef);
                let dr = dc(sr as f32, &mut v.dc_yr, &mut v.dc_xr, dc_coef);
                out_l = (v.gl * v.env) * dl;
                out_r = (v.gr * v.env) * dr;
                v.last_delta = (pos_f - v.last_pos) as f64;
                v.last_pos = pos_f;
            }
            let r = (v.ring_idx & 0xff) as usize;
            v.ring_l[r] = out_l;
            v.ring_r[r] = out_r;
            out[2 * i] += out_l;
            out[2 * i + 1] += out_r;
            v.ring_idx = v.ring_idx.wrapping_add(1);
            v.t += v.step as f64;
            if ((v.wave_n - 1) as f64) < v.t {
                v.mode = 3;
                v.ring_idx = v.ring_idx.wrapping_sub(1);
            }
        }
    }
}


/// A note of [`render_reference`]: start frame, release frame (−1 = never), the note.
#[derive(Clone, Copy, Debug)]
pub struct RefNote {
    pub start: i32,
    pub release: i32,
    pub note: NoteParams,
}

/// Renders `notes` like the DLL in the harness: interleaved stereo, `length` frames, block-independent.
pub fn render_reference(
    state: &State,
    sample: &Sample,
    notes: &[RefNote],
    sample_rate: i32,
    tempo: f32,
    render_taps: i32,
    length: i32,
) -> Vec<f32> {
    let mut e = Engine::new();
    e.set_rate(sample_rate);
    e.set_tempo(tempo);
    e.set_render_taps(render_taps);
    e.set_state(Some(std::sync::Arc::new(state.clone())));
    e.set_sample(Some(std::sync::Arc::new(sample.clone())));
    let mut out = vec![0.0f32; (length.max(0) as usize) * 2];
    let mut slots = vec![-1i32; notes.len()];
    let mut serials = vec![0u32; notes.len()];
    let mut pos = 0i32;
    while pos < length {
        let mut len = (length - pos).min(512);
        for nt in notes {
            if nt.start > pos && nt.start < pos + len {
                len = nt.start - pos;
            }
            if nt.release > pos && nt.release < pos + len {
                len = nt.release - pos;
            }
        }
        for (k, nt) in notes.iter().enumerate() {
            if nt.start == pos {
                slots[k] = e.trigger(nt.note);
                serials[k] = e.voice_serial(slots[k]);
            }
            if nt.release == pos && slots[k] >= 0 && e.voice_serial(slots[k]) == serials[k] {
                e.release(slots[k]);
            }
        }
        let mut buf = vec![0.0f32; len as usize * 2];
        e.render(&mut buf);
        for (i, b) in buf.iter().enumerate() {
            out[pos as usize * 2 + i] += b;
        }
        pos += len;
    }
    out
}

/// Whether `state` is a Wave Traveller state (the channel keeps FL's bytes only when usable).
pub fn state_usable(bytes: &[u8]) -> bool {
    let mut s = State::default();
    parse_state(bytes, &mut s).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_state_and_patch() {
        let s = default_state();
        assert_eq!(s.selected_key, 60);
        assert_eq!(s.patches.len(), KEY_COUNT);
        let p = default_patch();
        assert_eq!(p.wave.len(), 2);
        assert_eq!(p.vol.len(), 2);
        assert!(p.wave_n > 0 && p.vol_n > 0);
        assert_eq!(p.wave_table[0], 0.0);
        assert!(p.wave_table[p.wave_n as usize - 1] > 0.9);
        assert_eq!(p.vol_table[0], 1.0);
        // a new point is linear with default handles and FL's trailing 1
        let q = new_point(0.3, 0.4);
        assert_eq!((q.x, q.y, q.r#type), (0.3, 0.4, 1));
        assert_eq!(i32_at(&q.raw, 0x38), 1);
    }

    #[test]
    fn the_table_builder() {
        let mut table = vec![0.0f32; TABLE_CAPACITY];
        let mut n = 0;
        // linear 0 → 1
        build_table(&[new_point(0.0, 0.0), new_point(1.0, 1.0)], &mut table, &mut n);
        assert!(n > 1000);
        assert_eq!(table[0], 0.0);
        assert!(table[n as usize - 1] > 0.99);
        assert!(table[n as usize / 2] > 0.4 && table[n as usize / 2] < 0.6);
        // silence writes zeros
        let mut silent = vec![1.0f32; TABLE_CAPACITY];
        let mut p = new_point(0.0, 0.5);
        p.r#type = 8;
        build_table(&[p, new_point(1.0, 0.9)], &mut silent, &mut n);
        assert!(n > 0 && silent[..n as usize].iter().all(|v| *v == 0.0));
        // values are clamped to 0 … 1
        build_table(&[new_point(0.0, -2.0), new_point(1.0, 3.0)], &mut table, &mut n);
        assert!(table[..n as usize].iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn the_state_round_trips() {
        let mut s = default_state();
        s.selected_key = 61;
        s.sample_path = "C:\\samples\\wave.wav".into();
        let mut p = default_patch();
        p.name = "Chorus".into();
        p.speed_beats = 2.5;
        p.abs_speed = 2.0;
        p.spline_type = 1;
        p.mutes = vec![Mute { on: true, at: 0.0 }, Mute { on: false, at: 0.5 }];
        p.wave.push(new_point(0.5, 0.7));
        p.rebuild();
        s.patches[60] = p.clone();
        let bytes = write_state(&s);
        assert_eq!(i32_at(&bytes, 0), 1000);
        assert_eq!(i32_at(&bytes, bytes.len() - 8), 3000);
        let mut back = State::default();
        assert_eq!(parse_state(&bytes, &mut back), Some(()));
        assert_eq!(back.selected_key, 61);
        assert_eq!(back.sample_path, s.sample_path);
        assert_eq!(back.patches[60], p);
        assert_eq!(back.patches[0], default_patch());
        // not a state: a cut one, or other bytes
        assert_eq!(parse_state(&bytes[..20], &mut back), None);
        assert_eq!(parse_state(&[], &mut back), None);
        assert_eq!(parse_state(&[1, 2, 3, 4, 5, 6, 7, 8], &mut back), None);
    }

    #[test]
    fn a_preset_sets_the_patch() {
        // tag 4000, version, the knobs, two points (wave), one point (vol), one mute
        let mut b = Vec::new();
        put_i32(&mut b, 4000);
        put_i32(&mut b, 0);
        put_i32(&mut b, 1); // spline type: absolute
        put_f32(&mut b, 0.5); // speed knob
        put_f32(&mut b, 0.5); // abs speed knob
        put_f32(&mut b, 0.0); // attack
        put_f32(&mut b, 0.0); // release
        put_f32(&mut b, 0.1);
        put_f32(&mut b, 0.9);
        put_i32(&mut b, 2);
        write_record(&mut b, &new_point(0.0, 0.2));
        write_record(&mut b, &new_point(1.0, 0.8));
        put_i32(&mut b, 1);
        write_record(&mut b, &new_point(0.0, 1.0));
        put_i32(&mut b, 1);
        put_i32(&mut b, 1);
        put_f32(&mut b, 0.25);
        let mut p = default_patch();
        assert!(apply_preset(&b, &mut p));
        assert_eq!(p.spline_type, 1);
        assert!((p.speed_beats - speed_from_knob(0.5, false)).abs() < 1e-6);
        assert_eq!((p.start, p.end), (0.1, 0.9));
        assert_eq!(p.wave.len(), 2);
        assert_eq!(p.mutes, vec![Mute { on: true, at: 0.25 }]);
        assert!(!apply_preset(b"short", &mut p));
        // the knobs and the values are inverses
        for k in [0.0f32, 0.3, 1.0] {
            assert!((knob_from_speed(speed_from_knob(k, false), false) - k).abs() < 1e-5);
            assert!((knob_from_speed(speed_from_knob(k, true), true) - k).abs() < 1e-5);
        }
        assert_eq!((attack_from_knob(0.0), release_from_knob(0.0)), (1.0, 1.0));
        assert_eq!((attack_from_knob(1.0), release_from_knob(1.0)), (500.0, 1000.0));
    }

    fn engine_with(patch: Patch) -> (Engine, std::sync::Arc<Sample>) {
        let mut st = default_state();
        st.patches[60] = patch;
        let data = lynx_engine::time_stretch::SampleData {
            sample_rate: 44100.0,
            left: (0..44100).map(|i| ((i % 44100) as f32 / 44100.0) * 0.8 - 0.4).collect(),
            right: (0..44100).map(|i| 0.25).collect(),
            ..lynx_engine::time_stretch::SampleData::default()
        };
        let sample = sample_from(&data).unwrap();
        let mut e = Engine::new();
        e.set_rate(44100);
        e.set_tempo(120.0);
        e.set_state(Some(std::sync::Arc::new(st)));
        e.set_sample(Some(sample.clone()));
        (e, sample)
    }

    #[test]
    fn the_engine_plays_the_curve_and_ends_with_the_reverse_fade() {
        let (mut e, _s) = engine_with(default_patch());
        assert_eq!(e.trigger(NoteParams { key: 120, ..Default::default() }), -1);
        let slot = e.trigger(NoteParams::default());
        assert!(slot >= 0 && e.voice_active(slot) && e.voice_key(slot) == 60 && e.voice_serial(slot) > 0);
        let serial = e.voice_serial(slot);
        let mut out = vec![0.0f32; 44100 * 2];
        e.render(&mut out);
        assert!(out.iter().any(|v| *v != 0.0), "the note sounds");
        // the voice ends (curve end → reverse fade → gone) well inside a second at 4 beats / 120 bpm
        let mut tail = vec![0.0f32; 44100 * 2];
        for _ in 0..3 {
            e.render(&mut tail);
        }
        assert!(e.idle(), "the voice is gone after the end fade");
        assert_eq!(e.voice_serial(slot), 0);
        // reuse changes the serial
        let slot2 = e.trigger(NoteParams::default());
        assert_eq!(slot2, slot);
        assert_ne!(e.voice_serial(slot2), serial);
        // release: the envelope falls and the voice dies
        e.release(slot2);
        assert!(!e.voice_active(slot2));
        for _ in 0..10 {
            let mut b = vec![0.0f32; 1024 * 2];
            e.render(&mut b);
            if e.idle() {
                break;
            }
        }
        assert!(e.idle());
        e.kill_all();
        assert!(e.idle());
    }

    #[test]
    fn the_engine_refuses_without_a_sample_and_mutes_by_the_curve() {
        let mut e = Engine::new();
        assert_eq!(e.trigger(NoteParams::default()), -1);
        let mut p = default_patch();
        p.mutes = vec![Mute { on: false, at: 0.0 }];
        let (mut e, _s) = engine_with(p);
        e.trigger(NoteParams::default());
        // attack is 1 ms; after the gate gains settle the output is (near) silent
        let mut out = vec![0.0f32; 4410 * 2];
        e.render(&mut out);
        let tail = &out[out.len() - 4410..];
        assert!(tail.iter().all(|v| v.abs() < 0.02), "muted: {}", tail.iter().fold(0.0f32, |a, v| a.max(v.abs())));
        // render mode (windowed sinc) also sounds
        let (mut e, _s) = engine_with(default_patch());
        e.set_render_taps(64);
        e.trigger(NoteParams::default());
        let mut out = vec![0.0f32; 2048 * 2];
        e.render(&mut out);
        assert!(out.iter().any(|v| *v != 0.0));
        // render_reference is block-independent
        let st = default_state();
        let data = lynx_engine::time_stretch::SampleData {
            sample_rate: 44100.0,
            left: (0..4410).map(|i| i as f32 / 4410.0).collect(),
            right: (0..4410).map(|i| i as f32 / 4410.0).collect(),
            ..lynx_engine::time_stretch::SampleData::default()
        };
        let smp = sample_from(&data).unwrap();
        let notes = [RefNote { start: 0, release: 2000, note: NoteParams::default() }];
        let a = render_reference(&st, &smp, &notes, 44100, 120.0, 0, 4410);
        let b = render_reference(&st, &smp, &notes, 44100, 120.0, 0, 4410);
        assert_eq!(a, b);
        assert!(a.iter().any(|v| *v != 0.0));
        assert!(state_usable(&write_state(&st)));
        assert!(!state_usable(b"junk"));
    }
}
