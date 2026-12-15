//! Port of `src/core/BassDrum.{h,cpp}`: FL Studio's BassDrum.
//!
//! Two oscillators reading a 1024-point table with a falling pitch sweep (base, peak, slide; the second detuned
//! and delayed), a click added to their phase, an optional noise-sample layer (four one-pole lowpasses, an A/D/S
//! envelope, a start delay), the duration ramp and the attack smoother; the voice is linearly resampled to the
//! output rate, then the drive saturator, the 42 Hz high-pass and the level. Note-offs do not shorten a note.
//!
//! The C++ `renderReference` reads the table and noise samples from the user's installation; here they are
//! inputs (`render_reference`), so nothing of the installation is bundled. Float/double types and the operation
//! order follow the C++ (including MSVC's CRT `powf` and the vector sine).

use std::f64::consts::TAU;

use crate::drum_param_ranges as drumranges;
use crate::file_provider::{self, FileProvider};
use crate::native_data;
use lynx_dsp_b::host_slide::{HostSlide, LiveChannelPitch};
use lynx_instruments::instrument::{Instrument, NoteIdentity};

const VOICE_COUNT: usize = 99;
const CHUNK: usize = 512;

fn i32_at(d: &[u8], o: usize) -> i32 {
    if o + 4 > d.len() {
        return 0;
    }
    let mut b = [0u8; 4];
    b.copy_from_slice(&d[o..o + 4]);
    i32::from_le_bytes(b)
}

fn bits_of_f32(f: f32) -> u32 {
    f.to_bits()
}

fn bits_of_f64(d: f64) -> u64 {
    d.to_bits()
}

fn from_bits_f64(q: u64) -> f64 {
    f64::from_bits(q)
}

// ---- the engine's statically linked CRT math ----

struct PowTables {
    rcp: [f64; 258],
    lg: [f64; 258],
    e2: [f64; 64],
}

fn pow_tables() -> &'static PowTables {
    use std::sync::OnceLock;
    static T: OnceLock<PowTables> = OnceLock::new();
    T.get_or_init(|| {
        let mut rcp = [0.0; 258];
        let mut lg = [0.0; 258];
        let mut e2 = [0.0; 64];
        for i in 0..258 {
            rcp[i] = 2.0 / (1.0 + i as f64 / 256.0);
            lg[i] = (1.0 + i as f64 / 256.0).ln();
        }
        for j in 0..64 {
            e2[j] = (j as f64 / 64.0).exp2();
        }
        PowTables { rcp, lg, e2 }
    })
}

fn exp_tail(t: f64, fma_path: bool) -> Option<f32> {
    if t > 88.72283935546875 {
        return Some(f32::INFINITY);
    }
    if !(t > -103.2789306640625) {
        return None;
    }
    let tables = pow_tables();
    let k = (t * 92.33248261689366).round_ties_even() as i32;
    let kd = k as f64;
    let res;
    if fma_path {
        let r = (-kd).mul_add(0.010830424696249145, t);
        let mut p = 0.16666666666666666f64.mul_add(r, 0.5);
        p = p.mul_add(r, 1.0);
        p *= r;
        res = p.mul_add(tables.e2[(k & 63) as usize], tables.e2[(k & 63) as usize]);
    } else {
        let r = t - kd * 0.010830424696249145;
        let p = (r * r) * (r * 0.16666666666666666 + 0.5) + r;
        res = p * tables.e2[(k & 63) as usize] + tables.e2[(k & 63) as usize];
    }
    let res = from_bits_f64(bits_of_f64(res).wrapping_add(((k >> 6) as i64 as u64) << 52));
    Some(res as f32)
}

/// A 32-bit sine of the CRT's vector routine (SSE path), used by `sincosf` for |x| ≥ 2⁻¹³.
fn vsinf(x: f32) -> f32 {
    let u = |b: u32| f32::from_bits(b);
    let inv_pi = u(0x3ea2f983);
    let magic = u(0x4b400000);
    let p1 = u(0x40490000);
    let p2 = u(0x3a7da000);
    let p3 = u(0x34222000);
    let p4 = u(0x2cb4611a);
    let c9 = u(0x362edef8);
    let c7 = u(0xb94fb7ff);
    let c5 = u(0x3c088766);
    let c3 = u(0xbe2aaaa6);
    let ax = x.abs();
    let neg = x.is_sign_negative();
    let k = ax * inv_pi + magic;
    let kb = bits_of_f32(k);
    let n = k - magic;
    let mut r = ax - p1 * n;
    r -= p2 * n;
    r -= p3 * n;
    r -= p4 * n;
    let r2 = r * r;
    if (kb & 1) != 0 {
        r = -r;
    }
    let mut p = c9 * r2 + c7;
    p = p * r2 + c5;
    p = p * r2 + c3;
    let t = (r2 * p) * r;
    let y = r + t;
    if neg { -y } else { y }
}

fn sincosf32(x: f32, s: &mut f32, c: &mut f32) {
    let ax = x.abs();
    if ax < 0.000122070312 {
        *s = x;
        *c = 1.0 - (ax * ax) * 0.5;
        return;
    }
    *s = vsinf(x);
    *c = vsinf(ax + 1.57079637);
}

/// FL's CRT `powf` as the engine computes it (the FMA path; bit-exact with the DLL on the tested range).
pub fn powf_msvc(x: f32, y: f32) -> f32 {
    let xb = bits_of_f32(x);
    let yb = bits_of_f32(y);
    if (yb & 0x7fff_ffff) == 0 {
        return 1.0;
    }
    if yb == 0x3f80_0000 {
        return x;
    }
    if !(x > 0.0) || !x.is_finite() || !y.is_finite() {
        return if x == 0.0 {
            if y > 0.0 { 0.0 } else { f32::INFINITY }
        } else {
            (x as f64).powf(y as f64) as f32
        };
    }
    let xd = x as f64;
    let yd = y as f64;
    if xb < 0x3f88_0000 && (xd - 1.0).abs() < 0.0625 {
        // near 1: series logarithm, then the SSE exponential
        let d = xd - 1.0;
        let s = d / (d + 2.0);
        let sd = s * d;
        let u = s + s;
        let u2 = u * u;
        let a = u2 * 0.012500000003771751 + 0.08333333333333179;
        let b = u2 * 0.0004348877777076146 + 0.0022321399879194482;
        let u3 = u * u2;
        let u7 = (u2 * u2) * u3;
        let ser = (u7 * b) + (u3 * a);
        let lnx = d + (ser - sd);
        return exp_tail(yd * lnx, false).unwrap_or(0.0);
    }
    let t = pow_tables();
    let q = bits_of_f64(xd);
    let mant = q & 0xffff_fffffffff;
    let i = ((mant >> 44) + ((mant >> 43) & 1)) as usize;
    let fbits = ((i as u64 | 0x3fe00) << 44) as u64;
    let f = from_bits_f64(fbits);
    let m = from_bits_f64(mant | 0x3fe0000000000000);
    let e = (((q >> 52) & 0x7ff) as i32 - 0x3ff) as f64;
    let r = (f - m) * t.rcp[i];
    let mut p = 0.3333333333333333f64.mul_add(r, 0.5);
    p = p.mul_add(r, 1.0);
    p *= r;
    let lnx = (e * 0.6931471805599453 + t.lg[i]) - p;
    exp_tail(yd * lnx, true).unwrap_or(0.0)
}

// ---- data ----

/// A mono sample with the engine's 4 samples of padding.
#[derive(Clone, Debug)]
pub struct Wave {
    pub s: Vec<f32>,
    pub length: usize,
}

