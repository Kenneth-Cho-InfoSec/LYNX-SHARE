//! Port of src/core/Gms.{h,cpp}: FL Studio's GMS (Groove Machine Synth), a 1:1 port of the round-39 reference
//! model. Per chunk of at most 512 samples: per-voice control through the MIDI matrix, per-sample envelopes,
//! glide, three dithered wavetable oscillators + noise per unison slot on 512 band-limited tables, engine LFOs,
//! the 4-iteration ladder per voice lane, ten effect slots, output EQ and master level/pan.
//!
//! Documented views where the C++ reaches other files (this crate edits only itself):
//! - LYNX's own waves come from `NativeWavesGms.cpp`'s recipes, ported below (`gms_wave`); FL-install locating
//!   (`NativeData::locate`) reduces to "the path itself" here (no factory-data global in this crate).
//! - `HostSlide` / `LiveChannelPitch` are ported locally without the rack's thread-local pending glide/shift/step
//!   globals (their defaults: no glide, no shift, unstepped) — the plugin's `slide_to`/`anchor`/`follow` are kept.
//! - The FLM variant (`gmsIsFlm`) is detected as in C++, but FL Studio Mobile's module (`GmsMobile.cpp`, a
//!   different file/crate) is not reimplemented here: such a channel stays silent, as its desktop state also
//!   fails to parse. `GmsInstrument` is a plain struct with the C++ `Instrument` methods used by `Gms.cpp`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use lynx_core::song::channel::{ChannelDef, InstrumentKind};

pub const PARAM_COUNT: usize = 212;
const TWO_PI: f64 = 6.283185307179586;
const MAX_CHUNK: usize = 512;
const VOICE_COUNT: usize = 99;
const TABLE_COUNT: usize = 512;
const TABLE_SIZE: usize = 1024;

/// cvttss2si / cvttsd2si: truncation toward zero; out of range or NaN → INT_MIN.
fn i32(x: f64) -> i32 {
    if x != x || x >= 2147483648.0 || x < -2147483648.0 {
        i32::MIN
    } else {
        x as i32
    }
}

fn powf32(x: f32, y: f32) -> f32 {
    (x as f64).powf(y as f64) as f32
}

fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// FUN_1800ef900: 0 below −80 dB, else powf(10, x·0.05).
fn db2lin(x: f32) -> f32 {
    if !(x >= -80.0) {
        0.0
    } else {
        powf32(10.0, x * 0.05)
    }
}

// ------------------------------------------------------------------------------------------------------- state

#[derive(Clone)]
pub struct Patch {
    pub p: [f32; PARAM_COUNT],
    /// Oscillator wave base names, as GMS resolves them.
    pub waves: [String; 3],
}

impl Default for Patch {
    fn default() -> Self {
        Self { p: [0.0; PARAM_COUNT], waves: Default::default() }
    }
}

fn le32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

/// "SSLF" + u32 n + preset; preset = tag "Syn4"|"Syn3" + 7×512 path slots + (Syn4: 3×i32 UI) + 212×f32 + 512 name.
/// Returns (patch, byte offset of parameter 0 inside the state).
pub fn parse_state(s: &[u8]) -> Option<(Patch, i32)> {
    if s.len() < 8 || &s[0..4] != b"SSLF" {
        return None;
    }
    let n = le32(s, 4) as usize;
    if s.len() < 8 + n || n < 4 {
        return None;
    }
    let b = &s[8..8 + n];
    let tag = le32(b, 0);
    if tag != 0x5379_6E34 && tag != 0x5379_6E33 {
        return None;
    }
    let mut o = 4 + 7 * 512;
    if tag == 0x5379_6E34 {
        o += 12;
    }
    if n < o + 4 * PARAM_COUNT {
        return None;
    }
    let mut p = Patch::default();
    for i in 0..PARAM_COUNT {
        p.p[i] = f32::from_le_bytes([b[o + 4 * i], b[o + 4 * i + 1], b[o + 4 * i + 2], b[o + 4 * i + 3]]);
    }
    for k in 0..3 {
        let slot = &b[4 + 512 * k..4 + 512 * (k + 1)];
        let end = slot.iter().position(|&c| c == 0).unwrap_or(slot.len());
        let mut path: String = slot[..end].iter().map(|&c| c as char).collect();
        path = path.replace('\\', "/");
        if let Some(cut) = path.rfind('/') {
            path = path[cut + 1..].to_string();
        }
        if let Some(dot) = path.rfind('.') {
            path.truncate(dot);
        }
        if path == "Devils Horn" {
            path = "Double Spike".into();
        }
        p.waves[k] = path;
    }
    Some((p, (8 + o) as i32))
}

pub fn gms_state_usable(state: &[u8]) -> bool {
    parse_state(state).is_some()
}

pub fn gms_wave_names(state: &[u8]) -> Vec<String> {
    match parse_state(state) {
        Some((p, _)) => p.waves.to_vec(),
        None => Vec::new(),
    }
}

/// Byte offset of parameter `index` (0..211) inside the state, or −1.
pub fn gms_param_offset(state: &[u8], index: i32) -> i32 {
    if index < 0 || index >= PARAM_COUNT as i32 {
        return -1;
    }
    match parse_state(state) {
        Some((_, at)) => at + 4 * index,
        None => -1,
    }
}

// ------------------------------------------------------------------------------------------------- wave tables

type Tables = Vec<f32>;

fn read_file_bytes(path: &str) -> Vec<u8> {
    std::fs::read(path).unwrap_or_default()
}

/// Channel 0 of a 16-bit PCM or float WAV (others: empty).
fn read_wave_channel0(b: &[u8]) -> Vec<f32> {
    if b.len() < 12 {
        return Vec::new();
    }
    let mut i = 12usize;
    let (mut tag, mut ch, mut bits) = (0u32, 0u32, 0u32);
    let mut data: Option<&[u8]> = None;
    while i + 8 <= b.len() && i < b.len().saturating_sub(8) {
        let n = le32(b, i + 4) as usize;
        if &b[i..i + 4] == b"fmt " && i + 8 + 16 <= b.len() {
            tag = u32::from(b[i + 8]) | (u32::from(b[i + 9]) << 8);
            ch = u32::from(b[i + 10]) | (u32::from(b[i + 11]) << 8);
            bits = u32::from(b[i + 22]) | (u32::from(b[i + 23]) << 8);
        }
        if &b[i..i + 4] == b"data" {
            data = Some(&b[i + 8..(i + 8 + n).min(b.len())]);
        }
        i += 8 + n + (n & 1);
    }
    let Some(data) = data else { return Vec::new() };
    if ch == 0 {
        return Vec::new();
    }
    let ch = ch as usize;
    let mut x = Vec::new();
    if tag == 3 {
        let frames = data.len() / (4 * ch);
        x.resize(frames, 0.0);
        for k in 0..frames {
            let o = 4 * ch * k;
            x[k] = f32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
        }
    } else if bits == 16 {
        let frames = data.len() / (2 * ch);
        x.resize(frames, 0.0);
        for k in 0..frames {
            let o = 2 * ch * k;
            let v = i16::from_le_bytes([data[o], data[o + 1]]);
            x[k] = v as f64 as f32 / 32768.0;
        }
    }
    x
}

/// FUN_1800f1570: resample to 1024 points with the 4-point cubic, spectrum of harmonics 1…512,
/// table k = Σ_{h ≤ k+1} A_h·cos(2π·h·i/1024 + φ_h), accumulated in float with double products.
fn build_tables(x: &[f32]) -> Arc<Tables> {
    let mut t = vec![0.0f32; TABLE_COUNT * TABLE_SIZE];
    let l = x.len();
    if l == 0 {
        return Arc::new(t);
    }
    let mut p = vec![0.0f32; l + 4];
    p[..l].copy_from_slice(x);
    let mut y = vec![0.0f64; TABLE_SIZE];
    for i in 0..TABLE_SIZE {
        let pos = i as f64 * l as f64 * 0.0009765625;
        let idx = pos as usize;
        let tt = (pos - idx as f64) as f32;
        let (p0, p1, p2, p3) = (p[idx], p[idx + 1], p[idx + 2], p[idx + 3]);
        let a = (p2 - p0) * 0.5;
        let b = (p3 - p0) * 0.5 + (p1 - p2) * 1.5;
        let v = (((((p0 - p1) + a) - b) + b * tt) * tt + a) * tt + p1;
        y[i] = if idx < l { v as f64 } else { 0.0 };
    }
    let mut cw = vec![0.0f64; TABLE_SIZE];
    let mut sw = vec![0.0f64; TABLE_SIZE];
    for k in 0..TABLE_SIZE {
        cw[k] = (TWO_PI * k as f64 / TABLE_SIZE as f64).cos();
        sw[k] = (TWO_PI * k as f64 / TABLE_SIZE as f64).sin();
    }
    let mut amp = vec![0.0f32; TABLE_COUNT];
    let mut ph = vec![0.0f32; TABLE_COUNT];
    for h in 1..=TABLE_COUNT {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for n in 0..TABLE_SIZE {
            let k = (h * n) & (TABLE_SIZE - 1);
            re += y[n] * cw[k];
            im -= y[n] * sw[k];
        }
        amp[h - 1] = (re.hypot(im) / 1024.0) as f32;
        ph[h - 1] = im.atan2(re) as f32;
    }
    let mut acc = vec![0.0f32; TABLE_SIZE];
    for kk in 0..TABLE_COUNT {
        let w = ((kk as f32 + 1.0) as f64) * 0.006135923151542565;
        for n in 0..TABLE_SIZE {
            acc[n] = ((n as f64 * w + ph[kk] as f64).cos() * amp[kk] as f64 + acc[n] as f64) as f32;
            t[kk * TABLE_SIZE + n] = acc[n];
        }
    }
    Arc::new(t)
}

fn zero_tables() -> Arc<Tables> {
    static Z: OnceLock<Arc<Tables>> = OnceLock::new();
    Z.get_or_init(|| Arc::new(vec![0.0f32; TABLE_COUNT * TABLE_SIZE])).clone()
}

/// Tables per wave file, built once (a missing file gives silent tables, like the model).
fn wave_tables(dir: &str, name: &str) -> Arc<Tables> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<Tables>>>> = OnceLock::new();
    if dir.is_empty() || name.is_empty() {
        return zero_tables();
    }
    let path = format!("{dir}/{name}.wav");
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(t) = cache.lock().unwrap().get(&path) {
        return t.clone();
    }
    let x = read_wave_channel0(&read_file_bytes(&path));
    let t = if x.is_empty() { zero_tables() } else { build_tables(&x) };
    cache.lock().unwrap().entry(path).or_insert_with(|| t.clone()).clone()
}

/// LYNX's own waves (NativeWavesGms.cpp recipes), built once per name.
fn own_wave_tables(name: &str) -> Arc<Tables> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<Tables>>>> = OnceLock::new();
    if name.is_empty() {
        return zero_tables();
    }
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(t) = cache.lock().unwrap().get(name) {
        return t.clone();
    }
    let t = build_tables(&gms_wave(name));
    cache.lock().unwrap().entry(name.to_string()).or_insert_with(|| t.clone()).clone()
}

fn is_own(saved: &str) -> bool {
    saved.starts_with("lynxdata:")
}

/// FL's folder of waves for a saved path; "" = LYNX's own waves.
/// (Locate = the path itself here; the factory-data fallback lives outside this crate.)
fn waves_folder(saved: &str) -> String {
    if saved.is_empty() || is_own(saved) {
        return String::new();
    }
    let mut folder = saved.to_string();
    if !std::path::Path::new(&folder).exists() {
        let slashed = folder.replace('\\', "/");
        if std::path::Path::new(&slashed).exists() {
            folder = slashed;
        }
    }
    if read_file_bytes(&format!("{folder}/Saw.wav")).is_empty() {
        String::new()
    } else {
        folder
    }
}

pub fn gms_data_usable(path: &str) -> bool {
    !waves_folder(path).is_empty()
}

// ------------------------------------------------------------------------------------------------------- RNG

struct CutoffTable {
    g: Vec<f32>,
    k: Vec<f32>,
}

fn cutoff_table() -> &'static CutoffTable {
    static T: OnceLock<CutoffTable> = OnceLock::new();
    T.get_or_init(|| {
        let (mut g, mut k) = (vec![0.0f32; 65536], vec![0.0f32; 65536]);
        for i in 0..65536 {
            let e = i as f32 * 0.00014913368795532733f32;
            g[i] = (2f64.powf(e as f64) * 0.0005) as f32;
            k[i] = ((g[i] * 7.5 + 5.0) as f64 * 0.756525) as f32;
        }
        CutoffTable { g, k }
    })
}

/// The process-global LCG of GMS; LYNX keeps one per instance.
#[derive(Clone, Copy)]
struct Rng {
    s: u32,
}

impl Rng {
    fn next(&mut self) -> u32 {
        self.s = self.s.wrapping_mul(0x0bb3_8435).wrapping_add(0x3619_636b);
        self.s
    }
    fn skip(&mut self, mut n: u64) {
        let (mut a, mut c, mut ba, mut bc) = (1u32, 0u32, 0x0bb3_8435u32, 0x3619_636bu32);
        while n != 0 {
            if n & 1 != 0 {
                a = a.wrapping_mul(ba);
                c = c.wrapping_mul(ba).wrapping_add(bc);
            }
            bc = bc.wrapping_mul(ba).wrapping_add(bc);
            ba = ba.wrapping_mul(ba);
            n >>= 1;
        }
        self.s = self.s.wrapping_mul(a).wrapping_add(c);
    }
}

fn phase_ofs(base: u32, x: f32) -> u32 {
    let d = (x as f64 * 4194303.0 + 268435392.0).clamp(-9.0e18, 9.0e18);
    ((d as i64) as u32).wrapping_mul(256).wrapping_add(base)
}

fn table_for(freq: f32, fs: f64) -> i32 {
    let fsf = fs as f32;
    if fsf * 0.0009765625 < freq {
        i32(((0.5f32 / freq) * fsf) as f64).clamp(0, 511)
    } else {
        511
    }
}

fn phase_inc(f0: f32, fs: f64) -> u32 {
    let fsf = fs as f32;
    let mut f = f0;
    if f <= 0.0 {
        f = 0.0;
    }
    let lim = fsf * 0.4999000132083893;
    if lim <= f {
        f = lim;
    }
    ((f / fsf) as f64 * 4294967295.0) as i64 as u32
}

fn matrix_hit(param: i32, dest: i32) -> bool {
    match dest {
        1 => param == 12,
        2 => param == 13,
        4 => param == 50,
        6 => param == 20,
        7 => param == 22,
        8 | 12 => param == 16,
        10 => param == 21,
        11 => param == 23,
        14 => param == 34,
        15 => param == 28,
        17 => param == 35,
        18 => param == 29,
        20 => param == 4,
        21 => param == 5,
        _ => false,
    }
}

const LFO_SYNC: [f32; 9] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0];

fn lfo_sync_value(x: f32) -> f32 {
    let k = i32(x as f64 * 9.0);
    if k < 1 {
        0.125
    } else if k > 8 {
        8.0
    } else {
        LFO_SYNC[k as usize]
    }
}

fn lfo_wave(shape: i32, ph: f32) -> f32 {
    if shape == 0 {
        (ph as f64 * TWO_PI).sin() as f32
    } else if shape == 1 {
        let mut v = ph + ph;
        if 1.0 < v {
            v = 2.0 - v;
        }
        v
    } else if shape == 2 {
        1.0 - ph
    } else {
        if ph < 0.5 { 1.0 } else { 0.0 }
    }
}

struct LfoRate {
    f: f32,
    has_phase: bool,
    phase: f32,
}

fn lfo_rate(rate: f32, sync: f32, tempo: f32, has_pos: bool, pos4: f32) -> LfoRate {
    let mut r = LfoRate { f: 0.0, has_phase: false, phase: 0.0 };
    let k = i32(sync as f64 + sync as f64);
    if k == 0 {
        let v = clamp01(1.0 - rate);
        r.f = (v as f64 * v as f64 * 25.0 + 0.01) as f32;
        return r;
    }
    let mut v = lfo_sync_value(rate);
    if k == 2 {
        v *= 4.0;
    }
    if has_pos && (0.0..=pos4).contains(&0.0) && pos4 >= 0.0 {
        r.has_phase = true;
        r.phase = (pos4 * 0.25) / v;
    }
    if tempo > 0.0 {
        let t = (v * 60.0) / tempo;
        if t != 0.0 {
            r.f = 1.0 / t;
        }
    }
    r
}

