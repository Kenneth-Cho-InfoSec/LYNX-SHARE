//! The SoundFont preset search index. Port of `core/SoundFontIndex.{h,cpp}` (and the pure
//! `category` / `categories` of `core/SoundFont.cpp`): every preset of the .sf2 / .sf3 files under the
//! user's folders, indexed on a background thread and kept in a cache file between sessions.
//!
//! Search is the Browser's query language (`lynx_platform::search_query`) over each preset's name, its
//! font's name and file name and its category, ranked: whole-word name matches first, then name
//! prefixes, then the rest; ties by font and bank:program.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

use lynx_formats_d::cachecheck::{seal_text, unseal_text, Verdict};
use lynx_platform::search_query;

use crate::soundfont_program::{scan_font, PresetInfo};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedFont {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub time: i64,
    pub presets: Vec<PresetInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub path: String,
    pub font_name: String,
    pub preset_name: String,
    pub category: String,
    pub bank: i32,
    pub program: i32,
    pub score: i32,
}

fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

fn is_font_file(p: &Path) -> bool {
    matches!(p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(), Some("sf2") | Some("sf3"))
}

fn stamp(path: &str) -> Option<(u64, i64)> {
    let m = std::fs::metadata(path).ok()?;
    let time = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as i64;
    Some((m.len(), time))
}

/// Whole-word / prefix / substring rank of a word in a text (both lower case); 0 = absent.
fn word_rank(text: &str, word: &str) -> i32 {
    if word.is_empty() {
        return 0;
    }
    let tb = text.as_bytes();
    let mut best = 0;
    let mut from = 0usize;
    while let Some(rel) = text[from..].find(word) {
        let at = from + rel;
        let start_ok = at == 0 || !tb[at - 1].is_ascii_alphanumeric();
        let end = at + word.len();
        let end_ok = end >= tb.len() || !tb[end].is_ascii_alphanumeric();
        best = best.max(if start_ok && end_ok { 3 } else if start_ok { 2 } else { 1 });
        from = at + 1;
    }
    best
}

pub const CATEGORIES: [&str; 17] = [
    "Piano", "Chromatic percussion", "Organ", "Guitar", "Bass", "Strings", "Ensemble", "Brass", "Reed",
    "Pipe", "Synth lead", "Synth pad", "Synth effects", "Ethnic", "Percussive", "Sound effects", "Drums",
];

pub fn categories() -> &'static [&'static str] {
    &CATEGORIES
}

/// The General MIDI family of a preset, refined by words in the name (bank 128 = drum kits).
pub fn category(bank: i32, program: i32, name: &str) -> &'static str {
    let c = &CATEGORIES;
    let n = lower(name);
    if bank == 128
        || ["drum", "kit", "808", "909", "kick", "snare", "hihat", "hi-hat", "perc"].iter().any(|w| n.contains(w))
    {
        return c[16];
    }
    const WORDS: [(&str, usize); 41] = [
        ("piano", 0), ("rhodes", 0), ("e.p", 0), ("epiano", 0), ("clav", 0), ("harpsi", 0),
        ("bell", 1), ("vibra", 1), ("marimba", 1), ("xylo", 1), ("celesta", 1), ("glock", 1),
        ("organ", 2), ("guitar", 3), ("gtr", 3), ("bass", 4), ("violin", 5), ("cello", 5),
        ("viola", 5), ("harp", 5), ("string", 6), ("choir", 6), ("voice", 6), ("vox", 6),
        ("trumpet", 7), ("trombone", 7), ("horn", 7), ("brass", 7), ("tuba", 7), ("sax", 8),
        ("oboe", 8), ("clarinet", 8), ("bassoon", 8), ("flute", 9), ("piccolo", 9),
        ("lead", 10), ("pad", 11), ("fx", 12), ("sitar", 13), ("koto", 13), ("banjo", 13),
    ];
    for (w, cat) in WORDS {
        if n.contains(w) {
            return c[cat];
        }
    }
    c[(program.clamp(0, 127) / 8) as usize]
}

/// The .sf2 / .sf3 files under a folder (recursive, sorted, at most `max`, depth at most 12).
/// `stop` is polled at every entry and ends the walk early; unreadable folders and names are passed over,
/// and the walk looks at no more than `max_entries` entries.
pub fn find_font_files(folder: &str, max: usize, stop: Option<&AtomicBool>, max_entries: usize) -> Vec<String> {
    let mut out = Vec::new();
    if folder.is_empty() || !Path::new(folder).is_dir() {
        return out;
    }
    let mut entries = 0usize;
    walk_fonts(Path::new(folder), 0, &mut out, max, stop, max_entries, &mut entries);
    out.sort();
    out
}

