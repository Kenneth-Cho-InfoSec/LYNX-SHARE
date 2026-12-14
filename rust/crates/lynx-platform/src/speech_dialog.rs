//! The "Speech properties" dialog's model: the voice settings and their `.speech` file form, the 20 personalities and
//! their defaults, the pitch keyboard (keys 12..71, FL's numbering), the word splitting with `(N)` pitch offsets, the
//! suggested file name, and the panel's accept/cancel decision. Port of `src/ui/SpeechDialog.cpp` plus the JUCE-free
//! rules of `src/core/Speech.h` it drives; the formant voice itself (`render`) stays with the engine/core side and is
//! host glue here, as is painting the keyboard.

use crate::paths::settings_file;
use std::path::{Path, PathBuf};

pub const PERSONALITY_COUNT: i32 = 20;
pub const STYLE_COUNT: i32 = 4;
pub const VOICING_COUNT: i32 = 3;
pub const MIN_RATE: i32 = 20;
pub const MAX_RATE: i32 = 500;
pub const DEFAULT_RATE: i32 = 138;
pub const MIN_KEY: i32 = 12;
pub const MAX_KEY: i32 = 71;

const PERSONALITY_NAMES: [&str; 20] = [
    "Male", "Female", "Large male", "Child", "Giant male", "Mellow female", "Mellow male", "Crisp male", "Fly",
    "Robotoid", "Martian", "Colossus", "Fast fred", "Old woman", "Munchkin", "Troll", "Nerd", "Milktoast", "Tipsy",
    "Choirboy",
];
const PERSONALITY_HINTS: [&str; 20] = [
    "Default male voice", "Default female voice", "Default large male voice", "Default child voice",
    "Low pitched male", "Sexy female", "Mellow male", "Crisp, clear male", "High pitched, quavering voice",
    "Robotoid", "Alien", "The voice of the Colossus computer", "Fast talking voice", "Elderly woman", "Dwarf",
    "A little larger than a dwarf", "Nerdish male", "Whiney male", "Drunken male", "High pitched, sung voice",
];

pub fn personality_name(index: i32) -> &'static str {
    if (0..PERSONALITY_COUNT).contains(&index) { PERSONALITY_NAMES[index as usize] } else { "" }
}
pub fn personality_hint(index: i32) -> &'static str {
    if (0..PERSONALITY_COUNT).contains(&index) { PERSONALITY_HINTS[index as usize] } else { "" }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    Natural,
    Monotone,
    Sing,
    #[default]
    Random,
}

pub fn style_name(s: Style) -> &'static str {
    match s {
        Style::Natural => "Natural",
        Style::Monotone => "Monotone",
        Style::Sing => "Sing",
        Style::Random => "Random",
    }
}
pub fn style_hint(s: Style) -> &'static str {
    match s {
        Style::Natural => "Natural pitch contour",
        Style::Monotone => "Flat pitch contour",
        Style::Sing => "Singing mode",
        Style::Random => "Major scale random notes per syllable",
    }
}
/// The code the file stores (FL skips code 1).
pub fn style_to_code(s: Style) -> i32 {
    match s {
        Style::Natural => 0,
        Style::Monotone => 2,
        Style::Sing => 3,
        Style::Random => 4,
    }
}
pub fn style_from_code(code: i32) -> Style {
    // the form's mapping: index = code - (code != 0), clamped
    let index = (code - if code != 0 { 1 } else { 0 }).clamp(0, STYLE_COUNT - 1);
    [Style::Natural, Style::Monotone, Style::Sing, Style::Random][index as usize]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Voicing {
    #[default]
    Normal,
    Breathy,
    Whispered,
}

pub fn voicing_name(v: Voicing) -> &'static str {
    match v {
        Voicing::Normal => "Normal",
        Voicing::Breathy => "Breathy",
        Voicing::Whispered => "Whispered",
    }
}
pub fn voicing_hint(v: Voicing) -> &'static str {
    match v {
        Voicing::Normal => "Normal voicing",
        Voicing::Breathy => "Mellower with breath noise",
        Voicing::Whispered => "No voicing, all aspiration",
    }
}

