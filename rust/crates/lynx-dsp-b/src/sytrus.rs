//! Port of the state-reader / parameter surface of `src/core/SytrusEngine.{h,cpp}`
//! (Sytrus): `parseState` for every layout FL's presets use (versions 5–25,
//! with old states moved to today's model exactly as the plugin's loader
//! leaves them), `writeState` in today's version-25 layout, `upgradeState`,
//! the "Main settings" page (`settings` / `settingValue` / `setSetting` with
//! the modulation matrix), the RTF info-text conversion, the matrix cell and
//! level-curve laws (`cell`, `g_curve`), and `automatable`.
//!
//! Not ported: `parsePatch`'s wavetables and the whole engine render
//! (operators, articulators' runtime, filters, post chain). The zlib reader
//! and stored writer are the crate's `ogun::inflate_zlib` / `zlib_stored`
//! (`core/Inflate.{h,cpp}`). See `PORTING.md`.

use crate::ogun::{inflate_zlib, zlib_stored};

const MAX_BLOB: usize = 64 << 20;

/// Round to float32 (the DLL's `F(x)` marks).
fn f(x: f64) -> f64 {
    (x as f32) as f64
}

// ---------------------------------------------------------------------------------------------------------------
// state records (REA_rodada11 §1 layout, REA_rodada190su for versions 5–16)

/// One point of an envelope/LFO/map record.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pt {
    pub dt: f64,
    pub y: f64,
    pub t: f32,
    /// mode, arpeggio, …
    pub fl: [u8; 4],
}

/// A stored point curve (C++ `EnvRaw`).
#[derive(Debug, Clone, PartialEq)]
pub struct EnvRaw {
    pub kind: i32,
    pub ver: i32,
    pub pts: Vec<Pt>,
    pub flags: i32,
    pub on: i32,
    pub decay: i32,
    pub loop_: i32,
    pub sus: i32,
}

impl Default for EnvRaw {
    fn default() -> Self {
        Self { kind: 0, ver: 0, pts: Vec::new(), flags: 0, on: 0, decay: -1, loop_: -1, sus: -1 }
    }
}

/// One articulator's stored data (C++ `ArtRaw`).
#[derive(Debug, Clone, PartialEq)]
pub struct ArtRaw {
    pub v: i32,
    pub fl: i32,
    pub envdepth: f32,
    pub lfodepth: f32,
    pub env: EnvRaw,
    pub lfo: EnvRaw,
    pub knobs: [i32; 4],
    /// speed, tension, skew, pulse width
    pub lfo_p: [i32; 4],
    pub lfo5: i32,
    pub maps: [EnvRaw; 6],
}

impl Default for ArtRaw {
    fn default() -> Self {
        Self {
            v: 0, fl: 0, envdepth: 0.0, lfodepth: 0.0,
            env: EnvRaw::default(), lfo: EnvRaw::default(),
            knobs: [0; 4], lfo_p: [0; 4], lfo5: 0,
            maps: std::array::from_fn(|_| EnvRaw::default()),
        }
    }
}

/// One unit (operator, filter, or the FX unit) of the state (C++ `UnitRaw`).
#[derive(Debug, Clone, PartialEq)]
pub struct UnitRaw {
    pub p: [i32; 10],
    pub op: Vec<u8>,
    pub f: Vec<u8>,
    pub shape: EnvRaw,
    pub fbits: i32,
    pub art: Vec<ArtRaw>,
}

impl Default for UnitRaw {
    fn default() -> Self {
        Self { p: [0; 10], op: Vec::new(), f: Vec::new(), shape: EnvRaw::default(), fbits: -1, art: Vec::new() }
    }
}

/// Arts per unit kind (6 operators, 3 filters, FX): counts and bases.
pub const K_ARTS: [usize; 10] = [6, 6, 6, 6, 6, 6, 8, 8, 8, 2];
/// Total articulators.
pub const NUM_ARTS: usize = 62;

/// A parsed Sytrus state in today's model (C++ `StateRaw`).
#[derive(Debug, Clone, PartialEq)]
pub struct StateRaw {
    pub v0: u32,
    /// the file version the state was saved with
    pub ver: i32,
    pub main: Vec<u8>,
    pub p4f0: i32,
    pub b4f4: i32,
    pub b4f5: i32,
    pub b4f6: i32,
    pub b4f7: Vec<u8>,
    pub delay: [Vec<u8>; 3],
    pub rev: Vec<u8>,
    pub eqmode: i32,
    pub eq: Vec<[i32; 4]>,
    pub units: [UnitRaw; 10],
    pub b5f18: i32,
    /// the byte at plugin +0x500 (stored from version 24; a new instance has 1)
    pub b500: i32,
    /// the info text (UTF-16; an old state's RTF as the plugin shows it)
    pub text: Vec<u16>,
}

impl Default for StateRaw {
    fn default() -> Self {
        Self {
            v0: 0, ver: 0, main: Vec::new(), p4f0: 0, b4f4: 0, b4f5: 0, b4f6: 0,
            b4f7: Vec::new(), delay: [Vec::new(), Vec::new(), Vec::new()], rev: Vec::new(),
            eqmode: 0, eq: Vec::new(), units: std::array::from_fn(|_| UnitRaw::default()),
            b5f18: 0, b500: 1, text: Vec::new(),
        }
    }
}

impl StateRaw {
    /// Main-block int `i` (0 outside the stored block).
    pub fn mget(&self, i: i32) -> i32 {
        if i < 0 {
            return 0;
        }
        let o = 4 * i as usize;
        if o + 4 <= self.main.len() {
            i32::from_le_bytes([self.main[o], self.main[o + 1], self.main[o + 2], self.main[o + 3]])
        } else {
            0
        }
    }

    /// Matrix cell: layer 0 FM, 1 RM; row = destination, column = source;
    /// muted cells (from version 2, the mute bytes at +0x320) read as 0.
    pub fn cell(&self, layer: i32, row: i32, col: i32) -> i32 {
        let i = (layer * 81 + row * 9 + col) as usize;
        if self.ver >= 2 && 0x320 + i < self.main.len() && self.main[0x320 + i] != 0 {
            return 0;
        }
        self.mget(3 + i as i32)
    }

    /// Flag-block byte `i` of +0x4F7 (0 beyond the 9 stored).
    pub fn b4f7at(&self, i: usize) -> i32 {
        self.b4f7.get(i).copied().unwrap_or(0) as i32
    }

