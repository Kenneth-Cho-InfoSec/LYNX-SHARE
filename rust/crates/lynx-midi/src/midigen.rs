//! Live 12's MIDI Tools generators: Rhythm, Seed, Shape, Stacks and LYNX's one-voice
//! Euclidean. Port of `core/MidiGenerate.cpp`'s pure logic. The settings structs and their
//! text encoding live in `lynx-core::midigen` (a port of `MidiGenerateOptions.h`); the UI
//! and the project storage stay in the editors.

use std::sync::OnceLock;

use lynx_core::midigen::{
    note_value_ticks, EuclidOptions, RhythmOptions, SeedOptions, Settings, ShapeOptions, StackChord, StacksOptions, Tool,
    SHAPE_LEVEL_COUNT,
};
use lynx_core::notenames;
use lynx_core::song::meter::{meter_unit, Meter, PPQ, TICKS_PER_STEP};
use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;

use crate::notetools::euclidean_hit;

pub type Notes = Vec<Note>;

// The scale the generated pitches keep to: `intervals` above `root` (pitch class 0 = C); empty = none (every key).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScaleRef {
    pub root: i32,
    pub intervals: Vec<i32>,
}

impl ScaleRef {
    pub fn on(&self) -> bool {
        !self.intervals.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    pub from: i64,
    pub to: i64,
    pub channel: i32,
    pub grid: i64,
    pub scale: ScaleRef,
    pub seed: u32,
    pub beats_per_bar: i32,
    pub beat_unit: i32,
}

impl Default for Context {
    fn default() -> Self {
        Self {
            from: 0,
            to: 4 * PPQ,
            channel: 0,
            grid: PPQ / 4,
            scale: ScaleRef::default(),
            seed: 1,
            beats_per_bar: 4,
            beat_unit: 4,
        }
    }
}

// splitmix32 (as core/MidiTools.cpp): small, seeded, the same on every platform.
struct Rng {
    state: u32,
}

impl Rng {
    fn new(seed: u32) -> Self {
        Self { state: seed.wrapping_mul(0x9E37_79B9).wrapping_add(0x7F4A_7C15) }
    }

    fn next(&mut self) -> u32 {
        self.state = self.state.wrapping_add(0x9E37_79B9);
        let mut z = self.state;
        z = (z ^ (z >> 16)).wrapping_mul(0x85EB_CA6B);
        z = (z ^ (z >> 13)).wrapping_mul(0xC2B2_AE35);
        z ^ (z >> 16)
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 8) as f64 / 16_777_216.0
    }

    fn below(&mut self, n: i32) -> i32 {
        if n <= 1 {
            0
        } else {
            (self.next() % n as u32) as i32
        }
    }
}

fn velocity_of(v: i32) -> f32 {
    v.clamp(1, 127) as f32 / 127.0
}

fn make_note(start: i64, length: i64, key: i32, velocity: f32, channel: i32) -> Note {
    let mut n = Note::default();
    n.start = start;
    n.length = length.max(1);
    n.key = key.clamp(0, 127);
    n.velocity = velocity;
    n.channel = channel;
    n
}

// A note from `start` lasting `length`, cut at the range's end; false when it starts at / after it.
fn emit(out: &mut Notes, c: &Context, start: i64, length: i64, key: i32, velocity: f32) -> bool {
    if start >= c.to || start < c.from {
        return false;
    }
    out.push(make_note(start, length.min(c.to - start), key, velocity, c.channel));
    true
}

fn valid_range(c: &Context) -> bool {
    c.to > c.from
}

fn in_scale(s: &ScaleRef, key: i32) -> bool {
    if !s.on() {
        return true;
    }
    let pc = ((key - s.root) % 12 + 12) % 12;
    s.intervals.contains(&pc)
}

// The in-scale key nearest to `key` within [lo, hi] (a tie goes down); `key` clamped when none is in the range.
fn nearest_in_scale(s: &ScaleRef, key: i32, lo: i32, hi: i32) -> i32 {
    let key = key.clamp(lo, hi);
    if !s.on() {
        return key;
    }
    for d in 0..=127 {
        if key - d >= lo && in_scale(s, key - d) {
            return key - d;
        }
        if key + d <= hi && in_scale(s, key + d) {
            return key + d;
        }
    }
    key
}

fn binomial(n: i32, k: i32) -> i64 {
    if k < 0 || n < 0 || k > n {
        return 0;
    }
    let k = k.min(n - k);
    let mut r: i64 = 1;
    for i in 1..=k {
        let num = (n - k + i) as i64;
        if r > i64::MAX / num {
            return i64::MAX;
        }
        r = r * num / i as i64; // exact: r * num is C(n-k+i, i) * i
    }
    r
}

const MAJOR_STEPS: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

// --- Rhythm ------------------------------------------------------------------------------------------------------

pub fn rhythm_count(steps: i32, density: i32) -> i64 {
    let steps = steps.clamp(1, 32);
    binomial(steps, density.clamp(0, steps))
}

pub fn rhythm_hits(steps: i32, density: i32, pattern: i64) -> Vec<i32> {
    let steps = steps.clamp(1, 32);
    let density = density.clamp(0, steps);
    let mut priority = Vec::new();
    for s in 0..steps {
        if euclidean_hit(steps, density, 0, s) {
            priority.push(s);
        }
    }
    for s in 0..steps {
        if !euclidean_hit(steps, density, 0, s) {
            priority.push(s);
        }
    }
    let count = rhythm_count(steps, density).max(1);
    let mut rank = ((pattern % count) + count) % count;
    let mut hits = Vec::new();
    let mut k = density;
    for i in 0..steps {
        if k == 0 {
            break;
        }
        let with = binomial(steps - i - 1, k - 1); // subsets that take position i next
        if rank < with {
            hits.push(priority[i as usize]);
            k -= 1;
        } else {
            rank -= with;
        }
    }
    hits.sort();
    hits
}

pub fn rhythm(o: &RhythmOptions, c: &Context) -> Notes {
    let mut out = Notes::new();
    if !valid_range(c) {
        return out;
    }
    let steps = o.steps.clamp(1, 32);
    let step_ticks = note_value_ticks(o.step_duration);
    let mut hits: Vec<i32> = rhythm_hits(steps, o.density, o.pattern as i64)
        .into_iter()
        .map(|s| ((s + o.shift) % steps + steps) % steps)
        .collect();
    hits.sort();
    let split = (o.split as f64).clamp(0.0, 1.0);
    let period = o.period.max(0);
    let mut h: i64 = 0;
    let mut cycle: i64 = 0;
    loop {
        let cycle_start = c.from + cycle * steps as i64 * step_ticks;
        if cycle_start >= c.to || hits.is_empty() {
            break;
        }
        for &s in &hits {
            let t = cycle_start + s as i64 * step_ticks;
            if t >= c.to {
                break;
            }
            let accented = period > 0 && (h - o.offset as i64).rem_euclid(period as i64) == 0;
            let split_here = ((h + 1) as f64 * split).floor() > (h as f64 * split).floor();
            let parts = o.repetitions.clamp(1, 8) * if split_here { 2 } else { 1 };
            for p in 0..parts {
                let a = t + step_ticks * p as i64 / parts as i64;
                let b = t + step_ticks * (p as i64 + 1) / parts as i64;
                emit(&mut out, c, a, b - a, o.pitch, velocity_of(if accented { o.accent } else { o.velocity }));
            }
            h += 1;
        }
        cycle += 1;
    }
    out
}

// --- Seed --------------------------------------------------------------------------------------------------------

pub fn seed(o: &SeedOptions, c: &Context) -> Notes {
    let mut out = Notes::new();
    if !valid_range(c) {
        return out;
    }
    let mut rng = Rng::new(c.seed);
    let lo = o.min_pitch.min(o.max_pitch).clamp(0, 127);
    let hi = o.max_pitch.max(o.min_pitch).clamp(0, 127);
    let mut keys = Vec::new();
    for k in lo..=hi {
        if in_scale(&c.scale, k) {
            keys.push(k);
        }
    }
    if keys.is_empty() {
        return out;
    }
    let d_lo = o.min_duration.min(o.max_duration);
    let d_hi = o.max_duration.max(o.min_duration);
    let v_lo = o.min_velocity.min(o.max_velocity).clamp(1, 127);
    let v_hi = o.max_velocity.max(o.min_velocity).clamp(1, 127);
    let voices = o.voices.clamp(1, 8);
    let density = (o.density as f64).clamp(0.0, 1.0);
    let grid = c.grid.max(1);
    let mut sounding: Vec<(i64, i32)> = Vec::new(); // (end, key)
    let mut t = c.from;
    while t < c.to {
        sounding.retain(|&(end, _)| end > t);
        while (sounding.len() as i32) < voices {
            // the k-th note at once (k = notes sounding) starts with chance density^(k + 1)
            if rng.unit() >= density.powf(sounding.len() as f64 + 1.0) {
                break;
            }
            let free: Vec<i32> = keys.iter().copied().filter(|k| !sounding.iter().any(|&(_, sk)| sk == *k)).collect();
            if free.is_empty() {
                break;
            }
            let key = free[rng.below(free.len() as i32) as usize];
            let d = d_lo as f64 + (d_hi - d_lo) as f64 * rng.unit();
            let length = (4.0 * PPQ as f64 * 2f64.powf(d)).round() as i64;
            let length = length.max(1);
            let velocity = v_lo + rng.below(v_hi - v_lo + 1);
            emit(&mut out, c, t, length, key, velocity_of(velocity));
            sounding.push((t + length, key));
        }
        t += grid;
    }
    out
}

