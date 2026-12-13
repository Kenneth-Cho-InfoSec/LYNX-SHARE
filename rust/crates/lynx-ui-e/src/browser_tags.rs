//! Port of `src/core/BrowserTags.h`: the Browser's tags (FL's tagging), the "a/b" tag tree and the
//! search box's `#tag` words and Tab completion. Used by `src/ui/BrowserTagsLive.inc` and
//! `src/ui/BrowserQol190qiParts.inc`; the tags panel's drawing stays the host.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};

// The owner's switch (Settings › LYNX extras, "browser.tabCompletes"): off, nothing shows greyed and
// Tab does what it did.
static TAB_COMPLETES: AtomicBool = AtomicBool::new(true);

pub fn tab_completes() -> bool {
    TAB_COMPLETES.load(Ordering::Relaxed)
}

pub fn set_tab_completes(on: bool) {
    TAB_COMPLETES.store(on, Ordering::Relaxed);
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t'])
}

/// A tag name as it is stored: trimmed, the characters the file format uses ('|', tab, line breaks,
/// ',') removed. '/' makes a tag a child of another: each part is trimmed and empty parts go.
pub fn clean_tag(name: &str) -> String {
    let filtered: String = name.chars().filter(|c| !matches!(c, '|' | '\t' | '\n' | '\r' | ',')).collect();
    let out = trim(&filtered);
    if !out.contains('/') {
        return out.to_string();
    }
    out.split('/')
        .map(trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

/// "Drums/Kick" -> "Drums" ("" for a top-level tag).
pub fn tag_parent(tag: &str) -> String {
    match tag.rfind('/') {
        Some(slash) => tag[..slash].to_string(),
        None => String::new(),
    }
}

/// "Drums/Kick" -> "Kick".
pub fn tag_leaf(tag: &str) -> String {
    match tag.rfind('/') {
        Some(slash) => tag[slash + 1..].to_string(),
        None => tag.to_string(),
    }
}

/// FL's "Add a tag" text: names separated by commas, each trimmed, empty ones and repeats (ASCII case
/// ignored) dropped.
pub fn split_tags(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for part in text.split(',') {
        let tag = clean_tag(part);
        if !tag.is_empty() && seen.insert(lower(&tag)) {
            out.push(tag);
        }
    }
    out
}

/// FL's tag filter logic (the tags panel's Any / All buttons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    /// Items that carry at least one of the picked tags.
    Any,
    /// Items that carry every picked tag.
    All,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagCount {
    pub name: String,
    pub items: i32,
}

/// Every tag the user made, by lower-case key -> its name as typed first, and item -> its tag keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Store {
    pub names: BTreeMap<String, String>,
    pub items: BTreeMap<String, BTreeSet<String>>,
}

impl Store {
    pub fn key(tag: &str) -> String {
        lower(&clean_tag(tag))
    }

    pub fn exists(&self, tag: &str) -> bool {
        self.names.contains_key(&Self::key(tag))
    }

    pub fn name_of(&self, tag: &str) -> String {
        match self.names.get(&Self::key(tag)) {
            Some(name) => name.clone(),
            None => clean_tag(tag),
        }
    }

    /// Makes the tag known (FL's tag list) without putting it on anything. Returns its stored name
    /// ("" = not a name).
    pub fn create(&mut self, tag: &str) -> String {
        let clean = clean_tag(tag);
        if clean.is_empty() {
            return String::new();
        }
        self.names.entry(lower(&clean)).or_insert(clean).clone()
    }

    pub fn has(&self, item: &str, tag: &str) -> bool {
        self.items.get(item).is_some_and(|tags| tags.contains(&Self::key(tag)))
    }

    /// Puts the tag on the item or takes it off. Returns whether anything changed.
    pub fn set(&mut self, item: &str, tag: &str, on: bool) -> bool {
        if item.is_empty() || item.contains('\n') {
            return false;
        }
        let k = Self::key(tag);
        if k.is_empty() {
            return false;
        }
        if on {
            self.create(tag);
            return self.items.entry(item.to_string()).or_default().insert(k);
        }
        let Some(tags) = self.items.get_mut(item) else {
            return false;
        };
        let removed = tags.remove(&k);
        if tags.is_empty() {
            self.items.remove(item);
        }
        removed
    }

    /// FL's "Add a tag": every name of `text` onto every item. Returns how many tag marks were added.
    pub fn add(&mut self, on_items: &[String], text: &str) -> i32 {
        let mut added = 0;
        for tag in split_tags(text) {
            for item in on_items {
                added += i32::from(self.set(item, &tag, true));
            }
        }
        added
    }

    /// The item's tags by their names, A-Z (ASCII case ignored).
    pub fn tags_of(&self, item: &str) -> Vec<String> {
        match self.items.get(item) {
            Some(tags) => tags.iter().map(|k| self.name_of(k)).collect(),
            None => Vec::new(),
        }
    }

    /// Every tag with the number of items that carry it, A-Z.
    pub fn all(&self) -> Vec<TagCount> {
        let mut counts: BTreeMap<&String, i32> = BTreeMap::new();
        for tags in self.items.values() {
            for k in tags {
                *counts.entry(k).or_insert(0) += 1;
            }
        }
        self.names
            .iter()
            .map(|(k, name)| TagCount { name: name.clone(), items: counts.get(k).copied().unwrap_or(0) })
            .collect()
    }

    /// FL's "Edit tags": a new name for a tag on every item (into an existing tag of that name: the
    /// two become one). Returns whether anything changed.
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        let old_key = Self::key(from);
        let clean = clean_tag(to);
        let new_key = lower(&clean);
        if old_key.is_empty() || new_key.is_empty() || !self.names.contains_key(&old_key) {
            return false;
        }
        if old_key == new_key {
            if self.names[&old_key] == clean {
                return false;
            }
            self.names.insert(old_key, clean); // only its case changes
            return true;
        }
        self.names.remove(&old_key);
        self.names.entry(new_key.clone()).or_insert(clean);
        for tags in self.items.values_mut() {
            if tags.remove(&old_key) {
                tags.insert(new_key.clone());
            }
        }
        true
    }

    /// FL's "Edit tags" › delete: the tag goes from the list and from every item. Returns how many
    /// items lost it.
    pub fn remove(&mut self, tag: &str) -> i32 {
        let k = Self::key(tag);
        self.names.remove(&k);
        let mut count = 0;
        self.items.retain(|_, tags| {
            if tags.remove(&k) {
                count += 1;
            }
            !tags.is_empty()
        });
        count
    }

    /// Whether a set of tag keys has `k` or a tag under it ("drums" has "drums/kick").
    pub fn has_or_below(tags: &BTreeSet<String>, k: &str) -> bool {
        if tags.contains(k) {
            return true;
        }
        let below = format!("{k}/");
        tags.iter().any(|t| t.starts_with(&below))
    }

    /// Does the item pass the tag filter? No tags picked: everything passes. A picked tag also takes
    /// the items of the tags under it.
    pub fn matches(&self, item: &str, picked: &[String], match_mode: Match) -> bool {
        if picked.is_empty() {
            return true;
        }
        let Some(tags) = self.items.get(item) else {
            return false;
        };
        for tag in picked {
            let inside = Self::has_or_below(tags, &Self::key(tag));
            if match_mode == Match::Any && inside {
                return true;
            }
            if match_mode == Match::All && !inside {
                return false;
            }
        }
        match_mode == Match::All
    }

    /// The items that pass the filter (none picked: none), in item order.
    pub fn filter(&self, picked: &[String], match_mode: Match) -> Vec<String> {
        if picked.is_empty() {
            return Vec::new();
        }
        self.items.keys().filter(|item| self.matches(item, picked, match_mode)).cloned().collect()
    }

    /// A file or folder was renamed or moved: its tags go with it (and those of everything below a
    /// folder).
    pub fn moved(&mut self, from: &str, to: &str) -> i32 {
        if from.is_empty() || from == to {
            return 0;
        }
        let mut changed: Vec<(String, BTreeSet<String>)> = Vec::new();
        let from_bytes = from.as_bytes();
        self.items.retain(|item, tags| {
            let below = item.len() > from.len()
                && item.as_bytes()[..from.len()] == *from_bytes
                && matches!(item.as_bytes()[from.len()], b'/' | b'\\');
            if item == from || below {
                changed.push((format!("{to}{}", &item[from.len()..]), tags.clone()));
                false
            } else {
                true
            }
        });
        let count = changed.len() as i32;
        for (item, tags) in changed {
            self.items.entry(item).or_default().extend(tags);
        }
        count
    }

    // --- the settings file -----------------------------------------------------------------------
    /// "tag|<name>" and "item|<names joined by tabs>|<item>", one per line.
    pub fn to_text(&self) -> String {
        let mut out = String::from("lynx-browser-tags 1\n");
        for name in self.names.values() {
            out += &format!("tag|{name}\n");
        }
        for (item, tags) in &self.items {
            let joined = tags.iter().map(|k| self.name_of(k)).collect::<Vec<_>>().join("\t");
            out += &format!("item|{joined}|{item}\n");
        }
        out
    }

    pub fn from_text(text: &str) -> Store {
        let mut s = Store::default();
        for line in text.lines() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if let Some(rest) = line.strip_prefix("tag|") {
                s.create(rest);
            } else if let Some(rest) = line.strip_prefix("item|") {
                let Some(bar) = rest.find('|') else { continue };
                if bar + 1 >= rest.len() {
                    continue;
                }
                let item = &rest[bar + 1..];
                for tag in rest[..bar].split('\t') {
                    s.set(item, tag, true);
                }
            }
        }
        s
    }
}

