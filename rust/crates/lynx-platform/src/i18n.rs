//! Port of `src/ui/I18n.cpp` (with `I18nData.h`, `I18nEnglish.h`): translating the UI.
//!
//! English is the source language: every user-visible string is written in English in the code and passed through
//! [`tr`]; the other languages are tables from `resources/i18n/*.txt` (embedded at build time, as the C++ embeds them).
//! The tests scan the sources for string literals passed to tr() / trc() and check that every one has an entry.

use crate::i18n_locale::language_for_locale;
use crate::keytext;
use crate::modmap::Os;
use crate::paths;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};

/// A short word that needs its own translation in one place: the key is "@context: text".
pub fn trc(context_and_english: &str) -> String {
    let key = context_and_english;
    let text = translated(key);
    if text != key || !key.starts_with('@') {
        return text;
    }
    match key.find(": ") {
        Some(at) => key[at + 2..].to_owned(),
        None => String::new(),
    }
}

/// Same as tr(), then replaces {0}, {1}... with `args` (the translation may reorder them).
pub fn tr_args(english: &str, args: &[&str]) -> String {
    let mut text = tr(english);
    for (i, a) in args.iter().enumerate() {
        text = text.replace(&format!("{{{i}}}"), a);
    }
    text
}

/// tr() for a text naming keys of key-map actions: {0}, {1}... filled with `key_texts`.
pub fn tr_keys(english: &str, key_texts: &[String]) -> String {
    keytext::fill_keys(tr(english), key_texts)
}

struct Language {
    id: &'static str,
    native_name: &'static str,
}

const LANGUAGE_LIST: &[Language] = &[
    Language { id: "en", native_name: "English" },
    Language { id: "zh-Hans", native_name: "简体中文" },
    Language { id: "zh-Hant", native_name: "繁體中文" },
    Language { id: "nl", native_name: "Nederlands" },
    Language { id: "fr", native_name: "Français" },
    Language { id: "de", native_name: "Deutsch" },
    Language { id: "id", native_name: "Bahasa Indonesia" },
    Language { id: "it", native_name: "Italiano" },
    Language { id: "ja", native_name: "日本語" },
    Language { id: "ko", native_name: "한국어" },
    Language { id: "pl", native_name: "Polski" },
    Language { id: "pt-BR", native_name: "Português (Brasil)" },
    Language { id: "ru", native_name: "Русский" },
    Language { id: "es", native_name: "Español" },
    Language { id: "tr", native_name: "Türkçe" },
];

pub mod data {
    pub struct Table {
        pub id: &'static str,
        pub text: &'static str,
    }

    pub const TABLES: &[Table] = &[
        Table { id: "de", text: include_str!("../../../../resources/i18n/de.txt") },
        Table { id: "es", text: include_str!("../../../../resources/i18n/es.txt") },
        Table { id: "fr", text: include_str!("../../../../resources/i18n/fr.txt") },
        Table { id: "id", text: include_str!("../../../../resources/i18n/id.txt") },
        Table { id: "it", text: include_str!("../../../../resources/i18n/it.txt") },
        Table { id: "ja", text: include_str!("../../../../resources/i18n/ja.txt") },
        Table { id: "ko", text: include_str!("../../../../resources/i18n/ko.txt") },
        Table { id: "nl", text: include_str!("../../../../resources/i18n/nl.txt") },
        Table { id: "pl", text: include_str!("../../../../resources/i18n/pl.txt") },
        Table { id: "pt-BR", text: include_str!("../../../../resources/i18n/pt-BR.txt") },
        Table { id: "ru", text: include_str!("../../../../resources/i18n/ru.txt") },
        Table { id: "tr", text: include_str!("../../../../resources/i18n/tr.txt") },
        Table { id: "zh-Hans", text: include_str!("../../../../resources/i18n/zh-Hans.txt") },
        Table { id: "zh-Hant", text: include_str!("../../../../resources/i18n/zh-Hant.txt") },
    ];

