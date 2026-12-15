//! Port of the typing-piano part of `core/KeyMap.{h,cpp}`: `typingPianoNote` (the two rows),
//! FL's layout list and LYNX's chord layouts made by FL's rule, the user's own `.scr` files
//! (`parseScr`, `setUserLayouts`), and the scan-code place mapping (`usKeyOfScanCode`,
//! `scanCodeOfUsKey`, `physicalKey`). The registry is thread-local, as the C++ static one is
//! set from the message thread; `set_user_layouts` replaces the user layouts of that thread.

use std::cell::RefCell;

pub const DEFAULT_OCTAVE: i32 = 4;
pub const MIN_OCTAVE: i32 = 2;
pub const MAX_OCTAVE: i32 = 6;

pub const fn clamp_octave(o: i32) -> i32 {
    if o < MIN_OCTAVE { MIN_OCTAVE } else if o > MAX_OCTAVE { MAX_OCTAVE } else { o }
}

pub const fn clamp_root(r: i32) -> i32 {
    if r < 0 { 0 } else if r > 11 { 11 } else { r }
}

/// MIDI note of a key in the two-row typing piano (Z row, then Q row an octave up), or -1.
/// Notes outside 0..127 give -1.
pub fn typing_piano_note(key: i32, octave: i32, root: i32) -> i32 {
    let base = 12 * clamp_octave(octave) + clamp_root(root); // octave 4 -> 48
    let c = if key >= 'a' as i32 && key <= 'z' as i32 { key - 'a' as i32 + 'A' as i32 } else { key };
    for (i, &k) in b"ZSXDCVGBHNJM".iter().enumerate() {
        if k as i32 == c {
            let n = base + i as i32;
            return if (0..=127).contains(&n) { n } else { -1 };
        }
    }
    for (i, &k) in b"Q2W3ER5T6Y7UI9O0P".iter().enumerate() {
        if k as i32 == c {
            let n = base + 12 + i as i32;
            return if (0..=127).contains(&n) { n } else { -1 };
        }
    }
    -1
}

/// What a key does in a layout while the typing keyboard is on: `taken` = FL's LOCK or a note
/// (the piano has the key); not taken = FL's FREE, the key stays a shortcut.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypingKey {
    pub notes: Vec<i32>,
    pub taken: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Fl,
    Lynx,
    User,
}

/// A user's own `.scr` file: its name without `.scr`, its sub folder, its contents.
#[derive(Clone, Debug, Default)]
pub struct UserLayout {
    pub name: String,
    pub folder: String,
    pub text: String,
}

const FIRST_SCAN_CODE: i32 = 0x02;
const LAST_SCAN_CODE: i32 = 0x35;
const LAYOUT_KEYS: &[u8] = b"1234567890-=QWERTYUIOP[]ASDFGHJKL;'`\\ZXCVBNM,./";
const LAYOUT_KEY_COUNT: usize = 47;

