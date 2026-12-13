//! Port of `src/core/MenuCustom.h`: the user's own menus (Customize › Menus).
//!
//! Per menu: items hidden or shown, moved, separators added, an item coloured. LYNX's menus are built in code each
//! time they open, so the user's menu is a filter that runs over the menu just built ([`arrange`]). Items are known by
//! a key, their English text. Saved per user (settings folder, menus.txt). No JUCE.

use std::collections::BTreeMap;

pub const COLOUR_COUNT: usize = 7;

const COLOUR_NAMES: [&str; COLOUR_COUNT] = ["No colour", "Red", "Orange", "Yellow", "Green", "Blue", "Purple"];
const COLOUR_ARGB: [u32; COLOUR_COUNT] = [0, 0xffef5350, 0xffff9f43, 0xffe6c229, 0xff4cc76a, 0xff4a9df8, 0xffb07cf0];

pub fn colour_name(c: i32) -> &'static str {
    COLOUR_NAMES[c.clamp(0, COLOUR_COUNT as i32 - 1) as usize]
}

pub fn colour_argb(c: i32) -> u32 {
    COLOUR_ARGB[c.clamp(0, COLOUR_COUNT as i32 - 1) as usize]
}

pub fn is_user_separator(key: &str) -> bool {
    key.starts_with("+sep:")
}

pub fn is_separator(key: &str) -> bool {
    key.starts_with("sep:") || is_user_separator(key)
}

pub fn is_header(key: &str) -> bool {
    key.starts_with("head:")
}

/// A key or id as it may be saved (one line: no tabs or line breaks).
pub fn clean(s: &str) -> String {
    s.chars().map(|c| if c == '\t' || c == '\n' || c == '\r' { ' ' } else { c }).collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub hidden: bool,
    pub colour: i32,
}

/// One menu's edits. `ordered`: `entries` is the whole menu in the user's order; else `entries` lists only the items
/// hidden or coloured and the menu keeps its own order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    pub ordered: bool,
    pub entries: Vec<Entry>,
}

impl Menu {
    pub fn is_empty(&self) -> bool {
        if self.ordered {
            return false;
        }
        !self.entries.iter().any(|e| e.hidden || e.colour != 0)
    }

    pub fn find(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }
}

/// A user separator key not used in `m` yet.
pub fn new_separator_key(m: &Menu) -> String {
    let mut n = 1;
    loop {
        let key = format!("+sep:{n}");
        if m.find(&key).is_none() {
            return key;
        }
        n += 1;
    }
}

/// What the menu built now has, in its order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Live {
    pub key: String,
    pub separator: bool,
    pub header: bool,
}

/// One row of the menu shown: a live item (its index in the built menu) or a user separator.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    /// index into the built menu, or -1 for a separator the user added
    pub live: i32,
    pub key: String,
    pub hidden: bool,
    pub colour: i32,
    pub separator: bool,
    pub header: bool,
}

/// The menu in the user's order with every row, hidden ones too.
pub fn arrange_all(live: &[Live], m: Option<&Menu>) -> Vec<Placed> {
    let live_row = |i: usize| {
        let mut p = Placed {
            live: i as i32,
            key: live[i].key.clone(),
            separator: live[i].separator,
            header: live[i].header,
            ..Placed::default()
        };
        if let Some(m) = m {
            if let Some(e) = m.find(&p.key) {
                p.hidden = e.hidden;
                p.colour = if p.separator { 0 } else { e.colour };
            }
        }
        p
    };
    let Some(m) = m.filter(|m| m.ordered) else {
        return (0..live.len()).map(live_row).collect();
    };
    let mut live_index: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, l) in live.iter().enumerate() {
        live_index.entry(l.key.as_str()).or_insert(i);
    }
    let mut placed = vec![false; live.len()];
    let mut rows: Vec<Placed> = Vec::with_capacity(live.len() + 4);
    for e in &m.entries {
        if is_user_separator(&e.key) {
            rows.push(Placed {
                key: e.key.clone(),
                separator: true,
                hidden: e.hidden,
                ..Placed::default()
            });
            continue;
        }
        let Some(&i) = live_index.get(e.key.as_str()) else { continue };
        if placed[i] {
            continue;
        }
        placed[i] = true;
        rows.push(live_row(i));
    }
    // the items the edit did not know: after the item they follow in the built menu (or first)
    for i in 0..live.len() {
        if placed[i] {
            continue;
        }
        let mut at = 0;
        for j in (0..i).rev() {
            if placed[j] {
                if let Some(r) = rows.iter().position(|p| p.live == j as i32) {
                    at = r + 1;
                }
                break;
            }
        }
        rows.insert(at, live_row(i));
        placed[i] = true;
    }
    rows
}

