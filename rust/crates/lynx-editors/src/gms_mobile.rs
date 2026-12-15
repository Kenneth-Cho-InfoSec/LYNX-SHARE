//! FL Studio Mobile's GMSynth module (type 2, 75 parameters), pure-logic part.
//!
//! Port of `src/core/GmsMobile.{h,cpp}` (round 190ab, clean-room from
//! `docs/analise/REA_rodada190ab_gmsynth.md`): the patch/state, the wave names, the effect kinds and the
//! shared laws. It is the ancestor of the desktop GMS (`gms`) and shares its wave spectra and tables.
//!
//! A channel imported from a .flm plays it with `instrument == gms` and `modelParams = { 1 }`;
//! `pluginState` then holds this module's own state ("FLMG", see [`write_state`]) and `samplePath` the
//! folder of FL Studio Mobile's resources (`…/Installed`), where the wave spectra
//! (`GMSynthWaveshapes/<name>.spectra`) and the filter table (`FilterTable_Ctf_Res.data`) are read at run
//! time. They belong to the user's installation and are never bundled.
//!
//! Also ported: the `Player` engine (voice generator, filter, effects and `render_reference`) below, with
//! FLM's `PocketTape` and the `Reeverb2` plate engine as documented local views (no other-crate dependency);
//! `gms_is_flm` lives in `gms`.

/// FLM's own parameter numbering (0 = the module's Enable).
pub mod param {
    pub const ENABLE: usize = 0;
    pub const LEVEL: usize = 1;
    pub const PAN: usize = 2;
    pub const AMP_ATTACK: usize = 3;
    pub const AMP_DECAY: usize = 4;
    pub const AMP_SUSTAIN: usize = 5;
    pub const AMP_RELEASE: usize = 6;
    pub const OSC_B_PITCH: usize = 11;
    pub const OSC_B_DETUNE: usize = 12;
    pub const OSC_B_MIX: usize = 13;
    pub const OSC_B_PHASE: usize = 14;
    pub const OSC_MOD: usize = 15;
    pub const OSC_MOD_KIND: usize = 16;
    pub const OSC_MOD_ATTACK: usize = 17;
    pub const OSC_MOD_DECAY: usize = 18;
    pub const OSC_MOD_CONTOUR: usize = 19;
    pub const NOISE: usize = 20;
    pub const CUTOFF: usize = 21;
    pub const RESONANCE: usize = 22;
    pub const FILTER_KIND: usize = 23;
    pub const FILTER_KEYBOARD: usize = 24;
    pub const FILTER_ATTACK: usize = 25;
    pub const FILTER_DECAY: usize = 26;
    pub const FILTER_CONTOUR: usize = 27;
    pub const TRANSPOSE: usize = 28;
    pub const SLIDE_TIME: usize = 29;
    pub const SINGLE_VOICE: usize = 30;
    pub const AUTO_PORTAMENTO: usize = 31;
    pub const LFO_RATE: usize = 32;
    pub const LFO_SHAPE: usize = 33;
    pub const LFO_AMOUNT: usize = 34;
    pub const LFO_DEST: usize = 35;
    pub const EG_ATTACK: usize = 36;
    pub const EG_DECAY: usize = 37;
    pub const EG_SUSTAIN: usize = 38;
    pub const EG_RELEASE: usize = 39;
    pub const EG_CONTOUR: usize = 40;
    pub const EG_DEST: usize = 41;
    pub const CHOIR_VOICES: usize = 42;
    pub const CHOIR_SCALE: usize = 43;
    pub const CHOIR_DETUNE: usize = 44;
    pub const CHOIR_STEREO: usize = 45;
    pub const FX_BASE: usize = 46;
    pub const FX_STRIDE: usize = 7;
    pub const EG_VELOCITY: usize = 74;
    // inside an effect slot (fxBase + fxStride · slot + …)
    pub const FX_KIND: usize = 0;
    pub const FX_ENABLE: usize = 1;
    pub const FX_SYNC: usize = 2;
    pub const FX_SHAPE: usize = 3;
    pub const FX_AMOUNT: usize = 4;
    pub const FX_X: usize = 5;
    pub const FX_Y: usize = 6;
}

pub const PARAM_COUNT: usize = 75;
pub const WAVE_COUNT: usize = 29;
pub const VOICE_COUNT: usize = 4;
pub const CHUNK_SIZE: usize = 32;

/// The wave names of the installation's `GMSynthWaveshapes` folder, in FLM's order.
pub const WAVE_NAMES: [&str; WAVE_COUNT] = [
    "Beast", "Crunch", "Devils Horn", "Digital", "Dirt", "Electro", "Filth", "Fox", "Funky", "Grubby", "Keys", "Liquid", "Ogre",
    "Rhodes", "Saw Mean", "Saw Retro", "Saw", "Silk", "Sine", "Smooth Sub", "Square Retro", "Square Smooth", "Square", "Strat",
    "String", "Throat", "Triangle", "Troll", "Vocal",
];

/// Effect kinds, FLM's order.
pub mod fx {
    pub const DIST: i32 = 0;
    pub const FLANGER: i32 = 1;
    pub const PHASER: i32 = 2;
    pub const LOW_PASS: i32 = 3;
    pub const HIGH_PASS: i32 = 4;
    pub const DELAY: i32 = 5;
    pub const REVERB: i32 = 6;
    pub const PAN: i32 = 7;
    pub const RING: i32 = 8;
    pub const VOX: i32 = 9;

    const NAMES: [&str; 10] = ["DIST", "FLNG", "PHAS", "F LP", "F HP", "DLY", "RVRB", "PAN", "RING", "VOX"];

    /// True for the kinds this engine renders (all ten since round 190dw).
    pub fn implemented(kind: i32) -> bool {
        (DIST..=VOX).contains(&kind)
    }

