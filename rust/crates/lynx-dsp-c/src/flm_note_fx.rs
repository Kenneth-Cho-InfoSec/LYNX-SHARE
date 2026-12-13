//! Port of `src/core/FlmNoteFx.{h,cpp}`: FL Studio Mobile's note effects (Transpose, Scale,
//! Randomizer, Note Echo, Arpeggiator) as FLM plays them.
//!
//! Clean-room: the laws were worked out from FLM's FL plugin and are restated in LYNX's own words.
//! The arpeggiator's random modes and the echo's delay randomness draw from `std::mt19937` seeded
//! with `0x190DE`; this port implements the same generator and the libstdc++ distribution
//! algorithms (Lemire's downscaling for integers, `generate_canonical` for doubles, the paired
//! `std::shuffle`), so the draws match a GCC build bit for bit. FLM's own draws change at every
//! playback anyway.

use std::collections::BTreeMap;

pub const NOTE_ECHO: u32 = 47;
pub const TRANSPOSE: u32 = 48;
pub const RANDOMIZER: u32 = 49;
pub const SCALE: u32 = 50;
pub const ARPEGGIATOR: u32 = 51;

// ------------------------------------------------------------------------------------------------ the RNG
// std::mt19937 (the standard 32-bit Mersenne Twister) and the libstdc++ distributions FlmNoteFx.cpp uses.
struct Mt19937 {
    mt: [u32; 624],
    index: usize,
}

impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut mt = [0u32; 624];
        mt[0] = seed;
        for i in 1..624 {
            mt[i] = 1812433253u32.wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30)).wrapping_add(i as u32);
        }
        Self { mt, index: 624 }
    }

    fn twist(&mut self) {
        for i in 0..624 {
            let y = (self.mt[i] & 0x8000_0000) | (self.mt[(i + 1) % 624] & 0x7fff_ffff);
            self.mt[i] = self.mt[(i + 397) % 624] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_b0df } else { 0 };
        }
        self.index = 0;
    }

    fn next(&mut self) -> u32 {
        if self.index >= 624 {
            self.twist();
        }
        let mut y = self.mt[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 2636928640;
        y ^= (y << 15) & 4022730752;
        y ^= y >> 18;
        y
    }

    /// std::uniform_int_distribution<int>(a, b) on libstdc++ (Lemire's nearly divisionless method)
    fn uniform_int(&mut self, a: i32, b: i32) -> i32 {
        let range = (b - a + 1) as u32;
        let mut product = self.next() as u64 * range as u64;
        let mut low = product as u32;
        if low < range {
            let threshold = range.wrapping_neg() % range;
            while low < threshold {
                product = self.next() as u64 * range as u64;
                low = product as u32;
            }
        }
        (product >> 32) as i32 + a
    }

    /// std::uniform_real_distribution<double>(0, 1) on libstdc++
    fn uniform_real(&mut self) -> f64 {
        let mut sum = 0.0f64;
        let mut tmp = 1.0f64;
        for _ in 0..2 {
            sum += self.next() as f64 * tmp;
            tmp *= 4294967296.0;
        }
        let ret = sum / tmp;
        if ret >= 1.0 {
            f64::from_bits(1.0f64.to_bits() - 1)
        } else {
            ret
        }
    }

    /// std::shuffle of a small index vector on libstdc++ (the paired swap path; n² below 2³²)
    fn shuffle<T>(&mut self, v: &mut [T]) {
        let n = v.len();
        if n == 0 {
            return;
        }
        let mut i = 1usize;
        if n % 2 == 0 {
            let j = self.uniform_int(0, 1) as usize;
            v.swap(i, j);
            i += 1;
        }
        while i < n {
            let swap_range = (i + 1) as i32;
            let x = self.uniform_int(0, swap_range * (swap_range + 1) - 1);
            let p1 = (x / (swap_range + 1)) as usize;
            let p2 = (x % (swap_range + 1)) as usize;
            v.swap(i, p1);
            i += 1;
            v.swap(i, p2);
            i += 1;
        }
    }
}

// ------------------------------------------------------------------------------------------------ scales
#[derive(Clone, Copy)]
pub struct ScaleInfo {
    pub name: &'static str,
    pub mask: u16, // bit i = the interval of i semitones above the root
    pub direction: i32, // +1 looks upwards first, −1 downwards first, 0 = no preference
}

const fn mask_of(intervals: &[i32]) -> u16 {
    let mut m = 0u16;
    let mut i = 0;
    while i < intervals.len() {
        m |= 1u16 << intervals[i];
        i += 1;
    }
    m
}

pub const SCALE_COUNT: usize = 33;