// FL 2026's System/Config/Typing to piano/*.scr, written as data (note names converted with
// C5 = 60), in the order of FL's Layout menu (by name): one token per LAYOUT_KEYS character,
// notes at octave 4, root C ("60,64,67" a chord), "-" LOCK, "~" FREE.
const TYPING_LAYOUTS: [(&str, &str); 31] = [
    ("Layout FPC (C4)", "49 55 51 53 88 89 90 91 - - - - 48 47 45 43 84 85 86 87 - - - - 40 38 46 44 80 81 82 83 - - - ~ ~ 37 36 42 54 76 77 78 79 - -"),
    ("Layout Janko", "57 59 61 63 65 67 69 71 73 75 77 79 58 60 62 64 66 68 70 72 74 76 78 80 59 61 63 65 67 69 71 73 75 77 79 ~ ~ 60 62 64 66 68 70 72 74 76 78"),
    ("Layout Performance mode", "0 1 2 3 4 48 49 50 51 52 - - 12 13 14 15 16 60 61 62 63 64 - - 24 25 26 27 28 72 73 74 75 76 - ~ ~ 36 37 38 39 40 84 85 86 87 88"),
    ("Layout Piano", "- 61 63 - 66 68 70 - 73 75 - 78 60 62 64 65 67 69 71 72 74 76 77 79 ~ 49 51 - 54 56 58 - 61 63 - ~ ~ 48 50 52 53 55 57 59 60 62 64"),
    ("Layout Slicex (C4)", "84 85 86 87 88 89 90 91 - - - - 76 77 78 79 80 81 82 83 - - - - 68 69 70 71 72 73 74 75 - - - ~ ~ 60 61 62 63 64 65 66 67 - -"),
    ("Major", "84 86 88 89 91 93 95 96 98 100 101 103 72 74 76 77 79 81 83 84 86 88 89 91 60 62 64 65 67 69 71 72 74 76 77 ~ ~ 48 50 52 53 55 57 59 60 62 64"),
    ("Major + Chords", "60,64,67 62,65,69 64,67,71 65,69,72 67,71,74 69,72,76 71,74,77 72,76,79 74,77,81 76,79,83 77,81,84 79,83,86 72 74 76 77 79 81 83 84 86 88 89 91 60 62 64 65 67 69 71 72 74 76 77 ~ ~ 48 50 52 53 55 57 59 60 62 64"),
    ("Major Bebop", "84 86 88 89 91 92 93 95 96 98 100 101 72 74 76 77 79 80 81 83 84 86 88 89 60 62 64 65 67 68 69 71 72 74 76 ~ ~ 48 50 52 53 55 56 57 59 60 62"),
    ("Major Chordmap", "64,67,72 65,69,74 64,67,71 65,69,72 62,67,71 64,69,72 62,65,71 64,67,72 65,69,74 64,67,71 65,69,72 62,67,71 60,64,67 62,65,69 59,64,67 60,65,69 59,62,67 60,64,69 59,62,65 60,64,67 62,65,69 59,64,67 60,65,69 59,62,67 55,60,64 57,62,65 55,59,64 57,60,65 55,59,62 57,60,64 53,59,62 55,60,64 57,62,65 55,59,64 57,60,65 ~ ~ 36 38 40 41 43 45 47 48 50 52"),
    ("Major Pentatonic", "84 86 88 91 93 96 98 100 103 105 108 110 72 74 76 79 81 84 86 88 91 93 96 98 60 62 64 67 69 72 74 76 79 81 84 ~ ~ 48 50 52 55 57 60 62 64 67 69"),
    ("Minor Harmonic", "84 86 87 89 91 92 95 96 98 99 101 103 72 74 75 77 79 80 83 84 86 87 89 91 60 62 63 65 67 68 71 72 74 75 77 ~ ~ 48 50 51 53 55 56 59 60 62 63"),
    ("Minor Hungarian", "84 86 87 90 91 92 95 96 98 99 102 103 72 74 75 78 79 80 83 84 86 87 90 91 60 62 63 66 67 68 71 72 74 75 78 ~ ~ 48 50 51 54 55 56 59 60 62 63"),
    ("Minor Melodic", "84 86 87 89 91 93 95 96 98 99 101 103 72 74 75 77 79 81 83 84 86 87 89 91 60 62 63 65 67 69 71 72 74 75 77 ~ ~ 48 50 51 53 55 57 59 60 62 63"),
    ("Minor Natural (Aeolian)", "84 86 87 89 91 92 94 96 98 99 101 103 72 74 75 77 79 80 82 84 86 87 89 91 60 62 63 65 67 68 70 72 74 75 77 ~ ~ 48 50 51 53 55 56 58 60 62 63"),
    ("Minor Natural + Chords", "60,63,67 62,65,68 63,67,70 65,68,72 67,70,74 68,72,75 70,74,77 72,75,79 74,77,80 75,79,82 77,80,84 79,82,86 72 74 75 77 79 80 82 84 86 87 89 91 60 62 63 65 67 68 70 72 74 75 77 ~ ~ 48 50 51 53 55 56 58 60 62 63"),
    ("Minor Natural Chordmap", "63,67,72 65,68,74 63,67,70 65,68,72 62,67,70 63,68,72 62,65,70 63,67,72 65,68,74 63,67,70 65,68,72 62,67,70 60,63,67 62,65,68 58,63,67 60,65,68 58,62,67 60,63,68 58,62,65 60,63,67 62,65,68 58,63,67 60,65,68 58,62,67 55,60,63 56,62,65 55,58,63 56,60,65 55,58,62 56,60,63 53,58,62 55,60,63 56,62,65 55,58,63 56,60,65 ~ ~ 36 38 39 41 43 44 46 48 50 51"),
    ("Minor Neopolitan", "84 85 87 89 91 92 95 96 97 99 101 103 72 73 75 77 79 80 83 84 85 87 89 91 60 61 63 65 67 68 71 72 73 75 77 ~ ~ 48 49 51 53 55 56 59 60 61 63"),
    ("Minor Pentatonic", "84 87 89 91 94 96 99 101 103 106 108 111 72 75 77 79 82 84 87 89 91 94 96 99 60 63 65 67 70 72 75 77 79 82 84 ~ ~ 48 51 53 55 58 60 63 65 67 70"),
    ("Other Arabic", "84 85 88 89 91 92 95 96 97 100 101 103 72 73 76 77 79 80 83 84 85 88 89 91 60 61 64 65 67 68 71 72 73 76 77 ~ ~ 48 49 52 53 55 56 59 60 61 64"),
    ("Other Blues", "84 87 89 90 91 94 96 99 101 102 103 106 72 75 77 78 79 82 84 87 89 90 91 94 60 63 65 66 67 70 72 75 77 78 79 ~ ~ 48 51 53 54 55 58 60 63 65 66"),
    ("Other Diminished", "84 86 87 89 90 92 93 95 96 98 99 101 72 74 75 77 78 80 81 83 84 86 87 89 60 62 63 65 66 68 69 71 72 74 75 ~ ~ 48 50 51 53 54 56 57 59 60 62"),
    ("Other Dominant Bebop", "84 86 88 89 91 93 94 95 96 98 100 101 72 74 76 77 79 81 82 83 84 86 88 89 60 62 64 65 67 69 70 71 72 74 76 ~ ~ 48 50 52 53 55 57 58 59 60 62"),
    ("Other Dorian", "84 86 87 89 91 93 94 96 98 99 101 103 72 74 75 77 79 81 82 84 86 87 89 91 60 62 63 65 67 69 70 72 74 75 77 ~ ~ 48 50 51 53 55 57 58 60 62 63"),
    ("Other Enigmatic", "84 85 88 90 92 94 95 97 98 101 103 105 72 73 76 78 80 82 83 85 86 89 91 93 60 61 64 66 68 70 71 73 74 77 79 ~ ~ 48 49 52 54 56 58 59 61 62 65"),
    ("Other Japanese Insen", "84 85 89 91 94 96 97 101 103 106 108 109 72 73 77 79 82 84 85 89 91 94 96 97 60 61 65 67 70 72 73 77 79 82 84 ~ ~ 48 49 53 55 58 60 61 65 67 70"),
    ("Other Locrian", "84 85 87 89 90 92 94 96 97 99 101 102 72 73 75 77 78 80 82 84 85 87 89 90 60 61 63 65 66 68 70 72 73 75 77 ~ ~ 48 49 51 53 54 56 58 60 61 63"),
    ("Other Lydian", "84 86 88 90 91 93 95 96 98 100 102 103 72 74 76 78 79 81 83 84 86 88 90 91 60 62 64 66 67 69 71 72 74 76 78 ~ ~ 48 50 52 54 55 57 59 60 62 64"),
    ("Other Mixolydian", "84 86 88 89 91 93 94 96 98 100 101 103 72 74 76 77 79 81 82 84 86 88 89 91 60 62 64 65 67 69 70 72 74 76 77 ~ ~ 48 50 52 53 55 57 58 60 62 64"),
    ("Other Neopolitan", "84 85 87 89 91 93 95 96 97 99 101 103 72 73 75 77 79 81 83 84 85 87 89 91 60 61 63 65 67 69 71 72 73 75 77 ~ ~ 48 49 51 53 55 57 58 60 62 64"),
    ("Other Phrygian", "84 85 87 89 91 92 94 96 97 99 101 103 72 73 75 77 79 80 82 84 85 87 89 91 60 61 63 65 67 68 70 72 73 75 77 ~ ~ 48 49 51 53 55 56 58 60 61 63"),
    ("Other Whole Tone", "84 86 88 90 92 94 96 98 100 102 104 106 72 74 76 78 80 82 84 86 88 90 92 94 60 62 64 66 68 70 72 74 76 78 80 ~ ~ 48 50 52 54 56 58 60 62 64 66"),
];