// ------------------------------------------------------------------------------------------------------- effects

const TINY9: f32 = 1e-9;
fn tiny0(v: f32) -> f32 {
    if v < TINY9 && v > -TINY9 { 0.0 } else { v }
}

/// Float sine of the DLL's packed CRT kernel (SSE path).
fn sin_k(x: f32) -> f32 {
    let a = x.abs();
    let t = a * 0.31830987334251404 + 12582912.0;
    let n = t - 12582912.0;
    let odd = t.to_bits() & 1 != 0;
    let mut r = a - 3.140625 * n;
    r -= 0.0009675025939941406 * n;
    r -= 1.5099067240953445e-07 * n;
    r -= 5.126688136514179e-12 * n;
    let r2 = r * r;
    if odd {
        r = -r;
    }
    let mut p = 2.605780537123792e-06 * r2 + -0.00019809602235909551;
    p = p * r2 + 0.008333062753081322;
    p = p * r2 + -0.16666659712791443;
    let y = r + (r2 * p) * r;
    if x < 0.0 { -y } else { y }
}

fn sin_cos_k(w: f32, s: &mut f32, c: &mut f32) {
    let a = w.abs();
    if a < 0.0001220703125 {
        *s = w;
        *c = 1.0 - (a * a) * 0.5;
        return;
    }
    *s = sin_k(w);
    *c = sin_k(a + 1.5707963705062866);
}

#[derive(Clone, Copy)]
struct Biquad {
    hp: bool,
    f: f32,
    q: f32,
    fs: f32,
    a: f32,
    b1: f32,
    b2: f32,
    x2: f32,
    x1: f32,
    y2: f32,
    y1: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self { hp: false, f: 0.0, q: 0.0, fs: 0.0, a: 0.0, b1: 0.0, b2: 0.0, x2: 0.0, x1: 0.0, y2: 0.0, y1: 0.0 }
    }
}