    /// True when the state's Gibbs byte (b4f6, from version 13) is set —
    /// `parsePatch`'s `gibbs` flag.
    pub fn gibbs(&self) -> bool {
        self.b4f6 != 0
    }
}

/// An operator-block i32 at byte offset `off` (0 outside).
pub fn op_int(u: &UnitRaw, off: usize) -> i32 {
    if off + 4 <= u.op.len() {
        i32::from_le_bytes([u.op[off], u.op[off + 1], u.op[off + 2], u.op[off + 3]])
    } else {
        0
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
            return false;
        }
        true
    }
    fn u8(&mut self) -> u8 {
        if self.need(1) {
            let v = self.b[self.i];
            self.i += 1;
            v
        } else {
            0
        }
    }
    fn i32(&mut self) -> i32 {
        if self.need(4) {
            let v = i32::from_le_bytes([self.b[self.i], self.b[self.i + 1], self.b[self.i + 2], self.b[self.i + 3]]);
            self.i += 4;
            v
        } else {
            0
        }
    }
    fn f32(&mut self) -> f32 {
        if self.need(4) {
            let v = f32::from_le_bytes([self.b[self.i], self.b[self.i + 1], self.b[self.i + 2], self.b[self.i + 3]]);
            self.i += 4;
            v
        } else {
            0.0
        }
    }
    fn f64(&mut self) -> f64 {
        if self.need(8) {
            let mut a = [0u8; 8];
            a.copy_from_slice(&self.b[self.i..self.i + 8]);
            self.i += 8;
            f64::from_le_bytes(a)
        } else {
            0.0
        }
    }
    fn raw(&mut self, k: usize) -> Vec<u8> {
        if !self.need(k) {
            return Vec::new();
        }
        let v = self.b[self.i..self.i + k].to_vec();
        self.i += k;
        v
    }
}

fn read_env(r: &mut Reader, e: &mut EnvRaw) -> bool {
    e.kind = r.i32();
    e.ver = r.i32();
    let n = r.i32();
    if !r.ok || !(0..5000).contains(&n) || !(0..=3).contains(&e.ver) {
        r.ok = false;
        return false;
    }
    e.pts.clear();
    let mut prev_y = 0.0f32; // a NaN level takes the previous point's (0 at the first)
    for _ in 0..n {
        let mut p = Pt::default();
        if e.ver < 2 {
            // point records of versions 0 and 1 (states of Sytrus versions 5–16)
            p.dt = if e.kind == 6 { r.f64() } else { r.f32() as f64 };
            p.y = r.f32() as f64;
            p.t = r.f32();
            if e.ver >= 1 {
                for f in &mut p.fl {
                    *f = r.u8();
                }
            }
        } else {
            p.dt = r.f64();
            p.y = r.f64();
            p.t = r.f32();
            for f in &mut p.fl {
                *f = r.u8();
            }
        }
        if (p.y as f32).is_nan() {
            p.y = prev_y as f64;
        }
        prev_y = p.y as f32;
        e.pts.push(p);
    }
    e.flags = r.i32();
    e.on = r.i32();
    e.decay = r.i32();
    e.loop_ = r.i32();
    e.sus = r.i32();
    r.ok
}

fn read_art(r: &mut Reader, a: &mut ArtRaw) -> bool {
    a.v = r.i32();
    a.fl = r.i32();
    a.envdepth = r.f32();
    a.lfodepth = r.f32();
    if !read_env(r, &mut a.env) {
        return false;
    }
    for k in &mut a.knobs {
        *k = r.i32();
    }
    if !read_env(r, &mut a.lfo) {
        return false;
    }
    for k in &mut a.lfo_p {
        *k = r.i32();
    }
    a.lfo5 = if a.lfo.ver >= 3 { r.i32() } else { 0 };
    for m in &mut a.maps {
        if !read_env(r, m) {
            return false;
        }
    }
    r.ok
}

/// The plain text of an old state's info text (RTF, versions < 23), as the plugin
/// shows it after loading: paragraph marks become CR, tabs four spaces, \'hh
/// Windows-1252 characters; font/colour tables and other destinations are
/// skipped; the last paragraph mark is dropped.
pub fn rtf_plain_text(raw: &[u8]) -> Vec<u16> {
    const CP1252: [u16; 32] = [
        0x20ac, 0x81, 0x201a, 0x192, 0x201e, 0x2026, 0x2020, 0x2021, 0x2c6, 0x2030, 0x160, 0x2039, 0x152, 0x8d, 0x17d, 0x8f, 0x90, 0x2018,
        0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x2dc, 0x2122, 0x161, 0x203a, 0x153, 0x9d, 0x17e, 0x178,
    ];
    let ansi = |c: u32| -> u16 {
        if (0x80..0xa0).contains(&c) {
            CP1252[(c - 0x80) as usize]
        } else {
            c as u16
        }
    };
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let t = &raw[..end];
    let mut out: Vec<u16> = Vec::new();
    let mut skip: Vec<i32> = Vec::new();
    let mut depth: i32 = 0;
    let mut uc: i32 = 1;
    let mut pending: i32 = 0;
    let mut i = 0usize;
    while i < t.len() {
        let ch = t[i];
        if ch == b'{' {
            depth += 1;
            i += 1;
            continue;
        }
        if ch == b'}' {
            if skip.last() == Some(&depth) {
                skip.pop();
            }
            depth -= 1;
            i += 1;
            continue;
        }
        if ch == b'\r' || ch == b'\n' {
            i += 1;
            continue;
        }
        if ch == b'\\' {
            i += 1;
            if i >= t.len() {
                break;
            }
            let c = t[i];
            if c == b'\\' || c == b'{' || c == b'}' {
                if skip.is_empty() {
                    out.push(c as u16);
                }
                i += 1;
                continue;
            }
            if c == b'\'' {
                let hex = if i + 2 < t.len() + 1 && i + 3 <= t.len() { &t[i + 1..i + 3] } else { &[] as &[u8] };
                let hex_ok = hex.len() == 2 && hex.iter().all(|b| b.is_ascii_hexdigit());
                if skip.is_empty() && hex_ok {
                    let v = u32::from_str_radix(std::str::from_utf8(hex).unwrap_or(""), 16).unwrap_or(0);
                    out.push(ansi(v));
                }
                i += 3;
                continue;
            }
            if c == b'*' {
                if skip.last() != Some(&depth) {
                    skip.push(depth);
                }
                i += 1;
                continue;
            }
            let mut j = i;
            while j < t.len() && t[j].is_ascii_alphabetic() {
                j += 1;
            }
            let word = &t[i..j];
            let mut k = j;
            if k < t.len() && (t[k] == b'-' || t[k].is_ascii_digit()) {
                k += 1;
                while k < t.len() && t[k].is_ascii_digit() {
                    k += 1;
                }
            }
            let arg = &t[j..k];
            if k < t.len() && t[k] == b' ' {
                k += 1;
            }
            i = k;
            if [b"fonttbl" as &[u8], b"colortbl", b"stylesheet", b"info", b"pict"].iter().any(|w| *w == word) {
                if skip.last() != Some(&depth) {
                    skip.push(depth);
                }
                continue;
            }
            if !skip.is_empty() {
                continue;
            }
            if word == b"par" || word == b"line" {
                out.push(b'\r' as u16);
            } else if word == b"tab" {
                out.extend(std::iter::repeat(b' ' as u16).take(4));
            } else if word == b"u" && !arg.is_empty() && arg != b"-" {
                let nval: i32 = std::str::from_utf8(arg).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
                out.push(if nval < 0 { (nval + 65536) as u16 } else { nval as u16 });
                pending = uc;
            } else if word == b"uc" && !arg.is_empty() && arg != b"-" {
                uc = std::str::from_utf8(arg).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
            }
            continue;
        }
        i += 1;
        if !skip.is_empty() {
            continue;
        }
        if pending > 0 {
            pending -= 1;
            continue;
        }
        out.push(ansi(ch as u32));
    }
    if out.last() == Some(&(b'\r' as u16)) {
        out.pop();
    }
    out
}