fn fold_key(key: i32) -> i32 {
    if key >= 'a' as i32 && key <= 'z' as i32 { key - 'a' as i32 + 'A' as i32 } else { key }
}

fn key_index(key: i32) -> i32 {
    let c = fold_key(key);
    if c > 0 && c < 0x7f {
        LAYOUT_KEYS.iter().position(|&k| k as i32 == c).map(|i| i as i32).unwrap_or(-1)
    } else {
        -1
    }
}

// one of the tables' tokens: "60,64,67" notes, "-" LOCK (taken, no note), "~" FREE (not taken)
fn parse_token(token: &str) -> TypingKey {
    let mut k = TypingKey::default();
    if token.is_empty() || token == "~" {
        return k;
    }
    k.taken = true;
    let b = token.as_bytes();
    let mut p = 0;
    while p < b.len() && b[p].is_ascii_digit() {
        let mut n: i32 = 0;
        while p < b.len() && b[p].is_ascii_digit() {
            n = n * 10 + (b[p] - b'0') as i32;
            p += 1;
        }
        k.notes.push(n);
        if p < b.len() && b[p] == b',' {
            p += 1;
        } else {
            break;
        }
    }
    k
}

#[derive(Clone)]
struct ParsedLayout {
    name: String,
    folder: String,
    source: Source,
    keys: Vec<TypingKey>, // LAYOUT_KEY_COUNT entries, LAYOUT_KEYS order
}

