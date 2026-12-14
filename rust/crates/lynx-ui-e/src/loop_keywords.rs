//! Port of `src/core/LoopKeywords.{h,cpp}`: the Loop Browser's keywords and filters (GarageBand's
//! keyword buttons: several picked = all of them; dimmed when nothing would match; the Scale menu;
//! Loop Types; favourites; keys near the project key; the tempo filter; the button layout).
//!
//! A loop's keywords come from the words of its name and folders, the user's Browser tags that name a
//! keyword, and factory keywords handed in by the caller. Its key and tempo come from its name: the
//! `keyfollow::keyInName` and `previewtempo` name parsers are ported here as the private slices
//! [`key_in_name`] / [`explicit_name_tempo`] / [`bare_name_tempo`] (neither `KeyFollow` nor
//! `PreviewTempo` is ported elsewhere; their audio detection stays unported, only the name reading
//! this module needs is here). `lynx-ui-q`'s panel logic already covers the tempo ranges / bounds,
//! root distance, loop bars and tempo/key texts for its rows; they are ported here too because
//! `tests/LoopBrowser190kfTests.inc` asserts them on `LoopInfo`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Instrument,
    Genre,
    Descriptor,
}

pub const CATEGORY_COUNT: usize = 3;

#[derive(Clone, Copy, Debug)]
pub struct Keyword {
    /// Lower-case id, also the button's English label key ("all drums").
    pub id: &'static str,
    /// The button's text (translated by the UI).
    pub label: &'static str,
    pub category: Category,
    /// Name / folder words that give it (lower-case whole words; "hi hat" = two words in a row).
    pub words: &'static [&'static str],
    /// Keywords it implies ("kick" gives "all drums").
    pub also: &'static [&'static str],
}

// The grids, column by column (GarageBand's columns hold one family each); `vocabulary` interleaves
// them row by row. Generated from the C++ column tables.
include!("loop_keywords_vocab.rs");

fn interleave() -> Vec<Keyword> {
    let mut out = Vec::new();
    for cols in [INSTRUMENT_COLUMNS, GENRE_COLUMNS, DESCRIPTOR_COLUMNS] {
        let rows = cols.iter().map(|c| c.len()).max().unwrap_or(0);
        for r in 0..rows {
            for &c in cols {
                if r < c.len() {
                    out.push(c[r]);
                }
            }
        }
    }
    out
}

/// The keyword buttons in the grid's order.
pub fn vocabulary() -> &'static [Keyword] {
    static VOCABULARY: OnceLock<Vec<Keyword>> = OnceLock::new();
    VOCABULARY.get_or_init(interleave)
}

fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

/// The keyword with this id or label (any case), if there is one.
pub fn find(id: &str) -> Option<&'static Keyword> {
    let key = lower(id);
    vocabulary().iter().find(|k| key == k.id || key == lower(k.label))
}

/// The keywords of one category, in grid order.
pub fn of_category(c: Category) -> Vec<&'static Keyword> {
    vocabulary().iter().filter(|k| k.category == c).collect()
}

/// Loop types (GarageBand's Loop Types; LYNX's third type is a pattern file).
pub const AUDIO: i32 = 1;
pub const MIDI: i32 = 2;
pub const PATTERN: i32 = 4;
pub const ALL_TYPES: i32 = AUDIO | MIDI | PATTERN;

/// The type of a file by its extension (0: not a loop the Loop Browser lists).
pub fn type_of(file_name: &str) -> i32 {
    let Some(dot) = file_name.rfind('.') else { return 0 };
    let e = lower(&file_name[dot + 1..]);
    if ["wav", "aif", "aiff", "flac", "ogg", "mp3", "m4a", "wv", "ncw", "caf", "opus"].contains(&e.as_str()) {
        AUDIO
    } else if e == "mid" || e == "midi" {
        MIDI
    } else if e == "fsc" || e == "fpt" {
        PATTERN
    } else {
        0
    }
}

/// GarageBand's Scale menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scale {
    #[default]
    Any,
    Minor,
    Major,
    /// No tonal scale: drums, percussion, effects.
    Neither,
    /// "Good for Both": a tonal loop whose name gives a root without major / minor.
    Both,
}

/// What the Loop Browser knows of one file.
#[derive(Clone, Debug, PartialEq)]
pub struct LoopInfo {
    pub path: String,
    /// The file name without folder and extension.
    pub name: String,
    pub loop_type: i32,
    pub keywords: BTreeSet<String>,
    /// From the name (0: not known).
    pub tempo: f64,
    /// 0 = C … 11 = B (-1: not known).
    pub key_root: i32,
    pub scale: Scale,
}

