//! Port of the pure-logic surface of `src/core/Harmor.{h,cpp}` and
//! `src/core/HarmorControls.h` (the next engine after Harmless): the 0xD5 state
//! reader (versions 16+, plus the version 11…15 upgrade), the state-editing
//! helpers `harmorParamOffset` / `harmorCompressorType` / `harmorUpgradeState`,
//! FL's parameter numbering (`flParamSlot` / `flParamRange` / `flParamInState` /
//! `flRawOf` / `automatable`), the IPP 11-bit exp/ln models FL runs at precision
//! "Average", and the channel-window control table.
//!
//! The modulation core is in `harmor_engine`, image synthesis in
//! `harmor_image`, the resynthesis loader in `harmor_resynth`; the derived
//! `Part`/`Patch` and the sample `Engine` render are not ported yet; see
//! `PORTING.md`.

/// Integers per part in a current (version ≥ 16) state.
pub const PART_PARAM_COUNT: usize = 386;
/// Integers in the global block.
pub const GLOBAL_PARAM_COUNT: usize = 53;
/// FL parameters: 2 × 386 part parameters + 53 global ones.
pub const FL_PARAM_COUNT: i32 = 825;

/// One point of a shaping curve / envelope / LFO / map (float32 values).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Point {
    pub dx: f64,
    pub y: f64,
    pub tension: f64,
    pub mode: i32,
    pub arp: i32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CurveData {
    pub kind: i32,
    pub ver: i32,
    pub pts: Vec<Point>,
    /// flags, enabled, decay point, loop point, sustain point
    pub hdr: [i32; 5],
    pub adsr: [i32; 4],
    pub lfo: [i32; 4],
    pub lfo2: i32,
}