fn parse_table(name: &str, keys: &str) -> ParsedLayout {
    let mut l = ParsedLayout {
        name: name.to_string(),
        folder: String::new(),
        source: Source::Fl,
        keys: (0..LAYOUT_KEY_COUNT).map(|_| TypingKey::default()).collect(),
    };
    let mut at = 0;
    let mut i = 0;
    while at <= keys.len() && i < l.keys.len() {
        let end = keys[at..].find(' ').map(|p| at + p).unwrap_or(keys.len());
        l.keys[i] = parse_token(&keys[at..end]);
        i += 1;
        at = end + 1;
    }
    l
}

// The seven steps of a layout whose Z row plays its scale from MIDI 48 (FL's scale files), or empty for another layout.
fn seven_steps_of(l: &ParsedLayout) -> Vec<i32> {
    let z = key_index('Z' as i32) as usize;
    let mut steps = Vec::new();
    for i in 0..8 {
        let k = &l.keys[z + i];
        if k.notes.len() != 1 {
            return Vec::new();
        }
        steps.push(k.notes[0] - 48);
    }
    if steps[0] != 0 || steps[7] != 12 {
        return Vec::new();
    }
    steps.pop();
    steps
}

fn step_note(steps: &[i32], index: i32, root: i32) -> i32 {
    let octave = if index >= 0 { index / 7 } else { -((-index + 6) / 7) };
    root + 12 * octave + steps[(index - 7 * octave) as usize]
}

// the triad on scale degree `d` (thirds of the scale), its notes placed in the 12 semitones from `low` up
fn triad_in(steps: &[i32], d: i32, low: i32) -> Vec<i32> {
    let mut notes = Vec::new();
    for third in 0..3 {
        let n = step_note(steps, d + 2 * third, 60);
        notes.push(low + ((n - low) % 12 + 12) % 12);
    }
    notes.sort_unstable();
    notes
}

fn chords_layout(scale: &ParsedLayout, name: &str) -> ParsedLayout {
    // FL's "+ Chords": the scale's own layout, its number row the scale's triads in root
    // position, one degree per key from the root at MIDI 60
    let mut l = scale.clone();
    l.name = name.to_string();
    l.source = Source::Lynx;
    let steps = seven_steps_of(scale);
    for k in 0..12i32 {
        let idx = key_index(b"1234567890-="[k as usize] as i32) as usize;
        l.keys[idx].taken = true;
        l.keys[idx].notes = vec![step_note(&steps, k, 60), step_note(&steps, k + 2, 60), step_note(&steps, k + 4, 60)];
    }
    l
}

