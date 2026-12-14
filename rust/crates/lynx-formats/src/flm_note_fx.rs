//! Port of src/core/FlmNoteFx.{h,cpp} (rounds 190bs/190de): FL Studio Mobile's note effects as FLM plays
//! them, so an imported song's notes are the ones FLM sends to its instruments. A rack runs its note effects
//! over every note of its note lanes before the instruments see them, in the rack's module order and wherever
//! they sit among the instruments; drum lanes are not touched. A switched-off effect (Enable, the first
//! parameter, below 0.5) passes the notes through.
//!
//! Parameters (PRMS index, all 0..1):
//! - Transpose (48): 1 Octave = round(8v - 4), 2 Semitone = round(24v - 12); the key moves by
//!   semitone + 12*octave and stays inside 0..127.
//! - Scale (50): 1 Key (root = round(11v)), 2 Scale (round(33v): 33 named scales, the last value = Custom),
//!   3 Snap, 4..15 one switch per pitch class C..B. The switches are the scale that is used. A note outside
//!   it is moved to the nearest key inside (Snap on) or not played at all (Snap off). "Nearest" looks one
//!   semitone further each turn; a named scale looks upwards first when it is a major-like one and downwards
//!   first otherwise (the table below), a custom set looks upwards first.
//! - Randomizer (49): 1 Pitch (range = round(24v) semitones either way), 2 Velocity (+- v),
//!   3 Pan (+- v of the whole width), 4 Gate (the chance a note plays; 0 = none).
//! - Note Echo (47) and Arpeggiator (51) act in time: see `arpeggiate` and `echo`.
//!
//! Random-mode draws: the C++ uses `std::mt19937` seeded 0x190DE with libstdc++ distributions, whose exact
//! sequence is not portable; FLM itself draws anew at every playback, so only determinism within this port
//! (same seed, same draws) is kept, via a standard MT19937 core.

use std::collections::BTreeMap;

pub const NOTE_ECHO: u32 = 47;
pub const TRANSPOSE: u32 = 48;
pub const RANDOMIZER: u32 = 49;
pub const SCALE: u32 = 50;
pub const ARPEGGIATOR: u32 = 51;

pub struct ScaleInfo {
    pub name: &'static str,
    pub mask: u16, // bit i = the interval of i semitones above the root
    pub direction: i32, // +1 looks upwards first, -1 downwards first, 0 = no preference (Chromatic)
}
pub const SCALE_COUNT: usize = 33;

const fn mask_of(intervals: &[u32]) -> u16 {
    let mut m = 0u16;
    let mut i = 0;
    while i < intervals.len() {
        m |= 1u16 << intervals[i];
        i += 1;
    }
    m
}

// FLM's Scale list in its order (the names and interval sets are music theory; the direction is FLM's choice per scale)
static SCALES: [ScaleInfo; SCALE_COUNT] = [
    ScaleInfo { name: "Chromatic", mask: 0x0FFF, direction: 0 },
    ScaleInfo { name: "Major", mask: mask_of(&[0, 2, 4, 5, 7, 9, 11]), direction: 1 },
    ScaleInfo { name: "Major Bebop", mask: mask_of(&[0, 2, 4, 5, 7, 8, 9, 11]), direction: 1 },
    ScaleInfo { name: "Major Bulgarian", mask: mask_of(&[0, 2, 5, 6, 8, 9, 11]), direction: 1 },
    ScaleInfo { name: "Major Pentatonic", mask: mask_of(&[0, 2, 4, 7, 9]), direction: 1 },
    ScaleInfo { name: "Major Persian", mask: mask_of(&[0, 1, 4, 5, 6, 8, 11]), direction: 1 },
    ScaleInfo { name: "Major Polymode", mask: mask_of(&[0, 2, 3, 5, 6, 8, 10, 11]), direction: 1 },
    ScaleInfo { name: "Minor Harmonic", mask: mask_of(&[0, 2, 3, 5, 7, 8, 11]), direction: -1 },
    ScaleInfo { name: "Minor Hungarian", mask: mask_of(&[0, 1, 2, 3, 6, 7, 8, 11]), direction: -1 },
    ScaleInfo { name: "Minor Melodic", mask: mask_of(&[0, 2, 3, 5, 7, 9, 11]), direction: -1 },
    ScaleInfo { name: "Minor Natural", mask: mask_of(&[0, 2, 3, 5, 7, 8, 10]), direction: -1 },
    ScaleInfo { name: "Minor Neapolitan", mask: mask_of(&[0, 1, 3, 5, 7, 8, 11]), direction: -1 },
    ScaleInfo { name: "Minor Pentatonic", mask: mask_of(&[0, 3, 5, 7, 10]), direction: -1 },
    ScaleInfo { name: "Minor Polymode", mask: mask_of(&[0, 1, 2, 4, 5, 7, 8, 10]), direction: -1 },
    ScaleInfo { name: "Minor Romanian", mask: mask_of(&[0, 2, 3, 6, 7, 9, 10]), direction: -1 },
    ScaleInfo { name: "Arabic", mask: mask_of(&[0, 1, 4, 5, 7, 8, 11]), direction: -1 },
    ScaleInfo { name: "Blues", mask: mask_of(&[0, 3, 5, 6, 7, 10]), direction: -1 },
    ScaleInfo { name: "Diminished", mask: mask_of(&[0, 2, 3, 5, 6, 8, 9, 11]), direction: -1 },
    ScaleInfo { name: "Dominant Bebop", mask: mask_of(&[0, 2, 4, 5, 7, 9, 10, 11]), direction: -1 },
    ScaleInfo { name: "Dorian", mask: mask_of(&[0, 2, 3, 5, 7, 9, 10]), direction: -1 },
    ScaleInfo { name: "Egyptian", mask: mask_of(&[0, 2, 5, 7, 10]), direction: -1 },
    ScaleInfo { name: "Enigmatic", mask: mask_of(&[0, 1, 4, 6, 8, 10, 11]), direction: 1 },
    ScaleInfo { name: "Hirajoshi", mask: mask_of(&[0, 2, 3, 7, 8]), direction: -1 },
    ScaleInfo { name: "Iwato", mask: mask_of(&[0, 1, 5, 6, 10]), direction: -1 },
    ScaleInfo { name: "Japanese Insen", mask: mask_of(&[0, 1, 5, 7, 10]), direction: -1 },
    ScaleInfo { name: "Locrian", mask: mask_of(&[0, 1, 3, 5, 6, 8, 10]), direction: -1 },
    ScaleInfo { name: "Locrian Super", mask: mask_of(&[0, 1, 3, 4, 6, 8, 10]), direction: -1 },
    ScaleInfo { name: "Lydian", mask: mask_of(&[0, 2, 4, 6, 7, 9, 11]), direction: 1 },
    ScaleInfo { name: "Mixolydian", mask: mask_of(&[0, 2, 4, 5, 7, 9, 10]), direction: -1 },
    ScaleInfo { name: "Neapolitan", mask: mask_of(&[0, 1, 3, 5, 7, 9, 11]), direction: -1 },
    ScaleInfo { name: "Phrygian", mask: mask_of(&[0, 1, 3, 5, 7, 8, 10]), direction: -1 },
    ScaleInfo { name: "Phrygian Dominant", mask: mask_of(&[0, 1, 4, 5, 7, 8, 10]), direction: -1 },
    ScaleInfo { name: "Whole Tone", mask: mask_of(&[0, 2, 4, 6, 8, 10]), direction: 1 },
];

