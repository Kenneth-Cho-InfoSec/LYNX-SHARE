//! Port of `src/core/BrowserCollections.h`: the Browser's seven colour collections (Starred is the first),
//! the item bit masks, the collection search and the settings file. Used by `src/ui/BrowserComponent.h`;
//! the colours' drawing stays the host.

use std::collections::{BTreeMap, BTreeSet};

use lynx_ui_b::browser::view::ContentFilter;

use crate::browser_qol::user_hides;
use crate::browser_rows::lists;

pub const COUNT: usize = 7;
const PLUGIN_PREFIX: &str = "plugin:";

const COLOUR_NAMES: [&str; COUNT] = ["Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Gray"];
const COLOUR_ARGB: [u32; COUNT] =
    [0xFFE5484D, 0xFFF08A2E, 0xFFE8C53A, 0xFF4CB96B, 0xFF4A90E2, 0xFF9B6DDB, 0xFF9AA0A6];

/// The English default name of a collection ("Red", ...).
pub fn colour_name(collection: i32) -> &'static str {
    if (0..COUNT as i32).contains(&collection) { COLOUR_NAMES[collection as usize] } else { "" }
}

pub fn colour_argb(collection: i32) -> u32 {
    if (0..COUNT as i32).contains(&collection) { COLOUR_ARGB[collection as usize] } else { 0 }
}

/// A Plugin database entry is stored under its plugin key with this prefix.
pub fn plugin_item(plugin_key: &str) -> String {
    format!("{PLUGIN_PREFIX}{plugin_key}")
}

pub fn is_plugin_item(item: &str) -> bool {
    item.starts_with(PLUGIN_PREFIX)
}

