//! The chord panel's names and timing. Port of `src/core/ChordReadout.h` / `ChordReadout.cpp`.
//! No JUCE, no threads: the UI feeds it and shows what it says.

use std::array;

pub const NO_CHORD: &str = "---";
pub const MIN_KEYS: usize = 2;
pub const MAX_KEYS: usize = 10;
pub const CHANNELS: usize = 16;
pub const FOREVER_SECONDS: u32 = 10_000; // "Show forever"

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameOptions {
    pub sharps: bool,
    pub roman: bool,
    pub tonic: i32,
    /// Other note names ("Do", "Ré"...); `None`: C D E...
    pub notes: Option<[String; 12]>,
}

impl Default for NameOptions {
    fn default() -> Self {
        Self { sharps: true, roman: false, tonic: -1, notes: None }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeysName {
    pub text: String,
    /// Too many tensions to spell: one of [`novelty_names`], for the UI to translate.
    pub novelty: bool,
}

const GAP: i32 = -1; // a degree left out of the family (it keeps its place in the ranking)
const END: i32 = -2;

struct Family {
    suffix: &'static str,      // after a letter name
    roman_suffix: &'static str, // after a numeral
    lower_numeral: bool,
    likelihood: f64,
    degrees: [i32; 10], // semitones above the root, most telling first; -2 ends the list
}

const FAMILIES: [Family; 7] = [
    Family { suffix: "", roman_suffix: "", lower_numeral: false, likelihood: 1.0, degrees: [0, 4, 7, 10, 2, 11, 9, 6, 1, 5] },
    Family { suffix: "m", roman_suffix: "", lower_numeral: true, likelihood: 0.99, degrees: [0, 3, 7, 10, 2, 5, 8, 6, 9, END] },
    Family { suffix: "dim", roman_suffix: "ᵒ", lower_numeral: true, likelihood: 0.7, degrees: [0, 6, 3, 9, 2, 5, 8, END, END, END] },
    Family { suffix: "sus4", roman_suffix: "sus4", lower_numeral: false, likelihood: 0.6, degrees: [0, 5, 7, GAP, 10, 2, 9, END, END, END] },
    Family { suffix: "sus2", roman_suffix: "sus2", lower_numeral: false, likelihood: 0.59, degrees: [0, 2, 7, GAP, 10, 5, 9, END, END, END] },
    Family { suffix: "aug", roman_suffix: "aug", lower_numeral: false, likelihood: 0.5, degrees: [0, 4, 8, GAP, 10, 2, 5, END, END, END] },
    Family { suffix: "ø", roman_suffix: "ø", lower_numeral: true, likelihood: 0.48, degrees: [0, 6, 3, 10, 1, 5, 8, END, END, END] },
];
const DIM_FAMILY: usize = 2;
const HALF_DIM_FAMILY: usize = 6;

const RANK_WEIGHT: [f64; 10] = [1.0, 0.75, 0.75, 0.39, 0.3, 0.25, 0.16, 0.13, 0.11, 0.1];

// (single-precision literals on purpose: the scores must tie and break the same way as the measured values)
const LOW_KEY_BOOST: f64 = 1.11f32 as f64;
const EXTRA_OCTAVE_SHARE: f64 = 0.9f32 as f64;
const ROOT_IN_BASS_BOOST: f64 = 1.14f32 as f64;
const WITHOUT_BASS_SHARE: f64 = 0.06f32 as f64;
const LIKELIHOOD_SPREAD: f64 = 0.2f32 as f64;

const SHARP_NAMES: [&str; 12] = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
const FLAT_NAMES: [&str; 12] = ["C", "D♭", "D", "E♭", "E", "F", "G♭", "G", "A♭", "A", "B♭", "B"];
const NUMERALS: [&str; 12] = ["I", "♭II", "II", "♭III", "III", "IV", "♭V", "V", "♭VI", "VI", "♭VII", "VII"];
const INTERVALS: [&str; 13] = ["", "m 2nd", "M 2nd", "m 3rd", "M 3rd", "4th", "Tritone", "5th", "m 6th", "M 6th", "m 7th", "M 7th", "Octave"];

const DELTA: &str = "∆";

#[derive(Clone, Copy)]
struct Tension {
    text: &'static str,
    number: i32,
    accidental: i32, // sorts after the plain one: none, flat, sharp
}

// semitones above the root, spelled without a seventh in the chord and with one
const PLAIN_TENSIONS: [Tension; 12] = [
    Tension { text: "", number: 0, accidental: 0 },
    Tension { text: "♭9", number: 9, accidental: 1 },
    Tension { text: "9", number: 9, accidental: 0 },
    Tension { text: "♯9", number: 9, accidental: 2 },
    Tension { text: "♭4", number: 4, accidental: 1 },
    Tension { text: "4", number: 4, accidental: 0 },
    Tension { text: "♯4", number: 4, accidental: 2 },
    Tension { text: "5", number: 5, accidental: 0 },
    Tension { text: "♭6", number: 6, accidental: 1 },
    Tension { text: "6", number: 6, accidental: 0 },
    Tension { text: "", number: 0, accidental: 0 },
    Tension { text: "", number: 0, accidental: 0 },
];
const SEVENTH_TENSIONS: [Tension; 12] = [
    Tension { text: "", number: 0, accidental: 0 },
    Tension { text: "♭9", number: 9, accidental: 1 },
    Tension { text: "9", number: 9, accidental: 0 },
    Tension { text: "♯9", number: 9, accidental: 2 },
    Tension { text: "♭11", number: 11, accidental: 1 },
    Tension { text: "11", number: 11, accidental: 0 },
    Tension { text: "♯11", number: 11, accidental: 2 },
    Tension { text: "5", number: 5, accidental: 0 },
    Tension { text: "♭13", number: 13, accidental: 1 },
    Tension { text: "13", number: 13, accidental: 0 },
    Tension { text: "♯13", number: 13, accidental: 2 },
    Tension { text: "♯♯13", number: 13, accidental: 2 },
];
const NOVELTY_LIST: [&str; 9] =
    ["Too many notes", "Free jazz", "Spicy", "Who knows?", "Out there", "Wild", "Hands full", "Anything goes", "Cluster"];

pub fn novelty_names() -> &'static [&'static str; 9] {
    &NOVELTY_LIST
}

type Strengths = [f64; 12];

/// One pitch class's weight: its strongest key counts in full, its other octaves a little less.
fn strengths_of(keys: &[i32], low_key: i32, leave_out_low_key: bool) -> Strengths {
    let mut strongest = [0.0f64; 12];
    let mut others = [0.0f64; 12];
    for &key in keys {
        if leave_out_low_key && key == low_key {
            continue;
        }
        let value = if key == low_key { LOW_KEY_BOOST } else { 1.0 };
        let pc = key.rem_euclid(12) as usize;
        let top = strongest[pc];
        others[pc] += top.min(value);
        strongest[pc] = top.max(value);
    }
    let mut s = [0.0f64; 12];
    for i in 0..12 {
        s[i] = strongest[i] + others[i] * EXTRA_OCTAVE_SHARE;
    }
    s
}

fn fit(strengths: &Strengths, family: &Family, root: i32) -> f64 {
    let mut weights = [0.0f64; 12];
    for (rank, &degree) in family.degrees.iter().enumerate() {
        if degree == END {
            break;
        }
        if degree != GAP {
            weights[(degree + root).rem_euclid(12) as usize] = RANK_WEIGHT[rank];
        }
    }
    let match_: f64 = weights.iter().zip(strengths.iter()).map(|(a, b)| a * b).sum();
    match_ * ((family.likelihood - 0.5) * LIKELIHOOD_SPREAD + 1.0)
}

/// The two lowest keys below middle C (key 60 and up count as 60): a wide gap between them makes the lowest a bass.
#[derive(Clone, Copy)]
struct LowKeys {
    lowest: i32,
    gap_above: i32,
}

fn low_keys_of(keys: &[i32]) -> LowKeys {
    let (mut first, mut second) = (60, 60);
    for &key in keys {
        if key < first {
            second = first;
            first = key;
        } else if key < second {
            second = key;
        }
    }
    LowKeys { lowest: first, gap_above: second - first }
}

fn take(above: &mut Vec<i32>, semitones: i32) -> bool {
    if let Some(i) = above.iter().position(|&s| s == semitones) {
        above.remove(i);
        true
    } else {
        false
    }
}

fn has(above: &[i32], semitones: i32) -> bool {
    above.contains(&semitones)
}

fn spell_tensions(mut above: Vec<i32>, family_index: usize, novelty: &mut bool) -> String {
    let mut lead = String::new();
    let mut seventh = false;
    if take(&mut above, 11) {
        lead = DELTA.to_string();
        seventh = true;
    } else if family_index == DIM_FAMILY && has(&above, 9) {
        seventh = take(&mut above, 9);
    } else if has(&above, 10) {
        seventh = take(&mut above, 10);
    } else if !above.is_empty() {
        lead = "add".to_string();
    }

    let table = if seventh { &SEVENTH_TENSIONS } else { &PLAIN_TENSIONS };
    let mut parts: Vec<Tension> = Vec::new();
    if seventh {
        parts.push(Tension { text: "7", number: 7, accidental: 0 });
    }
    for &semitones in &above {
        parts.push(table[semitones as usize]);
    }
    parts.sort_by(|a, b| if a.number != b.number { a.number.cmp(&b.number) } else { a.accidental.cmp(&b.accidental) });

    // a stack of thirds says only its top: 7 9 11 is "11"
    if seventh {
        for top in [13, 11, 9] {
            const STACK: [i32; 4] = [7, 9, 11, 13];
            let length = if top == 13 {
                4
            } else if top == 11 {
                3
            } else {
                2
            };
            let mut whole = parts.len() >= length;
            for i in 0..length {
                if whole {
                    whole = parts[i].number == STACK[i] && parts[i].accidental == 0;
                }
            }
            if whole {
                parts.drain(0..length - 1);
                break;
            }
        }
    }

    if parts.len() >= 5 {
        *novelty = true;
        return String::new();
    }
    if parts.len() == 4 {
        // room for three: a plain number goes first
        let plain = parts.iter().position(|t| t.accidental == 0);
        parts.remove(plain.unwrap_or(0));
    }

    let mut text = lead;
    let mut ends_in_digit = false;
    for part in &parts {
        if ends_in_digit && part.accidental == 0 {
            text.push(',');
        }
        text.push_str(part.text);
        ends_in_digit = true; // (every spelling ends in its number)
    }
    text
}

fn replace_first(s: &mut String, from: &str, to: &str) {
    if let Some(at) = s.find(from) {
        s.replace_range(at..at + from.len(), to);
    }
}

fn ends_with(s: &str, tail: &str) -> bool {
    s.len() >= tail.len() && s.ends_with(tail)
}

/// Names a set of MIDI keys: two keys are an interval ("M 3rd"), three or more are scored
/// against the chord families ("C", "Am 7", "G 7,♭9", "C ∆", "Bø", "C/E"). Keys are as
/// played, no duplicates. Fewer than two: an empty name.
pub fn name_keys(keys: &[i32], options: &NameOptions) -> KeysName {
    if keys.len() < 2 {
        return KeysName::default();
    }

    if keys.len() == 2 {
        let span = (keys[0] - keys[1]).abs();
        if span == 0 {
            return KeysName::default();
        }
        let within = if span % 12 == 0 { 12 } else { span % 12 };
        let mut text = INTERVALS[within as usize].to_string();
        if span > 12 {
            text.push_str(" +");
        }
        return KeysName { text, novelty: false };
    }

    let low = low_keys_of(keys);
    let has_bass = low.gap_above > 6;
    let bass_class = if has_bass { low.lowest.rem_euclid(12) } else { -1 };
    let all = strengths_of(keys, if has_bass { low.lowest } else { -1 }, false);
    let rest = strengths_of(keys, if has_bass { low.lowest } else { -1 }, true);

    let (mut best_root, mut best_family) = (0i32, 0usize);
    let mut best_score = -1.0f64;
    for root in 0..12 {
        for (f, family) in FAMILIES.iter().enumerate() {
            let mut score = fit(&all, family, root);
            if has_bass {
                score = if root == bass_class { score * ROOT_IN_BASS_BOOST } else { score + fit(&rest, family, root) * WITHOUT_BASS_SHARE };
            }
            if score > best_score {
                best_score = score;
                best_root = root;
                best_family = f;
            }
        }
    }

    let family = &FAMILIES[best_family];
    let note_name = |pitch_class: i32| -> String {
        if let Some(notes) = &options.notes {
            return notes[pitch_class.rem_euclid(12) as usize].clone();
        }
        if options.sharps {
            SHARP_NAMES[pitch_class.rem_euclid(12) as usize].to_string()
        } else {
            FLAT_NAMES[pitch_class.rem_euclid(12) as usize].to_string()
        }
    };

    let mut name;
    if options.roman && options.tonic >= 0 {
        name = NUMERALS[(best_root - options.tonic + 12).rem_euclid(12) as usize].to_string();
        if family.lower_numeral {
            name = name
                .chars()
                .map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c })
                .collect();
        }
        name.push_str(family.roman_suffix);
    } else {
        name = note_name(best_root) + family.suffix;
    }

    // what the keys add to the family's first three notes (the bass stands apart)
    let mut above: Vec<i32> = Vec::new();
    for &key in keys {
        if has_bass && key == low.lowest {
            continue;
        }
        let semitones = (key.rem_euclid(12) - best_root + 12).rem_euclid(12);
        let in_triad = family.degrees[..3].contains(&semitones);
        if !in_triad && !above.contains(&semitones) {
            above.push(semitones);
        }
    }

    let mut novelty = false;
    let tensions = spell_tensions(above, best_family, &mut novelty);
    if novelty {
        // (any of them will do; the same keys keep the same one)
        let seed: i32 = keys.iter().sum();
        return KeysName { text: NOVELTY_LIST[seed.rem_euclid(9) as usize].to_string(), novelty: true };
    }

    if !tensions.is_empty() {
        name.push(' ');
        name.push_str(&tensions);
    }

    // the usual shorthands
    if ends_with(&name, &format!("{DELTA}7")) {
        name.pop();
    } else if ends_with(&name, &format!("{} 7", FAMILIES[HALF_DIM_FAMILY].suffix)) {
        name.truncate(name.len() - 2);
    }
    replace_first(&mut name, "9,13", "13");
    if let Some(sus) = name.find("sus") {
        if sus + 4 < name.len() {
            let word = name[sus..sus + 4].to_string();
            name.replace_range(sus..sus + 4, "");
            name.push_str(&word);
        }
    }

    if has_bass && best_root != bass_class {
        name.push('/');
        name.push_str(&note_name(bass_class));
    }
    KeysName { text: name, novelty: false }
}