fn rotated(intervals: u16, root: i32) -> u16 {
    let mut m = 0u16;
    for i in 0..12 {
        if (intervals >> i) & 1 != 0 {
            m |= 1u16 << ((i + root) % 12);
        }
    }
    m
}

fn at(p: &[f32], i: usize, fallback: f32) -> f32 {
    if i < p.len() { p[i] } else { fallback }
}
fn enabled(p: &[f32]) -> bool {
    at(p, 0, 1.0) >= 0.5
}
fn in_mask(mask: u16, key: i32) -> bool {
    key >= 0 && key <= 127 && ((mask >> (key % 12)) & 1) != 0
}
fn lround(x: f64) -> i32 {
    x.round() as i32 // round half away from zero, like std::lround
}

/// 0..32 clamped; `scale_info(32)` is "Whole Tone".
pub fn scale_info(index: i32) -> &'static ScaleInfo {
    &SCALES[index.clamp(0, SCALE_COUNT as i32 - 1) as usize]
}

/// Transpose's shift in semitones (0 when switched off).
pub fn transpose_shift(params: &[f32]) -> i32 {
    if !enabled(params) {
        return 0;
    }
    let octave = lround((8.0 * at(params, 1, 0.5) as f64 - 4.0).clamp(-4.0, 4.0));
    let semitone = lround((24.0 * at(params, 2, 0.5) as f64 - 12.0).clamp(-12.0, 12.0));
    semitone + 12 * octave
}

/// Scale: the pitch classes it lets through (bit i = pitch class i, C = 0) and where it looks first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScaleSetting {
    pub enabled: bool,
    pub snap: bool,
    pub mask: u16,
    pub direction: i32,
}

pub fn scale_setting(params: &[f32]) -> ScaleSetting {
    let mut s = ScaleSetting { enabled: enabled(params), snap: at(params, 3, 0.0) > 0.5, mask: 0x0FFF, direction: 0 };
    let root = lround(11.0 * at(params, 1, 0.0) as f64).clamp(0, 11);
    let index = lround(33.0 * at(params, 2, 0.0) as f64).clamp(0, SCALE_COUNT as i32);
    if params.len() >= 16 {
        s.mask = 0;
        for i in 0..12 {
            if params[4 + i] > 0.5 {
                s.mask |= 1u16 << i;
            }
        }
    } else {
        // (a file without the switches: the named scale)
        s.mask = if index < SCALE_COUNT as i32 { rotated(SCALES[index as usize].mask, root) } else { 0x0FFF };
    }
    // the switches matching a named scale at this root: that scale's direction; anything else is a custom set
    s.direction = 0;
    if index < SCALE_COUNT as i32 && rotated(SCALES[index as usize].mask, root) == s.mask {
        s.direction = SCALES[index as usize].direction;
    } else {
        for named in &SCALES {
            if rotated(named.mask, root) == s.mask {
                s.direction = named.direction;
                break;
            }
        }
    }
    s
}

/// The key Scale plays for `key` (the same key when it is in the scale or the set is empty).
pub fn scale_key(s: &ScaleSetting, key: i32) -> i32 {
    if (s.mask & 0x0FFF) == 0 || in_mask(s.mask, key) {
        return key;
    }
    if s.direction != 0 {
        for k in 1..12 {
            if in_mask(s.mask, key + k * s.direction) {
                return key + k * s.direction;
            }
            if in_mask(s.mask, key - k * s.direction) {
                return key - k * s.direction;
            }
        }
        return key;
    }
    for d in 1..12 {
        if in_mask(s.mask, key + d) {
            return key + d;
        }
        if in_mask(s.mask, key - d) {
            return key - d;
        }
    }
    key
}

/// A note as the effects see it: pan 0 = left .. 1 = right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub key: i32,
    pub velocity: f32,
    pub pan: f32,
}
impl Default for Note {
    fn default() -> Self {
        Self { key: 60, velocity: 0.8, pan: 0.5 }
    }
}

#[derive(Clone, Copy)]
struct Step {
    ty: u32,
    shift: i32,
    scale: ScaleSetting,
    range: i32,
    velocity: f32,
    pan: f32,
    gate: f32,
}
impl Default for Step {
    fn default() -> Self {
        Self { ty: 0, shift: 0, scale: ScaleSetting::default(), range: 0, velocity: 0.0, pan: 0.0, gate: 1.0 }
    }
}

/// A rack's note effects, in its module order.
#[derive(Clone)]
pub struct Chain {
    steps: Vec<Step>,
    has_random: bool,
    has_filter: bool,
    state: u32, // the draws repeat from import to import
}
impl Default for Chain {
    fn default() -> Self {
        Self { steps: Vec::new(), has_random: false, has_filter: false, state: 0x190B5 }
    }
}
impl Chain {
    pub fn empty(&self) -> bool {
        self.steps.is_empty()
    }
    /// A Randomizer that changes something is in the chain: FLM draws anew at every playback, `apply` draws once.
    pub fn random(&self) -> bool {
        self.has_random
    }
    /// Scale without Snap may drop notes.
    pub fn filters(&self) -> bool {
        self.has_filter
    }

    /// Takes the module when it is a note effect this layer plays; false for anything else (Note Echo and
    /// Arpeggiator included: the caller lists them).
    pub fn add(&mut self, ty: u32, params: &[f32]) -> bool {
        if ty != TRANSPOSE && ty != SCALE && ty != RANDOMIZER {
            return false;
        }
        if !enabled(params) {
            return true; // (passes every note through)
        }
        let mut s = Step::default();
        s.ty = ty;
        if ty == TRANSPOSE {
            s.shift = transpose_shift(params);
            if s.shift == 0 {
                return true;
            }
        } else if ty == SCALE {
            s.scale = scale_setting(params);
            if (s.scale.mask & 0x0FFF) == 0x0FFF || (s.scale.mask & 0x0FFF) == 0 {
                return true;
            }
            self.has_filter = self.has_filter || !s.scale.snap;
        } else {
            s.range = lround(24.0 * at(params, 1, 0.0) as f64).clamp(0, 24);
            s.velocity = at(params, 2, 0.0).clamp(0.0, 1.0);
            s.pan = at(params, 3, 0.0).clamp(0.0, 1.0);
            s.gate = at(params, 4, 1.0).clamp(0.0, 1.0);
            if s.range == 0 && s.velocity <= 0.0 && s.pan <= 0.0 && s.gate >= 1.0 {
                return true;
            }
            self.has_random = true;
        }
        self.steps.push(s);
        true
    }

    fn uniform(&mut self) -> f64 {
        // (a small generator of LYNX's own: FLM's draws differ at every playback anyway)
        self.state ^= self.state.wrapping_shl(13);
        self.state ^= self.state >> 17;
        self.state ^= self.state.wrapping_shl(5);
        ((self.state >> 8) as f64) / 16777216.0
    }