    pub fn name(kind: i32) -> &'static str {
        if (0..10).contains(&kind) {
            NAMES[kind as usize]
        } else {
            ""
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Patch {
    pub p: [f32; PARAM_COUNT],
    /// Index into the built-in wave list (18 = Sine).
    pub wave_a: i32,
    pub wave_b: i32,
    /// CSTM: round(3v) → 1, 2, 7, 12 semitones.
    pub bend_range: f32,
    /// CSTM: the mod wheel's amount and destination.
    pub mw_amount: f32,
    pub mw_dest: f32,
}

impl Default for Patch {
    fn default() -> Self {
        Self { p: [0.0; PARAM_COUNT], wave_a: 18, wave_b: 18, bend_range: 1.0 / 3.0, mw_amount: 0.5, mw_dest: 1.0 }
    }
}

/// The module's defaults (FLM's own default table).
pub fn default_patch() -> Patch {
    use param::*;
    let mut p = Patch::default();
    p.p[ENABLE] = 1.0;
    p.p[LEVEL] = 0.72727275;
    p.p[param::PAN] = 0.5;
    p.p[AMP_DECAY] = 1.0;
    p.p[AMP_SUSTAIN] = 1.0;
    p.p[AMP_RELEASE] = 0.2;
    for k in [7, 8, 9, 10, OSC_B_PITCH, OSC_B_DETUNE, OSC_B_MIX, OSC_MOD_CONTOUR, FILTER_CONTOUR, TRANSPOSE, LFO_AMOUNT, EG_CONTOUR] {
        p.p[k] = 0.5;
    }
    p.p[OSC_MOD_DECAY] = 1.0;
    p.p[CUTOFF] = 1.0;
    p.p[FILTER_DECAY] = 1.0;
    p.p[LFO_RATE] = 1.0;
    p.p[EG_DECAY] = 1.0;
    p.p[EG_SUSTAIN] = 1.0;
    p.p[EG_RELEASE] = 1.0;
    const KINDS: [f32; 3] = [0.11111111, 0.5555556, 0.33333334];
    for (s, kind) in KINDS.iter().enumerate() {
        let b = FX_BASE + FX_STRIDE * s;
        p.p[b + FX_KIND] = *kind;
        p.p[b + FX_AMOUNT] = 0.5;
        p.p[b + FX_X] = 0.5;
        p.p[b + FX_Y] = 0.5;
    }
    p
}

/// The wave's file base name under `GMSynthWaveshapes` ("Devils Horn" for index 2, shown as
/// "Double Spike"); "" when the index is outside the list.
pub fn wave_file_name(index: i32) -> &'static str {
    if (0..WAVE_COUNT as i32).contains(&index) {
        WAVE_NAMES[index as usize]
    } else {
        ""
    }
}

/// The channel's state: "FLMG", u32 version (1), the 75 parameters, then FLM's 20-byte CSTM chunk
/// (i32 wave A, i32 wave B, f32 bend range, f32 mod-wheel amount, f32 mod-wheel destination),
/// little-endian.
pub fn write_state(patch: &Patch) -> Vec<u8> {
    let mut s = Vec::with_capacity(8 + 4 * PARAM_COUNT + 20);
    s.extend_from_slice(b"FLMG");
    s.extend_from_slice(&1u32.to_le_bytes());
    for v in patch.p {
        s.extend_from_slice(&v.to_le_bytes());
    }
    s.extend_from_slice(&patch.wave_a.to_le_bytes());
    s.extend_from_slice(&patch.wave_b.to_le_bytes());
    s.extend_from_slice(&patch.bend_range.to_le_bytes());
    s.extend_from_slice(&patch.mw_amount.to_le_bytes());
    s.extend_from_slice(&patch.mw_dest.to_le_bytes());
    s
}

pub fn read_state(s: &[u8]) -> Option<Patch> {
    const SIZE: usize = 8 + 4 * PARAM_COUNT + 20;
    if s.len() < SIZE || &s[..4] != b"FLMG" || s[4] != 1 || s[5] != 0 || s[6] != 0 || s[7] != 0 {
        return None;
    }
    let f32at = |at: usize| f32::from_le_bytes([s[at], s[at + 1], s[at + 2], s[at + 3]]);
    let i32at = |at: usize| i32::from_le_bytes([s[at], s[at + 1], s[at + 2], s[at + 3]]);
    let mut p = Patch::default();
    for i in 0..PARAM_COUNT {
        let v = f32at(8 + 4 * i);
        p.p[i] = if v.is_finite() { v } else { 0.0 };
    }
    let c = 8 + 4 * PARAM_COUNT;
    let (a, b) = (i32at(c), i32at(c + 4));
    p.bend_range = f32at(c + 8);
    p.mw_amount = f32at(c + 12);
    p.mw_dest = f32at(c + 16);
    if !(0..WAVE_COUNT as i32).contains(&a)
        || !(0..WAVE_COUNT as i32).contains(&b)
        || !p.bend_range.is_finite()
        || !p.mw_amount.is_finite()
        || !p.mw_dest.is_finite()
    {
        return None;
    }
    p.wave_a = a;
    p.wave_b = b;
    Some(p)
}

/// The effect kind a slot's Kind parameter selects (FLM truncates 9·v in float: 0.11111111 → 1).
pub fn fx_kind_of(v: f32) -> i32 {
    trunc_i32((v * 9.0) as f64).clamp(0, 9)
}

// Truncation toward zero as cvttss2si / cvttsd2si do it (out of range or NaN → INT_MIN).
fn trunc_i32(x: f64) -> i32 {
    if !(x == x) || x >= 2147483648.0 || x < -2147483648.0 {
        return i32::MIN;
    }
    x as i32
}

/// Envelope rate per sample: attack (v = 0 → 1).
pub fn attack_rate(v: f32, fs: f64) -> f32 {
    if v == 0.0 {
        return 1.0;
    }
    (8.82 / ((v * v * v * v * 100.0) as f64 * fs)) as f32
}

pub fn decay_rate(v: f32, fs: f64) -> f32 {
    let c = v * v * v;
    (8.82 / (((c * c * v * 200.0) as f64 + 0.001) * fs)) as f32
}

pub fn amp_release_rate(v: f32, fs: f64) -> f32 {
    ((8.82 / fs) / (v as f64 + 0.001)) as f32
}

pub fn eg_release_rate(v: f32, fs: f64) -> f32 {
    (8.82 / (((v * v * v * v * 200.0) as f64 + 0.001) * fs)) as f32
}

/// The entry of `FilterTable_Ctf_Res.data` the run-time table's entry i (0…65535) is read from.
pub fn filter_file_index(i: i32) -> i32 {
    let f = 2f64.powf(i as f64 * 0.00014145113298237583 + 5.0);
    trunc_i32((f - 11.0) * 3.336982534752279).clamp(0, 65535)
}

/// The table index (number of harmonics − 1) an oscillator of frequency f plays.
pub fn table_for(f: f32, fs: f64) -> i32 {
    let fsf = fs as f32;
    if fsf * 0.0009765625 < f {
        trunc_i32(((0.5f32 / f) * fsf) as f64).clamp(0, 511)
    } else {
        511
    }
}

// ------------------------------------------------------------------------------------------------ Player engine
//
// Shortcuts vs the C++:
// - the C++ caches wave/filter tables process-wide behind a mutex; here `set_patch` loads them into the
//   player (same samples out, no shared cache).
// - `reserve` on the reverb engine only pre-sizes vectors there; here it is a capacity hint with no state.

use std::rc::Rc;

const TWO_PI: f64 = 6.283185307179586;
const TABLE_COUNT: usize = 512;
const TABLE_SIZE: usize = 1024;

fn clamp01(x: f32) -> f32 {
    let mut x = x;
    if x <= 0.0 {
        x = 0.0;
    }
    if 1.0 <= x {
        x = 1.0;
    }
    x
}

fn frac(x: f64) -> f64 {
    x - trunc_i32(x) as f64
}

fn powf32(x: f32, y: f32) -> f32 {
    (x as f64).powf(y as f64) as f32
}

fn u32of(x: f64) -> u32 {
    // (uint32) of a cvttsd2si into a 64-bit register
    if !(x == x) || x >= 9.2e18 || x <= -9.2e18 {
        return 0;
    }
    x as i64 as u32
}

fn f32le(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn read_file_bytes(path: &str) -> Vec<u8> {
    if let Ok(b) = std::fs::read(path) {
        return b;
    }
    let alt: String = path.chars().map(|c| if c == '\\' { '/' } else { c }).collect();
    std::fs::read(alt).unwrap_or_default()
}

fn join_path(folder: &str, rel: &str) -> String {
    if folder.is_empty() {
        return rel.to_string();
    }
    match folder.chars().last() {
        Some('/') | Some('\\') => format!("{folder}{rel}"),
        _ => format!("{folder}/{rel}"),
    }
}

/// `<name>.spectra`: 512 magnitudes then 512 phases (f32) of harmonics 1…512. Table k (k + 1 harmonics) =
/// Σ_{h ≤ k+1} A_h·cos(2π·h·i/1024 + φ_h), accumulated in float with double products.
pub(crate) fn build_tables(file: &[u8]) -> Option<Vec<f32>> {
    if file.len() < 4096 {
        return None;
    }
    let mut t = vec![0.0f32; TABLE_COUNT * TABLE_SIZE];
    let mut acc = vec![0.0f32; TABLE_SIZE];
    for k in 0..TABLE_COUNT {
        let mag = f32le(file, 4 * k);
        let ph = f32le(file, 2048 + 4 * k);
        let h = (k as f32 + 1.0) as f64;
        let row = &mut t[k * TABLE_SIZE..(k + 1) * TABLE_SIZE];
        for i in 0..TABLE_SIZE {
            acc[i] = ((i as f64 * h * 0.006135923151542565 + ph as f64).cos() * mag as f64 + acc[i] as f64) as f32;
            row[i] = acc[i];
        }
    }
    Some(t)
}

fn wave_tables(root: &str, index: i32) -> Option<Rc<Vec<f32>>> {
    if root.is_empty() || !(0..WAVE_COUNT as i32).contains(&index) {
        return None;
    }
    let dir = join_path(root, "GMSynthWaveshapes");
    let path = join_path(&dir, &format!("{}.spectra", wave_file_name(index)));
    build_tables(&read_file_bytes(&path)).map(Rc::new)
}

/// `FilterTable_Ctf_Res.data`: 65 536 (g, k) float pairs; entry i of the run-time table is the file's entry
/// `filter_file_index(i)`, plus one guard pair for the interpolation at the top.
#[derive(Clone)]
pub(crate) struct FilterTable {
    pub g: Vec<f32>,
    pub k: Vec<f32>,
}

pub(crate) fn build_filter_table(file: &[u8]) -> Option<FilterTable> {
    if file.len() < 0x80000 {
        return None;
    }
    let mut t = FilterTable { g: vec![0.0; 65537], k: vec![0.0; 65537] };
    for i in 0..65536 {
        let j = filter_file_index(i as i32) as usize;
        t.g[i] = f32le(file, 8 * j);
        t.k[i] = f32le(file, 8 * j + 4);
    }
    t.g[65536] = t.g[65535];
    t.k[65536] = t.k[65535];
    Some(t)
}

fn filter_table(root: &str) -> Option<Rc<FilterTable>> {
    if root.is_empty() {
        return None;
    }
    let path = join_path(root, "FilterTable_Ctf_Res.data");
    build_filter_table(&read_file_bytes(&path)).map(Rc::new)
}

const SYNC_BEATS: [f32; 10] = [0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];

// Hardening: a non-finite host/patch value would poison the float pipeline (the C++ reads the same
// values through x86 conversions with undefined results). `read_state` already zeroes non-finite
// parameters; the live entry points do the same.
fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

fn sync_period(v: f32) -> f32 {
    let k = trunc_i32((v * 9.0) as f64);
    if (0..10).contains(&k) {
        SYNC_BEATS[k as usize]
    } else {
        1.0
    }
}

// FLM's tape (`core/PocketTape.h`, round 188h): a loop whose phase advances by a speed (one loop = the
// delay); each sample is recorded with its time stamp and the previous loop is read back by linear
// interpolation between stamps; the speed glides to its target by 0.1 % per sample.
#[derive(Clone, Copy)]
struct TapePoint {
    s: f32,
    t: f64,
}

impl Default for TapePoint {
    fn default() -> Self {
        Self { s: 0.0, t: 0.0 }
    }
}

#[derive(Clone)]
struct TapeLoop {
    points: Vec<TapePoint>,
    before: TapePoint,
    count: i32,
    cursor: i32,
}

impl Default for TapeLoop {
    fn default() -> Self {
        Self { points: Vec::new(), before: TapePoint { s: 0.0, t: -1.0 }, count: 0, cursor: 0 }
    }
}

#[derive(Clone)]
struct Tape {
    w: TapeLoop,
    r: TapeLoop,
    n: i32,
    pos: f64,
    v: f64,
    target: f64,
    fb: f32,
}

impl Default for Tape {
    fn default() -> Self {
        Self { w: TapeLoop::default(), r: TapeLoop::default(), n: 4, pos: 0.0, v: -1.0, target: 0.0, fb: 0.0 }
    }
}

impl Tape {
    fn allocate(&mut self, samples: i32) {
        self.n = samples;
        self.w.points = vec![TapePoint::default(); (samples + 258) as usize];
        self.r.points = vec![TapePoint::default(); (samples + 258) as usize];
    }

    fn clear(&mut self) {
        for l in [&mut self.w, &mut self.r] {
            for p in l.points.iter_mut() {
                *p = TapePoint::default();
            }
            l.before = TapePoint { s: 0.0, t: -1.0 };
            l.count = 0;
            l.cursor = 0;
        }
        self.pos = 0.0;
        self.v = -1.0;
    }

    fn tick(&mut self, x: f32) -> f32 {
        if self.r.points.is_empty() {
            self.advance(x);
            return 0.0;
        }
        let mut echo = 0.0f32;
        while self.r.cursor <= self.r.count {
            let p0 = if self.r.cursor == 0 {
                self.r.before
            } else {
                self.r.points[(self.r.cursor - 1) as usize]
            };
            let p1 = self.r.points[self.r.cursor as usize];
            if self.pos <= p1.t {
                let (t0, t1) = (p0.t as f32, p1.t as f32);
                let fr = if t0 < t1 { (self.pos - t0 as f64) / (t1 as f64 - t0 as f64) } else { 0.0 };
                echo = (p0.s as f64 + (p1.s as f64 - p0.s as f64) * fr) as f32;
                if echo > -1e-9 && echo < 1e-9 {
                    echo = 0.0;
                }
                break;
            }
            self.r.cursor += 1;
        }
        self.advance(x + echo * self.fb);
        echo
    }

    fn advance(&mut self, y: f32) {
        if self.w.points.is_empty() {
            return;
        }
        if self.v < 0.0 {
            self.v = self.target;
        }
        self.pos += self.v.clamp(1.0 / self.n as f64, 0.9);
        if self.pos >= 1.0 {
            self.w.before = if self.r.count > 0 {
                let mut b = self.r.points[(self.r.count - 1) as usize];
                b.t -= 1.0;
                b
            } else {
                TapePoint::default()
            };
            if self.w.count < self.w.points.len() as i32 {
                self.w.points[self.w.count as usize] = TapePoint { s: y, t: self.pos };
            }
            self.w.cursor = 0;
            std::mem::swap(&mut self.w, &mut self.r);
            self.pos -= 1.0;
            self.w.count = 0;
        }
        if self.w.count < self.w.points.len() as i32 - 1 {
            let c = self.w.count as usize;
            self.w.points[c] = TapePoint { s: y, t: self.pos };
            self.w.count += 1;
        }
        self.v += (self.target - self.v) * 0.001;
    }
}

// Local view of `core/Reeverb2.h`'s `reeverb2::Engine` (FL's shared plate reverb behind Fruity Reeverb 2),
// ported from `core/Reeverb2.cpp` lines 1–715 without the `Effect` host: only the `Settings`/`Engine`
// surface the GMSynth RVRB slot drives (`prepare`/`reserve`/`flush`/`set`/`process`).
mod reverb2 {
    pub const LINES: [i32; 12] = [142, 107, 379, 277, 672, 4453, 1800, 3720, 908, 4217, 2656, 3163];
    const TAPS_L: [i32; 7] = [266, 2974, 1913, 2496, 1690, 187, 1566];
    const TAPS_R: [i32; 7] = [353, 3627, 1728, 3173, 1811, 335, 621];
    const ER_LN: [i32; 8] = [1102, 2904, 3784, 4873, 5878, 7470, 9062, 9263];
    const ER_RN: [i32; 8] = [837, 1423, 2865, 3938, 5278, 5978, 7532, 9263];
    const MOD_SIZE: i32 = 4096;

    #[derive(Clone, Copy, PartialEq)]
    pub struct Settings {
        pub p: [i32; 15],
        pub tempo_predelay: bool,
        pub mid_side: bool,
    }

    impl Default for Settings {
        fn default() -> Self {
            Self { p: [75, 40, 0, 50, 100, 15, 40, 100, 500, 0, 128, 64, 64, 684, 0], tempo_predelay: false, mid_side: false }
        }
    }

    fn round_even(x: f64) -> i32 {
        x.round_ties_even() as i32
    }

    fn power025(x: f64) -> f64 {
        (0.25 * x.ln()).exp()
    }

    /// `(float) std::sin ((double) ph · 2π)` for the LFO, faster and exact (round 190kz).
    fn lfo_sine(ph: f32) -> f32 {
        let x = ph as f64 * 6.283185307179586;
        if !(x >= 0.0 && x < 6.283185307179586) {
            return x.sin() as f32;
        }
        const PI: f64 = 3.141592653589793;
        const HALF_PI: f64 = 1.5707963267948966;
        let mut r = if x > PI { x - 6.283185307179586 } else { x };
        r = if r > HALF_PI {
            PI - r
        } else if r < -HALF_PI {
            -PI - r
        } else {
            r
        };
        let r2 = r * r;
        const C: [f64; 12] = [
            1.0,
            -1.0 / 6.0,
            1.0 / 120.0,
            -1.0 / 5040.0,
            1.0 / 362880.0,
            -1.0 / 39916800.0,
            1.0 / 6227020800.0,
            -1.0 / 1307674368000.0,
            1.0 / 355687428096000.0,
            -1.0 / 121645100408832000.0,
            1.0 / 51090942171709440000.0,
            -1.0 / 25852016738884976640000.0,
        ];
        let mut q = C[11];
        for k in (0..=10).rev() {
            q = q * r2 + C[k];
        }
        let v = q * r;
        let lo = (v - 1.0e-14) as f32;
        let hi = (v + 1.0e-14) as f32;
        if lo == hi {
            lo
        } else {
            x.sin() as f32
        }
    }

    fn level_gain(v: i32, scale: f32) -> f32 {
        let x = v as f32 * scale;
        if x == 1.0 {
            return 1.0;
        }
        (((x * 2.39789534f32) as f64).exp() - 1.0) as f32 * 0.1
    }

    fn gain_matrix(gain: f32, sep: f32, mid_side: bool) -> [f32; 4] {
        // The C++ evaluates cos/sin in x87 extended precision; f64 here differs by at most a float ulp.
        let mut m: [f32; 4] = [0.0; 4];
        if sep == 0.0 {
            m = [gain, gain, 0.0, 0.0];
        } else if gain == 0.0 {
            m = [0.0; 4];
        } else {
            let a = 0.7853981633974483f64;
            let g = (gain * 1.41421354f32) as f64;
            m[0] = (a.cos() * g) as f32;
            m[1] = (a.sin() * g) as f32;
            let mut k = sep;
            if sep > 0.0 {
                k = ((sep as f64 * 5f64.ln()).exp() - 1.0) as f32 * 0.25;
            }
            let fa = (0.0f32 + k).min(1.0);
            let fb = (0.0f32 + k).min(1.0);
            m[2] = m[0] * fa * 0.5;
            m[0] = m[0] * (1.0 - fa * 0.5);
            m[3] = m[1] * fb * 0.5;
            m[1] = m[1] * (1.0 - fb * 0.5);
        }
        if mid_side {
            m[1] = -m[1];
            m[3] = -m[3];
        }
        m
    }

    #[derive(Clone, Copy)]
    struct Ramp {
        start: f32,
        inc: f32,
    }

    fn ramp(current: &mut f32, target: f32, n: i32) -> Ramp {
        const MAX_STEP: f32 = 0.001;
        let mut r = Ramp { start: *current, inc: 0.0 };
        r.inc = target - r.start;
        if r.inc != 0.0 {
            *current = target;
            r.inc /= n as f32;
            if r.inc.abs() > MAX_STEP {
                r.inc = r.inc.signum() * MAX_STEP;
                *current = r.start + r.inc * n as f32;
            }
        }
        r
    }

    fn all_pass_at(b: &mut [f32], q: &mut i32, len: i32, inp: f32, c: f32) -> f32 {
        let y = b[*q as usize] - c * inp;
        b[*q as usize] = c * y + inp;
        *q -= 1;
        if *q < 0 {
            *q = len - 1;
        }
        y
    }

    fn tap_at(b: &[f32], q: i32, len: i32, off: i32) -> f32 {
        let mut j = off + q;
        if j >= len {
            j -= len;
        }
        b[j as usize]
    }

    fn mod_read_at(b: &[f32], w: i32, dly: f32) -> f32 {
        let j = w - dly as i32;
        let fr = dly - dly as i32 as f32;
        (1.0 - fr) * b[((j - 1) & (MOD_SIZE - 1)) as usize] + fr * b[((j - 2) & (MOD_SIZE - 1)) as usize]
    }

    fn mod_write_at(b: &mut [f32], w: &mut i32, v: f32) {
        b[*w as usize] = v;
        *w = (*w + 1) & (MOD_SIZE - 1);
    }

    pub struct Engine {
        fs: i32,
        s_hc: f32,
        s_lc_h: f32,
        s_lc_x: f32,
        c_lc: f32,
        g: f32,
        c_t1: f32,
        c_t2: f32,
        c_in: f32,
        c_hc: f32,
        c_damp: f32,
        damp_a: f32,
        damp_b: f32,
        c44: f32,
        c48: f32,
        lf_a1: f32,
        lf_a2: f32,
        lf_b1: f32,
        lf_b2: f32,
        line: [Vec<f32>; 12],
        l: [i32; 12],
        p: [i32; 12],
        pre: Vec<f32>,
        er: Vec<f32>,
        pre_p: i32,
        er_p: i32,
        er_size: i32,
        tl: [i32; 7],
        tr: [i32; 7],
        er_l: [i32; 8],
        er_r: [i32; 8],
        er_wl: [f32; 8],
        er_wr: [f32; 8],
        stored_room: i32,
        md: [Vec<f32>; 2],
        mod_w: [i32; 2],
        mod_speed: f32,
        mod_depth: f32,
        lfo_phase: f32,
        mod_amount: f32,
        low_cut: f32,
        high_cut: f32,
        damping: f32,
        decay: f32,
        bass: f32,
        xover: f32,
        predelay: i32,
        room: i32,
        diffusion: i32,
        speed_in: f32,
        depth_in: f32,
        dirty: bool,
        set: Settings,
        bpm: f32,
        dry: f32,
        dry_now: f32,
        sep: f32,
        m_er: [f32; 4],
        m_er_now: [f32; 4],
        m_wet: [f32; 4],
        m_wet_now: [f32; 4],
        mono: Vec<f32>,
        wet: Vec<f32>,
        er_buf: Vec<f32>,
        inter: Vec<f32>,
    }

    impl Default for Engine {
        fn default() -> Self {
            Self {
                fs: 44100,
                s_hc: 0.0,
                s_lc_h: 0.0,
                s_lc_x: 0.0,
                c_lc: 0.0,
                g: 0.0,
                c_t1: 0.0,
                c_t2: 0.0,
                c_in: 0.0,
                c_hc: 1.0,
                c_damp: 1.0,
                damp_a: 0.0,
                damp_b: 0.0,
                c44: 0.0,
                c48: 0.0,
                lf_a1: 0.0,
                lf_a2: 0.0,
                lf_b1: 0.0,
                lf_b2: 0.0,
                line: Default::default(),
                l: [0; 12],
                p: [0; 12],
                pre: Vec::new(),
                er: Vec::new(),
                pre_p: 0,
                er_p: 0,
                er_size: 1,
                tl: [0; 7],
                tr: [0; 7],
                er_l: [0; 8],
                er_r: [0; 8],
                er_wl: [0.0; 8],
                er_wr: [0.0; 8],
                stored_room: 0,
                md: Default::default(),
                mod_w: [0; 2],
                mod_speed: 0.0,
                mod_depth: 0.0,
                lfo_phase: 0.0,
                mod_amount: 0.0,
                low_cut: 0.0,
                high_cut: 0.0,
                damping: 0.0,
                decay: 0.0,
                bass: 1.0,
                xover: 500.0,
                predelay: 1,
                room: 50,
                diffusion: 100,
                speed_in: 0.0,
                depth_in: 0.0,
                dirty: true,
                set: Settings::default(),
                bpm: 120.0,
                dry: 1.0,
                dry_now: 0.0,
                sep: 0.0,
                m_er: [0.0; 4],
                m_er_now: [0.0; 4],
                m_wet: [0.0; 4],
                m_wet_now: [0.0; 4],
                mono: Vec::new(),
                wet: Vec::new(),
                er_buf: Vec::new(),
                inter: Vec::new(),
            }
        }
    }

    impl Engine {
        pub fn new() -> Self {
            Self::default()
        }

        fn reinit(&mut self) {
            for k in 0..12 {
                self.p[k] = 0;
                self.l[k] = (LINES[k] as i64 * self.fs as i64 / 20000) as i32;
                self.line[k] = vec![0.0; self.l[k].max(1) as usize];
            }
            self.pre_p = 0;
            self.er_p = 0;
            self.pre = vec![0.0; self.predelay.max(1) as usize];
            let mut r = round_even(self.fs as f64 * 0.3163265306122449);
            let mut bits = 0;
            while r > 0 {
                r >>= 1;
                bits += 1;
            }
            self.er_size = 1 << (bits + 1);
            self.er = vec![0.0; self.er_size as usize];
            for k in 0..7 {
                self.tl[k] = (TAPS_L[k] as i64 * self.fs as i64 / 20000) as i32;
                self.tr[k] = (TAPS_R[k] as i64 * self.fs as i64 / 20000) as i32;
            }
            for m in self.md.iter_mut() {
                if m.len() != MOD_SIZE as usize {
                    *m = vec![0.0; MOD_SIZE as usize];
                }
            }
            self.clear();
        }

        fn clear(&mut self) {
            for b in self.line.iter_mut() {
                b.fill(0.0);
            }
            self.pre.fill(0.0);
            self.er.fill(0.0);
            self.s_hc = 0.0;
            self.s_lc_h = 0.0;
            self.s_lc_x = 0.0;
            self.damp_a = 0.0;
            self.damp_b = 0.0;
            self.lf_a1 = 0.0;
            self.lf_a2 = 0.0;
            self.lf_b1 = 0.0;
            self.lf_b2 = 0.0;
            for m in self.md.iter_mut() {
                m.fill(0.0);
            }
        }

        fn update(&mut self) {
            self.mod_speed = self.speed_in;
            self.mod_depth = self.depth_in;
            let fs_f = self.fs as f32;
            let inv = (1.0f64 / self.fs as f64) as f32;
            let nyq = (fs_f as f64 * 0.5) as f32;
            let one_pole = |f_in: f32| -> f32 {
                let mut f = f_in;
                if f == 0.0 {
                    return 1.0;
                }
                if nyq <= f {
                    f = nyq;
                }
                let y = (2.0 - (f as f64 * 628.3185307179587 * inv as f64).cos()) as f32;
                let s = ((y as f64 * y as f64) - 1.0).sqrt();
                (1.0 - (y as f64 - s)) as f32
            };
            if self.low_cut == 0.0 {
                self.c_lc = 0.0;
            } else {
                let f = if nyq <= self.low_cut { nyq } else { self.low_cut };
                let t = (f as f64 * 3.141592653589793 * inv as f64).tan() as f32;
                self.c_lc = ((t as f64 - 1.0) / (t as f64 + 1.0)) as f32;
            }
            self.c_hc = one_pole(self.high_cut);
            let r_room = (self.fs as i64 * (self.room as i64 + 15) / 115) as i32;
            for k in 0..12 {
                self.l[k] = ((LINES[k] as i64 * r_room as i64 / 20000) as i32).max(1);
                self.p[k] %= self.l[k];
            }
            for k in 0..7 {
                self.tl[k] = (TAPS_L[k] as i64 * r_room as i64 / 20000) as i32;
                self.tr[k] = (TAPS_R[k] as i64 * r_room as i64 / 20000) as i32;
            }
            if self.room != self.stored_room {
                self.stored_room = self.room;
                for k in 0..12 {
                    let n = self.l[k] as usize;
                    self.line[k][..n].fill(0.0);
                }
                self.er.fill(0.0);
            }
            let ln1e3 = 0.001f64.ln();
            let d = (self.diffusion as f64 * 0.01) as f32;
            let h = (inv as f64 * 0.5) as f32;
            let a0 = (self.l[0] + self.l[1]) as f32 * h;
            let a2 = (self.l[4] + self.l[8]) as f32 * h;
            let a3 = (self.l[6] + self.l[10]) as f32 * h;
            if d == 0.0 {
                self.c_in = 0.0;
                self.c_t1 = 0.0;
                self.c_t2 = 0.0;
            } else {
                self.c_in = (ln1e3 * a0 as f64 / (d as f64 * 0.07)).exp() as f32;
                self.c_t1 = (ln1e3 * a2 as f64 / (d as f64 * 0.35)).exp() as f32;
                self.c_t2 = (ln1e3 * a3 as f64 / (d as f64 * 0.51)).exp() as f32;
            }
            let sum = (self.l[5] + self.l[7] + self.l[9] + self.l[11]) as f32;
            self.g = power025((ln1e3 * sum as f64 / self.decay as f64).exp()) as f32;
            self.c_damp = one_pole(self.damping);
            let mut rho = (power025((ln1e3 * sum as f64 / (self.decay * self.bass) as f64).exp()) / self.g as f64) as f32;
            self.c48 = ((rho as f64 - 1.0) * 0.5) as f32;
            if rho as f64 > 1.0 {
                rho = 1.0;
            }
            let t = (self.xover as f64 * 3.141592653589793 * inv as f64).tan() as f32;
            self.c44 = (t - rho) / (t + rho);
            let x6 = (self.fs as f64 * (self.room + 3) as f64 * 3.3022917905026087e-07) as f32;
            for k in 0..8 {
                self.er_l[k] = round_even((ER_LN[k] as f32 * x6) as f64);
                self.er_r[k] = round_even((ER_RN[k] as f32 * x6) as f64);
                let m = if k == 0 { self.er_l[0].min(self.er_r[0]) } else { 0 } as f64;
                self.er_wl[k] = (m * 0.5 / self.er_l[k] as f64) as f32;
                self.er_wr[k] = (m * 0.36 / self.er_r[k] as f64) as f32;
            }
            self.dirty = false;
        }

        // Shared/Reverb_x64.dll's full process: mono in, wet (and early reflections) out, interleaved.
        fn reverb(&mut self, x: &[f32], wet_out: &mut [f32], er_out: Option<&mut [f32]>, n: i32) {
            if self.dirty {
                self.update();
            }
            let fs_f = self.fs as f32;
            let t1 = 1.0f32 - self.g;
            let (w25, w60, w70, w20, w50) = (t1 * 0.25 + self.g, t1 * 0.6 + self.g, t1 * 0.7 + self.g, t1 * 0.2 + self.g, t1 * 0.5 + self.g);
            let target = self.mod_depth * 0.004535147454589605f32 * fs_f;
            let inc = (self.mod_speed * self.mod_speed * self.mod_speed * 9.89999962 + 0.100000001) / fs_f;
            let smooth = 1.0f32 - (0.01f32.powf((1.0f64 / ((fs_f as f64) * 0.1)) as f32));
            let er_mask = self.er_size - 1;
            let mut p = self.p;
            let len = self.l;
            let pre_last = self.pre.len() as i32 - 1;
            let er_last = self.er_size - 1;
            let mut er_pos = self.er_p;
            let mut pre_pos = self.pre_p;
            let mut mw = self.mod_w;
            let (tl, tr, e_l, e_r, ew_l, ew_r) = (self.tl, self.tr, self.er_l, self.er_r, self.er_wl, self.er_wr);
            let (k_hc, k_lc, k_in, k_t1, k_t2, k_g, k44, k48, k_damp) =
                (self.c_hc, self.c_lc, self.c_in, self.c_t1, self.c_t2, self.g, self.c44, self.c48, self.c_damp);
            let mut phase = self.lfo_phase;
            let mut amount = self.mod_amount;
            let (mut hc, mut lc_h, mut lc_x) = (self.s_hc, self.s_lc_h, self.s_lc_x);
            let (mut a1, mut a2, mut b1, mut b2, mut d_a, mut d_b) =
                (self.lf_a1, self.lf_a2, self.lf_b1, self.lf_b2, self.damp_a, self.damp_b);
            let mut er_out = er_out;
            for i in 0..n as usize {
                let ph = phase;
                let mut nx = ph + inc;
                nx -= nx as i32 as f32;
                phase = nx;
                let diff = target - amount;
                amount = if (diff as f64).abs() < 0.01 { target } else { diff * smooth + amount + 1.0e-30 };
                let s = if amount != 0.0 { lfo_sine(ph) } else { 0.0 };
                let dly = amount * ((s + 1.0) * 0.5);
                let mut a = ((x[i] + 1.0e-30) - hc) * k_hc + hc;
                hc = a;
                let hh = (a - lc_h) * k_lc + lc_x;
                lc_x = a;
                lc_h = hh;
                if k_lc != 0.0 {
                    a = (a - hh) * 0.5 + 1.0e-30;
                }
                if let Some(eo) = er_out.as_deref_mut() {
                    let e = |off: i32| self.er[((off + er_pos) & er_mask) as usize];
                    eo[2 * i] = (((((e(e_l[0]) * ew_l[0] + e(e_l[1]) * ew_l[1]) - e(e_l[2]) * ew_l[2]) + e(e_l[3]) * ew_l[3]) + e(e_l[4]) * ew_l[4]) + e(e_l[5]) * ew_l[5]) + e(e_l[6]) * ew_l[6];
                    eo[2 * i + 1] = ((((((e(e_r[0]) * ew_r[0] - e(e_r[1]) * ew_r[1]) + e(e_r[2]) * ew_r[2]) - e(e_r[3]) * ew_r[3]) - e(e_r[4]) * ew_r[4]) + e(e_r[5]) * ew_r[5]) + e(e_r[6]) * ew_r[6]) - e(e_r[7]) * ew_r[7];
                }
                let y0 = all_pass_at(&mut self.line[0], &mut p[0], len[0], a, k_in);
                let y1 = all_pass_at(&mut self.line[1], &mut p[1], len[1], y0, k_in);
                self.er[er_pos as usize] = y0;
                er_pos -= 1;
                if er_pos < 0 {
                    er_pos = er_last;
                }
                let y2 = all_pass_at(&mut self.line[2], &mut p[2], len[2], y1, k_in);
                let y3 = all_pass_at(&mut self.line[3], &mut p[3], len[3], y2, k_in);
                let mut z = self.pre[pre_pos as usize];
                self.pre[pre_pos as usize] = y3;
                pre_pos -= 1;
                if pre_pos < 0 {
                    pre_pos = pre_last;
                }
                z += 1.0e-20;
                // tank, half A
                let mut u = self.line[11][p[11] as usize] * k_g;
                let mut f = (u - a2) * k44 + a1;
                a1 = u;
                a2 = f;
                let mut v = ((((f + u) * k48 + u) + z) - d_a) * k_damp + d_a;
                d_a = v;
                mod_write_at(&mut self.md[0], &mut mw[0], v);
                let mut w = all_pass_at(&mut self.line[4], &mut p[4], len[4], mod_read_at(&self.md[0], mw[0], dly), k_t1);
                let r = self.line[5][p[5] as usize];
                self.line[5][p[5] as usize] = w;
                p[5] -= 1;
                if p[5] < 0 {
                    p[5] = len[5] - 1;
                }
                w = all_pass_at(&mut self.line[6], &mut p[6], len[6], r * k_g, k_t2);
                self.line[7][p[7] as usize] = w;
                p[7] -= 1;
                if p[7] < 0 {
                    p[7] = len[7] - 1;
                }
                // tank, half B
                u = self.line[7][p[7] as usize] * k_g;
                f = (u - b2) * k44 + b1;
                b1 = u;
                b2 = f;
                v = ((((f + u) * k48 + u) + z) - d_b) * k_damp + d_b;
                d_b = v;
                mod_write_at(&mut self.md[1], &mut mw[1], v);
                w = all_pass_at(&mut self.line[8], &mut p[8], len[8], mod_read_at(&self.md[1], mw[1], dly), k_t1);
                let r = self.line[9][p[9] as usize];
                self.line[9][p[9] as usize] = w;
                p[9] -= 1;
                if p[9] < 0 {
                    p[9] = len[9] - 1;
                }
                w = all_pass_at(&mut self.line[10], &mut p[10], len[10], r * k_g, k_t2);
                self.line[11][p[11] as usize] = w;
                p[11] -= 1;
                if p[11] < 0 {
                    p[11] = len[11] - 1;
                }
                let t9 = |off: i32| tap_at(&self.line[9], p[9], len[9], off);
                let t10 = |off: i32| tap_at(&self.line[10], p[10], len[10], off);
                let t11 = |off: i32| tap_at(&self.line[11], p[11], len[11], off);
                let t5 = |off: i32| tap_at(&self.line[5], p[5], len[5], off);
                let t6 = |off: i32| tap_at(&self.line[6], p[6], len[6], off);
                let t7 = |off: i32| tap_at(&self.line[7], p[7], len[7], off);
                wet_out[2 * i] = ((((t9(tl[0]) - w25 * t9(tl[1])) - w70 * t10(tl[2])) - w20 * t11(tl[3])) + w60 * t5(tl[4]) + t6(tl[5])) + w50 * t7(tl[6]);
                wet_out[2 * i + 1] = (((((w25 * t5(tr[1]) + t5(tr[0])) - w70 * t6(tr[2])) - w20 * t7(tr[3])) - w60 * t9(tr[4])) + t10(tr[5])) + w50 * t11(tr[6]);
            }
            self.p = p;
            self.er_p = er_pos;
            self.pre_p = pre_pos;
            self.mod_w = mw;
            self.lfo_phase = phase;
            self.mod_amount = amount;
            self.s_hc = hc;
            self.s_lc_h = lc_h;
            self.s_lc_x = lc_x;
            self.lf_a1 = a1;
            self.lf_a2 = a2;
            self.lf_b1 = b1;
            self.lf_b2 = b2;
            self.damp_a = d_a;
            self.damp_b = d_b;
        }

        fn apply_reverb_params(&mut self) {
            let iv = self.set.p[2] * self.fs;
            let pd = if self.set.tempo_predelay {
                (iv as f64 * 0.3125 / self.bpm as f64) as f32
            } else {
                iv as f32 / 384.0
            };
            let old = self.predelay;
            self.predelay = round_even(pd as f64);
            if self.predelay != old {
                self.reinit();
            }
            self.dirty = true;
            self.decay = (self.set.p[5] * self.fs) as f32 * 0.100000001;
            self.room = self.set.p[3];
            self.diffusion = self.set.p[4];
            self.bass = self.set.p[7] as f32 * 0.00999999978;
            self.xover = self.set.p[8] as f32;
            self.low_cut = if self.set.p[0] != 19 { self.set.p[0] as f32 } else { 0.0 };
            self.high_cut = if self.set.p[1] != 221 { self.set.p[1] as f32 } else { 0.0 };
            self.damping = if self.set.p[6] != 221 { self.set.p[6] as f32 } else { 0.0 };
            self.speed_in = (self.set.p[13] as f64 / 2048.0) as f32;
            self.depth_in = (self.set.p[14] as f64 / 2048.0) as f32;
        }

        fn apply_gains(&mut self) {
            self.dry = level_gain(self.set.p[10], 0.0078125);
            self.sep = self.set.p[9] as f32 * 0.015625;
            self.m_er = gain_matrix(level_gain(self.set.p[11], 0.00390625), self.sep, self.set.mid_side);
            self.m_wet = gain_matrix(level_gain(self.set.p[12], 0.00390625), self.sep, self.set.mid_side);
        }

        fn change(&mut self, s: Settings, new_bpm: f64) {
            let old = self.set;
            let old_bpm = self.bpm;
            self.set = s;
            self.bpm = new_bpm as f32;
            let mut rev = false;
            for k in [0usize, 1, 2, 3, 4, 5, 6, 7, 8, 13, 14] {
                rev = rev || old.p[k] != s.p[k];
            }
            rev = rev || old.tempo_predelay != s.tempo_predelay || (s.tempo_predelay && old_bpm != self.bpm);
            if rev {
                self.apply_reverb_params();
            }
            self.apply_gains();
        }

        pub fn flush(&mut self) {
            self.dry_now = self.dry;
            self.m_er_now = self.m_er;
            self.m_wet_now = self.m_wet;
            self.clear();
        }

        fn add_matrix(src: &[f32], dst: &mut [f32], n: i32, m0: [f32; 4], rp: [Ramp; 4]) {
            let ramping = rp.iter().any(|r| r.inc != 0.0);
            let mut m = m0;
            if !ramping {
                if m[2] == 0.0 && m[3] == 0.0 {
                    if m[0] == 0.0 && m[1] == 0.0 {
                        return;
                    }
                    for i in 0..n as usize {
                        dst[2 * i] = src[2 * i] * m[0] + dst[2 * i];
                        dst[2 * i + 1] = src[2 * i + 1] * m[1] + dst[2 * i + 1];
                    }
                    return;
                }
                for i in 0..n as usize {
                    let (a, b) = (src[2 * i], src[2 * i + 1]);
                    dst[2 * i] = a * m[0] + b * m[2] + dst[2 * i];
                    dst[2 * i + 1] = b * m[1] + a * m[3] + dst[2 * i + 1];
                }
                return;
            }
            let mut i = 0usize;
            while i + 1 < n as usize {
                let mut m1 = [0.0f32; 4];
                for k in 0..4 {
                    m1[k] = m[k] + rp[k].inc;
                }
                let (a, b) = (src[2 * i], src[2 * i + 1]);
                dst[2 * i] = a * m[0] + b * m[2] + dst[2 * i];
                dst[2 * i + 1] = b * m[1] + a * m[3] + dst[2 * i + 1];
                let (a, b) = (src[2 * i + 2], src[2 * i + 3]);
                dst[2 * i + 2] = a * m1[0] + b * m1[2] + dst[2 * i + 2];
                dst[2 * i + 3] = b * m1[1] + a * m1[3] + dst[2 * i + 3];
                for k in 0..4 {
                    m[k] = m1[k] + rp[k].inc;
                }
                i += 2;
            }
            if i < n as usize {
                let (a, b) = (src[2 * i], src[2 * i + 1]);
                dst[2 * i] = a * m[0] + b * m[2] + dst[2 * i];
                dst[2 * i + 1] = b * m[1] + a * m[3] + dst[2 * i + 1];
            }
        }

        fn render(&mut self, io: &mut [f32], n: i32) {
            if (self.mono.len() as i32) < n {
                self.mono.resize(n as usize, 0.0);
                self.wet.resize(2 * n as usize, 0.0);
                self.er_buf.resize(2 * n as usize, 0.0);
            }
            let er_on = self.m_er.iter().any(|v| *v != 0.0) || self.m_er_now.iter().any(|v| *v != 0.0);
            for i in 0..n as usize {
                self.mono[i] = if self.set.mid_side { io[2 * i] - io[2 * i + 1] } else { io[2 * i] + io[2 * i + 1] };
            }
            let mono = std::mem::take(&mut self.mono);
            let mut wetb = std::mem::take(&mut self.wet);
            let mut ebb = std::mem::take(&mut self.er_buf);
            self.reverb(&mono, &mut wetb, if er_on { Some(&mut ebb) } else { None }, n);
            self.mono = mono;
            self.wet = wetb;
            self.er_buf = ebb;
            let dr = ramp(&mut self.dry_now, self.dry, n);
            if dr.inc == 0.0 {
                if dr.start == 0.0 {
                    io[..2 * n as usize].fill(0.0);
                } else if dr.start != 1.0 {
                    for v in io[..2 * n as usize].iter_mut() {
                        *v *= dr.start;
                    }
                }
            } else {
                let mut even = dr.start + 0.0;
                let mut odd = dr.start + dr.inc;
                let inc2 = dr.inc + dr.inc;
                let mut i = 0usize;
                while i + 8 <= n as usize {
                    for j in (0..8).step_by(2) {
                        io[2 * (i + j)] *= even;
                        io[2 * (i + j) + 1] *= even;
                        io[2 * (i + j + 1)] *= odd;
                        io[2 * (i + j + 1) + 1] *= odd;
                        even += inc2;
                        odd += inc2;
                    }
                    i += 8;
                }
                while i < n as usize {
                    io[2 * i] *= even;
                    io[2 * i + 1] *= even;
                    even += dr.inc;
                }
            }
            if er_on {
                let mut rp = [Ramp { start: 0.0, inc: 0.0 }; 4];
                let mut st = [0.0f32; 4];
                for k in 0..4 {
                    rp[k] = ramp(&mut self.m_er_now[k], self.m_er[k], n);
                    st[k] = rp[k].start;
                }
                let eb = std::mem::take(&mut self.er_buf);
                Self::add_matrix(&eb, io, n, st, rp);
                self.er_buf = eb;
            }
            {
                let mut rp = [Ramp { start: 0.0, inc: 0.0 }; 4];
                let mut st = [0.0f32; 4];
                for k in 0..4 {
                    rp[k] = ramp(&mut self.m_wet_now[k], self.m_wet[k], n);
                    st[k] = rp[k].start;
                }
                let we = std::mem::take(&mut self.wet);
                Self::add_matrix(&we, io, n, st, rp);
                self.wet = we;
            }
        }

        pub fn prepare(&mut self, sample_rate: i32, s: Settings, bpm: f64) {
            self.fs = sample_rate.max(1);
            self.set = s;
            self.bpm = bpm as f32;
            self.predelay = 1;
            self.stored_room = 0;
            self.lfo_phase = 0.0;
            self.mod_amount = 0.0;
            self.mod_w = [0, 0];
            self.reinit();
            self.apply_reverb_params();
            self.apply_gains();
            self.flush();
        }

        pub fn reserve(&mut self, sample_rate: i32, max_block: i32) {
            let fs = sample_rate.max(1);
            for k in 0..12 {
                let cap = ((LINES[k] as i64 * fs as i64 / 20000) as i32).max(1) as usize;
                self.line[k].reserve(cap);
            }
            self.pre.reserve((2 * fs + 2) as usize);
            let mut r = round_even(fs as f64 * 0.3163265306122449);
            let mut bits = 0;
            while r > 0 {
                r >>= 1;
                bits += 1;
            }
            self.er.reserve(1usize << (bits + 1));
            for m in self.md.iter_mut() {
                m.reserve(MOD_SIZE as usize);
            }
            let block = max_block.max(1) as usize;
            self.mono.reserve(block);
            self.wet.reserve(2 * block);
            self.er_buf.reserve(2 * block);
            self.inter.reserve(2 * block);
        }

        pub fn set(&mut self, s: Settings, bpm: f64) {
            if s != self.set || bpm as f32 != self.bpm {
                self.change(s, bpm);
            }
        }

        pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
            let n = left.len().min(right.len()) as i32;
            if (self.inter.len() as i32) < 2 * n {
                self.inter.resize(2 * n as usize, 0.0);
            }
            for i in 0..n as usize {
                self.inter[2 * i] = left[i];
                self.inter[2 * i + 1] = right[i];
            }
            let mut inter = std::mem::take(&mut self.inter);
            self.render(&mut inter, n);
            self.inter = inter;
            for i in 0..n as usize {
                left[i] = self.inter[2 * i];
                right[i] = self.inter[2 * i + 1];
            }
        }
    }
}

// One effect slot. FLM keeps ten objects per slot and cross-fades between them when the kind changes; a
// patch from a .flm never changes its kinds, so the slot holds the selected kind's object only.
struct Fx {
    kind: i32,
    fs: f32,
    x: f32,
    y: f32,
    period: f32,
    amount: f32,
    shape: i32,
    on: bool,
    fade: f32,
    phase: f64,
    inc: f64,
    tail: i32,
    held_l: f32,
    held_r: f32,
    hold: f32,
    ap: [[f32; 2]; 7],
    smooth_a: f32,
    smooth_b: f32,
    x1: [[f32; 4]; 2],
    x2: [[f32; 4]; 2],
    y1: [[f32; 4]; 2],
    y2: [[f32; 4]; 2],
    line_l: Vec<f32>,
    line_r: Vec<f32>,
    write_l: i32,
    write_r: i32,
    delay_l: Vec<f32>,
    delay_r: Vec<f32>,
    delay_at: i32,
    delay_length: i32,
    silent: i32,
    lp: [f32; 2],
    hp: [f32; 2],
    reverb: Option<reverb2::Engine>,
    reverb_set: reverb2::Settings,
    reverb_rate: i32,
    tape: Tape,
    ring_phase: f32,
    mix_now: f32,
    vox: [[VoxBand; 8]; 2],
}

#[derive(Clone, Copy)]
struct VoxBand {
    f: f32,
    q: f32,
    rate: f32,
    b0: f32,
    c1: f32,
    c2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Default for VoxBand {
    fn default() -> Self {
        Self { f: -1.0, q: -1.0, rate: -1.0, b0: 0.0, c1: 0.0, c2: 0.0, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }
}

fn tiny(v: f32) -> f32 {
    if v < 9.999999717180685e-10 && v > -9.999999717180685e-10 {
        0.0
    } else {
        v
    }
}

impl Default for Fx {
    fn default() -> Self {
        Self {
            kind: 1,
            fs: 44100.0,
            x: 0.5,
            y: 0.5,
            period: 0.5,
            amount: 0.0,
            shape: 0,
            on: false,
            fade: 0.0,
            phase: 0.0,
            inc: 0.0,
            tail: 0,
            held_l: 0.0,
            held_r: 0.0,
            hold: 0.0,
            ap: [[0.0; 2]; 7],
            smooth_a: -1.0,
            smooth_b: -1.0,
            x1: [[0.0; 4]; 2],
            x2: [[0.0; 4]; 2],
            y1: [[0.0; 4]; 2],
            y2: [[0.0; 4]; 2],
            line_l: Vec::new(),
            line_r: Vec::new(),
            write_l: 0,
            write_r: 0,
            delay_l: Vec::new(),
            delay_r: Vec::new(),
            delay_at: 0,
            delay_length: -1,
            silent: 0,
            lp: [0.0; 2],
            hp: [0.0; 2],
            reverb: None,
            reverb_set: reverb2::Settings::default(),
            reverb_rate: 0,
            tape: Tape::default(),
            ring_phase: 0.0,
            mix_now: 0.0,
            vox: Default::default(),
        }
    }
}

impl Fx {
    fn prepare(&mut self, rate: f32) {
        self.fs = rate;
        self.tape.allocate(trunc_i32((rate * 0.005) as f64).max(4));
        let n = trunc_i32(rate as f64 * 0.002).max(8);
        self.line_l = vec![0.0; n as usize];
        self.line_r = vec![0.0; n as usize];
        let d = (((rate * 1.5) as f64) as i32).max(2);
        self.delay_l = vec![0.0; d as usize];
        self.delay_r = vec![0.0; d as usize];
        self.phase = 0.0;
        self.reset();
    }

    fn reset(&mut self) {
        self.line_l.fill(0.0);
        self.line_r.fill(0.0);
        self.write_l = 0;
        self.write_r = 0;
        self.ap = [[0.0; 2]; 7];
        self.x1 = [[0.0; 4]; 2];
        self.x2 = [[0.0; 4]; 2];
        self.y1 = [[0.0; 4]; 2];
        self.y2 = [[0.0; 4]; 2];
        self.held_l = 0.0;
        self.held_r = 0.0;
        self.hold = 0.0;
        self.clear_delay();
        if let Some(r) = self.reverb.as_mut() {
            r.flush();
        }
        self.silent = if self.on { 0 } else { trunc_i32(self.fs as f64 * 10.0) };
        self.fade = if self.on { 1.0 } else { 0.0 };
        self.smooth_a = -1.0;
        self.smooth_b = -1.0;
        self.tail = trunc_i32(self.fs as f64 * 10.0);
        self.tape.clear();
        self.tape.fb = 0.0;
        self.ring_phase = 0.0;
        self.mix_now = 0.0;
        for side in self.vox.iter_mut() {
            for b in side.iter_mut() {
                b.x1 = 0.0;
                b.x2 = 0.0;
                b.y1 = 0.0;
                b.y2 = 0.0;
            }
        }
    }

    fn ensure_reverb(&mut self) {
        if self.kind != fx::REVERB || (self.reverb.is_some() && self.reverb_rate == trunc_i32(self.fs as f64)) {
            return;
        }
        self.reverb_rate = trunc_i32(self.fs as f64);
        let mut e = reverb2::Engine::new();
        self.reverb_set = self.reverb_settings();
        e.reserve(self.reverb_rate, 64);
        e.prepare(self.reverb_rate, self.reverb_set, 120.0);
        self.reverb = Some(e);
    }

    fn control(v: f32, lo: f32, hi: f32) -> i32 {
        let v = v.min(1.0).max(0.0);
        ((hi - lo) * v + lo + 0.5).floor() as i32
    }

    fn reverb_amount(&self) -> f32 {
        (self.x * self.x) * (self.x * 0.75)
    }

    fn reverb_settings(&self) -> reverb2::Settings {
        let mut s = reverb2::Settings::default();
        s.p = [
            Self::control(0.1, 19.0, 3000.0),
            221,
            0,
            100,
            100,
            Self::control(self.reverb_amount(), 1.0, 200.0),
            Self::control(self.y * self.y, 5.0, 221.0),
            100,
            500,
            0,
            0,
            0,
            160,
            684,
            0,
        ];
        s
    }

    fn wet_gain(&self) -> f32 {
        let t = Self::control(self.reverb_amount() * 0.2 + 0.5, -361.0, 60.0);
        if t <= -361 {
            return 0.0;
        }
        (0.3 * (10f64).powf(t as f64 * 0.005) / (((2.3978953f64 * 160.0 / 256.0).exp() - 1.0) * 0.1)) as f32
    }

    fn clear_delay(&mut self) {
        self.delay_l.fill(0.0);
        self.delay_r.fill(0.0);
        self.delay_at = 0;
        self.delay_length = -1;
        self.lp = [0.0; 2];
        self.hp = [0.0; 2];
    }

    fn set_period(&mut self, beats: f32) {
        self.period = if self.kind == fx::DELAY { beats + beats } else { beats };
        if self.period < 0.0 {
            self.period = 0.0;
        }
    }

    fn lfo(&mut self, n: i32) -> f32 {
        let v = if self.shape == 0 {
            let a = self.phase * TWO_PI;
            self.phase = frac(self.phase + self.inc);
            a.sin() as f32 * self.amount
        } else if self.shape == 1 {
            self.phase = frac(self.inc + self.phase);
            (1.0 - (self.phase + self.phase)) as f32 * self.amount
        } else {
            let r = if self.phase > 0.5 { -1.0f32 } else { 1.0 };
            self.phase = frac(self.phase + self.inc);
            r * self.amount
        };
        self.phase = frac(((n - 1) as f64) * self.inc + self.phase);
        v
    }

    fn running(&self) -> bool {
        self.on || 0.0 < self.fade || (self.kind == fx::DELAY && self.silent as f32 <= self.fs * 1.5)
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], tempo: f32, input: bool) -> bool {
        if self.fs < 1.0 || tempo < 1.0 {
            return false;
        }
        let n = l.len().min(r.len()) as i32;
        let seconds = self.period * 60.0 / tempo;
        self.inc = if seconds == 0.0 { 0.0 } else { (1.0f32 / (seconds * self.fs)) as f64 };
        let target = if self.on { 1.0 } else { 0.0 };
        match self.kind {
            fx::DIST => self.on && self.dist(l, r, n, input),
            fx::PHASER => self.running() && self.phaser(l, r, n, input, target),
            fx::LOW_PASS => self.running() && self.low_pass(l, r, n, input, target),
            fx::PAN => self.running() && self.panner(l, r, n, input, target),
            fx::DELAY => self.running() && self.delay(l, r, n, seconds, input, target),
            fx::REVERB => self.running() && self.reverb.is_some() && self.reverb_fx(l, r, n, input, target),
            fx::FLANGER => self.running() && self.flanger(l, r, n, input, target),
            fx::HIGH_PASS => self.running() && self.high_pass(l, r, n, input, target),
            fx::RING => self.running() && self.ring_mod(l, r, n, input, target),
            fx::VOX => self.running() && self.vox_fx(l, r, n, input, target),
            _ => false,
        }
    }

    fn dist(&mut self, l: &mut [f32], r: &mut [f32], n: i32, input: bool) -> bool {
        self.fade = 1.0;
        let y4 = (self.y * self.y) * (self.y * self.y);
        let step = clamp01(y4) * 256.0 + 1.0;
        let k = powf32(10.0, (self.lfo(n) + self.x) * 4.0 + 1.0);
        let gain = (0.1 - self.y * 0.089999996) * (k + 1.0);
        for i in 0..n as usize {
            let mut c = self.hold;
            if !(0.0 < c) {
                c += step;
                self.held_l = (l[i] / (l[i].abs() * k + 1.0)) * gain;
                self.held_r = (r[i] / (r[i].abs() * k + 1.0)) * gain;
            }
            self.hold = c - 1.0;
            l[i] = self.held_l;
            r[i] = self.held_r;
        }
        input
    }

    #[allow(clippy::too_many_arguments)]
    fn delay(&mut self, l: &mut [f32], r: &mut [f32], n: i32, seconds: f32, input: bool, target: f32) -> bool {
        if !input && self.fs * 1.5 < self.silent as f32 {
            self.fade = target;
            return false;
        }
        let feedback = self.x * self.x;
        let mut tone = self.y.min(1.0).max(0.0);
        tone += tone;
        let mut high = 0.0f32;
        if 1.0 < tone {
            high = tone - 1.0;
            tone = 1.0;
        }
        high *= 0.45;
        let low = tone * 0.99 + 0.01;
        let mut part = (seconds * 0.33333334) as f64;
        while 1.0 < part {
            part *= 0.5;
        }
        let size = self.delay_l.len() as i32;
        if size < 2 {
            return false;
        }
        let mut length = trunc_i32((size - 1) as f64 * part);
        if self.delay_length != -1 && length != self.delay_length {
            self.clear_delay();
        }
        self.delay_length = length;
        length = length.clamp(1, size - 1);
        for i in 0..n as usize {
            if length <= self.delay_at {
                self.delay_at = 0;
            }
            let pan = if self.shape == 0 {
                let p = (self.phase * TWO_PI).sin() as f32;
                self.phase = frac(self.phase + self.inc);
                p
            } else if self.shape == 1 {
                self.phase = frac(self.phase + self.inc);
                (1.0 - (self.phase + self.phase)) as f32
            } else {
                let p = if self.phase > 0.5 { -1.0f32 } else { 1.0 };
                self.phase = frac(self.phase + self.inc);
                p
            };
            let pan = pan * self.amount;
            self.fade += (target - self.fade) * 0.005;
            let at = self.delay_at as usize;
            let (mut wet_l, mut wet_r) = (self.lp[0], self.lp[1]);
            self.lp[0] += (self.delay_l[at] * feedback - self.lp[0]) * low;
            self.lp[1] += (self.delay_r[at] * feedback - self.lp[1]) * low;
            self.hp[0] += (wet_l - self.hp[0]) * high;
            self.hp[1] += (wet_r - self.hp[1]) * high;
            wet_l -= self.hp[0];
            wet_r -= self.hp[1];
            self.delay_l[at] = self.fade * l[i] + wet_l;
            self.delay_r[at] = self.fade * r[i] + wet_r;
            self.delay_at += 1;
            if 1.0e-4 < wet_l.abs() || 1.0e-4 < wet_r.abs() {
                self.silent = 0;
            } else {
                self.silent += 1;
            }
            l[i] = (pan + 1.0) * wet_l + l[i];
            r[i] = (1.0 - pan) * wet_r + r[i];
        }
        if 1.0e-4 <= self.fade || self.silent as f32 <= self.fs * 1.5 {
            return true;
        }
        let keep = self.silent;
        self.clear_delay();
        self.silent = keep;
        false
    }

    fn reverb_fx(&mut self, l: &mut [f32], r: &mut [f32], n: i32, input: bool, target: f32) -> bool {
        if !input && self.fs * 0.25 < self.silent as f32 {
            self.fade = target;
            return false;
        }
        let s = self.reverb_settings();
        if s != self.reverb_set {
            self.reverb_set = s;
            self.reverb.as_mut().unwrap().set(s, 120.0);
        }
        let gain = self.wet_gain();
        let mut at = 0usize;
        while at < n as usize {
            let m = 64.min(n as usize - at);
            let mut wl = [0.0f32; 64];
            let mut wr = [0.0f32; 64];
            for i in 0..m {
                self.fade += (target - self.fade) * 0.005;
                wl[i] = self.fade * l[at + i];
                wr[i] = self.fade * r[at + i];
            }
            if let Some(eng) = self.reverb.as_mut() {
                eng.process(&mut wl[..m], &mut wr[..m]);
            }
            for i in 0..m {
                l[at + i] += wl[i] * gain;
                r[at + i] += wr[i] * gain;
                if 1.0e-4 < l[at + i].abs() || 1.0e-4 < r[at + i].abs() {
                    self.silent = 0;
                } else {
                    self.silent += 1;
                }
            }
            at += m;
        }
        if self.on || 1.0e-4 <= self.fade || self.silent as f32 <= self.fs * 0.25 {
            return true;
        }
        let keep = self.silent;
        self.reset();
        self.silent = keep;
        false
    }

    fn head(&mut self, n: i32, input: bool, limit: f32, target: f32) -> bool {
        if !input {
            if limit < self.tail as f32 {
                self.fade = target;
                return false;
            }
            self.tail += n;
        } else {
            self.tail = 0;
        }
        true
    }

    fn finish(&mut self) -> bool {
        if self.on || 1.0e-4 <= self.fade {
            true
        } else {
            self.reset();
            false
        }
    }

    fn phaser(&mut self, l: &mut [f32], r: &mut [f32], n: i32, input: bool, target: f32) -> bool {
        if !self.head(n, input, self.fs * 0.25, target) {
            return false;
        }
        let h = (0.5f32 / self.fs) as f64;
        let lo = (h * 100.0) as f32;
        let fb = (powf32(self.y * 0.6, 0.33333334) as f64 * 0.98) as f32;
        let lv = self.lfo(n);
        let mut w = self.x * self.x * (lv + 1.0) * ((h * 40000.0) as f32 - lo) + lo;
        if !(0.001 <= w as f64) {
            w = 0.001;
        } else if 0.499 < w as f64 {
            w = 0.499;
        }
        let a = (1.0 - w) / (w + 1.0);
        let na = -a;
        for i in 0..n as usize {
            self.fade = (target - self.fade) * 0.005 + self.fade;
            let mut xs = [
                ((self.fade * l[i]) as f64 + 1.0e-30) as f32 + fb * self.ap[6][0],
                ((self.fade * r[i]) as f64 + 1.0e-30) as f32 + fb * self.ap[6][1],
            ];
            for s in 0..6 {
                for c in 0..2 {
                    let y = na * xs[c] + self.ap[s][c];
                    self.ap[s][c] = y * a + xs[c];
                    xs[c] = y;
                }
            }
            self.ap[6][0] = xs[0];
            self.ap[6][1] = xs[1];
            l[i] = xs[0] + l[i];
            r[i] = xs[1] + r[i];
        }
        self.finish()
    }

    fn biquad_series(&mut self, l: &mut [f32], r: &mut [f32], n: i32, input: bool, target: f32, high: bool) -> bool {
        if !self.head(n, input, self.fs, target) {
            return false;
        }
        let lv = self.lfo(n);
        let q = (self.y + self.y) * self.y + 1.0;
        let (expo, shift) = if high { (7.424f32, 5.0f32) } else { (8.28f32, 6.0f32) };
        let f = powf32(2.0, clamp01(lv + self.x) * expo + shift);
        let w = (f as f64 * TWO_PI / self.fs as f64) as f32;
        let (s, c) = ((w as f64).sin() as f32, (w as f64).cos() as f32);
        let inv = 1.0f32 / (s + q);
        let b = tiny(if high { (c + 1.0) / (s / q + 2.0) } else { (1.0 - c) / (s / q + 2.0) });
        let a1 = tiny(c * inv * (q * -2.0));
        let a2 = tiny((q - s) * inv);
        for i in 0..n as usize {
            self.fade = (target - self.fade) * 0.005 + self.fade;
            for ch in 0..2 {
                let buf: &mut [f32] = if ch == 0 { l } else { r };
                let x = buf[i] + 1.0000000031710769e-30;
                let inp = [x, self.y1[ch][0], self.y1[ch][1], self.y1[ch][2]];
                let mut yv = [0.0f32; 4];
                for j in 0..4 {
                    let ff = if high { self.x1[ch][j] * -2.0 } else { self.x1[ch][j] * 2.0 };
                    yv[j] = ((ff + inp[j] + self.x2[ch][j]) * b - self.y1[ch][j] * a1) - a2 * self.y2[ch][j];
                }
                for j in 0..4 {
                    self.x2[ch][j] = self.x1[ch][j];
                    self.x1[ch][j] = inp[j];
                    self.y2[ch][j] = self.y1[ch][j];
                    self.y1[ch][j] = yv[j];
                }
                buf[i] = (1.0 - self.fade) * x + self.fade * yv[3];
            }
        }
        self.finish()
    }

    // F LP and F HP share the series code below (identical structure, different designs and limits).
    fn low_pass(&mut self, l: &mut [f32], r: &mut [f32], n: i32, input: bool, target: f32) -> bool {
        self.biquad_series(l, r, n, input, target, false)
    }

    fn high_pass(&mut self, l: &mut [f32], r: &mut [f32], n: i32, input: bool, target: f32) -> bool {
        self.biquad_series(l, r, n, input, target, true)
    }

    fn panner(&mut self, l: &mut [f32], r: &mut [f32], n: i32, input: bool, target: f32) -> bool {
        if !self.head(n, input, self.fs, target) {
            return false;
        }
        let depth = self.y.sqrt();
        let pos = self.lfo(n) + self.x;
        if self.smooth_a < 0.0 {
            self.smooth_a = pos;
        }
        if self.smooth_b < 0.0 {
            self.smooth_b = depth;
        }
        let size = self.line_l.len() as i32;
        if size < 4 {
            return self.finish();
        }
        let span = (size - 4) as f32;
        fn tap(line: &[f32], write: i32, delay: f32) -> f32 {
            let size = line.len() as i32;
            let whole = trunc_i32(delay as f64);
            let mut at = write - whole;
            if at < 0 {
                at += size;
            }
            let mut before = at - 1;
            if before < 0 {
                before += size;
            }
            let fr = delay - whole as f32;
            let v = line[at.clamp(0, size - 1) as usize];
            fr * line[before.clamp(0, size - 1) as usize] + (v - fr * v)
        }
        for i in 0..n as usize {
            let (in_l, in_r) = (l[i], r[i]);
            if self.write_l >= size {
                self.write_l = 0;
            }
            if self.write_r >= size {
                self.write_r = 0;
            }
            self.line_l[self.write_l as usize] = in_l;
            self.fade += (target - self.fade) * 0.005;
            self.smooth_a += (pos - self.smooth_a) * 0.005;
            self.smooth_b += (depth - self.smooth_b) * 0.005;
            let p = clamp01(self.smooth_a);
            let mut right = (p + p) - 1.0;
            let mut left = ((1.0 - p) + (1.0 - p)) - 1.0;
            if right <= 0.0 {
                right = 0.0;
            }
            if left <= 0.0 {
                left = 0.0;
            }
            let wet_l = tap(&self.line_l, self.write_l, span * right + 1.0);
            self.write_l += 1;
            self.line_r[self.write_r as usize] = in_r;
            let wet_r = tap(&self.line_r, self.write_r, span * left + 1.0);
            self.write_r += 1;
            l[i] = wet_l * self.fade * (-self.smooth_b * right + 1.0) + (in_l - self.fade * in_l);
            r[i] = wet_r * self.fade * (-self.smooth_b * left + 1.0) + (in_r - self.fade * in_r);
        }
        if (self.tail as f32) <= self.fs {
            true
        } else {
            self.reset();
            false
        }
    }

    fn flanger(&mut self, l: &mut [f32], r: &mut [f32], n: i32, input: bool, target: f32) -> bool {
        if !self.head(n, input, self.fs * 0.25, target) {
            return false;
        }
        let fb = (self.y as f64 * -0.96) as f32;
        let lv = self.lfo(n);
        let mut d = 1.0f32 - (lv * 0.5 + self.x);
        d *= d;
        d *= d;
        if d <= 0.0 {
            d = 0.0;
        }
        if 1.0 <= d {
            d = 1.0;
        }
        self.tape.target = 1.0 / (d as f64 * (self.tape.n - 2) as f64 + 2.0);
        self.tape.fb = fb;
        for i in 0..n as usize {
            self.fade = (target - self.fade) * 0.005 + self.fade;
            let y = self.tape.tick((l[i] * -0.5 - r[i] * 0.5) * self.fade);
            r[i] = y + r[i];
            l[i] = y + l[i];
        }
        self.finish()
    }

    fn ring_mod(&mut self, l: &mut [f32], r: &mut [f32], n: i32, input: bool, target: f32) -> bool {
        if !self.head(n, input, self.fs * 0.25, target) {
            return false;
        }
        let u = (self.lfo(n) * 0.5 + self.x).min(1.0).max(0.0);
        let inc = powf32(2.0, u * 8.7 + 5.0) / self.fs;
        for i in 0..n as usize {
            self.mix_now = (1.0 - self.mix_now) * 0.005 + self.mix_now;
            self.fade = (target - self.fade) * 0.005 + self.fade;
            let g = self.fade * self.mix_now;
            let mut ph = inc + self.ring_phase;
            ph -= trunc_i32(ph as f64) as f32;
            self.ring_phase = ph;
            let s = ((ph as f64) * TWO_PI).sin() as f32;
            r[i] = s * r[i] * g + (1.0 - g) * r[i];
            l[i] = s * l[i] * g + (1.0 - g) * l[i];
        }
        self.finish()
    }

    fn vox_fx(&mut self, l: &mut [f32], r: &mut [f32], n: i32, input: bool, target: f32) -> bool {
        const SET_A: [f32; 8] = [250.0, 700.0, 2500.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0];
        const SET_B: [f32; 8] = [700.0, 1250.0, 2500.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0];
        const SET_C: [f32; 8] = [250.0, 2500.0, 2700.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0];
        if !self.head(n, input, self.fs * 0.25, target) {
            return false;
        }
        let v = (self.lfo(n) + self.x).min(1.0).max(0.0) * 3.0;
        let shift = powf32(2.0, (self.y - 0.5) * 1.7);
        let k = trunc_i32(v as f64);
        let pair = if k < 3 { k } else { 0 };
        let fr = v - k as f32;
        let (w_a, w_b, w_c) = if pair == 0 {
            (1.0 - fr, fr, 0.0)
        } else if pair == 1 {
            (0.0, 1.0 - fr, fr)
        } else {
            (fr, 0.0, 1.0 - fr)
        };
        let gain = 1.0 - pair as f32 * 0.125;
        for side in 0..2 {
            for j in 0..8 {
                let f = ((w_b * SET_B[j] + w_a * SET_A[j]) + w_c * SET_C[j]) * shift;
                let mut band = self.vox[side][j];
                // voxCoefficients(band, f, 12), inlined for the borrow checker
                if !(f == band.f && 12.0f32 == band.q && self.fs == band.rate) {
                    band.f = f;
                    band.q = 12.0;
                    band.rate = self.fs;
                    let w = f as f64 * TWO_PI / self.fs as f64;
                    let (s, c) = (w.sin(), w.cos());
                    let kk = 1.0 / ((0.5 / 12.0f64) * s + 1.0);
                    band.b0 = tiny(((s * 0.5) as f32 as f64 * kk) as f32);
                    band.c1 = tiny(((c + c) as f32 as f64 * kk) as f32);
                    band.c2 = tiny(((1.0 - s / 24.0) as f32 as f64 * kk) as f32);
                }
                self.vox[side][j] = band;
            }
        }
        for i in 0..n as usize {
            self.mix_now = (1.0 - self.mix_now) * 0.005 + self.mix_now;
            self.fade = (target - self.fade) * 0.005 + self.fade;
            let g = self.fade * self.mix_now;
            for ch in 0..2 {
                let dry = if ch == 0 { l[i] } else { r[i] };
                let x = tiny(dry);
                let mut sum = 0.0f32;
                for j in 0..8 {
                    let b = &mut self.vox[ch][j];
                    let y = tiny(((x - b.x2) * b.b0 + b.y1 * b.c1) - b.c2 * b.y2);
                    b.x2 = b.x1;
                    b.x1 = x;
                    b.y2 = b.y1;
                    b.y1 = y;
                    sum += y * gain;
                }
                if ch == 0 {
                    l[i] = (1.0 - g) * dry + sum * g;
                } else {
                    r[i] = (1.0 - g) * dry + sum * g;
                }
            }
        }
        self.finish()
    }
}

#[derive(Clone, Copy)]
struct Voice {
    vel: f32,
    pan: f32,
    key: i32,
    released: bool,
    restart: bool,
    silent: bool,
    order: u32,
    vel_target: f32,
    glide: f32,
    tab_a: i32,
    tab_b: i32,
    ph_a: [u32; 4],
    inc_a: [u32; 4],
    ph_b: [u32; 4],
    inc_b: [u32; 4],
    amp_rate: f32,
    amp_target: f32,
    eg_rate: f32,
    eg_target: f32,
    cut_target: f32,
    neg_res: f32,
    filter_kind: i32,
    mod_kind: i32,
    fenv_rate: f32,
    fenv_target: f32,
    fenv_amount: f32,
    osc_base: f32,
    menv_rate: f32,
    menv_target: f32,
    menv_amount: f32,
    pan_l: f32,
    pan_r: f32,
    pitch_ofs: f32,
    pan_ofs: f32,
    vel_ofs: f32,
    y: [[f32; 2]; 8],
    fenv: f32,
    amp: f32,
    menv: f32,
    eg: f32,
    vel_sm: f32,
    cut_sm: f32,
    mod_sm: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            vel: 0.0,
            pan: 0.5,
            key: -1,
            released: false,
            restart: false,
            silent: false,
            order: 0,
            vel_target: 0.0,
            glide: -1.0,
            tab_a: 0,
            tab_b: 0,
            ph_a: [0; 4],
            inc_a: [0; 4],
            ph_b: [0; 4],
            inc_b: [0; 4],
            amp_rate: 0.0,
            amp_target: 5.0,
            eg_rate: 0.0,
            eg_target: 5.0,
            cut_target: 0.0,
            neg_res: 0.0,
            filter_kind: 0,
            mod_kind: 0,
            fenv_rate: 0.0,
            fenv_target: 5.0,
            fenv_amount: 0.0,
            osc_base: 0.0,
            menv_rate: 0.0,
            menv_target: 0.0,
            menv_amount: 0.0,
            pan_l: 1.0,
            pan_r: 1.0,
            pitch_ofs: 0.0,
            pan_ofs: 0.0,
            vel_ofs: 0.0,
            y: [[0.0; 2]; 8],
            fenv: 0.0,
            amp: 0.0,
            menv: 0.0,
            eg: 0.0,
            vel_sm: -1.0,
            cut_sm: -1.0,
            mod_sm: -1.0,
        }
    }
}

