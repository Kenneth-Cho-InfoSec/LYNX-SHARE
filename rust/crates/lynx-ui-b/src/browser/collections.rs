//! Port of `src/core/BrowserCollections.h`: the Browser's seven colour collections (Starred is the first), their names
//! and visibility, the items' masks, the collection-name search and the settings text. The sidebar stays the host.

use std::collections::BTreeMap;

pub const COUNT: usize = 7;

const COLOUR_NAMES: [&str; COUNT] = ["Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Gray"];
const COLOUR_ARGB: [u32; COUNT] = [0xFFE5484D, 0xFFF08A2E, 0xFFE8C53A, 0xFF4CB96B, 0xFF4A90E2, 0xFF9B6DDB, 0xFF9AA0A6];

pub fn colour_name(collection: i32) -> &'static str {
    if collection >= 0 && (collection as usize) < COUNT { COLOUR_NAMES[collection as usize] } else { "" }
}

pub fn colour_argb(collection: i32) -> u32 {
    if collection >= 0 && (collection as usize) < COUNT { COLOUR_ARGB[collection as usize] } else { 0 }
}

pub const PLUGIN_PREFIX: &str = "plugin:";

/// A Plugin database entry is stored under its plugin key with this prefix.
pub fn plugin_item(plugin_key: &str) -> String {
    format!("{PLUGIN_PREFIX}{plugin_key}")
}

pub fn is_plugin_item(item: &str) -> bool {
    item.starts_with(PLUGIN_PREFIX)
}