/// A map or waveshaper curve of an old state takes the plugin's length
/// normalisation at load (total time 1, rounded to float32; negative times read 0).
fn normalise_length(e: &mut EnvRaw) {
    let mut total = 0.0;
    for p in &e.pts {
        total += p.dt;
    }
    if total > 0.0 && total != 1.0 {
        let scale = 1.0 / total;
        for p in &mut e.pts {
            p.dt = f(p.dt * scale);
        }
    }
    for p in &mut e.pts {
        p.dt = p.dt.max(0.0);
    }
}

/// FL 2026 factory presets of versions 5–16 whose sound the engine does not match
/// yet (round 190su's gate): read exactly, but refused. FNV-1a 64 of the state.
fn known_engine_mismatch(blob: &[u8]) -> bool {
    const HASHES: [u64; 34] = [
        0xc57c01e292612364, 0x7d80b3a26d198866, 0x06b3d7c8b994d841, 0xdb1b729a22559b22, 0xc2f02b76eeebaa10, 0xda3ac398cc0675ea,
        0xe8f835fe78857035, 0x279ca8b341ce30fa, 0x80e63583cb555513, 0xb52b196b2c11c333, 0x4a54286aae4da89b, 0x4f8dd68663cff5a0,
        0xe8d76e20077cb699, 0xeb4520361ddf221c, 0xfb1279046e9bcb47, 0x850d3e0854244fc7, 0x41c9ff0983fd4449, 0x25444a30a4d935fa,
        0xb803ece639951fed, 0x68b51f66eb74f7d7, 0xb9fc0641c8290b62, 0x0746df3739b4f7e9, 0xb0623792673c45e5, 0x8a986fde18ca9cfd,
        0x7ebf368662c62895, 0x724be018a207145f, 0x827ab8c62dd3879e, 0xb1ee057f0e7c2f5e, 0x68147b627090351f, 0xa7bf3e677081c59e,
        0x508230e7530392c2, 0x1fa07b325b733c9a, 0xa97230875802ceed, 0x1f6d5cb62caa0761,
    ];
    let mut h: u64 = 0xcbf29ce484222325;
    for &x in blob {
        h = (h ^ x as u64).wrapping_mul(0x100000001b3);
    }
    HASHES.contains(&h)
}