fn reset_voice(rng: &mut u32, v: &mut Voice) {
    v.key = -1;
    v.vel = 0.0;
    v.y = [[0.0; 2]; 8];
    v.fenv = 0.0;
    v.amp = 0.0;
    v.menv = 0.0;
    v.eg = 0.0;
    v.vel_sm = -1.0;
    v.cut_sm = -1.0;
    v.mod_sm = -1.0;
    v.amp_rate = 0.0;
    v.amp_target = 5.0;
    v.eg_rate = 0.0;
    v.eg_target = 5.0;
    for u in 0..4 {
        v.inc_a[u] = 0;
        v.inc_b[u] = 0;
    }
    for u in 0..4 {
        *rng = rng.wrapping_mul(0x53c29b01).wrapping_add(0xa7deab40);
        *rng = rng.wrapping_mul(0x53c29b01).wrapping_add(0xa7deab40);
        v.ph_a[u] = *rng;
    }
    v.fenv_rate = 0.0;
    v.fenv_target = 5.0;
    v.glide = -1.0;
    v.pan_l = 1.0;
    v.pan_r = 1.0;
}

/// The engine as the instrument drives it.
pub struct Player {
    fs: f64,
    par: [f32; PARAM_COUNT],
    patch: Patch,
    tab_a: Option<Rc<Vec<f32>>>,
    tab_b: Option<Rc<Vec<f32>>>,
    filter: Option<Rc<FilterTable>>,
    rng: u32,
    voices: [Voice; VOICE_COUNT],
    fxs: [Fx; 3],
    key_vel: [f32; 128],
    last_note: f32,
    pitch_offset: f32,
    counter: u32,
    started: bool,
    last_out: bool,
    amp_attack: f32,
    amp_decay: f32,
    amp_sustain: f32,
    amp_release: f32,
    ratio_b: f32,
    menv_attack: f32,
    menv_decay: f32,
    fenv_attack: f32,
    fenv_decay: f32,
    eg_attack: f32,
    eg_decay: f32,
    eg_sustain: f32,
    eg_release: f32,
    eg_contour: f32,
    eg_amount: f32,
    eg_dest: i32,
    lfo_shape: i32,
    lfo_dest: i32,
    lfo_period: f32,
    lfo_a: f32,
    lfo_amount: f32,
    lfo_phase: f64,
    bend_semis: f32,
    bend: f32,
    mod_wheel: f32,
    mw_amount: f32,
    mw_dest: i32,
    lfo_buf: [f32; CHUNK_SIZE],
    buf_l: [f32; CHUNK_SIZE],
    buf_r: [f32; CHUNK_SIZE],
    mix: [[f32; 4]; 4],
    choir: i32,
    noise: f32,
    gain_l: f32,
    gain_r: f32,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    pub fn new() -> Self {
        let patch = default_patch();
        let mut p = Self {
            fs: 44100.0,
            par: patch.p,
            patch,
            tab_a: None,
            tab_b: None,
            filter: None,
            rng: 0,
            voices: Default::default(),
            fxs: Default::default(),
            key_vel: [0.0; 128],
            last_note: -1.0,
            pitch_offset: 0.0,
            counter: 0,
            started: false,
            last_out: false,
            amp_attack: 1.0,
            amp_decay: 0.0,
            amp_sustain: 1.0,
            amp_release: 0.0,
            ratio_b: 1.0,
            menv_attack: 1.0,
            menv_decay: 0.0,
            fenv_attack: 1.0,
            fenv_decay: 0.0,
            eg_attack: 1.0,
            eg_decay: 0.0,
            eg_sustain: 1.0,
            eg_release: 0.0,
            eg_contour: 0.0,
            eg_amount: 0.0,
            eg_dest: 0,
            lfo_shape: 0,
            lfo_dest: 0,
            lfo_period: 32.0,
            lfo_a: 0.0,
            lfo_amount: 0.0,
            lfo_phase: 0.0,
            bend_semis: 2.0,
            bend: 0.0,
            mod_wheel: 0.0,
            mw_amount: 0.5,
            mw_dest: 2,
            lfo_buf: [0.0; CHUNK_SIZE],
            buf_l: [0.0; CHUNK_SIZE],
            buf_r: [0.0; CHUNK_SIZE],
            mix: [[0.0; 4]; 4],
            choir: 1,
            noise: 0.0,
            gain_l: -1.0,
            gain_r: -1.0,
        };
        p.reset();
        p.apply_all();
        p
    }