/// The rows the menu shows: hidden rows out; a section header whose items are all hidden goes too; no separator first,
/// last or twice in a row.
pub fn arrange(live: &[Live], m: Option<&Menu>) -> Vec<Placed> {
    let mut rows = arrange_all(live, m);
    // a header with only hidden items under it (up to the next header or separator)
    for r in 0..rows.len() {
        if !rows[r].header || rows[r].hidden {
            continue;
        }
        let mut shown = 0;
        let mut hidden = 0;
        let mut k = r + 1;
        while k < rows.len() && !rows[k].header && !rows[k].separator {
            if rows[k].hidden {
                hidden += 1;
            } else {
                shown += 1;
            }
            k += 1;
        }
        if shown == 0 && hidden > 0 {
            rows[r].hidden = true;
        }
    }
    let mut out: Vec<Placed> = Vec::with_capacity(rows.len());
    for p in rows {
        if p.hidden {
            continue;
        }
        if p.separator && (out.is_empty() || out.last().unwrap().separator) {
            continue;
        }
        out.push(p);
    }
    while out.last().is_some_and(|p| p.separator) {
        out.pop();
    }
    out
}

/// Every menu's edits, by menu id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Store {
    pub menus: BTreeMap<String, Menu>,
}

impl Store {
    pub fn is_empty(&self) -> bool {
        self.menus.values().all(|m| m.is_empty())
    }

    pub fn find(&self, id: &str) -> Option<&Menu> {
        self.menus.get(id).filter(|m| !m.is_empty())
    }

    /// `id` or one of its submenus has edits.
    pub fn touches(&self, id: &str) -> bool {
        if self.find(id).is_some() {
            return true;
        }
        let prefix = format!("{id} > ");
        self.menus
            .range(prefix.clone()..)
            .take_while(|(k, _)| k.starts_with(&prefix))
            .any(|(_, m)| !m.is_empty())
    }

    /// The menu and its submenus back to LYNX's own.
    pub fn reset(&mut self, id: &str) {
        self.menus.remove(id);
        let prefix = format!("{id} > ");
        let keys: Vec<String> = self
            .menus
            .range(prefix.clone()..)
            .take_while(|(k, _)| k.starts_with(&prefix))
            .map(|(k, _)| k.clone())
            .collect();
        for k in keys {
            self.menus.remove(&k);
        }
    }

    /// "lynx-menus 1", then per menu "menu<TAB>id<TAB>ordered", then its entries "item<TAB>hidden<TAB>colour<TAB>key".
    pub fn to_string(&self) -> String {
        let mut s = String::from("lynx-menus 1\n");
        for (id, m) in &self.menus {
            if m.is_empty() {
                continue;
            }
            s += &format!("menu\t{}\t{}\n", clean(id), if m.ordered { "1" } else { "0" });
            for e in &m.entries {
                if m.ordered || e.hidden || e.colour != 0 {
                    s += &format!(
                        "item\t{}\t{}\t{}\n",
                        if e.hidden { "1" } else { "0" },
                        e.colour.clamp(0, COLOUR_COUNT as i32 - 1),
                        clean(&e.key)
                    );
                }
            }
        }
        s
    }

    pub fn from_string(text: &str) -> Store {
        let mut store = Store::default();
        let mut current: Option<String> = None;
        for line in text.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() == 3 && f[0] == "menu" && !f[1].is_empty() {
                let m = store.menus.entry(f[1].to_owned()).or_default();
                *m = Menu { ordered: f[2] == "1", entries: Vec::new() };
                current = Some(f[1].to_owned());
            } else if f.len() == 4 && f[0] == "item" && current.is_some() && !f[3].is_empty() {
                let e = Entry {
                    key: f[3].to_owned(),
                    hidden: f[1] == "1",
                    colour: atoi(f[2]).clamp(0, COLOUR_COUNT as i32 - 1),
                };
                let m = store.menus.get_mut(current.as_ref().unwrap()).unwrap();
                if m.find(&e.key).is_none() {
                    m.entries.push(e);
                }
            }
        }
        store.menus.retain(|_, m| !m.is_empty());
        store
    }
}

fn atoi(s: &str) -> i32 {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut end = 0;
    if end < b.len() && (b[end] == b'+' || b[end] == b'-') {
        end += 1;
    }
    let digits = end;
    while end < b.len() && b[end].is_ascii_digit() {
        end += 1;
    }
    if end == digits {
        return 0;
    }
    t[..end].parse().unwrap_or(0)
}