/// What the panel shows. Note-on shows at once; note-off waits for the hold time; a Piano
/// Roll selection stays at least 2 s. Each MIDI channel counts its own keys.
#[derive(Clone, Debug)]
pub struct Readout {
    options: NameOptions,
    delay_ms: u32,
    hold_ms: u32,
    since_ms: u32,
    waiting: bool,
    waiting_novelty: bool,
    shown_novelty: bool,
    shown: String,
    next: String,
    keys: [Vec<i32>; CHANNELS],
}

impl Default for Readout {
    fn default() -> Self {
        Self {
            options: NameOptions::default(),
            delay_ms: 0,
            hold_ms: 0,
            since_ms: 0,
            waiting: false,
            waiting_novelty: false,
            shown_novelty: false,
            shown: NO_CHORD.to_string(),
            next: String::new(),
            keys: array::from_fn(|_| Vec::new()),
        }
    }
}

impl Readout {
    pub fn set_options(&mut self, o: NameOptions) {
        self.options = o;
    }
    pub fn options(&self) -> &NameOptions {
        &self.options
    }

    /// The "Display delay for played chords" in milliseconds (0 = None). Lets a waiting change through at the next tick.
    pub fn set_delay_ms(&mut self, ms: u32) {
        self.delay_ms = ms;
        self.hold_ms = 0;
    }
    pub fn delay_ms(&self) -> u32 {
        self.delay_ms
    }

