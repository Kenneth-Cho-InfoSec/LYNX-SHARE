//! LYNX's speech synthesizer (round 168b): the `.speech` file, its defaults and the text syntax — FL's own
//! logic (the "[Speaker Settings]" INI section, its defaults, words split at spaces with `_` joining and a
//! trailing `(N)` pitch offset, pitch quantised to keyboard keys, the four styles and their file codes, the
//! three voicing modes, the 20 personality names, the 20..500 words-per-minute range and the file name the
//! form suggests when saving).
//!
//! Boundary: the formant voice itself (`render` in `core/Speech.cpp`) is not ported here; the text front end
//! it consumes (`to_phonemes` / `spell_number`) lives in `crate::speechrules`.
//!
//! Port of the settings half of `core/Speech.{h,cpp}`.

pub const PERSONALITY_COUNT: i32 = 20;
pub const STYLE_COUNT: i32 = 4;
pub const VOICING_COUNT: i32 = 3;

/// Word rate limits of the form's wheel (words per minute) and its default.
pub const MIN_RATE: i32 = 20;
pub const MAX_RATE: i32 = 500;
pub const DEFAULT_RATE: i32 = 138;
/// The form's keyboard (keys 12..71, FL's key 57 = A 440 Hz).
pub const MIN_KEY: i32 = 12;
pub const MAX_KEY: i32 = 71;

const PERSONALITY_NAMES: [&str; 20] = [
    "Male", "Female", "Large male", "Child", "Giant male", "Mellow female", "Mellow male", "Crisp male", "Fly",
    "Robotoid", "Martian", "Colossus", "Fast fred", "Old woman", "Munchkin", "Troll", "Nerd", "Milktoast", "Tipsy",
    "Choirboy",
];
const PERSONALITY_HINTS: [&str; 20] = [
    "Default male voice", "Default female voice", "Default large male voice", "Default child voice",
    "Low pitched male", "Sexy female", "Mellow male", "Crisp, clear male", "High pitched, quavering voice", "Robotoid",
    "Alien", "The voice of the Colossus computer", "Fast talking voice", "Elderly woman", "Dwarf",
    "A little larger than a dwarf", "Nerdish male", "Whiney male", "Drunken male", "High pitched, sung voice",
];

pub fn personality_name(index: i32) -> &'static str {
    if index >= 0 && index < PERSONALITY_COUNT {
        PERSONALITY_NAMES[index as usize]
    } else {
        ""
    }
}

pub fn personality_hint(index: i32) -> &'static str {
    if index >= 0 && index < PERSONALITY_COUNT {
        PERSONALITY_HINTS[index as usize]
    } else {
        ""
    }
}

/// Intonation styles: the form's list order and the code the file stores (FL skips code 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Natural,
    Monotone,
    Sing,
    Random,
}

impl Style {
    pub fn from_index(index: i32) -> Self {
        match index {
            0 => Style::Natural,
            1 => Style::Monotone,
            2 => Style::Sing,
            _ => Style::Random,
        }
    }
    pub fn index(self) -> i32 {
        match self {
            Style::Natural => 0,
            Style::Monotone => 1,
            Style::Sing => 2,
            Style::Random => 3,
        }
    }
}

pub fn style_name(style: Style) -> &'static str {
    match style {
        Style::Natural => "Natural",
        Style::Monotone => "Monotone",
        Style::Sing => "Sing",
        Style::Random => "Random",
    }
}

pub fn style_hint(style: Style) -> &'static str {
    match style {
        Style::Natural => "Natural pitch contour",
        Style::Monotone => "Flat pitch contour",
        Style::Sing => "Singing mode",
        Style::Random => "Major scale random notes per syllable",
    }
}

pub fn style_to_code(style: Style) -> i32 {
    let index = style.index();
    index + if index > 0 { 1 } else { 0 }
}

/// The form's mapping: index = code - (code != 0), clamped.
pub fn style_from_code(code: i32) -> Style {
    Style::from_index(clamp_int(code - if code != 0 { 1 } else { 0 }, 0, STYLE_COUNT - 1))
}

