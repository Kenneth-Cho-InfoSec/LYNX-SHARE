//! Port of `src/core/ActionSearch.h`: the command palette's matcher (#228, round 190on).
//!
//! Matches loosely:
//!   - case- and accent-insensitive ("edicao" finds "Edição", "ÜBER" finds "über"), in the UI language and in English;
//!   - every word of the query somewhere in the item (its name, English name, place, keys or id), or else the query's
//!     letters in order in its name ("mtrnm" finds "Metronome");
//!   - the order: the query is the initials of the name's words ("pr" = Piano Roll), the name starts with it, a word of
//!     the name starts with it, any other match, the loose (letters in order) match; within each, what was run lately
//!     first, then the list's own order.
//!
//! No JUCE.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Action,
    Menu,
    Extra,
    Setting,
    Recent,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    /// what it does, in the user's language
    pub text: String,
    /// the same in English (found in any language)
    pub english: String,
    /// its panel ("Mixer", "Everywhere"...) or menu path ("File > Export")
    pub where_: String,
    /// its keys as shown ("Ctrl+S Alt+Left")
    pub keys: String,
    pub kind: Kind,
    /// a menu item that can't run now: listed greyed
    pub enabled: bool,
    /// a switch's state as shown ("on" / "off"), or ""
    pub state: String,
}

impl Entry {
    pub fn new(id: &str, text: &str, english: &str, where_: &str, keys: &str) -> Self {
        Self {
            id: id.to_owned(),
            text: text.to_owned(),
            english: english.to_owned(),
            where_: where_.to_owned(),
            keys: keys.to_owned(),
            kind: Kind::Action,
            enabled: true,
            state: String::new(),
        }
    }
}

pub fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

fn fold_one(c: char) -> char {
    let c = c as u32;
    if c < 0x80 {
        return char::from_u32(if (b'A' as u32..=b'Z' as u32).contains(&c) { c + 32 } else { c }).unwrap();
    }
    // Latin-1 Supplement and Latin Extended-A (U+00C0..U+017F): the base letter in lower case ('*': kept as it is)
    if (0xC0..=0x17F).contains(&c) {
        const TABLE: &str = "aaaaaa*ceeeeiiiidnooooo*ouuuuy**aaaaaa*ceeeeiiiidnooooo*ouuuuy*y\
aaaaaaccccccccddddeeeeeeeeeegggggggghhhhiiiiiiiiii**jjkk*llllllllll\
nnnnnn***oooooo**rrrrrrsssssssstttt**uuuuuuuuuuuuwwyyyzzzzzz*";
        let b = TABLE.as_bytes()[(c - 0xC0) as usize];
        return if b == b'*' { char::from_u32(c).unwrap() } else { b as char };
    }
    if (0x391..=0x3A9).contains(&c) && c != 0x3A2 {
        // Greek capitals
        return char::from_u32(c + 32).unwrap();
    }
    if (0x410..=0x42F).contains(&c) {
        // Cyrillic capitals А..Я
        return char::from_u32(c + 32).unwrap();
    }
    if (0x400..=0x40F).contains(&c) {
        // Ѐ..Џ
        return char::from_u32(c + 80).unwrap();
    }
    if c == 0x451 || c == 0x401 {
        // ё / Ё -> е
        return char::from_u32(0x435).unwrap();
    }
    if c == 0x130 {
        // İ
        return 'i';
    }
    if (0xFF21..=0xFF3A).contains(&c) {
        // full-width Latin capitals -> ASCII
        return char::from_u32(c - 0xFF21 + 'a' as u32).unwrap();
    }
    if (0xFF41..=0xFF5A).contains(&c) {
        return char::from_u32(c - 0xFF41 + 'a' as u32).unwrap();
    }
    char::from_u32(c).unwrap()
}

pub fn fold(utf8: &str) -> Vec<char> {
    let bytes = utf8.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let mut c = b as u32;
        let extra;
        if b >= 0xF0 {
            c = (b & 0x07) as u32;
            extra = 3;
        } else if b >= 0xE0 {
            c = (b & 0x0F) as u32;
            extra = 2;
        } else if b >= 0xC0 {
            c = (b & 0x1F) as u32;
            extra = 1;
        } else {
            extra = 0;
        }
        i += 1;
        let mut k = 0;
        while k < extra && i < bytes.len() && (bytes[i] & 0xC0) == 0x80 {
            c = (c << 6) | (bytes[i] & 0x3F) as u32;
            k += 1;
            i += 1;
        }
        if c == 0x300 || (c > 0x300 && c <= 0x36F) {
            // combining accents (a decomposed "é"): dropped
            continue;
        }
        out.push(fold_one(char::from_u32(c).unwrap_or('\u{FFFD}')));
    }
    out
}

pub fn is_word_char(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || c as u32 >= 0x80
}

fn contains(text: &[char], word: &[char]) -> bool {
    word.is_empty() || text.windows(word.len()).any(|w| w == word)
}