    pub fn note(&mut self, channel: i32, key: i32, on: bool, now_ms: u32) {
        if channel < 0 || channel >= CHANNELS as i32 {
            return;
        }
        let held = &mut self.keys[channel as usize];
        match held.iter().position(|&k| k == key) {
            Some(at) if !on => {
                held.remove(at);
            }
            None if on => held.push(key),
            _ => {}
        }

        let name = self.describe(&self.keys[channel as usize]);
        self.hold_ms = self.delay_ms.max(100);
        if on {
            self.shown = name.text;
            self.shown_novelty = name.novelty;
            self.waiting = false;
        } else {
            self.next = name.text;
            self.waiting_novelty = name.novelty;
            self.waiting = true;
            self.since_ms = now_ms;
        }
    }

    pub fn selection(&mut self, mut selected: Vec<i32>, now_ms: u32) {
        selected.sort();
        selected.dedup();
        let name = if (MIN_KEYS..=MAX_KEYS).contains(&selected.len()) {
            name_keys(&selected, &self.options)
        } else {
            KeysName::default()
        };
        self.shown = name.text;
        self.shown_novelty = name.novelty;
        self.next = NO_CHORD.to_string();
        self.waiting_novelty = false;
        self.waiting = true;
        self.since_ms = now_ms;
        self.hold_ms = self.delay_ms.max(2000);
    }

