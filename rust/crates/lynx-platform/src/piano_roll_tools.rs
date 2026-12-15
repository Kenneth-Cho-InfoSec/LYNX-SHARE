//! Port of the chord-progression and chord-detection part of `src/core/PianoRollTools.cpp`:
//! `parseProgression`, `chordName`, `toNumerals` and `detectChord`.

pub fn pitch_class(v: i32) -> i32 {
    ((v % 12) + 12) % 12
}

const MAJOR_STEPS: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chord {
    /// pitch class 0..11 of the chord root
    pub root: i32,
    /// semitones above the root (0 first)
    pub intervals: Vec<i32>,
    /// pitch class of a different bass note (slash chord), -1 = none
    pub bass: i32,
}

impl Chord {
    pub fn new(root: i32, intervals: &[i32]) -> Self {
        Self { root, intervals: intervals.to_vec(), bass: -1 }
    }
}

/// "I".."VII" (either case) at the start of `s`; returns the degree 0..6 and how many characters it used.
fn read_numeral(s: &[u8], pos: &mut usize, degree: &mut i32, upper: &mut bool) -> bool {
    const NAMES: [&str; 7] = ["VII", "III", "VI", "IV", "II", "V", "I"];
    const DEGREES: [i32; 7] = [6, 2, 5, 3, 1, 4, 0];
    for i in 0..7 {
        let n = NAMES[i].as_bytes();
        if *pos + n.len() > s.len() {
            continue;
        }
        let mut all_upper = true;
        let mut all_lower = true;
        let mut matched = true;
        for (k, &expected) in n.iter().enumerate() {
            let c = s[*pos + k];
            if c.to_ascii_uppercase() != expected {
                matched = false;
                break;
            }
            all_upper = all_upper && c.is_ascii_uppercase();
            all_lower = all_lower && c.is_ascii_lowercase();
        }
        if matched && (all_upper || all_lower) {
            *degree = DEGREES[i];
            *upper = all_upper;
            *pos += n.len();
            return true;
        }
    }
    false
}

fn starts_with(s: &[u8], pos: usize, what: &str) -> bool {
    let w = what.as_bytes();
    pos + w.len() <= s.len() && &s[pos..pos + w.len()] == w
}

/// Accidentals: b, #, and the UTF-8 flat/sharp signs.
fn read_accidentals(s: &[u8], pos: &mut usize) -> i32 {
    let mut shift = 0;
    loop {
        if starts_with(s, *pos, "\u{266D}") {
            shift -= 1;
            *pos += 3;
        } else if starts_with(s, *pos, "\u{266F}") {
            shift += 1;
            *pos += 3;
        } else if *pos < s.len()
            && s[*pos] == b'b'
            && *pos + 1 < s.len()
            && b"IViv".contains(&s[*pos + 1])
        {
            shift -= 1;
            *pos += 1;
        } else if *pos < s.len() && s[*pos] == b'#' {
            shift += 1;
            *pos += 1;
        } else {
            break;
        }
    }
    shift
}