/// The query (letters and digits only, at least two) is the initials of consecutive words of `name`: "pr" in "Piano
/// roll", "nm" in "Select the next mixer track" (n-ext m-ixer).
pub fn initials_match(name: &[char], query: &[char]) -> bool {
    if query.len() < 2 || !query.iter().all(|&c| is_word_char(c)) {
        return false;
    }
    let mut initials = Vec::new();
    for (i, &c) in name.iter().enumerate() {
        if is_word_char(c) && (i == 0 || !is_word_char(name[i - 1])) {
            initials.push(c);
        }
    }
    contains(&initials, query)
}

/// The loose match: the query's letters (spaces left out, at least three) in this order in `name`, where the first one
/// starts a word and each next one either follows in the same word or starts a later word ("mtrnm" in "Metronome",
/// "nxt trnsnt" in "Song position to the next transient", but not "metro" in "Move the playback marker to the start").
pub fn loose_match(name: &[char], query: &[char]) -> bool {
    let q: Vec<char> = query.iter().copied().filter(|&c| c != ' ').collect();
    if q.len() < 3 || name.len() > 400 {
        return false;
    }
    let n = name.len();
    // tried[qi * (n + 1) + i]: q[qi...] can't be matched with the last match just before i (inside its word)
    let mut tried = vec![false; q.len() * (n + 1)];
    fn rest(q: &[char], name: &[char], tried: &mut [bool], qi: usize, i: usize) -> bool {
        if qi == q.len() {
            return true;
        }
        let n = name.len();
        let seen = &mut tried[qi * (n + 1) + i];
        if *seen {
            return false;
        }
        *seen = true;
        if qi > 0 {
            // on in the same word
            let mut j = i;
            while j < n && is_word_char(name[j]) {
                if name[j] == q[qi] && rest(q, name, tried, qi + 1, j + 1) {
                    return true;
                }
                j += 1;
            }
        }
        for j in i..n {
            // or the start of a later word
            if name[j] == q[qi]
                && is_word_char(name[j])
                && (j == 0 || !is_word_char(name[j - 1]))
                && rest(q, name, tried, qi + 1, j + 1)
            {
                return true;
            }
        }
        false
    }
    rest(&q, name, &mut tried, 0, 0)
}

fn trimmed_fold(query: &str) -> Vec<char> {
    let mut q = fold(query);
    for c in &mut q {
        if *c == '?' || *c == '*' {
            // ("?" and "*" are the Browser's wildcards: here they are plain characters)
            *c = ' ';
        }
    }
    while !q.is_empty() && q[0] == ' ' {
        q.remove(0);
    }
    while q.last() == Some(&' ') {
        q.pop();
    }
    q
}

/// The rank of `e` for `query` (lower = better), or -1 when it doesn't match:
/// 0 initials, 1 the name starts with it, 2 a word of the name starts with its first word, 3 any other match (every
/// word somewhere), 4 the loose match (letters in order).
pub fn rank_of(e: &Entry, query: &str) -> i32 {
    let q = trimmed_fold(query);
    if q.is_empty() {
        return 3;
    }
    let text = fold(&e.text);
    let english = fold(&e.english);
    let mut words: Vec<Vec<char>> = Vec::new();
    let mut at = 0;
    while at < q.len() {
        let end = q[at..].iter().position(|&c| c == ' ').map_or(q.len(), |p| at + p);
        if end > at {
            words.push(q[at..end].to_vec());
        }
        at = end + 1;
    }
    let mut all: Vec<char> = Vec::new();
    for part in [&text, &english, &fold(&e.where_), &fold(&e.keys), &fold(&e.id), &fold(&e.state)] {
        all.extend_from_slice(part);
        all.extend(" | ".chars());
    }
    let every_word = words.iter().all(|w| contains(&all, w));
    if every_word {
        for name in [&text, &english] {
            if initials_match(name, &q) {
                return 0;
            }
        }
        for name in [&text, &english] {
            if name.starts_with(&q) {
                return 1;
            }
        }
        for name in [&text, &english] {
            let first = &words[0];
            let mut at = 0;
            while let Some(pos) = name[at..].windows(first.len()).position(|w| w == first.as_slice()) {
                let pos = at + pos;
                if pos == 0 || !is_word_char(name[pos - 1]) {
                    return 2;
                }
                at = pos + 1;
            }
        }
        return 3;
    }
    for name in [&text, &english] {
        if initials_match(name, &q) {
            return 0;
        }
    }
    for name in [&text, &english] {
        if loose_match(name, &q) {
            return 4;
        }
    }
    -1
}

/// The entries that match `query`, best first. `recent`: ids run lately, the latest first (they go first within a rank,
/// and first of all when the query is empty).
pub fn find(entries: &[Entry], query: &str, recent: &[String]) -> Vec<usize> {
    let recency_of = |id: &str| recent.iter().position(|r| r == id).unwrap_or(recent.len());
    let mut hits: Vec<(usize, i32, usize)> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let r = rank_of(e, query);
        if r >= 0 {
            hits.push((i, r, if recent.is_empty() { 0 } else { recency_of(&e.id) }));
        }
    }
    hits.sort_by(|a, b| if a.1 != b.1 { a.1.cmp(&b.1) } else { a.2.cmp(&b.2) });
    hits.into_iter().map(|h| h.0).collect()
}

