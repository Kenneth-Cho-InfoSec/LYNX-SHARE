//! Port of the scale / spelling / chord / key-analysis part of `src/core/ModalHelper.h` (the Piano roll's
//! Chord helper, round 190mc and 190ty). The related-keys and borrowed-chords panels are not ported yet.

use crate::piano_roll_tools::{self as prtools, Chord};
use lynx_core::notenames::{self, Style};
use lynx_core::song::meter::PPQ;
use lynx_core::song::Note;

pub fn pc(v: i32) -> i32 {
    ((v % 12) + 12) % 12
}

// --- scales -------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Ionian,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Aeolian,
    Locrian,
    HarmonicMinor,
}

pub const CHURCH_MODES: usize = 7;
pub const MODE_COUNT: usize = 8;
pub const ALL_MODES: [Mode; MODE_COUNT] = [
    Mode::Ionian,
    Mode::Dorian,
    Mode::Phrygian,
    Mode::Lydian,
    Mode::Mixolydian,
    Mode::Aeolian,
    Mode::Locrian,
    Mode::HarmonicMinor,
];

const STEPS: [[i32; 7]; MODE_COUNT] = [
    [0, 2, 4, 5, 7, 9, 11], // Ionian (major)
    [0, 2, 3, 5, 7, 9, 10], // Dorian
    [0, 1, 3, 5, 7, 8, 10], // Phrygian
    [0, 2, 4, 6, 7, 9, 11], // Lydian
    [0, 2, 4, 5, 7, 9, 10], // Mixolydian
    [0, 2, 3, 5, 7, 8, 10], // Aeolian (natural minor)
    [0, 1, 3, 5, 6, 8, 10], // Locrian
    [0, 2, 3, 5, 7, 8, 11], // harmonic minor
];

pub fn steps(m: Mode) -> &'static [i32; 7] {
    &STEPS[m as usize]
}

/// A mode whose tonic triad is major (Ionian, Lydian, Mixolydian): its borrowings read against the major tables.
pub fn major_type(m: Mode) -> bool {
    matches!(m, Mode::Ionian | Mode::Lydian | Mode::Mixolydian)
}

pub fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::Ionian => "Ionian",
        Mode::Dorian => "Dorian",
        Mode::Phrygian => "Phrygian",
        Mode::Lydian => "Lydian",
        Mode::Mixolydian => "Mixolydian",
        Mode::Aeolian => "Aeolian",
        Mode::Locrian => "Locrian",
        Mode::HarmonicMinor => "Harmonic minor",
    }
}

/// How far the mode's tonic sits above its relative major's (the church modes are rotations of the major scale).
pub fn relative_major_offset(m: Mode) -> i32 {
    match m {
        Mode::Dorian => 2,
        Mode::Phrygian => 4,
        Mode::Lydian => 5,
        Mode::Mixolydian => 7,
        Mode::Aeolian | Mode::HarmonicMinor => 9,
        Mode::Locrian => 11,
        Mode::Ionian => 0,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scale {
    /// pitch class
    pub tonic: i32,
    pub mode: Mode,
}

impl Scale {
    pub fn new(tonic: i32, mode: Mode) -> Self {
        Self { tonic: pc(tonic), mode }
    }

    pub fn contains(&self, key: i32) -> bool {
        steps(self.mode).contains(&pc(key - self.tonic))
    }

    /// 0…6, −1 when not in the scale
    pub fn degree_of(&self, key: i32) -> i32 {
        match steps(self.mode).iter().position(|s| *s == pc(key - self.tonic)) {
            Some(i) => i as i32,
            None => -1,
        }
    }

    /// The same seven pitch classes (C Ionian and A Aeolian).
    pub fn same_notes(&self, o: &Scale) -> bool {
        steps(self.mode).iter().all(|v| o.contains(self.tonic + v))
    }
}

// --- spelling (letters follow the scale) ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spelled {
    /// 0 C, 1 D, 2 E, 3 F, 4 G, 5 A, 6 B
    pub letter: i32,
    /// −2…2 (♭♭ … ♯♯)
    pub accidental: i32,
}

pub fn natural_pc(letter: i32) -> i32 {
    const NATURAL: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
    NATURAL[(((letter % 7) + 7) % 7) as usize]
}

pub fn spell_as(pitch_class: i32, letter: i32) -> Spelled {
    let letter = ((letter % 7) + 7) % 7;
    let mut d = pc(pitch_class) - natural_pc(letter);
    if d > 6 {
        d -= 12;
    }
    if d < -6 {
        d += 12;
    }
    Spelled { letter, accidental: d }
}

/// The name of a spelled note in the user's note names: "E♭", "Mi♭", Germanic "B" / "H".
pub fn spelled_name(s: &Spelled, style: Style) -> String {
    const ENGLISH: [&str; 7] = ["C", "D", "E", "F", "G", "A", "B"];
    const SOLFEGE: [&str; 7] = ["Do", "Re", "Mi", "Fa", "Sol", "La", "Si"];
    let mut base = if style == Style::Solfege { SOLFEGE[s.letter as usize] } else { ENGLISH[s.letter as usize] }.to_owned();
    let mut acc = s.accidental;
    if style == Style::Germanic && s.letter == 6 {
        if acc == -1 {
            return "B".to_owned(); // (German B = B♭)
        }
        base = "H".to_owned();
    }
    let mut out = base;
    while acc > 0 {
        out += "\u{266F}"; // ♯
        acc -= 1;
    }
    while acc < 0 {
        out += "\u{266D}"; // ♭
        acc += 1;
    }
    out
}

pub fn current_style() -> Style {
    notenames::style()
}

/// The letter of a scale's tonic: the spelling with the fewest accidentals in the key signature.
pub fn tonic_letter(s: &Scale) -> i32 {
    let mut best = 0;
    let mut best_cost = 1 << 20;
    for letter in 0..7 {
        let t = spell_as(s.tonic, letter);
        if t.accidental.abs() > 1 {
            continue;
        }
        let mut cost = 0;
        let mut sign = 0;
        for d in 0..7 {
            let n = spell_as(s.tonic + steps(s.mode)[d as usize], letter + d);
            cost += 10 * n.accidental.abs() * n.accidental.abs();
            sign += n.accidental;
        }
        if sign < 0 && major_type(s.mode) {
            cost += 1;
        }
        if sign > 0 && !major_type(s.mode) {
            cost += 1;
        }
        if cost < best_cost {
            best_cost = cost;
            best = letter;
        }
    }
    best
}

pub fn spell_degree(s: &Scale, degree: i32) -> Spelled {
    let letter = tonic_letter(s);
    spell_as(s.tonic + steps(s.mode)[(((degree % 7) + 7) % 7) as usize], letter + degree)
}

/// The key signature of a scale.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signature {
    pub sharps: i32,
    pub flats: i32,
    /// in signature order (F♯ C♯ G♯ … / B♭ E♭ A♭ …)
    pub notes: Vec<Spelled>,
    /// harmonic minor: the raised seventh (B♮ in C harmonic minor)
    pub raised: Option<Spelled>,
}

pub fn signature_of(s: &Scale) -> Signature {
    let mut out = Signature::default();
    let base = if s.mode == Mode::HarmonicMinor { Scale { tonic: s.tonic, mode: Mode::Aeolian } } else { *s };
    let mut degree = [Spelled::default(); 7];
    for d in 0..7 {
        degree[d as usize] = spell_degree(&base, d);
    }
    const SHARP_ORDER: [i32; 7] = [3, 0, 4, 1, 5, 2, 6]; // F C G D A E B
    const FLAT_ORDER: [i32; 7] = [6, 2, 5, 1, 4, 0, 3]; // B E A D G C F
    for letter in SHARP_ORDER {
        for n in &degree {
            if n.letter == letter && n.accidental > 0 {
                out.notes.push(*n);
                out.sharps += 1;
            }
        }
    }
    for letter in FLAT_ORDER {
        for n in &degree {
            if n.letter == letter && n.accidental < 0 {
                out.notes.push(*n);
                out.flats += 1;
            }
        }
    }
    if s.mode == Mode::HarmonicMinor {
        out.raised = Some(spell_degree(s, 6));
    }
    out
}

// --- chords -------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    Major,
    Minor,
    Diminished,
    Augmented,
    Sus2,
    Sus4,
    #[default]
    Other,
}

pub fn quality_name(q: Quality) -> &'static str {
    match q {
        Quality::Major => "major",
        Quality::Minor => "minor",
        Quality::Diminished => "diminished",
        Quality::Augmented => "augmented",
        Quality::Sus2 => "sus2",
        Quality::Sus4 => "sus4",
        Quality::Other => "other",
    }
}

pub fn has_interval(intervals: &[i32], i: i32) -> bool {
    intervals.iter().any(|v| pc(*v) == i)
}

/// The triad inside a chord (intervals above its root).
pub fn quality_of(intervals: &[i32]) -> Quality {
    let m3 = has_interval(intervals, 3);
    let m3_major = has_interval(intervals, 4);
    let p5 = has_interval(intervals, 7);
    let d5 = has_interval(intervals, 6);
    let a5 = has_interval(intervals, 8);
    if m3_major && a5 && !p5 {
        return Quality::Augmented;
    }
    if m3 && d5 && !p5 {
        return Quality::Diminished;
    }
    if m3_major {
        return Quality::Major;
    }
    if m3 {
        return Quality::Minor;
    }
    if has_interval(intervals, 2) {
        return Quality::Sus2;
    }
    if has_interval(intervals, 5) {
        return Quality::Sus4;
    }
    if p5 { Quality::Major } else { Quality::Other } // (a power chord reads as major)
}

