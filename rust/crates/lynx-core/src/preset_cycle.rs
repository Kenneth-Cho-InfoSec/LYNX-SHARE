//! The ◀ ▶ preset arrows of a plugin window, as FL Studio's plugin wrapper does them (round 167o, issue #24; FL's
//! TPluginForm NextPrevPreset, FLEngine 0x12b6c70, measured in FL: docs/analise/REA_rodada167o.md).
//!
//! FL's list is the plugin's own programs followed by the .fst files of its preset folder
//! "Plugin presets\<Generators|Effects>\<plugin>\" (FL's factory folder and the user's folder merged, subfolders
//! included), sorted by FLEngine 0x662a40: the files of a folder before its subfolders, names compared with numbers
//! as numbers. Without a current preset ▶ goes to the first and ◀ to the last; then both wrap around.
//!
//! Port of `core/PresetCycle.{h,cpp}`. `FlPathRoots` is `core/FlpImport.h`'s struct, of which only the two fields
//! this file reads (`data`, `userData`) are carried here; the filesystem walk uses `std::fs` where the C++ used
//! `std::filesystem::recursive_directory_iterator` (order of the unsorted walk is unspecified in both)."""

use std::collections::BTreeMap;
use std::path::Path;

/// The two `FlPathRoots` fields `pluginPresetFolders` reads (see module docs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlPathRoots {
    pub data: String,
    pub user_data: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    pub path: String,     // full path of the file
    pub relative: String, // relative to the preset folder, '/' separated ("SFX/Waterphone.fst")
    pub name: String,     // file name without the extension ("Waterphone")
}

fn lower_ascii(c: u8) -> u8 {
    if c.is_ascii_uppercase() {
        c - b'A' + b'a'
    } else {
        c
    }
}

fn is_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

/// "Bass/Acid.fst" -> folder "Bass/" (with its separator, "" for the top folder), name "Acid"
fn split(relative: &str) -> (String, String) {
    let r = relative.replace('\\', "/");
    match r.rfind('/') {
        Some(slash) => {
            let folder = r[..=slash].to_owned();
            let mut name = r[slash + 1..].to_owned();
            strip_extension(&mut name);
            (folder, name)
        }
        None => {
            let mut name = r;
            strip_extension(&mut name);
            (String::new(), name)
        }
    }
}

fn strip_extension(name: &mut String) {
    if let Some(dot) = name.rfind('.') {
        if dot > 0 {
            name.truncate(dot);
        }
    }
}

