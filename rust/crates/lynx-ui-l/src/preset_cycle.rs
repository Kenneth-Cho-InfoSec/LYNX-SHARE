//! Port of `src/core/PresetCycle.{h,cpp}`: the ◀ ▶ preset arrows of a plugin window, FL's order of
//! preset files, natural name comparison and the preset folders. File access is the
//! [`PresetStore`] of [`crate::presets`].
//!
//! This belongs to `lynx-core`; it is here because no shared crate has it yet.

use std::collections::BTreeMap;

use crate::presets::PresetStore;

/// FL's roots of the data folders (`FlPathRoots`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlPathRoots {
    pub data: String,
    pub user_data: String,
}

fn lower_ascii(c: char) -> char {
    if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c }
}

fn lower(s: &str) -> String {
    s.chars().map(lower_ascii).collect()
}

/// "Bass/Acid.fst" → folder "Bass/" (with its separator, "" for the top folder), name "Acid".
fn split(relative: &str) -> (String, String) {
    let r = relative.replace('\\', "/");
    let (folder, mut name) = match r.rfind('/') {
        Some(slash) => (r[..=slash].to_owned(), r[slash + 1..].to_owned()),
        None => (String::new(), r),
    };
    if let Some(dot) = name.rfind('.') {
        if dot > 0 {
            name.truncate(dot);
        }
    }
    (folder, name)
}

/// Natural, case-insensitive comparison: digit runs compare by value, other characters
/// without letter case; ties are broken by the exact bytes.
pub fn compare_natural(a: &str, b: &str) -> i32 {
    use std::cmp::Ordering;
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let mut si = i;
            let mut sj = j;
            while si < a.len() && a[si] == b'0' {
                si += 1;
            }
            while sj < b.len() && b[sj] == b'0' {
                sj += 1;
            }
            let mut ei = si;
            let mut ej = sj;
            while ei < a.len() && a[ei].is_ascii_digit() {
                ei += 1;
            }
            while ej < b.len() && b[ej].is_ascii_digit() {
                ej += 1;
            }
            if ei - si != ej - sj {
                return if ei - si < ej - sj { -1 } else { 1 };
            }
            let (mut x, mut y) = (si, sj);
            while x < ei {
                if a[x] != b[y] {
                    return if a[x] < b[y] { -1 } else { 1 };
                }
                x += 1;
                y += 1;
            }
            i = ei;
            j = ej;
            continue;
        }
        let ca = a[i].to_ascii_lowercase();
        let cb = b[j].to_ascii_lowercase();
        if ca != cb {
            return if ca < cb { -1 } else { 1 };
        }
        i += 1;
        j += 1;
    }
    if i < a.len() || j < b.len() {
        return if i < a.len() { 1 } else { -1 };
    }
    match a.cmp(b) {
        Ordering::Less => -1,
        Ordering::Greater => 1,
        Ordering::Equal => 0,
    }
}

/// FL's order of two preset paths relative to the preset folder ("Bass/Acid.fst", '/' or '\\').
pub fn fl_less(a: &str, b: &str) -> bool {
    let (folder_a, name_a) = split(a);
    let (folder_b, name_b) = split(b);
    if folder_a != folder_b {
        // a folder that contains the other one comes first (its own files before its subfolders)
        if folder_b.starts_with(&folder_a) {
            return true;
        }
        if folder_a.starts_with(&folder_b) {
            return false;
        }
        return compare_natural(&folder_a, &folder_b) < 0;
    }
    let by_name = compare_natural(&name_a, &name_b);
    if by_name != 0 { by_name < 0 } else { a < b }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    /// full path of the file
    pub path: String,
    /// relative to the preset folder, '/' separated
    pub relative: String,
    /// file name without the extension
    pub name: String,
}