pub fn pitch_classes(c: &Chord) -> Vec<i32> {
    let mut out = Vec::new();
    for i in &c.intervals {
        let v = pc(c.root + *i);
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// The chord a set of keys spells: the detector's root (exact templates), else the lowest key as the root.
pub fn chord_of_keys(keys: &[i32]) -> Chord {
    let mut c = Chord::default();
    if keys.is_empty() {
        return c;
    }
    let low = *keys.iter().min().unwrap();
    let detected = prtools::detect_chord(keys.to_vec(), false);
    c.root = detected.map(|d| d.root).unwrap_or(pc(low));
    for k in keys {
        let i = pc(k - c.root);
        if !c.intervals.contains(&i) {
            c.intervals.push(i);
        }
    }
    c.intervals.sort_unstable();
    if pc(low) != c.root {
        c.bass = pc(low);
    }
    c
}

/// The chord symbol after the root: "" (major), "m", "°", "+", "7", "maj7", "m7", "m7♭5", "°7", "sus2", "sus4",
/// "add9", "9"…
pub fn chord_suffix(intervals: &[i32]) -> String {
    let q = quality_of(intervals);
    let m7 = has_interval(intervals, 10);
    let maj7 = has_interval(intervals, 11);
    let d7 = q == Quality::Diminished && has_interval(intervals, 9);
    let ninth = intervals.contains(&14) || intervals.contains(&13) || intervals.contains(&15);
    let flat_ninth = intervals.contains(&13);
    let mut s = String::new();
    match q {
        Quality::Minor => s = "m".to_owned(),
        Quality::Diminished => {
            s = if m7 {
                "m7\u{266D}5".to_owned()
            } else if d7 {
                "\u{B0}7".to_owned()
            } else {
                "\u{B0}".to_owned()
            }
        }
        Quality::Augmented => s = "+".to_owned(),
        _ => {}
    }
    if q != Quality::Diminished {
        if maj7 {
            s += if ninth { "maj9" } else { "maj7" };
        } else if m7 {
            s += if ninth {
                if flat_ninth { "7\u{266D}9" } else { "9" }
            } else {
                "7"
            };
        } else if ninth {
            s += "add9";
        }
    }
    if q == Quality::Sus2 {
        s += "sus2";
    }
    if q == Quality::Sus4 {
        s += "sus4";
    }
    s
}

/// Roman numeral of a chord root in a key: the degree's case says the quality ("iv", "♭VII", "ii°", "♯iv°", "III+").
pub fn numeral(home: &Scale, root: i32, q: Quality) -> String {
    const UPPER: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
    const LOWER: [&str; 7] = ["i", "ii", "iii", "iv", "v", "vi", "vii"];
    // the degree of the home MAJOR scale the interval is nearest to (♭ / ♯ say how it differs)
    const DEGREE_OF: [usize; 12] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];
    const MAJOR: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
    let i = pc(root - home.tonic);
    let mut d = DEGREE_OF[i as usize];
    if i == 6 && q == Quality::Diminished {
        // (♯iv° rather than ♭v°: the leading tone to V)
        d = 3;
    }
    let diff = i - MAJOR[d];
    let acc = if diff < 0 {
        "\u{266D}"
    } else if diff > 0 {
        "\u{266F}"
    } else {
        ""
    };
    let lower_case = q == Quality::Minor || q == Quality::Diminished;
    let mut out = acc.to_owned() + if lower_case { LOWER[d] } else { UPPER[d] };
    if q == Quality::Diminished {
        out += "\u{B0}";
    } else if q == Quality::Augmented {
        out += "+";
    }
    out
}

// --- intervals ----------------------------------------------------------------------------------------------------

/// The name of a span of 0…11 semitones.
pub fn interval_name(semitones: i32) -> &'static str {
    match pc(semitones) {
        1 => "Minor 2nd",
        2 => "Major 2nd",
        3 => "Minor 3rd",
        4 => "Major 3rd",
        5 => "Perfect 4th",
        6 => "Tritone",
        7 => "Perfect 5th",
        8 => "Minor 6th",
        9 => "Major 6th",
        10 => "Minor 7th",
        11 => "Major 7th",
        _ => "Unison",
    }
}

/// The root movement from one root to another, as the shorter way first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Movement {
    /// semitones up / down (0 = the same root)
    pub up: i32,
    pub down: i32,
    /// up is the shorter way (a tritone: up first)
    pub up_first: bool,
}

pub fn movement(from_root: i32, to_root: i32) -> Movement {
    let up = pc(to_root - from_root);
    let down = if up == 0 { 0 } else { 12 - up };
    Movement { up, down, up_first: up <= 6 }
}

// --- the key the chords imply --------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyHint {
    pub tonic: i32,
    pub steps: Vec<i32>,
}

impl KeyHint {
    pub fn new(tonic: i32, steps: Vec<i32>) -> Self {
        Self { tonic: pc(tonic), steps }
    }

    pub fn from_scale(s: &Scale) -> Self {
        Self { tonic: s.tonic, steps: steps(s.mode).to_vec() }
    }

    pub fn valid(&self) -> bool {
        !self.steps.is_empty()
    }