impl Biquad {
    fn init(&mut self, high_pass: bool) {
        self.hp = high_pass;
        self.f = 0.0;
        self.q = 0.0;
        self.fs = 0.0;
        self.design(100.0, 1.0, 44100.0);
        self.clear();
    }
    fn clear(&mut self) {
        self.x2 = 0.0;
        self.x1 = 0.0;
        self.y2 = 0.0;
        self.y1 = 0.0;
    }
    fn design(&mut self, nf: f32, nq: f32, nfs: f32) {
        if nf == self.f && nq == self.q && nfs == self.fs {
            return;
        }
        self.f = nf;
        self.q = nq;
        self.fs = nfs;
        let w = (self.f as f64 * TWO_PI / self.fs as f64) as f32;
        let (mut s, mut c) = (0.0f32, 0.0f32);
        sin_cos_k(w, &mut s, &mut c);
        let inv = 1.0 / (s + self.q);
        let den = s / self.q + 2.0;
        let na = if self.hp { (c + 1.0) / den } else { (1.0 - c) / den };
        let nb1 = (c * inv) * (self.q * -2.0);
        let nb2 = (self.q - s) * inv;
        self.a = tiny0(na);
        self.b1 = tiny0(nb1);
        self.b2 = tiny0(nb2);
    }
    fn tick(&mut self, x0: f32) -> f32 {
        let x = tiny0(x0);
        let t = if self.hp { (x - (self.x1 + self.x1)) + self.x2 } else { ((self.x1 + self.x1) + x) + self.x2 };
        let mut y = ((t * self.a) - (self.y1 * self.b1)) - (self.b2 * self.y2);
        y = tiny0(y);
        self.x2 = self.x1;
        self.y2 = self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// MFXTapeDelay.
#[derive(Clone)]
struct Worm {
    v: Vec<f32>,
    t: Vec<f64>,
    count: i32,
    ridx: i32,
}

impl Default for Worm {
    fn default() -> Self {
        Self { v: Vec::new(), t: Vec::new(), count: 0, ridx: 0 }
    }
}

#[derive(Clone)]
struct TapeDelay {
    len: usize,
    worms: [Worm; 2],
    w: usize,
    r: usize,
    gain: f32,
    fb: f32,
    lp: f32,
    hp: f32,
    s1: f32,
    s2: f32,
    rate: f64,
    pos: f64,
    minrate: f64,
}

impl Default for TapeDelay {
    fn default() -> Self {
        Self { len: 4, worms: [Worm::default(), Worm::default()], w: 0, r: 1, gain: 0.0, fb: 0.0, lp: 1.0, hp: 0.0, s1: 0.0, s2: 0.0, rate: 0.0, pos: 0.0, minrate: 0.25 }
    }
}

impl TapeDelay {
    fn init(&mut self, size: i32) {
        self.len = (size.max(4)) as usize;
        for wm in &mut self.worms {
            wm.v = vec![0.0f32; self.len + 0x100];
            wm.t = vec![0.0f64; self.len + 0x100];
            wm.count = 0;
            wm.ridx = 0;
        }
        self.w = 0;
        self.r = 1;
        self.gain = 0.0;
        self.fb = 0.0;
        self.lp = 1.0;
        self.hp = 0.0;
        self.s1 = 0.0;
        self.s2 = 0.0;
        self.rate = 0.0;
        self.pos = 0.0;
        self.minrate = 1.0 / self.len as f64;
    }
    fn reset(&mut self) {
        for wm in &mut self.worms {
            wm.v.fill(0.0);
            wm.t.fill(0.0);
            wm.count = 0;
            wm.ridx = 0;
        }
        self.s1 = 0.0;
        self.s2 = 0.0;
    }
    fn set_time(&mut self, d0: f64) {
        let d = d0.min(0.99).max(0.0);
        let m2 = 2.0 * (1.0 / self.len as f64);
        self.rate = 1.0 / ((d * (1.0 - m2) + m2) * self.len as f64);
    }
    fn tick(&mut self, x: f32) -> f32 {
        let r_lim = self.r;
        let mut out = 0.0f32;
        let p = self.pos;
        {
            let rb = &mut self.worms[r_lim];
            if rb.count != 0 {
                loop {
                    let i = rb.ridx;
                    if rb.count + 1 <= i {
                        break;
                    }
                    let ti = rb.t[(10 + i) as usize];
                    if p <= ti {
                        let mut fr = 0.0f64;
                        let t0 = rb.t[(9 + i) as usize] as f32;
                        let t1 = ti as f32;
                        if t0 < t1 {
                            fr = (p - t0 as f64) / (t1 as f64 - t0 as f64);
                        }
                        let v = (((rb.v[(10 + i) as usize] - rb.v[(9 + i) as usize]) as f64 * fr)
                            + rb.v[(9 + i) as usize] as f64) as f32;
                        if !(v < TINY9 && v > -TINY9) {
                            out = v;
                        }
                        break;
                    }
                    rb.ridx = i + 1;
                }
            }
        }
        let mut rt = self.rate.min(0.2).max(self.minrate);
        let y = (((out * self.fb) + (x * self.gain)) - self.s1) * self.lp + self.s1;
        let newpos = rt + p;
        self.pos = newpos;
        self.s1 = y;
        self.s2 = ((y - self.s2) * self.hp) + self.s2;
        let wv = y - self.s2;
        if newpos >= 1.0 {
            let (w_idx, r_idx) = (self.w, self.r);
            let c = self.worms[r_idx].count as usize;
            self.worms[w_idx].v[9] = self.worms[r_idx].v[9 + c];
            self.worms[w_idx].t[9] = self.worms[r_idx].t[9 + c] - 1.0;
            self.worms[w_idx].v[8] = self.worms[r_idx].v[8 + c];
            self.worms[w_idx].t[8] = self.worms[r_idx].t[8 + c] - 1.0;
            self.worms[w_idx].v[7] = self.worms[r_idx].v[7 + c];
            self.worms[w_idx].t[7] = self.worms[r_idx].t[7 + c] - 1.0;
            let wc = self.worms[w_idx].count as usize;
            self.worms[w_idx].v[10 + wc] = wv;
            self.worms[w_idx].t[10 + wc] = self.pos;
            self.worms[w_idx].ridx = 0;
            std::mem::swap(&mut self.w, &mut self.r);
            self.pos -= 1.0;
            let nw = self.w;
            self.worms[nw].count = 0;
            let _ = &mut rt;
        }
        let w_idx = self.w;
        let wb = &mut self.worms[w_idx];
        if 10 + wb.count as usize > 0 && (10 + wb.count as usize) < wb.v.len() {
            wb.v[10 + wb.count as usize] = wv;
            wb.t[10 + wb.count as usize] = self.pos;
            wb.count += 1;
        }
        out
    }
}

/// Output EQ band; band 0 low shelf, 1–3 peaking, 4 high shelf.
#[derive(Clone, Copy)]
struct EqBand {
    idx: usize,
    c: [f32; 5],
    s: [f32; 4],
}

impl Default for EqBand {
    fn default() -> Self {
        Self { idx: 0, c: [0.0; 5], s: [0.0; 4] }
    }
}

impl EqBand {
    fn clear(&mut self) {
        self.s = [0.0; 4];
    }
    fn design(&mut self, gain_db: f32, fs: f32) {
        const FREQ: [f32; 5] = [80.0, 220.0, 1200.0, 6000.0, 12000.0];
        const BWT: [f32; 5] = [1.0, 2.5, 2.799999952316284, 2.5, 2.0];
        let typ = if self.idx == 0 { 0 } else if self.idx == 4 { 2 } else { 1 };
        let f = FREQ[self.idx].max(0.0);
        let bw = BWT[self.idx].max(9.99999975e-05);
        let a = (10f64.powf((gain_db * 0.05000000074505806) as f64)) as f32;
        let mut w = (f as f64 * 6.283185 / fs as f64) as f32;
        w = w.min(3.0).max(0.0);
        let sn = (w as f64).sin() as f32;
        let sh = ((bw as f64 * 0.3465736 * w as f64 / sn as f64) as f32).sinh();
        let al2 = sh + sh;
        let alpha = (sn * al2) * 0.5;
        let beta = a.sqrt() * al2;
        let one = 1.0f32;
        let (b0, b1, b2, a0, a1, a2);
        if typ == 0 {
            let cs = (w as f64).cos() as f32;
            let k = sn * beta;
            let am1 = a - one;
            let ap1 = a + one;
            let t = am1 * cs;
            let u = ap1 - t;
            let v = t + ap1;
            b0 = (u + k) * a;
            b2 = (u - k) * a;
            b1 = (a + a) * (am1 - (ap1 * cs));
            a1 = (am1 * -2.0) - ((ap1 * cs) + (ap1 * cs));
            a0 = k + v;
            a2 = v - k;
        } else if typ == 2 {
            let cs = (w as f64).cos() as f32;
            let k = sn * beta;
            let am1 = a - one;
            let ap1 = a + one;
            let t = am1 * cs;
            let c2 = ap1 * cs;
            let p = t + ap1;
            let q = ap1 - t;
            b0 = (k + p) * a;
            b2 = (p - k) * a;
            a0 = q + k;
            b1 = ((c2 + am1) * a) * -2.0;
            let d = am1 - c2;
            a1 = d + d;
            a2 = q - k;
        } else {
            let aa = alpha * a;
            let ad = alpha / a;
            b0 = aa + one;
            a0 = ad + one;
            let cc = (w as f64).cos() as f32 * -2.0;
            a1 = cc;
            b1 = cc;
            a2 = one - ad;
            b2 = one - aa;
        }
        let inv = one / a0;
        let cs = [inv * b0, inv * b1, inv * b2, inv * a1, inv * a2];
        for i in 0..5 {
            self.c[i] = tiny0(cs[i]);
        }
    }
    fn tick(&mut self, x0: f32) -> f32 {
        let x = tiny0(x0);
        let mut y = ((((self.s[0] * self.c[1]) + (x * self.c[0])) + (self.c[2] * self.s[1])) - (self.s[2] * self.c[3])) - (self.c[4] * self.s[3]);
        y = tiny0(y);
        self.s[1] = self.s[0];
        self.s[3] = self.s[2];
        self.s[0] = x;
        self.s[2] = y;
        y
    }
}

/// GMS reverb (fxReverb). The early-reflection path is unreachable from GMS and is not built.
struct Reverb {
    pi: [i32; 18],
    buf: [Vec<f32>; 12],
    pre: Vec<f32>,
    len: [i32; 12],
    pos: [i32; 12],
    prepos: i32,
    prelen: i32,
    lastsize: i32,
    taps: [i32; 14],
    dirty: bool,
    fs: f32,
    lp: f32,
    hpx: f32,
    hpy: f32,
    dl: [f32; 2],
    dr: [f32; 2],
    tl_: f32,
    tr_: f32,
    lev: f32,
    gin: f32,
    hpk: f32,
    lpk: f32,
    ap1: f32,
    ap2: f32,
    tap1: f32,
    tap2: f32,
    decay: f32,
    shelf: f32,
    shk: f32,
    damp: f32,
    dry: f32,
    tank: f32,
    width: f32,
}

const REV_QA: [[f64; 2]; 18] = [
    [421.0, -360.5], [2981.0, 19.5], [216.0, 5.5], [250.0, 0.5], [99.0, 1.5], [100.0, 0.5],
    [28.0, 2.5], [1975.0, 25.5], [199.0, 1.5], [216.0, 5.5], [421.0, -360.5], [421.0, -360.5],
    [421.0, -360.5], [200.0, 0.5], [1.0, 0.5], [1.0, 0.5], [1.0, 0.5], [1.0, 0.5],
];
const REV_LINES: [i64; 12] = [142, 107, 379, 277, 672, 4453, 1800, 3720, 908, 4217, 2656, 3163];
const REV_TAPS0: [i64; 14] = [266, 2974, 1913, 2496, 1690, 187, 1566, 353, 3627, 1728, 3173, 1811, 335, 621];
const REV_TINY: f32 = 1e-30;

fn rev_floor_i(x: f32) -> i32 {
    let mut i = x as i32;
    if i as f64 != x as f64 && x < 0.0 {
        i -= 1;
    }
    i
}

fn rev_cdiv(a: i64, b: i64) -> i32 {
    (a / b) as i32
}

fn rev_db(i: i32) -> f32 {
    if i < -360 {
        0.0
    } else {
        (10f64.powf((i as f32 * 0.004999999888241291) as f64)) as f32
    }
}

impl Reverb {
    fn new() -> Self {
        Self {
            pi: [0; 18],
            buf: std::array::from_fn(|_| Vec::new()),
            pre: Vec::new(),
            len: [0; 12],
            pos: [0; 12],
            prepos: 0,
            prelen: 1,
            lastsize: 0,
            taps: [0; 14],
            dirty: true,
            fs: 44100.0,
            lp: 0.0,
            hpx: 0.0,
            hpy: 0.0,
            dl: [0.0; 2],
            dr: [0.0; 2],
            tl_: 0.0,
            tr_: 0.0,
            lev: -1000.0,
            gin: 0.0, hpk: 0.0, lpk: 1.0, ap1: 0.0, ap2: 0.0, tap1: 0.0, tap2: 0.0, decay: 0.0, shelf: 0.0, shk: 0.0, damp: 1.0, dry: 0.0, tank: 0.0, width: 0.0,
        }
    }
    fn setp(&mut self, i: usize, v: f32) {
        self.pi[i] = rev_floor_i(v * REV_QA[i][0] as f32 + REV_QA[i][1] as f32);
        self.dirty = true;
    }
    fn init(&mut self, rate: f32) {
        const PRESET: [f32; 18] = [
            0.8574821949005127, 0.018785642459988594, 0.16203702986240387, 0.0, 0.49494948983192444, 1.0,
            0.2857142984867096, 0.2405063360929489, 0.07035175710916519, 0.16203702986240387,
            0.8574821949005127, 0.7743467688560486, 0.5724465847015381, 0.5, 0.0, 0.0, 0.0, 0.0,
        ];
        self.fs = rate;
        let fsi = self.fs as i64;
        for i in 0..18 {
            self.setp(i, PRESET[i]);
        }
        for k in 0..12 {
            let n = (rev_cdiv(fsi * REV_LINES[k], 20000)).max(1) as usize;
            self.buf[k] = vec![REV_TINY; n];
            self.len[k] = n as i32;
            self.pos[k] = 0;
        }
        let predmax = rev_cdiv(fsi * 250, 1000);
        self.pre = vec![REV_TINY; predmax.max(1) as usize];
        self.prepos = 0;
        self.prelen = predmax.max(1);
        self.lastsize = 0;
        self.dirty = true;
        self.reset();
    }
    fn reset(&mut self) {
        for b in &mut self.buf {
            b.fill(REV_TINY);
        }
        self.pre.fill(REV_TINY);
        self.lp = 0.0;
        self.hpx = 0.0;
        self.hpy = 0.0;
        self.dl = [0.0; 2];
        self.dr = [0.0; 2];
        self.tl_ = 0.0;
        self.tr_ = 0.0;
        self.lev = -1000.0;
    }
    fn one_pole_lp(p: i32, fs: f32) -> f32 {
        if (p as f32) < 221.0 {
            let c = ((p as f32 * 628.3185424804688f32) / fs) as f64;
            let c = c.cos() as f32;
            let t = 2.0f32 - c;
            let s = ((t * t) - 1.0f32).sqrt();
            return 1.0f32 - (t - s);
        }
        1.0
    }
    fn recalc(&mut self) {
        let fsi = self.fs as i64;
        let one = 1.0f32;
        let p = self.pi;
        self.gin = if p[14] == 0 { rev_db(p[0]) } else { 0.0 };
        if (p[1] as f32) > 19.0 {
            let x = ((self.fs * 0.5).min(p[1] as f32) * 3.1415927410125732) / self.fs;
            let e = (x as f64).tan() as f32;
            self.hpk = (e - one) / (e + one);
        } else {
            self.hpk = 0.0;
        }
        self.lpk = Self::one_pole_lp(p[2], self.fs);
        self.prelen = (rev_cdiv(fsi * p[3] as i64, 1000)).max(1);
        self.prepos = ((self.prepos % self.prelen) + self.prelen) % self.prelen;
        let base = rev_cdiv(((p[4] + 15) as i64) * fsi, 115);
        for k in 0..12 {
            let mut lk = (rev_cdiv(base as i64 * REV_LINES[k], 20000)).max(1);
            lk = lk.min(self.buf[k].len() as i32);
            self.len[k] = lk;
            self.pos[k] %= lk;
        }
        for t in 0..14 {
            self.taps[t] = rev_cdiv(base as i64 * REV_TAPS0[t], 20000);
        }
        if p[4] != self.lastsize {
            self.lastsize = p[4];
            for k in 0..12 {
                let lk = self.len[k] as usize;
                self.buf[k][..lk].fill(0.0);
            }
        }
        let diff = p[5] as f32 * 0.01;
        let inv = one / self.fs;
        if diff != 0.0 {
            let e1 = (((self.len[0] + self.len[1]) as f32 * (-49.34111022949219f32 / diff)) * inv) as f64;
            self.ap1 = e1.exp() as f32;
            let e2 = (((-31.398887634277344f32 / diff) * (self.len[2] + self.len[3]) as f32) * inv) as f64;
            self.ap2 = e2.exp() as f32;
            let x = ((((self.len[4] + self.len[8]) as f32 * -3.4538776874542236f32) / self.fs) * (2.857142925262451f32 / diff)) as f64;
            self.tap1 = x.exp() as f32;
            let x = (((-3.4538776874542236f32 / self.fs) * (self.len[6] + self.len[10]) as f32) * (1.9607843160629272f32 / diff)) as f64;
            self.tap2 = x.exp() as f32;
        } else {
            self.ap1 = 0.0;
            self.ap2 = 0.0;
            self.tap1 = 0.0;
            self.tap2 = 0.0;
        }
        let tsum = ((self.len[9] + self.len[7] + self.len[5] + self.len[11]) as f32 / self.fs) * -6.907755374908447;
        let t60 = p[8] as f32 * 0.10000000149011612;
        self.decay = (((tsum / t60) as f64).exp() as f32 as f64).powf(0.25) as f32;
        let mut r = ((((10.0f32 / ((p[6] as f32 * t60))) * tsum) as f64).exp() as f32 as f64).powf(0.25) as f32;
        r /= self.decay;
        self.shelf = (r - one) * 0.5;
        let rm = r.min(one);
        let e = (((p[7] as f32 * 3.1415927410125732) / self.fs) as f64).tan() as f32;
        self.shk = (e - rm) / (rm + e);
        self.damp = Self::one_pole_lp(p[9], self.fs);
        self.dry = if p[15] == 0 { rev_db(p[10]) } else { 0.0 };
        self.tank = if p[17] == 0 { rev_db(p[12]) * 0.30000001192092896 } else { 0.0 };
        self.width = p[13] as f32 * 0.01;
        self.dirty = false;
    }
    fn ap(&mut self, k: usize, x: f32, c1: f32, c2: f32) -> f32 {
        let i = self.pos[k] as usize;
        let t = self.buf[k][i] - (c1 * x);
        self.buf[k][i] = (c2 * t) + x;
        self.pos[k] = if i > 0 { (i - 1) as i32 } else { self.len[k] - 1 };
        t
    }
    fn process(&mut self, inl: &[f32], inr: &[f32], outl: &mut [f32], outr: &mut [f32], n: usize) {
        if self.dirty {
            self.recalc();
        }
        let d = self.decay;
        let one = 1.0f32;
        let half = 0.5f32;
        let dd = one - d;
        let g41 = (dd * 0.6000000238418579) + d;
        let g42 = (dd * 0.25) + d;
        let g43 = (dd * 0.699999988079071) + d;
        let g56 = (dd * 0.20000000298023224) + d;
        let g44 = (dd * half) + d;
        let wrap = |i: i32, nn: i32| if i >= nn { i - nn } else { i };
        for s in 0..n {
            let xl = self.gin * inl[s];
            let xr = self.gin * inr[s];
            let m = ((xr + xl) * half) + REV_TINY;
            let l0 = ((m - self.lp) * self.lpk) + self.lp;
            self.lp = l0;
            let h = ((l0 - self.hpx) * self.hpk) + self.hpy;
            self.hpy = l0;
            self.hpx = h;
            let mut l = l0;
            if self.hpk != 0.0 {
                l = ((l - h) * half) + REV_TINY;
            }
            let mut t = self.ap(0, l, self.ap1, self.ap1);
            let mut u = self.ap(1, t, self.ap2, self.ap1);
            t = self.ap(2, u, self.ap1, self.ap1);
            u = self.ap(3, t, self.ap2, self.ap1);
            let pv = self.pre[self.prepos as usize];
            self.pre[self.prepos as usize] = u;
            self.prepos = if self.prepos > 0 { self.prepos - 1 } else { self.prelen - 1 };
            let tin = pv + 9.99999968e-21f32;
            // tank, left half
            let mut v = self.buf[11][self.pos[11] as usize] * d;
            let s2 = ((v - self.dl[1]) * self.shk) + self.dl[0];
            self.dl[0] = v;
            self.dl[1] = s2;
            let mut w = (((((s2 + v) * self.shelf) + v) + tin) - self.tl_) * self.damp;
            w += self.tl_;
            self.tl_ = w;
            u = self.ap(4, w, self.tap1, self.tap1);
            {
                let i = self.pos[5] as usize;
                let mut o = self.buf[5][i];
                self.buf[5][i] = u;
                self.pos[5] = if i > 0 { (i - 1) as i32 } else { self.len[5] - 1 };
                o *= d;
                u = self.ap(6, o, self.tap2, self.tap2);
            }
            {
                let i0 = self.pos[7] as usize;
                self.buf[7][i0] = u;
                let i = if i0 > 0 { i0 - 1 } else { (self.len[7] - 1) as usize };
                self.pos[7] = i as i32;
                v = self.buf[7][i] * d;
            }
            let s2r = ((v - self.dr[1]) * self.shk) + self.dr[0];
            self.dr[0] = v;
            self.dr[1] = s2r;
            let mut wr = (((((s2r + v) * self.shelf) + v) + tin) - self.tr_) * self.damp;
            wr += self.tr_;
            self.tr_ = wr;
            u = self.ap(8, wr, self.tap1, self.tap1);
            {
                let i = self.pos[9] as usize;
                let mut o = self.buf[9][i];
                self.buf[9][i] = u;
                self.pos[9] = if i > 0 { (i - 1) as i32 } else { self.len[9] - 1 };
                o *= d;
                u = self.ap(10, o, self.tap2, self.tap2);
            }
            {
                let i = self.pos[11] as usize;
                self.buf[11][i] = u;
                self.pos[11] = if i > 0 { (i - 1) as i32 } else { self.len[11] - 1 };
            }
            let at = |buf: &[Vec<f32>], pos: &[i32; 12], len: &[i32; 12], line: usize, tap: i32| {
                buf[line][wrap(tap + pos[line], len[line]) as usize]
            };
            let fa = at(&self.buf, &self.pos, &self.len, 9, self.taps[0]);
            let fb = at(&self.buf, &self.pos, &self.len, 9, self.taps[1]);
            let fc = at(&self.buf, &self.pos, &self.len, 10, self.taps[2]);
            let fd = at(&self.buf, &self.pos, &self.len, 11, self.taps[3]);
            let fe = at(&self.buf, &self.pos, &self.len, 5, self.taps[4]);
            let ff = at(&self.buf, &self.pos, &self.len, 6, self.taps[5]);
            let fg = at(&self.buf, &self.pos, &self.len, 7, self.taps[6]);
            let f7 = at(&self.buf, &self.pos, &self.len, 5, self.taps[8]);
            let f8 = at(&self.buf, &self.pos, &self.len, 5, self.taps[7]);
            let f9 = at(&self.buf, &self.pos, &self.len, 6, self.taps[9]);
            let f10 = at(&self.buf, &self.pos, &self.len, 7, self.taps[10]);
            let f11 = at(&self.buf, &self.pos, &self.len, 9, self.taps[11]);
            let f12 = at(&self.buf, &self.pos, &self.len, 10, self.taps[12]);
            let f13 = at(&self.buf, &self.pos, &self.len, 11, self.taps[13]);
            let mut tl = (((fa - (g42 * fb)) - (g43 * fc)) - (g56 * fd)) + (g41 * fe);
            tl = (tl + ff) + (g44 * fg);
            let mut tr = ((((g42 * f7) + f8) - (g43 * f9)) - (g56 * f10)) - (g41 * f11);
            tr = (tr + f12) + (g44 * f13);
            if self.lev < -99.0 {
                self.lev = self.tank;
            }
            self.lev = ((self.tank - self.lev) * 0.00100000005) + self.lev;
            let a = (self.lev * tl) + 0.0;
            let b = (self.lev * tr) + 0.0;
            let sm = b + a;
            let df = (a - b) * self.width;
            outl[s] = ((xl * self.dry) + (df + sm)) + outl[s];
            outr[s] = ((xr * self.dry) + (sm - df)) + outr[s];
        }
    }
}

const RATE_STEPS: [f32; 9] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0];

/// One effect object (kind k).
struct Fx {
    kind: i32,
    fs: f32,
    x: f32,
    y: f32,
    rate: f32,
    amount: f32,
    shape: i32,
    off: bool,
    phase: f64,
    inc: f64,
    period: f32,
    fade: f32,
    active: i32,
    tail: i32,
    flt: [Biquad; 8],
    hpf: [Biquad; 8],
    hold: f32,
    hold_l: f32,
    hold_r: f32,
    aps: [f32; 12],
    apfb_l: f32,
    apfb_r: f32,
    xs: f32,
    eq_on: bool,
    eq_gain: [f32; 5],
    eq_dirty: [bool; 5],
    eq_l: [EqBand; 5],
    eq_r: [EqBand; 5],
    dl: Vec<TapeDelay>,
    rev: Option<Reverb>,
    cl: Vec<f32>,
    cr: Vec<f32>,
}

impl Fx {
    fn new(kind: i32, rate_hz: f64) -> Self {
        let mut f = Self {
            kind,
            fs: rate_hz as f32,
            x: 0.0, y: 0.0, rate: 1.0, amount: 0.0, shape: 0, off: false,
            phase: 0.0, inc: 0.0, period: 0.0, fade: 0.0, active: 0, tail: 0,
            flt: [Biquad::default(); 8],
            hpf: [Biquad::default(); 8],
            hold: 0.0, hold_l: 0.0, hold_r: 0.0,
            aps: [0.0; 12], apfb_l: 0.0, apfb_r: 0.0, xs: -1.0,
            eq_on: false, eq_gain: [0.0; 5], eq_dirty: [true; 5],
            eq_l: [EqBand::default(); 5],
            eq_r: [EqBand::default(); 5],
            dl: Vec::new(), rev: None, cl: Vec::new(), cr: Vec::new(),
        };
        for b in &mut f.flt {
            b.init(false);
        }
        for b in &mut f.hpf {
            b.init(true);
        }
        for i in 0..5 {
            f.eq_l[i].idx = i;
            f.eq_r[i].idx = i;
            f.eq_l[i].clear();
            f.eq_r[i].clear();
        }
        let make = |count: usize, size: i32| -> Vec<TapeDelay> {
            (0..count).map(|_| { let mut d = TapeDelay::default(); d.init(size); d }).collect()
        };
        if kind == 6 {
            f.dl = make(2, (f.fs * 1.5) as i32);
        } else if kind == 8 {
            f.dl = make(2, (f.fs as f64 * 0.002) as i32);
        } else if kind == 2 {
            f.dl = make(6, (f.fs as f64 * 0.002) as i32);
        }
        if kind == 7 {
            let mut r = Reverb::new();
            r.init(44100.0);
            f.rev = Some(r);
            f.cl = vec![0.0; MAX_CHUNK];
            f.cr = vec![0.0; MAX_CHUNK];
        }
        f.reset();
        f
    }
    fn reset(&mut self) {
        for d in &mut self.dl {
            d.reset();
        }
        self.aps = [0.0; 12];
        self.apfb_l = 0.0;
        self.apfb_r = 0.0;
        self.xs = -1.0;
        if let Some(r) = &mut self.rev {
            r.reset();
        }
        self.hold = 0.0;
        self.hold_l = 0.0;
        for i in 0..6 {
            self.flt[i].clear();
            self.hpf[i].clear();
        }
        for i in 0..5 {
            self.eq_l[i].clear();
            self.eq_r[i].clear();
            self.eq_dirty[i] = true;
        }
        self.phase = 0.0;
        self.fade = 0.0;
        self.tail = 0;
        self.active = 0;
    }
    fn lfo(&mut self) -> f32 {
        let p = self.inc + self.phase;
        let pf = p - p.trunc();
        if self.shape == 0 {
            let v = (self.phase * TWO_PI).sin() as f32;
            self.phase = pf;
            return v * self.amount;
        }
        self.phase = pf;
        let mut v = pf as f32;
        if self.shape == 1 {
            v += v;
            if 1.0 < v {
                return (2.0 - v) * self.amount;
            }
        } else if self.shape != 2 {
            v = if 0.5 < v { 1.0 } else { 0.0 };
            return v * self.amount;
        }
        v * self.amount
    }
    fn block_phase(&mut self, n: usize) {
        let d = (n as f64 - 1.0) * self.inc + self.phase;
        self.phase = d - d.trunc();
    }
    fn fade_step(&mut self) -> f32 {
        self.fade = (((if self.off { 0.0 } else { 1.0 }) - self.fade) * 0.01) + self.fade;
        self.fade
    }
    fn running(&self) -> bool {
        !self.off || self.fade >= 0.0001
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, tempo: f32) {
        if !(self.fs >= 1.0 && tempo >= 1.0) {
            return;
        }
        let per = (self.rate * 60.0) / tempo;
        self.active = 0;
        self.period = per;
        self.inc = if per == 0.0 { 0.0 } else { (1.0f32 / (self.fs * per)) as f64 };
        match self.kind {
            6 => self.delay(l, r, n),
            4 => self.lphp(l, r, n, false),
            5 => self.lphp(l, r, n, true),
            7 => self.reverb(l, r, n),
            0 => self.dist(l, r, n),
            1 => self.crush(l, r, n),
            2 => self.flanger(l, r, n),
            9 => self.trancer(l, r, n),
            3 => self.phaser(l, r, n),
            8 => self.panner(l, r, n),
            _ => {}
        }
        if self.eq_on {
            self.eq(l, r, n);
        }
    }
    fn dist(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if !self.running() {
            return;
        }
        self.active = 1;
        let mut d = self.lfo() + self.x;
        d = clamp01(d);
        self.block_phase(n);
        let d2 = d * d;
        let kk = (d2 * d2) * 1024.0;
        let g = 0.5 / (1.0 / (kk + 1.0));
        let fc = powf32(2.0, (self.y * 4.28000020980835) + 10.0);
        self.flt[0].design(fc, 0.99, self.fs);
        self.flt[1].design(fc, 0.99, self.fs);
        for i in 0..n {
            let mut fd = self.fade_step();
            let v = l[i];
            let s = (v / ((v.abs() * kk) + 1.0)) * g;
            l[i] = (self.flt[0].tick(s) * fd) + ((1.0 - fd) * v);
            let v = r[i];
            fd = self.fade;
            let s = (v / ((v.abs() * kk) + 1.0)) * g;
            r[i] = (self.flt[1].tick(s) * fd) + ((1.0 - fd) * v);
        }
    }
    fn crush(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if !self.running() {
            return;
        }
        self.active = 1;
        let mut c = (1.0 - self.x) + self.lfo();
        c = c.max(0.0);
        self.block_phase(n);
        c = c.min(1.0);
        let hl = ((c * c) * 64.0) + 3.0;
        let fc = powf32(2.0, (self.y * 4.28000020980835) + 10.0);
        self.flt[0].design(fc, 0.99, self.fs);
        self.flt[1].design(fc, 0.99, self.fs);
        let fs = self.fs;
        let _ = fs;
        for i in 0..n {
            let mut h = self.hold;
            let vl;
            if 0.0 < h {
                vl = self.hold_l;
            } else {
                vl = l[i];
                self.hold_l = vl;
                self.hold_r = r[i];
                h = hl;
            }
            self.hold = h - 1.0;
            let mut fd = self.fade_step();
            l[i] = ((1.0 - fd) * l[i]) + (fd * self.flt[0].tick(vl));
            fd = self.fade;
            let hr = self.hold_r;
            r[i] = ((1.0 - fd) * r[i]) + (fd * self.flt[1].tick(hr));
        }
    }
    fn lphp(&mut self, l: &mut [f32], r: &mut [f32], n: usize, high: bool) {
        if !self.running() {
            return;
        }
        self.active = 1;
        let mut v = self.lfo() + self.x;
        let q = ((self.y * self.y) + (self.y * self.y)) + 1.0;
        v = clamp01(v);
        self.block_phase(n);
        let fc = if high {
            powf32(2.0, (v * 7.423999786376953) + 5.0)
        } else {
            powf32(2.0, (v * 8.279999732971191) + 6.0)
        };
        if high {
            for b in &mut self.hpf {
                b.design(fc, q, self.fs);
            }
        } else {
            for b in &mut self.flt {
                b.design(fc, q, self.fs);
            }
        }
        for i in 0..n {
            let fd = self.fade_step();
            let fade = self.fade;
            if high {
                let t = self.hpf[2].tick(l[i]);
                let t = self.hpf[1].tick(t);
                let t = self.hpf[0].tick(t);
                l[i] = ((1.0 - fd) * l[i]) + (fade * t);
                let t = self.hpf[6].tick(r[i]);
                let t = self.hpf[5].tick(t);
                let t = self.hpf[4].tick(t);
                r[i] = ((1.0 - fade) * r[i]) + (fade * t);
            } else {
                let t = self.flt[2].tick(l[i]);
                let t = self.flt[1].tick(t);
                let t = self.flt[0].tick(t);
                l[i] = ((1.0 - fd) * l[i]) + (fade * t);
                let t = self.flt[6].tick(r[i]);
                let t = self.flt[5].tick(t);
                let t = self.flt[4].tick(t);
                r[i] = ((1.0 - fade) * r[i]) + (fade * t);
            }
        }
    }
    fn phaser(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if !self.running() {
            return;
        }
        self.active = 1;
        let h = 0.5f32 / self.fs;
        let lo = (h as f64 * 100.0) as f32;
        let hi = (h as f64 * 40000.0) as f32;
        let rng = hi - lo;
        let fb = powf32(self.y * 0.6000000238418579, 0.3333333432674408) * 0.9800000190734863;
        let mut tgt = self.x * self.x;
        tgt = tgt.max(9.99999975e-06);
        if self.xs < 0.0 {
            self.xs = tgt;
        }
        for i in 0..n {
            self.fade_step();
            let s = self.xs;
            let lv = self.lfo();
            let mut w = ((s + ((lv * s) * 0.5)) * rng) + lo;
            w = w.min(0.49900001287460327);
            if (w as f64) < 0.001 {
                w = 0.00100000005;
            }
            let a = (1.0 - w) / (w + 1.0);
            self.xs = ((tgt - s) as f64 * 0.001 + s as f64) as f32;
            let mut u = (l[i] - 9.99999997e-07) + (fb * self.apfb_l);
            let mut pr = a * u;
            for k in 0..6 {
                let t = self.aps[k] - pr;
                pr = t * a;
                self.aps[k] = pr + u;
                u = t;
            }
            self.apfb_l = u;
            let out_l = u;
            u = (r[i] - 9.99999997e-07) + (fb * self.apfb_r);
            pr = a * u;
            for k in 6..12 {
                let t = self.aps[k] - pr;
                pr = t * a;
                self.aps[k] = pr + u;
                u = t;
            }
            self.apfb_r = u;
            let fade = self.fade;
            l[i] = (out_l * fade) + l[i];
            r[i] = (u * fade) + r[i];
        }
    }
    fn trancer(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if self.off {
            return;
        }
        self.active = 1;
        if !(0.0 < self.rate) {
            return;
        }
        let dep = 1.0 - (self.y * self.y);
        let sh = (((1.0 - self.x) * (1.0 - self.x)) * 50.0) + 1.0;
        for i in 0..n {
            let p = self.phase;
            let v;
            if 0.009999999776482582 <= p {
                let mut v1 = ((p - 0.009999999776482582) * 1.0101010003706326) as f32;
                v1 = v1 * v1;
                v1 = (v1 * v1) * sh;
                v1 = v1.min(1.0);
                v = 1.0 - v1;
            } else {
                v = (p * 100.00000223517424) as f32;
            }
            self.hold = ((v - self.hold) * 0.01) + self.hold;
            let g = 1.0 - (self.hold * dep);
            let q = p + self.inc;
            self.phase = q - q.trunc();
            l[i] = g * l[i];
            r[i] = g * r[i];
        }
    }
    fn delay(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if self.off && self.tail < 0 {
            return;
        }
        self.active = 1;
        let mut dt = self.period * 0.6666666865348816;
        if (dt as f64) < 0.01 {
            dt = 0.00999999978;
        }
        let y2 = self.y + self.y;
        let lpv = y2.min(1.0);
        let hpv = (y2 - 1.0).max(0.0);
        let xx = self.x * self.x;
        for d in &mut self.dl {
            d.lp = lpv * lpv;
            d.hp = hpv * hpv;
            d.fb = xx;
            d.set_time(dt as f64);
        }
        let thr = 9.99999975e-05f32;
        for i in 0..n {
            let fd = self.fade_step();
            let g = fd * xx;
            self.dl[0].gain = g;
            self.dl[1].gain = g;
            let a = self.dl[0].tick(l[i]);
            let b = self.dl[1].tick(r[i]);
            if thr < a.abs() || thr < b.abs() || thr < l[i].abs() || thr < r[i].abs() {
                self.tail = (self.fs * 1.5) as i32;
            } else {
                self.tail -= 1;
            }
            l[i] = a + l[i];
            r[i] = b + r[i];
        }
    }
    fn flanger(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if !self.running() {
            return;
        }
        self.active = 1;
        let fbv = self.y * -0.5;
        let base = 1.0 - self.x;
        for d in &mut self.dl {
            d.fb = fbv;
        }
        for i in 0..n {
            let xl = l[i];
            let xr = r[i];
            let lv = self.lfo();
            self.fade_step();
            let g = -self.fade;
            for d in &mut self.dl {
                d.set_time((base - lv) as f64);
                d.gain = g;
            }
            let a = self.dl[2].tick(xl);
            let a = self.dl[1].tick(a);
            let a = self.dl[0].tick(a);
            let b = self.dl[5].tick(xr);
            let b = self.dl[4].tick(b);
            let b = self.dl[3].tick(b);
            l[i] = a + l[i];
            r[i] = b + r[i];
        }
    }
    fn panner(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if self.off && !(0 < self.tail) {
            return;
        }
        self.active = 1;
        for d in &mut self.dl {
            d.fb = 0.0;
            d.gain = 1.0;
        }
        for i in 0..n {
            let mut v = self.lfo() + self.x;
            v += v;
            let mut a = v - 1.0;
            self.dl[0].set_time(clamp01(a) as f64);
            self.dl[1].set_time(clamp01(1.0 - v) as f64);
            a *= self.y;
            let gl = clamp01((1.0 - a) + (1.0 - a));
            let inp = gl * l[i];
            l[i] = self.dl[0].tick(inp);
            let gr = clamp01((a + a) + 2.0);
            let inp = gr * r[i];
            r[i] = self.dl[1].tick(inp);
        }
    }
    fn reverb(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if self.off && self.tail < 1 {
            return;
        }
        self.active = 1;
        let tgt = if self.off { 0.0 } else { 1.0 };
        for i in 0..n {
            self.fade = ((tgt - self.fade) * 0.01) + self.fade;
            self.cl[i] = self.fade * l[i];
            self.cr[i] = self.fade * r[i];
        }
        let x3 = ((self.x * self.x) * self.x) * 0.75;
        if let Some(rev) = &mut self.rev {
            rev.setp(9, self.y * self.y);
            rev.setp(8, x3);
            rev.setp(12, (x3 * 0.30000001192092896) + 0.5);
            rev.setp(2, 1.0);
            rev.setp(1, 0.10000000149011612);
            rev.setp(5, 1.0);
            rev.setp(4, 1.0);
            rev.setp(3, 0.0);
            rev.setp(10, 0.0);
            rev.setp(16, 1.0);
            let cl = std::mem::take(&mut self.cl);
            let cr = std::mem::take(&mut self.cr);
            rev.process(&cl, &cr, l, r, n);
            self.cl = cl;
            self.cr = cr;
        }
        let thr = 9.99999975e-05f32;
        let full = (self.fs * 0.25) as i32;
        for i in 0..n {
            if thr < l[i].abs() || thr < r[i].abs() {
                self.tail = full;
            } else {
                self.tail -= 1;
            }
        }
    }
    fn eq(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        self.active = 1;
        for b in 0..5 {
            if self.eq_dirty[b] {
                self.eq_dirty[b] = false;
                let g = (self.eq_gain[b] - 0.5) * 24.0;
                self.eq_l[b].design(g, self.fs);
                self.eq_r[b].design(g, self.fs);
            }
            for i in 0..n {
                l[i] = self.eq_l[b].tick(l[i]);
                r[i] = self.eq_r[b].tick(r[i]);
            }
        }
    }
    fn set_eq(&mut self, gains: &[f32], on: bool) {
        self.eq_on = on;
        if !on {
            return;
        }
        for b in 0..5 {
            let g = clamp01(gains[b]);
            if g != self.eq_gain[b] {
                self.eq_dirty[b] = true;
            }
            self.eq_gain[b] = g;
        }
    }
}

// ------------------------------------------------------------------------------------------------------- engine

#[derive(Clone)]
struct Voice {
    active: bool,
    released: bool,
    rendered: bool,
    flag_rand: bool,
    note: i32,
    notep: i32,
    counter: u64,
    vel: f32,
    pitch: f32,
    e_amp: f32,
    amp_t: f32,
    amp_c: f32,
    amp_cd: f32,
    amp_s: f32,
    e1: f32,
    e1t: f32,
    e1c: f32,
    e1cd: f32,
    e2: f32,
    e2t: f32,
    e2c: f32,
    e2cd: f32,
    lvl: f32,
    lvl_t: f32,
    y: [[f32; 4]; 2],
    kt: f32,
    res: f32,
    amt_e1: f32,
    amt_e2: f32,
    amt_l1: f32,
    amt_l2: f32,
    lv1: f32,
    lv2: f32,
    ph1: [u32; 16],
    phm: [u32; 16],
    ph2: [u32; 16],
    ph3: [u32; 16],
    inc1: [u32; 16],
    incm: [u32; 16],
    inc2: [u32; 16],
    inc3: [u32; 16],
    g: [[f32; 16]; 8],
    tab: [i32; 3],
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            active: false, released: false, rendered: false, flag_rand: false,
            note: -1, notep: 0, counter: 0, vel: 0.0, pitch: 0.0,
            e_amp: 0.0, amp_t: 0.0, amp_c: 0.0, amp_cd: 0.0, amp_s: 0.0,
            e1: 0.0, e1t: 0.0, e1c: 0.0, e1cd: 0.0, e2: 0.0, e2t: 0.0, e2c: 0.0, e2cd: 0.0,
            lvl: 0.0, lvl_t: 0.0, y: [[0.0; 4]; 2],
            kt: 0.0, res: 0.0, amt_e1: 0.0, amt_e2: 0.0, amt_l1: 0.0, amt_l2: 0.0, lv1: 0.0, lv2: 0.0,
            ph1: [0; 16], phm: [0; 16], ph2: [0; 16], ph3: [0; 16],
            inc1: [0; 16], incm: [0; 16], inc2: [0; 16], inc3: [0; 16],
            g: [[0.0; 16]; 8], tab: [511; 3],
        }
    }
}