/// Voicing modes (the file stores the index).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voicing {
    Normal,
    Breathy,
    Whispered,
}

impl Voicing {
    pub fn from_index(index: i32) -> Self {
        match index {
            0 => Voicing::Normal,
            1 => Voicing::Breathy,
            _ => Voicing::Whispered,
        }
    }
    pub fn index(self) -> i32 {
        match self {
            Voicing::Normal => 0,
            Voicing::Breathy => 1,
            Voicing::Whispered => 2,
        }
    }
}

pub fn voicing_name(voicing: Voicing) -> &'static str {
    match voicing {
        Voicing::Normal => "Normal",
        Voicing::Breathy => "Breathy",
        Voicing::Whispered => "Whispered",
    }
}

pub fn voicing_hint(voicing: Voicing) -> &'static str {
    match voicing {
        Voicing::Normal => "Normal voicing",
        Voicing::Breathy => "Mellower with breath noise",
        Voicing::Whispered => "No voicing, all aspiration",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// FL's defaults when a key is missing from the file (Colossus, 65 Hz, 138 WPM, Normal, Monotone).
    pub personality: i32,
    pub pitch: i32, // Hz
    pub rate: i32,  // words per minute
    pub voicing: Voicing,
    pub style: Style,
    pub text: String, // UTF-8
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            personality: 11,
            pitch: 65,
            rate: DEFAULT_RATE,
            voicing: Voicing::Normal,
            style: Style::Monotone,
            text: String::new(),
        }
    }
}

fn clamp_int(v: i32, lo: i32, hi: i32) -> i32 {
    if v < lo { lo } else if v > hi { hi } else { v }
}

fn round_to_int(v: f64) -> i32 {
    v.round() as i32 // std::lround: half away from zero
}

/// What choosing a personality in the dialog sets (pitch, rate, style, voicing): these are LYNX's own voices'
/// defaults (several match FL's factory presets named after a voice). The text is kept.
pub fn personality_defaults(personality: i32, keep_text: &Settings) -> Settings {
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
    let mut s = keep_text.clone();
    s.personality = clamp_int(personality, 0, PERSONALITY_COUNT - 1);
    let d = &DEFAULTS[s.personality as usize];
    s.pitch = key_to_stored_pitch(clamp_int(hz_to_key(d.pitch as f64), MIN_KEY, MAX_KEY));
    s.rate = d.rate;
    s.style = d.style;
    s.voicing = Voicing::Normal;
    s
}

pub fn key_to_hz(key: i32) -> f64 {
    440.0 * 2f64.powf((key - 57) as f64 / 12.0)
}

pub fn hz_to_key(hz: f64) -> i32 {
    if hz > 0.0 {
        round_to_int((hz / 440.0).log2() * 12.0 + 57.0)
    } else {
        MIN_KEY
    }
}

pub fn key_to_stored_pitch(key: i32) -> i32 {
    round_to_int(key_to_hz(key))
}