impl Wave {
    pub fn new(samples: &[f32]) -> Self {
        let mut s = samples.to_vec();
        s.resize(s.len() + 4, 0.0);
        Self { length: samples.len(), s }
    }
}

/// Decodes a RIFF/WAVE file (the engine's `readWave`): 8/16/24/32-bit integer or 32-bit float PCM,
/// channel 0 of the first `data` chunk. `None` when it is not a usable WAV.
pub fn read_wave(b: &[u8]) -> Option<Wave> {
    if b.len() < 12 {
        return None;
    }
    let u32_at = |o: usize| -> u32 {
        if o + 4 > b.len() {
            return 0;
        }
        u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
    };
    let (mut tag, mut ch, mut bits) = (0i32, 0i32, 0i32);
    let mut data: Option<(usize, usize)> = None;
    let mut i = 12usize;
    while i + 8 <= b.len() {
        let n = u32_at(i + 4) as usize;
        if &b[i..i + 4] == b"fmt " && i + 24 <= b.len() {
            tag = b[i + 8] as i32 | (b[i + 9] as i32) << 8;
            ch = b[i + 10] as i32 | (b[i + 11] as i32) << 8;
            bits = b[i + 22] as i32 | (b[i + 23] as i32) << 8;
        }
        if &b[i..i + 4] == b"data" {
            data = Some((i + 8, n.min(b.len() - (i + 8))));
        }
        i += 8 + n + (n & 1);
    }
    let (off, size) = data?;
    if ch < 1 || !matches!(bits, 8 | 16 | 24 | 32) {
        return None;
    }
    let frame = (ch * bits / 8) as usize;
    let n = size / frame;
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        let p = &b[off + k * frame..];
        let v = if tag == 3 && bits == 32 {
            f32::from_le_bytes([p[0], p[1], p[2], p[3]])
        } else if bits == 16 {
            i16::from_le_bytes([p[0], p[1]]) as f32 * 3.05175781e-05
        } else if bits == 8 {
            let x = p[0] as f32 * 0.00392156886;
            (x - 0.5) + x - 0.5
        } else if bits == 24 {
            let u = ((p[2] as u32) << 24 | (p[1] as u32) << 16 | (p[0] as u32) << 8) >> 8;
            let v = if p[2] & 0x80 != 0 { u | 0xff00_0000 } else { u };
            (v as i32) as f32 * 1.1920929e-07 // 24-bit scale: not confirmed (no factory sample uses it)
        } else {
            i32::from_le_bytes([p[0], p[1], p[2], p[3]]) as f32 * 4.65661287e-10 // 32-bit integer: not confirmed
        };
        out.push(v);
    }
    Some(Wave::new(&out))
}

/// True for a path under LYNX's own data scheme (`lynxdata:`), not a folder of the installation.
pub fn is_own(path: &str) -> bool {
    native_data::is_own(path)
}

/// LYNX's own table: one cycle of a sine (1024 points).
pub fn own_table() -> Wave {
    Wave::new(&native_data::sine_cycle(1024))
}

/// The folder FL's files are read from through `provider`; "" = none. As the C++ `dataFolder`: the
/// saved path is located first (`nativedata::locate` — itself when it exists, else the same folder of
/// this computer's FL installation), and the folder counts only when its `sounddata` table reads.
pub fn data_folder(provider: &dyn FileProvider, saved: &str) -> String {
    if saved.is_empty() || is_own(saved) {
        return String::new();
    }
    let folder = native_data::locate(saved);
    if file_provider::read_any_separator(provider, &file_provider::join_path(&folder, "sounddata")).is_some() {
        folder
    } else {
        String::new()
    }
}

/// True when `path` resolves to BassDrum data (FL table folder) through `provider`.
/// Mirrors C++ `bassDrumDataUsable`: a usable data source exists.
pub fn data_usable(provider: &dyn FileProvider, path: &str) -> bool {
    !data_folder(provider, path).is_empty()
}

/// The noise sample `name` of `folder` (or LYNX's own noise when the folder is empty), through `provider`.
pub fn noise_for(provider: &dyn FileProvider, folder: &str, name: &str) -> Option<Wave> {
    if name.is_empty() {
        return None;
    }
    if !folder.is_empty() && !is_own_noise(name) {
        let path = file_provider::join_path(&file_provider::join_path(folder, "Noise Samples"), name);
        return read_wave(&file_provider::read_any_separator(provider, &path)?);
    }
    // LYNX's own noise (also on a channel that plays FL's table)
    Some(Wave::new(&native_data::drum_noise(name)))
}

/// The BassDrum table of `folder` (`sounddata`) through `provider`.
pub fn table_for(provider: &dyn FileProvider, folder: &str) -> Option<Wave> {
    read_wave(&file_provider::read_any_separator(provider, &file_provider::join_path(folder, "sounddata"))?)
}

/// The plugin's 23 knobs and its noise sample's file name.
#[derive(Clone, Debug, Default)]
pub struct Patch {
    pub p: [f32; 23],
    pub noise: String,
}

/// Parses a BassDrum state ("SSLF", tag 1kiK/2kiK, 23 parameters).
pub fn parse(state: &[u8]) -> Option<Patch> {
    if state.len() < 0x50C + 23 * 4 || &state[..4] != b"SSLF" {
        return None;
    }
    let tag = i32_at(state, 8);
    if tag != 0x4b696b31 && tag != 0x4b696b32 {
        return None;
    }
    let mut p = Patch::default();
    for i in 0..23 {
        p.p[i] = f32::from_le_bytes(state[0x50C + 4 * i..0x50C + 4 * i + 4].try_into().unwrap());
    }
    let start = 12 + 256;
    let mut path = String::new();
    for &b in &state[start..(start + 1024).min(state.len())] {
        if b == 0 {
            break;
        }
        path.push(b as char);
    }
    let cut = path.rfind(['/', '\\']);
    p.noise = match cut {
        Some(c) => path[c + 1..].to_string(),
        None => path,
    };
    Some(p)
}

/// True when the engine can read this BassDrum state.
pub fn state_usable(state: &[u8]) -> bool {
    parse(state).is_some()
}

/// The noise sample's file name in a state ("" = none).
pub fn noise_name(state: &[u8]) -> String {
    parse(state).map(|p| p.noise).unwrap_or_default()
}

/// True when `name` is one of LYNX's own noises.
pub fn is_own_noise(name: &str) -> bool {
    native_data::is_own_noise(name)
}

/// The state for FL: a noise that is LYNX's own is taken out. True = there was one.
pub fn take_out_own_noise(state: &mut [u8]) -> bool {
    if !is_own_noise(&noise_name(state)) {
        return false;
    }
    let start = 12 + 256;
    if start + 1024 <= state.len() {
        state[start..start + 1024].fill(0);
    }
    true
}

/// Byte offset of parameter `index` (0…22) inside the state, or −1.
pub fn param_offset(state: &[u8], index: i64) -> i64 {
    if state_usable(state) && (0..23).contains(&index) { 0x50C + 4 * index } else { -1 }
}

// ---- engine ----

#[derive(Clone, Copy, Debug, PartialEq)]
struct Resampler {
    buf: [f32; 2056],
    filled: i32,
    n: i32,
    pos: f64,
    ratio: f64,
}

impl Default for Resampler {
    fn default() -> Self {
        Self { buf: [0.0; 2056], filled: 0, n: 0, pos: 0.0, ratio: 0.0 }
    }
}

