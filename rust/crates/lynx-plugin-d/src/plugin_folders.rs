//! Port of the user-folder part of `src/core/PluginCatalog.{h,cpp}` (round 166f): the plugin tree the Browser, the
//! picker and the plugin menus show. A folder path per plugin key plus the folders the user made (empty ones too),
//! per kind, at most [`MAX_FOLDER_DEPTH`] levels, saved as text.
//!
//! The picker's category tables (`categoryOf`, `flCategory`, the default categories) are not here: they name LYNX's
//! and FL's plugin families and are ported with the plugin catalog in `lynx-platform`.

use std::collections::{BTreeMap, BTreeSet};

pub const MAX_FOLDER_DEPTH: usize = 4;

/// The heading of LYNX's own plugins in the menus.
pub const LYNX_CATEGORY: &str = "LYNX SHARE";

/// How the menus show the folders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuView {
    #[default]
    Categories,
    Simple,
    Tree,
}

/// The folders of both kinds and where each plugin sits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folders {
    /// plugin key → folder path
    pub of: BTreeMap<String, String>,
    pub effects: BTreeSet<String>,
    pub generators: BTreeSet<String>,
    pub view: i32,
    /// built-in plugins whose database entry the user deleted: no default folder
    pub hidden: BTreeSet<String>,
    /// plugins with an entry at the top of Effects / Generators, in no folder
    pub top: BTreeSet<String>,
}

impl Folders {
    pub fn kind(&self, instruments: bool) -> &BTreeSet<String> {
        if instruments { &self.generators } else { &self.effects }
    }

    pub fn kind_mut(&mut self, instruments: bool) -> &mut BTreeSet<String> {
        if instruments { &mut self.generators } else { &mut self.effects }
    }
}

fn split_path(path: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut part = String::new();
    let flush = |part: &mut String, parts: &mut Vec<String>| {
        let trimmed = part.trim_matches([' ', '\t']);
        if !trimmed.is_empty() {
            parts.push(trimmed.to_owned());
        }
        part.clear();
    };
    for c in path.chars() {
        match c {
            '/' | '\\' => flush(&mut part, &mut parts),
            '\t' | '\n' | '\r' => {}
            _ => part.push(c),
        }
    }
    flush(&mut part, &mut parts);
    parts
}

/// "  Stock // EQ / " → "Stock/EQ" (trimmed parts, no empty ones, no tabs / line breaks, at most the depth limit).
pub fn clean_folder(path: &str) -> String {
    let mut parts = split_path(path);
    parts.truncate(MAX_FOLDER_DEPTH);
    parts.join("/")
}

/// "" at the top.
pub fn parent_folder(path: &str) -> &str {
    path.rfind('/').map_or("", |slash| &path[..slash])
}

/// "EQ" of "Stock/EQ".
pub fn folder_leaf(path: &str) -> &str {
    path.rfind('/').map_or(path, |slash| &path[slash + 1..])
}

/// `path` is `folder` or inside it.
fn within(path: &str, folder: &str) -> bool {
    path == folder || (path.len() > folder.len() && path.starts_with(folder) && path.as_bytes()[folder.len()] == b'/')
}

fn name_key(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Natural order ("EQ 2" before "EQ 10"), case-insensitive, by path parts; '/' sorts first so a parent comes right
/// before its children.
pub(crate) fn natural_compare(a: &str, b: &str) -> std::cmp::Ordering {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < ab.len() && j < bb.len() {
        if ab[i].is_ascii_digit() && bb[j].is_ascii_digit() {
            let i2 = ab[i..].iter().position(|c| !c.is_ascii_digit()).map_or(ab.len(), |n| i + n);
            let j2 = bb[j..].iter().position(|c| !c.is_ascii_digit()).map_or(bb.len(), |n| j + n);
            let na: u64 = a[i..i2.min(i + 18)].parse().unwrap_or(0);
            let nb: u64 = b[j..j2.min(j + 18)].parse().unwrap_or(0);
            if na != nb {
                return na.cmp(&nb);
            }
            i = i2;
            j = j2;
            continue;
        }
        let ca = if ab[i] == b'/' { 1 } else { ab[i].to_ascii_lowercase() };
        let cb = if bb[j] == b'/' { 1 } else { bb[j].to_ascii_lowercase() };
        if ca != cb {
            return ca.cmp(&cb);
        }
        i += 1;
        j += 1;
    }
    (ab.len() - i).cmp(&(bb.len() - j))
}

/// Adds a folder (and its parents); returns the cleaned path ("" = not a valid name).
pub fn add_folder(folders: &mut Folders, instruments: bool, path: &str) -> String {
    let clean = clean_folder(path);
    let mut p = clean.as_str();
    while !p.is_empty() {
        folders.kind_mut(instruments).insert(p.to_owned());
        p = parent_folder(p);
    }
    clean
}

/// Parses `plugin-folders.txt`: `fx`/`gen<TAB>folder`, `view<TAB>n`, `key<TAB>plugin<TAB>folder`.
pub fn parse_folders(text: &str) -> Folders {
    let mut f = Folders::default();
    for line in text.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some((tag, rest)) = line.split_once('\t') else { continue };
        match tag {
            "fx" | "gen" => {
                add_folder(&mut f, tag == "gen", rest);
            }
            "view" => f.view = rest.trim().parse().unwrap_or(0).clamp(0, 2),
            "key" => {
                let Some((key, path)) = rest.rsplit_once('\t') else { continue };
                if key.is_empty() {
                    continue;
                }
                let path = clean_folder(path);
                if !path.is_empty() {
                    f.of.insert(key.to_owned(), path);
                }
            }
            _ => {}
        }
    }
    f
}