fn is_space_byte(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn trim(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut a = 0usize;
    let mut b = bytes.len();
    while a < b && is_space_byte(bytes[a]) {
        a += 1;
    }
    while b > a && is_space_byte(bytes[b - 1]) {
        b -= 1;
    }
    &s[a..b]
}

fn equals_no_case(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.eq_ignore_ascii_case(b)
}

/// Delphi's StrToIntDef as TIniFile.ReadInteger uses it: the whole value must be an integer (decimal or $hex).
fn to_int(v: &str) -> Option<i32> {
    let bytes = v.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut i = 0usize;
    let mut neg = false;
    if bytes[i] == b'-' || bytes[i] == b'+' {
        neg = bytes[i] == b'-';
        i += 1;
    }
    let mut acc: i64 = 0;
    if i < bytes.len() && bytes[i] == b'$' {
        i += 1;
        if i >= bytes.len() {
            return None;
        }
        while i < bytes.len() {
            let c = bytes[i];
            let d = if c.is_ascii_digit() {
                c - b'0'
            } else if c.is_ascii_hexdigit() {
                c.to_ascii_lowercase() - b'a' + 10
            } else {
                return None;
            };
            acc = acc * 16 + d as i64;
            if acc > 0xffff_ffff {
                return None;
            }
            i += 1;
        }
    } else {
        if i >= bytes.len() {
            return None;
        }
        while i < bytes.len() {
            if !bytes[i].is_ascii_digit() {
                return None;
            }
            acc = acc * 10 + (bytes[i] - b'0') as i64;
            if acc > 0x7fff_ffff + 1 {
                return None;
            }
            i += 1;
        }
    }
    Some((if neg { -acc } else { acc }) as i32)
}

/// The `.speech` file ("[Speaker Settings]" INI section, CRLF). Returns false when the text is empty (FL refuses
/// such a file too); unknown keys are ignored, missing keys keep FL's defaults. `out` is always assigned.
pub fn parse(file_text: &str, out: &mut Settings) -> bool {
    let mut s = Settings::default();
    s.text.clear();
    let mut in_section = false;
    let mut style_code = 2;
    let mut voicing = 0;
    let mut start = 0usize;
    while start <= file_text.len() {
        let end = file_text[start..].find('\n').map(|p| start + p).unwrap_or(file_text.len());
        let mut line = &file_text[start..end];
        if line.ends_with('\r') {
            line = &line[..line.len() - 1];
        }
        start = end + 1;
        // a UTF-8 byte order mark on the first line (the C++ checks every line)
        if line.len() >= 3 && line.as_bytes()[0] == 0xef && line.as_bytes()[1] == 0xbb && line.as_bytes()[2] == 0xbf {
            line = &line[3..];
        }
        let t = trim(line);
        if t.is_empty() || t.starts_with(';') {
            if end == file_text.len() {
                break;
            }
            continue;
        }
        if t.starts_with('[') {
            let close = t.find(']');
            in_section = close.is_some_and(|c| equals_no_case(trim(&t[1..c]), "Speaker Settings"));
            if end == file_text.len() {
                break;
            }
            continue;
        }
        if in_section {
            if let Some(eq) = line.find('=') {
                let key = trim(&line[..eq]);
                let v = trim(&line[eq + 1..]);
                if equals_no_case(key, "Text") {
                    s.text = v.to_owned();
                } else if equals_no_case(key, "Style") {
                    if let Some(n) = to_int(v) {
                        style_code = n;
                    }
                } else if equals_no_case(key, "Personality") {
                    if let Some(n) = to_int(v) {
                        s.personality = n;
                    }
                } else if equals_no_case(key, "Pitch") {
                    if let Some(n) = to_int(v) {
                        s.pitch = n;
                    }
                } else if equals_no_case(key, "Rate") {
                    if let Some(n) = to_int(v) {
                        s.rate = n;
                    }
                } else if equals_no_case(key, "VoicingMode") {
                    if let Some(n) = to_int(v) {
                        voicing = n;
                    }
                }
            }
        }
        if end == file_text.len() {
            break;
        }
    }
    s.style = style_from_code(style_code);
    s.voicing = Voicing::from_index(clamp_int(voicing, 0, VOICING_COUNT - 1));
    s.personality = clamp_int(s.personality, 0, PERSONALITY_COUNT - 1);
    let ok = !s.text.is_empty();
    *out = s;
    ok
}

pub fn write(s: &Settings) -> String {
    let mut out = String::from("[Speaker Settings]\r\n");
    out.push_str(&format!("Style={}\r\n", style_to_code(s.style)));
    out.push_str(&format!("Personality={}\r\n", s.personality));
    out.push_str(&format!("Pitch={}\r\n", s.pitch));
    out.push_str(&format!("Rate={}\r\n", s.rate));
    out.push_str(&format!("VoicingMode={}\r\n", s.voicing.index()));
    out.push_str(&format!("Text={}\r\n", s.text));
    out
}

/// The file name FL's form suggests when you accept it: the text with its first letter and every letter after a
/// space or "_" capitalised, only letters and digits kept, cut to 32 characters, then "_" and the personality
/// name, ".speech". Byte-based like the C++ (only ASCII letters/digits are kept).
pub fn suggested_file_name(s: &Settings) -> String {
    fn upper(c: u8) -> u8 {
        if c.is_ascii_lowercase() { c - 32 } else { c }
    }
    let mut t: Vec<u8> = s.text.bytes().collect();
    if !t.is_empty() {
        t[0] = upper(t[0]);
    }
    let mut kept: Vec<u8> = Vec::new();
    for i in 0..t.len() {
        let c = t[i];
        if c.is_ascii_alphanumeric() {
            kept.push(c);
        } else if (c == b' ' || c == b'_') && i + 1 < t.len() {
            t[i + 1] = upper(t[i + 1]); // the next letter becomes a capital; the separator goes
        }
    }
    if kept.len() > 32 {
        kept.truncate(32);
    }
    let mut out = String::from_utf8_lossy(&kept).into_owned();
    out.push('_');
    out.push_str(personality_name(clamp_int(s.personality, 0, PERSONALITY_COUNT - 1)));
    out.push_str(".speech");
    out
}

/// One spoken chunk of the text: a slice of the result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub text: String, // as written (with "_" shown as spaces)
    pub semitones: i32, // the "(N)" pitch offset
}

