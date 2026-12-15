//! Port of `src/core/LovePhilter.{h,cpp}` (with `core/FlCurves.inc` and the zlib state codec of
//! `core/Inflate.{h,cpp}`): FL Studio's Fruity Love Philter as a LYNX mixer effect, the plugin's
//! own engine rebuilt from the installation's DLL (docs/analise/REA_rodada66.md; clean-room).
//!
//! Arithmetic follows the plugin operation by operation: float and double steps in their order
//! with one rounding each (no contraction), the four-lane ramps of its vector kernels. The x87
//! kernels (Lime filters, CENTER, waveshaper, pan law, follower) run in 80-bit extended precision
//! in the C++; here they run in `f64` (the crate's established convention for x87 paths, cf.
//! `chorus_fx`), with the same flush thresholds (`flush_x87` / `flush_d` / `flush_f`).
//!
//! The editable-document half (`Doc`, `read_doc` / `write_doc`, `curve_shape`) is ported too.
//! What stays with `Song.h` (other crates): `slot_from_fl` / `upgrade_params` on `EffectSlot` and
//! `make(slot)`; here the effect is built from the FL state bytes plus slot parameters
//! (`PhilterEffect::new(state_bytes, params)`), and `params_from_state` / `upgrade_params` work
//! on a plain parameter array.

use std::any::Any;
use std::sync::OnceLock;

use crate::delphi_math as dmath;
use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};

// ======================================================================================= zlib codec
// Port of `src/core/Inflate.{h,cpp}`: DEFLATE/zlib decompress and stored-block zlib write.

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_count: i32,
    overrun: bool,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, bit_buf: 0, bit_count: 0, overrun: false }
    }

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
        let mut v = 0;
        for i in 0..n {
            v |= self.bit() << i;
        }
        v
    }
}

struct Huffman {
    count: [u16; 16],
    symbol: [u16; 320],
}

impl Default for Huffman {
    fn default() -> Self {
        Self { count: [0; 16], symbol: [0; 320] }
    }
}

impl Huffman {
    fn build(&mut self, lengths: &[u8]) -> bool {
        self.count.fill(0);
        for &l in lengths {
            self.count[l as usize] += 1;
        }
        self.count[0] = 0;
        let mut left: i32 = 1;
        for len in 1..16 {
            left = (left << 1) - self.count[len] as i32;
            if left < 0 {
                return false;
            }
        }
        let mut offs = [0u16; 16];
        for len in 1..15 {
            offs[len + 1] = offs[len] + self.count[len];
        }
        for (i, &l) in lengths.iter().enumerate() {
            if l != 0 {
                let o = &mut offs[l as usize];
                self.symbol[*o as usize] = i as u16;
                *o += 1;
            }
        }
        true
    }

    fn decode(&self, inp: &mut BitReader) -> i32 {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= inp.bit();
            let c = self.count[len] as i32;
            if code - c < first {
                return self.symbol[(index + (code - first)) as usize] as i32;
            }
            index += c;
            first = (first + c) << 1;
            code <<= 1;
            if inp.overrun {
                return -1;
            }
        }
        -1
    }
}