pub fn key_to_hz(key: i32) -> f64 {
    440.0 * 2f64.powf((key - 57) as f64 / 12.0)
}
pub fn hz_to_key(hz: f64) -> i32 {
    if hz > 0.0 {
        ((hz / 440.0).log2() * 12.0 + 57.0).round() as i32
    } else {
        MIN_KEY
    }
}
pub fn key_to_stored_pitch(key: i32) -> i32 {
    key_to_hz(key).round() as i32
}

/// FL's keyboard numbering: key 57 = A3 (440 Hz here), octaves counted from key 0 = C0.
pub fn key_name(key: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let pc = key.rem_euclid(12) as usize;
    format!("{}{}", NAMES[pc], key.div_euclid(12))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub personality: i32,
    pub pitch: i32, // Hz
    pub rate: i32,  // words per minute
    pub voicing: Voicing,
    pub style: Style,
    pub text: String,
}

impl Default for Settings {
    fn default() -> Self {
        // FL's defaults when a key is missing from the file (Colossus, 65 Hz, 138 WPM, Normal, Monotone).
        Self { personality: 11, pitch: 65, rate: DEFAULT_RATE, voicing: Voicing::Normal, style: Style::Monotone, text: String::new() }
    }
}

/// What choosing a personality in the dialog sets (pitch, rate, style, voicing Normal); the text is kept.
pub fn personality_defaults(personality: i32, keep: &Settings) -> Settings {
    struct D {
        pitch: i32,
        rate: i32,
        style: Style,
    }
    const DEFAULTS: [D; 20] = [
        D { pitch: 110, rate: 150, style: Style::Natural },
        D { pitch: 208, rate: 150, style: Style::Natural },
        D { pitch: 73, rate: 140, style: Style::Natural },
        D { pitch: 262, rate: 145, style: Style::Natural },
        D { pitch: 46, rate: 140, style: Style::Monotone },
        D { pitch: 185, rate: 140, style: Style::Natural },
        D { pitch: 98, rate: 140, style: Style::Natural },
        D { pitch: 117, rate: 150, style: Style::Natural },
        D { pitch: 330, rate: 150, style: Style::Natural },
        D { pitch: 92, rate: 150, style: Style::Monotone },
        D { pitch: 147, rate: 150, style: Style::Monotone },
        D { pitch: 65, rate: 138, style: Style::Monotone },
        D { pitch: 123, rate: 250, style: Style::Natural },
        D { pitch: 196, rate: 130, style: Style::Natural },
        D { pitch: 370, rate: 150, style: Style::Natural },
        D { pitch: 277, rate: 140, style: Style::Natural },
        D { pitch: 139, rate: 155, style: Style::Natural },
        D { pitch: 123, rate: 165, style: Style::Natural },
        D { pitch: 147, rate: 152, style: Style::Random },
        D { pitch: 311, rate: 90, style: Style::Sing },
    ];
    let mut s = keep.clone();
    s.personality = personality.clamp(0, PERSONALITY_COUNT - 1);
    let d = &DEFAULTS[s.personality as usize];
    s.pitch = key_to_stored_pitch(hz_to_key(d.pitch as f64).clamp(MIN_KEY, MAX_KEY));
    s.rate = d.rate;
    s.style = d.style;
    s.voicing = Voicing::Normal;
    s
}

fn trim(s: &str) -> &str {
    s.trim()
}
fn equals_no_case(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Delphi's StrToIntDef as TIniFile.ReadInteger uses it: the whole value must be an integer (decimal or $hex).
fn to_int(v: &str) -> Option<i32> {
    if v.is_empty() {
        return None;
    }
    let (neg, rest) = match v.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, v.strip_prefix('+').unwrap_or(v)),
    };
    if let Some(hex) = rest.strip_prefix('$') {
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let acc = i64::from_str_radix(hex, 16).ok()?;
        if acc > 0xffffffff {
            return None;
        }
        let out = if neg { -(acc as i64) } else { acc as i64 };
        return if out >= i32::MIN as i64 && out <= i32::MAX as i64 { Some(out as i32) } else { None };
    }
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let acc: i64 = rest.parse().ok()?;
    if acc > i32::MAX as i64 + 1 {
        return None;
    }
    let out = if neg { -acc } else { acc };
    if (-(i32::MAX as i64)..=(i32::MAX as i64)).contains(&out) || out == i32::MIN as i64 {
        Some(out as i32)
    } else {
        None
    }
}