impl Default for LoopInfo {
    fn default() -> LoopInfo {
        LoopInfo {
            path: String::new(),
            name: String::new(),
            loop_type: 0,
            keywords: BTreeSet::new(),
            tempo: 0.0,
            key_root: -1,
            scale: Scale::Any,
        }
    }
}

/// Lower-case whole words of a path (folders and name; the extension dropped), split at anything but
/// letters / digits, and at lower→upper and letter→digit boundaries ("DarkPad90" -> dark pad 90).
pub fn words(path: &str) -> Vec<String> {
    let mut p = path.to_string();
    let slash = p.rfind(['/', '\\']);
    if let Some(dot) = p.rfind('.') {
        if slash.is_none_or(|s| dot > s) && dot + 6 >= p.len() {
            p.truncate(dot);
        }
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in p.chars() {
        if !c.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                out.push(lower(&cur));
                cur.clear();
            }
            continue;
        }
        if let Some(prev) = cur.chars().last() {
            let lower_to_upper = prev.is_ascii_lowercase() && c.is_ascii_uppercase();
            let letter_to_digit = prev.is_ascii_alphabetic() && c.is_ascii_digit();
            if lower_to_upper || letter_to_digit {
                out.push(lower(&cur));
                cur.clear();
            }
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        out.push(lower(&cur));
    }
    out
}

fn word_index() -> &'static BTreeMap<String, Vec<&'static Keyword>> {
    static INDEX: OnceLock<BTreeMap<String, Vec<&'static Keyword>>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut m: BTreeMap<String, Vec<&'static Keyword>> = BTreeMap::new();
        for k in vocabulary() {
            for w in k.words {
                m.entry((*w).to_string()).or_default().push(k);
            }
        }
        m
    })
}

/// The keywords the words give (a word, or two words in a row, as written, joined or with a plural
/// "s"), and the keywords those imply.
pub fn keywords_of_words(w: &[String]) -> BTreeSet<String> {
    let index = word_index();
    let mut out: BTreeSet<String> = BTreeSet::new();
    let give = |word: &str, out: &mut BTreeSet<String>| {
        if let Some(ks) = index.get(word) {
            for k in ks {
                out.insert(k.id.to_string());
            }
        }
    };
    // "bass drum" is a kick, not a bass: the pair is read first and its words are used up
    let mut used = vec![false; w.len()];
    for i in 0..w.len().saturating_sub(1) {
        let before = out.len();
        give(&format!("{} {}", w[i], w[i + 1]), &mut out);
        give(&format!("{}{}", w[i], w[i + 1]), &mut out);
        if out.len() != before {
            used[i] = true;
            used[i + 1] = true;
        }
    }
    for (i, word) in w.iter().enumerate() {
        if used[i] {
            continue;
        }
        give(word, &mut out);
        if word.len() > 3 && word.ends_with('s') {
            give(&word[..word.len() - 1], &mut out);
        }
    }
    let implied: Vec<&'static str> = out
        .iter()
        .flat_map(|id| find(id).map_or(&[][..], |k| k.also))
        .copied()
        .collect();
    for a in implied {
        out.insert(a.to_string());
    }
    out
}

// --- the name parsers (the `keyfollow` / `previewtempo` slices this module needs) ----------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopKey {
    pub root: i32,
    pub minor: bool,
}

fn note_of(token: &str) -> Option<(i32, &str)> {
    const NATURAL: [i32; 7] = [9, 11, 0, 2, 4, 5, 7]; // A B C D E F G
    let letter = token.chars().next()?.to_ascii_uppercase();
    if !('A'..='G').contains(&letter) {
        return None;
    }
    let mut pc = NATURAL[(letter as u8 - b'A') as usize];
    let mut i = 1;
    let tail = lower(&token[i..]);
    if tail.starts_with("sharp") {
        pc += 1;
        i += 5;
    } else if tail.starts_with("flat") {
        pc -= 1;
        i += 4;
    } else if token[i..].starts_with('#') {
        pc += 1;
        i += 1;
    } else if token[i..].starts_with('b') && (token.len() == 2 || lower(&token[i + 1..]).starts_with('m')) {
        pc -= 1;
        i += 1; // "Bb", "Ebm", "Abmaj" (a 'b' then nothing or a mode word)
    }
    Some((pc.rem_euclid(12), &token[i..]))
}

fn mode_word(word: &str) -> Option<bool> {
    if word == "M" {
        return Some(false);
    }
    match lower(word).as_str() {
        "m" | "min" | "minor" => Some(true),
        "maj" | "major" => Some(false),
        _ => None,
    }
}

fn is_tempo_token(t: &str) -> bool {
    // "120", "120bpm", "98BPM"
    let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits < 2 || digits > 3 || (digits < t.len() && lower(&t[digits..]) != "bpm") {
        return false;
    }
    (60..=200).contains(&t[..digits].parse::<i32>().unwrap_or(0))
}