// --- Shape -------------------------------------------------------------------------------------------------------

pub fn shape_at(o: &ShapeOptions, x: f64) -> f64 {
    let pos = x.clamp(0.0, 1.0) * (SHAPE_LEVEL_COUNT - 1) as f64;
    let i = (pos as i32).min(SHAPE_LEVEL_COUNT as i32 - 2);
    let f = pos - i as f64;
    (o.levels[i as usize] as f64 * (1.0 - f) + o.levels[i as usize + 1] as f64 * f).clamp(0.0, 1.0)
}

pub fn shape(o: &ShapeOptions, c: &Context) -> Notes {
    let mut out = Notes::new();
    if !valid_range(c) {
        return out;
    }
    let mut rng = Rng::new(c.seed);
    let lo = o.min_pitch.min(o.max_pitch).clamp(0, 127);
    let hi = o.max_pitch.max(o.min_pitch).clamp(0, 127);
    let step = if o.rate <= 0 { c.grid.max(1) } else { note_value_ticks(o.rate - 1) };
    let span = (c.to - c.from) as f64;
    let mut last_here = false; // the previous step made (or continued) a note
    let mut t = c.from;
    while t < c.to {
        // three draws every step, so one control's change leaves the others' choices where they were
        let tie_draw = rng.unit();
        let density_draw = rng.unit();
        let jitter_draw = rng.unit();
        if last_here && !out.is_empty() && tie_draw < o.tie as f64 {
            let n = out.last_mut().unwrap();
            n.length = (t + step).min(c.to) - n.start;
            t += step;
            continue;
        }
        last_here = density_draw < o.density.clamp(0.0, 1.0) as f64;
        if !last_here {
            t += step;
            continue;
        }
        let level = shape_at(o, (t - c.from) as f64 / span);
        let jitter = (2.0 * jitter_draw - 1.0) * o.jitter.clamp(0.0, 1.0) as f64 * (hi - lo) as f64 * 0.5;
        let key = nearest_in_scale(&c.scale, (lo as f64 + level * (hi - lo) as f64 + jitter).round() as i32, lo, hi);
        emit(&mut out, c, t, step, key, velocity_of(o.velocity));
        t += step;
    }
    out
}

// --- Stacks ------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChordBank {
    pub sets: Vec<RuleSet>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleSet {
    pub scale_size: i32,
    pub rules: Vec<Vec<i32>>,
}

impl ChordBank {
    // The rules for a scale of `scale_size` notes: that size's set, else the nearest smaller one, else the first.
    pub fn rules_for(&self, scale_size: i32) -> Option<&Vec<Vec<i32>>> {
        let mut best: Option<&RuleSet> = None;
        for s in &self.sets {
            if !s.rules.is_empty() && s.scale_size <= scale_size && best.map_or(true, |b| s.scale_size > b.scale_size) {
                best = Some(s);
            }
        }
        if best.is_none() {
            for s in &self.sets {
                if !s.rules.is_empty() {
                    return Some(&s.rules);
                }
            }
        }
        best.map(|b| &b.rules)
    }
}

pub fn lynx_chord_bank() -> &'static ChordBank {
    static BANK: OnceLock<ChordBank> = OnceLock::new();
    BANK.get_or_init(|| ChordBank {
        sets: vec![
            RuleSet {
                scale_size: 5, // pentatonic (major pentatonic C D E G A: degrees 0 1 2 3 4)
                rules: vec![
                    vec![0, 2, 3],     // the triad inside the scale (C E G)
                    vec![0, 3],        // a fifth
                    vec![0, 1, 3],     // sus2 (C D G)
                    vec![0, 2, 3, 4],  // sixth (C E G A)
                    vec![0, 3, 5],     // power chord with the octave
                    vec![0, 2, 4],     // C E A
                    vec![0, 1, 2, 3],  // cluster
                    vec![0, 2, 3, 5],  // triad and octave
                    vec![0, 3, 7],     // open: fifth and tenth
                    vec![0, 1, 3, 4],  // C D G A
                    vec![0, 2, 5],     // third and octave
                    vec![0, 1, 4],     // C D A
                    vec![0, 3, 6],     // stacked fifths
                    vec![0, 2, 3, 6],  // triad and ninth
                    vec![-5, 0, 2, 3], // the root below, then the triad
                    vec![0, 3, 6, 9],  // four stacked fifths
                ],
            },
            RuleSet {
                scale_size: 6, // hexatonic (whole tone, blues, augmented...)
                rules: vec![
                    vec![0, 2, 4],    // every other note
                    vec![0, 2, 4, 5],
                    vec![0, 1, 3],
                    vec![0, 3, 6], // root, middle, octave
                    vec![0, 3],
                    vec![0, 2, 4, 6], // and the octave
                    vec![0, 1, 4],
                    vec![0, 2, 3],
                    vec![0, 3, 5],
                    vec![0, 2, 5],
                    vec![0, 3, 8], // open
                    vec![0, 4, 8],
                    vec![0, 2, 4, 7],
                    vec![0, 1, 3, 5],
                    vec![-6, 0, 2, 4], // the root below
                    vec![0, 3, 6, 9],
                ],
            },
            RuleSet {
                scale_size: 7, // heptatonic (major, minor, the modes): stacked thirds are every other degree
                rules: vec![
                    vec![0, 2, 4],          // triad
                    vec![0, 2, 4, 6],       // seventh
                    vec![0, 1, 4],          // sus2
                    vec![0, 3, 4],          // sus4
                    vec![0, 4, 7],          // power chord with the octave
                    vec![0, 2, 4, 8],       // add9
                    vec![0, 2, 4, 5],       // sixth
                    vec![0, 2, 4, 6, 8],    // ninth
                    vec![0, 2, 6],          // shell seventh (no fifth)
                    vec![0, 4, 9],          // open: fifth and tenth
                    vec![0, 2, 4, 7],       // triad and octave
                    vec![0, 3, 6],          // quartal, three notes
                    vec![0, 3, 6, 9],       // quartal, four notes
                    vec![0, 2, 4, 6, 8, 10], // eleventh
                    vec![-7, 0, 2, 4],      // the root below, then the triad
                    vec![0, 4, 6, 9],       // open seventh: fifth, seventh, tenth
                ],
            },
        ],
    })
}

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&i| &hay[i..i + needle.len()] == needle)
}

// The matching ']' / '}' of the open bracket at `open`, skipping brackets inside strings.
fn matching(json: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut p = open;
    while p < json.len() {
        let ch = json[p];
        if in_string {
            if ch == b'\\' {
                p += 1;
            } else if ch == b'"' {
                in_string = false;
            }
            p += 1;
            continue;
        }
        if ch == b'"' {
            in_string = true;
        } else if ch == b'[' || ch == b'{' {
            depth += 1;
        } else if ch == b']' || ch == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(p);
            }
        }
        p += 1;
    }
    None
}

// C strtol's longest valid prefix: (value, end index; the start when no digits).
fn strtol_prefix(b: &[u8], mut i: usize) -> (i64, usize) {
    let start = i;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut sign = 1i64;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        if b[i] == b'-' {
            sign = -1;
        }
        i += 1;
    }
    let digits = i;
    let mut v: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v.saturating_mul(10).saturating_add((b[i] - b'0') as i64);
        i += 1;
    }
    if i == digits {
        return (0, start);
    }
    (v * sign, i)
}

pub fn read_chord_bank(json: &str, error: &mut String) -> Option<ChordBank> {
    // A small reader for the one layout: finds "chord_rulesets", then in each of its objects
    // "scale_cardinality" and "rules" (an array of integer arrays). Other members are skipped.
    let bytes = json.as_bytes();
    let mut bank = ChordBank::default();
    let Some(key) = find_sub(bytes, b"\"chord_rulesets\"") else {
        *error = "no chord_rulesets".to_string();
        return None;
    };
    let Some(i) = bytes[key..].iter().position(|&b| b == b'[').map(|p| p + key) else {
        *error = "chord_rulesets is not a list".to_string();
        return None;
    };
    let Some(list_end) = matching(bytes, i) else {
        *error = "chord_rulesets is not closed".to_string();
        return None;
    };
    let mut p = i + 1;
    while p < list_end {
        let Some(open) = bytes[p..].iter().position(|&b| b == b'{').map(|q| q + p) else { break };
        if open > list_end {
            break;
        }
        let Some(close) = matching(bytes, open) else { break };
        if close > list_end {
            break;
        }
        let object = &bytes[open..=close];
        p = close + 1;
        let mut set = RuleSet { scale_size: 0, rules: Vec::new() };
        if let Some(c) = find_sub(object, b"\"scale_cardinality\"") {
            set.scale_size = match object[c..].iter().position(|&b| b == b':') {
                Some(colon) => strtol_prefix(object, c + colon + 1).0 as i32,
                None => 0,
            };
        }
        let Some(r) = find_sub(object, b"\"rules\"") else { continue };
        if !(1..=24).contains(&set.scale_size) {
            continue;
        }
        let Some(rules_open) = object[r..].iter().position(|&b| b == b'[').map(|q| q + r) else { continue };
        // each inner [...] of integers is one rule
        let mut depth = 0i32;
        let mut rule: Vec<i32> = Vec::new();
        let mut q = rules_open;
        while q < object.len() {
            let ch = object[q];
            if ch == b'[' {
                depth += 1;
                if depth == 2 {
                    rule.clear();
                }
            } else if ch == b']' {
                if depth == 2 && !rule.is_empty() && set.rules.len() < 16 && rule.len() <= 12 {
                    set.rules.push(rule.clone());
                }
                depth -= 1;
                if depth == 0 {
                    break;
                }
            } else if depth == 2 && (ch == b'-' || ch.is_ascii_digit()) {
                let (v, end) = strtol_prefix(object, q);
                if end > q {
                    rule.push((v.clamp(-48, 48)) as i32);
                    q = end - 1;
                }
            }
            q += 1;
        }
        if !set.rules.is_empty() {
            bank.sets.push(set);
        }
    }
    if bank.sets.is_empty() {
        *error = "no rule set with rules".to_string();
        return None;
    }
    Some(bank)
}