/// Parses a `.speech` file ("[Speaker Settings]" INI section); false when the text is empty (FL refuses such a file
/// too). Unknown keys are ignored, missing keys keep FL's defaults. Returns the settings when accepted.
pub fn parse(file_text: &str) -> Option<Settings> {
    let mut s = Settings { text: String::new(), ..Settings::default() };
    let mut in_section = false;
    let mut style_code = 2;
    let mut voicing = 0;
    for raw in file_text.split('\n') {
        let mut line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.starts_with('\u{feff}') {
            line = &line['\u{feff}'.len_utf8()..];
        }
        let t = trim(line);
        if t.is_empty() || t.starts_with(';') {
            continue;
        }
        if t.starts_with('[') {
            if let Some(close) = t.find(']') {
                in_section = equals_no_case(trim(&t[1..close]), "Speaker Settings");
            }
            continue;
        }
        if !in_section {
            continue;
        }
        let Some(eq) = line.find('=') else { continue };
        let key = trim(&line[..eq]);
        let v = trim(&line[eq + 1..]);
        if equals_no_case(key, "Text") {
            s.text = v.to_string();
        } else if equals_no_case(key, "Style") {
            if let Some(n) = to_int(v) { style_code = n; }
        } else if equals_no_case(key, "Personality") {
            if let Some(n) = to_int(v) { s.personality = n; }
        } else if equals_no_case(key, "Pitch") {
            if let Some(n) = to_int(v) { s.pitch = n; }
        } else if equals_no_case(key, "Rate") {
            if let Some(n) = to_int(v) { s.rate = n; }
        } else if equals_no_case(key, "VoicingMode") {
            if let Some(n) = to_int(v) { voicing = n; }
        }
    }
    s.style = style_from_code(style_code);
    s.voicing = [Voicing::Normal, Voicing::Breathy, Voicing::Whispered][voicing.clamp(0, VOICING_COUNT - 1) as usize];
    s.personality = s.personality.clamp(0, PERSONALITY_COUNT - 1);
    if s.text.is_empty() { None } else { Some(s) }
}

/// The `.speech` file text (CRLF).
pub fn write(s: &Settings) -> String {
    format!(
        "[Speaker Settings]\r\nStyle={}\r\nPersonality={}\r\nPitch={}\r\nRate={}\r\nVoicingMode={}\r\nText={}\r\n",
        style_to_code(s.style),
        s.personality,
        s.pitch,
        s.rate,
        s.voicing as i32,
        s.text
    )
}