    /// Runs the chain over one note-on; false = the note is not played.
    pub fn apply(&mut self, n: &mut Note) -> bool {
        for s in self.steps.clone() {
            if s.ty == TRANSPOSE {
                n.key = (n.key + s.shift).clamp(0, 127);
            } else if s.ty == SCALE {
                let key = scale_key(&s.scale, n.key);
                if key != n.key && !s.scale.snap {
                    return false;
                }
                n.key = key;
            } else {
                if s.gate <= 0.0 || (s.gate < 1.0 && (s.gate as f64) < self.uniform()) {
                    return false;
                }
                if s.range > 0 {
                    n.key = (n.key + ((self.uniform() * (2 * s.range + 1) as f64).floor() as i32) - s.range).clamp(0, 127);
                }
                if s.velocity > 0.0 {
                    n.velocity = (n.velocity + ((2.0 * self.uniform() - 1.0) * s.velocity as f64) as f32).clamp(0.0, 1.0);
                }
                if s.pan > 0.0 {
                    n.pan = (((2.0 * n.pan as f64 - 1.0 + (2.0 * self.uniform() - 1.0) * s.pan as f64).clamp(-1.0, 1.0)) + 1.0) as f32 * 0.5;
                }
            }
        }
        true
    }
}

// --- Arpeggiator and Note Echo (FLM_FORMAT §7.8): the note effects that act in time, baked on the rack's
// song timeline. A note in song beats; pan 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimedNote {
    pub start: f64,
    pub end: f64,
    pub key: i32,
    pub velocity: f32,
    pub pan: f32,
}
impl Default for TimedNote {
    fn default() -> Self {
        Self { start: 0.0, end: 0.0, key: 60, velocity: 0.8, pan: 0.5 }
    }
}

fn round_away(x: f64) -> i32 {
    if x >= 0.0 { (x + 0.5).floor() as i32 } else { -(-x + 0.5).floor() as i32 }
}
// a stored value -> one of n steps (round half away from zero)
fn steps(v: f32, n: i32) -> i32 {
    round_away(((n - 1) as f64) * (v as f64).clamp(0.0, 1.0)).clamp(0, n - 1)
}
fn cmod(a: i32, b: i32) -> i32 {
    if b == 0 { 0 } else { a % b } // (C's remainder)
}

/// Standard MT19937 (the C++ `std::mt19937` core; distributions on top are this port's own, see module docs).
pub struct Mt19937 {
    mt: [u32; 624],
    idx: usize,
}
impl Mt19937 {
    pub fn new(seed: u32) -> Self {
        let mut mt = [0u32; 624];
        mt[0] = seed;
        for i in 1..624 {
            mt[i] = 1812433253u32.wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30)).wrapping_add(i as u32);
        }
        Self { mt, idx: 624 }
    }
    fn twist(&mut self) {
        const UPPER: u32 = 0x8000_0000;
        const LOWER: u32 = 0x7FFF_FFFF;
        const MATRIX_A: u32 = 0x9908_B0DF;
        for i in 0..624 {
            let x = (self.mt[i] & UPPER) | (self.mt[(i + 1) % 624] & LOWER);
            let xa = x >> 1;
            let xa = if x & 1 != 0 { xa ^ MATRIX_A } else { xa };
            self.mt[i] = self.mt[(i + 397) % 624] ^ xa;
        }
        self.idx = 0;
    }
    pub fn next_u32(&mut self) -> u32 {
        if self.idx >= 624 {
            self.twist();
        }
        let mut y = self.mt[self.idx];
        self.idx += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9D2C_5680;
        y ^= (y << 15) & 0xEFC6_0000;
        y ^= y >> 18;
        y
    }
    /// Uniform in 0..n by rejection (n > 0).
    pub fn below(&mut self, n: usize) -> usize {
        if n <= 1 {
            return 0;
        }
        let n32 = n as u64;
        let zone = (1u64 << 32) - ((1u64 << 32) % n32);
        loop {
            let v = self.next_u32() as u64;
            if v < zone {
                return (v % n32) as usize;
            }
        }
    }
    pub fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.below((hi - lo + 1) as usize) as i32
    }
    pub fn uniform(&mut self) -> f64 {
        (self.next_u32() >> 8) as f64 / 16777216.0
    }
    pub fn shuffle(&mut self, v: &mut [usize]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i + 1);
            v.swap(i, j);
        }
    }
}

const RATE_BEATS: [f64; 8] = [0.25, 1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0, 4.0 / 3.0, 2.0, -1.0]; // -1 = one bar
const RATE_MUL: [f64; 15] = [1.0 / 8.0, 1.0 / 6.0, 1.0 / 4.0, 1.0 / 3.0, 1.0 / 2.0, 2.0 / 3.0, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
const OLD_RATE: [i32; 11] = [0, 2, 4, 6, 8, 9, 10, 11, 12, 13, 14]; // 31-value files: per-arp rate at 16 / 27, 11 steps
#[derive(Clone, Copy)]
struct Retrig {
    notes: bool,
    beats: f64,
    bars: i32,
}
const RETRIGS: [Retrig; 12] = [
    Retrig { notes: false, beats: 0.0, bars: 0 },
    Retrig { notes: true, beats: 0.0, bars: 0 },
    Retrig { notes: false, beats: 0.5, bars: 0 },
    Retrig { notes: false, beats: 1.0, bars: 0 },
    Retrig { notes: false, beats: 1.5, bars: 0 },
    Retrig { notes: false, beats: 2.0, bars: 0 },
    Retrig { notes: false, beats: 3.0, bars: 0 },
    Retrig { notes: false, beats: 0.0, bars: 1 },
    Retrig { notes: false, beats: 0.0, bars: 2 },
    Retrig { notes: false, beats: 0.0, bars: 3 },
    Retrig { notes: false, beats: 0.0, bars: 4 },
    Retrig { notes: false, beats: 0.0, bars: 8 },
];
const RHYTHMS: [&str; 21] = [
    "10", "101", "1001", "1011", "10101", "100101", "100110", "101011", "1001010", "1001011", "1001101", "1010101", "1011011",
    "10001011", "10001101", "10010010", "10010110", "10010111", "10011010", "10101011", "10101101",
];

fn cascade(a: &[i32], up: bool, first: bool) -> Vec<i32> {
    let mut out = Vec::new();
    let n = a.len() as i32;
    if n == 0 {
        return out;
    }
    let steps_up = [1, 1, -1];
    let steps_down = [-1, -1, 1];
    let st = if up { steps_up } else { steps_down };
    let i0 = if up { 0 } else { n - 1 };
    if first {
        out.push(a[i0 as usize]);
    }
    let mut k: usize = 0;
    let mut u = i0 + st[0];
    while u >= 0 && u < n {
        k = (k + 1) % 3;
        out.push(a[u as usize]);
        u += st[k];
    }
    out
}

fn gcd(a: i32, b: i32) -> i32 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a
}