fn parse_chord_symbol(s: &[u8], tonic: i32, _minor: bool) -> Option<Chord> {
    let mut pos = 0;
    while pos < s.len() && s[pos] == b' ' {
        pos += 1;
    }
    let shift = read_accidentals(s, &mut pos);
    let mut degree = 0;
    let mut upper = true;
    if !read_numeral(s, &mut pos, &mut degree, &mut upper) {
        return None;
    }
    // numerals are read against the major scale of the tonic ("bVI" = the flat sixth), also in minor keys
    let steps = MAJOR_STEPS;
    let mut c = Chord { root: pitch_class(tonic + steps[degree as usize] + shift), intervals: Vec::new(), bass: -1 };
    let mut third = vec![0, if upper { 4 } else { 3 }, 7];
    let mut seventh = false;
    let mut major_seventh = false;
    let mut dim = false;
    let mut half_dim = false;
    let mut extra = Vec::new();
    let mut sus = 0;
    let mut added = false;

    while pos < s.len() {
        while pos < s.len() && s[pos] == b' ' {
            pos += 1;
        }
        if pos >= s.len() {
            break;
        }
        if s[pos] == b'/' {
            pos += 1;
            let mut p = pos;
            let bass_shift = read_accidentals(s, &mut p);
            let mut bass_degree = 0;
            let mut bass_upper = true;
            if !read_numeral(s, &mut p, &mut bass_degree, &mut bass_upper) {
                return None;
            }
            c.bass = pitch_class(tonic + steps[bass_degree as usize] + bass_shift);
            pos = p;
            continue;
        }
        if starts_with(s, pos, "\u{2206}") {
            major_seventh = true;
            pos += 3;
            continue;
        }
        if starts_with(s, pos, "\u{B0}") {
            dim = true;
            pos += 2;
            continue;
        }
        if starts_with(s, pos, "maj7") {
            major_seventh = true;
            pos += 4;
            continue;
        }
        if starts_with(s, pos, "sus2") {
            sus = 2;
            pos += 4;
            continue;
        }
        if starts_with(s, pos, "sus4") {
            sus = 4;
            pos += 4;
            continue;
        }
        if starts_with(s, pos, "add") {
            added = true;
            pos += 3;
            continue;
        }
        if starts_with(s, pos, "dim") {
            dim = true;
            pos += 3;
            continue;
        }
        if starts_with(s, pos, "\u{266D}5") {
            half_dim = true;
            pos += 4;
            continue;
        }
        if starts_with(s, pos, "b5") {
            half_dim = true;
            pos += 2;
            continue;
        }
        // extensions: "add9" adds only the ninth; a plain 9, 11 or 13 also implies the seventh
        let mut extension = 0;
        if starts_with(s, pos, "13") {
            extension = 21;
            pos += 2;
        } else if starts_with(s, pos, "11") {
            extension = 17;
            pos += 2;
        } else if s[pos] == b'9' {
            extension = 14;
            pos += 1;
        } else if s[pos] == b'7' {
            seventh = true;
            pos += 1;
            continue;
        } else if s[pos] == b'6' {
            extension = 9;
            pos += 1;
        } else if s[pos] == b'4' {
            extension = 5;
            pos += 1;
        } else if s[pos] == b'2' {
            extension = 2;
            pos += 1;
        }
        if extension != 0 {
            if !added && extension >= 14 {
                seventh = true;
            }
            extra.push(extension);
            added = false;
            continue;
        }
        return None;
    }

    if dim {
        third = vec![0, 3, 6];
    }
    if half_dim {
        third[2] = 6;
    }
    if sus == 2 {
        third[1] = 2;
    } else if sus == 4 {
        third[1] = 5;
    }
    c.intervals = third;
    if major_seventh {
        c.intervals.push(11);
    } else if seventh {
        c.intervals.push(if dim && !half_dim { 9 } else { 10 });
    }
    c.intervals.extend(extra);
    c.intervals.sort_unstable();
    c.intervals.dedup();
    Some(c)
}

/// Parses "I-V-vi-IV", "ii7 V7 I∆", "IV/bVII", "Isus2 add9"... in the key of `tonic` and `minor`.
pub fn parse_progression(text: &str, tonic: i32, minor: bool) -> Option<Vec<Chord>> {
    let text = text.as_bytes();
    let mut out = Vec::new();
    let mut part: Vec<u8> = Vec::new();
    let flush = |part: &mut Vec<u8>, out: &mut Vec<Chord>| -> bool {
        let mut trimmed = std::mem::take(part);
        while trimmed.last() == Some(&b' ') {
            trimmed.pop();
        }
        while trimmed.first() == Some(&b' ') {
            trimmed.remove(0);
        }
        if trimmed.is_empty() {
            return true;
        }
        match parse_chord_symbol(&trimmed, tonic, minor) {
            Some(c) => {
                out.push(c);
                true
            }
            None => false,
        }
    };
    // chords are separated by '-' or ','; a space separates them too unless what follows is a quality
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if c == b':' {
            break;
        }
        if c == b'-' || c == b',' {
            if !flush(&mut part, &mut out) {
                return None;
            }
            i += 1;
            continue;
        }
        if c == b' ' {
            let mut p = i + 1;
            while p < text.len() && text[p] == b' ' {
                p += 1;
            }
            let mut q = p;
            read_accidentals(text, &mut q);
            let mut d = 0;
            let mut up = false;
            let mut r = q;
            if p < text.len() && text[p] != b'/' && read_numeral(text, &mut r, &mut d, &mut up) && !part.is_empty() {
                if !flush(&mut part, &mut out) {
                    return None;
                }
                i += 1;
                continue;
            }
        }
        part.push(c);
        i += 1;
    }
    if !flush(&mut part, &mut out) || out.is_empty() {
        return None;
    }
    Some(out)
}

