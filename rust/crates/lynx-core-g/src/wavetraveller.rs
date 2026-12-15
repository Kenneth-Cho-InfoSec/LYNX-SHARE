//! Wave Traveller model: per-key patches (position/volume splines, mutes, speed, envelopes), the curve →
//! table builder, and FL's state (``0xD5`` tagged records) / `.spln` preset formats. Port of the model half
//! of `core/WaveTraveller.{h,cpp}`; the voice engine (6-point/sinc interpolation, envelopes) stays in the dsp
//! crates (see PORTING.md). Malformed state bytes fail cleanly (`false`/`None`), never panic.

pub const KEY_COUNT: usize = 120;
pub const TABLE_CAPACITY: usize = 4096;
const PI_D: f64 = 3.1415926;
const HALF_PI_D: f64 = 1.5707963;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32, pub y: f32, pub c1x: f32, pub c1y: f32, pub c2x: f32, pub c2y: f32,
    pub tension: f32, pub typ: i32, pub raw: [u8; 60],
}
impl Default for Point {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, c1x: -0.042, c1y: 0.0, c2x: 0.042, c2y: 0.0, tension: 0.5, typ: 1, raw: [0; 60] }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mute { pub on: bool, pub at: f32 }
impl Default for Mute { fn default() -> Self { Self { on: true, at: 0.0 } } }