fn chordmap_layout(scale: &ParsedLayout, name: &str) -> ParsedLayout {
    // FL's "Chordmap": the Q row plays the triads of degrees 1..7 (then 1..5 again), each in the
    // 12 semitones from the scale's note below the root at MIDI 60; the number row the same chords
    // with their lowest note an octave up, the A row with their highest an octave down; the Z row the scale from MIDI 36
    let mut l = ParsedLayout {
        name: name.to_string(),
        folder: String::new(),
        source: Source::Lynx,
        keys: (0..LAYOUT_KEY_COUNT).map(|_| TypingKey::default()).collect(),
    };
    let steps = seven_steps_of(scale);
    let low = step_note(&steps, -1, 60);
    let set = |l: &mut ParsedLayout, c: u8, notes: Vec<i32>| {
        let idx = key_index(c as i32) as usize;
        l.keys[idx].taken = true;
        l.keys[idx].notes = notes;
    };
    for k in 0..12i32 {
        let chord = triad_in(&steps, k % 7, low);
        set(&mut l, b"QWERTYUIOP[]"[k as usize], chord.clone());
        let mut up = chord.clone();
        up[0] += 12;
        up.sort_unstable();
        set(&mut l, b"1234567890-="[k as usize], up);
        if k < 11 {
            let mut down = chord;
            if let Some(last) = down.last_mut() {
                *last -= 12;
            }
            down.sort_unstable();
            set(&mut l, b"ASDFGHJKL;'"[k as usize], down);
        }
    }
    for k in 0..10i32 {
        set(&mut l, b"ZXCVBNM,./"[k as usize], vec![step_note(&steps, k, 36)]);
    }
    l
}

struct Registry {
    list: Vec<ParsedLayout>,
    built_in: usize, // FL's and LYNX's; the user's files follow
}

fn build_registry() -> Registry {
    let mut list: Vec<ParsedLayout> = TYPING_LAYOUTS.iter().map(|&(n, k)| parse_table(n, k)).collect();
    // LYNX's "+ Chords" and "Chordmap" for every FL seven-note scale FL ships without them, in FL's menu order
    let mut extra = Vec::new();
    for l in &list {
        // (FL's scales only: not the "Layout ..." key layouts, whose Z row is the white keys too)
        if l.name.starts_with("Layout ") || seven_steps_of(l).is_empty() || l.name.contains("Chord") {
            continue;
        }
        let base = match l.name.find(" (") {
            Some(p) => &l.name[..p],
            None => &l.name[..],
        };
        let exists = |n: &str| list.iter().any(|x| x.name == n);
        if !exists(&format!("{base} + Chords")) {
            extra.push(chords_layout(l, &format!("{base} + Chords")));
        }
        if !exists(&format!("{base} Chordmap")) {
            extra.push(chordmap_layout(l, &format!("{base} Chordmap")));
        }
    }
    list.extend(extra);
    let built_in = list.len();
    Registry { list, built_in }
}

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::new(build_registry());
}

fn with_registry<R>(f: impl FnOnce(&Registry) -> R) -> R {
    REGISTRY.with(|r| f(&r.borrow()))
}

pub fn layout_count() -> i32 {
    with_registry(|r| r.list.len() as i32)
}

pub fn layout_name(layout: i32) -> String {
    with_registry(|r| {
        if layout >= 0 && (layout as usize) < r.list.len() {
            r.list[layout as usize].name.clone()
        } else {
            String::new()
        }
    })
}

pub fn layout_source(layout: i32) -> Source {
    with_registry(|r| {
        if layout >= 0 && (layout as usize) < r.list.len() {
            r.list[layout as usize].source
        } else {
            Source::Fl
        }
    })
}

pub fn layout_folder(layout: i32) -> String {
    with_registry(|r| {
        if layout >= 0 && (layout as usize) < r.list.len() {
            r.list[layout as usize].folder.clone()
        } else {
            String::new()
        }
    })
}

pub fn piano_layout() -> i32 {
    with_registry(|r| {
        r.list.iter().position(|l| l.name == "Layout Piano").map(|i| i as i32).unwrap_or(0)
    })
}

pub fn performance_layout() -> i32 {
    with_registry(|r| {
        r.list
            .iter()
            .position(|l| l.name == "Layout Performance mode" && l.source == Source::Fl)
            .map(|i| i as i32)
            .unwrap_or(-1)
    })
}