// The key of scale degree `degree` (any integer) above `base` (the key of degree 0) in `steps`.
fn degree_key(base: i32, steps: &[i32], degree: i32) -> i32 {
    let n = steps.len() as i64;
    let degree = degree as i64;
    let octave = if degree >= 0 { degree / n } else { -((-degree + n - 1) / n) };
    let d = degree - octave * n;
    (base as i64 + octave * 12 + (steps[d as usize] - steps[0]) as i64) as i32
}

pub fn stack_root(chord: &StackChord, scale: &ScaleRef) -> i32 {
    if !scale.on() {
        return chord.root_pitch.clamp(0, 127);
    }
    let mut steps = scale.intervals.clone();
    steps.sort();
    let tonic = 12 * (chord.octave + 2) + ((scale.root % 12) + 12) % 12 + steps[0];
    degree_key(tonic, &steps, chord.root_degree).clamp(0, 127)
}

pub fn stack_keys(chord: &StackChord, scale: &ScaleRef, bank: &ChordBank) -> Vec<i32> {
    let mut steps = if scale.on() { scale.intervals.clone() } else { MAJOR_STEPS.to_vec() };
    steps.sort();
    steps.dedup();
    let rules = bank.rules_for(steps.len() as i32);
    let single = vec![0];
    let rule = match rules {
        Some(r) if !r.is_empty() => {
            let len = r.len() as i32;
            r[(((chord.rule % len) + len) % len) as usize].clone()
        }
        _ => single,
    };
    let (base, degree) = if scale.on() {
        (12 * (chord.octave + 2) + ((scale.root % 12) + 12) % 12 + steps[0], chord.root_degree)
    } else {
        (chord.root_pitch, 0) // the major scale on the root
    };
    let mut keys: Vec<i32> = rule.iter().map(|&r| degree_key(base, &steps, degree + r)).collect();
    keys.sort();
    keys.dedup();
    let count = chord.inversion.unsigned_abs();
    for _ in 0..count {
        if keys.len() <= 1 {
            break;
        }
        if chord.inversion > 0 {
            keys[0] += 12;
        } else {
            *keys.last_mut().unwrap() -= 12;
        }
        keys.sort();
    }
    for k in &mut keys {
        *k = (*k).clamp(0, 127);
    }
    keys.dedup();
    keys
}

pub fn stack_chord_name(chord: &StackChord, scale: &ScaleRef, bank: &ChordBank) -> String {
    let keys = stack_keys(chord, scale, bank);
    if keys.is_empty() {
        return String::new();
    }
    let root = stack_root(chord, scale);
    let mut pcs: Vec<i32> = keys.iter().map(|&k| ((k - root) % 12 + 12) % 12).collect();
    pcs.sort();
    pcs.dedup();
    const QUALITIES: &[(&[i32], &str)] = &[
        (&[0, 4, 7], ""),
        (&[0, 3, 7], "m"),
        (&[0, 3, 6], "dim"),
        (&[0, 4, 8], "aug"),
        (&[0, 2, 7], "sus2"),
        (&[0, 5, 7], "sus4"),
        (&[0, 7], "5"),
        (&[0, 4, 7, 10], "7"),
        (&[0, 4, 7, 11], "maj7"),
        (&[0, 3, 7, 10], "m7"),
        (&[0, 3, 6, 10], "m7b5"),
        (&[0, 3, 6, 9], "dim7"),
        (&[0, 4, 7, 9], "6"),
        (&[0, 3, 7, 9], "m6"),
        (&[0, 2, 4, 7], "add9"),
        (&[0, 2, 3, 7], "madd9"),
        (&[0, 2, 4, 7, 11], "maj9"),
        (&[0, 2, 3, 7, 10], "m9"),
        (&[0, 2, 4, 7, 10], "9"),
        (&[0, 4, 11], "maj7"),
        (&[0, 3, 10], "m7"),
        (&[0, 4, 10], "7"),
    ];
    let mut name = notenames::pitch_name_current(root);
    let known = QUALITIES.iter().find(|q| q.0 == pcs.as_slice());
    match known {
        Some(q) => name += q.1,
        None => name += &format!(" ({})", keys.len()),
    }
    if ((keys[0] - root) % 12 + 12) % 12 != 0 {
        name += "/";
        name += &notenames::pitch_name_current(keys[0]);
    }
    name
}

pub fn stacks(o: &StacksOptions, c: &Context, bank: &ChordBank) -> Notes {
    let mut out = Notes::new();
    if !valid_range(c) || o.sequence.is_empty() {
        return out;
    }
    let bar = Meter::new(c.beats_per_bar.max(1), meter_unit(c.beat_unit)).bar() as f64;
    let mut t = c.from;
    let mut i = 0usize;
    while t < c.to && i < 4096 {
        let chord = &o.sequence[i % o.sequence.len()];
        let length = TICKS_PER_STEP.max(((chord.duration as f64).clamp(0.0625, 64.0) * bar).round() as i64);
        let end = (t + length).min(c.to);
        let start = (t + (chord.offset as f64 * TICKS_PER_STEP as f64).round() as i64).clamp(c.from, end - 1);
        for k in stack_keys(chord, &c.scale, bank) {
            emit(&mut out, c, start, end - start, k, velocity_of(100));
        }
        t += length;
        i += 1;
    }
    out
}

// --- Euclidean ---------------------------------------------------------------------------------------------------

pub fn euclid(o: &EuclidOptions, c: &Context) -> Notes {
    let mut out = Notes::new();
    if !valid_range(c) {
        return out;
    }
    let steps = o.steps.clamp(1, 32);
    let step_ticks = note_value_ticks(o.division);
    let mut i: i64 = 0;
    let mut t = c.from;
    while t < c.to {
        if euclidean_hit(steps, o.density.clamp(0, steps), o.rotation, (i % steps as i64) as i32) {
            emit(&mut out, c, t, step_ticks, o.pitch, velocity_of(o.velocity));
        }
        t += step_ticks;
        i += 1;
    }
    out
}

// --- on a pattern ------------------------------------------------------------------------------------------------

pub fn generate(s: &Settings, c: &Context, bank: &ChordBank) -> Notes {
    match s.tool {
        t if t == Tool::Rhythm as i32 => rhythm(&s.rhythm_options, c),
        t if t == Tool::Seed as i32 => seed(&s.seed_options, c),
        t if t == Tool::Shape as i32 => shape(&s.shape_options, c),
        t if t == Tool::Stacks as i32 => stacks(&s.stacks_options, c, bank),
        t if t == Tool::Euclidean as i32 => euclid(&s.euclid_options, c),
        _ => Notes::new(),
    }
}

// The indices of `pattern`'s notes a generator replaces: those of `channel` that start in [from, to).
pub fn notes_in_range(pattern: &Pattern, channel: i32, from: i64, to: i64) -> Vec<i32> {
    let mut indices = Vec::new();
    for i in 0..pattern.notes.size() {
        let n = &pattern.notes[i];
        if n.channel == channel && n.start >= from && n.start < to {
            indices.push(i as i32);
        }
    }
    indices
}

// Replaces the notes at `indices` by `result` and returns the new notes' indices after sorting.
// (Miditools::replaceNotes; this crate cannot depend on `lynx-core-h`, which depends on it.)
fn replace_notes(pattern: &mut Pattern, indices: &[i32], result: &Notes) -> Vec<i32> {
    let mut doomed = indices.to_vec();
    doomed.sort();
    doomed.dedup();
    for &i in doomed.iter().rev() {
        if i >= 0 && (i as usize) < pattern.notes.size() {
            pattern.notes.erase(i as usize);
        }
    }
    for n in result {
        let mut n = n.clone();
        n.start = n.start.max(0);
        n.length = n.length.max(1);
        pattern.notes.push(n);
    }
    pattern.sort_notes();

    // the new notes' places after the sort: each result note takes the first equal note not yet taken
    let mut selection = Vec::new();
    let mut taken = vec![false; pattern.notes.size()];
    for n in result {
        let mut n = n.clone();
        n.start = n.start.max(0);
        n.length = n.length.max(1);
        for i in 0..pattern.notes.size() {
            if !taken[i] && pattern.notes.as_slice()[i] == n {
                taken[i] = true;
                selection.push(i as i32);
                break;
            }
        }
    }
    selection.sort();
    selection
}