    pub fn contains(&self, key: i32) -> bool {
        self.steps.iter().any(|v| pc(*v) == pc(key - self.tonic))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Analysis {
    pub valid: bool,
    /// the selected chord (root, intervals above it, slash bass)
    pub chord: Chord,
    /// its keys, low to high
    pub keys: Vec<i32>,
    pub quality: Quality,
    /// the implied key
    pub key: Scale,
    /// how well each church mode on that tonic fits (higher = better)
    pub mode_score: [f64; CHURCH_MODES],
    /// how many chords before the selection were read
    pub context_chords: i32,
    pub forced_tonic: bool,
    pub forced_mode: bool,
    /// a key hint was given
    pub hinted: bool,
    /// the chosen key's score, and the best other key's
    pub score: f64,
    pub runner_up: Option<Scale>,
    pub runner_up_score: f64,
}

/// How common each church mode is as the home of a progression.
pub fn mode_prior(m: Mode) -> f64 {
    match m {
        Mode::Ionian => 1.0,
        Mode::Aeolian => 0.95,
        Mode::Mixolydian => 0.8,
        Mode::Dorian => 0.78,
        Mode::Lydian => 0.6,
        Mode::Phrygian => 0.58,
        Mode::Locrian => 0.3,
        Mode::HarmonicMinor => 0.0,
    }
}

pub mod detail {
    use super::*;

    /// A chord as the key reading sees it.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct ReadChord {
        pub root: i32,
        pub quality: Quality,
        pub pcs: Vec<i32>,
        /// a major triad with a minor 7th (it leans to the chord a fifth below)
        pub dominant_seventh: bool,
    }

    pub fn read_chord(keys: &[i32]) -> ReadChord {
        let mut r = ReadChord::default();
        let c = chord_of_keys(keys);
        r.root = c.root;
        r.quality = quality_of(&c.intervals);
        r.pcs = pitch_classes(&c);
        r.dominant_seventh = r.quality == Quality::Major && has_interval(&c.intervals, 10) && !has_interval(&c.intervals, 11);
        r
    }

    /// The triad a scale builds on its degree (0…6).
    pub fn diatonic_triad(m: Mode, degree: i32) -> Quality {
        let st = steps(m);
        let at = |k: i32| st[((degree + k) % 7) as usize] + if degree + k >= 7 { 12 } else { 0 };
        let third = at(2) - at(0);
        let fifth = at(4) - at(0);
        if third == 4 && fifth == 7 {
            Quality::Major
        } else if third == 3 && fifth == 7 {
            Quality::Minor
        } else if third == 3 && fifth == 6 {
            Quality::Diminished
        } else {
            Quality::Augmented
        }
    }

    /// How typical a degree's own chord is in a church mode.
    pub fn role_weight(m: Mode, degree: i32) -> f64 {
        const TABLE: [[f64; 7]; CHURCH_MODES] = [
            [1.0, 0.45, 0.3, 0.7, 0.7, 0.45, 0.3],
            [1.0, 0.45, 0.3, 0.5, 0.7, 0.3, 0.5],
            [1.0, 0.5, 0.45, 0.7, 0.3, 0.45, 0.5],
            [1.0, 0.5, 0.3, 0.3, 0.7, 0.45, 0.3],
            [1.0, 0.3, 0.3, 0.7, 0.45, 0.3, 0.5],
            [1.0, 0.3, 0.45, 0.7, 0.7, 0.5, 0.5],
            [1.0, 0.45, 0.3, 0.45, 0.45, 0.3, 0.3],
        ];
        TABLE[(m as usize).clamp(0, CHURCH_MODES - 1)][(((degree % 7) + 7) % 7) as usize]
    }

    /// The quality of a mode's tonic chord.
    pub fn tonic_quality(m: Mode) -> Quality {
        if major_type(m) {
            Quality::Major
        } else if m == Mode::Locrian {
            Quality::Diminished
        } else {
            Quality::Minor
        }
    }

    /// The score of the key `s` for `chords` (oldest first, the selected chord last).
    pub fn key_score(s: &Scale, chords: &[ReadChord], hint: Option<&KeyHint>) -> f64 {
        let n = chords.len();
        if n == 0 {
            return 0.0;
        }
        let minor_key = s.mode == Mode::Aeolian;
        let holds = |p: i32| s.contains(p) || (minor_key && pc(p - s.tonic) == 11);
        let is_tonic = |c: &ReadChord| c.root == s.tonic && c.quality == tonic_quality(s.mode);
        let mut fit = 0.0;
        let mut fit_total = 0.0;
        let mut role = 0.0;
        let mut role_total = 0.0;
        for (i, c) in chords.iter().enumerate() {
            let back = (n - 1 - i) as i32; // 0 = the selected chord
            let w = if back == 0 { 1.0 } else { 0.85f64.powi(back - 1) };
            let w_fit = if back == 0 { 1.5 } else { w };
            let w_role = if back == 0 { 1.5 } else { w };
            let mut inside = 0.0;
            for p in &c.pcs {
                inside += if holds(*p) { 1.0 } else { 0.0 };
            }
            fit += w_fit * inside / (c.pcs.len().max(1) as f64);
            fit_total += w_fit;
            let mut r = 0.0;
            let interval = pc(c.root - s.tonic);
            let d = s.degree_of(c.root);
            if d >= 0 {
                let own = diatonic_triad(s.mode, d);
                if c.quality == own {
                    r = role_weight(s.mode, d);
                } else if matches!(c.quality, Quality::Sus2 | Quality::Sus4 | Quality::Other) {
                    r = 0.5 * role_weight(s.mode, d);
                }
            }
            if minor_key && interval == 7 && c.quality == Quality::Major {
                r = role_weight(s.mode, 4); // (V in minor)
            }
            if minor_key && interval == 11 && c.quality == Quality::Diminished {
                r = 0.3; // (vii° in minor)
            }
            role += w_role * r;
            role_total += w_role;
        }
        let mut score = 6.0 * fit / fit_total + 2.0 * role / role_total.max(1.0e-9);
        if n >= 3 && is_tonic(&chords[0]) {
            score += 1.2 * mode_prior(s.mode);
        }
        let selected = chords.last().unwrap();
        if is_tonic(selected) && !selected.dominant_seventh {
            score += 0.1;
        }
        for i in 1..n {
            if is_tonic(&chords[i]) && chords[i - 1].quality == Quality::Major && pc(chords[i - 1].root - s.tonic) == 7 {
                score += 0.8;
            }
        }
        if selected.dominant_seventh && pc(selected.root - s.tonic) == 7 {
            score += 0.5;
        }
        score += 2.0 * mode_prior(s.mode);
        if let Some(hint) = hint.filter(|h| h.valid()) {
            if hint.tonic == s.tonic {
                score += 1.2;
            }
            let mut both = 0;
            let mut either = 0;
            for p in 0..12 {
                let a = hint.contains(p);
                let b = s.contains(p);
                if a && b {
                    both += 1;
                }
                if a || b {
                    either += 1;
                }
            }
            score += 1.6 * both as f64 / either.max(1) as f64;
        }
        score
    }
}

/// The selected chord read with the chords before it and the user's key hint: the best key by the rule above.
pub fn analyse(
    selected_keys: &[i32],
    context: &[Vec<i32>],
    hint: Option<KeyHint>,
    tonic: Option<i32>,
    mode: Option<Mode>,
) -> Analysis {
    let mut a = Analysis::default();
    let mut keys: Vec<i32> = selected_keys.iter().copied().filter(|k| (0..=127).contains(k)).collect();
    keys.sort_unstable();
    keys.dedup();
    a.keys = keys.clone();
    if keys.is_empty() {
        return a;
    }
    a.chord = chord_of_keys(&keys);
    a.quality = quality_of(&a.chord.intervals);
    a.forced_tonic = tonic.is_some();
    a.forced_mode = mode.is_some();
    let hint = hint.filter(|h| h.valid());
    a.hinted = hint.is_some();
    let mut chords: Vec<detail::ReadChord> = Vec::new();
    let context = if context.len() > 8 { &context[context.len() - 8..] } else { context };
    for item in context {
        let ks: Vec<i32> = item.iter().copied().filter(|k| (0..=127).contains(k)).collect();
        if ks.is_empty() {
            continue;
        }
        chords.push(detail::read_chord(&ks));
    }
    a.context_chords = chords.len() as i32;
    chords.push(detail::read_chord(&keys));
    let read_as = |m: Mode| if m == Mode::HarmonicMinor { Mode::Aeolian } else { m };
    let mut best = -1.0e18;
    let mut second = -1.0e18;
    let mut best_key = Scale { tonic: a.chord.root, mode: Mode::Ionian };
    let mut other: Option<Scale> = None;
    for t in 0..12 {
        if let Some(tonic) = tonic {
            if pc(tonic) != t {
                continue;
            }
        }
        for m in 0..CHURCH_MODES {
            if let Some(mode) = mode {
                if read_as(mode) as usize != m {
                    continue;
                }
            }
            let s = Scale { tonic: t, mode: mode_from_index(m) };
            let score = detail::key_score(&s, &chords, hint.as_ref());
            if score > best + 1.0e-9 {
                if best > -1.0e17 {
                    second = best;
                    other = Some(best_key);
                }
                best = score;
                best_key = s;
            } else if score > second + 1.0e-9 {
                second = score;
                other = Some(s);
            }
        }
    }
    a.key = Scale { tonic: best_key.tonic, mode: mode.unwrap_or(best_key.mode) };
    a.score = best;
    a.runner_up = other;
    a.runner_up_score = if other.is_some() { second } else { 0.0 };
    for m in 0..CHURCH_MODES {
        // (the header's mode menu: the modes on this tonic, the best first)
        a.mode_score[m] = detail::key_score(&Scale { tonic: a.key.tonic, mode: mode_from_index(m) }, &chords, hint.as_ref());
    }
    a.valid = true;
    a
}

fn mode_from_index(i: usize) -> Mode {
    ALL_MODES[i.min(CHURCH_MODES - 1)]
}

/// The name of a chord root in a key: its letter from the degree it stands on, so B♭ in C, F♯ in G.
pub fn spell_in(home: &Scale, root: i32, q: Quality) -> Spelled {
    if let d @ 0..=6 = home.degree_of(root) {
        return spell_degree(home, d);
    }
    const DEGREE_OF: [usize; 12] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];
    let i = pc(root - home.tonic);
    let mut d = DEGREE_OF[i as usize];
    if i == 6 && q == Quality::Diminished {
        d = 3;
    }
    spell_as(root, tonic_letter(home) + d as i32)
}

/// The Roman numeral with the chord's seventh: "ii7", "V7", "Imaj7", "viiø7", "vii°7".
pub fn numeral_figure(home: &Scale, c: &Chord, q: Quality) -> String {
    let mut out = numeral(home, c.root, q);
    let m7 = has_interval(&c.intervals, 10);
    let maj7 = has_interval(&c.intervals, 11);
    const DEGREE_SIGN: &str = "\u{B0}";
    if q == Quality::Diminished {
        if m7 && out.ends_with(DEGREE_SIGN) {
            out.truncate(out.len() - DEGREE_SIGN.len());
            out += "\u{F8}7"; // ø7
        } else if has_interval(&c.intervals, 9) {
            out += "7";
        }
        return out;
    }
    if maj7 {
        out += "maj7";
    } else if m7 {
        out += "7";
    }
    out
}

/// The chords before `from` among `notes` of `channel` (oldest first).
pub fn context_chords(notes: &[Note], channel: i32, from: i64, count: usize, exclude: &[i32]) -> Vec<Vec<i32>> {
    let mut before: Vec<&Note> = notes
        .iter()
        .enumerate()
        .filter(|(i, n)| {
            n.channel == channel && n.start < from && !n.muted && !exclude.contains(&(*i as i32))
        })
        .map(|(_, n)| n)
        .collect();
    before.sort_by(|x, y| x.start.cmp(&y.start).then(x.key.cmp(&y.key)));
    let window = PPQ / 8;
    let mut chords = Vec::new();
    let mut i = 0;
    while i < before.len() {
        let at = before[i].start;
        let mut keys: Vec<i32> = Vec::new();
        let mut j = i;
        while j < before.len() && before[j].start - at <= window {
            keys.push(before[j].key);
            j += 1;
        }
        let mut struck: Vec<i32> = Vec::new(); // (a chord starts where two or more pitch classes start together)
        for k in &keys {
            if !struck.contains(&pc(*k)) {
                struck.push(pc(*k));
            }
        }
        if struck.len() < 2 {
            i = j;
            continue;
        }
        for n in &before {
            // (a held bass or pad under the new notes belongs to the chord)
            if n.start < at && n.start + n.length > at + window {
                keys.push(n.key);
            }
        }
        keys.sort_unstable();
        keys.dedup();
        let mut classes: Vec<i32> = Vec::new();
        for k in &keys {
            if !classes.contains(&pc(*k)) {
                classes.push(pc(*k));
            }
        }
        if classes.len() >= 2 {
            chords.push(keys);
        }
        i = j;
    }
    if chords.len() > count {
        chords.drain(0..chords.len() - count);
    }
    chords
}