impl CurveData {
    fn new() -> Self {
        Self { adsr: [128, 128, 0, 128], ..Self::default() }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArtData {
    pub a: [i32; 3],
    /// envelope, LFO, 9 maps
    pub parts: [CurveData; 11],
}

impl ArtData {
    fn new() -> Self {
        Self { parts: std::array::from_fn(|_| CurveData::new()), ..Self::default() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartData {
    pub p: [i32; PART_PARAM_COUNT],
    pub order: [i32; 12],
    pub misc: [u8; 0x4b],
    pub arts: Vec<ArtData>,
    pub shp: Vec<CurveData>,
    pub param_offset: usize,
    pub tail: usize,
    /// what follows the 26 shaping curves (image object + file name)
    pub tail_bytes: Vec<u8>,
    pub present: bool,
}

impl Default for PartData {
    fn default() -> Self {
        Self {
            p: [0; PART_PARAM_COUNT],
            order: [0; 12],
            misc: [0; 0x4b],
            arts: Vec::new(),
            shp: Vec::new(),
            param_offset: 0,
            tail: 0,
            tail_bytes: Vec::new(),
            present: false,
        }
    }
}

impl PartData {
    /// Integer at byte offset `o` inside the 0x4B combo block.
    pub fn i(&self, o: usize) -> i32 {
        i32::from_le_bytes([self.misc[o], self.misc[o + 1], self.misc[o + 2], self.misc[o + 3]])
    }
    /// Float at byte offset `o` inside the combo block.
    pub fn fl(&self, o: usize) -> f32 {
        f32::from_le_bytes([self.misc[o], self.misc[o + 1], self.misc[o + 2], self.misc[o + 3]])
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StateData {
    pub version: i32,
    pub parts: [PartData; 2],
    pub has_global: bool,
    pub g: [i32; GLOBAL_PARAM_COUNT],
    /// effects-rack unit order
    pub order: [i32; 6],
    pub gmisc: [u8; 0x3d],
    pub global_offset: usize,
}

impl Default for StateData {
    fn default() -> Self {
        Self {
            version: 0,
            parts: [PartData::default(), PartData::default()],
            has_global: false,
            g: [0; GLOBAL_PARAM_COUNT],
            order: [0, 1, 2, 3, 4, 5],
            gmisc: [0; 0x3d],
            global_offset: 0,
        }
    }
}

impl StateData {
    /// Integer at byte offset `o` inside the global combo block.
    pub fn gi(&self, o: usize) -> i32 {
        i32::from_le_bytes([self.gmisc[o], self.gmisc[o + 1], self.gmisc[o + 2], self.gmisc[o + 3]])
    }
}

fn f32d(x: f64) -> f64 {
    x as f32 as f64
}

struct Reader<'a> {
    b: &'a [u8],
    n: usize,
    i: usize,
    ok: bool,
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8], n: usize, i: usize) -> Self {
        Self { b, n, i, ok: true }
    }
    fn need(&mut self, k: usize) -> bool {
        if !self.ok || self.i + k > self.n {
            self.ok = false;
        }
        self.ok
    }
    fn i32v(&mut self) -> i32 {
        if !self.need(4) {
            return 0;
        }
        let v = i32::from_le_bytes(self.b[self.i..self.i + 4].try_into().unwrap());
        self.i += 4;
        v
    }
    fn f32v(&mut self) -> f32 {
        if !self.need(4) {
            return 0.0;
        }
        let v = f32::from_le_bytes(self.b[self.i..self.i + 4].try_into().unwrap());
        self.i += 4;
        v
    }
    fn f64v(&mut self) -> f64 {
        if !self.need(8) {
            return 0.0;
        }
        let v = f64::from_le_bytes(self.b[self.i..self.i + 8].try_into().unwrap());
        self.i += 8;
        v
    }
}

fn read_curve(r: &mut Reader, c: &mut CurveData) -> bool {
    c.kind = r.i32v();
    c.ver = r.i32v();
    let n = r.i32v();
    if !r.ok || n < 0 || n >= 5000 || c.ver < 0 || c.ver > 3 {
        return false;
    }
    c.pts = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let (x, y, rest_len): (f64, f64, usize);
        if c.ver < 2 {
            x = if c.kind == 6 { r.f64v() } else { r.f32v() as f64 };
            y = r.f32v() as f64;
            rest_len = if c.ver < 1 { 4 } else { 8 };
        } else {
            x = r.f64v();
            y = r.f64v();
            rest_len = 8;
        }
        if !r.need(rest_len) {
            return false;
        }
        let rest = &r.b[r.i..r.i + rest_len];
        let t = f32::from_le_bytes(rest[0..4].try_into().unwrap());
        r.i += rest_len;
        c.pts.push(Point {
            dx: f32d(x),
            y: f32d(y),
            tension: t as f64,
            mode: if rest_len > 4 { rest[4] as i32 } else { 0 },
            arp: if rest_len > 5 { rest[5] as i32 } else { 0 },
        });
    }
    for h in &mut c.hdr {
        *h = r.i32v();
    }
    r.ok
}

fn read_art(r: &mut Reader, a: &mut ArtData) -> bool {
    r.i32v();
    for v in &mut a.a {
        *v = r.i32v();
    }
    if !read_curve(r, &mut a.parts[0]) {
        return false;
    }
    for v in &mut a.parts[0].adsr {
        *v = r.i32v();
    }
    if !read_curve(r, &mut a.parts[1]) {
        return false;
    }
    for v in &mut a.parts[1].lfo {
        *v = r.i32v();
    }
    a.parts[1].lfo2 = if a.parts[1].ver >= 3 { r.i32v() } else { 0 };
    for k in 2..11 {
        if !read_curve(r, &mut a.parts[k]) {
            return false;
        }
    }
    r.ok
}

fn version_of(d: &[u8]) -> (u32, u32) {
    let mut v = u32::from_le_bytes(d[0..4].try_into().unwrap());
    let mask = u32::from_le_bytes(d[4..8].try_into().unwrap());
    if v > 0xffff {
        v >>= 16;
    }
    (v, mask)
}

/// Old states (version 11…15) in the current layout, as the DLL re-saves them:
/// 385 part integers gain a 0 at index 376, version 11 smoothing times are
/// rescaled, articulator 33 gets its defaults, and the global text becomes an
/// empty string plus option byte 1.
fn upgrade_old_state(d: &[u8]) -> Option<Vec<u8>> {
    if d.len() < 8 {
        return None;
    }
    let (v, mask) = version_of(d);
    if v < 11 || v >= 16 || (mask & 3) == 0 || (mask & 4) == 0 {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    let put = |out: &mut Vec<u8>, x: i32| out.extend_from_slice(&x.to_le_bytes());
    let put_d = |out: &mut Vec<u8>, x: f64| out.extend_from_slice(&x.to_le_bytes());
    put(&mut out, 0x0013_0003);
    put(&mut out, mask as i32);
    let mut o = 8usize;
    for part in 0..2 {
        if (mask >> part) & 1 == 0 {
            continue;
        }
        if o + 4 > d.len() {
            return None;
        }
        let sz = u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize;
        let end = o + 4 + sz;
        if end > d.len() || sz < 4 * 385 + 0x30 + 0x4b {
            return None;
        }
        let mut p: Vec<i32> = (0..385)
            .map(|i| i32::from_le_bytes(d[o + 4 + 4 * i..o + 8 + 4 * i].try_into().unwrap()))
            .collect();
        p.insert(376, 0);
        if v < 12 {
            for slot in &mut p[343..386] {
                let x = (*slot as f32 * 0.001f32) as f64;
                let t = (x * 41.0f64.ln()).exp();
                let y = (((t - 1.0) as f32 as f64) * 37.5 * 0.0511 + 1.0).ln();
                *slot = (y * (1.0 / 2.0f64.ln()) * 111.11111111111111).round_ties_even() as i32;
            }
        }
        let size_at = out.len();
        put(&mut out, 0);
        for x in &p {
            put(&mut out, *x);
        }
        let mut r = Reader::new(d, end, o + 4 + 4 * 385);
        r.i += 0x30 + 0x4b;
        out.extend_from_slice(&d[o + 4 + 4 * 385..r.i]);
        for k in 0..43 {
            if k == 33 {
                // articulator defaults: off, amounts 1, envelope at 0.5, LFO at 0.75, flat maps at 0.5
                let mut curve = |out: &mut Vec<u8>, kind: i32, pts: &[(f64, f64)], hdr: [i32; 5]| {
                    put(out, kind);
                    put(out, 3);
                    put(out, pts.len() as i32);
                    for &(x, y) in pts {
                        put_d(out, x);
                        put_d(out, y);
                        put(out, 0);
                        put(out, 0);
                    }
                    for h in hdr {
                        put(out, h);
                    }
                };
                put(&mut out, 3);
                put(&mut out, 0);
                put(&mut out, 0x3f80_0000);
                put(&mut out, 0x3f80_0000);
                curve(&mut out, 1, &[(0.0, 0.5)], [0, 0, -1, -1, -1]);
                for a in [128, 128, 0, 128] {
                    put(&mut out, a);
                }
                curve(&mut out, 2, &[(0.0, 0.75)], [0, 0, -1, -1, -1]);
                for a in [40898, 0, 0, 0, 0] {
                    put(&mut out, a);
                }
                for _ in 0..9 {
                    curve(&mut out, 3, &[(0.0, 0.5), (1.0, 0.5)], [0, -1, -1, -1, -1]);
                }
                continue;
            }
            let from = r.i;
            let mut a = ArtData::new();
            if !read_art(&mut r, &mut a) {
                return None;
            }
            out.extend_from_slice(&d[from..r.i]);
        }
        out.extend_from_slice(&d[r.i..end]);
        let block_size = (out.len() - size_at - 4) as i32;
        out[size_at..size_at + 4].copy_from_slice(&block_size.to_le_bytes());
        o = end;
    }
    if o + 0xd4 + 0x18 + 0x3d > d.len() {
        return None;
    }
    out.extend_from_slice(&d[o..o + 0xd4 + 0x18 + 0x3d]);
    out.push(0); // the preset text (empty)
    out.push(1); // option byte
    Some(out)
}

fn parse_current(d: &[u8]) -> Option<StateData> {
    if d.len() < 8 {
        return None;
    }
    let (v, mask) = version_of(d);
    let mut s = StateData::default();
    s.version = v as i32;
    if s.version < 16 || (mask & 3) == 0 {
        return None; // the articulators and curves are stored from version 16
    }
    let mut o = 8usize;
    for part in 0..2 {
        if (mask >> part) & 1 == 0 {
            continue;
        }
        if o + 4 > d.len() {
            return None;
        }
        let sz = u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize;
        let end = o + 4 + sz;
        if end > d.len() || sz < 4 * PART_PARAM_COUNT + 0x30 + 0x4b {
            return None;
        }
        let p = &mut s.parts[part];
        p.param_offset = o + 4;
        for (i, slot) in p.p.iter_mut().enumerate() {
            *slot = i32::from_le_bytes(d[o + 4 + 4 * i..o + 8 + 4 * i].try_into().unwrap());
        }
        let mut q = o + 4 + 4 * PART_PARAM_COUNT;
        for slot in &mut p.order {
            *slot = i32::from_le_bytes(d[q..q + 4].try_into().unwrap());
            q += 4;
        }
        p.misc.copy_from_slice(&d[q..q + 0x4b]);
        q += 0x4b;
        let mut r = Reader::new(d, end, q);
        p.arts = (0..43).map(|_| ArtData::new()).collect();
        for a in &mut p.arts {
            if !read_art(&mut r, a) {
                return None;
            }
        }
        p.shp = (0..26).map(|_| CurveData::new()).collect();
        for c in &mut p.shp {
            if !read_curve(&mut r, c) {
                return None;
            }
        }
        p.tail = end - r.i;
        p.tail_bytes = d[r.i..end].to_vec();
        p.present = true;
        o = end;
    }
    if (mask & 4) != 0 && o + 0xd4 + 0x18 + 0x3d <= d.len() {
        s.has_global = true;
        s.global_offset = o;
        for (i, slot) in s.g.iter_mut().enumerate() {
            *slot = i32::from_le_bytes(d[o + 4 * i..o + 4 * i + 4].try_into().unwrap());
        }
        for (i, slot) in s.order.iter_mut().enumerate() {
            *slot = i32::from_le_bytes(d[o + 0xd4 + 4 * i..o + 0xd4 + 4 * i + 4].try_into().unwrap());
        }
        s.gmisc.copy_from_slice(&d[o + 0xd4 + 0x18..o + 0xd4 + 0x18 + 0x3d]);
    }
    if !s.has_global {
        return None;
    }
    Some(s)
}

fn parse_state(d: &[u8]) -> Option<StateData> {
    if let Some(up) = upgrade_old_state(d) {
        return parse_current(&up);
    }
    parse_current(d)
}

/// Parse a 0xD5 state (upgrading version 11…15 first, as the engine does).
pub fn parse_harmor_state(state: &[u8]) -> Option<StateData> {
    parse_state(state)
}

/// True when the exact engine can play this Harmor state.
pub fn harmor_state_usable(state: &[u8]) -> bool {
    parse_state(state).is_some()
}

/// An old state (version 11…15) in the current layout; `None` otherwise.
pub fn harmor_upgrade_state(state: &[u8]) -> Option<Vec<u8>> {
    let up = upgrade_old_state(state)?;
    parse_current(&up)?;
    Some(up)
}

/// Byte offset of a raw integer parameter inside the state (part 0/1: part
/// parameter 0…385; part −1: global 0…52, then 53…58 = the effects rack's unit
/// order), or −1 when the state doesn't hold it. Offsets are into this very
/// state: an old layout has to be upgraded first.
pub fn harmor_param_offset(state: &[u8], part: i32, index: i32) -> i32 {
    let Some(s) = parse_current(state) else { return -1 };
    if part < 0 {
        return if (0..59).contains(&index) {
            (s.global_offset + 4 * index as usize) as i32
        } else {
            -1
        };
    }
    if part > 1 || !s.parts[part as usize].present || !(0..386).contains(&index) {
        return -1;
    }
    (s.parts[part as usize].param_offset + 4 * index as usize) as i32
}

/// The rack compressor type of a state (global misc +52; 0 = off).
pub fn harmor_compressor_type(state: &[u8]) -> i32 {
    parse_state(state).map_or(0, |s| s.gi(52).max(0))
}

/// True when a present part carries a resynthesis image (the image object's
/// `resynth` flag). Mirrors C++ `harmorUsesResynthesis`.
pub fn harmor_uses_resynthesis(state: &[u8]) -> bool {
    let Some(s) = parse_state(state) else { return false };
    s.parts
        .iter()
        .any(|part| part.present && crate::harmor_image::parse_image(&part.tail_bytes).resynth)
}

// ---------------------------------------------------------------------------------------------------------------
// FL parameters (REA_rodada190pr)

/// FL's raw range of every part parameter (0…385, parts A and B alike).
pub const FL_PART_RANGES: [(i32, i32); PART_PARAM_COUNT] = [
    (0, 999), (-1000, 1000), (-384, 384), (0, 1000),
    (0, 1000), (0, 2048), (0, 2048), (0, 2048),
    (0, 1024), (0, 1024), (-1000, 1000), (-2000, 2000),
    (0, 2000), (0, 1000), (0, 1), (0, 1),
    (0, 1), (0, 1000), (0, 10000), (0, 999),
    (0, 1000), (0, 1600), (0, 1600), (0, 10000),
    (0, 1000), (0, 1000), (-1000, 1000), (0, 1000),
    (0, 1000), (0, 1024), (-2, 7), (-7, 8),
    (-1, 8), (-7, 8), (1, 9), (0, 4),
    (0, 1), (0, 256), (0, 256), (-1000, 1000),
    (10000, 160000), (1, 9), (10000, 160000), (1, 9),
    (-6000, 6000), (0, 1000), (0, 1000), (0, 1),
    (0, 1), (-384, 384), (0, 1200), (0, 1),
    (0, 8192), (0, 1), (0, 1000), (-2000, 2000),
    (-1000, 1000), (0, 1000), (0, 1), (0, 1000),
    (-2400, 2400), (0, 1), (0, 2048), (0, 1),
    (0, 8192), (0, 1), (0, 1000), (-2000, 2000),
    (-1000, 1000), (0, 1000), (0, 1), (0, 1000),
    (-2400, 2400), (0, 1), (-1000, 1000), (0, 1000),
    (0, 1000), (0, 2), (0, 10000), (0, 999),
    (-8000, 8000), (-2000, 2000), (-1000, 1000), (0, 1048575),
    (-20000, 20000), (-60000, 60000), (-1000, 1000), (0, 6),
    (0, 1000), (0, 1000), (0, 3), (0, 6),
    (-2000, 2000), (-600, 600), (0, 1000), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 256),
    (0, 256), (-128, 128), (0, 256), (512, 65536),
    (-128, 128), (-128, 128), (-112, 112), (0, 1001),
    (0, 1001), (0, 1001), (0, 1001), (0, 1001),
    (0, 1001), (0, 1001), (0, 1001), (0, 1001),
    (0, 1001), (0, 1001), (0, 1001), (0, 1001),
    (0, 1001), (0, 1001), (0, 1001), (0, 1001),
    (0, 1001), (0, 1001), (0, 1001), (0, 1001),
    (0, 1001), (0, 1001), (0, 1001), (0, 1001),
    (0, 1001), (0, 1001), (0, 1001), (0, 1001),
    (0, 1001), (0, 1001), (0, 1001), (0, 1001),
    (0, 1001), (0, 1001), (0, 1001), (0, 1001),
    (0, 1001), (0, 1001), (0, 1001), (0, 1001),
    (0, 1001), (0, 1001),
];

/// FL's raw range of every global parameter (0…52).
pub const FL_GLOBAL_RANGES: [(i32, i32); GLOBAL_PARAM_COUNT] = [
    (0, 512), (0, 512), (0, 512), (0, 2400),
    (0, 1), (0, 1), (0, 1), (0, 3),
    (0, 1000), (-1000, 1000), (0, 1000), (0, 2000),
    (0, 2000), (0, 1), (-2400, 2400), (-1000, 1000),
    (0, 1), (0, 1000), (-500, 500), (0, 2000),
    (-1000, 1000), (500, 1100), (0, 1), (0, 1000),
    (400, 1050), (-384, 384), (1, 100), (0, 100),
    (0, 900), (400, 1050), (0, 4), (-1000, 1000),
    (0, 9), (0, 1024), (0, 1024), (0, 128),
    (0, 128), (-128, 128), (-1000, 1000), (0, 1),
    (0, 2), (0, 1000), (-384, 384), (-512, 512),
    (-1000, 1000), (-128, 128), (0, 1000), (400, 1050),
    (0, 1), (0, 1000), (0, 2000), (0, 2000),
    (0, 2000),
];

/// The part / index of FL's parameter `k` (part −1: global).
pub fn fl_param_slot(k: i32) -> Option<(i32, i32)> {
    if !(0..FL_PARAM_COUNT).contains(&k) {
        return None;
    }
    if k >= 772 {
        Some((-1, k - 772))
    } else {
        Some((k / 386, k % 386))
    }
}

/// FL's raw (min, max) of parameter `k`.
pub fn fl_param_range(k: i32) -> Option<(i32, i32)> {
    let (part, index) = fl_param_slot(k)?;
    Some(if part < 0 {
        FL_GLOBAL_RANGES[index as usize]
    } else {
        FL_PART_RANGES[index as usize]
    })
}

/// True when the parameter is a plain value of the state (not one of a part's
/// articulator settings, FL's 95…342).
pub fn fl_param_in_state(k: i32) -> bool {
    fl_param_slot(k).is_some_and(|(part, index)| part < 0 || !(95..=342).contains(&index))
}

/// FL's raw value of a normalised one: `min + Round(v · (max − min))`, half to even.
pub fn fl_raw_of(k: i32, v: f64) -> i32 {
    let Some((lo, hi)) = fl_param_range(k) else { return 0 };
    lo + (v.clamp(0.0, 1.0) * (hi - lo) as f64).round_ties_even() as i32
}

/// The parameters followed live under automation: both parts' filter 1/2
/// frequency (52, 64, 438, 450) and Mod X/Y/Z (772…774).
pub fn automatable(k: i32) -> bool {
    matches!(k, 52 | 64 | 438 | 450) || (772..=774).contains(&k)
}

// ---------------------------------------------------------------------------------------------------------------
// IPP 11-bit Exp/Ln (precision "Average", AVX2 path, measured on FL's DLL)

fn fma32(a: f32, b: f32, c: f32) -> f32 {
    (a as f64 * b as f64 + c as f64) as f32
}

/// IPP `Exp_32f_A11` as FL's DLL computes it on the AVX2 path, bit for bit.
pub fn ipp_exp_a11_model(x: f32) -> f32 {
    if !(x > -87.3 && x < 88.7) {
        return (x as f64).exp() as f32;
    }
    let n = (x * 1.4426950216293335f32).round_ties_even(); // round(x·log2 e); 0x1.715476p+0
    let r = fma32(-n, 0.6931471824645996f32, x); // x − n·ln 2; 0x1.62e430p-1
    let q = fma32(
        fma32(fma32(0.16541928052902222f32, r, 0.5037053823471069f32), r, 1.0001180171966553f32), // 0x1.52c758p-3, 0x1.01e5acp-1, 0x1.0007bc
        r,
        1.0,
    );
    (q as f64 * 2f64.powi(n as i32)) as f32
}

/// IPP `Ln_32f_A11` as FL's DLL computes it on the AVX2 path, bit for bit.
pub fn ipp_ln_a11_model(x: f32) -> f32 {
    if !(x >= 1.17549435e-38 && x <= 3.40282347e38) {
        return (x as f64).ln() as f32;
    }
    let bits = x.to_bits() as i32;
    let e = (bits - 0x3f2aaaab) >> 23; // x = 2^e·m, m in [2/3, 4/3)
    let mb = bits - (e << 23);
    let m = f32::from_bits(mb as u32);
    let f = m - 1.0;
    let q = fma32(
        fma32(fma32(0.2198837250471115f32, f, -0.2674025893211365f32), f, 0.33289623260498047f32), // 0x1.c25266p-3, -0x1.11d1fcp-2, 0x1.54e2c0p-2
        f,
        -0.5,
    );
    fma32(e as f32, 0.6931471824645996f32, fma32(q * f, f, f))
}

// ---------------------------------------------------------------------------------------------------------------
// The channel-window controls (HarmorControls.h, round 172a)

#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    /// 0 = A, 1 = B, −1 = global
    pub part: i32,
    /// part parameter 0…385 / global parameter 0…52
    pub index: i32,
    pub name: String,
    pub low: i32,
    pub high: i32,
    /// the stored value runs against the knob
    pub invert: bool,
}

const PART_CONTROLS: [(i32, &str, i32, i32, bool); 61] = [
    (0, "Phase start", 0, 1000, false),
    (1, "Phase randomness", -1000, 1000, false),
    (4, "Timbre mix", 0, 1000, false),
    (5, "Sub level 1", 0, 1448, false),
    (6, "Sub level 2", 0, 1448, false),
    (7, "Sub level 3", 0, 1448, false),
    (8, "Low harmonics protection", 0, 1024, false),
    (9, "Clip threshold", 0, 1024, false),
    (10, "FX send", -1000, 1000, false),
    (11, "Volume", 0, 2000, false),
    (12, "Volume envelope amount", 0, 2000, false),
    (13, "Auto gain", 0, 1000, false),
    (17, "Tremolo depth", 0, 1000, false),
    (19, "Tremolo stereo gap", 0, 1000, false),
    (20, "Blur mix", 0, 1000, false),
    (21, "Time blur attack", 0, 2000, false),
    (22, "Time blur decay", 0, 2000, false),
    (23, "Harmonic blur", 0, 10000, false),
    (26, "Prism amount", -1000, 1000, false),
    (27, "Harmonizer amount", 0, 1000, false),
    (28, "Harmonizer width", 0, 1000, false),
    (29, "Harmonizer strength", 0, 1024, false),
    (34, "Unison order", 1, 9, false),
    (35, "Unison type", 0, 4, false),
    (36, "Unison alternate phase", 0, 1, false),
    (37, "Unison panning", 0, 256, false),
    (38, "Unison pitch", 0, 256, false),
    (39, "Unison phase", -1000, 1000, false),
    (45, "Vibrato depth", 0, 1000, false),
    (46, "Vibrato speed", 0, 1000, true),
    (51, "Filter 1 adaptive envelope", 0, 1, false),
    (52, "Filter 1 frequency", 0, 8192, false),
    (53, "Filter 1 scale", 0, 1, false),
    (54, "Filter 1 width", 0, 1000, false),
    (55, "Filter 1 key tracking", -2000, 2000, false),
    (56, "Filter 1 envelope amount", -1000, 1000, false),
    (57, "Resonance 1 amount", 0, 1000, false),
    (58, "Resonance 1 scale", 0, 1, false),
    (59, "Resonance 1 width", 0, 1000, false),
    (60, "Resonance 1 offset", -2400, 2400, false),
    (61, "Resonance 1 adaptive width", 0, 1, false),
    (62, "Self-oscillation", 0, 1024, false),
    (63, "Filter 2 adaptive envelope", 0, 1, false),
    (64, "Filter 2 frequency", 0, 8192, false),
    (65, "Filter 2 scale", 0, 1, false),
    (66, "Filter 2 width", 0, 1000, false),
    (67, "Filter 2 key tracking", -2000, 2000, false),
    (68, "Filter 2 envelope amount", -1000, 1000, false),
    (69, "Resonance 2 amount", 0, 1000, false),
    (70, "Resonance 2 scale", 0, 1, false),
    (71, "Resonance 2 width", 0, 1000, false),
    (72, "Resonance 2 offset", -2400, 2400, false),
    (73, "Resonance 2 adaptive width", 0, 1, false),
    (74, "Filter 1 / 2 mix", -1000, 1000, false),
    (75, "Pluck time", 0, 1000, false),
    (76, "Phaser mix", 0, 1000, false),
    (77, "Phaser scale", 0, 2, false),
    (78, "Phaser width", 0, 10000, false),
    (79, "Phaser offset", 0, 999, false),
    (80, "Phaser speed", -8000, 8000, false),
    (81, "Phaser key tracking", -2000, 2000, false),
];

const GLOBAL_CONTROLS: [(i32, &str, i32, i32, bool); 16] = [
    (0, "Mod X", 0, 512, false),
    (1, "Mod Y", 0, 512, false),
    (2, "Mod Z", 0, 512, false),
    (4, "Legato", 0, 1, false),
    (5, "Portamento", 0, 1, false),
    (6, "Portamento velocity", 0, 1, false),
    (10, "Part A / B mix", 0, 1000, false),
    (11, "Volume pre-FX", 0, 2000, false),
    (12, "Volume post-FX", 0, 2000, false),
    (14, "Global pitch", -2400, 2400, false),
    (15, "Global LFO amount", 0, 1000, false),
    (39, "Delay on", 0, 1, false),
    (41, "Delay feedback", 0, 1000, false),
    (44, "Delay volume", 0, 1000, false),
    (22, "Reverb on", 0, 1, false),
    (31, "Reverb wet", 0, 1000, false),
];

/// Global controls first, then part A's, then part B's (names prefixed "A: "/"B: ").
pub fn controls() -> Vec<Control> {
    let mut v = Vec::new();
    for &(index, name, low, high, invert) in &GLOBAL_CONTROLS {
        v.push(Control { part: -1, index, name: name.to_string(), low, high, invert });
    }
    for p in 0..2 {
        for &(index, name, low, high, invert) in &PART_CONTROLS {
            v.push(Control {
                part: p,
                index,
                name: format!("{}: {}", if p == 0 { "A" } else { "B" }, name),
                low,
                high,
                invert,
            });
        }
    }
    v
}

/// The name of a control, `None` when there is none.
pub fn control_name(part: i32, index: i32) -> Option<String> {
    controls().into_iter().find(|c| c.part == part && c.index == index).map(|c| c.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_i32(b: &mut Vec<u8>, v: i32) {
        b.extend_from_slice(&v.to_le_bytes());
    }
    fn put_f32(b: &mut Vec<u8>, v: f32) {
        b.extend_from_slice(&v.to_le_bytes());
    }
    fn put_f64(b: &mut Vec<u8>, v: f64) {
        b.extend_from_slice(&v.to_le_bytes());
    }

    /// version-`ver` curve with one point (x=0, y=0.5, tension 0)
    fn write_curve(b: &mut Vec<u8>, kind: i32, ver: i32) {
        put_i32(b, kind);
        put_i32(b, ver);
        put_i32(b, 1);
        if ver < 2 {
            if kind == 6 {
                put_f64(b, 0.0);
            } else {
                put_f32(b, 0.0);
            }
            put_f32(b, 0.5);
            put_f32(b, 0.0);
            if ver >= 1 {
                b.extend_from_slice(&[0, 0, 0, 0]);
            }
        } else {
            put_f64(b, 0.0);
            put_f64(b, 0.5);
            put_f32(b, 0.0);
            b.extend_from_slice(&[0, 0, 0, 0]);
        }
        for _ in 0..5 {
            put_i32(b, 0);
        }
    }

    fn write_art(b: &mut Vec<u8>, ver: i32) {
        put_i32(b, 0);
        for _ in 0..3 {
            put_i32(b, 0);
        }
        write_curve(b, 1, ver);
        for _ in 0..4 {
            put_i32(b, 0);
        }
        write_curve(b, 2, ver);
        for _ in 0..4 {
            put_i32(b, 0);
        }
        if ver >= 3 {
            put_i32(b, 0);
        }
        for _ in 0..9 {
            write_curve(b, 3, ver);
        }
    }

    /// A minimal current-layout state: both parts + global, per-part parameter
    /// `fill` in every slot, compressor type `comp` in the global misc.
    fn current_state(fill: i32, comp: i32) -> Vec<u8> {
        let mut b = Vec::new();
        put_i32(&mut b, 16);
        put_i32(&mut b, 7);
        for _ in 0..2 {
            let at = b.len();
            put_i32(&mut b, 0);
            for _ in 0..386 {
                put_i32(&mut b, fill);
            }
            for _ in 0..12 {
                put_i32(&mut b, 0);
            }
            b.extend_from_slice(&[0u8; 0x4b]);
            for _ in 0..43 {
                write_art(&mut b, 0);
            }
            for _ in 0..26 {
                write_curve(&mut b, 1, 0);
            }
            let sz = (b.len() - at - 4) as i32;
            b[at..at + 4].copy_from_slice(&sz.to_le_bytes());
        }
        for _ in 0..53 {
            put_i32(&mut b, 0);
        }
        for i in 0..6 {
            put_i32(&mut b, i);
        }
        let mut gmisc = [0u8; 0x3d];
        gmisc[52..56].copy_from_slice(&comp.to_le_bytes());
        b.extend_from_slice(&gmisc);
        b
    }

    #[test]
    fn uses_resynthesis_matches_cpp_rule() {
        // C++ harmorUsesResynthesis: true when any present part's image tail parses
        // as a resynthesis image (mode != 0). No image / unusable state => false.
        assert!(!harmor_uses_resynthesis(&[]));
        assert!(!harmor_uses_resynthesis(&current_state(0, 0)));

        fn resynth_tail() -> Vec<u8> {
            let mut t = Vec::new();
            put_i32(&mut t, 0); // version
            put_i32(&mut t, 1); // mode != 0 => resynth
            put_i32(&mut t, 0); // loop_mode
            t.extend_from_slice(&0.0f32.to_le_bytes()); // f100
            t.extend_from_slice(&0.0f64.to_le_bytes()); // e8
            t.extend_from_slice(&0.0f64.to_le_bytes()); // f0
            t.extend_from_slice(&0.0f64.to_le_bytes()); // f8
            put_i32(&mut t, 0); // cols
            put_i32(&mut t, 0); // rows
            t
        }
        fn write_part(b: &mut Vec<u8>, tail: &[u8]) {
            let at = b.len();
            put_i32(b, 0);
            for _ in 0..386 { put_i32(b, 0); }
            for _ in 0..12 { put_i32(b, 0); }
            b.extend_from_slice(&[0u8; 0x4b]);
            for _ in 0..43 { write_art(b, 0); }
            for _ in 0..26 { write_curve(b, 1, 0); }
            b.extend_from_slice(tail);
            let sz = (b.len() - at - 4) as i32;
            b[at..at + 4].copy_from_slice(&sz.to_le_bytes());
        }
        fn finish(mut b: Vec<u8>) -> Vec<u8> {
            for _ in 0..53 { put_i32(&mut b, 0); }
            for i in 0..6 { put_i32(&mut b, i); }
            b.extend_from_slice(&[0u8; 0x3d]);
            b
        }

        // Part A resynth, part B plain.
        let mut b = Vec::new();
        put_i32(&mut b, 16);
        put_i32(&mut b, 7);
        write_part(&mut b, &resynth_tail());
        write_part(&mut b, &[]);
        assert!(harmor_uses_resynthesis(&finish(b)));

        // Part A plain, part B resynth.
        let mut b = Vec::new();
        put_i32(&mut b, 16);
        put_i32(&mut b, 7);
        write_part(&mut b, &[]);
        write_part(&mut b, &resynth_tail());
        assert!(harmor_uses_resynthesis(&finish(b)));

        // Only part A present and resynth: B absent, so B's bytes are not in stream.
        let mut b = Vec::new();
        put_i32(&mut b, 16);
        put_i32(&mut b, 1 + 4); // part A + global
        write_part(&mut b, &resynth_tail());
        assert!(harmor_uses_resynthesis(&finish(b)));

        // Only part A present, plain image tail (no resynth).
        let mut b = Vec::new();
        put_i32(&mut b, 16);
        put_i32(&mut b, 1 + 4);
        write_part(&mut b, &[]);
        assert!(!harmor_uses_resynthesis(&finish(b)));
    }

    #[test]
    fn current_state_parses_and_offsets() {
        let st = current_state(7, 3);
        assert!(harmor_state_usable(&st));
        let s = parse_harmor_state(&st).unwrap();
        assert_eq!(s.version, 16);
        assert!(s.parts[0].present && s.parts[1].present && s.has_global);
        assert!(s.parts[0].p.iter().all(|&v| v == 7));
        assert_eq!(s.parts[0].arts.len(), 43);
        assert_eq!(s.parts[0].shp.len(), 26);
        assert_eq!(s.parts[0].arts[0].parts[0].pts[0].y, 0.5);
        assert_eq!(harmor_param_offset(&st, 0, 0), 12);
        assert_eq!(harmor_param_offset(&st, 0, 385), 12 + 4 * 385);
        assert_eq!(harmor_param_offset(&st, 1, 0), s.parts[1].param_offset as i32);
        assert_eq!(harmor_param_offset(&st, -1, 0), s.global_offset as i32);
        assert_eq!(harmor_param_offset(&st, -1, 58), s.global_offset as i32 + 4 * 58);
        assert_eq!(harmor_param_offset(&st, -1, 59), -1);
        assert_eq!(harmor_param_offset(&st, 2, 0), -1);
        assert_eq!(harmor_param_offset(&st, 0, 386), -1);
        assert_eq!(harmor_param_offset(&st, 0, -1), -1);
        assert_eq!(harmor_compressor_type(&st), 3);
        // an absent part has no offsets
        let mut one = st.clone();
        one[4] = 1 + 4; // mask: part A only + global
        assert_eq!(harmor_param_offset(&one, 1, 0), -1);
    }

    #[test]
    fn garbage_and_truncated_states_are_rejected() {
        assert!(!harmor_state_usable(&[]));
        assert!(!harmor_state_usable(&[0u8; 64]));
        let mut st = current_state(0, -5);
        assert_eq!(harmor_compressor_type(&st), 0); // max(0, GI(52))
        st.truncate(100);
        assert!(!harmor_state_usable(&st));
        assert_eq!(harmor_param_offset(&st, 0, 0), -1);
        assert_eq!(harmor_compressor_type(&st), 0);
        // version word above the low half: v >> 16
        let mut hi = current_state(0, 0);
        hi[0..4].copy_from_slice(&0x0010_0000u32.to_le_bytes());
        assert!(harmor_state_usable(&hi));
    }

    /// Old-layout state: 385 part integers, 42 articulators (33 not stored).
    fn old_state(ver: i32, smooth: i32) -> Vec<u8> {
        let mut b = Vec::new();
        put_i32(&mut b, ver);
        put_i32(&mut b, 7);
        for _ in 0..2 {
            let at = b.len();
            put_i32(&mut b, 0);
            for i in 0..385 {
                put_i32(&mut b, if i >= 343 { smooth } else { i as i32 });
            }
            b.extend_from_slice(&[0u8; 0x30 + 0x4b]);
            for k in 0..43 {
                if k != 33 {
                    write_art(&mut b, 0);
                }
            }
            for _ in 0..26 {
                write_curve(&mut b, 1, 0);
            }
            let sz = (b.len() - at - 4) as i32;
            b[at..at + 4].copy_from_slice(&sz.to_le_bytes());
        }
        b.extend_from_slice(&[0u8; 0xd4 + 0x18 + 0x3d]);
        b
    }

    #[test]
    fn old_states_upgrade_with_insertion_and_smoothing() {
        // version 11: smoothing rescaled after inserting a 0 at 376
        let up = harmor_upgrade_state(&old_state(11, 1000)).expect("upgrades");
        let s = parse_harmor_state(&up).unwrap();
        assert_eq!(s.version, 19); // 0x130003 >> 16
        assert_eq!(s.parts[0].p[342], 342);
        let x = (1000f32 * 0.001f32) as f64;
        let expect = ((((x * 41.0f64.ln()).exp() - 1.0) as f32 as f64) * 37.5 * 0.0511 + 1.0)
            .ln() * (1.0 / 2.0f64.ln()) * 111.11111111111111;
        assert_eq!(s.parts[0].p[343], expect.round_ties_even() as i32);
        assert_eq!(s.parts[0].p[376], 0);
        // articulator 33 defaults are in the upgraded bytes, so it parses
        assert!(harmor_state_usable(&up));
        // version 12+: no rescaling, only the insertion
        let up12 = harmor_upgrade_state(&old_state(15, 1000)).unwrap();
        let s12 = parse_harmor_state(&up12).unwrap();
        assert_eq!(s12.parts[0].p[343], 1000);
        assert_eq!(s12.parts[0].p[376], 0);
        assert_eq!(s12.parts[0].p[377], 1000);
        // not an old state
        assert!(upgraded_none(&old_state(16, 0)));
        assert!(harmor_upgrade_state(&current_state(0, 0)).is_none());
    }

    fn upgraded_none(b: &[u8]) -> bool {
        harmor_upgrade_state(b).is_none()
    }

    #[test]
    fn fl_param_numbering() {
        assert_eq!(fl_param_slot(-1), None);
        assert_eq!(fl_param_slot(0), Some((0, 0)));
        assert_eq!(fl_param_slot(385), Some((0, 385)));
        assert_eq!(fl_param_slot(386), Some((1, 0)));
        assert_eq!(fl_param_slot(771), Some((1, 385)));
        assert_eq!(fl_param_slot(772), Some((-1, 0)));
        assert_eq!(fl_param_slot(824), Some((-1, 52)));
        assert_eq!(fl_param_slot(825), None);
        assert_eq!(fl_param_range(0), Some((0, 999)));
        assert_eq!(fl_param_range(386), Some((0, 999)));
        assert_eq!(fl_param_range(824), Some((0, 2000)));
        assert_eq!(fl_param_range(825), None);
        assert!(fl_param_in_state(94) && !fl_param_in_state(95));
        assert!(!fl_param_in_state(342) && fl_param_in_state(343));
        assert!(fl_param_in_state(772) && !fl_param_in_state(825));
        // raw = min + round-half-even(v * span), clamped
        assert_eq!(fl_raw_of(0, 0.0), 0);
        assert_eq!(fl_raw_of(0, 1.0), 999);
        assert_eq!(fl_raw_of(14, 0.5), 0); // tie to even
        assert_eq!(fl_raw_of(14, 0.5001), 1);
        assert_eq!(fl_raw_of(1, 0.5), 0);
        assert_eq!(fl_raw_of(0, 2.0), 999);
        assert_eq!(fl_raw_of(0, -1.0), 0);
        assert_eq!(fl_raw_of(9999, 0.5), 0);
        for k in [52, 64, 438, 450, 772, 773, 774] {
            assert!(automatable(k), "{k}");
        }
        for k in [51, 53, 437, 439, 771, 775] {
            assert!(!automatable(k), "{k}");
        }
    }

    // tests/HarmorBeta165hTests.inc: the IPP A11 models match FL's DLL bit for bit
    #[test]
    fn ipp_a11_models_match_the_dll() {
        let ex: [(u32, u32); 7] = [
            (0x3d07d961, 0x3f845146),
            (0x3c23f1c2, 0x3f814996),
            (0xbf237869, 0x3f072f20),
            (0x3e14dcea, 0x3f9409a6),
            (0x3e11f757, 0x3f939e8b),
            (0xbdb80473, 0x3f6a0165),
            (0x3b9bebe2, 0x3f809c50),
        ];
        for (x, y) in ex {
            let xf = f32::from_bits(x);
            assert_eq!(ipp_exp_a11_model(xf).to_bits(), y, "exp {x:#x}");
            assert_ne!(((xf as f64).exp() as f32).to_bits(), y); // (not plain exp)
        }
        let ln: [(u32, u32); 7] = [
            (0x43e22d0b, 0x40c3a9a4),
            (0x4465fea3, 0x40da6111),
            (0x450882e0, 0x40f60c40),
            (0x456a93cf, 0x4103af9c),
            (0x4468c2f5, 0x40dac309),
            (0x426b995d, 0x40826d41),
            (0x7aa1bdca, 0x42a40cf6),
        ];
        for (x, y) in ln {
            assert_eq!(ipp_ln_a11_model(f32::from_bits(x)).to_bits(), y, "ln {x:#x}");
        }
        assert_eq!(ipp_exp_a11_model(0.0), 1.0);
        let l0 = ipp_ln_a11_model(0.0);
        assert!(l0.is_infinite() && l0 < 0.0);
    }

    #[test]
    fn controls_table_shape() {
        let cs = controls();
        assert_eq!(cs.len(), 16 + 2 * 61);
        assert_eq!(cs[0].part, -1);
        assert_eq!(cs[0].name, "Mod X");
        assert_eq!(control_name(-1, 39).as_deref(), Some("Delay on"));
        assert_eq!(control_name(0, 51).as_deref(), Some("A: Filter 1 adaptive envelope"));
        assert_eq!(control_name(1, 51).as_deref(), Some("B: Filter 1 adaptive envelope"));
        assert_eq!(control_name(0, 46).as_deref(), Some("A: Vibrato speed"));
        assert!(cs.iter().find(|c| c.part == 0 && c.index == 46).unwrap().invert);
        assert_eq!(control_name(0, 2), None);
        assert_eq!(control_name(2, 0), None);
        assert_eq!(control_name(-1, 99), None);
    }
}