pub fn plugin_key_of(item: &str) -> &str {
    item.strip_prefix(PLUGIN_PREFIX).unwrap_or("")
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

fn base_name(item: &str) -> &str {
    if is_plugin_item(item) {
        return plugin_key_of(item);
    }
    match item.rfind(['/', '\\']) {
        Some(cut) => &item[cut + 1..],
        None => item,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Store {
    pub labels: [Label; COUNT],
    /// Item -> bit mask of its collections (bit 0 = Starred); never 0.
    pub items: BTreeMap<String, u8>,
}

impl Default for Store {
    fn default() -> Self {
        let mut s = Store { labels: Default::default(), items: BTreeMap::new() };
        s.labels[0].shown = true;
        s
    }
}

impl Store {
    pub fn valid(collection: i32) -> bool {
        collection >= 0 && (collection as usize) < COUNT
    }

    /// The English name shown: the user's, else "Starred" / the colour.
    pub fn name(&self, collection: i32) -> String {
        if !Self::valid(collection) {
            return String::new();
        }
        let l = &self.labels[collection as usize];
        if !l.name.is_empty() {
            return l.name.clone();
        }
        if collection == 0 { "Starred".into() } else { colour_name(collection).into() }
    }

    pub fn has_own_name(&self, collection: i32) -> bool {
        Self::valid(collection) && !self.labels[collection as usize].name.is_empty()
    }

    pub fn rename(&mut self, collection: i32, name: &str) {
        if !Self::valid(collection) {
            return;
        }
        let clean = name.replace(['\n', '\r', '|'], " ");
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
        (0..COUNT as i32).filter(|&c| self.is_shown(c)).collect()
    }

    pub fn mask(&self, item: &str) -> u8 {
        self.items.get(item).copied().unwrap_or(0)
    }

    pub fn has(&self, item: &str, collection: i32) -> bool {
        Self::valid(collection) && (self.mask(item) >> collection) & 1 != 0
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

    /// `set` as the number keys and the item menu do it: an item put into a hidden collection shows it.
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

    pub fn items_of(&self, collection: i32) -> Vec<String> {
        if !Self::valid(collection) {
            return Vec::new();
        }
        self.items.iter().filter(|(_, bits)| (**bits >> collection) & 1 != 0).map(|(i, _)| i.clone()).collect()
    }

    pub fn count_of(&self, collection: i32) -> i32 {
        self.items_of(collection).len() as i32
    }

    /// A file or folder was renamed or moved: its labels go with it (and those below a folder).
    pub fn moved(&mut self, from: &str, to: &str) -> i32 {
        if from.is_empty() || from == to {
            return 0;
        }
        let mut changed = Vec::new();
        for item in self.items.keys().cloned().collect::<Vec<_>>() {
            let below = item.len() > from.len() && item.starts_with(from) && matches!(item.as_bytes()[from.len()], b'/' | b'\\');
            if item == from || below {
                let bits = self.items.remove(&item).unwrap();
                changed.push((format!("{to}{}", &item[from.len()..]), bits));
            }
        }
        for (item, bits) in &changed {
            *self.items.entry(item.clone()).or_default() |= bits;
        }
        changed.len() as i32
    }

    /// The search: items found through a collection's name. `names`: the names as the user sees them (None = English).
    pub fn search(&self, query: &str, names: Option<&[String; COUNT]>) -> Vec<String> {
        let words: Vec<String> = lower(query).split_whitespace().map(str::to_string).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let lowered: [String; COUNT] = std::array::from_fn(|c| lower(&names.map(|n| n[c].clone()).unwrap_or_else(|| self.name(c as i32))));
        let mut out = Vec::new();
        for (item, bits) in &self.items {
            let own = lower(base_name(item));
            let mut all = true;
            let mut by_label = false;
            for w in &words {
                let mut in_label = false;
                for c in 0..COUNT {
                    in_label = in_label || ((bits >> c) & 1 != 0 && lowered[c].contains(w.as_str()));
                }
                by_label = by_label || in_label;
                all = all && (in_label || own.contains(w.as_str()));
            }
            if all && by_label {
                out.push(item.clone());
            }
        }
        out
    }

    /// "label|<1..7>|<shown 0/1>|<name>" and "item|<mask 1..127>|<item>", one per line.
    pub fn to_text(&self) -> String {
        let mut out = String::from("lynx-browser-collections 1\n");
        for c in 0..COUNT {
            let l = &self.labels[c];
            out += &format!("label|{}|{}|{}\n", c + 1, if l.shown { 1 } else { 0 }, l.name);
        }
        for (item, bits) in &self.items {
            out += &format!("item|{bits}|{item}\n");
        }
        out
    }

    pub fn from_text(text: &str) -> Store {
        let mut s = Store::default();
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            let Some(a) = line.find('|') else { continue };
            let kind = &line[..a];
            let Some(b) = line[a + 1..].find('|').map(|b| a + 1 + b) else { continue };
            let Ok(number) = line[a + 1..b].parse::<i32>() else { continue };
            if kind == "label" && (1..=COUNT as i32).contains(&number) {
                let Some(c) = line[b + 1..].find('|').map(|c| b + 1 + c) else { continue };
                s.labels[(number - 1) as usize].shown = &line[b + 1..c] == "1";
                let name = line[c + 1..].to_string();
                s.rename(number - 1, &name);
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

    /// What goes on being written to the older file: the starred files and folders (no Plugin database entries).
    pub fn starred_paths(&self) -> Vec<String> {
        self.items_of(0).into_iter().filter(|i| !is_plugin_item(i)).collect()
    }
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
        assert_eq!((s.items_of(2), s.items_of(0)), (vec!["/b".to_string()], vec!["/a.wav".to_string()]));
        assert_eq!((s.count_of(6), s.count_of(5)), (1, 0));
        assert!(s.clear("/b") && !s.clear("/b"));
        assert_eq!(s.items.len(), 1);
        assert!(s.set("/a.wav", 0, false) && s.items.is_empty());
        assert!(!s.set("", 0, true) && !s.set("/x", 7, true) && !s.set("/x", -1, true) && !s.set("a\nb", 0, true));
    }

    #[test]
    fn live190ce_labels_names_and_round_trip() {
        let mut s = Store::default();
        assert!(s.label("/x", 3, true)); // a hidden collection shows when labelled
        assert!(s.is_shown(3));
        s.rename(1, "  Warm | tones \n ");
        assert_eq!(s.name(1), "Warm   tones");
        assert!(s.has_own_name(1));
        s.set_shown(1, false);
        assert_eq!(s.shown(), vec![0, 3]);
        s.set("/lib/Drums/kick.wav", 0, true);
        s.set("/lib/Drums", 1, true);
        assert_eq!(s.moved("/lib/Drums", "/lib/Perc"), 2);
        assert!(s.has("/lib/Perc/kick.wav", 0) && s.has("/lib/Perc", 1));
        let back = Store::from_text(&s.to_text());
        assert_eq!(back, s);
        assert_eq!(Store::from_text("garbage\nlabel|2|1|Drums\nitem|3|/f.wav\nitem|x|/g\n").name(1), "Drums");
        let old = Store::from_starred(&["/a".into(), plugin_item("gen:x")]);
        assert_eq!(old.starred_paths(), vec!["/a"]);
    }

    #[test]
    fn live190ce_search_finds_items_by_collection_name() {
        let mut s = Store::default();
        s.set("/music/kick.wav", 0, true);
        s.set("/music/snare.wav", 0, true);
        s.set("/music/snare.wav", 4, true);
        s.rename(4, "Favourites".into());
        assert!(s.search("starred", None).contains(&"/music/kick.wav".to_string()));
        assert_eq!(s.search("favourites", None), vec!["/music/snare.wav"]);
        assert_eq!(s.search("snare favourites", None), vec!["/music/snare.wav"]);
        assert!(s.search("snare", None).is_empty()); // by its own name only: the file search's business
        assert!(s.search("", None).is_empty());
        let names: [String; COUNT] = std::array::from_fn(|c| s.name(c as i32));
        assert_eq!(s.search("starred", Some(&names)), s.search("starred", None));
    }
}