// the sequence of a mode over the held keys (arrival order), and each played key's source key
fn build_sequence(mode: i32, held: &[i32], range: i32, start: i32, source: &mut BTreeMap<i32, i32>) -> Vec<i32> {
    let r = range + 1;
    source.clear();
    let mut expanded = Vec::new();
    for &key in held {
        for o in 0..r {
            let k = key + 12 * o;
            if k >= 128 {
                continue;
            }
            match source.get(&k) {
                None => {
                    source.insert(k, key);
                    expanded.push(k);
                }
                Some(&src) => {
                    if key == k || (src != k && key < src) {
                        source.insert(k, key);
                    }
                }
            }
        }
    }
    if mode == 0 {
        return expanded;
    }
    let a: Vec<i32> = source.keys().copied().collect();
    let n = a.len() as i32;
    let at = |i: i32| a[i as usize];
    let up_down = |s: Vec<i32>| {
        let mut s = s;
        if s.len() > 1 {
            for i in (1..s.len() as i32).rev() {
                let v = s[i as usize];
                s.push(v);
            }
        }
        s
    };
    match mode {
        1 | 2 => a,
        3 => a.iter().rev().copied().collect(),
        4 => up_down(a),
        5 => up_down(a.iter().rev().copied().collect()),
        6 => {
            let h = n / 2;
            let (mut out, mut lo, mut hi);
            if n % 2 == 0 {
                out = vec![at(h - 1), at(h)];
                lo = h - 2;
                hi = h + 1;
            } else {
                out = vec![at(h)];
                lo = h - 1;
                hi = h + 1;
            }
            while lo >= 0 || hi < n {
                if lo >= 0 {
                    out.push(at(lo));
                }
                if hi < n {
                    out.push(at(hi));
                }
                lo -= 1;
                hi += 1;
            }
            out
        }
        7 => {
            let mut out = Vec::new();
            let (mut i, mut j) = (0, n - 1);
            while i <= j {
                if i != j {
                    out.push(at(i));
                }
                out.push(at(j));
                i += 1;
                j -= 1;
            }
            out
        }
        8 => {
            let mut s = held.to_vec();
            s.sort_unstable();
            let m = s.len() as i32;
            let anchor = s[((m + cmod(start, m)) % m) as usize];
            let mut out = Vec::new();
            for o in 0..r {
                if anchor + 12 * o < 128 {
                    out.push(anchor + 12 * o);
                }
            }
            out
        }
        9 | 10 => {
            if n == 1 {
                return a;
            }
            let mut out = Vec::new();
            for i in 1..n {
                out.push(at(0));
                out.push(at(i));
            }
            if mode == 10 {
                for i in (2..n - 1).rev() {
                    // C++: i from n-2 down to 2 (i > 1)
                    if i > 1 {
                        out.push(at(0));
                        out.push(at(i));
                    }
                }
            }
            out
        }
        11 | 12 => {
            if n == 1 {
                return a;
            }
            let mut out = Vec::new();
            for i in (0..n - 1).rev() {
                out.push(at(n - 1));
                out.push(at(i));
            }
            if mode == 12 {
                for i in 1..n - 2 {
                    out.push(at(n - 1));
                    out.push(at(i));
                }
            }
            out
        }
        13 | 14 | 15 => {
            let mut up_j = Vec::new();
            let mut down_j = Vec::new();
            let mut i = 0;
            while i < n {
                up_j.push(at(i));
                i += 2;
            }
            let mut i = 1;
            while i < n {
                up_j.push(at(i));
                i += 2;
            }
            let mut i = n - 1;
            while i >= 0 {
                down_j.push(at(i));
                i -= 2;
            }
            let mut i = n - 2;
            while i >= 0 {
                down_j.push(at(i));
                i -= 2;
            }
            if mode == 13 {
                up_j
            } else if mode == 14 {
                down_j
            } else {
                up_j.extend(down_j);
                up_j
            }
        }
        16 => {
            let mut s = held.to_vec();
            s.sort_unstable();
            let m = s.len() as i32;
            if m == 1 {
                return vec![s[0]];
            }
            let d = if m < 3 { 1 } else { (m - 2) * 3 };
            let iters = if m == 2 { r / gcd(r, 2) } else { (m - 2) * r };
            let mut out = Vec::new();
            let mut c = 0;
            let mut j = if m > 2 { 2 } else { 1 };
            for _ in 0..iters {
                out.push(s[0]);
                // octave(idx)
                let v = s[1] + 12 * ((c / d) % r);
                c += 1;
                if v < 128 {
                    out.push(v);
                }
                if j < 2 {
                    out.push(s[0]);
                } else {
                    let idx = (j - 1).clamp(1, m - 1);
                    let v = s[idx as usize] + 12 * ((c / d) % r);
                    c += 1;
                    if v < 128 {
                        out.push(v);
                    }
                }
                let idx = j.clamp(1, m - 1);
                let v = s[idx as usize] + 12 * ((c / d) % r);
                c += 1;
                if v < 128 {
                    out.push(v);
                }
                j = if m < 3 { 1 } else if j < m - 1 { j + 1 } else { 2 };
            }
            out
        }
        17 => cascade(&a, true, true),
        18 => cascade(&a, false, true),
        19 => {
            let mut out = if n > 1 { cascade(&a, true, true) } else { a.clone() };
            if n > 1 {
                let st = [-1, -1, 1];
                let mut k = 0usize;
                let mut u = n - 2;
                while u >= 0 {
                    k = (k + 1) % 3;
                    out.push(at(u));
                    u += st[k];
                }
            }
            out
        }
        _ => a, // the random modes draw from the sorted set
    }
}

#[derive(Clone, Copy)]
struct ArpSettings {
    base: f64,
    ms: f64,
    sync: bool,
    latch: bool,
    enabled: bool,
    swing: f64,
    swing_rate: f64,
    velocity: f64,
    gate: f64,
    mul: f64,
    mode: i32,
    range: i32,
    octave: i32,
    start: i32,
    rhythm: i32,
    rotate: i32,
    repeats: i32,
    retrig: i32,
}
impl ArpSettings {
    fn step(&self, bpm: f64) -> f64 {
        (if self.sync { self.base } else { (self.ms * 0.001 * bpm / 60.0).max(1.0e-6) }) * self.mul
    }
}

fn arp_settings(raw: &[f32], arp: i32, beats_per_bar: i32) -> ArpSettings {
    let mut p: Vec<f32> = raw.to_vec();
    if p.len() < 32 {
        // a 31-value file: the per-arp rate is at 16 / 27, in 11 old steps
        let (r0, r1) = (p.get(16).copied().unwrap_or(0.0), p.get(27).copied().unwrap_or(0.0));
        p.resize(33, 0.0);
        p[31] = OLD_RATE[steps(r0, 11) as usize] as f32 / 14.0;
        p[32] = OLD_RATE[steps(r1, 11) as usize] as f32 / 14.0;
    }
    p.resize(33, 0.0);
    let g = |k: usize| p[k];
    let map = [
        if arp == 0 { 9 } else { 20 },
        if arp == 0 { 10 } else { 21 },
        if arp == 0 { 11 } else { 22 },
        if arp == 0 { 12 } else { 23 },
        if arp == 0 { 13 } else { 24 },
        if arp == 0 { 14 } else { 25 },
        if arp == 0 { 15 } else { 26 },
        if arp == 0 { 31 } else { 32 },
        if arp == 0 { 17 } else { 28 },
        if arp == 0 { 18 } else { 29 },
        if arp == 0 { 19 } else { 30 },
    ];
    let rate = RATE_BEATS[steps(g(1), 8) as usize];
    let mut a = ArpSettings {
        base: if rate < 0.0 { beats_per_bar as f64 } else { rate },
        ms: 50.0 + 950.0 * g(2) as f64,
        sync: g(3) > 0.5,
        latch: g(6) > 0.5,
        enabled: g(map[10]) > 0.5,
        swing: (g(4) as f64).clamp(0.0, 1.0),
        swing_rate: if steps(g(5), 2) == 0 { 0.5 } else { 0.25 },
        velocity: (2.0 * g((7 + arp) as usize) as f64 - 1.0).clamp(-1.0, 1.0),
        gate: (g(map[0]) as f64).clamp(0.0, 1.0) * 0.9 + 0.1,
        mul: 1.0,
        mode: steps(g(map[1]), 24),
        range: steps(g(map[2]), 4),
        octave: steps(g(map[3]), 7) - 3,
        start: steps(g(map[4]), 17) - 8,
        rhythm: steps(g(map[5]), 22),
        rotate: 0,
        repeats: steps(g(map[8]), 17),
        retrig: steps(g(map[9]), 12),
    };
    let length = if a.rhythm > 0 { RHYTHMS[(a.rhythm - 1) as usize].len() as i32 } else { 0 };
    a.rotate = if length > 1 {
        round_away(((length - 1) as f64) * (2.0 * g(map[6]) as f64 - 1.0).clamp(-1.0, 1.0))
    } else {
        0
    };
    a.mul = RATE_MUL[steps(g(map[7]), 15) as usize];
    a
}