    /// what English shows for a few tr() keys
    pub const ENGLISH_DISPLAY: &str = include_str!("../../../../resources/i18n/en/display.txt");
}

#[derive(Default)]
struct State {
    current: String,
    map: Option<HashMap<String, String>>,
    reverse: Option<HashMap<String, String>>,
    reverse_generation: u64,
}

fn state() -> &'static RwLock<State> {
    static STATE: OnceLock<RwLock<State>> = OnceLock::new();
    STATE.get_or_init(|| RwLock::new(State { current: "en".to_owned(), ..State::default() }))
}

fn generation() -> &'static AtomicU64 {
    static GENERATION: AtomicU64 = AtomicU64::new(0);
    &GENERATION
}

/// The interface languages whose table is embedded (English first, then the C++ list's order).
pub fn languages() -> Vec<(&'static str, &'static str)> {
    LANGUAGE_LIST
        .iter()
        .filter(|l| l.id == "en" || has_table(l.id))
        .map(|l| (l.id, l.native_name))
        .collect()
}

fn is_known(id: &str) -> bool {
    languages().iter().any(|(known, _)| *known == id)
}

pub fn is_new_translation(id: &str) -> bool {
    id != "en" && id != "pt-BR"
}

pub fn from_locale(locale_name: &str) -> String {
    let ids: Vec<String> = languages().iter().map(|(id, _)| (*id).to_owned()).collect();
    language_for_locale(locale_name, &ids)
}

/// The OS interface language when LYNX has it, else "en".
pub fn os_default() -> String {
    #[cfg(all(not(windows), not(target_os = "macos")))]
    for var in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(value) = paths::env(var) {
            if !value.is_empty() && value != "C" && value != "POSIX" {
                // LANGUAGE may be a list ("de:en"): its first entry
                let id = from_locale(&value);
                return if id.is_empty() { "en".to_owned() } else { id };
            }
        }
    }
    "en".to_owned()
}

pub fn current() -> String {
    state().read().unwrap().current.clone()
}

fn settings_file() -> std::path::PathBuf {
    paths::settings_file("language.txt")
}

pub fn saved() -> String {
    let id = std::fs::read_to_string(settings_file()).map(|s| s.trim().to_owned()).unwrap_or_default();
    if is_known(&id) { id } else { "en".to_owned() }
}

pub fn save(id: &str) {
    if is_known(id) {
        let _ = std::fs::create_dir_all(paths::settings_folder());
        let _ = std::fs::write(settings_file(), id);
    }
}

pub fn has_table(id: &str) -> bool {
    data::TABLES.iter().any(|t| t.id == id)
}

pub fn table_text(id: &str) -> &'static str {
    data::TABLES.iter().find(|t| t.id == id).map_or("", |t| t.text)
}

/// `--lang <id>` overrides the saved setting; the very first start takes the OS language.
pub fn initialise(args: &[String]) {
    let mut id = saved();
    let flag = args.iter().position(|a| a == "--lang");
    if let Some(flag) = flag {
        if let Some(value) = args.get(flag + 1) {
            let value = value.trim_matches('"');
            if is_known(value) {
                id = value.to_owned();
            }
        }
    } else if !settings_file().is_file()
        && !paths::settings_file("setup-done.txt").is_file()
        && paths::env("LYNX_TEST_MODE").as_deref() != Some("1")
        && !args.iter().any(|a| a.starts_with("--"))
    {
        // the very first start of the app: the OS language when LYNX has it
        id = os_default();
        save(&id);
    }
    apply(&id);
}

pub fn set_key_text_os(os: Os) {
    keytext::set_display_os(os);
    generation().fetch_add(1, Ordering::Release); // (tr()'s caches start again)
}

/// The texts of `id` in use from now on, in memory only.
pub fn apply(id: &str) {
    let table = if id == "en" { data::ENGLISH_DISPLAY } else { table_text(id) };
    let map = if table.is_empty() { None } else { Some(parse_table(table)) };
    let mut s = state().write().unwrap();
    s.current = id.to_owned();
    s.map = map;
    s.reverse = None;
    generation().fetch_add(1, Ordering::Release);
}