/// FL's wrapper: the text split at spaces, "_" turned into spaces inside a chunk, a trailing "(N)" read as a pitch
/// offset in semitones (a chunk that starts with "(" is spoken as written); empty chunks dropped.
pub fn split_words(text: &str) -> Vec<Word> {
    let mut words = Vec::new();
    for chunk in text.split(' ') {
        let mut chunk: String = chunk.chars().map(|c| if c == '_' { ' ' } else { c }).collect();
        if chunk.is_empty() {
            continue;
        }
        let close = chunk.find(')');
        let open = chunk.find('(');
        if let (Some(close), Some(open)) = (close, open) {
            if !chunk.starts_with('(') && open < close && open > 0 {
                let n = to_int(&chunk[open + 1..close]).unwrap_or(0); // StrToIntDef (..., 0)
                chunk.truncate(open);
                if !chunk.is_empty() {
                    // kept below with its semitones
                    words.push(Word { text: chunk, semitones: n });
                    continue;
                }
            }
        }
        if !chunk.is_empty() {
            words.push(Word { text: chunk, semitones: 0 });
        }
    }
    words
}

/// The pitch a chunk is spoken at: the voice pitch snapped to the nearest semitone (from 16.35 Hz), moved by the
/// chunk's offset and clamped to 10..988 Hz (FL's wrapper).
pub fn word_pitch_hz(pitch: i32, semitones: i32) -> i32 {
    let p = pitch.max(1) as f64;
    let steps = (p.ln() - 16.35f64.ln()) / 0.05776226505;
    let mut note = steps as i32; // Trunc
    if steps - note as f64 > 0.5 {
        note += 1;
    }
    note += semitones;
    let hz_of = |n: i32| -> f64 { ((n as f64 * 0.0577622650466621).exp() * 16.35) as f32 as f64 };
    let hz = hz_of(note).clamp(10.0, hz_of(5 * 12 + 11));
    round_to_int(hz)
}

#[cfg(test)]
mod tests {
    use super::*;

