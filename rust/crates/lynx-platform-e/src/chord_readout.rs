//! The chord panel's names and timing (`core/ChordReadout.h`): FL's chord detection names a set of
//! MIDI keys and the readout decides when to show them. No JUCE, no threads.
//!
//! Keys are as played (no duplicates needed: the name ignores them). Fewer than two keys have no
//! name. Two keys are an interval; three or more are scored against the chord families.

pub const NO_CHORD: &str = "---";
pub const MIN_KEYS: usize = 2;
pub const MAX_KEYS: usize = 10;
pub const CHANNELS: usize = 16;
/// "Show forever", in seconds.
pub const FOREVER_SECONDS: u32 = 10000;

/// How the names are spelled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameOptions {
    /// `C♯` rather than `D♭`.
    pub sharps: bool,
    /// Numerals against `tonic` (when it is known).
    pub roman: bool,
    /// Pitch class; `< 0`: no key, so letter names.
    pub tonic: i32,
    /// Other note names ("Do", "Ré"...); `None`: C D E...
    pub notes: Option<[String; 12]>,
}

impl Default for NameOptions {
    fn default() -> Self {
        Self { sharps: true, roman: false, tonic: -1, notes: None }
    }
}

/// A named set of keys, and whether it is one of `novelty_names` (for the UI to translate).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeysName {
    pub text: String,
    pub novelty: bool,
}

const GAP: i32 = -1; // a degree left out of the family (it keeps its place in the ranking)
const END: i32 = -2;

struct Family {
    /// After a letter name.
    suffix: &'static str,
    /// After a numeral.
    roman_suffix: &'static str,
    lower_numeral: bool,
    likelihood: f64,
    /// Semitones above the root, most telling first; `END` ends the list.
    degrees: [i32; 10],
}

const FAMILIES: [Family; 7] = [
    Family { suffix: "", roman_suffix: "", lower_numeral: false, likelihood: 1.0, degrees: [0, 4, 7, 10, 2, 11, 9, 6, 1, 5] },
    Family { suffix: "m", roman_suffix: "", lower_numeral: true, likelihood: 0.99, degrees: [0, 3, 7, 10, 2, 5, 8, 6, 9, END] },
    // ᵒ
    Family { suffix: "dim", roman_suffix: "ᵒ", lower_numeral: true, likelihood: 0.7, degrees: [0, 6, 3, 9, 2, 5, 8, END, END, END] },
    Family { suffix: "sus4", roman_suffix: "sus4", lower_numeral: false, likelihood: 0.6, degrees: [0, 5, 7, GAP, 10, 2, 9, END, END, END] },
    Family { suffix: "sus2", roman_suffix: "sus2", lower_numeral: false, likelihood: 0.59, degrees: [0, 2, 7, GAP, 10, 5, 9, END, END, END] },
    Family { suffix: "aug", roman_suffix: "aug", lower_numeral: false, likelihood: 0.5, degrees: [0, 4, 8, GAP, 10, 2, 5, END, END, END] },
    // ø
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

const DELTA: &str = "∆"; // ∆

#[derive(Clone, Copy)]
struct Tension {
    text: &'static str,
    number: i32,
    /// Sorts after the plain one: none, flat, sharp.
    accidental: i32,
}

/// Semitones above the root, spelled without a seventh in the chord and with one.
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
const NOVELTY_LIST: [&str; 9] = ["Too many notes", "Free jazz", "Spicy", "Who knows?", "Out there", "Wild", "Hands full", "Anything goes", "Cluster"];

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
            weights[((degree + root).rem_euclid(12)) as usize] = RANK_WEIGHT[rank];
        }
    }
    let match_: f64 = weights.iter().zip(strengths.iter()).map(|(w, s)| w * s).sum();
    match_ * ((family.likelihood - 0.5) * LIKELIHOOD_SPREAD + 1.0)
}

/// The two lowest keys below middle C (key 60 and up count as 60): a wide gap between them makes
/// the lowest a bass.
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