    fn reset(&mut self) {
        self.rng = 0;
        self.last_note = -1.0;
        self.key_vel = [0.0; 128];
        for v in self.voices.iter_mut() {
            *v = Voice::default();
            reset_voice(&mut self.rng, v);
        }
        self.counter = 0;
        for f in self.fxs.iter_mut() {
            f.prepare(self.fs as f32);
        }
        self.lfo_phase = 0.0;
        self.gain_l = -1.0;
        self.gain_r = -1.0;
        self.started = false;
        self.last_out = false;
    }

    fn apply_all(&mut self) {
        for i in 0..PARAM_COUNT {
            let v = self.par[i];
            self.derive(i as i32, v);
        }
        self.bend_semis = 2.0;
        match trunc_i32((self.patch.bend_range * 3.0).round() as f64) {
            0 => self.bend_semis = 1.0,
            1 => self.bend_semis = 2.0,
            2 => self.bend_semis = 7.0,
            3 => self.bend_semis = 12.0,
            _ => {}
        }
        self.mw_dest = trunc_i32((self.patch.mw_dest + self.patch.mw_dest) as f64);
        self.mw_amount = self.patch.mw_amount;
    }

    fn derive(&mut self, k: i32, v: f32) {
        use param::*;
        match k as usize {
            AMP_ATTACK => self.amp_attack = attack_rate(v, self.fs),
            AMP_DECAY => self.amp_decay = decay_rate(v, self.fs),
            AMP_SUSTAIN => self.amp_sustain = v * v,
            AMP_RELEASE => self.amp_release = amp_release_rate(v, self.fs),
            OSC_B_PITCH | OSC_B_DETUNE => {
                let semis = self.par[param::OSC_B_PITCH] * 48.0 - 24.0;
                let expo = ((self.par[param::OSC_B_DETUNE] - 0.5) as f64 + trunc_i32(semis as f64) as f64) * 0.08333333333333333;
                self.ratio_b = 2f64.powf(expo) as f32;
            }
            OSC_MOD_ATTACK => self.menv_attack = attack_rate(v, self.fs),
            OSC_MOD_DECAY => self.menv_decay = decay_rate(v, self.fs),
            FILTER_ATTACK => self.fenv_attack = attack_rate(v, self.fs),
            FILTER_DECAY => self.fenv_decay = decay_rate(v, self.fs),
            LFO_RATE => self.lfo_period = sync_period(v),
            LFO_SHAPE => self.lfo_shape = trunc_i32((v + v) as f64),
            LFO_AMOUNT => self.lfo_a = (v + v) - 1.0,
            LFO_DEST => self.lfo_dest = trunc_i32((v * 4.0) as f64),
            EG_ATTACK => self.eg_attack = attack_rate(v, self.fs),
            EG_DECAY => self.eg_decay = decay_rate(v, self.fs),
            EG_SUSTAIN => self.eg_sustain = v * v,
            EG_RELEASE => self.eg_release = eg_release_rate(v, self.fs),
            EG_CONTOUR => self.eg_contour = (v + v) - 1.0,
            EG_DEST => self.eg_dest = trunc_i32((v + v) as f64),
            _ => {}
        }
        if k >= FX_BASE as i32 && k < FX_BASE as i32 + 3 * FX_STRIDE as i32 {
            let slot = ((k as usize - FX_BASE) / FX_STRIDE) as usize;
            let base = FX_BASE + FX_STRIDE * slot;
            let sub = (k as usize - FX_BASE) % FX_STRIDE;
            match sub {
                FX_KIND => {
                    let kind = fx_kind_of(v);
                    if kind != self.fxs[slot].kind {
                        self.fxs[slot].kind = kind;
                        let sp = sync_period(self.par[base + FX_SYNC]);
                        self.fxs[slot].set_period(sp);
                        self.fxs[slot].reset();
                    }
                }
                FX_ENABLE => {
                    let on = v != 0.0;
                    if on != self.fxs[slot].on {
                        self.fxs[slot].on = on;
                        if !self.started {
                            self.fxs[slot].fade = if on { 1.0 } else { 0.0 };
                        }
                    }
                }
                FX_SYNC => {
                    let sp = sync_period(v);
                    self.fxs[slot].set_period(sp);
                }
                FX_SHAPE => self.fxs[slot].shape = trunc_i32((v + v) as f64).clamp(0, 3),
                FX_AMOUNT => {
                    let a = (v + v) - 1.0;
                    self.fxs[slot].amount = if a < 0.0 { -(a * a) } else { a * a };
                }
                FX_X => self.fxs[slot].x = clamp01(v),
                FX_Y => self.fxs[slot].y = clamp01(v),
                _ => {}
            }
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate.is_finite() && sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.reset();
        self.apply_all();
        for f in self.fxs.iter_mut() {
            f.ensure_reverb();
        }
    }

    pub fn sample_rate(&self) -> f64 {
        self.fs
    }

    pub fn set_patch(&mut self, patch: &Patch, resource_root: &str) {
        let mut patch = *patch;
        for v in patch.p.iter_mut() {
            *v = finite_or(*v, 0.0);
        }
        patch.bend_range = finite_or(patch.bend_range, 1.0 / 3.0);
        patch.mw_amount = finite_or(patch.mw_amount, 0.0);
        patch.mw_dest = finite_or(patch.mw_dest, 0.0);
        self.patch = patch;
        self.par = patch.p;
        self.tab_a = wave_tables(resource_root, patch.wave_a);
        self.tab_b = wave_tables(resource_root, patch.wave_b);
        self.filter = filter_table(resource_root);
        self.apply_all();
        for f in self.fxs.iter_mut() {
            f.ensure_reverb();
        }
    }

    pub fn resources_loaded(&self) -> bool {
        self.tab_a.is_some() && self.tab_b.is_some() && self.filter.is_some()
    }

    pub fn set_param(&mut self, index: i32, value: f32) {
        if index < 0 || index >= PARAM_COUNT as i32 {
            return;
        }
        let value = finite_or(value, 0.0);
        let k = index as usize;
        let old = self.par[k];
        self.par[k] = value;
        if k == param::SINGLE_VOICE && value != 0.0 && old == 0.0 {
            for key in 0..128 {
                self.note(key as i32, 0.0, 0.5, 0.0);
            }
        }
        self.derive(index, value);
    }

    fn release_voice(&mut self, vi: usize) {
        if 0.0 < self.voices[vi].vel {
            let v = &mut self.voices[vi];
            v.released = true;
            v.amp_target = 0.0;
            v.amp_rate = self.amp_release;
            v.eg_target = 0.0;
            v.eg_rate = self.eg_release;
        }
    }

    pub fn note(&mut self, key: i32, velocity: f32, pan: f32, pitch: f32) {
        use param::*;
        let velocity = finite_or(velocity, 0.0);
        let pan = finite_or(pan, 0.5);
        let pitch = finite_or(pitch, 0.0);
        if !(0..=127).contains(&key) {
            return;
        }
        if velocity != 0.0 && self.par[ENABLE] < 0.5 {
            return;
        }
        self.key_vel[key as usize] = velocity;
        if velocity == 0.0 {
            for vi in 0..VOICE_COUNT {
                if self.voices[vi].key != key {
                    continue;
                }
                if self.par[SINGLE_VOICE] == 0.0 {
                    self.release_voice(vi);
                    continue;
                }
                let mut below = -1i32;
                let mut above = -1i32;
                for k in 0..key {
                    if self.key_vel[k as usize] != 0.0 {
                        below = k;
                    }
                }
                for k in (key + 1..=127).rev() {
                    if self.key_vel[k as usize] != 0.0 {
                        above = k;
                        break;
                    }
                }
                let to = if below >= 0 { below } else { above };
                if to < 0 {
                    self.release_voice(vi);
                } else {
                    self.voices[vi].key = to;
                    self.voices[vi].vel = self.key_vel[to as usize];
                    self.last_note = to as f32;
                }
            }
            return;
        }
        self.started = true;
        let mut vi = 0usize;
        if self.par[SINGLE_VOICE] == 0.0 {
            let mut free: Option<usize> = None;
            for i in 0..VOICE_COUNT {
                if !(0.0 < self.voices[i].vel) {
                    free = Some(i);
                }
            }
            let f = match free {
                Some(f) => f,
                None => {
                    let mut f = 0usize;
                    for i in 1..VOICE_COUNT {
                        if self.voices[i].order <= self.voices[f].order {
                            f = i;
                        }
                    }
                    f
                }
            };
            vi = f;
        }
        self.counter = self.counter.wrapping_add(1);
        let counter = self.counter;
        let glide0 = self.last_note;
        self.voices[vi].order = counter;
        self.voices[vi].glide = glide0;
        if self.par[AUTO_PORTAMENTO] != 0.0 {
            let mut other = false;
            for k in 0..128 {
                if self.key_vel[k] != 0.0 && k as i32 != key {
                    other = true;
                    break;
                }
            }
            if !other {
                self.voices[vi].glide = key as f32;
            }
        }
        let was = self.voices[vi].vel;
        let restart0 = self.voices[vi].key < 0;
        let released = self.voices[vi].released;
        let (amp_n, amp_t) = (self.amp_attack, 5.0f32);
        {
            let v = &mut self.voices[vi];
            v.restart = restart0;
            v.key = key;
            v.vel = velocity;
            v.pan = pan;
            v.cut_sm = -1.0;
            if was <= 0.0 || released || self.par[SINGLE_VOICE] == 0.0 {
                v.released = false;
                v.amp_rate = amp_n;
                v.amp_target = amp_t;
                v.fenv_rate = self.fenv_attack;
                v.fenv_target = 5.0;
                v.menv_rate = self.menv_attack;
                v.menv_target = 5.0;
                v.eg_rate = self.eg_attack;
                v.eg_target = 5.0;
                v.eg = 0.0;
                v.menv = 0.0;
                v.fenv = 0.0;
                v.restart = true;
                v.pitch_ofs = pitch;
                v.pan_ofs = 0.0;
                v.vel_ofs = 0.0;
            }
        }
        self.last_note = key as f32;
    }

    pub fn set_pitch_offset(&mut self, semitones: f32) {
        self.pitch_offset = finite_or(semitones, 0.0);
    }

    pub fn set_mod_wheel(&mut self, value: f32) {
        self.mod_wheel = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
    }

    pub fn all_notes_off(&mut self) {
        for k in 0..128 {
            if self.key_vel[k] != 0.0 {
                self.note(k as i32, 0.0, 0.5, 0.0);
            }
        }
    }

    fn run_lfo(&mut self, n: i32, song_beats: f64, tempo: f64, playing: bool) {
        let mut a = self.lfo_a;
        if self.mw_dest == 1 {
            let m = self.mw_amount * self.mod_wheel;
            a = if 0.0 <= a { a + m } else { a - m };
        }
        if a <= -1.0 {
            a = -1.0;
        }
        if 1.0 <= a {
            a = 1.0;
        }
        self.lfo_amount = match self.lfo_dest {
            0 => a * a * a,
            1 | 4 => a.abs() * a,
            2 => a.abs() * a * 12.0,
            3 => a,
            _ => self.lfo_amount,
        };
        let seconds = ((self.lfo_period * 60.0) as f64 / tempo) as f32;
        if playing && 0.0 < self.lfo_period {
            self.lfo_phase = frac(song_beats / self.lfo_period as f64);
        }
        let inc = if seconds != 0.0 { (1.0f64 / (seconds as f64 * self.fs)) as f32 } else { 0.0 };
        for i in 0..n as usize {
            let ph = self.lfo_phase;
            let mut v = 0.0f32;
            if self.lfo_shape == 0 {
                v = (ph * TWO_PI).sin() as f32;
            } else if self.lfo_shape == 1 {
                v = ((ph + ph) - 1.0) as f32;
            } else if self.lfo_shape == 2 {
                v = if ph < 0.5 { -1.0 } else { 1.0 };
            }
            self.lfo_phase = frac(inc as f64 + ph);
            self.lfo_buf[i] = v;
        }
    }

    fn control(&mut self, vi: usize, n: i32) -> bool {
        use param::*;
        let mut v = self.voices[vi];
        let fsf = self.fs as f32;
        {
            let mut p = clamp01(v.pan_ofs + v.pan);
            v.pan_l = 1.0;
            v.pan_r = 1.0;
            p = (p + p) - 1.0;
            if p <= -1.0 {
                p = -1.0;
            }
            if 1.0 <= p {
                p = 1.0;
            }
            if 0.0 < p {
                v.pan_l = 1.0 - p;
            } else if p < 0.0 {
                v.pan_r = p + 1.0;
            }
        }
        if v.vel <= 0.0 {
            self.voices[vi] = v;
            return false;
        }
        v.vel_target = clamp01(v.vel + v.vel_ofs);
        if v.vel_sm < 0.0 {
            v.vel_sm = v.vel_target;
        }
        {
            let g = v.glide;
            let t = v.key as f32;
            let mut snap = true;
            if 0.0 <= g {
                if g == t {
                    snap = false;
                } else {
                    let next = ((t - g) / (self.par[SLIDE_TIME] * fsf * 0.1 + 1.0)) * n as f32 + g;
                    v.glide = next;
                    snap = if t <= g { !(t <= next) } else { !(next <= t) };
                }
            }
            if snap {
                v.glide = t;
            }
        }
        let mut pitch = self.bend_semis * self.bend + (v.pitch_ofs + self.pitch_offset)
            + trunc_i32((self.par[TRANSPOSE] * 48.0 - 24.0) as f64) as f32
            + v.glide;
        if self.eg_dest == 2 {
            pitch += self.eg_amount * v.eg;
        }
        if self.lfo_dest == 2 {
            pitch += self.lfo_buf[0] * self.lfo_amount;
        }
        let f = powf32(2.0, (pitch - 57.0) * 0.083333336) * 220.0;
        v.neg_res = -clamp01(self.par[RESONANCE]);
        let mut cut = ((self.par[CUTOFF] as f64) + ((self.par[FILTER_KEYBOARD] * (pitch - 64.0)) as f64 * 0.008996365468350786)) as f32;
        if self.mw_dest == 0 {
            cut = self.mw_amount * self.mod_wheel + cut;
        }
        v.cut_target = if cut < 0.0 { 0.0 } else if 1.0 < cut { 1.0 } else { cut };
        v.filter_kind = trunc_i32((self.par[FILTER_KIND] * 2.0) as f64).clamp(0, 2);
        {
            let c = (self.par[FILTER_CONTOUR] + self.par[FILTER_CONTOUR]) - 1.0;
            v.fenv_amount = c * c * c;
        }
        if v.cut_sm < 0.0 {
            v.cut_sm = v.cut_target;
        }
        v.menv_amount = self.par[OSC_MOD_CONTOUR] * 2.0 - 1.0;
        v.mod_kind = trunc_i32((self.par[OSC_MOD_KIND] * 3.0) as f64);
        let mut base = self.par[OSC_MOD];
        if self.mw_dest == 2 {
            base = self.mw_amount * self.mod_wheel + base;
        }
        base = if base < 0.0 { 0.0 } else if 1.0 < base { 1.0 } else { base };
        v.osc_base = base;
        if v.mod_sm < 0.0 {
            v.mod_sm = base;
        }
        let scale = trunc_i32((self.par[CHOIR_SCALE] * 2.0) as f64);
        let detune = self.par[CHOIR_DETUNE];
        v.tab_a = table_for(f, self.fs);
        v.tab_b = table_for(f * self.ratio_b, self.fs);
        for u in 0..self.choir as usize {
            let mut r = 1.0f32;
            if 1 < self.choir {
                r = powf32(2.0, (((u as f32) * detune) / (self.choir as f32 - 1.0) - detune * 0.5) * 0.083333336);
                if scale == 1 {
                    if u & 1 == 1 {
                        r *= 1.5;
                    }
                } else if scale == 2 && (u & 1 == 1) {
                    r += r;
                }
            }
            let mut f_a = r * f;
            let f_b = f_a * self.ratio_b;
            if v.mod_kind == 2 {
                let mut m = v.menv * v.menv_amount + v.osc_base;
                if self.eg_dest == 1 {
                    m += self.eg_amount * v.eg;
                }
                if self.lfo_dest == 1 {
                    m += self.lfo_amount * self.lfo_buf[0];
                }
                f_a *= powf32(2.0, m);
            }
            if v.restart {
                let a = v.ph_a[u] as f64 * 2.3283064370807974e-10;
                let ph = (f_b / f_a) as f64 * a + self.par[OSC_B_PHASE] as f64;
                v.ph_b[u] = u32of(frac(ph) * 4294967295.0);
            }
            v.inc_a[u] = u32of((f_a as f64 / self.fs) * 4294967295.0);
            v.inc_b[u] = u32of((f_b as f64 / self.fs) * 4294967295.0);
        }
        v.restart = false;
        v.silent = !(1.0e-4 <= v.vel_sm || v.vel_target != 0.0);
        let alive = !v.silent;
        self.voices[vi] = v;
        alive
    }

    fn render_voice(&mut self, vi: usize, n: i32) {
        let mut v = self.voices[vi];
        let mut eg_amt = self.eg_amount;
        if self.par[param::EG_VELOCITY] != 0.0 {
            eg_amt *= clamp01(v.vel_ofs + v.vel);
        }
        if v.cut_sm < 0.0 {
            v.cut_sm = v.cut_target;
        }
        let ta = self.tab_a.clone().unwrap();
        let tb = self.tab_b.clone().unwrap();
        let filt = self.filter.clone().unwrap();
        let ta = &ta[v.tab_a as usize * TABLE_SIZE..];
        let tb = &tb[v.tab_b as usize * TABLE_SIZE..];
        let (g_tab, k_tab) = (&filt.g, &filt.k);
        for i in 0..n as usize {
            let (mut out_l, mut out_r) = (0.0f32, 0.0f32);
            if !v.silent {
                let mut m = v.menv * v.menv_amount + v.mod_sm;
                if self.eg_dest == 1 {
                    m += v.eg * eg_amt;
                }
                if self.lfo_dest == 1 {
                    m += self.lfo_amount * self.lfo_buf[i];
                }
                if 1.0 <= m {
                    m = 1.0;
                }
                if m <= 0.0 {
                    m = 0.0;
                }
                let active = 0.001 < m.abs();
                self.rng = self.rng.wrapping_mul(0x0bb38435).wrapping_add(0x3619636b);
                let dither = self.rng >> 10;
                let (mut a_l, mut a_r, mut b_l, mut b_r, mut b0) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
                let kind = v.mod_kind;
                for u in 0..self.choir as usize {
                    let b = tb[((v.ph_b[u].wrapping_add(dither)) >> 22) as usize];
                    let a = if kind == 2 {
                        let a = ta[((v.ph_a[u].wrapping_add(dither)) >> 22) as usize];
                        let was = v.ph_b[u];
                        v.ph_b[u] = was.wrapping_add(v.inc_b[u]);
                        if v.ph_b[u] < was {
                            v.ph_a[u] = 0;
                        }
                        v.ph_a[u] = v.ph_a[u].wrapping_add(v.inc_a[u]);
                        a
                    } else {
                        let a = if active && kind == 0 {
                            (b * m * 3.0 + 1.0) * ta[((v.ph_a[u].wrapping_add(dither)) >> 22) as usize]
                        } else if active && kind == 1 {
                            let idx = u32of((b + 1.0) as f64 * m as f64 * 16777215.0)
                                .wrapping_mul(0x100)
                                .wrapping_add(v.ph_a[u])
                                .wrapping_add(dither);
                            ta[(idx >> 22) as usize]
                        } else {
                            ta[((v.ph_a[u].wrapping_add(dither)) >> 22) as usize]
                        };
                        if active && kind == 3 && u == 0 {
                            b0 = b;
                        }
                        v.ph_a[u] = v.ph_a[u].wrapping_add(v.inc_a[u]);
                        v.ph_b[u] = v.ph_b[u].wrapping_add(v.inc_b[u]);
                        a
                    };
                    a_l += a * self.mix[u][0];
                    a_r += a * self.mix[u][1];
                    b_l += b * self.mix[u][2];
                    b_r += b * self.mix[u][3];
                }
                let (mut l, mut r) = (a_l + b_l, a_r + b_r);
                if self.noise != 0.0 {
                    self.rng = self.rng.wrapping_mul(0x0bb38435).wrapping_add(0x3619636b);
                    let nz = ((self.rng as f32) * 4.656613e-10 - 1.0) * self.noise;
                    l += nz;
                    r += nz;
                }
                let mut c = m * b0 * 0.5 + v.cut_sm + v.fenv * v.fenv_amount;
                if self.eg_dest == 0 {
                    c += v.eg * eg_amt;
                }
                if self.lfo_dest == 0 {
                    c += self.lfo_amount * self.lfo_buf[i];
                }
                let mut d = c as f64 * 65534.99;
                if d <= 0.0 {
                    d = 0.0;
                }
                if 65534.99 <= d {
                    d = 65534.99;
                }
                let at = d as i32;
                let fr = (d - at as f64) as f32;
                let g = (1.0 - fr) * g_tab[at as usize] + fr * g_tab[at as usize + 1];
                let kk = ((1.0 - fr) * k_tab[at as usize] + fr * k_tab[at as usize + 1]) * v.neg_res;
                l += v.y[7][0] * kk;
                r += v.y[7][1] * kk;
                let s_l = l / (l.abs() * 0.05 + 1.0);
                let s_r = r / (r.abs() * 0.05 + 1.0);
                v.y[0][0] = (s_l - v.y[0][0]) * g + v.y[0][0];
                v.y[0][1] = (s_r - v.y[0][1]) * g + v.y[0][1];
                v.fenv = (v.fenv_target - v.fenv) * v.fenv_rate + v.fenv;
                v.amp = (v.amp_target - v.amp) * v.amp_rate + v.amp;
                for s in 1..8 {
                    v.y[s][0] = (v.y[s - 1][0] - v.y[s][0]) * g + v.y[s][0];
                    v.y[s][1] = (v.y[s - 1][1] - v.y[s][1]) * g + v.y[s][1];
                }
                v.eg = (v.eg_target - v.eg) * v.eg_rate + v.eg;
                v.menv = (v.menv_target - v.menv) * v.menv_rate + v.menv;
                v.vel_sm = (v.vel_target - v.vel_sm) * 0.01 + v.vel_sm;
                v.cut_sm = (v.cut_target - v.cut_sm) * 0.001 + v.cut_sm;
                let mod_in = (v.vel_sm - v.osc_base) * 0.01 + v.osc_base;
                v.mod_sm = (mod_in - v.mod_sm) * 0.01 + v.mod_sm;
                if v.filter_kind == 0 {
                    out_l = v.y[3][0];
                    out_r = v.y[3][1];
                } else if v.filter_kind == 1 {
                    out_l = v.y[7][0];
                    out_r = v.y[7][1];
                } else {
                    out_l = s_l - v.y[0][0];
                    out_r = s_r - v.y[0][1];
                }
            } else {
                for u in 0..self.choir as usize {
                    v.ph_a[u] = v.ph_a[u].wrapping_add(v.inc_a[u]);
                    v.ph_b[u] = v.ph_b[u].wrapping_add(v.inc_b[u]);
                }
                v.fenv += (v.fenv_target - v.fenv) * v.fenv_rate;
                v.eg += (v.eg_target - v.eg) * v.eg_rate;
                v.amp += (v.amp_target - v.amp) * v.amp_rate;
                v.menv += (v.menv_target - v.menv) * v.menv_rate;
            }
            if 1.0 < v.fenv {
                v.fenv_target = 0.0;
                v.fenv = 1.0;
                v.fenv_rate = self.fenv_decay;
            }
            if 1.0 < v.menv {
                v.menv_target = 0.0;
                v.menv = 1.0;
                v.menv_rate = self.menv_decay;
            }
            if 1.0 < v.eg {
                v.eg = 1.0;
                v.eg_target = self.eg_sustain;
                v.eg_rate = self.eg_decay;
            }
            if 1.0 < v.amp {
                v.amp_target = self.amp_sustain;
                v.amp_rate = self.amp_decay;
                v.amp = 1.0;
            }
            let last_l = v.amp * out_l * v.vel_sm;
            let last_r = v.amp * out_r * v.vel_sm;
            self.buf_l[i] += last_l * v.pan_l;
            self.buf_r[i] += last_r * v.pan_r;
        }
        if v.amp < 1.0e-4 && v.amp_target == 0.0 {
            reset_voice(&mut self.rng, &mut v);
        }
        self.voices[vi] = v;
    }

    fn chunk(&mut self, out_l: &mut [f32], out_r: &mut [f32], n: i32, song_beats: f64, tempo: f64, playing: bool) {
        use param::*;
        let mut any = false;
        self.buf_l[..n as usize].fill(0.0);
        self.buf_r[..n as usize].fill(0.0);
        if self.started && self.tab_a.is_some() && self.tab_b.is_some() && self.filter.is_some() {
            let e = self.eg_contour;
            self.eg_amount = if self.eg_dest == 0 {
                e * e * e
            } else if self.eg_dest == 1 {
                e.abs() * e
            } else if self.eg_dest == 2 {
                e.abs() * e * 12.0
            } else {
                self.eg_amount
            };
            self.run_lfo(n, song_beats, tempo, playing);
            let m = self.par[OSC_B_MIX] * 2.0 - 1.0;
            let nz = self.par[NOISE];
            self.noise = nz * nz;
            let rest = 1.0 - nz * nz;
            let g_b = rest * m;
            let g_a = (1.0 - m.abs()) * rest;
            self.choir = trunc_i32((self.par[CHOIR_VOICES] * 3.0) as f64).clamp(0, 3) + 1;
            let spread = self.par[CHOIR_STEREO];
            let norm = if self.choir < 2 { 0.5 } else { 0.5 / ((self.choir as f32 - 1.0) * 0.15 + 1.0) };
            for u in 0..self.choir as usize {
                let mut s = 0.0f32;
                if 1 < self.choir {
                    s = u as f32 / (self.choir as f32 - 1.0);
                    s = (s + s) - 1.0;
                }
                let l = clamp01(1.0 - s * spread);
                let r = clamp01(s * spread + 1.0);
                self.mix[u][0] = l * g_a * norm;
                self.mix[u][1] = r * g_a * norm;
                self.mix[u][2] = l * g_b * norm;
                self.mix[u][3] = r * g_b * norm;
            }
            for vi in 0..VOICE_COUNT {
                if 0.0 < self.voices[vi].vel {
                    let c = self.control(vi, n);
                    any = c || any;
                    self.render_voice(vi, n);
                }
            }
        }
        for slot in 0..3 {
            if !self.fxs[slot].running() {
                continue;
            }
            if playing && 0.0 < self.fxs[slot].period {
                let ph = (song_beats * 4.0) as f32 as f64 * (0.25 / self.fxs[slot].period as f64);
                self.fxs[slot].phase = frac(ph);
            }
            // process() reads the chunk buffers; take them out to satisfy the borrow checker.
            let mut bl = std::mem::take(&mut self.buf_l);
            let mut br = std::mem::take(&mut self.buf_r);
            let done = self.fxs[slot].process(&mut bl[..n as usize], &mut br[..n as usize], tempo as f32, any);
            self.buf_l = bl;
            self.buf_r = br;
            any = done || any;
        }
        self.last_out = any;
        if !any {
            self.gain_l = -1.0;
            self.gain_r = -1.0;
            return;
        }
        let mut db = self.par[LEVEL] * 66.0 - 48.0;
        if self.lfo_dest == 3 {
            db += self.lfo_buf[0] * 12.0 * self.lfo_amount;
        }
        let gain = if -60.0 <= db { powf32(10.0, db * 0.05) } else { 0.0 };
        let mut q = self.par[PAN];
        if self.lfo_dest == 4 {
            q += self.lfo_buf[0] * self.lfo_amount;
        }
        q = clamp01(q);
        let rr = q + q;
        let mut l = 2.0 - rr;
        let mut r = rr;
        if 1.0 <= r {
            r = 1.0;
        }
        if 1.0 <= l {
            l = 1.0;
        }
        let (target_r, target_l) = (r * gain * r, l * gain * l);
        if self.gain_l < 0.0 {
            self.gain_l = target_l;
        }
        if self.gain_r < 0.0 {
            self.gain_r = target_r;
        }
        for i in 0..n as usize {
            out_l[i] = self.buf_l[i] * self.gain_l + out_l[i];
            out_r[i] = self.buf_r[i] * self.gain_r + out_r[i];
            self.gain_l = (target_l - self.gain_l) * 0.01 + self.gain_l;
            self.gain_r = (target_r - self.gain_r) * 0.01 + self.gain_r;
        }
    }

    /// Adds n samples; `song_beats` ≥ 0 = the transport plays (the position at the first sample).
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32], tempo: f64, song_beats: f64) {
        let tempo = if tempo.is_finite() && tempo > 0.0 { tempo } else { 120.0 };
        if self.par[param::ENABLE] < 0.5 {
            return;
        }
        let n = left.len().min(right.len());
        let playing = song_beats >= 0.0;
        let mut pos = if playing { song_beats } else { 0.0 };
        let mut at = 0usize;
        while at < n {
            let len = CHUNK_SIZE.min(n - at);
            self.chunk(&mut left[at..at + len], &mut right[at..at + len], len as i32, pos, tempo, playing);
            at += len;
            pos += len as f64 * tempo * (0.016666666666666666 / self.fs);
        }
    }

    /// Nothing sounding: no voice and no effect tail.
    pub fn idle(&self) -> bool {
        !self.last_out && self.active_voices() == 0
    }

    pub fn active_voices(&self) -> i32 {
        self.voices.iter().filter(|v| 0.0 < v.vel).count() as i32
    }
}