// --- panel 1: the related keys --------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    /// the same tonic, another mode
    Parallel,
    /// the same key signature, another tonic
    Relative,
    /// the key a fifth above
    Dominant,
    /// the key a fifth below
    Subdominant,
    DominantRelative,
    SubdominantRelative,
}

pub fn relation_name(r: Relation, home: Mode, mode: Mode) -> &'static str {
    match r {
        Relation::Parallel => {
            if major_type(home) && mode == Mode::Aeolian {
                return "Parallel minor";
            }
            if !major_type(home) && mode == Mode::Ionian {
                return "Parallel major";
            }
            "Parallel mode"
        }
        Relation::Relative => {
            if major_type(home) {
                "Relative minor"
            } else {
                "Relative major"
            }
        }
        Relation::Dominant => "Dominant key",
        Relation::Subdominant => "Subdominant key",
        Relation::DominantRelative | Relation::SubdominantRelative => "Closely related key",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RelatedKey {
    pub scale: Scale,
    pub relation: Relation,
    /// 1 = the most common source of borrowed chords
    pub rank: i32,
}

impl Default for Relation {
    fn default() -> Self {
        Relation::Parallel
    }
}

/// The parallel modes to borrow from, the most common first, for each home mode.
pub fn parallel_order(home: Mode) -> Vec<Mode> {
    use Mode::*;
    match home {
        Ionian => vec![Aeolian, Mixolydian, Dorian, Phrygian, Lydian, HarmonicMinor, Locrian],
        Lydian => vec![Ionian, Mixolydian, Aeolian, Dorian, Phrygian, HarmonicMinor, Locrian],
        Mixolydian => vec![Ionian, Dorian, Aeolian, Lydian, Phrygian, HarmonicMinor, Locrian],
        Aeolian => vec![Ionian, HarmonicMinor, Dorian, Phrygian, Mixolydian, Lydian, Locrian],
        Dorian => vec![Aeolian, Ionian, Mixolydian, HarmonicMinor, Phrygian, Lydian, Locrian],
        Phrygian => vec![Aeolian, Locrian, Dorian, HarmonicMinor, Ionian, Mixolydian, Lydian],
        Locrian => vec![Phrygian, Aeolian, Dorian, HarmonicMinor, Ionian, Mixolydian, Lydian],
        HarmonicMinor => vec![Ionian, Aeolian, Dorian, Phrygian, Mixolydian, Lydian, Locrian],
    }
}

/// Panel 1: the parallel modes (the three most common first), then the closely related keys, then the rarer modes; a
/// key with nothing to borrow is left out.
pub fn related_keys(a: &Analysis) -> Vec<RelatedKey> {
    let mut out: Vec<RelatedKey> = Vec::new();
    if !a.valid {
        return out;
    }
    let home = a.key;
    let order = parallel_order(home.mode);
    let add = |out: &mut Vec<RelatedKey>, s: Scale, r: Relation| {
        if out.iter().any(|k| k.scale == s) {
            return;
        }
        let mut k = RelatedKey { scale: s, relation: r, rank: 0 };
        if !has_borrowed_chords(a, &k) {
            return;
        }
        k.rank = out.len() as i32 + 1;
        out.push(k);
    };
    for mode in order.iter().take(3) {
        add(&mut out, Scale { tonic: home.tonic, mode: *mode }, Relation::Parallel);
    }
    // the closely related keys (one accidental away at most)
    let major = pc(home.tonic - relative_major_offset(home.mode));
    let home_is_minor = !major_type(home.mode);
    let mut close = vec![
        Scale { tonic: major, mode: Mode::Ionian },
        Scale { tonic: pc(major + 9), mode: Mode::HarmonicMinor },
        Scale { tonic: pc(major + 7), mode: Mode::Ionian },
        Scale { tonic: pc(major + 4), mode: Mode::HarmonicMinor },
        Scale { tonic: pc(major + 5), mode: Mode::Ionian },
        Scale { tonic: pc(major + 2), mode: Mode::HarmonicMinor },
    ];
    let relation_of = |s: &Scale| {
        if s.tonic == pc(home.tonic + 7) && major_type(s.mode) != home_is_minor {
            return Relation::Dominant;
        }
        if s.tonic == pc(home.tonic + 5) && major_type(s.mode) != home_is_minor {
            return Relation::Subdominant;
        }
        let same_mode = if s.mode == Mode::HarmonicMinor { Mode::Aeolian } else { s.mode };
        let equivalent = Scale { tonic: s.tonic, mode: same_mode };
        if equivalent.same_notes(&home) && major_type(s.mode) == home_is_minor {
            return Relation::Relative;
        }
        if major_type(s.mode) { Relation::DominantRelative } else { Relation::SubdominantRelative }
    };
    // order: relative, dominant, subdominant, then the other three
    close.sort_by_key(|s| relation_of(s) as i32);
    for s in close {
        if s.tonic != home.tonic {
            add(&mut out, s, relation_of(&s));
        }
    }
    for mode in order.iter().skip(3) {
        add(&mut out, Scale { tonic: home.tonic, mode: *mode }, Relation::Parallel);
    }
    out
}

// --- panel 2: the borrowed chords -----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Extension {
    #[default]
    Triad,
    Seventh,
    Ninth,
    Sus2,
    Sus4,
    Add9,
}