pub static SCALES: [ScaleInfo; SCALE_COUNT] = [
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
            m |= 1u16 << ((i + root).rem_euclid(12));
        }
    }
    m
}

fn at(p: &[f32], i: usize, fallback: f32) -> f32 {
    if i < p.len() {
        p[i]
    } else {
        fallback
    }
}

fn enabled(p: &[f32]) -> bool {
    at(p, 0, 1.0) >= 0.5
}

fn in_mask(mask: u16, key: i32) -> bool {
    (0..=127).contains(&key) && ((mask >> (key.rem_euclid(12))) & 1) != 0
}

pub fn scale_info(index: i32) -> &'static ScaleInfo {
    &SCALES[index.clamp(0, SCALE_COUNT as i32 - 1) as usize]
}

/// Transpose's shift in semitones (0 when switched off)
pub fn transpose_shift(params: &[f32]) -> i32 {
    if !enabled(params) {
        return 0;
    }
    let octave = (8.0 * at(params, 1, 0.5) as f64 - 4.0).clamp(-4.0, 4.0).round() as i32;
    let semitone = (24.0 * at(params, 2, 0.5) as f64 - 12.0).clamp(-12.0, 12.0).round() as i32;
    semitone + 12 * octave
}

#[derive(Clone, Copy)]
pub struct ScaleSetting {
    pub enabled: bool,
    pub snap: bool,
    pub mask: u16,
    pub direction: i32,
}

impl Default for ScaleSetting {
    fn default() -> Self {
        Self { enabled: false, snap: false, mask: 0x0FFF, direction: 0 }
    }
}