pub fn write_generated(pattern: &mut Pattern, c: &Context, generated: &Notes) -> Vec<i32> {
    let mut notes = generated.clone();
    for n in &mut notes {
        n.channel = c.channel;
    }
    replace_notes(pattern, &notes_in_range(pattern, c.channel, c.from, c.to), &notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::midigen::{shape_preset, shape_preset_name, ShapePreset, NOTE_VALUE_COUNT};
    use std::collections::BTreeSet;

    fn bar(bars: i64) -> Context {
        Context { from: 0, to: bars * 4 * PPQ, channel: 0, grid: PPQ / 4, seed: 7, ..Default::default() }
    }

    fn a_minor() -> ScaleRef {
        ScaleRef { root: 9, intervals: vec![0, 2, 3, 5, 7, 8, 10] }
    }

    fn c_major() -> ScaleRef {
        ScaleRef { root: 0, intervals: vec![0, 2, 4, 5, 7, 9, 11] }
    }

    fn in_scale_ref(s: &ScaleRef, key: i32) -> bool {
        let pc = ((key - s.root) % 12 + 12) % 12;
        s.intervals.contains(&pc)
    }

    fn keys_of(notes: &Notes) -> Vec<i32> {
        notes.iter().map(|n| n.key).collect()
    }

    #[test]
    fn rhythm_patterns() {
        assert_eq!(rhythm_count(8, 4), 70);
        assert_eq!(rhythm_count(16, 8), 12870);
        assert_eq!(rhythm_count(32, 16), 601080390);
        assert_eq!(rhythm_count(8, 0), 1);
        // pattern 0 is the Euclidean rhythm; the order wraps at C(steps, density)
        assert_eq!(rhythm_hits(8, 4, 0), vec![0, 2, 4, 6]);
        assert_eq!(rhythm_hits(8, 3, 0), vec![0, 3, 6]);
        assert_eq!(rhythm_hits(8, 4, 70), rhythm_hits(8, 4, 0));
        assert_eq!(rhythm_hits(8, 4, -1), rhythm_hits(8, 4, 69));
        // pattern 1 swaps the last Euclidean hit for the first other step
        assert_eq!(rhythm_hits(8, 4, 1), vec![0, 1, 2, 4]);
        assert_eq!(rhythm_hits(8, 4, 14), vec![0, 2, 5, 7]); // Live's default Pattern 14 in LYNX's order: x.x..x.x
        // every pattern is a different set of `density` hits
        let mut seen: BTreeSet<Vec<i32>> = BTreeSet::new();
        for p in 0..70 {
            let h = rhythm_hits(8, 4, p);
            assert_eq!(h.len(), 4);
            assert!(h.windows(2).all(|w| w[0] <= w[1]));
            assert!(h[0] >= 0 && *h.last().unwrap() < 8);
            seen.insert(h);
        }
        assert_eq!(seen.len(), 70);
        assert!(rhythm_hits(8, 0, 5).is_empty());
        assert_eq!(rhythm_hits(8, 8, 0).len(), 8);
        assert_eq!(rhythm_hits(99, 2, 0).len(), 2);
    }

    #[test]
    fn rhythm_writes_the_pattern() {
        let o = RhythmOptions::default(); // 8 steps of 1/8, 4 hits, pattern 14, C1, accent every 4th hit
        let mut out = rhythm(&o, &bar(1));
        let hits = rhythm_hits(8, 4, 14);
        assert_eq!(out.len(), 4);
        for (i, n) in out.iter().enumerate() {
            assert_eq!(n.start, hits[i] as i64 * PPQ / 2);
            assert_eq!(n.length, PPQ / 2);
            assert_eq!(n.key, 36);
            assert_eq!(n.channel, 0);
            let wanted = if i == 0 { 127.0 } else { 100.0 } / 127.0;
            assert!((n.velocity - wanted).abs() < 1e-6); // hit 0 accented
        }
        // two bars: the pattern repeats; the accent counts hits on (hit 4 = the next bar's first)
        out = rhythm(&o, &bar(2));
        assert_eq!(out.len(), 8);
        assert_eq!(out[4].start, 4 * PPQ + hits[0] as i64 * PPQ / 2);
        assert_eq!(out[4].velocity, 1.0);
        assert!(out[5].velocity < 1.0);
        // offset 1: the second hit of each period
        let mut o = RhythmOptions::default();
        o.offset = 1;
        out = rhythm(&o, &bar(1));
        assert_eq!(out[1].velocity, 1.0);
        assert!(out[0].velocity < 1.0);
        o.offset = 0;
        o.period = 0; // no accents
        out = rhythm(&o, &bar(1));
        assert!(out.iter().all(|n| n.velocity < 1.0));
        // Shift rotates the steps later
        let mut o = RhythmOptions { pattern: 0, shift: 1, ..Default::default() };
        out = rhythm(&o, &bar(1));
        assert_eq!(keys_of(&out).len(), 4);
        assert_eq!(out[0].start, PPQ / 2);
        assert_eq!(out[3].start, 7 * PPQ / 2);
        o.shift = -1; // step 0 wraps to the end
        out = rhythm(&o, &bar(1));
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].start, PPQ / 2);
        assert_eq!(out.last().unwrap().start, 7 * PPQ / 2);
        // Split 50 %: every second hit as two half notes; Repetitions 3: three notes per hit
        let mut o = RhythmOptions { pattern: 0, split: 0.5, ..Default::default() };
        out = rhythm(&o, &bar(1));
        assert_eq!(out.len(), 6);
        assert_eq!(out[0].length, PPQ / 2);
        assert_eq!(out[1].length, PPQ / 4);
        assert_eq!(out[2].start, PPQ + PPQ / 4);
        o.split = 0.0;
        o.repetitions = 3;
        out = rhythm(&o, &bar(1));
        assert_eq!(out.len(), 12);
        assert_eq!(out[0].length, 160);
        assert_eq!(out[1].start, 160);
        assert_eq!(out[2].start, 320);
        assert_eq!(out[2].length, 160);
        // a range that is not whole patterns: notes are cut at its end
        let mut o = RhythmOptions { pattern: 0, ..Default::default() };
        let mut c = bar(1);
        c.from = 2 * PPQ;
        c.to = 2 * PPQ + PPQ / 2 + 100;
        out = rhythm(&o, &c);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].start, 2 * PPQ);
        assert_eq!(out[0].length, PPQ / 2);
        c.to = 2 * PPQ + 100;
        out = rhythm(&o, &c);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].length, 100);
        // an empty range or no hits: nothing
        o.density = 0;
        assert!(rhythm(&o, &bar(1)).is_empty());
        c.to = c.from;
        assert!(rhythm(&RhythmOptions::default(), &c).is_empty());
    }

    #[test]
    fn seed_random_notes() {
        let o = SeedOptions::default();
        let c = bar(4);
        let a = seed(&o, &c);
        let b = seed(&o, &c);
        assert!(!a.is_empty() && a == b); // the same seed: the same notes (a preview and its Generate agree)
        let mut other = c.clone();
        other.seed = 8;
        assert!(seed(&o, &other) != a);
        for n in &a {
            assert!(n.key >= 60 && n.key <= 84);
            assert!(n.length >= 60 && n.length <= PPQ / 2); // 1/64 … 1/8
            assert!(n.velocity >= 30.0 / 127.0 - 1e-6 && n.velocity <= 100.0 / 127.0 + 1e-6);
            assert_eq!(n.start % (PPQ / 4), 0); // on the grid, inside the range
            assert!(n.start + n.length <= c.to);
        }
        // never more than `voices` notes at once, and no key twice at once
        let o = SeedOptions { voices: 2, density: 1.0, min_duration: -2.0, max_duration: -2.0, ..Default::default() };
        let full = seed(&o, &c);
        let mut most = 0;
        let mut repeated = false;
        let mut t = 0;
        while t < c.to {
            let mut on: Vec<i32> = full.iter().filter(|n| n.start <= t && t < n.start + n.length).map(|n| n.key).collect();
            most = most.max(on.len() as i32);
            on.sort();
            repeated = repeated || on.windows(2).any(|w| w[0] == w[1]);
            t += PPQ / 8;
        }
        assert_eq!(most, 2);
        assert!(!repeated);
        assert_eq!(full.len(), 2 * 16); // at 100 % both voices are busy all the time: 2 notes per beat
        // the scale: only its keys
        let mut in_key = c.clone();
        in_key.scale = c_major();
        for n in seed(&SeedOptions::default(), &in_key) {
            assert!(in_scale_ref(&in_key.scale, n.key));
        }
        // density 0: nothing; a swapped range still works
        let o = SeedOptions { density: 0.0, ..Default::default() };
        assert!(seed(&o, &c).is_empty());
        let o = SeedOptions { min_pitch: 72, max_pitch: 70, ..Default::default() };
        for n in seed(&o, &c) {
            assert!(n.key >= 70 && n.key <= 72);
        }
    }

    #[test]
    fn shape_follows_the_levels() {
        // the presets: LYNX's formulas
        let up = shape_preset(ShapePreset::Up as i32);
        let arc = shape_preset(ShapePreset::ArcUp as i32);
        let arc_down = shape_preset(ShapePreset::ArcDown as i32);
        let bounce = shape_preset(ShapePreset::BounceDown as i32);
        let bounce_up = shape_preset(ShapePreset::BounceUp as i32);
        let flat = shape_preset(ShapePreset::Flat as i32);
        assert_eq!((up[0], up[20], up[5]), (0.0, 1.0, 0.25));
        assert!(arc[0] == 0.0 && arc[10] == 1.0 && arc[20] == 0.0 && arc_down[10] == 0.0 && arc_down[0] == 1.0);
        assert!(bounce[0] == 1.0 && bounce[20] == 0.0 && bounce[4] == 0.0 && bounce[8] > 0.5 && bounce_up[20] == 1.0);
        assert_eq!(bounce_up[0], 0.0);
        assert!(flat.iter().all(|&v| v == 0.5));
        assert_eq!(shape_preset_name(ShapePreset::Up as i32), "Up");
        assert_eq!(shape_preset_name(ShapePreset::BounceDown as i32), "Bounce Down");
        // the defaults (Up, Grid, C 60…84): one note per grid step, rising
        let o = ShapeOptions::default();
        assert_eq!(shape_at(&o, 0.0), 0.0);
        assert_eq!(shape_at(&o, 1.0), 1.0);
        assert!((shape_at(&o, 0.5) - 0.5).abs() < 1e-6);
        let mut out = shape(&o, &bar(1));
        assert_eq!(out.len(), 16);
        assert_eq!((out[0].key, out[0].start, out[0].length), (60, 0, PPQ / 4));
        assert_eq!(out[8].key, 72);
        assert!(out[15].key >= 82);
        assert!(out.windows(2).all(|w| w[0].key <= w[1].key));
        // Rate: a note value instead of the grid
        let mut o = ShapeOptions::default();
        o.rate = 1 + 7; // 1/8
        out = shape(&o, &bar(1));
        assert_eq!(out.len(), 8);
        assert_eq!((out[1].start, out[1].length), (PPQ / 2, PPQ / 2));
        o.rate = 0;
        // Tie 100 %: one note over the whole range; Density 0: none
        o.tie = 1.0;
        out = shape(&o, &bar(1));
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].length, out[0].key), (4 * PPQ, 60));
        o.tie = 0.0;
        o.density = 0.0;
        assert!(shape(&o, &bar(1)).is_empty());
        // Density 50 %: some steps empty, deterministic for a seed
        o.density = 0.5;
        out = shape(&o, &bar(4));
        assert!(out.len() > 10 && out.len() < 54);
        assert_eq!(out, shape(&o, &bar(4)));
        // Jitter moves keys within the range; the scale snaps them
        let mut o = ShapeOptions::default();
        o.jitter = 1.0;
        out = shape(&o, &bar(2));
        let mut moved = false;
        for n in &out {
            assert!(n.key >= 60 && n.key <= 84);
            moved = moved || n.key != (60.0 + shape_at(&o, n.start as f64 / (8.0 * PPQ as f64)) * 24.0).round() as i32;
        }
        assert!(moved);
        o.jitter = 0.0;
        let mut keyed = bar(1);
        keyed.scale = a_minor();
        for n in shape(&o, &keyed) {
            assert!(in_scale_ref(&keyed.scale, n.key) && n.key >= 60 && n.key <= 84);
        }
        // custom levels
        let mut o = ShapeOptions::default();
        o.preset = ShapePreset::Custom as i32;
        o.levels.fill(0.0);
        o.levels[20] = 1.0;
        assert!((shape_at(&o, 0.975) - 0.5).abs() < 1e-6);
        assert_eq!(shape_at(&o, 0.9), 0.0);
    }

    #[test]
    fn stacks_chords() {
        let bank = lynx_chord_bank();
        assert_eq!(bank.sets.len(), 3);
        for s in &bank.sets {
            assert!((s.scale_size == 5 || s.scale_size == 6 || s.scale_size == 7) && s.rules.len() == 16);
        }
        assert_eq!(bank.rules_for(7), Some(&bank.sets[2].rules));
        assert_eq!(bank.rules_for(8), Some(&bank.sets[2].rules));
        assert_eq!(bank.rules_for(5), Some(&bank.sets[0].rules));
        assert_eq!(bank.rules_for(3), Some(&bank.sets[0].rules)); // smaller than any: the first
        // the default chord without a key: C (60) major triad, one bar
        let o = StacksOptions::default();
        let none = ScaleRef::default();
        assert_eq!(stack_keys(&o.sequence[0], &none, bank), vec![60, 64, 67]);
        assert_eq!(stack_root(&o.sequence[0], &none), 60);
        assert_eq!(stack_chord_name(&o.sequence[0], &none, bank), "C");
        let out = stacks(&o, &bar(2), bank);
        assert_eq!(out.len(), 6);
        assert_eq!(out[0].length, 4 * PPQ);
        assert_eq!(out[3].start, 4 * PPQ); // the sequence repeats
        // in A minor: degree 0 octave 3 = A (69), the triad A C E; rule 1 = the seventh; inversions
        let am = a_minor();
        let mut chord = o.sequence[0].clone();
        assert_eq!(stack_root(&chord, &am), 69);
        assert_eq!(stack_keys(&chord, &am, bank), vec![69, 72, 76]);
        assert_eq!(stack_chord_name(&chord, &am, bank), "Am");
        chord.rule = 1;
        assert_eq!(stack_keys(&chord, &am, bank), vec![69, 72, 76, 79]);
        assert_eq!(stack_chord_name(&chord, &am, bank), "Am7");
        chord.rule = 0;
        chord.inversion = 1;
        assert_eq!(stack_keys(&chord, &am, bank), vec![72, 76, 81]);
        assert_eq!(stack_chord_name(&chord, &am, bank), "Am/C");
        chord.inversion = -1;
        assert_eq!(stack_keys(&chord, &am, bank), vec![64, 69, 72]);
        chord.inversion = 0;
        chord.root_degree = 2; // C major in A minor
        assert_eq!(stack_keys(&chord, &am, bank), vec![72, 76, 79]);
        assert_eq!(stack_chord_name(&chord, &am, bank), "C");
        chord.root_degree = 4; // E minor
        assert_eq!(stack_chord_name(&chord, &am, bank), "Em");
        chord.root_degree = -1; // G below A
        assert_eq!(stack_root(&chord, &am), 67);
        chord.root_degree = 0;
        chord.rule = 3; // sus4
        assert_eq!(stack_chord_name(&chord, &am, bank), "Asus4");
        // a sequence: two half-bar chords; offset 2 sixteenths starts the second later and keeps its end
        let mut o = StacksOptions::default();
        o.sequence = vec![StackChord::default(), StackChord::default()];
        o.sequence[0].duration = 0.5;
        o.sequence[1].duration = 0.5;
        o.sequence[1].root_pitch = 67;
        o.sequence[1].offset = 2.0;
        let out = stacks(&o, &bar(1), bank);
        assert_eq!(out.len(), 6);
        assert_eq!((out[0].start, out[0].length), (0, 2 * PPQ));
        assert_eq!(out[3].key, 67);
        assert_eq!(out[3].start, 2 * PPQ + PPQ / 2);
        assert_eq!(out[3].start + out[3].length, 4 * PPQ);
        assert_eq!(stacks(&o, &bar(2), bank).len(), 12); // two bars: the sequence again
        // a negative offset never starts before the range
        o.sequence = vec![StackChord::default()];
        o.sequence[0].offset = -4.0;
        let out = stacks(&o, &bar(1), bank);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].start, 0);
    }

    #[test]
    fn stacks_user_chord_bank() {
        // the layout of a user's .stacks file (LYNX's own test content, not Live's bank)
        let json = r#"{ "name": "test", "chord_rulesets": [
            { "scale_cardinality": 7, "rules": [ [0, 2, 4, 6, 8], [0, 4] ] },
            { "scale_cardinality": 12, "other": "x", "rules": [ [0, 4, 7], [0, -12, 7] ] },
            { "scale_cardinality": 5, "rules": [] } ] }"#;
        let mut error = String::new();
        let bank = read_chord_bank(json, &mut error);
        assert!(bank.is_some());
        let bank = bank.unwrap();
        assert_eq!(bank.sets.len(), 2);
        assert_eq!((bank.sets[0].scale_size, bank.sets[1].scale_size), (7, 12));
        assert_eq!(bank.sets[0].rules, vec![vec![0, 2, 4, 6, 8], vec![0, 4]]);
        assert_eq!(bank.sets[1].rules[1], vec![0, -12, 7]);
        let mut c = StackChord::default();
        assert_eq!(stack_keys(&c, &ScaleRef::default(), &bank), vec![60, 64, 67, 71, 74]); // C major 9
        c.rule = 1;
        assert_eq!(stack_keys(&c, &ScaleRef::default(), &bank), vec![60, 67]);
        c.rule = 2; // past the rules: wraps
        assert_eq!(stack_keys(&c, &ScaleRef::default(), &bank).len(), 5);
        assert!(read_chord_bank("{}", &mut error).is_none() && !error.is_empty());
        assert!(read_chord_bank(r#"{"chord_rulesets": [ {"scale_cardinality": 7, "rules": [] } ]}"#, &mut error).is_none());
        assert!(read_chord_bank("not json at all", &mut error).is_none());
    }

    #[test]
    fn euclid_and_generate() {
        let mut e = EuclidOptions::default(); // 16 steps, 8 hits of 1/16
        let mut out = euclid(&e, &bar(1));
        assert_eq!(out.len(), 8);
        assert_eq!(out[1].start, PPQ / 2);
        assert_eq!(out[0].length, PPQ / 4);
        assert_eq!(out[0].key, 36);
        e.density = 5;
        e.rotation = 0;
        out = euclid(&e, &bar(1));
        assert_eq!(out.len(), 5);
        for n in &out {
            assert!(euclidean_hit(16, 5, 0, (n.start / (PPQ / 4)) as i32));
        }
        // the chooser's tool runs
        let mut s = Settings::default();
        s.tool = Tool::Shape as i32;
        assert_eq!(generate(&s, &bar(1), lynx_chord_bank()), shape(&s.shape_options, &bar(1)));
        s.tool = Tool::Stacks as i32;
        assert_eq!(generate(&s, &bar(1), lynx_chord_bank()).len(), 3);
        s.tool = 99;
        assert!(generate(&s, &bar(1), lynx_chord_bank()).is_empty());
    }

    #[test]
    fn generate_replaces_the_range() {
        let mut p = Pattern::default();
        let add = |p: &mut Pattern, start: i64, channel: i32, key: i32| {
            let mut n = Note::default();
            n.start = start;
            n.length = PPQ / 4;
            n.channel = channel;
            n.key = key;
            p.notes.push(n);
        };
        add(&mut p, 0, 0, 50); // in the range: replaced
        add(&mut p, PPQ, 0, 51); // in the range: replaced
        add(&mut p, PPQ, 1, 52); // another channel: stays
        add(&mut p, 4 * PPQ, 0, 53); // after the range: stays
        add(&mut p, PPQ / 2 - 1, 0, 54); // before the range (from = ppq / 2): stays, even though it reaches into it
        p.sort_notes();
        let mut c = Context::default();
        c.from = PPQ / 2;
        c.to = 4 * PPQ;
        c.channel = 0;
        assert_eq!(notes_in_range(&p, 0, c.from, c.to).len(), 1);
        c.from = 0;
        assert_eq!(notes_in_range(&p, 0, c.from, c.to).len(), 3);
        c.from = PPQ / 2;
        let r = RhythmOptions { pattern: 0, ..Default::default() };
        let mut made = rhythm(&r, &c);
        for n in &mut made {
            n.channel = 5; // (writeGenerated gives them the context's channel)
        }
        let indices = write_generated(&mut p, &c, &made);
        assert_eq!(indices.len(), made.len());
        let kept = p.notes.iter().filter(|n| [50, 52, 53, 54].contains(&n.key)).count();
        assert_eq!(kept, 4);
        assert_eq!(p.notes.size(), 4 + made.len());
        assert_eq!(made.len(), 4);
        for i in indices {
            assert!(i >= 0 && (i as usize) < p.notes.size());
            assert_eq!((p.notes[i as usize].key, p.notes[i as usize].channel), (36, 0));
        }
        assert!(p.notes.iter().all(|n| n.key != 51));
    }

    // Edge clamps of the pure helpers (MidiGenerate.cpp / NoteTools.cpp formulas)
    #[test]
    fn generator_edge_clamps() {
        assert_eq!(rhythm_count(0, 0), 1);
        assert_eq!(rhythm_count(-5, 3), 1);
        assert_eq!(rhythm_count(8, 99), 1);
        assert_eq!(rhythm_count(8, -1), 1);
        assert_eq!(rhythm_hits(0, 1, 0), vec![0]);
        assert!(rhythm_hits(8, 99, 0).len() == 8);

        let o = ShapeOptions::default(); // the Up preset: levels 0..1
        assert_eq!(shape_at(&o, -0.5), 0.0);
        assert_eq!(shape_at(&o, 1.5), 1.0);
        let loud = ShapeOptions { levels: [2.0; SHAPE_LEVEL_COUNT], ..Default::default() };
        assert_eq!(shape_at(&loud, 0.37), 1.0);
        let quiet = ShapeOptions { levels: [-1.0; SHAPE_LEVEL_COUNT], ..Default::default() };
        assert_eq!(shape_at(&quiet, 0.37), 0.0);

        for s in 0..16 {
            assert_eq!(euclidean_hit(16, 5, 17, s), euclidean_hit(16, 5, 1, s));
            assert_eq!(euclidean_hit(16, 5, -15, s), euclidean_hit(16, 5, 1, s));
        }
        assert_eq!(euclidean_hit(16, 5, 0, -1), euclidean_hit(16, 5, -1, 0));
        assert!((0..4).all(|s| euclidean_hit(4, 99, 0, s)));
        assert!(!euclidean_hit(0, 5, 0, 0) && !euclidean_hit(16, 0, 0, 0) && !euclidean_hit(16, -3, 0, 0));
    }

    #[test]
    fn read_chord_bank_errors_and_limits() {
        let mut error = String::new();
        assert!(read_chord_bank("{}", &mut error).is_none() && error == "no chord_rulesets");
        assert!(read_chord_bank(r#"{"chord_rulesets": }"#, &mut error).is_none() && error == "chord_rulesets is not a list");
        assert!(read_chord_bank(r#"{"chord_rulesets": [ {"scale_cardinality": 7, "rules": [[0]] }"#, &mut error).is_none() && error == "chord_rulesets is not closed");
        for json in [
            r#"{"chord_rulesets": [{"scale_cardinality": 25, "rules": [[0]]}]}"#,
            r#"{"chord_rulesets": [{"scale_cardinality": 0, "rules": [[0]]}]}"#,
            r#"{"chord_rulesets": [{"rules": [[0]]}]}"#,
        ] {
            assert!(read_chord_bank(json, &mut error).is_none() && error == "no rule set with rules", "{json}");
        }

        let rules: Vec<String> = (0..17).map(|i| format!("[{i}]")).collect();
        let json = format!(r#"{{"chord_rulesets": [{{"scale_cardinality": 7, "rules": [{}]}}]}}"#, rules.join(","));
        let bank = read_chord_bank(&json, &mut error).unwrap();
        assert_eq!(bank.sets[0].rules.len(), 16); // capped at 16 rules

        // a rule of more than 12 notes is dropped; values clamp to -48..48 like strtol+clamp
        let json = r#"{"chord_rulesets": [{"scale_cardinality": 7, "rules": [[0,1,2,3,4,5,6,7,8,9,10,11,12], [999, -999, 999999999999999999999999]]}]}"#;
        let bank = read_chord_bank(json, &mut error).unwrap();
        assert_eq!(bank.sets[0].rules, vec![vec![48, -48, 48]]);

        // brackets and an escaped quote inside a string do not end the object early
        let json = r#"{"chord_rulesets": [{"name": "a]{[\"b", "scale_cardinality": 7, "rules": [[0, 2, 4]]}]}"#;
        let bank = read_chord_bank(json, &mut error).unwrap();
        assert_eq!(bank.sets[0].rules, vec![vec![0, 2, 4]]);
    }

    #[test]
    fn stack_keys_inversion_cycles_and_root_clamps() {
        let bank = lynx_chord_bank();
        let chord = |inversion: i32| StackChord { inversion, ..Default::default() };
        assert_eq!(stack_keys(&chord(3), &ScaleRef::default(), bank), vec![72, 76, 79]); // a full turn up
        assert_eq!(stack_keys(&chord(5), &ScaleRef::default(), bank), vec![79, 84, 88]);
        assert_eq!(stack_keys(&chord(-1), &ScaleRef::default(), bank), vec![55, 60, 64]);
        assert_eq!(stack_keys(&chord(-4), &ScaleRef::default(), bank), vec![43, 48, 52]);

        // the rule index wraps (negative counts from the end of the bank's rules)
        let at = |rule: i32| stack_keys(&StackChord { rule, ..Default::default() }, &ScaleRef::default(), bank);
        assert_eq!(at(16), at(0));
        assert_eq!(at(-1), at(15));

        // keys clamp into 0..127 and dedupe after clamping
        let high = StackChord { root_pitch: 200, ..Default::default() };
        assert_eq!(stack_root(&high, &ScaleRef::default()), 127);
        assert_eq!(stack_keys(&high, &ScaleRef::default(), bank), vec![127]);
        let low = StackChord { root_pitch: -10, ..Default::default() };
        assert_eq!(stack_root(&low, &ScaleRef::default()), 0);
        assert_eq!(stack_keys(&low, &ScaleRef::default(), bank), vec![0]);
    }

    fn notes_line(name: &str, notes: &Notes) -> String {
        let mut s = format!("{} {}:", name, notes.len());
        for n in notes {
            s.push_str(&format!(" {}/{}/{}/{:.9}/{}", n.start, n.length, n.key, n.velocity as f64, n.channel));
        }
        s.push('\n');
        s
    }

    // The exact notes the C++ build makes for the defaults (dumped from core/MidiGenerate.cpp):
    // start/length/key/velocity/channel of every note. `seed` uses the C++ Rng (splitmix32).
    #[test]
    fn defaults_match_the_cpp_oracle() {
        const CPP: &str = concat!(
            "seed 41: 0/167/71/0.692913413/0 1680/86/60/0.401574790/0 1920/135/72/0.669291317/0 1920/321/79/0.251968503/0 1920/436/80/0.401574790/0 2400/96/72/0.755905509/0 2640/470/65/0.322834641/0 3120/74/81/0.251968503/0 3600/325/67/0.496062994/0 3600/214/65/0.322834641/0 4080/185/61/0.362204731/0 4080/72/71/0.259842515/0 4560/73/60/0.669291317/0 4800/113/75/0.582677186/0 4800/337/71/0.401574790/0 5280/187/84/0.708661437/0 5280/115/61/0.637795269/0 5760/69/74/0.480314970/0 5760/174/69/0.299212605/0 6000/212/67/0.582677186/0 6480/157/69/0.362204731/0 6960/73/61/0.346456707/0 7920/64/84/0.377952754/0 8160/273/69/0.322834641/0 8160/64/82/0.409448832/0 8640/322/61/0.259842515/0 10320/61/76/0.346456707/0 10560/211/72/0.748031497/0 10800/75/81/0.259842515/0 11040/197/73/0.535433054/0 11520/255/75/0.425196856/0 11760/122/63/0.732283473/0 12000/108/61/0.480314970/0 12720/66/70/0.307086617/0 13440/225/70/0.677165329/0 13920/164/65/0.503937006/0 13920/119/76/0.291338593/0 13920/246/78/0.763779521/0 14400/124/62/0.275590539/0 14400/294/66/0.598425210/0 14640/335/82/0.409448832/0\n",
            "shape 32: 0/240/60/0.787401557/0 240/240/61/0.787401557/0 480/240/62/0.787401557/0 720/240/62/0.787401557/0 960/240/63/0.787401557/0 1200/240/64/0.787401557/0 1440/240/65/0.787401557/0 1680/240/65/0.787401557/0 1920/240/66/0.787401557/0 2160/240/67/0.787401557/0 2400/240/68/0.787401557/0 2640/240/68/0.787401557/0 2880/240/69/0.787401557/0 3120/240/70/0.787401557/0 3360/240/70/0.787401557/0 3600/240/71/0.787401557/0 3840/240/72/0.787401557/0 4080/240/73/0.787401557/0 4320/240/74/0.787401557/0 4560/240/74/0.787401557/0 4800/240/75/0.787401557/0 5040/240/76/0.787401557/0 5280/240/76/0.787401557/0 5520/240/77/0.787401557/0 5760/240/78/0.787401557/0 6000/240/79/0.787401557/0 6240/240/80/0.787401557/0 6480/240/80/0.787401557/0 6720/240/81/0.787401557/0 6960/240/82/0.787401557/0 7200/240/82/0.787401557/0 7440/240/83/0.787401557/0\n",
            "stacks 6: 0/3840/60/0.787401557/0 0/3840/64/0.787401557/0 0/3840/67/0.787401557/0 3840/3840/60/0.787401557/0 3840/3840/64/0.787401557/0 3840/3840/67/0.787401557/0\n",
            "euclid 8: 0/240/36/0.787401557/0 480/240/36/0.787401557/0 960/240/36/0.787401557/0 1440/240/36/0.787401557/0 1920/240/36/0.787401557/0 2400/240/36/0.787401557/0 2880/240/36/0.787401557/0 3360/240/36/0.787401557/0\n",
            "rhythm 8: 0/480/36/1.000000000/0 960/480/36/0.787401557/0 2400/480/36/0.787401557/0 3360/480/36/0.787401557/0 3840/480/36/1.000000000/0 4800/480/36/0.787401557/0 6240/480/36/0.787401557/0 7200/480/36/0.787401557/0\n",
            "chordname C\n",
        );
        let rust = [
            notes_line("seed", &seed(&SeedOptions::default(), &bar(4))),
            notes_line("shape", &shape(&ShapeOptions::default(), &bar(2))),
            notes_line("stacks", &stacks(&StacksOptions::default(), &bar(2), lynx_chord_bank())),
            notes_line("euclid", &euclid(&EuclidOptions::default(), &bar(1))),
            notes_line("rhythm", &rhythm(&RhythmOptions::default(), &bar(2))),
            format!("chordname {}\n", stack_chord_name(&StackChord::default(), &ScaleRef::default(), lynx_chord_bank())),
        ]
        .concat();
        assert_eq!(rust, CPP);
    }

    // MidiGenerate.cpp rhythm: Split at both ends, Repetitions 1..8, Shift wraps, accents count hits.
    #[test]
    fn rhythm_split_accent_and_shift_edges() {
        let c = bar(1);
        let base = RhythmOptions { pattern: 0, ..Default::default() }; // 8 steps, 4 hits, 1/8
        let plain = rhythm(&RhythmOptions { split: 0.0, repetitions: 1, ..base.clone() }, &c);
        assert_eq!(plain.len(), 4);
        let all_split = rhythm(&RhythmOptions { split: 1.0, repetitions: 1, ..base.clone() }, &c);
        assert_eq!(all_split.len(), 8); // every hit is two notes
        assert_eq!(rhythm(&RhythmOptions { repetitions: 0, ..base.clone() }, &c), plain);
        assert_eq!(rhythm(&RhythmOptions { repetitions: 99, ..base.clone() }, &c), rhythm(&RhythmOptions { repetitions: 8, ..base.clone() }, &c));
        assert_eq!(rhythm(&RhythmOptions { shift: 9, ..base.clone() }, &c), rhythm(&RhythmOptions { shift: 1, ..base.clone() }, &c));
        assert_eq!(rhythm_count(99, 2), rhythm_count(32, 2));
        assert_eq!(rhythm_hits(99, 2, 5), rhythm_hits(32, 2, 5));
        // the accent counter runs over the hits: offset -1 accents the 4th of a period of 4
        let o = RhythmOptions { pattern: 0, period: 4, offset: -1, ..Default::default() };
        let out = rhythm(&o, &c);
        let loud: Vec<usize> = out.iter().enumerate().filter(|(_, n)| n.velocity == 1.0).map(|(i, _)| i).collect();
        assert_eq!(loud, vec![3]);
    }

    // MidiGenerate.cpp seed: Voices clamps, an extreme Duration still makes length 1, an empty scale none.
    #[test]
    fn seed_clamps_voices_duration_and_scale() {
        let c = bar(1);
        assert_eq!(seed(&SeedOptions { voices: 0, ..Default::default() }, &c), seed(&SeedOptions { voices: 1, ..Default::default() }, &c));
        assert_eq!(seed(&SeedOptions { voices: 99, ..Default::default() }, &c), seed(&SeedOptions { voices: 8, ..Default::default() }, &c));
        let tiny = SeedOptions { density: 1.0, voices: 1, min_duration: -80.0, max_duration: -80.0, ..Default::default() };
        let out = seed(&tiny, &c);
        assert!(!out.is_empty());
        assert!(out.iter().all(|n| n.length == 1));
        let mut none = c.clone();
        none.scale = ScaleRef { root: 0, intervals: vec![1] };
        let narrow = SeedOptions { min_pitch: 60, max_pitch: 60, ..Default::default() };
        assert!(seed(&narrow, &none).is_empty());
    }

    // MidiGenerate.cpp shape: a tie never starts a note, it stops at the range's end, and
    // nearestInScale breaks a tie downwards.
    #[test]
    fn shape_tie_needs_a_note_and_ends_at_the_range() {
        let o = ShapeOptions { tie: 1.0, density: 0.0, ..Default::default() };
        assert!(shape(&o, &bar(1)).is_empty());
        let o = ShapeOptions { tie: 1.0, ..Default::default() };
        let mut c = bar(1);
        c.to = 2 * PPQ + 100; // not a whole step
        let out = shape(&o, &c);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].length, 2 * PPQ + 100);
        // level 3/127 on 0..127 is key 3: the scale {0, 6} is 3 away on both sides, so 0 wins
        let mut o = ShapeOptions::default();
        o.levels = [3.0 / 127.0; SHAPE_LEVEL_COUNT];
        o.min_pitch = 0;
        o.max_pitch = 127;
        let mut c = bar(1);
        c.scale = ScaleRef { root: 0, intervals: vec![0, 6] };
        assert_eq!(shape(&o, &c)[0].key, 0);
    }

    // MidiGenerate.cpp degreeKey / stackRoot: degrees wrap whole octaves, the tonic is steps[0],
    // and the octave clamps into 0..127.
    #[test]
    fn stack_degrees_wrap_and_the_octave_clamps() {
        let am = a_minor();
        let root = StackChord::default();
        let d0 = stack_root(&root, &am);
        assert_eq!(d0, 69);
        assert_eq!(stack_root(&StackChord { root_degree: 7, ..root.clone() }, &am), d0 + 12);
        assert_eq!(stack_root(&StackChord { root_degree: -7, ..root.clone() }, &am), d0 - 12);
        let shifted = ScaleRef { root: 0, intervals: vec![2, 4, 5] };
        assert_eq!(stack_root(&root, &shifted), 62); // 12 * 5 + 0 + 2
        assert_eq!(stack_root(&StackChord { octave: 8, ..root.clone() }, &am), 127);
        assert_eq!(stack_root(&StackChord { octave: -3, ..root.clone() }, &am), 0);
    }

    // MidiGenerate.cpp stackKeys: duplicate scale steps collapse before the rule set is chosen,
    // and stackChordName names an unknown set by its note count.
    #[test]
    fn stack_keys_dedupes_the_scale_and_names_unknown_chords() {
        let bank = lynx_chord_bank();
        let root = StackChord::default();
        let dup = ScaleRef { root: 0, intervals: vec![0, 0, 4, 7] };
        assert_eq!(stack_keys(&root, &dup, &bank), vec![60, 67, 72]);
        let custom = ChordBank { sets: vec![RuleSet { scale_size: 7, rules: vec![vec![0, 1]] }] };
        assert_eq!(stack_chord_name(&root, &ScaleRef::default(), &custom), "C (2)");
        let empty = ChordBank { sets: vec![RuleSet { scale_size: 7, rules: vec![vec![]] }] };
        assert_eq!(stack_chord_name(&root, &ScaleRef::default(), &empty), "");
    }

    // MidiGenerate.cpp readChordBank: strtol's prefixes, adjacent numbers, a missing value and
    // an unterminated string.
    #[test]
    fn read_chord_bank_prefixes_and_adjacent_numbers() {
        let mut error = String::new();
        let json = r#"{"chord_rulesets": [{"scale_cardinality": 7abc, "rules": [[1-2+3]]}]}"#;
        let bank = read_chord_bank(json, &mut error).unwrap();
        assert_eq!(bank.sets[0].scale_size, 7);
        assert_eq!(bank.sets[0].rules, vec![vec![1, -2, 3]]);
        // no colon after the key: the next colon is "rules"": the value is not a number, so 0
        let json = r#"{"chord_rulesets": [{"scale_cardinality" 7, "rules": [[0]]}]}"#;
        assert!(read_chord_bank(json, &mut error).is_none() && error == "no rule set with rules");
        for size in [1, 24] {
            let json = format!(r#"{{"chord_rulesets": [{{"scale_cardinality": {size}, "rules": [[0]]}}]}}"#);
            assert_eq!(read_chord_bank(&json, &mut error).unwrap().sets[0].scale_size, size);
        }
        let json = r#"{"chord_rulesets": [ {"name": "oops }"#;
        assert!(read_chord_bank(json, &mut error).is_none() && error == "chord_rulesets is not closed");
    }

    // MidiGenerate.cpp stacks: an empty sequence, an empty range, and the offset / duration clamps.
    #[test]
    fn stacks_empty_sequence_and_offset_clamp() {
        let bank = lynx_chord_bank();
        let o = StacksOptions { sequence: Vec::new(), ..Default::default() };
        assert!(stacks(&o, &bar(1), &bank).is_empty());
        let mut c = bar(1);
        c.to = c.from;
        assert!(stacks(&StacksOptions::default(), &c, &bank).is_empty());
        let o = StacksOptions { sequence: vec![StackChord { offset: 1000.0, ..Default::default() }], ..Default::default() };
        let out = stacks(&o, &bar(1), &bank);
        assert_eq!(out.len(), 3);
        assert!(out.iter().all(|n| n.start == 4 * PPQ - 1 && n.length == 1));
        let o = StacksOptions { sequence: vec![StackChord { duration: 1000.0, ..Default::default() }], ..Default::default() };
        let out = stacks(&o, &bar(1), &bank);
        assert_eq!(out.len(), 3);
        assert!(out.iter().all(|n| n.length == 4 * PPQ)); // clamped to 64 bars, then cut at the range
    }

    // MidiGenerate.cpp stacks: the loop stops at 4096 chords, whatever the range.
    #[test]
    fn stacks_stop_after_4096_chords() {
        let bank = lynx_chord_bank();
        let o = StacksOptions { sequence: vec![StackChord { duration: 0.0625, ..Default::default() }], ..Default::default() };
        let out = stacks(&o, &bar(300), &bank); // 300 bars of the shortest chord: more than 4096 fit
        assert_eq!(out.len(), 4096 * 3);
        assert_eq!(out.last().unwrap().start, 4095 * TICKS_PER_STEP);
    }

    // MidiGenerate.cpp euclid: steps, density and rotation are clamped by the hit test.
    #[test]
    fn euclid_clamps_steps_density_and_rotation() {
        let c = bar(1);
        let one_step = euclid(&EuclidOptions { steps: 0, ..Default::default() }, &c); // one step: every 1/16 hits
        assert_eq!(one_step.len(), 16);
        assert!(one_step.iter().all(|n| n.key == 36 && n.length == PPQ / 4));
        assert!(euclid(&EuclidOptions { density: -5, ..Default::default() }, &c).is_empty());
        assert_eq!(euclid(&EuclidOptions { density: 99, ..Default::default() }, &c).len(), 16); // more than the steps
        let a = EuclidOptions { density: 5, rotation: 1, ..Default::default() };
        let b = EuclidOptions { rotation: -15, ..a.clone() }; // the same step of 16
        assert_eq!(euclid(&a, &c), euclid(&b, &c));
        let tiny = euclid(&EuclidOptions { division: -3, ..Default::default() }, &c); // clamps to 1/64T
        assert_eq!(tiny[0].length, 40);
    }

    // MidiGenerate.cpp stackKeys: the inversion runs before the key clamp, so clamped
    // duplicates merge, and a one-note chord keeps its note whatever the inversion.
    #[test]
    fn stack_inversions_dedupe_after_the_clamp() {
        let bank = lynx_chord_bank();
        let high = StackChord { root_pitch: 120, inversion: 1, ..Default::default() };
        assert_eq!(stack_keys(&high, &ScaleRef::default(), bank), vec![124, 127]);
        let single = ChordBank { sets: vec![RuleSet { scale_size: 7, rules: vec![vec![0]] }] };
        for inversion in [5, -5] {
            let chord = StackChord { inversion, ..Default::default() };
            assert_eq!(stack_keys(&chord, &ScaleRef::default(), &single), vec![60]);
        }
    }

    // MidiGenerate.cpp shape: Rate's note values clamp, and a scale with no key inside
    // the pitch range keeps the key.
    #[test]
    fn shape_rate_boundaries_and_a_scale_outside_the_range() {
        let mut o = ShapeOptions::default();
        o.rate = NOTE_VALUE_COUNT as i32; // the last note value: a whole note
        let out = shape(&o, &bar(1));
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].start, out[0].length, out[0].key), (0, 4 * PPQ, 60));
        o.rate = 99; // clamps to the same
        assert_eq!(shape(&o, &bar(1)).len(), 1);

        let mut o = ShapeOptions::default();
        o.levels = [0.5; SHAPE_LEVEL_COUNT];
        o.min_pitch = 1;
        o.max_pitch = 11;
        let mut c = bar(1);
        c.scale = ScaleRef { root: 0, intervals: vec![0] };
        assert_eq!(shape(&o, &c)[0].key, 6); // no C in 1..=11: the key stays
    }

    // MidiGenerate.cpp stacks: the bar comes from the context's meter, and a chord is
    // at least one step long.
    #[test]
    fn stacks_use_the_meter_bar_and_a_minimum_length() {
        let bank = lynx_chord_bank();
        let mut c = bar(2);
        c.beats_per_bar = 3;
        c.beat_unit = 8; // a 3/8 bar: 1440 ticks
        let out = stacks(&StacksOptions::default(), &c, bank);
        assert_eq!(out.len(), 18); // two bars of 3/8 = 6 chords
        assert_eq!(out[0].length, 1440);
        assert_eq!(out[3].start, 1440);
        let o = StacksOptions { sequence: vec![StackChord { duration: 0.0, ..Default::default() }], ..Default::default() };
        assert_eq!(stacks(&o, &bar(1), bank)[0].length, TICKS_PER_STEP);
    }

    // MidiGenerate.cpp readChordBank: an empty inner rule is skipped, and a rules array
    // with no rule drops the set.
    #[test]
    fn read_chord_bank_skips_an_empty_rule() {
        let mut error = String::new();
        let json = r#"{"chord_rulesets": [{"scale_cardinality": 7, "rules": [[], [3], []]}]}"#;
        let bank = read_chord_bank(json, &mut error).unwrap();
        assert_eq!(bank.sets[0].rules, vec![vec![3]]);
        assert!(read_chord_bank(r#"{"chord_rulesets": [{"scale_cardinality": 7, "rules": [[]]}]}"#, &mut error).is_none());
        assert_eq!(error, "no rule set with rules");
    }

    // MidiGenerate.cpp seed: velocities clamp to 1..127, and a swapped range still works.
    #[test]
    fn seed_velocity_range_clamps() {
        let o = SeedOptions { density: 1.0, min_velocity: -5, max_velocity: 999, ..Default::default() };
        let out = seed(&o, &bar(1));
        assert!(!out.is_empty());
        assert!(out.iter().all(|n| n.velocity >= 1.0 / 127.0 - 1e-6 && n.velocity <= 1.0));
        let swapped = SeedOptions { min_velocity: 100, max_velocity: 30, ..Default::default() };
        let out = seed(&swapped, &bar(1));
        assert!(out.iter().all(|n| n.velocity >= 30.0 / 127.0 - 1e-6 && n.velocity <= 100.0 / 127.0 + 1e-6));
    }

    // MidiGenerate.cpp writeGenerated / notesInRange: [from, to), channel, and clamped duplicates
    // each map to their own note.
    #[test]
    fn write_generated_clamps_and_maps_duplicates() {
        let mut p = Pattern::default();
        p.notes.push(Note { start: 0, length: 4, channel: 0, key: 60, ..Default::default() });
        let c = Context { from: 0, to: PPQ, channel: 0, ..Default::default() };
        let made = vec![
            Note { start: -5, length: 0, key: 60, ..Default::default() },
            Note { start: -5, length: 0, key: 60, ..Default::default() },
        ];
        let indices = write_generated(&mut p, &c, &made);
        assert_eq!(indices.len(), 2);
        assert_ne!(indices[0], indices[1]);
        for i in indices {
            let n = &p.notes[i as usize];
            assert_eq!((n.start, n.length, n.channel), (0, 1, 0));
        }
        assert!(notes_in_range(&p, 0, 0, 0).is_empty());
        assert!(notes_in_range(&p, 0, PPQ, PPQ + 1).is_empty());
        assert!(notes_in_range(&p, 1, 0, PPQ).is_empty());
        assert_eq!(notes_in_range(&p, 0, 0, PPQ), vec![0, 1]);
    }
}