pub fn plugin_key_of(item: &str) -> String {
    if is_plugin_item(item) { item[PLUGIN_PREFIX.len()..].to_string() } else { String::new() }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Label {
    /// The user's name; empty = the default.
    pub name: String,
    pub shown: bool,
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn base_name(item: &str) -> String {
    if is_plugin_item(item) {
        return plugin_key_of(item);
    }
    match item.rfind(['/', '\\']) {
        Some(cut) => item[cut + 1..].to_string(),
        None => item.to_string(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Store {
    pub labels: [Label; COUNT],
    /// Item -> bit mask of its collections (bit 0 = Starred); never 0.
    pub items: BTreeMap<String, u8>,
}

impl Default for Store {
    fn default() -> Store {
        let mut s = Store { labels: std::array::from_fn(|_| Label::default()), items: BTreeMap::new() };
        s.labels[0].shown = true;
        s
    }
}

impl Store {
    pub fn valid(collection: i32) -> bool {
        (0..COUNT as i32).contains(&collection)
    }

    /// The English name shown for a collection: the user's, else "Starred" / the colour.
    pub fn name(&self, collection: i32) -> String {
        if !Self::valid(collection) {
            return String::new();
        }
        let label = &self.labels[collection as usize];
        if !label.name.is_empty() {
            return label.name.clone();
        }
        if collection == 0 { "Starred".to_string() } else { colour_name(collection).to_string() }
    }

    pub fn has_own_name(&self, collection: i32) -> bool {
        Self::valid(collection) && !self.labels[collection as usize].name.is_empty()
    }

    pub fn rename(&mut self, collection: i32, name: &str) {
        if !Self::valid(collection) {
            return;
        }
        let clean: String = name.chars().map(|c| if matches!(c, '\n' | '\r' | '|') { ' ' } else { c }).collect();
        self.labels[collection as usize].name = clean.trim_matches(' ').to_string();
    }

    pub fn set_shown(&mut self, collection: i32, shown: bool) {
        if Self::valid(collection) {
            self.labels[collection as usize].shown = shown;
        }
    }

    pub fn is_shown(&self, collection: i32) -> bool {
        Self::valid(collection) && self.labels[collection as usize].shown
    }

    pub fn shown(&self) -> Vec<i32> {
        (0..COUNT as i32).filter(|&c| self.labels[c as usize].shown).collect()
    }

    pub fn mask(&self, item: &str) -> u8 {
        self.items.get(item).copied().unwrap_or(0)
    }

    pub fn has(&self, item: &str, collection: i32) -> bool {
        Self::valid(collection) && (self.mask(item) >> collection & 1) != 0
    }

    /// Puts the item into the collection or takes it out. Returns whether anything changed.
    pub fn set(&mut self, item: &str, collection: i32, on: bool) -> bool {
        if !Self::valid(collection) || item.is_empty() || item.contains('\n') {
            return false;
        }
        let before = self.mask(item);
        let bit = 1u8 << collection;
        let after = if on { before | bit } else { before & !bit };
        if after == before {
            return false;
        }
        if after == 0 {
            self.items.remove(item);
        } else {
            self.items.insert(item.to_string(), after);
        }
        true
    }

    /// `set` as the number keys and the item menu do it: an item put into a hidden collection shows that
    /// collection. Returns whether anything changed.
    pub fn label(&mut self, item: &str, collection: i32, on: bool) -> bool {
        let changed = self.set(item, collection, on);
        if on && self.has(item, collection) && !self.is_shown(collection) {
            self.set_shown(collection, true);
            return true;
        }
        changed
    }

    /// The number keys: in if it was out, out if it was in. Returns the new state.
    pub fn toggle(&mut self, item: &str, collection: i32) -> bool {
        let on = !self.has(item, collection);
        self.label(item, collection, on);
        self.has(item, collection)
    }

    /// Key 0: out of every collection. Returns whether it was in any.
    pub fn clear(&mut self, item: &str) -> bool {
        self.items.remove(item).is_some()
    }

    /// The items of a collection, by item text.
    pub fn items_of(&self, collection: i32) -> Vec<String> {
        if !Self::valid(collection) {
            return Vec::new();
        }
        self.items.iter().filter(|(_, bits)| (*bits >> collection & 1) != 0).map(|(item, _)| item.clone()).collect()
    }

    pub fn count_of(&self, collection: i32) -> i32 {
        self.items_of(collection).len() as i32
    }

    /// A file or folder was renamed or moved: its labels go with it (and those below a folder).
    pub fn moved(&mut self, from: &str, to: &str) -> i32 {
        if from.is_empty() || from == to {
            return 0;
        }
        let mut changed: Vec<(String, u8)> = Vec::new();
        let from_bytes = from.as_bytes();
        self.items.retain(|item, bits| {
            let below = item.len() > from.len()
                && item.as_bytes()[..from.len()] == *from_bytes
                && matches!(item.as_bytes()[from.len()], b'/' | b'\\');
            if item == from || below {
                changed.push((format!("{to}{}", &item[from.len()..]), *bits));
                false
            } else {
                true
            }
        });
        let count = changed.len() as i32;
        for (item, bits) in changed {
            let entry = self.items.entry(item).or_insert(0);
            *entry |= bits;
        }
        count
    }

    /// The search: the items found through a collection's name. Every word of `query` must be in the
    /// item's own name or in the name of one of its collections, and at least one word must be in a
    /// collection's name. `names`: the names as the user sees them (translated defaults); None = English.
    pub fn search(&self, query: &str, names: Option<&[String; COUNT]>) -> Vec<String> {
        let words: Vec<String> = lower(query).split_whitespace().map(str::to_string).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let lowered: [String; COUNT] = std::array::from_fn(|c| {
            let name = match names {
                Some(n) => n[c].clone(),
                None => self.name(c as i32),
            };
            lower(&name)
        });
        let mut out = Vec::new();
        for (item, bits) in &self.items {
            let own = lower(&base_name(item));
            let mut all = true;
            let mut by_label = false;
            for w in &words {
                let in_label = (0..COUNT).any(|c| (bits >> c & 1) != 0 && lowered[c].contains(w));
                by_label = by_label || in_label;
                all = all && (in_label || own.contains(w));
            }
            if all && by_label {
                out.push(item.clone());
            }
        }
        out
    }

    // --- the settings file -----------------------------------------------------------------------
    /// "label|<1..7>|<shown 0/1>|<name>" and "item|<mask 1..127>|<item>", one per line.
    pub fn to_text(&self) -> String {
        let mut out = String::from("lynx-browser-collections 1\n");
        for (c, label) in self.labels.iter().enumerate() {
            out += &format!("label|{}|{}|{}\n", c + 1, if label.shown { "1" } else { "0" }, label.name);
        }
        for (item, bits) in &self.items {
            out += &format!("item|{bits}|{item}\n");
        }
        out
    }

    pub fn from_text(text: &str) -> Store {
        let mut s = Store::default();
        for line in text.lines() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let Some(a) = line.find('|') else { continue };
            let kind = &line[..a];
            let Some(b_rel) = line[a + 1..].find('|') else { continue };
            let b = a + 1 + b_rel;
            let Ok(number) = line[a + 1..b].parse::<i32>() else { continue };
            if kind == "label" && (1..=COUNT as i32).contains(&number) {
                let Some(c_rel) = line[b + 1..].find('|') else { continue };
                let c = b + 1 + c_rel;
                s.labels[(number - 1) as usize].shown = &line[b + 1..c] == "1";
                s.rename(number - 1, &line[c + 1..]);
            } else if kind == "item" && number >= 1 && number < (1 << COUNT) && b + 1 < line.len() {
                s.items.insert(line[b + 1..].to_string(), number as u8);
            }
        }
        s
    }

    /// The older file: one starred path per line.
    pub fn from_starred(paths: &[String]) -> Store {
        let mut s = Store::default();
        for p in paths {
            s.set(p, 0, true);
        }
        s
    }

    /// What goes on being written to the older file: the starred files and folders (no Plugin database
    /// entries).
    pub fn starred_paths(&self) -> Vec<String> {
        self.items_of(0).into_iter().filter(|item| !is_plugin_item(item)).collect()
    }
}

/// The Browser's view state a collection search filters with (`BrowserComponent::collectionMatches`).
#[derive(Clone, Copy)]
pub struct CollectionQuery<'a> {
    pub query: &'a str,
    /// The collection names as the user sees them (`collectionName`).
    pub names: &'a [String; COUNT],
    /// The tab's / Live entry's filter (`activeFilter`).
    pub filter: ContentFilter,
    /// The user's chosen file types (`view.types`).
    pub types: &'a BTreeSet<String>,
    pub hidden_folder_names: &'a [String],
    /// The Browser's top-level folders, for the hidden-folder lookup (`userHides`).
    pub roots: &'a [String],
}

/// `BrowserComponent::collectionMatches`: the files found through the name of a collection they
/// are in, less the Plugin database entries, the files that are gone, the ones the filter or the
/// chosen types drop, and the hidden ones. `exists` is `juce::File (item).existsAsFile()`.
pub fn collection_matches(store: &Store, q: &CollectionQuery<'_>, exists: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    for item in store.search(q.query, Some(q.names)) {
        if is_plugin_item(&item) || !exists(&item) {
            continue;
        }
        let name = file_name(&item);
        if q.filter != ContentFilter::All && !lists(name, false, q.filter, q.types) {
            continue;
        }
        if user_hides(name, &item, false, q.types, q.hidden_folder_names, q.roots) {
            continue;
        }
        out.push(item);
    }
    out
}

/// `juce::File::getFileName`: after the last separator (either slash).
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/LiveBrowser190ceTests.inc
    #[test]
    fn live190ce_collections_start_as_the_one_starred_flag() {
        let s = Store::default();
        assert_eq!(COUNT, 7);
        assert_eq!(s.shown(), vec![0]);
        assert_eq!((s.name(0), s.name(1), s.name(6)), ("Starred".into(), "Orange".into(), "Gray".into()));
        assert_eq!((colour_name(0), colour_name(4)), ("Red", "Blue"));
        assert!(s.items.is_empty() && s.mask("/a.wav") == 0);
        for c in 0..COUNT as i32 {
            assert_eq!(colour_argb(c) >> 24, 0xFF);
        }
        assert_eq!((colour_argb(-1), colour_argb(7)), (0, 0));
        assert!(s.name(7).is_empty());
    }

    #[test]
    fn live190ce_an_item_carries_several_collections_at_once() {
        let mut s = Store::default();
        assert!(s.set("/a.wav", 0, true));
        assert!(!s.set("/a.wav", 0, true));
        assert!(s.toggle("/a.wav", 4));
        assert!(s.has("/a.wav", 0) && s.has("/a.wav", 4) && !s.has("/a.wav", 1));
        assert_eq!(s.mask("/a.wav"), 0b10001);
        assert!(!s.toggle("/a.wav", 4));
        assert_eq!(s.mask("/a.wav"), 0b00001);
        assert!(s.toggle("/b", 2) && s.toggle("/b", 6));
        assert_eq!(s.items_of(2), vec!["/b".to_string()]);
        assert_eq!(s.items_of(0), vec!["/a.wav".to_string()]);
        assert_eq!((s.count_of(6), s.count_of(5)), (1, 0));
        assert!(s.clear("/b") && !s.clear("/b"));
        assert_eq!(s.items.len(), 1);
        assert!(s.set("/a.wav", 0, false) && s.items.is_empty());
        assert!(!s.set("", 0, true) && !s.set("/x", 7, true) && !s.set("/x", -1, true) && !s.set("a\nb", 0, true));
        assert!(s.set(&plugin_item("lynx:fx:Reverb"), 1, true));
        assert!(is_plugin_item(&plugin_item("lynx:fx:Reverb")) && !is_plugin_item("/plugin:x"));
        assert_eq!(plugin_key_of(&plugin_item("lynx:fx:Reverb")), "lynx:fx:Reverb");
    }

    #[test]
    fn live190cy_labelling_with_a_hidden_collection_shows_it() {
        let mut s = Store::default();
        assert_eq!(s.shown(), vec![0]);
        assert!(s.toggle("/a.wav", 4));
        assert!(s.is_shown(4) && s.shown() == vec![0, 4]);
        assert!(!s.toggle("/a.wav", 4));
        assert!(s.is_shown(4));
        s.set_shown(4, false);
        assert!(s.label("/b", 4, true) && s.is_shown(4) && s.has("/b", 4));
        s.set_shown(2, false);
        assert!(!s.label("/b", 2, false) && !s.is_shown(2));
        assert!(s.label("/b", 0, true) && s.is_shown(0) && s.shown().len() == 2);
        assert!(!s.label("", 3, true) && !s.is_shown(3));
        let back = Store::from_text(&s.to_text());
        assert!(back.is_shown(4) && back.has("/b", 4));
    }

    #[test]
    fn live190ce_collections_round_trip_through_the_settings_file() {
        let mut s = Store::default();
        s.set("C:\\Samples\\Kick 01.wav", 0, true);
        s.set("C:\\Samples\\Kick 01.wav", 3, true);
        s.set("/home/u/Loops", 5, true);
        s.set(&plugin_item("vst3:ABCD"), 6, true);
        s.rename(3, "  Drums | fat\n ");
        s.set_shown(3, true);
        s.set_shown(0, false);
        assert_eq!(s.name(3), "Drums   fat");
        assert!(s.has_own_name(3) && !s.has_own_name(0));
        let text = s.to_text();
        let back = Store::from_text(&text);
        assert_eq!(back, s);
        assert_eq!(back.shown(), vec![3]);
        assert_eq!(back.to_text(), text);
        let odd = Store::from_text(
            "nonsense\nitem|0|/zero\nitem|999|/big\nitem|x|/nan\nitem|5|\nlabel|9|1|Nine\nlabel|2|1|Warm\r\nitem|2|/ok.wav\r\n",
        );
        assert_eq!(odd.items.len(), 1);
        assert_eq!(odd.mask("/ok.wav"), 2);
        assert_eq!(odd.name(1), "Warm");
        assert!(odd.is_shown(1) && odd.is_shown(0));
        let mut r = back;
        r.rename(3, "   ");
        assert!(!r.has_own_name(3) && r.name(3) == "Green");
    }

    #[test]
    fn live190ce_the_old_starred_file_becomes_collection_one() {
        let s = Store::from_starred(&["/a/kick.wav".into(), "/a/Loops".into(), "/a/kick.wav".into()]);
        assert_eq!(s.items.len(), 2);
        assert!(s.has("/a/kick.wav", 0) && s.has("/a/Loops", 0));
        assert_eq!(s.shown(), vec![0]);
        let mut t = s;
        t.set(&plugin_item("lynx:gen:Synth"), 0, true);
        t.set("/b/only-blue.wav", 4, true);
        assert_eq!(t.starred_paths(), vec!["/a/Loops".to_string(), "/a/kick.wav".to_string()]);
    }

    #[test]
    fn live190ce_labels_follow_a_moved_file_or_folder() {
        let mut s = Store::default();
        s.set("/lib/Drums", 1, true);
        s.set("/lib/Drums/kick.wav", 0, true);
        s.set("/lib/Drums2/other.wav", 0, true);
        s.set("/lib/new/kick.wav", 2, true);
        assert_eq!(s.moved("/lib/Drums", "/lib/new"), 2);
        assert!(s.has("/lib/new", 1) && s.mask("/lib/new/kick.wav") == 0b101 && s.has("/lib/Drums2/other.wav", 0));
        assert!(s.mask("/lib/Drums") == 0 && s.mask("/lib/Drums/kick.wav") == 0);
        assert_eq!(s.moved("/lib/new", "/lib/new"), 0);
        assert_eq!(s.moved("", "/x"), 0);
    }

    #[test]
    fn live190ce_search_finds_items_by_the_name_of_their_collection() {
        let mut s = Store::default();
        s.set("/s/Kick Hard.wav", 0, true);
        s.set("/s/Snare.wav", 0, true);
        s.set("/s/Kick Soft.wav", 3, true);
        s.set("/s/Pad.wav", 3, true);
        s.set(&plugin_item("lynx:fx:Reverb"), 3, true);
        s.rename(3, "Favourite Textures");
        assert_eq!(s.search("starred", None), vec!["/s/Kick Hard.wav".to_string(), "/s/Snare.wav".to_string()]);
        assert_eq!(s.search("TEXTURES", None).len(), 3);
        assert_eq!(s.search("starred kick", None), vec!["/s/Kick Hard.wav".to_string()]);
        assert_eq!(s.search("textures kick", None), vec!["/s/Kick Soft.wav".to_string()]);
        assert!(s.search("kick", None).is_empty() && s.search("", None).is_empty() && s.search("   ", None).is_empty());
        assert!(s.search("starred pad", None).is_empty());
        let mut names: [String; COUNT] = std::array::from_fn(|c| s.name(c as i32));
        names[0] = "Favoritos".to_string();
        assert_eq!(s.search("favoritos", Some(&names)).len(), 2);
        assert!(s.search("starred", Some(&names)).is_empty());
    }

    /// `BrowserComponent::collectionMatches` with `Browser190izTests.inc`'s send / listing rules:
    /// a collection's search results still pass the file test, the filter, the chosen types and
    /// the hidden-folder test; Plugin database entries and gone files never do.
    #[test]
    fn browser190iz_collection_matches_follow_the_browser_filters() {
        let mut s = Store::default();
        s.set("/music/Kick.wav", 0, true);
        s.set("/music/notes.txt", 0, true);
        s.set("/music/Song.flp", 0, true);
        s.set("/music/Secret/Snare.wav", 0, true);
        s.set("/music/Gone.wav", 0, true);
        s.set(&plugin_item("lynx:fx:Reverb"), 0, true);
        let names: [String; COUNT] = std::array::from_fn(|c| s.name(c as i32));
        let exists = |p: &str| p != "/music/Gone.wav" && !is_plugin_item(p);
        let none = BTreeSet::new();
        let roots = ["/music".to_string()];
        let base = CollectionQuery {
            query: "starred",
            names: &names,
            filter: ContentFilter::All,
            types: &none,
            hidden_folder_names: &[],
            roots: &roots,
        };
        let sorted = |store: &Store, q: &CollectionQuery<'_>| {
            let mut got = collection_matches(store, q, &exists);
            got.sort();
            got
        };
        assert_eq!(
            sorted(&s, &base),
            ["/music/Kick.wav", "/music/Secret/Snare.wav", "/music/Song.flp", "/music/notes.txt"]
        );
        // the tab's filter
        let audio = CollectionQuery { filter: ContentFilter::Audio, ..base };
        assert_eq!(sorted(&s, &audio), ["/music/Kick.wav", "/music/Secret/Snare.wav"]);
        // the user's chosen types
        let wav: BTreeSet<String> = ["wav".to_string()].into();
        let only_wav = CollectionQuery { types: &wav, ..audio };
        assert_eq!(sorted(&s, &only_wav), ["/music/Kick.wav", "/music/Secret/Snare.wav"]);
        // a hidden folder name
        let hidden = ["Secret".to_string()];
        let hiding = CollectionQuery { hidden_folder_names: &hidden, ..base };
        assert_eq!(sorted(&s, &hiding), ["/music/Kick.wav", "/music/Song.flp", "/music/notes.txt"]);
    }
}