/// The recent list after `id` ran: it goes first, at most `keep` ids.
pub fn note_run(recent: &mut Vec<String>, id: &str, keep: usize) {
    recent.retain(|r| r != id);
    recent.insert(0, id.to_owned());
    recent.truncate(keep);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(e: &[Entry], query: &str) -> String {
        find(e, query, &[]).into_iter().map(|i| e[i].id.as_str()).collect()
    }
    fn ids_recent(e: &[Entry], query: &str, recent: &[&str]) -> String {
        let recent: Vec<String> = recent.iter().map(|s| s.to_string()).collect();
        find(e, query, &recent).into_iter().map(|i| e[i].id.as_str()).collect()
    }

    // tests/Issues190nqTests.inc: issues190nq_228_action_search_finds_and_ranks
    #[test]
    fn finds_and_ranks() {
        let e = vec![
            Entry::new("a", "Toggle the metronome", "Toggle the metronome", "Everywhere", "Ctrl+M"),
            Entry::new("b", "Metronome sound", "Metronome sound", "Everywhere", ""),
            Entry::new("c", "Select the next mixer track", "Select the next mixer track", "Mixer", "Right"),
            Entry::new("d", "Metronome-Klang", "Metronome sound (de)", "Überall", ""),
        ];
        assert_eq!(ids(&e, ""), "abcd");
        assert_eq!(ids(&e, "metro"), "bda");
        assert_eq!(ids(&e, "mixer next"), "c");
        assert_eq!(ids(&e, "ctrl+m"), "a");
        assert_eq!(ids(&e, "Mixer"), "c");
        assert_eq!(ids(&e, "?"), "abcd");
        assert!(ids(&e, "zzz").is_empty());
    }

    // tests/Research190onTests.inc: research190on_p2_palette_matcher_ranks_and_folds
    #[test]
    fn ranks_and_folds() {
        let e = vec![
            Entry::new("pref", "Preferences", "Preferences", "Options", ""),
            Entry::new("pr", "Piano roll", "Piano roll", "View", "F7"),
            Entry::new("met", "Toggle the metronome", "Toggle the metronome", "Everywhere", "Ctrl+M"),
            Entry::new("edit", "Edição de áudio", "Audio editing", "Ferramentas", ""),
            Entry::new("uber", "ÜBER das Projekt", "About the project", "Hilfe", ""),
            Entry::new("ru", "Микшер", "Mixer", "Окна", "F9"),
        ];
        assert_eq!(&ids(&e, "pr")[..6], "prpref");
        assert_eq!(ids(&e, "pr"), "prprefuber");
        assert_eq!(ids(&e, "edicao"), "edit");
        assert_eq!(ids(&e, "EDIÇÃO"), "edit");
        assert_eq!(ids(&e, "audio"), "edit");
        assert_eq!(ids(&e, "uber"), "uber");
        assert_eq!(ids(&e, "МИКШ"), "ru");
        assert_eq!(ids(&e, "mtrnm"), "met");
        assert!(loose_match(&fold("Song position to the next transient"), &fold("nxt trnsnt")));
        assert!(!loose_match(&fold("Move the playback marker to the start"), &fold("metro")));
        assert!(loose_match(&fold("Metronome on/off"), &fold("mtrnm")));
        assert!(!loose_match(&fold("Metronome"), &fold("me")));
        assert_eq!(ids(&e, "tm"), "met");
        assert!(ids(&e, "zz").is_empty());
        assert!(ids(&e, "xq").is_empty());
        assert_eq!(ids(&e, ""), "prefprmetedituberru");
        assert_eq!(ids_recent(&e, "", &["ru", "met"]), "rumetprefpredituber");
        let two = vec![
            Entry::new("a", "Metronome sound", "Metronome sound", "", ""),
            Entry::new("b", "Metronome volume", "Metronome volume", "", ""),
        ];
        assert_eq!(ids(&two, "metro"), "ab");
        assert_eq!(ids_recent(&two, "metro", &["b"]), "ba");
        let mut recent: Vec<String> = Vec::new();
        for i in 0..25 {
            note_run(&mut recent, &format!("id{}", i % 22), 20);
        }
        assert_eq!(recent.len(), 20);
        assert_eq!(recent[0], "id2");
        note_run(&mut recent, "id10", 20);
        assert_eq!(recent[0], "id10");
        assert_eq!(recent.iter().filter(|r| *r == "id10").count(), 1);
        let old = vec![
            Entry::new("a", "Toggle the metronome", "Toggle the metronome", "Everywhere", "Ctrl+M"),
            Entry::new("b", "Metronome sound", "Metronome sound", "Everywhere", ""),
            Entry::new("c", "Select the next mixer track", "Select the next mixer track", "Mixer", "Right"),
            Entry::new("d", "Metronome-Klang", "Metronome sound (de)", "Überall", ""),
        ];
        assert_eq!(ids(&old, "metro"), "bda");
        assert_eq!(ids(&old, "mixer next"), "c");
        assert_eq!(ids(&old, "ctrl+m"), "a");
        assert_eq!(ids(&old, "?"), "abcd");
    }
}