/// Parses a JUCE LocalisedStrings table: `"English" = "Translation"` lines; comments and blank lines are skipped;
/// a repeated key keeps the last text.
pub fn parse_table(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let line = line.trim_start();
        if !line.starts_with('"') {
            continue;
        }
        let Some((key, rest)) = parse_quoted(line) else { continue };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let Some((value, _)) = parse_quoted(rest) else { continue };
        out.insert(key, value);
    }
    out
}

fn parse_quoted(s: &str) -> Option<(String, &str)> {
    let mut chars = s.char_indices();
    let (_, first) = chars.next()?;
    if first != '"' {
        return None;
    }
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &s[i + 1..])),
            '\\' => {
                if let Some((_, n)) = chars.next() {
                    out.push(match n {
                        'n' => '\n',
                        't' => '\t',
                        other => other,
                    });
                }
            }
            _ => out.push(c),
        }
    }
    None
}

fn with_platform_keys(english: &str, shown: &str) -> String {
    if keytext::display_os() != Os::Mac || !(english.contains("Ctrl") || english.contains("Alt") || english.contains("Shift+")) {
        return shown.to_owned();
    }
    keytext::platform_text(english, shown, Os::Mac)
}

fn translated(english: &str) -> String {
    let shown = {
        let s = state().read().unwrap();
        match &s.map {
            Some(map) => map.get(english).cloned().unwrap_or_else(|| english.to_owned()),
            None => english.to_owned(),
        }
    };
    with_platform_keys(english, &shown)
}

/// Translates an English UI string into the current language.
pub fn tr(english: &str) -> String {
    translated(english)
}

/// The English key of a text shown in the current language; the text itself when it is not a translation.
pub fn english(shown: &str) -> String {
    let generation = generation().load(Ordering::Acquire);
    let mut s = state().write().unwrap();
    if s.reverse.is_none() || s.reverse_generation != generation {
        let mut reverse = HashMap::new();
        if let Some(map) = &s.map {
            for (key, value) in map {
                if value != key {
                    reverse.entry(value.clone()).or_insert_with(|| key.clone());
                    // (issue #393: on macOS a text naming keys is shown with the Mac's names)
                    let platform = with_platform_keys(key, value);
                    if platform != *value {
                        reverse.entry(platform).or_insert_with(|| key.clone());
                    }
                }
            }
        }
        s.reverse = Some(reverse);
        s.reverse_generation = generation;
    }
    s.reverse.as_ref().unwrap().get(shown).cloned().unwrap_or_else(|| shown.to_owned())
}

// (the C++'s per-thread cache of tr() results is a pure optimisation: the same lookup gives the same text)

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn language_list_and_tables() {
        let languages = languages();
        assert_eq!(languages[0].0, "en");
        assert_eq!(languages.len(), LANGUAGE_LIST.len()); // every table of resources/i18n is embedded
        for (id, _) in &languages {
            if *id != "en" {
                assert!(has_table(id));
                assert!(!table_text(id).is_empty());
            }
        }
        assert!(!is_new_translation("en"));
        assert!(!is_new_translation("pt-BR"));
        assert!(is_new_translation("de"));
    }

    #[test]
    fn table_parsing_keeps_the_last_of_a_key() {
        let text = "language: Deutsch\n\"A\" = \"B\"\n// c\n\"A\" = \"C\"\n\"x\\\"y\" = \"z\\n\"\n";
        let map = parse_table(text);
        assert_eq!(map.get("A").unwrap(), "C");
        assert_eq!(map.get("x\"y").unwrap(), "z\n");
    }

    #[test]
    fn translations_round_trip() {
        let _guard = STATE_LOCK.lock().unwrap();
        apply("de");
        let key = "Undo";
        let shown = tr(key);
        if shown != key {
            assert_eq!(english(&shown), key);
        }
        apply("en");
    }

    // (the global language state is shared by the tests in this binary)
    static STATE_LOCK: Mutex<()> = Mutex::new(());
}
