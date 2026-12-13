//! Preset cycling (◀ ▶ arrows) and FL-ordered preset listing.
//! Port of `src/core/PresetCycle.{h,cpp}`.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// FL Studio path roots used to locate factory and user plugin preset folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlPathRoots {
    pub factory_data: String,
    pub data: String,
    pub user_data: String,
    pub shared_data: String,
    pub downloads_data: String,
    pub home: String,
}

/// A discovered preset file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preset {
    pub path: String,
    pub relative: String,
    pub name: String,
}

fn lower_ascii(b: u8) -> u8 {
    if b.is_ascii_uppercase() {
        b - b'A' + b'a'
    } else {
        b
    }
}

/// Splits `"Bass/Acid.fst"` into `("Bass/", "Acid")`.
fn split(relative: &str) -> (String, String) {
    let r = relative.replace('\\', "/");
    let (folder, mut name) = match r.rfind('/') {
        Some(pos) => (r[..=pos].to_string(), r[pos + 1..].to_string()),
        None => (String::new(), r),
    };
    if let Some(dot) = name.rfind('.') {
        if dot > 0 {
            name.truncate(dot);
        }
    }
    (folder, name)
}

/// Natural, case-insensitive comparison (`<0`, `0`, `>0`) of two names:
/// digit runs compare by numeric value, other ASCII characters case-insensitively,
/// and ties are broken by exact bytes.
pub fn compare_natural(a: &str, b: &str) -> i32 {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let mut i = 0usize;
    let mut j = 0usize;
    while i < ab.len() && j < bb.len() {
        if ab[i].is_ascii_digit() && bb[j].is_ascii_digit() {
            let mut si = i;
            let mut sj = j;
            while si < ab.len() && ab[si] == b'0' {
                si += 1;
            }
            while sj < bb.len() && bb[sj] == b'0' {
                sj += 1;
            }
            let mut ei = si;
            let mut ej = sj;
            while ei < ab.len() && ab[ei].is_ascii_digit() {
                ei += 1;
            }
            while ej < bb.len() && bb[ej].is_ascii_digit() {
                ej += 1;
            }
            let len_a = ei - si;
            let len_b = ej - sj;
            if len_a != len_b {
                return if len_a < len_b { -1 } else { 1 };
            }
            for (x, y) in (si..ei).zip(sj..ej) {
                if ab[x] != bb[y] {
                    return if ab[x] < bb[y] { -1 } else { 1 };
                }
            }
            i = ei;
            j = ej;
            continue;
        }
        let ca = lower_ascii(ab[i]);
        let cb = lower_ascii(bb[j]);
        if ca != cb {
            return if ca < cb { -1 } else { 1 };
        }
        i += 1;
        j += 1;
    }
    if i < ab.len() || j < bb.len() {
        return if i < ab.len() { 1 } else { -1 };
    }
    match ab.cmp(bb) {
        Ordering::Less => -1,
        Ordering::Greater => 1,
        Ordering::Equal => 0,
    }
}