pub fn extension_name(e: Extension) -> &'static str {
    match e {
        Extension::Triad => "Triad",
        Extension::Seventh => "7th",
        Extension::Ninth => "9th",
        Extension::Sus2 => "sus2",
        Extension::Sus4 => "sus4",
        Extension::Add9 => "add9",
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Borrowed {
    /// root + intervals (the triad, or with the extension)
    pub chord: Chord,
    /// spelled in the source scale
    pub root: Spelled,
    /// in the source scale
    pub degree: i32,
    pub quality: Quality,
    /// against the home key ("iv", "♭VII")
    pub numeral: String,
    /// from the selected chord's root
    pub movement: Movement,
    /// pitch classes shared with the selected chord
    pub common_tones: i32,
    /// pitch classes outside the home key
    pub foreign_tones: i32,
    /// lower = more common
    pub score: f64,
    pub rank: i32,
    /// words, two or three
    pub mood: Vec<&'static str>,
    /// the V of a related key (V/V, V/vi…)
    pub secondary_dominant: bool,
    /// and the chord it leads to ("V/ii": "Dm")
    pub target: String,
}

pub mod detail2 {
    use super::*;

    /// The diatonic chord on `degree` of a scale: the triad, with its 7th or 9th, or sus2 / sus4 / add9 on the
    /// triad's root.
    pub fn stack_on(s: &Scale, degree: i32, e: Extension) -> Vec<i32> {
        let st = steps(s.mode);
        let note = |k: i32| {
            let d = degree + k;
            st[(d % 7) as usize] + 12 * (d / 7) - st[degree as usize]
        };
        let mut iv = vec![0, note(2), note(4)];
        match e {
            Extension::Seventh => iv.push(note(6)),
            Extension::Ninth => {
                iv.push(note(6));
                iv.push(note(8));
            }
            Extension::Sus2 => iv[1] = note(1),
            Extension::Sus4 => iv[1] = note(3),
            Extension::Add9 => iv.push(note(8)),
            Extension::Triad => {}
        }
        iv
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Entry {
        pub interval: i32,
        pub quality: Quality,
        pub rank: f64,
        pub mood: [Option<&'static str>; 3],
    }

    const fn mood3(a: &'static str, b: &'static str, c: &'static str) -> [Option<&'static str>; 3] {
        [Some(a), Some(b), Some(c)]
    }
    const fn mood2(a: &'static str, b: &'static str) -> [Option<&'static str>; 3] {
        [Some(a), Some(b), None]
    }

    /// LYNX's tables: how common a borrowed chord is and what it tends to sound like.
    pub fn table(major_home: bool) -> &'static [Entry] {
        use Quality::*;
        static MAJOR: &[Entry] = &[
            Entry { interval: 5, quality: Minor, rank: 1.0, mood: mood3("bittersweet", "nostalgic", "soft melancholy") },
            Entry { interval: 10, quality: Major, rank: 2.0, mood: mood3("open", "rock-driven", "anthemic") },
            Entry { interval: 8, quality: Major, rank: 3.0, mood: mood3("warm", "cinematic", "wistful") },
            Entry { interval: 3, quality: Major, rank: 4.0, mood: mood3("noble", "heroic", "bright but darkened") },
            Entry { interval: 0, quality: Minor, rank: 5.0, mood: mood3("sudden shadow", "dramatic", "stark") },
            Entry { interval: 7, quality: Minor, rank: 6.0, mood: mood2("melancholic", "yearning") },
            Entry { interval: 7, quality: Major, rank: 6.5, mood: mood2("strong pull home", "resolving") },
            Entry { interval: 5, quality: Major, rank: 6.6, mood: mood2("warm", "grounded") },
            Entry { interval: 2, quality: Diminished, rank: 7.0, mood: mood2("tense", "uneasy") },
            Entry { interval: 1, quality: Major, rank: 8.0, mood: mood2("dark", "exotic") },
            Entry { interval: 2, quality: Major, rank: 9.0, mood: mood3("bright", "lifting", "dreamy") },
            Entry { interval: 11, quality: Diminished, rank: 9.5, mood: mood2("tense", "leading") },
            Entry { interval: 4, quality: Minor, rank: 9.6, mood: mood2("gentle", "tender") },
            Entry { interval: 3, quality: Augmented, rank: 9.8, mood: mood2("suspenseful", "mysterious") },
            Entry { interval: 10, quality: Minor, rank: 10.0, mood: mood2("brooding", "dark") },
            Entry { interval: 11, quality: Minor, rank: 11.0, mood: mood2("airy", "floating") },
            Entry { interval: 6, quality: Diminished, rank: 12.0, mood: mood2("restless", "suspended") },
            Entry { interval: 3, quality: Minor, rank: 13.0, mood: mood2("gloomy", "mysterious") },
            Entry { interval: 8, quality: Minor, rank: 14.0, mood: mood2("dark", "mournful") },
            Entry { interval: 6, quality: Major, rank: 15.0, mood: mood2("strange", "otherworldly") },
            Entry { interval: 4, quality: Diminished, rank: 15.5, mood: [Some("unstable"), None, None] },
            Entry { interval: 9, quality: Diminished, rank: 16.0, mood: mood2("tense", "restless") },
            Entry { interval: 7, quality: Diminished, rank: 17.0, mood: mood2("unstable", "eerie") },
            Entry { interval: 0, quality: Diminished, rank: 18.0, mood: mood2("unstable", "eerie") },
        ];
        static MINOR: &[Entry] = &[
            Entry { interval: 7, quality: Major, rank: 1.0, mood: mood2("strong pull home", "dramatic") },
            Entry { interval: 5, quality: Major, rank: 2.0, mood: mood2("hopeful", "soulful") },
            Entry { interval: 0, quality: Major, rank: 3.0, mood: mood2("bright surprise", "radiant") },
            Entry { interval: 1, quality: Major, rank: 4.0, mood: mood3("dark", "Spanish", "exotic") },
            Entry { interval: 11, quality: Diminished, rank: 5.0, mood: mood2("tense", "urgent") },
            Entry { interval: 2, quality: Minor, rank: 6.0, mood: mood2("smooth", "jazzy") },
            Entry { interval: 8, quality: Major, rank: 6.5, mood: mood3("warm", "cinematic", "wistful") },
            Entry { interval: 5, quality: Minor, rank: 6.6, mood: mood2("bittersweet", "nostalgic") },
            Entry { interval: 9, quality: Minor, rank: 7.0, mood: mood2("hopeful", "gentle") },
            Entry { interval: 4, quality: Minor, rank: 8.0, mood: mood2("bittersweet", "tender") },
            Entry { interval: 2, quality: Major, rank: 9.0, mood: mood2("bright", "lifting") },
            Entry { interval: 10, quality: Major, rank: 9.2, mood: mood2("open", "anthemic") },
            Entry { interval: 3, quality: Major, rank: 9.3, mood: mood2("noble", "heroic") },
            Entry { interval: 7, quality: Minor, rank: 9.4, mood: mood2("melancholic", "yearning") },
            Entry { interval: 2, quality: Diminished, rank: 9.5, mood: mood2("tense", "uneasy") },
            Entry { interval: 0, quality: Minor, rank: 9.6, mood: mood2("sudden shadow", "dramatic") },
            Entry { interval: 9, quality: Diminished, rank: 10.0, mood: [Some("restless"), None, None] },
            Entry { interval: 10, quality: Minor, rank: 11.0, mood: [Some("brooding"), None, None] },
            Entry { interval: 3, quality: Augmented, rank: 12.0, mood: mood2("suspenseful", "mysterious") },
            Entry { interval: 6, quality: Major, rank: 13.0, mood: mood2("strange", "otherworldly") },
            Entry { interval: 6, quality: Diminished, rank: 13.5, mood: mood2("restless", "suspended") },
            Entry { interval: 4, quality: Major, rank: 14.0, mood: mood2("surprising", "bright") },
            Entry { interval: 7, quality: Diminished, rank: 15.0, mood: mood2("unstable", "eerie") },
            Entry { interval: 4, quality: Diminished, rank: 16.0, mood: [Some("unstable"), None, None] },
        ];
        if major_home { MAJOR } else { MINOR }
    }

    pub fn lookup(major_home: bool, interval: i32, q: Quality) -> Option<&'static Entry> {
        table(major_home).iter().find(|e| e.interval == interval && e.quality == q)
    }

    pub fn fallback_mood(q: Quality) -> Vec<&'static str> {
        match q {
            Quality::Major => vec!["brightening"],
            Quality::Minor => vec!["darkening"],
            Quality::Diminished => vec!["tense"],
            Quality::Augmented => vec!["suspenseful"],
            _ => vec!["open"],
        }
    }
}

fn mood_push(list: &mut Vec<&'static str>, m: [Option<&'static str>; 3]) {
    let mut i = 0;
    while i < 3 {
        if let Some(w) = m[i] {
            list.push(w);
        }
        i += 1;
    }
}

/// Panel 2: the chords of `source` that are not in the home key, the most common first.
pub fn borrowed_chords_ext(a: &Analysis, source: &RelatedKey, ext: Extension) -> Vec<Borrowed> {
    let mut out = Vec::new();
    if !a.valid {
        return out;
    }
    let home = a.key;
    let major_home = major_type(home.mode);
    let selected_pcs = pitch_classes(&a.chord);
    let selected_quality = a.quality;
    for d in 0..7 {
        let triad = detail2::stack_on(&source.scale, d, Extension::Triad);
        let root = pc(source.scale.tonic + steps(source.scale.mode)[d as usize]);
        let mut foreign = 0;
        for i in &triad {
            if !home.contains(root + i) {
                foreign += 1;
            }
        }
        if foreign == 0 {
            continue;
        }
        let q = quality_of(&triad);
        if root == a.chord.root && q == selected_quality {
            continue;
        }
        let mut b = Borrowed {
            degree: d,
            quality: q,
            chord: Chord { root, intervals: detail2::stack_on(&source.scale, d, ext), bass: -1 },
            root: spell_degree(&source.scale, d),
            numeral: numeral(&home, root, q),
            movement: movement(a.chord.root, root),
            foreign_tones: foreign,
            ..Borrowed::default()
        };
        for p in pitch_classes(&b.chord) {
            if selected_pcs.contains(&p) {
                b.common_tones += 1;
            }
        }
        let interval = pc(root - home.tonic);
        if source.relation == Relation::Parallel {
            if let Some(e) = detail2::lookup(major_home, interval, q) {
                b.score = e.rank;
                mood_push(&mut b.mood, e.mood);
            } else {
                b.score = 30.0 + foreign as f64 + 0.1 * d as f64;
                b.mood = detail2::fallback_mood(q);
            }
        } else {
            // a related key: its V leads into its tonic (V/V, V/vi…), its vii° leans there too
            let target = Scale { tonic: source.scale.tonic, mode: source.scale.mode };
            if d == 4 && q == Quality::Major {
                b.secondary_dominant = true;
                b.score = 1.0;
                b.mood = vec!["driving", "expectant"];
            } else if d == 6 && q == Quality::Diminished {
                b.score = 2.0;
                b.mood = vec!["tense", "leaning"];
            } else {
                b.score = 10.0 + foreign as f64 + 0.1 * d as f64;
                if let Some(e) = detail2::lookup(major_home, interval, q) {
                    mood_push(&mut b.mood, e.mood);
                } else {
                    b.mood = detail2::fallback_mood(q);
                }
            }
            let tonic_name = spelled_name(&spell_degree(&target, 0), current_style());
            b.target = tonic_name + if major_type(target.mode) { "" } else { "m" };
            let target_quality = if major_type(target.mode) { Quality::Major } else { Quality::Minor };
            if b.secondary_dominant {
                b.numeral = format!("V/{}", numeral(&home, target.tonic, target_quality));
            } else if d == 6 && q == Quality::Diminished {
                b.numeral = format!("vii\u{B0}/{}", numeral(&home, target.tonic, target_quality));
            }
        }
        out.push(b);
    }
    out.sort_by(|x, y| x.score.partial_cmp(&y.score).unwrap_or(std::cmp::Ordering::Equal));
    for (i, b) in out.iter_mut().enumerate() {
        b.rank = i as i32 + 1;
    }
    out
}

pub fn borrowed_chords(a: &Analysis, source: &RelatedKey) -> Vec<Borrowed> {
    borrowed_chords_ext(a, source, Extension::Triad)
}

pub fn has_borrowed_chords(a: &Analysis, source: &RelatedKey) -> bool {
    !borrowed_chords(a, source).is_empty()
}

// --- voicing --------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Inversion {
    /// the inversion and octave closest to the selected chord
    #[default]
    VoiceLed,
    Root,
    First,
    Second,
    Third,
}

pub fn inversion_name(i: Inversion) -> &'static str {
    match i {
        Inversion::VoiceLed => "Voice-led",
        Inversion::Root => "Root position",
        Inversion::First => "1st inversion",
        Inversion::Second => "2nd inversion",
        Inversion::Third => "3rd inversion",
    }
}

pub mod detail3 {
    use super::*;

