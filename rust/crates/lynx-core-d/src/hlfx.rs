//! Exact Maximus preset building (model part of `src/core/HarmlessFx.cpp`, namespace `hlfx`):
//! state layout, v1/v2 -> v3 conversion, the 8 curves, per-band gain/saturation tables.
//! The DSP processor stays in the DSP crates.

pub(crate) fn i32_at(d: &[u8], o: usize) -> i32 {
    if o + 4 <= d.len() { i32::from_le_bytes(d[o..o + 4].try_into().unwrap()) } else { 0 }
}
pub(crate) fn f32_at(d: &[u8], o: usize) -> f32 {
    f32::from_bits(i32_at(d, o) as u32)
}
pub(crate) fn f64_at(d: &[u8], o: usize) -> f64 {
    if o + 8 <= d.len() { f64::from_le_bytes(d[o..o + 8].try_into().unwrap()) } else { 0.0 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MaximusBuild {
    #[default]
    Shared,
    Soundgoodizer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CurvePoint {
    pub dx: f64,
    pub y: f32,
    pub tension: f32,
    pub ty: u8,
}

#[derive(Clone, Debug)]
struct Point {
    dx: f64,
    y: f32,
    tension: f32,
    q: f32,
    b: f32,
    c: f32,
    ty: i32,
    sign: i32,
}

fn make_point(dx: f64, y: f64, ten: f32, ty: i32, first: bool) -> Point {
    let mut pt = Point {
        dx: if dx.is_finite() && dx > 0.0 { dx } else { 0.0 },
        y: if y.is_finite() { y as f32 } else { 0.0 },
        tension: if ten.is_finite() { ten } else { 0.0 },
        q: 0.0,
        b: 0.0,
        c: 0.0,
        ty,
        sign: 0,
    };
    pt.sign = if pt.tension == 0.0 { 0 } else if pt.tension < 0.0 { -1 } else { 1 };
    if !first {
        if pt.ty < 2 {
            let mut q = ((pt.tension as f64).abs() * 1000001.0f64.ln()).exp() - 1.0;
            q = q as f32 as f64;
            if pt.tension < 0.0 {
                q = -q;
            }
            pt.q = q as f32;
            if pt.q != 0.0 {
                pt.b = (1.0 / (pt.q as f64).abs()) as f32;
                pt.c = ((pt.q as f64).abs() + 1.0).ln() as f32;
            }
        }
        if (pt.ty == 0 || pt.ty == 7) && pt.tension == 0.0 {
            pt.sign = 2;
        }
    }
    pt
}

struct Curve {
    p: Vec<Point>,
    idx: usize,
    t: f64,
    rate: f64,
    y0: f64,
    dy: f64,
}

impl Curve {
    fn new(p: Vec<Point>) -> Self {
        Self { p, idx: 0, t: 0.0, rate: 0.0, y0: 0.0, dy: 0.0 }
    }
    fn supported(&self) -> bool {
        !self.p.is_empty() && self.p[1..].iter().all(|pt| pt.ty == 0 || pt.ty == 7)
    }
    fn start(&mut self) {
        self.idx = 0;
        self.y0 = self.p[0].y as f64;
        self.dy = 0.0;
        if self.p[0].dx == 0.0 {
            self.rate = 1.0;
            self.t = 1.0;
        } else {
            self.rate = 1.0 / self.p[0].dx;
            self.t = 0.0;
        }
    }
    fn step(&mut self, dx: f64) -> f64 {
        let n = self.p.len();
        self.t += dx * self.rate;
        while self.t >= 1.0 {
            let old = self.idx;
            self.t = if self.rate == 0.0 { dx } else { (self.t - 1.0) / self.rate };
            self.y0 = self.p[self.idx].y as f64;
            if self.idx < n - 1 {
                self.idx += 1;
            }
            self.dy = self.p[self.idx].y as f64 - self.y0;
            if old == self.idx {
                self.t = 0.0;
                self.rate = 0.0;
            } else if self.p[self.idx].dx <= 0.0 {
                self.rate = 1.0;
                self.t += 1.0;
            } else {
                self.rate = 1.0 / self.p[self.idx].dx;
                self.t *= self.rate;
            }
        }
        let mut s = self.t;
        let pt = &self.p[self.idx];
        if pt.sign != 2 {
            if pt.ty == 0 {
                if pt.q > 0.0 {
                    s = 1.0 - (((1.0 - s) * pt.c as f64).exp() - 1.0) * pt.b as f64;
                } else if pt.q < 0.0 {
                    s = ((s * pt.c as f64).exp() - 1.0) * pt.b as f64;
                }
            } else {
                let u = if pt.sign > 0 { 1.0 - s } else { s };
                let u3 = u * u * u;
                s -= (u3 * u3 - u) * pt.tension as f64;
            }
        }
        self.y0 + s * self.dy
    }
}

fn read_curve(d: &[u8], pos: &mut usize) -> Option<Vec<Point>> {
    let n = i32_at(d, *pos + 8);
    if n < 1 || n > 4096 || *pos + 12 + 24 * n as usize + 20 > d.len() {
        return None;
    }
    let mut pts = Vec::with_capacity(n as usize);
    for k in 0..n {
        let at = *pos + 12 + 24 * k as usize;
        pts.push(make_point(f64_at(d, at), f64_at(d, at + 8), f32_at(d, at + 16), d[at + 20] as i32, k == 0));
    }
    *pos += 12 + 24 * n as usize + 20;
    Some(pts)
}

fn header_version(d: &[u8]) -> u32 {
    let h = i32_at(d, 0) as u32;
    if h > 0xFFFF { h >> 16 } else { h }
}

fn block_size(version: u32) -> usize {
    if version >= 7 {
        0x1FA
    } else if version == 6 {
        0x1F9
    } else if version == 5 {
        0x1F5
    } else if version == 4 {
        0x1F1
    } else {
        0x1EE
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub gain: Vec<f32>,
    pub size: usize,
    pub end: f64,
    pub peak: f64,
    pub sat: Vec<f32>,
    pub sat_out: f32,
    pub sat_in: f32,
    pub sat_b: i32,
    pub sat_t: f32,
    pub sat_r: f32,
    pub sat_k: f32,
    pub mode: i32,
    pub rms: bool,
    pub pre: f32,
    pub post: f32,
    pub g20: f32,
    pub matrix: [f32; 4],
}

impl Default for Band {
    fn default() -> Self {
        Self {
            gain: Vec::new(),
            size: 0,
            end: 0.0,
            peak: 1.0,
            sat: Vec::new(),
            sat_out: 0.0,
            sat_in: 0.0,
            sat_b: 0,
            sat_t: 0.0,
            sat_r: 1.0,
            sat_k: 1.0,
            mode: 3,
            rms: false,
            pre: 1.0,
            post: 1.0,
            g20: 1.0,
            matrix: [1.0, 1.0, 0.0, 0.0],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaximusPreset {
    pub p: [i32; 59],
    pub oversampling: i32,
    pub scale: f32,
    pub band: [Band; 4],
    pub valid: bool,
    pub legacy_fir: bool,
    pub linear_phase_split: bool,
    pub build: MaximusBuild,
}

impl Default for MaximusPreset {
    fn default() -> Self {
        Self {
            p: [0; 59],
            oversampling: 0,
            scale: 0.975,
            band: std::array::from_fn(|_| Band::default()),
            valid: false,
            legacy_fir: false,
            linear_phase_split: false,
            build: MaximusBuild::Shared,
        }
    }
}

pub fn l7(v: i32) -> f32 {
    let x = v as f32 * 0.001;
    if x == 1.0 {
        return 1.0;
    }
    (((x * (7.0f32.ln())) as f64).exp() - 1.0) as f32 * (1.0f32 / 6.0) as f64 as f32
}

fn build_gain_table(curve: &mut Curve, scale: f32, b: &mut Band, soundgoodizer: bool) {
    curve.start();
    b.gain.clear();
    b.gain.resize(32770, 0.0);
    let dv9 = 0.5 / 3.0f64.ln();
    let dv10 = 3.0f64.ln() * 2.0;
    let mut prev = 0.0;
    let mut mx = 0.0f64;
    let mut last_ok = 0usize;
    let mut last = 0.0;
    let mut out = 0.0;
    for i in 0..32769usize {
        let lv = (i.max(1)) as f64;
        let c = (lv * 0.0001220703125 * 2.0 + 1.0).ln() * dv9;
        let y = curve.step(c - prev);
        prev = c;
        let half = if soundgoodizer { 0.48750001192092896 } else { scale as f64 * 0.5 };
        out = ((y * dv10).exp() - 1.0) * half;
        let (mut idx, mut keep) = (i, out);
        if soundgoodizer {
            if (out - 0.975).abs() < 5.960464477539063e-08 {
                out = 0.975;
                idx = last_ok;
                keep = last;
            }
        } else if (out - scale as f64).abs() < 5.960464477539063e-08 {
            out = scale as f64;
            idx = last_ok;
        }
        mx = mx.max(out);
        b.gain[i] = (out / (lv * 0.0001220703125)) as f32;
        last_ok = idx;
        last = keep;
    }
    b.gain[last_ok + 1] = b.gain[last_ok];
    b.gain.truncate(last_ok + 2);
    b.size = last_ok;
    if soundgoodizer {
        b.end = last;
        b.peak = mx / 0.9750000238418579;
    } else {
        b.end = out;
        b.peak = mx / scale as f64;
    }
}

fn build_saturation(thr: i32, ceil: f32, top: f64, b: &mut Band, soundgoodizer: bool) {
    let p = {
        let inner = ((thr as f32 * -0.1) + 1.0f32).ln() as f64 / 101.0f64.ln();
        (20.0f32 - (inner as f32 * 19.0f32)) as f64
    };
    let ip = 1.0 / p;
    let d = if ceil > 0.0 { top / (ceil as f64 * 65536.0) } else { 1.0 };
    let norm = 1.0 / ((d * 65536.0).powf(p).atan()).powf(ip);
    b.sat.clear();
    b.sat.resize(65538, 0.0);
    for i in 0..=65536usize {
        let mut v = ((i as f64 * d).powf(p).atan()).powf(ip) * norm;
        if soundgoodizer {
            let q = (v * 32767.0).round().clamp(-32767.0, 32767.0);
            b.sat[i] = q as f32;
            continue;
        }
        if v < 5.960464477539063e-08 {
            v = 0.0;
        }
        b.sat[i] = v as f32;
    }
    b.sat[65537] = b.sat[65536];
    b.sat_out = if soundgoodizer { (ceil as f64 * 3.0517578125e-05) as f32 } else { ceil };
    b.sat_in = if top > 0.0 { (1.0 / top) as f32 } else { 0.0 };
}

pub fn maximus_state_from_fst(b: &[u8]) -> Option<Vec<u8>> {
    if b.len() < 22 || &b[0..4] != b"FLhd" {
        return None;
    }
    let mut pos = 8 + i32_at(b, 4).max(0) as usize;
    if pos + 8 > b.len() || &b[pos..pos + 4] != b"FLdt" {
        return None;
    }
    pos += 8;
    while pos < b.len() {
        let id = b[pos];
        pos += 1;
        let mut len: usize = 0;
        if id < 64 {
            len = 1;
        } else if id < 128 {
            len = 2;
        } else if id < 192 {
            len = 4;
        } else {
            let mut shift = 0u32;
            while pos < b.len() {
                let c = b[pos];
                pos += 1;
                len |= ((c & 0x7F) as usize) << shift;
                shift += 7;
                if c & 0x80 == 0 || shift > 28 {
                    break;
                }
            }
        }
        if pos + len > b.len() {
            return None;
        }
        if id == 0xD5 {
            return Some(b[pos..pos + len].to_vec());
        }
        pos += len;
    }
    None
}

fn pre_v3_as_v3(d: &[u8], version: i32) -> Vec<u8> {
    let last = if version < 2 { 0xE5usize } else { 0xE6 };
    let read = 0x18 + 0xD0 + 0x18 + last;
    if d.len() < 4 + read {
        return Vec::new();
    }
    let mut v = Vec::with_capacity(d.len() + 8);
    v.extend_from_slice(&[3, 0, 0, 0]);
    v.extend_from_slice(&d[4..4 + 0x18]);
    v.extend_from_slice(&[0, 0x80, 0, 0]);
    v.extend_from_slice(&d[4 + 0x18..4 + 0x18 + 0xD0 + 0x18]);
    v.extend_from_slice(&[0, 0x80, 0, 0]);
    v.extend_from_slice(&d[4 + 0x18 + 0xD0 + 0x18..4 + read]);
    if last == 0xE5 {
        v.push(0);
    }
    v.extend_from_slice(&d[4 + read..]);
    v
}

pub fn maximus_state_as_v3(d: &[u8]) -> Vec<u8> {
    let version = header_version(d);
    if !(1..3).contains(&version) {
        return d.to_vec();
    }
    let v = pre_v3_as_v3(d, version as i32);
    if v.is_empty() { d.to_vec() } else { v }
}

pub fn make_maximus_preset(original: &[u8], build: MaximusBuild) -> Option<MaximusPreset> {
    let version0 = header_version(original);
    let converted: Vec<u8>;
    let d: &[u8] = if (1..3).contains(&version0) {
        converted = pre_v3_as_v3(original, version0 as i32);
        if converted.is_empty() {
            return None;
        }
        &converted
    } else {
        original
    };
    let sgz = build == MaximusBuild::Soundgoodizer;
    if sgz && i32_at(d, 0) as u32 > 13 {
        return None;
    }
    if d.len() < 0x1FE + 12 {
        return None;
    }
    let mut m = MaximusPreset { build, ..Default::default() };
    let version = header_version(d);
    if version < 3 {
        return None;
    }
    let block = block_size(version);
    if d.len() < 4 + block {
        return None;
    }
    let byte_at = |at: usize| if at < 4 + block { d[at] as i32 } else { 0 };
    for i in 0..59 {
        m.p[i] = i32_at(d, 4 + 4 * i);
    }
    m.oversampling = byte_at(0x1F4) | (byte_at(0x1F5) << 8) | (byte_at(0x1F6) << 16) | (byte_at(0x1F7) << 24);
    if !(0..=1).contains(&m.oversampling) {
        return None;
    }
    if byte_at(0x1FC) != 0 {
        return None;
    }
    m.legacy_fir = byte_at(0x1FD) != 0;
    let solo = byte_at(0x1EF) != 0;
    let solo_band = i32_at(d, 0x1E0);
    let mut pos = 4 + block;
    if version >= 14 {
        if pos + 8 >= d.len() {
            return None;
        }
        if d[pos + 8] & 0x40 != 0 {
            m.scale = 1.0;
        }
        m.linear_phase_split = d[pos + 8] & 0x01 != 0;
        pos += 9 + 20;
    }
    if version >= 15 {
        pos += 4;
    }
    let mut env: Vec<Vec<Point>> = Vec::with_capacity(8);
    for _ in 0..8 {
        env.push(read_curve(d, &mut pos)?);
    }
    let p = m.p;
    for b in 0..4usize {
        let q = |j: usize| p[13 * b + j];
        let mode = q(7);
        let band = &mut m.band[b];
        band.pre = l7(q(8));
        band.post = l7(q(9));
        let sep = q(10) as f32 * 0.001;
        if sep != 0.0 {
            let mut s = if sep < 0.0 {
                sep
            } else {
                (((sep as f64 * 5.0f64.ln()).exp() - 1.0) * 0.25) as f32
            };
            s = s.min(1.0);
            let h = s * 0.5;
            band.matrix = [1.0 - h, 1.0 - h, h, h];
        }
        let mut curve = Curve::new(env[2 * b].clone());
        if !curve.supported() {
            return None;
        }
        let scale = m.scale;
        build_gain_table(&mut curve, scale, band, sgz);
        band.g20 = band.pre * band.post * band.gain[0];
        band.mode = mode;
        if solo && solo_band != 3 && b as i32 != solo_band {
            band.mode = band.mode.max(if b == 3 { 1 } else { 2 });
        }
        band.rms = q(19) != 0;
        let thr = q(11);
        if thr < 0 {
            let top0 = if q(19) == 0 && mode < 1 { band.peak } else { 4.0 };
            let ceil = l7(q(12));
            let top = (top0 * band.post as f64).max(ceil as f64);
            build_saturation(thr, ceil, top, band, sgz);
        } else if thr > 0 {
            let ceil = l7(q(12));
            band.sat_b = 1;
            band.sat_t = (1.0f32 - thr as f32 * 0.001) * ceil;
            band.sat_r = ceil - band.sat_t;
            if band.sat_r <= 0.0 {
                band.sat_r = 1.5258789e-05;
            }
            band.sat_k = 1.0 / band.sat_r;
        }
    }
    m.valid = true;
    Some(m)
}

pub fn maximus_mix_parameter(preset: &MaximusPreset) -> i32 {
    preset.p[5]
}

fn envelope_span(d: &[u8], envelope: i32) -> Option<(usize, usize)> {
    if !(0..=7).contains(&envelope) || d.len() < 0x1FE + 12 {
        return None;
    }
    let version = header_version(d);
    if version < 3 {
        return None;
    }
    let mut pos = 4 + block_size(version);
    if version >= 14 {
        pos += 9 + 20;
    }
    if version >= 15 {
        pos += 4;
    }
    let mut start = pos;
    for _ in 0..=envelope {
        start = pos;
        read_curve(d, &mut pos)?;
    }
    Some((start, pos))
}

pub fn maximus_curve(d: &[u8], envelope: i32) -> Vec<CurvePoint> {
    let Some((start, _)) = envelope_span(d, envelope) else { return Vec::new() };
    let n = i32_at(d, start + 8).max(0) as usize;
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        let at = start + 12 + 24 * k;
        let dx = f64_at(d, at);
        let y = f64_at(d, at + 8);
        let ten = f32_at(d, at + 16);
        out.push(CurvePoint {
            dx: if dx.is_finite() && dx >= 0.0 { dx } else { 0.0 },
            y: if y.is_finite() { y as f32 } else { 0.0 },
            tension: if ten.is_finite() { ten } else { 0.0 },
            ty: d[at + 20],
        });
    }
    out
}

pub fn maximus_envelopes(d: &[u8]) -> Vec<Vec<(f64, f32)>> {
    if d.len() < 0x1FE + 12 {
        return Vec::new();
    }
    let version = header_version(d);
    if version < 3 {
        return Vec::new();
    }
    let mut pos = 4 + block_size(version);
    if version >= 14 {
        pos += 9 + 20;
    }
    if version >= 15 {
        pos += 4;
    }
    let mut out = Vec::new();
    for _ in 0..8 {
        match read_curve(d, &mut pos) {
            Some(pts) => out.push(pts.iter().map(|p| (p.dx, p.y)).collect()),
            None => return Vec::new(),
        }
    }
    out
}

pub fn with_maximus_curve(d: &[u8], envelope: i32, points: &[CurvePoint]) -> Vec<u8> {
    if points.is_empty() || points.len() > 4096 {
        return d.to_vec();
    }
    let Some((start, _)) = envelope_span(d, envelope) else { return d.to_vec() };
    let n = i32_at(d, start + 8).max(0) as usize;
    let mut out: Vec<u8> = d[..start + 8].to_vec();
    out.extend_from_slice(&(points.len() as i32).to_le_bytes());
    let mut next = 0usize;
    for (k, p) in points.iter().enumerate() {
        let mut rec_found: Option<usize> = None;
        for j in next..n {
            let rec = start + 12 + 24 * j;
            if f64_at(d, rec) == p.dx && f64_at(d, rec + 8) as f32 == p.y && f32_at(d, rec + 16) == p.tension && d[rec + 20] == p.ty {
                rec_found = Some(rec);
                next = j + 1;
                break;
            }
        }
        if let Some(rec) = rec_found {
            out.extend_from_slice(&d[rec..rec + 24]);
            continue;
        }
        out.extend_from_slice(&p.dx.to_le_bytes());
        out.extend_from_slice(&(p.y as f64).to_le_bytes());
        out.extend_from_slice(&p.tension.to_le_bytes());
        out.push(p.ty);
        out.push(0);
        out.push(0);
        let mut dir: u8 = if p.tension == 0.0 { 0 } else if p.tension < 0.0 { 0xFF } else { 1 };
        if k > 0 && (p.ty == 0 || p.ty == 7) && p.tension == 0.0 {
            dir = 2;
        }
        out.push(dir);
    }
    let trailer = start + 12 + 24 * n;
    out.extend_from_slice(&d[trailer..]);
    out
}

pub fn maximus_curve_type_supported(ty: i32) -> bool {
    ty == 0 || ty == 7
}

pub fn maximus_curve_shape(points: &[CurvePoint], n: i32) -> Vec<f32> {
    if points.is_empty() || n < 1 {
        return Vec::new();
    }
    let mut pts = Vec::with_capacity(points.len());
    for (k, p) in points.iter().enumerate() {
        if k > 0 && !maximus_curve_type_supported(p.ty as i32) {
            return Vec::new();
        }
        pts.push(make_point(p.dx, p.y as f64, p.tension, p.ty as i32, k == 0));
    }
    let mut curve = Curve::new(pts);
    curve.start();
    let mut out = Vec::with_capacity(n as usize + 1);
    let mut prev = 0.0;
    for i in 0..=n {
        let x = i as f64 / n as f64;
        out.push(curve.step(x - prev) as f32);
        prev = x;
    }
    out
}

pub fn with_maximus_params(mut state: Vec<u8>, params: &[(i32, i32)]) -> Vec<u8> {
    for &(index, value) in params {
        if (0..59).contains(&index) && 4 + 4 * index as usize + 4 <= state.len() {
            let o = 4 + 4 * index as usize;
            state[o..o + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_with_curves() -> Vec<u8> {
        // version 3 state: 4-byte header + 59 params + padding to block 0x1EE, then 8 curves x 2 points
        let mut d = vec![0u8; 4 + 0x1EE];
        d[0..4].copy_from_slice(&3i32.to_le_bytes());
        d[4 + 4 * 5..8 + 4 * 5].copy_from_slice(&777i32.to_le_bytes()); // mix
        for _ in 0..8 {
            d.extend_from_slice(&0i32.to_le_bytes()); // kind
            d.extend_from_slice(&3i32.to_le_bytes()); // map version
            d.extend_from_slice(&2i32.to_le_bytes()); // n
            for (dx, y) in [(0.0f64, 0.0f64), (1.0, 0.5)] {
                d.extend_from_slice(&dx.to_le_bytes());
                d.extend_from_slice(&y.to_le_bytes());
                d.extend_from_slice(&0.0f32.to_le_bytes());
                d.push(0);
                d.extend_from_slice(&[0, 0, 0]);
            }
            d.extend_from_slice(&[0u8; 20]);
        }
        d
    }

    #[test]
    fn maximus_preset_builds_and_curve_roundtrips() {
        let d = state_with_curves();
        let preset = make_maximus_preset(&d, MaximusBuild::Shared).unwrap();
        assert!(preset.valid);
        assert_eq!(preset.p[5], 777);
        assert_eq!(maximus_mix_parameter(&preset), 777);
        assert!(!preset.band[0].gain.is_empty());
        assert_eq!(preset.band[0].gain.len(), preset.band[0].size + 2);
        assert_eq!(maximus_envelopes(&d).len(), 8);
        let curve = maximus_curve(&d, 0);
        assert_eq!(curve.len(), 2);
        assert_eq!(curve[1].y, 0.5);
        let shape = maximus_curve_shape(&curve, 4);
        assert_eq!(shape.len(), 5);
        assert!((shape[4] - 0.5).abs() < 1e-6);
        // withMaximusCurve -> read back
        let mut pts = curve.clone();
        pts[1].y = 0.75;
        let edited = with_maximus_curve(&d, 0, &pts);
        assert_eq!(maximus_curve(&edited, 0)[1].y, 0.75);
        // unchanged write is bit-identical in length
        assert_eq!(with_maximus_curve(&d, 0, &curve).len(), d.len());
        // with params
        let edited = with_maximus_params(d.clone(), &[(5, 123), (99, 1)]);
        assert_eq!(i32_at(&edited, 4 + 20), 123);
        // v3 conversion is identity for v3, fst extraction
        assert_eq!(maximus_state_as_v3(&d), d);
        let mut fst = b"FLhd".to_vec();
        fst.extend_from_slice(&0i32.to_le_bytes());
        fst.extend_from_slice(&[0u8; 4]);
        fst.extend_from_slice(b"FLdt");
        fst.push(0xD5u8.wrapping_add(64)); // id >=192 would varint; use id<64 path instead below
        fst.truncate(fst.len() - 1);
        // build fst block: header 8 + name_len 0, then FLdt + u32? C++: pos=8+name, expects FLdt at pos, pos+=8
        let mut fst = b"FLhd".to_vec();
        fst.extend_from_slice(&0i32.to_le_bytes());
        fst.extend_from_slice(b"FLdt");
        fst.extend_from_slice(&[0u8; 4]);
        fst.push(63); // id<64 len=1 junk record
        fst.push(9);
        fst.push(0x40); // id 64..127 len=2
        fst.extend_from_slice(&[1, 2]);
        // 0xD5 is >=192: varint length
        fst.push(0xD5);
        fst.push(3); // len 3
        fst.extend_from_slice(&[7, 8, 9]);
        assert_eq!(maximus_state_from_fst(&fst), Some(vec![7, 8, 9]));
        assert!(make_maximus_preset(&[], MaximusBuild::Shared).is_none());
        let mut bad = d.clone();
        bad[0] = 2;
        assert!(make_maximus_preset(&bad, MaximusBuild::Shared).is_none() || bad.len() < 4 + 0xE5 + 4);
    }

    #[test]
    fn maximus_v1_to_v3_roundtrip_layout() {
        // v1 state: pieces 0x18, 0x8000-word, 0xD0+0x18, word, 0xE5 bytes, then curves unchanged
        let mut d = vec![0u8; 4];
        d[0..4].copy_from_slice(&1i32.to_le_bytes());
        d.extend_from_slice(&[0x11u8; 0x18]);
        d.extend_from_slice(&[0u8; 0xD0 + 0x18]);
        d.extend_from_slice(&[0x22u8; 0xE5]);
        d.extend_from_slice(&[0x33u8; 16]);
        let v3 = maximus_state_as_v3(&d);
        assert_eq!(i32_at(&v3, 0), 3);
        assert_eq!(v3.len(), d.len() + 8 + 1);
        assert_eq!(i32_at(&v3, 4 + 0x18), 0x8000);
        assert_eq!(&v3[4 + 0x18 + 4..4 + 0x18 + 4 + 3], &[0u8, 0, 0]);
        // second 0x8000 word position
        let second = 4 + 0x18 + 4 + 0xD0 + 0x18;
        assert_eq!(i32_at(&v3, second), 0x8000);
    }

    // Derived from HarmlessFx.cpp: only curve types 0 and 7 are played; bad input leaves the state as it is.
    #[test]
    fn maximus_curve_and_param_edges() {
        assert!(maximus_curve_type_supported(0) && maximus_curve_type_supported(7));
        for ty in [1, 2, 6, 8, -1] {
            assert!(!maximus_curve_type_supported(ty));
        }

        let d = state_with_curves();
        assert!(maximus_curve(&d, 8).is_empty()); // only 8 envelopes (0…7)
        assert!(maximus_curve(&[], 0).is_empty());
        let mut pts = maximus_curve(&d, 0);
        assert_eq!(maximus_curve_shape(&pts, 4).len(), 5);
        pts[1].ty = 1; // a segment type the engine does not play
        assert!(maximus_curve_shape(&pts, 4).is_empty());
        assert!(maximus_curve_shape(&[], 4).is_empty());
        assert!(maximus_curve_shape(&maximus_curve(&d, 0), 0).is_empty());

        assert_eq!(with_maximus_curve(&d, 0, &[]), d); // no points: unchanged
        assert_eq!(with_maximus_curve(&d, 8, &maximus_curve(&d, 0)), d); // bad envelope: unchanged

        let mut p = d.clone();
        p[4..8].copy_from_slice(&42i32.to_le_bytes());
        assert_eq!(i32_at(&with_maximus_params(p.clone(), &[(0, 9)]), 4), 9);
        assert_eq!(with_maximus_params(p.clone(), &[(-1, 9), (59, 9), (99, 9)]), p); // only 0…58 exist

        // a v1 state too short for its layout stays as it is
        let short = 1i32.to_le_bytes().to_vec();
        assert_eq!(maximus_state_as_v3(&short), short);
        // no FL data chunk
        let mut fst = b"FLhd".to_vec();
        fst.extend_from_slice(&0i32.to_le_bytes());
        fst.extend_from_slice(&[0u8; 10]);
        assert!(maximus_state_from_fst(&fst).is_none());
    }

    // Derived from HarmlessFx.cpp maximusCurveShape: the first point's type is not checked,
    // later ones are; a short state keeps its bytes.
    #[test]
    fn maximus_shape_first_point_and_short_state() {
        let d = state_with_curves();
        let mut pts = maximus_curve(&d, 0);
        pts[0].ty = 3; // the first point is the start: no segment type check
        assert_eq!(maximus_curve_shape(&pts, 4).len(), 5);
        assert_eq!(maximus_curve_shape(&pts, 1).len(), 2);
        pts[1].ty = 3;
        assert!(maximus_curve_shape(&pts, 4).is_empty());

        let short = vec![0u8; 6];
        assert_eq!(with_maximus_params(short.clone(), &[(0, 9)]), short);

        let mut fst = b"FLhd".to_vec();
        fst.extend_from_slice(&999i32.to_le_bytes()); // data chunk offset past the end
        fst.extend_from_slice(&[0u8; 14]);
        assert!(maximus_state_from_fst(&fst).is_none());
    }

    // Derived from HarmlessFx.cpp pre_v3_as_v3 / read_curve: v2 converts without the extra
    // padding byte, v3 is unchanged, old versions have no envelopes, bad point values read as 0.
    #[test]
    fn maximus_v2_conversion_and_curve_sanitising() {
        let mut d = 2i32.to_le_bytes().to_vec();
        d.extend_from_slice(&[0x11u8; 0x18]);
        d.extend_from_slice(&[0u8; 0xD0 + 0x18]);
        d.extend_from_slice(&[0x22u8; 0xE6]);
        d.extend_from_slice(&[0x33u8; 16]);
        let v3 = maximus_state_as_v3(&d);
        assert_eq!(i32_at(&v3, 0), 3);
        assert_eq!(v3.len(), d.len() + 8); // v2 has no padding byte
        assert_eq!(i32_at(&v3, 4 + 0x18), 0x8000);
        assert_eq!(i32_at(&v3, 4 + 0x18 + 4 + 0xD0 + 0x18), 0x8000);

        let state = state_with_curves();
        assert_eq!(maximus_state_as_v3(&state), state);
        let mut old = state.clone();
        old[0..4].copy_from_slice(&2i32.to_le_bytes());
        assert!(maximus_envelopes(&old).is_empty());
        assert!(maximus_envelopes(&[]).is_empty());

        let at = 4 + 0x1EE + 12; // the first point of the first curve
        let mut bad = state.clone();
        bad[at..at + 8].copy_from_slice(&f64::NAN.to_le_bytes());
        bad[at + 8..at + 16].copy_from_slice(&f64::INFINITY.to_le_bytes());
        bad[at + 16..at + 20].copy_from_slice(&f32::NAN.to_le_bytes());
        let curve = maximus_curve(&bad, 0);
        let p = &curve[0];
        assert_eq!((p.dx, p.y, p.tension), (0.0, 0.0, 0.0));
    }

    // Derived from HarmlessFx.cpp: one-point curves keep the trailer, a new point adds its
    // record, the id 128…191 records use a 4-byte length, and Soundgoodizer rejects v>13.
    #[test]
    fn maximus_curve_edit_and_fst_lengths() {
        let d = state_with_curves();
        let curve = maximus_curve(&d, 0);
        let one = with_maximus_curve(&d, 0, &curve[..1]);
        assert_eq!(maximus_curve(&one, 0).len(), 1);
        assert_eq!(one.len(), d.len() - 24); // one point fewer, the trailer kept

        let mut np = curve[1].clone();
        np.dx = 0.5;
        np.y = 0.9;
        np.ty = 7;
        let grown = with_maximus_curve(&d, 0, &[curve[0].clone(), np]);
        assert_eq!(maximus_curve(&grown, 0).len(), 2);
        assert_eq!(grown.len(), d.len());

        let mut v14 = d.clone();
        v14[0..4].copy_from_slice(&14i32.to_le_bytes());
        assert!(make_maximus_preset(&v14, MaximusBuild::Soundgoodizer).is_none());

        let mut fst = b"FLhd".to_vec();
        fst.extend_from_slice(&0i32.to_le_bytes());
        fst.extend_from_slice(b"FLdt");
        fst.extend_from_slice(&[0u8; 4]);
        fst.push(128); // id 128…191: a 4-byte length
        fst.extend_from_slice(&4u32.to_le_bytes());
        fst.extend_from_slice(&[1, 2, 3, 4]);
        assert!(maximus_state_from_fst(&fst).is_none()); // no 0xD5 record
        fst.push(0xD5); // id >= 192: a varint length
        fst.push(2);
        fst.extend_from_slice(&[7, 8]);
        assert_eq!(maximus_state_from_fst(&fst), Some(vec![7, 8]));
    }
}