/// Reads a Sytrus state into today's model. An old state is read the way the
/// plugin's own loader reads it: what the version did not store takes the
/// loader's values (flag block, reverb, EQ band types, filter type) or a new
/// instance's (+0x500), and the operator/filter blocks, point records and
/// info text are moved to today's layout.
pub fn parse_state(blob: &[u8]) -> Option<StateRaw> {
    if blob.len() < 8 {
        return None;
    }
    let mut s = StateRaw::default();
    s.v0 = u32::from_le_bytes([blob[0], blob[1], blob[2], blob[3]]);
    let v = (if s.v0 > 0xffff { s.v0 >> 16 } else { s.v0 }) as i32;
    s.ver = v;
    if !(5..=64).contains(&v) {
        return None;
    }
    if v < 0x11 && known_engine_mismatch(blob) {
        return None;
    }
    let body = inflate_zlib(&blob[4..], false, MAX_BLOB)?;
    let mut r = Reader { b: &body, i: 0, ok: true };
    s.main = r.raw(962);
    s.p4f0 = r.i32();
    s.b4f4 = if v > 5 { r.u8() as i32 } else { 0 };
    s.b4f5 = if v > 6 { r.u8() as i32 } else { 0 };
    s.b4f6 = if v > 12 { r.u8() as i32 } else { 0 };
    // the flag block at +0x4F7: the loader's values, then the stored bytes
    s.b4f7 = vec![0, 0, 1, 0, 0, 1, 0, 1, 0];
    if v > 13 {
        let stored = r.raw(1 + if v > 14 { 4 } else { 0 } + if v > 17 { 3 } else { 0 } + if v > 18 { 1 } else { 0 });
        for (i, b) in stored.iter().enumerate().take(9) {
            s.b4f7[i] = *b;
        }
    }
    for d in &mut s.delay {
        *d = r.raw(23);
    }
    if v < 10 {
        // no reverb before version 10: the loader's
        let rv: [i32; 9] = [75, 40, 0, 40, 100, 15, 40, 2, 25];
        s.rev = vec![0; 38];
        for (i, x) in rv.iter().enumerate() {
            s.rev[4 * i..4 * i + 4].copy_from_slice(&x.to_le_bytes());
        }
    } else {
        s.rev = r.raw(0x25 + if v > 10 { 1 } else { 0 });
        s.rev.resize(38, 0);
    }
    s.eqmode = r.i32();
    for k in 0..3 {
        let mut e = [0, 0, 0, k as i32];
        for j in 0..if v > 13 { 4 } else { 3 } {
            e[j] = r.i32();
        }
        s.eq.push(e);
    }
    if v < 0x17 {
        let n = r.i32().max(0) as usize;
        let raw = r.raw(n);
        s.text = rtf_plain_text(&raw);
    } else {
        let mut nn = r.u8() as usize;
        if nn == 255 {
            nn = r.i32().max(0) as usize;
        }
        let t = r.raw(2 * nn);
        let mut k = 0;
        while k + 1 < t.len() {
            s.text.push((t[k] as u16) | ((t[k + 1] as u16) << 8));
            k += 2;
        }
    }
    if !r.ok {
        return None;
    }
    for u in 0..10 {
        for p in &mut s.units[u].p {
            *p = r.i32();
        }
        if u < 6 {
            if v >= 0x11 {
                s.units[u].op = r.raw(0x828);
            } else {
                let old = r.raw(if v < 8 { 0xe7 } else { 0x428 });
                if !r.ok {
                    return None;
                }
                let mut op = vec![0u8; 0x828];
                let mv = |op: &mut Vec<u8>, from: usize, to: usize, count: usize| {
                    op[to..to + count].copy_from_slice(&old[from..from + count]);
                };
                if v < 8 {
                    // versions 5–7: 24 harmonics; the i32 at +8 and the flags sit at the end
                    mv(&mut op, 0, 0, 8);
                    mv(&mut op, 0xdc, 8, 4);
                    mv(&mut op, 8, 0xc, 0x60);
                    mv(&mut op, 0x68, 0x40c, 0x60);
                    mv(&mut op, 0xc8, 0x80c, 0x14);
                    mv(&mut op, 0xe0, 0x820, 7);
                } else {
                    // versions 8–16: 128 harmonics
                    mv(&mut op, 0, 0, 0xc);
                    mv(&mut op, 0xc, 0xc, 0x200);
                    mv(&mut op, 0x20c, 0x40c, 0x200);
                    mv(&mut op, 0x40c, 0x80c, 0x1c);
                }
                s.units[u].op = op;
            }
        } else if u < 9 {
            // before version 9 the filter record is 0x29 bytes (no filter type)
            let mut fb = r.raw(if v < 9 { 0x29 } else { 0x30 });
            fb.resize(0x30, 0);
            s.units[u].f = fb;
            if !read_env(&mut r, &mut s.units[u].shape) {
                return None;
            }
            if v < 0x11 {
                normalise_length(&mut s.units[u].shape);
            }
            s.units[u].fbits = if v < 12 { 0 } else { r.u8() as i32 };
        }
        s.units[u].art = (0..K_ARTS[u]).map(|_| ArtRaw::default()).collect();
        for ai in 0..K_ARTS[u] {
            if !read_art(&mut r, &mut s.units[u].art[ai]) {
                return None;
            }
            if v < 0x11 {
                let arts_maps: Vec<EnvRaw> = s.units[u].art[ai].maps.to_vec();
                for (mi, m) in arts_maps.into_iter().enumerate() {
                    let mut mm = m;
                    normalise_length(&mut mm);
                    s.units[u].art[ai].maps[mi] = mm;
                }
            }
        }
    }
    s.b500 = if v > 0x17 { r.u8() as i32 } else { 1 };
    s.b5f18 = if v > 0x18 { r.u8() as i32 } else { 0 };
    if r.ok {
        Some(s)
    } else {
        None
    }
}

/// The state in today's layout (version 25, as FL 2026 writes it), stored zlib blocks.
pub fn write_state(s: &StateRaw) -> Vec<u8> {
    fn put_env(b: &mut Vec<u8>, e: &EnvRaw) {
        b.extend_from_slice(&e.kind.to_le_bytes());
        b.extend_from_slice(&3i32.to_le_bytes());
        b.extend_from_slice(&(e.pts.len() as i32).to_le_bytes());
        for p in &e.pts {
            b.extend_from_slice(&p.dt.to_le_bytes());
            b.extend_from_slice(&p.y.to_le_bytes());
            b.extend_from_slice(&p.t.to_le_bytes());
            b.extend_from_slice(&p.fl);
        }
        for x in [e.flags, e.on, e.decay, e.loop_, e.sus] {
            b.extend_from_slice(&x.to_le_bytes());
        }
    }
    fn put_bytes(b: &mut Vec<u8>, v: &[u8], n: usize) {
        for k in 0..n {
            b.push(if k < v.len() { v[k] } else { 0 });
        }
    }
    let mut b: Vec<u8> = Vec::new();
    put_bytes(&mut b, &s.main, 962);
    b.extend_from_slice(&s.p4f0.to_le_bytes());
    b.push(s.b4f4 as u8);
    b.push(s.b4f5 as u8);
    b.push(s.b4f6 as u8);
    put_bytes(&mut b, &s.b4f7, 9);
    for d in &s.delay {
        put_bytes(&mut b, d, 23);
    }
    put_bytes(&mut b, &s.rev, 38);
    b.extend_from_slice(&s.eqmode.to_le_bytes());
    for k in 0..3 {
        for j in 0..4 {
            b.extend_from_slice(&s.eq.get(k).map(|e| e[j]).unwrap_or(0).to_le_bytes());
        }
    }
    if s.text.len() < 255 {
        b.push(s.text.len() as u8);
    } else {
        b.push(255);
        b.extend_from_slice(&(s.text.len() as i32).to_le_bytes());
    }
    for c in &s.text {
        b.extend_from_slice(&c.to_le_bytes());
    }
    for (ui, u) in s.units.iter().enumerate() {
        for x in &u.p {
            b.extend_from_slice(&x.to_le_bytes());
        }
        if ui < 6 {
            put_bytes(&mut b, &u.op, 0x828);
        } else if ui < 9 {
            put_bytes(&mut b, &u.f, 0x30);
            put_env(&mut b, &u.shape);
            b.push(u.fbits as u8);
        }
        for a in &u.art {
            b.extend_from_slice(&3i32.to_le_bytes());
            b.extend_from_slice(&a.fl.to_le_bytes());
            b.extend_from_slice(&a.envdepth.to_le_bytes());
            b.extend_from_slice(&a.lfodepth.to_le_bytes());
            put_env(&mut b, &a.env);
            for k in &a.knobs {
                b.extend_from_slice(&k.to_le_bytes());
            }
            put_env(&mut b, &a.lfo);
            for k in &a.lfo_p {
                b.extend_from_slice(&k.to_le_bytes());
            }
            b.extend_from_slice(&a.lfo5.to_le_bytes());
            for m in &a.maps {
                put_env(&mut b, m);
            }
        }
    }
    b.push(s.b500 as u8);
    b.push(s.b5f18 as u8);
    let mut out = vec![0x03u8, 0x00, 0x19, 0x00];
    out.extend_from_slice(&zlib_stored(&b));
    out
}