// --- "a/b" tags as a tree (the tags panel, the Tags menus) -------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagNode {
    pub name: String,
    pub path: String,
    /// A tag of that name exists (a group made only by its children's names does not).
    pub exists: bool,
    /// Items tagged with it exactly.
    pub items: i32,
    pub children: Vec<TagNode>,
}

fn child_named(list: &mut Vec<TagNode>, name: &str, path: &str) -> usize {
    let lowered = lower(name);
    if let Some(i) = list.iter().position(|n| lower(&n.name) == lowered) {
        return i;
    }
    let at = list.iter().position(|n| lower(&n.name) > lowered).unwrap_or(list.len());
    list.insert(at, TagNode { name: name.to_string(), path: path.to_string(), ..Default::default() });
    at
}

fn tree_insert(nodes: &mut Vec<TagNode>, parts: &[&str], prefix: &str, full: &TagCount) {
    let Some((part, rest)) = parts.split_first() else { return };
    let path = if prefix.is_empty() { part.to_string() } else { format!("{prefix}/{part}") };
    let i = child_named(nodes, part, &path);
    if rest.is_empty() {
        nodes[i].exists = true;
        nodes[i].items = full.items;
        nodes[i].name = tag_leaf(&full.name); // its own spelling, not a child's
    } else {
        tree_insert(&mut nodes[i].children, rest, &path, full);
    }
}