fn walk_fonts(dir: &Path, depth: usize, out: &mut Vec<String>, max: usize, stop: Option<&AtomicBool>, max_entries: usize, entries: &mut usize) {
    if max > 0 && out.len() >= max {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        if stop.is_some_and(|s| s.load(Ordering::Relaxed)) || (max_entries > 0 && {
            *entries += 1;
            *entries > max_entries
        }) {
            return;
        }
        if depth > 12 {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        let p = entry.path();
        if ft.is_dir() {
            walk_fonts(&p, depth + 1, out, max, stop, max_entries, entries);
            if out.len() >= max {
                return;
            }
        } else if ft.is_file() && is_font_file(&p) {
            if let Some(s) = p.to_str() {
                out.push(s.to_string());
            }
            if out.len() >= max {
                return;
            }
        }
    }
}

/// Ranks and filters presets for a query (empty query: everything, by font then bank:program).
pub fn search_fonts(fonts: &[IndexedFont], query: &str, max: usize) -> Vec<SearchHit> {
    let parsed = search_query::parse(query);
    let mut words = Vec::new();
    for w in lower(query).split_whitespace() {
        if w != "and" && w != "or" && !w.starts_with('-') && w != "not" {
            words.push(w.replace('"', ""));
        }
    }
    let mut hits = Vec::new();
    for f in fonts {
        let stem = Path::new(&f.path).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
        for p in &f.presets {
            let cat = category(p.bank, p.program, &p.name);
            let haystack = format!("{} | {} | {} | {}", p.name, f.name, stem, cat);
            if !query.is_empty() && !search_query::matches_query(&parsed, &haystack) {
                continue;
            }
            let font_name = if f.name.is_empty() { stem.clone() } else { f.name.clone() };
            let mut h = SearchHit {
                path: f.path.clone(), font_name: font_name.clone(), preset_name: p.name.clone(),
                category: cat.to_string(), bank: p.bank, program: p.program, score: 0,
            };
            let name = lower(&p.name);
            for w in &words {
                h.score += 10 * word_rank(&name, w)
                    + 2 * word_rank(&lower(cat), w)
                    + word_rank(&lower(&format!("{font_name} {stem}")), w);
            }
            hits.push(h);
        }
    }
    hits.sort_by(|a, b| {
        b.score.cmp(&a.score)
            .then_with(|| lower(&a.font_name).cmp(&lower(&b.font_name)))
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.bank.cmp(&b.bank))
            .then_with(|| a.program.cmp(&b.program))
    });
    hits.truncate(max);
    hits
}

fn scan_font_file(path: &str) -> (bool, String, Vec<PresetInfo>) {
    let Ok(bytes) = std::fs::read(path) else { return (false, String::new(), Vec::new()) };
    let (valid, presets) = scan_font(&bytes);
    if !valid {
        return (false, String::new(), Vec::new());
    }
    // The font's name is the INAM chunk; scan_font only needs the preset list, so read the name here.
    let name = font_name(&bytes);
    (true, name, presets)
}

fn font_name(bytes: &[u8]) -> String {
    let mut at = 12usize;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = at + 8;
        if body + len > bytes.len() {
            break;
        }
        if id == b"LIST" && len >= 4 && &bytes[body..body + 4] == b"INFO" {
            let mut p = body + 4;
            let end = body + len;
            while p + 8 <= end {
                let sid = &bytes[p..p + 4];
                let slen = u32::from_le_bytes(bytes[p + 4..p + 8].try_into().unwrap()) as usize;
                if sid == b"INAM" {
                    let s = &bytes[p + 8..(p + 8 + slen).min(bytes.len())];
                    let z = s.iter().position(|b| *b == 0).unwrap_or(s.len());
                    return String::from_utf8_lossy(&s[..z]).into_owned();
                }
                p += 8 + slen + (slen & 1);
            }
        }
        at = body + len + (len & 1);
    }
    String::new()
}

struct State {
    list: Vec<IndexedFont>,
    folder_list: Vec<String>,
    cache_file: String,
}

struct Inner {
    lock: Mutex<State>,
    running: AtomicBool,
    stopping: AtomicBool,
    again: AtomicBool,
    generation: AtomicI32,
}

impl Inner {
    fn new() -> Self {
        Self {
            lock: Mutex::new(State { list: Vec::new(), folder_list: Vec::new(), cache_file: String::new() }),
            running: AtomicBool::new(false), stopping: AtomicBool::new(false),
            again: AtomicBool::new(false), generation: AtomicI32::new(0),
        }
    }

