//! FL Studio's Chord progression tool: the strip of chord blocks, the Generate modes (Rework / Start over /
//! Analyze), the options for generation (Main / Bass, Non chord notes), Learn from MIDI input and the chord menu's
//! note changes. Port of `src/core/ChordStrip.h`. Pure logic, no JUCE.

use lynx_core::song::meter::PPQ;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::Note;
use lynx_platform::piano_roll_tools as prtools;

const PPQ_I: i64 = PPQ;

pub fn pc(v: i32) -> i32 {
    ((v % 12) + 12) % 12
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenMode {
    Rework,
    StartOver,
    Analyze,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NonChord {
    ReplaceAll,
    ReplaceClashing,
    Keep,
    Snap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voicing {
    Block,
    Open,
    Octave,
    Stacked,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub chord: prtools::Chord,
    pub length: i64, // ticks (the start is the sum of the blocks before it)
    pub locked: bool,
    pub main: bool,
    pub bass: bool,
    pub inversion: i32,
    pub transpose: i32,
    pub bass_transpose: i32,
    pub fixed_bass: i32,
    pub voicing: Voicing,
    pub colour: i32,
}

impl Default for Block {
    fn default() -> Self {
        Self {
            chord: prtools::Chord { root: 0, intervals: Vec::new(), bass: -1 },
            length: 4 * PPQ_I,
            locked: false,
            main: true,
            bass: true,
            inversion: 0,
            transpose: 0,
            bass_transpose: 0,
            fixed_bass: -1,
            voicing: Voicing::Block,
            colour: -1,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Strip {
    pub tonic: i32,
    pub minor: bool,
    pub blocks: Vec<Block>,
}

impl Strip {
    pub fn start_of(&self, i: usize) -> i64 {
        let mut t = 0;
        for k in 0..i.min(self.blocks.len()) {
            t += self.blocks[k].length;
        }
        t
    }
    pub fn length(&self) -> i64 {
        self.start_of(self.blocks.len())
    }
}

// ---- exact std::mt19937 and libstdc++'s real distributions (the C++ tests are seeded) -------------------------

#[derive(Clone)]
struct Mt19937 {
    mt: [u32; 624],
    mti: usize,
}

impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut mt = [0u32; 624];
        mt[0] = seed;
        for i in 1..624 {
            mt[i] = 1812433253u32
                .wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        Self { mt, mti: 624 }
    }

    fn twist(&mut self) {
        for i in 0..624 {
            let y = (self.mt[i] & 0x8000_0000) | (self.mt[(i + 1) % 624] & 0x7fff_ffff);
            self.mt[i] = self.mt[(i + 397) % 624] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_b0df } else { 0 };
        }
        self.mti = 0;
    }

    fn next(&mut self) -> u32 {
        if self.mti >= 624 {
            self.twist();
        }
        let mut y = self.mt[self.mti];
        self.mti += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    // std::uniform_real_distribution<float>: generate_canonical, one draw / 2^32
    fn uniform_f32(&mut self) -> f32 {
        self.next() as f32 / 4294967296.0
    }

    // std::uniform_real_distribution<double>: generate_canonical, two draws / 2^64
    fn uniform_f64(&mut self) -> f64 {
        let a = self.next() as f64;
        let b = self.next() as f64;
        (a + b * 4294967296.0) / 18446744073709551616.0
    }
}

// ---- the key and its scale ------------------------------------------------------------------------

pub fn key_name(s: &Strip) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!(
        "{} {}",
        NAMES[pc(s.tonic) as usize],
        if s.minor { "Minor Natural (Aeolian)" } else { "Major (Ionian)" }
    )
}

pub fn scale_steps(minor: bool) -> [i32; 7] {
    if minor {
        [0, 2, 3, 5, 7, 8, 10]
    } else {
        [0, 2, 4, 5, 7, 9, 11]
    }
}

pub fn in_key(s: &Strip, key: i32) -> bool {
    scale_steps(s.minor).contains(&pc(key - s.tonic))
}

// ---- names ----------------------------------------------------------------------------------------

/// FL's "Names" switch: `relative` gives Roman numerals in the key, else letter names.
pub fn block_name(s: &Strip, b: &Block, relative: bool) -> String {
    let mut chord = b.chord.clone();
    if b.fixed_bass >= 0 {
        chord.bass = b.fixed_bass;
    }
    if relative {
        prtools::to_numerals(&[chord], s.tonic)
    } else {
        prtools::chord_name(&chord)
    }
}

// ---- the notes of a block ------------------------------------------------------------------------

fn clamp_octave(octave: i32) -> i32 {
    octave.clamp(0, 8)
}

/// The main notes, low to high: inverted, voiced and transposed as the block says.
pub fn main_keys(b: &Block, octave: i32) -> Vec<i32> {
    let base_c = 12 * (clamp_octave(octave) + 1);
    let mut keys: Vec<i32> = b.chord.intervals.iter().map(|iv| base_c + pc(b.chord.root) + iv).collect();
    keys.sort();
    if keys.is_empty() {
        return keys;
    }
    for _ in 0..b.inversion {
        keys[0] += 12;
        keys.sort();
    }
    for _ in 0..(-b.inversion) {
        if let Some(last) = keys.len().checked_sub(1) {
            keys[last] -= 12;
            keys.sort();
        }
    }
    match b.voicing {
        Voicing::Block => {}
        Voicing::Open => {
            let mut i = 1;
            while i < keys.len() {
                keys[i] += 12;
                i += 2;
            }
        }
        Voicing::Octave => {
            let first = keys[0];
            keys.push(first + 12);
        }
        Voicing::Stacked => {
            let n = keys.len();
            for i in 0..n {
                keys.push(keys[i] + 12);
            }
        }
    }
    for k in &mut keys {
        *k += b.transpose;
    }
    keys.sort();
    keys.dedup();
    keys
}

/// The bass note: the fixed bass, else the slash bass, else the root, an octave under the chord's octave.
pub fn bass_key(b: &Block, octave: i32) -> i32 {
    let base_c = 12 * (clamp_octave(octave) + 1);
    let pitch = if b.fixed_bass >= 0 {
        b.fixed_bass
    } else if b.chord.bass >= 0 {
        b.chord.bass
    } else {
        b.chord.root
    };
    base_c - 12 + pc(pitch) + 12 * b.bass_transpose
}

fn centre(keys: &[i32]) -> f64 {
    let mut s = 0.0;
    for v in keys {
        s += *v as f64;
    }
    if keys.is_empty() {
        0.0
    } else {
        s / keys.len() as f64
    }
}

/// The inversion that keeps the block's main notes closest to `previous`.
pub fn smooth_inversion(mut b: Block, octave: i32, previous: &[i32]) -> i32 {
    if previous.is_empty() || b.chord.intervals.len() < 3 {
        return 0;
    }
    let target = centre(previous);
    let n = b.chord.intervals.len() as i32;
    let mut best = 0;
    let mut best_distance = 1.0e9;
    for inv in -n..=n {
        b.inversion = inv;
        let d = (centre(&main_keys(&b, octave)) - target).abs();
        if d < best_distance - 1.0e-9 {
            best_distance = d;
            best = inv;
        }
    }
    best
}

pub fn voice_lead(s: &mut Strip, octave: i32, smooth: bool, locked_too: bool) {
    let mut previous: Vec<i32> = Vec::new();
    for i in 0..s.blocks.len() {
        if !s.blocks[i].locked || locked_too {
            let inv = if smooth {
                smooth_inversion(s.blocks[i].clone(), octave, &previous)
            } else {
                0
            };
            s.blocks[i].inversion = inv;
        }
        previous = main_keys(&s.blocks[i], octave);
    }
}

// ---- the generator --------------------------------------------------------------------------------

const MOVES: [[f32; 7]; 7] = [
    [0.2, 0.6, 0.4, 1.0, 1.0, 0.9, 0.1],
    [0.3, 0.1, 0.2, 0.4, 1.0, 0.3, 0.3],
    [0.3, 0.2, 0.1, 0.7, 0.3, 1.0, 0.1],
    [0.9, 0.5, 0.2, 0.1, 1.0, 0.4, 0.2],
    [1.0, 0.2, 0.3, 0.5, 0.1, 0.8, 0.1],
    [0.4, 0.7, 0.4, 1.0, 0.7, 0.1, 0.1],
    [1.0, 0.1, 0.5, 0.1, 0.2, 0.3, 0.0],
];

fn move_weight(from: i32, to: i32) -> f32 {
    if from < 0 || to < 0 {
        0.5
    } else {
        MOVES[from as usize][to as usize]
    }
}

fn degree_of(s: &Strip, c: &prtools::Chord) -> i32 {
    let steps = scale_steps(s.minor);
    match steps.iter().position(|x| *x == pc(c.root - s.tonic)) {
        Some(d) => d as i32,
        None => -1,
    }
}

fn triad(s: &Strip, degree: i32, seventh: bool, ninth: bool) -> prtools::Chord {
    let steps = scale_steps(s.minor);
    let mut c = prtools::Chord { root: 0, intervals: Vec::new(), bass: -1 };
    c.root = pc(s.tonic + steps[degree as usize]);
    let third = pc(steps[((degree + 2) % 7) as usize] - steps[degree as usize]);
    let fifth = pc(steps[((degree + 4) % 7) as usize] - steps[degree as usize]);
    c.intervals = vec![0, third, fifth];
    if seventh {
        let sev = pc(steps[((degree + 6) % 7) as usize] - steps[degree as usize]);
        c.intervals.push(if sev == 0 { 11 } else { sev });
    }
    if ninth {
        c.intervals.push(14);
    }
    c.intervals.sort();
    c
}

fn pick_degree(
    before: i32,
    after: i32,
    last: bool,
    adventure: f32,
    rng: &mut Mt19937,
    bias: Option<&[f32; 7]>,
    exclude: i32,
) -> i32 {
    let mut weights = [0.0f32; 7];
    let mut total = 0.0f32;
    for d in 0..7i32 {
        if d == exclude {
            weights[d as usize] = 0.0;
            continue;
        }
        let mut w = if before >= 0 {
            move_weight(before, d)
        } else if d == 0 {
            1.0
        } else if d == 5 {
            0.7
        } else {
            0.4
        };
        if after >= 0 {
            w *= 0.4 + move_weight(d, after);
        }
        if last {
            w *= if d == 4 || d == 3 { 2.0 } else { 1.0 };
        }
        w = w * (1.0 - adventure) + adventure * 0.5;
        if d == before {
            w *= 0.15;
        }
        if let Some(bias) = bias {
            w *= bias[d as usize];
        }
        weights[d as usize] = w;
        total += w;
    }
    let mut pick = rng.uniform_f32() * total;
    for d in 0..7 {
        if weights[d] <= 0.0 {
            continue;
        }
        pick -= weights[d];
        if pick <= 0.0 {
            return d as i32;
        }
    }
    for d in (0..7).rev() {
        if weights[d] > 0.0 {
            return d as i32;
        }
    }
    0
}

fn accompany_bias(s: &Strip, notes: &[Note], from: i64, to: i64) -> [f32; 7] {
    let mut bias = [1.0f32; 7];
    let mut w = [0.0f64; 12];
    let mut total = 0.0f64;
    for n in notes {
        let a = from.max(n.start);
        let b = to.min(n.start + n.length.max(1));
        if b > a && !n.muted {
            w[pc(n.key) as usize] += (b - a) as f64;
            total += (b - a) as f64;
        }
    }
    if total <= 0.0 {
        return bias;
    }
    for d in 0..7 {
        let c = triad(s, d, false, false);
        let mut covered = 0.0f64;
        for iv in &c.intervals {
            covered += w[pc(c.root + iv) as usize];
        }
        let f = (covered / total) as f32;
        bias[d as usize] = 0.02 + 30.0 * f * f * f * f * f * f;
    }
    bias
}

/// A new chord for block `i` in the key, taking its neighbours as context.
pub fn regenerate_chord(
    s: &Strip,
    i: usize,
    adventure: f32,
    seed: u32,
    locked_after_only: bool,
    exclude_current: bool,
    notes: Option<&[Note]>,
) -> prtools::Chord {
    let mut rng = Mt19937::new(
        seed.wrapping_mul(2654435761)
            .wrapping_add((i as u32).wrapping_mul(40503))
            .wrapping_add(17),
    );
    let before = if i > 0 { degree_of(s, &s.blocks[i - 1].chord) } else { -1 };
    let after = if i + 1 < s.blocks.len() && (!locked_after_only || s.blocks[i + 1].locked) {
        degree_of(s, &s.blocks[i + 1].chord)
    } else {
        -1
    };
    let mut bias = [1.0f32; 7];
    if let Some(notes) = notes {
        if !notes.is_empty() {
            bias = accompany_bias(s, notes, s.start_of(i), s.start_of(i + 1));
        }
    }
    let current = if exclude_current { degree_of(s, &s.blocks[i].chord) } else { -1 };
    let plain_first = i == 0
        && after < 0
        && current != 0
        && notes.map(|n| n.is_empty()).unwrap_or(true);
    let degree = if plain_first {
        0
    } else {
        pick_degree(
            before,
            after,
            i + 1 == s.blocks.len() && s.blocks.len() > 2,
            adventure,
            &mut rng,
            Some(&bias),
            current,
        )
    };
    let seventh = rng.uniform_f32() < adventure * 0.6;
    let ninth = rng.uniform_f32() < adventure * 0.25;
    triad(s, degree, seventh, ninth)
}

/// FL's chord menu › Show alternatives: up to `count` other chords that fit between the neighbours.
pub fn alternatives(s: &Strip, i: usize, count: usize) -> Vec<prtools::Chord> {
    struct Option_ {
        chord: prtools::Chord,
        weight: f32,
    }
    let mut options: Vec<Option_> = Vec::new();
    let before = if i > 0 { degree_of(s, &s.blocks[i - 1].chord) } else { -1 };
    let after = if i + 1 < s.blocks.len() { degree_of(s, &s.blocks[i + 1].chord) } else { -1 };
    for d in 0..7i32 {
        let w = (if before >= 0 { move_weight(before, d) } else { 0.5 })
            * (if after >= 0 { 0.4 + move_weight(d, after) } else { 1.0 });
        options.push(Option_ { chord: triad(s, d, false, false), weight: w });
        options.push(Option_ { chord: triad(s, d, true, false), weight: w * 0.55 });
        let mut sus = triad(s, d, false, false);
        if sus.intervals.len() >= 2 && (sus.intervals[1] == 3 || sus.intervals[1] == 4) {
            sus.intervals[1] = 5;
            options.push(Option_ { chord: sus, weight: w * 0.35 });
        }
    }
    options.sort_by(|a, b| b.weight.partial_cmp(&a.weight).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<prtools::Chord> = Vec::new();
    for o in options {
        if out.len() >= count {
            break;
        }
        let mut same = o.chord.root == s.blocks[i].chord.root && o.chord.intervals == s.blocks[i].chord.intervals;
        for c in &out {
            same = same || (c.root == o.chord.root && c.intervals == o.chord.intervals);
        }
        if !same {
            out.push(o.chord);
        }
    }
    out
}

// ---- FL's chord analyser --------------------------------------------------------------------------

pub mod analysis {
    use super::*;

    #[derive(Clone, Debug)]
    pub struct Type {
        pub order: [i32; 10],
        pub priority: f64,
        pub triad: Vec<i32>,
    }

    pub fn types() -> [Type; 7] {
        [
            Type { order: [0, 4, 7, 10, 2, 11, 9, 6, 1, 5], priority: 1.00, triad: vec![0, 4, 7] },
            Type { order: [0, 3, 7, 10, 2, 5, 8, 6, 9, -2], priority: 0.99, triad: vec![0, 3, 7] },
            Type { order: [0, 6, 3, 9, 2, 5, 8, -2, -2, -2], priority: 0.70, triad: vec![0, 3, 6] },
            Type { order: [0, 5, 7, -1, 10, 2, 9, -2, -2, -2], priority: 0.60, triad: vec![0, 5, 7] },
            Type { order: [0, 2, 7, -1, 10, 5, 9, -2, -2, -2], priority: 0.59, triad: vec![0, 2, 7] },
            Type { order: [0, 4, 8, -1, 10, 2, 5, -2, -2, -2], priority: 0.50, triad: vec![0, 4, 8] },
            Type { order: [0, 6, 3, 10, 1, 5, 8, -2, -2, -2], priority: 0.48, triad: vec![0, 3, 6, 10] },
        ]
    }

    pub const SLOT_WEIGHTS: [f64; 10] = [1.0, 0.75, 0.75, 0.39, 0.30, 0.25, 0.16, 0.13, 0.11, 0.10];

    #[derive(Clone, Debug)]
    pub struct Settings {
        pub bass_weight_note: f64,
        pub root_match: f64,
        pub slash_weight: f64,
        pub cumulative: f64,
        pub type_priority_depth: f64,
        pub duration_depth: f64,
        pub bass_separation: i32,
        pub naming_separation: i32,
        pub max_bass: i32,
    }

    impl Default for Settings {
        fn default() -> Self {
            Self {
                bass_weight_note: 1.11,
                root_match: 1.14,
                slash_weight: 0.06,
                cumulative: 0.9,
                type_priority_depth: 0.2,
                duration_depth: 0.3,
                bass_separation: 7,
                naming_separation: 12,
                max_bass: 59,
            }
        }
    }

    pub fn single() -> Settings {
        Settings::default()
    }

    pub fn sequence() -> Settings {
        Settings {
            bass_weight_note: 1.14,
            slash_weight: 0.0,
            cumulative: 0.3,
            type_priority_depth: 0.2,
            bass_separation: 12,
            ..Settings::default()
        }
    }

    #[derive(Clone, Debug)]
    pub struct Result {
        pub r#type: i32,
        pub root: i32,
        pub bass: i32,
        pub extras: Vec<i32>,
        pub scores: [f64; 84],
    }

    impl Default for Result {
        fn default() -> Self {
            Self { r#type: -1, root: 0, bass: -1, extras: Vec::new(), scores: [0.0; 84] }
        }
    }

    impl Result {
        /// FL's result as LYNX's chord.
        pub fn chord(&self) -> prtools::Chord {
            let all = types();
            let mut c = prtools::Chord { root: 0, intervals: Vec::new(), bass: -1 };
            c.root = self.root;
            c.intervals = all[self.r#type.max(0) as usize].triad.clone();
            for e in &self.extras {
                if c.intervals.contains(e) {
                    continue;
                }
                let has = |i: i32| c.intervals.contains(&i);
                let mut v = *e;
                if *e == 1 || *e == 2 || *e == 5 {
                    v = *e + 12;
                } else if (*e == 3 && has(4))
                    || (*e == 4 && has(3))
                    || (*e == 6 && has(7))
                    || (*e == 8 && has(7))
                    || (*e == 7 && (has(6) || has(8)))
                {
                    v = *e + 12;
                }
                if !c.intervals.contains(&v) {
                    c.intervals.push(v);
                }
            }
            c.intervals.sort();
            if self.bass >= 0 && pc(self.bass) != self.root {
                c.bass = pc(self.bass);
            }
            c
        }
    }

    /// FL's bass_check: the lowest key (≤ maxBass) and the gap to the next one.
    pub fn bass_check(notes: &[Note], max_bass: i32) -> (i32, i32) {
        let mut low = max_bass + 1;
        let mut second = max_bass + 1;
        for n in notes {
            if n.key <= max_bass && n.key < low {
                second = low;
                low = n.key;
            } else if n.key < second {
                second = n.key;
            }
        }
        (low, second.min(max_bass + 1) - low)
    }

    /// One block: the notes overlapping [from, to) (`to` <= `from`: every note counts fully).
    pub fn analyse(notes: &[Note], from: i64, to: i64, set: &Settings) -> Result {
        let mut r = Result::default();
        let inside: Vec<Note> = notes
            .iter()
            .filter(|n| !n.muted && (to <= from || (n.start < to && n.start + n.length.max(1) > from)))
            .cloned()
            .collect();
        if inside.is_empty() {
            return r;
        }

        let (low, gap) = bass_check(&inside, set.max_bass);
        let bass = if gap >= set.bass_separation && low <= set.max_bass { low } else { -1 };
        let mut buckets: [Vec<f64>; 12] = Default::default();
        let mut upper: [Vec<f64>; 12] = Default::default();
        for n in &inside {
            let mut w = 1.0;
            if n.key == bass {
                w *= set.bass_weight_note;
            }
            if to > from && set.duration_depth != 0.0 {
                let overlap = (to.min(n.start + n.length.max(1)) - from.max(n.start)) as f64;
                w *= 1.0 - (1.0 - overlap / (to - from) as f64) * set.duration_depth;
            }
            buckets[pc(n.key) as usize].push(w);
            if bass >= 0 && n.key != bass {
                upper[pc(n.key) as usize].push(w);
            }
        }
        let profile = |b: &mut [Vec<f64>; 12], cumulative: f64| {
            let mut g = [0.0f64; 12];
            for i in 0..12 {
                if b[i].is_empty() {
                    continue;
                }
                b[i].sort_by(|a, c| a.partial_cmp(c).unwrap_or(std::cmp::Ordering::Equal));
                let mut v = *b[i].last().unwrap();
                for k in 0..b[i].len() - 1 {
                    v += cumulative * b[i][k];
                }
                g[i] = v;
            }
            g
        };
        let g = profile(&mut buckets, set.cumulative);
        let e = profile(&mut upper, set.cumulative);

        let all_types = types();
        let mut best = -1i32;
        let mut best_score = 0.0f64;
        let mut best_priority = 0.0f64;
        for t in 0..7 {
            let type_ = &all_types[t];
            for root in 0..12i32 {
                let mut tpl = [0.0f64; 12];
                let mut seen = [false; 12];
                for (slot, &iv) in type_.order.iter().enumerate() {
                    if iv < 0 {
                        continue;
                    }
                    let p = pc(root + iv) as usize;
                    if !seen[p] {
                        seen[p] = true;
                        tpl[p] = SLOT_WEIGHTS[slot];
                    }
                }
                let mut s = 0.0f64;
                let mut upper_score = 0.0f64;
                for i in 0..12 {
                    s += g[i] * tpl[i];
                    upper_score += e[i] * tpl[i];
                }
                if bass >= 0 {
                    if pc(bass) == root {
                        s *= set.root_match;
                    } else if set.slash_weight != 0.0 {
                        s += set.slash_weight * upper_score;
                    }
                }
                s *= 1.0 + (type_.priority - 0.5) * set.type_priority_depth;
                r.scores[(t * 12) as usize + root as usize] = s;
                if best < 0 || s > best_score || (s == best_score && type_.priority > best_priority) {
                    best = t as i32 * 12 + root;
                    best_score = s;
                    best_priority = type_.priority;
                }
            }
        }
        r.r#type = best / 12;
        r.root = best % 12;
        r.bass = if gap >= set.naming_separation && low <= set.max_bass { low } else { -1 };
        let triad = &all_types[r.r#type as usize].triad;
        for n in &inside {
            let rel = pc(n.key - r.root);
            let in_triad = triad[..3].contains(&rel);
            if !in_triad && n.key != r.bass && !r.extras.contains(&rel) {
                r.extras.push(rel);
            }
        }
        r.extras.sort();
        r
    }
}

/// FL's Analyze over the strip: every unlocked block on its own; a block without notes takes the one before it.
pub fn analyse_strip(s: &mut Strip, notes: &[Note]) {
    let mut found: Vec<Option<prtools::Chord>> = vec![None; s.blocks.len()];
    let mut t = 0i64;
    for i in 0..s.blocks.len() {
        let r = analysis::analyse(notes, t, t + s.blocks[i].length, &analysis::sequence());
        if r.r#type >= 0 {
            found[i] = Some(r.chord());
        }
        t += s.blocks[i].length;
    }
    let mut first: Option<prtools::Chord> = None;
    for f in &found {
        if f.is_some() && first.is_none() {
            first = f.clone();
        }
    }
    let Some(first) = first else { return };
    let mut previous = first;
    for i in 0..s.blocks.len() {
        if let Some(f) = &found[i] {
            previous = f.clone();
        }
        if !s.blocks[i].locked {
            s.blocks[i].chord = previous.clone();
            s.blocks[i].fixed_bass = -1;
        }
    }
}

// ---- FL's key guess -------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub tonic: i32,
    pub minor: bool,
}

/// Every candidate key with its (general, root) score, best first.
pub fn key_scores(keys: &[i32], chords: &[prtools::Chord]) -> Vec<(Key, (f64, f64))> {
    let mut out: Vec<(Key, (f64, f64))> = Vec::new();
    for root in 0..12i32 {
        for minor in [false, true] {
            let steps = scale_steps(minor);
            let in_scale = |p: i32| steps.contains(&pc(p - root));
            let mut general = 0.0f64;
            let mut root_score = 0.0f64;
            let mut add = |p: i32, w: f64| {
                if in_scale(p) {
                    general += w;
                    if pc(p) == root {
                        root_score += w;
                    }
                }
            };
            for k in keys {
                add(*k, 1.0);
            }
            for (ci, c) in chords.iter().enumerate() {
                add(if c.bass >= 0 { c.bass } else { c.root }, if ci == 0 { 4.0 } else { 2.0 });
                for iv in &c.intervals {
                    add(c.root + iv, 0.3);
                }
            }
            out.push((Key { tonic: root, minor }, (general, root_score)));
        }
    }
    out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    out
}

pub fn guess_key(notes: &[Note], chords: &[prtools::Chord]) -> Option<Key> {
    let keys: Vec<i32> = notes.iter().map(|n| n.key).collect();
    if keys.len() < 3 && chords.is_empty() {
        return None;
    }
    key_scores(&keys, chords).first().map(|k| k.0)
}

/// FL's Start over key: drawn among the best of the opening notes and the locked chords.
pub fn draw_key(notes: &[Note], locked: &[prtools::Chord], adventure: f32, rng: &mut Mt19937) -> Key {
    let keys: Vec<i32> = notes.iter().map(|n| n.key).collect();
    if keys.len() < 3 && locked.is_empty() {
        let minor = rng.uniform_f64() > 0.65;
        let tonic = (rng.next() % 12) as i32;
        return Key { tonic, minor };
    }
    let ranked = key_scores(&keys, locked);
    let d = (adventure.max(0.1) as f64 - 0.1) / 0.9;
    let share = 0.2 * d * d;
    let top = ((ranked.len() as f64 * share).ceil() as usize).max(1);
    if top <= 1 {
        return ranked[0].0;
    }
    let power = 4.0f64.powf(-(d - 1.0));
    let mut w: Vec<f64> = Vec::new();
    let mut total = 0.0f64;
    for i in 0..top {
        let v = ranked[i].1 .0.max(0.0).powf(power);
        w.push(v);
        total += v;
    }
    let mut pick = rng.uniform_f64() * total;
    for i in 0..top {
        pick -= w[i];
        if pick <= 0.0 {
            return ranked[i].0;
        }
    }
    ranked[0].0
}

// ---- FL's Generate --------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct GenerateOptions {
    pub mode: GenMode,
    pub adventure: f32,
    pub seed: u32,
    pub octave: i32,
    pub smooth_voicing: bool,
    pub accompany: bool,
}

impl Default for GenerateOptions {
    fn default() -> Self {
        Self {
            mode: GenMode::Rework,
            adventure: 0.3,
            seed: 1,
            octave: 4,
            smooth_voicing: true,
            accompany: true,
        }
    }
}

/// Runs Generate on every unlocked block. `existing` = the Piano roll's notes when the tool opened.
pub fn generate(s: &mut Strip, existing: &[Note], o: &GenerateOptions) {
    let mut random = Mt19937::new(o.seed.wrapping_mul(7919).wrapping_add(3));
    let accompany: Option<&[Note]> = if o.accompany { Some(existing) } else { None };

    if o.mode == GenMode::StartOver {
        let locked: Vec<prtools::Chord> = s.blocks.iter().filter(|b| b.locked).map(|b| b.chord.clone()).collect();
        let key = draw_key(existing, &locked, o.adventure, &mut random);
        s.tonic = key.tonic;
        s.minor = key.minor;
        for b in &mut s.blocks {
            if !b.locked {
                let length = b.length;
                *b = Block::default();
                b.length = length;
            }
        }
    }

    if o.mode == GenMode::Analyze {
        if existing.is_empty() {
            return;
        }
        analyse_strip(s, existing);
    } else {
        let before = s.clone();
        for i in 0..s.blocks.len() {
            if !s.blocks[i].locked {
                let mut c = regenerate_chord(s, i, o.adventure, o.seed, true, false, accompany);
                if s.blocks[i].fixed_bass >= 0 {
                    c.bass = -1;
                }
                s.blocks[i].chord = c;
            }
        }
        if o.mode == GenMode::Rework {
            let mut unlocked: Vec<usize> = Vec::new();
            let mut changed = false;
            for i in 0..s.blocks.len() {
                if !s.blocks[i].locked {
                    unlocked.push(i);
                    changed = changed || s.blocks[i].chord != before.blocks[i].chord;
                }
            }
            if !changed && !unlocked.is_empty() {
                let i = unlocked[(random.next() % unlocked.len() as u32) as usize];
                s.blocks[i].chord = regenerate_chord(s, i, o.adventure, o.seed.wrapping_add(7), false, true, accompany);
            }
        }
    }
    voice_lead(s, o.octave, o.smooth_voicing, false);
}

/// FL's "Count": blocks added at the end (generated) or removed from the end.
pub fn set_count(s: &mut Strip, count: i32, length: i64, o: &GenerateOptions) {
    let count = count.clamp(1, 64);
    while s.blocks.len() > count as usize {
        s.blocks.pop();
    }
    while s.blocks.len() < count as usize {
        let mut b = Block::default();
        b.length = length;
        s.blocks.push(b);
        let idx = s.blocks.len() - 1;
        s.blocks[idx].chord = regenerate_chord(s, idx, o.adventure, o.seed.wrapping_add(idx as u32), false, false, None);
    }
    voice_lead(s, o.octave, o.smooth_voicing, false);
}

/// FL's "Add passing chord": the block splits in two; the first half leads on to it.
pub fn add_passing_chord(s: &mut Strip, i: usize, o: &GenerateOptions) {
    if i >= s.blocks.len() || s.blocks[i].length < 2 {
        return;
    }
    let mut passing = s.blocks[i].clone();
    passing.locked = false;
    passing.length = s.blocks[i].length / 2;
    s.blocks[i].length -= passing.length;
    s.blocks.insert(i, passing);
    let mut leading = regenerate_chord(s, i, o.adventure, o.seed.wrapping_add(101), false, false, None);
    let target = s.blocks[i + 1].chord.clone();
    for d in 0..7 {
        let c = triad(s, d, false, false);
        if pc(c.root - target.root) == 7 {
            leading = c;
        }
    }
    s.blocks[i].chord = leading;
    voice_lead(s, o.octave, o.smooth_voicing, false);
}

// ---- Learn from MIDI input ------------------------------------------------------------------------

/// FL's learn_chord: the played keys analysed as one chord, fitted to the block.
pub fn learn_block(old: &Block, played: &[i32], octave: i32) -> Option<Block> {
    let mut keys: Vec<i32> = played.iter().copied().filter(|k| (0..=127).contains(k)).collect();
    if keys.is_empty() {
        return None;
    }
    keys.sort();
    let notes: Vec<Note> = keys
        .iter()
        .map(|k| Note { key: *k, start: 0, length: old.length.max(1), ..Default::default() })
        .collect();
    let r = analysis::analyse(&notes, 0, old.length.max(1), &analysis::single());
    if r.r#type < 0 {
        return None;
    }
    let mut b = old.clone();
    b.chord = r.chord();
    b.fixed_bass = -1;
    b.transpose = 0;
    b.bass_transpose = 0;
    b.voicing = Voicing::Block;

    let mut bass_count = 0usize;
    while bass_count + 1 < keys.len()
        && keys[bass_count + 1] - keys[bass_count] >= 12
        && pc(keys[bass_count]) == pc(keys[0])
    {
        bass_count += 1;
    }
    let lowest_main = keys[bass_count];
    b.inversion = 0;
    let n = b.chord.intervals.len() as i32;
    for inv in 0..n {
        let mut t = b.clone();
        t.inversion = inv;
        let mk = main_keys(&t, octave);
        if !mk.is_empty() && pc(mk[0]) == pc(lowest_main) {
            b.inversion = inv;
            break;
        }
    }
    Some(b)
}

pub fn learn_chord(keys: &[i32]) -> Option<prtools::Chord> {
    learn_block(&Block::default(), keys, 4).map(|b| b.chord)
}

/// The pitch classes of the block's chord (with extensions and slash bass).
pub fn chord_classes(b: &Block) -> Vec<i32> {
    let mut classes: Vec<i32> = b.chord.intervals.iter().map(|iv| pc(b.chord.root + iv)).collect();
    if b.fixed_bass >= 0 {
        classes.push(pc(b.fixed_bass));
    } else if b.chord.bass >= 0 {
        classes.push(pc(b.chord.bass));
    }
    classes
}

/// FL's snap: outward a semitone at a time; an equal distance up / down is a seeded coin.
pub fn snap_key(key: i32, classes: &[i32], taken: &[i32], rng: &mut Mt19937) -> i32 {
    let ok = |k: i32| {
        (0..=131).contains(&k) && classes.contains(&pc(k)) && !taken.contains(&k)
    };
    if ok(key) {
        return key;
    }
    for d in 1..=131 {
        let up = ok(key + d);
        let down = ok(key - d);
        if up && down {
            return if rng.next() % 2 == 0 { key + d } else { key - d };
        }
        if up {
            return key + d;
        }
        if down {
            return key - d;
        }
    }
    key
}

/// One note, no clash list, no coin: the key below wins a tie.
pub fn snap_to_chord(key: i32, b: &Block) -> i32 {
    let classes = chord_classes(b);
    for d in 0..=6 {
        if classes.contains(&pc(key - d)) {
            return key - d;
        }
        if classes.contains(&pc(key + d)) {
            return key + d;
        }
    }
    key
}

// ---- writing -------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct WriteOptions {
    pub channel: i32,
    pub start: i64,
    pub octave: i32,
    pub main: bool,
    pub bass: bool,
    pub non_chord: NonChord,
    pub rhythm: String,
    pub velocity: f32,
    pub group: bool,
    pub snap_blocks: Vec<i32>,
    pub seed: u32,
}

impl Default for WriteOptions {
    fn default() -> Self {
        Self {
            channel: 0,
            start: 0,
            octave: 4,
            main: true,
            bass: true,
            non_chord: NonChord::Keep,
            rhythm: String::new(),
            velocity: 100.0 / 128.0,
            group: true,
            snap_blocks: Vec::new(),
            seed: 1,
        }
    }
}

/// The block index sounding at tick `t` (relative to the strip's start), or -1.
pub fn block_at(s: &Strip, t: i64) -> i32 {
    let mut from = 0i64;
    for (i, b) in s.blocks.iter().enumerate() {
        if t >= from && t < from + b.length {
            return i as i32;
        }
        from += b.length;
    }
    -1
}

/// The notes a block renders (main and / or bass, rhythm cells), absolute ticks.
pub fn block_notes(s: &Strip, i: usize, o: &WriteOptions) -> Vec<Note> {
    let mut out: Vec<Note> = Vec::new();
    let b = &s.blocks[i];
    let chord_start = o.start + s.start_of(i);
    let length = b.length.max(1);
    let mut hits: Vec<(i64, i64)> = Vec::new();
    if o.rhythm.is_empty() {
        hits.push((chord_start, length));
    } else {
        let unit = s.blocks.first().map(|f| f.length).unwrap_or(1).max(1);
        let cells = o.rhythm.len() as i64;
        let block_len = 4 * unit;
        let cell = (block_len / cells).max(1);
        let mut t0 = (chord_start - o.start) / block_len * block_len;
        while t0 < chord_start - o.start + length {
            for k in 0..cells {
                let t = o.start + t0 + k * cell;
                if t < chord_start || t >= chord_start + length {
                    continue;
                }
                let ch = o.rhythm.as_bytes()[k as usize];
                if ch == b'>' || ch == b'p' {
                    hits.push((t, cell));
                } else if ch == b'-' && !hits.is_empty() {
                    let last = hits.len() - 1;
                    if hits[last].0 + hits[last].1 == t {
                        hits[last].1 += cell;
                    }
                }
            }
            t0 += block_len;
        }
    }
    let mut keys: Vec<i32> = Vec::new();
    if o.main && b.main {
        keys = main_keys(b, o.octave);
    }
    if o.bass && b.bass {
        keys.insert(0, bass_key(b, o.octave));
    }
    for (t, len) in hits {
        for k in &keys {
            let mut n = Note::default();
            n.start = t;
            n.length = len.min(chord_start + length - t);
            n.channel = o.channel;
            n.key = (*k).clamp(0, 127);
            n.velocity = o.velocity;
            if b.colour >= 0 {
                n.colour = b.colour;
            }
            out.push(n);
        }
    }
    out
}

fn cut_block(notes: &mut Vec<Note>, s: &Strip, o: &WriteOptions, i: usize, margin: i64, cut: impl Fn(&Note) -> bool) {
    let from = o.start + s.start_of(i);
    let to = from + s.blocks[i].length;
    let mut next: Vec<Note> = Vec::new();
    for n in notes.iter() {
        let end = n.start + n.length.max(1);
        if n.start >= to - margin || end <= from + margin || !cut(n) {
            next.push(n.clone());
            continue;
        }
        if n.start < from {
            let mut head = n.clone();
            head.length = from - n.start;
            next.push(head);
        }
        if end > to {
            let mut tail = n.clone();
            tail.start = to;
            tail.length = end - to;
            next.push(tail);
        }
    }
    *notes = next;
}

fn snap_block(notes: &mut Vec<Note>, s: &Strip, o: &WriteOptions, i: usize, margin: i64, rng: &mut Mt19937) {
    let from = o.start + s.start_of(i);
    let to = from + s.blocks[i].length;
    let classes = chord_classes(&s.blocks[i]);
    let mut next: Vec<Note> = Vec::new();
    let mut snapped: Vec<Note> = Vec::new();
    for n in notes.iter() {
        let end = n.start + n.length.max(1);
        if n.start >= to - margin || end <= from + margin {
            next.push(n.clone());
            continue;
        }
        let mut inside = n.clone();
        if n.start < from - margin {
            let mut head = n.clone();
            head.length = from - n.start;
            next.push(head);
            inside.start = from;
        }
        let mut inside_end = end;
        if end > to + margin {
            let mut tail = n.clone();
            tail.start = to;
            tail.length = end - to;
            next.push(tail);
            inside_end = to;
        }
        inside.length = (inside_end - inside.start).max(1);
        let mut taken: Vec<i32> = Vec::new();
        for x in &snapped {
            if x.start < inside.start + inside.length && x.start + x.length > inside.start {
                taken.push(x.key);
            }
        }
        inside.key = snap_key(inside.key, &classes, &taken, rng).clamp(0, 127);
        snapped.push(inside.clone());
        next.push(inside);
    }
    *notes = next;
}

/// Writes the strip into `pattern`. Returns how many chord notes were written.
pub fn write(pattern: &mut Pattern, existing: &[i32], s: &Strip, o: &WriteOptions) -> i32 {
    let margin = PPQ_I / 16;
    let mut rendered: Vec<Vec<Note>> = Vec::new();
    for i in 0..s.blocks.len() {
        rendered.push(block_notes(s, i, o));
    }

    let mut indices: Vec<usize> = existing
        .iter()
        .filter(|i| **i >= 0 && (**i as usize) < pattern.notes.len())
        .map(|i| *i as usize)
        .collect();
    indices.sort();
    indices.dedup();
    let mut notes: Vec<Note> = indices.iter().map(|i| pattern.notes[*i].clone()).collect();
    for it in indices.iter().rev() {
        pattern.notes.erase(*it);
    }

    let mut random = Mt19937::new(o.seed.wrapping_mul(1103515245).wrapping_add(12345));
    for i in 0..s.blocks.len() {
        match o.non_chord {
            NonChord::ReplaceAll => cut_block(&mut notes, s, o, i, margin, |_| true),
            NonChord::ReplaceClashing => {
                let r = &rendered[i];
                cut_block(&mut notes, s, o, i, margin, |n| r.iter().any(|c| c.key == n.key));
            }
            NonChord::Snap => snap_block(&mut notes, s, o, i, margin, &mut random),
            NonChord::Keep => {}
        }
        if o.non_chord != NonChord::Snap
            && o.non_chord != NonChord::ReplaceAll
            && o.snap_blocks.contains(&(i as i32))
        {
            snap_block(&mut notes, s, o, i, margin, &mut random);
        }
    }

    let mut chord_notes: Vec<Note> = Vec::new();
    for r in &rendered {
        chord_notes.extend(r.iter().cloned());
    }
    notes.retain(|n| {
        !chord_notes
            .iter()
            .any(|c| c.key == n.key && c.start == n.start && c.length == n.length)
    });
    pattern.notes.extend(notes);

    let mut next_group = 0;
    for n in pattern.notes.iter() {
        next_group = next_group.max(n.group);
    }
    let mut written = 0;
    for r in &rendered {
        if r.is_empty() {
            continue;
        }
        let group = if o.group && next_group < 0xFFFF {
            next_group += 1;
            next_group
        } else {
            0
        };
        for n in r {
            let mut n = n.clone();
            n.group = group;
            pattern.notes.push(n);
            written += 1;
        }
    }
    pattern.sort_notes();
    written
}

// ---- building a strip ----------------------------------------------------------------------------

pub fn from_chords(chords: &[prtools::Chord], tonic: i32, minor: bool, length: i64, octave: i32, smooth: bool) -> Strip {
    let mut s = Strip { tonic: pc(tonic), minor, blocks: Vec::new() };
    for c in chords {
        let mut b = Block::default();
        b.chord = c.clone();
        b.length = length.max(1);
        s.blocks.push(b);
    }
    voice_lead(&mut s, octave, smooth, true);
    s
}

fn letter(s: &str, pos: &mut usize) -> i32 {
    const LETTERS: [i32; 7] = [9, 11, 0, 2, 4, 5, 7]; // A … G
    let b = s.as_bytes();
    if *pos >= b.len() || b[*pos] < b'A' || b[*pos] > b'G' {
        return -1;
    }
    let mut p = LETTERS[(b[*pos] - b'A') as usize];
    *pos += 1;
    loop {
        if *pos < b.len() && b[*pos] == b'#' {
            p += 1;
            *pos += 1;
        } else if *pos < b.len() && b[*pos] == b'b' {
            p -= 1;
            *pos += 1;
        } else if s[*pos..].starts_with('♯') {
            p += 1;
            *pos += '♯'.len_utf8();
        } else if s[*pos..].starts_with('♭') {
            p -= 1;
            *pos += '♭'.len_utf8();
        } else {
            break;
        }
    }
    pc(p)
}

fn numeral(pitch: i32, lower: bool, tonic: i32) -> String {
    const DEGREE_OF: [usize; 12] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];
    const FLAT_OF: [bool; 12] = [false, true, false, true, false, false, true, false, true, false, true, false];
    const UPPER_NAMES: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
    let rel = pc(pitch - tonic) as usize;
    let mut n = UPPER_NAMES[DEGREE_OF[rel]].to_string();
    if lower {
        n = n.to_lowercase();
    }
    if FLAT_OF[rel] {
        format!("b{n}")
    } else {
        n
    }
}

/// FL's "Type a progression": chord names or Roman numerals, separated by commas, dashes, bars or spaces.
pub fn parse_text(text: &str, tonic: i32, minor: bool) -> Option<Vec<prtools::Chord>> {
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        if c == ',' || c == '|' || c == '-' || c == ' ' {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            continue;
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    let mut parts: Vec<String> = Vec::new();
    for tk in tokens {
        let joins = !parts.is_empty()
            && (tk.starts_with("add")
                || tk.starts_with("sus")
                || tk.starts_with("maj")
                || tk.as_bytes()[0] == b'/'
                || tk.as_bytes()[0].is_ascii_digit()
                || tk.starts_with('∆'));
        if joins {
            parts.last_mut().unwrap().push_str(&tk);
        } else {
            parts.push(tk);
        }
    }
    if parts.is_empty() {
        return None;
    }

    let mut out: Vec<prtools::Chord> = Vec::new();
    for part in &parts {
        let mut pos = 0usize;
        let root = letter(part, &mut pos);
        let mut converted = part.clone();
        let mut augmented = false;
        if root >= 0 {
            let mut rest = part[pos..].to_string();
            let mut lower = false;
            if rest.starts_with("aug") || rest.starts_with('+') {
                augmented = true;
                rest = rest[if rest.starts_with('+') { 1 } else { 3 }..].to_string();
            } else if rest.starts_with("dim") || rest.starts_with('°') {
                lower = true;
            } else if rest.starts_with('m') && !rest.starts_with("maj") {
                lower = true;
                rest = rest[1..].to_string();
            }
            if let Some(slash) = rest.find('/') {
                let mut bp = slash + 1;
                let bass = letter(&rest, &mut bp);
                if bass >= 0 {
                    rest = format!("{}/{}{}", &rest[..slash], numeral(bass, false, tonic), &rest[bp..]);
                }
            }
            converted = format!("{}{}", numeral(root, lower, tonic), rest);
        }
        let parsed = prtools::parse_progression(&converted, tonic, minor);
        let Some(mut parsed) = parsed else { return None };
        if parsed.len() != 1 {
            return None;
        }
        if augmented {
            parsed[0].intervals = vec![0, 4, 8];
        }
        out.push(parsed.remove(0));
    }
    Some(out)
}

/// FL's "Type a progression" / "Get current progression": the blocks' chords as Roman numerals in the key.
pub fn to_text(s: &Strip) -> String {
    let chords: Vec<prtools::Chord> = s.blocks.iter().map(|b| b.chord.clone()).collect();
    prtools::to_numerals(&chords, s.tonic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn note(key: i32, start: i64, length: i64, channel: i32) -> Note {
        Note { key, start, length, channel, ..Default::default() }
    }

    fn chord(root: i32, intervals: &[i32], bass: i32) -> prtools::Chord {
        prtools::Chord { root, intervals: intervals.to_vec(), bass }
    }

    fn strip(chords: &[prtools::Chord], tonic: i32, minor: bool) -> Strip {
        from_chords(chords, tonic, minor, 4 * PPQ_I, 4, false)
    }

    #[test]
    fn block_notes_inversion_voicing_bass() {
        let mut b = Block::default();
        b.chord = chord(0, &[0, 4, 7], -1); // C major, octave 4: C4 E4 G4 = 60 64 67
        assert_eq!(main_keys(&b, 4), vec![60, 64, 67]);
        assert_eq!(bass_key(&b, 4), 48); // the root an octave under
        b.inversion = 1; // Invert › Up
        assert_eq!(main_keys(&b, 4), vec![64, 67, 72]);
        b.inversion = -1; // Down
        assert_eq!(main_keys(&b, 4), vec![55, 60, 64]);
        b.inversion = 0;
        b.voicing = Voicing::Open; // every second note up an octave
        assert_eq!(main_keys(&b, 4), vec![60, 67, 76]);
        b.voicing = Voicing::Octave;
        assert_eq!(main_keys(&b, 4), vec![60, 64, 67, 72]);
        b.voicing = Voicing::Stacked;
        assert_eq!(main_keys(&b, 4), vec![60, 64, 67, 72, 76, 79]);
        b.voicing = Voicing::Block;
        b.transpose = 12;
        assert_eq!(main_keys(&b, 4), vec![72, 76, 79]);
        b.transpose = 0;
        b.chord.bass = 4; // C/E
        assert_eq!(bass_key(&b, 4), 52);
        b.fixed_bass = 7;
        assert_eq!(bass_key(&b, 4), 55);
        b.bass_transpose = -1;
        assert_eq!(bass_key(&b, 4), 43);

        let s = strip(
            &[chord(9, &[0, 3, 7], -1), chord(5, &[0, 4, 7], -1), chord(4, &[0, 3, 7], -1), chord(0, &[0, 4, 7], -1)],
            0,
            false,
        );
        assert_eq!(block_name(&s, &s.blocks[0], false), "Am");
        assert_eq!(block_name(&s, &s.blocks[0], true), "vi");
        assert_eq!(block_name(&s, &s.blocks[1], true), "IV");
        assert_eq!(block_name(&s, &s.blocks[2], true), "iii");
        assert_eq!(key_name(&s), "C Major (Ionian)");
        assert_eq!(to_text(&s), "vi-IV-iii-I");
    }

    #[test]
    fn parse_names_and_numerals() {
        let a = parse_text("C, G, Am, F", 0, false).expect("four chords");
        assert_eq!(a.len(), 4);
        assert_eq!((a[0].root, a[0].intervals.clone()), (0, vec![0, 4, 7]));
        assert_eq!(a[1].root, 7);
        assert_eq!((a[2].root, a[2].intervals.clone()), (9, vec![0, 3, 7]));
        assert_eq!(a[3].root, 5);

        let b = parse_text("I-V-vi-IV", 2, false).expect("numerals in D");
        assert_eq!(b.len(), 4);
        assert_eq!((b[2].root, b[3].root), (11, 7));

        let c = parse_text("F#m add9 | C/E | Bb7 | Caug", 0, false).expect("mixed names");
        assert_eq!(c.len(), 4);
        assert_eq!((c[0].root, c[0].intervals.clone()), (6, vec![0, 3, 7, 14]));
        assert_eq!((c[1].root, c[1].bass), (0, 4));
        assert_eq!((c[2].root, c[2].intervals.clone()), (10, vec![0, 4, 7, 10]));
        assert_eq!(c[3].intervals, vec![0, 4, 8]);

        assert!(parse_text("H7", 0, false).is_none());
        assert!(parse_text("", 0, false).is_none());
    }

    #[test]
    fn generate_modes_keep_locked_blocks() {
        let mut s = strip(
            &[chord(0, &[0, 4, 7], -1), chord(7, &[0, 4, 7], -1), chord(9, &[0, 3, 7], -1), chord(5, &[0, 4, 7], -1)],
            0,
            false,
        );
        s.blocks[1].locked = true;
        let locked_before = s.blocks[1].clone();
        let mut o = GenerateOptions::default();
        for seed in 1..40u32 {
            o.seed = seed;
            o.mode = GenMode::Rework;
            let mut r = s.clone();
            generate(&mut r, &[], &o);
            assert_eq!(r.blocks.len(), 4);
            assert_eq!(r.blocks[1].chord, locked_before.chord);
            assert!(r.blocks[1].locked);
            assert_eq!(r.tonic, 0);
            assert!(!r.minor); // Rework keeps the key
            for b in &r.blocks {
                assert!(in_key(&r, b.chord.root), "diatonic roots");
            }
        }

        // Start over: a fresh key when nothing is locked, the blocks' own changes reset
        let mut fresh = strip(&[chord(0, &[0, 4, 7], -1), chord(7, &[0, 4, 7], -1)], 0, false);
        fresh.blocks[0].transpose = 12;
        fresh.blocks[0].voicing = Voicing::Open;
        o.mode = GenMode::StartOver;
        let mut key_changed = false;
        for seed in 1..20u32 {
            o.seed = seed;
            let mut r = fresh.clone();
            generate(&mut r, &[], &o);
            key_changed = key_changed || r.tonic != 0 || r.minor;
            assert_eq!(r.blocks[0].transpose, 0);
            assert_eq!(r.blocks[0].voicing, Voicing::Block);
            assert_eq!(r.blocks[0].length, 4 * PPQ_I);
            for b in &r.blocks {
                assert!(in_key(&r, b.chord.root));
            }
        }
        assert!(key_changed);
        // a locked chord stays, and Start over draws the key from it
        fresh.blocks[1].locked = true;
        o.seed = 3;
        let mut kept = fresh.clone();
        generate(&mut kept, &[], &o);
        assert_eq!(kept.tonic, 7);
        assert!(!kept.minor);
        assert_eq!(kept.blocks[1].chord, fresh.blocks[1].chord);
        assert!(kept.blocks[1].locked);
    }

    #[test]
    fn analyze_reads_the_notes_under_each_block() {
        let bar = 4 * PPQ_I;
        let notes = vec![
            note(57, 0, bar, 0),
            note(60, 0, bar, 0),
            note(64, 0, bar, 0),
            note(53, bar, bar, 0),
            note(57, bar, bar, 0),
            note(60, bar, bar, 0),
            note(55, 2 * bar, bar, 0),
            note(59, 2 * bar, bar, 0),
            note(62, 2 * bar, bar, 0),
            note(40, 3 * bar, bar, 0),
            note(60, 3 * bar, bar, 0),
            note(67, 3 * bar, bar, 0),
        ];
        let four = (0..4).map(|_| chord(0, &[0, 4, 7], -1)).collect::<Vec<_>>();
        let mut s = strip(&four, 0, false);
        s.blocks[2].locked = true;
        let mut o = GenerateOptions::default();
        o.mode = GenMode::Analyze;
        generate(&mut s, &notes, &o);
        assert_eq!((s.blocks[0].chord.root, s.blocks[0].chord.intervals.clone()), (9, vec![0, 3, 7]));
        assert_eq!((s.blocks[1].chord.root, s.blocks[1].chord.intervals.clone()), (5, vec![0, 4, 7]));
        assert_eq!(s.blocks[2].chord.root, 0); // locked: still C
        assert_eq!((s.blocks[3].chord.root, s.blocks[3].chord.bass), (0, 4));

        // a melody alone still finds a chord; a block without notes takes the one before it
        let melody = vec![note(62, 0, PPQ_I, 0), note(65, PPQ_I, PPQ_I, 0), note(69, 2 * PPQ_I, 2 * PPQ_I, 0)];
        let mut m = strip(&[chord(0, &[0, 4, 7], -1), chord(7, &[0, 4, 7], -1)], 0, false);
        generate(&mut m, &melody, &o);
        assert_eq!((m.blocks[0].chord.root, m.blocks[0].chord.intervals.clone()), (2, vec![0, 3, 7]));
        assert_eq!((m.blocks[1].chord.root, m.blocks[1].chord.intervals.clone()), (2, vec![0, 3, 7]));

        // no notes at all: nothing changes
        let mut none = strip(&[chord(0, &[0, 4, 7], -1), chord(7, &[0, 4, 7], -1)], 0, false);
        generate(&mut none, &[], &o);
        assert_eq!((none.blocks[0].chord.root, none.blocks[1].chord.root), (0, 7));

        // the played notes outside the triad become extensions
        let r = analysis::analyse(
            &[note(57, 0, bar, 0), note(60, 0, bar, 0), note(64, 0, bar, 0), note(67, 0, bar, 0)],
            0,
            bar,
            &analysis::sequence(),
        );
        assert_eq!((r.r#type, r.root), (1, 9));
        assert_eq!(r.chord().intervals, vec![0, 3, 7, 10]); // Am7
    }

    #[test]
    fn learn_from_midi_and_snap() {
        let c = learn_chord(&[57, 60, 64, 67]).expect("Am7");
        assert_eq!((c.root, c.intervals.clone(), c.bass), (9, vec![0, 3, 7, 10], -1));
        let c = learn_chord(&[40, 60, 67, 72]).expect("C/E");
        assert_eq!((c.root, c.bass, c.intervals.clone()), (0, 4, vec![0, 4, 7]));
        let c = learn_chord(&[52, 60, 67, 72]).expect("C");
        assert_eq!((c.root, c.bass), (0, -1));
        let c = learn_chord(&[60]).expect("major triad");
        assert_eq!((c.root, c.intervals.clone()), (0, vec![0, 4, 7]));
        assert!(learn_chord(&[]).is_none());

        let mut old = Block::default();
        old.chord = chord(5, &[0, 4, 7], -1);
        old.length = 4 * PPQ_I;
        let learned = learn_block(&old, &[64, 67, 72], 4).expect("learned");
        assert_eq!((learned.chord.root, learned.inversion), (0, 1));
        assert_eq!(main_keys(&learned, 4)[0] % 12, 4);

        let mut b = Block::default();
        b.chord = chord(0, &[0, 4, 7], -1);
        assert_eq!(snap_to_chord(61, &b), 60);
        assert_eq!(snap_to_chord(62, &b), 60); // D: C and E are both 2 away -> down
        assert_eq!(snap_to_chord(66, &b), 67);
        assert_eq!(snap_to_chord(64, &b), 64);
    }

    #[test]
    fn write_options_and_non_chord_notes() {
        let bar = 4 * PPQ_I;
        let s = strip(&[chord(0, &[0, 4, 7], -1), chord(5, &[0, 4, 7], -1)], 0, false); // C | F, a bar each
        let base = || {
            let mut p = Pattern::default();
            // E4 on beat 1 (a chord key), D4 on beat 2 (not), B4 in bar 4 (after the strip), another channel's note
            p.notes = lynx_core::cowvector::CowVector::from_vec(vec![
                note(64, 0, PPQ_I, 0),
                note(62, PPQ_I, PPQ_I, 0),
                note(71, 3 * bar, PPQ_I, 0),
                note(40, bar + PPQ_I, PPQ_I, 1),
            ]);
            p
        };
        let existing = [0, 1, 2];
        let has = |p: &Pattern, key: i32, start: i64, length: i64| {
            p.notes.iter().any(|n| n.key == key && n.start == start && n.length == length)
        };
        let mut w = WriteOptions::default();
        w.octave = 4;

        // Keep: the old notes stay, 2 chords x (3 + bass) notes are written, one group per chord
        let mut p = base();
        assert_eq!(write(&mut p, &existing, &s, &w), 8);
        assert_eq!(p.notes.len(), 12);
        let mut groups = BTreeSet::new();
        for n in p.notes.iter() {
            if n.group != 0 {
                groups.insert(n.group);
            }
        }
        assert_eq!(groups.len(), 2);
        assert!(has(&p, 64, 0, PPQ_I) && has(&p, 62, PPQ_I, PPQ_I) && has(&p, 71, 3 * bar, PPQ_I));

        // Replace all
        let mut p = base();
        w.non_chord = NonChord::ReplaceAll;
        write(&mut p, &existing, &s, &w);
        assert_eq!(p.notes.len(), 10);
        assert!(!has(&p, 64, 0, PPQ_I) && !has(&p, 62, PPQ_I, PPQ_I) && has(&p, 71, 3 * bar, PPQ_I));
        {
            let mut q = Pattern::default();
            q.notes = lynx_core::cowvector::CowVector::from_vec(vec![note(62, bar + 2 * PPQ_I, 2 * bar, 0)]);
            write(&mut q, &[0], &s, &w);
            assert!(has(&q, 62, 2 * bar, bar + 2 * PPQ_I));
        }

        // Replace clashing: only the note on a chord key (E4) is cut; D4 and B4 stay
        let mut p = base();
        w.non_chord = NonChord::ReplaceClashing;
        write(&mut p, &existing, &s, &w);
        assert_eq!(p.notes.len(), 11);
        assert!(!has(&p, 64, 0, PPQ_I) && has(&p, 62, PPQ_I, PPQ_I) && has(&p, 71, 3 * bar, PPQ_I));

        // Snap
        let mut p = base();
        w.non_chord = NonChord::Snap;
        write(&mut p, &existing, &s, &w);
        assert_eq!(p.notes.len(), 12);
        assert!(has(&p, 64, 0, PPQ_I));
        assert!(!has(&p, 62, PPQ_I, PPQ_I));
        assert!(has(&p, 60, PPQ_I, PPQ_I) || has(&p, 64, PPQ_I, PPQ_I));
        assert!(has(&p, 71, 3 * bar, PPQ_I));
        {
            let mut q = Pattern::default();
            q.notes = lynx_core::cowvector::CowVector::from_vec(vec![
                note(61, 0, PPQ_I, 0),
                note(62, 0, PPQ_I, 0),
                note(63, 0, PPQ_I, 0),
            ]);
            write(&mut q, &[0, 1, 2], &s, &w);
            let mut keys = BTreeSet::new();
            let mut count = 0;
            for n in q.notes.iter() {
                if n.group == 0 {
                    keys.insert(n.key);
                    count += 1;
                }
            }
            assert_eq!((count, keys.len()), (3, 3));
            for k in keys {
                assert!(k % 12 == 0 || k % 12 == 4 || k % 12 == 7);
            }
        }

        // Main off, Bass on: only the bass; both off: no notes
        let mut p = base();
        w.non_chord = NonChord::Keep;
        w.main = false;
        assert_eq!(write(&mut p, &existing, &s, &w), 2);
        w.bass = false;
        let mut p = base();
        assert_eq!(write(&mut p, &existing, &s, &w), 0);

        // a block's own switches and colour
        w.main = true;
        w.bass = true;
        let mut t = s.clone();
        t.blocks[0].main = false;
        t.blocks[1].colour = 3;
        let mut p = base();
        assert_eq!(write(&mut p, &existing, &t, &w), 5);
        assert_eq!(p.notes.iter().filter(|n| n.colour == 3).count(), 4);

        // Snap existing notes on one block with Keep
        w.snap_blocks = vec![0];
        let mut p = base();
        write(&mut p, &existing, &s, &w);
        assert!(!has(&p, 62, PPQ_I, PPQ_I));
        assert!(has(&p, 60, PPQ_I, PPQ_I) || has(&p, 64, PPQ_I, PPQ_I));
    }

    #[test]
    fn count_passing_alternatives_voice_leading() {
        let mut s = strip(
            &[chord(0, &[0, 4, 7], -1), chord(7, &[0, 4, 7], -1), chord(9, &[0, 3, 7], -1), chord(5, &[0, 4, 7], -1)],
            0,
            false,
        );
        let o = GenerateOptions::default();
        set_count(&mut s, 6, 2 * PPQ_I, &o);
        assert_eq!(s.blocks.len(), 6);
        assert_eq!(s.blocks[5].length, 2 * PPQ_I);
        assert_eq!(s.length(), 4 * 4 * PPQ_I + 2 * 2 * PPQ_I);
        set_count(&mut s, 3, 4 * PPQ_I, &o);
        assert_eq!(s.blocks.len(), 3);
        assert_eq!(s.blocks[2].chord.root, 9);

        // Add passing chord
        let mut p = strip(&[chord(0, &[0, 4, 7], -1), chord(7, &[0, 4, 7], -1)], 0, false);
        add_passing_chord(&mut p, 1, &o);
        assert_eq!(p.blocks.len(), 3);
        assert_eq!((p.blocks[1].length, p.blocks[2].length), (2 * PPQ_I, 2 * PPQ_I));
        assert_eq!((p.blocks[1].chord.root, p.blocks[2].chord.root), (2, 7));
        assert_eq!(p.length(), 8 * PPQ_I);

        // alternatives
        let alts = alternatives(&s, 1, 6);
        assert_eq!(alts.len(), 6);
        for (i, a) in alts.iter().enumerate() {
            assert!(!(a.root == s.blocks[1].chord.root && a.intervals == s.blocks[1].chord.intervals));
            for b in &alts[i + 1..] {
                assert!(!(a.root == b.root && a.intervals == b.intervals));
            }
        }

        // smooth voicing
        let v = from_chords(&[chord(0, &[0, 4, 7], -1), chord(5, &[0, 4, 7], -1)], 0, false, 4 * PPQ_I, 4, true);
        assert_eq!(v.blocks[0].inversion, 0);
        assert_eq!(main_keys(&v.blocks[1], 4), vec![60, 65, 69]);
        assert_eq!(block_at(&v, 0), 0);
        assert_eq!(block_at(&v, 4 * PPQ_I), 1);
        assert_eq!(block_at(&v, 8 * PPQ_I), -1);
    }

    #[test]
    fn key_guess_regenerate_and_rework_change() {
        // FL's key guess on open: A3 C4 E4 A4 B4 D5 E5 G#4 A4
        let mut line = Vec::new();
        let mut t = 0i64;
        for key in [57, 60, 64, 69, 71, 74, 76, 68, 69] {
            line.push(note(key, t, PPQ_I, 0));
            t += PPQ_I / 2;
        }
        let key = guess_key(&line, &[]).expect("a key");
        assert_eq!((key.tonic, key.minor), (9, false));
        assert!(guess_key(&[note(60, 0, PPQ_I, 0), note(64, 0, PPQ_I, 0)], &[]).is_none());
        let cde = [60, 62, 64, 65, 67, 71].map(|k| note(k, 0, 1, 0));
        assert_eq!(guess_key(&cde, &[]).expect("C major").tonic, 0);

        // single-chord Regenerate never gives the same chord back
        let s = strip(
            &[chord(0, &[0, 4, 7], -1), chord(7, &[0, 4, 7], -1), chord(9, &[0, 3, 7], -1), chord(5, &[0, 4, 7], -1)],
            0,
            false,
        );
        for seed in 1..60u32 {
            let c = regenerate_chord(&s, 2, 0.3, seed, false, true, None);
            assert_ne!(c.root, 9);
        }

        // Rework always changes something
        for seed in 1..30u32 {
            let mut r = s.clone();
            r.blocks[0].locked = true;
            r.blocks[1].locked = true;
            r.blocks[3].locked = true;
            let mut o = GenerateOptions::default();
            o.seed = seed;
            generate(&mut r, &[], &o);
            assert_ne!(r.blocks[2].chord, s.blocks[2].chord);
        }

        // the notes found guide Rework (auto-accompany): an A minor triad under bar 1 makes Am by far the likeliest
        let am = vec![note(57, 0, 4 * PPQ_I, 0), note(60, 0, 4 * PPQ_I, 0), note(64, 0, 4 * PPQ_I, 0)];
        let mut hits = 0;
        for seed in 1..=40u32 {
            let mut r = s.clone();
            let mut o = GenerateOptions::default();
            o.seed = seed;
            generate(&mut r, &am, &o);
            hits += if r.blocks[0].chord.root == 9 { 1 } else { 0 };
        }
        assert!(hits >= 30, "hits = {hits}");
    }

    #[test]
    fn analyze_sparse_block_prefers_common_chords() {
        let bar = 4 * PPQ_I;
        // G#4 for half a beat, A4 for a beat: the common chord wins (A with its major seventh)
        let r = analysis::analyse(
            &[note(68, 0, PPQ_I / 2, 0), note(69, 0, PPQ_I, 0)],
            0,
            bar,
            &analysis::sequence(),
        );
        assert_eq!((r.r#type, r.root), (0, 9));
    }
}