fn spell_tensions(mut above: Vec<i32>, family_index: usize, novelty: &mut bool) -> String {
    fn take(above: &mut Vec<i32>, semitones: i32) -> bool {
        if let Some(at) = above.iter().position(|&s| s == semitones) {
            above.remove(at);
            true
        } else {
            false
        }
    }
    let has = |above: &Vec<i32>, semitones: i32| above.contains(&semitones);

    let mut lead = "";
    let mut seventh = false;
    if take(&mut above, 11) {
        lead = DELTA;
        seventh = true;
    } else if family_index == DIM_FAMILY && has(&above, 9) {
        seventh = take(&mut above, 9);
    } else if has(&above, 10) {
        seventh = take(&mut above, 10);
    } else if !above.is_empty() {
        lead = "add";
    }

    let table = if seventh { &SEVENTH_TENSIONS[..] } else { &PLAIN_TENSIONS[..] };
    let mut parts: Vec<Tension> = Vec::new();
    if seventh {
        parts.push(Tension { text: "7", number: 7, accidental: 0 });
    }
    for &semitones in &above {
        parts.push(table[semitones.rem_euclid(12) as usize]);
    }
    parts.sort_by(|a, b| a.number.cmp(&b.number).then(a.accidental.cmp(&b.accidental)));

    // a stack of thirds says only its top: 7 9 11 is "11"
    if seventh {
        for top in [13, 11, 9] {
            const STACK: [i32; 4] = [7, 9, 11, 13];
            let length = if top == 13 { 4 } else if top == 11 { 3 } else { 2 };
            let mut whole = parts.len() >= length;
            for i in 0..length {
                whole = whole && parts[i].number == STACK[i] && parts[i].accidental == 0;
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

    let mut text = lead.to_string();
    let mut ends_in_digit = false;
    for part in parts {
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

/// The novelty names, for the UI to translate.
pub fn novelty_names() -> &'static [&'static str; 9] {
    &NOVELTY_LIST
}

/// Names a set of MIDI keys: two keys are an interval ("M 3rd"), three or more are scored against
/// the chord families ("C", "Am 7", "G 7,♭9", "C ∆", "Bø", "C/E"). Keys are as played, no
/// duplicates. Fewer than two: an empty name.
pub fn name_keys(keys: &[i32], options: &NameOptions) -> KeysName {
    if keys.len() < MIN_KEYS {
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

    let (mut best_root, mut best_family) = (0usize, 0usize);
    let mut best_score = -1.0f64;
    for root in 0..12 {
        for (f, family) in FAMILIES.iter().enumerate() {
            let mut score = fit(&all, family, root as i32);
            if has_bass {
                score = if root as i32 == bass_class {
                    score * ROOT_IN_BASS_BOOST
                } else {
                    score + fit(&rest, family, root as i32) * WITHOUT_BASS_SHARE
                };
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
        let pc = pitch_class.rem_euclid(12) as usize;
        match &options.notes {
            Some(notes) => notes[pc].clone(),
            None => (if options.sharps { SHARP_NAMES } else { FLAT_NAMES })[pc].to_string(),
        }
    };

    let mut name;
    if options.roman && options.tonic >= 0 {
        name = NUMERALS[((best_root as i32 - options.tonic).rem_euclid(12)) as usize].to_string();
        if family.lower_numeral {
            name = name
                .chars()
                .map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c })
                .collect();
        }
        name.push_str(family.roman_suffix);
    } else {
        name = note_name(best_root as i32) + family.suffix;
    }

    // what the keys add to the family's first three notes (the bass stands apart)
    let mut above: Vec<i32> = Vec::new();
    for &key in keys {
        if has_bass && key == low.lowest {
            continue;
        }
        let semitones = (key - best_root as i32).rem_euclid(12);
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

    if has_bass && best_root as i32 != bass_class {
        name.push('/');
        name.push_str(&note_name(bass_class));
    }
    KeysName { text: name, novelty: false }
}

/// What the panel shows. Note-on shows at once; note-off waits for the hold time; a Piano Roll
/// selection stays at least 2 s. Each MIDI channel counts its own keys (the typing keyboard plays
/// on channel 0).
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
            keys: std::array::from_fn(|_| Vec::new()),
        }
    }
}

impl Readout {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_options(&mut self, o: NameOptions) {
        self.options = o;
    }

    pub fn options(&self) -> &NameOptions {
        &self.options
    }

    /// The "Display delay for played chords" in milliseconds (0 = None). Lets a waiting change
    /// through at the next tick.
    pub fn set_delay_ms(&mut self, ms: u32) {
        self.delay_ms = ms;
        self.hold_ms = 0;
    }

    pub fn delay_ms(&self) -> u32 {
        self.delay_ms
    }

    pub fn note(&mut self, channel: i32, key: i32, on: bool, now_ms: u32) {
        if channel < 0 || channel as usize >= CHANNELS {
            return;
        }
        let held = &mut self.keys[channel as usize];
        let at = held.iter().position(|&k| k == key);
        if on && at.is_none() {
            held.push(key);
        } else if !on {
            if let Some(at) = at {
                held.remove(at);
            }
        }

        let name = self.describe(&self.keys[channel as usize]);
        self.hold_ms = 100.max(self.delay_ms);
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
        self.hold_ms = 2000.max(self.delay_ms);
    }

    /// Returns true when the text changed.
    pub fn tick(&mut self, now_ms: u32) -> bool {
        if !self.waiting || now_ms.wrapping_sub(self.since_ms) < self.hold_ms {
            return false;
        }
        self.waiting = false;
        let changed = self.shown != self.next;
        self.shown = std::mem::take(&mut self.next);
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
        if channel < 0 || channel as usize >= CHANNELS {
            return &[];
        }
        &self.keys[channel as usize]
    }

    fn describe(&self, k: &[i32]) -> KeysName {
        if !(MIN_KEYS..=MAX_KEYS).contains(&k.len()) {
            return KeysName { text: NO_CHORD.to_string(), novelty: false };
        }
        name_keys(k, &self.options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected texts from a run of the C++ `src/core/ChordReadout.cpp`.
    #[test]
    fn names_measured_from_cpp() {
        let cases: &[(&[i32], &str, bool)] = &[
            (&[60, 64, 67], "C", false),
            (&[60, 63, 67], "Cm", false),
            (&[60, 64, 67, 71], "C ∆", false),
            (&[55, 59, 62, 65], "G 7", false),
            (&[48, 60, 64, 67], "C", false),
            (&[60, 64, 67, 70, 74], "C 9", false),
            (&[60, 61, 62, 63, 64, 65], "F ∆13♭13♯13", false),
            (&[60, 65, 67], "Csus4", false),
            (&[60, 63, 66, 69], "Cdim 7", false),
            (&[60, 63], "m 3rd", false),
            (&[60, 67], "5th", false),
            (&[60, 84], "Octave +", false),
            (&[60, 79], "5th +", false),
            (&[60, 60], "", false),
            (&[60], "", false),
            (&[], "", false),
            (&[60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70], "Out there", true),
        ];
        for &(keys, text, novelty) in cases {
            let n = name_keys(keys, &NameOptions::default());
            assert_eq!((n.text.as_str(), n.novelty), (text, novelty), "keys {keys:?}");
        }
    }

    #[test]
    fn spelling_options_measured_from_cpp() {
        let flat = NameOptions { sharps: false, ..NameOptions::default() };
        assert_eq!(name_keys(&[61, 65, 68], &flat).text, "D♭");
        let roman = NameOptions { roman: true, tonic: 0, ..NameOptions::default() };
        assert_eq!(name_keys(&[60, 64, 67], &roman).text, "I");
        let roman_a = NameOptions { roman: true, tonic: 9, ..NameOptions::default() };
        assert_eq!(name_keys(&[60, 64, 67], &roman_a).text, "♭III");
        let mut names: [String; 12] = std::array::from_fn(|i| format!("N{i}"));
        names[0] = "N0".to_string();
        let notes = NameOptions { notes: Some(names), ..NameOptions::default() };
        assert_eq!(name_keys(&[60, 64, 67], &notes).text, "N0");
    }

    // `core/ChordReadout.h`: note-on shows at once, note-off holds, a selection holds at least 2 s.
    #[test]
    fn readout_timing() {
        let mut r = Readout::new();
        assert_eq!(r.text(), NO_CHORD);
        r.note(0, 60, true, 0);
        assert_eq!(r.text(), NO_CHORD); // one key has no name yet
        r.note(0, 64, true, 0);
        assert_eq!(r.text(), "M 3rd"); // two keys are an interval
        r.note(0, 67, true, 0);
        assert_eq!(r.text(), "C"); // note-on shows at once
        assert_eq!(r.held(0), &[60, 64, 67]);
        r.note(0, 67, false, 10);
        assert_eq!(r.text(), "C"); // note-off waits
        assert!(!r.tick(109)); // 100 ms hold, not yet
        assert!(r.tick(110)); // "C" -> "M 3rd" changed
        assert_eq!(r.text(), "M 3rd");

        r.set_delay_ms(500);
        r.note(1, 60, true, 0);
        r.note(1, 64, true, 0);
        r.note(1, 67, true, 0);
        r.note(1, 67, false, 0);
        assert!(!r.tick(499));
        assert!(r.tick(500));

        r.selection(vec![67, 60, 64, 60], 1000);
        assert_eq!(r.text(), "C");
        assert!(!r.tick(2999));
        assert!(r.tick(3000)); // at least 2 s
        assert_eq!(r.text(), NO_CHORD);
    }
}