/// The key written in a file's name (`keyfollow::keyInName`): a note with a mode word, or a bare
/// upper-case note when the name also holds a tempo ("Keys_120_C").
pub fn key_in_name(file_name: &str) -> Option<LoopKey> {
    let mut name = file_name;
    if let Some(dot) = name.rfind('.') {
        if dot > 0 && name.len() - dot <= 5 {
            name = &name[..dot];
        }
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '#' {
            cur.push(c);
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    // "120Am" / "Am120": a tempo glued to the key is split off
    let mut split = Vec::new();
    for t in tokens {
        let d = t.bytes().take_while(|b| b.is_ascii_digit()).count();
        if d > 0 && d < t.len() && t.as_bytes()[d].is_ascii_alphabetic() && lower(&t[d..]) != "bpm" {
            split.push(t[..d].to_string());
            split.push(t[d..].to_string());
            continue;
        }
        let e = t.len() - t.bytes().rev().take_while(|b| b.is_ascii_digit()).count();
        if e > 0 && e < t.len() && t.len() - e >= 2 {
            split.push(t[..e].to_string());
            split.push(t[e..].to_string());
            continue;
        }
        split.push(t);
    }
    let tokens = split;
    let tempo = tokens.iter().any(|t| is_tempo_token(t));

    let mut bare = None;
    for i in 0..tokens.len() {
        let Some((pc, rest)) = note_of(&tokens[i]) else { continue };
        let upper = tokens[i].chars().next().is_some_and(|c| c.is_ascii_uppercase());
        if !rest.is_empty() {
            if let Some(minor) = mode_word(rest) {
                // "am" alone is a word; "amin" / "aminor" are keys
                if !upper && lower(rest) == "m" {
                    continue;
                }
                return Some(LoopKey { root: pc, minor });
            }
            continue;
        }
        // a note alone: the next token may be its mode ("A minor")
        if i + 1 < tokens.len() {
            if let Some(minor) = mode_word(&tokens[i + 1]) {
                if upper || tokens[i + 1].len() > 1 {
                    return Some(LoopKey { root: pc, minor });
                }
            }
        }
        if upper && tempo && bare.is_none() && tokens[i].len() <= 2 {
            bare = Some(LoopKey { root: pc, minor: false });
        }
    }
    bare
}

/// "… 98 bpm …" (autowarp's `bpmInName`), "bpm98" / "BPM_98", or 0. (`previewtempo::explicitNameTempo`;
/// 40…300.)
pub fn explicit_name_tempo(name: &str) -> f64 {
    // the number right before "bpm" (a space, '_' or '-' allowed between)
    let s = lower(name);
    let mut at = s.find("bpm");
    while let Some(pos) = at {
        let bytes = s.as_bytes();
        let mut end = pos;
        while end > 0 && matches!(bytes[end - 1], b' ' | b'_' | b'-') {
            end -= 1;
        }
        let mut begin = end;
        while begin > 0 && (bytes[begin - 1].is_ascii_digit() || bytes[begin - 1] == b'.') {
            begin -= 1;
        }
        if begin != end {
            if let Ok(bpm) = s[begin..end].parse::<f64>() {
                if (40.0..=300.0).contains(&bpm) {
                    return bpm;
                }
            }
        }
        at = s[pos + 3..].find("bpm").map(|p| p + pos + 3);
    }
    // the number right after "bpm"
    let mut at = s.find("bpm");
    while let Some(pos) = at {
        let mut begin = pos + 3;
        while begin < s.len() && matches!(s.as_bytes()[begin], b' ' | b'_' | b'-') {
            begin += 1;
        }
        let end = begin + s[begin..].bytes().take_while(|b| b.is_ascii_digit() || *b == b'.').count();
        if end > begin {
            if let Ok(bpm) = s[begin..end].parse::<f64>() {
                if (40.0..=300.0).contains(&bpm) {
                    return bpm;
                }
            }
        }
        at = s[pos + 3..].find("bpm").map(|p| p + pos + 3);
    }
    0.0
}

/// A whole number from 60 to 200 standing alone between separators. (`previewtempo::bareNameTempo`)
pub fn bare_name_tempo(stem: &str) -> f64 {
    let bytes = stem.as_bytes();
    let mut i = 0;
    while i < stem.len() {
        if !bytes[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let mut end = i;
        let mut digits = true;
        while end < stem.len() && bytes[end].is_ascii_alphanumeric() {
            digits = bytes[end].is_ascii_digit() && digits;
            end += 1;
        }
        if digits && (2..=3).contains(&(end - i)) {
            if let Ok(bpm) = stem[i..end].parse::<i32>() {
                if (60..=200).contains(&bpm) {
                    return bpm as f64;
                }
            }
        }
        i = end;
    }
    0.0
}

fn has_major_word(w: &[String]) -> bool {
    w.iter().any(|t| {
        t == "maj"
            || t == "major"
            || ((4..=7).contains(&t.len())
                && (t.ends_with("maj") || t.ends_with("major"))
                && t.as_bytes()[0].is_ascii_lowercase()
                && ('a'..='g').contains(&(t.as_bytes()[0] as char)))
    })
}

/// Everything the browser shows and filters for `path`: the words of `words_of` (the path below the
/// place it was found in; "" = the whole path), plus `tags` (a tag that names a keyword gives it)
/// and `factory` (keyword ids handed in for LYNX's own content).
pub fn describe(path: &str, words_of: &str, tags: &[String], factory: &[String]) -> LoopInfo {
    let slash = path.rfind(['/', '\\']);
    let file_name = slash.map_or(path, |s| &path[s + 1..]);
    let mut info = LoopInfo {
        path: path.to_string(),
        name: file_name.to_string(),
        loop_type: type_of(file_name),
        ..LoopInfo::default()
    };
    if let Some(dot) = info.name.rfind('.') {
        if dot > 0 {
            info.name.truncate(dot);
        }
    }
    let w = words(if words_of.is_empty() { path } else { words_of });
    info.keywords = keywords_of_words(&w);
    for t in tags.iter().chain(factory.iter()) {
        if let Some(k) = find(t) {
            info.keywords.insert(k.id.to_string());
            for a in k.also {
                info.keywords.insert(a.to_string());
            }
        }
    }
    // tempo: "120 bpm" / "bpm120" in the name, or a bare 60…200 in a name that also says it is a loop
    // or gives a key
    let name_words = words(file_name);
    info.tempo = explicit_name_tempo(&info.name);
    let key = key_in_name(file_name);
    if info.tempo <= 0.0
        && (key.is_some() || info.keywords.contains("loop") || info.keywords.contains("beats"))
    {
        info.tempo = bare_name_tempo(&info.name);
    }
    // the scale: the name's key (minor, major, or a root alone = good for both); none for drums
    if let Some(key) = key {
        info.key_root = key.root;
        info.scale = if key.minor {
            Scale::Minor
        } else if has_major_word(&name_words) {
            Scale::Major
        } else {
            Scale::Both
        };
    } else {
        const ATONAL: [&str; 15] = [
            "all drums", "kits", "beats", "percussion", "shaker", "conga", "sound effects", "impacts",
            "risers", "kick", "snare", "hi-hat", "clap", "cymbal", "toms",
        ];
        let tonal_too = info.keywords.iter().any(|k| {
            find(k).is_some_and(|kw| kw.category == Category::Instrument)
                && !ATONAL.contains(&k.as_str())
                && k != "808"
        });
        if !tonal_too && info.keywords.iter().any(|k| ATONAL.contains(&k.as_str())) {
            info.scale = Scale::Neither;
        }
    }
    info
}

/// Factory keywords: LYNX's own content tagged by keyword (none by default). Called from the
/// Browser's search worker thread, so the source must be thread-safe.
pub type FactorySource = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

fn factory_source() -> &'static Mutex<Option<FactorySource>> {
    static SOURCE: OnceLock<Mutex<Option<FactorySource>>> = OnceLock::new();
    SOURCE.get_or_init(|| Mutex::new(None))
}

pub fn set_factory_source(source: Option<FactorySource>) {
    *factory_source().lock().unwrap() = source;
}

pub fn factory_keywords(path: &str) -> Vec<String> {
    let guard = factory_source().lock().unwrap();
    match &*guard {
        Some(source) => source(path),
        None => Vec::new(),
    }
}

/// The filter of the Loop Browser.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    /// Picked keyword ids: a loop must carry all of them.
    pub keywords: Vec<String>,
    pub scale: Scale,
    /// The Loop Types ticks.
    pub types: i32,
    pub favourites_only: bool,
    /// > 0: only loops whose tempo is known and within [min, max].
    pub tempo_min: f64,
    pub tempo_max: f64,
    /// 0…11: only loops whose root is within 2 semitones of it.
    pub near_key: i32,
    /// The search box (the Browser's own query language on the name).
    pub text: String,
}

impl Default for Filter {
    fn default() -> Filter {
        Filter {
            keywords: Vec::new(),
            scale: Scale::Any,
            types: ALL_TYPES,
            favourites_only: false,
            tempo_min: 0.0,
            tempo_max: 0.0,
            near_key: -1,
            text: String::new(),
        }
    }
}

impl Filter {
    pub fn active(&self) -> bool {
        !self.keywords.is_empty()
            || self.scale != Scale::Any
            || self.types != ALL_TYPES
            || self.favourites_only
            || self.tempo_min > 0.0
            || self.tempo_max > 0.0
            || self.near_key >= 0
            || !self.text.is_empty()
    }
}

/// Whether `loop_info` passes `filter` (`favourite`: the loop is in the user's favourites).
pub fn matches(loop_info: &LoopInfo, f: &Filter, favourite: bool) -> bool {
    if loop_info.loop_type & f.types == 0 {
        return false;
    }
    if f.favourites_only && !favourite {
        return false;
    }
    if !f.keywords.iter().all(|k| loop_info.keywords.contains(k)) {
        return false;
    }
    if f.scale != Scale::Any && loop_info.scale != f.scale {
        return false;
    }
    if f.tempo_min > 0.0 || f.tempo_max > 0.0 {
        if !(loop_info.tempo > 0.0) {
            return false;
        }
        if f.tempo_min > 0.0 && loop_info.tempo < f.tempo_min - 1.0e-9 {
            return false;
        }
        if f.tempo_max > 0.0 && loop_info.tempo > f.tempo_max + 1.0e-9 {
            return false;
        }
    }
    if f.near_key >= 0 && loop_info.key_root >= 0 && root_distance(loop_info.key_root, f.near_key) > 2 {
        return false;
    }
    if !f.text.is_empty() && !lynx_platform::search_query::matches(&f.text, &loop_info.name) {
        return false;
    }
    true
}

/// For each keyword, how many of `loops` would still pass `filter` with that keyword picked too (a
/// picked keyword: how many pass now). A keyword with 0 is drawn dimmed.
pub fn keyword_counts(
    loops: &[LoopInfo],
    filter: &Filter,
    favourite: impl Fn(usize) -> bool,
) -> BTreeMap<String, i32> {
    let mut counts: BTreeMap<String, i32> = vocabulary().iter().map(|k| (k.id.to_string(), 0)).collect();
    let mut rest = filter.clone();
    rest.keywords.clear();
    for (i, loop_info) in loops.iter().enumerate() {
        if !matches(loop_info, &rest, favourite(i)) {
            continue;
        }
        if !filter.keywords.iter().all(|k| loop_info.keywords.contains(k)) {
            continue;
        }
        for k in &loop_info.keywords {
            if let Some(n) = counts.get_mut(k) {
                *n += 1;
            }
        }
    }
    counts
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TempoRange {
    pub label: &'static str,
    pub min: f64,
    pub max: f64,
}

/// The tempo choices of the Tempo menu (min < 0: near the project tempo, ±6 %).
pub fn tempo_ranges() -> &'static [TempoRange] {
    &[
        TempoRange { label: "Any", min: 0.0, max: 0.0 },
        TempoRange { label: "Near the project tempo", min: -1.0, max: -1.0 },
        TempoRange { label: "Up to 90", min: 1.0, max: 90.0 },
        TempoRange { label: "90 - 110", min: 90.0, max: 110.0 },
        TempoRange { label: "110 - 130", min: 110.0, max: 130.0 },
        TempoRange { label: "130 - 150", min: 130.0, max: 150.0 },
        TempoRange { label: "150 and up", min: 150.0, max: 999.0 },
    ]
}

/// The [min, max] of tempo choice `index` for a project at `bpm` (0, 0 for Any).
pub fn tempo_bounds(index: i32, bpm: f64) -> (f64, f64) {
    let ranges = tempo_ranges();
    if index <= 0 || index as usize >= ranges.len() {
        return (0.0, 0.0);
    }
    let r = ranges[index as usize];
    if r.min < 0.0 {
        let b = if bpm > 0.0 { bpm } else { 120.0 };
        (b * 0.94, b * 1.06)
    } else {
        (r.min, r.max)
    }
}

/// Semitones between two roots (0…6).
pub fn root_distance(a: i32, b: i32) -> i32 {
    let d = (a - b).rem_euclid(12);
    d.min(12 - d)
}

/// The Tempo column: "120", "128.5" or "" without a tempo.
pub fn tempo_text(loop_info: &LoopInfo) -> String {
    if !(loop_info.tempo > 0.0) {
        return String::new();
    }
    if (loop_info.tempo - loop_info.tempo.round()).abs() < 0.005 {
        format!("{}", loop_info.tempo.round() as i32)
    } else {
        format!("{:.1}", loop_info.tempo)
    }
}

/// The Key column: "C", "Am", "C#" or "" without a key.
pub fn key_text(loop_info: &LoopInfo) -> String {
    if loop_info.key_root < 0 {
        return String::new();
    }
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let mut text = NAMES[loop_info.key_root.rem_euclid(12) as usize].to_string();
    if loop_info.scale == Scale::Minor {
        text.push('m');
    }
    text
}

/// A loop's length in whole bars of `beats_per_bar` beats at its own tempo (0: unknown, or under
/// half a bar).
pub fn loop_bars(seconds: f64, tempo: f64, beats_per_bar: i32) -> i32 {
    if !(seconds > 0.0) || !(tempo > 0.0) || beats_per_bar <= 0 {
        return 0;
    }
    let bars = seconds * tempo / 60.0 / beats_per_bar as f64;
    if bars < 0.5 { 0 } else { bars.round() as i32 }
}

/// The keyword-button layout the user changed: per category, the keyword ids in grid order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub order: [Vec<String>; CATEGORY_COUNT],
}