impl Resampler {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn prepare(&mut self, r: f64, count: i32) -> (i32, i32) {
        self.ratio = r;
        self.n = count;
        let start = self.filled;
        let need = (count as f64 * r + self.pos) as i32 - start + 2;
        self.filled = start + need;
        (need, start)
    }

    fn produce(&mut self, out: &mut [f32]) {
        for k in 0..self.n as usize {
            let i = self.pos as i32;
            let fr = (self.pos - i as f64) as f32;
            out[k] = if i < 0 || i >= 2048 { 0.0 } else { (1.0 - fr) * self.buf[i as usize] + fr * self.buf[i as usize + 1] };
            self.pos += self.ratio;
        }
        let e = self.pos as i32;
        let rem = self.filled - e;
        if rem > 0 {
            self.buf.copy_within(e as usize..(e + rem) as usize, 0);
        }
        self.filled = rem;
        self.pos -= e as f64;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct HighPass {
    f: f32,
    q: f32,
    fs: f32,
    b0: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl HighPass {
    fn flush(v: f32) -> f32 {
        if v < 9.99999972e-10 && -9.99999972e-10 < v { 0.0 } else { v }
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    fn setup(&mut self, nf: f32, nq: f32, nfs: f32) {
        if nf == self.f && nq == self.q && nfs == self.fs {
            return;
        }
        self.f = nf;
        self.q = nq;
        self.fs = nfs;
        let w = (nf as f64 * TAU / nfs as f64) as f32;
        let (mut sn, mut cs) = (0.0, 0.0);
        sincosf32(w, &mut sn, &mut cs);
        let nb0 = (cs + 1.0) / ((sn / nq) + 2.0);
        let g = 1.0 / (sn + nq);
        let na1 = (cs * g) * (nq * -2.0);
        let na2 = (nq - sn) * g;
        self.b0 = Self::flush(nb0);
        self.a1 = Self::flush(na1);
        self.a2 = Self::flush(na2);
    }

    fn run(&mut self, x: f32) -> f32 {
        let x = Self::flush(x);
        let y = Self::flush(((((x - (self.x1 + self.x1)) + self.x2) * self.b0) - self.y1 * self.a1) - self.a2 * self.y2);
        self.x2 = self.x1;
        self.y2 = self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

fn table_read(t: &Wave, p: f32) -> f32 {
    let n = t.length;
    let mut fr = p - (p as i32) as f32;
    if fr < 0.0 {
        fr += 1.0;
    }
    let x = n as f32 * fr;
    let i = (x as i32).max(0);
    if i >= n as i32 {
        let r = x - (n as f32 - 1.0);
        return r * t.s[0] + (1.0 - r) * t.s[n - 1];
    }
    let r = x - i as f32;
    let nx = if i == n as i32 - 1 { t.s[0] } else { t.s[i as usize + 1] };
    r * nx + (1.0 - r) * t.s[i as usize]
}

#[derive(Clone, Debug)]
struct Voice {
    note: i32,
    order: i64,
    released: bool,
    active: bool,
    vel: f32,
    ratio: f32,
    fs: f32,
    res: Resampler,
    hp: HighPass,
    drive: f32,
    lvl: f32,
    d0: f32,
    d4: f32,
    d8: f32,
    dc: f32,
    e0: f32,
    a4: f32,
    a8: f32,
    ac: f32,
    b0: f32,
    b4: f32,
    b8: f32,
    bc: f32,
    c0: f32,
    c4: f32,
    c8: f32,
    e8: f32,
    ec: f32,
    f4: f32,
    lp: f32,
    cc: i32,
    silent: i32,
    npos: f64,
    n148: f64,
    n150: f32,
    n154: f32,
    n158: f32,
    n15c: f32,
    n160: f32,
    n164: f32,
    n168: f32,
    n16c: f32,
    n180: f32,
    n170: [f32; 4],
}

impl Voice {
    fn new() -> Self {
        let mut hp = HighPass::default();
        hp.setup(100.0, 1.0, 44100.0);
        let mut v = Self {
            note: -1,
            order: 0,
            released: false,
            active: false,
            vel: 1.0,
            ratio: 1.0,
            fs: 44100.0,
            res: Resampler::default(),
            hp,
            drive: 0.0,
            lvl: 0.0,
            d0: 0.0,
            d4: 1.0,
            d8: 0.0,
            dc: 0.0,
            e0: 1.0,
            a4: 0.0,
            a8: 1.0,
            ac: 0.0,
            b0: 0.0,
            b4: 0.0,
            b8: 0.0,
            bc: 1.0,
            c0: 0.0,
            c4: 0.0,
            c8: 0.0,
            e8: 1.0,
            ec: 0.0,
            f4: 0.0,
            lp: 0.0,
            cc: 0,
            silent: 10_000_000,
            npos: 0.0,
            n148: 1.0,
            n150: 0.0,
            n154: 0.0,
            n158: 0.0,
            n15c: 0.0,
            n160: 0.0,
            n164: 0.0,
            n168: 0.0,
            n16c: 0.0,
            n180: 0.0,
            n170: [0.0; 4],
        };
        v.reset();
        v
    }

    fn reset(&mut self) {
        self.res.reset();
        self.lp = 0.0;
        self.d8 = 0.0;
        self.d0 = 0.0;
        self.n170 = [0.0; 4];
        self.active = false;
        self.hp.reset();
        self.silent = 10_000_000;
        self.note = -1;
    }
}

struct Engine {
    patch: Patch,
    t: Option<Wave>,
    noise: Option<Wave>,
    rate: f64,
    voices: Vec<Voice>,
    counter: i64,
    vel: [f32; 128],
}

impl Engine {
    fn new() -> Self {
        Self {
            patch: Patch::default(),
            t: None,
            noise: None,
            rate: 44100.0,
            voices: (0..VOICE_COUNT).map(|_| Voice::new()).collect(),
            counter: 0,
            vel: [0.0; 128],
        }
    }

    fn init(&mut self, p: Patch, table: Wave, noise: Option<Wave>, fs: f64) -> bool {
        if table.length < 2 {
            return false;
        }
        self.patch = p;
        self.t = Some(table);
        self.noise = noise;
        self.rate = fs;
        for v in &mut self.voices {
            v.fs = fs as f32;
        }
        true
    }

    fn param(&self, i: usize) -> f32 {
        self.patch.p[i].clamp(0.0, 1.0)
    }

    fn set_param(&mut self, i: i32, v: f32) {
        if (0..23).contains(&i) {
            self.patch.p[i as usize] = v;
        }
    }

    fn note_on(&mut self, note: i32, vel7: i32) {
        self.vel[note as usize] = vel7 as f32 * 0.00787401572;
        let mut v: Option<usize> = None;
        let mut old: Option<usize> = None;
        let mut old_rel: Option<usize> = None;
        for (i, w) in self.voices.iter().enumerate() {
            if w.note < 0 {
                v = Some(i);
                break;
            }
            if w.released {
                if old_rel.is_none_or(|o| w.order < self.voices[o].order) {
                    old_rel = Some(i);
                }
            } else if old.is_none_or(|o| w.order < self.voices[o].order) {
                old = Some(i);
            }
        }
        let idx = v.or(old_rel).or(old).unwrap();
        let vel = self.vel[note as usize];
        {
            let w = &mut self.voices[idx];
            w.order = self.counter;
            self.counter += 1;
            w.note = note;
            w.released = false;
            w.vel = powf_msvc(vel, 1.0);
        }
        self.start(idx);
    }

    fn note_off(&mut self, note: i32) {
        self.vel[note as usize] = 0.0;
        for w in &mut self.voices {
            if w.note == note {
                w.released = true;
            }
        }
    }

    fn any_active(&self) -> bool {
        self.voices.iter().any(|v| v.active)
    }

    fn note_sounds(&self, note: i32) -> bool {
        self.voices.iter().any(|v| v.active && v.note == note)
    }

    /// One wrapper chunk: adds into `l`/`r`.
    fn process(&mut self, n: usize, lp: &[f32; 128], rp: &[f32; 128], tp: &[f32; 128], l: &mut [f32], r: &mut [f32]) {
        let sr = self.param(1);
        let mut buf = [0.0f32; CHUNK];
        for vi in 0..self.voices.len() {
            if !self.voices[vi].active {
                continue;
            }
            let g = 2.0f64.powf(((sr - 0.5) * 4.0) as f64) as f32;
            let note = self.voices[vi].note;
            self.voices[vi].ratio =
                powf_msvc(2.0, if note >= 0 { tp[note as usize] } else { 0.0 } * 0.0833333358) * g;
            buf[..n].fill(0.0);
            self.render_voice(vi, &mut buf, n);
            let gl = if note >= 0 { lp[note as usize] } else { 1.0 };
            let gr = if note >= 0 { rp[note as usize] } else { 1.0 };
            // FL's mixer: R = x·gR + L_old (the left sum so far) and L = x·gL + L_old
            for i in 0..n {
                let l_old = l[i];
                r[i] = buf[i] * gr + l_old;
                l[i] = buf[i] * gl + l_old;
            }
        }
    }

    fn start(&mut self, vi: usize) {
        let patch = self.patch.clone();
        let p = |i: usize| patch.p[i].clamp(0.0, 1.0);
        let n = match &self.t {
            Some(t) => t.length,
            None => return,
        };
        let v = &mut self.voices[vi];
        v.active = true;
        v.silent = 0;
        v.d8 = 1.0;
        v.d0 = 1.0;
        v.d4 = 1.0;
        let inv = 1024.0 / n as f32;
        let x80 = p(4);
        v.drive = ((x80 * x80) * (x80 * x80)) * 2560.0;
        v.lvl = powf_msvc(10.0, ((p(0) - 0.5) + p(0)) - 0.5) * v.vel;
        let dur = (p(2) * p(2)) * p(2);
        if dur > 0.0 {
            v.d4 = (1.0 / ((dur * 44100.0) as f64 + 44.1)) as f32;
        }
        let base = powf_msvc(2.0, (p(6) + 1.0) * 4.0);
        let peak = (p(7) * p(7)) * (p(7) * 100.0);
        let slide = (((p(8) * p(8)) * (p(8) * 20.0)) as f64 + 0.001) as f32;
        let xm8 = inv * peak;
        v.dc = 0.0;
        v.a8 = 1.0;
        v.b0 = xm8;
        v.a4 = 0.25;
        v.bc = 1.0;
        let mut t = p(5) * p(5);
        t *= t;
        t *= t;
        v.e0 = 1.0 / (t * 100000.0 + 1.0);
        let k84 = 2.26757365e-05;
        v.ac = (base * inv) * k84;
        v.b4 = (0.0002 / slide as f64) as f32;
        let inv2 = inv * k84;
        let vb = (p(9) + p(9)) - 1.0;
        let vp = (p(10) + p(10)) - 1.0;
        let vs = (p(11) + p(11)) - 1.0;
        v.c0 = (powf_msvc(2.0, vb) * base) * inv2;
        v.c4 = powf_msvc(2.0, vp) * xm8;
        v.b8 = 0.25;
        v.c8 = (0.0002 / (powf_msvc(2.0, vs) * slide) as f64) as f32;
        v.cc = ((p(12) * p(12)) * 350.0) as i32;
        v.e8 = (powf_msvc(p(13), 0.125) * 0.25) + 0.75;
        {
            let x = p(15) as f64;
            let q = x * x;
            v.f4 = ((q * q) * x) as f32 * 25.0;
        }
        v.ec = powf_msvc(2.0, p(14) * 14.0) * k84;
        v.hp.setup(42.0, ((p(3) * p(3)) * 6.0) + 0.5, v.fs);
        v.hp.reset();
        v.npos = 0.0;
        let x90 = p(19);
        t = ((x90 - 0.5) + x90) - 0.5;
        v.n154 = ((t * t) * t) * 4410.0;
        v.n148 = 2.0f64.powf((p(20) as f64 - 0.5) * 4.0);
        t = p(21) * p(21);
        v.n150 = t + t;
        let x88 = p(17);
        t = (x88 * x88) * x88;
        t *= t;
        v.n168 = (1.0 / (t as f64 * 44100.0 + 44.1)) as f32;
        v.n16c = p(18);
        let x84 = p(16);
        if x84 >= 9.99999975e-05 {
            t = (x84 * x84) * x84;
            let rr = k84 / (t * t);
            v.n158 = 0.0;
            v.n164 = rr;
            v.n160 = rr;
            v.n15c = 1.0;
        } else {
            v.n158 = 0.99;
            v.n164 = 1.0;
            v.n160 = v.n168;
            v.n15c = v.n16c;
        }
        v.n180 = p(22) * p(22);
    }

    fn generate(&mut self, vi: usize, out: &mut [f32], n: usize) {
        let Some(tb) = &self.t else { return };
        let noise = self.noise.as_ref();
        let v = &mut self.voices[vi];
        for k in 0..n {
            let x5 = v.n154;
            let mut osc = 0.0f32;
            if !(x5 > 0.0) {
                let cp = v.e8;
                let mut ck = 0.0f32;
                if cp < 1.0 {
                    ck = table_read(tb, cp) * v.f4;
                    v.e8 = cp + v.ec;
                }
                let mut a8 = v.a8;
                a8 -= a8 * v.b4;
                v.a8 = a8;
                let mut q = a8 * a8;
                q *= q;
                let mut inc = ((q * v.b0) + 1.0) * v.ac;
                inc = inc.clamp(0.0, 0.5);
                let mut ph = inc + v.a4;
                v.a4 = ph;
                if ph > 1.0 {
                    ph -= 1.0;
                    v.a4 = ph;
                }
                osc = table_read(tb, ph + ck);
                if v.cc > 0 {
                    v.cc -= 1;
                } else {
                    let mut bc = v.bc;
                    bc -= bc * v.c8;
                    v.bc = bc;
                    q = bc * bc;
                    q *= q;
                    inc = ((q * v.c4) + 1.0) * v.c0;
                    inc = inc.clamp(0.0, 0.5);
                    ph = inc + v.b8;
                    v.b8 = ph;
                    if ph > 1.0 {
                        ph -= 1.0;
                        v.b8 = ph;
                    }
                    osc += table_read(tb, ph + ck);
                }
            }
            if x5 >= 0.0 {
                if let Some(noise) = noise {
                    let pos = v.npos;
                    let i = pos.floor();
                    let fr = (pos - (pos as i32) as f64) as f32;
                    let mut sm = 0.0f32;
                    if i >= 0.0 && i < noise.length as f64 {
                        sm = (1.0 - fr) * noise.s[i as usize] + fr * noise.s[i as usize + 1];
                    }
                    let a = v.n180;
                    let mut x = ((sm - v.n170[0]) * a) + v.n170[0];
                    v.n170[0] = x;
                    x = ((x - v.n170[1]) * a) + v.n170[1];
                    v.n170[1] = x;
                    x = ((x - v.n170[2]) * a) + v.n170[2];
                    v.n170[2] = x;
                    x = ((x - v.n170[3]) * a) + v.n170[3];
                    v.n170[3] = x;
                    v.npos = pos + v.n148;
                    let mut e = ((v.n15c - v.n158) * v.n160) + v.n158;
                    v.n158 = e;
                    if e > 0.99 {
                        v.n15c = v.n16c;
                        v.n160 = v.n168;
                        v.n158 = 0.99;
                        e = 0.99;
                    }
                    x *= v.n150;
                    let mut e2 = e * e;
                    e2 *= e2;
                    e2 *= e2;
                    e2 *= e2;
                    osc += x * e2;
                }
                if v.n154 > 0.0 {
                    let t = v.n154 - 1.0;
                    v.n154 = t;
                    if !(t > 0.0) {
                        v.n154 = 0.0;
                    }
                }
            } else {
                let t = x5 + 1.0;
                v.n154 = t;
                if t >= 0.0 {
                    v.n154 = 0.0;
                }
            }
            let mut g = 0.0f32;
            if v.d4 < 1.0 && v.d0 > 0.0 {
                let d = v.d0;
                let nd = d - v.d4;
                g = d * 7.0;
                g /= g + 1.0;
                v.d0 = nd;
            } else {
                v.d0 = 0.0;
            }
            let d8 = v.d8;
            g = ((g * 0.005) - (d8 * 0.005)) + d8;
            v.d8 = g;
            let dc = v.dc;
            v.dc = ((1.0 - dc) * v.e0) + dc;
            out[k] = (dc * dc) * (g * osc);
        }
    }

    fn render_voice(&mut self, vi: usize, out: &mut [f32], n: usize) {
        {
            if !self.voices[vi].active {
                return;
            }
        }
        let fs = self.voices[vi].fs;
        let ratio = (self.voices[vi].ratio as f64).clamp(0.25, 4.0) * (44100.0 / fs as f64);
        let most = (2048.0 / ratio) as i32;
        let most = most.clamp(1, 512) as usize;
        let mut done = 0usize;
        let mut rem = n;
        while rem > 0 {
            let m = rem.min(most);
            rem -= m;
            let (need, st) = self.voices[vi].res.prepare(ratio, m as i32);
            if need > 0 {
                let st = st as usize;
                let need = need as usize;
                // (split borrow: generate writes into the voice's own resampler buffer)
                let mut tmp = vec![0.0f32; need];
                self.generate(vi, &mut tmp, need);
                let buf = &mut self.voices[vi].res.buf;
                buf[st..st + need].copy_from_slice(&tmp);
            }
            let v = &mut self.voices[vi];
            v.res.produce(&mut out[done..]);
            done += m;
        }
        let v = &mut self.voices[vi];
        let d = v.drive;
        let h = 0.5f32;
        let n1 = h / ((d * h) + 1.0);
        let n2 = n1 / (((n1 * n1) * d) + 1.0);
        let n3 = n2 / ((((n2 * n2) * n2).abs() * d) + 1.0);
        let n4 = n3 / ((((d * n3) * n3) * (n3 * n3)) + 1.0);
        let norm = 1.0 / n4;
        for k in 0..n {
            let x = out[k];
            let sl = ((x - v.lp) * 0.7) + v.lp;
            v.lp = sl;
            let mut hp = x - sl;
            hp /= (hp.abs() * d) + 1.0;
            hp /= ((hp * hp) * d) + 1.0;
            hp /= (((hp * hp) * hp).abs() * d) + 1.0;
            hp /= (((d * hp) * hp) * (hp * hp)) + 1.0;
            let y = (hp * norm) + sl;
            let o = (v.hp.run(y) * v.lvl) * 0.4;
            out[k] = o;
            if o.abs() >= 9.99999975e-06 {
                v.silent = 0;
            } else {
                v.silent += 1;
            }
        }
        if v.silent > (v.fs * 0.0232199542) as i32 {
            v.reset();
        }
    }
}

// FL's host ComputeLRVol (x87 law A; f64 here, the documented approximation of the 80-bit path).
fn law_a(pan: f64, vol: f64, l: &mut f32, r: &mut f32) {
    let p = (pan.clamp(-1.0, 1.0)) as f32;
    let t = (1.0f64 + p as f64) * std::f64::consts::FRAC_PI_4;
    *l = (t.cos() * vol as f32 as f64) as f32;
    *r = (t.sin() * vol as f32 as f64) as f32;
}

fn vel_from_init_vol(iv: f64) -> i32 {
    let x = iv as f32 * 10.0 + 1.0;
    let v = ((x.ln() as f64) * 0.3284587264060974) as f32 * 127.0;
    ((v as f64) as i32).clamp(0, 127)
}

#[derive(Clone, Copy, Default)]
struct Held {
    on: bool,
    fvol: f64,
    fpan: f64,
    pitch_cents: f64,
    down: bool,
    slide: HostSlide,
}

struct Plugin {
    eng: Engine,
    held: [Held; 128],
}

impl Plugin {
    fn new() -> Self {
        Self { eng: Engine::new(), held: [Held::default(); 128] }
    }

    fn note_on(&mut self, key: i32, init_vol: f64, fvol: f64, fpan: f64, pitch_cents: f64) {
        let key = key.clamp(0, 127);
        if self.held[key as usize].on {
            self.eng.note_off(key);
        }
        self.held[key as usize] = Held { on: true, fvol, fpan, pitch_cents, down: true, slide: HostSlide::default() };
        self.eng.note_on(key, vel_from_init_vol(init_vol));
    }

    /// A slide note: the held keys glide to `to_cents` over `samples`.
    fn slide_to(&mut self, to_cents: f64, samples: f32) {
        for i in 0..128 {
            if self.held[i].on && self.held[i].down {
                let from = to_cents - (100.0 * i as f64 - 6000.0 + self.held[i].pitch_cents);
                self.held[i].slide.start(from as f32, samples);
            }
        }
    }

    /// The live PITCH knob / main pitch: the voices jump to it at their next advance.
    fn follow_pitch(&mut self, now: f32) {
        for h in &mut self.held {
            if h.on {
                h.slide.follow(now);
            }
        }
    }

    fn note_off(&mut self, key: i32) {
        if (0..128).contains(&key) {
            self.held[key as usize].down = false;
            self.eng.note_off(key);
        }
    }

    fn set_levels(&mut self, fvol: f64, pan_offset: f64, note_pan: &[f32; 128]) {
        for (k, h) in self.held.iter_mut().enumerate() {
            if h.on {
                h.fvol = fvol;
                h.fpan = (note_pan[k] as f64 + pan_offset).clamp(-1.0, 1.0);
            }
        }
    }

    fn idle(&self) -> bool {
        !self.eng.any_active() && self.held.iter().all(|h| !h.on)
    }

    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let mut lp = [0.0f32; 128];
        let mut rp = [0.0f32; 128];
        let mut tp = [0.0f32; 128];
        for h in &mut self.held {
            if h.slide.moving() {
                h.slide.advance_first(n as f32); // (FL's steps: moved before it renders)
            }
        }
        let (mut cl, mut cr, mut cp) = (0.0f32, 0.0f32, 0.0f32);
        let mut first = true;
        for i in 0..128 {
            if self.held[i].on {
                law_a(self.held[i].fpan, self.held[i].fvol, &mut cl, &mut cr);
                let fp = if self.held[i].slide.cents != 0.0 {
                    (100.0 * i as f64 - 6000.0 + self.held[i].pitch_cents + self.held[i].slide.cents as f64) as f32
                } else {
                    (100.0 * i as f64 - 6000.0 + self.held[i].pitch_cents) as f32
                };
                cp = ((fp as f64) * 0.01 - i as f64 + 60.0) as f32;
                if first {
                    for j in 0..i {
                        lp[j] = cl;
                        rp[j] = cr;
                        tp[j] = cp;
                    }
                    first = false;
                }
            }
            lp[i] = cl;
            rp[i] = cr;
            tp[i] = cp;
        }
        let mut c0 = 0usize;
        while c0 < n {
            let m = CHUNK.min(n - c0);
            let mut bl = [0.0f32; CHUNK];
            let mut br = [0.0f32; CHUNK];
            self.eng.process(m, &lp, &rp, &tp, &mut bl, &mut br);
            for i in 0..m {
                l[c0 + i] += bl[i];
                r[c0 + i] += br[i];
            }
            c0 += CHUNK;
        }
        for k in 0..128 {
            if self.held[k].on && self.eng.vel[k] == 0.0 && !self.eng.note_sounds(k as i32) {
                self.held[k].on = false;
            }
        }
    }
}

/// One reference note (`bassdrum::RefNote`).
#[derive(Clone, Copy, Debug)]
pub struct RefNote {
    pub start: usize,
    pub key: i32,
    pub init_vol: f64,
    pub final_vol: f64,
    pub final_pan: f64,
    pub pitch_cents: f64,
    pub release: i64,
}

impl Default for RefNote {
    fn default() -> Self {
        Self { start: 0, key: 60, init_vol: 1.0, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 }
    }
}

/// Renders like `bassdrum::renderReference`: the table and noise sample are inputs, host blocks of `block`
/// samples split at every event, wrapper chunks of 512. Interleaved stereo; empty if the state is unusable.
pub fn render_reference(
    state: &[u8],
    notes: &[RefNote],
    sample_rate: f64,
    length: usize,
    table: &[f32],
    noise_sample: Option<&[f32]>,
    block: usize,
    noise: bool,
) -> Vec<f32> {
    let Some(p) = parse(state) else { return Vec::new() };
    if length == 0 {
        return Vec::new();
    }
    let mut pl = Plugin::new();
    let ns = if noise { noise_sample.map(Wave::new) } else { None };
    if !pl.eng.init(p, Wave::new(table), ns, sample_rate) {
        return Vec::new();
    }
    let mut evs: Vec<usize> = Vec::new();
    for nt in notes {
        evs.push(nt.start);
        if nt.release >= 0 {
            evs.push(nt.release as usize);
        }
    }
    let block = block.max(1);
    let mut out = vec![0.0f32; 2 * length];
    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];
    let mut t = 0usize;
    while t < length {
        for nt in notes {
            if nt.start == t {
                pl.note_on(nt.key, nt.init_vol, nt.final_vol, nt.final_pan, nt.pitch_cents);
            }
            if nt.release == t as i64 {
                pl.note_off(nt.key.clamp(0, 127));
            }
        }
        let mut m = block.min(length - t);
        for &e in &evs {
            if t < e && e < t + m {
                m = e - t;
            }
        }
        l.fill(0.0);
        r.fill(0.0);
        pl.render(&mut l[..m], &mut r[..m]);
        for j in 0..m {
            out[2 * (t + j)] = l[j];
            out[2 * (t + j) + 1] = r[j];
        }
        t += m;
    }
    out
}

/// The BassDrum instrument front-end (`BassDrumInstrument`): the state and folder from the channel,
/// the engine behind them, and the held-note / slide / level bookkeeping.
pub struct BassDrumInstrument {
    provider: Box<dyn FileProvider>,
    state: Vec<u8>,
    dir: String,
    plugin: Option<Plugin>,
    rate: f64,
    tempo: f64,
    pitch_cents: f32,
    channel_vol: f64,
    channel_pan: f64,
    note_pan: [f32; 128],
    next_pan: f32,
    next_cents: f32,
    live: LiveChannelPitch,
    identity: NoteIdentity,
}

impl BassDrumInstrument {
    pub fn new(provider: Box<dyn FileProvider>) -> Self {
        Self {
            provider,
            state: Vec::new(),
            dir: String::new(),
            plugin: None,
            rate: 44100.0,
            tempo: 120.0,
            pitch_cents: 0.0,
            channel_vol: 1.0,
            channel_pan: 0.0,
            note_pan: [0.0; 128],
            next_pan: 0.0,
            next_cents: 0.0,
            live: LiveChannelPitch::default(),
            identity: NoteIdentity::default(),
        }
    }

    /// Builds the engine from the state and folder (silent when the data is not available).
    fn rebuild(&mut self) {
        self.plugin = None;
        let Some(p) = parse(&self.state) else { return };
        let folder = data_folder(self.provider.as_ref(), &self.dir);
        // LYNX's own table when FL's folder is not there (or the path asks for it)
        let table = if folder.is_empty() {
            own_table()
        } else {
            let Some(t) = table_for(self.provider.as_ref(), &folder) else { return };
            t
        };
        let noise = noise_for(self.provider.as_ref(), &folder, &p.noise);
        let mut pl = Plugin::new();
        if pl.eng.init(p, table, noise, self.rate) {
            self.plugin = Some(pl);
        }
    }
}

impl Instrument for BassDrumInstrument {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate;
        self.rebuild();
    }

    fn configure(&mut self, channel: &lynx_core::song::ChannelDef, bpm: f64) {
        self.pitch_cents = channel.sampler.pitch * 100.0;
        self.tempo = if bpm > 0.0 { bpm } else { 120.0 };
        let state = channel.plugin_state.as_slice().to_vec();
        if state == self.state && channel.sample_path == self.dir {
            return;
        }
        self.state = state;
        self.dir = channel.sample_path.clone();
        self.rebuild();
    }

    fn note_on(&mut self, key: i32, velocity: f32) {
        let Some(pl) = self.plugin.as_mut() else { return };
        let vel = velocity.clamp(0.0, 1.0) as f64;
        let init_vol = (11.0f64.powf(1.28 * vel) - 1.0) / 10.0; // FL's Init.Vol
        let k = key.clamp(0, 127);
        self.note_pan[k as usize] = self.next_pan;
        let knob = self.pitch_cents;
        pl.note_on(
            k,
            init_vol,
            self.channel_vol,
            (self.next_pan as f64 + self.channel_pan).clamp(-1.0, 1.0),
            knob as f64 + self.next_cents as f64,
        );
        pl.held[k as usize].slide.anchor(self.live.reference(knob), 1.0);
        self.next_pan = 0.0;
        self.next_cents = 0.0;
    }

    fn note_off(&mut self, key: i32) {
        if let Some(pl) = self.plugin.as_mut() {
            pl.note_off(key);
        }
    }

    fn all_notes_off(&mut self) {
        if let Some(pl) = self.plugin.as_mut() {
            for k in 0..128 {
                if pl.held[k].on {
                    pl.note_off(k as i32);
                }
            }
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32) {
        let Some(pl) = self.plugin.as_mut() else { return };
        if n == 0 {
            return;
        }
        let vol = ((gain_left as f64 * gain_left as f64 + gain_right as f64 * gain_right as f64) * 0.5).sqrt();
        let mut pan = if vol > 0.0 { (gain_right as f64).atan2(gain_left as f64) * (4.0 / std::f64::consts::PI) - 1.0 } else { 0.0 };
        if pan.abs() < 1e-9 {
            pan = 0.0;
        }
        if vol != self.channel_vol || pan != self.channel_pan {
            self.channel_vol = vol;
            self.channel_pan = pan;
            pl.set_levels(vol, pan, &self.note_pan);
        }
        let mut done = 0;
        while done < n {
            let m = 512.min(n - done);
            pl.render(&mut left[done..done + m], &mut right[done..done + m]);
            done += 512;
        }
    }

    fn set_parameter(&mut self, index: i32, value: f32) {
        let r = drumranges::bass_drum(index);
        if let Some(pl) = self.plugin.as_mut() {
            if r.valid && value.is_finite() {
                pl.eng.set_param(index, r.raw(value));
            }
        }
    }

    fn set_next_note_expression(&mut self, pan: f32, cents: f32, _porta: bool) {
        self.next_pan = pan;
        self.next_cents = cents;
    }

    fn follows_channel_porta(&self) -> bool {
        true
    }

    fn slide_to(&mut self, key: i32, cents: f32, samples: f32) {
        if let Some(pl) = self.plugin.as_mut() {
            pl.slide_to(100.0 * (key.clamp(0, 127) - 60) as f64 + self.pitch_cents as f64 + cents as f64, samples);
        }
    }

    fn set_channel_pitch_now(&mut self, knob: f32, rest: f32) {
        self.live.set(knob, rest);
        if let Some(pl) = self.plugin.as_mut() {
            pl.follow_pitch(self.live.now());
        }
    }

    fn idle(&self) -> bool {
        self.plugin.as_ref().is_none_or(|p| p.idle())
    }

    fn note_identity(&self) -> &NoteIdentity {
        &self.identity
    }

    fn note_identity_mut(&mut self) -> &mut NoteIdentity {
        &mut self.identity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_state(noise: &str) -> Vec<u8> {
        let mut s = vec![0u8; 0x50C + 23 * 4];
        s[..4].copy_from_slice(b"SSLF");
        s[8..12].copy_from_slice(&0x4b696b31i32.to_le_bytes()); // "1kiK"
        s[12 + 256..12 + 256 + noise.len()].copy_from_slice(noise.as_bytes());
        for i in 0..23 {
            s[0x50C + 4 * i..0x50C + 4 * i + 4].copy_from_slice(&0.5f32.to_le_bytes());
        }
        s
    }

    #[test]
    fn powf_matches_a_double_reference_closely() {
        for &(x, y) in &[(2.0f32, 3.0f32), (10.0, -0.5), (0.5, 2.0), (1.0, 7.0), (3.7, 0.125), (0.0, 1.0)] {
            let got = powf_msvc(x, y);
            let want = (x as f64).powf(y as f64) as f32;
            let tol = want.abs() * 1e-6 + 1e-9;
            assert!((got - want).abs() <= tol, "powf({x}, {y}) = {got}, want {want}");
        }
        assert_eq!(powf_msvc(5.0, 0.0), 1.0);
        assert_eq!(powf_msvc(5.0, 1.0), 5.0);
    }

    #[test]
    fn state_helpers() {
        let mut s = make_state("kick.wav");
        assert!(state_usable(&s));
        assert_eq!(noise_name(&s), "kick.wav");
        assert_eq!(param_offset(&s, 0), 0x50C);
        assert_eq!(param_offset(&s, 22), 0x50C + 88);
        assert_eq!(param_offset(&s, 23), -1);
        assert!(!take_out_own_noise(&mut s));
        let mut own = make_state("LYNX boom");
        assert!(take_out_own_noise(&mut own));
        assert_eq!(noise_name(&own), "");
        let mut bad = s.clone();
        bad[0] = b'X';
        assert!(!state_usable(&bad));
        assert_eq!(param_offset(&bad, 0), -1);
    }

    #[test]
    fn a_hit_renders_and_decays() {
        // a 1024-point sine table, the defaults, one note held
        let table: Vec<f32> = (0..1024).map(|i| ((i as f64 / 1024.0) * TAU).sin() as f32).collect();
        let state = make_state("");
        let notes = [RefNote { start: 0, key: 60, ..Default::default() }];
        let out = render_reference(&state, &notes, 48000.0, 24000, &table, None, 512, false);
        assert_eq!(out.len(), 48000);
        let peak = out.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(peak > 1e-3, "peak {peak}");
        // the tail after a second is quiet (the 450 ms default decay)
        let tail = &out[2 * 20000..];
        let tail_peak = tail.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(tail_peak < peak, "tail {tail_peak} peak {peak}");
    }

    #[test]
    fn golden_vector_matches_the_cpp_reference() {
        // C++ `bassdrum::renderReference`, captured from build-cpp/bassdrumrender with the same input:
        // FNV-1a over every output sample's bits = 52a287c92083bda5 (24000 samples).
        // The 80-bit x87 intermediate is only law A's cos/sin; they are cast to f32 and match the f64 path.
        let table: Vec<f32> = (0..1024).map(|i| ((i as f64 / 1024.0) * TAU).sin() as f32).collect();
        let state = make_state("");
        let notes = [RefNote { start: 0, key: 60, ..Default::default() }];
        let out = render_reference(&state, &notes, 48000.0, 12000, &table, None, 512, false);
        let mut h: u64 = 1469598103934665603;
        for f in &out {
            h ^= f.to_bits() as u64;
            h = h.wrapping_mul(1099511628211);
        }
        assert_eq!(out.len(), 24000);
        assert_eq!(format!("{h:016x}"), "52a287c92083bda5");
    }

    #[test]
    fn bassdrum_engine_from_the_cpp_reference() {
        // Port of tests/tests.cpp TEST (bassdrum_engine)'s goldens: the synthetic state, our oscillator
        // table and pseudo-random noise, three notes at 44.1 kHz in 512-sample host blocks.
        let table: Vec<f32> = (0..1024)
            .map(|i| (0.9 * (2.0 * std::f64::consts::PI * i as f64 / 1024.0).sin()
                + 0.05 * (6.0 * std::f64::consts::PI * i as f64 / 1024.0).sin()) as f32)
            .collect();
        let mut noise = Vec::with_capacity(3000);
        let mut s: u32 = 12345;
        for _ in 0..3000 {
            s = s.wrapping_mul(1103515245).wrapping_add(12345) & 0x7fff_ffff;
            let v = ((s >> 8) % 20001) as i32 - 10000;
            noise.push(v as f32 * 3.05175781e-05);
        }
        let p: [f32; 23] = [
            0.55, 0.5, 0.6, 0.6, 0.45, 0.1, 0.3, 0.4, 0.3, 0.6, 0.4, 0.65, 0.5, 0.8, 0.15, 0.9, 0.3, 0.5, 0.6, 0.62,
            0.4, 0.5, 0.85,
        ];
        let mut state = vec![0u8; 0x50C + 92];
        state[..4].copy_from_slice(b"SSLF");
        state[4..8].copy_from_slice(&0x560u32.to_le_bytes());
        state[8..12].copy_from_slice(b"2kiK");
        state[12..21].copy_from_slice(b"Test kick");
        let path = b"C:/Somewhere/Noise Samples/test noise.wav";
        state[268..268 + path.len()].copy_from_slice(path);
        for (i, v) in p.iter().enumerate() {
            state[0x50C + 4 * i..0x50C + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        assert!(state_usable(&state) && noise_name(&state) == "test noise.wav");
        let notes = [
            RefNote { start: 0, key: 60, init_vol: 1.0, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 },
            RefNote { start: 6000, key: 64, init_vol: 0.6, final_vol: 0.8, final_pan: 0.4, pitch_cents: 25.0, release: 9000 },
            RefNote { start: 6100, key: 55, init_vol: 1.5, final_vol: 1.0, final_pan: -0.3, pitch_cents: 0.0, release: -1 },
        ];
        let y = render_reference(&state, &notes, 44100.0, 30000, &table, Some(&noise), 512, true);
        assert_eq!(y.len(), 60000);
        let golden: [(usize, f32, f32); 8] = [
            (50, 0.0122119058, 0.0122119058),
            (400, -0.0886279643, -0.0886279643),
            (3000, -0.0428197235, -0.0428197235),
            (6050, 0.0199260078, 0.0240648985),
            (6300, -0.257363439, -0.185516387),
            (9000, 0.268954486, 0.10506025),
            (15000, -0.0102827176, -0.0380715057),
            (25000, 0.0, 0.0),
        ];
        for &(i, l, r) in &golden {
            assert!((y[2 * i] - l).abs() < 1e-6, "left[{i}] = {} not {l}", y[2 * i]);
            assert!((y[2 * i + 1] - r).abs() < 1e-6, "right[{i}] = {} not {r}", y[2 * i + 1]);
        }
        let e: f64 = y.iter().map(|&v| (v as f64) * (v as f64)).sum();
        let rms = (e / y.len() as f64).sqrt();
        assert!((rms - 0.230007588169).abs() < 1e-6, "rms {rms}");
    }

    #[test]
    fn a_wav_decodes_and_the_provider_finds_the_data() {
        // a 16-bit mono WAV of a short ramp
        let pcm: Vec<i16> = (0..64).map(|i| (i * 500) as i16).collect();
        let bytes = wav_bytes(&pcm);
        let w = read_wave(&bytes).expect("a WAV");
        assert_eq!(w.length, 64);
        assert_eq!(w.s[10], pcm[10] as f32 * 3.05175781e-05);
        assert_eq!(w.s[64..68], [0.0; 4]); // the engine's padding
        assert!(read_wave(b"not a wav").is_none());

        let mut files = crate::file_provider::MemoryFiles::default();
        files.insert("/kit/sounddata", bytes);
        files.insert("/kit/Noise Samples/hit.wav", wav_bytes(&[100, -100, 50]));
        assert_eq!(data_folder(&files, "/kit"), "/kit");
        assert_eq!(data_folder(&files, "/other"), "");
        assert_eq!(data_folder(&files, "lynxdata:BassDrum/1"), "");
        let noise = noise_for(&files, "/kit", "hit.wav").expect("the noise");
        assert_eq!(noise.length, 3);
        assert!(noise_for(&files, "/kit", "missing.wav").is_none());
        assert!(table_for(&files, "/kit").is_some());
    }

    #[test]
    fn data_folder_locates_the_fl_installation() {
        // `dataFolder` in the C++ locates the saved path first: a channel saved with another
        // computer's FL path finds its `sounddata` in this computer's installation.
        let _guard = crate::native_data::FACTORY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use std::fs;
        let tag = format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        );
        let root = std::env::temp_dir().join(format!("lynx-bassdrum-data-{tag}"));
        let folder = root.join("Plugins").join("Fruity").join("Generators").join("BassDrum");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("sounddata"), wav_bytes(&[0, 1000, -1000])).unwrap();
        struct Restore(String);
        impl Drop for Restore {
            fn drop(&mut self) {
                crate::native_data::set_factory_data(&self.0);
            }
        }
        let _restore = Restore(crate::native_data::factory_data());
        crate::native_data::set_factory_data(&root.to_string_lossy());
        struct FsFiles;
        impl crate::file_provider::FileProvider for FsFiles {
            fn read(&self, path: &str) -> Option<Vec<u8>> {
                fs::read(path).ok()
            }
        }
        let saved = "D:\\Music\\FL Studio\\Plugins\\Fruity\\Generators\\BassDrum";
        let found = data_folder(&FsFiles, saved);
        assert_eq!(found, folder.to_string_lossy(), "the located installation folder (saved {saved})");
        assert!(data_usable(&FsFiles, saved));
        assert!(table_for(&FsFiles, &found).is_some());
        // without an installation the same saved path has no data
        crate::native_data::set_factory_data("");
        assert_eq!(data_folder(&FsFiles, saved), "");
        assert!(!data_usable(&FsFiles, saved));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_instrument_plays_from_the_provider() {
        use crate::file_provider::MemoryFiles;
        use lynx_core::cowvector::CowVector;
        use lynx_core::song::ChannelDef;

        let pcm: Vec<i16> = (0..1024).map(|i| (((i as f64 / 1024.0) * TAU).sin() * 32767.0).round() as i16).collect();
        let mut files = MemoryFiles::default();
        files.insert("/kit/sounddata", wav_bytes(&pcm));

        let mut inst = BassDrumInstrument::new(Box::new(files));
        inst.prepare(48000.0);
        let mut ch = ChannelDef::default();
        ch.plugin_state = CowVector::from_vec(make_state(""));
        ch.sample_path = "/kit".to_string();
        inst.configure(&ch, 120.0);
        assert!(inst.idle());
        inst.note_on(60, 1.0);
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        inst.render(&mut l, &mut r, 512, 1.0, 1.0);
        assert!(l.iter().any(|&x| x != 0.0));
        // a slide moves the sounding note
        inst.slide_to(60, 100.0, 1000.0);
        let mut l2 = vec![0.0f32; 512];
        let mut r2 = vec![0.0f32; 512];
        inst.render(&mut l2, &mut r2, 512, 1.0, 1.0);
        assert_ne!(l2, l);
        inst.note_off(60);
        inst.all_notes_off();
        assert!(inst.follows_channel_porta());
    }

    fn wav_bytes(pcm: &[i16]) -> Vec<u8> {
        let mut o = Vec::new();
        let bytes = (pcm.len() * 2) as u32;
        o.extend_from_slice(b"RIFF");
        o.extend_from_slice(&(36 + bytes).to_le_bytes());
        o.extend_from_slice(b"WAVEfmt ");
        o.extend_from_slice(&16u32.to_le_bytes());
        o.extend_from_slice(&1u16.to_le_bytes());
        o.extend_from_slice(&1u16.to_le_bytes());
        o.extend_from_slice(&44100u32.to_le_bytes());
        o.extend_from_slice(&(44100u32 * 2).to_le_bytes());
        o.extend_from_slice(&2u16.to_le_bytes());
        o.extend_from_slice(&16u16.to_le_bytes());
        o.extend_from_slice(b"data");
        o.extend_from_slice(&bytes.to_le_bytes());
        for s in pcm {
            o.extend_from_slice(&s.to_le_bytes());
        }
        o
    }

    #[test]
    fn the_noise_layer_adds_to_the_hit() {
        let table: Vec<f32> = (0..1024).map(|i| ((i as f64 / 1024.0) * TAU).sin() as f32).collect();
        let noise: Vec<f32> = (0..4096).map(|i| ((i * 2654435761u32 as usize) as f32 / u32::MAX as f32) - 0.5).collect();
        let mut state = make_state("n.wav");
        // a noise start of 0 and a noise level: knob 16 = level, 17 = decay, 22 = filter
        for i in [16, 17, 22] {
            state[0x50C + 4 * i..0x50C + 4 * i + 4].copy_from_slice(&0.7f32.to_le_bytes());
        }
        let notes = [RefNote { start: 0, key: 60, ..Default::default() }];
        let with = render_reference(&state, &notes, 48000.0, 12000, &table, Some(&noise), 512, true);
        let without = render_reference(&state, &notes, 48000.0, 12000, &table, Some(&noise), 512, false);
        assert_ne!(with, without);
    }
}