pub fn layout_index(name: &str) -> i32 {
    with_registry(|r| {
        r.list.iter().position(|l| l.name == name).map(|i| i as i32).unwrap_or_else(|| {
            r.list.iter().position(|l| l.name == "Layout Piano").map(|i| i as i32).unwrap_or(0)
        })
    })
}

/// FL's `.scr` text -> the keys, by LAYOUT_KEYS order (47 keys). False when no line sets a note or a LOCK.
pub fn parse_scr(text: &str, keys: &mut [TypingKey; LAYOUT_KEY_COUNT]) -> bool {
    *keys = std::array::from_fn(|_| TypingKey::default());
    let mut any = false;
    let mut at = 0usize;
    let mut line: i32 = 0;
    while at <= text.len() && line + FIRST_SCAN_CODE <= LAST_SCAN_CODE {
        let end = match text[at..].find('\n') {
            Some(p) => at + p,
            None => text.len(),
        };
        let raw = &text[at..end];
        at = end + 1;
        let mut t = String::new();
        for c in raw.chars() {
            if !c.is_whitespace() {
                t.push(c.to_ascii_uppercase());
            }
        }
        let us = us_key_of_scan_code(line + FIRST_SCAN_CODE);
        let i = if us != 0 { key_index(us) } else { -1 };
        line += 1;
        if i < 0 || t.is_empty() || t == "FREE" {
            continue;
        }
        let key = &mut keys[i as usize];
        if t == "LOCK" {
            key.taken = true;
            any = true;
            continue;
        }
        let mut notes: Vec<i32> = Vec::new();
        let mut ok = true;
        let mut p = 0usize;
        while ok && p < t.len() {
            let q = match t[p..].find(',') {
                Some(off) => p + off,
                None => t.len(),
            };
            let part = &t[p..q];
            p = q + 1;
            let b = part.as_bytes();
            let mut n: i32 = -1;
            if !part.is_empty() && b[0].is_ascii_digit() {
                n = atoi_prefix(part);
            } else if !part.is_empty() && (b'A'..=b'G').contains(&b[0]) {
                const PCS: [i32; 7] = [9, 11, 0, 2, 4, 5, 7]; // A B C D E F G
                let mut pc = PCS[(b[0] - b'A') as usize];
                let mut j = 1usize;
                if j < b.len() && b[j] == b'#' {
                    pc += 1;
                    j += 1;
                } else if j < b.len() && b[j] == b'B' {
                    pc -= 1;
                    j += 1;
                }
                if j < b.len() && (b[j].is_ascii_digit() || b[j] == b'-') {
                    n = 12 * atoi_prefix(&part[j..]) + pc;
                }
            }
            if !(0..=127).contains(&n) {
                ok = false;
            } else {
                notes.push(n);
            }
        }
        if !ok || notes.is_empty() {
            continue; // (a line FL can't read either: the key stays free)
        }
        key.taken = true;
        key.notes = notes;
        any = true;
    }
    any
}

fn atoi_prefix(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut p = 0usize;
    let neg = if p < b.len() && b[p] == b'-' {
        p += 1;
        true
    } else {
        false
    };
    let mut n: i32 = 0;
    while p < b.len() && b[p].is_ascii_digit() {
        n = n * 10 + (b[p] - b'0') as i32;
        p += 1;
    }
    if neg { -n } else { n }
}

/// Puts these files after the built-in layouts (replacing the ones set before). A file named as a built-in layout
/// in the same place is left out; one that has no readable key too.
pub fn set_user_layouts(files: Vec<UserLayout>) {
    REGISTRY.with(|r| {
        let mut r = r.borrow_mut();
        let built_in = r.built_in;
        r.list.truncate(built_in);
        for f in files {
            let mut keys: [TypingKey; LAYOUT_KEY_COUNT] = std::array::from_fn(|_| TypingKey::default());
            if !parse_scr(&f.text, &mut keys) {
                continue;
            }
            let same = r.list.iter().any(|x| x.name == f.name && x.folder == f.folder);
            if !same {
                r.list.push(ParsedLayout {
                    name: f.name,
                    folder: f.folder,
                    source: Source::User,
                    keys: keys.to_vec(),
                });
            }
        }
    });
}