/// FL's order of two preset paths relative to the preset folder (`"Bass/Acid.fst"`, `/` or `\`).
pub fn fl_less(a: &str, b: &str) -> bool {
    let (folder_a, name_a) = split(a);
    let (folder_b, name_b) = split(b);
    if folder_a != folder_b {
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

fn collect_files(root: &Path, dir: &Path, extension: &str, by_relative: &mut BTreeMap<String, Preset>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path: PathBuf = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            collect_files(root, &path, extension, by_relative);
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_default();
        if ext != extension {
            continue;
        }
        let Ok(rel_path) = path.strip_prefix(root) else {
            continue;
        };
        let relative = rel_path.to_string_lossy().replace('\\', "/");
        let (_, name) = split(&relative);
        let key = relative.to_ascii_lowercase();
        by_relative.insert(
            key,
            Preset {
                path: path.to_string_lossy().into_owned(),
                relative,
                name,
            },
        );
    }
}

/// Lists presets under `folders` (recursively) matching `extension` (e.g. `".fst"`),
/// merged by case-insensitive relative path and sorted in FL's order.
pub fn list_presets(folders: &[String], extension: &str) -> Vec<Preset> {
    let ext_lower = extension.to_ascii_lowercase();
    let mut by_relative = BTreeMap::new();
    for folder in folders {
        if folder.is_empty() {
            continue;
        }
        let root = Path::new(folder);
        if !root.is_dir() {
            continue;
        }
        collect_files(root, root, &ext_lower, &mut by_relative);
    }
    let mut out: Vec<Preset> = by_relative.into_values().collect();
    out.sort_by(|x, y| {
        if fl_less(&x.relative, &y.relative) {
            Ordering::Less
        } else if fl_less(&y.relative, &x.relative) {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    });
    out
}

/// Returns FL's preset folders for a plugin under `roots.data` and `roots.user_data`.
pub fn plugin_preset_folders(roots: &FlPathRoots, generator: bool, folder: &str) -> Vec<String> {
    let mut out = Vec::new();
    if folder.is_empty() {
        return out;
    }
    let kind = if generator { "Generators" } else { "Effects" };
    let join = |base: &str, tail: &str| {
        let mut s = base.to_string();
        if !s.is_empty() && !s.ends_with('/') && !s.ends_with('\\') {
            s.push('/');
        }
        s.push_str(tail);
        s
    };
    if !roots.data.is_empty() {
        out.push(join(&roots.data, &format!("Patches/Plugin presets/{kind}/{folder}")));
    }
    if !roots.user_data.is_empty() {
        out.push(join(&roots.user_data, &format!("Presets/Plugin presets/{kind}/{folder}")));
    }
    out
}

/// Returns the next preset index for `delta`, wrapping around, or `-1` when `count <= 0`.
pub fn step(current: i32, delta: i32, count: i32) -> i32 {
    if count <= 0 {
        return -1;
    }
    let cur = if current < 0 || current >= count {
        if delta > 0 {
            -1
        } else {
            0
        }
    } else {
        current
    };
    ((cur + delta) % count + count) % count
}

/// FL's hint after a step: `"<index + 1> / <count>"`.
pub fn position_text(index: i32, count: i32) -> String {
    format!("{} / {}", index + 1, count)
}

/// Returns the index of the preset named `name` (ASCII case-insensitive), or `-1` if not found.
pub fn index_of_name(list: &[Preset], name: &str) -> i32 {
    let wanted = name.to_ascii_lowercase();
    for (i, p) in list.iter().enumerate() {
        if p.name.to_ascii_lowercase() == wanted {
            return i as i32;
        }
    }
    -1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("lynx_presetcycle_{label}_{nanos}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    // tests/Issues167oTests.inc: issue24_fl_preset_order
    #[test]
    fn issue24_fl_preset_order() {
        assert!(fl_less("Default.fst", "Default (pad).fst"));
        assert!(fl_less("Default (pad).fst", "Default (tonal).fst"));
        assert!(fl_less("Default (tonal).fst", "Atmospheric/300 Ft Glass Bowl.fst"));
        assert!(fl_less(
            "Atmospheric/300 Ft Glass Bowl.fst",
            "Atmospheric/Alien Queens Lair.fst"
        ));
        assert!(fl_less("Atmospheric/Zz.fst", "Bass/Aa.fst"));
        assert!(!fl_less("SFX/Waterphone.fst", "Percussion/Waterphone Smack.fst"));
        assert!(fl_less("Bass/Sub.fst", "Bass/Deep/A.fst"));
        assert!(fl_less("Pad 2.fst", "Pad 10.fst"));
        assert!(fl_less("alpha.fst", "Beta.fst"));
        assert!(compare_natural("abc", "ABC") != 0 && compare_natural("x1", "x01") != 0);
        assert!(!fl_less("Default.fst", "Default.fst"));
    }

    // tests/Issues167oTests.inc: issue24_fl_preset_arrows_step_and_wrap
    #[test]
    fn issue24_fl_preset_arrows_step_and_wrap() {
        assert_eq!(step(-1, 1, 229), 0);
        assert_eq!(step(-1, -1, 229), 228);
        assert_eq!(step(0, -1, 229), 228);
        assert_eq!(step(228, 1, 229), 0);
        assert_eq!(step(4, 1, 229), 5);
        assert_eq!(step(0, 1, 0), -1);
        assert_eq!(position_text(3, 229), "4 / 229");
    }

    // tests/Issues167oTests.inc: issue24_preset_list_merges_fl_and_user_folders
    #[test]
    fn issue24_preset_list_merges_fl_and_user_folders() {
        let fl = scratch("fl");
        let user = scratch("user");
        for f in [
            "Default.fst",
            "Default (pad).fst",
            "SFX/Waterphone.fst",
            "Atmospheric/300 Ft Glass Bowl.fst",
            "Atmospheric/readme.txt",
            "Pad/Pad 10.fst",
            "Pad/Pad 2.fst",
        ] {
            touch(&fl.join(f), &[]);
        }
        touch(&user.join("Mine.fst"), &[]);
        touch(&user.join("SFX/Waterphone.fst"), &[2, 2]);

        let list = list_presets(
            &[
                fl.to_string_lossy().into_owned(),
                user.to_string_lossy().into_owned(),
                fl.join("missing").to_string_lossy().into_owned(),
            ],
            ".fst",
        );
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
                "SFX/Waterphone.fst",
            ]
        );
        assert_eq!(list.last().unwrap().name, "Waterphone");
        assert_eq!(fs::metadata(&list.last().unwrap().path).unwrap().len(), 2);
        assert_eq!(index_of_name(&list, "default (PAD)"), 1);
        assert_eq!(index_of_name(&list, "nothing"), -1);

        let roots = FlPathRoots {
            data: "/fl/Data".to_string(),
            user_data: "/docs/FL Studio".to_string(),
            ..Default::default()
        };
        let folders = plugin_preset_folders(&roots, true, "Ogun");
        assert_eq!(
            folders,
            vec![
                "/fl/Data/Patches/Plugin presets/Generators/Ogun",
                "/docs/FL Studio/Presets/Plugin presets/Generators/Ogun",
            ]
        );
        assert_eq!(
            plugin_preset_folders(&roots, false, "Fruity Reeverb 2")[0],
            "/fl/Data/Patches/Plugin presets/Effects/Fruity Reeverb 2"
        );

        let _ = fs::remove_dir_all(&fl);
        let _ = fs::remove_dir_all(&user);
    }
}