pub fn format_folders(folders: &Folders) -> String {
    let mut out = String::new();
    if folders.view != 0 {
        out.push_str(&format!("view\t{}\n", folders.view));
    }
    for (kind, instruments) in [("fx", false), ("gen", true)] {
        for path in folders.kind(instruments) {
            out.push_str(&format!("{kind}\t{path}\n"));
        }
    }
    for (key, path) in &folders.of {
        if !key.is_empty() && !key.contains(['\t', '\n']) && !path.is_empty() {
            out.push_str(&format!("key\t{key}\t{path}\n"));
        }
    }
    out
}

/// Renames / moves a folder and everything in it; false when `to` is taken or invalid.
pub fn rename_folder(folders: &mut Folders, instruments: bool, from: &str, to: &str) -> bool {
    let target = clean_folder(to);
    if target.is_empty() || !folders.kind(instruments).contains(from) || within(&target, from) || (target != from && folders.kind(instruments).contains(&target)) {
        return target == from && !target.is_empty();
    }
    let mut moved = BTreeSet::new();
    let source: Vec<String> = folders.kind(instruments).iter().cloned().collect();
    for path in source {
        if within(&path, from) {
            folders.kind_mut(instruments).remove(&path);
            moved.insert(format!("{target}{}", &path[from.len()..]));
        }
    }
    for m in moved {
        add_folder(folders, instruments, &m);
    }
    let set = folders.kind(instruments).clone();
    for path in folders.of.values_mut() {
        if within(path, from) && set.contains(&format!("{target}{}", &path[from.len()..])) {
            *path = format!("{target}{}", &path[from.len()..]);
        }
    }
    true
}

/// Removes a folder and its subfolders; the plugins in them (`keys`) go back to no folder.
pub fn remove_folder(folders: &mut Folders, instruments: bool, path: &str, keys: &[String]) {
    let set = folders.kind_mut(instruments);
    set.retain(|p| !within(p, path));
    for key in keys {
        if folders.of.get(key).is_some_and(|p| within(p, path)) {
            folders.of.remove(key);
        }
    }
}

/// Puts a plugin in a folder ("" = no folder); the folder is created when missing.
pub fn move_to_folder(folders: &mut Folders, instruments: bool, key: &str, path: &str) {
    let clean = add_folder(folders, instruments, path);
    if clean.is_empty() {
        folders.of.remove(key);
    } else {
        folders.of.insert(key.to_owned(), clean);
    }
    folders.top.remove(key);
}

/// One folder of the menus.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuFolder {
    pub name: String,
    pub path: String,
    pub sub: Vec<MenuFolder>,
    /// indexes into the keys passed to [`menu_tree`]
    pub items: Vec<usize>,
}

fn build_tree(folders: &Folders, instruments: bool, direct: &BTreeMap<String, Vec<usize>>, parent: &str) -> Vec<MenuFolder> {
    let set = folders.kind(instruments);
    let mut out: Vec<MenuFolder> = set
        .iter()
        .filter(|path| parent_folder(path) == parent)
        .map(|path| MenuFolder {
            name: folder_leaf(path).to_owned(),
            path: path.clone(),
            sub: build_tree(folders, instruments, direct, path),
            items: direct.get(path).cloned().unwrap_or_default(),
        })
        .filter(|f| !f.items.is_empty() || !f.sub.is_empty())
        .collect();
    out.sort_by(|a, b| {
        let la = a.path == LYNX_CATEGORY;
        let lb = b.path == LYNX_CATEGORY; // LYNX's own plugins first
        if la != lb {
            return if la { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
        }
        natural_compare(&a.name, &b.name)
    });
    out
}

/// The plugin menus' folders: the user folders holding some of `keys`, each with its subfolders and the indexes of the
/// plugins directly in it; empty folders are left out.
pub fn menu_tree(folders: &Folders, instruments: bool, keys: &[String]) -> Vec<MenuFolder> {
    let set = folders.kind(instruments);
    let mut direct: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, key) in keys.iter().enumerate() {
        if let Some(path) = folders.of.get(key) {
            if set.contains(path) {
                direct.entry(path.clone()).or_default().push(i);
            }
        }
    }
    build_tree(folders, instruments, &direct, "")
}

/// Every plugin index of a folder tree, depth first.
pub fn all_items(tree: &[MenuFolder]) -> Vec<usize> {
    let mut out = Vec::new();
    for f in tree {
        out.extend(all_items(&f.sub));
        out.extend(&f.items);
    }
    out
}