const LENGTH_BASE: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u8; 29] =
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] =
    [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

fn inflate_block(inp: &mut BitReader, out: &mut Vec<u8>, lit: &Huffman, dist: &Huffman, max_size: usize) -> bool {
    loop {
        let sym = lit.decode(inp);
        if sym < 0 || inp.overrun {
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
        let length = (LENGTH_BASE[li] as usize) + inp.bits(LENGTH_EXTRA[li] as i32) as usize;
        let di = dist.decode(inp);
        if di < 0 || di >= 30 {
            return false;
        }
        let distance = (DIST_BASE[di as usize] as usize) + inp.bits(DIST_EXTRA[di as usize] as i32) as usize;
        if distance > out.len() || out.len() + length > max_size || inp.overrun {
            return false;
        }
        let from = out.len() - distance;
        for i in 0..length {
            let b = out[from + i];
            out.push(b);
        }
    }
}

/// `data` starts at the zlib header. Nothing if the stream is invalid.
pub fn inflate_zlib(data: &[u8], max_size: usize) -> Option<Vec<u8>> {
    if data.len() < 2 || (data[0] & 0x0f) != 8 || (((data[0] as usize) << 8) | data[1] as usize) % 31 != 0 || (data[1] & 0x20) != 0 {
        return None;
    }
    let data = &data[2..];
    let mut inp = BitReader::new(data);
    let mut out: Vec<u8> = Vec::new();
    let mut last = false;
    while !last {
        last = inp.bit() != 0;
        let typ = inp.bits(2);
        if typ == 0 {
            inp.bit_count = 0;
            if inp.pos + 4 > data.len() {
                return None;
            }
            let len = (data[inp.pos] as usize) | ((data[inp.pos + 1] as usize) << 8);
            let nlen = (data[inp.pos + 2] as usize) | ((data[inp.pos + 3] as usize) << 8);
            inp.pos += 4;
            if (len ^ 0xffff) != nlen || inp.pos + len > data.len() || out.len() + len > max_size {
                return None;
            }
            out.extend_from_slice(&data[inp.pos..inp.pos + len]);
            inp.pos += len;
        } else if typ == 1 {
            let mut l = [0u8; 288];
            for (i, v) in l.iter_mut().enumerate() {
                *v = if i < 144 { 8 } else if i < 256 { 9 } else if i < 280 { 7 } else { 8 };
            }
            let d = [5u8; 30];
            let (mut lit, mut dist) = (Huffman::default(), Huffman::default());
            lit.build(&l);
            dist.build(&d);
            if !inflate_block(&mut inp, &mut out, &lit, &dist, max_size) {
                return None;
            }
        } else if typ == 2 {
            let hlit = inp.bits(5) as usize + 257;
            let hdist = inp.bits(5) as usize + 1;
            let hclen = inp.bits(4) as usize + 4;
            if hlit > 286 || hdist > 30 {
                return None;
            }
            const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
            let mut cl = [0u8; 19];
            for i in 0..hclen {
                cl[ORDER[i]] = inp.bits(3) as u8;
            }
            let mut clh = Huffman::default();
            if !clh.build(&cl) {
                return None;
            }
            let mut lengths = [0u8; 320];
            let mut n = 0usize;
            while n < hlit + hdist {
                let sym = clh.decode(&mut inp);
                if sym < 0 || inp.overrun {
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
                    (lengths[n - 1], 3 + inp.bits(2) as usize)
                } else if sym == 17 {
                    (0, 3 + inp.bits(3) as usize)
                } else {
                    (0, 11 + inp.bits(7) as usize)
                };
                if n + repeat > hlit + hdist {
                    return None;
                }
                for _ in 0..repeat {
                    lengths[n] = value;
                    n += 1;
                }
            }
            let (mut lit, mut dist) = (Huffman::default(), Huffman::default());
            if lengths[256] == 0 || !lit.build(&lengths[..hlit]) || !dist.build(&lengths[hlit..hlit + hdist]) {
                return None;
            }
            if !inflate_block(&mut inp, &mut out, &lit, &dist, max_size) {
                return None;
            }
        } else {
            return None;
        }
        if inp.overrun {
            return None;
        }
    }
    Some(out)
}

/// A zlib stream with stored (uncompressed) blocks.
pub fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = vec![0x78, 0x01];
    let mut i = 0usize;
    loop {
        let len = (data.len() - i).min(65535);
        let last = i + len >= data.len();
        out.push(if last { 1 } else { 0 });
        out.push((len & 0xff) as u8);
        out.push(((len >> 8) & 0xff) as u8);
        out.push(((!len) & 0xff) as u8);
        out.push((((!len) >> 8) & 0xff) as u8);
        out.extend_from_slice(&data[i..i + len]);
        i += len;
        if i >= data.len() {
            break;
        }
    }
    let (mut a, mut b): (u32, u32) = (1, 0);
    for &c in data {
        a = (a + c as u32) % 65521;
        b = (b + a) % 65521;
    }
    let ad = (b << 16) | a;
    for s in [24, 16, 8, 0] {
        out.push(((ad >> s) & 0xff) as u8);
    }
    out
}

// ======================================================================================= helpers

#[inline]
fn f(v: f64) -> f32 {
    v as f32
}

/// Round = round half to even (MXCSR default).
#[inline]
fn rnd(x: f64) -> i64 {
    x.round_ties_even() as i64
}

#[inline]
fn trunc64(x: f64) -> i64 {
    x as i64
}

/// "x >= 1" as the plugin tests a phase: the high word of the double compared unsigned
/// (a negative phase also passes).
#[inline]
fn phase_wrap(x: f64) -> bool {
    (x.to_bits() >> 32) as u32 > 0x3fefffff
}

#[inline]
fn hi_below_half(x: f64) -> bool {
    ((x.to_bits() >> 32) as u32) < 0x3fe00000
}

const K_TINY: f32 = 5.960464477539063e-08; // 2^-24, the plugin's denormal threshold
const K_LN11_F: f32 = 2.39789534;
const K_SQRT2_F: f32 = 1.41421354;
const K_LN2_HALF: f64 = 0.34657359027997264;
const K_PI: f64 = 3.1415926535897931;

/// x87 flush: |x| <= 2^-24 -> 0 (here in f64).
#[inline]
fn flush_x87(v: f64) -> f64 {
    if v.abs() <= K_TINY as f64 { 0.0 } else { v }
}

/// double state flush: |x| < 2^-24 -> 0.
#[inline]
fn flush_d(v: f64) -> f64 {
    if v.abs() < K_TINY as f64 { 0.0 } else { v }
}

/// float state flush (bit compare of |x| with 2^-24).
#[inline]
fn flush_f(v: f32) -> f32 {
    if ((v.to_bits() << 1) as u32) < ((K_TINY.to_bits() << 1) as u32) { 0.0 } else { v }
}

/// FL's level law (11^x - 1)/10 with 1 kept exact, x = raw/128 (float).
fn curve11(raw: i32) -> f32 {
    let x = raw as f32 * 0.0078125f32;
    if x == 1.0 {
        return 1.0;
    }
    f((dmath::exp((x * K_LN11_F) as f64) - 1.0) * 0.1f32 as f64)
}

fn scurve11(raw: i32) -> f32 {
    let x = raw as f32 * 0.0078125f32;
    let mut a = x.abs();
    if a != 1.0 {
        a = f((dmath::exp((a * K_LN11_F) as f64) - 1.0) * 0.1f32 as f64);
    }
    let s = if x == 0.0 { 0.0 } else if x.is_sign_negative() { -1.0 } else { 1.0 };
    a * s
}

// ======================================================================================= state

#[derive(Clone, Copy, Debug, Default)]
pub struct Pt {
    pub dt: f32,
    pub y: f32,
    pub t: f32,
    pub mode: u8,
    // prepared (envelope points)
    pub sign: i32, // 0 none, +-1 sign of the tension, 2 = straight line
    pub k: f32,
    pub ilk: f32,
    pub l: f32,
    pub p4: f32,
    pub p5: f32,
    pub p6: f32,
    pub w: f32,
}

impl Pt {
    pub fn new(dt: f32, y: f32, t: f32, mode: u8) -> Self {
        Self { dt, y, t, mode, ..Default::default() }
    }
}

#[derive(Clone, Debug)]
pub struct Env {
    pub kind: i32,
    pub ver: i32,
    pub pts: Vec<Pt>,
    pub flags: i32,
    pub on: i32,
    pub decay: i32,
    pub loop_: i32,
    pub sus: i32,
}

impl Default for Env {
    fn default() -> Self {
        Self { kind: 1, ver: 3, pts: Vec::new(), flags: 0, on: 0, decay: -1, loop_: -1, sus: -1 }
    }
}

#[derive(Clone, Debug)]
pub struct Art {
    pub base: f32,
    pub env_depth: f32,
    pub lfo_depth: f32,
    pub pat: [Env; 10],
    pub lfo: Env,
    pub lfo_knobs: [i32; 5],
    pub maps: [Env; 3],
}

impl Default for Art {
    fn default() -> Self {
        Self {
            base: 0.0,
            env_depth: 1.0,
            lfo_depth: 0.5,
            pat: Default::default(),
            lfo: Env::default(),
            lfo_knobs: [40000, 0, 0, 0, 0],
            maps: Default::default(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Unit {
    pub p: [i32; 12],
    pub mode: i32,
    pub type_: i32,
    pub flat: bool,
    pub enabled: bool,
    pub ws_on: bool,
    pub ws: Env,
    pub ws_bip: i32,
    pub art: [Art; 8],
}

#[derive(Clone, Debug)]
pub struct State {
    pub version: i32,
    pub g: [i32; 6],
    pub mod_x: i32,
    pub mod_y: i32,
    pub solo: i32,
    pub hq: i32,
    pub os: i32,
    pub smooth: bool,
    pub center: bool,
    pub sync_patterns: bool,
    pub ws_interp: bool,
    pub use1: i32,
    pub u: [Unit; 8],
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 0,
            g: [128, 128, 128, 4096, 8192, 1],
            mod_x: 512,
            mod_y: 512,
            solo: -1,
            hq: 0,
            os: 1,
            smooth: true,
            center: false,
            sync_patterns: true,
            ws_interp: false,
            use1: 0,
            u: Default::default(),
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    failed: bool,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, failed: false }
    }

    fn raw(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.failed || n > self.data.len() - self.pos.min(self.data.len()) {
            self.failed = true;
            return None;
        }
        let p = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Some(p)
    }

    fn get_i32(&mut self) -> i32 {
        match self.raw(4) {
            Some(p) => i32::from_le_bytes([p[0], p[1], p[2], p[3]]),
            None => 0,
        }
    }

    fn get_f32(&mut self) -> f32 {
        match self.raw(4) {
            Some(p) => f32::from_le_bytes([p[0], p[1], p[2], p[3]]),
            None => 0.0,
        }
    }

    fn get_f64(&mut self) -> f64 {
        match self.raw(8) {
            Some(p) => f64::from_le_bytes([p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7]]),
            None => 0.0,
        }
    }

    fn get_u8(&mut self) -> u8 {
        match self.raw(1) {
            Some(p) => p[0],
            None => 0,
        }
    }
}

// TMEnvelope file record (the plugin's own loader)
fn read_env(r: &mut Reader, e: &mut Env) -> bool {
    e.kind = r.get_i32();
    e.ver = r.get_i32();
    let n = r.get_i32();
    if r.failed || n < 0 || n > 100000 {
        return false;
    }
    e.pts.resize(n as usize, Pt::default());
    let mut prev_y = 0.0f32;
    for p in e.pts.iter_mut() {
        if e.ver < 2 {
            if e.kind == 6 {
                p.dt = r.get_f64() as f32;
            } else {
                p.dt = r.get_f32();
            }
            p.y = r.get_f32();
        } else {
            p.dt = r.get_f64() as f32;
            p.y = r.get_f64() as f32;
        }
        if p.y.is_nan() {
            p.y = prev_y;
        }
        prev_y = p.y;
        p.t = r.get_f32();
        if e.ver >= 1 {
            p.mode = r.get_u8();
            let _ = r.raw(3);
        }
    }
    e.flags = r.get_i32();
    e.on = r.get_i32();
    e.decay = r.get_i32();
    e.loop_ = r.get_i32();
    e.sus = r.get_i32();
    !r.failed
}

/// FL's state -> the engine's view; `None` when it cannot be read (version outside 1..=12, bad
/// zlib, truncated).
pub fn parse(blob: &[u8]) -> Option<State> {
    if blob.len() < 8 {
        return None;
    }
    let mut v = u32::from_le_bytes([blob[0], blob[1], blob[2], blob[3]]);
    if v == 0x7fffffff || (v as i32) >= 0xc0004 {
        return None;
    }
    if v > 0xffff {
        v >>= 16;
    }
    if v < 1 || v > 12 {
        return None;
    }
    let body = inflate_zlib(&blob[4..], 16 << 20)?;
    let mut s = State::default();
    s.version = v as i32;
    let mut r = Reader::new(&body);
    for g in s.g.iter_mut() {
        *g = r.get_i32();
    }
    s.g[5] = s.g[5].clamp(1, 10);
    let g2n = if v >= 11 { 0x21 } else if v == 10 { 0x20 } else { 0x1f };
    let g2 = r.raw(g2n)?.to_vec();
    let gi = |o: usize| i32::from_le_bytes([g2[o], g2[o + 1], g2[o + 2], g2[o + 3]]);
    s.mod_x = gi(0);
    s.mod_y = gi(4);
    s.solo = gi(16);
    s.hq = gi(20);
    s.os = gi(24);
    s.smooth = g2[28] != 0;
    s.center = g2[29] != 0;
    s.sync_patterns = g2[30] != 0;
    s.ws_interp = false;
    if v >= 2 {
        s.use1 = r.get_u8() as i32;
        let _ = r.get_i32();
    }
    if v < 6 {
        let n = r.get_i32();
        if n < 0 {
            return None;
        }
        let _ = r.raw(n as usize);
    } else {
        let mut n = r.get_u8() as usize;
        if n == 255 {
            let big = r.get_i32();
            if big < 0 {
                return None;
            }
            n = big as usize;
        }
        let _ = r.raw(2 * n);
    }
    for u in s.u.iter_mut() {
        for p in u.p.iter_mut() {
            *p = r.get_i32();
        }
        u.mode = r.get_i32();
        u.type_ = r.get_i32();
        u.flat = r.get_u8() != 0;
        u.enabled = r.get_u8() != 0;
        u.ws_on = r.get_u8() != 0;
        if !read_env(&mut r, &mut u.ws) {
            return None;
        }
        u.ws_bip = r.get_u8() as i32;
        for a in u.art.iter_mut() {
            let _ = r.get_i32();
            a.base = r.get_f32();
            a.env_depth = r.get_f32();
            a.lfo_depth = r.get_f32();
            for e in a.pat.iter_mut() {
                if !read_env(&mut r, e) {
                    return None;
                }
                let _ = r.raw(16); // knobs not read (factors stay 1, 1, 0, 1)
            }
            if !read_env(&mut r, &mut a.lfo) {
                return None;
            }
            let nk = if a.lfo.ver >= 3 { 5 } else { 4 };
            for k in a.lfo_knobs.iter_mut().take(nk) {
                *k = r.get_i32();
            }
            for m in a.maps.iter_mut() {
                if !read_env(&mut r, m) {
                    return None;
                }
            }
        }
    }
    if v > 11 {
        s.ws_interp = r.get_u8() != 0;
    }
    if r.failed {
        return None;
    }
    Some(s)
}

// ======================================================================================= FlCurves
// Port of `src/core/FlCurves.inc`: FL's curve library (TMEnvelope / TMLFO / TMMap).

#[derive(Clone)]
struct Curve {
    pts: Vec<Pt>,
    offset: f64, // 0.5 for additive articulators (and the LFO's amplitude envelope)
    scale: f64,  // time units per tick
    flags: i32,
    on: i32,
    decay: i32,
    loop_: i32,
    sus: i32,
    endpt: i32,
    zeroloop: bool,
}

impl Default for Curve {
    fn default() -> Self {
        Self {
            pts: Vec::new(),
            offset: 0.0,
            scale: 1.0,
            flags: 0,
            on: 0,
            decay: -1,
            loop_: -1,
            sus: -1,
            endpt: -1,
            zeroloop: false,
        }
    }
}

impl Curve {
    fn step_count(p: &Pt) -> i32 {
        if p.mode > 7 || ((0x78u32 >> p.mode) & 1) == 0 {
            return -1;
        }
        let a = f(1.0 - (p.t as f64).abs() * 0.6);
        let mut n = rnd((f(dmath::exp(a as f64 * dmath::ln(1000001.0)) - 1.0) as f64) * 0.001) as i32;
        if p.mode == 3 && p.t >= 0.0 {
            n += 1;
        }
        n
    }

    // `map`: decay, loop and sustain are dropped and the x axis normalised (TMMap)
    fn build(&mut self, e: &Env, off: f64, map: bool) {
        self.pts = e.pts.clone();
        self.offset = off;
        self.flags = e.flags;
        self.on = e.on;
        self.decay = -1;
        self.loop_ = if map { -1 } else { e.loop_ };
        self.sus = if map { -1 } else { e.sus };
        if map {
            self.normalise();
        }
        if self.pts.is_empty() {
            self.pts.push(Pt::default());
        }
        self.prepare();
    }

    fn normalise(&mut self) {
        if self.pts.is_empty() {
            self.pts.push(Pt::default());
            return;
        }
        if self.pts[0].dt > 0.0 {
            let mut p0 = Pt::default();
            p0.y = self.pts[0].y;
            self.pts.insert(0, p0);
        }
        let mut total = 0.0;
        for p in &self.pts {
            total += p.dt as f64;
        }
        if total > 0.0 {
            let fct = 1.0 / total;
            if fct != 1.0 {
                for p in &mut self.pts {
                    p.dt = (p.dt as f64 * fct) as f32;
                }
            }
        } else {
            let mut p1 = Pt::default();
            p1.dt = 1.0;
            p1.y = self.pts.last().unwrap().y;
            self.pts.push(p1);
        }
    }

    // curve mode 10 ("smooth"): slopes from the neighbouring points
    fn prepare_smooth(&mut self, i: usize) {
        const K_EPS: f64 = 5.960464477539063e-08;
        let n = self.pts.len() as i32;
        let (h, y1) = {
            let p = &self.pts[i];
            ((p.dt as f64).max(K_EPS), p.y as f64)
        };
        let j = i as i32 - 1;
        let y0 = if j >= 0 { self.pts[j as usize].y as f64 } else { y1 };
        let mut rp = 1.0f64;
        let mut ypp = y0;
        if j >= 0 && self.pts[j as usize].mode == 10 {
            rp = self.pts[j as usize].dt as f64 / h;
            if i >= 2 {
                ypp = self.pts[i - 2].y as f64;
            }
        }
        let mut rn = 1.0f64;
        let mut yn = y1;
        if (i as i32) + 1 < n && self.pts[i + 1].mode == 10 {
            rn = self.pts[i + 1].dt as f64 / h;
            yn = self.pts[i + 1].y as f64;
        }
        let d = y1 - y0;
        if d.abs() < K_EPS {
            self.pts[i].sign = 2;
            return;
        }
        let a = (ypp - y0) / d;
        let b = (yn - y0) / d;
        rp = rp.max(K_EPS);
        rn = rn.max(K_EPS);
        let sr = (b - 1.0) / rn;
        let sl = -a / rp;
        {
            let p = &mut self.pts[i];
            if !(f(sr) * 1.0f32 > 0.0) {
                p.p4 = 0.0;
            } else {
                let w1 = f(rn) * 2.0f32 + 1.0;
                let w2 = f(rn) + 2.0;
                let fsr = f(sr);
                p.p4 = (fsr * 1.0 * (w1 + w2)) / (w1 * fsr + w2 * 1.0);
            }
            if !(1.0f32 * f(sl) > 0.0) {
                p.p5 = 0.0;
            } else {
                let w1 = 2.0f32 + f(rp);
                let w2 = 1.0 + f(rp) * 2.0;
                let fsl = f(sl);
                p.p5 = (1.0 * fsl * (w1 + w2)) / (w1 * 1.0 + w2 * fsl);
            }
            p.p6 = f(1.0 - (p.t as f64).abs());
        }
    }

    fn time(&self, i: i32) -> f64 {
        let mut s = 0.0;
        if i >= 0 && (i as usize) < self.pts.len() {
            for p in self.pts.iter().take(i as usize + 1) {
                s += p.dt as f64;
            }
        }
        s
    }

    fn prepare(&mut self) {
        let n = self.pts.len() as i32;
        self.endpt = self.sus;
        if self.endpt < 0 && self.loop_ >= 0 {
            self.endpt = n - 1;
        }
        let d_pt = self.decay.max(0);
        let s_pt = if self.sus >= 0 { self.sus } else { n - 1 };
        let l_pt = if self.loop_ >= 0 { self.loop_ } else { s_pt };
        let (mut a_sum, mut m_sum, mut r_sum) = (0.0f64, 0.0f64, 0.0f64);
        for i in 0..n as usize {
            let ii = i as i32;
            if self.pts[i].dt <= 0.0 {
                self.pts[i].dt = 0.0;
            }
            if ii > d_pt {
                if ii <= l_pt {
                    m_sum += self.pts[i].dt as f64;
                }
            } else {
                a_sum += self.pts[i].dt as f64;
            }
            if ii > s_pt {
                r_sum += self.pts[i].dt as f64;
            }
            if ii == 0 {
                continue;
            }
            let t = self.pts[i].t;
            self.pts[i].sign = if t == 0.0 { 0 } else if t.is_sign_negative() { -1 } else { 1 };
            let cnt = Self::step_count(&self.pts[i].clone());
            let m = self.pts[i].mode;
            match m {
                6 => {
                    let p = &mut self.pts[i];
                    p.p4 = f(cnt as f64 + 0.5);
                    p.p5 = 6.2831855;
                    if cnt == 0 && p.sign > 0 {
                        p.sign = 2;
                    }
                }
                0 | 1 => {
                    let e1 = f(dmath::exp((t as f64).abs() * dmath::ln(1000001.0)) - 1.0);
                    let sg = if t > 0.0 { 1.0f32 } else if t < 0.0 { -1.0 } else { 0.0 };
                    let p = &mut self.pts[i];
                    p.k = e1 * sg;
                    if p.k != 0.0 {
                        p.ilk = f(1.0 / (p.k as f64).abs());
                        p.l = f(dmath::ln((p.k as f64).abs() + 1.0));
                    }
                }
                3 => {
                    let sg: i32 = if t < 0.0 { -1 } else { 1 };
                    let p = &mut self.pts[i];
                    p.p6 = sg as f32 * 0.5;
                    p.p4 = (cnt + 1) as f32;
                    p.p5 = 1.0 / (p.p4 - sg as f32);
                }
                4 => {
                    let p = &mut self.pts[i];
                    p.p4 = (cnt + 1) as f32;
                    p.p5 = 1.0 / p.p4;
                }
                5 => {
                    let sg: i32 = if t < 0.0 { -1 } else { 1 };
                    let p = &mut self.pts[i];
                    p.p6 = sg as f32 * 0.5;
                    p.p4 = ((cnt + 1) * 2) as f32;
                    p.p5 = 6.2831855;
                }
                7 | 8 => {
                    self.pts[i].p4 = t;
                }
                9 => {
                    self.pts[i].p4 = f((t as f64).abs());
                }
                10 => {
                    self.prepare_smooth(i);
                }
                11 | 12 => {
                    let mut dd = (t as f64).abs() * 0.9;
                    if dd <= 1.52587890625e-05 {
                        dd = 1.52587890625e-05;
                    }
                    let uu = 1.0 - dd;
                    let p = &mut self.pts[i];
                    p.p4 = f(1.0 - uu * uu * uu);
                    p.p5 = (1.0f32 - p.p4) / p.p4;
                    p.p6 = p.p5;
                    if p.sign > 0 {
                        p.p5 = -p.p5;
                        p.p6 = p.p5 - 1.0;
                    }
                    if m == 12 {
                        p.p5 = f(p.p5 as f64 * 0.5);
                        p.p6 = f(p.p6 as f64 * 0.5);
                    }
                }
                _ => {}
            }
            let mm = self.pts[i].mode;
            if (mm as u32) < 16 && ((0x1b83u32 >> mm) & 1) != 0 && self.pts[i].t == 0.0 {
                self.pts[i].sign = 2;
            }
        }
        // modulation weights (only used with a sustain offset; kept for completeness)
        let mut r = a_sum;
        for i in 0..n as usize {
            let ii = i as i32;
            let dt = self.pts[i].dt as f64;
            let mut nr = 0.0f64;
            self.pts[i].w = 0.0;
            if ii > d_pt {
                self.pts[i].w = 1.0;
                if ii > s_pt {
                    nr = r - dt;
                    self.pts[i].w = f(nr / r_sum.max(1.52587890625e-05));
                } else {
                    if ii <= l_pt {
                        self.pts[i].w = f((r + dt) / m_sum.max(1.52587890625e-05));
                    }
                    nr = r + dt;
                    if ii == s_pt {
                        nr = r_sum;
                    }
                }
            } else if ii != d_pt {
                nr = r - dt;
                self.pts[i].w = f(nr / a_sum.max(1.52587890625e-05));
            }
            r = nr;
        }
        self.zeroloop = false;
        if self.endpt >= 0 && self.loop_ >= 0 {
            self.zeroloop = self.time(self.endpt) - self.time(self.loop_) <= 0.0;
        }
    }

    fn level(&self, i: i32) -> f64 {
        if i < 0 || i as usize >= self.pts.len() {
            return 0.0;
        }
        self.pts[i as usize].y as f64 - self.offset
    }

    fn curve_k(p: &Pt, x: f64) -> f64 {
        if p.k == 0.0 {
            return x;
        }
        if p.k > 0.0 {
            return 1.0 - (dmath::exp((1.0 - x) * p.l as f64) - 1.0) * p.ilk as f64;
        }
        (dmath::exp(x * p.l as f64) - 1.0) * p.ilk as f64
    }

    // fraction (0..1) of the segment ending at point i at phase ph
    fn shape(&self, i: i32, ph: f64) -> f32 {
        if i < 0 || i as usize >= self.pts.len() {
            return 0.0;
        }
        let p = &self.pts[i as usize];
        if p.sign == 2 {
            return f(ph);
        }
        let (p4, p5, p6) = (p.p4 as f64, p.p5 as f64, p.p6 as f64);
        match p.mode {
            0 => f(Self::curve_k(p, ph)),
            1 => {
                if hi_below_half(ph) {
                    f(Self::curve_k(p, ph * 2.0) * 0.5)
                } else {
                    f(1.0 - Self::curve_k(p, (1.0 - ph) * 2.0) * 0.5)
                }
            }
            3 => (rnd(ph * p4 - p6) as f32) * p.p5,
            4 => {
                let v = ph * p4 - 0.5;
                let i2 = rnd(v - 0.5);
                let mut dd = (v - i2 as f64) * 2.0 - 1.0;
                if p.sign < 0 {
                    let z = 1.0 - dd.abs();
                    dd = (1.0 - z * z * z) * if dd.is_sign_negative() { -1.0 } else { 1.0 };
                } else {
                    dd = dd * dd * dd;
                }
                f(((i2 as f64) + dd * 0.5 + 1.0) * p5)
            }
            5 => (rnd(ph * p4 - p6) & 1) as f32,
            6 => {
                if p.sign < 0 {
                    f((dmath::sin((ph * p4 + 0.75) * p5) + 1.0) * 0.5)
                } else {
                    let v = ph * p4 - 0.5;
                    let i2 = rnd(v - 0.5);
                    f(((v - i2 as f64) * 2.0 - 1.0).abs())
                }
            }
            7 => {
                let dd = if p.sign > 0 { 1.0 - ph } else { ph };
                let d3 = dd * dd * dd;
                f(ph - (d3 * d3 - dd) * p4)
            }
            8 => {
                if hi_below_half(ph) {
                    let x = ph * 2.0;
                    let dd = if p.sign > 0 { 1.0 - x } else { x };
                    let d3 = dd * dd * dd;
                    f((x - (d3 * d3 - dd) * p4) * 0.5)
                } else {
                    let x = (1.0 - ph) * 2.0;
                    let dd = if p.sign > 0 { 1.0 - x } else { x };
                    let d3 = dd * dd * dd;
                    f(1.0 - (x - (d3 * d3 - dd) * p4) * 0.5)
                }
            }
            9 => {
                let hp = 1.5707963705062866f64;
                let dd = if p.sign > 0 { dmath::sin(ph * hp) } else { 1.0 - dmath::cos(ph * hp) };
                f(ph - (ph - dd) * p4)
            }
            10 => {
                let x2 = ph * ph;
                let x1 = ph - 1.0;
                f(ph + ((((x2 * 3.0 - x2 * 2.0 * ph) + x2 * x1 * p4) + ph * x1 * x1 * p5) - ph) * p6)
            }
            11 => {
                if p.sign < 1 {
                    f(p5 / (1.0 - p4 * ph) - p6)
                } else {
                    f(p5 / (1.0 - p4 * (1.0 - ph)) - p6)
                }
            }
            12 => {
                if hi_below_half(ph) {
                    if p.sign < 1 {
                        f(p5 / (1.0 - p4 * ph * 2.0) - p6)
                    } else {
                        f(p5 / (1.0 - p4 * (1.0 - ph * 2.0)) - p6)
                    }
                } else {
                    let x = (1.0 - ph) * 2.0;
                    if p.sign < 1 {
                        f((1.0 - p5 / (1.0 - p4 * x)) + p6)
                    } else {
                        f((1.0 - p5 / (1.0 - p4 * (1.0 - x))) + p6)
                    }
                }
            }
            _ => 0.0, // 2 (hold) and unknown modes
        }
    }

    // "default" map: flat at the neutral value (1 multiplicative, 0.5 additive)
    fn is_default(&self) -> bool {
        for p in &self.pts {
            if p.y != self.pts[0].y {
                return false;
            }
        }
        self.pts[0].y as f64 == (if self.offset == 0.5 { 0.5 } else { 1.0 })
    }

    // the map iterator stepped through x = 0, 1/1024, ... (the plugin's table builder)
    fn table(&self, out: &mut [f32], step: f64) {
        let n = self.pts.len() as i32;
        let mut idx: i32 = 0;
        let (mut rate, mut phase) = if self.pts[0].dt == 0.0 {
            (1.0f64, 1.0f64)
        } else {
            (self.scale / self.pts[0].dt as f64, 0.0f64)
        };
        let mut start = f(self.level(0));
        let mut delta = 0.0f32;
        let mut value = start;
        for slot in out.iter_mut() {
            *slot = value;
            if !(idx >= 0 && idx <= n - 1) {
                continue;
            }
            phase += step * rate;
            while phase_wrap(phase) {
                let prev = idx;
                if rate == 0.0 {
                    phase = step;
                } else {
                    phase = (phase - 1.0) / rate;
                }
                start = f(self.level(idx));
                if idx < n - 1 {
                    idx += 1;
                }
                delta = f(self.level(idx) - start as f64);
                if prev == idx {
                    phase = 0.0;
                    rate = 0.0;
                } else {
                    let dt = self.pts[idx as usize].dt as f64;
                    if dt <= 0.0 {
                        rate = 1.0;
                        phase += 1.0;
                    } else {
                        rate = 1.0 / dt;
                        phase *= rate;
                    }
                }
            }
            value = start + self.shape(idx, phase) * delta;
        }
    }
}

// envelope state (the plugin's per-instance evaluation record)
#[derive(Clone, Copy)]
struct EnvSt {
    stage: i32,
    idx: i32,
    sub: i32,
    phase: f64,
    rate: f64,
    start: f32,
    delta: f32,
    out: f32,
    hold: bool,
}

impl Default for EnvSt {
    fn default() -> Self {
        Self { stage: 9, idx: 0, sub: 9, phase: 0.0, rate: 0.0, start: 0.0, delta: 0.0, out: 0.0, hold: false }
    }
}

impl EnvSt {
    fn begin(&mut self, c: &Curve) {
        if c.on == 0 {
            self.stage = 9;
            self.sub = 9;
            self.start = 0.0;
            self.delta = 0.0;
            self.out = 0.0;
            return;
        }
        self.idx = 0;
        self.stage = if c.decay < 0 { 3 } else { 1 };
        if c.pts[0].dt == 0.0 {
            self.rate = 1.0;
            self.phase = 1.0;
        } else {
            self.rate = c.scale / c.pts[0].dt as f64;
            self.phase = 0.0;
        }
        self.sub = self.stage;
        self.start = f(c.level(0));
        self.delta = 0.0;
        self.out = self.start;
        self.hold = c.zeroloop;
    }

    fn eval(&mut self, c: &Curve, adv: f64) {
        let n = c.pts.len() as i32;
        if !(self.idx >= 0 && self.idx <= n - 1) {
            return;
        }
        self.phase += adv * self.rate;
        while phase_wrap(self.phase) {
            if self.rate == 0.0 {
                self.phase = adv;
            } else {
                self.phase = (self.phase - 1.0) / self.rate;
            }
            self.start = f(c.level(self.idx));
            let stop;
            if self.idx < c.endpt || c.endpt < 0 || self.stage > 5 {
                if c.decay <= self.idx && c.decay >= 0 && self.sub < 3 {
                    self.stage = self.stage.max(3);
                    self.sub = 3;
                }
                if self.idx < n - 1 {
                    self.idx += 1;
                    stop = false;
                } else {
                    self.stage = 9;
                    stop = true;
                }
            } else if c.loop_ < 0 {
                stop = true;
            } else {
                self.sub = 4;
                self.idx = c.loop_ + 1;
                stop = self.hold;
            }
            self.delta = f(c.level(self.idx) - self.start as f64);
            if !stop {
                let dur = c.pts[self.idx as usize].dt as f64;
                if dur <= 0.0 {
                    self.rate = 1.0;
                    self.phase += 1.0;
                } else {
                    self.rate = c.scale / dur;
                    self.phase *= self.rate;
                }
            } else {
                self.phase = 0.0;
                self.rate = 0.0;
            }
        }
        if self.delta == 0.0 {
            self.out = self.start;
        } else {
            self.out = self.start + c.shape(self.idx, self.phase) * self.delta;
        }
    }

    // positioning at `pos` ticks: negative = not started yet
    fn position(&mut self, c: &Curve, pos: f64) {
        self.begin(c);
        if pos < 0.0 {
            if self.stage != 9 {
                self.rate = -1.0 / pos;
                self.phase = 0.0;
            }
            return;
        }
        let mut t = pos * c.scale;
        if c.loop_ >= 0 {
            let t0 = c.time(c.loop_);
            let len = c.time(c.endpt) - t0;
            if len > 0.0 {
                let q = trunc64((t - t0) / len) as f64;
                t = (t0 + (t - t0)) - q * len;
            }
        }
        self.eval(c, t / c.scale);
    }
}

// LFO waveform (shape and tension of the LFO object)
#[derive(Clone, Copy, Default)]
struct LfoWave {
    k: f32,
    ik: f32,
    l: f32,
    uni: bool,
    p5: u32,
    p6: u32,
    p7: u32,
    s0: f32,
    s1: f32,
    start_phase: u32,
}

impl LfoWave {
    fn build(&mut self, tension: i32, skew: i32, pw: i32, unipolar: bool) {
        let at = tension.abs() as f32 * 0.0078125f32;
        let a = f(dmath::exp(at as f64 * dmath::ln(21.0)) - 1.0) as f64 * 0.05;
        let sg = if tension == 0 { 0.0f32 } else if tension < 0 { -1.0 } else { 1.0 };
        self.k = sg * f(dmath::exp(f(a) as f64 * dmath::ln(9.999999843067494e17)) - 1.0);
        if self.k != 0.0 {
            self.ik = f(1.0 / (self.k as f64).abs());
            self.l = f(dmath::ln((self.k as f64).abs() + 1.0));
        }
        let sk = skew as f32 * 0.00390625f32;
        let pwf = pw as f32 * 0.0078125f32;
        self.uni = unipolar;
        if 0.0078125f32 >= pwf {
            self.p7 = 0xFFFF_FFFF;
        } else {
            self.p7 = rnd((((1.0f32 - pwf) * 4294967296.0f32) - 1.0f32) as f64) as u32;
        }
        let mut dd = (((1.0f32 - pwf) / 2.0f32) as f64) - (sk as f64) * (1.0 - (pwf as f64).abs());
        dd *= 4294967296.0;
        let hi = self.p7.wrapping_sub(1);
        if dd > hi as f64 {
            dd = hi as f64;
        } else if dd < 1.0 {
            dd = 1.0;
        }
        self.p5 = rnd(dd) as u32;
        if pwf < 0.0078125f32 {
            self.p6 = rnd(dd + (pwf * 4294967296.0f32) as f64) as u32;
            if self.p6 == 0 {
                self.p6 = 1;
            }
        } else {
            self.p6 = self.p5;
        }
        self.s0 = f(2.0 / self.p6 as f64);
        self.s1 = f(2.0 / self.p7.wrapping_sub(self.p5) as f64);
        self.start_phase = self.p5.wrapping_add(self.p7.wrapping_sub(self.p5) / 2).wrapping_add(1);
    }

    fn curve_k(&self, x: f64) -> f64 {
        if self.k == 0.0 {
            return x;
        }
        if self.k > 0.0 {
            return 1.0 - (dmath::exp((1.0 - x) * self.l as f64) - 1.0) * self.ik as f64;
        }
        (dmath::exp(x * self.l as f64) - 1.0) * self.ik as f64
    }

    fn value(&self, u: u32) -> f32 {
        if u > self.p7 {
            return 1.0;
        }
        let v;
        if u < self.p6 {
            v = 1.0f32 - (u as f32) * self.s0;
        } else if u < self.p5 {
            return -1.0;
        } else {
            v = ((u.wrapping_sub(self.p5)) as f32) * self.s1 - 1.0;
        }
        if !self.uni {
            let r = f(self.curve_k((v as f64).abs()));
            return if v.is_sign_negative() { -r } else { r };
        }
        let x = (v + 1.0) * 0.5;
        f(self.curve_k(x as f64) * 2.0 - 1.0)
    }
}

// ======================================================================================= kernels
// out = in * g with g ramping in the plugin's four lanes (frames 2i, 2i+1 start at g and
// g + inc, stepping 2*inc). In-place safe: each sample is read before it is stored.
fn ramp_mul(buf: &mut [f32], n: usize, g: f32, inc: f32) {
    let (mut l0, mut l1) = (g + 0.0f32, g + inc);
    let st = inc + inc;
    let full = (n >> 3) << 3;
    let mut fr = 0usize;
    while fr < full {
        buf[2 * fr] *= l0;
        buf[2 * fr + 1] *= l0;
        buf[2 * fr + 2] *= l1;
        buf[2 * fr + 3] *= l1;
        l0 += st;
        l1 += st;
        fr += 2;
    }
    while fr < n {
        buf[2 * fr] *= l0;
        buf[2 * fr + 1] *= l0;
        l0 += inc;
        fr += 1;
    }
}

// out += in * (gL, gR) ramping the same way
fn ramp_add_product(src: &[f32], dst: &mut [f32], n: usize, gl: f32, gr: f32, inc_l: f32, inc_r: f32) {
    let (mut a0, mut b0) = (gl + 0.0f32, gr + 0.0f32);
    let (mut a1, mut b1) = (gl + inc_l, gr + inc_r);
    let (sa, sb) = (inc_l + inc_l, inc_r + inc_r);
    let full = (n >> 3) << 3;
    let mut fr = 0usize;
    while fr < full {
        dst[2 * fr] = src[2 * fr] * a0 + dst[2 * fr];
        dst[2 * fr + 1] = src[2 * fr + 1] * b0 + dst[2 * fr + 1];
        dst[2 * fr + 2] = src[2 * fr + 2] * a1 + dst[2 * fr + 2];
        dst[2 * fr + 3] = src[2 * fr + 3] * b1 + dst[2 * fr + 3];
        a0 += sa;
        b0 += sb;
        a1 += sa;
        b1 += sb;
        fr += 2;
    }
    while fr < n {
        dst[2 * fr] = src[2 * fr] * a0 + dst[2 * fr];
        dst[2 * fr + 1] = src[2 * fr + 1] * b0 + dst[2 * fr + 1];
        a0 += inc_l;
        b0 += inc_r;
        fr += 1;
    }
}

// in-place gain with the plugin's fast paths (0 clears, 1 keeps)
fn gain_in_place(buf: &mut [f32], n: usize, g: f32, inc: f32) {
    if inc != 0.0 {
        ramp_mul(buf, n, g, inc);
        return;
    }
    if g == 0.0 && g.to_bits() == 0 {
        buf[..2 * n].fill(0.0);
    } else if g.to_bits() != 1.0f32.to_bits() {
        for v in buf[..2 * n].iter_mut() {
            *v *= g;
        }
    }
}

fn add_gained(src: &[f32], dst: &mut [f32], n: usize, g: f32, inc: f32) {
    if inc != 0.0 {
        ramp_add_product(src, dst, n, g, g, inc, inc);
        return;
    }
    if g.to_bits() == 0 {
        return;
    }
    if g.to_bits() == 1.0f32.to_bits() {
        for i in 0..2 * n {
            dst[i] = src[i] + dst[i];
        }
    } else {
        for i in 0..2 * n {
            dst[i] = src[i].mul_add(g, dst[i]); // FL's IPP library (AVX2 path): fused multiply-add
        }
    }
}

// the plugin's block ramp of a control: start = previous target, per-sample increment limited
#[derive(Clone, Copy, Default)]
struct Ramp {
    prev: f32,
    start: f32,
    inc: f32,
}

impl Ramp {
    fn to(&mut self, target: f32, max_step: f32, n: i32) {
        self.start = self.prev;
        let mut inc = target - self.start;
        if inc != 0.0 {
            self.prev = target;
            inc /= n as f32;
            if max_step < inc.abs() {
                inc = max_step.copysign(inc);
                self.prev = self.start + inc * n as f32;
                if (self.prev.abs().to_bits() as u32) < (K_TINY.to_bits() as u32) {
                    self.prev = 0.0;
                    inc = (-self.start) / n as f32;
                }
            }
        }
        self.inc = inc;
    }
}

// 2:1 polyphase IIR half-band stage (two chains of three first-order all-passes), up and down
const K_HA: [f64; 3] = [0.14737711360104661, 0.48246854276970014, 0.88300502576937312];
const K_HB: [f64; 3] = [0.039151597734460045, 0.30264684832849342, 0.6746159185469639];

#[derive(Clone)]
struct HalfBand {
    s: [[f64; 2]; 12], // per channel: A1 A2 A3 B1 B2 B3 outputs, then the previous inputs
}

impl Default for HalfBand {
    fn default() -> Self {
        Self { s: [[0.0; 2]; 12] }
    }
}

impl HalfBand {
    fn clear(&mut self) {
        self.s = [[0.0; 2]; 12];
    }

    fn flush(&mut self) {
        for i in 0..6 {
            for c in 0..2 {
                self.s[i][c] = flush_d(self.s[i][c]);
            }
        }
    }

    fn up(&mut self, x: &[f32], y: &mut [f32], m: usize) {
        // m input frames -> 2m output frames
        for n in 0..m {
            for c in 0..2 {
                let v = x[2 * n + c] as f64;
                let a1 = self.s[6][c] + (v - self.s[0][c]) * K_HA[0];
                self.s[6][c] = v;
                self.s[0][c] = a1;
                let b1 = self.s[9][c] + (v - self.s[3][c]) * K_HB[0];
                self.s[9][c] = v;
                self.s[3][c] = b1;
                let a2 = self.s[7][c] + (a1 - self.s[1][c]) * K_HA[1];
                self.s[7][c] = a1;
                self.s[1][c] = a2;
                let b2 = self.s[10][c] + (b1 - self.s[4][c]) * K_HB[1];
                self.s[10][c] = b1;
                self.s[4][c] = b2;
                let a3 = self.s[8][c] + (a2 - self.s[2][c]) * K_HA[2];
                self.s[2][c] = a3;
                let b3 = self.s[11][c] + (b2 - self.s[5][c]) * K_HB[2];
                self.s[5][c] = b3;
                self.s[8][c] = a2;
                self.s[11][c] = b2;
                y[4 * n + c] = b3 as f32;
                y[4 * n + 2 + c] = a3 as f32;
            }
        }
        self.flush();
    }

    fn down(&mut self, x: &[f32], y: &mut [f32], m: usize) {
        // 2m input frames -> m output frames; y may alias x (each frame read before stored)
        for n in 0..m {
            for c in 0..2 {
                let e = x[4 * n + c] as f64;
                let o = x[4 * n + 2 + c] as f64;
                let a1 = self.s[6][c] + (e - self.s[0][c]) * K_HA[0];
                self.s[6][c] = e;
                self.s[0][c] = a1;
                let b1 = self.s[9][c] + (o - self.s[3][c]) * K_HB[0];
                self.s[9][c] = o;
                self.s[3][c] = b1;
                let a2 = self.s[7][c] + (a1 - self.s[1][c]) * K_HA[1];
                self.s[7][c] = a1;
                self.s[1][c] = a2;
                let b2 = self.s[10][c] + (b1 - self.s[4][c]) * K_HB[1];
                self.s[10][c] = b1;
                self.s[4][c] = b2;
                let a3 = self.s[8][c] + (a2 - self.s[2][c]) * K_HA[2];
                self.s[8][c] = a2;
                self.s[2][c] = a3;
                let b3 = self.s[11][c] + (b2 - self.s[5][c]) * K_HB[2];
                self.s[11][c] = b2;
                self.s[5][c] = b3;
                y[2 * n + c] = ((b3 + a3) * 0.5) as f32;
            }
        }
        self.flush();
    }
}

// ======================================================================================= filter stage

#[derive(Clone, Default)]
struct Stage {
    code: i32,  // biquad design code
    gain: f32,  // Mango output gain
    f: f32,
    q: f32,     // SVF / Lime coefficients
    st: [f64; 10], // kernel state (doubles for SVF/biquad/Lime; Mango uses mst)
    mst: [f32; 10],
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64, // biquad (normalised)
    coef: f64,
    drive: f64, // Mango
    rf: Ramp,
    rq: Ramp, // ramps of f and q (rf.prev starts at 0.5, rq.prev at 1.0 / 0.1)
}

fn biquad_design(s: &mut Stage, code: i32, a: f64, alpha: f64, sn: f64, cs: f64) {
    if code < 6 {
        let d = 1.0 / (alpha + 1.0);
        s.a1 = d * cs * -2.0;
        s.a2 = d * (1.0 - alpha);
        if code == 5 {
            s.b1 = s.a1;
            s.b0 = s.a2;
            s.b2 = 1.0;
        } else if code == 1 {
            s.b1 = d * (1.0 - cs);
            s.b0 = s.b1 * 0.5f32 as f64;
            s.b2 = s.b0;
        } else if code == 2 {
            s.b1 = 0.0;
            s.b0 = d * alpha;
            s.b2 = d * -alpha;
        } else if code == 3 {
            s.b1 = s.a1;
            s.b0 = d;
            s.b2 = d;
        } else if code == 4 {
            s.b1 = d * -(cs + 1.0);
            s.b0 = -s.b1 * (0.5f32 as f64);
            s.b2 = s.b0;
        }
    } else if code == 6 {
        let e = (a - 1.0) * cs;
        let t = alpha * sn;
        let d = 1.0 / (a + 1.0 + e + t);
        s.a1 = d * ((a - 1.0) + (a + 1.0) * cs) * -2.0;
        s.a2 = d * ((a + 1.0 + e) - t);
        s.b1 = d * a * 2.0 * ((a - 1.0) - (a + 1.0) * cs);
        s.b0 = d * a * (((a + 1.0) - e) + t);
        s.b2 = d * a * (((a + 1.0) - e) - t);
    } else if code == 7 {
        let d = 1.0 / (alpha / a + 1.0);
        s.a1 = d * cs * -2.0;
        s.a2 = d * (1.0 - alpha / a);
        s.b1 = s.a1;
        s.b0 = d * (alpha * a + 1.0);
        s.b2 = d * (1.0 - alpha * a);
    } else if code == 8 {
        let e = (a - 1.0) * cs;
        let t = alpha * sn;
        let d = 1.0 / (((a + 1.0) - e) + t);
        s.a1 = d * ((a - 1.0) - (a + 1.0) * cs) * 2.0;
        s.a2 = d * (((a + 1.0) - e) - t);
        s.b1 = d * a * -2.0 * ((a - 1.0) + (a + 1.0) * cs);
        s.b0 = d * a * (a + 1.0 + e + t);
        s.b2 = d * a * ((a + 1.0 + e) - t);
    }
}

// the plugin runtime's math (DelphiMath): Power for doubles and singles
fn powf32(x: f32, y: f32) -> f32 {
    if y == 0.0 {
        return 1.0;
    }
    if x == 0.0 && y > 0.0 {
        return 0.0;
    }
    if y.trunc() == y {
        return dmath::int_power(x as f64, rnd(y as f64)) as f32;
    }
    dmath::exp(y as f64 * dmath::ln(x as f64)) as f32
}

// articulator runtime
struct ArtRt {
    mode: i32, // 1 additive (pan, cutoff, resonance), 0 multiplicative
    base: f32,
    env_depth: f32,
    lfo_depth: f32,
    env: Curve,
    lfo_env: Curve,
    wave: LfoWave,
    env_on: bool,
    lfo_on: bool,
    lfo_inc: f64,
    lfo_inc_pos: f64, // per tick (0 when frozen) / for positioning
    lfo_phase: u32,
    phase_offset: u32,
    es: EnvSt,
    ls: EnvSt,
    lfo_out: f32,
    maps: [Vec<f32>; 3], // X, Y, follower (1025 points; empty = default map)
    out: f32,
    #[allow(dead_code)]
    active: bool,
}

impl Default for ArtRt {
    fn default() -> Self {
        Self {
            mode: 0,
            base: 0.0,
            env_depth: 1.0,
            lfo_depth: 0.0,
            env: Curve::default(),
            lfo_env: Curve::default(),
            wave: LfoWave::default(),
            env_on: false,
            lfo_on: false,
            lfo_inc: 0.0,
            lfo_inc_pos: 0.0,
            lfo_phase: 0,
            phase_offset: 0,
            es: EnvSt::default(),
            ls: EnvSt::default(),
            lfo_out: 0.0,
            maps: Default::default(),
            out: 0.0,
            active: false,
        }
    }
}

impl ArtRt {
    fn tick(&mut self) {
        if self.env_on {
            let c = self.env.clone();
            self.es.eval(&c, 1.0);
            if self.mode == 1 {
                self.out += self.es.out * self.env_depth;
            } else {
                self.out *= self.es.out * self.env_depth;
            }
        }
        if self.lfo_on {
            let mut adv2 = 1.0f64;
            if self.ls.idx == 0 && self.ls.stage < 9 && !phase_wrap(self.ls.phase) {
                let x = 1.0 + (self.ls.phase - 1.0) / self.ls.rate;
                adv2 = if x > 0.0 { x } else { 0.0 };
            }
            let c = self.lfo_env.clone();
            self.ls.eval(&c, 1.0);
            if self.ls.idx != 0 || self.ls.stage > 8 || phase_wrap(self.ls.phase) {
                self.lfo_phase = self.lfo_phase.wrapping_add(rnd(adv2 * self.lfo_inc) as u32);
                self.lfo_out = self.ls.out * self.wave.value(self.lfo_phase);
            }
            if self.mode == 1 {
                self.out += self.lfo_out * self.lfo_depth;
            } else {
                self.out *= self.lfo_out * self.lfo_depth * 2.0 + 1.0;
            }
        }
    }

    // the transport resync of one articulator (with `full`, the LFO too)
    fn position(&mut self, pos: f64, full: bool) {
        if full {
            let c = self.lfo_env.clone();
            self.ls.begin(&c);
            self.lfo_out = 0.0;
        }
        if full && self.lfo_on {
            let c = self.lfo_env.clone();
            self.ls.position(&c, pos);
            self.lfo_phase = self.wave.start_phase.wrapping_add(self.phase_offset);
            self.lfo_phase = self.lfo_phase.wrapping_add(rnd(pos * self.lfo_inc_pos) as u32);
        }
        let c = self.env.clone();
        self.es.position(&c, pos);
    }
}

// unit runtime
struct UnitRt {
    index: usize,
    #[allow(dead_code)]
    enabled: bool,
    type_: i32,
    mode: i32,
    n: i32, // index of the last stage (mode - 1, -2 for the alternate modes)
    alt: bool,
    flat: bool,
    q_exp: f32,
    bw_mode: f32,
    k: f32,
    c0: f32,
    r0: f32,
    l: f32,
    b: f32,
    h: f32,
    ws_pre: f32,
    ws_mix: f32,
    in_: f32,
    next: f32,
    pan: f32,
    vol: f32,
    art: [ArtRt; 8],
    st: [Stage; 3],
    cut: f32,
    res: f32,
    gain: [f32; 3], // L/B/H (or shelf gain / Mango drive in gain[0])
    gr: [Ramp; 3],
    #[allow(dead_code)]
    qr0: Ramp, // stage-0 q ramp of the SVF (shares the stage record)
    // waveshaper
    ws_tab: Vec<i16>, // entry k at ws_tab[k + 1]
    ws_n: i32,
    ws_uni: bool,
    mix: f32,
    mix_ramp: Ramp,
    follow1: bool,
    // pan matrix (LL, RR, R->L, L->R)
    pm: [f32; 4],
    pr: [Ramp; 4],
}

impl Default for UnitRt {
    fn default() -> Self {
        Self {
            index: 0,
            enabled: false,
            type_: 0,
            mode: 1,
            n: 0,
            alt: false,
            flat: false,
            q_exp: 1.0,
            bw_mode: 0.0,
            k: 1.0,
            c0: 0.0,
            r0: 0.0,
            l: 0.0,
            b: 0.0,
            h: 0.0,
            ws_pre: 0.0,
            ws_mix: 0.0,
            in_: 1.0,
            next: 0.0,
            pan: 0.0,
            vol: 0.0,
            art: Default::default(),
            st: Default::default(),
            cut: 0.0,
            res: 0.0,
            gain: [0.0; 3],
            gr: Default::default(),
            qr0: Ramp::default(),
            ws_tab: Vec::new(),
            ws_n: 0,
            ws_uni: false,
            mix: 0.0,
            mix_ramp: Ramp::default(),
            follow1: false,
            pm: [0.0; 4],
            pr: Default::default(),
        }
    }
}

// ======================================================================================= engine
struct Impl {
    s: State, // working copy (parameters change it)
    render: bool,
    fs: i32,
    order: i32,
    factor: i32,
    fs_int: i32,
    k_rate: f64,
    max_step: f32,
    tick_n: i32,
    counter: i32,
    tau: f64,
    smooth_coef: f32,
    bpm: f32,
    playing: bool,
    song_beats: f64,
    master: f32,
    master_lfo: f32,
    foll_level: f32,
    foll_coef: [f32; 2],
    foll_env: f32,
    foll_peak: f32,
    foll_mode: i32,
    mod_sm: [f32; 2],
    map_idx: [i32; 3],
    silence: i32,
    silence_init: i32,
    first_tick: bool,
    u: [UnitRt; 8],
    list: Vec<usize>, // enabled units in order
    active_arts: Vec<usize>, // (unit * 8 + articulator) indices
    up: [HalfBand; 4],
    dn: [HalfBand; 4],
    // CENTER
    dc_y: [f64; 2],
    dc_v: [f64; 2],
    dc_a: f32,
    dc_b: f32,
    bin: Vec<f32>,
    bout: Vec<f32>,
    bacc: Vec<f32>,
    b2: Vec<f32>,
    b3: Vec<f32>,
    b4: Vec<f32>,
}

impl Impl {
    fn new(state: State) -> Self {
        let mut imp = Self {
            s: state,
            render: false,
            fs: 44100,
            order: 0,
            factor: 1,
            fs_int: 44100,
            k_rate: 1.0,
            max_step: 0.005,
            tick_n: 64,
            counter: 0,
            tau: 0.0,
            smooth_coef: 0.968,
            bpm: 140.0,
            playing: false,
            song_beats: 0.0,
            master: 1.0,
            master_lfo: 1.0,
            foll_level: 1.0,
            foll_coef: [0.0; 2],
            foll_env: 0.0,
            foll_peak: 0.0,
            foll_mode: 0,
            mod_sm: [0.0; 2],
            map_idx: [0; 3],
            silence: 0,
            silence_init: 8820,
            first_tick: false,
            u: Default::default(),
            list: Vec::new(),
            active_arts: Vec::new(),
            up: Default::default(),
            dn: Default::default(),
            dc_y: [0.0; 2],
            dc_v: [0.0; 2],
            dc_a: 0.0,
            dc_b: 0.96,
            bin: Vec::new(),
            bout: Vec::new(),
            bacc: Vec::new(),
            b2: Vec::new(),
            b3: Vec::new(),
            b4: Vec::new(),
        };
        imp.load();
        imp
    }

    // ------------------------------------------------------------------------------------ setup
    fn globals(&mut self) {
        self.master = curve11(self.s.g[0]);
        self.master_lfo = scurve11(self.s.g[1]);
        self.foll_level = curve11(self.s.g[2]);
        let ml = self.master_lfo;
        for un in self.u.iter_mut() {
            for a in un.art.iter_mut() {
                a.lfo_depth = ml;
            }
        }
        for i in 0..8 {
            self.unit_params(i);
        }
    }

    fn unit_params(&mut self, i: usize) {
        let p = self.s.u[i].p;
        let master = self.master;
        let master_lfo = self.master_lfo;
        let solo = self.s.solo;
        let un = &mut self.u[i];
        let cut_art = &mut un.art[2];
        cut_art.env_depth = p[0] as f32 * 0.0078125;
        cut_art.lfo_depth = cut_art.env_depth * master_lfo;
        un.c0 = p[1] as f32 * 0.00390625;
        un.r0 = p[2] as f32 * 0.00390625;
        un.l = curve11(p[3]);
        un.b = curve11(p[4]);
        un.h = curve11(p[5]);
        un.ws_pre = p[6] as f32 * 0.0078125;
        un.ws_mix = p[7] as f32 * 0.0078125;
        un.in_ = scurve11(p[10]);
        un.pan = p[8] as f32 * 0.0078125;
        un.vol = if solo < 0 || solo as usize == i { curve11(p[9]) * master } else { 0.0 };
        self.build_list();
    }

    fn build_list(&mut self) {
        self.list.clear();
        let foll_mode = self.foll_mode;
        for i in 0..8 {
            let enabled = self.s.u[i].enabled;
            self.u[i].next = 0.0;
            self.u[i].follow1 = false;
            if !enabled {
                continue;
            }
            self.list.push(i);
            if i > 0 && self.s.u[i - 1].enabled {
                let nx = scurve11(self.s.u[i - 1].p[11]);
                self.u[i].next = nx;
            }
            self.u[i].follow1 = foll_mode == 2 && i == 0;
        }
    }

    fn unit_setup(&mut self, i: usize, reset_gains: bool) {
        let (su_type, su_mode, su_flat) = (self.s.u[i].type_, self.s.u[i].mode, self.s.u[i].flat);
        let k_rate = self.k_rate;
        let un = &mut self.u[i];
        un.type_ = su_type;
        un.mode = su_mode;
        un.flat = su_flat;
        un.n = su_mode - 1;
        let lime_q = if su_type == 1 || su_type == 2 { 0.1f32 } else { 1.0 };
        let mut bm = su_mode as f32;
        if un.n >= 0 {
            un.alt = un.n > 2;
            if un.alt {
                un.n -= 2;
            }
            if su_type == 11 {
                un.q_exp = (1.0 / (un.n as f64 / 4.0 + 1.0)) as f32;
            } else {
                un.q_exp = (1.0 / (un.n + 1) as f64) as f32;
            }
            if su_type == 5 {
                bm = 1.0 / bm;
            }
            un.k = k_rate as f32;
            for k in 0..=un.n as usize {
                let stg = &mut un.st[k];
                stg.st = [0.0; 10];
                stg.mst = [0.0; 10];
                stg.rq.inc = 0.0;
            }
            for k in 1..=un.n as usize {
                un.st[k].q = lime_q;
            }
        }
        un.bw_mode = (bm as f64 * K_LN2_HALF) as f32;
        for stg in un.st.iter_mut() {
            stg.rf.prev = 0.5;
            stg.rq.prev = lime_q;
        }
        if reset_gains {
            for k in 0..4 {
                un.pr[k].prev = un.pm[k];
            }
            for g in un.gr.iter_mut() {
                g.prev = 0.0;
            }
            un.mix_ramp.prev = 0.0;
        }
    }

    fn ws_table(&mut self, i: usize) {
        let su = self.s.u[i].clone();
        let un = &mut self.u[i];
        un.ws_tab.clear();
        if !su.ws_on {
            return;
        }
        let mut c = Curve::default();
        c.build(&su.ws, if su.ws_bip != 0 { 0.5 } else { 0.0 }, true);
        c.scale = 1.0;
        let bip = if su.ws_bip != 0 { 1 } else { 0 };
        un.ws_uni = bip != 0;
        let n = (bip + 1) * 0x4000 - 1;
        un.ws_n = n;
        un.ws_tab.resize(n as usize + 3, 0);
        let mut v = vec![0.0f32; n as usize + 1];
        c.table(&mut v, f(1.0 / n as f64) as f64);
        let full = ((bip + 1) * 0x8000 - 1) as f32;
        for k in 0..=n as usize {
            let q = rnd((v[k] * full) as f64).clamp(-0x8000, 0x7fff);
            un.ws_tab[k + 1] = q as i16;
        }
        un.ws_tab[0] = un.ws_tab[1];
        un.ws_tab[n as usize + 2] = un.ws_tab[n as usize + 1];
    }

    fn art_setup(&mut self, i: usize) {
        for a in 0..8 {
            let sa = self.s.u[i].art[a].clone();
            let un = &mut self.u[i];
            let ar = &mut un.art[a];
            ar.mode = if a == 0 || a == 2 || a == 3 { 1 } else { 0 };
            let off = ar.mode as f64 * 0.5;
            ar.base = sa.base;
            if a != 2 {
                ar.env_depth = sa.env_depth;
            }
            let pat = self.s.g[5] as usize - 1;
            ar.env.build(&sa.pat[pat], off, false);
            ar.env_on = ar.env.on != 0;
            ar.lfo_env.build(&sa.lfo, 0.5, false);
            ar.lfo_on = ar.lfo_env.on != 0;
            ar.wave.build(sa.lfo_knobs[1], sa.lfo_knobs[2], sa.lfo_knobs[3], (sa.lfo.flags & 4) != 0);
            ar.phase_offset = sa.lfo_knobs[4] as u32;
            for m in 0..3 {
                let mut c = Curve::default();
                c.build(&sa.maps[m], off, true);
                c.scale = 1.0;
                let tab = &mut ar.maps[m];
                if c.is_default() {
                    tab.clear();
                } else {
                    tab.resize(1025, 0.0f32);
                    c.table(tab, 0.0009765625f64);
                }
            }
        }
    }

    fn lfo_setup(&mut self, ui: usize, ai: usize) {
        let knobs = self.s.u[ui].art[ai].lfo_knobs;
        let lfo_flags = self.s.u[ui].art[ai].lfo.flags;
        let ar = &mut self.u[ui].art[ai];
        ar.wave.build(knobs[1], knobs[2], knobs[3], (lfo_flags & 4) != 0);
        self.time_scales();
    }

    // a new pattern number: every articulator switches to that envelope, repositioned
    fn select_pattern(&mut self) {
        let pat = (self.s.g[5] - 1) as usize;
        for i in 0..8 {
            for a in 0..8 {
                let e = self.s.u[i].art[a].pat[pat].clone();
                let ar = &mut self.u[i].art[a];
                let off = ar.mode as f64 * 0.5;
                ar.env.build(&e, off, false);
                ar.env_on = ar.env.on != 0;
            }
        }
        self.time_scales();
        let keep = self.playing;
        if !self.s.sync_patterns {
            self.playing = false;
        }
        self.resync(false);
        self.playing = keep;
    }

    fn foll_setup(&mut self) {
        self.foll_mode = 0;
        for un in self.u.iter() {
            for a in un.art.iter() {
                if !a.maps[2].is_empty() {
                    self.foll_mode = 1;
                }
            }
        }
        if self.foll_mode == 0 {
            self.map_idx[2] = 0;
            self.foll_env = 0.0;
            self.foll_peak = 0.0;
        } else {
            self.foll_mode += self.s.use1;
        }
        self.build_list();
    }

    fn foll_coefs(&mut self) {
        let per_ms = self.fs_int as f64 * 0.0125;
        for k in 0..2 {
            let x = self.s.g[3 + k] as f64 * 6.103515625e-05;
            let mut t = dmath::exp(f(x) as f64 * dmath::ln(81.0));
            t = f(t - 1.0) as f64 * per_ms;
            self.foll_coef[k] = if t > 0.0 { f(dmath::exp(dmath::ln(0.01) / t)) } else { 0.0 };
        }
    }

    fn time_scales(&mut self) {
        let t = self.tau * 96.0 / 44100.0;
        let free_scale = t * 2.0;
        let tempo_scale = t * self.bpm as f64 / 60.0;
        for ui in 0..8 {
            for ai in 0..8 {
                let knobs0 = self.s.u[ui].art[ai].lfo_knobs[0];
                let a = &mut self.u[ui].art[ai];
                a.env.scale = if a.env.flags & 1 != 0 { tempo_scale } else { free_scale };
                a.lfo_env.scale = if a.lfo_env.flags & 1 != 0 { tempo_scale } else { free_scale };
                let x = knobs0 as f64 * 1.52587890625e-05;
                let mut inc = f(dmath::exp(f(x) as f64 * dmath::ln(10001.0)) - 1.0) as f64 * 6871947.6736 * a.lfo_env.scale;
                if inc > 805306368.0 {
                    inc = 805306368.0;
                }
                a.lfo_inc_pos = rnd(inc) as f64;
                a.lfo_inc = if a.lfo_env.flags & 8 != 0 { 0.0 } else { a.lfo_inc_pos };
            }
        }
    }

    fn rate_setup(&mut self) {
        self.order = if self.render { (self.s.os * 2).min(4) } else { self.s.os }.clamp(0, 4);
        self.factor = 1 << self.order;
        self.fs_int = (self.fs * self.factor).max(1);
        self.k_rate = 44100.0 / self.fs_int as f64;
        self.max_step = f(self.k_rate * 0.001) * 10.0f32;
        self.silence_init = rnd(self.fs_int as f64 / 5.0) as i32;
        let v = if self.s.hq > 0 || self.render { 8 } else { 64 };
        let t0 = (v * self.fs_int) as f64 / 44100.0;
        self.tick_n = (rnd(t0 / 4.0) * 4).max(4) as i32;
        self.tau = (self.tick_n * v) as f64 / (t0 * 96.0);
        self.smooth_coef = f(dmath::exp(dmath::ln(0.01) * self.tau / 96.0));
        self.time_scales();
        self.foll_coefs();
        self.dc_a = f(1.0070234999999998 / self.fs as f64);
        self.dc_b = 0.96;
        self.dc_y = [0.0; 2];
        self.dc_v = [0.0; 2];
        for h in self.up.iter_mut() {
            h.clear();
        }
        for h in self.dn.iter_mut() {
            h.clear();
        }
        for i in 0..8 {
            self.unit_setup(i, true);
        }
        self.resync(true);
    }

    fn load(&mut self) {
        self.foll_mode = 0;
        for i in 0..8 {
            self.u[i].index = i;
        }
        for i in 0..8 {
            self.ws_table(i);
            self.art_setup(i);
        }
        self.foll_setup();
        self.globals();
        for i in 0..8 {
            self.unit_setup(i, true);
        }
        self.rate_setup();
    }

    // transport resync: every articulator of every unit restarted at the song position (ticks)
    fn resync(&mut self, full: bool) {
        if full {
            self.counter = 0;
        }
        let mut pos = 0.0f64;
        if self.playing {
            // FL's host time in ticks (PPQ 96) -> samples
            pos = (self.song_beats * 96.0 * self.fs_int as f64 * 240.0) / (self.bpm as f64 * 96.0f32 as f64 * 4.0);
        }
        pos = ((pos - self.tick_n as f64) + self.counter as f64) / self.tick_n as f64;
        self.active_arts.clear();
        for ui in 0..8 {
            for ai in 0..8 {
                let a = &mut self.u[ui].art[ai];
                if !a.env_on && !a.lfo_on && a.maps[0].is_empty() && a.maps[1].is_empty() && a.maps[2].is_empty() {
                    a.out = a.base;
                    continue;
                }
                self.active_arts.push(ui * 8 + ai);
                if full {
                    let keep = a.out;
                    a.position(pos, true);
                    a.out = keep;
                } else {
                    let c = a.env.clone();
                    a.es.position(&c, pos);
                }
            }
        }
    }

    // ---------------------------------------------------------------------------------- per tick
    fn control_tick(&mut self) {
        let target = [self.s.mod_x, self.s.mod_y];
        for k in 0..2 {
            let tg = target[k] as f32;
            if !self.s.smooth {
                self.mod_sm[k] = tg;
            } else {
                self.mod_sm[k] = tg + (self.mod_sm[k] - tg) * self.smooth_coef;
            }
            self.map_idx[k] = rnd(self.mod_sm[k] as f64).clamp(0, 1024) as i32;
        }
        if self.foll_mode > 0 {
            self.map_idx[2] = rnd((self.foll_peak * 1024.0f32) as f64).clamp(0, 1024) as i32;
            self.foll_peak = 0.0;
        }
        let arts = self.active_arts.clone();
        let map_idx = self.map_idx;
        for idx in arts {
            let (ui, ai) = (idx / 8, idx % 8);
            let a = &mut self.u[ui].art[ai];
            a.out = a.base;
            for m in 0..3 {
                if a.maps[m].is_empty() {
                    continue;
                }
                let mut v = a.maps[m][map_idx[m] as usize];
                if m == 2 {
                    v *= a.env_depth;
                }
                if a.mode == 0 {
                    a.out *= v;
                } else {
                    a.out += v;
                }
            }
            a.tick();
        }
    }
}

// x87: the follower stays in extended precision within the block (f64 here).
fn follower_run(env: &mut f64, peak: &mut f32, level: f32, coef: &[f32; 2], x: &[f32], n: usize) {
    let lvl = level as f64;
    let att = coef[0] as f64;
    let rel = coef[1] as f64;
    for i in 0..n {
        let m = x[2 * i].abs().max(x[2 * i + 1].abs());
        let v = m as f64 * lvl;
        let c = if v > *env { att } else { rel };
        *env = v + (*env - v) * c;
        let mut st = *env as f32;
        if (st.to_bits() as u32) < (K_TINY.to_bits() as u32) {
            st = 0.0;
            *env = 0.0;
        }
        if st > *peak {
            *peak = st;
        }
    }
}

// ======================================================================================= coefficients
fn coefs(un: &mut UnitRt) {
    let c = un.cut;
    let mut r = un.res as f64;
    let t = un.type_;
    let kd = un.k as f64;
    let alpha = |x: f64, n: i32| powf32(x as f32, if n == 1 { 0.5 } else { 0.75 }) as f64;
    let clamp_w = |w: f64| if w <= 2.849517146113191 { if w < 0.0 { 0.0 } else { w } } else { 2.849517146113191 };
    let curve_x = |base: f64, mult: f64| (f(dmath::exp(c as f64 * dmath::ln(base)) - 1.0) as f64) * mult;
    if t == 0 {
        let mut x = 0.0f64;
        if (c as f64) > 0.0 {
            x = curve_x(51.0, 0.01590000092983246);
        }
        for i in (0..=un.n).rev() {
            let w = (x + 0.005) * kd;
            let fv = (if w <= 0.625 { dmath::sin(w) } else { dmath::sin(0.625) }) * 2.0;
            un.st[i as usize].f = f(fv);
            if un.alt {
                x = alpha(x, un.n);
            }
        }
        let mut q = 1.0f64;
        if r > 0.0 {
            q = 0.2;
            if r < 1.0 {
                q = 1.0 - r * 0.8999999761581421;
            }
        }
        if un.flat {
            q *= q;
        }
        un.st[0].q = f(q);
        return;
    }
    if t == 1 || t == 2 {
        if un.flat {
            r = r * ((c as f64) + 1.0) * (0.5f32 as f64);
        }
        let mut x = 0.0f64;
        if (c as f64) > 0.0 {
            x = curve_x(76.0, 0.01324).min(1.6);
        }
        let mut q = 1.0f64;
        if r > 0.0 {
            q = 50.0;
            if r < 1.0 {
                q = f(dmath::exp(f(r) as f64 * dmath::ln(1001.0)) - 1.0) as f64 * 0.049 + 1.0;
            }
        }
        if un.n > 0 {
            q = powf32(q as f32, un.q_exp) as f64;
        }
        let kk = kd * 1.5707963267948966;
        for i in (0..=un.n).rev() {
            let stg = &mut un.st[i as usize];
            let w = (x + 0.007) * kk;
            let cs = dmath::cos(w.min(1.2566370614359172));
            stg.f = f(2.0 - cs * 2.0);
            let tm = cs - 1.0;
            let sq = (-tm * tm * tm).sqrt();
            stg.q = f((sq * K_SQRT2_F as f64) / (q * tm) + 1.0);
            if (stg.q as f64) < 0.1 {
                stg.q = 0.1;
            }
            if un.alt {
                x = alpha(x, un.n);
            }
        }
        return;
    }
    const CODES: [i32; 11] = [0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
    if (3..=10).contains(&t) {
        if un.flat {
            r = r * ((c as f64) + 1.0) * (0.5f32 as f64);
        }
        let mut x = 0.0f64;
        if t == 3 {
            if (c as f64) > 0.0 {
                x = curve_x(1501.0, 0.0006646666442975402);
            }
        } else if (c as f64) > 0.0 {
            x = curve_x(1501.0, 0.00039993334212340415);
            let lim = if t == 6 { 0.6001 } else { 1.0001 };
            if lim < x {
                x = lim;
            }
        }
        let kk = kd * 6.283185307179586;
        let off = if t == 3 { 0.003 } else { 0.0001 };
        let mut par: f64;
        let (mut a_gain, mut ga) = (0.0f64, 0.0f64);
        if t == 3 || t == 6 || t == 7 {
            let mut qq = 0.1f64;
            if r > 0.0 {
                qq = 50.0;
                if r < 1.0 {
                    qq = f(dmath::exp(f(r) as f64 * dmath::ln(2001.0)) - 1.0) as f64 * 0.024950001388788223 + 0.1;
                }
            }
            if un.n > 0 {
                qq = powf32(qq as f32, un.q_exp) as f64;
            }
            par = 0.5 / qq;
        } else if t == 4 || t == 5 {
            par = 0.01;
            if r > 0.0 {
                par = 12.0;
                if r < 1.0 {
                    par = f(dmath::exp(f(r) as f64 * dmath::ln(101.0)) - 1.0) as f64 * 0.11989999562501907 + 0.01;
                }
            }
        } else if t == 8 || t == 10 {
            let rr = 1.0 - r;
            let mut sl = 0.1f64;
            if rr > 0.0 {
                sl = 1.0;
                if rr < 1.0 {
                    sl = f(dmath::exp(f(rr) as f64 * dmath::ln(3.0)) - 1.0) as f64 * 0.44999998807907104 + 0.1;
                }
            }
            a_gain = un.gain[0] as f64;
            if un.n > 0 {
                a_gain = dmath::power(a_gain, un.q_exp as f64);
            }
            ga = a_gain.sqrt();
            par = ((a_gain + 1.0 / a_gain) * (1.0 / sl - 1.0) + 2.0).sqrt();
        } else {
            // t == 9
            let rr = 1.0 - r;
            let mut bw = 0.1f64;
            if rr > 0.0 {
                bw = 100.0;
                if rr < 1.0 {
                    bw = f(dmath::exp(f(rr) as f64 * dmath::ln(2001.0)) - 1.0) as f64 * 0.049949999898672104 + 0.1;
                }
            }
            a_gain = un.gain[0] as f64;
            if un.n > 0 {
                a_gain = dmath::power(a_gain, un.q_exp as f64);
            }
            par = bw;
        }
        for i in (0..=un.n).rev() {
            let idx = i as usize;
            let w = clamp_w((x + off) * kk);
            let sn = dmath::sin(w);
            let cs = dmath::cos(w);
            un.st[idx].code = CODES[t as usize];
            let code = un.st[idx].code;
            if t == 3 || t == 6 || t == 7 {
                biquad_design(&mut un.st[idx], code, 0.0, sn * par, sn, cs);
            } else if t == 4 || t == 5 {
                let a = dmath::sinh((par * un.bw_mode as f64 * w) / sn);
                biquad_design(&mut un.st[idx], code, 0.0, sn * a, sn, cs);
            } else if t == 8 || t == 10 {
                biquad_design(&mut un.st[idx], code, a_gain, ga * par, sn, cs);
            } else {
                biquad_design(&mut un.st[idx], code, a_gain, sn / (par * 2.0), sn, cs);
            }
            if un.alt {
                x = alpha(x, un.n);
            }
        }
        return;
    }
    if t == 11 {
        let mut x = 0.0f64;
        if (c as f64) > 0.0 {
            x = curve_x(201.0, 0.014949999749660492).min(3.0);
        }
        let g = un.gain[0];
        let g7 = (f(dmath::exp(g as f64 * dmath::ln(251.0)) - 1.0) as f64) * 0.12;
        let inv = if 0.001 <= g7 { 1.0 / g7 } else { 1.0 };
        let mut rr = 0.0f64;
        if r > 0.0 {
            let mut f5 = 1.0f32;
            if f(g7) < 1.0 {
                f5 = f(g7);
            }
            rr = f5 as f64 * 0.6 + 1.9;
            if r < 1.0 {
                rr = r * rr;
            }
        }
        if un.n > 0 {
            rr = dmath::power(rr + 1.0, un.q_exp as f64) - 1.0;
        }
        let kk = kd * 0.5;
        for i in (0..=un.n).rev() {
            let stg = &mut un.st[i as usize];
            let mut w = (x + 0.01) * kk;
            if w > 0.65 {
                w = 0.65;
            }
            let w2 = w * w;
            let e = dmath::exp(-K_PI * (((w * 1.873 * w2 + w2 * 0.4955) - w * 0.649) + 0.9988) * w);
            stg.coef = 1.0 - e;
            stg.q = f(-rr * ((w2 * -3.9364 + w * 1.8409) + 0.9968));
            if 0.001 <= g7 {
                stg.drive = g7 * 2.0;
                stg.coef *= inv;
                stg.gain = f(dmath::tanh(inv * 4.0));
                if un.flat {
                    stg.q *= stg.gain;
                }
                stg.gain = f(((1.0f32 / stg.gain) as f64) * 0.5 * ((1.0f32 - stg.q as f32) as f64));
            } else {
                stg.gain = f(((1.0f32 - stg.q as f32) as f64) * 0.5);
                stg.drive = 0.0;
            }
            if un.alt {
                x = alpha(x, un.n);
            }
        }
    }
}

// ======================================================================================= kernels
// x87 integrators in f64 here: outputs stored as floats, states flushed at block end.
fn svf_run(s: &mut Stage, buf: &mut [f32], bp: &mut [f32], hp: &mut [f32], n: usize, df: f32, dq: f32) {
    for c in 0..2 {
        let (mut l, mut b) = (s.st[c], s.st[2 + c]);
        let (mut fq, mut qq) = (s.f as f64, s.q as f64);
        let (d_f, d_q) = (df as f64, dq as f64);
        for i in 0..n {
            l += b * fq;
            let x = buf[2 * i + c] as f64;
            buf[2 * i + c] = l as f32;
            let h = x - (b * qq + l);
            hp[2 * i + c] = h as f32;
            b = h * fq + b;
            bp[2 * i + c] = b as f32;
            if df != 0.0 || dq != 0.0 {
                qq += d_q;
                fq += d_f;
            }
        }
        s.st[2 + c] = b;
        s.st[c] = l;
    }
    for k in 0..8 {
        s.st[k] = flush_d(s.st[k]);
    }
}

fn lime_run(s: &mut Stage, buf: &mut [f32], n: usize, da: f32, db: f32, hp: bool) {
    let (mut b_coef, mut a_coef) = (s.q as f64, s.f as f64);
    let (mut yr, mut vr) = (s.st[1], s.st[3]);
    let (mut yl, mut vl) = (s.st[0], s.st[2]);
    for i in 0..n {
        let xl = buf[2 * i] as f64;
        vl += (xl - yl) * a_coef;
        yl += vl;
        vl *= b_coef;
        buf[2 * i] = if hp { (xl - yl) as f32 } else { yl as f32 };
        let xr = buf[2 * i + 1] as f64;
        vr += (xr - yr) * a_coef;
        yr += vr;
        vr *= b_coef;
        buf[2 * i + 1] = if hp { (xr - yr) as f32 } else { yr as f32 };
        a_coef += da as f64;
        b_coef += db as f64;
    }
    s.st[2] = flush_x87(vl);
    s.st[0] = flush_x87(yl);
    s.st[3] = flush_x87(vr);
    s.st[1] = flush_x87(yr);
}

fn biquad_run(s: &mut Stage, buf: &mut [f32], n: usize) {
    let (mut x1l, mut x1r) = (s.st[0], s.st[1]);
    let (mut x2l, mut x2r) = (s.st[2], s.st[3]);
    let (mut y1l, mut y1r) = (s.st[4], s.st[5]);
    let (mut y2l, mut y2r) = (s.st[6], s.st[7]);
    for i in 0..n {
        let (xl, xr) = (buf[2 * i] as f64, buf[2 * i + 1] as f64);
        let yl = xl * s.b0 + (((x1l * s.b1 - y2l * s.a2) + x2l * s.b2) - y1l * s.a1);
        let yr = xr * s.b0 + (((x1r * s.b1 - y2r * s.a2) + x2r * s.b2) - y1r * s.a1);
        buf[2 * i] = yl as f32;
        buf[2 * i + 1] = yr as f32;
        x2l = x1l;
        x2r = x1r;
        x1l = xl;
        x1r = xr;
        y2l = y1l;
        y2r = y1r;
        y1l = yl;
        y1r = yr;
    }
    s.st[0] = x1l;
    s.st[1] = x1r;
    s.st[2] = x2l;
    s.st[3] = x2r;
    s.st[4] = y1l;
    s.st[5] = y1r;
    s.st[6] = y2l;
    s.st[7] = y2r;
    for k in 0..8 {
        s.st[k] = flush_d(s.st[k]);
    }
}

fn drv(v: f64) -> f64 {
    let a = v.abs();
    let m = (3.0 + a) * a + 6.0;
    (v * m) / (a * m + 12.0)
}

// the state is kept as floats, the chain through the four poles in extended precision (f64 here)
fn mango_run(s: &mut Stage, buf: &mut [f32], n: usize) {
    let p = &mut s.mst;
    let (fb, g, og, d) = (s.q as f64, s.coef, s.gain as f64, s.drive);
    let driven = s.drive != 0.0;
    for i in 0..n {
        for c in 0..2 {
            let x = buf[2 * i + c] as f64 + p[8 + c] as f64 * fb;
            let mut v;
            if !driven {
                v = (x - p[c] as f64) * g + p[c] as f64;
            } else {
                let p0 = p[c] as f64;
                v = p0 + (drv(x * d) - drv(p0 * d)) * g;
            }
            p[c] = v as f32;
            for k in 1..3 {
                let pk = p[2 * k + c] as f64;
                v = if driven { pk + (drv(v * d) - drv(pk * d)) * g } else { pk + (v - pk) * g };
                p[2 * k + c] = v as f32;
            }
            let old = p[6 + c] as f64;
            v = if driven { old + (drv(v * d) - drv(old * d)) * g } else { old + (v - old) * g };
            p[6 + c] = v as f32;
            let sum = v + old;
            buf[2 * i + c] = (og * sum) as f32;
            p[8 + c] = sum as f32;
        }
    }
    for k in 0..10 {
        p[k] = flush_f(p[k]);
    }
}

// waveshaper -> dst (dry 0, wet 1); `t` in UnitRt::ws_tab is indexed from entry 1
fn shaper(un: &UnitRt, x: &[f32], y: &mut [f32], m: usize, interp: bool) {
    let t = &un.ws_tab[1..];
    let n = un.ws_n as i64;
    // the scale factors are formed before the kernel switches the x87 rounding (nearest)
    let pre_n = un.ws_pre as f64 * n as f64;
    let bk = 1.0f32 as f64 * 3.0517578125e-05f32 as f64;
    let hn = n as f64 * 0.5f32 as f64;
    let phn = un.ws_pre as f64 * n as f64 * 0.5f32 as f64;
    // x87Int under the kernel's rounding mode: nearest, or truncation when interp is on
    // (X87Mode(interp)); the fistpll conversion, then clamped by the callers below.
    let x87_int = |v: f64| -> i64 {
        if interp {
            v.trunc() as i64
        } else {
            rnd(v)
        }
    };
    if !un.ws_uni {
        for k in 0..m {
            let xv = x[k] as f64;
            let v = xv * pre_n;
            let tv: f64;
            if !interp {
                let i = if v.abs() >= 2147483648.0 { -2147483648i64 } else { x87_int(v) };
                let ai = (-i).max(i).min(n);
                tv = if i < 0 { -(t[ai as usize] as f64) } else { t[ai as usize] as f64 };
            } else if v.abs() >= 2147483648.0 {
                tv = 0.0;
            } else {
                let i = x87_int(v);
                let fr = v - i as f64;
                if i >= 0 {
                    let j = i.min(n) as usize;
                    let t0 = t[j] as f64;
                    let t1 = t[j + 1] as f64;
                    tv = t0 + (t1 - t0) * fr;
                } else {
                    let j = (-i).min(n) as usize;
                    let t0 = t[j] as f64;
                    let t1 = t[j + 1] as f64;
                    tv = -(t0 - (t1 - t0) * fr);
                }
            }
            y[k] = (tv * bk + xv * 0.0) as f32;
        }
        return;
    }
    for k in 0..m {
        let xv = x[k] as f64;
        let v = xv * phn + hn;
        if !interp {
            let mut i = if v.abs() >= 2147483648.0 { -2147483648i64 } else { x87_int(v) };
            i = i.clamp(0, n);
            y[k] = ((t[i as usize] as f64) * bk + xv * 0.0) as f32;
        } else {
            let i0 = if v.abs() >= 2147483648.0 { -2147483648i64 } else { x87_int(v) };
            let fr = v - i0 as f64;
            let i = i0.clamp(-1, n);
            // C++ T[-1] reads ws_tab[0], which ws_table set equal to T[0]
            let t0 = t[i.max(0) as usize] as f64;
            let t1 = t[(i + 1).max(0) as usize] as f64;
            y[k] = ((t0 + (t1 - t0) * fr) * bk + xv * 0.0) as f32;
        }
    }
}

fn pan_law(pan: f32, vol: f32) -> [f32; 4] {
    if pan == 0.0 {
        return [vol, vol, 0.0, 0.0];
    }
    if vol == 0.0 {
        return [0.0; 4];
    }
    let t = (1.0f64 + pan as f64) * 0.7853981633974483f64;
    let g = ((vol * K_SQRT2_F) as f64) as f64;
    let gl = (dmath::cos(t) * g) as f32;
    let gr = (dmath::sin(t) * g) as f32;
    let (f3, f2) = if pan <= 0.0 { (1.0f32 - gr / vol, 0.0f32) } else { (0.0f32, 1.0f32 - gl / vol) };
    // m = (LL, RR, R->L, L->R)
    [gl * (1.0 - f3 * 0.5), gr * (1.0 - f2 * 0.5), gl * f3 * 0.5, gr * f2 * 0.5]
}

fn pan_mix(x: &[f32], y: &mut [f32], n: usize, g: &[f32; 4], inc: &[f32; 4]) {
    let (mut ll, mut rr, mut rl, mut lr) = (g[0], g[1], g[2], g[3]);
    if inc[0] == 0.0 && inc[1] == 0.0 && inc[2] == 0.0 && inc[3] == 0.0 {
        if rl == 0.0 && lr == 0.0 {
            if ll != 0.0 || rr != 0.0 {
                for i in 0..n {
                    y[2 * i] = x[2 * i] * ll + y[2 * i];
                    y[2 * i + 1] = x[2 * i + 1] * rr + y[2 * i + 1];
                }
            }
        } else {
            for i in 0..n {
                let (l, r) = (x[2 * i], x[2 * i + 1]);
                y[2 * i] = l * ll + r * rl + y[2 * i];
                y[2 * i + 1] = r * rr + l * lr + y[2 * i + 1];
            }
        }
        return;
    }
    for i in 0..n {
        let (l, r) = (x[2 * i], x[2 * i + 1]);
        y[2 * i] = l * ll + r * rl + y[2 * i];
        y[2 * i + 1] = r * rr + l * lr + y[2 * i + 1];
        ll += inc[0];
        rr += inc[1];
        rl += inc[2];
        lr += inc[3];
    }
}

impl Impl {
    // one unit, one segment (frames [pos, pos+n) of bin -> bacc)
    fn run_unit(&mut self, ui: usize, pos: usize, n: usize) {
        // input: previous unit x NEXT + own input x IN (into b2)
        {
            let un_next = self.u[ui].next;
            let un_in = self.u[ui].in_;
            let mut have = false;
            if un_next.to_bits() != 0 {
                if un_next.to_bits() != 1.0f32.to_bits() {
                    for v in self.b2[..2 * n].iter_mut() {
                        *v *= un_next;
                    }
                }
                have = true;
            }
            if un_in.to_bits() == 0 {
                if !have {
                    self.b2[..2 * n].fill(0.0);
                }
            } else if have {
                if un_in.to_bits() == 1.0f32.to_bits() {
                    for i in 0..2 * n {
                        let iv = self.bin[2 * pos + i];
                        self.b2[i] += iv;
                    }
                } else {
                    for i in 0..2 * n {
                        let iv = self.bin[2 * pos + i];
                        self.b2[i] = iv * un_in + self.b2[i];
                    }
                }
            } else if un_in.to_bits() == 1.0f32.to_bits() {
                self.b2[..2 * n].copy_from_slice(&self.bin[2 * pos..2 * pos + 2 * n]);
            } else {
                for i in 0..2 * n {
                    let iv = self.bin[2 * pos + i];
                    self.b2[i] = iv * un_in;
                }
            }
        }

        if self.u[ui].mode >= 0 {
            self.u[ui].cut = self.u[ui].c0 + self.u[ui].art[2].out;
            self.u[ui].res = self.u[ui].r0 + self.u[ui].art[3].out;
            let t = self.u[ui].type_;
            if t == 0 {
                let un = &mut self.u[ui];
                let mut tg = [un.l * un.art[4].out, un.b * un.art[5].out, un.h * un.art[6].out];
                if un.n > 0 {
                    for g in tg.iter_mut() {
                        *g = if (g.to_bits() as i32) < 1 { 0.0 } else { powf32(*g, un.q_exp) };
                    }
                }
                coefs(un);
                if self.first_tick {
                    for k in 0..3 {
                        un.gr[k].prev = tg[k];
                    }
                    for i in 0..=un.n as usize {
                        un.st[i].rf.prev = un.st[i].f;
                        un.st[i].rq.prev = un.st[i].q;
                    }
                }
                let max_step = self.max_step;
                for k in 0..3 {
                    un.gr[k].to(tg[k], max_step, n as i32);
                }
                for i in 0..=un.n as usize {
                    let stg = &mut un.st[i];
                    let fv = stg.f;
                    stg.rf.to(fv, max_step, n as i32);
                    stg.f = stg.rf.start;
                }
                {
                    let s0 = &mut un.st[0];
                    let qv = s0.q;
                    s0.rq.to(qv, max_step, n as i32);
                    s0.q = s0.rq.start;
                }
                if un.flat {
                    for i in 0..=un.n as usize {
                        let stg = &mut un.st[i];
                        let mx = if stg.f <= stg.rf.prev { stg.rf.prev } else { stg.f };
                        if i < 1 {
                            stg.q = (stg.q * un.k) / mx;
                        } else {
                            stg.q = un.k / mx;
                        }
                    }
                }
                // filter stages over b2 (buffers borrowed after `un` via disjoint fields below)
                for i in 0..=un.n as usize {
                    let (dq, rf_inc) = {
                        let stg = &un.st[i];
                        (if i == 0 { stg.rq.inc } else { 0.0 }, stg.rf.inc)
                    };
                    let (gr0, gr0i) = (un.gr[0].start, un.gr[0].inc);
                    let (gr1, gr1i) = (un.gr[1].start, un.gr[1].inc);
                    let (gr2, gr2i) = (un.gr[2].start, un.gr[2].inc);
                    let stg = &mut un.st[i];
                    // SAFETY of aliasing: svf_run reads buf[i] before writing it (in == lo).
                    // Rust needs two slices; emulate by operating on b2 with b3/b4 disjoint.
                    svf_run(stg, &mut self.b2[..2 * n], &mut self.b3[..2 * n], &mut self.b4[..2 * n], n, rf_inc, dq);
                    gain_in_place(&mut self.b2[..2 * n], n, gr0, gr0i);
                    let src3: Vec<f32> = self.b3[..2 * n].to_vec();
                    add_gained(&src3, &mut self.b2[..2 * n], n, gr1, gr1i);
                    let src4: Vec<f32> = self.b4[..2 * n].to_vec();
                    add_gained(&src4, &mut self.b2[..2 * n], n, gr2, gr2i);
                }
            } else if t == 1 || t == 2 {
                coefs(&mut self.u[ui]);
                if self.first_tick {
                    let un = &mut self.u[ui];
                    for i in 0..=un.n as usize {
                        un.st[i].rf.prev = un.st[i].f;
                        un.st[i].rq.prev = un.st[i].q;
                    }
                }
                let max_step = self.max_step;
                for i in 0..=self.u[ui].n as usize {
                    // borrow stage ramps first (copy values), then run lime on b2
                    let (rf_inc, rq_inc) = {
                        let stg = &mut self.u[ui].st[i];
                        let (fv, qv) = (stg.f, stg.q);
                        stg.rf.to(fv, max_step, n as i32);
                        stg.f = stg.rf.start;
                        stg.rq.to(qv, max_step, n as i32);
                        stg.q = stg.rq.start;
                        (stg.rf.inc, stg.rq.inc)
                    };
                    let stg = &mut self.u[ui].st[i];
                    lime_run(stg, &mut self.b2[..2 * n], n, rf_inc, rq_inc, t == 2);
                }
            } else if (3..=10).contains(&t) {
                if t >= 8 {
                    let idx = self.u[ui].index;
                    let xv = self.s.u[idx].p[3] as f64 * 0.015625;
                    let e = dmath::exp(f(xv) as f64 * dmath::ln(8.0));
                    self.u[ui].gain[0] = f((f(e - 1.0) as f64) * 0.125 + 0.125);
                }
                coefs(&mut self.u[ui]);
                for i in 0..=self.u[ui].n as usize {
                    let stg = &mut self.u[ui].st[i];
                    biquad_run(stg, &mut self.b2[..2 * n], n);
                }
            } else if t == 11 {
                let idx = self.u[ui].index;
                self.u[ui].gain[0] = self.s.u[idx].p[3] as f32 * 0.0078125;
                coefs(&mut self.u[ui]);
                for i in 0..=self.u[ui].n as usize {
                    let stg = &mut self.u[ui].st[i];
                    mango_run(stg, &mut self.b2[..2 * n], n);
                }
            }
        }

        if !self.u[ui].ws_tab.is_empty() {
            let interp = self.render || self.s.ws_interp;
            let (b2c, b3c) = (self.b2[..2 * n].to_vec(), vec![0.0f32; 2 * n]);
            let mut tmp = b3c;
            shaper(&self.u[ui], &b2c, &mut tmp, 2 * n, interp);
            self.b3[..2 * n].copy_from_slice(&tmp);
            let mut m = self.u[ui].art[7].out * self.u[ui].ws_mix;
            m = if m >= 0.0 { if m > 1.0 { 1.0 } else { m } } else { 0.0 };
            self.u[ui].mix = m;
            if self.first_tick {
                self.u[ui].mix_ramp.prev = m;
            }
            let max_step = self.max_step;
            self.u[ui].mix_ramp.to(m, max_step, n as i32);
            let (st, inc) = (self.u[ui].mix_ramp.start, self.u[ui].mix_ramp.inc);
            if inc.to_bits() == 0 {
                if st.to_bits() != 0 {
                    if st.to_bits() == 1.0f32.to_bits() {
                        self.b2[..2 * n].copy_from_slice(&self.b3[..2 * n]);
                    } else {
                        let dry = 1.0f32 - st;
                        for i in 0..2 * n {
                            self.b2[i] *= dry;
                        }
                        for i in 0..2 * n {
                            let w = self.b3[i];
                            self.b2[i] = w * st + self.b2[i];
                        }
                    }
                }
            } else {
                ramp_mul(&mut self.b2[..2 * n], n, 1.0 - st, -inc);
                let src: Vec<f32> = self.b3[..2 * n].to_vec();
                ramp_add_product(&src, &mut self.b2[..2 * n], n, st, st, inc, inc);
            }
        }

        if self.u[ui].follow1 {
            let mut env = self.foll_env as f64;
            let mut peak = self.foll_peak;
            let buf: Vec<f32> = self.b2[..2 * n].to_vec();
            follower_run(&mut env, &mut peak, self.foll_level, &self.foll_coef, &buf, n);
            self.foll_env = env as f32;
            self.foll_peak = peak;
        }

        let pan_arg = self.u[ui].pan + self.u[ui].art[0].out * 2.0;
        let vol_arg = self.u[ui].vol * self.u[ui].art[1].out;
        self.u[ui].pm = pan_law(pan_arg, vol_arg);
        if self.first_tick {
            for k in 0..4 {
                let v = self.u[ui].pm[k];
                self.u[ui].pr[k].prev = v;
            }
        }
        let max_step = self.max_step;
        let (mut g, mut incs) = ([0.0f32; 4], [0.0f32; 4]);
        for k in 0..4 {
            let target = self.u[ui].pm[k];
            let ramp = &mut self.u[ui].pr[k];
            ramp.to(target, max_step, n as i32);
            g[k] = ramp.start;
            incs[k] = ramp.inc;
        }
        let b2c: Vec<f32> = self.b2[..2 * n].to_vec();
        pan_mix(&b2c, &mut self.bacc[2 * pos..2 * pos + 2 * n], n, &g, &incs);
    }

    fn ensure(&mut self, frames: usize) {
        let need = frames * 2 + 16;
        for v in [&mut self.bin, &mut self.bout, &mut self.bacc, &mut self.b2, &mut self.b3, &mut self.b4] {
            if v.len() < need {
                v.resize(need, 0.0);
            }
        }
    }

    fn block(&mut self, x: &[f32], y: &mut [f32], n: usize) {
        let ni = (n as i32 * self.factor) as usize;
        self.ensure(ni);
        // silence detection on the host input (200 ms countdown) and the up-sampler
        let mut silent = true;
        for i in 0..2 * n {
            if silent {
                silent = ((x[i].to_bits() << 1) as u32) <= ((9.999999974752427e-07f32.to_bits() << 1) as u32);
            }
        }
        if !silent {
            self.silence = self.silence_init;
        } else {
            self.silence -= n as i32;
        }
        if self.order > 0 {
            if -(n as i32) < self.silence {
                let mut src_is_bin = true;
                let mut m = n;
                for k in (0..self.order as usize).rev() {
                    if src_is_bin {
                        let src: Vec<f32> = self.bin[..2 * m].to_vec();
                        // input is x staged through bin on the first stage
                        if k == self.order as usize - 1 {
                            self.bin[..2 * n].copy_from_slice(&x[..2 * n]);
                            let src2: Vec<f32> = self.bin[..2 * n].to_vec();
                            self.up[k].up(&src2, &mut self.bout[..4 * m], m);
                        } else {
                            self.up[k].up(&src, &mut self.bout[..4 * m], m);
                        }
                    } else if k == self.order as usize - 1 {
                        self.bin[..2 * n].copy_from_slice(&x[..2 * n]);
                        let src2: Vec<f32> = self.bin[..2 * n].to_vec();
                        self.up[k].up(&src2, &mut self.bout[..4 * m], m);
                    } else {
                        let src: Vec<f32> = self.bout[..2 * m].to_vec();
                        self.up[k].up(&src, &mut self.bin[..4 * m], m);
                    }
                    src_is_bin = !src_is_bin;
                    m *= 2;
                }
                if !src_is_bin {
                    // result is in bout: swap into bin
                    let tmp: Vec<f32> = self.bout[..2 * ni].to_vec();
                    self.bin[..2 * ni].copy_from_slice(&tmp);
                }
                // if src_is_bin after loop, result already in bin
                let _ = src_is_bin;
            } else {
                self.bin[..2 * ni].fill(0.0);
            }
        } else {
            self.bin[..2 * n].copy_from_slice(&x[..2 * n]);
        }
        self.bacc[..2 * ni].fill(0.0);

        let mut left = ni as i32;
        let mut pos = 0usize;
        while left > 0 {
            if self.counter < 1 {
                self.counter = self.tick_n;
                self.control_tick();
            }
            let seg = (left.min(self.counter)) as usize;
            if self.foll_mode == 1 {
                let buf: Vec<f32> = self.bin[2 * pos..2 * pos + 2 * seg].to_vec();
                let mut env = self.foll_env as f64;
                let mut peak = self.foll_peak;
                follower_run(&mut env, &mut peak, self.foll_level, &self.foll_coef, &buf, seg);
                self.foll_env = env as f32;
                self.foll_peak = peak;
            }
            let list = self.list.clone();
            for ui in list {
                self.run_unit(ui, pos, seg);
            }
            self.counter -= seg as i32;
            left -= seg as i32;
            pos += seg;
            self.first_tick = false;
        }

        if self.order > 0 {
            let mut m = ni;
            for k in (0..self.order as usize).rev() {
                m /= 2;
                // in-place downsample on bacc
                let mut tmp: Vec<f32> = self.bacc[..4 * m].to_vec();
                self.dn[k].down(&tmp, &mut self.bacc[..2 * m], m);
                let _ = &mut tmp;
            }
        }
        if self.s.center {
            for c in 0..2 {
                let (a, bc) = (self.dc_a as f64, self.dc_b as f64);
                let (mut yy, mut vv) = (self.dc_y[c], self.dc_v[c]);
                for i in 0..n {
                    let xx = self.bacc[2 * i + c] as f64;
                    vv += (xx - yy) * a;
                    yy += vv;
                    vv *= bc;
                    y[2 * i + c] = (xx - yy) as f32;
                }
                self.dc_v[c] = flush_x87(vv);
                self.dc_y[c] = flush_x87(yy);
            }
        } else {
            y[..2 * n].copy_from_slice(&self.bacc[..2 * n]);
        }
    }
}

// ======================================================================================= public engine

/// The plugin object. Host model: FL's mixer (rate, process mode, tempo and transport messages,
/// parameter changes).
pub struct Engine {
    d: Impl,
}

impl Engine {
    pub fn new(state: State) -> Self {
        Self { d: Impl::new(state) }
    }

    /// FL's process-mode flag (HQ non-realtime): oversampling x2, fine ticks.
    pub fn set_render_mode(&mut self, rendering: bool) {
        if self.d.render == rendering {
            return;
        }
        self.d.render = rendering;
        self.d.rate_setup();
    }

    /// The sample-rate message: everything restarts at the song start.
    pub fn set_rate(&mut self, sample_rate: i32) {
        self.d.fs = sample_rate.max(1);
        self.d.rate_setup();
    }

    /// FL's tempo event (default 140).
    pub fn set_tempo(&mut self, bpm: f64) {
        self.d.bpm = bpm as f32;
        self.d.time_scales();
    }

    /// FL's "playing" message (with the song position in beats).
    pub fn set_playing(&mut self, playing: bool, song_beats: f64) {
        self.d.playing = playing;
        self.d.song_beats = song_beats;
        self.d.resync(true);
    }

    /// Song position changed while playing.
    pub fn jump(&mut self, song_beats: f64) {
        self.d.song_beats = song_beats;
        self.d.resync(true);
    }

    /// FL parameter k (0..0x167), raw value.
    pub fn set_param(&mut self, k: i32, raw: i32) {
        if k < 0 || k >= 0x167 {
            return;
        }
        if k < 8 {
            if k < 3 {
                self.d.s.g[k as usize] = raw;
                self.d.globals();
            } else if k < 5 {
                self.d.s.g[k as usize] = raw;
                self.d.foll_coefs();
            } else if k == 5 {
                if self.d.s.g[5] == raw {
                    return;
                }
                self.d.s.g[5] = raw.clamp(1, 10);
                self.d.select_pattern();
            } else if k == 6 {
                self.d.s.mod_x = raw;
            } else {
                self.d.s.mod_y = raw;
            }
            return;
        }
        let u = ((k - 8) / 44) as usize;
        let i = (k - 8) % 44;
        let own = if u == 7 { 11 } else { 12 };
        if i < own {
            self.d.s.u[u].p[i as usize] = raw;
            self.d.unit_params(u);
            return;
        }
        let a = ((i - own) / 4) as usize;
        let f = (i - own) % 4;
        self.d.s.u[u].art[a].lfo_knobs[f as usize] = raw;
        self.d.lfo_setup(u, a);
    }

    /// Interleaved stereo; `io` may be the input and output at once (in place).
    pub fn render(&mut self, io: &mut [f32], n: usize) {
        if n == 0 {
            return;
        }
        let inp: Vec<f32> = io[..2 * n].to_vec();
        let mut out = vec![0.0f32; 2 * n];
        self.d.block(&inp, &mut out, n);
        io[..2 * n].copy_from_slice(&out);
    }
}

// ======================================================================================= slot params
pub const PARAM_COUNT: usize = 103;
pub const UNIT_EXTRA_FIELDS: usize = 7;
pub const UNIT_EXTRA_COUNT: usize = 8 * UNIT_EXTRA_FIELDS - 1;

const EXTRA_FIELD: [i32; UNIT_EXTRA_FIELDS] = [3, 4, 5, 6, 7, 10, 11]; // L, B, H, WS pre, WS mix, IN, NEXT

/// FL parameter index (0..=358) of slot parameter `param`.
pub fn fl_index_of(param: i32) -> i32 {
    if param >= 48 {
        let e = param - 48;
        let u = e / UNIT_EXTRA_FIELDS as i32;
        return 8 + 44 * u + EXTRA_FIELD[(e % UNIT_EXTRA_FIELDS as i32) as usize];
    }
    if param < 8 {
        return param;
    }
    let u = (param - 8) / 5;
    let k = (param - 8) % 5;
    const FIELD: [i32; 5] = [1, 2, 0, 8, 9];
    8 + 44 * u + FIELD[k as usize]
}

/// Slot parameter of FL parameter index k (-1 when the slot does not expose it).
pub fn param_of_fl_index(k: i32) -> i32 {
    if k < 0 {
        return -1;
    }
    if k < 8 {
        return k;
    }
    let u = (k - 8) / 44;
    let i = (k - 8) % 44;
    if u > 7 {
        return -1;
    }
    const SLOT: [i32; 12] = [2, 0, 1, -1, -1, -1, -1, -1, 3, 4, -1, -1];
    const EXTRA: [i32; 12] = [-1, -1, -1, 0, 1, 2, 3, 4, -1, -1, 5, 6];
    if i >= 12 || (u == 7 && i == 11) {
        return -1;
    }
    if SLOT[i as usize] >= 0 {
        8 + 5 * u + SLOT[i as usize]
    } else {
        48 + UNIT_EXTRA_FIELDS as i32 * u + EXTRA[i as usize]
    }
}

/// FL's raw range of FL parameter k (for the exposed ones).
pub fn raw_range(k: i32) -> (i32, i32) {
    const GLO: [i32; 8] = [0, -128, 0, 0, 0, 1, 0, 0];
    const GHI: [i32; 8] = [160, 128, 160, 16384, 16384, 10, 1024, 1024];
    if k < 8 {
        return (GLO[k.max(0) as usize], GHI[k.max(0) as usize]);
    }
    let i = (k - 8) % 44;
    const ULO: [i32; 12] = [0, 0, 0, 0, 0, 0, 64, 0, -128, 0, -160, -160];
    const UHI: [i32; 12] = [256, 256, 256, 128, 128, 128, 192, 128, 128, 160, 160, 160];
    if i < 12 {
        (ULO[i as usize], UHI[i as usize])
    } else {
        (0, 1)
    }
}

/// Current raw value of FL parameter k (exposed ones).
pub fn raw_param(s: &State, k: i32) -> i32 {
    if k < 6 {
        return s.g[k as usize];
    }
    if k == 6 {
        return s.mod_x;
    }
    if k == 7 {
        return s.mod_y;
    }
    let u = ((k - 8) / 44) as usize;
    let i = ((k - 8) % 44) as usize;
    if u < 8 && i < 12 {
        return s.u[u].p[i];
    }
    0
}

fn raw_from_value(k: i32, v: f32) -> i32 {
    let (lo, hi) = raw_range(k);
    lo + ((v as f64).clamp(0.0, 1.0) * (hi - lo) as f64).round() as i32
}

fn value_from_raw(k: i32, raw: i32) -> f32 {
    let (lo, hi) = raw_range(k);
    ((raw - lo) as f64 / (hi - lo) as f64).clamp(0.0, 1.0) as f32
}

/// The 103 slot parameters FL's state maps to (the `slotFromFl` parameter half; building the
/// `EffectSlot` itself stays with `Song.h`).
pub fn params_from_state(s: &State, params: &mut [f32]) {
    for i in 0..PARAM_COUNT.min(params.len()) {
        let k = fl_index_of(i as i32);
        params[i] = value_from_raw(k, raw_param(s, k));
    }
}

/// Fill the parameters a project saved before the unit-extra controls existed (saved_count <= 48)
/// from the slot's state; without a readable state they take the info defaults.
pub fn upgrade_params(params: &mut [f32], state: Option<&State>, saved_count: usize) {
    if saved_count > 48 {
        return;
    }
    for i in 48..PARAM_COUNT.min(params.len()) {
        let k = fl_index_of(i as i32);
        params[i] = match state {
            Some(s) => value_from_raw(k, raw_param(s, k)),
            None => info().params[i].default_value,
        };
    }
}

/// The `Effect` wrapper (`philter::make()` in C++, built there from an `EffectSlot`; here from
/// the FL state bytes and the slot parameters).
pub struct PhilterEffect {
    engine: Option<Engine>,
    last: EffectParams,
    io: Vec<f32>,
    sample_rate: i32,
    render: bool,
    playing: bool,
    song_ticks: f64,
    last_ticks: f64,
    expected: f64,
    last_bpm: f64,
}

impl PhilterEffect {
    pub fn new(state_bytes: &[u8], params: &EffectParams) -> Self {
        let state = parse(state_bytes);
        let mut fx = Self {
            engine: None,
            last: *params,
            io: Vec::new(),
            sample_rate: 44100,
            render: false,
            playing: false,
            song_ticks: 0.0,
            last_ticks: -1.0,
            expected: 0.0,
            last_bpm: -1.0,
        };
        if let Some(state) = state {
            let mut engine = Engine::new(state.clone());
            // controls edited in LYNX since the import (the state keeps FL's original values)
            for i in 0..PARAM_COUNT {
                let k = fl_index_of(i as i32);
                if params[i] != value_from_raw(k, raw_param(&state, k)) {
                    engine.set_param(k, raw_from_value(k, params[i]));
                }
            }
            fx.engine = Some(engine);
        }
        fx
    }

    /// FL's process-mode flag (HQ non-realtime): oversampling x2, fine ticks.
    pub fn set_render_mode(&mut self, rendering: bool) {
        if self.render == rendering {
            return;
        }
        self.render = rendering;
        if let Some(e) = &mut self.engine {
            e.set_render_mode(rendering);
        }
    }
}

pub fn make(state_bytes: &[u8], params: &EffectParams) -> PhilterEffect {
    PhilterEffect::new(state_bytes, params)
}

impl Effect for PhilterEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate.round() as i32;
        self.last_ticks = -1.0;
        self.playing = false;
        if let Some(e) = &mut self.engine {
            e.set_render_mode(self.render);
            e.set_rate(self.sample_rate);
        }
    }

    fn reset(&mut self) {
        if self.playing {
            if let Some(e) = &mut self.engine {
                e.set_playing(false, 0.0);
            }
        }
        self.playing = false;
        self.last_ticks = -1.0;
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_ticks = ticks;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, bpm: f64) {
        if self.engine.is_none() || n == 0 {
            return;
        }
        let n = n.min(left.len()).min(right.len());
        // a control moved in LYNX (or automated): FL's raw value from the slot parameter
        for i in 0..PARAM_COUNT {
            if params[i] != self.last[i] {
                self.last[i] = params[i];
                let k = fl_index_of(i as i32);
                let raw = raw_from_value(k, params[i]);
                if let Some(e) = &mut self.engine {
                    e.set_param(k, raw);
                }
            }
        }
        if bpm > 0.0 && bpm != self.last_bpm {
            self.last_bpm = bpm;
            if let Some(e) = &mut self.engine {
                e.set_tempo(bpm);
            }
        }
        // LYNX's transport: a moving song position is FL's "playing"; a position that does not
        // follow the previous block is a jump
        let beats = self.song_ticks / 960.0;
        let moving = self.last_ticks >= 0.0 && self.song_ticks != self.last_ticks;
        if self.last_ticks < 0.0 || moving {
            if !self.playing {
                self.playing = true;
                if let Some(e) = &mut self.engine {
                    e.set_playing(true, beats);
                }
            } else if (self.song_ticks - self.expected).abs() > 1.0 {
                if let Some(e) = &mut self.engine {
                    e.jump(beats);
                }
            }
        } else if self.playing {
            self.playing = false;
            if let Some(e) = &mut self.engine {
                e.set_playing(false, beats);
            }
        }
        self.last_ticks = self.song_ticks;
        self.expected = self.song_ticks + n as f64 * bpm / 60.0 * 960.0 / self.sample_rate as f64;
        if self.io.len() < 2 * n {
            self.io.resize(2 * n, 0.0);
        }
        for i in 0..n {
            self.io[2 * i] = left[i];
            self.io[2 * i + 1] = right[i];
        }
        if let Some(e) = &mut self.engine {
            e.render(&mut self.io[..2 * n], n);
        }
        for i in 0..n {
            left[i] = self.io[2 * i];
            right[i] = self.io[2 * i + 1];
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

const UNIT_FIELDS: [&str; 5] = ["cutoff", "resonance", "envelope amount", "pan", "volume"];
const UNIT_EXTRA: [&str; UNIT_EXTRA_FIELDS] = ["low", "band", "high", "shaper pre amp", "shaper mix", "input", "to next"];

pub fn info() -> EffectInfo {
    static INFO: OnceLock<EffectInfo> = OnceLock::new();
    INFO.get_or_init(|| {
        const GLOBALS: [&str; 8] =
            ["Master level", "Master LFO", "Follower level", "Follower attack", "Follower release", "Pattern", "Mod X", "Mod Y"];
        let mut names: Vec<String> = Vec::with_capacity(PARAM_COUNT);
        for i in 0..PARAM_COUNT {
            names.push(if i < 8 {
                GLOBALS[i].to_string()
            } else if i < 48 {
                format!("Unit {} {}", (i - 8) / 5 + 1, UNIT_FIELDS[(i - 8) % 5])
            } else {
                format!("Unit {} {}", (i - 48) / UNIT_EXTRA_FIELDS + 1, UNIT_EXTRA[(i - 48) % UNIT_EXTRA_FIELDS])
            });
        }
        // leak once: EffectParamInfo names are &'static str in this crate's interface
        let names: Vec<&'static str> = names.into_iter().map(|s| &*Box::leak(s.into_boxed_str())).collect();
        const DEFAULTS: [i32; 8] = [128, 128, 128, 4096, 8192, 1, 512, 512];
        const UNIT_DEFAULTS: [i32; 5] = [128, 128, 128, 0, 128];
        const EXTRA_DEFAULTS: [i32; UNIT_EXTRA_FIELDS] = [128, 0, 0, 128, 128, 128, 0];
        let mut params = Vec::with_capacity(PARAM_COUNT);
        for i in 0..PARAM_COUNT as i32 {
            let k = fl_index_of(i);
            let def = if i < 8 {
                DEFAULTS[i as usize]
            } else if i < 48 {
                UNIT_DEFAULTS[((i - 8) % 5) as usize]
            } else {
                EXTRA_DEFAULTS[((i - 48) % UNIT_EXTRA_FIELDS as i32) as usize]
            };
            params.push(EffectParamInfo { name: names[i as usize], default_value: value_from_raw(k, def) });
        }
        EffectInfo { name: "Fruity Love Philter", params }
    })
    .clone()
}

pub fn param_text(param: i32, value01: f32) -> String {
    let k = fl_index_of(param);
    let v = raw_from_value(k, value01);
    if param < 8 {
        if param == 0 || param == 2 {
            return format!("{:.1} dB", 20.0 * (curve11(v) as f64).max(1e-6).log10());
        }
        if param == 1 {
            return format!("{:.0}%", 100.0 * scurve11(v) as f64);
        }
        if param == 3 || param == 4 {
            return format!("{:.1} ms", 12.5 * (81.0f64.powf(v as f64 / 16384.0) - 1.0));
        }
        if param == 5 {
            return format!("pattern {v}");
        }
        return format!("{:.0}%", 100.0 * v as f64 / 1024.0);
    }
    if param >= 48 {
        let f = (param - 48) % UNIT_EXTRA_FIELDS as i32;
        if f == 5 || f == 6 {
            // IN, NEXT: the signed level law
            if v == 0 {
                return "-inf dB".to_string();
            }
            return format!("{}{:.1} dB", if v < 0 { "-" } else { "" }, 20.0 * (scurve11(v).abs() as f64).max(1e-6).log10());
        }
        return format!("{:.0}%", 100.0 * v as f64 / 128.0);
    }
    match (param - 8) % 5 {
        3 => {
            if v == 0 {
                "centred".to_string()
            } else {
                format!("{:.0}% {}", (v.abs() as f64) / 1.28, if v < 0 { "left" } else { "right" })
            }
        }
        4 => format!("{:.1} dB", 20.0 * (curve11(v) as f64).max(1e-6).log10()),
        _ => format!("{:.0}%", 100.0 * v as f64 / 256.0),
    }
}

// ======================================================================================= editable state
// The editor's view of the whole FL state (read/write in FL's layout). Fields the plugin keeps
// but the editor does not touch travel as raw bytes.

#[derive(Clone, Debug)]
pub struct DocPoint {
    pub dt: f64, // time since the previous point (seconds / beats / map x)
    pub y: f64,  // level 0..1
    pub tension: f32,
    pub mode: u8, // FL's curve mode
    pub pad: [u8; 3],
}

impl Default for DocPoint {
    fn default() -> Self {
        Self { dt: 0.0, y: 0.0, tension: 0.0, mode: 0, pad: [0; 3] }
    }
}

#[derive(Clone, Debug)]
pub struct DocEnv {
    pub kind: i32,
    pub ver: i32,
    pub pts: Vec<DocPoint>,
    pub flags: i32, // bit 0 tempo-based time, bit 2 bipolar LFO tension, bit 3 frozen LFO
    pub on: i32,
    pub decay: i32,
    pub loop_: i32,
    pub sus: i32,
}

impl Default for DocEnv {
    fn default() -> Self {
        Self { kind: 1, ver: 3, pts: Vec::new(), flags: 0, on: 0, decay: -1, loop_: -1, sus: -1 }
    }
}

#[derive(Clone, Debug)]
pub struct DocArt {
    pub lead: i32,
    pub base: f32,
    pub env_depth: f32,
    pub lfo_depth: f32,
    pub pat: [DocEnv; 10],
    pub pat_knobs: [[u8; 16]; 10],
    pub lfo: DocEnv,
    pub lfo_knobs: Vec<i32>, // speed, tension, skew, pulse width (, phase)
    pub maps: [DocEnv; 3],
}

impl Default for DocArt {
    fn default() -> Self {
        Self {
            lead: 0,
            base: 0.0,
            env_depth: 1.0,
            lfo_depth: 0.5,
            pat: Default::default(),
            pat_knobs: [[0; 16]; 10],
            lfo: DocEnv::default(),
            lfo_knobs: Vec::new(),
            maps: Default::default(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DocUnit {
    pub p: [i32; 12], // cutoff, res, env, L, B, H, WS pre, WS mix, pan, vol, IN, NEXT (FL raw)
    pub mode: i32,
    pub type_: i32, // 0..11 (Chocolate SVF .. Mango LP)
    pub flat: u8,
    pub enabled: u8,
    pub ws_on: u8,
    pub ws: DocEnv,
    pub ws_bip: u8, // 1 = unipolar
    pub art: [DocArt; 8],
}

#[derive(Clone, Debug)]
pub struct Doc {
    pub version_word: u32,
    pub version: i32,
    pub head: Vec<u8>, // globals: 6 ints, the options block, USE1 and the name, raw
    pub u: [DocUnit; 8],
    pub tail: Vec<u8>,
}

impl Default for Doc {
    fn default() -> Self {
        Self { version_word: 0, version: 0, head: Vec::new(), u: Default::default(), tail: Vec::new() }
    }
}

const OPTIONS_AT: usize = 24;

fn options_size(v: i32) -> usize {
    if v >= 11 {
        0x21
    } else if v == 10 {
        0x20
    } else {
        0x1f
    }
}

impl Doc {
    fn head_i32(&self, at: usize) -> i32 {
        if at + 4 <= self.head.len() {
            i32::from_le_bytes([self.head[at], self.head[at + 1], self.head[at + 2], self.head[at + 3]])
        } else {
            0
        }
    }

    fn set_head_i32(&mut self, at: usize, raw: i32) {
        if at + 4 <= self.head.len() {
            self.head[at..at + 4].copy_from_slice(&raw.to_le_bytes());
        }
    }

    /// Globals in `head` (FL raw): 0 level, 1 LFO, 2 follower level, 3 attack, 4 release, 5 pattern.
    pub fn global(&self, i: usize) -> i32 {
        if i < 6 && self.head.len() >= 24 {
            self.head_i32(4 * i)
        } else {
            0
        }
    }

    pub fn set_global(&mut self, i: usize, raw: i32) {
        if i < 6 && self.head.len() >= 24 {
            self.set_head_i32(4 * i, raw);
        }
    }

    /// Options block ints: 0 Mod X, 1 Mod Y, 4 solo (-1 none), 5 HQ envelopes, 6 oversampling.
    pub fn option(&self, i: usize) -> i32 {
        let at = OPTIONS_AT + 4 * i;
        if at + 4 <= self.head.len().min(OPTIONS_AT + 28) {
            self.head_i32(at)
        } else {
            0
        }
    }

    pub fn set_option(&mut self, i: usize, raw: i32) {
        let at = OPTIONS_AT + 4 * i;
        if at + 4 <= self.head.len().min(OPTIONS_AT + 28) {
            self.set_head_i32(at, raw);
        }
    }

    pub fn option_byte(&self, offset: usize) -> i32 {
        let at = OPTIONS_AT + offset;
        if offset >= 28 && offset < options_size(self.version) && at < self.head.len() {
            self.head[at] as i32
        } else {
            0
        }
    }

    pub fn set_option_byte(&mut self, offset: usize, value: i32) {
        let at = OPTIONS_AT + offset;
        if offset >= 28 && offset < options_size(self.version) && at < self.head.len() {
            self.head[at] = value as u8;
        }
    }

    pub fn use1(&self) -> i32 {
        let at = OPTIONS_AT + options_size(self.version);
        if self.version >= 2 && at < self.head.len() {
            self.head[at] as i32
        } else {
            0
        }
    }

    pub fn set_use1(&mut self, v: i32) {
        let at = OPTIONS_AT + options_size(self.version);
        if self.version >= 2 && at < self.head.len() {
            self.head[at] = (v != 0) as u8;
        }
    }
}

/// FL's short name of a filter type.
pub fn type_short_name(type_: i32) -> &'static str {
    const NAMES: [&str; 12] = ["SVF", "LP", "HP", "LP2", "BP", "BS", "HP2", "AP", "LS", "PK", "HS", "LP3"];
    NAMES[type_.clamp(0, 11) as usize]
}

struct DocReader<'a> {
    b: &'a [u8],
    pos: usize,
    failed: bool,
}

impl<'a> DocReader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, pos: 0, failed: false }
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.failed || n > self.b.len() - self.pos.min(self.b.len()) {
            self.failed = true;
            return None;
        }
        let p = &self.b[self.pos..self.pos + n];
        self.pos += n;
        Some(p)
    }

    fn get_i32(&mut self) -> i32 {
        match self.take(4) {
            Some(p) => i32::from_le_bytes([p[0], p[1], p[2], p[3]]),
            None => 0,
        }
    }

    fn get_f32(&mut self) -> f32 {
        match self.take(4) {
            Some(p) => f32::from_le_bytes([p[0], p[1], p[2], p[3]]),
            None => 0.0,
        }
    }

    fn get_f64(&mut self) -> f64 {
        match self.take(8) {
            Some(p) => f64::from_le_bytes([p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7]]),
            None => 0.0,
        }
    }

    fn get_u8(&mut self) -> u8 {
        match self.take(1) {
            Some(p) => p[0],
            None => 0,
        }
    }
}

fn read_doc_env(r: &mut DocReader, e: &mut DocEnv) -> bool {
    e.kind = r.get_i32();
    e.ver = r.get_i32();
    let n = r.get_i32();
    if r.failed || n < 0 || n > 100000 {
        return false;
    }
    e.pts.resize(n as usize, DocPoint::default());
    for p in e.pts.iter_mut() {
        if e.ver < 2 {
            p.dt = if e.kind == 6 { r.get_f64() } else { r.get_f32() as f64 };
            p.y = r.get_f32() as f64;
        } else {
            p.dt = r.get_f64();
            p.y = r.get_f64();
        }
        p.tension = r.get_f32();
        if e.ver >= 1 {
            p.mode = r.get_u8();
            if let Some(pad) = r.take(3) {
                let pad = pad.to_vec();
                p.pad.copy_from_slice(&pad);
            }
        }
    }
    e.flags = r.get_i32();
    e.on = r.get_i32();
    e.decay = r.get_i32();
    e.loop_ = r.get_i32();
    e.sus = r.get_i32();
    !r.failed
}

fn write_doc_env(out: &mut Vec<u8>, e: &DocEnv) {
    let put_i32 = |out: &mut Vec<u8>, v: i32| out.extend_from_slice(&v.to_le_bytes());
    put_i32(out, e.kind);
    put_i32(out, e.ver);
    put_i32(out, e.pts.len() as i32);
    for p in &e.pts {
        if e.ver < 2 {
            if e.kind == 6 {
                out.extend_from_slice(&p.dt.to_le_bytes());
            } else {
                out.extend_from_slice(&(p.dt as f32).to_le_bytes());
            }
            out.extend_from_slice(&(p.y as f32).to_le_bytes());
        } else {
            out.extend_from_slice(&p.dt.to_le_bytes());
            out.extend_from_slice(&p.y.to_le_bytes());
        }
        out.extend_from_slice(&p.tension.to_le_bytes());
        if e.ver >= 1 {
            out.push(p.mode);
            out.extend_from_slice(&p.pad);
        }
    }
    for v in [e.flags, e.on, e.decay, e.loop_, e.sus] {
        put_i32(out, v);
    }
}

pub fn read_doc(blob: &[u8]) -> Option<Doc> {
    if parse(blob).is_none() {
        // (the same acceptance as the engine's)
        return None;
    }
    let mut d = Doc::default();
    d.version_word = u32::from_le_bytes([blob[0], blob[1], blob[2], blob[3]]);
    d.version = if d.version_word > 0xffff { (d.version_word >> 16) as i32 } else { d.version_word as i32 };
    let body = inflate_zlib(&blob[4..], 16 << 20)?;
    let mut r = DocReader::new(&body);
    // head: 6 globals, the options block, USE1 + an int (v >= 2), the name
    r.pos = OPTIONS_AT + options_size(d.version);
    if d.version >= 2 {
        r.pos += 5;
    }
    if d.version < 6 {
        let k = r.get_i32();
        if k < 0 {
            return None;
        }
        r.pos += k as usize;
    } else {
        let mut kk = r.get_u8() as usize;
        if kk == 255 {
            let big = r.get_i32();
            if big < 0 {
                return None;
            }
            kk = big as usize;
        }
        r.pos += 2 * kk;
    }
    if r.failed || r.pos > body.len() {
        return None;
    }
    d.head = body[..r.pos].to_vec();
    for u in d.u.iter_mut() {
        for p in u.p.iter_mut() {
            *p = r.get_i32();
        }
        u.mode = r.get_i32();
        u.type_ = r.get_i32();
        u.flat = r.get_u8();
        u.enabled = r.get_u8();
        u.ws_on = r.get_u8();
        if !read_doc_env(&mut r, &mut u.ws) {
            return None;
        }
        u.ws_bip = r.get_u8();
        for a in u.art.iter_mut() {
            a.lead = r.get_i32();
            a.base = r.get_f32();
            a.env_depth = r.get_f32();
            a.lfo_depth = r.get_f32();
            for e in 0..10 {
                if !read_doc_env(&mut r, &mut a.pat[e]) {
                    return None;
                }
                let knobs: Vec<u8> = r.take(16).map(|p| p.to_vec()).unwrap_or_default();
                if knobs.len() == 16 {
                    a.pat_knobs[e].copy_from_slice(&knobs);
                }
            }
            if !read_doc_env(&mut r, &mut a.lfo) {
                return None;
            }
            a.lfo_knobs.resize(if a.lfo.ver >= 3 { 5 } else { 4 }, 0);
            for k in a.lfo_knobs.iter_mut() {
                *k = r.get_i32();
            }
            for mm in a.maps.iter_mut() {
                if !read_doc_env(&mut r, mm) {
                    return None;
                }
            }
        }
    }
    if r.failed {
        return None;
    }
    d.tail = body[r.pos..].to_vec();
    Some(d)
}

pub fn write_doc(d: &Doc) -> Vec<u8> {
    let mut w: Vec<u8> = Vec::new();
    w.extend_from_slice(&d.head);
    for u in d.u.iter() {
        for p in u.p.iter() {
            w.extend_from_slice(&p.to_le_bytes());
        }
        w.extend_from_slice(&u.mode.to_le_bytes());
        w.extend_from_slice(&u.type_.to_le_bytes());
        w.push(u.flat);
        w.push(u.enabled);
        w.push(u.ws_on);
        write_doc_env(&mut w, &u.ws);
        w.push(u.ws_bip);
        for a in u.art.iter() {
            w.extend_from_slice(&a.lead.to_le_bytes());
            w.extend_from_slice(&a.base.to_le_bytes());
            w.extend_from_slice(&a.env_depth.to_le_bytes());
            w.extend_from_slice(&a.lfo_depth.to_le_bytes());
            for e in 0..10 {
                write_doc_env(&mut w, &a.pat[e]);
                w.extend_from_slice(&a.pat_knobs[e]);
            }
            write_doc_env(&mut w, &a.lfo);
            for k in &a.lfo_knobs {
                w.extend_from_slice(&k.to_le_bytes());
            }
            for mm in a.maps.iter() {
                write_doc_env(&mut w, mm);
            }
        }
    }
    w.extend_from_slice(&d.tail);
    let mut out = Vec::with_capacity(4 + w.len() + 16);
    out.extend_from_slice(&d.version_word.to_le_bytes());
    out.extend_from_slice(&zlib_stored(&w));
    out
}

/// The curve as the plugin steps it, at `count` evenly spaced x over 0..span (a map: over
/// 0..1, normalised): the editor's drawing.
pub fn curve_shape(e: &DocEnv, map: bool, count: i32, span: f64) -> Vec<f32> {
    let mut out = vec![0.0f32; (count.max(2)) as usize];
    let mut env = Env {
        kind: e.kind,
        ver: e.ver,
        pts: Vec::new(),
        flags: e.flags,
        on: e.on,
        decay: e.decay,
        loop_: e.loop_,
        sus: e.sus,
    };
    let mut prev_y = 0.0f32;
    for q in &e.pts {
        let y = if q.y.is_nan() { prev_y } else { q.y as f32 };
        prev_y = y;
        env.pts.push(Pt::new(q.dt as f32, y, q.tension, q.mode));
    }
    let mut c = Curve::default();
    c.build(&env, 0.0, map);
    c.scale = 1.0;
    let n = out.len() as i32;
    let step = if map { 1.0 / (n - 1) as f64 } else { (span / (n - 1) as f64).max(1.0e-9) };
    c.table(&mut out, step);
    out
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::denormals::ScopedFlushDenormals;

    const STATE0: [u8; 916] = [
        3,0,12,0,120,156,237,218,49,110,212,64,24,197,241,207,
        217,11,80,80,35,74,14,129,112,42,26,110,64,69,193,29,
        104,231,0,92,0,196,9,40,233,104,16,37,69,144,56,2,
        37,229,82,83,132,113,236,217,124,49,76,132,30,2,89,207,
        255,145,70,59,246,110,126,59,154,196,47,223,88,46,17,81,
        150,30,119,106,191,31,49,76,227,179,165,215,246,228,251,139,
        241,178,182,105,60,92,245,97,24,230,183,158,213,254,178,246,
        183,181,63,173,253,65,237,143,19,121,55,141,159,215,126,136,
        165,13,87,195,195,245,151,220,210,142,227,252,250,173,190,158,
        143,203,36,226,114,213,98,56,253,64,25,167,62,44,95,48,
        116,193,235,247,50,116,90,142,229,21,7,103,11,206,153,232,
        156,191,249,229,7,110,185,248,190,142,55,143,155,125,243,252,
        250,226,219,186,55,175,203,156,11,57,27,14,177,110,199,149,
        255,101,124,253,106,106,239,199,207,23,23,143,242,249,246,249,
        250,254,135,105,52,44,125,250,190,88,230,94,98,219,127,83,
        56,251,116,254,79,150,172,175,165,227,248,187,243,235,107,117,
        235,30,117,6,142,179,211,178,65,185,94,242,255,192,214,126,
        188,139,184,183,146,182,94,47,252,155,250,99,106,100,6,142,
        159,195,222,68,247,122,123,147,173,252,110,113,112,254,198,97,
        175,161,123,100,3,142,179,67,54,232,30,217,128,227,236,144,
        13,186,71,54,224,56,59,100,131,238,149,122,238,97,237,159,
        226,122,77,99,25,79,253,99,253,204,244,76,199,249,114,254,
        244,36,8,207,108,224,224,108,48,167,182,113,31,147,251,162,
        56,56,127,238,80,195,232,30,117,3,142,179,67,221,160,123,
        100,3,142,179,67,54,232,30,123,10,28,103,135,61,133,238,
        145,13,56,206,14,217,160,123,100,3,142,179,67,54,232,30,
        217,128,227,236,144,13,186,87,98,94,195,214,91,203,199,121,
        156,214,184,63,149,222,212,120,214,2,103,199,14,247,69,117,
        143,26,6,199,217,161,134,209,61,234,6,28,103,135,186,65,
        247,200,6,28,103,135,108,208,61,246,20,56,206,14,123,10,
        221,35,27,112,156,29,178,65,247,200,6,28,103,135,108,208,
        61,178,1,199,217,33,27,116,175,196,188,134,173,183,150,143,
        243,56,173,113,127,42,189,169,241,172,5,206,142,29,238,139,
        234,30,53,12,142,179,67,13,163,123,212,13,56,206,14,117,
        131,238,145,13,56,206,14,217,160,123,236,41,112,156,29,246,
        20,186,71,54,224,56,59,100,131,238,145,13,56,206,14,217,
        160,123,100,3,142,179,67,54,232,94,137,121,13,91,111,45,
        31,231,113,90,227,254,84,122,83,227,89,11,156,29,59,220,
        23,213,61,106,24,28,103,135,26,70,247,168,27,112,156,29,
        234,6,221,35,27,112,156,29,178,65,247,216,83,224,56,59,
        236,41,116,143,108,192,113,118,200,6,221,35,27,112,156,29,
        178,65,247,200,6,28,103,135,108,208,189,18,243,26,182,222,
        90,62,206,227,180,198,253,169,244,166,198,179,22,56,59,118,
        184,47,170,123,212,48,56,206,14,53,140,238,81,55,224,56,
        59,212,13,186,71,54,224,56,59,100,131,238,177,167,192,113,
        118,216,83,232,30,217,128,227,236,144,13,186,71,54,224,56,
        59,100,131,238,145,13,56,206,14,217,160,123,37,230,53,108,
        189,181,124,156,199,105,141,251,83,233,77,141,103,45,112,118,
        236,112,95,84,247,168,97,112,156,29,106,24,221,163,110,192,
        113,118,168,27,116,143,108,192,113,118,200,6,221,99,79,129,
        227,236,176,167,208,61,178,1,199,217,33,27,116,143,108,192,
        113,118,200,6,221,35,27,112,156,29,178,65,247,74,204,107,
        216,122,107,249,56,143,211,26,247,167,210,155,26,207,90,224,
        236,216,225,190,168,238,81,195,224,56,59,212,48,186,71,221,
        128,227,236,80,55,232,30,217,128,227,236,144,13,186,199,158,
        2,199,217,97,79,161,123,100,3,142,179,67,54,232,30,217,
        128,227,236,144,13,186,71,54,224,56,59,100,131,238,197,79,
        247,151,14,144,
    ];
    const STATE1: [u8; 896] = [
        3,0,12,0,120,156,237,218,77,142,211,48,24,198,113,167,
        136,21,27,142,192,1,56,3,153,61,215,224,14,108,125,10,
        36,16,11,174,129,196,5,144,224,14,93,130,196,98,56,193,
        224,200,121,219,119,82,185,139,71,12,31,79,254,150,60,117,
        154,246,55,30,75,121,230,117,148,90,74,169,107,47,79,91,
        127,86,202,212,94,62,29,74,121,190,12,90,123,249,243,245,
        124,215,218,50,110,111,183,243,211,180,158,90,190,246,161,245,
        55,173,191,42,231,150,143,79,124,107,143,91,127,178,12,166,
        233,81,251,25,253,122,59,206,239,222,46,237,251,242,250,34,
        191,223,95,111,231,252,233,187,77,43,211,233,84,157,151,62,
        173,191,116,42,219,118,134,226,92,134,242,223,81,215,207,224,
        224,252,109,231,32,58,55,239,47,190,112,186,32,15,23,103,
        142,243,253,227,176,143,87,47,190,127,221,235,235,210,115,129,
        108,192,113,115,254,76,54,220,14,174,189,235,255,152,31,202,
        187,44,40,206,223,235,133,196,199,11,239,235,151,165,253,88,
        11,141,207,203,251,167,115,219,223,67,61,129,227,236,60,116,
        102,164,107,236,158,29,69,126,126,119,123,237,253,31,245,196,
        210,200,6,28,63,135,189,134,238,177,215,192,113,118,246,184,
        215,248,93,30,217,128,227,236,144,13,186,71,54,224,56,59,
        100,131,238,145,13,56,206,14,217,160,123,181,244,53,140,30,
        45,31,231,113,90,227,241,84,70,83,251,214,94,111,230,80,
        182,83,73,54,57,133,227,231,112,95,84,247,168,97,112,156,
        29,106,24,221,163,110,192,113,118,168,27,116,143,108,192,113,
        118,200,6,221,99,79,129,227,236,176,167,208,61,178,1,199,
        217,33,27,116,143,108,192,113,118,200,6,221,35,27,112,156,
        29,178,65,247,106,233,107,24,61,90,62,206,227,180,198,227,
        169,140,166,198,179,22,56,59,118,184,47,170,123,212,48,56,
        206,14,53,140,238,81,55,224,56,59,212,13,186,71,54,224,
        56,59,100,131,238,177,167,192,113,118,216,83,232,30,217,128,
        227,236,144,13,186,71,54,224,56,59,100,131,238,145,13,56,
        206,14,217,160,123,181,244,53,140,30,45,31,231,113,90,227,
        241,84,70,83,227,89,11,156,29,59,220,23,213,61,106,24,
        28,103,135,26,70,247,168,27,112,156,29,234,6,221,35,27,
        112,156,29,178,65,247,216,83,224,56,59,236,41,116,143,108,
        192,113,118,200,6,221,35,27,112,156,29,178,65,247,200,6,
        28,103,135,108,208,189,90,250,26,70,143,150,143,243,56,173,
        241,120,42,163,169,241,172,5,206,142,29,238,139,234,30,53,
        12,142,179,67,13,163,123,212,13,56,206,14,117,131,238,145,
        13,56,206,14,217,160,123,236,41,112,156,29,246,20,186,71,
        54,224,56,59,100,131,238,145,13,56,206,14,217,160,123,100,
        3,142,179,67,54,232,94,45,125,13,163,71,203,199,121,156,
        214,120,60,149,209,212,120,214,2,103,199,14,247,69,117,143,
        26,6,199,217,161,134,209,61,234,6,28,103,135,186,65,247,
        200,6,28,103,135,108,208,61,246,20,56,206,14,123,10,221,
        35,27,112,156,29,178,65,247,200,6,28,103,135,108,208,61,
        178,1,199,217,33,27,116,175,150,190,134,209,163,229,227,60,
        78,107,60,158,202,104,106,60,107,129,179,99,135,251,162,186,
        71,13,131,227,236,80,195,232,30,117,3,142,179,67,221,160,
        123,100,3,142,179,67,54,232,30,123,10,28,103,135,61,133,
        238,145,13,56,206,14,217,160,123,100,3,142,179,67,54,232,
        30,217,128,227,236,144,13,186,87,75,95,195,232,209,242,113,
        30,167,53,30,79,101,52,53,158,181,192,217,177,195,125,81,
        221,163,134,193,113,118,168,97,116,143,186,1,199,217,161,110,
        208,61,178,1,199,217,33,27,116,143,61,5,142,179,195,158,
        66,247,200,6,28,103,135,108,208,61,178,1,199,217,33,27,
        116,143,108,192,113,118,200,6,221,43,191,0,64,119,31,130,
    ];
    const STATE2: [u8; 871] = [
        3,0,12,0,120,156,237,221,65,138,212,64,24,197,241,47,
        51,3,186,244,4,226,210,67,8,61,123,111,224,218,181,91,
        93,214,65,6,188,132,39,240,36,174,164,151,237,9,218,138,
        149,34,95,247,88,131,188,1,9,47,255,130,162,43,25,251,
        151,162,36,143,175,98,24,75,68,148,165,199,171,218,223,68,
        76,243,248,102,233,181,189,255,245,249,112,174,45,150,54,205,
        173,13,231,175,125,169,253,99,39,98,61,95,254,50,190,91,
        122,253,254,109,253,184,93,47,242,68,59,29,218,231,177,126,
        222,207,227,63,23,63,95,181,152,214,171,31,230,62,45,23,
        152,134,224,250,179,12,93,207,29,7,103,11,206,141,232,220,
        63,60,250,194,19,55,223,143,195,229,113,183,47,207,95,223,
        124,91,247,218,186,180,92,32,27,112,220,156,255,147,13,167,
        193,189,119,18,239,229,109,120,212,13,56,206,14,117,131,238,
        145,13,56,206,14,217,160,123,236,41,112,156,29,246,20,186,
        71,54,224,56,59,100,131,238,145,13,56,206,14,217,160,123,
        100,3,142,179,67,54,232,94,137,182,134,189,247,150,143,243,
        56,173,241,120,42,163,169,241,174,5,206,142,29,158,139,234,
        30,53,12,142,179,67,13,163,123,212,13,56,206,14,117,131,
        238,145,13,56,206,14,217,160,123,236,41,112,156,29,246,20,
        186,71,54,224,56,59,100,131,238,145,13,56,206,14,217,160,
        123,100,3,142,179,67,54,232,94,169,231,62,212,254,174,246,
        79,233,207,149,165,191,142,246,123,47,202,114,126,190,238,203,
        121,192,239,181,192,193,217,96,78,109,227,57,38,207,69,113,
        112,254,221,161,134,209,61,234,6,28,103,135,186,65,247,200,
        6,28,103,135,108,208,61,246,20,56,206,14,123,10,221,35,
        27,112,156,29,178,65,247,200,6,28,103,135,108,208,61,178,
        1,199,217,33,27,116,175,212,115,223,106,255,25,235,154,198,
        50,46,105,252,112,110,255,5,201,188,142,47,218,96,60,149,
        209,212,120,215,2,103,199,78,207,169,199,55,204,113,112,239,
        30,47,252,233,202,255,254,181,253,236,109,180,119,162,34,120,
        94,186,181,191,115,28,156,231,56,212,54,186,71,61,129,227,
        236,240,239,172,186,71,54,224,56,59,100,131,238,177,167,192,
        113,118,216,83,232,30,217,128,227,236,144,13,186,71,54,224,
        56,59,100,131,238,145,13,56,206,14,217,160,123,37,218,26,
        246,222,91,62,206,227,180,198,227,169,140,166,198,59,24,56,
        59,118,120,46,170,123,212,48,56,206,14,53,140,238,81,55,
        224,56,59,212,13,186,71,54,224,56,59,100,131,238,177,167,
        192,113,118,216,83,232,30,217,128,227,236,144,13,186,71,54,
        224,56,59,100,131,238,145,13,56,206,14,217,160,123,37,218,
        26,246,222,91,62,206,227,180,198,227,169,140,166,198,187,22,
        56,59,118,120,46,170,123,212,48,56,206,14,53,140,238,81,
        55,224,56,59,212,13,186,71,54,224,56,59,100,131,238,177,
        167,192,113,118,216,83,232,30,217,128,227,236,144,13,186,71,
        54,224,56,59,100,131,238,145,13,56,206,14,217,160,123,37,
        218,26,246,222,91,62,206,227,180,198,227,169,140,166,198,187,
        22,56,59,118,120,46,170,123,212,48,56,206,14,53,140,238,
        81,55,224,56,59,212,13,186,71,54,224,56,59,100,131,238,
        177,167,192,113,118,216,83,232,30,217,128,227,236,144,13,186,
        71,54,224,56,59,100,131,238,145,13,56,206,14,217,160,123,
        37,218,26,246,222,91,62,206,227,180,198,227,169,140,166,198,
        187,22,56,59,118,120,46,170,123,212,48,56,206,14,53,140,
        238,81,55,224,56,59,212,13,186,71,54,224,56,59,100,131,
        238,177,167,192,113,118,216,83,232,30,217,128,227,236,144,13,
        186,71,54,224,56,59,100,131,238,145,13,56,206,14,217,160,
        123,241,27,40,110,8,32,
    ];

    fn signal(n: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        let mut seed: u32 = 12345;
        for i in 0..n {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345) & 0x7fffffff;
            let nz = (seed as f64 / 2147483648.0 - 0.5) as f32;
            let tri = (((i % 200) as i32 - 100) as f32) / 100.0;
            let g = if i < 4000 { 1.0f32 } else { 0.0 };
            l[i] = 0.5 * tri * g + if (100..300).contains(&i) { nz * 0.6 } else { 0.0 };
            r[i] = 0.25 * tri * g;
        }
        (l, r)
    }

    fn close(a: f32, b: f32) -> bool {
        // The C++ asserts bit equality; on this host the port is bit-exact too. The small
        // tolerance only guards the ld kernels running in f64 on other targets.
        (a - b).abs() <= 2.0e-6 * b.abs().max(1.0)
    }

    fn run_golden(state: &[u8], gold: &[(usize, f32, f32)]) {
        let parsed = parse(state).expect("state parses");
        let mut params: EffectParams = [0.0; 192];
        params_from_state(&parsed, &mut params);
        let (in_l, in_r) = signal(8192);
        let (mut l, mut r) = (in_l, in_r);
        let _ftz = ScopedFlushDenormals::new();
        let mut fx = PhilterEffect::new(state, &params);
        fx.prepare(44100.0);
        for s in (0..8192).step_by(512) {
            fx.set_song_position(s as f64 * 2.0 * 960.0 / 44100.0);
            fx.process(&mut l[s..], &mut r[s..], 512, &params, 120.0);
        }
        for &(i, gl, gr) in gold {
            assert!(close(l[i], gl), "frame {i} L: {} vs {gl}", l[i]);
            assert!(close(r[i], gr), "frame {i} R: {} vs {gr}", r[i]);
        }
    }

    // Goldens from tests.cpp `love_philter_engine` (Fruity Love Philter_x64.dll, 44.1 kHz,
    // 512-frame blocks, 120 BPM; the C++ asserts bit equality, these use the crate's x87
    // tolerance because the ld kernels run in f64 here).
    #[test]
    fn engine_goldens() {
        run_golden(&STATE0, &[
            (777, 0.710252046585083, 0.19971221685409546),
            (1555, 0.2758101224899292, 0.07770585268735886),
            (2222, -0.5605983734130859, -0.14688193798065186),
            (3333, -0.33108609914779663, -0.07413796335458755),
            (3999, 0.3015991151332855, 0.07990600168704987),
            (4100, 0.09223534911870956, 0.021577393636107445),
        ]);
        run_golden(&STATE1, &[
            (777, 0.30564039945602417, 0.28222185373306274),
            (1555, 0.262472540140152, 0.23502512276172638),
            (2222, 0.3336450159549713, -0.030735457316040993),
            (3333, 0.23046477138996124, 0.20232810080051422),
            (3999, 0.3282865881919861, 0.300540566444397),
            (4100, -1.5846843837152846e-07, 2.583440448233887e-07),
        ]);
        run_golden(&STATE2, &[
            (777, 0.5369307994842529, 0.483487993478775),
            (1555, -0.17133042216300964, -0.10717462003231049),
            (2222, 0.8671267032623291, 0.6469616889953613),
            (3333, -0.6548674702644348, -0.5142713189125061),
            (3999, 1.4368892908096313, 1.1726332902908325),
            (4100, 1.1042776107788086, 0.8842349648475647),
        ]);
    }

    #[test]
    fn param_mapping_and_texts() {
        assert_eq!(fl_index_of(6), 6);
        assert_eq!(fl_index_of(8), 9);
        assert_eq!(fl_index_of(8 + 5 * 7 + 4), 8 + 44 * 7 + 9);
        for i in 0..PARAM_COUNT as i32 {
            assert_eq!(param_of_fl_index(fl_index_of(i)), i);
        }
        assert_eq!(param_of_fl_index(8 + 3), 48);
        assert_eq!(param_of_fl_index(8 + 12), -1);
        assert_eq!(param_of_fl_index(8 + 44 * 7 + 11), -1);
        assert!(parse(&[3, 0, 12, 0, 1, 2, 3, 4]).is_none());
        let inf = info();
        assert_eq!(inf.params.len(), PARAM_COUNT);
        assert_eq!(inf.params[48].name, "Unit 1 low");
        assert_eq!(param_text(5, 0.0), "pattern 1");
        assert_eq!(param_text(8 + 3, 0.5), "centred");
        assert_eq!(type_short_name(0), "SVF");
        assert_eq!(type_short_name(1), "LP");
        assert_eq!(type_short_name(3), "LP2");
        assert_eq!(type_short_name(11), "LP3");
    }

    #[test]
    fn zlib_round_trip() {
        let data: Vec<u8> = (0..70000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        assert_eq!(inflate_zlib(&zlib_stored(&data), 1 << 20).as_deref(), Some(&data[..]));
        assert_eq!(inflate_zlib(&zlib_stored(&[]), 1024).as_deref(), Some(&[][..]));
    }

    fn render_audit(state: &[u8]) -> Vec<f32> {
        let parsed = parse(state).expect("parses");
        let mut params: EffectParams = [0.0; 192];
        params_from_state(&parsed, &mut params);
        let mut l: Vec<f32> = (0..8192).map(|n| (((n * 37) % 200) as f32 - 100.0) / 160.0).collect();
        let mut r: Vec<f32> = (0..8192).map(|n| (((n * 53) % 170) as f32 - 85.0) / 150.0).collect();
        let mut fx = PhilterEffect::new(state, &params);
        fx.prepare(44100.0);
        for s in (0..8192).step_by(512) {
            fx.set_song_position(s as f64 * 2.0 * 960.0 / 44100.0);
            fx.process(&mut l[s..], &mut r[s..], 512, &params, 120.0);
        }
        l.extend(r);
        l
    }

    // From Audit173d3Tests.inc `audit173d3_love_philter_doc_round_trip_and_edits`.
    #[test]
    fn doc_round_trip_and_edits() {
        let doc = read_doc(&STATE0).expect("doc reads");
        let back = write_doc(&doc);
        let body_a = inflate_zlib(&STATE0[4..], 16 << 20).unwrap();
        let body_b = inflate_zlib(&back[4..], 16 << 20).unwrap();
        assert_eq!(body_a, body_b);
        assert_eq!(&back[..4], &STATE0[..4]);
        assert!(parse(&back).is_some());

        let base = render_audit(&STATE0);
        assert!(!base.is_empty() && render_audit(&back) == base);

        let unit = (0..8).find(|&i| doc.u[i].enabled != 0).expect("an enabled unit");
        let edit = |f: &dyn Fn(&mut Doc)| {
            let mut d = doc.clone();
            f(&mut d);
            render_audit(&write_doc(&d))
        };
        assert_ne!(edit(&|d| d.u[unit].type_ = (d.u[unit].type_ + 3) % 12), base);
        assert_ne!(edit(&|d| d.u[unit].mode = if d.u[unit].mode == 2 { 3 } else { 2 }), base);
        assert_ne!(edit(&|d| d.u[unit].enabled = 0), base);
        let pat = (doc.global(5) - 1) as usize;
        assert_ne!(
            edit(&|d| {
                let e = &mut d.u[unit].art[1].pat[pat];
                e.pts = vec![
                    DocPoint { dt: 0.0, y: 1.0, ..Default::default() },
                    DocPoint { dt: 0.05, y: 0.0, ..Default::default() },
                    DocPoint { dt: 0.05, y: 1.0, ..Default::default() },
                ];
                e.on = 1;
                e.loop_ = 0;
                e.sus = 2;
            }),
            base
        );
        assert_ne!(
            edit(&|d| {
                let m = &mut d.u[unit].art[2].maps[0];
                m.pts = vec![
                    DocPoint { dt: 0.0, y: 0.0, ..Default::default() },
                    DocPoint { dt: 1.0, y: 1.0, ..Default::default() },
                ];
            }),
            base
        );
        assert!((1..=10).contains(&doc.global(5)));
        let mut d = doc.clone();
        d.set_option(6, if d.option(6) == 0 { 1 } else { 0 });
        assert_eq!(read_doc(&write_doc(&d)).unwrap().option(6), d.option(6));
    }

    #[test]
    fn upgrade_params_from_state() {
        let parsed = parse(&STATE0).unwrap();
        let mut params: EffectParams = [0.0; 192];
        upgrade_params(&mut params, Some(&parsed), 48);
        assert!(params[48 + 5] > 0.0); // IN (raw 128 of -160..160) is not 0
    }
}