/// The menus Customize › Menus lists (their ids are their English names; tr() shows them).
pub fn main_menus() -> &'static [&'static str] {
    &["File", "Edit", "Add", "Patterns", "View", "Options", "Tools", "Help"]
}

pub fn context_menus() -> &'static [&'static str] {
    &["Playlist track", "Playlist clip", "Playlist audio clip", "Channel Rack channel", "Mixer insert", "Piano Roll"]
}

/// The editor's operations on the rows `arrange_all` gave.
pub fn from_rows(rows: &[Placed]) -> Menu {
    Menu {
        ordered: true,
        entries: rows
            .iter()
            .map(|p| Entry { key: p.key.clone(), hidden: p.hidden, colour: p.colour })
            .collect(),
    }
}

/// The edit of a menu whose rows are in LYNX's own order and only hidden / coloured: kept unordered.
pub fn from_rows_keeping_order(rows: &[Placed]) -> Menu {
    Menu {
        ordered: false,
        entries: rows
            .iter()
            .filter(|p| p.hidden || p.colour != 0)
            .map(|p| Entry { key: p.key.clone(), hidden: p.hidden, colour: p.colour })
            .collect(),
    }
}

pub fn rows_in_own_order(rows: &[Placed]) -> bool {
    let mut last = -1;
    for p in rows {
        if p.live < 0 || p.live < last {
            return false;
        }
        last = p.live;
    }
    true
}

pub fn menu_of(rows: &[Placed]) -> Menu {
    if rows_in_own_order(rows) { from_rows_keeping_order(rows) } else { from_rows(rows) }
}

pub fn move_row(rows: &mut [Placed], row: i32, delta: i32) -> bool {
    let to = row + delta;
    if row < 0 || to < 0 || row as usize >= rows.len() || to as usize >= rows.len() {
        return false;
    }
    rows.swap(row as usize, to as usize);
    true
}

/// A separator after `row` (or first when row < 0); the row it is at.
pub fn add_separator(rows: &mut Vec<Placed>, row: i32) -> i32 {
    let keys = from_rows(rows);
    let at = (row + 1).clamp(0, rows.len() as i32);
    rows.insert(
        at as usize,
        Placed { key: new_separator_key(&keys), separator: true, ..Placed::default() },
    );
    at
}