    /// The chord's notes from inversion `inv` up, close, its lowest note `low` (a key).
    pub fn close_voicing(c: &Chord, inv: i32, low: i32) -> Vec<i32> {
        let mut iv = c.intervals.clone();
        iv.sort_unstable();
        let n = iv.len() as i32;
        if n == 0 {
            return Vec::new();
        }
        let inv = ((inv % n) + n) % n;
        let mut keys = Vec::new();
        let mut last = -1000;
        for k in 0..n {
            let i = iv[((inv + k) % n) as usize];
            let mut key = low + pc(c.root + i - low);
            if k == 0 {
                key = low;
            }
            // ninths keep their octave above the root's when they sit at the top; otherwise every note above the last
            while key <= last {
                key += 12;
            }
            keys.push(key);
            last = key;
        }
        keys
    }

    pub fn cost(to: &[i32], from: &[i32]) -> f64 {
        if from.is_empty() {
            return 0.0;
        }
        let mut moves = 0.0;
        for k in to {
            let mut nearest = 1000;
            for f in from {
                nearest = nearest.min((k - f).abs());
            }
            moves += nearest as f64;
        }
        let a: i32 = to.iter().sum();
        let b: i32 = from.iter().sum();
        moves + 0.5 * (a as f64 / to.len() as f64 - b as f64 / from.len() as f64).abs()
    }
}

/// The keys of `chord` after the selected chord's `previous` keys: voice-led or in a fixed inversion.
pub fn voice(chord: &Chord, previous: &[i32], inversion: Inversion) -> Vec<i32> {
    let n = chord.intervals.len() as i32;
    if n == 0 {
        return Vec::new();
    }
    let mut prev = previous.to_vec();
    prev.sort_unstable();
    let anchor = prev.first().copied().unwrap_or(60);
    let low_for = |inv: i32| {
        let mut iv = chord.intervals.clone();
        iv.sort_unstable();
        let bottom = pc(chord.root + iv[(inv % iv.len() as i32) as usize]);
        let mut low = anchor + pc(bottom - anchor);
        if low - anchor > 6 {
            low -= 12;
        }
        low
    };
    let clamp_keys = |mut k: Vec<i32>| {
        while k.last().is_some_and(|v| *v > 127) {
            for v in &mut k {
                *v -= 12;
            }
        }
        while k.first().is_some_and(|v| *v < 0) {
            for v in &mut k {
                *v += 12;
            }
        }
        k
    };
    if inversion != Inversion::VoiceLed || prev.is_empty() {
        let inv = if inversion == Inversion::VoiceLed { 0 } else { (n - 1).min(inversion as i32 - Inversion::Root as i32) };
        return clamp_keys(detail3::close_voicing(chord, inv, low_for(inv)));
    }
    let mut best = Vec::new();
    let mut best_cost = 1.0e18;
    for inv in 0..n {
        for shift in [0, -12, 12] {
            let keys = clamp_keys(detail3::close_voicing(chord, inv, low_for(inv) + shift));
            let c = detail3::cost(&keys, &prev);
            if c < best_cost - 1.0e-9 {
                best_cost = c;
                best = keys;
            }
        }
    }
    best
}

// --- favourites -----------------------------------------------------------------------------------------------------

pub fn home_family(home: Mode) -> &'static str {
    if major_type(home) { "maj" } else { "min" }
}

pub fn favourite_id_key(home: &Scale, k: &RelatedKey) -> String {
    format!("K:{}:{}:{}", home_family(home.mode), pc(k.scale.tonic - home.tonic), k.scale.mode as i32)
}

pub fn favourite_id_chord(home: &Scale, b: &Borrowed) -> String {
    format!("C:{}:{}:{}", home_family(home.mode), pc(b.chord.root - home.tonic), b.quality as i32)
}

/// The pinned ones first, each group in its own (ranked) order. Returns how many are pinned.
pub fn pinned_first<T, F: Fn(&T) -> bool>(list: &mut Vec<T>, is_pinned: F) -> usize {
    let mut pinned = Vec::new();
    let mut others = Vec::new();
    for item in list.drain(..) {
        if is_pinned(&item) {
            pinned.push(item);
        } else {
            others.push(item);
        }
    }
    let n = pinned.len();
    pinned.extend(others);
    *list = pinned;
    n
}

/// The favourites as one line of text ("id;id;..."; ids hold no ';') and back.
pub fn favourites_text(ids: &[String]) -> String {
    ids.join(";")
}

