//! Port of the pure-logic surface of `src/core/Ogun.{h,cpp}` (Ogun and
//! Autogun): the zlib/DEFLATE reader and stored-block writer of
//! `core/Inflate.{h,cpp}` that the saved states use, the state reader
//! (`parseState`: version word, the version < 14 shorter P block rewritten
//! to today's image, comment forms, the 13 articulators with their curve
//! records, the 4 per-partial maps, the version < 6 logarithmic-axis map
//! resampling, and the round-190su refused-preset hash gate), the raw
//! parameter accessors (`ogunParam` / `ogunSetParam`, indices 64/65 being
//! the delay switches after P and 53 the reverb's low byte),
//! `ogunCurrentLayout` (a state below version 14 rewritten in version 14's
//! layout), `ogunLinksVelocity` and the usability checks.
//!
//! The point-curve evaluator (`Curve::valueAt` and its shape laws) is ported
//! as far as the reader needs it (the log-axis resampling); its sustain-level
//! weights serve the engine render, which is not ported. Not ported either:
//! `renderReference` (the inverse-FFT timbre engine) and `ogunFallbacks`
//! beyond the state gate (its list comes from the derived `Patch`). See
//! `PORTING.md`.

// ---------------------------------------------------------------------------------------------------------------
// zlib / DEFLATE (core/Inflate.{h,cpp})

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_count: i32,
    overrun: bool,
}

impl<'a> BitReader<'a> {
    fn bit(&mut self) -> i32 {
        if self.bit_count == 0 {
            if self.pos >= self.data.len() {
                self.overrun = true;
                return 0;
            }
            self.bit_buf = self.data[self.pos] as u32;
            self.pos += 1;
            self.bit_count = 8;
        }
        let b = (self.bit_buf & 1) as i32;
        self.bit_buf >>= 1;
        self.bit_count -= 1;
        b
    }

    fn bits(&mut self, n: i32) -> i32 {
        // n <= 16, LSB first
        let mut v = 0;
        for i in 0..n {
            v |= self.bit() << i;
        }
        v
    }
}

/// Canonical Huffman: count per length + symbols in order.
struct Huffman {
    count: [u16; 16],
    symbol: [u16; 320],
}

impl Huffman {
    fn build(&mut self, lengths: &[u8]) -> bool {
        self.count = [0; 16];
        for &l in lengths {
            self.count[l as usize] += 1;
        }
        self.count[0] = 0;
        let mut left: i32 = 1;
        for len in 1..16 {
            left = (left << 1) - self.count[len] as i32;
            if left < 0 {
                return false; // too many codes
            }
        }
        let mut offs = [0u16; 16];
        for len in 1..15 {
            offs[len + 1] = offs[len] + self.count[len];
        }
        for (i, &l) in lengths.iter().enumerate() {
            if l != 0 {
                self.symbol[offs[l as usize] as usize] = i as u16;
                offs[l as usize] += 1;
            }
        }
        true
    }

    fn decode(&self, input: &mut BitReader) -> i32 {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= input.bit();
            let c = self.count[len] as i32;
            if code - c < first {
                return self.symbol[(index + (code - first)) as usize] as i32;
            }
            index += c;
            first = (first + c) << 1;
            code <<= 1;
            if input.overrun {
                return -1;
            }
        }
        -1
    }
}

const LENGTH_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

fn inflate_block(input: &mut BitReader, out: &mut Vec<u8>, lit: &Huffman, dist: &Huffman, max_size: usize) -> bool {
    loop {
        let sym = lit.decode(input);
        if sym < 0 || input.overrun {
            return false;
        }
        if sym < 256 {
            if out.len() >= max_size {
                return false;
            }
            out.push(sym as u8);
            continue;
        }
        if sym == 256 {
            return true;
        }
        let li = (sym - 257) as usize;
        if li >= 29 {
            return false;
        }
        let length = (LENGTH_BASE[li] as usize) + (input.bits(LENGTH_EXTRA[li] as i32) as usize);
        let di = dist.decode(input);
        if di < 0 || di >= 30 {
            return false;
        }
        let distance = (DIST_BASE[di as usize] as usize) + (input.bits(DIST_EXTRA[di as usize] as i32) as usize);
        if distance > out.len() || out.len() + length > max_size || input.overrun {
            return false;
        }
        let from = out.len() - distance;
        for i in 0..length {
            let b = out[from + i];
            out.push(b);
        }
    }
}

/// Decompress a zlib stream (`data` starts at the zlib header 78 xx) or, with
/// `raw`, a DEFLATE stream. `max_size` caps the output. `None` if invalid
/// (the Adler-32 trailer is not checked, as in the C++).
pub fn inflate_zlib(data: &[u8], raw: bool, max_size: usize) -> Option<Vec<u8>> {
    let mut data = data;
    if !raw {
        if data.len() < 2 || (data[0] & 0x0f) != 8 || (((data[0] as usize) << 8) | data[1] as usize) % 31 != 0 || (data[1] & 0x20) != 0 {
            return None;
        }
        data = &data[2..];
    }
    let size = data.len();
    let mut input = BitReader { data, pos: 0, bit_buf: 0, bit_count: 0, overrun: false };
    let mut out: Vec<u8> = Vec::new();
    let mut last = false;
    while !last {
        last = input.bit() != 0;
        let typ = input.bits(2);
        if typ == 0 {
            // uncompressed
            input.bit_count = 0;
            if input.pos + 4 > size {
                return None;
            }
            let len = (data[input.pos] as usize) | ((data[input.pos + 1] as usize) << 8);
            let nlen = (data[input.pos + 2] as usize) | ((data[input.pos + 3] as usize) << 8);
            input.pos += 4;
            if (len ^ 0xffff) != nlen || input.pos + len > size || out.len() + len > max_size {
                return None;
            }
            out.extend_from_slice(&data[input.pos..input.pos + len]);
            input.pos += len;
        } else if typ == 1 {
            // fixed Huffman
            let mut l = [0u8; 288];
            for (i, v) in l.iter_mut().enumerate() {
                *v = if i < 144 { 8 } else if i < 256 { 9 } else if i < 280 { 7 } else { 8 };
            }
            let d = [5u8; 30];
            let mut lit = Huffman { count: [0; 16], symbol: [0; 320] };
            let mut dist = Huffman { count: [0; 16], symbol: [0; 320] };
            lit.build(&l);
            dist.build(&d);
            if !inflate_block(&mut input, &mut out, &lit, &dist, max_size) {
                return None;
            }
        } else if typ == 2 {
            // dynamic Huffman
            let hlit = (input.bits(5) + 257) as usize;
            let hdist = (input.bits(5) + 1) as usize;
            let hclen = (input.bits(4) + 4) as usize;
            if hlit > 286 || hdist > 30 {
                return None;
            }
            const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
            let mut cl = [0u8; 19];
            for i in 0..hclen {
                cl[ORDER[i]] = input.bits(3) as u8;
            }
            let mut clh = Huffman { count: [0; 16], symbol: [0; 320] };
            if !clh.build(&cl) {
                return None;
            }
            let mut lengths = [0u8; 320];
            let mut n = 0usize;
            while n < hlit + hdist {
                let sym = clh.decode(&mut input);
                if sym < 0 || input.overrun {
                    return None;
                }
                if sym < 16 {
                    lengths[n] = sym as u8;
                    n += 1;
                    continue;
                }
                let (value, repeat) = if sym == 16 {
                    if n == 0 {
                        return None;
                    }
                    (lengths[n - 1], 3 + input.bits(2) as usize)
                } else if sym == 17 {
                    (0u8, 3 + input.bits(3) as usize)
                } else {
                    (0u8, 11 + input.bits(7) as usize)
                };
                if n + repeat > hlit + hdist {
                    return None;
                }
                for _ in 0..repeat {
                    lengths[n] = value;
                    n += 1;
                }
            }
            let mut lit = Huffman { count: [0; 16], symbol: [0; 320] };
            let mut dist = Huffman { count: [0; 16], symbol: [0; 320] };
            if lengths[256] == 0 || !lit.build(&lengths[..hlit]) || !dist.build(&lengths[hlit..hlit + hdist]) {
                return None;
            }
            if !inflate_block(&mut input, &mut out, &lit, &dist, max_size) {
                return None;
            }
        } else {
            return None;
        }
        if input.overrun {
            return None;
        }
    }
    Some(out)
}