    /// Returns true when the text changed.
    pub fn tick(&mut self, now_ms: u32) -> bool {
        if !self.waiting || now_ms.wrapping_sub(self.since_ms) < self.hold_ms {
            return false;
        }
        self.waiting = false;
        let changed = self.shown != self.next;
        self.shown = self.next.clone();
        self.shown_novelty = self.waiting_novelty;
        changed
    }

    pub fn text(&self) -> &str {
        &self.shown
    }
    pub fn last_was_novelty(&self) -> bool {
        self.shown_novelty
    }
    pub fn held(&self, channel: i32) -> &[i32] {
        if channel < 0 || channel >= CHANNELS as i32 {
            return &[];
        }
        &self.keys[channel as usize]
    }

    fn describe(&self, k: &[i32]) -> KeysName {
        if k.len() < MIN_KEYS || k.len() > MAX_KEYS {
            return KeysName { text: NO_CHORD.to_string(), novelty: false };
        }
        name_keys(k, &self.options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(keys: &[i32], sharps: bool) -> String {
        name_keys(keys, &NameOptions { sharps, ..Default::default() }).text
    }

    #[test]
    fn chord_names() {
        assert!(name(&[60], true).is_empty());
        assert_eq!(name(&[60, 64], true), "M 3rd");
        assert_eq!(name(&[60, 67], true), "5th");
        assert_eq!(name(&[60, 72], true), "Octave");
        assert_eq!(name(&[60, 84], true), "Octave +");
        assert_eq!(name(&[64, 60], true), "M 3rd");
        assert_eq!(name(&[60, 64, 67], true), "C");
        assert_eq!(name(&[69, 72, 76], true), "Am");
        assert_eq!(name(&[69, 72, 76, 79], true), "Am 7");
        assert_eq!(name(&[67, 71, 74, 77], true), "G 7");
        assert_eq!(name(&[60, 64, 67, 71], true), "C ∆");
        assert_eq!(name(&[61, 65, 68], true), "C♯");
        assert_eq!(name(&[61, 65, 68], false), "D♭");
        assert_eq!(name(&[48, 64, 67, 72], true), "C"); // the bass is the root
        assert_eq!(name(&[40, 60, 67, 72], true), "C/E"); // a bass far below
        assert_eq!(name(&[60, 65, 67], true), "Csus4");
        assert_eq!(name(&[60, 62, 67], true), "Gsus4"); // (the same notes as Csus2: sus4 is the likelier family)
    }

    #[test]
    fn chord_novelty_past_four_tensions() {
        let n = name_keys(&[60, 61, 62, 63, 64, 65, 66, 67, 68], &NameOptions::default());
        if n.novelty {
            assert!(novelty_names().iter().any(|s| n.text == *s));
        }
        for s in novelty_names() {
            assert!(*s != "Jaazzz" && *s != "Mayhem");
        }
    }

    #[test]
    fn chord_roman_needs_a_key() {
        let mut o = NameOptions { roman: true, ..Default::default() };
        assert_eq!(name_keys(&[67, 71, 74], &o).text, "G"); // no key: letter names
        o.tonic = 0;
        assert_eq!(name_keys(&[67, 71, 74], &o).text, "V");
        assert_eq!(name_keys(&[69, 72, 76], &o).text, "vi");
        assert_eq!(name_keys(&[63, 67, 70], &o).text, "♭III");
        o.tonic = 7;
        assert_eq!(name_keys(&[67, 71, 74], &o).text, "I");
    }

    #[test]
    fn chord_timing() {
        let mut r = Readout::default();
        assert_eq!(r.text(), NO_CHORD);
        r.note(0, 60, true, 0);
        assert_eq!(r.text(), NO_CHORD); // one key
        r.note(0, 64, true, 0);
        assert_eq!(r.text(), "M 3rd"); // note-on: at once
        r.note(0, 67, true, 10);
        assert_eq!(r.text(), "C");
        r.note(0, 67, false, 1000); // note-off: 100 ms later with no delay
        assert_eq!(r.text(), "C");
        assert!(!r.tick(1099));
        assert_eq!(r.text(), "C");
        assert!(r.tick(1100));
        assert_eq!(r.text(), "M 3rd");

        // the keys of another channel don't add up
        r.note(1, 67, true, 2000);
        assert_eq!(r.text(), NO_CHORD);
        r.note(1, 67, false, 2000);
        r.tick(2200);

        r.note(0, 64, false, 3000);
        r.note(0, 60, false, 3000);
        r.tick(3100);
        assert_eq!(r.text(), NO_CHORD);

        // Display delay: a released chord stays
        r.set_delay_ms(3000);
        r.note(0, 60, true, 4000);
        r.note(0, 64, true, 4000);
        r.note(0, 67, true, 4000);
        r.note(0, 60, false, 5000);
        r.note(0, 64, false, 5000);
        r.note(0, 67, false, 5000);
        assert!(!r.tick(7999));
        assert_eq!(r.text(), "C");
        assert!(r.tick(8000));
        assert_eq!(r.text(), NO_CHORD);
        // Show forever: 10000 s
        r.set_delay_ms(FOREVER_SECONDS * 1000);
        r.note(0, 60, true, 0);
        r.note(0, 64, true, 0);
        r.note(0, 67, true, 0);
        r.note(0, 67, false, 1);
        assert!(!r.tick(9_999_000));
        assert_eq!(r.text(), "C");
        r.note(0, 60, false, 1);
        r.note(0, 64, false, 1);

        // more than ten keys: no name
        let mut many = Readout::default();
        for k in 0..11 {
            many.note(0, 40 + k * 2, true, 0);
        }
        assert_eq!(many.text(), NO_CHORD);
    }

    #[test]
    fn chord_selection_shows_at_least_2_seconds() {
        let mut r = Readout::default();
        r.selection(vec![60, 64, 67, 60], 1000); // (the same key twice counts once)
        assert_eq!(r.text(), "C");
        assert!(!r.tick(2999));
        assert_eq!(r.text(), "C");
        assert!(r.tick(3000));
        assert_eq!(r.text(), NO_CHORD);
        r.selection(vec![60], 4000); // one key: empty, then ---
        assert!(r.text().is_empty());
        r.tick(6000);
        assert_eq!(r.text(), NO_CHORD);
    }

    // Round 181b: names measured from FL 2026's own naming function on random key sets.
    fn check(rows: &[(&[i32], &str)], options: &NameOptions) {
        for (keys, expected) in rows {
            assert_eq!(&name_keys(keys, options).text, expected, "keys {keys:?}");
        }
    }

    #[test]
    fn chord_names_match_the_measured_fl_sample() {
        check(
            &[
                (&[36, 45, 47, 53, 56, 59, 71, 86], "Bø 7,13/C"),
                (&[41, 48, 51, 53, 68, 69, 79, 83], "F 9♯9♯11"),
                (&[36, 61, 62, 66], "D ∆/C"),
                (&[37, 41, 72, 73, 79, 83], "C♯ ∆7♯11♯13"),
                (&[47, 64, 65, 69], "Bø 7,11"),
                (&[54, 57, 59, 69, 74, 79, 85, 92, 95], "Bm 13♭13"),
                (&[47, 65, 70, 71], "Bdim ∆"),
                (&[51, 58, 62], "D♯ ∆"),
                (&[36, 60, 62, 67], "Csus2"),
                (&[36, 61, 64, 70], "A♯dim/C"),
                (&[42, 58, 63, 76, 85, 89], "F♯ ∆7,13♯13"),
                (&[38, 51, 55, 64, 65, 74, 76, 81, 94], "Dm add♭6,9♭9"),
                (&[38, 40, 44, 47, 49, 53, 57, 76, 80], "E ♭9,11,13"),
                (&[62, 68, 71], "G♯dim"),
                (&[35, 66, 69, 70], "B ∆7♯13"),
                (&[48, 67, 81, 82, 83, 92], "C ∆13♭13♯13"),
                (&[50, 65, 69], "Dm"),
                (&[37, 44, 58, 62, 64, 66, 73, 88], "C♯m add4,6♭9"),
                (&[39, 45, 46, 48, 71, 82], "D♯m add♯4,6♭6"),
                (&[48, 50, 79, 81, 85], "D ∆7♯13sus4"),
                (&[42, 46, 48, 59, 62, 68, 74, 90], "F♯aug add4♯4,9"),
                (&[49, 52, 58], "A♯dim"),
                (&[37, 63, 70, 72, 73], "A♯m add4,9/C♯"),
                (&[37, 40, 48, 49, 91], "C♯dim ∆"),
                (&[30, 33, 38, 43], "D add4"),
                (&[41, 46, 54, 61, 79, 84, 95], "F♯ ∆♭9,11♯11"),
                (&[36, 40, 41, 43, 46, 47, 48, 53, 62, 92], "Fm ∆11♯11,13"),
                (&[45, 46, 51, 52, 58, 64, 66, 75, 76, 77], "Edim ∆9♭9,11"),
                (&[39, 47, 57, 66, 69, 81], "D♯dim add♭6"),
                (&[46, 47, 54, 62, 63, 70, 80, 83, 85], "G♯m 11♯11"),
                (&[37, 44, 48, 67, 68, 71, 76, 80, 81], "C♯m ∆♯11♭13♯13"),
                (&[62, 69, 71], "Bm 7"),
                (&[52, 64, 69, 71], "Esus4"),
                (&[39, 51, 59, 71, 80, 88], "G♯m add♭6/D♯"),
                (&[37, 42, 72, 76, 90, 92], "F♯ 9♯11"),
                (&[45, 48, 52, 62, 68, 70, 72, 74, 79, 84], "C 13♭13"),
                (&[39, 47, 51, 59, 74, 76, 80, 82, 86, 94], "G♯m add♯4♭6,9/D♯"),
                (&[40, 42, 56, 58, 60, 63, 72, 90], "G♯ 9♭13"),
                (&[52, 63, 65, 71], "E ∆7♭9"),
                (&[46, 62, 63, 65, 91], "A♯ add4,6"),
            ],
            &NameOptions::default(),
        );
        let flats = NameOptions { sharps: false, ..Default::default() };
        check(
            &[
                (&[39, 45, 50, 67, 78, 82, 91], "Gm ∆9♭13"),
                (&[37, 47, 51, 55, 58, 61, 81, 83], "B ∆9♭13♯13/D♭"),
                (&[45, 54, 57, 63, 87, 89], "E♭dim add9/A"),
                (&[41, 43, 47, 64, 84, 95], "Em add♭6♭9"),
                (&[47, 53, 56, 60], "Fm add♯4"),
                (&[41, 62, 67, 71], "G/F"),
                (&[36, 38, 48, 82, 87, 89], "Cm 11"),
                (&[46, 60, 65, 79, 80, 85, 86], "B♭ 9♯13"),
                (&[40, 41, 49, 60, 69, 84, 86], "F ∆7,13♭13"),
                (&[60, 61, 68, 69], "D♭ ∆7♭13"),
                (&[45, 48, 55, 56, 63, 83, 85, 88, 93, 95], "A ∆♯9♯11♯13"),
                (&[61, 62, 68, 71], "A♭dim add4"),
                (&[43, 59, 71, 73, 75, 80, 92, 94], "A♭m add4,9/G"),
                (&[24, 45, 53, 79], "F add9/C"),
                (&[37, 68, 69, 70, 71], "D♭m 7,13♭13"),
            ],
            &flats,
        );
        let in_c = NameOptions { roman: true, tonic: 0, ..Default::default() };
        check(
            &[
                (&[42, 49, 58, 67, 89, 90, 91, 93], "♭V ∆7♭9♯9"),
                (&[52, 66, 67, 70], "iiiᵒ add9"),
                (&[36, 58, 61, 79, 81], "vᵒ add9/C"),
                (&[41, 47, 52, 61, 77, 78, 95], "viiᵒ add4,5,9"),
                (&[51, 58, 59, 69, 71, 72], "VII ∆7♭9♯13/D♯"),
                (&[38, 44, 52, 57, 77, 78, 87], "II add♯4♭9♯9"),
                (&[24, 26, 50, 54], "II 7"),
                (&[45, 74, 75, 77, 92], "ii add♯4♭9/A"),
                (&[44, 58, 64, 70, 93], "♭viiø ∆/G♯"),
                (&[52, 60, 69, 71], "vi add9/E"),
                (&[55, 61, 63, 64], "♭iiᵒ add9"),
                (&[33, 45, 78, 82], "♭v add♭4/A"),
                (&[48, 52, 57], "vi"),
                (&[53, 55, 63], "♭III add9"),
                (&[45, 48, 49, 52, 70, 77, 82], "♭vii ∆9♯11"),
            ],
            &in_c,
        );
        let in_g = NameOptions { tonic: 7, ..in_c };
        check(
            &[
                (&[36, 43, 49, 71, 74, 76, 94], "IV ∆9♭9♯13"),
                (&[52, 64, 71, 76, 90, 94, 95], "VI add♯4,9"),
                (&[40, 47, 54, 66, 79, 85], "vi add6,9"),
                (&[48, 57, 66], "viiᵒ/C"),
                (&[37, 39, 50, 56, 87, 94], "♭VI ∆7♯13sus4"),
                (&[37, 42, 47, 54, 69, 93], "vii add4"),
                (&[37, 60, 73, 80, 82, 89], "♭V ∆7,13"),
                (&[46, 51, 54, 69, 70, 78, 88], "♭vi add♯4♭9"),
                (&[37, 51, 73, 74, 84, 85, 88, 89, 95], "♭V ∆♭9♯9♯13"),
                (&[39, 41, 55, 59, 64, 67, 80, 81, 85, 88], "II ∆♯11♭13♯13"),
            ],
            &in_g,
        );
    }

    #[test]
    fn chord_options_are_used() {
        let mut o = NameOptions::default();
        let names: [String; 12] = std::array::from_fn(|i| format!("N{i}"));
        o.notes = Some(names);
        assert_eq!(name_keys(&[60, 64, 67], &o).text, "N0");
        let mut r = Readout::default();
        r.set_options(o.clone());
        assert_eq!(r.options(), &o);
        r.set_delay_ms(50);
        assert_eq!(r.delay_ms(), 50);
        r.note(0, 60, true, 0);
        r.note(0, 64, true, 0);
        assert_eq!(r.held(0), &[60, 64][..]);
        assert_eq!(r.held(-1), &[] as &[i32]);
        r.note(0, 60, false, 0);
        assert_eq!(r.held(0), &[64][..]);
        assert!(!r.last_was_novelty());
    }
}