/// Every tag of `all` (`Store::all`: A-Z) under its parents; parents nobody made are groups
/// (`exists` false). Children keep the A-Z order (ASCII case ignored).
pub fn tag_tree(all: &[TagCount]) -> Vec<TagNode> {
    let mut roots: Vec<TagNode> = Vec::new();
    for t in all {
        let parts: Vec<&str> = t.name.split('/').collect();
        tree_insert(&mut roots, &parts, "", t);
    }
    roots
}

// --- the search box's Tab ---------------------------------------------------------------------

/// The last word of `query` completed to the shortest candidate that starts with it (ASCII case
/// ignored; equal lengths: A-Z) and is longer than it: a "#word" completes to a tag (tags with spaces
/// can't be a "#" word), any other word to one of `names` or else a tag. "#" alone takes the first
/// tag. Returns the whole new query; "" = nothing to complete.
pub fn complete_query(query: &str, tags: &[String], names: &[String]) -> String {
    if query.is_empty() || query.ends_with([' ', '\t']) {
        return String::new();
    }
    let start = match query.rfind([' ', '\t']) {
        Some(i) => i + 1,
        None => 0,
    };
    let word = &query[start..];
    let hashed = word.starts_with('#');
    let typed = lower(if hashed { &word[1..] } else { word });
    if !hashed && typed.is_empty() {
        return String::new();
    }
    let best = |list: &[String], no_spaces: bool| -> String {
        let mut found = String::new();
        for c in list {
            if c.len() <= typed.len() || (no_spaces && c.contains(' ')) {
                continue;
            }
            let Some(head) = c.get(..typed.len()) else { continue };
            if lower(head) != typed {
                continue;
            }
            if found.is_empty() || c.len() < found.len() || (c.len() == found.len() && lower(c) < lower(&found)) {
                found = c.clone();
            }
        }
        found
    };
    let mut found = if hashed { best(tags, true) } else { best(names, false) };
    if found.is_empty() && !hashed {
        found = best(tags, false);
    }
    if found.is_empty() {
        return String::new();
    }
    format!("{}{}{}", &query[..start], if hashed { "#" } else { "" }, found)
}

/// The search box: words starting with '#' pick tags, the rest is searched as before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagQuery {
    pub tags: Vec<String>,
    pub rest: String,
}

pub fn parse_query(query: &str) -> TagQuery {
    let mut q = TagQuery::default();
    for word in query.split_whitespace() {
        if word.len() > 1 && word.starts_with('#') {
            q.tags.push(clean_tag(&word[1..]));
        } else {
            if !q.rest.is_empty() {
                q.rest.push(' ');
            }
            q.rest += word;
        }
    }
    q
}