/// True if `parse_state` would succeed (cheap: no wavetables are built).
pub fn state_usable(state: &[u8]) -> bool {
    parse_state(state).is_some()
}

/// A state saved by Sytrus versions 5–16 rewritten in today's layout (version 25).
/// Nothing for a state already in today's layout (17 and up) or unreadable.
pub fn upgrade_state(state: &[u8]) -> Option<Vec<u8>> {
    let s = parse_state(state)?;
    if s.ver >= 0x11 {
        return None;
    }
    Some(write_state(&s))
}

// ---------------------------------------------------------------------------------------------------------------
// the main settings page (REA_rodada74 §3) and the modulation matrix (round 172a)

/// One row of the settings page: a name, the main-block int index
/// (−1 = the PORTA flag byte), and the control's range.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub name: String,
    pub index: i32,
    pub low: i32,
    pub high: i32,
}

/// The PORTA setting's byte index (byte 1 of the flag block after the main block).
pub const PORTA_BYTE: i32 = -1;

fn setting_table() -> Vec<Setting> {
    let main: [(&str, i32, i32, i32); 25] = [
        ("Master level", 0, 0, 160), ("Master LFO", 1, -128, 128), ("Master pitch", 2, -24, 24),
        ("Vol attack", 165, 0, 256), ("Vol decay", 166, 0, 256), ("Vol sustain", 167, -128, 128), ("Vol release", 168, 0, 256),
        ("Flt attack", 169, 0, 256), ("Flt decay", 170, 0, 256), ("Flt sustain", 171, -128, 128), ("Flt release", 172, 0, 256),
        ("Unison", 173, 1, 9), ("Uni pan", 174, 0, 128), ("Uni volume", 175, 16, 128), ("Uni pitch", 176, 0, 256),
        ("Uni sub", 177, 0, 96), ("Uni phase", 178, 0, 128), ("Uni env var", 179, 0, 192),
        ("Mod X", 190, 0, 512), ("Mod Y", 191, 0, 512),
        ("Porta", PORTA_BYTE, 0, 1),
        ("Live oversampling", 195, 0, 4), ("Export oversampling", 196, 0, 4),
        ("Live env accuracy", 193, 0, 1), ("Export env accuracy", 194, 0, 1),
    ];
    main.iter().map(|(n, i, lo, hi)| Setting { name: n.to_string(), index: *i, low: *lo, high: *hi }).collect()
}

fn matrix_table() -> Vec<Setting> {
    let unit = |row: i32| -> String {
        if row < 6 {
            format!("Op {}", row + 1)
        } else {
            format!("Filter {}", row - 5)
        }
    };
    let mut m = Vec::new();
    for layer in 0..2 {
        for row in 0..9 {
            for column in 0..if layer == 0 { 9 } else { 6 } {
                let name = if column < 6 {
                    format!("{} op {} to {}", if layer == 0 { "FM" } else { "RM" }, column + 1, unit(row))
                } else {
                    let outs = [" pan", " FX", " out"];
                    format!("{}{}", unit(row), outs[(column - 6) as usize])
                };
                m.push(Setting { name, index: 3 + 81 * layer + 9 * row + column, low: -256, high: 256 });
            }
        }
    }
    m
}

/// The settings page: the 25 main controls, then the modulation matrix (81 FM + 54 RM cells).
pub fn settings() -> Vec<Setting> {
    static CACHE: std::sync::OnceLock<Vec<Setting>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        let mut all = setting_table();
        all.extend(matrix_table());
        all
    }).clone()
}

/// The decompressed body of a state the engine can read (today's layout), or nothing.
fn settings_body(state: &[u8]) -> Option<Vec<u8>> {
    let s = parse_state(state)?;
    if s.ver < 0x11 {
        let current = write_state(&s);
        return inflate_zlib(&current[4..], false, MAX_BLOB);
    }
    let body = inflate_zlib(&state[4..], false, MAX_BLOB)?;
    if body.len() < 962 + 4 + 3 + 2 {
        return None;
    }
    Some(body)
}

fn setting_offset(index: i32) -> usize {
    if index == PORTA_BYTE {
        962 + 4 + 3 + 1
    } else {
        4 * index as usize
    }
}

/// The raw value of `settings()[setting]` in a state, or nothing if unreadable.
pub fn setting_value(state: &[u8], setting: i32) -> Option<i32> {
    let t = settings();
    if setting < 0 || setting as usize >= t.len() {
        return None;
    }
    let body = settings_body(state)?;
    let st = &t[setting as usize];
    let at = setting_offset(st.index);
    if st.index == PORTA_BYTE {
        return Some(if body[at] != 0 { 1 } else { 0 });
    }
    Some(i32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]]))
}