/// One note for the reference renderer.
#[derive(Clone, Copy)]
pub struct RefNote {
    pub start: i32,
    pub key: i32,
    pub velocity: f32,
    pub pan: f32,
    pub release: i32, // sample of the note-off (−1: held)
}

impl Default for RefNote {
    fn default() -> Self {
        Self { start: 0, key: 60, velocity: 1.0, pan: 0.5, release: -1 }
    }
}

/// Renders the patch like FLM's module: host blocks of `block` samples split at every event, tempo `bpm`,
/// `song_pos` ≥ 0 = the transport plays from that position (beats). Interleaved stereo (2·length); empty
/// when the data files are missing.
pub fn render_reference(
    patch: &Patch,
    notes: &[RefNote],
    sample_rate: f64,
    length: i32,
    resource_root: &str,
    block: i32,
    bpm: f64,
    song_pos: f64,
) -> Vec<f32> {
    let mut player = Player::new();
    player.prepare(sample_rate);
    player.set_patch(patch, resource_root);
    if !player.resources_loaded() || length <= 0 {
        return Vec::new();
    }
    let mut events: Vec<i32> = Vec::new();
    for n in notes {
        events.push(n.start);
        if n.release >= 0 {
            events.push(n.release);
        }
    }
    let block = block.max(1);
    let mut out = vec![0.0f32; 2 * length as usize];
    let mut l = vec![0.0f32; block as usize];
    let mut r = vec![0.0f32; block as usize];
    let mut at = 0i32;
    while at < length {
        for n in notes {
            if n.release == at {
                player.note(n.key, 0.0, 0.5, 0.0);
            }
            if n.start == at {
                player.note(n.key, n.velocity, n.pan, 0.0);
            }
        }
        let mut len = block.min(length - at);
        for e in &events {
            if at < *e && *e < at + len {
                len = *e - at;
            }
        }
        l[..len as usize].fill(0.0);
        r[..len as usize].fill(0.0);
        let pos = if song_pos >= 0.0 { song_pos + at as f64 * bpm / (60.0 * sample_rate) } else { -1.0 };
        player.render(&mut l[..len as usize], &mut r[..len as usize], bpm, pos);
        for i in 0..len as usize {
            out[2 * (at as usize + i)] = l[i];
            out[2 * (at as usize + i) + 1] = r[i];
        }
        at += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6 * b.abs()
    }

    #[test]
    fn defaults_and_kinds_match_the_cpp_test() {
        let d = default_patch();
        assert_eq!(d.p[1], 0.72727275f32);
        assert_eq!(d.p[6], 0.2f32);
        assert_eq!(d.p[21], 1.0f32);
        assert_eq!(d.p[32], 1.0f32);
        assert_eq!(d.p[47], 0.0f32);
        assert_eq!(fx_kind_of(d.p[46]), fx::FLANGER);
        assert_eq!(fx_kind_of(d.p[53]), fx::DELAY);
        assert_eq!(fx_kind_of(d.p[60]), fx::LOW_PASS);
        assert_eq!(d.wave_a, 18);
        assert_eq!(d.wave_b, 18);
        assert_eq!(d.bend_range, 1.0f32 / 3.0f32);
        assert_eq!((d.mw_amount, d.mw_dest), (0.5, 1.0));
    }

    #[test]
    fn wave_names_match_the_cpp_test() {
        assert_eq!(wave_file_name(2), "Devils Horn");
        assert_eq!(wave_file_name(18), "Sine");
        assert_eq!(wave_file_name(29), "");
        assert_eq!(wave_file_name(-1), "");
    }

    #[test]
    fn state_round_trips_and_rejects_bad_states() {
        let s = write_state(&default_patch());
        assert_eq!(s.len(), 8 + 300 + 20);
        let p = read_state(&s).unwrap();
        assert_eq!(p, default_patch());
        let mut bad = s.clone();
        bad[0] = b'X';
        assert!(read_state(&bad).is_none());
        bad = s.clone();
        bad[8 + 300] = 29; // wave A outside the list
        assert!(read_state(&bad).is_none());
        assert!(read_state(&s[..100]).is_none());
        // a non-finite parameter reads as 0
        let mut nan = s.clone();
        nan[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(read_state(&nan).unwrap().p[0], 0.0);
    }

    #[test]
    fn laws_match_the_cpp_test() {
        let fs = 44100.0;
        assert_eq!(attack_rate(0.0, fs), 1.0);
        assert!(near(attack_rate(0.5, fs) as f64, 8.82 / (100.0 * 0.0625 * fs)));
        assert!(near(attack_rate(1.0, 48000.0) as f64, 8.82 / (100.0 * 48000.0)));
        assert!(near(decay_rate(1.0, fs) as f64, 8.82 / (200.001 * fs)));
        assert!(near(decay_rate(0.5, fs) as f64, 8.82 / ((200.0 / 128.0 + 0.001) * fs)));
        assert!(near(decay_rate(0.0, fs) as f64, 8.82 / (0.001 * fs)));
        assert!(near(amp_release_rate(0.2, fs) as f64, 8.82 / ((0.2f32 as f64 + 0.001) * fs)));
        assert!(near(eg_release_rate(0.5, fs) as f64, 8.82 / ((200.0 * 0.0625 + 0.001) * fs)));
        // the exact float bits of the C++ run (not only the test's 1e-6 window)
        assert_eq!(attack_rate(0.0, fs).to_bits(), 0x3f80_0000);
        assert_eq!(attack_rate(0.5, fs).to_bits(), 0x3806_37bd);
        assert_eq!(attack_rate(1.0, 48000.0).to_bits(), 0x35f6_a005);
        assert_eq!(decay_rate(1.0, fs).to_bits(), 0x3586_3791);
        assert_eq!(decay_rate(0.5, fs).to_bits(), 0x3906_21c3);
        assert_eq!(decay_rate(0.0, fs).to_bits(), 0x3e4c_cccd);
        assert_eq!(amp_release_rate(0.2, fs).to_bits(), 0x3a82_6b7e);
        assert_eq!(eg_release_rate(0.5, fs).to_bits(), 0x3786_34fd);
        // the filter table's remap
        assert_eq!(filter_file_index(0), 70);
        assert_eq!(filter_file_index(65535), 65535);
        assert_eq!(filter_file_index(32768), ((2f64.powf(32768.0 * 0.00014145113298237583 + 5.0) - 11.0) * 3.336982534752279) as i32);
        let mut rising = true;
        for i in 1..65536 {
            rising = rising && filter_file_index(i) >= filter_file_index(i - 1);
        }
        assert!(rising);
        // the tables: ⌊fs / 2f⌋ + 1 harmonics above fs / 1024, all 512 below
        assert_eq!(table_for(261.6256, fs), 84);
        assert_eq!(table_for(10.0, fs), 511);
        assert_eq!(table_for(20000.0, fs), 1);
        assert_eq!(table_for(30000.0, fs), 0);
        // the effect kind: 9·v truncated in float
        assert_eq!(fx_kind_of(0.0), 0);
        assert_eq!(fx_kind_of(0.11111111), 1);
        assert_eq!(fx_kind_of(0.33333334), 3);
        assert_eq!(fx_kind_of(0.5555556), 5);
        assert_eq!(fx_kind_of(0.7222), 6);
        assert_eq!(fx_kind_of(1.0), 9);
        assert!(fx::implemented(fx::DIST) && fx::implemented(fx::PHASER) && fx::implemented(fx::LOW_PASS) && fx::implemented(fx::PAN));
        assert!(fx::implemented(fx::DELAY) && fx::implemented(fx::REVERB) && fx::implemented(fx::FLANGER));
        assert_eq!(fx::name(fx::REVERB), "RVRB");
    }

    // --- Player engine tests (FlmGmsynth190abTests.inc, with synthetic FLM data files) -------------

    fn synth_resources(tag: &str, filter_g: &dyn Fn(i32) -> f32) -> String {
        let dir = std::env::temp_dir().join(format!("lynx_gmsmobile_{tag}_{}", std::process::id()));
        let waves = dir.join("GMSynthWaveshapes");
        std::fs::create_dir_all(&waves).unwrap();
        let write_spectra = |name: &str, mags: &[f32]| {
            let mut b = vec![0u8; 4096];
            for (h, m) in mags.iter().enumerate() {
                b[4 * h..4 * h + 4].copy_from_slice(&m.to_le_bytes());
            }
            std::fs::write(waves.join(name), b).unwrap();
        };
        // Sine: one harmonic. Saw: harmonics 1..64 at 0.5/h (the C++ filter test uses the real files).
        let mut saw = vec![0.0f32; 512];
        for h in 1..=64 {
            saw[h - 1] = 0.5 / h as f32;
        }
        write_spectra("Sine.spectra", &[0.5]);
        write_spectra("Saw.spectra", &saw);
        let mut f = vec![0u8; 0x80000];
        for j in 0..65536i32 {
            f[8 * j as usize..8 * j as usize + 4].copy_from_slice(&filter_g(j).to_le_bytes());
            f[8 * j as usize + 4..8 * j as usize + 8].copy_from_slice(&0.0f32.to_le_bytes());
        }
        std::fs::write(dir.join("FilterTable_Ctf_Res.data"), f).unwrap();
        dir.to_string_lossy().into_owned()
    }

    fn peak_of(y: &[f32], from: usize, to: usize) -> f32 {
        y[from * 2..to * 2].iter().fold(0.0f32, |a, v| a.max(v.abs()))
    }

    fn rms_of(y: &[f32], from: usize, to: usize, ch: usize) -> f64 {
        let mut a = 0.0f64;
        for i in from..to {
            let v = y[2 * i + ch] as f64;
            a += v * v;
        }
        (a / (to - from).max(1) as f64).sqrt()
    }

    fn fundamental(y: &[f32], from: usize, to: usize, fs: f64) -> f64 {
        // Positive-going zero crossings of the left channel, as a period: the median
        // crossing gap. A plain count is fooled at the table's exact zero (index 768 of
        // the synthetic sine, value ~-9e-17): the one-pole at g = 1 then emits 0.0 for
        // one sample and the tiny negative value for the next ((s-y)*1+y in f32, the
        // same in the C++) — a spurious extra crossing pair. The median gap ignores it.
        let mut crossings = Vec::new();
        for i in from + 1..to {
            if y[2 * (i - 1)] < 0.0 && 0.0 <= y[2 * i] {
                crossings.push(i);
            }
        }
        if crossings.len() < 2 {
            return 0.0;
        }
        let mut gaps: Vec<f64> = crossings.windows(2).map(|w| (w[1] - w[0]) as f64).collect();
        gaps.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mid = gaps.len() / 2;
        let period = if gaps.len() % 2 == 1 { gaps[mid] } else { 0.5 * (gaps[mid - 1] + gaps[mid]) };
        fs / period
    }

    fn ref_render(p: &Patch, notes: &[RefNote], len: i32, root: &str) -> Vec<f32> {
        render_reference(p, notes, 44100.0, len, root, 512, 120.0, -1.0)
    }

    #[test]
    fn player_tables_from_synthetic_files() {
        // buildTables: < 4096 bytes is nothing; table k accumulates harmonics 1..=k+1
        assert!(build_tables(&[0u8; 4095]).is_none());
        let mut f = vec![0u8; 4096];
        f[0..4].copy_from_slice(&0.5f32.to_le_bytes());
        f[4..8].copy_from_slice(&0.25f32.to_le_bytes());
        let t = build_tables(&f).unwrap();
        assert_eq!(t.len(), 512 * 1024);
        assert!((t[0] - 0.5).abs() < 1e-6); // table 0: harmonic 1 only
        assert!((t[1024] - 0.75).abs() < 1e-6); // table 1: harmonics 1 + 2 at phase 0
        assert!(t[256].abs() < 1e-6); // table 0 at i=256: cos(pi/2) * 0.5 ~ 0
        // filter table: remap + guard pair; short file is nothing
        assert!(build_filter_table(&[0u8; 100]).is_none());
        let mut ff = vec![0u8; 0x80000];
        for j in 0..65536u32 {
            ff[8 * j as usize..8 * j as usize + 4].copy_from_slice(&(j as f32).to_le_bytes());
            ff[8 * j as usize + 4..8 * j as usize + 8].copy_from_slice(&(-(j as f32)).to_le_bytes());
        }
        let ft = build_filter_table(&ff).unwrap();
        assert_eq!(ft.g.len(), 65537);
        assert_eq!(ft.g[0], filter_file_index(0) as f32);
        assert_eq!(ft.k[0], -(filter_file_index(0) as f32));
        assert_eq!(ft.g[65536], ft.g[65535]);
        assert_eq!(sync_period(0.0), 0.25);
        assert_eq!(sync_period(0.5), 1.0);
        assert_eq!(sync_period(2.0), 1.0); // out of range reads 1 beat
    }

    #[test]
    fn player_without_data_files_is_silent() {
        // FlmGmsynth190abTests.inc: nothing plays without the data files
        let d = default_patch();
        assert!(ref_render(&d, &[RefNote::default()], 1000, "/nowhere").is_empty());
        let mut p = Player::new();
        p.prepare(44100.0);
        p.set_patch(&d, "/nowhere");
        assert!(!p.resources_loaded() && p.idle());
        p.note(60, 1.0, 0.5, 0.0);
        let (mut l, mut r) = ([0.5f32; 64], [0.5f32; 64]);
        p.render(&mut l, &mut r, 120.0, -1.0);
        assert!(l.iter().all(|v| *v == 0.5) && r.iter().all(|v| *v == 0.5)); // untouched
    }

    #[test]
    fn player_default_patch_matches_cpp_engine_test() {
        let root = synth_resources("default", &|_| 1.0f32);
        let d = default_patch();
        // the default patch (Sine, cutoff 1): ~0.25 per side at 261.63 Hz for key 60
        let y = ref_render(&d, &[RefNote { start: 0, key: 60, velocity: 1.0, pan: 0.5, release: 30000 }], 44100, &root);
        assert_eq!(y.len(), 2 * 44100);
        let peak = peak_of(&y, 8000, 28000);
        assert!(peak > 0.24 && peak < 0.255, "peak {peak}");
        assert!((fundamental(&y, 8000, 28000, 44100.0) - 261.63).abs() < 1.5);
        assert!((rms_of(&y, 8000, 28000, 0) - rms_of(&y, 8000, 28000, 1)).abs() < 1e-6);
        // instant attack: the first samples are already near full level
        assert!(peak_of(&y, 0, 400) > 0.9 * peak);
        // the voice ends and the module goes quiet
        assert_eq!(peak_of(&y, 44100 - 2000, 44100), 0.0);
        // linear velocity: half the velocity, half the level
        let h = ref_render(&d, &[RefNote { start: 0, key: 60, velocity: 0.5, pan: 0.5, release: 30000 }], 30000, &root);
        let ratio = rms_of(&h, 8000, 28000, 0) / rms_of(&y, 8000, 28000, 0);
        assert!((ratio - 0.5).abs() < 0.02, "ratio {ratio}");
        // note pan: a linear balance (full right silences the left)
        let rgt = ref_render(&d, &[RefNote { start: 0, key: 60, velocity: 1.0, pan: 1.0, release: 30000 }], 30000, &root);
        assert_eq!(rms_of(&rgt, 8000, 28000, 0), 0.0);
        assert!((rms_of(&rgt, 8000, 28000, 1) / rms_of(&y, 8000, 28000, 1) - 1.0).abs() < 0.01);
        // Level: 66v - 48 dB (-6 dB at v = 42/66); Pan: the squared balance (v = 0.25 -> right x 0.25)
        let mut p = d;
        p.p[param::LEVEL] = 42.0 / 66.0;
        let q = ref_render(&p, &[RefNote { start: 0, key: 60, velocity: 1.0, pan: 0.5, release: 30000 }], 30000, &root);
        let db = 20.0 * (rms_of(&q, 8000, 28000, 0) / rms_of(&y, 8000, 28000, 0)).log10();
        assert!((db + 6.0).abs() < 0.02, "db {db}");
        let mut p = d;
        p.p[param::PAN] = 0.25;
        let s = ref_render(&p, &[RefNote { start: 0, key: 60, velocity: 1.0, pan: 0.5, release: 30000 }], 30000, &root);
        assert!((rms_of(&s, 8000, 28000, 1) / rms_of(&y, 8000, 28000, 1) - 0.25).abs() < 0.005);
        assert!((rms_of(&s, 8000, 28000, 0) / rms_of(&y, 8000, 28000, 0) - 1.0).abs() < 0.005);
    }

    #[test]
    fn player_voice_steal_and_release() {
        let root = synth_resources("voices", &|_| 1.0f32);
        let d = default_patch();
        let mut player = Player::new();
        player.prepare(44100.0);
        player.set_patch(&d, &root);
        assert!(player.resources_loaded() && player.idle());
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        for k in 0..5 {
            player.note(60 + k, 0.8, 0.5, 0.0);
            player.render(&mut l, &mut r, 120.0, -1.0);
            assert_eq!(player.active_voices(), (k + 1).min(4));
        }
        player.all_notes_off();
        for _ in 0..100 {
            player.render(&mut l, &mut r, 120.0, -1.0);
        }
        assert_eq!(player.active_voices(), 0);
        assert!(player.idle());
        // enable 0: render adds nothing
        let mut p2 = Player::new();
        p2.prepare(44100.0);
        let mut off = d;
        off.p[param::ENABLE] = 0.0;
        p2.set_patch(&off, &root);
        p2.note(60, 1.0, 0.5, 0.0);
        let (mut l2, mut r2) = (vec![0.25f32; 64], vec![0.25f32; 64]);
        p2.render(&mut l2, &mut r2, 120.0, -1.0);
        assert!(l2.iter().all(|v| *v == 0.25));
    }

    #[test]
    fn player_transpose_osc_b_and_filter_law() {
        let root = synth_resources("pitch", &|_| 1.0f32);
        let d = default_patch();
        let mut p = d;
        p.p[param::TRANSPOSE] = 36.0 / 48.0;
        let t = ref_render(&p, &[RefNote { release: -1, ..RefNote::default() }], 30000, &root);
        assert!((fundamental(&t, 8000, 28000, 44100.0) - 523.25).abs() < 4.0);
        let mut p = d;
        p.p[param::OSC_B_MIX] = 1.0;
        p.p[param::OSC_B_PITCH] = 31.0 / 48.0 + 0.001;
        let b = ref_render(&p, &[RefNote { release: -1, ..RefNote::default() }], 30000, &root);
        assert!((fundamental(&b, 8000, 28000, 44100.0) - 392.0).abs() < 3.0);
        // with a rising-g filter file, cutoff 0.5 loses the saw's top (the C++ file's law, synthetic data)
        let root2 = synth_resources("filter", &|j| j as f32 / 65535.0);
        let mut p = d;
        p.wave_a = 16;
        p.wave_b = 16;
        let full = ref_render(&p, &[RefNote { key: 48, release: -1, ..RefNote::default() }], 30000, &root2);
        p.p[param::CUTOFF] = 0.5;
        let lp = ref_render(&p, &[RefNote { key: 48, release: -1, ..RefNote::default() }], 30000, &root2);
        assert!(rms_of(&lp, 8000, 28000, 0) < 0.6 * rms_of(&full, 8000, 28000, 0));
    }

    #[test]
    fn player_every_fx_kind_on_changes_sound_off_does_not() {
        let root = synth_resources("fx", &|_| 1.0f32);
        let mut d = default_patch();
        d.wave_a = 16;
        d.wave_b = 16;
        let dry = ref_render(&d, &[RefNote { key: 48, release: -1, ..RefNote::default() }], 20000, &root);
        for kind in [fx::DIST, fx::FLANGER, fx::PHASER, fx::LOW_PASS, fx::HIGH_PASS, fx::DELAY, fx::REVERB, fx::PAN, fx::RING, fx::VOX] {
            let mut e = d;
            e.p[param::FX_BASE + param::FX_KIND] = (kind as f32 + 0.5) / 9.0;
            let off = ref_render(&e, &[RefNote { key: 48, release: -1, ..RefNote::default() }], 20000, &root);
            assert_eq!(off, dry, "kind {kind} off must be dry");
            e.p[param::FX_BASE + param::FX_ENABLE] = 1.0;
            e.p[param::FX_BASE + param::FX_X] = if kind == fx::PAN { 0.9 } else { 0.5 };
            let on = ref_render(&e, &[RefNote { key: 48, release: -1, ..RefNote::default() }], 20000, &root);
            assert!(on.iter().all(|v| v.is_finite() && v.abs() < 4.0), "kind {kind} finite");
            assert_ne!(on, dry, "kind {kind} on must differ");
            assert!(peak_of(&on, 8000, 18000) > 0.001, "kind {kind} sounds");
        }
    }

    #[test]
    fn pocket_tape_echoes_after_one_loop() {
        let mut t = Tape::default();
        t.allocate(100);
        t.target = 0.1;
        let mut any_echo = false;
        for i in 0..200 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let e = t.tick(x);
            assert!(e.is_finite());
            // with fb = 0 the impulse echoes once, one loop later, then the read-back loops are silent
            if i > 5 && e.abs() > 0.5 {
                any_echo = true;
            }
        }
        assert!(any_echo);
        t.clear();
        assert_eq!(t.tick(1.0), 0.0);
    }

    // --- property / hardening tests (deterministic xorshift, no proptest dep) -------------------

    struct XorShift(u64);

    impl XorShift {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn f32(&mut self) -> f32 {
            // uniform in [0, 1)
            ((self.next() >> 40) as f32) / (1u64 << 24) as f32
        }
        fn range(&mut self, lo: i32, hi: i32) -> i32 {
            lo + (self.next() % ((hi - lo + 1) as u64)) as i32
        }
    }

    fn random_patch(rng: &mut XorShift) -> Patch {
        let mut p = default_patch();
        for v in p.p.iter_mut() {
            *v = rng.f32();
        }
        p.p[param::ENABLE] = 1.0;
        p.wave_a = rng.range(0, 28);
        p.wave_b = rng.range(0, 28);
        p
    }

    // Only Sine/Saw spectra exist in the synthetic roots; keep waves there for sounding renders.
    fn sounding_patch(rng: &mut XorShift) -> Patch {
        let mut p = random_patch(rng);
        p.wave_a = [16, 18][rng.range(0, 1) as usize];
        p.wave_b = [16, 18][rng.range(0, 1) as usize];
        p
    }

    #[test]
    fn property_random_patches_and_notes_stay_finite() {
        let root = synth_resources("prop_finite", &|_| 1.0f32);
        let mut rng = XorShift(0x9e3779b97f4a7c15);
        for case in 0..16 {
            let patch = sounding_patch(&mut rng);
            let mut player = Player::new();
            player.prepare(44100.0);
            player.set_patch(&patch, &root);
            assert!(player.resources_loaded(), "case {case}");
            let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
            for _ in 0..10 {
                let key = rng.range(0, 127);
                let vel = rng.f32();
                player.note(key, vel, rng.f32(), rng.f32() * 4.0 - 2.0);
                player.set_param(rng.range(0, 74), rng.f32());
                player.set_pitch_offset(rng.f32() * 24.0 - 12.0);
                player.set_mod_wheel(rng.f32());
                player.render(&mut l, &mut r, 60.0 + rng.f32() as f64 * 180.0, -1.0);
                assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()), "case {case} finite");
                assert!(player.active_voices() <= 4, "case {case} voice bound");
            }
            player.all_notes_off();
            for _ in 0..4 {
                l.fill(0.0);
                r.fill(0.0);
                player.render(&mut l, &mut r, 120.0, -1.0);
                assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()), "case {case} release finite");
            }
        }
    }

    #[test]
    fn property_player_matches_render_reference_on_random_notes() {
        // The C++ instrument-vs-reference invariant (flm190ab): same notes, same samples, exactly.
        let root = synth_resources("prop_ref", &|_| 1.0f32);
        let mut rng = XorShift(0x243f6a8885a308d3);
        let patch = sounding_patch(&mut rng);
        let total: usize = 512 * 12;
        let mut notes = Vec::new();
        for k in 0..5 {
            notes.push(RefNote {
                start: (k * 512) as i32,
                key: rng.range(36, 84),
                velocity: 0.3 + rng.f32() * 0.7,
                pan: rng.f32(),
                release: if k % 2 == 0 { (512 * 12 - 512) as i32 } else { -1 },
            });
        }
        let refr = ref_render(&patch, &notes, total as i32, &root);
        assert_eq!(refr.len(), 2 * total as usize);
        let mut player = Player::new();
        player.prepare(44100.0);
        player.set_patch(&patch, &root);
        let mut out = vec![0.0f32; 2 * total as usize];
        for at in (0..total).step_by(512) {
            for n in &notes {
                if n.release == at as i32 {
                    player.note(n.key, 0.0, 0.5, 0.0);
                }
                if n.start == at as i32 {
                    player.note(n.key, n.velocity, n.pan, 0.0);
                }
            }
            let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
            player.render(&mut l, &mut r, 120.0, -1.0);
            for i in 0..512 {
                out[2 * (at + i)] = l[i];
                out[2 * (at + i) + 1] = r[i];
            }
        }
        assert!(out.iter().all(|v| v.is_finite()));
        assert_eq!(out, refr);
    }

    #[test]
    fn property_voice_stealing_bounds_and_single_voice_fallback() {
        let root = synth_resources("prop_voices", &|_| 1.0f32);
        let mut rng = XorShift(0x452821e638d01377);
        let mut player = Player::new();
        player.prepare(44100.0);
        player.set_patch(&default_patch(), &root);
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        for _ in 0..200 {
            if rng.f32() < 0.7 {
                player.note(rng.range(0, 127), 0.1 + rng.f32() * 0.9, 0.5, 0.0);
            } else {
                player.note(rng.range(0, 127), 0.0, 0.5, 0.0);
            }
            player.render(&mut l, &mut r, 120.0, -1.0);
            assert!(player.active_voices() <= 4);
            assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
            l.fill(0.0);
            r.fill(0.0);
        }
        // stealing: a fifth key evicts the oldest voice; releasing the evicted key is then a no-op
        let mut player = Player::new();
        player.prepare(44100.0);
        player.set_patch(&default_patch(), &root);
        for k in 60..64 {
            player.note(k, 0.8, 0.5, 0.0);
            player.render(&mut l, &mut r, 120.0, -1.0);
        }
        assert_eq!(player.active_voices(), 4);
        player.note(64, 0.8, 0.5, 0.0); // steals key 60's voice
        assert_eq!(player.active_voices(), 4);
        player.note(60, 0.0, 0.5, 0.0); // key 60 no longer owns a voice
        assert_eq!(player.active_voices(), 4);
        player.note(64, 0.0, 0.5, 0.0); // released, but vel stays > 0 until the amp decays
        assert_eq!(player.active_voices(), 4);
        // single voice: every key shares voice 0; releasing the top key falls back to the highest held below
        let mut p = Player::new();
        p.prepare(44100.0);
        let mut patch = default_patch();
        patch.p[param::SINGLE_VOICE] = 1.0;
        p.set_patch(&patch, &root);
        p.note(60, 0.8, 0.5, 0.0);
        p.note(72, 0.8, 0.5, 0.0);
        p.note(67, 0.8, 0.5, 0.0);
        assert_eq!(p.active_voices(), 1);
        p.note(67, 0.0, 0.5, 0.0); // highest still held below 67 is 60 (72 is above)
        assert_eq!(p.active_voices(), 1);
        p.render(&mut l, &mut r, 120.0, -1.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        p.note(60, 0.0, 0.5, 0.0); // falls back to 72 above
        assert_eq!(p.active_voices(), 1);
        p.note(72, 0.0, 0.5, 0.0);
        p.all_notes_off();
        for _ in 0..100 {
            p.render(&mut l, &mut r, 120.0, -1.0);
            l.fill(0.0);
            r.fill(0.0);
        }
        assert_eq!(p.active_voices(), 0);
        assert!(p.idle());
    }

    #[test]
    fn property_transpose_law_matches_pitch() {
        let root = synth_resources("prop_transpose", &|_| 1.0f32);
        let d = default_patch();
        for semis in [-24i32, -12, -5, 0, 7, 12, 19, 24] {
            let mut p = d;
            p.p[param::TRANSPOSE] = (semis as f32 + 24.0) / 48.0;
            let y = ref_render(&p, &[RefNote { release: -1, ..RefNote::default() }], 30000, &root);
            let expect = 261.6256 * 2f64.powf(semis as f64 / 12.0);
            let got = fundamental(&y, 8000, 28000, 44100.0);
            assert!((got - expect).abs() <= 0.04 * expect, "semis {semis}: got {got} want {expect}");
        }
    }

    #[test]
    fn property_filter_cutoff_monotone_law() {
        let root = synth_resources("prop_filter", &|j| j as f32 / 65535.0);
        let mut p = default_patch();
        p.wave_a = 16;
        p.wave_b = 16;
        let mut prev = -1.0f64;
        let mut full = 0.0f64;
        for (i, cut) in [0.0f32, 0.25, 0.5, 0.75, 1.0].iter().enumerate() {
            p.p[param::CUTOFF] = *cut;
            let y = ref_render(&p, &[RefNote { key: 48, release: -1, ..RefNote::default() }], 30000, &root);
            let rms = rms_of(&y, 8000, 28000, 0);
            assert!(y.iter().all(|v| v.is_finite()), "cut {cut} finite");
            assert!(rms >= prev - 1e-9, "cut {cut}: rms {rms} < prev {prev}");
            if i == 0 {
                full = rms_of(&ref_render(&{
                    let mut q = p;
                    q.p[param::CUTOFF] = 1.0;
                    q
                }, &[RefNote { key: 48, release: -1, ..RefNote::default() }], 30000, &root), 8000, 28000, 0);
            }
            prev = rms;
        }
        assert!(prev > 0.0);
        // at cutoff 0.5 the low-pass keeps well under the full-band level (the C++ law)
        p.p[param::CUTOFF] = 0.5;
        let lp = ref_render(&p, &[RefNote { key: 48, release: -1, ..RefNote::default() }], 30000, &root);
        assert!(rms_of(&lp, 8000, 28000, 0) < 0.6 * full);
    }

    #[test]
    fn property_disabled_fx_slots_are_transparent_random_patches() {
        let root = synth_resources("prop_fxoff", &|_| 1.0f32);
        let mut rng = XorShift(0x4d595df4d0f33173);
        for case in 0..3 {
            let mut dry_patch = sounding_patch(&mut rng);
            for s in 0..3 {
                dry_patch.p[param::FX_BASE + param::FX_STRIDE * s + param::FX_ENABLE] = 0.0;
            }
            let dry_patch = dry_patch;
            let dry = ref_render(&dry_patch, &[RefNote { key: 48, release: -1, ..RefNote::default() }], 4096, &root);
            assert!(dry.iter().all(|v| v.is_finite()), "case {case} dry finite");
            for kind in [fx::DIST, fx::FLANGER, fx::PHASER, fx::LOW_PASS, fx::HIGH_PASS, fx::DELAY, fx::REVERB, fx::PAN, fx::RING, fx::VOX] {
                let mut e = dry_patch;
                e.p[param::FX_BASE + param::FX_KIND] = (kind as f32 + 0.5) / 9.0;
                let off = ref_render(&e, &[RefNote { key: 48, release: -1, ..RefNote::default() }], 4096, &root);
                assert_eq!(off, dry, "case {case} kind {kind} disabled must be transparent");
                e.p[param::FX_BASE + param::FX_ENABLE] = 1.0;
                let on = ref_render(&e, &[RefNote { key: 48, release: -1, ..RefNote::default() }], 4096, &root);
                assert!(on.iter().all(|v| v.is_finite()), "case {case} kind {kind} enabled finite");
            }
        }
    }

    #[test]
    fn hardening_adversarial_inputs_never_panic_and_stay_finite() {
        let root = synth_resources("hardening", &|_| 1.0f32);
        // non-finite / extreme patch values are sanitized at set_patch (read_state's law)
        let mut bad = default_patch();
        for (i, v) in bad.p.iter_mut().enumerate() {
            *v = match i % 5 {
                0 => f32::NAN,
                1 => f32::INFINITY,
                2 => f32::NEG_INFINITY,
                _ => *v,
            };
        }
        bad.p[param::ENABLE] = 1.0;
        bad.bend_range = f32::NAN;
        bad.mw_amount = f32::INFINITY;
        bad.mw_dest = f32::NAN;
        let mut player = Player::new();
        player.prepare(44100.0);
        player.set_patch(&bad, &root);
        player.note(60, 1.0, 0.5, 0.0);
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        player.render(&mut l, &mut r, 120.0, -1.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()), "sanitized patch finite");
        // adversarial live calls: keys/velocities/pans/tempos outside any sane range
        let mut player = Player::new();
        player.prepare(f64::NAN);
        assert_eq!(player.sample_rate(), 44100.0);
        player.prepare(8000.0);
        player.set_patch(&default_patch(), &root);
        for (key, vel, pan, pitch) in [
            (-1, 1.0f32, 0.5f32, 0.0f32),
            (128, 1.0, 0.5, 0.0),
            (60, f32::NAN, f32::NAN, f32::NAN),
            (61, f32::INFINITY, f32::INFINITY, f32::INFINITY),
            (62, -1.0, -3.0, 100.0),
            (63, 2.0, 3.0, -100.0),
        ] {
            player.note(key, vel, pan, pitch);
        }
        player.set_param(0, f32::NAN);
        player.set_param(999, 1.0);
        player.set_param(-1, 1.0);
        player.set_param(param::ENABLE as i32, 1.0);
        player.set_pitch_offset(f32::INFINITY);
        player.set_mod_wheel(f32::NAN);
        l.fill(0.0);
        r.fill(0.0);
        for tempo in [0.0f64, -120.0, f64::NAN, f64::INFINITY, 120.0] {
            player.render(&mut l, &mut r, tempo, f64::NAN);
        }
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()), "adversarial finite");
        assert!(player.active_voices() <= 4);
        // finite-but-absurd patch extremes: no panic (output may be anything the float law gives)
        let mut wild = default_patch();
        for v in wild.p.iter_mut() {
            *v = 1.0e30;
        }
        wild.p[param::ENABLE] = 1.0;
        let mut player = Player::new();
        player.prepare(44100.0);
        player.set_patch(&wild, &root);
        player.note(60, 1.0, 0.5, 0.0);
        player.render(&mut l, &mut r, 120.0, -1.0); // must not panic
        // reference renderer with absurd length/block/note times: no panic
        let _ = render_reference(&wild, &[RefNote { start: -5, key: 999, velocity: f32::NAN, pan: f32::INFINITY, release: 10 }], 44100.0, 100, &root, -3, f64::NAN, f64::NAN);
        let _ = render_reference(&default_patch(), &[RefNote::default()], 44100.0, 0, &root, 512, 120.0, -1.0);
        let _ = render_reference(&default_patch(), &[RefNote::default()], f64::NAN, 100, &root, 512, 120.0, -1.0);
    }
}