/// A zlib stream with stored (uncompressed) blocks: header, blocks, Adler-32.
pub fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = vec![0x78, 0x01];
    let mut i = 0usize;
    loop {
        let len = (data.len() - i).min(65535);
        let last = i + len >= data.len();
        out.push(if last { 1 } else { 0 });
        out.push((len & 0xff) as u8);
        out.push((len >> 8) as u8);
        out.push((!len & 0xff) as u8);
        out.push((!len >> 8) as u8);
        out.extend_from_slice(&data[i..i + len]);
        i += len;
        if i >= data.len() {
            break;
        }
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &c in data {
        a = (a + c as u32) % 65521;
        b = (b + a) % 65521;
    }
    let ad = (b << 16) | a;
    for s in [24, 16, 8, 0] {
        out.push((ad >> s) as u8);
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// state records (§1.3)

const CFG_ENV: i32 = 0x2d;
const CFG_LFO: i32 = 0x27;
const CFG_MAP: i32 = 0x20;
const ART_MODE: [i32; 13] = [0, 1, 1, 1, 0, 0, 0, 0, 0, 1, 0, 1, 1];
const ART_CENTRE: [f64; 13] = [0.0, 0.5, 0.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.5, 0.5];

/// One point of a shaping curve.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub dx: f64,
    pub y: f64,
    pub t: f64,
    pub mode: i32,
}

/// A stored point curve (C++ `CurveData`).
#[derive(Debug, Clone, PartialEq)]
pub struct CurveData {
    pub typ: i32,
    pub ver: i32,
    pub pts: Vec<Point>,
    pub flags: i32,
    pub enabled: i32,
    pub decay: i32,
    pub loop_: i32,
    pub sus: i32,
    pub cfg: i32,
    pub centre: f64,
}

impl Default for CurveData {
    fn default() -> Self {
        Self { typ: 0, ver: 0, pts: Vec::new(), flags: 0, enabled: 0, decay: -1, loop_: -1, sus: -1, cfg: 0, centre: 0.0 }
    }
}

/// One articulator's stored data (C++ `ArtData`).
#[derive(Debug, Clone, PartialEq)]
pub struct ArtData {
    pub base: f64,
    pub envamt: f64,
    pub lfoamt: f64,
    pub env: CurveData,
    pub lfo: CurveData,
    pub key: CurveData,
    pub vel: CurveData,
    pub x: CurveData,
    pub y: CurveData,
    pub adsr: [i32; 4],
    pub lfo_knobs: [i32; 4],
    pub lfo_extra: i32,
    pub mode: i32,
}

impl Default for ArtData {
    fn default() -> Self {
        Self {
            base: 0.0, envamt: 0.0, lfoamt: 0.0,
            env: CurveData::default(), lfo: CurveData::default(), key: CurveData::default(),
            vel: CurveData::default(), x: CurveData::default(), y: CurveData::default(),
            adsr: [0; 4], lfo_knobs: [0; 4], lfo_extra: 0, mode: 0,
        }
    }
}

/// A parsed Ogun/Autogun state (C++ `StateData`).
#[derive(Debug, Clone, PartialEq)]
pub struct StateData {
    pub version: i32,
    /// the (version-rewritten) body: the 256-byte P block, then the rest as stored
    pub body: Vec<u8>,
    /// the 64 raw parameters (the 256-byte block read as i32s)
    pub p: [i32; 64],
    /// the 3 bytes after P (the delay's tempo-sync / on switches live here)
    pub b358: [u8; 3],
    pub eqtype: [i32; 3],
    pub arts: [ArtData; 13],
    /// 13 forced, 14 impulse, 15 decay, 16 release
    pub maps: [CurveData; 4],
    /// as stored (bytes below version 18; empty from 18)
    pub comment: Vec<u8>,
    pub autogun: bool,
}

impl StateData {
    /// A byte of the plugin object at its plug offset (body = plug − 0x12c).
    pub fn byte(&self, plug_offset: i32) -> u8 {
        self.body[(plug_offset - 0x12c) as usize]
    }
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
    ok: bool,
}

impl<'a> Reader<'a> {
    fn need(&mut self, k: usize) -> bool {
        if !self.ok || self.i + k > self.b.len() {
            self.ok = false;
        }
        self.ok
    }
    fn i32(&mut self) -> i32 {
        if !self.need(4) {
            return 0;
        }
        let v = i32::from_le_bytes([self.b[self.i], self.b[self.i + 1], self.b[self.i + 2], self.b[self.i + 3]]);
        self.i += 4;
        v
    }
    fn f32v(&mut self) -> f32 {
        if !self.need(4) {
            return 0.0;
        }
        let v = f32::from_le_bytes([self.b[self.i], self.b[self.i + 1], self.b[self.i + 2], self.b[self.i + 3]]);
        self.i += 4;
        v
    }
    fn f64v(&mut self) -> f64 {
        if !self.need(8) {
            return 0.0;
        }
        let mut a = [0u8; 8];
        a.copy_from_slice(&self.b[self.i..self.i + 8]);
        self.i += 8;
        f64::from_le_bytes(a)
    }
    fn skip(&mut self, k: usize) {
        if self.need(k) {
            self.i += k;
        }
    }
    fn u8(&mut self) -> u8 {
        if !self.need(1) {
            return 0;
        }
        let v = self.b[self.i];
        self.i += 1;
        v
    }
}

fn read_curve(r: &mut Reader, c: &mut CurveData, cfg: i32, centre: f64) -> bool {
    c.cfg = cfg;
    c.centre = centre;
    c.typ = r.i32();
    c.ver = r.i32();
    let n = r.i32();
    if !r.ok || n < 0 || n > 100000 {
        return false;
    }
    c.pts.clear();
    let mut previous = 0.0f64; // a NaN level takes the previous point's (0 at the first)
    for _ in 0..n {
        let (dx, mut y) = if c.ver >= 2 {
            let dx = r.f64v();
            let y = (r.f64v() as f32) as f64;
            (dx, y)
        } else {
            ((r.f32v() as f64), (r.f32v() as f64))
        };
        if y.is_nan() {
            y = previous;
        }
        previous = y;
        let t = r.f32v() as f64;
        let mode = if c.ver >= 1 {
            let m = r.u8() as i32;
            r.skip(3); // arpeggio byte (cleared) + 2
            m
        } else {
            0
        };
        c.pts.push(Point { dx, y, t, mode });
    }
    c.flags = r.i32();
    c.enabled = r.i32();
    c.decay = r.i32();
    c.loop_ = r.i32();
    c.sus = r.i32();
    if cfg & 4 == 0 {
        c.decay = -1;
        c.loop_ = -1;
        c.sus = -1;
    }
    if cfg & 8 == 0 {
        c.decay = -1;
    }
    r.ok
}

/// FL 2026 factory presets of versions 0–9 whose sound the engine does not match yet
/// (round 190su's per-preset gate): read exactly, but refused. FNV-1a 64 of the state.
fn known_engine_mismatch(blob: &[u8]) -> bool {
    const HASHES: [u64; 12] = [
        0x47aee1c6d158445d, 0x957f9e1c98638b2f, 0xc100b171a6e50a05, 0xd63ab3cec092a7c2, 0xc203c820cb6976e2, 0x1b4b975f98e32700,
        0x94da3f7cf2958b97, 0xb617b7abd06fc44a, 0x6194646160b40d72, 0xb366e38c1d576ebb, 0xed67613f4938554f, 0xdd68b07ababaa4f2,
    ];
    let mut h: u64 = 0xcbf29ce484222325;
    for &x in blob {
        h = (h ^ x as u64).wrapping_mul(0x100000001b3);
    }
    HASHES.contains(&h)
}

/// An articulator as Ogun's loader resets one that an old version did not store
/// (REA_rodada190su §3): base 0, amounts 1, the default envelope (off), knobs
/// 128/128/0/128, the default LFO (off, speed 40898), flat maps at 1 (product
/// articulators) or 0.5 (sum articulators).
fn default_articulator(k: usize) -> ArtData {
    let c = ART_CENTRE[k];
    let pt = |dx: f64, y: f64, t: f64, mode: i32| Point { dx, y, t, mode };
    let t = 0.2f32 as f64;
    let mut a = ArtData::default();
    a.base = 0.0;
    a.envamt = 1.0;
    a.lfoamt = 1.0;
    a.env.typ = 1;
    a.env.ver = 3;
    a.env.cfg = CFG_ENV;
    a.env.centre = c;
    a.env.pts = vec![pt(0.0, 0.0, 0.0, 0), pt(0.75, 1.0, t, 0), pt(1.5, 0.5, t, 0), pt(0.25, 0.0, t, 0)];
    a.env.flags = 0;
    a.env.enabled = 0;
    a.env.decay = 1;
    a.env.loop_ = -1;
    a.env.sus = 2;
    a.adsr = [128, 128, 0, 128];
    a.lfo.typ = 2;
    a.lfo.ver = 3;
    a.lfo.cfg = CFG_LFO;
    a.lfo.centre = 0.5;
    a.lfo.pts = vec![pt(0.0, 0.5, 0.0, 0), pt(1.0, 0.5, 0.0, 0), pt(0.25, 1.0, 0.0, 0), pt(1.0, 0.5, 0.0, 0)];
    a.lfo.flags = 0;
    a.lfo.enabled = 0;
    a.lfo.decay = -1;
    a.lfo.loop_ = -1;
    a.lfo.sus = 2;
    a.lfo_knobs = [40898, 0, 0, 0];
    a.lfo_extra = 0;
    let level = if ART_MODE[k] == 1 { 0.5 } else { 1.0 };
    for m in [&mut a.key, &mut a.vel, &mut a.x, &mut a.y] {
        m.typ = 3;
        m.ver = 3;
        m.cfg = CFG_MAP;
        m.centre = c;
        m.pts = vec![pt(0.0, level, 0.0, 0), pt(1.0, level, 0.0, 0)];
        m.flags = 0;
        m.enabled = -1;
        m.decay = -1;
        m.loop_ = -1;
        m.sus = -1;
    }
    a.mode = ART_MODE[k];
    a
}

// ---------------------------------------------------------------------------------------------------------------
// the point-curve evaluator (§1.4), as far as the state reader uses it:
// build against a total length, the segment shape laws, and `valueAt`.
// (The sustain-level weights `w` of the C++ `coeffs` serve only the engine
// render and are not computed here.)

const K_PI: f64 = 3.141592653589793;
const TINY24: f64 = 5.960464477539063e-08; // 2^-24

fn f32r(x: f64) -> f64 {
    (x as f32) as f64
}

/// Delphi/Python round: half to even.
fn rnd(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// The loader's point insertion (FUN_007851b0): a point at x (absolute, within the
/// map), level y (float), tension 0, mode 0, placed before the first point past x;
/// its distance from the previous point is rounded to float.
fn insert_point(pts: &mut Vec<Point>, x: f64, y: f64) {
    let mut at = pts.len();
    let mut before = 0.0;
    if !pts.is_empty() {
        let mut t = pts[0].dx;
        before = t;
        for i in 1..pts.len() {
            let next = t + pts[i].dx;
            if x < next {
                at = i;
                before = t;
                break;
            }
            t = next;
            before = t;
        }
    }
    let mut p = Point::default();
    p.dx = f32r(x - before).max(0.0);
    p.y = f32r(y);
    pts.insert(at, p);
    if at + 1 < pts.len() {
        pts[at + 1].dx -= p.dx;
    }
}

/// The loader's clean-up of a map (FUN_00784a40 + FUN_00784bb0): an inner point on
/// a flat stretch is removed, its distance going to the next point.
fn drop_flat_points(pts: &mut Vec<Point>) {
    let n = pts.len();
    let mut drop = vec![false; n];
    for i in 1..n.saturating_sub(1) {
        drop[i] = pts[i - 1].y == pts[i].y && (pts[i + 1].y == pts[i].y || (pts[i + 1].mode == 2 && pts[i].mode == 2));
    }
    let mut out: Vec<Point> = Vec::new();
    let mut carry = 0.0;
    for i in 0..n {
        if drop[i] {
            carry += pts[i].dx;
            continue;
        }
        let mut p = pts[i];
        p.dx += carry;
        out.push(p);
        carry = 0.0;
    }
    *pts = out;
}

/// The evaluator subset the reader needs (C++ `Curve`, without the `w` weights).
struct Evaluator {
    centre: f64,
    dx: Vec<f64>,
    y: Vec<f64>,
    tt: Vec<f64>,
    mode: Vec<i32>,
    sign: Vec<i32>,
    k: Vec<[f64; 3]>,
}

impl Evaluator {
    /// Build with the map normalised to total `length` (C++ `build(cd, length)`).
    fn build(cd: &CurveData, length: f64) -> Self {
        let mut pts = cd.pts.clone();
        if length >= 0.0 {
            if pts.is_empty() {
                pts.push(Point::default());
            } else if pts[0].dx > 0.0 {
                let mut p0 = Point::default();
                p0.y = pts[0].y;
                pts.insert(0, p0);
            }
            let mut tot = 0.0;
            for p in &pts {
                tot += p.dx;
            }
            if tot > 0.0 {
                for p in &mut pts {
                    p.dx *= length / tot;
                }
            } else {
                let v = if pts.len() > 1 { length } else { 0.0 };
                if let Some(last) = pts.last_mut() {
                    last.dx = v;
                }
            }
        }
        if pts.is_empty() {
            pts.push(Point::default());
        }
        let mut ev = Evaluator {
            centre: cd.centre,
            dx: pts.iter().map(|p| p.dx).collect(),
            y: pts.iter().map(|p| f32r(p.y)).collect(),
            tt: pts.iter().map(|p| f32r(p.t)).collect(),
            mode: pts.iter().map(|p| p.mode).collect(),
            sign: Vec::new(),
            k: Vec::new(),
        };
        ev.coeffs();
        ev
    }

    fn coeffs(&mut self) {
        let n = self.dx.len() as i32;
        for d in &mut self.dx {
            if *d < 0.0 {
                *d = 0.0;
            }
        }
        self.sign = vec![0; n as usize];
        self.k = vec![[0.0, 0.0, 0.0]; n as usize];
        let ln1m = 1000001.0f64.ln();
        for i in 1..n {
            let ti = self.tt[i as usize];
            let m = self.mode[i as usize];
            let mut s: i32 = if ti == 0.0 { 0 } else if ti < 0.0 { -1 } else { 1 };
            let mut nn: i64 = 0;
            if (3..=6).contains(&m) {
                let v = f32r(1.0 - ti.abs() * 0.6);
                nn = rnd(f32r((v * ln1m).exp() - 1.0) * 0.001);
                if m == 3 && ti >= 0.0 {
                    nn += 1;
                }
            }
            let (mut k14, mut k18, mut k1c) = (0.0f64, 0.0f64, 0.0f64);
            if m == 6 {
                k14 = f32r(nn as f64 + 0.5);
                k18 = f32r(2.0 * K_PI);
                if nn == 0 && s > 0 {
                    s = 2;
                }
            } else if m < 2 {
                let mut q = f32r((f32r(ti.abs()) * ln1m).exp() - 1.0);
                q = if ti >= 0.0 { q } else { -q };
                k14 = q;
                if q != 0.0 {
                    k18 = f32r(1.0 / q.abs());
                    k1c = f32r((q.abs() + 1.0).ln());
                }
            } else if m == 3 {
                let sg = if ti < 0.0 { -1.0 } else { 1.0 };
                k1c = f32r(sg * 0.5);
                k14 = f32r((nn + 1) as f64);
                k18 = f32r(1.0 / f32r(k14 - sg));
            } else if m == 4 {
                k14 = f32r((nn + 1) as f64);
                k18 = f32r(1.0 / k14);
            } else if m == 5 {
                let sg = if ti < 0.0 { -1.0 } else { 1.0 };
                k1c = f32r(sg * 0.5);
                k14 = f32r(((nn + 1) * 2) as f64);
                k18 = f32r(2.0 * K_PI);
            } else if m == 7 || m == 8 {
                k14 = ti;
            } else if m == 9 {
                k14 = f32r(ti.abs());
            } else if m == 10 {
                let x6 = self.dx[i as usize].max(TINY24);
                let yi = self.y[i as usize];
                let j = (i - 1) as usize;
                let y9 = self.y[j];
                let mut x8 = y9;
                let mut x7 = 1.0f64;
                if self.mode[j] == 10 {
                    x7 = self.dx[j] / x6;
                    if j >= 1 {
                        x8 = self.y[j - 1];
                    }
                }
                let kk = i + 1;
                let (in1v, d19v) = if kk > n - 1 || self.mode[kk as usize] != 10 {
                    (yi, 1.0f64)
                } else {
                    (self.y[kk as usize], self.dx[kk as usize] / x6)
                };
                let d = yi - y9;
                if d.abs() >= TINY24 {
                    x8 = (x8 - y9) / d;
                    let d24 = x7.max(TINY24);
                    let d19m = d19v.max(TINY24);
                    let d26 = ((in1v - y9) / d - 1.0) / d19m;
                    let d21 = (-x8) / d24;
                    let mut a = 0.0f64;
                    if f32r(f32r(d26) * 1.0) > 0.0 {
                        let f25 = f32r(f32r(d19m) * 2.0 + 1.0);
                        let f18 = f32r(f32r(d19m) + 2.0);
                        a = f32r(f32r(f32r(d26) * f32r(f25 + f18)) / f32r(f32r(f25 * f32r(d26)) + f32r(f18 * 1.0)));
                    }
                    let mut b = 0.0f64;
                    if f32r(1.0 * f32r(d21)) > 0.0 {
                        let f18 = f32r(2.0 + f32r(d24));
                        let f25 = f32r(1.0 + f32r(d24) * 2.0);
                        b = f32r(f32r(1.0 * f32r(d21)) * f32r(f18 + f25) / f32r(f32r(f25 * f32r(d21)) + f32r(f18 * 1.0)));
                    }
                    k14 = a;
                    k18 = b;
                    k1c = f32r(1.0 - ti.abs());
                } else {
                    s = 2;
                }
            } else if m == 11 || m == 12 {
                let d = (ti.abs() * 0.9).max(1.52587890625e-05);
                let u = 1.0 - d;
                k14 = f32r(1.0 - u * u * u);
                k18 = f32r((1.0 - k14) / k14);
                k1c = k18;
                if s > 0 {
                    k18 = -k18;
                    k1c = f32r(k18 - 1.0);
                }
                if m == 12 {
                    k18 = f32r(k18 * 0.5);
                    k1c = f32r(k1c * 0.5);
                }
            }
            if (0..16).contains(&m) && ((0x1b83 >> m) & 1) != 0 && ti == 0.0 {
                s = 2;
            }
            self.sign[i as usize] = s;
            self.k[i as usize] = [k14, k18, k1c];
        }
    }

    fn size(&self) -> i32 {
        self.dx.len() as i32
    }

    fn val(&self, i: i32) -> f64 {
        if i < 0 || i >= self.size() {
            return 0.0;
        }
        self.y[i as usize] - self.centre
    }

    fn half01(x: f64, k14: f64, k18: f64, k1c: f64) -> f64 {
        if k14 == 0.0 {
            return x;
        }
        if k14 > 0.0 {
            return 1.0 - (((1.0 - x) * k1c).exp() - 1.0) * k18;
        }
        ((x * k1c).exp() - 1.0) * k18
    }

    fn shape(&self, i: i32, t: f64) -> f64 {
        let m = self.mode[i as usize];
        let s = self.sign[i as usize];
        let [k14, k18, k1c] = self.k[i as usize];
        if s == 2 {
            return t;
        }
        match m {
            7 => {
                let u = if s > 0 { 1.0 - t } else { t };
                let u3 = u * u * u;
                t - (u3 * u3 - u) * k14
            }
            0 => Self::half01(t, k14, k18, k1c),
            1 => {
                if t < 0.5 {
                    Self::half01(t * 2.0, k14, k18, k1c) * 0.5
                } else {
                    1.0 - Self::half01((1.0 - t) * 2.0, k14, k18, k1c) * 0.5
                }
            }
            2 => 0.0,
            3 => ((rnd(t * k14 - k1c) as f32) * (k18 as f32)) as f64,
            5 => (rnd(t * k14 - k1c) & 1) as f64,
            6 => {
                if s < 0 {
                    (((t * k14 + 0.75) * k18).sin() + 1.0) * 0.5
                } else {
                    let v = t * k14 - 0.5;
                    let r = rnd(v - 0.5) as f64;
                    ((v - r) * 2.0 - 1.0).abs()
                }
            }
            4 => {
                let v = t * k14 - 0.5;
                let r = rnd(v - 0.5) as f64;
                let mut d = (v - r) * 2.0 - 1.0;
                if s < 0 {
                    let a = 1.0 - d.abs();
                    d = (1.0 - a * a * a) * (if d >= 0.0 { 1.0 } else { -1.0 });
                } else {
                    d = d * d * d;
                }
                (r + d * 0.5 + 1.0) * k18
            }
            8 => {
                if t < 0.5 {
                    let x = t * 2.0;
                    let u = if s > 0 { 1.0 - x } else { x };
                    let u3 = u * u * u;
                    (x - (u3 * u3 - u) * k14) * 0.5
                } else {
                    let x = (1.0 - t) * 2.0;
                    let u = if s > 0 { 1.0 - x } else { x };
                    let u3 = u * u * u;
                    1.0 - (x - (u3 * u3 - u) * k14) * 0.5
                }
            }
            9 => {
                let g = if s < 1 { 1.0 - (t * 1.5707963705062866).cos() } else { (t * 1.5707963705062866).sin() };
                t - (t - g) * k14
            }
            10 => {
                let t2 = t * t;
                let t1 = t - 1.0;
                t + (((t2 * 3.0 - t2 * 2.0 * t) + t2 * t1 * k14 + t * t1 * t1 * k18) - t) * k1c
            }
            11 => {
                if s < 1 {
                    k18 / (1.0 - k14 * t) - k1c
                } else {
                    k18 / (1.0 - k14 * (1.0 - t)) - k1c
                }
            }
            12 => {
                if t < 0.5 {
                    if s < 1 {
                        k18 / (1.0 - k14 * t * 2.0) - k1c
                    } else {
                        k18 / (1.0 - k14 * (1.0 - t * 2.0)) - k1c
                    }
                } else {
                    let d = (1.0 - t) * 2.0;
                    if s < 1 {
                        (1.0 - k18 / (1.0 - k14 * d)) + k1c
                    } else {
                        (1.0 - k18 / (1.0 - k14 * (1.0 - d))) + k1c
                    }
                }
            }
            _ => 0.0,
        }
    }

    /// Sequential stepping + free evaluation (C++ `valueAt(x, 1.0)`).
    fn value_at(&self, x: f64) -> f64 {
        // seqStart(1.0)
        let mut idx = 0i32;
        let (mut r, mut t) = if self.dx[0] == 0.0 { (1.0, 1.0) } else { (1.0 / self.dx[0], 0.0) };
        let mut ys = self.val(0);
        let mut dl = 0.0f64;
        // seqStep(x)
        t = t + x * r;
        while t >= 1.0 {
            let old = idx;
            t = if r == 0.0 { x } else { (t - 1.0) / r };
            ys = self.val(idx);
            if idx < self.size() - 1 {
                idx += 1;
            }
            dl = self.val(idx) - ys;
            if old == idx {
                t = 0.0;
                r = 0.0;
            } else {
                let d = self.dx[idx as usize];
                if d <= 0.0 {
                    r = 1.0;
                    t = t + 1.0;
                } else {
                    r = 1.0 / d;
                    t = t * r;
                }
            }
        }
        if idx < 0 || idx >= self.size() {
            return 0.0;
        }
        ys + self.shape(idx, t) * dl
    }
}

/// A per-partial map of a state older than version 6 on today's logarithmic
/// partial axis (FUN_00864d00, REA_rodada190su §3): squeezed to the partials
/// Richness allows ((2^(P52−1) − 1)/32767), held at its last level, read at
/// partials 2^i (i = 0…15) as today's points at x = i/15.
fn log_axis_map(m: &mut CurveData, p52: i32) {
    let mut pts = m.pts.clone();
    if pts.is_empty() {
        pts.push(Point::default());
    } else if pts[0].dx > 0.0 {
        let mut p0 = Point::default();
        p0.y = pts[0].y;
        pts.insert(0, p0);
    }
    let mut total = 0.0;
    for p in &pts {
        total += p.dx;
    }
    if total > 0.0 {
        let inv = 1.0 / total;
        for p in &mut pts {
            p.dx *= inv;
        }
    } else {
        let v = if pts.len() > 1 { 1.0 } else { 0.0 };
        if let Some(last) = pts.last_mut() {
            last.dx = v;
        }
    }
    let squeeze = ((1i64 << ((p52 - 1) & 31)) - 1) as f64 / 32767.0;
    for p in &mut pts {
        p.dx *= squeeze;
    }
    let last_y = pts.last().map(|p| p.y).unwrap_or(0.0);
    insert_point(&mut pts, 1.0, last_y);
    drop_flat_points(&mut pts);
    let mut old = m.clone();
    old.pts = pts;
    old.centre = 0.0;
    let reading = Evaluator::build(&old, 1.0);
    let mut fresh: Vec<Point> = Vec::new();
    for i in 0..16 {
        let v = f32r(reading.value_at((1i64 << i) as f64 / 32767.0));
        insert_point(&mut fresh, i as f64 / 15.0, v);
    }
    drop_flat_points(&mut fresh);
    m.pts = fresh;
    m.ver = 3;
}

// ---------------------------------------------------------------------------------------------------------------
// the state reader (§1.3) and the raw-parameter accessors

const MAX_BLOB: usize = 16 << 20;

/// Read a state (C++ `parseState`): a u32 version word (the high word when the low
/// word is non-version data), then the zlib body. Versions 0…13 are rewritten to
/// today's 256-byte P image first; Autogun's versions start at 10.
pub fn parse_state(blob: &[u8], autogun: bool) -> Option<StateData> {
    if blob.len() < 8 {
        return None;
    }
    let vw = u32::from_le_bytes([blob[0], blob[1], blob[2], blob[3]]);
    let version = (if vw > 0xffff { vw >> 16 } else { vw }) as i32;
    if version < if autogun { 10 } else { 0 } || vw == 0x7fffffff || vw >= 0x130004 {
        return None;
    }
    if version < 10 && known_engine_mismatch(blob) {
        return None;
    }
    let mut body = inflate_zlib(&blob[4..], false, MAX_BLOB)?;
    if version < 14 {
        // versions 0…13: the loader sets the parameter bytes after today's block,
        // reads 12 bytes into P + 0 (8 below version 8: P[2] stays 0) and fewer bytes
        // than today into P + 12, and clears +0x226 (P + 0xfa) below version 14
        let v = version;
        let first = if v < 8 { 8usize } else { 12 };
        let n = 0xf4usize
            - if v < 1 { 1 } else { 0 }
            - if v < 2 { 3 } else { 0 }
            - if v < 7 { 1 } else { 0 }
            - if v < 9 { 16 } else { 0 }
            - if v < 11 { 1 } else { 0 }
            - if v < 12 { 1 } else { 0 }
            - if v < 13 { 6 } else { 0 };
        if body.len() < first + n {
            return None;
        }
        let mut image = vec![0u8; 0x100];
        image[0xe5] = 1;
        image[0xfc..0x100].copy_from_slice(&430i32.to_le_bytes());
        image[..first].copy_from_slice(&body[..first]);
        image[12..12 + n].copy_from_slice(&body[first..first + n]);
        image[0xfa] = 0;
        image.extend_from_slice(&body[first + n..]);
        body = image;
    }
    if body.len() < 0x100 + 3 + 12 {
        return None;
    }
    let mut s = StateData {
        version,
        body: Vec::new(),
        p: [0; 64],
        b358: [0; 3],
        eqtype: [0; 3],
        arts: std::array::from_fn(|_| ArtData::default()),
        maps: std::array::from_fn(|_| CurveData::default()),
        comment: Vec::new(),
        autogun,
    };
    for i in 0..64 {
        s.p[i] = i32::from_le_bytes([body[4 * i], body[4 * i + 1], body[4 * i + 2], body[4 * i + 3]]);
    }
    let mut r = Reader { b: &body, i: 0x100, ok: true };
    for slot in &mut s.b358 {
        *slot = r.u8();
    }
    for slot in &mut s.eqtype {
        *slot = r.i32();
    }
    if version < 18 {
        let n = r.i32();
        if n < 0 || !r.need(n as usize) {
            return None;
        }
        s.comment = body[r.i..r.i + n as usize].to_vec();
        r.skip(n as usize);
    } else {
        // comment: UTF-16 characters, count as one byte or 0xff + i32
        let mut v = r.u8() as usize;
        if v == 0xff {
            let n = r.i32();
            if n < 0 {
                return None;
            }
            v = n as usize;
        }
        r.skip(2 * v);
    }
    if autogun && version >= 19 {
        r.skip(4); // Autogun: the random-pad seed (user interface only)
    }
    for k in 0..13 {
        // not stored before version 4 (4 unison pitch, 5 unison phase) / 10 (11 rotation, 12 EQ shift)
        if (version < 4 && (k == 4 || k == 5)) || (version < 10 && (k == 11 || k == 12)) {
            s.arts[k] = default_articulator(k);
            continue;
        }
        let c = ART_CENTRE[k];
        r.i32(); // version
        s.arts[k].base = r.f32v() as f64;
        s.arts[k].envamt = r.f32v() as f64;
        s.arts[k].lfoamt = r.f32v() as f64;
        if !read_curve(&mut r, &mut s.arts[k].env, CFG_ENV, c) {
            return None;
        }
        for slot in &mut s.arts[k].adsr {
            *slot = r.i32();
        }
        if !read_curve(&mut r, &mut s.arts[k].lfo, CFG_LFO, 0.5) {
            return None;
        }
        for slot in &mut s.arts[k].lfo_knobs {
            *slot = r.i32();
        }
        let lfo_ver = s.arts[k].lfo.ver;
        s.arts[k].lfo_extra = if lfo_ver >= 3 { r.i32() } else { 0 };
        if !read_curve(&mut r, &mut s.arts[k].key, CFG_MAP, c)
            || !read_curve(&mut r, &mut s.arts[k].vel, CFG_MAP, c)
            || !read_curve(&mut r, &mut s.arts[k].x, CFG_MAP, c)
            || !read_curve(&mut r, &mut s.arts[k].y, CFG_MAP, c)
        {
            return None;
        }
        s.arts[k].mode = ART_MODE[k];
    }
    for (j, m) in s.maps.iter_mut().enumerate() {
        if version < 5 && j == 0 {
            // no Forced harmonics map before version 5: a flat line at 0
            *m = CurveData::default();
            m.typ = 3;
            m.ver = 3;
            m.cfg = CFG_MAP;
            m.enabled = -1;
            m.pts = vec![Point::default(), Point { dx: 1.0, ..Point::default() }];
            continue;
        }
        if !read_curve(&mut r, m, CFG_MAP, 0.0) {
            return None;
        }
    }
    if !r.ok {
        return None;
    }
    s.body = body;
    if version < 6 {
        // before version 6 the per-partial maps ran over a linear partial axis:
        // resample them on today's logarithmic one and switch it on
        let p52 = s.p[52];
        for j in if version < 5 { 1 } else { 0 }..4 {
            log_axis_map(&mut s.maps[j], p52);
        }
        s.body[0xe7] = 1; // +0x213: logarithmic partial axis
        for i in 0..64 {
            s.p[i] = i32::from_le_bytes([s.body[4 * i], s.body[4 * i + 1], s.body[4 * i + 2], s.body[4 * i + 3]]);
        }
    }
    Some(s)
}

/// True for an Ogun state the engine can read (`ogunStateUsable`).
pub fn ogun_state_usable(state: &[u8]) -> bool {
    parse_state(state, false).is_some()
}

/// True for an Autogun state the engine can read (`autogunStateUsable`).
pub fn autogun_state_usable(state: &[u8]) -> bool {
    parse_state(state, true).is_some()
}

/// True when the state leaves FL's link velocity on (byte +0x20a).
pub fn ogun_links_velocity(state: &[u8], autogun: bool) -> bool {
    match parse_state(state, autogun) {
        Some(s) => s.byte(0x20a) != 0,
        None => false,
    }
}

/// Index 53 is the reverb's on switch (P[53]'s low byte).
pub const OGUN_REVERB_ON_INDEX: i32 = 53;
/// The delay's tempo-sync switch (the byte after P).
pub const OGUN_DELAY_TEMPO_INDEX: i32 = 64;
/// The delay's on switch (the byte after P).
pub const OGUN_DELAY_ON_INDEX: i32 = 65;

/// Raw integer parameter `index` (0…63, plus the delay switches 64/65) of a state,
/// read from the inflated body as stored. `None` when unreadable or out of range.
pub fn ogun_param(state: &[u8], index: i32) -> Option<i32> {
    if index < 0 || index >= OGUN_DELAY_ON_INDEX + 1 || state.len() < 8 {
        return None;
    }
    let body = inflate_zlib(&state[4..], false, MAX_BLOB)?;
    if body.len() < 256 + 3 {
        return None;
    }
    if index >= 64 {
        return Some(body[256 + (index - OGUN_DELAY_TEMPO_INDEX) as usize] as i32);
    }
    if index == OGUN_REVERB_ON_INDEX {
        return Some((body[4 * 53] != 0) as i32);
    }
    let o = 4 * index as usize;
    Some(i32::from_le_bytes([body[o], body[o + 1], body[o + 2], body[o + 3]]))
}

/// Write `P[index]` (the state is re-wrapped as zlib with stored blocks, keeping its
/// version word). False if the state can't be read.
pub fn ogun_set_param(state: &mut Vec<u8>, index: i32, value: i32) -> bool {
    if index < 0 || index >= OGUN_DELAY_ON_INDEX + 1 || state.len() < 8 {
        return false;
    }
    let mut body = match inflate_zlib(&state[4..], false, MAX_BLOB) {
        Some(b) => b,
        None => return false,
    };
    if body.len() < 256 + 3 {
        return false;
    }
    if index >= 64 {
        body[256 + (index - OGUN_DELAY_TEMPO_INDEX) as usize] = (value != 0) as u8;
    } else if index == OGUN_REVERB_ON_INDEX {
        body[4 * 53] = (value != 0) as u8;
    } else {
        let o = 4 * index as usize;
        body[o..o + 4].copy_from_slice(&value.to_le_bytes());
    }
    let z = zlib_stored(&body);
    state.truncate(4);
    state.extend_from_slice(&z);
    true
}

/// A parsed state written in version 14's layout (every curve as a version-3 record).
fn write_version14(s: &StateData) -> Vec<u8> {
    fn put_curve(b: &mut Vec<u8>, c: &CurveData) {
        let i32p = |b: &mut Vec<u8>, x: i32| b.extend_from_slice(&x.to_le_bytes());
        i32p(b, c.typ);
        i32p(b, 3);
        i32p(b, c.pts.len() as i32);
        for p in &c.pts {
            b.extend_from_slice(&p.dx.to_le_bytes());
            b.extend_from_slice(&p.y.to_le_bytes());
            b.extend_from_slice(&(p.t as f32).to_le_bytes());
            b.extend_from_slice(&[p.mode as u8, 0, 0, 0]);
        }
        i32p(b, c.flags);
        i32p(b, c.enabled);
        i32p(b, c.decay);
        i32p(b, c.loop_);
        i32p(b, c.sus);
    }
    let mut b: Vec<u8> = s.body[..256].to_vec();
    b.extend_from_slice(&s.b358);
    for t in &s.eqtype {
        b.extend_from_slice(&t.to_le_bytes());
    }
    b.extend_from_slice(&(s.comment.len() as i32).to_le_bytes());
    b.extend_from_slice(&s.comment);
    for a in &s.arts {
        b.extend_from_slice(&3i32.to_le_bytes());
        for v in [a.base, a.envamt, a.lfoamt] {
            b.extend_from_slice(&(v as f32).to_le_bytes());
        }
        put_curve(&mut b, &a.env);
        for v in &a.adsr {
            b.extend_from_slice(&v.to_le_bytes());
        }
        put_curve(&mut b, &a.lfo);
        for v in &a.lfo_knobs {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&a.lfo_extra.to_le_bytes());
        put_curve(&mut b, &a.key);
        put_curve(&mut b, &a.vel);
        put_curve(&mut b, &a.x);
        put_curve(&mut b, &a.y);
    }
    for m in &s.maps {
        put_curve(&mut b, m);
    }
    let mut out = vec![14u8, 0, 0, 0];
    out.extend_from_slice(&zlib_stored(&b));
    out
}

/// A state of version 0…13 rewritten in version 14's layout, as Ogun's own loader
/// reads it; newer or unreadable states unchanged.
pub fn ogun_current_layout(state: &[u8]) -> Vec<u8> {
    let vw = if state.len() >= 8 {
        u32::from_le_bytes([state[0], state[1], state[2], state[3]])
    } else {
        0
    };
    let version = (if vw > 0xffff { vw >> 16 } else { vw }) as i32;
    if state.len() < 8 || version >= 14 {
        return state.to_vec();
    }
    let s = match parse_state(state, false) {
        Some(s) => s,
        None => return state.to_vec(),
    };
    if version < 10 {
        write_version14(&s)
    } else {
        // the parsed body is already in version 14's layout
        let mut out = vec![14u8, 0, 0, 0];
        out.extend_from_slice(&zlib_stored(&s.body));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // zlib with stored blocks, written independently of `zlib_stored` (as in tests.cpp
    // `ogunTestState`): header, stored blocks, Adler-32
    fn wrap_stored(version: u32, body: &[u8]) -> Vec<u8> {
        let mut s: Vec<u8> = version.to_le_bytes().to_vec();
        s.extend_from_slice(&[0x78, 0x01]);
        let mut i = 0usize;
        loop {
            let len = (body.len() - i).min(65535);
            let last = i + len >= body.len();
            s.push(if last { 1 } else { 0 });
            s.push((len & 0xff) as u8);
            s.push((len >> 8) as u8);
            s.push(((!len) & 0xff) as u8);
            s.push(((!len) >> 8) as u8);
            s.extend_from_slice(&body[i..i + len]);
            i += len;
            if last {
                break;
            }
        }
        let (mut a1, mut a2) = (1u32, 0u32);
        for &c in body {
            a1 = (a1 + c as u32) % 65521;
            a2 = (a2 + a1) % 65521;
        }
        s.extend_from_slice(&((a2 << 16) | a1).to_be_bytes());
        s
    }

    fn og_curve(body: &mut Vec<u8>, typ: i32, ver: i32, pts: &[(f64, f64, f32)], enabled: i32) {
        body.extend_from_slice(&typ.to_le_bytes());
        body.extend_from_slice(&ver.to_le_bytes());
        body.extend_from_slice(&(pts.len() as i32).to_le_bytes());
        for &(dx, y, t) in pts {
            if ver >= 2 {
                body.extend_from_slice(&dx.to_le_bytes());
                body.extend_from_slice(&y.to_le_bytes());
            } else {
                body.extend_from_slice(&(dx as f32).to_le_bytes());
                body.extend_from_slice(&(y as f32).to_le_bytes());
            }
            body.extend_from_slice(&t.to_le_bytes());
            if ver >= 1 {
                body.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
        for h in [0, enabled, -1, -1, -1] {
            body.extend_from_slice(&h.to_le_bytes());
        }
    }

    fn og_art(body: &mut Vec<u8>, ver: i32, base: f32, lfoamt: f32, volume: bool) {
        body.extend_from_slice(&1i32.to_le_bytes());
        body.extend_from_slice(&base.to_le_bytes());
        body.extend_from_slice(&1.0f32.to_le_bytes());
        body.extend_from_slice(&lfoamt.to_le_bytes());
        if volume {
            og_curve(body, 1, ver, &[(0.0, 0.0, 0.0), (0.005, 1.0, 0.0), (0.3, 0.6, 0.0), (0.2, 0.0, 0.0)], -1);
        } else {
            og_curve(body, 1, ver, &[(0.0, 0.0, 0.0), (0.75, 1.0, 0.2), (1.5, 0.5, 0.2), (0.25, 0.0, 0.2)], 0);
        }
        for v in [128i32, 128, 0, 128] {
            body.extend_from_slice(&v.to_le_bytes());
        }
        og_curve(body, 2, ver, &[(0.0, 0.5, 0.0), (1.0, 0.5, 0.0)], 0);
        for v in [40898i32, 0, 0, 0] {
            body.extend_from_slice(&v.to_le_bytes());
        }
        if ver >= 3 {
            body.extend_from_slice(&0i32.to_le_bytes());
        }
        for _ in 0..4 {
            og_curve(body, 3, ver, &[(0.0, 1.0, 0.0), (1.0, 1.0, 0.0)], -1);
        }
    }

    // A version-18 state written from scratch (tests.cpp `ogunTestState` shape, simplified)
    fn ogun_v18_state() -> Vec<u8> {
        let mut b: Vec<u8> = Vec::new();
        let mut p = [0i32; 64];
        for (i, v) in [(0, 128), (17, 180), (19, 2), (52, 9), (53, 1), (55, 0x01010000)] {
            p[i] = v;
        }
        for v in &p {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&[0, 1, 0]); // delay: not tempo-based, on
        for _ in 0..3 {
            b.extend_from_slice(&1i32.to_le_bytes()); // EQ band types: peaking
        }
        b.push(0); // comment: 0 UTF-16 characters (version >= 18)
        for k in 0..13 {
            og_art(&mut b, 3, 0.0, if k == 1 { 0.3 } else { 0.0 }, k == 0);
        }
        og_curve(&mut b, 3, 3, &[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0)], -1); // Forced
        og_curve(&mut b, 3, 3, &[(0.0, 0.6, 0.0), (1.0, 0.4, 0.0)], -1); // Impulse
        og_curve(&mut b, 3, 3, &[(0.0, 0.5, 0.0), (1.0, 0.3, 0.0)], -1); // Decay
        og_curve(&mut b, 3, 3, &[(0.0, 0.5, 0.0), (1.0, 0.5, 0.0)], -1); // Release
        wrap_stored(18, &b)
    }

    fn ogun_p14() -> [i32; 64] {
        let mut p = [0i32; 64];
        p[0] = 100;
        p[3] = 256;
        p[4] = 256;
        p[5] = 100;
        p[6] = 4000;
        p[7] = 1500;
        p[10] = 1;
        p[11] = 2;
        p[12] = 1;
        p[13] = 64;
        p[14] = 128;
        p[15] = 40;
        p[16] = 64;
        p[17] = 256;
        p[20] = 400;
        p[21] = 300;
        p[22] = 40;
        p[23] = 64;
        p[24] = 64;
        p[25] = 64;
        p[26] = 50;
        p[27] = 144;
        p[29] = 64;
        p[30] = 2;
        p[31] = 120;
        p[32] = 120;
        p[33] = 10;
        p[34] = 55;
        p[35] = 80;
        p[36] = 40;
        p[37] = 100;
        p[38] = 2;
        p[39] = 60;
        for k in 43..49 {
            p[k] = 32768;
        }
        p[52] = 12;
        p[54] = 2;
        p[2] = 7; // (versions below 8 do not store P[2])
        // the flag bytes at plug offsets 0x209/0x20b/0x20e/0x211/0x225 (body − 0x12c)
        p[55] |= 0x00000100 | (1 << 24);
        p[56] |= 1 << 16;
        p[57] |= 1 << 8;
        p[62] |= 1 << 8;
        p
    }

    // An Ogun state of version v (0…9 old, 14 today's start), Sytrus288_190suTests.inc `ogunState`
    fn ogun_old_state(v: i32, p14: &[i32; 64], decay_level: f32) -> Vec<u8> {
        let mut w: Vec<u8> = Vec::new();
        let mut image = vec![0u8; 256];
        for (i, v) in p14.iter().enumerate() {
            image[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        if v >= 14 {
            w.extend_from_slice(&image);
        } else {
            let first = if v < 8 { 8 } else { 12 };
            let n = 0xf4usize
                - if v < 1 { 1 } else { 0 }
                - if v < 2 { 3 } else { 0 }
                - if v < 7 { 1 } else { 0 }
                - if v < 9 { 16 } else { 0 }
                - if v < 11 { 1 } else { 0 }
                - if v < 12 { 1 } else { 0 }
                - if v < 13 { 6 } else { 0 };
            w.extend_from_slice(&image[..first]);
            w.extend_from_slice(&image[12..12 + n]);
        }
        w.extend_from_slice(&[0, 0, 0]);
        for _ in 0..3 {
            w.extend_from_slice(&0i32.to_le_bytes());
        }
        w.extend_from_slice(&0i32.to_le_bytes()); // comment (v < 18: byte count)
        let cv = if v < 1 { 0 } else if v < 6 { 1 } else { 3 };
        for k in 0..13 {
            if (v < 4 && (k == 4 || k == 5)) || (v < 10 && (k == 11 || k == 12)) {
                continue;
            }
            og_art(&mut w, cv, 0.0, 0.0, k == 0);
        }
        for j in 0..4 {
            if v < 5 && j == 0 {
                continue;
            }
            match j {
                0 => og_curve(&mut w, 3, cv, &[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0)], -1),
                2 => og_curve(&mut w, 3, cv, &[(0.0, decay_level as f64, 0.0), (1.0, 0.2, 0.0)], -1),
                _ => og_curve(&mut w, 3, cv, &[(0.0, 0.5, 0.0), (1.0, 0.5, 0.0)], -1),
            }
        }
        wrap_stored(v as u32, &w)
    }

    fn body_of(state: &[u8]) -> Vec<u8> {
        inflate_zlib(&state[4..], false, MAX_BLOB).unwrap_or_default()
    }

    fn i32_at(b: &[u8], at: usize) -> i32 {
        i32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    #[test]
    fn inflate_covers_stored_and_dynamic_streams() {
        // stored round trip (incl. > 65535 bytes: two blocks) and the empty stream
        let data: Vec<u8> = (0..70000u32).map(|i| (i * 37 + i / 11) as u8).collect();
        assert_eq!(inflate_zlib(&zlib_stored(&data), false, MAX_BLOB).unwrap(), data);
        assert_eq!(inflate_zlib(&zlib_stored(&[]), false, MAX_BLOB).unwrap(), Vec::<u8>::new());
        // dynamic-Huffman stream (python zlib, level 9) of b"abcabcabc" * 200
        let comp: [u8; 24] = [120, 218, 75, 76, 74, 78, 28, 69, 163, 104, 20, 141, 162, 81, 52, 138, 70, 42, 2, 0, 101, 40, 177, 47];
        let expect: Vec<u8> = b"abcabcabc".repeat(200);
        assert_eq!(inflate_zlib(&comp, false, MAX_BLOB).unwrap(), expect);
        // invalid: short, bad header, truncated stored block
        assert!(inflate_zlib(&[], false, MAX_BLOB).is_none());
        assert!(inflate_zlib(&[0x78], false, MAX_BLOB).is_none());
        assert!(inflate_zlib(&[0x00, 0x01, 1, 2], false, MAX_BLOB).is_none());
        let mut cut = zlib_stored(b"hello world");
        cut.truncate(cut.len() - 8); // adler plus part of the stored data
        assert!(inflate_zlib(&cut, false, MAX_BLOB).is_none());
    }

    #[test]
    fn v18_state_and_params_match_cpp_tests() {
        // tests.cpp ogun_engine: usable, P[17]/P[52], the delay-on index+1 absent, truncation refused
        let blob = ogun_v18_state();
        assert!(ogun_state_usable(&blob));
        assert_eq!(ogun_param(&blob, 17), Some(180));
        assert_eq!(ogun_param(&blob, 52), Some(9));
        assert_eq!(ogun_param(&blob, OGUN_REVERB_ON_INDEX), Some(1));
        assert_eq!(ogun_param(&blob, OGUN_DELAY_TEMPO_INDEX), Some(0));
        assert_eq!(ogun_param(&blob, OGUN_DELAY_ON_INDEX), Some(1));
        assert_eq!(ogun_param(&blob, OGUN_DELAY_ON_INDEX + 1), None);
        assert_eq!(ogun_param(&blob, -1), None);
        let mut broken = blob.clone();
        broken.resize(broken.len() - 300, 0);
        assert!(!ogun_state_usable(&broken));
        let mut old = blob.clone();
        old[0] = 13; // a version-18 body under version 13 (a u32 comment count)
        assert!(!ogun_state_usable(&old), "v13 reading of a v18 body must refuse");
        // parsed structure
        let s = parse_state(&blob, false).unwrap();
        assert_eq!(s.version, 18);
        assert!(!s.autogun);
        assert_eq!(s.p[17], 180);
        assert_eq!(s.b358, [0, 1, 0]);
        assert_eq!(s.eqtype, [1, 1, 1]);
        assert!(s.comment.is_empty());
        assert_eq!(s.arts[1].lfoamt, 0.3f32 as f64);
        assert_eq!(s.arts[0].env.pts.len(), 4);
        assert_eq!(s.maps[2].pts[0].y, 0.5);
        assert_eq!(s.byte(0x20a), 1); // link-velocity byte: P[55] byte 2 (0x00010000)
        assert!(ogun_links_velocity(&blob, false));
        // below version 19 the Autogun layout is Ogun's (its seed comes from 19 on)
        assert!(autogun_state_usable(&blob) && ogun_links_velocity(&blob, true));
    }

    #[test]
    fn set_param_round_trips_and_preserves_the_version_word() {
        // tests.cpp ogun_engine: ogunSetParam on P[19], then usable with the new value
        let mut st = ogun_v18_state();
        let head: [u8; 4] = st[..4].try_into().unwrap();
        assert!(ogun_set_param(&mut st, 19, 0));
        assert_eq!(&st[..4], &head);
        assert!(ogun_state_usable(&st));
        assert_eq!(ogun_param(&st, 19), Some(0));
        // reverb switch is only P[53]'s low byte; writing a larger int reads back 1
        assert!(ogun_set_param(&mut st, 53, 257));
        assert_eq!(ogun_param(&st, 53), Some(1));
        assert!(ogun_set_param(&mut st, 53, 0));
        assert_eq!(ogun_param(&st, 53), Some(0));
        // delay switches after P
        assert!(ogun_set_param(&mut st, OGUN_DELAY_TEMPO_INDEX, 1));
        assert_eq!(ogun_param(&st, OGUN_DELAY_TEMPO_INDEX), Some(1));
        assert!(ogun_set_param(&mut st, OGUN_DELAY_ON_INDEX, 0));
        assert_eq!(ogun_param(&st, OGUN_DELAY_ON_INDEX), Some(0));
        assert!(!ogun_set_param(&mut st, 66, 1));
        assert!(!ogun_set_param(&mut st, -1, 1));
        let mut tiny = vec![18u8, 0, 0, 0];
        assert!(!ogun_set_param(&mut tiny, 0, 1));
        // link velocity follows byte +0x20a (P[55] mid byte)
        assert!(ogun_links_velocity(&st, false));
        assert!(ogun_set_param(&mut st, 55, 0));
        assert!(!ogun_links_velocity(&st, false));
    }

    #[test]
    fn old_versions_upgrade_to_current_layout() {
        // Sytrus288_190suTests.inc ogun190su_old_state_versions (state-level cases)
        let p = ogun_p14();
        for v in 0..=9i32 {
            let old = ogun_old_state(v, &p, 0.7);
            assert!(ogun_state_usable(&old), "v{v} usable");
            let cur = ogun_current_layout(&old);
            assert!(cur.len() > 8 && cur[0] == 14 && cur[2] == 0, "v{v} upgraded header");
            assert!(ogun_state_usable(&cur), "v{v} current usable");
            assert_eq!(ogun_current_layout(&cur), cur, "v{v} idempotent");
            let b = body_of(&cur);
            assert!(b.len() > 256, "v{v} body");
            assert_eq!(i32_at(&b, 0), 100, "v{v} P[0]");
            assert_eq!(i32_at(&b, 12), 256, "v{v} P[3]");
            assert_eq!(i32_at(&b, 4 * 39), 60, "v{v} P[39]");
            assert_eq!(i32_at(&b, 8), if v < 8 { 0 } else { 7 }, "v{v} P[2]");
            assert_eq!(i32_at(&b, 4 * 52), 12, "v{v} P[52]");
            assert_eq!(b[0xe5], 1, "v{v} loader byte");
            assert_eq!(i32_at(&b, 0xfc), 430, "v{v} dust");
            assert_eq!(b[0xe7], if v < 6 { 1 } else { 0 }, "v{v} log axis");
        }
        // a constant Decay map stays constant (2 points); the ramp keeps more
        let flat = ogun_old_state(5, &p, 0.2);
        let ramp = ogun_old_state(5, &p, 0.7);
        let sf = parse_state(&flat, false).unwrap();
        let sr = parse_state(&ramp, false).unwrap();
        assert_eq!(sf.maps[2].pts.len(), 2);
        assert!(sr.maps[2].pts.len() > sf.maps[2].pts.len());
        // the first fresh point reads partial 2^0 = 1: a hair below the ramp's 0.7 start
        assert!((sr.maps[2].pts[0].y - 0.7f32 as f64).abs() < 1e-3);
        assert!((sr.maps[2].pts[sr.maps[2].pts.len() - 1].y - 0.2f32 as f64).abs() < 1e-6);
        // not-stored pieces take the loader's defaults
        let s0 = parse_state(&ogun_old_state(0, &p, 0.7), false).unwrap();
        assert_eq!(s0.arts[4].adsr, [128, 128, 0, 128]);
        assert_eq!(s0.arts[4].lfo_knobs, [40898, 0, 0, 0]);
        assert_eq!(s0.arts[4].env.pts[1].y, 1.0);
        assert_eq!(s0.maps[0].pts.len(), 2);
        assert_eq!(s0.maps[0].pts[0].y, 0.0);
        // damaged states pass through unchanged; Autogun refuses v9
        let mut cut = ogun_old_state(3, &p, 0.7);
        cut.resize(cut.len() / 2, 0);
        assert!(!ogun_state_usable(&cut));
        assert_eq!(ogun_current_layout(&cut), cut);
        assert!(!autogun_state_usable(&ogun_old_state(9, &p, 0.7)));
    }

    #[test]
    fn version_word_rules_match_the_cpp_gate() {
        let blob = ogun_v18_state();
        // a high-word version (18 << 16 | flags) reads as version 18
        let mut hi = blob.clone();
        hi[..4].copy_from_slice(&((18u32 << 16) | 3).to_le_bytes());
        assert!(ogun_state_usable(&hi));
        assert_eq!(parse_state(&hi, false).unwrap().version, 18);
        // the refused words
        for word in [0x7fffffffu32, 0x130004, 0x200000] {
            let mut s = blob.clone();
            s[..4].copy_from_slice(&word.to_le_bytes());
            assert!(!ogun_state_usable(&s), "{word:#x} refused");
        }
        assert!(!ogun_state_usable(&blob[..7]));
        assert!(!ogun_state_usable(&[]));
    }

    #[test]
    fn curve_reader_takes_previous_level_for_nan() {
        // readCurve: a NaN level takes the previous point's (0 at the first)
        let mut b: Vec<u8> = Vec::new();
        b.extend_from_slice(&3i32.to_le_bytes()); // type
        b.extend_from_slice(&3i32.to_le_bytes()); // ver
        b.extend_from_slice(&3i32.to_le_bytes()); // n
        for (dx, y) in [(0.0f64, f64::NAN), (0.5, 0.25), (0.5, f64::NAN)] {
            b.extend_from_slice(&dx.to_le_bytes());
            b.extend_from_slice(&y.to_le_bytes());
            b.extend_from_slice(&0.0f32.to_le_bytes());
            b.extend_from_slice(&[0, 0, 0, 0]);
        }
        for h in [0i32, -1, -1, -1, -1] {
            b.extend_from_slice(&h.to_le_bytes());
        }
        let mut r = Reader { b: &b, i: 0, ok: true };
        let mut c = CurveData::default();
        assert!(read_curve(&mut r, &mut c, CFG_MAP, 0.0));
        assert_eq!(c.pts[0].y, 0.0);
        assert_eq!(c.pts[1].y, 0.25);
        assert_eq!(c.pts[2].y, 0.25);
        // a version-0 record: f32 points, no mode bytes
        let mut b0: Vec<u8> = Vec::new();
        b0.extend_from_slice(&1i32.to_le_bytes());
        b0.extend_from_slice(&0i32.to_le_bytes());
        b0.extend_from_slice(&2i32.to_le_bytes());
        for (dx, y, t) in [(0.0f32, 0.0f32, 0.0f32), (1.0, 0.5, 0.2)] {
            b0.extend_from_slice(&dx.to_le_bytes());
            b0.extend_from_slice(&y.to_le_bytes());
            b0.extend_from_slice(&t.to_le_bytes());
        }
        for h in [0i32, 0, -1, -1, -1] {
            b0.extend_from_slice(&h.to_le_bytes());
        }
        let mut r0 = Reader { b: &b0, i: 0, ok: true };
        let mut c0 = CurveData::default();
        assert!(read_curve(&mut r0, &mut c0, CFG_ENV, 0.5));
        assert_eq!(c0.pts[1].y, 0.5f32 as f64);
        assert_eq!(c0.pts[1].mode, 0);
        assert_eq!(c0.decay, -1); // the stored header value, kept under cfgEnv (0x2d & 12)
    }
}