const CATEGORY_NAMES: [&str; CATEGORY_COUNT] = ["instrument", "genre", "descriptor"];

impl Layout {
    /// The default is the vocabulary's order.
    pub fn defaults() -> Layout {
        let mut layout = Layout { order: [Vec::new(), Vec::new(), Vec::new()] };
        for k in vocabulary() {
            layout.order[k.category as usize].push(k.id.to_string());
        }
        layout
    }

    /// Swap the buttons at grid places `a` and `b` of `c`.
    pub fn swap(&mut self, c: Category, a: i32, b: i32) -> bool {
        let o = &mut self.order[c as usize];
        if a == b || a < 0 || b < 0 || a as usize >= o.len() || b as usize >= o.len() {
            return false;
        }
        o.swap(a as usize, b as usize);
        true
    }

    /// Put keyword `id` on grid place `at` of `c` (the keyword it replaces goes where `id` was,
    /// when `id` is shown).
    pub fn place(&mut self, c: Category, at: i32, id: &str) -> bool {
        let Some(k) = find(id) else { return false };
        let o = &mut self.order[c as usize];
        if at < 0 || at as usize >= o.len() || o[at as usize] == k.id {
            return false;
        }
        match o.iter().position(|x| x == k.id) {
            Some(pos) => o.swap(pos, at as usize),
            None => o[at as usize] = k.id.to_string(),
        }
        true
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for c in 0..CATEGORY_COUNT {
            out.push_str(CATEGORY_NAMES[c]);
            out.push('=');
            out.push_str(&self.order[c].join(","));
            out.push('\n');
        }
        out
    }