    // speech168b_file_defaults_and_roundtrip (Speech168bTests.inc)
    #[test]
    fn file_defaults_and_roundtrip() {
        let mut s = Settings::default();
        // FL's factory "Default.speech" (Data/Patches/Speech): Style 2, Personality 9, Pitch 92, Rate 150
        assert!(parse("[Speaker Settings]\r\nStyle=2\r\nPersonality=9\r\nPitch=92\r\nRate=150\r\nVoicingMode=0\r\nText=hello world\r\n", &mut s));
        assert_eq!(s.style, Style::Monotone);
        assert_eq!((s.personality, s.pitch, s.rate), (9, 92, 150));
        assert_eq!(s.voicing, Voicing::Normal);
        assert_eq!(s.text, "hello world");
        // missing keys keep FL's defaults (Colossus, 65 Hz, 138 WPM, Normal, style code 2)
        assert!(parse("[Speaker Settings]\nText=hi\n", &mut s));
        assert_eq!(s.personality, 11);
        assert_eq!((s.pitch, s.rate), (65, 138));
        assert_eq!((s.voicing, s.style), (Voicing::Normal, Style::Monotone));
        // an empty text is refused, as FL refuses it; other sections and junk ignored
        assert!(!parse("[Speaker Settings]\nPitch=100\n", &mut s));
        assert!(!parse("[Other]\nText=hello\n", &mut s));
        assert!(parse("; comment\n[Other]\nText=no\n[speaker settings]\nPitch=abc\nText=yes\n", &mut s));
        assert_eq!(s.text, "yes");
        assert_eq!(s.pitch, 65);
        // write() then parse() gives the same settings, in FL's key order and CRLF
        let w = Settings {
            personality: 3,
            pitch: 220,
            rate: 300,
            voicing: Voicing::Whispered,
            style: Style::Sing,
            text: "one_two three(5)".to_owned(),
        };
        let text = write(&w);
        assert_eq!(text, "[Speaker Settings]\r\nStyle=3\r\nPersonality=3\r\nPitch=220\r\nRate=300\r\nVoicingMode=2\r\nText=one_two three(5)\r\n");
        let mut back = Settings::default();
        assert!(parse(&text, &mut back) && back == w);
    }

    // speech168b_style_codes_and_names (Speech168bTests.inc)
    #[test]
    fn style_codes_and_names() {
        assert_eq!(style_to_code(Style::Natural), 0);
        assert_eq!(style_to_code(Style::Monotone), 2);
        assert_eq!(style_to_code(Style::Sing), 3);
        assert_eq!(style_to_code(Style::Random), 4);
        for i in 0..STYLE_COUNT {
            assert_eq!(style_from_code(style_to_code(Style::from_index(i))), Style::from_index(i));
        }
        assert_eq!(style_from_code(1), Style::Natural); // the form: index = code - (code != 0)
        assert_eq!(style_from_code(99), Style::Random);
        assert_eq!(personality_name(0), "Male");
        assert_eq!(personality_name(11), "Colossus");
        assert_eq!(personality_name(19), "Choirboy");
        assert!(personality_name(20).is_empty() && personality_name(-1).is_empty());
        for i in 0..PERSONALITY_COUNT {
            assert!(personality_hint(i).len() > 2, "hint {i}");
        }
        assert_eq!(voicing_name(Voicing::Whispered), "Whispered");
    }

    // speech168b_keyboard_pitch (Speech168bTests.inc)
    #[test]
    fn keyboard_pitch() {
        assert_eq!(key_to_stored_pitch(57), 440);
        assert_eq!(key_to_stored_pitch(45), 220);
        assert_eq!(key_to_stored_pitch(MIN_KEY), 33);
        assert_eq!(key_to_stored_pitch(MAX_KEY), 988);
        assert_eq!(hz_to_key(65.0), 24); // FL's default 65 Hz is C2 on the form's keyboard
        assert_eq!(hz_to_key(92.0), 30);
        for k in MIN_KEY..=MAX_KEY {
            assert_eq!(hz_to_key(key_to_stored_pitch(k) as f64), k);
        }
        assert_eq!(hz_to_key(0.0), MIN_KEY);
        assert!(key_to_hz(57) == 440.0);
    }