/// Natural, case-insensitive comparison (<0, 0, >0) of two names: digit runs compare by value, other characters
/// without letter case (ties broken by the exact bytes).
pub fn compare_natural(a: &str, b: &str) -> i32 {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if is_digit(a[i]) && is_digit(b[j]) {
            // digit runs by value: skip leading zeros, longer run = bigger number
            let mut si = i;
            while si < a.len() && a[si] == b'0' {
                si += 1;
            }
            let mut sj = j;
            while sj < b.len() && b[sj] == b'0' {
                sj += 1;
            }
            let (mut ei, mut ej) = (si, sj);
            while ei < a.len() && is_digit(a[ei]) {
                ei += 1;
            }
            while ej < b.len() && is_digit(b[ej]) {
                ej += 1;
            }
            if ei - si != ej - sj {
                return if (ei - si) < (ej - sj) { -1 } else { 1 };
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
        let (ca, cb) = (lower_ascii(a[i]), lower_ascii(b[j]));
        if ca != cb {
            return if ca < cb { -1 } else { 1 };
        }
        i += 1;
        j += 1;
    }
    if i < a.len() || j < b.len() {
        return if i < a.len() { 1 } else { -1 }; // the shorter one ("Default" before "Default (pad)")
    }
    if a < b {
        -1
    } else if b < a {
        1
    } else {
        0
    }
}

/// FL's order of two preset paths relative to the preset folder ("Bass/Acid.fst", '/' or '\'): true when `a` comes
/// first. The folder part is compared first (a folder's own files before its subfolders), then the name without the
/// extension ("Default" before "Default (pad)"), with numbers compared as numbers ("Preset 2" before "Preset 10").
pub fn fl_less(a: &str, b: &str) -> bool {
    let (folder_a, name_a) = split(a);
    let (folder_b, name_b) = split(b);
    if folder_a != folder_b {
        // FLEngine 0x662a40: a folder that contains the other one comes first (its own files before its subfolders)
        if folder_b.starts_with(&folder_a) {
            return true;
        }
        if folder_a.starts_with(&folder_b) {
            return false;
        }
        return compare_natural(&folder_a, &folder_b) < 0;
    }
    let by_name = compare_natural(&name_a, &name_b);
    if by_name != 0 {
        by_name < 0
    } else {
        a < b
    }
}

fn extension_of(path: &Path) -> String {
    match path.file_name().and_then(|n| n.to_str()) {
        Some(name) => match name.rfind('.') {
            Some(dot) if dot > 0 => name[dot..].to_owned(),
            _ => String::new(),
        },
        None => String::new(),
    }
}

fn walk(dir: &Path, root: &Path, extension: &str, out: &mut BTreeMap<String, Preset>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return, // skip_permission_denied / vanished folders
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let ft = match entry.file_type() {
            Ok(ft) => ft,
            Err(_) => continue,
        };
        if ft.is_dir() {
            walk(&path, root, extension, out);
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        let ext: String = extension_of(&path).bytes().map(lower_ascii).map(char::from).collect();
        if ext != extension {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let (_, name) = split(&relative);
        let key: String = relative.bytes().map(lower_ascii).map(char::from).collect();
        out.insert(
            key,
            Preset {
                path: path.to_string_lossy().into_owned(),
                relative,
                name,
            },
        );
    }
}

/// The .fst presets under `folders` (recursive), merged by relative path (a later folder's file replaces an earlier
/// one's: the user's own over FL's factory), in FL's order. Missing folders are skipped.
pub fn list_presets(folders: &[String], extension: &str) -> Vec<Preset> {
    let mut by_relative: BTreeMap<String, Preset> = BTreeMap::new(); // lower-case key (same file in two folders)
    for folder in folders {
        if folder.is_empty() {
            continue;
        }
        let root = Path::new(folder);
        if !root.is_dir() {
            continue;
        }
        walk(root, root, extension, &mut by_relative);
    }
    let mut out: Vec<Preset> = by_relative.into_values().collect();
    out.sort_by(|x, y| {
        if fl_less(&x.relative, &y.relative) {
            std::cmp::Ordering::Less
        } else if fl_less(&y.relative, &x.relative) {
            std::cmp::Ordering::Greater
        } else {
            x.relative.cmp(&y.relative)
        }
    });
    out
}

/// The .fst presets under `folders` (extension ".fst", the C++ default argument).
pub fn list_presets_fst(folders: &[String]) -> Vec<Preset> {
    list_presets(folders, ".fst")
}

/// FL's preset folders of a plugin: <Data>\Patches\Plugin presets\<Generators|Effects>\<folder> and
/// <User data>\Presets\Plugin presets\<Generators|Effects>\<folder> (those that are set).
pub fn plugin_preset_folders(roots: &FlPathRoots, generator: bool, folder: &str) -> Vec<String> {
    let mut out = Vec::new();
    if folder.is_empty() {
        return out;
    }
    let kind = if generator { "Generators" } else { "Effects" };
    let join = |base: &str, tail: &str| {
        if !base.is_empty() && !base.ends_with('/') && !base.ends_with('\\') {
            format!("{base}/{tail}")
        } else {
            format!("{base}{tail}")
        }
    };
    if !roots.data.is_empty() {
        out.push(join(&roots.data, &format!("Patches/Plugin presets/{kind}/{folder}")));
    }
    if !roots.user_data.is_empty() {
        out.push(join(&roots.user_data, &format!("Presets/Plugin presets/{kind}/{folder}")));
    }
    out
}

/// The next index of the arrows: `current` < 0 (no preset yet): ▶ → 0, ◀ → count − 1; else (current + delta) mod
/// count. −1 when the list is empty.
pub fn step(current: i32, delta: i32, count: i32) -> i32 {
    if count <= 0 {
        return -1;
    }
    let current = if current < 0 || current >= count {
        if delta > 0 { -1 } else { 0 } // FL: index = -(delta > 0), then the step below
    } else {
        current
    };
    (current + delta).rem_euclid(count)
}

/// FL's hint after a step: "<index + 1> / <count>".
pub fn position_text(index: i32, count: i32) -> String {
    format!("{} / {}", index + 1, count)
}

/// The index of the preset named `name` (case-insensitive), -1 when none: the arrows of a reopened window continue
/// from the preset the channel was named after.
pub fn index_of_name(list: &[Preset], name: &str) -> i32 {
    let wanted: String = name.bytes().map(lower_ascii).map(char::from).collect();
    for (i, p) in list.iter().enumerate() {
        let low: String = p.name.bytes().map(lower_ascii).map(char::from).collect();
        if low == wanted {
            return i as i32;
        }
    }
    -1
}

#[cfg(test)]
mod tests {
    use super::*;

    // issue24_fl_preset_order (Issues167oTests.inc)
    #[test]
    fn fl_preset_order() {
        // FLEngine 0x662a40 as measured on FL's Ogun: the folder's own files, then the subfolders
        assert!(fl_less("Default.fst", "Default (pad).fst"));
        assert!(fl_less("Default (pad).fst", "Default (tonal).fst"));
        assert!(fl_less("Default (tonal).fst", "Atmospheric/300 Ft Glass Bowl.fst"));
        assert!(fl_less("Atmospheric/300 Ft Glass Bowl.fst", "Atmospheric/Alien Queens Lair.fst"));
        assert!(fl_less("Atmospheric/Zz.fst", "Bass/Aa.fst"));
        assert!(!fl_less("SFX/Waterphone.fst", "Percussion/Waterphone Smack.fst"));
        assert!(fl_less("Bass/Sub.fst", "Bass/Deep/A.fst")); // a folder's files before its subfolders
        assert!(fl_less("Pad 2.fst", "Pad 10.fst")); // numbers as numbers
        assert!(fl_less("alpha.fst", "Beta.fst")); // letter case doesn't order
        assert_ne!(compare_natural("abc", "ABC"), 0);
        assert_ne!(compare_natural("x1", "x01"), 0);
        assert!(!fl_less("Default.fst", "Default.fst"));
    }

    // issue24_fl_preset_arrows_step_and_wrap (Issues167oTests.inc)
    #[test]
    fn preset_arrows_step_and_wrap() {
        assert_eq!(step(-1, 1, 229), 0); // ▶ from no preset: the first (FL: 1 / 229)
        assert_eq!(step(-1, -1, 229), 228); // ◀ from no preset: the last
        assert_eq!(step(0, -1, 229), 228); // wraps (FL: "Default" 1/229 ◀ → "Waterphone" 229/229)
        assert_eq!(step(228, 1, 229), 0); // and back (▶ → 1/229)
        assert_eq!(step(4, 1, 229), 5);
        assert_eq!(step(0, 1, 0), -1);
        assert_eq!(position_text(3, 229), "4 / 229");
        // C++ edges: an out-of-range current is treated like no preset; negative counts are empty
        assert_eq!(step(999, 1, 10), 0);
        assert_eq!(step(999, -1, 10), 9);
        assert_eq!(step(2, -5, 10), 7);
        assert_eq!(step(0, 1, -3), -1);
    }

    fn touch(base: &Path, rel: &str, bytes: &[u8]) {
        let p = base.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
    }

    // issue24_preset_list_merges_fl_and_user_folders (Issues167oTests.inc)
    #[test]
    fn preset_list_merges_fl_and_user_folders() {
        let tag = format!("lynx_core_preset_cycle_{}", std::process::id());
        let fl = std::env::temp_dir().join(format!("{tag}_fl"));
        let user = std::env::temp_dir().join(format!("{tag}_user"));
        let _ = std::fs::remove_dir_all(&fl);
        let _ = std::fs::remove_dir_all(&user);
        for f in [
            "Default.fst",
            "Default (pad).fst",
            "SFX/Waterphone.fst",
            "Atmospheric/300 Ft Glass Bowl.fst",
            "Atmospheric/readme.txt",
            "Pad/Pad 10.fst",
            "Pad/Pad 2.fst",
        ] {
            touch(&fl, f, &[1]);
        }
        touch(&user, "Mine.fst", &[1]);
        touch(&user, "SFX/Waterphone.fst", &[2, 2]); // the user's own copy wins
        let folders = vec![
            fl.to_string_lossy().into_owned(),
            user.to_string_lossy().into_owned(),
            fl.join("missing").to_string_lossy().into_owned(),
        ];
        let list = list_presets_fst(&folders);
        let rel: Vec<&str> = list.iter().map(|p| p.relative.as_str()).collect();
        assert_eq!(
            rel,
            vec![
                "Default.fst",
                "Default (pad).fst",
                "Mine.fst",
                "Atmospheric/300 Ft Glass Bowl.fst",
                "Pad/Pad 2.fst",
                "Pad/Pad 10.fst",
                "SFX/Waterphone.fst"
            ]
        );
        assert_eq!(list.last().unwrap().name, "Waterphone");
        assert_eq!(std::fs::metadata(&list.last().unwrap().path).unwrap().len(), 2);
        assert_eq!(index_of_name(&list, "default (PAD)"), 1);
        assert_eq!(index_of_name(&list, "nothing"), -1);

        let roots = FlPathRoots {
            data: "/fl/Data".into(),
            user_data: "/docs/FL Studio".into(),
        };
        let folders = plugin_preset_folders(&roots, true, "Ogun");
        assert_eq!(
            folders,
            vec![
                "/fl/Data/Patches/Plugin presets/Generators/Ogun".to_owned(),
                "/docs/FL Studio/Presets/Plugin presets/Generators/Ogun".to_owned()
            ]
        );
        assert_eq!(
            plugin_preset_folders(&roots, false, "Fruity Reeverb 2")[0],
            "/fl/Data/Patches/Plugin presets/Effects/Fruity Reeverb 2"
        );
        assert!(plugin_preset_folders(&roots, true, "").is_empty());
        let bare = FlPathRoots::default();
        assert!(plugin_preset_folders(&bare, true, "Ogun").is_empty());
        let _ = std::fs::remove_dir_all(&fl);
        let _ = std::fs::remove_dir_all(&user);
    }
}