/// Only a separator the user added can be removed (the others are hidden).
pub fn remove_row(rows: &mut Vec<Placed>, row: i32) -> bool {
    if row < 0 || row as usize >= rows.len() || !is_user_separator(&rows[row as usize].key) {
        return false;
    }
    rows.remove(row as usize);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(keys: &[&str]) -> Vec<Live> {
        keys.iter()
            .map(|k| Live { key: (*k).to_owned(), separator: is_separator(k), header: is_header(k) })
            .collect()
    }

    fn keys(rows: &[Placed]) -> String {
        let mut s = String::new();
        for r in rows {
            s += &(if s.is_empty() { String::new() } else { ",".to_owned() });
            s += if r.separator { "-" } else { r.key.as_str() };
        }
        s
    }

    // tests/Menus190trTests.inc
    #[test]
    fn untouched_menu_is_as_built() {
        let l = live(&["New", "Open...", "sep:Open...", "Save", "Save as...", "sep:Save as...", "Exit"]);
        assert_eq!(keys(&arrange(&l, None)), "New,Open...,-,Save,Save as...,-,Exit");
        let s = Store::default();
        assert!(s.is_empty() && s.find("File").is_none() && !s.touches("File"));
        assert!(Store::from_string(&s.to_string()).menus.is_empty());
    }

    #[test]
    fn hide_colour_move_separators() {
        let l = live(&["New", "Open...", "sep:Open...", "Save", "Save as...", "sep:Save as...", "Exit"]);
        let mut rows = arrange_all(&l, None);
        rows[1].hidden = true;
        rows[3].colour = 2;
        let mut m = menu_of(&rows);
        assert!(!m.ordered && m.entries.len() == 2);
        assert_eq!(keys(&arrange(&l, Some(&m))), "New,-,Save,Save as...,-,Exit");
        assert_eq!(arrange(&l, Some(&m))[2].colour, 2);
        // every item of a section hidden: no double separator, none first or last
        rows = arrange_all(&l, None);
        rows[0].hidden = true;
        rows[1].hidden = true;
        rows[6].hidden = true;
        m = menu_of(&rows);
        assert_eq!(keys(&arrange(&l, Some(&m))), "Save,Save as...");
        // moved: ordered from then on
        rows = arrange_all(&l, None);
        assert!(move_row(&mut rows, 4, -4));
        m = menu_of(&rows);
        assert!(m.ordered);
        assert_eq!(keys(&arrange(&l, Some(&m))), "Save as...,Open...,-,Save,New,-,Exit");
        // a separator of the user's, and only those can be removed
        rows = arrange_all(&l, Some(&m));
        let at = add_separator(&mut rows, 0);
        assert!(at == 1 && is_user_separator(&rows[1].key));
        assert!(!remove_row(&mut rows, 3));
        assert!(remove_row(&mut rows, 1));
        assert_eq!(rows.len(), l.len());
        add_separator(&mut rows, 0);
        m = menu_of(&rows);
        assert_eq!(keys(&arrange(&l, Some(&m))), "Save as...,-,Open...,-,Save,New,-,Exit");
    }

    #[test]
    fn new_items_land_after_the_item_they_follow() {
        let before = live(&["A", "B", "C"]);
        let mut rows = arrange_all(&before, None);
        move_row(&mut rows, 2, -2);
        let m = menu_of(&rows);
        let after = live(&["Y", "A", "X", "C"]);
        assert_eq!(keys(&arrange(&after, Some(&m))), "Y,C,A,X");
    }

    #[test]
    fn headers_with_only_hidden_items_go() {
        let l = live(&["head:Macros", "Stop sound", "Cancel recording", "sep:Cancel recording", "head:Clipboard", "Save audio clipboard"]);
        let mut rows = arrange_all(&l, None);
        rows[1].hidden = true;
        rows[2].hidden = true;
        let m = menu_of(&rows);
        assert_eq!(keys(&arrange(&l, Some(&m))), "head:Clipboard,Save audio clipboard");
    }

    #[test]
    fn saved_text_round_trip_per_menu_and_submenu() {
        let mut s = Store::default();
        s.menus
            .entry("File".into())
            .or_default()
            .entries
            .extend([Entry { key: "Open...".into(), hidden: true, colour: 0 }, Entry { key: "Save".into(), hidden: false, colour: 4 }]);
        let sub = s.menus.entry("File > Export".into()).or_default();
        sub.ordered = true;
        sub.entries = vec![
            Entry { key: "MP3 file...".into(), hidden: false, colour: 0 },
            Entry { key: "+sep:1".into(), hidden: false, colour: 0 },
            Entry { key: "WAV file...".into(), hidden: false, colour: 1 },
        ];
        s.menus.insert("Edit".into(), Menu::default());
        let text = s.to_string();
        let back = Store::from_string(&text);
        assert!(back.menus.len() == 2 && back.to_string() == text);
        assert!(back.touches("File"));
        assert!(back.find("File > Export").is_some_and(|m| m.ordered));
        assert!(!back.touches("Edit"));
        // tabs and line breaks in a key never break a line
        let mut t = Store::default();
        t.menus.entry("Piano Roll".into()).or_default().entries.push(Entry { key: clean("a\tb\nc"), hidden: true, colour: 0 });
        assert_eq!(Store::from_string(&t.to_string()).find("Piano Roll").unwrap().entries[0].key, "a b c");
        // reset: the menu and its submenus
        let mut r = back;
        r.reset("File");
        assert!(r.menus.is_empty());
        assert_eq!(
            Store::from_string("garbage\nitem\t1\t0\tX\nmenu\tA\t0\nitem\t1\t9\tB\n").find("A").unwrap().entries[0].colour,
            COLOUR_COUNT as i32 - 1
        );
    }

    #[test]
    fn menu_ids_are_english() {
        assert_eq!(main_menus().len(), 8);
        assert_eq!(main_menus()[0], "File");
        assert_eq!(main_menus()[7], "Help");
        assert_eq!(context_menus().len(), 6);
        assert_eq!(colour_argb(0), 0);
        assert_ne!(colour_argb(1), 0);
    }

    #[test]
    fn store_keeps_insertion_order_of_menus() {
        // the C++ uses std::map: ids are saved sorted
        let mut s = Store::default();
        s.menus.insert("Z".into(), Menu { ordered: true, entries: vec![Entry { key: "a".into(), hidden: false, colour: 0 }] });
        s.menus.insert("A".into(), Menu { ordered: true, entries: vec![Entry { key: "b".into(), hidden: false, colour: 0 }] });
        let text = s.to_string();
        assert!(text.find("menu\tA").unwrap() < text.find("menu\tZ").unwrap());
    }
}