struct Engine {
    fs: f64,
    p: [f32; PARAM_COUNT],
    tabs: [Arc<Tables>; 3],
    vel_tab: [f32; 128],
    velsrc: f32,
    last_note: f32,
    bend: f32,
    counter: u64,
    lfo_ph: [f32; 2],
    lfo_inc: [f32; 2],
    cut_s: f32,
    cut_raw: f32,
    mod_s: f32,
    mg_l: f32,
    mg_r: f32,
    maxpoly: i32,
    npoly2: i32,
    tempo: f32,
    playing: bool,
    songpos: f64,
    rng: Rng,
    voices: Vec<Voice>,
    fx: Vec<Fx>,
    fx_on: bool,
    last_active: bool,
    dst_e1: i32,
    dst_e2: i32,
    dst_l1: i32,
    dst_l2: i32,
    shp_l1: i32,
    shp_l2: i32,
    u: i32,
    ftype: i32,
    kind: i32,
    ph2ofs: u32,
    buf_cut: [f32; MAX_CHUNK],
    buf_mod: [f32; MAX_CHUNK],
    buf_l1: [f32; MAX_CHUNK],
    buf_l2: [f32; MAX_CHUNK],
    ampb: [f32; MAX_CHUNK],
    cutv: [f32; MAX_CHUNK],
    lvlb: [f32; MAX_CHUNK],
    modb: [f32; MAX_CHUNK],
    vb_l: [f32; MAX_CHUNK],
    vb_r: [f32; MAX_CHUNK],
}