pub fn scale_setting(params: &[f32]) -> ScaleSetting {
    let mut s = ScaleSetting { enabled: enabled(params), ..Default::default() };
    s.snap = at(params, 3, 0.0) > 0.5;
    let root = (11.0 * at(params, 1, 0.0) as f64).round().clamp(0.0, 11.0) as i32;
    let index = (33.0 * at(params, 2, 0.0) as f64).round().clamp(0.0, SCALE_COUNT as f64) as i32;
    if params.len() >= 16 {
        s.mask = 0;
        for i in 0..12 {
            if params[4 + i] > 0.5 {
                s.mask |= 1u16 << i;
            }
        }
    } else {
        // a file without the switches: the named scale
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

/// The key Scale plays for `key` (the same key when it is in the scale or the set is empty)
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

/// A note as the effects see it: pan 0 = left … 1 = right
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Note {
    pub key: i32,
    pub velocity: f32,
    pub pan: f32,
}

impl Note {
    pub fn new(key: i32, velocity: f32, pan: f32) -> Self {
        Self { key, velocity, pan }
    }
}

#[derive(Clone, Copy, Default)]
struct Step {
    type_: u32,
    shift: i32,
    scale: ScaleSetting,
    range: i32,
    velocity: f32,
    pan: f32,
    gate: f32,
}

/// A rack's note effects, in its module order
pub struct Chain {
    steps: Vec<Step>,
    has_random: bool,
    has_filter: bool,
    state: u32,
}

impl Default for Chain {
    fn default() -> Self {
        Self { steps: Vec::new(), has_random: false, has_filter: false, state: 0x190B5 }
    }
}

impl Chain {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the module when it is a note effect this layer plays; false for anything else
    pub fn add(&mut self, type_: u32, params: &[f32]) -> bool {
        if type_ != TRANSPOSE && type_ != SCALE && type_ != RANDOMIZER {
            return false;
        }
        if !enabled(params) {
            return true; // passes every note through
        }
        let mut s = Step::default();
        s.type_ = type_;
        if type_ == TRANSPOSE {
            s.shift = transpose_shift(params);
            if s.shift == 0 {
                return true;
            }
        } else if type_ == SCALE {
            s.scale = scale_setting(params);
            if (s.scale.mask & 0x0FFF) == 0x0FFF || (s.scale.mask & 0x0FFF) == 0 {
                return true;
            }
            self.has_filter = self.has_filter || !s.scale.snap;
        } else {
            s.range = (24.0 * at(params, 1, 0.0) as f64).round().clamp(0.0, 24.0) as i32;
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

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// A Randomizer that changes something is in the chain: FLM draws anew at every playback
    pub fn random(&self) -> bool {
        self.has_random
    }

    /// Scale without Snap may drop notes
    pub fn filters(&self) -> bool {
        self.has_filter
    }

    /// 0 ≤ x < 1 (a small generator of LYNX's own: the draws repeat from import to import)
    fn uniform(&mut self) -> f64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        (self.state >> 8) as f64 / 16777216.0
    }

    /// Runs the chain over one note-on; false = the note is not played
    pub fn apply(&mut self, note: &mut Note) -> bool {
        for i in 0..self.steps.len() {
            let s = self.steps[i];
            if s.type_ == TRANSPOSE {
                note.key = (note.key + s.shift).clamp(0, 127);
            } else if s.type_ == SCALE {
                let key = scale_key(&s.scale, note.key);
                if key != note.key && !s.scale.snap {
                    return false;
                }
                note.key = key;
            } else {
                if s.gate <= 0.0 || (s.gate < 1.0 && (s.gate as f64) < self.uniform()) {
                    return false;
                }
                if s.range > 0 {
                    note.key = (note.key + (self.uniform() * (2 * s.range + 1) as f64).floor() as i32 - s.range).clamp(0, 127);
                }
                if s.velocity > 0.0 {
                    note.velocity = (note.velocity as f64 + (2.0 * self.uniform() - 1.0) * s.velocity as f64) as f32;
                    note.velocity = note.velocity.clamp(0.0, 1.0);
                }
                if s.pan > 0.0 {
                    note.pan = (((2.0 * note.pan as f64 - 1.0 + (2.0 * self.uniform() - 1.0) * s.pan as f64)
                        .clamp(-1.0, 1.0)
                        + 1.0)
                        * 0.5) as f32;
                }
            }
        }
        true
    }
}

// ----------------------------------------------------------------------------------- arpeggiator and echo

/// A note in song beats; pan 0…1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TimedNote {
    pub start: f64,
    pub end: f64,
    pub key: i32,
    pub velocity: f32,
    pub pan: f32,
}

fn round_away(x: f64) -> i32 {
    (if x >= 0.0 { (x + 0.5).floor() } else { -((-x + 0.5).floor()) }) as i32
}

/// a stored value → one of n steps (round half away from zero)
fn steps(v: f32, n: i32) -> i32 {
    round_away((n - 1) as f64 * (v as f64).clamp(0.0, 1.0)).clamp(0, n - 1)
}

fn cmod(a: i32, b: i32) -> i32 {
    if b == 0 {
        0
    } else {
        a % b
    }
}

const RATE_BEATS: [f64; 8] = [0.25, 1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0, 4.0 / 3.0, 2.0, -1.0];
const RATE_MUL: [f64; 15] = [1.0 / 8.0, 1.0 / 6.0, 1.0 / 4.0, 1.0 / 3.0, 1.0 / 2.0, 2.0 / 3.0, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
const OLD_RATE: [i32; 11] = [0, 2, 4, 6, 8, 9, 10, 11, 12, 13, 14];

#[derive(Clone, Copy, Default)]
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
    let st = if up { &steps_up } else { &steps_down };
    let i0 = if up { 0 } else { n - 1 };
    if first {
        out.push(a[i0 as usize]);
    }
    let mut k = 0usize;
    let mut u = i0 + st[0];
    while u >= 0 && u < n {
        k = (k + 1) % 3;
        out.push(a[u as usize]);
        u += st[k];
    }
    out
}

/// the sequence of a mode over the held keys (arrival order), and each played key's source key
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
            match source.get_mut(&k) {
                None => {
                    source.insert(k, key);
                    expanded.push(k);
                }
                Some(entry) => {
                    if key == k || (*entry != k && key < *entry) {
                        *entry = key;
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
    let mut out = Vec::new();
    let up_down = |mut s: Vec<i32>| {
        if s.len() > 1 {
            let mut i = s.len() as i32 - 2;
            while i >= 1 {
                s.push(s[i as usize]);
                i -= 1;
            }
        }
        s
    };
    match mode {
        1 | 2 => return a,
        3 => return a.iter().rev().copied().collect(),
        4 => return up_down(a),
        5 => {
            let mut rev = a.clone();
            rev.reverse();
            return up_down(rev);
        }
        6 => {
            let h = n / 2;
            let (mut lo, mut hi);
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
            return out;
        }
        7 => {
            let mut i = 0i32;
            let mut j = n - 1;
            while i <= j {
                if i != j {
                    out.push(at(i));
                }
                out.push(at(j));
                i += 1;
                j -= 1;
            }
            return out;
        }
        8 => {
            let mut s = held.to_vec();
            s.sort();
            let m = s.len() as i32;
            let anchor = s[((m + cmod(start, m)) % m) as usize];
            for o in 0..r {
                if anchor + 12 * o < 128 {
                    out.push(anchor + 12 * o);
                }
            }
            return out;
        }
        9 | 10 => {
            if n == 1 {
                return a;
            }
            for i in 1..n {
                out.push(at(0));
                out.push(at(i));
            }
            if mode == 10 {
                let mut i = n - 2;
                while i > 1 {
                    out.push(at(0));
                    out.push(at(i));
                    i -= 1;
                }
            }
            return out;
        }
        11 | 12 => {
            if n == 1 {
                return a;
            }
            let mut i = n - 2;
            while i >= 0 {
                out.push(at(n - 1));
                out.push(at(i));
                i -= 1;
            }
            if mode == 12 {
                for i in 1..n - 2 {
                    out.push(at(n - 1));
                    out.push(at(i));
                }
            }
            return out;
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
                return up_j;
            }
            if mode == 14 {
                return down_j;
            }
            up_j.extend_from_slice(&down_j);
            return up_j;
        }
        16 => {
            let mut s = held.to_vec();
            s.sort();
            let m = s.len() as i32;
            if m == 1 {
                return vec![s[0]];
            }
            let d = if m < 3 { 1 } else { (m - 2) * 3 };
            let iters = if m == 2 { r / gcd(r, 2) } else { (m - 2) * r };
            let mut c = 0i32;
            let mut j = if m > 2 { 2 } else { 1 };
            let octave = |idx: i32, c: &mut i32, out: &mut Vec<i32>| {
                let v = s[idx as usize] + 12 * ((*c / d) % r);
                *c += 1;
                if v < 128 {
                    out.push(v);
                }
            };
            for _ in 0..iters {
                out.push(s[0]);
                octave(1, &mut c, &mut out);
                if j < 2 {
                    out.push(s[0]);
                } else {
                    let i = (j - 1).clamp(1, m - 1);
                    octave(i, &mut c, &mut out);
                }
                octave(j.clamp(1, m - 1), &mut c, &mut out);
                j = if m < 3 { 1 } else if j < m - 1 { j + 1 } else { 2 };
            }
            return out;
        }
        17 => return cascade(&a, true, true),
        18 => return cascade(&a, false, true),
        19 => {
            out = if n > 1 { cascade(&a, true, true) } else { a.clone() };
            if n > 1 {
                let st = [-1, -1, 1];
                let mut k = 0usize;
                let mut u = n - 2;
                while u >= 0 && u < n {
                    k = (k + 1) % 3;
                    out.push(at(u));
                    u += st[k];
                }
            }
            return out;
        }
        _ => return a, // the random modes draw from the sorted set
    }
}

fn gcd(mut a: i32, mut b: i32) -> i32 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a
}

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

impl Default for ArpSettings {
    fn default() -> Self {
        Self {
            base: 0.5,
            ms: 250.0,
            sync: true,
            latch: false,
            enabled: true,
            swing: 0.0,
            swing_rate: 0.5,
            velocity: 0.0,
            gate: 0.5,
            mul: 1.0,
            mode: 0,
            range: 0,
            octave: 0,
            start: 0,
            rhythm: 0,
            rotate: 0,
            repeats: 0,
            retrig: 0,
        }
    }
}

impl ArpSettings {
    fn step(&self, bpm: f64) -> f64 {
        (if self.sync { self.base } else { (self.ms * 0.001 * bpm / 60.0).max(1.0e-6) }) * self.mul
    }
}

fn arp_settings(raw: &[f32], arp: usize, beats_per_bar: i32) -> ArpSettings {
    let mut p = raw.to_vec();
    if p.len() < 32 {
        // a 31-value file: the per-arp rate is at 16 / 27, in 11 old steps
        p.resize(33, 0.0);
        p[31] = OLD_RATE[steps(p[16], 11) as usize] as f32 / 14.0;
        p[32] = OLD_RATE[steps(p[27], 11) as usize] as f32 / 14.0;
    }
    p.resize(33, 0.0);
    let g = |k: usize| p[k];
    let map: [usize; 11] = [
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
    let mut a = ArpSettings { base: 0.5, ..Default::default() };
    let rate = RATE_BEATS[steps(g(1), 8) as usize];
    a.base = if rate < 0.0 { beats_per_bar as f64 } else { rate };
    a.sync = g(3) > 0.5;
    a.ms = 50.0 + 950.0 * g(2) as f64;
    a.swing = (g(4) as f64).clamp(0.0, 1.0);
    a.swing_rate = if steps(g(5), 2) == 0 { 0.5 } else { 0.25 };
    a.latch = g(6) > 0.5;
    a.velocity = (2.0 * g(7 + arp) as f64 - 1.0).clamp(-1.0, 1.0);
    a.gate = (g(map[0]) as f64).clamp(0.0, 1.0) * 0.9 + 0.1;
    a.mode = steps(g(map[1]), 24);
    a.range = steps(g(map[2]), 4);
    a.octave = steps(g(map[3]), 7) - 3;
    a.start = steps(g(map[4]), 17) - 8;
    a.rhythm = steps(g(map[5]), 22);
    let length = if a.rhythm > 0 { RHYTHMS[(a.rhythm - 1) as usize].len() as i32 } else { 0 };
    a.rotate = if length > 1 {
        round_away((length - 1) as f64 * (2.0 * g(map[6]) as f64 - 1.0).clamp(-1.0, 1.0))
    } else {
        0
    };
    a.mul = RATE_MUL[steps(g(map[7]), 15) as usize];
    a.repeats = steps(g(map[8]), 17);
    a.retrig = steps(g(map[9]), 12);
    a.enabled = g(map[10]) > 0.5;
    a
}

struct ArpRunner<'a> {
    a: &'a ArpSettings,
    st: f64,
    period: f64,
    one_sample: f64,
    rhythm_length: usize,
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
    rng: &'a mut Mt19937,
    out: Vec<TimedNote>,
}

impl ArpRunner<'_> {
    fn cut_from(&mut self, t: f64) {
        for o in &mut self.out {
            if o.end > t && o.start < t {
                o.end = t;
            }
        }
    }

    fn pick(&mut self) -> i32 {
        let n = self.seq.len() as i32;
        if n < 2 {
            return if self.seq.is_empty() { -1 } else { self.seq[0] };
        }
        match self.a.mode {
            20 => self.seq[self.rng.uniform_int(0, n - 1) as usize],
            21 => {
                if self.bag.is_empty() || self.bag.len() as i32 > n {
                    self.bag = (0..n as usize).collect();
                    self.rng.shuffle(&mut self.bag);
                    if self.seq[*self.bag.last().unwrap()] == self.last_played {
                        for i in 0..self.bag.len() - 1 {
                            if self.seq[self.bag[i]] != self.last_played {
                                let last = self.bag.len() - 1;
                                self.bag.swap(i, last);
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
                    self.walk_pos = self.rng.uniform_int(0, n - 1);
                    self.walk_dir = if self.rng.uniform_int(0, 1) != 0 { 1 } else { -1 };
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
                let mut r = self.rng.uniform_int(0, total - 1);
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

    fn rebuild(&mut self) {
        self.seq = build_sequence(self.a.mode, &self.held, self.a.range, self.a.start, &mut self.source);
        if self.a.mode == 22 {
            self.rng.shuffle(&mut self.seq);
        }
        self.bag.clear();
    }

    fn emit(&mut self, ts: f64, length: f64, key: i32, src: i32) {
        if key < 0 || key >= 128 || !self.a.enabled {
            return;
        }
        let v = *self.vel.get(&src).unwrap_or(&0.0);
        let velocity = ((1.0 + self.a.velocity) * v as f64).clamp(0.0, 1.0) as f32;
        let pan = *self.pan.get(&src).unwrap_or(&0.0);
        self.out.push(TimedNote { start: ts, end: ts + length, key, velocity, pan });
    }

    fn fire_until(&mut self, until: f64) {
        loop {
            if self.period > 0.0 && !self.held.is_empty() && self.retrig_at < until && (!self.have_next || self.retrig_at <= self.next) {
                let at = self.retrig_at;
                self.cut_from(at);
                self.idx = 0;
                self.cycles = 0;
                self.done = false;
                self.next = at;
                self.anchor = at;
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
                let rl = self.rhythm_length as i64;
                let r = ((((k % rl) - self.a.rotate as i64) % rl + rl) % rl) as usize;
                play = RHYTHMS[(self.a.rhythm - 1) as usize].as_bytes()[r] == b'1';
            }
            if play {
                let mut ts = t;
                let off = if self.a.swing > 0.0 { (self.a.swing * 0.5 * self.a.swing_rate).min(self.st * 0.5) } else { 0.0 };
                if off > 0.0 {
                    let mut ph = t % (2.0 * self.a.swing_rate);
                    if ph < 0.0 {
                        ph += 2.0 * self.a.swing_rate;
                    }
                    if ph >= self.a.swing_rate {
                        ts = t + off * (1.0 - (ph - self.a.swing_rate) / self.a.swing_rate).clamp(0.0, 1.0);
                    }
                }
                let mut length = self.a.gate * self.st;
                if self.a.gate >= 0.999999 && self.one_sample < length {
                    length -= self.one_sample;
                }
                let mut cycle = self.seq.len() as i32;
                if self.a.mode == 1 {
                    cycle = self.a.range + 1;
                    let mut sorted = self.held.clone();
                    sorted.sort();
                    for k in sorted {
                        let key = k + 12 * ((cycle + self.idx % cycle) % cycle) + 12 * self.a.octave;
                        self.emit(ts, length, key, k);
                    }
                } else if !self.seq.is_empty() {
                    let l = self.seq.len() as i32;
                    let key = if self.a.mode >= 20 {
                        self.pick()
                    } else {
                        let i = if self.a.mode == 8 { self.idx % l } else { (l + cmod(self.a.start + self.idx, l)) % l };
                        self.seq[i as usize]
                    };
                    let src = if self.source.contains_key(&key) { self.source[&key] } else { key };
                    self.last_played = key;
                    let src = if self.vel.contains_key(&src) { src } else { *self.held.first().unwrap() };
                    self.emit(ts, length, key + 12 * self.a.octave, src);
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

fn run_arp(a: &ArpSettings, input: &[TimedNote], bpm: f64, beats_per_bar: i32, rng: &mut Mt19937) -> Vec<TimedNote> {
    let st = a.step(bpm);
    if input.is_empty() {
        return Vec::new();
    }
    #[derive(Clone, Copy)]
    struct Ev {
        t: f64,
        on: bool,
        key: i32,
        velocity: f32,
        pan: f32,
    }
    let mut evs = Vec::with_capacity(input.len() * 2);
    for n in input {
        evs.push(Ev { t: n.end, on: false, key: n.key, velocity: n.velocity, pan: n.pan });
        evs.push(Ev { t: n.start, on: true, key: n.key, velocity: n.velocity, pan: n.pan });
    }
    // note-offs before note-ons at the same time
    evs.sort_by(|x, y| {
        if x.t < y.t || (x.t == y.t && !x.on && y.on) {
            std::cmp::Ordering::Less
        } else if y.t < x.t || (y.t == x.t && !y.on && x.on) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    let rt = RETRIGS[a.retrig as usize];
    let period = if a.retrig >= 2 { (rt.beats + rt.bars as f64 * beats_per_bar as f64).max(st) } else { 0.0 };
    let one_sample = bpm / 60.0 / 44100.0;
    let rhythm_length = if a.rhythm > 0 { RHYTHMS[(a.rhythm - 1) as usize].len() } else { 0 };
    let mut end = 0.0f64;
    for e in &evs {
        end = end.max(e.t);
    }
    end += 8.0;
    let mut runner = ArpRunner {
        a,
        st,
        period,
        one_sample,
        rhythm_length,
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
        rng,
        out: Vec::new(),
    };
    for e in evs {
        runner.fire_until(e.t);
        if e.on {
            let was_empty = runner.held.is_empty();
            if !runner.held.contains(&e.key) {
                runner.held.push(e.key);
            }
            runner.vel.insert(e.key, e.velocity);
            runner.pan.insert(e.key, e.pan);
            if was_empty {
                runner.next = (e.t / st - 1e-12).ceil() * st;
                runner.idx = 0;
                runner.cycles = 0;
                runner.done = false;
                runner.anchor = runner.next;
                runner.have_next = true;
                runner.walk_pos = -1;
                if period > 0.0 {
                    runner.retrig_at = (e.t / period - 1e-12).ceil() * period;
                }
            } else if rt.notes {
                runner.idx = 0;
                runner.cycles = 0;
                runner.done = false;
                runner.anchor = runner.next;
            }
            runner.rebuild();
        } else {
            if !a.latch {
                if let Some(pos) = runner.held.iter().position(|k| *k == e.key) {
                    runner.held.remove(pos);
                }
            }
            if runner.held.is_empty() {
                runner.cut_from(e.t); // the sounding arp notes end at the release
                runner.have_next = false;
            } else {
                runner.rebuild();
                if runner.idx >= runner.held.len() as i32 {
                    runner.idx = (runner.held.len() as i32 - 1).max(0);
                }
            }
        }
    }
    runner.fire_until(end);
    runner.out
}

/// The Arpeggiator (type 51): both arps over the notes the rack receives; `random` = a random mode was used.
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
        let notes = run_arp(&a, input, bpm, beats_per_bar.max(1), &mut rng);
        out.extend(notes);
    }
    out.sort_by(|x, y| if x.start < y.start { std::cmp::Ordering::Less } else if x.start > y.start { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Equal });
    out
}

/// Note Echo (type 47): the dry notes (a dry note still held at its first echo ends there) and their echoes.
pub fn echo(params: &[f32], input: &[TimedNote], bpm: f64, random: &mut bool) -> Vec<TimedNote> {
    let mut p = params.to_vec();
    const DEFAULTS_ECHO: [f32; 16] = [
        1.0, 0.25, 0.24253564, 0.24253564, 1.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.0, 0.5, 0.5, 0.0, 0.0,
    ];
    let mut k = p.len();
    while k < 16 {
        p.push(DEFAULTS_ECHO[k]);
        k += 1;
    }
    let g = |k: usize| (p[k].clamp(0.0, 1.0)) as f64;
    let reps = round_away(32.0 * g(1));
    let sync = g(4) > 0.5;
    let x = 0.03125 + 7.96875 * g(if sync { 3 } else { 2 }).powf(2.0);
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
    // times in samples at 44.1 kHz, as FLM counts them, then back to beats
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
        let mut v = (n.velocity as f64 + vel_offset).clamp(0.0, 1.0);
        let mut pn = (pan_offset + (2.0 * n.pan as f64 - 1.0).clamp(-1.0, 1.0)).clamp(-1.0, 1.0);
        let l0 = ((n.end - n.start) * spb).round() as i64;
        let mut gap = ds as f64;
        let mut pos = n.start * spb + ds as f64;
        let mut length: i64 = if l0 <= ds { l0 } else { -1 };
        if (n.end - n.start) * spb > ds as f64 {
            dry.end = n.start + ds as f64 / spb; // still held at the first echo: it ends there
        }
        out.push(dry);
        let mut r = reps - 1;
        loop {
            let echo_no = reps - r;
            v = (v * factor).clamp(0.0, 1.0);
            k = (k + pitch).clamp(0, 127);
            let q = if ping_pong && echo_no % 2 == 0 { -pn } else { pn };
            let mut next_gap = if r > 0 { drift.powf((echo_no + 1) as f64) * ds as f64 } else { 0.0 };
            if r > 0 && rho > 0.0 {
                next_gap = (next_gap * (1.0 + rho * (2.0 * rng.uniform_real() - 1.0))).max(0.0);
            }
            if length == -1 {
                length = gap as i64;
            }
            let mut ln = (length as f64 * length_drift + 0.5) as i64;
            ln = ln.max(0).min(gap as i64);
            if r > 0 {
                ln = ln.max(0).min((next_gap as i64 - 1).max(0));
            }
            out.push(TimedNote {
                start: pos / spb,
                end: (pos + ln as f64) / spb,
                key: k,
                velocity: v as f32,
                pan: (((q + 1.0) * 0.5).clamp(0.0, 1.0)) as f32,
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
    out.sort_by(|a, b| if a.start < b.start { std::cmp::Ordering::Less } else if a.start > b.start { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Equal });
    out
}

/// The module does something to the notes: Note Echo with repetitions, an Arpeggiator (a module switched
/// off passes them; an Arpeggiator with both arps off is silent)
pub fn time_effect_active(type_: u32, p: &[f32]) -> bool {
    if p.is_empty() || p[0] < 0.5 {
        return false; // switched off: the notes pass
    }
    if type_ == NOTE_ECHO {
        return p.len() > 1 && round_away(32.0 * p[1] as f64) > 0;
    }
    type_ == ARPEGGIATOR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mt19937_and_libstdcxx_distributions_match_the_cpp() {
        let mut g = Mt19937::new(0x190DE);
        let raw: Vec<u32> = (0..8).map(|_| g.next()).collect();
        assert_eq!(raw, [3601956801, 1092853366, 333328330, 4099556753, 1823069050, 2167588048, 978374866, 4110867285]);
        let mut g = Mt19937::new(0x190DE);
        let mut got = Vec::new();
        for n in [2, 3, 5, 7, 24] {
            for _ in 0..5 {
                got.push(g.uniform_int(0, n - 1));
            }
        }
        assert_eq!(got, [1, 0, 0, 1, 0, 1, 0, 2, 0, 1, 1, 1, 2, 0, 3, 2, 5, 1, 1, 5, 7, 12, 13, 22, 14]);
        let mut g = Mt19937::new(0x190DE);
        let mut v: Vec<usize> = (0..8).collect();
        g.shuffle(&mut v);
        assert_eq!(v, [4, 1, 5, 3, 2, 7, 6, 0]);
        let mut g = Mt19937::new(0x190DE);
        let reals: Vec<f64> = (0..5).map(|_| g.uniform_real()).collect();
        let want: [f64; 5] = [0.25444975282034044, 0.9545024375146276, 0.50468092049110358, 0.95713587599522332, 0.6438761542280953];
        for (a, b) in reals.iter().zip(want) {
            assert_eq!(a.to_bits(), b.to_bits());
        }
    }

    #[test]
    fn transpose_and_scale() {
        let mut p = [0.0f32; 16];
        p[0] = 1.0;
        p[1] = 0.5; // octave 0
        p[2] = 0.5; // semitone 0
        assert_eq!(transpose_shift(&p), 0);
        p[1] = 1.0; // +4 octaves
        p[2] = 1.0; // +12 semitones
        assert_eq!(transpose_shift(&p), 60);
        p[0] = 0.0;
        assert_eq!(transpose_shift(&p), 0);

        // Major at root C, switches on for C D E F G A B
        let mut s = [0.0f32; 16];
        s[0] = 1.0;
        s[2] = 1.0 / 33.0;
        s[3] = 1.0;
        for i in [0usize, 2, 4, 5, 7, 9, 11] {
            s[4 + i] = 1.0;
        }
        let set = scale_setting(&s);
        assert_eq!(set.mask, 0x0AB5);
        assert_eq!(set.direction, 1);
        assert_eq!(scale_key(&set, 1), 2); // C# up to D
        assert_eq!(scale_key(&set, 11), 11); // B is in
        let mut no_snap = set;
        no_snap.snap = false;
        assert_eq!(scale_key(&no_snap, 1), 2);
    }

    #[test]
    fn chain_applies_and_filters() {
        let mut chain = Chain::new();
        let mut p = [0.0f32; 16];
        p[0] = 1.0;
        p[1] = 0.5;
        p[2] = 0.5;
        assert!(chain.add(TRANSPOSE, &p));
        assert!(chain.is_empty()); // a zero shift is not a step
        p[1] = 1.0;
        assert!(chain.add(TRANSPOSE, &p));
        let mut n = Note::new(60, 0.8, 0.5);
        assert!(chain.apply(&mut n));
        assert_eq!(n.key, 108); // 4 octaves up
        assert!(!chain.add(NOTE_ECHO, &p)); // a timed effect is the caller's
    }

    #[test]
    fn echo_repeats_and_random() {
        let mut p = [0.0f32; 16];
        p[0] = 1.0;
        p[1] = 0.25; // 8 repeats
        p[4] = 1.0; // sync
        p[2] = 0.5;
        for i in [5usize, 6, 7, 8, 9, 10, 12, 13] {
            p[i] = 0.5; // no pitch / velocity / pan offsets
        }
        let input = [TimedNote { start: 0.0, end: 1.0, key: 60, velocity: 0.8, pan: 0.5 }];
        let mut random = false;
        let out = echo(&p, &input, 120.0, &mut random);
        assert!(!random);
        assert!(out.len() > 2);
        assert_eq!((out[0].start, out[0].key), (input[0].start, input[0].key)); // the dry note (its end may be cut)
        assert!(out[1].start > 0.0 && out[1].key == 60);
        p[11] = 1.0; // delay randomness
        let mut random = false;
        let a = echo(&p, &input, 120.0, &mut random);
        assert!(random);
        let b = echo(&p, &input, 120.0, &mut random);
        assert_eq!(a, b); // LYNX's own seed: the draws repeat
    }

    #[test]
    fn arp_plays_and_is_deterministic() {
        let mut p = [0.0f32; 33];
        p[0] = 1.0; // enabled
        p[1] = 3.0 / 8.0; // rate step 3: 2/3 beat
        p[3] = 1.0; // sync
        p[10] = 0.5; // mode ~ step 11 (up-down); no randomness
        p[20] = 0.5;
        p[19] = 1.0; // arp 0 on
        p[30] = 0.0;
        let input = [
            TimedNote { start: 0.0, end: 2.0, key: 60, velocity: 0.8, pan: 0.5 },
            TimedNote { start: 0.0, end: 2.0, key: 64, velocity: 0.7, pan: 0.4 },
        ];
        let mut random = false;
        let a = arpeggiate(&p, &input, 120.0, 4, &mut random);
        assert!(!random);
        assert!(!a.is_empty());
        let b = arpeggiate(&p, &input, 120.0, 4, &mut random);
        assert_eq!(a, b);
        assert!(a.windows(2).all(|w| w[0].start <= w[1].start));
    }

    #[test]
    fn time_effects_active() {
        let mut p = [0.0f32; 2];
        assert!(!time_effect_active(NOTE_ECHO, &p)); // off
        p[0] = 1.0;
        p[1] = 0.5;
        assert!(time_effect_active(NOTE_ECHO, &p));
        p[1] = 0.0;
        assert!(!time_effect_active(NOTE_ECHO, &p));
        assert!(time_effect_active(ARPEGGIATOR, &p));
        assert!(!time_effect_active(TRANSPOSE, &p));
    }
}