/// The presets under `folders` (recursive), merged by relative path (a later folder's file
/// replaces an earlier one's: the user's own over FL's factory), in FL's order. Missing folders
/// are skipped.
pub fn list_presets(store: &dyn PresetStore, folders: &[String], extension: &str) -> Vec<Preset> {
    let extension = lower(extension);
    let mut by_relative: BTreeMap<String, Preset> = BTreeMap::new();
    for folder in folders {
        if folder.is_empty() {
            continue;
        }
        for path in store.list_tree(folder) {
            let ext = match path.rsplit_once('.') {
                Some((_, e)) => format!(".{}", lower(e)),
                None => continue,
            };
            if ext != extension {
                continue;
            }
            let relative = path
                .strip_prefix(folder)
                .unwrap_or(&path)
                .trim_start_matches(['/', '\\'])
                .replace('\\', "/");
            let (_, name) = split(&relative);
            let key = lower(&relative);
            by_relative.insert(key, Preset { path, relative, name });
        }
    }
    let mut out: Vec<Preset> = by_relative.into_values().collect();
    out.sort_by(|x, y| {
        if fl_less(&x.relative, &y.relative) {
            std::cmp::Ordering::Less
        } else if fl_less(&y.relative, &x.relative) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    out
}

fn join(mut base: String, tail: &str) -> String {
    if !base.is_empty() && !base.ends_with(['/', '\\']) {
        base.push('/');
    }
    base.push_str(tail);
    base
}

/// FL's preset folders of a plugin: `<Data>/Patches/Plugin presets/<Generators|Effects>/<folder>` and
/// `<User data>/Presets/Plugin presets/<Generators|Effects>/<folder>` (those that are set).
pub fn plugin_preset_folders(roots: &FlPathRoots, generator: bool, folder: &str) -> Vec<String> {
    let mut out = Vec::new();
    if folder.is_empty() {
        return out;
    }
    let kind = if generator { "Generators" } else { "Effects" };
    if !roots.data.is_empty() {
        out.push(join(roots.data.clone(), &format!("Patches/Plugin presets/{kind}/{folder}")));
    }
    if !roots.user_data.is_empty() {
        out.push(join(roots.user_data.clone(), &format!("Presets/Plugin presets/{kind}/{folder}")));
    }
    out
}

/// The next index of the arrows: `current` < 0 (no preset yet): ▶ → 0, ◀ → count − 1; else
/// (current + delta) mod count. −1 when the list is empty.
pub fn step(current: i32, delta: i32, count: i32) -> i32 {
    if count <= 0 {
        return -1;
    }
    let current = if current < 0 || current >= count {
        if delta > 0 { -1 } else { 0 }
    } else {
        current
    };
    ((current + delta) % count + count) % count
}

/// FL's hint after a step: "<index + 1> / <count>".
pub fn position_text(index: i32, count: i32) -> String {
    format!("{} / {}", index + 1, count)
}

/// The index of the preset named `name` (case-insensitive), -1 when none.
pub fn index_of_name(list: &[Preset], name: &str) -> i32 {
    let wanted = lower(name);
    list.iter()
        .position(|p| lower(&p.name) == wanted)
        .map(|i| i as i32)
        .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tree(Vec<(String, Vec<String>)>);
    impl PresetStore for Tree {
        fn list_files(&self, folder: &str) -> Vec<String> {
            self.0.iter().find(|(f, _)| f == folder).map(|(_, v)| v.clone()).unwrap_or_default()
        }
        fn list_tree(&self, folder: &str) -> Vec<String> {
            let mut out = self.list_files(folder);
            // the fake's subfolders are keys starting with the folder
            for (f, files) in &self.0 {
                if f != folder && f.starts_with(folder) {
                    out.extend(files.iter().cloned());
                }
            }
            out
        }
        fn read(&self, _path: &str) -> Option<Vec<u8>> {
            None
        }
        fn write(&mut self, _path: &str, _bytes: &[u8]) -> bool {
            true
        }
    }

    #[test]
    fn natural_order() {
        assert!(compare_natural("Preset 2", "Preset 10") < 0);
        assert!(compare_natural("Default", "Default (pad)") < 0);
        assert!(compare_natural("abc", "ABC") > 0); // exact bytes break the tie
        assert_eq!(compare_natural("Same", "Same"), 0);
        assert!(compare_natural("2", "02") > 0);
        assert!(compare_natural("a01", "a001") > 0); // same value: the exact bytes
    }

    #[test]
    fn fl_order_is_folder_then_name() {
        // a folder's own files before its subfolder
        assert!(fl_less("Bass.fst", "Bass/Acid.fst"));
        assert!(!fl_less("Bass/Acid.fst", "Bass.fst"));
        // numbers as numbers
        assert!(fl_less("Preset 2.fst", "Preset 10.fst"));
        // a different folder, by name
        assert!(fl_less("Alpha/x.fst", "Beta/x.fst"));
        // the same name: the exact path
        assert!(fl_less("a.fst", "b.fst"));
    }

    #[test]
    fn presets_merge_by_relative_path() {
        let factory = "/factory".to_owned();
        let user = "/user".to_owned();
        let store = Tree(vec![
            (factory.clone(), vec!["/factory/Bass/Acid.fst".to_owned(), "/factory/Pad.fst".to_owned(), "/factory/readme.txt".to_owned()]),
            (user.clone(), vec!["/user/Bass/Acid.fst".to_owned(), "/user/Lead.fst".to_owned()]),
        ]);
        let list = list_presets(&store, &[factory, user], ".fst");
        let names: Vec<&str> = list.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["Lead", "Pad", "Acid"]);
        // the user's Acid replaced the factory one
        assert_eq!(list[2].path, "/user/Bass/Acid.fst");
        assert_eq!(list[2].relative, "Bass/Acid.fst");
        assert_eq!(index_of_name(&list, "pad"), 1);
        assert_eq!(index_of_name(&list, "none"), -1);
        // an extension filter
        assert!(list_presets(&store, &["/factory".to_owned()], ".fst").iter().all(|p| p.path.ends_with(".fst")));
        assert_eq!(list_presets(&store, &[], ".fst"), Vec::new());
    }

    #[test]
    fn arrows_and_folders() {
        assert_eq!(step(-1, 1, 3), 0);
        assert_eq!(step(-1, -1, 3), 2);
        assert_eq!(step(2, 1, 3), 0);
        assert_eq!(step(0, -1, 3), 2);
        assert_eq!(step(0, 1, 0), -1);
        assert_eq!(step(7, 1, 3), 0);
        assert_eq!(position_text(1, 3), "2 / 3");

        let roots = FlPathRoots { data: "/data".into(), user_data: "/user/".into() };
        assert_eq!(
            plugin_preset_folders(&roots, true, "Sakura"),
            vec![
                "/data/Patches/Plugin presets/Generators/Sakura",
                "/user/Presets/Plugin presets/Generators/Sakura"
            ]
        );
        assert_eq!(plugin_preset_folders(&roots, false, "Facet"), vec![
            "/data/Patches/Plugin presets/Effects/Facet",
            "/user/Presets/Plugin presets/Effects/Facet"
        ]);
        assert!(plugin_preset_folders(&roots, true, "").is_empty());
        assert!(plugin_preset_folders(&FlPathRoots::default(), true, "x").is_empty());
    }
}