impl Engine {
    fn new() -> Self {
        Self {
            fs: 44100.0, p: [0.0; PARAM_COUNT],
            tabs: [zero_tables(), zero_tables(), zero_tables()],
            vel_tab: [0.0; 128], velsrc: 0.0, last_note: -1.0, bend: 0.0, counter: 1,
            lfo_ph: [0.0; 2], lfo_inc: [0.0; 2], cut_s: -1.0, cut_raw: 0.0, mod_s: -1.0,
            mg_l: -1.0, mg_r: -1.0, maxpoly: VOICE_COUNT as i32, npoly2: VOICE_COUNT as i32,
            tempo: 140.0, playing: false, songpos: 0.0, rng: Rng { s: 0 },
            voices: Vec::new(), fx: Vec::new(), fx_on: true, last_active: false,
            dst_e1: 0, dst_e2: 0, dst_l1: 0, dst_l2: 0, shp_l1: 0, shp_l2: 0, u: 1, ftype: 0, kind: 0, ph2ofs: 0,
            buf_cut: [0.0; MAX_CHUNK], buf_mod: [0.0; MAX_CHUNK], buf_l1: [0.0; MAX_CHUNK], buf_l2: [0.0; MAX_CHUNK],
            ampb: [0.0; MAX_CHUNK], cutv: [0.0; MAX_CHUNK], lvlb: [0.0; MAX_CHUNK], modb: [0.0; MAX_CHUNK],
            vb_l: [0.0; MAX_CHUNK], vb_r: [0.0; MAX_CHUNK],
        }
    }
    fn init(&mut self, rate: f64, with_fx: bool) {
        self.fs = rate;
        self.voices = vec![Voice::default(); VOICE_COUNT];
        self.rng.s = 0;
        let nres = if self.fs == 44100.0 { 2 } else { 3 };
        self.rng.skip(((nres - 1) * VOICE_COUNT * 16 * 93) as u64);
        for idx in 0..self.voices.len() {
            let mut v = self.voices[idx].clone();
            self.reset_voice(&mut v);
            self.voices[idx] = v;
        }
        self.vel_tab = [0.0; 128];
        self.velsrc = 0.0;
        self.counter = 1;
        self.last_note = -1.0;
        self.lfo_ph = [0.0; 2];
        self.lfo_inc = [0.0; 2];
        self.cut_s = -1.0;
        self.cut_raw = 0.0;
        self.mod_s = -1.0;
        self.bend = 0.0;
        self.mg_l = -1.0;
        self.mg_r = -1.0;
        self.maxpoly = VOICE_COUNT as i32;
        self.npoly2 = VOICE_COUNT as i32;
        self.playing = false;
        self.songpos = 0.0;
        self.fx_on = with_fx;
        self.fx = Vec::new();
        if with_fx {
            self.fx = (0..10).map(|k| Fx::new(k, self.fs)).collect();
        }
        self.last_active = false;
    }
    fn raw(&self, i: i32) -> f32 {
        if i >= 0 && (i as usize) < PARAM_COUNT { self.p[i as usize] } else { 0.0 }
    }
    fn par(&self, i: i32) -> f32 {
        let mut v = self.raw(i);
        const ROWS: [[i32; 2]; 3] = [[199, 198], [202, 201], [204, 203]];
        let src = [self.velsrc, 0.0, 0.0];
        for r in 0..3 {
            let d = self.raw(ROWS[r][0]);
            if d != 0.0 && matrix_hit(i, i32(d as f64)) {
                let a = self.raw(ROWS[r][1]);
                v = (((a - 0.5) + a) - 0.5) * src[r] + v;
                if v <= 0.0 {
                    v = 0.0;
                }
                if 1.0 <= v {
                    v = 1.0;
                }
            }
        }
        v
    }
    fn transposed(&self, note: i32) -> i32 {
        let n2 = note - i32((self.par(2) * -48.0 + 24.0) as f64);
        n2 + (i32((self.par(44) * -4.0) as f64) + 2) * -12
    }
    fn note_on(&mut self, note: i32, vel7: i32) {
        self.vel_tab[note as usize] = vel7 as f32 * 0.007874015718698502;
        if vel7 == 0 {
            self.note_off(note);
            return;
        }
        self.velsrc = self.vel_tab[note as usize];
        let mut v_idx: Option<usize> = None;
        if self.par(40) == 0.0 {
            let lim = self.npoly2.min(self.maxpoly).max(0) as usize;
            for k in 0..lim {
                if !self.voices[k].active {
                    v_idx = Some(k);
                }
            }
            if v_idx.is_none() {
                let mut best = 0xefffffffu64;
                for k in 0..lim {
                    let c = self.voices[k].counter;
                    if c < best {
                        v_idx = Some(k);
                    }
                    if best > c {
                        best = c;
                    }
                }
            }
            let Some(idx) = v_idx else { return };
            let notep = self.transposed(note);
            let v = &mut self.voices[idx];
            v.note = note;
            v.notep = notep;
            v.vel = self.velsrc;
            v.counter = self.counter;
            self.counter += 1;
            let mut vclone = v.clone();
            self.start(&mut vclone);
            self.voices[idx] = vclone;
            self.last_note = self.voices[idx].notep as f32;
        } else {
            let notep = self.transposed(note);
            self.voices[0].note = note;
            self.voices[0].notep = notep;
            self.voices[0].vel = self.velsrc;
            self.voices[0].counter = self.counter;
            self.counter += 1;
            let mut vclone = self.voices[0].clone();
            self.start(&mut vclone);
            self.voices[0] = vclone;
            self.last_note = self.voices[0].notep as f32;
        }
    }
    fn start(&mut self, v: &mut Voice) {
        v.active = true;
        v.released = false;
        v.lv1 = 0.0;
        v.lv2 = 0.0;
        let p8 = self.par(8);
        v.lvl_t = p8 * p8;
        if v.lvl < 0.0 {
            v.lvl = v.lvl_t;
        }
        let p5 = self.par(5);
        let p4 = self.par(4);
        let p5s = p5 * p5;
        let dec = (p5s * p5s * 50.0) as f64 + 0.001;
        let att = (8.82 / (((p4 * p4 * p4 * 50.0) as f64 + 0.001) * self.fs)) as f32;
        v.amp_cd = (8.82 / (dec * self.fs)) as f32;
        v.amp_s = self.par(6);
        v.amp_c = att;
        v.amp_t = 5.0;
        for e in 1..=2 {
            let x = self.par(21 + e) * 0.800000011920929 + 0.20000000298023224;
            let a = self.par(19 + e);
            let ca = (8.82 / (((a * a * a * a * a * 300.0) as f64 + 0.001) * self.fs)) as f32;
            let cd = (8.82 / (((x * x * x * x * (x * 70.0)) as f64 + 0.001) * self.fs)) as f32;
            if e == 1 {
                v.e1t = 5.0;
                v.e1c = ca;
                v.e1 = 0.0;
                v.e1cd = cd;
            } else {
                v.e2t = 5.0;
                v.e2c = ca;
                v.e2 = 0.0;
                v.e2cd = cd;
            }
        }
        if self.par(11) != 0.0 && self.last_note != -1.0 {
            v.pitch = self.last_note;
        }
        if self.par(47) != 0.0 {
            let m = self.par(46) * 4.0;
            for k in 0..16 {
                let ph = phase_ofs(0, k as f32 * m);
                v.ph1[k] = ph;
                v.phm[k] = ph;
                v.ph2[k] = ph;
                v.ph3[k] = ph;
            }
            v.flag_rand = false;
        } else {
            v.flag_rand = self.par(53) != 0.0;
        }
        if self.par(26) != 0.0 {
            self.lfo_ph[0] = 0.0;
        }
        if self.par(27) != 0.0 {
            self.lfo_ph[1] = 0.0;
        }
    }
    fn note_off(&mut self, note: i32) {
        self.vel_tab[note as usize] = 0.0;
        let x = (self.par(7) as f64 * 0.55 + 0.1) as f32;
        let c = (8.82 / (((x * x * x * 25.0) as f64 + 0.001) * self.fs)) as f32;
        for v in &mut self.voices {
            if v.note == note && v.active {
                v.amp_c = c;
                v.released = true;
                v.amp_t = 0.0;
            }
        }
    }
    fn reset_voice(&mut self, v: &mut Voice) {
        v.active = false;
        v.released = false;
        v.note = -1;
        v.y = [[0.0; 4]; 2];
        v.lvl = -1.0;
        v.lvl_t = 1.0;
        v.e_amp = 0.0;
        v.e1 = 0.0;
        v.e2 = 0.0;
        for k in 0..16 {
            let r = self.rng.next();
            v.ph1[k] = r;
            v.phm[k] = r;
            self.rng.skip(30);
            v.ph2[k] = self.rng.next();
            self.rng.skip(30);
            v.ph3[k] = self.rng.next();
            self.rng.skip(30);
        }
    }
    fn any_active(&self) -> bool {
        self.voices.iter().any(|v| v.active)
    }
    fn process(&mut self, n: usize, lr: &[[f32; 2]; 128], ptab: &[f32; 128], out_l: &mut [f32], out_r: &mut [f32]) {
        out_l[..n].fill(0.0);
        out_r[..n].fill(0.0);
        let any_voice = self.f5f00(n, lr, ptab, out_l, out_r);
        let mut active = any_voice;
        if self.fx_on {
            let mut act = any_voice;
            for fi in 0..self.fx.len() {
                if !act && fi < self.fx.len() {
                    // (the C++ sets f.off = true when not act; see below)
                }
                if !act {
                    self.fx[fi].off = true;
                }
                let tempo = self.tempo;
                self.fx[fi].process(out_l, out_r, n, tempo);
                act = act || self.fx[fi].active != 0;
            }
            active = act || active;
        }
        self.last_active = active;
        let vol = db2lin(self.raw(0) * 80.0 - 60.0);
        let pan = self.raw(1);
        let mut lt = clamp01(1.0 - pan) * vol;
        let mut rt = clamp01(pan) * vol;
        lt = lt.max(9.999999747378752e-05);
        rt = rt.max(9.999999747378752e-05);
        if active {
            let mut cl = self.mg_l;
            if !(cl >= 0.0) {
                self.mg_l = lt;
                cl = lt;
            }
            let mut cr = self.mg_r;
            if !(cr >= 0.0) {
                self.mg_l = rt;
                cl = rt;
            }
            if !(cl >= 9.999999747378752e-05) {
                self.mg_l = 0.0;
            }
            if !(cr >= 9.999999747378752e-05) {
                self.mg_r = 0.0;
            }
            let (mut gl, mut gr) = (self.mg_l, self.mg_r);
            let c = 0.009999999776482582f32;
            for i in 0..n {
                gl = (lt - gl) * c + gl;
                gr = (rt - gr) * c + gr;
                out_l[i] = gl * out_l[i];
                out_r[i] = gr * out_r[i];
            }
            self.mg_l = gl;
            self.mg_r = gr;
        } else {
            self.mg_l = lt;
            self.mg_r = rt;
        }
    }
    fn push_fx(&mut self) {
        if !self.fx_on {
            return;
        }
        for k in 0..10 {
            let on = self.p[147 + k] != 0.0;
            self.fx[k].off = !on;
            if !on {
                continue;
            }
            self.fx[k].x = clamp01(self.p[117 + k]);
            self.fx[k].y = clamp01(self.p[127 + k]);
            let a = (self.p[177 + k] + self.p[177 + k]) - 1.0;
            let mut amt = a * a;
            if a < 0.0 {
                amt = -amt;
            }
            self.fx[k].amount = amt;
            let shv = (self.p[157 + k] * 3.0) as f64;
            self.fx[k].shape = if shv != shv { 0 } else { shv.clamp(0.0, 4.0) as i32 };
            let riv = (self.p[137 + k] * 9.0) as f64;
            let mut r = RATE_STEPS[if riv != riv { 0 } else { riv.clamp(0.0, 8.0) as usize }];
            if self.p[167 + k] != 0.0 {
                r *= 4.0;
            }
            self.fx[k].rate = r.max(0.0);
            if self.playing {
                let d = if self.fx[k].rate <= 0.0 { self.fx[k].phase } else { (0.25 / self.fx[k].rate as f64) * self.songpos * 4.0 };
                self.fx[k].phase = d - d.trunc();
            }
        }
        let gains: Vec<f32> = self.p[207..212].to_vec();
        let on = self.p[206] != 0.0;
        self.fx[9].set_eq(&gains, on);
    }
    fn f5f00(&mut self, n: usize, lr: &[[f32; 2]; 128], ptab: &[f32; 128], out_l: &mut [f32], out_r: &mut [f32]) -> bool {
        for l in 0..2 {
            let lock = self.playing && self.par(26 + l as i32) == 0.0;
            let r = lfo_rate(self.par(34 + l as i32), self.par(36 + l as i32), self.tempo, lock, if lock { (self.songpos * 4.0) as f32 } else { 0.0 });
            if r.has_phase {
                self.lfo_ph[l] = r.phase;
            }
            self.lfo_inc[l] = (r.f as f64 / self.fs) as f32;
        }
        self.push_fx();
        let mut any = false;
        for v in &mut self.voices {
            v.rendered = false;
            any = any || v.active;
        }
        if !any {
            return false;
        }
        self.dst_e1 = i32((self.par(24) * 3.0) as f64);
        self.dst_e2 = i32((self.par(25) * 3.0) as f64);
        self.dst_l1 = i32((self.par(38) * 3.0) as f64);
        self.dst_l2 = i32((self.par(39) * 3.0) as f64);
        self.shp_l1 = i32((self.par(32) * 3.0) as f64);
        self.shp_l2 = i32((self.par(33) * 3.0) as f64);
        self.f68f0(lr, ptab);
        self.f7530(n, out_l, out_r)
    }
    fn f68f0(&mut self, lr: &[[f32; 2]; 128], ptab: &[f32; 128]) {
        self.u = (1 - i32((self.par(41) * -15.0) as f64)).clamp(1, 16);
        let mut spread = (self.par(42) as f64 * 0.4) as f32;
        spread *= spread;
        let mut a = self.par(48);
        a *= a;
        let mut b = self.par(49);
        b *= b;
        let mut nz = self.par(45);
        nz *= nz;
        let one = 1.0f32;
        let x1 = (one - a) * (one - b) * (one - nz);
        let x2 = (one - b) * a * (one - nz);
        let x3 = (one - nz) * b;
        self.cut_raw = self.raw(12);
        if self.cut_s < 0.0 {
            self.cut_s = self.cut_raw;
        }
        self.ftype = i32((self.par(15) + self.par(15)) as f64);
        self.ph2ofs = phase_ofs(0, self.par(52) + self.par(52));
        self.kind = i32((self.par(51) + self.par(51)) as f64);
        let u_count = self.u;
        for vi in 0..self.voices.len() {
            if !self.voices[vi].active {
                continue;
            }
            self.velsrc = self.voices[vi].vel;
            let mut amt = self.par(16);
            amt *= amt;
            let amt_e1 = if self.par(18) != 0.0 { -amt } else { amt };
            amt = self.par(17);
            amt *= amt;
            let amt_e2 = if self.par(19) != 0.0 { -amt } else { amt };
            amt = self.par(28);
            amt *= amt;
            let amt_l1 = if self.par(30) != 0.0 { -amt } else { amt };
            amt = self.par(29);
            amt *= amt;
            let amt_l2 = if self.par(31) != 0.0 { -amt } else { amt };
            self.voices[vi].amt_e1 = amt_e1;
            self.voices[vi].amt_e2 = amt_e2;
            self.voices[vi].amt_l1 = amt_l1;
            self.voices[vi].amt_l2 = amt_l2;
            if !(self.voices[vi].amp_t != 0.0 || self.voices[vi].e_amp >= 9.999999747378752e-05) {
                let mut v = self.voices[vi].clone();
                self.reset_voice(&mut v);
                self.voices[vi] = v;
                continue;
            }
            let p14 = self.par(14);
            let mut kt = if p14 == 0.0 { 0.0 } else { p14 * (self.voices[vi].pitch - 57.0) * 0.0078125 };
            let mut lv = db2lin(self.par(8) * 50.0 - 25.0) * 200.0;
            if self.par(200) != 0.0 {
                lv *= self.voices[vi].vel;
            }
            self.voices[vi].lvl_t = lv;
            kt = (self.par(12) - self.cut_raw) + kt;
            self.voices[vi].kt = kt;
            self.voices[vi].res = self.par(13);
            let notep = self.transposed(self.voices[vi].note);
            self.voices[vi].notep = notep;
            if self.par(11) == 0.0 {
                self.voices[vi].pitch = notep as f32;
            }
            let (e1o, e2o, l1o, l2o) = (self.voices[vi].e1, self.voices[vi].e2, self.voices[vi].lv1, self.voices[vi].lv2);
            let fb = |c: bool| if c { 1.0f32 } else { 0.0 };
            let mut pv = (i32((self.par(205) * 12.0) as f64) as f32) * self.bend + self.voices[vi].pitch;
            let (de, d2, dl1, dl2) = (self.dst_e1, self.dst_e2, self.dst_l1, self.dst_l2);
            let mut t = fb(d2 == 2) * amt_e2 * e2o + fb(de == 2) * amt_e1 * e1o;
            t *= 24.0;
            let mut uu = fb(dl2 == 2) * l2o + fb(dl1 == 2) * l1o;
            uu *= 12.0;
            pv = pv + (t + uu);
            pv -= 57.0;
            pv += ptab[self.voices[vi].note as usize];
            let ofs = |eng: &Engine, cents: i32, semi: i32| -> f32 {
                ((i32((eng.par(cents) * 100.0 - 50.0) as f64) as f64 * 0.01)
                    + (i32((eng.par(semi) * 72.0 - 36.0) as f64) as f32 as f64)) as f32
            };
            let o1 = ofs(self, 56, 55);
            let o2 = ofs(self, 58, 57);
            let mut m;
            if self.kind == 0 {
                m = self.par(50) + fb(de == 1) * amt_e1 * e1o;
                m += (fb(dl2 == 1) * l2o + fb(dl1 == 1) * l1o) + fb(d2 == 1) * amt_e2 * e2o;
                m = clamp01(m) * 3.0 + 1.0;
            } else {
                m = 1.0;
            }
            let k12 = 0.0833333358168602f32;
            let base = powf32(2.0, pv * k12) * 220.0;
            let f1 = powf32(2.0, o1 * k12) * base;
            let f2 = powf32(2.0, o2 * k12) * base;
            let o3 = ofs(self, 60, 59);
            let f3 = powf32(2.0, o3 * k12) * base;
            let fsync = m * f1;
            self.voices[vi].tab[0] = table_for(fsync, self.fs);
            self.voices[vi].tab[1] = table_for(f2, self.fs);
            self.voices[vi].tab[2] = table_for(f3, self.fs);
            let st = self.par(43);
            let norm = 0.004999999888241291f32 / (((u_count - 1) as f32 * 0.15000000596046448) + one);
            let (lg, rg) = (lr[self.voices[vi].note as usize][0], lr[self.voices[vi].note as usize][1]);
            let flag_rand = self.voices[vi].flag_rand;
            for k in 0..16 {
                let mut det = one;
                if u_count > 1 {
                    det = powf32(2.0, ((k as f32 / (u_count - 1) as f32) - 0.5) * spread);
                }
                self.voices[vi].inc1[k] = phase_inc(fsync * det, self.fs);
                self.voices[vi].incm[k] = phase_inc(det * f1, self.fs);
                self.voices[vi].inc2[k] = phase_inc(det * f2, self.fs);
                self.voices[vi].inc3[k] = phase_inc(det * f3, self.fs);
                let mut s = if (k & 1) == 0 { one } else { -1.0 };
                if (u_count & 1) != 0 && k == 0 {
                    s = 0.0;
                }
                s *= st;
                let gl = clamp01(one - s) * lg;
                let gr = clamp01(s + one) * rg;
                self.voices[vi].g[0][k] = gl * x1 * norm;
                self.voices[vi].g[1][k] = gr * x1 * norm;
                self.voices[vi].g[2][k] = gl * x2 * norm;
                self.voices[vi].g[3][k] = gr * x2 * norm;
                self.voices[vi].g[4][k] = gl * x3 * norm;
                self.voices[vi].g[5][k] = gr * x3 * norm;
                self.voices[vi].g[6][k] = gl * nz * norm;
                self.voices[vi].g[7][k] = gr * nz * norm;
                if flag_rand {
                    let r = ((self.rng.next() as u64 + 1) & 0x1ff) as u32;
                    self.voices[vi].ph1[k] = r.wrapping_mul(self.voices[vi].inc1[k]);
                    self.voices[vi].ph2[k] = r.wrapping_mul(self.voices[vi].inc2[k]);
                    self.voices[vi].phm[k] = self.voices[vi].ph1[k];
                }
            }
            self.voices[vi].flag_rand = false;
        }
    }
    fn f7530(&mut self, n: usize, out_l: &mut [f32], out_r: &mut [f32]) -> bool {
        let inv2 = self.par(54) != 0.0;
        let mut sl = self.par(10);
        sl = sl * sl * sl;
        let gc = (8.82 / (((sl + sl) as f64 + 0.001) * self.fs)) as f32;
        let mut m = self.par(50);
        m *= m;
        if self.mod_s < 0.0 {
            self.mod_s = m;
        }
        let c01 = 0.009999999776482582f32;
        let mut first = true;
        let mut rendered = false;
        for vi in 0..self.voices.len() {
            if !self.voices[vi].active {
                continue;
            }
            if first {
                let (mut cs, mut ms, mut p1, mut p2) = (self.cut_s, self.mod_s, self.lfo_ph[0], self.lfo_ph[1]);
                for i in 0..n {
                    cs = (self.cut_raw - cs) * c01 + cs;
                    self.buf_cut[i] = cs;
                    ms = (m - ms) * c01 + ms;
                    self.buf_mod[i] = ms;
                    self.buf_l1[i] = lfo_wave(self.shp_l1, p1);
                    let t = self.lfo_inc[0] + p1;
                    p1 = t - i32(t as f64) as f32;
                    self.buf_l2[i] = lfo_wave(self.shp_l2, p2);
                    let t = self.lfo_inc[1] + p2;
                    p2 = t - i32(t as f64) as f32;
                }
                self.cut_s = cs;
                self.mod_s = ms;
                self.lfo_ph[0] = p1;
                self.lfo_ph[1] = p2;
                first = false;
            }
            self.voices[vi].rendered = true;
            rendered = true;
            let mut v = self.voices[vi].clone();
            self.render_voice(&mut v, n, inv2, gc, c01);
            self.voices[vi] = v;
            let mut v = self.voices[vi].clone();
            self.filter(&mut v, n, out_l, out_r);
            self.voices[vi] = v;
        }
        rendered
    }
    fn render_voice(&mut self, v: &mut Voice, n: usize, inv2: bool, gc: f32, c01: f32) {
        let (mut e1, mut e1t, mut e1c) = (v.e1, v.e1t, v.e1c);
        let (mut e2, mut e2t, mut e2c) = (v.e2, v.e2t, v.e2c);
        let (mut ea, mut eat, mut eac) = (v.e_amp, v.amp_t, v.amp_c);
        let mut lv = v.lvl;
        let lvt = v.lvl_t;
        let (de, d2, dl1, dl2) = (self.dst_e1, self.dst_e2, self.dst_l1, self.dst_l2);
        let (a1, a2, al1, al2) = (v.amt_e1, v.amt_e2, v.amt_l1, v.amt_l2);
        let mut pitch = v.pitch;
        let tgt = v.notep as f32;
        let (mut x1, mut x2) = (0.0f32, 0.0f32);
        for i in 0..n {
            e1 += (e1t - e1) * e1c;
            e2 += (e2t - e2) * e2c;
            ea += (eat - ea) * eac;
            lv += (lvt - lv) * c01;
            pitch = (tgt - pitch) * gc + pitch;
            if i32(e1 as f64) != 0 {
                e1c = v.e1cd;
                e1 = 1.0;
                e1t = 0.0;
            }
            if i32(e2 as f64) != 0 {
                e2c = v.e2cd;
                e2 = 1.0;
                e2t = 0.0;
            }
            if i32(ea as f64) != 0 {
                eac = v.amp_cd;
                eat = v.amp_s;
                ea = 1.0;
            }
            self.lvlb[i] = lv;
            x1 = self.buf_l1[i] * al1;
            if de == 3 {
                x1 *= e1;
            }
            x2 = self.buf_l2[i] * al2;
            if d2 == 3 {
                x2 *= e2;
            }
            if self.kind == 1 || self.kind == 2 {
                let mut mm = self.buf_mod[i];
                if de == 1 {
                    mm += e1 * a1;
                }
                if d2 == 1 {
                    mm += e2 * a2;
                }
                if dl1 == 1 {
                    mm += x1;
                }
                if dl2 == 1 {
                    mm += x2;
                }
                if mm <= 0.0 {
                    mm = 0.0;
                }
                self.modb[i] = mm * (if self.kind == 1 { 15.0 } else { 3.0 });
            } else {
                self.modb[i] = 0.0;
            }
            let mut aa = ea * ea;
            if dl1 == 3 {
                aa += x1;
            }
            if dl2 == 3 {
                aa += x2;
            }
            if aa <= 0.0 {
                aa = 0.0;
            }
            self.ampb[i] = aa;
            let mut cc = self.buf_cut[i] + v.kt;
            if de == 0 {
                cc += e1 * a1;
            }
            if d2 == 0 {
                cc += e2 * a2;
            }
            if dl1 == 0 {
                cc += x1;
            }
            if dl2 == 0 {
                cc += x2;
            }
            self.cutv[i] = cc;
        }
        v.lv1 = x1;
        v.lv2 = x2;
        v.e1 = e1;
        v.e1t = e1t;
        v.e1c = e1c;
        v.e2 = e2;
        v.e2t = e2t;
        v.e2c = e2c;
        v.e_amp = ea;
        v.amp_t = eat;
        v.amp_c = eac;
        v.lvl = lv;
        v.pitch = pitch;
        let t1base = v.tab[0] as usize * TABLE_SIZE;
        let t2base = v.tab[1] as usize * TABLE_SIZE;
        let t3base = v.tab[2] as usize * TABLE_SIZE;
        self.vb_l[..n].fill(0.0);
        self.vb_r[..n].fill(0.0);
        let u_count = self.u;
        for u in 0..u_count as usize {
            let (mut ph1, mut phm, mut ph2, mut ph3) = (v.ph1[u], v.phm[u], v.ph2[u], v.ph3[u]);
            let (inc1, incm, inc2, inc3) = (v.inc1[u], v.incm[u], v.inc2[u], v.inc3[u]);
            let (g0, g1, g2, g3, g4, g5, g6, g7) = (v.g[0][u], v.g[1][u], v.g[2][u], v.g[3][u], v.g[4][u], v.g[5][u], v.g[6][u], v.g[7][u]);
            let t1 = &self.tabs[0][t1base..t1base + TABLE_SIZE];
            let t2 = &self.tabs[1][t2base..t2base + TABLE_SIZE];
            let t3 = &self.tabs[2][t3base..t3base + TABLE_SIZE];
            for i in 0..n {
                let r0 = self.rng.next();
                let r1 = self.rng.next();
                let r2 = self.rng.next();
                let r3 = self.rng.next();
                let mut o2 = t2[(((r0 & 0x3fffff).wrapping_add(ph2.wrapping_add(self.ph2ofs))) >> 22) as usize];
                if inv2 {
                    o2 = -o2;
                }
                let o1;
                if self.kind == 1 {
                    let xx = (o2 as f64 * self.modb[i] as f64) * 4194303.0 + 268435392.0;
                    let idx = ((xx.clamp(-9.0e18, 9.0e18) as i64) as u32).wrapping_mul(256).wrapping_add(ph1);
                    o1 = t1[(((r1 & 0x3fffff).wrapping_add(idx)) >> 22) as usize];
                    ph1 = ph1.wrapping_add(inc1);
                } else if self.kind == 0 {
                    let pm_new = phm.wrapping_add(incm);
                    if pm_new < phm {
                        ph1 = pm_new;
                    }
                    phm = pm_new;
                    o1 = t1[(((r1 & 0x3fffff).wrapping_add(ph1)) >> 22) as usize];
                    ph1 = ph1.wrapping_add(inc1);
                } else {
                    let mut oo = t1[(((r1 & 0x3fffff).wrapping_add(ph1)) >> 22) as usize];
                    if self.kind == 2 {
                        oo *= 1.0 - o2 * self.modb[i];
                    }
                    o1 = oo;
                    ph1 = ph1.wrapping_add(inc1);
                }
                let o3 = t3[(((r2 & 0x3fffff).wrapping_add(ph3)) >> 22) as usize];
                let nzv = (r3 as f32 * 2.3283064365386963e-10) - 0.5;
                let mut xl = nzv * g6 + self.vb_l[i];
                xl = o3 * g4 + xl;
                self.vb_l[i] = xl + (o1 * g0 + o2 * g2);
                let mut xr = nzv * g7 + self.vb_r[i];
                xr = xr + o3 * g5;
                self.vb_r[i] = xr + (o1 * g1 + o2 * g3);
                ph2 = ph2.wrapping_add(inc2);
                ph3 = ph3.wrapping_add(inc3);
            }
            v.ph1[u] = ph1;
            v.phm[u] = phm;
            v.ph2[u] = ph2;
            v.ph3[u] = ph3;
        }
        for i in 0..n {
            self.vb_l[i] *= self.ampb[i];
            self.vb_r[i] *= self.ampb[i];
        }
    }
    fn filter(&mut self, v: &mut Voice, n: usize, out_l: &mut [f32], out_r: &mut [f32]) {
        let ct = cutoff_table();
        let ft = self.ftype & 0xff;
        let res = v.res;
        let c004 = 0.03999999910593033f32;
        let one = 1.0f32;
        for lane in 0..2 {
            let (mut y1, mut y2, mut y3, mut y4) = (v.y[lane][0], v.y[lane][1], v.y[lane][2], v.y[lane][3]);
            for i in 0..n {
                let cx = (self.cutv[i] * 65536.0) as f64;
                let idx = if cx != cx { 0 } else { cx.trunc().clamp(0.0, 65535.0) as usize };
                let g = ct.g[idx];
                let kr = ct.k[idx] * res;
                let x = if lane == 0 { self.vb_l[i] } else { self.vb_r[i] };
                let mut s = 0.0f32;
                for _ in 0..4 {
                    s = x - kr * y4;
                    s = s / (s * s * c004 + one);
                    y1 += (s - y1) * g;
                    y2 += (y1 - y2) * g;
                    y3 += (y2 - y3) * g;
                    y4 += (y3 - y4) * g;
                }
                let out = if lane == 0 { &mut out_l[i] } else { &mut out_r[i] };
                if ft == 0 {
                    *out = y4 * self.lvlb[i] + *out;
                } else if ft == 1 {
                    *out = (y3 - y4) * self.lvlb[i] + *out;
                } else if ft == 2 {
                    *out = (s - y4) * self.lvlb[i] + *out;
                }
            }
            v.y[lane] = [y1, y2, y3, y4];
        }
    }
}