    fn save(&self) {
        let (file, text) = {
            let s = self.lock.lock().unwrap();
            (s.cache_file.clone(), to_text(&s.list))
        };
        if file.is_empty() {
            return;
        }
        if let Some(parent) = Path::new(&file).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // The cache is sealed with CacheCheck (core/CacheCheck.h): the body plus its XXH3 line.
        if std::fs::write(format!("{file}.tmp"), seal_text(&text)).is_ok() {
            let _ = std::fs::rename(format!("{file}.tmp"), &file);
        }
    }

    fn scan(&self, folders: &[String], stop: Option<&AtomicBool>) {
        let known: BTreeMap<String, IndexedFont> = {
            let s = self.lock.lock().unwrap();
            s.list.iter().map(|f| (f.path.clone(), f.clone())).collect()
        };
        let mut next = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for folder in folders {
            for path in find_font_files(folder, 20000, stop, 2_000_000) {
                if stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
                    return;
                }
                if !seen.insert(path.clone()) {
                    continue;
                }
                let Some((size, time)) = stamp(&path) else { continue };
                if let Some(it) = known.get(&path) {
                    if it.size == size && it.time == time {
                        next.push(it.clone());
                        continue;
                    }
                }
                let (valid, name, presets) = scan_font_file(&path);
                if !valid {
                    continue;
                }
                let stem = Path::new(&path).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                next.push(IndexedFont {
                    path, name: if name.is_empty() { stem } else { name }, size, time, presets,
                });
            }
        }
        // fonts added one by one (loaded by the user) outside the folders stay
        for (path, f) in &known {
            if !seen.contains(path) {
                let under = folders.iter().any(|folder| !folder.is_empty() && path.starts_with(folder));
                if !under && stamp(path).is_some() {
                    next.push(f.clone());
                }
            }
        }
        {
            let mut s = self.lock.lock().unwrap();
            s.list = next;
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.save();
    }
}

fn run(inner: Arc<Inner>) {
    loop {
        loop {
            inner.again.store(false, Ordering::SeqCst);
            let folders = { inner.lock.lock().unwrap().folder_list.clone() };
            inner.scan(&folders, Some(&inner.stopping));
            if !inner.again.load(Ordering::SeqCst) || inner.stopping.load(Ordering::SeqCst) {
                break;
            }
        }
        inner.running.store(false, Ordering::SeqCst);
        if !inner.again.load(Ordering::SeqCst) || inner.stopping.load(Ordering::SeqCst)
            || inner.running.swap(true, Ordering::SeqCst)
        {
            break;
        }
    }
}

/// The shared index of the app (never destroyed: its thread may be scanning at exit).
pub struct PresetIndex {
    inner: Arc<Inner>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl PresetIndex {
    pub fn new() -> Self {
        Self { inner: Arc::new(Inner::new()), worker: Mutex::new(None) }
    }

    pub fn shared() -> &'static PresetIndex {
        static SHARED: OnceLock<PresetIndex> = OnceLock::new();
        SHARED.get_or_init(PresetIndex::new)
    }