struct Ev {
    t: f64,
    on: bool,
    key: i32,
    velocity: f32,
    pan: f32,
}

struct ArpRun {
    a: ArpSettings,
    out: Vec<TimedNote>,
    held: Vec<i32>,
    seq: Vec<i32>,
    bag: Vec<usize>,
    source: BTreeMap<i32, i32>,
    vel: BTreeMap<i32, f32>,
    pan: BTreeMap<i32, f32>,
    idx: i32,
    cycles: i32,
    last_played: i32,
    walk_pos: i32,
    walk_dir: i32,
    done: bool,
    have_next: bool,
    next: f64,
    anchor: f64,
    retrig_at: f64,
    period: f64,
    rt_notes: bool,
    st: f64,
    one_sample: f64,
    rhythm_length: i32,
}
impl ArpRun {
    fn cut_from(&mut self, t: f64) {
        for o in &mut self.out {
            if o.end > t && o.start < t {
                o.end = t;
            }
        }
    }
    fn rebuild(&mut self, rng: &mut Mt19937) {
        self.seq = build_sequence(self.a.mode, &self.held, self.a.range, self.a.start, &mut self.source);
        if self.a.mode == 22 {
            let mut idxs: Vec<usize> = (0..self.seq.len()).collect();
            rng.shuffle(&mut idxs);
            self.seq = idxs.iter().map(|&i| self.seq[i]).collect();
        }
        self.bag.clear();
    }
    fn pick(&mut self, rng: &mut Mt19937) -> i32 {
        let n = self.seq.len() as i32;
        if n < 2 {
            return if self.seq.is_empty() { -1 } else { self.seq[0] };
        }
        match self.a.mode {
            20 => self.seq[rng.below(n as usize)],
            21 => {
                if self.bag.is_empty() || (self.bag.len() as i32) > n {
                    self.bag = (0..n as usize).collect();
                    rng.shuffle(&mut self.bag);
                    if self.seq[*self.bag.last().unwrap()] == self.last_played {
                        let last_idx = self.bag.len() - 1;
                        for i in 0..last_idx {
                            if self.seq[self.bag[i]] != self.last_played {
                                self.bag.swap(i, last_idx);
                                break;
                            }
                        }
                    }
                }
                let i = self.bag.pop().unwrap();
                self.seq[i]
            }
            22 => self.seq[(self.idx % n) as usize],
            _ => {
                if self.walk_pos < 0 || self.walk_pos >= n {
                    self.walk_pos = rng.below(n as usize) as i32;
                    self.walk_dir = if rng.range(0, 1) != 0 { 1 } else { -1 };
                    return self.seq[self.walk_pos as usize];
                }
                let mut cand = [0i32; 3];
                let mut weight = [0i32; 3];
                let mut count = 0usize;
                for (d, w) in [(self.walk_dir, 50), (-self.walk_dir, 30), (2 * self.walk_dir, 20)] {
                    if self.walk_pos + d >= 0 && self.walk_pos + d < n {
                        cand[count] = self.walk_pos + d;
                        weight[count] = w;
                        count += 1;
                    }
                }
                if count == 0 {
                    return self.seq[self.walk_pos as usize];
                }
                let mut total = 0;
                for i in 0..count {
                    total += weight[i];
                }
                let mut r = rng.below(total as usize) as i32;
                let mut chosen = cand[0];
                for i in 0..count {
                    if r < weight[i] {
                        chosen = cand[i];
                        break;
                    }
                    r -= weight[i];
                }
                self.walk_dir = if chosen >= self.walk_pos { 1 } else { -1 };
                self.walk_pos = chosen;
                self.seq[self.walk_pos as usize]
            }
        }
    }

    fn fire_until(&mut self, until: f64, rng: &mut Mt19937) {
        loop {
            if self.period > 0.0 && !self.held.is_empty() && self.retrig_at < until && (!self.have_next || self.retrig_at <= self.next) {
                self.cut_from(self.retrig_at);
                self.idx = 0;
                self.cycles = 0;
                self.done = false;
                self.next = self.retrig_at;
                self.anchor = self.retrig_at;
                self.have_next = true;
                self.retrig_at += self.period;
                continue;
            }
            if self.period > 0.0 && self.held.is_empty() && self.retrig_at < until {
                self.retrig_at += self.period * ((until - self.retrig_at) / self.period).ceil().max(1.0);
            }
            if self.held.is_empty() || !self.have_next || self.next >= until || self.done {
                return;
            }
            let t = self.next;
            let mut play = true;
            if self.rhythm_length > 0 {
                let k = ((t - self.anchor) / self.st + 1e-9).floor() as i64;
                let len = self.rhythm_length as i64;
                let r = (((k % len) - self.a.rotate as i64) % len + len) % len;
                play = RHYTHMS[(self.a.rhythm - 1) as usize].as_bytes()[r as usize] == b'1';
            }
            if play {
                let mut ts = t;
                let off = if self.a.swing > 0.0 { (self.a.swing * 0.5 * self.a.swing_rate).min(self.st * 0.5) } else { 0.0 };
                if off > 0.0 {
                    let mut ph = t.rem_euclid(2.0 * self.a.swing_rate);
                    if ph >= self.a.swing_rate {
                        ts = t + off * (1.0 - (ph - self.a.swing_rate) / self.a.swing_rate).clamp(0.0, 1.0);
                    }
                    let _ = &mut ph;
                }
                let mut length = self.a.gate * self.st;
                if self.a.gate >= 0.999999 && self.one_sample < length {
                    length -= self.one_sample;
                }
                let mut cycle = self.seq.len() as i32;
                // emit(key, src)
                let emit = |run: &mut ArpRun, key: i32, src: i32| {
                    if key < 0 || key >= 128 || !run.a.enabled {
                        return;
                    }
                    let v = (1.0 + run.a.velocity) * (*run.vel.get(&src).unwrap_or(&0.0) as f64);
                    let p = *run.pan.get(&src).unwrap_or(&0.5);
                    run.out.push(TimedNote { start: ts, end: ts + length, key, velocity: v.clamp(0.0, 1.0) as f32, pan: p });
                };
                if self.a.mode == 1 {
                    cycle = self.a.range + 1;
                    let mut sorted = self.held.clone();
                    sorted.sort_unstable();
                    let cyc = cycle;
                    let idx = self.idx;
                    for k in sorted {
                        emit(self, k + 12 * ((cyc + idx % cyc) % cyc) + 12 * self.a.octave, k);
                    }
                } else if !self.seq.is_empty() {
                    let l = self.seq.len() as i32;
                    let key = if self.a.mode >= 20 {
                        self.pick(rng)
                    } else {
                        self.seq[(if self.a.mode == 8 { self.idx % l } else { (l + cmod(self.a.start + self.idx, l)) % l }) as usize]
                    };
                    let src = self.source.get(&key).copied().unwrap_or(key);
                    self.last_played = key;
                    let src = if self.vel.contains_key(&src) { src } else { self.held[0] };
                    emit(self, key + 12 * self.a.octave, src);
                }
                self.idx += 1;
                if self.idx >= cycle.max(1) {
                    self.idx = 0;
                    self.cycles += 1;
                    if self.a.repeats > 0 && self.cycles >= self.a.repeats {
                        self.done = true;
                    }
                }
            }
            self.next = t + self.st;
        }
    }
}