pub fn favourites_from(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for id in text.split(';') {
        if !id.is_empty() && !out.iter().any(|o| o == id) {
            out.push(id.to_owned());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(s: &Spelled, style: Style) -> String {
        spelled_name(s, style)
    }

    // tests/Modal190mcTests.inc: modal190mc_scales_spelling_signatures
    #[test]
    fn scales_spelling_signatures() {
        let c_minor = Scale { tonic: 0, mode: Mode::Aeolian };
        let mut spelled = String::new();
        for d in 0..7 {
            spelled += &named(&spell_degree(&c_minor, d), Style::English);
            spelled += " ";
        }
        assert_eq!(spelled, "C D E\u{266D} F G A\u{266D} B\u{266D} ");
        let mut sig = signature_of(&c_minor);
        assert!(sig.flats == 3 && sig.sharps == 0 && sig.raised.is_none());
        assert_eq!(named(&sig.notes[0], Style::English), "B\u{266D}");
        assert_eq!(named(&sig.notes[2], Style::English), "A\u{266D}");
        assert!(signature_of(&Scale { tonic: 0, mode: Mode::Ionian }).notes.is_empty());
        assert_eq!(signature_of(&Scale { tonic: 0, mode: Mode::Mixolydian }).flats, 1);
        assert_eq!(signature_of(&Scale { tonic: 0, mode: Mode::Dorian }).flats, 2);
        assert_eq!(signature_of(&Scale { tonic: 0, mode: Mode::Phrygian }).flats, 4);
        assert_eq!(signature_of(&Scale { tonic: 0, mode: Mode::Lydian }).sharps, 1);
        assert_eq!(signature_of(&Scale { tonic: 0, mode: Mode::Locrian }).flats, 5);
        sig = signature_of(&Scale { tonic: 9, mode: Mode::HarmonicMinor });
        assert!(sig.notes.is_empty() && sig.raised.is_some());
        assert_eq!(named(&sig.raised.unwrap(), Style::English), "G\u{266F}");
        assert_eq!(signature_of(&Scale { tonic: 6, mode: Mode::Ionian }).sharps, 6);
        assert_eq!(signature_of(&Scale { tonic: 3, mode: Mode::Aeolian }).flats, 6);
        assert_eq!(named(&spell_degree(&Scale { tonic: 10, mode: Mode::Ionian }, 0), Style::English), "B\u{266D}");
        assert_eq!(named(&spell_degree(&Scale { tonic: 10, mode: Mode::Ionian }, 0), Style::Solfege), "Si\u{266D}");
        assert_eq!(named(&spell_degree(&Scale { tonic: 10, mode: Mode::Ionian }, 0), Style::Germanic), "B");
        assert_eq!(named(&spell_degree(&Scale { tonic: 0, mode: Mode::Ionian }, 6), Style::Germanic), "H");
        assert!(chord_suffix(&[0, 3, 7]) == "m" && chord_suffix(&[0, 4, 7, 10]) == "7" && chord_suffix(&[0, 4, 7, 11]) == "maj7");
        assert!(chord_suffix(&[0, 3, 6, 10]) == "m7\u{266D}5" && chord_suffix(&[0, 3, 6]) == "\u{B0}" && chord_suffix(&[0, 4, 8]) == "+");
        assert!(chord_suffix(&[0, 3, 7, 10, 14]) == "m9" && chord_suffix(&[0, 4, 7, 14]) == "add9" && chord_suffix(&[0, 5, 7]) == "sus4");
        assert_eq!(numeral(&Scale { tonic: 0, mode: Mode::Ionian }, 5, Quality::Minor), "iv");
        assert_eq!(numeral(&Scale { tonic: 0, mode: Mode::Ionian }, 10, Quality::Major), "\u{266D}VII");
        assert_eq!(numeral(&Scale { tonic: 0, mode: Mode::Ionian }, 6, Quality::Diminished), "\u{266F}iv\u{B0}");
        assert_eq!(numeral(&Scale { tonic: 0, mode: Mode::Ionian }, 6, Quality::Major), "\u{266D}V");
        assert!(movement(0, 5).up == 5 && movement(0, 5).down == 7 && movement(0, 5).up_first);
        assert!(movement(0, 10).up == 10 && movement(0, 10).down == 2 && !movement(0, 10).up_first);
        assert!(interval_name(5) == "Perfect 4th" && interval_name(7) == "Perfect 5th" && interval_name(6) == "Tritone");
        assert_eq!(current_style(), notenames::style());
    }

    // modal190mc_key_from_chord_and_context
    #[test]
    fn key_from_chord_and_context() {
        let mut a = analyse(&[60, 64, 67], &[vec![57, 60, 64], vec![53, 57, 60], vec![55, 59, 62]], None, None, None);
        assert!(a.valid && a.key.tonic == 0 && a.key.mode == Mode::Ionian && a.quality == Quality::Major && a.context_chords == 3);
        assert_eq!(numeral(&a.key, a.chord.root, a.quality), "I");
        a = analyse(&[60, 64, 67], &[vec![58, 62, 65], vec![53, 57, 60]], None, None, None);
        assert!(a.key.tonic == 5 && a.key.mode == Mode::Ionian && numeral(&a.key, a.chord.root, a.quality) == "V");
        assert_eq!(analyse(&[57, 60, 64], &[], None, None, None).key.mode, Mode::Aeolian);
        a = analyse(&[62, 65, 69], &[vec![60, 64, 67], vec![53, 57, 60], vec![55, 59, 62]], None, None, None);
        assert!(a.key.tonic == 0 && a.key.mode == Mode::Ionian && numeral(&a.key, a.chord.root, a.quality) == "ii");
        a = analyse(&[62, 65, 69], &[vec![58, 62, 65], vec![57, 61, 64]], None, None, None);
        assert!(a.key.tonic == 2 && a.key.mode == Mode::Aeolian);
        a = analyse(&[64, 68, 71], &[vec![57, 60, 64], vec![62, 65, 69]], None, None, None);
        assert!(a.key.tonic == 9 && a.key.mode == Mode::Aeolian && numeral(&a.key, a.chord.root, a.quality) == "V");
        a = analyse(&[59, 62, 65], &[], None, None, None);
        assert!(
            (a.key.tonic == 11 && a.key.mode == Mode::Locrian) || (a.key.tonic == 0 && a.key.mode == Mode::Ionian)
        );
        a = analyse(&[52, 55, 60], &[], None, None, None);
        assert!(a.chord.root == 0 && a.chord.bass == 4 && a.key.tonic == 0);
        a = analyse(&[60, 64, 67], &[], None, Some(7), Some(Mode::Mixolydian));
        assert!(a.key.tonic == 7 && a.key.mode == Mode::Mixolydian && a.forced_tonic && a.forced_mode);
        a = analyse(&[60, 64, 67], &[], Some(KeyHint::from_scale(&Scale { tonic: 5, mode: Mode::Ionian })), None, None);
        assert!(a.key.tonic == 5 && a.key.mode == Mode::Ionian && a.hinted && numeral(&a.key, a.chord.root, a.quality) == "V");
        assert!(!analyse(&[], &[], None, None, None).valid);
    }

    // modal190mc_context_chords_from_notes
    #[test]
    fn context_chords_from_notes() {
        let mut notes: Vec<Note> = Vec::new();
        let mut add = |key: i32, start: i64, length: i64, channel: i32| {
            let mut n = Note::default();
            n.key = key;
            n.start = start;
            n.length = length;
            n.channel = channel;
            notes.push(n);
        };
        let bar = 4 * PPQ;
        for k in [57, 60, 64] {
            add(k, 0, bar, 0); // Am
        }
        for k in [53, 57, 60] {
            add(k, bar, bar, 0); // F
        }
        add(79, bar + bar / 2, bar / 4, 0); // a single melody note: not a chord
        for k in [55, 59, 62] {
            add(k, 2 * bar, bar, 0); // G
        }
        for k in [40, 47] {
            add(k, 2 * bar, bar, 1); // another channel: not read
        }
        for k in [60, 64, 67] {
            add(k, 3 * bar, bar, 0); // C (the selection)
        }
        let ctx = context_chords(&notes, 0, 3 * bar, 4, &[]);
        assert_eq!(ctx.len(), 3);
        assert!(ctx[0] == vec![57, 60, 64] && ctx[2] == vec![55, 59, 62]);
        assert_eq!(context_chords(&notes, 0, 3 * bar, 2, &[]).len(), 2);
        assert!(context_chords(&notes, 0, 0, 4, &[]).is_empty());
    }

    // tests/ChordKey190tyTests.inc
    fn ch(root: i32, intervals: &[i32]) -> Vec<i32> {
        intervals.iter().map(|i| root + i).collect()
    }
    fn maj(root: i32) -> Vec<i32> {
        ch(root, &[0, 4, 7])
    }
    fn mnr(root: i32) -> Vec<i32> {
        ch(root, &[0, 3, 7])
    }
    fn dom7(root: i32) -> Vec<i32> {
        ch(root, &[0, 4, 7, 10])
    }
    fn min7(root: i32) -> Vec<i32> {
        ch(root, &[0, 3, 7, 10])
    }
    fn maj7(root: i32) -> Vec<i32> {
        ch(root, &[0, 4, 7, 11])
    }
    fn is(a: &Analysis, tonic: i32, mode: Mode) -> bool {
        a.valid && a.key.tonic == tonic && a.key.mode == mode
    }
    fn figure(a: &Analysis) -> String {
        numeral_figure(&a.key, &a.chord, a.quality)
    }

    #[test]
    fn c_f_dm7_is_c_major_ii7() {
        let a = analyse(&[62, 65, 69, 72], &[maj(60), maj(65)], None, None, None);
        assert!(is(&a, 0, Mode::Ionian) && a.context_chords == 2);
        assert!(numeral(&a.key, a.chord.root, a.quality) == "ii" && figure(&a) == "ii7");
        assert_eq!(named(&spell_in(&a.key, a.chord.root, a.quality), Style::English), "D");
        assert!(a.runner_up.is_some() && a.score > a.runner_up_score);
        let hinted = analyse(&[62, 65, 69, 72], &[maj(60), maj(65)], Some(KeyHint::new(0, vec![0, 2, 4, 5, 7, 9, 11])), None, None);
        assert!(is(&hinted, 0, Mode::Ionian) && hinted.hinted && hinted.score - hinted.runner_up_score > a.score - a.runner_up_score);
        let shot = analyse(&[62, 65, 69, 72, 76], &[vec![60, 64, 67, 71, 74], vec![65, 69, 72, 76, 79]], None, None, None);
        assert!(is(&shot, 0, Mode::Ionian) && numeral(&shot.key, shot.chord.root, shot.quality) == "ii");
        let from_chord = analyse(&[62, 65, 69, 72], &[maj(60), maj(65)], None, Some(2), None);
        assert!(from_chord.key.tonic == 2 && from_chord.forced_tonic && figure(&from_chord) == "i7");
    }

    #[test]
    fn minor_key_with_its_dominant() {
        let a = analyse(&dom7(64), &[mnr(57), mnr(62)], None, None, None);
        assert!(is(&a, 9, Mode::Aeolian) && figure(&a) == "V7");
        let a = analyse(&maj(64), &[mnr(57), maj(55), maj(53)], None, None, None);
        assert!(is(&a, 9, Mode::Aeolian) && numeral(&a.key, a.chord.root, a.quality) == "V");
        assert!(is(&analyse(&mnr(62), &[dom7(57)], None, None, None), 2, Mode::Aeolian));
    }

    #[test]
    fn mixolydian_choice_documented() {
        let a = analyse(&maj(65), &[maj(60), maj(58)], None, None, None);
        assert!(is(&a, 0, Mode::Mixolydian) && numeral(&a.key, a.chord.root, a.quality) == "IV");
        assert_eq!(numeral(&a.key, 10, Quality::Major), "\u{266D}VII");
        let hinted = analyse(&maj(65), &[maj(60), maj(58)], Some(KeyHint::from_scale(&Scale { tonic: 0, mode: Mode::Ionian })), None, None);
        assert!(is(&hinted, 0, Mode::Ionian) && numeral(&hinted.key, hinted.chord.root, hinted.quality) == "IV");
        assert_eq!(numeral(&hinted.key, 10, Quality::Major), "\u{266D}VII");
        let a = analyse(&maj(60), &[maj(58), maj(65)], None, None, None);
        assert!(is(&a, 5, Mode::Ionian) && numeral(&a.key, a.chord.root, a.quality) == "V");
    }

    #[test]
    fn common_progressions() {
        assert!(is(&analyse(&maj(60), &[mnr(57), maj(53), maj(55)], None, None, None), 0, Mode::Ionian));
        let mut a = analyse(&maj7(60), &[min7(62), dom7(55)], None, None, None);
        assert!(is(&a, 0, Mode::Ionian) && figure(&a) == "Imaj7");
        a = analyse(&dom7(55), &[min7(62)], None, None, None);
        assert!(is(&a, 0, Mode::Ionian) && figure(&a) == "V7");
        assert!(is(&analyse(&mnr(62), &[maj(60), maj(65), maj(67)], None, None, None), 0, Mode::Ionian));
        assert!(is(&analyse(&maj(58), &[mnr(60), maj(56)], None, None, None), 0, Mode::Aeolian));
        assert!(is(&analyse(&maj(60), &[], None, None, None), 0, Mode::Ionian));
        assert!(is(&analyse(&mnr(62), &[], None, None, None), 2, Mode::Aeolian));
        // the diminished sevenths' figures
        let half_dim = Chord { root: 11, intervals: vec![0, 3, 6, 10], bass: -1 };
        let full_dim = Chord { root: 8, intervals: vec![0, 3, 6, 9], bass: -1 };
        assert_eq!(numeral_figure(&Scale { tonic: 0, mode: Mode::Ionian }, &half_dim, Quality::Diminished), "vii\u{F8}7");
        assert_eq!(numeral_figure(&Scale { tonic: 9, mode: Mode::HarmonicMinor }, &full_dim, Quality::Diminished), "vii\u{B0}7");
    }

    #[test]
    fn scale_hint_decides_ambiguity() {
        let c_major = KeyHint::new(0, vec![0, 2, 4, 5, 7, 9, 11]);
        let a_minor = KeyHint::new(9, vec![0, 2, 3, 5, 7, 8, 10]);
        assert!(is(&analyse(&maj(67), &[maj(65)], None, None, None), 0, Mode::Ionian));
        assert!(is(&analyse(&maj(67), &[maj(65)], Some(a_minor.clone()), None, None), 9, Mode::Aeolian));
        assert!(is(&analyse(&maj(67), &[maj(65)], Some(c_major.clone()), None, None), 0, Mode::Ionian));
        let lp = vec![mnr(57), maj(53), maj(60)];
        assert!(is(&analyse(&maj(55), &lp, Some(c_major.clone()), None, None), 0, Mode::Ionian));
        assert!(is(&analyse(&maj(55), &lp, Some(a_minor), None, None), 9, Mode::Aeolian));
        assert!(is(&analyse(&mnr(59), &[maj(62), maj(67), maj(69)], Some(c_major.clone()), None, None), 2, Mode::Ionian));
        assert!(is(&analyse(&dom7(64), &[mnr(57), mnr(62)], Some(c_major), None, None), 9, Mode::Aeolian));
        assert!(is(&analyse(&maj(67), &[maj(65)], Some(KeyHint::new(0, vec![0, 2, 4, 7, 9])), None, None), 0, Mode::Ionian));
        assert!(!analyse(&maj(67), &[maj(65)], Some(KeyHint::default()), None, None).hinted);
        let dorian = analyse(&maj(67), &[maj(65)], None, None, Some(Mode::Dorian));
        assert!(dorian.key.mode == Mode::Dorian && dorian.key.tonic == 2 && dorian.forced_mode);
        let hm = analyse(&dom7(64), &[mnr(57), mnr(62)], None, None, Some(Mode::HarmonicMinor));
        assert!(hm.key.tonic == 9 && hm.key.mode == Mode::HarmonicMinor);
    }

    // tests/Modal190mcTests.inc
    fn borrowed_name(b: &Borrowed) -> String {
        spelled_name(&b.root, Style::English) + &chord_suffix(&b.chord.intervals)
    }
    fn find_key(keys: &[RelatedKey], tonic: i32, mode: Mode) -> Option<&RelatedKey> {
        keys.iter().find(|k| k.scale.tonic == tonic && k.scale.mode == mode)
    }

    #[test]
    fn related_keys_and_borrowed_chords() {
        let a = analyse(&[60, 64, 67], &[vec![57, 60, 64], vec![53, 57, 60], vec![55, 59, 62]], None, None, None);
        let keys = related_keys(&a);
        assert!(!keys.is_empty());
        assert!(keys[0].scale.tonic == 0 && keys[0].scale.mode == Mode::Aeolian && keys[0].rank == 1);
        assert_eq!(relation_name(keys[0].relation, a.key.mode, keys[0].scale.mode), "Parallel minor");
        assert!(keys[1].scale.mode == Mode::Mixolydian && keys[2].scale.mode == Mode::Dorian);
        let g = find_key(&keys, 7, Mode::Ionian);
        let f = find_key(&keys, 5, Mode::Ionian);
        let am = find_key(&keys, 9, Mode::HarmonicMinor);
        assert!(g.is_some_and(|g| g.relation == Relation::Dominant));
        assert!(f.is_some_and(|f| f.relation == Relation::Subdominant));
        assert!(am.is_some_and(|am| am.relation == Relation::Relative && am.rank < g.unwrap().rank));
        assert_eq!(keys.last().unwrap().scale.mode, Mode::Locrian);
        assert!(find_key(&keys, 0, Mode::Ionian).is_none());

        let chords = borrowed_chords(&a, &keys[0]);
        assert_eq!(chords.len(), 7);
        assert_eq!(borrowed_name(&chords[0]), "Fm");
        assert_eq!(borrowed_name(&chords[1]), "B\u{266D}");
        assert_eq!(borrowed_name(&chords[2]), "A\u{266D}");
        assert_eq!(borrowed_name(&chords[3]), "E\u{266D}");
        assert_eq!(borrowed_name(&chords[4]), "Cm");
        assert_eq!(borrowed_name(&chords[5]), "Gm");
        assert_eq!(borrowed_name(&chords[6]), "D\u{B0}");
        assert!(chords[0].movement.up == 5 && chords[0].movement.down == 7 && chords[0].movement.up_first);
        assert!(interval_name(chords[0].movement.up) == "Perfect 4th" && interval_name(chords[0].movement.down) == "Perfect 5th");
        assert!(chords[0].numeral == "iv" && chords[0].common_tones == 1 && chords[0].mood[0] == "bittersweet");
        assert!(!chords[1].movement.up_first && interval_name(chords[1].movement.down) == "Major 2nd");
        assert!(chords[4].movement.up == 0 && chords[4].common_tones == 2);
        for c in &chords {
            assert!(c.rank >= 1 && !c.mood.is_empty());
        }
        let g = g.unwrap();
        let from_g = borrowed_chords(&a, g);
        assert!(!from_g.is_empty() && borrowed_name(&from_g[0]) == "D" && from_g[0].secondary_dominant && from_g[0].numeral == "V/V");
        assert!(from_g.len() > 1 && borrowed_name(&from_g[1]) == "F\u{266F}\u{B0}");
        let am = am.unwrap();
        let from_am = borrowed_chords(&a, am);
        assert!(!from_am.is_empty() && borrowed_name(&from_am[0]) == "E" && from_am[0].numeral == "V/vi");

        let m = analyse(&[57, 60, 64], &[], None, None, None);
        let mk = related_keys(&m);
        assert!(!mk.is_empty() && mk[0].scale.tonic == 9 && mk[0].scale.mode == Mode::Ionian);
        assert_eq!(relation_name(mk[0].relation, m.key.mode, mk[0].scale.mode), "Parallel major");
        let mc = borrowed_chords(&m, &mk[0]);
        assert!(mc.len() >= 3 && borrowed_name(&mc[0]) == "E" && borrowed_name(&mc[1]) == "D" && borrowed_name(&mc[2]) == "A");

        let sevenths = borrowed_chords_ext(&a, &keys[0], Extension::Seventh);
        assert!(!sevenths.is_empty() && borrowed_name(&sevenths[0]) == "Fm7" && borrowed_name(&sevenths[1]) == "B\u{266D}7");
        assert_eq!(borrowed_name(&borrowed_chords_ext(&a, &keys[0], Extension::Ninth)[0]), "Fm9");
        assert_eq!(borrowed_name(&borrowed_chords_ext(&a, &keys[0], Extension::Sus4)[1]), "B\u{266D}sus4");
        assert_eq!(borrowed_chords(&a, &keys[1]).len(), borrowed_chords(&a, &keys[1]).len());
    }

    #[test]
    fn voicing() {
        let fm = Chord { root: 5, intervals: vec![0, 3, 7], bass: -1 };
        assert_eq!(voice(&fm, &[60, 64, 67], Inversion::VoiceLed), vec![60, 65, 68]);
        assert_eq!(voice(&fm, &[60, 64, 67], Inversion::Root), vec![65, 68, 72]);
        assert_eq!(voice(&fm, &[60, 64, 67], Inversion::First), vec![56, 60, 65]);
        assert_eq!(voice(&fm, &[60, 64, 67], Inversion::Second), vec![60, 65, 68]);
        assert_eq!(voice(&fm, &[], Inversion::VoiceLed), vec![65, 68, 72]);
        let g7 = Chord { root: 7, intervals: vec![0, 4, 7, 10], bass: -1 };
        let third = voice(&g7, &[60, 64, 67], Inversion::Third);
        assert!(third.len() == 4 && third[0] % 12 == 5);
        let e = Chord { root: 4, intervals: vec![0, 4, 7], bass: -1 };
        assert_eq!(voice(&e, &[57, 60, 64], Inversion::VoiceLed), vec![56, 59, 64]);
        for k in voice(&e, &[124, 126, 127], Inversion::VoiceLed) {
            assert!((0..=127).contains(&k));
        }
    }

    #[test]
    fn favourites_ids_and_text() {
        let home = Scale { tonic: 0, mode: Mode::Ionian };
        let key = RelatedKey { scale: Scale { tonic: 9, mode: Mode::Aeolian }, relation: Relation::Parallel, rank: 1 };
        assert_eq!(favourite_id_key(&home, &key), "K:maj:9:5");
        let chord = Borrowed { chord: Chord { root: 5, intervals: vec![0, 3, 7], bass: -1 }, quality: Quality::Minor, ..Borrowed::default() };
        assert_eq!(favourite_id_chord(&home, &chord), "C:maj:5:1");
        let ids = vec!["a".to_string(), "b".to_string()];
        assert_eq!(favourites_text(&ids), "a;b");
        assert_eq!(favourites_from("a;b;a;;c"), vec!["a", "b", "c"]);
        let mut list = vec![1, 2, 3, 4];
        assert_eq!(pinned_first(&mut list, |v| v % 2 == 0), 2);
        assert_eq!(list, vec![2, 4, 1, 3]);
    }
}