// ------------------------------------------------------------------------------------------------- own waves
// Port of NativeWavesGms.cpp's recipes (gmsWave): textbook waves plus LYNX's own harmonic recipes by name.

const OWN_PI: f64 = std::f64::consts::PI;
const OWN_POINTS: usize = 1024;
const OWN_TOP: i32 = 256;

fn own_harmonics(amplitude: &dyn Fn(i32) -> f64, highest: i32) -> Vec<f64> {
    let mut x = vec![0.0f64; OWN_POINTS];
    for h in 1..=highest {
        let a = amplitude(h) * (0.5 + 0.5 * (OWN_PI * h as f64 / (highest + 1) as f64).cos());
        if a != 0.0 {
            for i in 0..OWN_POINTS {
                x[i] += a * (2.0 * OWN_PI * ((h as usize * i) % OWN_POINTS) as f64 / OWN_POINTS as f64).sin();
            }
        }
    }
    x
}

fn own_shape(x: Vec<f64>, f: &dyn Fn(f64) -> f64) -> Vec<f64> {
    x.into_iter().map(f).collect()
}

fn own_function(f: &dyn Fn(f64) -> f64) -> Vec<f64> {
    (0..OWN_POINTS).map(|i| f(i as f64 / OWN_POINTS as f64)).collect()
}

fn own_pulse(duty: f64) -> Vec<f64> {
    own_harmonics(&move |h| 4.0 / (OWN_PI * h as f64) * (OWN_PI * h as f64 * duty).sin(), OWN_TOP)
}

fn own_formant(h: i32, centre: f64, width: f64) -> f64 {
    let d = h as f64 - centre;
    (-(d * d) / (2.0 * width * width)).exp()
}

fn own_saw() -> Vec<f64> {
    own_harmonics(&|h| 2.0 / (OWN_PI * h as f64), OWN_TOP)
}