#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    pub speed_beats: f32, pub abs_speed: f32, pub attack_ms: f32, pub release_ms: f32,
    pub start: f32, pub end: f32, pub spline_type: i32, pub name: String,
    pub mutes: Vec<Mute>, pub wave: Vec<Point>, pub vol: Vec<Point>,
    pub wave_table: Vec<f32>, pub vol_table: Vec<f32>, pub wave_n: i32, pub vol_n: i32,
}
impl Default for Patch {
    fn default() -> Self {
        Self {
            speed_beats: 4.0, abs_speed: 1.0, attack_ms: 1.0, release_ms: 1.0, start: 0.0, end: 1.0,
            spline_type: 0, name: String::new(), mutes: vec![Mute::default()], wave: Vec::new(), vol: Vec::new(),
            wave_table: vec![0.0; TABLE_CAPACITY], vol_table: vec![0.0; TABLE_CAPACITY], wave_n: 0, vol_n: 0,
        }
    }
}
impl Patch {
    pub fn rebuild(&mut self) {
        let mut n = 0;
        build_table(&self.wave.clone(), &mut self.wave_table, &mut n);
        self.wave_n = n;
        build_table(&self.vol.clone(), &mut self.vol_table, &mut n);
        self.vol_n = n;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct State { pub selected_key: i32, pub sample_path: String, pub patches: Vec<Patch> }
impl Default for State { fn default() -> Self { default_state() } }

pub fn speed_from_knob(k: f32, absolute: bool) -> f32 {
    if absolute { (k as f64 * 3.75 + 0.25) as f32 } else { (k as f64 * 7.875 + 0.125) as f32 }
}
pub fn knob_from_speed(v: f32, absolute: bool) -> f32 {
    if absolute { ((v as f64 - 0.25) / 3.75) as f32 } else { ((v as f64 - 0.125) / 7.875) as f32 }
}
pub fn attack_from_knob(k: f32) -> f32 { k * 499.0 + 1.0 }
pub fn release_from_knob(k: f32) -> f32 { k * 999.0 + 1.0 }
pub fn knob_from_attack(ms: f32) -> f32 { (ms - 1.0) / 499.0 }
pub fn knob_from_release(ms: f32) -> f32 { (ms - 1.0) / 999.0 }

fn clamp01(v: f32) -> f32 {
    let b = v.to_bits();
    if b & 0x8000_0000 != 0 { 0.0 } else if b < 0x3F80_0001 { v } else { 1.0 }
}
fn round_even(x: f64) -> i64 { x.round_ties_even() as i64 }

/// The curve → table builder: each segment starts one step back on the previous segment's last value.
pub fn build_table(pts: &[Point], table: &mut [f32], n_out: &mut i32) {
    let mut w: i32 = 1;
    let mut put = |table: &mut [f32], w: &mut i32, v: f32| {
        if *w >= 0 && (*w as usize) < table.len() && (*w as usize) < TABLE_CAPACITY { table[*w as usize] = v; }
        *w += 1;
    };
    for k in 0..pts.len().saturating_sub(1) {
        let p0 = &pts[k];
        let p1 = &pts[k + 1];
        let cnt = round_even(((p1.x - p0.x) * 1023.0) as f64) as i32;
        w -= 1;
        let (y0, y1) = (p0.y, p1.y);
        match p0.typ {
            1 => {
                let mut y = y0;
                for _ in 0..cnt {
                    put(table, &mut w, clamp01(y));
                    if cnt > 1 { y += (y1 - y0) / (cnt - 1) as f32; }
                }
            }
            2 => {
                let d = PI_D / (cnt - 1) as f64;
                let dy = ((y1 - y0) * 0.5) as f64;
                let mut ph = 0.0f32; let mut y = y0;
                for _ in 0..cnt {
                    put(table, &mut w, clamp01(y));
                    ph += d as f32;
                    y = (y0 as f64 + dy * ((ph as f64 + PI_D).cos() + 1.0)) as f32;
                }
            }
            3 => {
                let c0x = p0.c2x * 3.0 + p0.x; let c0y = p0.c2y * 3.0 + p0.y;
                let c1x = p1.c1x * 3.0 + p1.x; let c1y = p1.c1y * 3.0 + p1.y;
                let mut bx = [0.0f32; 256]; let mut by = [0.0f32; 256];
                let dt = 1.0 / 255.0;
                for i in 0..256 {
                    let t = i as f64 * dt;
                    let a = 1.0 - t;
                    let (a3, t3) = (a * a * a, t * t * t);
                    let b1 = t * 3.0 * a * a; let b2 = t * 3.0 * t * a;
                    bx[i] = (a3 * p0.x as f64 + b1 * c0x as f64 + b2 * c1x as f64 + t3 * p1.x as f64) as f32;
                    by[i] = (a3 * p0.y as f64 + b1 * c0y as f64 + b2 * c1y as f64 + t3 * p1.y as f64) as f32;
                }
                let mut at = 0usize;
                let mut y = y0;
                for i in 0..cnt {
                    put(table, &mut w, clamp01(y));
                    if cnt <= 1 { break; }
                    let fx = ((i + 1) as f32 * (p1.x - p0.x)) / (cnt - 1) as f32 + p0.x;
                    if p1.x < fx || fx.is_nan() { break; }
                    if bx[at] == fx {
                        y = by[at];
                    } else {
                        while at < 255 && bx[at] < fx { at += 1; }
                        if bx[at] == fx || at == 0 {
                            y = by[at];
                        } else {
                            let (i1, i0) = (at, at - 1);
                            let slope = ((by[i1] - by[i0]) as f64 / (bx[i1] - bx[i0]) as f64) as f32;
                            y = (by[i0] as f64 + (fx - bx[i0]) as f64 * slope as f64) as f32;
                        }
                    }
                }
            }
            4 => {
                let d = HALF_PI_D / (cnt - 1) as f64;
                let mut ph = 0.0f32; let mut y = y0;
                for _ in 0..cnt {
                    put(table, &mut w, clamp01(y));
                    ph += d as f32;
                    y = (y0 as f64 + (y1 - y0) as f64 * (ph as f64).sin()) as f32;
                }
            }
            5 => {
                let d = HALF_PI_D / (cnt - 1) as f64;
                let mut ph = 0.0f32; let mut y = y0;
                for _ in 0..cnt {
                    put(table, &mut w, clamp01(y));
                    ph += d as f32;
                    y = (y0 as f64 + (y1 - y0) as f64 * 0.5 * ((ph as f64 + PI_D).cos() + 1.0)) as f32;
                }
            }
            6 => {
                let tn = p0.tension;
                let mut y = y0;
                if (tn as f64) == 0.5 {
                    for _ in 0..cnt {
                        put(table, &mut w, clamp01(y));
                        y += (y1 - y0) / (cnt - 2) as f32;
                    }
                } else {
                    let a = (1.0f32 - tn * 2.0) / (tn * tn);
                    let d = 1.0 / (cnt - 1) as f64;
                    let lg = ((a + 1.0) as f64).ln();
                    let mut ph = 0.0f32;
                    for _ in 0..cnt {
                        ph += d as f32;
                        put(table, &mut w, clamp01(y));
                        y = (y0 as f64 + ((y1 - y0) as f64 / a as f64) * (((ph * lg as f32) as f64).exp() - 1.0)) as f32;
                    }
                }
            }
            8 => for _ in 0..cnt { put(table, &mut w, 0.0); },
            _ => {}
        }
    }
    *n_out = (w - 1).clamp(0, TABLE_CAPACITY as i32 - 1);
}

pub fn new_point(x: f32, y: f32) -> Point {
    let mut p = Point { x, y, ..Default::default() };
    p.raw[0x38..0x3C].copy_from_slice(&1i32.to_le_bytes());
    p
}
pub fn default_patch() -> Patch {
    let mut p = Patch::default();
    p.wave = vec![new_point(0.0, 0.0), new_point(1.0, 1.0)];
    p.vol = vec![new_point(0.0, 1.0), new_point(1.0, 1.0)];
    p.rebuild();
    p
}
pub fn default_state() -> State {
    let d = default_patch();
    State { selected_key: 60, sample_path: String::new(), patches: vec![d; KEY_COUNT] }
}

fn f32_at(d: &[u8], at: usize) -> f32 {
    if at + 4 <= d.len() { let v = f32::from_le_bytes(d[at..at + 4].try_into().unwrap()); if v.is_finite() { v } else { 0.0 } } else { 0.0 }
}
fn i32_at(d: &[u8], at: usize) -> i32 { if at + 4 <= d.len() { i32::from_le_bytes(d[at..at + 4].try_into().unwrap()) } else { 0 } }
fn point_from_record(r: &[u8]) -> Point {
    let mut p = Point::default();
    if r.len() >= 60 { p.raw.copy_from_slice(&r[..60]); }
    p.x = f32_at(r, 8); p.y = f32_at(r, 12);
    p.c1x = f32_at(r, 0x14); p.c1y = f32_at(r, 0x18);
    p.c2x = f32_at(r, 0x20); p.c2y = f32_at(r, 0x24);
    p.tension = f32_at(r, 0x28); p.typ = i32_at(r, 0x30);
    p
}
fn write_record(out: &mut Vec<u8>, p: &Point) {
    let mut r = p.raw;
    let mut put = |at: usize, v: &[u8]| r[at..at + 4].copy_from_slice(&v[..4]);
    put(8, &p.x.to_le_bytes()); put(12, &p.y.to_le_bytes());
    put(0x14, &p.c1x.to_le_bytes()); put(0x18, &p.c1y.to_le_bytes());
    put(0x20, &p.c2x.to_le_bytes()); put(0x24, &p.c2y.to_le_bytes());
    put(0x28, &p.tension.to_le_bytes()); put(0x30, &p.typ.to_le_bytes());
    out.extend_from_slice(&r);
}
fn read_points(p: &mut usize, end: usize, bytes: &[u8], out: &mut Vec<Point>) -> bool {
    if end.saturating_sub(*p) < 4 { return false; }
    let n = i32_at(bytes, *p);
    *p += 4;
    if n < 0 || n > 100_000 || end.saturating_sub(*p) < (n as usize) * 60 { return false; }
    out.clear();
    for _ in 0..n {
        out.push(point_from_record(&bytes[*p..*p + 60]));
        *p += 60;
    }
    true
}
fn read_mutes(p: &mut usize, end: usize, bytes: &[u8], out: &mut Vec<Mute>) -> bool {
    if end.saturating_sub(*p) < 4 { return false; }
    let n = i32_at(bytes, *p);
    *p += 4;
    if n < 0 || n > 100_000 || end.saturating_sub(*p) < (n as usize) * 8 { return false; }
    out.clear();
    for _ in 0..n {
        out.push(Mute { on: bytes[*p] != 0, at: f32_at(bytes, *p + 4) });
        *p += 8;
    }
    true
}

/// FL's 0xD5 state (tagged records 1000/2000/3000). False when it is not a Wave Traveller state.
pub fn parse_state(bytes: &[u8]) -> Option<State> {
    let mut state = default_state();
    let end = bytes.len();
    let mut p = 0usize;
    let mut header = false;
    while end >= p + 8 {
        let tag = i32_at(bytes, p);
        let size = i32_at(bytes, p + 4);
        p += 8;
        if tag == 3000 { return if header { Some(state) } else { None }; }
        if tag == 1000 {
            if end.saturating_sub(p) < 12 { return None; }
            state.selected_key = i32_at(bytes, p + 4);
            let len = i32_at(bytes, p + 8) as usize;
            p += 12;
            if end.saturating_sub(p) < len { return None; }
            let s = &bytes[p..p + len];
            let nul = s.iter().position(|&c| c == 0).unwrap_or(s.len());
            state.sample_path = String::from_utf8_lossy(&s[..nul]).into_owned();
            p += len;
            header = true;
        } else if tag == 2000 {
            if end.saturating_sub(p) < 36 { return None; }
            let key = i32_at(bytes, p);
            if !(0..KEY_COUNT as i32).contains(&key) { return None; }
            let mut patch = Patch::default();
            patch.speed_beats = f32_at(bytes, p + 4);
            patch.abs_speed = f32_at(bytes, p + 8);
            patch.attack_ms = f32_at(bytes, p + 12);
            patch.release_ms = f32_at(bytes, p + 16);
            patch.start = f32_at(bytes, p + 20);
            patch.end = f32_at(bytes, p + 24);
            patch.spline_type = i32_at(bytes, p + 28);
            let name_len = i32_at(bytes, p + 32) as usize;
            p += 36;
            if end.saturating_sub(p) < name_len { return None; }
            patch.name = String::from_utf8_lossy(&bytes[p..p + name_len]).into_owned();
            p += name_len;
            if !read_mutes(&mut p, end, bytes, &mut patch.mutes)
                || !read_points(&mut p, end, bytes, &mut patch.wave)
                || !read_points(&mut p, end, bytes, &mut patch.vol) { return None; }
            patch.rebuild();
            state.patches[key as usize] = patch;
        } else {
            if size < 0 || end.saturating_sub(p) < size as usize { return None; }
            p += size as usize;
        }
    }
    if header { Some(state) } else { None }
}

pub fn write_state(state: &State) -> Vec<u8> {
    let mut out = Vec::new();
    let put_i32 = |out: &mut Vec<u8>, v: i32| out.extend_from_slice(&v.to_le_bytes());
    let put_f32 = |out: &mut Vec<u8>, v: f32| out.extend_from_slice(&v.to_le_bytes());
    let len = state.sample_path.len() as i32;
    put_i32(&mut out, 1000); put_i32(&mut out, len + 12);
    put_i32(&mut out, 1000005); put_i32(&mut out, state.selected_key); put_i32(&mut out, len);
    out.extend_from_slice(state.sample_path.as_bytes());
    for (k, pt) in state.patches.iter().take(KEY_COUNT).enumerate() {
        let name_len = pt.name.len() as i32;
        put_i32(&mut out, 2000);
        put_i32(&mut out, name_len + ((pt.wave.len() + pt.vol.len()) as i32) * 8 + (pt.mutes.len() as i32) * 8 + 0x30);
        put_i32(&mut out, k as i32);
        for v in [pt.speed_beats, pt.abs_speed, pt.attack_ms, pt.release_ms, pt.start, pt.end] { put_f32(&mut out, v); }
        put_i32(&mut out, pt.spline_type); put_i32(&mut out, name_len);
        out.extend_from_slice(pt.name.as_bytes());
        put_i32(&mut out, pt.mutes.len() as i32);
        for m in &pt.mutes { put_i32(&mut out, if m.on { 1 } else { 0 }); put_f32(&mut out, m.at); }
        put_i32(&mut out, pt.wave.len() as i32);
        for q in &pt.wave { write_record(&mut out, q); }
        put_i32(&mut out, pt.vol.len() as i32);
        for q in &pt.vol { write_record(&mut out, q); }
    }
    put_i32(&mut out, 3000); put_i32(&mut out, 0);
    out
}

/// A `.spln` preset applied to a patch. False (patch untouched) when it is not one.
pub fn apply_preset(spln: &[u8], patch: &mut Patch) -> bool {
    if spln.len() < 40 || i32_at(spln, 0) != 4000 { return false; }
    let mut out = patch.clone();
    let mut p = 8usize; // tag + skipped version word
    out.spline_type = i32_at(spln, p);
    out.speed_beats = speed_from_knob(f32_at(spln, p + 4), false);
    out.abs_speed = speed_from_knob(f32_at(spln, p + 8), true);
    out.attack_ms = attack_from_knob(f32_at(spln, p + 12));
    out.release_ms = release_from_knob(f32_at(spln, p + 16));
    out.start = f32_at(spln, p + 20);
    out.end = f32_at(spln, p + 24);
    p += 28;
    let end = spln.len();
    if !read_points(&mut p, end, spln, &mut out.wave) || !read_points(&mut p, end, spln, &mut out.vol) { return false; }
    let mut mutes = Vec::new();
    if read_mutes(&mut p, end, spln, &mut mutes) { out.mutes = mutes; } else { out.mutes.clear(); }
    out.rebuild();
    *patch = out;
    true
}

/// Whether `state` looks like a usable Wave Traveller state.
pub fn state_usable(bytes: &[u8]) -> bool { parse_state(bytes).is_some() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_patch_tables() {
        let p = default_patch();
        assert_eq!(p.wave_n, 1022);
        assert_eq!(p.wave_table[0], 0.0);
        assert!((p.wave_table[1022] - 1.0).abs() < 0.01);
        assert!((p.vol_table[0] - 1.0).abs() < 0.01);
        // linear midpoint
        assert!((p.wave_table[512] - 0.5).abs() < 0.01, "{}", p.wave_table[512]);
    }

    #[test]
    fn sine_segment_shape() {
        let mut pts = vec![Point::default(), Point::default()];
        pts[0].typ = 4; pts[0].y = 0.0; pts[1].x = 1.0; pts[1].y = 1.0;
        let mut t = vec![0.0f32; TABLE_CAPACITY];
        let mut n = 0;
        build_table(&pts, &mut t, &mut n);
        assert_eq!(n, 1022);
        assert_eq!(t[0], 0.0);
        assert!(t[512] > 0.6 && t[512] < 0.75, "{}", t[512]); // sin quarter: sin(pi/4)=0.707
    }

    #[test]
    fn state_round_trip_and_preset() {
        let mut s = default_state();
        s.sample_path = "%FLStudioFactoryData%\\x.wav".into();
        s.selected_key = 42;
        s.patches[42].name = "mine".into();
        s.patches[42].speed_beats = 2.0;
        s.patches[42].rebuild();
        let bytes = write_state(&s);
        let back = parse_state(&bytes).expect("parses");
        assert_eq!(back.selected_key, 42);
        assert_eq!(back.sample_path, s.sample_path);
        assert_eq!(back.patches[42].name, "mine");
        assert_eq!(back.patches[42].wave_n, s.patches[42].wave_n);
        assert!(state_usable(&bytes));
        assert!(!state_usable(b"junk"));
        assert!(parse_state(b"").is_none());
        // truncated writes never panic
        for n in [0usize, 4, 20, 100, 1000] { let _ = parse_state(&bytes[..n.min(bytes.len())]); }
        // .spln preset
        let mut spln = Vec::new();
        spln.extend_from_slice(&4000i32.to_le_bytes());
        spln.extend_from_slice(&0i32.to_le_bytes());
        spln.extend_from_slice(&1i32.to_le_bytes());
        spln.extend_from_slice(&0.5f32.to_le_bytes()); spln.extend_from_slice(&0.5f32.to_le_bytes());
        spln.extend_from_slice(&0.0f32.to_le_bytes()); spln.extend_from_slice(&0.0f32.to_le_bytes());
        spln.extend_from_slice(&0.25f32.to_le_bytes()); spln.extend_from_slice(&0.75f32.to_le_bytes());
        // wave points (2), vol points (2), then mutes (0 entries but a count)
        let wave_bytes = {
            let mut tmp = Vec::new();
            for (x, y) in [(0.0f32, 0.0f32), (1.0, 1.0)] { let p = new_point(x, y); write_record(&mut tmp, &p); }
            tmp
        };
        spln.extend_from_slice(&2i32.to_le_bytes()); spln.extend_from_slice(&wave_bytes);
        spln.extend_from_slice(&2i32.to_le_bytes()); spln.extend_from_slice(&wave_bytes);
        spln.extend_from_slice(&0i32.to_le_bytes());
        let mut patch = Patch::default();
        assert!(apply_preset(&spln, &mut patch));
        assert_eq!(patch.spline_type, 1);
        assert!((patch.start - 0.25).abs() < 1e-6);
        assert!(patch.wave_n > 0);
        let before = patch.clone();
        assert!(!apply_preset(b"junk", &mut patch));
        assert_eq!(patch, before);
    }

    fn segment(typ: i32, x1: f32, y0: f32, y1: f32) -> Vec<Point> {
        let mut a = Point::default();
        a.typ = typ; a.x = 0.0; a.y = y0; a.tension = 0.5;
        let mut b = Point::default();
        b.x = x1; b.y = y1;
        vec![a, b]
    }

    #[test]
    fn table_builder_one_step_segments() {
        // round((x1 - x0) * 1023) == 1: every type writes its first value, even when the step count is 1
        let one = 1.0f32 / 1023.0;
        for typ in [1i32, 2, 4, 5, 6] {
            let mut t = vec![9.0f32; TABLE_CAPACITY];
            let mut n = 0;
            build_table(&segment(typ, one, 0.25, 0.75), &mut t, &mut n);
            assert_eq!(t[0], 0.25, "type {typ}");
            assert_eq!(n, 0); // one value written, w - 1 is 0
        }
        // tension 0.5 with two values: the C++ divides by (cnt - 2) = 0, so the second value clamps inf to 1
        let mut t = vec![9.0f32; TABLE_CAPACITY];
        let mut n = 0;
        build_table(&segment(6, 2.0 / 1023.0, 0.0, 0.4), &mut t, &mut n);
        assert_eq!((t[0], t[1]), (0.0, 1.0));
        // the full segment: the cosine and sine quarters end on y1; the ease-in quarter ends halfway
        for typ in [2i32, 4] {
            let mut t = vec![0.0f32; TABLE_CAPACITY];
            let mut n = 0;
            build_table(&segment(typ, 1.0, 0.2, 0.8), &mut t, &mut n);
            assert_eq!(n, 1022);
            assert!((t[1022] - 0.8).abs() < 1e-5, "type {typ}: {}", t[1022]);
        }
        let mut t = vec![0.0f32; TABLE_CAPACITY];
        let mut n = 0;
        build_table(&segment(5, 1.0, 0.2, 0.8), &mut t, &mut n);
        assert!((t[1022] - 0.5).abs() < 1e-5, "type 5: {}", t[1022]);
        // silence writes zeros; type 0 writes nothing
        let mut t = vec![9.0f32; TABLE_CAPACITY];
        let mut n = 0;
        build_table(&segment(8, 1.0, 0.5, 0.5), &mut t, &mut n);
        assert!(t[..1023].iter().all(|&v| v == 0.0));
        let mut t2 = vec![9.0f32; TABLE_CAPACITY];
        build_table(&segment(0, 1.0, 0.5, 0.5), &mut t2, &mut n);
        assert_eq!(n, 0);
        assert!(t2.iter().all(|&v| v == 9.0));
    }

    fn header(version: i32, selected: i32, path: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&1000i32.to_le_bytes());
        v.extend_from_slice(&((path.len() + 12) as i32).to_le_bytes());
        v.extend_from_slice(&version.to_le_bytes());
        v.extend_from_slice(&selected.to_le_bytes());
        v.extend_from_slice(&(path.len() as i32).to_le_bytes());
        v.extend_from_slice(path);
        v
    }

    #[test]
    fn state_records_and_bad_sizes() {
        // the version word is dropped: an older 1000001 header reads the same
        for version in [1000001i32, 1000005] {
            let mut b = header(version, 42, b"a\0b");
            b.extend_from_slice(&3000i32.to_le_bytes());
            b.extend_from_slice(&0i32.to_le_bytes());
            let s = parse_state(&b).unwrap();
            assert_eq!((s.selected_key, s.sample_path.as_str()), (42, "a"));
        }
        // no 3000 terminator is still a state once the header was read
        assert!(parse_state(&header(1000005, 1, b"x")).is_some());
        // 3000 before the header: none
        assert!(parse_state(&[0xD8, 0x0B, 0, 0, 0, 0, 0, 0]).is_none());
        // a negative path length (as usize: huge) fails
        let mut b = header(1000005, 0, b"");
        b[16..20].copy_from_slice(&(-1i32).to_le_bytes());
        assert!(parse_state(&b).is_none());
        // a zone key outside 0..119 fails
        for key in [-1i32, 120] {
            let mut b = header(1000005, 0, b"");
            b.extend_from_slice(&2000i32.to_le_bytes());
            b.extend_from_slice(&0i32.to_le_bytes());
            b.extend_from_slice(&key.to_le_bytes());
            b.extend_from_slice(&[0u8; 32]);
            assert!(parse_state(&b).is_none(), "key {key}");
        }
        // an unknown tag with a negative or oversized size fails
        let mut b = header(1000005, 0, b"");
        b.extend_from_slice(&9999i32.to_le_bytes());
        b.extend_from_slice(&(-1i32).to_le_bytes());
        assert!(parse_state(&b).is_none());
        let mut b = header(1000005, 0, b"");
        b.extend_from_slice(&9999i32.to_le_bytes());
        b.extend_from_slice(&100i32.to_le_bytes());
        assert!(parse_state(&b).is_none());
        // a zero size is skipped
        let mut b = header(1000005, 0, b"");
        b.extend_from_slice(&9999i32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&3000i32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        assert!(parse_state(&b).is_some());
    }

    #[test]
    fn preset_fields_and_fallbacks() {
        let mut patch = Patch::default();
        patch.mutes = vec![Mute { on: false, at: 0.5 }];
        assert!(!apply_preset(&[], &mut patch));
        let mut wrong = 4001i32.to_le_bytes().to_vec();
        wrong.extend_from_slice(&[0u8; 40]);
        assert!(!apply_preset(&wrong, &mut patch));
        // a valid header, one wave and one volume point, no mute list: the mutes are cleared
        let mut spln = Vec::new();
        spln.extend_from_slice(&4000i32.to_le_bytes());
        spln.extend_from_slice(&0i32.to_le_bytes());
        spln.extend_from_slice(&2i32.to_le_bytes()); // spline type
        for k in [0.0f32, 1.0, 0.0, 1.0, 0.25, 0.75] { spln.extend_from_slice(&k.to_le_bytes()); }
        let mut pts = Vec::new();
        pts.extend_from_slice(&1i32.to_le_bytes());
        write_record(&mut pts, &new_point(0.0, 0.5));
        spln.extend_from_slice(&pts);
        spln.extend_from_slice(&pts);
        let mut p = patch.clone();
        assert!(apply_preset(&spln, &mut p));
        assert!(p.mutes.is_empty());
        assert_eq!(p.spline_type, 2);
        // knob 0 / 1 map to the C++ ends
        assert_eq!((speed_from_knob(0.0, false), speed_from_knob(1.0, false)), (0.125, 8.0));
        assert_eq!((speed_from_knob(0.0, true), speed_from_knob(1.0, true)), (0.25, 4.0));
        assert_eq!((attack_from_knob(0.0), attack_from_knob(1.0)), (1.0, 500.0));
        assert_eq!((release_from_knob(0.0), release_from_knob(1.0)), (1.0, 1000.0));
        // a truncated point list leaves the patch untouched
        let before = patch.clone();
        let mut short = spln.clone();
        short.truncate(spln.len() - 61);
        assert!(!apply_preset(&short, &mut patch));
        assert_eq!(patch, before);
    }

    #[test]
    fn knobs_invert() {
        for (v, abs) in [(4.0f32, false), (0.125, false), (8.0, false), (1.0, true), (4.0, true)] {
            let back = speed_from_knob(knob_from_speed(v, abs), abs);
            assert!((back - v).abs() < 1e-4, "{v} -> {back}");
        }
        assert!((attack_from_knob(knob_from_attack(250.0)) - 250.0).abs() < 1e-3);
        assert!((release_from_knob(knob_from_release(500.0)) - 500.0).abs() < 1e-3);
    }
}