    /// Where the index is kept between sessions ("" = memory only); read now.
    pub fn set_cache_file(&self, path: &str) {
        let body = std::fs::read_to_string(path).unwrap_or_default();
        // A cache that fails its check (changed byte, cut short, older format) is ignored and made again.
        let (verdict, content) = unseal_text(&body);
        let mut s = self.inner.lock.lock().unwrap();
        s.cache_file = path.to_string();
        if s.list.is_empty() && verdict == Verdict::Ok {
            s.list = from_text(content);
            self.inner.generation.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// The folders to index; starts a background refresh when they changed (or `force`).
    pub fn set_folders(&self, folders: &[String], force: bool) {
        {
            let mut s = self.inner.lock.lock().unwrap();
            if s.folder_list.as_slice() == folders && !force && self.inner.generation.load(Ordering::SeqCst) > 0 && !s.list.is_empty() {
                return;
            }
            s.folder_list = folders.to_vec();
        }
        if self.inner.running.swap(true, Ordering::SeqCst) {
            self.inner.again.store(true, Ordering::SeqCst);
            return;
        }
        let mut w = self.worker.lock().unwrap();
        if let Some(h) = w.take() {
            let _ = h.join();
        }
        let inner = self.inner.clone();
        *w = Some(std::thread::spawn(move || run(inner)));
    }

    /// A refresh now on this thread (tests).
    pub fn refresh_now(&self) {
        let folders = { self.inner.lock.lock().unwrap().folder_list.clone() };
        self.inner.scan(&folders, None);
    }

    /// Adds / updates one font right away (a font the user loaded).
    pub fn add_font(&self, path: &str) {
        let Some((size, time)) = stamp(path) else { return };
        let (valid, name, presets) = scan_font_file(path);
        if !valid {
            return;
        }
        let stem = Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("");
        {
            let mut s = self.inner.lock.lock().unwrap();
            s.list.retain(|x| x.path != path);
            s.list.push(IndexedFont {
                path: path.to_string(), name: if name.is_empty() { stem.to_string() } else { name }, size, time, presets,
            });
        }
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
        self.inner.save();
    }

    pub fn busy(&self) -> bool {
        self.inner.running.load(Ordering::SeqCst)
    }

    /// Increases each time the contents changed (the UI polls it).
    pub fn generation(&self) -> i32 {
        self.inner.generation.load(Ordering::SeqCst)
    }

    pub fn fonts(&self) -> Vec<IndexedFont> {
        self.inner.lock.lock().unwrap().list.clone()
    }

    pub fn search(&self, query: &str, max: usize) -> Vec<SearchHit> {
        let list = self.inner.lock.lock().unwrap().list.clone();
        search_fonts(&list, query, max)
    }

    pub fn preset_count(&self) -> usize {
        self.inner.lock.lock().unwrap().list.iter().map(|f| f.presets.len()).sum()
    }

    /// The cache's text form (one "F" line per font, "P" per preset).
    pub fn to_text(fonts: &[IndexedFont]) -> String {
        to_text(fonts)
    }

    pub fn from_text(text: &str) -> Vec<IndexedFont> {
        from_text(text)
    }
}

impl Default for PresetIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for PresetIndex {
    fn drop(&mut self) {
        self.inner.stopping.store(true, Ordering::SeqCst);
        if let Some(h) = self.worker.get_mut().unwrap().take() {
            let _ = h.join();
        }
    }
}

fn clean(mut s: String) -> String {
    s = s.replace(['\t', '\n', '\r'], " ");
    s
}

pub fn to_text(fonts: &[IndexedFont]) -> String {
    let mut out = String::from("LYNX-SF-INDEX\t1\n");
    for f in fonts {
        out.push_str(&format!("F\t{}\t{}\t{}\t{}\n", f.size, f.time, clean(f.path.clone()), clean(f.name.clone())));
        for p in &f.presets {
            out.push_str(&format!("P\t{}\t{}\t{}\n", p.bank, p.program, clean(p.name.clone())));
        }
    }
    out
}

pub fn from_text(text: &str) -> Vec<IndexedFont> {
    let mut out: Vec<IndexedFont> = Vec::new();
    let mut lines = text.lines();
    match lines.next() {
        Some(line) if line.starts_with("LYNX-SF-INDEX\t") => {}
        _ => return out,
    }
    for line in lines {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() >= 5 && f[0] == "F" {
            if let (Ok(size), Ok(time)) = (f[1].parse::<u64>(), f[2].parse::<i64>()) {
                out.push(IndexedFont { path: f[3].into(), name: f[4].into(), size, time, presets: Vec::new() });
            }
        } else if f.len() >= 4 && f[0] == "P" {
            if let (Some(last), Ok(bank), Ok(program)) = (
                out.last_mut(), f[1].parse::<i32>(), f[2].parse::<i32>(),
            ) {
                last.presets.push(PresetInfo { name: f[3].into(), bank, program });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font(path: &str, name: &str, presets: &[(&str, i32, i32)]) -> IndexedFont {
        IndexedFont {
            path: path.into(), name: name.into(), size: 1, time: 1,
            presets: presets.iter().map(|(n, b, p)| PresetInfo { name: (*n).into(), bank: *b, program: *p }).collect(),
        }
    }

    #[test]
    fn categories_follow_the_gm_family_and_drum_words() {
        assert_eq!(category(128, 0, "Standard"), "Drums");
        assert_eq!(category(0, 0, "Grand Piano"), "Piano");
        assert_eq!(category(0, 89, "Warm"), "Synth pad");
        assert_eq!(category(0, 38, "TR-808 Bass"), "Drums");
        assert_eq!(category(0, 33, "Fingered"), "Bass");
        assert_eq!(categories().len(), 17);
    }

    #[test]
    fn category_edges_and_word_order() {
        // bank 128 and drum words win over everything
        assert_eq!(category(128, 0, "Grand Piano"), "Drums");
        for name in ["Drum", "KIT", "Hi-Hat", "perc", "909", "Snare"] {
            assert_eq!(category(0, 0, name), "Drums", "{name}");
        }
        // the word list is checked in its own order, not the text's
        assert_eq!(category(0, 0, "Bass Bell"), "Chromatic percussion");
        assert_eq!(category(0, 0, "Bell Bass"), "Chromatic percussion");
        assert_eq!(category(0, 0, "Guitar Bass"), "Guitar");
        assert_eq!(category(0, 0, "EPiano"), "Piano");
        assert_eq!(category(0, 0, "e.p"), "Piano");
        // the GM family of the program, clamped
        assert_eq!(category(0, 0, ""), "Piano");
        assert_eq!(category(0, 40, ""), "Strings");
        assert_eq!(category(0, 127, ""), "Sound effects");
        assert_eq!(category(0, 200, ""), "Sound effects");
        assert_eq!(category(0, -1, ""), "Piano");
        assert!(CATEGORIES.contains(&category(0, 7, "")));
    }

    #[test]
    fn cache_text_edges() {
        assert_eq!(to_text(&[]), "LYNX-SF-INDEX\t1\n");
        assert!(from_text("LYNX-SF-INDEX\t1\n").is_empty());
        let text = "LYNX-SF-INDEX\t1\n\
            P\t0\t1\torphan\n\
            F\t10\t20\ta.sf2\tA\n\
            P\t0\t1\tOne\n\
            P\tx\t1\tbad\n\
            P\t0\t2\tTwo\textra\n\
            F\tbad\t20\tb\tB\n\
            F\t1\tbad\tc\tC\n\
            F\t1\t2\td\n\
            P\t0\t3\tAfter d\n";
        let back = from_text(text);
        assert_eq!(back.len(), 1);
        assert_eq!((back[0].path.as_str(), back[0].name.as_str(), back[0].size, back[0].time), ("a.sf2", "A", 10, 20));
        assert_eq!(
            back[0].presets.iter().map(|p| (p.name.as_str(), p.bank, p.program)).collect::<Vec<_>>(),
            vec![("One", 0, 1), ("Two", 0, 2), ("After d", 0, 3)]
        );
        // a newer version line is still accepted by the prefix check
        assert!(from_text("LYNX-SF-INDEX\t2\nF\t1\t1\tx\ty\n").len() == 1);
    }

    #[test]
    fn word_rank_and_search_order() {
        // whole word 3, start of a word 2, inside a word 1, absent 0 (the caller lowercases)
        assert_eq!(word_rank("kick drum", "kick"), 3);
        assert_eq!(word_rank("kick-kick", "kick"), 3);
        assert_eq!(word_rank("kickdrum", "kick"), 2);
        assert_eq!(word_rank("mkick", "kick"), 1);
        assert_eq!(word_rank("KICK", "kick"), 0);
        assert_eq!(word_rank("x", ""), 0);
        assert_eq!(word_rank("", "x"), 0);

        let one = font("a.sf2", "A", &[("Contrabass", 0, 0), ("Bassline", 0, 1), ("Bass", 0, 2), ("Sub Bass", 0, 3)]);
        let hits = search_fonts(&[one], "bass", 100);
        assert_eq!(hits.iter().map(|h| h.preset_name.as_str()).collect::<Vec<_>>(), vec!["Bass", "Sub Bass", "Bassline", "Contrabass"]);
        assert!(hits.iter().all(|h| h.category == "Bass"));
        assert_eq!(search_fonts(&[], "", 100).len(), 0);
        // a font-name match lifts every preset of that font
        let fonts = vec![font("a.sf2", "Any", &[("General", 0, 0)]), font("g.sf2", "General", &[("General", 0, 0)])];
        let hits = search_fonts(&fonts, "general", 100);
        assert_eq!((hits.len(), hits[0].font_name.as_str(), hits[1].font_name.as_str()), (2, "General", "Any"));
        // empty query: font name, then bank:program; max cuts
        let fonts = vec![font("b.sf2", "B", &[("P2", 0, 2), ("P1", 0, 1)]), font("a.sf2", "A", &[("P", 0, 0)])];
        let all = search_fonts(&fonts, "", 100);
        assert_eq!(all.iter().map(|h| h.preset_name.as_str()).collect::<Vec<_>>(), vec!["P", "P1", "P2"]);
        assert_eq!(search_fonts(&fonts, "", 2).len(), 2);
    }

    #[test]
    fn search_ties_phrases_exclusions_and_max() {
        // equal scores: font name, path, bank, program decide
        let fonts = vec![
            font("b.sf2", "Same", &[("P", 0, 1), ("P", 0, 0)]),
            font("a.sf2", "Same", &[("P", 1, 0)]),
        ];
        let hits = search_fonts(&fonts, "", 100);
        assert_eq!(hits.iter().map(|h| h.path.as_str()).collect::<Vec<_>>(), vec!["a.sf2", "b.sf2", "b.sf2"]);
        assert_eq!(hits.iter().map(|h| (h.bank, h.program)).collect::<Vec<_>>(), vec![(1, 0), (0, 0), (0, 1)]);
        assert!(search_fonts(&fonts, "", 0).is_empty());
        // a quoted phrase is matched as a phrase
        let two = vec![font("x.sf2", "X", &[("Grand Piano", 0, 0), ("Grand Pad", 0, 1)])];
        let h = search_fonts(&two, "\"grand piano\"", 100);
        assert_eq!(h.iter().map(|h| h.preset_name.as_str()).collect::<Vec<_>>(), vec!["Grand Piano"]);
        // an exclusion on its own
        let h = search_fonts(&two, "-piano", 100);
        assert_eq!(h.iter().map(|h| h.preset_name.as_str()).collect::<Vec<_>>(), vec!["Grand Pad"]);
        // the PresetIndex wrappers and an empty index
        let index = PresetIndex::new();
        assert_eq!(index.preset_count(), 0);
        assert!(index.fonts().is_empty());
        assert!(index.search("x", 10).is_empty());
        assert_eq!(PresetIndex::to_text(&[]), to_text(&[]));
        assert_eq!(PresetIndex::from_text("LYNX-SF-INDEX\t1\n"), from_text("LYNX-SF-INDEX\t1\n"));
    }

    #[test]
    fn find_font_files_depth_limit() {
        let dir = temp_dir("depth");
        let mut at = dir.clone();
        for i in 0..14 {
            at = at.join(format!("d{i}"));
            std::fs::create_dir(&at).unwrap();
            if i == 11 || i == 12 {
                std::fs::write(at.join("x.sf2"), b"x").unwrap();
            }
        }
        let found = find_font_files(dir.to_str().unwrap(), 100, None, 0);
        assert_eq!(found.len(), 1); // depth 12 is read, 13 is not
        assert!(found[0].ends_with("d11/x.sf2"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn find_font_files_entry_budget() {
        let dir = temp_dir("budget");
        for i in 0..5 {
            std::fs::write(dir.join(format!("{i}.sf2")), b"x").unwrap();
        }
        assert_eq!(find_font_files(dir.to_str().unwrap(), 100, None, 0).len(), 5);
        assert_eq!(find_font_files(dir.to_str().unwrap(), 100, None, 1).len(), 1);
        assert_eq!(find_font_files("", 100, None, 0).len(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn search_ranks_whole_word_name_matches_first() {
        let fonts = vec![font("a.sf2", "A", &[("Pianola", 0, 0), ("Piano", 0, 1)])];
        let hits = search_fonts(&fonts, "piano", 100);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].preset_name, "Piano");
        let all = vec![font("General.sf2", "General", &[
            ("Grand Piano", 0, 0), ("Bright Piano", 0, 1), ("Fingered Bass", 0, 33), ("TR-808", 128, 25), ("Standard", 128, 0),
        ])];
        assert_eq!(search_fonts(&all, "piano", 100).len(), 2);
        let h = search_fonts(&all, "808", 100);
        assert_eq!((h.len(), h[0].preset_name.as_str(), h[0].bank, h[0].program, h[0].category.as_str()), (1, "TR-808", 128, 25, "Drums"));
        assert_eq!(search_fonts(&all, "drums", 100).len(), 2);
        let h = search_fonts(&all, "bass -piano", 100);
        assert_eq!((h.len(), h[0].preset_name.as_str()), (1, "Fingered Bass"));
        assert_eq!(search_fonts(&all, "", 100).len(), 5);
        assert_eq!(search_fonts(&all, "", 3).len(), 3);
    }

    #[test]
    fn cache_text_round_trips() {
        let fonts = vec![font("a.sf2", "A\tname", &[("P\t1", 0, 7)]), font("b.sf3", "B", &[])];
        let text = to_text(&fonts);
        assert!(text.starts_with("LYNX-SF-INDEX\t1\n"));
        let back = from_text(&text);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].path, "a.sf2");
        assert_eq!(back[0].name, "A name");
        assert_eq!(back[0].presets, vec![PresetInfo { name: "P 1".into(), bank: 0, program: 7 }]);
        assert!(from_text("junk\nF\t1\t1\tx\ty\n").is_empty());
        assert!(from_text("LYNX-SF-INDEX\t1\nF\tx\t1\ta\tb\n").is_empty());
    }

    #[test]
    fn cache_text_is_sealed_and_rejects_damage() {
        let fonts = vec![font("a.sf2", "A", &[("P", 0, 0)])];
        let sealed = seal_text(&to_text(&fonts));
        let (verdict, body) = unseal_text(&sealed);
        assert_eq!(verdict, Verdict::Ok);
        assert_eq!(from_text(body), fonts);
        let mut damaged = sealed.into_bytes();
        let at = damaged.len() / 3;
        damaged[at] ^= 1;
        let damaged = String::from_utf8_lossy(&damaged);
        assert_eq!(unseal_text(&damaged).0, Verdict::Mismatch);
        assert_eq!(unseal_text(&to_text(&fonts)).0, Verdict::OldFormat);
        assert_eq!(unseal_text("").0, Verdict::OldFormat);
    }


    #[test]
    fn font_name_reads_inam_only() {
        fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut v = id.to_vec();
            v.extend_from_slice(&(body.len() as u32).to_le_bytes());
            v.extend_from_slice(body);
            if body.len() & 1 == 1 { v.push(0); }
            v
        }
        let riff = |body: &[u8]| {
            let mut v = b"RIFF".to_vec();
            v.extend_from_slice(&(4 + body.len() as u32).to_le_bytes());
            v.extend_from_slice(b"sfbk");
            v.extend_from_slice(body);
            v
        };
        assert_eq!(font_name(b""), "");
        assert_eq!(font_name(b"RIFF\0\0\0\0sfbk"), "");
        // an INFO list, after another list
        let mut body = chunk(b"LIST", b"sdta");
        let mut info = b"INFO".to_vec();
        info.extend(chunk(b"INAM", b"My Font\0tail"));
        body.extend(chunk(b"LIST", &info));
        assert_eq!(font_name(&riff(&body)), "My Font");
        // a name without NUL keeps every byte
        let mut info = b"INFO".to_vec();
        info.extend(chunk(b"INAM", b"abc"));
        assert_eq!(font_name(&riff(&chunk(b"LIST", &info))), "abc");
        // INAM outside INFO is ignored
        assert_eq!(font_name(&riff(&chunk(b"INAM", b"nope\0"))), "");
        // extensions
        assert!(is_font_file(std::path::Path::new("a.sf2")));
        assert!(is_font_file(std::path::Path::new("A.SF3")));
        assert!(!is_font_file(std::path::Path::new("a.sf2.txt")));
        assert!(!is_font_file(std::path::Path::new("a.wav")));
        assert!(!is_font_file(std::path::Path::new("a")));
    }

    #[test]
    fn find_font_files_is_recursive_sorted_and_limited() {
        let dir = temp_dir("find");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("b.sf2"), b"x").unwrap();
        std::fs::write(dir.join("sub").join("A.SF3"), b"x").unwrap();
        std::fs::write(dir.join("sub").join("notafont.sf2.txt"), b"x").unwrap();
        let found = find_font_files(dir.to_str().unwrap(), 100, None, 0);
        assert_eq!(found.len(), 2);
        assert!(found[0].ends_with("b.sf2") && found[1].ends_with("A.SF3"));
        let stop = AtomicBool::new(true);
        assert!(find_font_files(dir.to_str().unwrap(), 100, Some(&stop), 0).is_empty());
        assert_eq!(find_font_files(dir.to_str().unwrap(), 1, None, 0).len(), 1);
        assert!(find_font_files("/nonexistent/lynx/fonts", 100, None, 0).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn index_scans_searches_and_keeps_its_cache() {
        let dir = temp_dir("index");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let general = test_font(&[("Grand Piano", 0, 0), ("Bright Piano", 0, 1), ("Fingered Bass", 0, 33)]);
        assert!(scan_font(&general).0);
        std::fs::write(dir.join("General.sf2"), general).unwrap();
        std::fs::write(dir.join("sub").join("Drums.SF2"), test_font(&[("TR-808", 128, 25), ("Standard", 128, 0)])).unwrap();
        std::fs::write(dir.join("sub").join("notafont.sf2"), vec![7u8; 64]).unwrap();
        assert_eq!(find_font_files(dir.to_str().unwrap(), 100, None, 0).len(), 3);
        let cache = dir.join("cache").join("index.txt");
        let index = PresetIndex::new();
        index.set_cache_file(cache.to_str().unwrap());
        index.set_folders(&[dir.to_str().unwrap().to_string()], false);
        for _ in 0..500 {
            if !index.busy() { break; }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!index.busy());
        assert_eq!(index.preset_count(), 5);
        assert_eq!(index.search("piano", 100).len(), 2);
        let h = index.search("808", 100);
        assert_eq!((h.len(), h[0].preset_name.as_str(), h[0].bank, h[0].program), (1, "TR-808", 128, 25));
        assert_eq!(index.search("", 100).len(), 5);
        drop(index);
        let again = PresetIndex::new();
        again.set_cache_file(cache.to_str().unwrap());
        assert_eq!(again.preset_count(), 5);
        assert_eq!(PresetIndex::from_text(&PresetIndex::to_text(&again.fonts())).len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        static N: AtomicI32 = AtomicI32::new(0);
        let p = std::env::temp_dir().join(format!(
            "lynx-sf-{name}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// A minimal valid SF2 (the hydra SoundFontIndex's quick scan checks).
    fn test_font(presets: &[(&str, i32, i32)]) -> Vec<u8> {
        fn u16v(b: &mut Vec<u8>, v: u16) { b.extend_from_slice(&v.to_le_bytes()); }
        fn u32v(b: &mut Vec<u8>, v: u32) { b.extend_from_slice(&v.to_le_bytes()); }
        fn chunk(b: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
            b.extend_from_slice(id); u32v(b, body.len() as u32); b.extend_from_slice(body);
            if body.len() & 1 == 1 { b.push(0); }
        }
        let mut phdr = Vec::new();
        for (name, bank, program) in presets {
            let mut n = name.as_bytes().to_vec(); n.resize(20, 0);
            phdr.extend_from_slice(&n);
            u16v(&mut phdr, *program as u16); u16v(&mut phdr, *bank as u16); u16v(&mut phdr, 0);
            u32v(&mut phdr, 0); u32v(&mut phdr, 0); u32v(&mut phdr, 0);
        }
        let mut eop = b"EOP".to_vec(); eop.resize(20, 0);
        phdr.extend_from_slice(&eop);
        u16v(&mut phdr, 0); u16v(&mut phdr, 0); u16v(&mut phdr, presets.len() as u16);
        u32v(&mut phdr, 0); u32v(&mut phdr, 0); u32v(&mut phdr, 0);
        let mut pbag = Vec::new(); for _ in 0..=presets.len() { u16v(&mut pbag, 0); u16v(&mut pbag, 0); }
        let mut pgen = Vec::new(); u16v(&mut pgen, 0); u16v(&mut pgen, 0);
        let mut inst = Vec::new(); let mut i0 = b"i0".to_vec(); i0.resize(20, 0);
        inst.extend_from_slice(&i0); u16v(&mut inst, 0);
        let mut eoi = b"EOI".to_vec(); eoi.resize(20, 0);
        inst.extend_from_slice(&eoi); u16v(&mut inst, 1);
        let mut ibag = Vec::new(); u16v(&mut ibag, 0); u16v(&mut ibag, 0); u16v(&mut ibag, 1); u16v(&mut ibag, 0);
        let mut igen = Vec::new(); u16v(&mut igen, 0); u16v(&mut igen, 0);
        let mut shdr = Vec::new();
        let mut s0 = b"s0".to_vec(); s0.resize(20, 0);
        shdr.extend_from_slice(&s0);
        u32v(&mut shdr, 0); u32v(&mut shdr, 2); u32v(&mut shdr, 0); u32v(&mut shdr, 0);
        u32v(&mut shdr, 44100); shdr.push(60); shdr.push(0); u16v(&mut shdr, 0); u16v(&mut shdr, 1);
        let mut eos = b"EOS".to_vec(); eos.resize(20, 0);
        shdr.extend_from_slice(&eos);
        for _ in 0..5 { u32v(&mut shdr, 0); }
        shdr.push(0); shdr.push(0); u16v(&mut shdr, 0); u16v(&mut shdr, 0);
        let mut pdta = Vec::new();
        chunk(&mut pdta, b"phdr", &phdr); chunk(&mut pdta, b"pbag", &pbag); chunk(&mut pdta, b"pmod", &[0u8; 10]);
        chunk(&mut pdta, b"pgen", &pgen); chunk(&mut pdta, b"inst", &inst); chunk(&mut pdta, b"ibag", &ibag);
        chunk(&mut pdta, b"imod", &[0u8; 10]); chunk(&mut pdta, b"igen", &igen); chunk(&mut pdta, b"shdr", &shdr);
        let mut info = Vec::new();
        let mut inam = b"LYNX test font".to_vec(); inam.push(0);
        chunk(&mut info, b"INAM", &inam);
        let mut sdta = Vec::new(); chunk(&mut sdta, b"smpl", &[0u8, 0u8]);
        let list = |typ: &[u8; 4], body: &[u8]| {
            let mut b = Vec::new(); let mut inner = typ.to_vec(); inner.extend_from_slice(body);
            chunk(&mut b, b"LIST", &inner); b
        };
        let mut out = Vec::new(); out.extend_from_slice(b"RIFF"); u32v(&mut out, 0); out.extend_from_slice(b"sfbk");
        out.extend_from_slice(&list(b"INFO", &info));
        out.extend_from_slice(&list(b"sdta", &sdta));
        out.extend_from_slice(&list(b"pdta", &pdta));
        let len = out.len() as u32 - 8;
        out[4..8].copy_from_slice(&len.to_le_bytes());
        out
    }
}