fn own_sine() -> Vec<f64> {
    own_harmonics(&|h| if h == 1 { 1.0 } else { 0.0 }, 1)
}

/// LYNX's own GMS wave of `name` (unknown names get the plain saw), peak-normalised to the GMS level (1).
pub fn gms_wave(name: &str) -> Vec<f32> {
    let key = name.to_ascii_lowercase();
    let odd = |h: i32| if h & 1 != 0 { 1.0 } else { 0.0 };
    let x: Vec<f64> = match key.as_str() {
        "sine" => own_sine(),
        "triangle" => own_harmonics(&|h| odd(h) * 8.0 / (OWN_PI * OWN_PI * h as f64 * h as f64) * if (h / 2) % 2 == 0 { 1.0 } else { -1.0 }, OWN_TOP),
        "saw" => own_saw(),
        "square" => own_harmonics(&|h| odd(h) * 4.0 / (OWN_PI * h as f64), OWN_TOP),
        "saw retro" => own_harmonics(&|h| 2.0 / (OWN_PI * h as f64) * (-(h as f64) / 40.0).exp(), OWN_TOP),
        "saw mean" => own_shape(own_saw(), &|v| (2.5 * v + 0.4).tanh()),
        "square retro" => own_harmonics(&|h| 4.0 / (OWN_PI * h as f64) * (OWN_PI * h as f64 * 0.45).sin() * (-h as f64 / 50.0).exp(), OWN_TOP),
        "square smooth" => own_harmonics(&|h| odd(h) * 4.0 / (OWN_PI * h as f64) * (-h as f64 / 12.0).exp(), OWN_TOP),
        "smooth sub" => own_harmonics(&|h| [1.0, 0.25, 0.1].get((h - 1) as usize).copied().unwrap_or(0.0), 3),
        "keys" => own_harmonics(&|h| if h <= 8 { 0.55f64.powi(h - 1) } else { 0.0 }, 8),
        "rhodes" => own_harmonics(&|h| if h == 1 { 1.0 } else if h == 2 { 0.3 } else if h == 14 { 0.08 } else { 0.0 }, 14),
        "vocal" => own_harmonics(&|h| (own_formant(h, 4.0, 1.5) + 0.6 * own_formant(h, 9.0, 2.0) + 0.4 * own_formant(h, 1.0, 1.0)) / (h as f64).sqrt(), 40),
        "throat" => own_harmonics(&|h| (own_formant(h, 2.0, 1.0) + 0.7 * own_formant(h, 6.0, 1.2)) / (h as f64).sqrt(), 40),
        "string" => own_harmonics(&|h| (1.0 + 0.5 * (h as f64 * 1.7).cos()) / (h as f64).powf(1.2), OWN_TOP),
        "strat" => own_harmonics(&|h| (OWN_PI * h as f64).sin() / h as f64, OWN_TOP),
        "silk" => own_harmonics(&|h| 1.0 / (h as f64).powf(1.8), OWN_TOP),
        "liquid" => own_harmonics(&|h| (if h % 3 == 0 { 1.6 } else { 1.0 }) / ((h as f64) * h as f64), OWN_TOP),
        "digital" => own_shape(own_sine(), &|v| (v * 4.0).round() / 4.0),
        "dirt" => own_shape(own_harmonics(&|h| if h == 1 { 1.0 } else if h == 5 { 0.35 } else { 0.0 }, 5), &|v| (4.0 * v).tanh()),
        "crunch" => own_shape(own_sine(), &|v| (3.0 * v + 0.5).clamp(-1.0, 1.0)),
        "electro" => own_pulse(0.25),
        "fox" => own_pulse(0.12),
        "filth" => own_shape(own_harmonics(&|h| (if h == 2 { 2.0 } else { 1.0 }) / h as f64, OWN_TOP), &|v| (3.0 * v).tanh()),
        "funky" => own_harmonics(&|h| if h == 1 { 1.0 } else if h == 8 { 0.4 } else { 0.0 }, 8),
        "grubby" => own_function(&|p| (1.0 - 2.0 * p) * (6.0 * OWN_PI * p).sin()),
        "ogre" => own_shape(own_harmonics(&|h| if h == 1 { 1.0 } else if h == 3 { 0.5 } else { 0.0 }, 3), &|v| (2.0 * v).clamp(-1.0, 0.8)),
        "troll" => own_shape(own_harmonics(&|h| if h == 1 { 1.0 } else if h == 3 { 0.5 } else { 0.0 }, 3), &|v| (2.0 * v).tanh()),
        "beast" => own_function(&|p| (1.0 - p) * (2.0 * OWN_PI * 2.7 * p).sin()),
        "double spike" => own_harmonics(&|h| (1.0 + (OWN_PI * h as f64 * 0.6).cos()) / (h as f64).sqrt(), 64),
        _ => own_saw(),
    };
    let mean: f64 = x.iter().sum::<f64>() / OWN_POINTS as f64;
    let mut peak = 1e-9f64;
    for &v in &x {
        peak = peak.max((v - mean).abs());
    }
    x.iter().map(|&v| ((v - mean) / peak) as f32).collect()
}

// ------------------------------------------------------------------------------------------------- host slide (local view)

/// FL's slide notes on a native generator, without the rack's thread-local pending glide/shift/step globals
/// (their defaults here: no porta glide-in, straight glide, no chord shift).
#[derive(Clone, Copy)]
pub struct HostSlide {
    pub cents: f32,
    pub target: f32,
    pub left: f32,
    pub step: f32,
    pub live_ref: f32,
    pub live_applied: f32,
    pub jump: f32,
    steps_left: i32,
    step_size: f32,
    step_every: f64,
    step_due: f64,
}

impl Default for HostSlide {
    fn default() -> Self {
        Self { cents: 0.0, target: 0.0, left: 0.0, step: 0.0, live_ref: f32::NAN, live_applied: 0.0, jump: 0.0, steps_left: 0, step_size: 0.0, step_every: 0.0, step_due: 0.0 }
    }
}

impl HostSlide {
    pub fn anchor(&mut self, r: f32) {
        self.live_ref = r;
        self.live_applied = 0.0;
    }
    pub fn follow(&mut self, now: f32) {
        if self.live_ref.is_nan() || !now.is_finite() {
            return;
        }
        let want = now - self.live_ref;
        if want != self.live_applied {
            self.jump += want - self.live_applied;
            self.live_applied = want;
        }
    }
    pub fn start(&mut self, to_cents: f32, samples: f32) {
        self.target = to_cents - self.jump;
        self.left = samples.max(1.0);
        self.steps_left = 0;
        self.step = (self.target - self.cents) / self.left;
    }
    pub fn advance(&mut self, n: f32) -> f32 {
        if self.jump != 0.0 {
            self.cents += self.jump;
            self.target += self.jump;
            self.jump = 0.0;
        }
        if self.left <= 0.0 {
            return self.cents;
        }
        if self.steps_left > 0 {
            let mut remaining = n as f64;
            let tolerance = 1.0e-3 * self.step_every + 1.0e-6;
            while self.steps_left > 0 && remaining + tolerance >= self.step_due {
                remaining -= self.step_due;
                self.step_due = self.step_every;
                self.cents += self.step_size;
                self.steps_left -= 1;
            }
            if self.steps_left == 0 {
                self.cents = self.target;
                self.left = 0.0;
            } else {
                self.step_due -= remaining;
            }
            return self.cents;
        }
        if n >= self.left {
            self.cents = self.target;
            self.left = 0.0;
        } else {
            self.cents += self.step * n;
            self.left -= n;
        }
        self.cents
    }
    pub fn advance_first(&mut self, n: f32) -> f32 {
        if self.steps_left <= 0 {
            return self.advance(n);
        }
        let now = self.advance(0.0);
        if self.steps_left > 0 {
            self.step_due -= n as f64;
        }
        now
    }
    pub fn moving(&self) -> bool {
        self.left > 0.0 || self.jump != 0.0
    }
    pub fn stepping(&self) -> bool {
        self.steps_left > 0
    }
}

/// What an engine keeps of Instrument::setChannelPitchNow: the channel's pitch now (NaN until told).
#[derive(Clone, Copy)]
pub struct LiveChannelPitch {
    pub knob: f32,
    pub rest: f32,
}

impl Default for LiveChannelPitch {
    fn default() -> Self {
        Self { knob: f32::NAN, rest: f32::NAN }
    }
}

impl LiveChannelPitch {
    pub fn set(&mut self, k: f32, r: f32) {
        self.knob = k;
        self.rest = r;
    }
    pub fn now(&self) -> f32 {
        self.knob + self.rest
    }
    pub fn reference(&self, knob_used: f32) -> f32 {
        knob_used + self.rest
    }
}

// ------------------------------------------------------------------------------------------------------- wrapper

fn law_a(pan: f64, vol: f64, l: &mut f32, r: &mut f32) {
    let t = (1.0 + pan.clamp(-1.0, 1.0)) * 0.78539816339744831;
    *l = (vol * t.cos()) as f32;
    *r = (vol * t.sin()) as f32;
}

fn vel_from_init_vol(iv: f64) -> i32 {
    let x = iv as f32 * 10.0 + 1.0;
    let v = ((x as f64).ln() * 0.3284587264060974 * 127.0) as f32;
    i32(v as f64).clamp(0, 127)
}

/// The FL wrapper: held notes with their Final levels, per-note tables, chunking, host-voice kill.
pub struct Plugin {
    pub eng: Engine,
    pub held: [Held; 128],
    pub lr: [[f32; 2]; 128],
    pub ptab: [f32; 128],
    pub chunk_l: [f32; MAX_CHUNK],
    pub chunk_r: [f32; MAX_CHUNK],
}

#[derive(Clone, Copy)]
pub struct Held {
    pub on: bool,
    pub fvol: f64,
    pub fpan: f64,
    pub pitch_cents: f64,
    pub down: bool,
    pub slide: HostSlide,
}

impl Default for Held {
    fn default() -> Self {
        Self { on: false, fvol: 1.0, fpan: 0.0, pitch_cents: 0.0, down: false, slide: HostSlide::default() }
    }
}

