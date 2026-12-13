//! Port of `src/core/BrowserTags.h`: the Browser's user tags (a tag database of the user, not of a project), the tag
//! tree, the search box's Tab completion and its `#tag` words. The JUCE tag panel stays the host.

use std::collections::{BTreeMap, BTreeSet};

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// A tag name as it is stored: trimmed, the characters the file format uses removed; `/` makes a tag a child of
/// another ("Drums / /Kick/" = "Drums/Kick").
pub fn clean_tag(name: &str) -> String {
    let filtered: String = name.chars().filter(|c| !matches!(c, '|' | '\t' | '\n' | '\r' | ',')).collect();
    let out = filtered.trim_matches([' ', '\t']);
    if !out.contains('/') {
        return out.to_string();
    }
    out.split('/').map(|p| p.trim_matches([' ', '\t'])).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/")
}

/// "Drums/Kick" -> "Drums" ("" for a top-level tag).
pub fn tag_parent(tag: &str) -> &str {
    tag.rfind('/').map(|s| &tag[..s]).unwrap_or("")
}

/// "Drums/Kick" -> "Kick".
pub fn tag_leaf(tag: &str) -> &str {
    tag.rfind('/').map(|s| &tag[s + 1..]).unwrap_or(tag)
}

/// FL's "Add a tag" text: names separated by commas, trimmed, empty ones and repeats (ASCII case ignored) dropped.
pub fn split_tags(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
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
    Any,
    All,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagCount {
    pub name: String,
    pub items: i32,
}

/// The user's tag database.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Store {
    /// Every tag the user made, by lower-case key -> its name as typed first.
    pub names: BTreeMap<String, String>,
    /// Item -> the lower-case keys of its tags; never empty.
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
        self.names.get(&Self::key(tag)).cloned().unwrap_or_else(|| clean_tag(tag))
    }

    /// Makes the tag known without putting it on anything. Returns its stored name ("" = not a name).
    pub fn create(&mut self, tag: &str) -> String {
        let clean = clean_tag(tag);
        if clean.is_empty() {
            return String::new();
        }
        self.names.entry(lower(&clean)).or_insert(clean).clone()
    }

    pub fn has(&self, item: &str, tag: &str) -> bool {
        self.items.get(item).is_some_and(|t| t.contains(&Self::key(tag)))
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
    pub fn add(&mut self, on_items: &[&str], text: &str) -> i32 {
        let mut added = 0;
        for tag in split_tags(text) {
            for item in on_items {
                added += i32::from(self.set(item, &tag, true));
            }
        }
        added
    }

    /// The item's tags by their names, A-Z.
    pub fn tags_of(&self, item: &str) -> Vec<String> {
        self.items.get(item).map(|tags| tags.iter().map(|k| self.name_of(k)).collect()).unwrap_or_default()
    }

    /// Every tag with the number of items that carry it, A-Z.
    pub fn all(&self) -> Vec<TagCount> {
        let mut counts: BTreeMap<&String, i32> = BTreeMap::new();
        for tags in self.items.values() {
            for k in tags {
                *counts.entry(k).or_default() += 1;
            }
        }
        self.names.iter().map(|(k, name)| TagCount { name: name.clone(), items: counts.get(k).copied().unwrap_or(0) }).collect()
    }

    /// FL's "Edit tags": a new name everywhere; into an existing tag the two become one.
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
            self.names.insert(old_key, clean);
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

    /// FL's "Edit tags" › delete: from the list and every item. Returns how many items lost it.
    pub fn remove(&mut self, tag: &str) -> i32 {
        let k = Self::key(tag);
        self.names.remove(&k);
        let mut count = 0;
        self.items.retain(|_, tags| {
            count += i32::from(tags.remove(&k));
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
        tags.range(below.clone()..).next().is_some_and(|t| t.starts_with(&below))
    }

    /// Does the item pass the tag filter? No tags picked: everything passes. A picked tag also takes the items of
    /// the tags under it.
    pub fn matches(&self, item: &str, picked: &[&str], match_: Match) -> bool {
        if picked.is_empty() {
            return true;
        }
        let Some(tags) = self.items.get(item) else {
            return false;
        };
        for tag in picked {
            let inside = Self::has_or_below(tags, &Self::key(tag));
            if match_ == Match::Any && inside {
                return true;
            }
            if match_ == Match::All && !inside {
                return false;
            }
        }
        match_ == Match::All
    }

    /// The items that pass the filter (none picked: none), in item order.
    pub fn filter(&self, picked: &[&str], match_: Match) -> Vec<String> {
        if picked.is_empty() {
            return Vec::new();
        }
        self.items.keys().filter(|i| self.matches(i, picked, match_)).cloned().collect()
    }

    /// A file or folder was renamed or moved: its tags go with it (and those below a folder).
    pub fn moved(&mut self, from: &str, to: &str) -> i32 {
        if from.is_empty() || from == to {
            return 0;
        }
        let mut changed = Vec::new();
        let keys: Vec<String> = self.items.keys().cloned().collect();
        for item in keys {
            let below = item.len() > from.len()
                && item.starts_with(from)
                && matches!(item.as_bytes()[from.len()], b'/' | b'\\');
            if item == from || below {
                let tags = self.items.remove(&item).unwrap();
                changed.push((format!("{to}{}", &item[from.len()..]), tags));
            }
        }
        for (item, tags) in &changed {
            self.items.entry(item.clone()).or_default().extend(tags.iter().cloned());
        }
        changed.len() as i32
    }

    /// "tag|<name>" and "item|<names joined by tabs>|<item>", one per line.
    pub fn to_text(&self) -> String {
        let mut out = String::from("lynx-browser-tags 1\n");
        for name in self.names.values() {
            out += &format!("tag|{name}\n");
        }
        for (item, tags) in &self.items {
            let joined: Vec<String> = tags.iter().map(|k| self.name_of(k)).collect();
            out += &format!("item|{}|{item}\n", joined.join("\t"));
        }
        out
    }

    pub fn from_text(text: &str) -> Store {
        let mut s = Store::default();
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if let Some(name) = line.strip_prefix("tag|") {
                s.create(name);
            } else if let Some(rest) = line.strip_prefix("item|") {
                let Some(bar) = rest.find('|') else {
                    continue;
                };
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

/// A tag in the tree the tags panel and the Tags menus show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagNode {
    pub name: String,
    pub path: String,
    /// A tag of that name exists (a group made only by its children's names does not).
    pub exists: bool,
    /// Items tagged with it exactly.
    pub items: i32,
    pub children: Vec<TagNode>,
}

/// Every tag of `all` under its parents; parents nobody made are groups.
pub fn tag_tree(all: &[TagCount]) -> Vec<TagNode> {
    fn child_index(list: &mut Vec<TagNode>, name: &str, path: &str) -> usize {
        if let Some(i) = list.iter().position(|n| lower(&n.name) == lower(name)) {
            return i;
        }
        let lowered = lower(name);
        let at = list.iter().position(|n| lower(&n.name) > lowered).unwrap_or(list.len());
        list.insert(at, TagNode { name: name.into(), path: path.into(), exists: false, items: 0, children: Vec::new() });
        at
    }
    let mut roots = Vec::new();
    for t in all {
        let mut level = &mut roots;
        let mut path = String::new();
        for part in t.name.split('/') {
            if !path.is_empty() {
                path.push('/');
            }
            path += part;
            let i = child_index(level, part, &path);
            level = &mut level[i].children;
        }
        if let Some(node) = find_node(&mut roots, &t.name) {
            node.exists = true;
            node.items = t.items;
            node.name = tag_leaf(&t.name).to_string(); // (its own spelling, not a child's)
        }
    }
    roots
}

fn find_node<'a>(list: &'a mut [TagNode], path: &str) -> Option<&'a mut TagNode> {
    for n in list.iter_mut() {
        if n.path == path {
            return Some(n);
        }
        if let Some(found) = find_node(&mut n.children, path) {
            return Some(found);
        }
    }
    None
}

/// The last word of `query` completed to the shortest candidate that starts with it: a "#word" completes to a tag,
/// any other word to a folder name or else a tag. Returns the whole new query ("" = nothing).
pub fn complete_query(query: &str, tags: &[String], names: &[String]) -> String {
    if query.is_empty() || query.ends_with(char::is_whitespace) {
        return String::new();
    }
    let start = query.rfind([' ', '\t']).map(|i| i + 1).unwrap_or(0);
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
            if lower(&c[..typed.len().min(c.len())]) != typed {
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

/// The search box's words starting with '#' as tags, the rest as text.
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

    // tests/Browser190izTests.inc
    #[test]
    fn browser190iz_tags_parse_and_store() {
        assert_eq!(split_tags("Kick,808,C#"), vec!["Kick", "808", "C#"]);
        assert_eq!(split_tags(" Kick , ,kick,Dark|Pad , "), vec!["Kick", "DarkPad"]);
        assert!(split_tags(",,  ,").is_empty());

        let mut s = Store::default();
        assert_eq!(s.add(&["/s/kick.wav", "/s/kick2.wav"], "Kick,808,C#"), 6);
        assert!(s.has("/s/kick.wav", "kick"));
        assert!(s.has("/s/kick2.wav", "C#"));
        assert_eq!(s.tags_of("/s/kick.wav"), vec!["808", "C#", "Kick"]);
        assert_eq!(s.add(&["/s/kick.wav"], "KICK"), 0);
        assert_eq!(s.name_of("kick"), "Kick");
    }

    #[test]
    fn browser190iz_tags_toggle_rename_delete() {
        let mut s = Store::default();
        s.add(&["/a.wav"], "Dark,Pad");
        s.add(&["/b.wav"], "Pad");
        assert!(s.set("/a.wav", "Dark", false));
        assert!(!s.has("/a.wav", "Dark"));
        assert!(!s.set("/a.wav", "Dark", false));
        assert_eq!(s.all(), vec![TagCount { name: "Dark".into(), items: 0 }, TagCount { name: "Pad".into(), items: 2 }]);
        assert!(s.rename("Pad", "Pads"));
        assert!(s.has("/a.wav", "Pads") && s.has("/b.wav", "pads"));
        s.add(&["/c.wav"], "Keys");
        assert!(s.rename("Keys", "pads"));
        assert!(s.has("/c.wav", "Pads"));
        assert_eq!(s.all(), vec![TagCount { name: "Dark".into(), items: 0 }, TagCount { name: "Pads".into(), items: 3 }]);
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
    fn browser190iz_tags_filter() {
        let mut s = Store::default();
        s.add(&["/kick.wav"], "Drum,808");
        s.add(&["/snare.wav"], "Drum");
        s.add(&["/bass.wav"], "808,Bass");
        assert_eq!(s.filter(&["Drum", "808"], Match::Any), vec!["/bass.wav", "/kick.wav", "/snare.wav"]);
        assert_eq!(s.filter(&["Drum", "808"], Match::All), vec!["/kick.wav"]);
        assert_eq!(s.filter(&["bass"], Match::All), vec!["/bass.wav"]);
        assert!(s.filter(&[], Match::Any).is_empty());
        assert!(s.matches("/anything.wav", &[], Match::All));
        assert!(!s.matches("/untagged.wav", &["Drum"], Match::Any));
    }

    #[test]
    fn browser190iz_tags_move_with_files_and_round_trip() {
        let mut s = Store::default();
        s.add(&["/lib/Drums", "/lib/Drums/kick.wav", "/lib/Drumsy.wav", "plugin:lynx:gen:Synth"], "Mine");
        s.add(&["/lib/Drums/kick.wav"], "Kick");
        s.create("Unused");
        assert_eq!(s.moved("/lib/Drums", "/lib/Perc"), 2);
        assert!(s.has("/lib/Perc/kick.wav", "Kick") && s.has("/lib/Perc", "Mine"));
        assert!(s.has("/lib/Drumsy.wav", "Mine"));
        assert_eq!(s.moved("/x", "/x"), 0);
        let text = s.to_text();
        assert_eq!(Store::from_text(&text), s);
        assert_eq!(Store::from_text("garbage\ntag|x\nitem|a\tb|/f.wav\nitem|no bar\n").tags_of("/f.wav"), vec!["a", "b"]);
    }

    #[test]
    fn the_tag_tree_puts_children_under_their_parents() {
        let all = vec![
            TagCount { name: "Drums/Kick".into(), items: 2 },
            TagCount { name: "Drums".into(), items: 1 },
            TagCount { name: "Bass".into(), items: 3 },
        ];
        let tree = tag_tree(&all);
        assert_eq!(tree.len(), 2);
        assert_eq!(tree[0].name, "Bass");
        assert_eq!(tree[1].name, "Drums");
        assert!(tree[1].exists && tree[1].items == 1);
        assert_eq!(tree[1].children.len(), 1);
        assert_eq!((tree[1].children[0].name.as_str(), tree[1].children[0].path.as_str(), tree[1].children[0].items), ("Kick", "Drums/Kick", 2));
        assert_eq!(tag_parent("Drums/Kick"), "Drums");
        assert_eq!(tag_leaf("Drums/Kick"), "Kick");
        assert_eq!(tag_parent("Bass"), "");
    }

    #[test]
    fn tab_completion_and_hash_queries() {
        let tags = vec!["Trap".to_string(), "Trance".to_string(), "Dark Pad".to_string()];
        let names = vec!["Samples".to_string(), "Synths".to_string()];
        assert_eq!(complete_query("", &tags, &names), "");
        assert_eq!(complete_query("kick ", &tags, &names), "");
        assert_eq!(complete_query("tra", &tags, &names), "Trap");
        assert_eq!(complete_query("sa tra", &tags, &names), "sa Trap");
        // a "#" word is a tag without spaces: "Dark Pad" can't be one
        assert_eq!(complete_query("#dar", &tags, &names), "");
        assert_eq!(complete_query("#", &tags, &names), "#Trap");
        assert_eq!(complete_query("x", &tags, &names), "");
        let q = parse_query("#808 kick #Trap snare");
        assert_eq!(q.tags, vec!["808", "Trap"]);
        assert_eq!(q.rest, "kick snare");
        assert!(name_has_words("Kick 808", "kick 808"));
        assert!(!name_has_words("Kick 808", "kick snare"));
        assert!(name_has_words("anything", ""));
    }
}