pub fn chord_rule_check() -> String {
    // LYNX's chord layouts are made by the rule FL's own four chord files follow: made again from FL's scales, they must
    // give those files key for key
    with_registry(|r| {
        let find = |n: &str| r.list.iter().find(|l| l.name == n && l.source == Source::Fl);
        let mut why = String::new();
        for scale in ["Major", "Minor Natural (Aeolian)"] {
            let base = if scale == "Major" { "Major" } else { "Minor Natural" };
            let (s, plus, map) = match (find(scale), find(&format!("{base} + Chords")), find(&format!("{base} Chordmap"))) {
                (Some(s), Some(p), Some(m)) => (s, p, m),
                _ => return format!("missing FL layout for {base}"),
            };
            let a = chords_layout(s, "x");
            let b = chordmap_layout(s, "y");
            for i in 0..LAYOUT_KEY_COUNT {
                if a.keys[i].notes != plus.keys[i].notes || a.keys[i].taken != plus.keys[i].taken {
                    why += &format!("{base} + Chords key {}; ", LAYOUT_KEYS[i] as char);
                }
                if b.keys[i].notes != map.keys[i].notes || b.keys[i].taken != map.keys[i].taken {
                    why += &format!("{base} Chordmap key {}; ", LAYOUT_KEYS[i] as char);
                }
            }
        }
        if why.is_empty() { "OK".to_string() } else { why }
    })
}

/// What `key` (a plain one: no Ctrl / Alt / Shift) does in `layout` while the typing keyboard is on.
pub fn typing_piano_key(key: i32, octave: i32, root: i32, layout: i32) -> TypingKey {
    with_registry(|r| {
        let mut out = TypingKey::default();
        let i = key_index(key);
        if i < 0 || layout < 0 || (layout as usize) >= r.list.len() {
            return out;
        }
        let k = &r.list[layout as usize].keys[i as usize];
        if !k.taken {
            return out; // FREE (or not in the layout): the key stays a shortcut
        }
        out.taken = true;
        let shift = 12 * (clamp_octave(octave) - DEFAULT_OCTAVE) + clamp_root(root);
        for &n0 in &k.notes {
            let n = n0 + shift;
            if (0..=127).contains(&n) {
                out.notes.push(n);
            }
        }
        out
    })
}

pub fn typing_piano_notes(key: i32, octave: i32, root: i32, layout: i32) -> Vec<i32> {
    typing_piano_key(key, octave, root, layout).notes
}

// LAYOUT_KEYS by PC scan code (set 1): 0x02..0x0D the number row, 0x10..0x1B the Q row,
// 0x1E..0x28 the A row, 0x29 `, 0x2B \, 0x2C..0x35 the Z row (the gaps are Backspace / Tab,
// Enter / Ctrl and the left Shift).
const US_KEY_BY_SCAN_CODE: &[u8] = b"1234567890-=\0\0QWERTYUIOP[]\0\0ASDFGHJKL;'`\0\\ZXCVBNM,./";

/// The US key at PC scan code `scan_code` (set 1), upper case; 0 outside the typing block.
pub fn us_key_of_scan_code(scan_code: i32) -> i32 {
    if (FIRST_SCAN_CODE..=LAST_SCAN_CODE).contains(&scan_code) {
        US_KEY_BY_SCAN_CODE[(scan_code - FIRST_SCAN_CODE) as usize] as i32
    } else {
        0
    }
}

pub fn scan_code_of_us_key(key: i32) -> i32 {
    let c = fold_key(key);
    if c <= 0 {
        return 0;
    }
    let mut scan = FIRST_SCAN_CODE;
    while scan <= LAST_SCAN_CODE {
        if us_key_of_scan_code(scan) == c {
            return scan;
        }
        scan += 1;
    }
    0
}

/// The US key at the place of the key that gives `key_code`. A key whose place is not known
/// stays as it is (by character, as before); a key at a place outside the typing block gives 0.
pub fn physical_key(key_code: i32, scan_code_of: Option<&dyn Fn(i32) -> i32>) -> i32 {
    let scan_code = scan_code_of.map(|f| f(key_code)).unwrap_or(0);
    if scan_code > 0 {
        us_key_of_scan_code(scan_code)
    } else {
        key_code
    }
}