impl Plugin {
    pub fn new() -> Self {
        Self { eng: Engine::new(), held: [Held::default(); 128], lr: [[0.0; 2]; 128], ptab: [0.0; 128], chunk_l: [0.0; MAX_CHUNK], chunk_r: [0.0; MAX_CHUNK] }
    }
    pub fn init(&mut self, fs: f64, with_fx: bool) {
        self.eng.init(fs, with_fx);
        self.held = [Held::default(); 128];
    }
    pub fn note_on(&mut self, key: i32, init_vol: f64, fvol: f64, fpan: f64, pitch_cents: f64) {
        let key = key.clamp(0, 127);
        if self.held[key as usize].on {
            self.eng.note_off(key);
        }
        self.held[key as usize] = Held { on: true, fvol, fpan, pitch_cents, down: true, slide: HostSlide::default() };
        let vel = vel_from_init_vol(init_vol);
        self.eng.note_on(key, vel);
    }
    pub fn note_off(&mut self, key: i32) {
        if (0..128).contains(&key) {
            self.held[key as usize].down = false;
            self.eng.note_off(key);
        }
    }
    pub fn slide_to(&mut self, to: f64, samples: f32) {
        for k in 0..128 {
            let h = &mut self.held[k];
            if h.on && h.down {
                let cur = 100.0 * k as f64 - 6000.0 + h.pitch_cents - h.slide.cents as f64;
                h.slide.start((to - cur) as f32, samples);
            }
        }
    }
    pub fn set_levels(&mut self, key: i32, fvol: f64, fpan: f64) {
        if (0..128).contains(&key) && self.held[key as usize].on {
            self.held[key as usize].fvol = fvol;
            self.held[key as usize].fpan = fpan;
        }
    }
    fn tables(&mut self) {
        let (mut cl, mut cr, mut cp) = (0.0f32, 0.0f32, 0.0f32);
        let mut first = true;
        for i in 0..128 {
            if self.held[i].on {
                let h = self.held[i];
                law_a(h.fpan, h.fvol, &mut cl, &mut cr);
                let fp = 100.0 * i as f64 - 6000.0 + h.pitch_cents;
                cp = ((fp as f32 as f64) * 0.01 - i as f64 + 60.0) as f32;
                if first {
                    for j in 0..i {
                        self.lr[j] = [cl, cr];
                        self.ptab[j] = cp;
                    }
                    first = false;
                }
            }
            self.lr[i] = [cl, cr];
            self.ptab[i] = cp;
        }
    }
    pub fn idle(&self) -> bool {
        if self.eng.last_active || self.eng.any_active() {
            return false;
        }
        self.held.iter().all(|h| !h.on)
    }
    pub fn render(&mut self, out_l: &mut [f32], out_r: &mut [f32], n: usize, song_beats: f64) {
        for hi in 0..128 {
            if self.held[hi].on && self.held[hi].slide.moving() {
                let was = self.held[hi].slide.cents;
                let now = self.held[hi].slide.advance_first(n as f32);
                self.held[hi].pitch_cents += (now - was) as f64;
            }
        }
        self.tables();
        let mut tpos = song_beats;
        self.eng.playing = song_beats >= 0.0;
        let mut c0 = 0usize;
        while c0 < n {
            let cn = MAX_CHUNK.min(n - c0);
            if self.eng.playing {
                self.eng.songpos = tpos;
            }
            let lr = self.lr;
            let ptab = self.ptab;
            let mut chunk_l = [0.0f32; MAX_CHUNK];
            let mut chunk_r = [0.0f32; MAX_CHUNK];
            self.eng.process(cn, &lr, &ptab, &mut chunk_l, &mut chunk_r);
            if self.eng.playing {
                let tempo = self.eng.tempo as f64;
                tpos += tempo * 0.016666666666666666 * cn as f64 * (1.0 / self.eng.fs);
            }
            for i in 0..cn {
                out_l[c0 + i] += chunk_l[i];
                out_r[c0 + i] += chunk_r[i];
            }
            c0 += cn;
        }
        for key in 0..128usize {
            if self.held[key].on
                && self.eng.vel_tab[key] == 0.0
                && !self.eng.voices.iter().any(|v| v.active && v.note == key as i32)
            {
                self.held[key].on = false;
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------------- instrument

/// True for a channel whose state is FL Studio Mobile's GMSynth (its engine lives in GmsMobile.cpp).
pub fn gms_is_flm(channel: &ChannelDef) -> bool {
    channel.instrument == InstrumentKind::Gms && !channel.model_params.is_empty() && channel.model_params[0] >= 0.5
}

struct Setup {
    p: [f32; PARAM_COUNT],
    tabs: [Arc<Tables>; 3],
    flm: bool,
}

/// The GMS instrument behind LYNX's channel gains (the C++ `GmsInstrument`, as a plain struct).
pub struct GmsInstrument {
    plugin: Plugin,
    setup: Setup,
    incoming: Option<Setup>,
    pitch_cents: f32,
    tempo: f32,
    live: LiveChannelPitch,
    state: Vec<u8>,
    waves_dir: String,
    flm_variant: bool,
    rate: f64,
    channel_vol: f64,
    channel_pan: f64,
    last_ticks: f64,
    song_beats: f64,
    playing: bool,
    note_pan: [f32; 128],
    next_pan: f32,
    next_cents: f32,
    owners: [u32; 128],
    next_note_id: u32,
    ending_note_id: u32,
    current_note_id: u32,
}

impl Default for GmsInstrument {
    fn default() -> Self {
        Self::new()
    }
}

impl GmsInstrument {
    pub fn new() -> Self {
        let mut plugin = Plugin::new();
        plugin.init(44100.0, true);
        Self {
            plugin,
            setup: Setup { p: [0.0; PARAM_COUNT], tabs: [zero_tables(), zero_tables(), zero_tables()], flm: false },
            incoming: None,
            pitch_cents: 0.0,
            tempo: 140.0,
            live: LiveChannelPitch::default(),
            state: Vec::new(),
            waves_dir: String::new(),
            flm_variant: false,
            rate: 44100.0,
            channel_vol: 1.0,
            channel_pan: 0.0,
            last_ticks: -1.0,
            song_beats: 0.0,
            playing: false,
            note_pan: [0.0; 128],
            next_pan: 0.0,
            next_cents: 0.0,
            owners: [0; 128],
            next_note_id: 0,
            ending_note_id: 0,
            current_note_id: 0,
        }
    }
    fn apply_setup(&mut self) {
        self.plugin.eng.p = self.setup.p;
        self.plugin.eng.tabs = self.setup.tabs.clone();
    }
    fn take(&mut self) {
        if let Some(s) = self.incoming.take() {
            self.setup = s;
            self.apply_setup();
        }
    }
    pub fn prepare(&mut self, sr: f64) {
        self.take();
        let _ = cutoff_table();
        self.rate = sr;
        self.plugin.init(sr, true);
        self.apply_setup();
        self.last_ticks = -1.0;
    }
    pub fn configure(&mut self, channel: &ChannelDef, bpm: f64) {
        self.pitch_cents = channel.sampler.pitch * 100.0;
        self.tempo = if bpm > 0.0 { bpm as f32 } else { 140.0 };
        let variant = gms_is_flm(channel);
        let state: Vec<u8> = channel.plugin_state.vec().to_vec();
        if state == self.state && channel.sample_path == self.waves_dir && variant == self.flm_variant {
            return;
        }
        self.state = state.clone();
        self.waves_dir = channel.sample_path.clone();
        self.flm_variant = variant;
        let mut s = Setup { p: [0.0; PARAM_COUNT], tabs: [zero_tables(), zero_tables(), zero_tables()], flm: variant };
        if !variant {
            if let Some((p, _)) = parse_state(&state) {
                s.p = p.p;
                let folder = waves_folder(&self.waves_dir);
                for k in 0..3 {
                    s.tabs[k] = if folder.is_empty() && !self.waves_dir.is_empty() {
                        own_wave_tables(&p.waves[k])
                    } else {
                        wave_tables(&folder, &p.waves[k])
                    };
                }
            }
        }
        self.incoming = Some(s);
    }
    pub fn set_next_note_expression(&mut self, pan: f32, cents: f32) {
        self.next_pan = pan;
        self.next_cents = cents;
    }
    pub fn set_parameter(&mut self, index: i32, value: f32) {
        self.take();
        if self.setup.flm {
            return;
        }
        if index < 0 || index >= PARAM_COUNT as i32 || !value.is_finite() {
            return;
        }
        let v = value.clamp(0.0, 1.0);
        self.setup.p[index as usize] = v;
        self.plugin.eng.p[index as usize] = v;
    }
    pub fn set_channel_pitch_now(&mut self, knob: f32, rest: f32) {
        self.live.set(knob, rest);
        if self.setup.flm {
            return;
        }
        let now = self.live.now();
        for h in &mut self.plugin.held {
            if h.on {
                h.slide.follow(now);
            }
        }
    }
    pub fn follows_channel_porta(&self) -> bool {
        true
    }
    pub fn slide_to(&mut self, key: i32, cents: f32, samples: f32) {
        self.take();
        if self.setup.flm {
            return;
        }
        let to = 100.0 * key.clamp(0, 127) as f64 - 6000.0 + self.pitch_cents as f64 + cents as f64;
        self.plugin.slide_to(to, samples);
    }
    pub fn note_on(&mut self, key: i32, velocity: f32) {
        self.take();
        if self.setup.flm {
            self.next_pan = 0.0;
            self.next_cents = 0.0;
            return;
        }
        let vel = (velocity as f64).clamp(0.0, 1.0);
        let init_vol = (11f64.powf(1.28 * vel) - 1.0) / 10.0;
        let k = key.clamp(0, 127);
        self.next_note_id = self.next_note_id.wrapping_add(1);
        self.current_note_id = self.next_note_id;
        self.owners[k as usize] = self.current_note_id;
        self.note_pan[k as usize] = self.next_pan;
        let knob = self.pitch_cents as f64;
        let fpan = ((self.next_pan as f64) + self.channel_pan).clamp(-1.0, 1.0);
        self.plugin.note_on(k, init_vol, self.channel_vol, fpan, knob + self.next_cents as f64);
        let r = self.live.reference(self.pitch_cents);
        self.plugin.held[k as usize].slide.anchor(r);
        self.next_pan = 0.0;
        self.next_cents = 0.0;
    }
    pub fn note_off(&mut self, key: i32) {
        self.take();
        if self.setup.flm {
            return;
        }
        let ends = self.ending_note_id == 0
            || !(0..128).contains(&key)
            || self.owners[key as usize] == 0
            || self.owners[key as usize] == self.ending_note_id;
        if !ends {
            return;
        }
        self.plugin.note_off(key);
    }
    pub fn all_notes_off(&mut self) {
        if self.setup.flm {
            return;
        }
        for k in 0..128 {
            if self.plugin.held[k].on {
                self.plugin.note_off(k as i32);
            }
        }
    }
    pub fn idle(&self) -> bool {
        if self.setup.flm {
            return true;
        }
        self.plugin.idle()
    }
    pub fn set_song_position(&mut self, ticks: f64) {
        self.playing = self.last_ticks >= 0.0 && ticks != self.last_ticks;
        self.last_ticks = ticks;
        self.song_beats = ticks / lynx_core::song::meter::PPQ as f64;
    }
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32) {
        self.take();
        self.plugin.eng.tempo = self.tempo;
        let vol = ((gl as f64 * gl as f64 + gr as f64 * gr as f64) * 0.5).sqrt();
        let mut pan = if vol > 0.0 { (gr as f64).atan2(gl as f64) * (4.0 / std::f64::consts::PI) - 1.0 } else { 0.0 };
        if pan.abs() < 1e-9 {
            pan = 0.0;
        }
        if self.setup.flm {
            return;
        }
        if vol != self.channel_vol || pan != self.channel_pan {
            self.channel_vol = vol;
            self.channel_pan = pan;
            for k in 0..128 {
                self.plugin.set_levels(k as i32, vol, ((self.note_pan[k] as f64) + pan).clamp(-1.0, 1.0));
            }
        }
        if n == 0 {
            return;
        }
        let sb = if self.playing { self.song_beats } else { -1.0 };
        self.plugin.render(left, right, n, sb);
    }
}

pub fn make_gms_instrument() -> GmsInstrument {
    GmsInstrument::new()
}

// ------------------------------------------------------------------------------------------------- reference render

/// One note for the reference renderer.
#[derive(Clone, Copy, Debug, Default)]
pub struct RefNote {
    pub start: i32,
    pub key: i32,
    pub init_vol: f64,
    pub final_vol: f64,
    pub final_pan: f64,
    pub pitch_cents: f64,
    /// Sample of the note-off (−1: held).
    pub release: i32,
}

impl RefNote {
    pub fn new(start: i32, key: i32) -> Self {
        Self { start, key, init_vol: 1.0, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 }
    }
}

/// Renders like the model: host blocks of `block` samples split at every event, chunks of ≤ 512, tempo `bpm`,
/// max-polyphony `max_poly` (0 → 99), `song_pos` ≥ 0 = transport position in beats; `effects` = false runs the
/// voices only. Waves are read from `waves_dir` (a missing wave plays silent tables). Interleaved stereo;
/// empty if the state is unusable.
pub fn render_reference(
    state: &[u8],
    notes: &[RefNote],
    sample_rate: f64,
    length: i32,
    waves_dir: &str,
    block: i32,
    bpm: f64,
    max_poly: i32,
    song_pos: f64,
    effects: bool,
) -> Vec<f32> {
    let Some((patch, _)) = parse_state(state) else { return Vec::new() };
    if length <= 0 {
        return Vec::new();
    }
    let mut plugin = Plugin::new();
    plugin.init(sample_rate, effects);
    plugin.eng.p = patch.p;
    for k in 0..3 {
        plugin.eng.tabs[k] = wave_tables(waves_dir, &patch.waves[k]);
    }
    plugin.eng.tempo = bpm as f32;
    plugin.eng.npoly2 = if max_poly == 0 { VOICE_COUNT as i32 } else { max_poly.clamp(1, VOICE_COUNT as i32) };
    let mut evs: Vec<i32> = Vec::new();
    for nt in notes {
        evs.push(nt.start);
        if nt.release >= 0 {
            evs.push(nt.release);
        }
    }
    evs.sort_unstable();
    let mut out = vec![0.0f32; 2 * length as usize];
    let block = block.max(1);
    let mut l = vec![0.0f32; block.max(1) as usize];
    let mut r = vec![0.0f32; block.max(1) as usize];
    let mut n0: i32 = 0;
    while n0 < length {
        for nt in notes {
            if nt.start == n0 {
                plugin.note_on(nt.key, nt.init_vol, nt.final_vol, nt.final_pan, nt.pitch_cents);
            }
            if nt.release == n0 {
                plugin.note_off(nt.key.clamp(0, 127));
            }
        }
        let mut ln = block.min(length - n0);
        for &e in &evs {
            if n0 < e && e < n0 + ln {
                ln = e - n0;
            }
        }
        l[..ln as usize].fill(0.0);
        r[..ln as usize].fill(0.0);
        let sb = if song_pos >= 0.0 { song_pos + n0 as f64 * bpm / (60.0 * sample_rate) } else { -1.0 };
        plugin.render(&mut l, &mut r, ln as usize, sb);
        for j in 0..ln {
            out[2 * (n0 + j) as usize] = l[j as usize];
            out[2 * (n0 + j) as usize + 1] = r[j as usize];
        }
        n0 += ln;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> Vec<u8> {
        // tests.cpp gmsTestState(): "Syn4", NoWave paths, the documented parameter set.
        let mut p = [0.0f32; PARAM_COUNT];
        for &i in &[1usize, 2, 44, 55, 56, 57, 58, 59, 60, 207, 208, 209, 210, 211] {
            p[i] = 0.5;
        }
        p[0] = 0.75;
        p[4] = 0.1;
        p[5] = 0.4;
        p[6] = 0.6;
        p[7] = 0.3;
        p[8] = 0.8;
        p[10] = 0.2;
        p[11] = 1.0;
        p[12] = 0.45;
        p[13] = 0.55;
        p[16] = 0.6;
        p[20] = 0.2;
        p[22] = 0.5;
        p[28] = 0.5;
        p[34] = 0.4;
        p[41] = 0.2;
        p[42] = 0.6;
        p[43] = 0.5;
        p[45] = 0.8;
        p[199] = 1.0;
        p[198] = 0.8;
        p[200] = 1.0;
        p[147] = 1.0;
        p[117] = 0.3;
        p[127] = 0.6;
        p[153] = 1.0;
        p[123] = 0.5;
        p[133] = 0.4;
        p[143] = 0.4;
        p[154] = 1.0;
        p[124] = 0.6;
        p[134] = 0.5;
        p[206] = 1.0;
        p[207] = 0.7;
        p[211] = 0.3;
        let mut preset = Vec::new();
        preset.extend_from_slice(b"4nyS");
        for path in ["NoSuchDir\\NoWave A.wav", "NoSuchDir\\NoWave B.wav", "NoSuchDir\\NoWave C.wav", "", "", "", ""] {
            preset.extend_from_slice(path.as_bytes());
            preset.resize(preset.len() + (512 - path.len()), 0);
        }
        preset.extend_from_slice(&0i32.to_le_bytes());
        preset.extend_from_slice(&0i32.to_le_bytes());
        preset.extend_from_slice(&0i32.to_le_bytes());
        for v in p {
            preset.extend_from_slice(&v.to_le_bytes());
        }
        preset.extend_from_slice(b"LYNX test");
        preset.resize(preset.len() + (512 - 9), 0);
        let mut s = Vec::new();
        s.extend_from_slice(b"SSLF");
        s.extend_from_slice(&(preset.len() as u32).to_le_bytes());
        s.extend_from_slice(&preset);
        s
    }

    fn iv(vel: f64) -> f64 {
        (11f64.powf(vel / 100.0) - 1.0) / 10.0
    }

    #[test]
    fn state_parsing_matches_the_cpp_test() {
        let blob = test_state();
        assert!(gms_state_usable(&blob));
        assert_eq!(gms_wave_names(&blob), vec!["NoWave A".to_string(), "NoWave B".to_string(), "NoWave C".to_string()]);
        assert_eq!(gms_param_offset(&blob, 12), 8 + 4 + 7 * 512 + 12 + 4 * 12);
        assert!(gms_param_offset(&blob, 212) < 0);
        let mut broken = blob.clone();
        broken[8] = b'X';
        assert!(!gms_state_usable(&broken));
        assert!(!gms_state_usable(&blob[..2000]));
    }

    #[test]
    fn reference_render_matches_golden_samples() {
        // tests.cpp gms_engine: golden samples of the round-39 model at 44.1 kHz, host blocks of 512.
        let blob = test_state();
        let notes = [
            RefNote { start: 0, key: 60, init_vol: iv(100.0) as f32 as f64, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: 30000 },
            RefNote { start: 11025, key: 64, init_vol: iv(80.0) as f32 as f64, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: 40000 },
            RefNote { start: 22050, key: 67, init_vol: iv(110.0) as f32 as f64, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: 52000 },
        ];
        let y = render_reference(&blob, &notes, 44100.0, 66150, "", 512, 140.0, 0, -1.0, true);
        assert_eq!(y.len(), 2 * 66150);
        let golden: [(usize, f32, f32); 8] = [
            (100, 0.0298744496, 0.0198248848),
            (5000, 0.0669416264, 0.0666475743),
            (15000, -0.005992427, 0.013085857),
            (25000, 0.0102018276, 0.0130400788),
            (35000, -0.0679694712, -0.0050432696),
            (45000, -0.0161557719, 0.154340729),
            (55000, -0.00719845621, 0.0182181317),
            (66000, 0.0389953516, 0.0104107196),
        ];
        for (i, gl, gr) in golden {
            assert!((y[2 * i] - gl).abs() < 1e-6, "L @{i}: {} vs {gl}", y[2 * i]);
            assert!((y[2 * i + 1] - gr).abs() < 1e-6, "R @{i}: {} vs {gr}", y[2 * i + 1]);
        }
        let e: f64 = y.iter().map(|v| (*v as f64) * (*v as f64)).sum();
        let rms = (e / y.len() as f64).sqrt();
        assert!((rms - 0.0790270452795).abs() < 1e-6, "rms {rms}");
    }

    #[test]
    fn instrument_matches_reference_on_block_boundaries() {
        // tests.cpp gms_engine instrument part: V=1 centre, velocity 0.78125, release at block 10.
        let blob = test_state();
        let mut ch = ChannelDef { instrument: InstrumentKind::Gms, ..Default::default() };
        ch.plugin_state = lynx_core::cowvector::CowVector::from_vec(blob.clone());
        let mut inst = make_gms_instrument();
        inst.configure(&ch, 140.0);
        inst.prepare(44100.0);
        let mut l = vec![0.0f32; 8192];
        let mut r = vec![0.0f32; 8192];
        for b in 0..16 {
            if b == 0 {
                inst.note_on(60, 0.78125);
            }
            if b == 10 {
                inst.note_off(60);
            }
            inst.render(&mut l[b * 512..b * 512 + 512], &mut r[b * 512..b * 512 + 512], 512, 1.0, 1.0);
        }
        let init_vol = (11f64.powf(1.28 * 0.78125) - 1.0) / 10.0;
        let reference = render_reference(
            &blob,
            &[RefNote { start: 0, key: 60, init_vol, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: 5120 }],
            44100.0, 8192, "", 512, 140.0, 0, -1.0, true,
        );
        let mut diff = 0.0f64;
        let mut energy = 0.0f64;
        for i in 0..8192 {
            diff = diff.max((l[i] as f64 - reference[2 * i] as f64).abs()).max((r[i] as f64 - reference[2 * i + 1] as f64).abs());
            energy += l[i] as f64 * l[i] as f64;
        }
        assert_eq!(diff, 0.0);
        assert!(energy > 1e-3);
    }

    #[test]
    fn render_reference_rejects_unusable_state() {
        assert!(render_reference(&[0u8; 100], &[RefNote::new(0, 60)], 44100.0, 512, "", 512, 140.0, 0, -1.0, true).is_empty());
        assert!(render_reference(&test_state(), &[RefNote::new(0, 60)], 44100.0, 0, "", 512, 140.0, 0, -1.0, true).is_empty());
    }
}