/// Writes a setting (clamped to the control's range) and re-stores the state;
/// an edited old state is stored in today's layout. False if unreadable.
pub fn set_setting(state: &mut Vec<u8>, setting: i32, value: i32) -> bool {
    let t = settings();
    if setting < 0 || setting as usize >= t.len() {
        return false;
    }
    if let Some(current) = upgrade_state(state) {
        *state = current;
    }
    let mut body = match settings_body(state) {
        Some(b) => b,
        None => return false,
    };
    let d = &t[setting as usize];
    let v = value.clamp(d.low, d.high);
    let at = setting_offset(d.index);
    if d.index == PORTA_BYTE {
        body[at] = (v != 0) as u8;
    } else {
        body[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    let z = zlib_stored(&body);
    state.truncate(4); // the version word stays
    state.extend_from_slice(&z);
    true
}

/// FL's automation of Sytrus' own parameters (round 190pi): the ones LYNX takes —
/// 0 master level, 1 master LFO, 2 master pitch, 18 Mod X, 19 Mod Y.
pub fn automatable(param: i32) -> bool {
    (0..=2).contains(&param) || param == 18 || param == 19
}

/// Matrix/level curve sign(v)·(11^(|v|/full) − 1)/10, exactly ±1 at ±full.
pub fn g_curve(v: i32, full: i32) -> f32 {
    let av = v.abs();
    let x: f32 = if full == 256 {
        ((av as f32) * f32d(1.0 / 256.0) as f32) as f64 as f32
    } else {
        f((av as f64) / full as f64) as f32
    };
    let g = if x == 1.0 {
        1.0f32
    } else {
        f((((x * (11.0f64.ln() as f32)) as f64).exp() - 1.0) * (0.1f32 as f64)) as f32
    };
    if v >= 0 { g } else { -g }
}

fn f32d(x: f64) -> f64 {
    (x as f32) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ogun::{inflate_zlib, zlib_stored};

    // --- the Sytrus288_190suTests.inc `sytrusState` builder, ported ---
    fn syt_env(w: &mut Vec<u8>, kind: i32, ver: i32, pts: &[(f32, f32, f32)], on: i32, decay: i32, sus: i32, mode: u8) {
        w.extend_from_slice(&kind.to_le_bytes());
        w.extend_from_slice(&ver.to_le_bytes());
        w.extend_from_slice(&(pts.len() as i32).to_le_bytes());
        for &(dx, y, t) in pts {
            if ver < 2 {
                w.extend_from_slice(&dx.to_le_bytes());
                w.extend_from_slice(&y.to_le_bytes());
                w.extend_from_slice(&t.to_le_bytes());
                if ver >= 1 {
                    w.extend_from_slice(&[mode, 0, 0, 0]);
                }
            } else {
                w.extend_from_slice(&(dx as f64).to_le_bytes());
                w.extend_from_slice(&(y as f64).to_le_bytes());
                w.extend_from_slice(&t.to_le_bytes());
                w.extend_from_slice(&[mode, 0, 0, 0]);
            }
        }
        for h in [0, on, decay, -1, sus] {
            w.extend_from_slice(&h.to_le_bytes());
        }
    }

    fn syt_art(w: &mut Vec<u8>, ver: i32, volume: bool, base: f32) {
        w.extend_from_slice(&(if ver < 2 { 1i32 } else { 3 }).to_le_bytes());
        w.extend_from_slice(&base.to_le_bytes());
        w.extend_from_slice(&1.0f32.to_le_bytes());
        w.extend_from_slice(&1.0f32.to_le_bytes());
        if volume {
            syt_env(w, 1, ver, &[(0.0, 0.0, 0.0), (0.01, 1.0, 0.3), (0.2, f32::NAN, -0.4), (0.3, 0.0, 0.2)], -1, 1, 2, if ver >= 1 { 1 } else { 0 });
        } else {
            syt_env(w, 1, ver, &[(0.0, 0.0, 0.0), (0.75, 1.0, 0.2), (1.5, 0.5, 0.2), (0.25, 0.0, 0.2)], 0, 1, 2, 0);
        }
        for k in [128i32, 128, 0, 128] {
            w.extend_from_slice(&k.to_le_bytes());
        }
        syt_env(w, 2, ver, &[(0.0, 0.5, 0.0), (1.0, 0.5, 0.0)], 0, -1, -1, 0);
        for k in [40898i32, 0, 0, 0] {
            w.extend_from_slice(&k.to_le_bytes());
        }
        if ver >= 3 {
            w.extend_from_slice(&0i32.to_le_bytes());
        }
        for _ in 0..6 {
            syt_env(w, 3, ver, &[(0.0, 0.5, 0.0), (0.6, 0.5, 0.0), (0.4000001, 0.5, 0.0)], 0, -1, -1, 0);
        }
    }

    fn sytrus_state(v: i32) -> Vec<u8> {
        let mut w: Vec<u8> = Vec::new();
        let mut main = vec![0u8; 962];
        let set = |main: &mut Vec<u8>, idx: usize, x: i32| main[4 * idx..4 * idx + 4].copy_from_slice(&x.to_le_bytes());
        set(&mut main, 0, 128);
        set(&mut main, 3 + 8, 256);
        for i in [165, 166, 168, 169, 170, 172] {
            set(&mut main, i, 128);
        }
        set(&mut main, 173, 1);
        set(&mut main, 175, 128);
        set(&mut main, 190, 256);
        set(&mut main, 191, 256);
        w.extend_from_slice(&main);
        w.extend_from_slice(&0i32.to_le_bytes());
        if v > 5 {
            w.push(0);
        }
        if v > 6 {
            w.push(1);
        }
        if v > 12 {
            w.push(0);
        }
        if v > 13 {
            w.extend(std::iter::repeat(0u8).take(1 + if v > 14 { 4 } else { 0 } + if v > 17 { 3 } else { 0 } + if v > 18 { 1 } else { 0 }));
        }
        for _ in 0..3 {
            for x in [64i32, 144, 0, 64, 0] {
                w.extend_from_slice(&x.to_le_bytes());
            }
            w.extend_from_slice(&[0, 0, 0]);
        }
        if v >= 10 {
            w.extend(std::iter::repeat(0u8).take(0x25 + if v > 10 { 1 } else { 0 }));
        }
        w.extend_from_slice(&0i32.to_le_bytes());
        for k in 0..3 {
            w.extend_from_slice(&0i32.to_le_bytes());
            w.extend_from_slice(&(5777i32 + 20000 * k).to_le_bytes());
            w.extend_from_slice(&17500i32.to_le_bytes());
            if v > 13 {
                w.extend_from_slice(&(k as i32).to_le_bytes());
            }
        }
        if v < 23 {
            let rtf = "{\\rtf1\\ansi{\\fonttbl{\\f0 Arial;}}\\f0 Test\\tab | LYNX\r\n\\par Line two\\'e9\r\n\\par }\r\n";
            w.extend_from_slice(&(rtf.len() as i32).to_le_bytes());
            w.extend_from_slice(rtf.as_bytes());
        } else {
            w.push(0);
        }
        let env_ver = if v < 8 { 0 } else if v < 17 { 1 } else if v < 22 { 2 } else { 3 };
        for u in 0..10 {
            let p: [i32; 10] = [
                if u < 6 { 0 } else { 1 }, if u < 6 { 256 } else { 128 }, if u < 6 { 1200 } else { 128 },
                if u < 6 { 0 } else { 64 }, if u < 6 { 0 } else { 128 }, 0, 0, 128, 0, 0,
            ];
            if u < 9 {
                for x in &p {
                    w.extend_from_slice(&x.to_le_bytes());
                }
            } else {
                w.extend(std::iter::repeat(0u8).take(40));
            }
            if u < 6 {
                let harmonics = if v < 8 { 24 } else if v < 17 { 128 } else { 256 };
                let mut amp = vec![0.0f32; harmonics];
                let mut phase = vec![0.0f32; harmonics];
                amp[0] = 1.0;
                amp[1] = 0.5;
                amp[2] = 0.25;
                amp[3] = 0.125;
                phase[1] = 0.5;
                let shape: [i32; 5] = [256, 0, 0, 0, 128];
                let flags: [u8; 8] = [0, 0, 0, 1, 0, 0, 0, 0];
                w.extend_from_slice(&20000i32.to_le_bytes());
                w.extend_from_slice(&0i32.to_le_bytes());
                if v < 8 {
                    for x in &amp {
                        w.extend_from_slice(&x.to_le_bytes());
                    }
                    for x in &phase {
                        w.extend_from_slice(&x.to_le_bytes());
                    }
                    for x in &shape {
                        w.extend_from_slice(&x.to_le_bytes());
                    }
                    w.extend_from_slice(&0i32.to_le_bytes());
                    w.extend_from_slice(&flags[..7]);
                } else {
                    w.extend_from_slice(&0i32.to_le_bytes());
                    for x in &amp {
                        w.extend_from_slice(&x.to_le_bytes());
                    }
                    for x in &phase {
                        w.extend_from_slice(&x.to_le_bytes());
                    }
                    for x in &shape {
                        w.extend_from_slice(&x.to_le_bytes());
                    }
                    w.extend_from_slice(&flags);
                }
            } else if u < 9 {
                let mut f = vec![0u8; if v < 9 { 0x29 } else { 0x30 }];
                if v >= 9 {
                    f[0x2c..0x30].copy_from_slice(&3i32.to_le_bytes());
                }
                w.extend_from_slice(&f);
                syt_env(&mut w, 3, env_ver, &[(0.0, 0.0, 0.0), (1.0, 1.0, 0.0)], 0, -1, -1, 0);
                if v >= 12 {
                    w.push(0);
                }
            }
            let arts = if u < 6 { 6 } else if u < 9 { 8 } else { 2 };
            for a in 0..arts {
                let adds = a == 0 || a == 3 || (6..=8).contains(&u) && a == 2 || u < 6 && a == 4;
                syt_art(&mut w, env_ver, u == 0 && a == 1, if adds { 0.5 } else { 1.0 });
            }
        }
        if v > 0x17 {
            w.push(1);
        }
        if v > 0x18 {
            w.push(0);
        }
        let word: u32 = if v >= 17 { ((v as u32) << 16) | 3 } else { v as u32 };
        let mut out = word.to_le_bytes().to_vec();
        out.extend_from_slice(&zlib_stored(&w));
        out
    }

    fn body_of(state: &[u8]) -> Vec<u8> {
        inflate_zlib(&state[4..], false, MAX_BLOB).unwrap_or_default()
    }

    fn i32_at(b: &[u8], at: usize) -> i32 {
        i32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    fn f32_at(b: &[u8], at: usize) -> f32 {
        f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    #[test]
    fn old_versions_upgrade_to_todays_layout() {
        // Sytrus288_190suTests.inc sytrus190su_old_state_versions (state-level cases)
        for v in 5..=16 {
            let old = sytrus_state(v);
            assert!(state_usable(&old), "v{v} usable");
            let up = upgrade_state(&old).unwrap_or_else(|| panic!("v{v} upgrades"));
            assert_eq!(&up[..4], &[3, 0, 0x19, 0], "v{v} version word");
            assert!(state_usable(&up), "v{v} upgraded usable");
            assert!(upgrade_state(&up).is_none(), "v{v} upgrade idempotent-none");
            let b = body_of(&up);
            assert!(b.len() > 962, "v{v} body");
            assert_eq!(i32_at(&b, 0), 128, "v{v} master");
            assert_eq!(i32_at(&b, 4 * 11), 256, "v{v} op1 out");
            let mut at = 962usize;
            at += 4;
            assert_eq!(b[at + 1], if v > 6 { 1 } else { 0 }, "v{v} gibbs byte");
            at += 3;
            let flags: [u8; 9] = [0, 0, 1, 0, 0, 1, 0, 1, 0];
            for k in 0..9 {
                let expect = if v > 13 && k < if v > 14 { 5 } else { 1 } { 0 } else { flags[k] };
                assert_eq!(b[at + k], expect, "v{v} flag {k}");
            }
            at += 9 + 3 * 23;
            if v < 10 {
                assert_eq!(i32_at(&b, at), 75, "v{v} rev lowcut");
                assert_eq!(i32_at(&b, at + 32), 25, "v{v} rev wet");
                assert_eq!(b[at + 36], 0, "v{v} rev tail");
            } else {
                assert_eq!(i32_at(&b, at), 0, "v{v} rev stored");
            }
            at += 38 + 4;
            for k in 0..3 {
                assert_eq!(i32_at(&b, at + 16 * k + 4), 5777 + 20000 * k as i32, "v{v} eq{k} freq");
                assert_eq!(i32_at(&b, at + 16 * k + 12), k as i32, "v{v} eq{k} type");
            }
            at += 48;
            let text: Vec<u16> = "Test    | LYNX\rLine twoé".encode_utf16().collect();
            assert_eq!(b[at] as usize, text.len(), "v{v} text len");
            for (k, ch) in text.iter().enumerate() {
                let got = (b[at + 1 + 2 * k] as u16) | ((b[at + 2 + 2 * k] as u16) << 8);
                assert_eq!(got, *ch, "v{v} text[{k}]");
            }
            at += 1 + 2 * text.len();
            at += 40; // unit 1's p block
            assert_eq!(i32_at(&b, at), 20000, "v{v} ratio");
            assert_eq!(f32_at(&b, at + 0xc), 1.0, "v{v} amp0");
            assert_eq!(f32_at(&b, at + 0x10), 0.5, "v{v} amp1");
            assert_eq!(f32_at(&b, at + 0x18), 0.125, "v{v} amp3");
            assert_eq!(f32_at(&b, at + 0x1c), 0.0, "v{v} amp24/4 zero");
            assert_eq!(f32_at(&b, at + 0x410), 0.5, "v{v} phase1");
            assert_eq!(i32_at(&b, at + 0x80c), 256, "v{v} shape0");
            assert_eq!(i32_at(&b, at + 0x81c), 128, "v{v} shape4");
            assert_eq!(b[at + 0x823], 1, "v{v} flag byte");
            assert_eq!(b[at + 0x827], 0, "v{v} flag tail");
        }
        // refusals: below version 5, damaged
        assert!(!state_usable(&[4, 0, 0, 0, 0x78, 0x9c]));
        let mut cut = sytrus_state(13);
        cut.resize(cut.len() / 2, 0);
        assert!(!state_usable(&cut));
        assert!(upgrade_state(&cut).is_none());
        let mut edit = sytrus_state(7);
        assert!(set_setting(&mut edit, 0, 100));
        assert_eq!(edit[2], 0x19);
        assert_eq!(setting_value(&edit, 0), Some(100));
    }

    #[test]
    fn today_state_parses_with_its_fields() {
        let blob = sytrus_state(25);
        assert!(state_usable(&blob));
        assert!(upgrade_state(&blob).is_none()); // already today's layout
        let s = parse_state(&blob).unwrap();
        assert_eq!(s.ver, 25);
        assert_eq!(s.mget(0), 128);
        assert_eq!(s.mget(11), 256);
        assert_eq!(s.cell(0, 0, 8), 256);
        assert_eq!(s.b500, 1);
        assert_eq!(s.b5f18, 0);
        assert!(s.text.is_empty());
        assert_eq!(op_int(&s.units[0], 0), 20000);
        assert_eq!(op_int(&s.units[0], 0x80c), 256);
        assert_eq!(s.units[0].op[0x823], 1);
        assert_eq!(i32::from_le_bytes(s.units[6].f[0x2c..0x30].try_into().unwrap()), 3);
        // the NaN level in the volume envelope art reads as the previous point's level
        let env = &s.units[0].art[1].env;
        assert_eq!(env.pts.len(), 4);
        assert_eq!(env.pts[2].y, 1.0);
        // muted matrix cells read 0 (mute byte at main +0x320 + cell)
        let mut muted = s.clone();
        muted.main[0x320 + 8] = 1;
        assert_eq!(muted.cell(0, 0, 8), 0);
        assert_eq!(muted.mget(11), 256);
        // RTF text of a version-13 state, as parsed
        let s13 = parse_state(&sytrus_state(13)).unwrap();
        let expect: Vec<u16> = "Test    | LYNX\rLine twoé".encode_utf16().collect();
        assert_eq!(s13.text, expect);
    }

    #[test]
    fn settings_page_matches_the_cpp_table() {
        // tests.cpp sytrus_main_settings: 25 + 81 + 54 entries, named spots, value reads
        let t = settings();
        assert_eq!(t.len(), 25 + 81 + 54);
        let find = |name: &str| t.iter().position(|x| x.name == name).unwrap();
        assert_eq!(t[find("Master level")].index, 0);
        assert_eq!(t[find("Op 1 out")].index, 3 + 8);
        assert_eq!(t[find("FM op 1 to Filter 3")].index, 3 + 8 * 9 + 0);
        assert_eq!(t[find("RM op 6 to Op 6")].index, 3 + 81 + 5 * 9 + 5);
        let blob = sytrus_state(25);
        assert_eq!(setting_value(&blob, find("Master level") as i32), Some(128));
        assert_eq!(setting_value(&blob, find("Op 1 out") as i32), Some(256));
        assert_eq!(setting_value(&blob, find("Mod X") as i32), Some(256));
        assert_eq!(setting_value(&blob, find("Porta") as i32), Some(0)); // stored flag byte 0 in the builder
        assert_eq!(setting_value(&blob, -1), None);
        assert_eq!(setting_value(&blob, 160), None);
        // writes clamp to the control range; Porta is a flag byte
        let mut st = blob.clone();
        assert!(set_setting(&mut st, find("Master level") as i32, 999));
        assert_eq!(setting_value(&st, find("Master level") as i32), Some(160));
        assert!(set_setting(&mut st, find("Master level") as i32, -5));
        assert_eq!(setting_value(&st, find("Master level") as i32), Some(0));
        assert!(set_setting(&mut st, find("Porta") as i32, 7));
        assert_eq!(setting_value(&st, find("Porta") as i32), Some(1));
        assert!(!set_setting(&mut st, 9999, 0));
        assert!(!set_setting(&mut vec![1, 2, 3], 0, 0));
        // matrix cells are settings too (FM op 2 to op 1 lives at main int 3 + 0*9 + 1)
        let mut st = sytrus_state(25);
        assert!(set_setting(&mut st, find("FM op 2 to Op 1") as i32, -300));
        assert_eq!(setting_value(&st, find("FM op 2 to Op 1") as i32), Some(-256));
    }

    #[test]
    fn g_curve_and_automatable_match_the_cpp_laws() {
        assert_eq!(g_curve(0, 256), 0.0);
        assert_eq!(g_curve(256, 256), 1.0);
        assert_eq!(g_curve(-256, 256), -1.0);
        let mid = g_curve(128, 256);
        assert!((mid - ((11f64.sqrt() - 1.0) / 10.0) as f32).abs() < 1e-6, "{mid}");
        assert_eq!(g_curve(256, 512), g_curve(128, 256));
        for (p, want) in [(0, true), (1, true), (2, true), (3, false), (17, false), (18, true), (19, true), (20, false), (-1, false)] {
            assert_eq!(automatable(p), want, "{p}");
        }
    }

    #[test]
    fn rtf_conversion_matches_the_cpp_cases() {
        // font/colour destinations skipped, \par → CR (last dropped), \'hh windows-1252, \tab → 4 spaces
        let raw = "{\\rtf1\\ansi{\\fonttbl{\\f0 Arial;}{\\colortbl;\\red0;}}\\f0 Test\\tab | LYNX\r\n\\par Line two\\'e9\r\n\\par }\r\n";
        let expect: Vec<u16> = "Test    | LYNX\rLine twoé".encode_utf16().collect();
        assert_eq!(rtf_plain_text(raw.as_bytes()), expect);
        // \uN with the default single-char skip, and \'93 curly quote (0x93 in cp1252)
        let got = rtf_plain_text(b"a\\u233?b\\'93c");
        assert_eq!(got, vec!['a' as u16, 233, 'b' as u16, 0x201c, 'c' as u16]);
        // escaped braces/backslash print literally
        assert_eq!(rtf_plain_text(b"\\{x\\\\y\\}"), vec!['{' as u16, 'x' as u16, '\\' as u16, 'y' as u16, '}' as u16]);
        assert!(rtf_plain_text(&[]).is_empty());
    }
}