/// The indexes of the plugins at the top of the database and in no folder of this kind.
pub fn root_items(folders: &Folders, instruments: bool, keys: &[String]) -> Vec<usize> {
    let set = folders.kind(instruments);
    keys.iter()
        .enumerate()
        .filter(|(_, key)| folders.top.contains(*key))
        .filter(|(_, key)| !folders.of.get(*key).is_some_and(|p| set.contains(p)))
        .map(|(i, _)| i)
        .collect()
}

/// "Stock › EQ" (a path shown in one line).
pub fn group_heading(path: &str) -> String {
    path.replace('/', " › ")
}

/// Folders from FL Studio's own Plugin database: `files` = the `.fst` presets as paths relative to it, `key_and_name`
/// = each LYNX plugin's key and shown name. A preset whose name is the name of a plugin puts it in the preset's
/// folder. Returns how many plugins were placed.
pub fn import_fl_folders(folders: &mut Folders, instruments: bool, files: &[String], key_and_name: &[(String, String)]) -> usize {
    let mut key_of_name = BTreeMap::new();
    for (key, name) in key_and_name {
        key_of_name.insert(name_key(name), key.clone());
    }
    let mut placed = 0;
    for file in files {
        let path = std::path::Path::new(file);
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        let Some(folder) = path.parent().and_then(|p| p.to_str()) else { continue };
        if clean_folder(folder).is_empty() {
            continue;
        }
        if let Some(key) = key_of_name.get(&name_key(stem)) {
            move_to_folder(folders, instruments, key, folder);
            placed += 1;
        }
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_clean_and_nest() {
        assert_eq!(clean_folder("  Stock // EQ / "), "Stock/EQ");
        assert_eq!(clean_folder("a/b/c/d/e"), "a/b/c/d");
        assert_eq!(clean_folder("a\tb\nc"), "abc");
        assert_eq!(parent_folder("Stock/EQ"), "Stock");
        assert_eq!(parent_folder("Stock"), "");
        assert_eq!(folder_leaf("Stock/EQ"), "EQ");
        assert_eq!(folder_leaf("Stock"), "Stock");
        assert_eq!(group_heading("Stock/EQ"), "Stock › EQ");
    }

    #[test]
    fn folders_round_trip_and_operations() {
        let mut f = Folders::default();
        assert_eq!(add_folder(&mut f, false, "Stock/Dynamics"), "Stock/Dynamics");
        assert!(f.effects.contains("Stock") && f.effects.contains("Stock/Dynamics"));
        move_to_folder(&mut f, false, "lynx:fx:Maximus", "Stock/Dynamics");
        move_to_folder(&mut f, true, "lynx:gen:Sytrus", "Synths");
        f.view = 2;

        let text = format_folders(&f);
        let mut back = parse_folders(&text);
        assert_eq!(back, f);
        // the root entries are the database folder's, not saved in this text
        f.top.insert("VST3-top".into());
        back.top.insert("VST3-top".into());
        assert_eq!(back, f);

        assert!(rename_folder(&mut f, false, "Stock", "Mine"));
        assert!(f.effects.contains("Mine/Dynamics"));
        assert_eq!(f.of["lynx:fx:Maximus"], "Mine/Dynamics");

        remove_folder(&mut f, false, "Mine", &["lynx:fx:Maximus".into()]);
        assert!(f.effects.is_empty());
        assert!(!f.of.contains_key("lynx:fx:Maximus"));
    }

    #[test]
    fn menu_tree_orders_lynx_first_and_lists_items() {
        let mut f = Folders::default();
        move_to_folder(&mut f, false, "a", "Zeta");
        move_to_folder(&mut f, false, "b", "LYNX SHARE");
        move_to_folder(&mut f, false, "c", "Zeta/EQ 10");
        move_to_folder(&mut f, false, "d", "Zeta/EQ 2");
        let keys: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
        let tree = menu_tree(&f, false, &keys);
        assert_eq!(tree[0].path, "LYNX SHARE");
        assert_eq!(tree[1].path, "Zeta");
        assert_eq!(tree[1].sub.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["EQ 2", "EQ 10"]);
        assert_eq!(tree[1].items, vec![0]);
        let all = all_items(&tree);
        assert_eq!(all.len(), 4);
        assert_eq!(all, vec![1, 3, 2, 0]);
    }

    #[test]
    fn root_items_are_top_entries_in_no_folder() {
        let mut f = Folders::default();
        f.top.insert("a".into());
        f.top.insert("b".into());
        move_to_folder(&mut f, false, "b", "Stock");
        let keys: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(root_items(&f, false, &keys), vec![0]);
    }

    #[test]
    fn fl_presets_place_plugins_by_name() {
        let mut f = Folders::default();
        let files = vec!["Stock/EQ/Fruity Parametric EQ 2.fst".to_string(), "Misc/Unknown.fst".to_string()];
        let names = vec![("lynx:fx:Parametric EQ 2".to_string(), "Fruity Parametric EQ 2".to_string())];
        assert_eq!(import_fl_folders(&mut f, false, &files, &names), 1);
        assert_eq!(f.of["lynx:fx:Parametric EQ 2"], "Stock/EQ");
    }
}