/// The file name FL's form suggests: the text in CamelCase (only letters/digits kept, cut to 32) + "_" + personality.
pub fn suggested_file_name(s: &Settings) -> String {
    let mut t: Vec<u8> = s.text.bytes().collect();
    let upper = |c: u8| if c.is_ascii_lowercase() { c - 32 } else { c };
    if !t.is_empty() {
        t[0] = upper(t[0]);
    }
    let mut kept: Vec<u8> = Vec::new();
    for i in 0..t.len() {
        let c = t[i];
        if c.is_ascii_alphanumeric() {
            kept.push(c);
        } else if (c == b' ' || c == b'_') && i + 1 < t.len() {
            t[i + 1] = upper(t[i + 1]);
        }
    }
    kept.truncate(32);
    format!("{}_{}.speech", String::from_utf8_lossy(&kept), personality_name(s.personality.clamp(0, PERSONALITY_COUNT - 1)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub semitones: i32,
}

/// The text split at spaces, "_" turned into spaces inside a chunk, a trailing "(N)" read as a pitch offset (a chunk
/// that starts with "(" is spoken as written); empty chunks dropped.
pub fn split_words(text: &str) -> Vec<Word> {
    let mut words = Vec::new();
    for chunk0 in text.split(' ') {
        let mut chunk = chunk0.replace('_', " ");
        if chunk.is_empty() {
            continue;
        }
        let mut semitones = 0;
        if !chunk.starts_with('(') {
            if let (Some(open), Some(close)) = (chunk.find('('), chunk.find(')')) {
                if open > 0 && open < close {
                    semitones = to_int(&chunk[open + 1..close]).unwrap_or(0);
                    chunk = chunk[..open].to_string();
                }
            }
        }
        if !chunk.is_empty() {
            words.push(Word { text: chunk, semitones });
        }
    }
    words
}

/// The pitch a chunk is spoken at: snapped to the nearest semitone (from 16.35 Hz), moved by the offset,
/// clamped to 10..988 Hz (FL's wrapper).
pub fn word_pitch_hz(pitch: i32, semitones: i32) -> i32 {
    let p = (pitch.max(1)) as f64;
    let steps = (p.ln() - 16.35f64.ln()) / 0.05776226505;
    let mut note = steps as i32; // Trunc
    if steps - note as f64 > 0.5 {
        note += 1;
    }
    note += semitones;
    let hz_of = |n: i32| ((n as f64 * 0.0577622650466621).exp() * 16.35) as f32 as f64;
    hz_of(note).clamp(10.0, hz_of(5 * 12 + 11)).round() as i32
}

// --- the pitch keyboard (keys 12..71) --------------------------------------------------------------------------------

pub fn is_black_key(key: i32) -> bool {
    matches!(key.rem_euclid(12), 1 | 3 | 6 | 8 | 10)
}

pub fn white_count() -> i32 {
    (MIN_KEY..=MAX_KEY).filter(|k| !is_black_key(*k)).count() as i32
}

/// The white key at or below `key`'s position: the key under pixel x (black keys first, they sit over the whites).
/// `x`/`y` are in the keyboard's bounds; black keys occupy the top 60 %.
pub fn key_at(x: f32, y: f32, width: f32, height: f32) -> i32 {
    if width <= 0.0 {
        return -1;
    }
    let w = width / white_count() as f32;
    if y < height * 0.6 {
        let mut white = 0;
        for k in MIN_KEY..=MAX_KEY {
            if is_black_key(k) {
                let left = white as f32 * w - w * 0.3;
                if x >= left && x < left + w * 0.6 {
                    return k;
                }
            } else {
                white += 1;
            }
        }
    }
    let mut white = 0;
    for k in MIN_KEY..=MAX_KEY {
        if !is_black_key(k) {
            if x >= white as f32 * w && x < (white + 1) as f32 * w {
                return k;
            }
            white += 1;
        }
    }
    -1
}

/// LYNX's own speech presets folder.
pub fn user_speech_folder() -> PathBuf {
    settings_file("Presets").join("Speech")
}

/// The panel's decision: Accept with changes saves a new `.speech` and loads it; anything else loads the file as it was.
#[derive(Clone, Copy, Debug, Default)]
pub struct Panel {
    pub changed: bool,
    pub finished: bool,
}

impl Panel {
    pub fn new() -> Self {
        Self::default()
    }
    /// The settings the panel shows for `settings` (the rate clamped into the wheel's range, the pitch key clamped).
    pub fn shown_key(&self, settings: &Settings) -> i32 {
        hz_to_key(settings.pitch as f64).clamp(MIN_KEY, MAX_KEY)
    }
    pub fn shown_rate(&self, settings: &Settings) -> i32 {
        settings.rate.clamp(MIN_RATE, MAX_RATE)
    }
    /// Finish: returns Some(keep) once; `keep` = accepted && changed.
    pub fn finish(&mut self, accepted: bool) -> Option<bool> {
        if self.finished {
            return None;
        }
        self.finished = true;
        Some(accepted && self.changed)
    }
    /// What `editThenLoad` loads after the panel: the saved copy after Accept with changes, else `file` itself.
    /// `saved` is the target the host wrote (None when the write failed).
    pub fn loaded_file<'a>(&self, file: &'a Path, saved: Option<&'a Path>) -> &'a Path {
        match saved {
            Some(p) => p,
            None => file,
        }
    }
    /// The file is a `.speech` the settings parse from: only then does the dialog open at all.
    pub fn opens_dialog(file: &Path, text: &str) -> bool {
        file.extension().map(|e| e.eq_ignore_ascii_case("speech")).unwrap_or(false) && parse(text).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_names() {
        // tests/Speech168bTests.inc (speech168b_keys)
        assert_eq!(key_to_stored_pitch(MIN_KEY), 33);
        assert_eq!(key_to_stored_pitch(MAX_KEY), 988);
        assert_eq!(hz_to_key(65.0), 24); // FL's default 65 Hz is C2 on the form's keyboard
        assert_eq!(hz_to_key(92.0), 30);
        assert_eq!(key_name(57), "A4");
        assert_eq!(key_name(60), "C5");
        for k in MIN_KEY..=MAX_KEY {
            assert_eq!(hz_to_key(key_to_stored_pitch(k) as f64), k);
        }
    }

    #[test]
    fn words_and_word_pitch() {
        // tests/Speech168bTests.inc (speech168b_words_and_word_pitch)
        let w = split_words("hello  big_world up(3) (7)x down(-12) bad(z)");
        assert_eq!(w.len(), 6);
        assert_eq!((w[0].text.as_str(), w[0].semitones), ("hello", 0));
        assert_eq!(w[1].text, "big world");
        assert_eq!((w[2].text.as_str(), w[2].semitones), ("up", 3));
        assert_eq!((w[3].text.as_str(), w[3].semitones), ("(7)x", 0));
        assert_eq!((w[4].text.as_str(), w[4].semitones), ("down", -12));
        assert_eq!((w[5].text.as_str(), w[5].semitones), ("bad", 0));
        assert!(split_words("   ").is_empty());
        assert_eq!(word_pitch_hz(440, 0), 440);
        assert_eq!(word_pitch_hz(440, 12), 880);
        assert_eq!(word_pitch_hz(445, 0), 440);
        assert_eq!(word_pitch_hz(440, 48), 988);
        assert_eq!(word_pitch_hz(65, -60), 10);
    }

    #[test]
    fn suggested_file_name_camel_case() {
        // tests/Speech168bTests.inc (speech168b_suggested_file_name)
        let mut s = Settings::default();
        s.text = "hello big_world, it's 2 me!".to_string();
        s.personality = 9;
        assert_eq!(suggested_file_name(&s), "HelloBigWorldIts2Me_Robotoid.speech");
        s.text = "abcdefghij abcdefghij abcdefghij abcdefghij".to_string();
        s.personality = 0;
        assert_eq!(suggested_file_name(&s), "AbcdefghijAbcdefghijAbcdefghijAb_Male.speech");
    }

    #[test]
    fn speech_file_parse_and_write() {
        let text = "[Speaker Settings]\r\nStyle=3\r\nPersonality=9\r\nPitch=110\r\nRate=150\r\nVoicingMode=1\r\nText=hello world\r\n";
        let s = parse(text).expect("parses");
        assert_eq!(s.style, Style::Sing);
        assert_eq!(s.voicing, Voicing::Breathy);
        assert_eq!(s.personality, 9);
        assert_eq!(s.text, "hello world");
        assert_eq!(write(&s), text);
        // style codes: FL skips 1 (natural 0, monotone 2, sing 3, random 4)
        assert_eq!(style_to_code(Style::Monotone), 2);
        assert_eq!(style_from_code(1), Style::Natural);
        assert_eq!(style_from_code(4), Style::Random);
        assert_eq!(style_from_code(99), Style::Random);
        // empty text and a foreign section are refused; missing keys keep the defaults
        assert!(parse("[Speaker Settings]\nStyle=0\n").is_none());
        assert!(parse("[Other]\nText=hi\n").is_none());
        let d = parse("[Speaker Settings]\nText=hi\n").expect("defaults");
        assert_eq!((d.personality, d.pitch, d.rate, d.style), (11, 65, 138, Style::Monotone));
        // $hex integers read as Delphi's
        let h = parse("[Speaker Settings]\nText=hi\nPitch=$5A\n").expect("hex");
        assert_eq!(h.pitch, 90);
    }

    #[test]
    fn fl_factory_file_and_junk_values() {
        // tests/Speech168bTests.inc (speech168b_file_defaults_and_roundtrip)
        let s = parse("[Speaker Settings]\r\nStyle=2\r\nPersonality=9\r\nPitch=92\r\nRate=150\r\nVoicingMode=0\r\nText=hello world\r\n")
            .expect("FL's factory file");
        assert_eq!((s.style, s.personality, s.pitch, s.rate, s.voicing), (Style::Monotone, 9, 92, 150, Voicing::Normal));
        assert_eq!(s.text, "hello world");
        // the section name's case does not matter; a bad integer keeps the default
        let j = parse("; comment\n[Other]\nText=no\n[speaker settings]\nPitch=abc\nText=yes\n").expect("lower-case section");
        assert_eq!((j.text.as_str(), j.pitch), ("yes", 65));
        // write() gives FL's key order and CRLF, and parse() reads it back
        let w = Settings {
            personality: 3,
            pitch: 220,
            rate: 300,
            voicing: Voicing::Whispered,
            style: Style::Sing,
            text: "one_two three(5)".to_string(),
        };
        assert_eq!(write(&w), "[Speaker Settings]\r\nStyle=3\r\nPersonality=3\r\nPitch=220\r\nRate=300\r\nVoicingMode=2\r\nText=one_two three(5)\r\n");
        assert_eq!(parse(&write(&w)), Some(w));
    }

    #[test]
    fn style_and_personality_names() {
        // tests/Speech168bTests.inc (speech168b_style_codes_and_names)
        assert_eq!((style_to_code(Style::Natural), style_to_code(Style::Monotone), style_to_code(Style::Sing), style_to_code(Style::Random)), (0, 2, 3, 4));
        for style in [Style::Natural, Style::Monotone, Style::Sing, Style::Random] {
            assert_eq!(style_from_code(style_to_code(style)), style);
        }
        assert_eq!(style_from_code(1), Style::Natural); // the form: index = code - (code != 0)
        assert_eq!(style_from_code(99), Style::Random);
        assert_eq!((personality_name(0), personality_name(11), personality_name(19)), ("Male", "Colossus", "Choirboy"));
        assert_eq!((personality_name(20), personality_name(-1)), ("", ""));
        for p in 0..PERSONALITY_COUNT {
            assert!(personality_hint(p).len() > 2);
        }
        assert_eq!(voicing_name(Voicing::Whispered), "Whispered");
    }

    #[test]
    fn personality_defaults_keep_the_text() {
        let s = Settings { text: "keep me".to_string(), ..Settings::default() };
        for p in 0..PERSONALITY_COUNT {
            let v = personality_defaults(p, &s);
            assert_eq!(v.text, "keep me");
            assert_eq!(v.personality, p);
            assert!((30..=990).contains(&v.pitch));
            assert!((MIN_RATE..=MAX_RATE).contains(&v.rate));
            assert_eq!(v.voicing, Voicing::Normal);
        }
        let colossus = personality_defaults(11, &s);
        assert_eq!((colossus.pitch, colossus.rate, colossus.style), (65, 138, Style::Monotone));
        assert_eq!(personality_name(19), "Choirboy");
        assert_eq!(personality_name(20), "");
    }

    #[test]
    fn pitch_keyboard_hit_testing() {
        // 60 keys 12..71: 35 white keys, so white index 20 is B3 (47), not middle C
        assert_eq!(white_count(), 35);
        let (w, h) = (350.0f32, 100.0f32);
        assert_eq!(key_at(5.0, 90.0, w, h), 12);
        assert_eq!(key_at(205.0, 90.0, w, h), 47);
        assert_eq!(key_at(205.0, 10.0, w, h), 47); // upper half, no black key there
        // C#4 (49) sits over the boundary after 22 white keys (x = 220), from 217 to 223
        assert_eq!(key_at(218.0, 10.0, w, h), 49);
        assert_eq!(key_at(-4.0, 90.0, w, h), -1);
        assert_eq!(key_at(400.0, 90.0, w, h), -1);
    }

    #[test]
    fn panel_finish_keeps_only_accept_with_changes() {
        let mut p = Panel::new();
        assert_eq!(p.finish(true), Some(false)); // nothing changed: the file loads as it was
        assert_eq!(p.finish(true), None); // finished once
        let mut p2 = Panel { changed: true, ..Panel::default() };
        assert_eq!(p2.finish(false), Some(false));
        let mut p3 = Panel { changed: true, ..Panel::default() };
        assert_eq!(p3.finish(true), Some(true));
        let s = Settings { pitch: 65, rate: 999, ..Settings::default() };
        assert_eq!(p3.shown_key(&s), 24);
        assert_eq!(p3.shown_rate(&s), MAX_RATE);
        assert!(Panel::opens_dialog(Path::new("x.speech"), "[Speaker Settings]\nText=hi\n"));
        assert!(!Panel::opens_dialog(Path::new("x.wav"), "[Speaker Settings]\nText=hi\n"));
        assert!(!Panel::opens_dialog(Path::new("x.speech"), ""));
    }
}