fn run_arp(a: ArpSettings, input: &[TimedNote], bpm: f64, beats_per_bar: i32, rng: &mut Mt19937) -> Vec<TimedNote> {
    if input.is_empty() {
        return Vec::new();
    }
    let st = a.step(bpm);
    let mut evs: Vec<Ev> = Vec::new();
    for n in input {
        evs.push(Ev { t: n.end, on: false, key: n.key, velocity: n.velocity, pan: n.pan });
        evs.push(Ev { t: n.start, on: true, key: n.key, velocity: n.velocity, pan: n.pan });
    }
    // (note-offs before note-ons at the same time: FLM's order there is not fixed)
    evs.sort_by(|x, y| x.t.partial_cmp(&y.t).unwrap_or(std::cmp::Ordering::Equal).then_with(|| match (x.on, y.on) {
        (false, true) => std::cmp::Ordering::Less,
        (true, false) => std::cmp::Ordering::Greater,
        _ => std::cmp::Ordering::Equal,
    }));
    let rt = RETRIGS[a.retrig as usize].clone();
    let period = if a.retrig >= 2 { (rt.beats + rt.bars as f64 * beats_per_bar as f64).max(st) } else { 0.0 };
    let rhythm_length = if a.rhythm > 0 { RHYTHMS[(a.rhythm - 1) as usize].len() as i32 } else { 0 };
    let mut end = 0.0f64;
    for e in &evs {
        end = end.max(e.t);
    }
    end += 8.0;
    let mut run = ArpRun {
        a,
        out: Vec::new(),
        held: Vec::new(),
        seq: Vec::new(),
        bag: Vec::new(),
        source: BTreeMap::new(),
        vel: BTreeMap::new(),
        pan: BTreeMap::new(),
        idx: 0,
        cycles: 0,
        last_played: -1,
        walk_pos: -1,
        walk_dir: 1,
        done: false,
        have_next: false,
        next: 0.0,
        anchor: 0.0,
        retrig_at: 0.0,
        period,
        rt_notes: rt.notes,
        st,
        one_sample: bpm / 60.0 / 44100.0,
        rhythm_length,
    };
    for e in &evs {
        run.fire_until(e.t, rng);
        if e.on {
            let was_empty = run.held.is_empty();
            if !run.held.contains(&e.key) {
                run.held.push(e.key);
            }
            run.vel.insert(e.key, e.velocity);
            run.pan.insert(e.key, e.pan);
            if was_empty {
                run.next = (e.t / st - 1e-12).ceil() * st;
                run.idx = 0;
                run.cycles = 0;
                run.done = false;
                run.anchor = run.next;
                run.have_next = true;
                run.walk_pos = -1;
                if run.period > 0.0 {
                    run.retrig_at = (e.t / run.period - 1e-12).ceil() * run.period;
                }
            } else if run.rt_notes {
                run.idx = 0;
                run.cycles = 0;
                run.done = false;
                run.anchor = run.next;
            }
            run.rebuild(rng);
        } else {
            if !run.a.latch {
                if let Some(pos) = run.held.iter().position(|&k| k == e.key) {
                    run.held.remove(pos);
                }
            }
            if run.held.is_empty() {
                run.cut_from(e.t); // (the sounding arp notes end at the release)
                run.have_next = false;
            } else {
                run.rebuild(rng);
                if run.idx >= run.held.len() as i32 {
                    run.idx = (run.held.len() as i32 - 1).max(0);
                }
            }
        }
    }
    run.fire_until(end, rng);
    run.out
}

/// The module does something to the notes: Note Echo with repetitions, an Arpeggiator (a module switched off
/// passes them; an Arpeggiator with both arps off is silent).
pub fn time_effect_active(ty: u32, p: &[f32]) -> bool {
    if p.is_empty() || p[0] < 0.5 {
        return false; // (switched off: the notes pass)
    }
    if ty == NOTE_ECHO {
        p.len() > 1 && round_away(32.0 * p[1] as f64) > 0
    } else {
        ty == ARPEGGIATOR
    }
}