/// "Am7", "C/E"...
pub fn chord_name(c: &Chord) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let mut s = NAMES[pitch_class(c.root) as usize].to_owned();
    let has = |i: i32| c.intervals.contains(&i);
    if has(3) && has(6) && !has(7) {
        s += if has(10) { "m7b5" } else if has(9) { "dim7" } else { "dim" };
    } else {
        if has(3) {
            s += "m";
        }
        if has(11) {
            s += "maj7";
        } else if has(10) {
            s += "7";
        }
        if has(2) && !has(3) && !has(4) {
            s += "sus2";
        }
        if has(5) && !has(3) && !has(4) {
            s += "sus4";
        }
        if has(14) {
            s += if has(10) || has(11) { "(9)" } else { "add9" };
        }
    }
    if c.bass >= 0 && c.bass != c.root {
        s += "/";
        s += NAMES[pitch_class(c.bass) as usize];
    }
    s
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DetectedChord {
    /// pitch class
    pub root: i32,
    /// pitch class of the lowest key
    pub bass: i32,
    /// "C", "F#m7", "Bbmaj7"... ("Am7/C" when the bass is not the root)
    pub name: String,
}

/// Names the chord of a set of MIDI keys (up to 10 are read, the rest ignored).
pub fn detect_chord(mut keys: Vec<i32>, prefer_flats: bool) -> Option<DetectedChord> {
    keys.retain(|k| (0..=127).contains(k));
    keys.sort_unstable();
    keys.dedup();
    keys.truncate(10);
    let mut set = 0u32;
    for k in &keys {
        set |= 1u32 << (k % 12);
    }
    if set.count_ones() < 2 {
        return None;
    }

    struct Template {
        intervals: &'static [i32],
        suffix: &'static str,
    }
    // in order of preference when one set fits several roots equally
    const TEMPLATES: &[Template] = &[
        Template { intervals: &[0, 4, 7], suffix: "" },
        Template { intervals: &[0, 3, 7], suffix: "m" },
        Template { intervals: &[0, 3, 6], suffix: "dim" },
        Template { intervals: &[0, 4, 8], suffix: "aug" },
        Template { intervals: &[0, 2, 7], suffix: "sus2" },
        Template { intervals: &[0, 5, 7], suffix: "sus4" },
        Template { intervals: &[0, 4, 7, 10], suffix: "7" },
        Template { intervals: &[0, 4, 7, 11], suffix: "maj7" },
        Template { intervals: &[0, 3, 7, 10], suffix: "m7" },
        Template { intervals: &[0, 3, 6, 10], suffix: "m7b5" },
        Template { intervals: &[0, 3, 6, 9], suffix: "dim7" },
        Template { intervals: &[0, 3, 7, 11], suffix: "m(maj7)" },
        Template { intervals: &[0, 4, 7, 9], suffix: "6" },
        Template { intervals: &[0, 3, 7, 9], suffix: "m6" },
        Template { intervals: &[0, 5, 7, 10], suffix: "7sus4" },
        Template { intervals: &[0, 2, 4, 7], suffix: "add9" },
        Template { intervals: &[0, 2, 3, 7], suffix: "madd9" },
        Template { intervals: &[0, 4, 8, 10], suffix: "7#5" },
        Template { intervals: &[0, 4, 6, 10], suffix: "7b5" },
        Template { intervals: &[0, 4, 8, 11], suffix: "maj7#5" },
        Template { intervals: &[0, 2, 4, 7, 10], suffix: "9" },
        Template { intervals: &[0, 2, 4, 7, 11], suffix: "maj9" },
        Template { intervals: &[0, 2, 3, 7, 10], suffix: "m9" },
        Template { intervals: &[0, 1, 4, 7, 10], suffix: "7b9" },
        Template { intervals: &[0, 3, 4, 7, 10], suffix: "7#9" },
        Template { intervals: &[0, 2, 4, 7, 9], suffix: "6/9" },
        Template { intervals: &[0, 2, 5, 7, 10], suffix: "9sus4" },
        Template { intervals: &[0, 2, 3, 5, 7, 10], suffix: "m11" },
        Template { intervals: &[0, 4, 7, 9, 10], suffix: "13" },
        Template { intervals: &[0, 4, 10], suffix: "7" }, // without the fifth
        Template { intervals: &[0, 4, 11], suffix: "maj7" },
        Template { intervals: &[0, 3, 10], suffix: "m7" },
        Template { intervals: &[0, 7], suffix: "5" },
    ];
    const SHARPS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    const FLATS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];
    let names = if prefer_flats { &FLATS } else { &SHARPS };
    let bass = keys[0] % 12;
    let mask = |t: &Template, root: i32| {
        let mut m = 0u32;
        for i in t.intervals {
            m |= 1u32 << ((root + i) % 12);
        }
        m
    };

    // the bass as the root first, then any template on another root (a slash chord)
    for t in TEMPLATES {
        if mask(t, bass) == set {
            return Some(DetectedChord { root: bass, bass, name: format!("{}{}", names[bass as usize], t.suffix) });
        }
    }
    for t in TEMPLATES {
        for root in 0..12 {
            if root != bass && (set >> root) & 1 != 0 && mask(t, root) == set {
                return Some(DetectedChord {
                    root,
                    bass,
                    name: format!("{}{}/{}", names[root as usize], t.suffix, names[bass as usize]),
                });
            }
        }
    }
    None
}