    /// Reads `to_text`'s form: unknown ids dropped, missing ones appended (defaults on error).
    pub fn from_text(text: &str) -> Layout {
        let base = Layout::defaults();
        let mut layout = base.clone();
        for line in text.lines() {
            let Some((name, rest)) = line.split_once('=') else { continue };
            let Some(c) = CATEGORY_NAMES.iter().position(|n| *n == name) else { continue };
            let mut ids: Vec<String> = Vec::new();
            for id in rest.split(',') {
                if let Some(k) = find(id) {
                    if !ids.iter().any(|x| x == k.id) {
                        ids.push(k.id.to_string());
                    }
                }
            }
            let wanted = &base.order[c];
            for d in wanted {
                if ids.len() < wanted.len() && !ids.iter().any(|x| x == d) {
                    ids.push(d.clone());
                }
            }
            ids.truncate(wanted.len());
            layout.order[c] = ids;
        }
        layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kw(info: &LoopInfo, id: &str) -> bool {
        info.keywords.contains(id)
    }

    // tests/LoopBrowser190kfTests.inc
    #[test]
    fn loops190kf_words_split_folders_names_camel_and_digits() {
        assert_eq!(words("/lib/Drum Loops/DarkPad90_Am.wav"), ["lib", "drum", "loops", "dark", "pad", "90", "am"]);
        assert_eq!(words("C:\\Packs\\808s\\Hi-Hat 01.WAV"), ["c", "packs", "808s", "hi", "hat", "01"]);
        assert!(words("").is_empty());
    }

    #[test]
    fn loops190kf_keywords_from_names_folders_and_implied() {
        let k = describe("/s/Drums/Kicks/Kick Hard 01.wav", "Drums/Kicks/Kick Hard 01.wav", &[], &[]);
        assert!(kw(&k, "kick") && kw(&k, "all drums") && kw(&k, "intense"));
        assert_eq!((k.loop_type, k.scale), (AUDIO, Scale::Neither));
        let k = describe("/s/Bass Drum 2.wav", "Bass Drum 2.wav", &[], &[]);
        assert!(kw(&k, "kick") && !kw(&k, "bass"));
        for n in ["Hi-Hat open.wav", "HiHat.wav", "closed hat 3.wav"] {
            assert!(kw(&describe(&format!("/s/{n}"), n, &[], &[]), "hi-hat"), "{n}");
        }
        let k = describe("/s/SynthBass Reese 140bpm Fm.wav", "SynthBass Reese 140bpm Fm.wav", &[], &[]);
        assert!(kw(&k, "synth bass") && kw(&k, "bass"));
        assert_eq!((k.tempo, k.key_root, k.scale), (140.0, 5, Scale::Minor));
        let k = describe("/home/rock/Music/Pads/Warm Pad.wav", "Pads/Warm Pad.wav", &[], &[]);
        assert!(!kw(&k, "rock") && kw(&k, "pads") && kw(&k, "synths"));
    }

    #[test]
    fn loops190kf_tags_and_factory_keywords() {
        let k = describe("/s/take 7.wav", "take 7.wav", &["Dark".into(), "my best".into(), "ELEC PIANO".into()], &["lo-fi".into()]);
        assert!(kw(&k, "dark") && kw(&k, "elec piano") && kw(&k, "lo-fi"));
        assert_eq!(k.keywords.len(), 3);
        let k = describe("/f/a.mid", "a.mid", &[], &["kick".into()]);
        assert!(kw(&k, "all drums"));
        assert_eq!(k.loop_type, MIDI);
        assert!(find("Hi-Hat").is_some() && find("nonsense").is_none());
    }

    #[test]
    fn loops190kf_loop_types_by_extension() {
        assert_eq!(type_of("a.wav"), AUDIO);
        assert_eq!(type_of("a.AIFF"), AUDIO);
        assert_eq!(type_of("a.flac"), AUDIO);
        assert_eq!(type_of("a.mid"), MIDI);
        assert_eq!(type_of("a.fsc"), PATTERN);
        assert_eq!(type_of("a.fst"), 0);
        assert_eq!(type_of("noext"), 0);
    }

    #[test]
    fn loops190kf_scale_from_the_name() {
        assert_eq!(describe("/s/Keys 120 Am.wav", "", &[], &[]).scale, Scale::Minor);
        assert_eq!(describe("/s/Keys 120 Cmaj.wav", "", &[], &[]).scale, Scale::Major);
        assert_eq!(describe("/s/Keys F# major.wav", "", &[], &[]).scale, Scale::Major);
        let g = describe("/s/Bass_120_G.wav", "", &[], &[]);
        assert_eq!((g.scale, g.key_root, key_text(&g)), (Scale::Both, 7, "G".into()));
        assert_eq!(key_text(&describe("/s/Keys 120 Am.wav", "", &[], &[])), "Am");
        assert_eq!(describe("/s/Piano Ballad.wav", "", &[], &[]).scale, Scale::Any);
    }

    #[test]
    fn loops190kf_tempo_from_the_name() {
        assert_eq!(describe("/s/Beat 98 bpm.wav", "", &[], &[]).tempo, 98.0);
        assert_eq!(describe("/s/Drum Loop_128.wav", "", &[], &[]).tempo, 128.0);
        assert_eq!(describe("/s/Snare 100.wav", "", &[], &[]).tempo, 0.0);
        assert_eq!(tempo_text(&describe("/s/Beat 98 bpm.wav", "", &[], &[])), "98");
        assert!(tempo_text(&describe("/s/Snare 100.wav", "", &[], &[])).is_empty());
    }

    #[test]
    fn loops190kf_keyword_buttons_narrow_to_all_picked() {
        let loops: Vec<LoopInfo> = [
            ("/s/Dark Piano 90 Am.wav", "Dark Piano 90 Am.wav"),
            ("/s/Piano Happy 120 C maj.wav", "Piano Happy 120 C maj.wav"),
            ("/s/Dark Pad Loop 70 Dm.wav", "Dark Pad Loop 70 Dm.wav"),
            ("/s/Kick 1.wav", "Kick 1.wav"),
            ("/s/Trap Beat 140 bpm.wav", "Trap Beat 140 bpm.wav"),
            ("/s/Lead Arp.mid", "Lead Arp.mid"),
        ]
        .iter()
        .map(|(p, w)| describe(p, w, &[], &[]))
        .collect();
        let count = |f: &Filter, fav: &[bool]| {
            loops.iter().enumerate().filter(|(i, l)| matches(l, f, fav.get(*i).copied().unwrap_or(false))).count()
        };
        let mut f = Filter::default();
        assert!(!f.active());
        assert_eq!(count(&f, &[]), 6);
        f.keywords = vec!["piano".into()];
        assert_eq!(count(&f, &[]), 2);
        f.keywords = vec!["piano".into(), "dark".into()];
        assert_eq!(count(&f, &[]), 1);
        f.keywords = vec!["dark".into()];
        assert_eq!(count(&f, &[]), 2);
        let counts = keyword_counts(&loops, &f, |_| false);
        assert_eq!((counts["piano"], counts["kick"], counts["dark"]), (1, 0, 2));
        let mut f = Filter::default();
        f.scale = Scale::Minor;
        assert_eq!(count(&f, &[]), 2);
        f.scale = Scale::Major;
        assert_eq!(count(&f, &[]), 1);
        f.scale = Scale::Neither;
        assert_eq!(count(&f, &[]), 2);
        let mut f = Filter::default();
        f.types = MIDI;
        assert_eq!(count(&f, &[]), 1);
        f.types = AUDIO | PATTERN;
        assert_eq!(count(&f, &[]), 5);
        let mut f = Filter::default();
        f.favourites_only = true;
        assert_eq!(count(&f, &[false, true, false, false, true]), 2);
        let mut f = Filter::default();
        f.text = "dark NOT pad".into();
        assert_eq!(count(&f, &[]), 1);
    }

    #[test]
    fn loops190kf_tempo_and_near_key_filters() {
        let loops: Vec<LoopInfo> =
            ["/s/A 90 bpm Am.wav", "/s/B 120 bpm Em.wav", "/s/C 128 bpm.wav", "/s/Kick.wav"]
                .iter()
                .map(|p| describe(p, "", &[], &[]))
                .collect();
        let (lo, hi) = tempo_bounds(1, 125.0);
        let mut f = Filter { tempo_min: lo, tempo_max: hi, ..Filter::default() };
        assert!(matches(&loops[1], &f, false) && matches(&loops[2], &f, false));
        assert!(!matches(&loops[0], &f, false) && !matches(&loops[3], &f, false));
        assert_eq!(tempo_bounds(0, 120.0), (0.0, 0.0));
        assert_eq!(tempo_bounds(3, 120.0), (90.0, 110.0));
        f = Filter { near_key: 7, ..Filter::default() };
        assert!(matches(&loops[0], &f, false));
        assert!(!matches(&loops[1], &f, false));
        assert!(matches(&loops[3], &f, false));
        assert_eq!((root_distance(11, 1), root_distance(0, 6)), (2, 6));
    }

    #[test]
    fn loops190kf_vocabulary_grid_and_layout() {
        let mut ids = BTreeSet::new();
        for k in vocabulary() {
            assert!(ids.insert(k.id), "duplicate id {}", k.id);
        }
        let inst = of_category(Category::Instrument);
        assert_eq!(inst.len(), 48);
        assert_eq!((inst[0].id, inst[1].id, inst[2].id, inst[3].id), ("all drums", "piano", "guitars", "brass"));
        assert_eq!(of_category(Category::Genre).len(), 20);
        assert_eq!(of_category(Category::Descriptor).len(), 20);
        for k in vocabulary() {
            for a in k.also {
                assert!(find(a).is_some(), "{a} implied by {}", k.id);
            }
        }
        let mut l = Layout::defaults();
        assert!(l.swap(Category::Instrument, 0, 1));
        assert_eq!(l.order[0][0], "piano");
        assert!(l.place(Category::Genre, 0, "jazz"));
        assert_eq!(l.order[1][0], "jazz");
        assert!(!l.swap(Category::Genre, 0, 99));
        assert_eq!(Layout::from_text(&l.to_text()), l);
        let parsed = Layout::from_text("instrument=nonsense,piano\n");
        assert_eq!((parsed.order[0].len(), parsed.order[0][0].as_str()), (48, "piano"));
        assert_eq!(Layout::from_text(""), Layout::defaults());
    }

    #[test]
    fn loops190kf_factory_source_hook() {
        assert!(factory_keywords("/x/a.wav").is_empty());
        set_factory_source(Some(Arc::new(|path: &str| {
            if path == "/lynx/Starter Beat.wav" {
                vec!["hip hop".into(), "beats".into()]
            } else {
                Vec::new()
            }
        })));
        let k = describe(
            "/lynx/Starter Beat.wav",
            "Starter Beat.wav",
            &[],
            &factory_keywords("/lynx/Starter Beat.wav"),
        );
        assert!(kw(&k, "hip hop") && kw(&k, "all drums"));
        assert!(factory_keywords("/x/a.wav").is_empty());
        set_factory_source(None);
        assert!(factory_keywords("/lynx/Starter Beat.wav").is_empty());
    }

    #[test]
    fn loop_bars_and_texts() {
        assert_eq!(loop_bars(2.0, 120.0, 4), 1);
        assert_eq!(loop_bars(8.0, 120.0, 4), 4);
        assert_eq!(loop_bars(0.1, 120.0, 4), 0);
        assert_eq!(loop_bars(2.0, 0.0, 4), 0);
        let mut info = LoopInfo { tempo: 128.5, ..LoopInfo::default() };
        assert_eq!(tempo_text(&info), "128.5");
        info.tempo = 120.0;
        assert_eq!(tempo_text(&info), "120");
        info.key_root = 1;
        assert_eq!(key_text(&info), "C#");
    }
}