/// Does a name have every word of `text` in it (ASCII case ignored)? Empty text: yes.
pub fn name_has_words(name: &str, text: &str) -> bool {
    let lowered = lower(name);
    lower(text).split_whitespace().all(|w| lowered.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    // tests/Browser190izTests.inc
    #[test]
    fn browser190iz_add_a_tag_splits_commas_as_fl() {
        assert_eq!(split_tags("Kick,808,C#"), names(&["Kick", "808", "C#"]));
        assert_eq!(split_tags(" Kick , ,kick,Dark|Pad , "), names(&["Kick", "DarkPad"]));
        assert!(split_tags(",,  ,").is_empty());

        let mut s = Store::default();
        assert_eq!(s.add(&names(&["/s/kick.wav", "/s/kick2.wav"]), "Kick,808,C#"), 6);
        assert!(s.has("/s/kick.wav", "kick"));
        assert!(s.has("/s/kick2.wav", "C#"));
        assert_eq!(s.tags_of("/s/kick.wav"), names(&["808", "C#", "Kick"]));
        assert_eq!(s.add(&names(&["/s/kick.wav"]), "KICK"), 0);
        assert_eq!(s.name_of("kick"), "Kick");
    }

    #[test]
    fn browser190iz_tags_toggle_rename_delete() {
        let mut s = Store::default();
        s.add(&names(&["/a.wav"]), "Dark,Pad");
        s.add(&names(&["/b.wav"]), "Pad");
        assert!(s.set("/a.wav", "Dark", false));
        assert!(!s.has("/a.wav", "Dark"));
        assert!(!s.set("/a.wav", "Dark", false));
        assert_eq!(
            s.all(),
            vec![TagCount { name: "Dark".into(), items: 0 }, TagCount { name: "Pad".into(), items: 2 }]
        );
        assert!(s.rename("Pad", "Pads"));
        assert!(s.has("/a.wav", "Pads") && s.has("/b.wav", "pads"));
        s.add(&names(&["/c.wav"]), "Keys");
        assert!(s.rename("Keys", "pads"));
        assert!(s.has("/c.wav", "Pads"));
        assert_eq!(
            s.all(),
            vec![TagCount { name: "Dark".into(), items: 0 }, TagCount { name: "Pads".into(), items: 3 }]
        );
        assert!(!s.rename("pads", "Pads"));
        assert!(s.rename("pads", "PADS"));
        assert_eq!(s.all().last().unwrap().name, "PADS");
        assert!(!s.rename("nothing", "x"));
        assert!(!s.rename("Pads", " , "));
        assert_eq!(s.remove("Pads"), 3);
        assert!(s.items.is_empty());
        assert_eq!(s.all(), vec![TagCount { name: "Dark".into(), items: 0 }]);
        assert!(!s.set("", "x", true));
        assert!(!s.set("/a.wav", " ", true));
        assert!(!s.set("/a\nb.wav", "x", true));
    }

    #[test]
    fn browser190iz_tag_filter_any_all() {
        let mut s = Store::default();
        s.add(&names(&["/kick.wav"]), "Drum,808");
        s.add(&names(&["/snare.wav"]), "Drum");
        s.add(&names(&["/bass.wav"]), "808,Bass");
        assert_eq!(s.filter(&names(&["Drum", "808"]), Match::Any), names(&["/bass.wav", "/kick.wav", "/snare.wav"]));
        assert_eq!(s.filter(&names(&["Drum", "808"]), Match::All), names(&["/kick.wav"]));
        assert_eq!(s.filter(&names(&["bass"]), Match::All), names(&["/bass.wav"]));
        assert!(s.filter(&[], Match::Any).is_empty());
        assert!(s.matches("/anything.wav", &[], Match::All));
        assert!(!s.matches("/untagged.wav", &names(&["Drum"]), Match::Any));
    }

    #[test]
    fn browser190iz_tags_move_with_files_and_round_trip() {
        let mut s = Store::default();
        s.add(
            &names(&["/lib/Drums", "/lib/Drums/kick.wav", "/lib/Drumsy.wav", "plugin:lynx:gen:Synth"]),
            "Mine",
        );
        s.add(&names(&["/lib/Drums/kick.wav"]), "Kick");
        s.create("Unused");
        assert_eq!(s.moved("/lib/Drums", "/lib/Perc"), 2);
        assert!(s.has("/lib/Perc/kick.wav", "Kick") && s.has("/lib/Perc", "Mine"));
        assert!(s.has("/lib/Drumsy.wav", "Mine"));
        assert_eq!(s.moved("/x", "/x"), 0);

        let text = s.to_text();
        assert!(text.starts_with("lynx-browser-tags 1\n"));
        let back = Store::from_text(&text);
        assert_eq!(back, s);
        assert!(back.exists("unused"));
        let mut odd = Store::default();
        odd.set("/a|b.wav", "T", true);
        assert_eq!(Store::from_text(&(odd.to_text() + "junk\nitem|\nitem|x|\n")), odd);
    }

    #[test]
    fn browser190iz_hash_tag_query() {
        let q = parse_query("#808 kick #Dark  hard");
        assert_eq!(q.tags, names(&["808", "Dark"]));
        assert_eq!(q.rest, "kick hard");
        assert!(parse_query("#").tags.is_empty());
        assert_eq!(parse_query("#").rest, "#");
        assert!(name_has_words("Kick Hard 01.wav", "hard KICK"));
        assert!(!name_has_words("Kick.wav", "snare"));
        assert!(name_has_words("x", ""));
    }

    // tests/Picker190qiTests.inc
    #[test]
    fn picker190qi_search_tab_completion() {
        let tags = names(&["808", "Drums", "Drums/Kick", "Lo-fi keys"]);
        let names = names(&["Drum Loops", "Drums", "Vocals"]);
        assert_eq!(complete_query("#dr", &tags, &names), "#Drums");
        assert_eq!(complete_query("#Drums", &tags, &names), "#Drums/Kick");
        assert_eq!(complete_query("#lo", &tags, &names), "");
        assert_eq!(complete_query("#", &tags, &names), "#808");
        assert_eq!(complete_query("dr", &tags, &names), "Drums");
        assert_eq!(complete_query("kick vo", &tags, &names), "kick Vocals");
        assert_eq!(complete_query("80", &tags, &names), "808");
        assert_eq!(complete_query("zz", &tags, &names), "");
        assert_eq!(complete_query("dr ", &tags, &names), "");
        assert_eq!(complete_query("", &tags, &names), "");
        assert_eq!(complete_query("Vocals", &tags, &names), "");
    }

    #[test]
    fn picker190qi_tag_tree_and_batch() {
        assert_eq!(clean_tag(" Drums / Kick "), "Drums/Kick");
        assert_eq!(clean_tag("Drums//Kick/"), "Drums/Kick");
        assert_eq!(clean_tag("/"), "");
        assert_eq!(tag_parent("Drums/Kick"), "Drums");
        assert_eq!(tag_parent("Drums"), "");
        assert_eq!(tag_leaf("Drums/Acoustic/Kick"), "Kick");

        let mut s = Store::default();
        assert_eq!(s.add(&names(&["a.wav", "b.wav", "c.wav"]), "Drums/Kick, 808"), 6);
        assert_eq!(s.add(&names(&["d.wav"]), "Drums/Snare"), 1);
        assert_eq!(s.add(&names(&["e.wav"]), "Drums"), 1);
        assert!(s.has("b.wav", "drums/kick"));
        assert_eq!(s.filter(&names(&["Drums"]), Match::Any), names(&["a.wav", "b.wav", "c.wav", "d.wav", "e.wav"]));
        assert_eq!(s.filter(&names(&["Drums/Kick"]), Match::Any), names(&["a.wav", "b.wav", "c.wav"]));
        assert_eq!(s.filter(&names(&["Drums", "808"]), Match::All), names(&["a.wav", "b.wav", "c.wav"]));
        assert!(s.filter(&names(&["Dru"]), Match::Any).is_empty());
        s.add(&names(&["f.wav"]), "Synth/Lead/Saw");
        let tree = tag_tree(&s.all());
        assert_eq!(tree.len(), 3);
        assert_eq!((tree[0].name.as_str(), tree[0].exists, tree[0].items), ("808", true, 3));
        assert_eq!((tree[1].name.as_str(), tree[1].exists, tree[1].items), ("Drums", true, 1));
        assert_eq!(tree[1].children.len(), 2);
        assert_eq!(
            (tree[1].children[0].name.as_str(), tree[1].children[0].path.as_str(), tree[1].children[0].items),
            ("Kick", "Drums/Kick", 3)
        );
        assert_eq!(tree[1].children[1].name, "Snare");
        assert_eq!((tree[2].name.as_str(), tree[2].exists, tree[2].children.len()), ("Synth", false, 1));
        assert_eq!((tree[2].children[0].name.as_str(), tree[2].children[0].exists), ("Lead", false));
        assert_eq!(tree[2].children[0].children[0].path, "Synth/Lead/Saw");
        assert!(tree[2].children[0].children[0].exists);
        assert_eq!(Store::from_text(&s.to_text()), s);
    }
}