/// Roman numerals of the chords in the key of `tonic` ("I-V-vi-IV"), readable by `parse_progression`.
pub fn to_numerals(chords: &[Chord], tonic: i32) -> String {
    const UPPER_NAMES: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
    // pitch class above the tonic -> degree of the major scale and accidental
    const DEGREE_OF: [usize; 12] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];
    const FLAT_OF: [bool; 12] = [false, true, false, true, false, false, true, false, true, false, true, false];
    let mut out = String::new();
    for c in chords {
        if !out.is_empty() {
            out += "-";
        }
        let has = |i: i32| c.intervals.contains(&i);
        let rel = pitch_class(c.root - tonic) as usize;
        let mut n = UPPER_NAMES[DEGREE_OF[rel]].to_owned();
        if FLAT_OF[rel] {
            n = format!("b{n}");
        }
        let minor_third = has(3) && !has(4);
        if minor_third {
            n = n.chars().map(|ch| if ch != 'b' { ch.to_ascii_lowercase() } else { ch }).collect();
        }
        if has(3) && has(6) && !has(7) {
            n += if has(10) { "7b5" } else { "dim" };
        } else {
            if has(2) && !has(3) && !has(4) {
                n += "sus2";
            }
            if has(5) && !has(3) && !has(4) {
                n += "sus4";
            }
            if has(11) {
                n += "maj7";
            } else if has(10) {
                n += "7";
            }
        }
        if has(14) {
            n += "add9";
        }
        if c.bass >= 0 && c.bass != c.root {
            let b = pitch_class(c.bass - tonic) as usize;
            n += "/";
            if FLAT_OF[b] {
                n += "b";
            }
            n += UPPER_NAMES[DEGREE_OF[b]];
        }
        out += &n;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Rea153Tests.inc: rea153_chord_detection_names_chords
    #[test]
    fn chord_detection_names_chords() {
        let name = |keys: &[i32], flats: bool| detect_chord(keys.to_vec(), flats).map(|c| c.name).unwrap_or_else(|| "-".to_owned());
        assert_eq!(name(&[60, 64, 67], false), "C");
        assert_eq!(name(&[57, 60, 64], false), "Am");
        assert_eq!(name(&[64, 67, 72], false), "C/E"); // first inversion
        assert_eq!(name(&[55, 59, 62, 65], false), "G7");
        assert_eq!(name(&[60, 64, 67, 69], false), "C6"); // the bass as the root wins over Am7/C
        assert_eq!(name(&[57, 60, 64, 67], false), "Am7");
        assert_eq!(name(&[62, 65, 69, 72], false), "Dm7");
        assert_eq!(name(&[59, 62, 65, 69], false), "Bm7b5");
        assert_eq!(name(&[60, 63, 66, 69], false), "Cdim7");
        assert_eq!(name(&[60, 64, 68], false), "Caug");
        assert_eq!(name(&[60, 62, 67], false), "Csus2");
        assert_eq!(name(&[60, 65, 67], false), "Csus4");
        assert_eq!(name(&[60, 64, 67, 71], false), "Cmaj7");
        assert_eq!(name(&[60, 64, 67, 74], false), "Cadd9");
        assert_eq!(name(&[60, 64, 67, 70, 74], false), "C9");
        assert_eq!(name(&[40, 47], false), "E5"); // power chord
        assert_eq!(name(&[58, 62, 65], true), "Bb");
        assert_eq!(name(&[58, 62, 65], false), "A#");
        assert_eq!(name(&[48, 60, 64, 67, 72], false), "C"); // doubled notes and octaves
        assert_eq!(name(&[60], false), "-");
        assert_eq!(name(&[60, 72], false), "-"); // one pitch class
        assert_eq!(name(&[60, 61, 62], false), "-"); // a cluster: no chord
        let c = detect_chord(vec![64, 67, 72], false).unwrap();
        assert!(c.root == 0 && c.bass == 4);
    }

    #[test]
    fn progressions_parse_name_and_read_back() {
        let c = parse_progression("I-V-vi-IV", 0, false).unwrap();
        assert_eq!(c, vec![Chord::new(0, &[0, 4, 7]), Chord::new(7, &[0, 4, 7]), Chord::new(9, &[0, 3, 7]), Chord::new(5, &[0, 4, 7])]);
        assert_eq!(to_numerals(&c, 0), "I-V-vi-IV");
        assert_eq!(chord_name(&c[0]), "C");
        assert_eq!(chord_name(&c[2]), "Am");
        assert_eq!(chord_name(&Chord { root: 9, intervals: vec![0, 3, 7, 10], bass: 0 }), "Am7/C");
        // the key transposes
        let g = parse_progression("I-V-vi-IV", 7, false).unwrap();
        assert_eq!(chord_name(&g[0]), "G");
        // qualities, spaces and separators
        let q = parse_progression("ii7 V7 I∆", 0, false).unwrap();
        assert_eq!(q.len(), 3);
        assert_eq!(q[0], Chord::new(2, &[0, 3, 7, 10]));
        assert_eq!(q[1], Chord::new(7, &[0, 4, 7, 10]));
        assert_eq!(q[2], Chord::new(0, &[0, 4, 7, 11]));
        let slash = parse_progression("IV/bVII", 0, false).unwrap();
        assert_eq!(slash[0].root, 5);
        assert_eq!(slash[0].bass, 10);
        assert_eq!(chord_name(&slash[0]), "F/A#");
        // a comment after ':' is ignored
        assert_eq!(parse_progression("I-V: Hopeful", 0, false).unwrap().len(), 2);
        // sus and add
        let sus = parse_progression("Isus2 add9", 0, false).unwrap();
        assert_eq!(sus[0], Chord::new(0, &[0, 2, 7, 14]));
        // bad text
        assert_eq!(parse_progression("", 0, false), None);
        assert_eq!(parse_progression("I-X", 0, false), None);
        assert_eq!(parse_progression("I-V-", 0, false).map(|c| c.len()), Some(2));
        // minor chord symbols still read numerals against the major scale
        let m = parse_progression("i-iv-V", 0, true).unwrap();
        assert_eq!(m[0], Chord::new(0, &[0, 3, 7]));
        assert_eq!(m[1], Chord::new(5, &[0, 3, 7]));
        assert_eq!(m[2], Chord::new(7, &[0, 4, 7]));
    }

    // PianoRollTools.cpp pitchClass(): the pitch class wraps both ways.
    #[test]
    fn pitch_class_wraps() {
        assert_eq!(pitch_class(0), 0);
        assert_eq!(pitch_class(12), 0);
        assert_eq!(pitch_class(13), 1);
        assert_eq!(pitch_class(-1), 11);
        assert_eq!(pitch_class(-12), 0);
        assert_eq!(pitch_class(-13), 11);
    }

    // parseChordSymbol(): accidentals, extensions that imply the seventh, sus / dim / half-dim.
    #[test]
    fn progression_extensions_and_qualities() {
        let one = |t: &str| parse_progression(t, 0, false).unwrap()[0].clone();
        assert_eq!(one("bVI"), Chord::new(8, &[0, 4, 7]));
        assert_eq!(one("#iv"), Chord::new(6, &[0, 3, 7]));
        assert_eq!(one("IV/\u{266D}VII"), Chord { bass: 10, ..Chord::new(5, &[0, 4, 7]) });
        assert_eq!(one("V7"), Chord::new(7, &[0, 4, 7, 10]));
        assert_eq!(one("V\u{2206}"), Chord::new(7, &[0, 4, 7, 11]));
        assert_eq!(one("V9"), Chord::new(7, &[0, 4, 7, 10, 14])); // 9 implies the seventh
        assert_eq!(one("Vadd9"), Chord::new(7, &[0, 4, 7, 14])); // add9 does not
        assert_eq!(one("V11"), Chord::new(7, &[0, 4, 7, 10, 17]));
        assert_eq!(one("V13"), Chord::new(7, &[0, 4, 7, 10, 21]));
        assert_eq!(one("V6"), Chord::new(7, &[0, 4, 7, 9]));
        assert_eq!(one("V4"), Chord::new(7, &[0, 4, 5, 7]));
        assert_eq!(one("V2"), Chord::new(7, &[0, 2, 4, 7]));
        assert_eq!(one("Isus4"), Chord::new(0, &[0, 5, 7]));
        assert_eq!(one("I\u{B0}"), Chord::new(0, &[0, 3, 6]));
        assert_eq!(one("i\u{B0}7"), Chord::new(0, &[0, 3, 6, 9]));
        assert_eq!(one("viib5"), Chord::new(11, &[0, 3, 6]));
        // a note symbol needs a numeral; mixed case is neither all upper nor all lower
        assert_eq!(parse_progression("I/", 0, false), None);
        assert_eq!(parse_progression("VIII", 0, false), None);
        assert_eq!(parse_progression("Iv", 0, false), None);
    }

    // parseProgression(): separators, spaces around qualities and a comment after ':'.
    #[test]
    fn progression_separators() {
        assert_eq!(parse_progression("I--V", 0, false).unwrap().len(), 2);
        assert_eq!(parse_progression(" I , V ", 0, false).unwrap().len(), 2);
        assert_eq!(parse_progression("I V", 0, false).unwrap().len(), 2);
        assert_eq!(parse_progression("ii 7", 0, false).unwrap()[0], Chord::new(2, &[0, 3, 7, 10]));
        assert_eq!(parse_progression("vi /bVI", 0, false).unwrap()[0].bass, 8);
        assert_eq!(parse_progression("I-V: V-I", 0, false).unwrap().len(), 2);
        assert_eq!(parse_progression(" ", 0, false), None); // no chord at all
    }

    // chordName(): every suffix family and the pitch-class wrap.
    #[test]
    fn chord_names_cover_every_template() {
        let name = |root: i32, intervals: &[i32]| chord_name(&Chord::new(root, intervals));
        assert_eq!(name(0, &[0, 3, 6]), "Cdim");
        assert_eq!(name(0, &[0, 3, 6, 9]), "Cdim7");
        assert_eq!(name(0, &[0, 3, 6, 10]), "Cm7b5");
        assert_eq!(name(0, &[0, 4, 7, 11]), "Cmaj7");
        assert_eq!(name(0, &[0, 4, 7, 10]), "C7");
        assert_eq!(name(0, &[0, 2, 7]), "Csus2");
        assert_eq!(name(0, &[0, 5, 7]), "Csus4");
        assert_eq!(name(0, &[0, 4, 7, 14]), "Cadd9");
        assert_eq!(name(0, &[0, 4, 7, 10, 14]), "C7(9)");
        assert_eq!(name(12, &[0, 4, 7]), "C"); // pitch class wraps
        assert_eq!(name(-1, &[0, 4, 7]), "B");
        assert_eq!(chord_name(&Chord { bass: 0, ..Chord::new(0, &[0, 4, 7]) }), "C"); // bass is the root
    }

    // detectChord(): range filter, sort / dedup, the 10-key limit, fifth-less templates and flats.
    #[test]
    fn detect_chord_filters_and_template_fallbacks() {
        let name = |keys: &[i32], flats: bool| detect_chord(keys.to_vec(), flats).map(|c| c.name).unwrap_or_else(|| "-".to_owned());
        assert_eq!(name(&[67, 60, 64], false), "C"); // unsorted
        assert_eq!(name(&[128, -1, 60, 64, 67], false), "C"); // out of MIDI range
        assert_eq!(name(&[60, 60, 64, 67, 72], false), "C"); // doubled notes / octaves
        // only the first 10 sorted keys are read
        let eleven = [60, 62, 64, 65, 67, 69, 71, 72, 74, 76, 77];
        assert_eq!(detect_chord(eleven.to_vec(), false), detect_chord(eleven[..10].to_vec(), false));
        // templates without the fifth
        assert_eq!(name(&[60, 64, 70], false), "C7");
        assert_eq!(name(&[60, 64, 71], false), "Cmaj7");
        assert_eq!(name(&[60, 63, 70], false), "Cm7");
        assert_eq!(name(&[60, 67], false), "C5");
        // the lowest key is the root when a template fits it, else the chord is written over it
        assert_eq!(name(&[60, 64, 68], false), "Caug");
        assert_eq!(name(&[61, 65, 68], true), "Db");
        assert_eq!(name(&[61, 65, 68], false), "C#");
    }

    // toNumerals(): flats, the minor third's case, slash basses and a read-back round trip.
    #[test]
    fn numerals_flats_slashes_and_round_trip() {
        assert_eq!(to_numerals(&[Chord::new(8, &[0, 4, 7])], 0), "bVI");
        assert_eq!(to_numerals(&[Chord::new(8, &[0, 3, 7])], 0), "bvi"); // "b" keeps its case
        assert_eq!(to_numerals(&[Chord::new(2, &[0, 3, 7, 10])], 0), "ii7");
        assert_eq!(to_numerals(&[Chord::new(0, &[0, 4, 7, 14])], 0), "Iadd9");
        assert_eq!(to_numerals(&[Chord { bass: 4, ..Chord::new(0, &[0, 4, 7]) }], 0), "I/III");
        for text in ["I-V-vi-IV", "ii7 V7 I\u{2206}", "IV/bVII", "Isus2 add9"] {
            let chords = parse_progression(text, 0, false).unwrap();
            let numerals = to_numerals(&chords, 0);
            assert_eq!(parse_progression(&numerals, 0, false), Some(chords), "{text} -> {numerals}");
        }
    }
}