/// The Arpeggiator (51): both arps over the notes the rack receives (all of them, in song time from 0 at `bpm`,
/// `beats_per_bar` beats a bar); the input notes are replaced by what the arps play. `random` = a random mode
/// was used (LYNX draws with its own seed; FLM's draws change at every playback).
pub fn arpeggiate(params: &[f32], input: &[TimedNote], bpm: f64, beats_per_bar: i32, random: &mut bool) -> Vec<TimedNote> {
    let mut rng = Mt19937::new(0x190DE);
    let mut out = Vec::new();
    *random = false;
    for arp in 0..2 {
        let a = arp_settings(params, arp, beats_per_bar.max(1));
        if !a.enabled {
            continue;
        }
        *random = *random || a.mode >= 20;
        out.extend(run_arp(a, input, bpm, beats_per_bar.max(1), &mut rng));
    }
    out.sort_by(|x, y| x.start.partial_cmp(&y.start).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Note Echo (47): the dry notes (a dry note still held at its first echo ends there) and their echoes.
/// `random` = Delay Rand. is above 0 (LYNX draws with its own seed).
pub fn echo(params: &[f32], input: &[TimedNote], bpm: f64, random: &mut bool) -> Vec<TimedNote> {
    let mut p: Vec<f32> = params.to_vec();
    const DEFAULTS_ECHO: [f32; 16] = [1.0, 0.25, 0.24253564, 0.24253564, 1.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.0, 0.5, 0.5, 0.0, 0.0];
    for k in p.len()..16 {
        p.push(DEFAULTS_ECHO[k]);
    }
    let g = |k: usize| (p[k] as f64).clamp(0.0, 1.0);
    let reps = round_away(32.0 * g(1));
    let sync = g(4) > 0.5;
    let x = 0.03125 + 7.96875 * g(if sync { 3 } else { 2 }).powi(2);
    let mut d = x;
    if sync {
        const GRID: [f64; 10] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 3.0, 4.0, 8.0];
        d = GRID[0];
        for v in GRID {
            if (v - x).abs() < (d - x).abs() {
                d = v;
            }
        }
    }
    let signed_law = |v: f64| if v > 0.5 { 2.0 * (v - 0.5) } else { 1.8 * v - 0.9 };
    let pitch_offset = round_away(48.0 * g(5) - 24.0);
    let pitch = round_away(24.0 * g(8) - 12.0);
    let vel_offset = signed_law(g(6));
    let factor = 1.0 + signed_law(g(7));
    let drift = 0.7 + 0.6 * g(9);
    let length_drift = if g(10) > 0.5 { 2.0 * g(10) } else { 0.5 + g(10) };
    let rho = g(11);
    let pan_offset = 2.0 * g(12) - 1.0;
    let pan_drift = g(13) - 0.5;
    let ping_pong = g(14) > 0.5;
    *random = rho > 0.0;
    let mut rng = Mt19937::new(0x190DE);
    // (times in samples at 44.1 kHz, as FLM counts them, then back to beats)
    let sr = 44100.0;
    let spb = sr * 60.0 / bpm;
    let tick = (sr * 0.46875 / bpm) as i64;
    let ds = (d * spb) as i64;
    let mut out = Vec::new();
    for n in input {
        let mut dry = *n;
        if reps <= 0 {
            out.push(dry);
            continue;
        }
        let mut k = (n.key + pitch_offset).clamp(0, 127);
        let mut v = ((n.velocity as f64) + vel_offset).clamp(0.0, 1.0);
        let mut pn = (pan_offset + (2.0 * n.pan as f64 - 1.0).clamp(-1.0, 1.0)).clamp(-1.0, 1.0);
        let l0 = ((n.end - n.start) * spb).round() as i64;
        let mut gap = ds as f64;
        let mut pos = n.start * spb + ds as f64;
        let mut length: i64 = if l0 <= ds { l0 } else { -1 };
        if (n.end - n.start) * spb > ds as f64 {
            dry.end = n.start + ds as f64 / spb; // (still held at the first echo: it ends there)
        }
        out.push(dry);
        let mut r = reps - 1;
        loop {
            let echo_no = reps - r;
            v = (v * factor).clamp(0.0, 1.0);
            k = (k + pitch).clamp(0, 127);
            let q = if ping_pong && echo_no % 2 == 0 { -pn } else { pn };
            let mut next_gap = if r > 0 { drift.powi(echo_no + 1) * ds as f64 } else { 0.0 };
            if r > 0 && rho > 0.0 {
                next_gap = (next_gap * (1.0 + rho * (2.0 * rng.uniform() - 1.0))).max(0.0);
            }
            if length == -1 {
                length = gap as i64;
            }
            let mut ln = (length as f64 * length_drift + 0.5) as i64;
            ln = ln.clamp(0, gap as i64);
            if r > 0 {
                ln = ln.clamp(0, (next_gap as i64 - 1).max(0));
            }
            out.push(TimedNote {
                start: pos / spb,
                end: (pos + ln as f64) / spb,
                key: k,
                velocity: v as f32,
                pan: ((q + 1.0) * 0.5).clamp(0.0, 1.0) as f32,
            });
            length = ln;
            if !(r > 0 && v > 0.007874016 && ln >= tick) {
                break;
            }
            pn = (pan_drift + pn).clamp(-1.0, 1.0);
            pos += next_gap as i64 as f64;
            gap = next_gap;
            r -= 1;
        }
    }
    out.sort_by(|x, y| x.start.partial_cmp(&y.start).unwrap_or(std::cmp::Ordering::Equal));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scale_params(root: i32, index: i32, snap: bool, mask: u16) -> Vec<f32> {
        let mut p = vec![1.0f32, root as f32 / 11.0, index as f32 / 33.0, if snap { 1.0 } else { 0.0 }];
        for i in 0..12 {
            p.push(if (mask >> i) & 1 != 0 { 1.0 } else { 0.0 });
        }
        p
    }

    // FlmImport190bsTests.inc flm190bs_note_effects_laws
    #[test]
    fn transpose_law() {
        assert_eq!(transpose_shift(&[1.0, 0.5, 0.5]), 0);
        assert_eq!(transpose_shift(&[1.0, 0.625, 0.5]), 12);
        assert_eq!(transpose_shift(&[1.0, 0.375, 0.75]), -6);
        assert_eq!(transpose_shift(&[1.0, 0.0, 0.0]), -60);
        assert_eq!(transpose_shift(&[0.0, 1.0, 1.0]), 0);
    }

    #[test]
    fn scale_law() {
        assert_eq!(SCALE_COUNT, 33);
        assert_eq!(scale_info(1).name, "Major");
        assert_eq!(scale_info(1).mask, 0x0AB5);
        assert_eq!(scale_info(10).direction, -1);
        let major = scale_setting(&scale_params(0, 1, true, 0x0AB5));
        assert!(major.enabled && major.snap && major.mask == 0x0AB5 && major.direction == 1);
        assert_eq!(scale_key(&major, 60), 60);
        assert_eq!(scale_key(&major, 61), 62);
        assert_eq!(scale_key(&major, 66), 67);
        assert_eq!(scale_key(&major, 70), 71);
        let minor_a = scale_setting(&scale_params(9, 10, true, 0x0AB5));
        assert_eq!(minor_a.direction, -1);
        assert_eq!(scale_key(&minor_a, 61), 60);
        assert_eq!(scale_key(&minor_a, 66), 65);
        let custom = scale_setting(&scale_params(0, 33, true, 0x0081));
        assert_eq!(custom.direction, 0);
        assert_eq!(scale_key(&custom, 62), 60);
        assert_eq!(scale_key(&custom, 63), 60);
        assert_eq!(scale_key(&custom, 64), 67);
        assert_eq!(scale_key(&custom, 65), 67);
        assert_eq!(scale_key(&custom, 69), 67);
        assert_eq!(scale_key(&custom, 70), 72);
        assert_eq!(scale_key(&scale_setting(&scale_params(0, 33, true, 0)), 61), 61);
    }

    #[test]
    fn chain_law() {
        let mut chain = Chain::default();
        assert!(chain.add(TRANSPOSE, &[1.0, 0.5, 13.0 / 24.0]));
        assert!(chain.add(SCALE, &scale_params(0, 1, true, 0x0AB5)));
        assert!(!chain.add(ARPEGGIATOR, &[1.0]));
        assert!(!chain.add(NOTE_ECHO, &[1.0]));
        assert!(!chain.add(7, &[]));
        let mut n = Note { key: 60, velocity: 0.5, pan: 0.5 };
        assert!(chain.apply(&mut n) && n.key == 62 && n.velocity == 0.5 && n.pan == 0.5);
        let mut filter = Chain::default();
        filter.add(SCALE, &scale_params(0, 1, false, 0x0AB5));
        let mut in_note = Note { key: 64, velocity: 0.5, pan: 0.5 };
        let mut out_note = Note { key: 61, velocity: 0.5, pan: 0.5 };
        assert!(filter.filters() && filter.apply(&mut in_note) && in_note.key == 64 && !filter.apply(&mut out_note));
        let mut high = Chain::default();
        high.add(TRANSPOSE, &[1.0, 1.0, 1.0]);
        let mut top = Note { key: 100, velocity: 0.5, pan: 0.5 };
        assert!(high.apply(&mut top) && top.key == 127);
    }

    #[test]
    fn randomizer_law() {
        let mut idle = Chain::default();
        idle.add(RANDOMIZER, &[1.0, 0.0, 0.0, 0.0, 1.0]);
        idle.add(RANDOMIZER, &[0.0, 1.0, 1.0, 1.0, 0.0]);
        assert!(idle.empty() && !idle.random());
        let mut closed = Chain::default();
        closed.add(RANDOMIZER, &[1.0, 0.0, 0.0, 0.0, 0.0]);
        let mut any = Note { key: 60, velocity: 0.5, pan: 0.5 };
        assert!(closed.random() && !closed.apply(&mut any));
        let draw = || {
            let mut c = Chain::default();
            c.add(RANDOMIZER, &[1.0, 3.0 / 24.0, 0.2, 0.4, 0.5]);
            let mut notes = Vec::new();
            let mut played = 0;
            for _ in 0..400 {
                let mut m = Note { key: 60, velocity: 0.5, pan: 0.5 };
                if c.apply(&mut m) {
                    played += 1;
                    notes.push(m);
                }
            }
            (played, notes)
        };
        let (played, notes) = draw();
        assert!(played > 150 && played < 250, "played={played}");
        let mut inside = true;
        let mut moved = false;
        for m in &notes {
            inside = inside && m.key >= 57 && m.key <= 63 && m.velocity >= 0.3 - 1e-6 && m.velocity <= 0.7 + 1e-6 && m.pan >= 0.3 - 1e-6 && m.pan <= 0.7 + 1e-6;
            moved = moved || m.key != 60;
        }
        assert!(inside && moved);
        let (played2, notes2) = draw();
        assert_eq!(played2, played);
        assert_eq!(notes2.last().unwrap().key, notes.last().unwrap().key);
    }

    fn arp_params(mode: i32) -> Vec<f32> {
        // FlmImport190deTests.inc: the defaults with Arp 1 in a mode
        let mut p = vec![0.0f32; 33];
        p[0] = 1.0;
        p[1] = 2.0 / 7.0;
        p[2] = 4.0 / 19.0;
        p[3] = 1.0;
        p[7] = 0.5;
        p[8] = 0.5;
        for base in [9usize, 20] {
            p[base] = 0.4444444;
            p[base + 3] = 0.5;
            p[base + 4] = 0.5;
            p[base + 6] = 0.5;
        }
        p[31] = 6.0 / 14.0;
        p[32] = 6.0 / 14.0;
        p[10] = mode as f32 / 23.0;
        p[19] = 1.0;
        p
    }

    // FlmImport190deTests.inc flm190de_arpeggiator_and_note_echo
    #[test]
    fn arpeggiator_law() {
        let chord: Vec<TimedNote> = [60, 64, 67].iter().map(|&k| TimedNote { start: 0.0, end: 4.0, key: k, velocity: 0.8, pan: 0.5 }).collect();
        let mut random = true;
        let up = arpeggiate(&arp_params(2), &chord, 120.0, 4, &mut random);
        assert!(!random && up.len() == 8, "len={}", up.len());
        let up_keys = [60, 64, 67];
        for (i, x) in up.iter().enumerate() {
            assert!((x.start - 0.5 * i as f64).abs() < 1e-9 && (x.end - x.start - 0.25).abs() < 1e-6 && x.key == up_keys[i % 3] && (x.velocity - 0.8).abs() < 1e-6, "{x:?}");
        }
        let mut dance = arp_params(9);
        dance[14] = 2.0 / 21.0;
        dance[15] = 1.0;
        let d = arpeggiate(&dance, &chord, 120.0, 4, &mut random);
        assert_eq!(d.len(), 5);
        let at = [0.5, 1.0, 2.0, 2.5, 3.5];
        let key = [60, 64, 60, 67, 60];
        for (i, x) in d.iter().enumerate() {
            assert!((x.start - at[i]).abs() < 1e-9 && x.key == key[i], "{x:?}");
        }
        let late = [TimedNote { start: 0.3, end: 1.2, key: 60, velocity: 1.0, pan: 0.5 }];
        let l = arpeggiate(&arp_params(2), &late, 120.0, 4, &mut random);
        assert_eq!(l.len(), 2);
        assert!((l[0].start - 0.5).abs() < 1e-9 && (l[1].start - 1.0).abs() < 1e-9 && (l[1].end - 1.2).abs() < 1e-9);
    }

    #[test]
    fn note_echo_law() {
        let mut e = vec![0.5f32; 16];
        e[0] = 1.0;
        e[1] = 0.125;
        e[2] = 0.24253564;
        e[3] = 0.16568;
        e[4] = 1.0;
        e[7] = 0.25;
        e[8] = 19.0 / 24.0;
        e[9] = 0.75;
        e[10] = 0.25;
        e[11] = 0.0;
        e[13] = 0.75;
        e[14] = 1.0;
        e[15] = 0.0;
        let mut random = true;
        let echoes = echo(&e, &[TimedNote { start: 0.0, end: 0.125, key: 60, velocity: 0.8, pan: 0.5 }], 120.0, &mut random);
        assert!(!random && echoes.len() == 5, "len={}", echoes.len());
        let start = [0.25, 0.58058, 0.96079, 1.39804];
        let end = [0.34375, 0.65092, 1.01354, 1.43762];
        let key = [67, 74, 81, 88];
        let vel = [0.44f32, 0.242, 0.1331, 0.0732];
        let pan = [0.5f32, 0.375, 0.75, 0.125];
        assert!(echoes[0].key == 60 && echoes[0].end == 0.125);
        for i in 0..4 {
            let x = &echoes[i + 1];
            assert!((x.start - start[i]).abs() < 2e-4 && (x.end - end[i]).abs() < 2e-4 && x.key == key[i] && (x.velocity - vel[i]).abs() < 2e-4 && (x.pan - pan[i]).abs() < 1e-6, "{x:?}");
        }
        let mut plain = vec![0.5f32; 16];
        plain[0] = 1.0;
        plain[1] = 0.25;
        plain[2] = 0.24253564;
        plain[3] = 0.24253564;
        plain[4] = 1.0;
        plain[11] = 0.0;
        plain[14] = 0.0;
        plain[15] = 0.0;
        let held = echo(&plain, &[TimedNote { start: 0.0, end: 1.0, key: 60, velocity: 0.8, pan: 0.5 }], 120.0, &mut random);
        assert_eq!(held.len(), 9);
        assert!((held[0].end - 0.5).abs() < 1e-9 && (held[8].start - 4.0).abs() < 1e-3);
    }

    #[test]
    fn mt19937_core_vector() {
        // Standard reference: mt19937 seeded 5489 yields 3499211612 first (the C++ default seed check).
        let mut rng = Mt19937::new(5489);
        assert_eq!(rng.next_u32(), 3499211612);
    }

    #[test]
    fn random_arp_modes_are_deterministic_and_in_set() {
        // Random-mode draw sequences are not pinned against FLM (it draws anew each playback); only the
        // port's own determinism and the held-key set are laws here.
        let chord: Vec<TimedNote> = [60, 64, 67].iter().map(|&k| TimedNote { start: 0.0, end: 4.0, key: k, velocity: 0.8, pan: 0.5 }).collect();
        for mode in [20, 21, 22, 23] {
            let mut r1 = false;
            let a = arpeggiate(&arp_params(mode), &chord, 120.0, 4, &mut r1);
            let mut r2 = false;
            let b = arpeggiate(&arp_params(mode), &chord, 120.0, 4, &mut r2);
            assert_eq!(a, b, "mode {mode}");
            assert!(a.iter().all(|n| [60, 64, 67].contains(&n.key)), "mode {mode}: {a:?}");
        }
    }

    #[test]
    fn time_effect_active_law() {
        assert!(!time_effect_active(ARPEGGIATOR, &[]));
        assert!(!time_effect_active(ARPEGGIATOR, &[0.0, 1.0]));
        assert!(time_effect_active(ARPEGGIATOR, &[1.0]));
        assert!(!time_effect_active(NOTE_ECHO, &[1.0, 0.0]));
        assert!(time_effect_active(NOTE_ECHO, &[1.0, 0.25]));
        assert!(!time_effect_active(TRANSPOSE, &[1.0, 0.5]));
    }
}