    // speech168b_words_and_word_pitch (Speech168bTests.inc)
    #[test]
    fn words_and_word_pitch() {
        let w = split_words("hello  big_world up(3) (7)x down(-12) bad(z)");
        assert_eq!(w.len(), 6);
        assert_eq!((w[0].text.as_str(), w[0].semitones), ("hello", 0));
        assert_eq!(w[1].text, "big world"); // "_" joins words into one slice
        assert_eq!((w[2].text.as_str(), w[2].semitones), ("up", 3));
        assert_eq!((w[3].text.as_str(), w[3].semitones), ("(7)x", 0)); // starting with "(": spoken as written
        assert_eq!((w[4].text.as_str(), w[4].semitones), ("down", -12));
        assert_eq!((w[5].text.as_str(), w[5].semitones), ("bad", 0)); // StrToIntDef (.., 0)
        assert!(split_words("   ").is_empty());
        // the voice pitch snapped to a semitone, moved, clamped to 10..988 Hz
        assert_eq!(word_pitch_hz(440, 0), 440);
        assert_eq!(word_pitch_hz(440, 12), 880);
        assert_eq!(word_pitch_hz(445, 0), 440);
        assert_eq!(word_pitch_hz(440, 48), 988);
        assert_eq!(word_pitch_hz(65, -60), 10);
    }

    // speech168b_suggested_file_name (Speech168bTests.inc)
    #[test]
    fn suggested_names_speech() {
        let mut s = Settings::default();
        s.text = "hello big_world, it's 2 me!".to_owned();
        s.personality = 9;
        assert_eq!(suggested_file_name(&s), "HelloBigWorldIts2Me_Robotoid.speech");
        s.text = "abcdefghij abcdefghij abcdefghij abcdefghij".to_owned();
        s.personality = 0;
        assert_eq!(suggested_file_name(&s), "AbcdefghijAbcdefghijAbcdefghijAb_Male.speech");
    }

    #[test]
    fn personality_defaults_keep_text_and_clamp() {
        // the part of speech168b_render_words_as_slices that needs no voice
        let mut s = Settings::default();
        s.text = "one two_three four(5)".to_owned();
        s.pitch = 110;
        for p in 0..PERSONALITY_COUNT {
            let v = personality_defaults(p, &s);
            assert_eq!(v.text, s.text);
            assert!((30..=990).contains(&v.pitch), "personality {p} pitch {}", v.pitch);
            assert!((MIN_RATE..=MAX_RATE).contains(&v.rate), "personality {p} rate {}", v.rate);
            assert_eq!(v.voicing, Voicing::Normal);
            assert_eq!(v.personality, p);
        }
        // out-of-range personalities clamp to the ends
        assert_eq!(personality_defaults(-5, &s).personality, 0);
        assert_eq!(personality_defaults(999, &s).personality, 19);
        // Colossus (11) is the FL default voice: 65 Hz, 138 WPM, monotone
        let d = personality_defaults(11, &s);
        assert_eq!((d.pitch, d.rate, d.style), (65, 138, Style::Monotone));
        assert_eq!(style_name(d.style), "Monotone");
    }

    #[test]
    fn parse_int_and_section_edges() {
        let mut s = Settings::default();
        // $hex and signed values, Delphi StrToIntDef; junk and overflow keep the previous value
        assert!(parse("[Speaker Settings]\nPitch=$5c\nRate=+200\nText=x\n", &mut s));
        assert_eq!((s.pitch, s.rate), (92, 200));
        assert!(parse("[Speaker Settings]\nPitch=9999999999\nText=x\n", &mut s));
        assert_eq!(s.pitch, 65); // overflow refused, default kept
        // BOM, spaces around the section name and keys, a value's own spaces trimmed at the ends
        assert!(parse("\u{feff}[ Speaker Settings ]\n Pitch = 100 \nText= hi there \n", &mut s));
        assert_eq!((s.pitch, s.text.as_str()), (100, "hi there"));
        // personality is clamped into 0..20, voicing likewise
        assert!(parse("[Speaker Settings]\nPersonality=99\nVoicingMode=7\nText=x\n", &mut s));
        assert_eq!((s.personality, s.voicing), (19, Voicing::Whispered));
        // no trailing newline still parses the last line
        assert!(parse("[Speaker Settings]\nText=last", &mut s));
        assert_eq!(s.text, "last");
        // a chunk with '(' but no ')' or ')' before '(' is spoken as written
        let w = split_words("a(b c)d(e");
        assert_eq!(w[0].text, "a(b");
        assert_eq!(w[1].text, "c)d(e");
    }
}
