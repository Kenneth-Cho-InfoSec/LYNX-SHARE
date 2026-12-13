//! Port of the project naming / folder rules of `src/core/Templates.cpp` that the Save as window and the project
//! picker use: a legal project name, where the project file goes, and FL's free name ("Project_1", "Song_2"...).

use std::path::Path;

/// A name usable as a file name: characters Windows refuses become '_', spaces and dots are trimmed at the ends;
/// empty → "Untitled".
pub fn legal_project_name(name: &str) -> String {
    let mut out: String =
        name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || (c as u32) < 32 { '_' } else { c }).collect();
    let first = out.find(|c| c != ' ' && c != '.');
    let Some(first) = first else { return "Untitled".into() };
    out.drain(..first);
    while out.ends_with(' ') || out.ends_with('.') {
        out.pop();
    }
    if out.is_empty() {
        return "Untitled".into();
    }
    // round 190ue (PR #373): the names Windows keeps for its devices ("CON", "nul.backup", "COM1"...) can't be a file
    // or a folder there, also with an extension; they get a '_' so a project saved on Linux or macOS opens on Windows too
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let numbered = stem.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.as_bytes()[3].is_ascii_digit()
        && stem.as_bytes()[3] != b'0';
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered {
        out.insert(stem.len(), '_');
    }
    out
}

/// Where the project file goes: `<folder>/<name>/<name><ext>` with `own_folder`, else `<folder>/<name><ext>`; empty when
/// there is no folder. Uses '/'.
pub fn new_project_path(folder: &str, name: &str, own_folder: bool, extension: &str) -> String {
    if folder.is_empty() {
        return String::new();
    }
    let mut folder = folder.to_owned();
    while folder.len() > 1 && (folder.ends_with('/') || folder.ends_with('\\')) {
        folder.pop();
    }
    let name = legal_project_name(name);
    format!("{folder}/{}{name}{extension}", if own_folder { format!("{name}/") } else { String::new() })
}

/// The first save of a new project makes a folder for it: `chosenFile` ("<dir>/<typed name><ext>", '/' or '\\') becomes
/// "<dir>/<name>/<name><ext>" with the name made legal, or "<dir>/<name><ext>" when `<dir>` already is that folder.
pub fn project_folder_save_path(chosen_file: &str, extension: &str) -> String {
    let slash = chosen_file.rfind(['/', '\\']);
    let mut dir = match slash {
        None => String::new(),
        Some(0) => "/".to_owned(),
        Some(slash) => chosen_file[..slash].to_owned(),
    };
    let mut name = match slash {
        None => chosen_file.to_owned(),
        Some(slash) => chosen_file[slash + 1..].to_owned(),
    };
    // a byte suffix at a char boundary only: a name like "日本語" must not slice inside a character
    let has_extension = name.len() > extension.len()
        && name.is_char_boundary(name.len() - extension.len())
        && name[name.len() - extension.len()..].eq_ignore_ascii_case(extension);
    if has_extension {
        name.truncate(name.len() - extension.len());
    }
    let name = legal_project_name(&name);
    dir = dir.replace('\\', "/");
    while dir.len() > 1 && dir.ends_with('/') {
        dir.pop();
    }
    let dir_name = dir.rsplit('/').next().unwrap_or(&dir);
    let prefix = if dir.is_empty() {
        String::new()
    } else if dir == "/" {
        dir.clone()
    } else {
        format!("{dir}/")
    };
    let folder = if dir_name == name { String::new() } else { format!("{name}/") };
    format!("{prefix}{folder}{name}{extension}")
}

/// FL's new projects are named for you: with no name of the user's the first of "Project_1", "Project_2"... whose
/// project file (and, with `own_folder`, whose project folder) is not in `folder` yet; a taken name gets "_2", "_3"...
pub fn free_project_name(folder: &str, base: &str, own_folder: bool, extension: &str) -> String {
    let series = base.trim_matches([' ', '\t']).is_empty();
    let stem = if series { "Project".to_owned() } else { legal_project_name(base) };
    let candidate = |n: i32| -> String {
        if n == 0 {
            stem.clone()
        } else {
            format!("{stem}_{}", if series { n } else { n + 1 })
        }
    };
    let start = if series { 1 } else { 0 };
    for n in start..10000 {
        let name = candidate(n);
        let path = new_project_path(folder, &name, own_folder, extension);
        if path.is_empty() {
            return name; // (not saved yet: no folder to clash with)
        }
        let file = Path::new(&path);
        if file.exists() {
            continue;
        }
        if own_folder && file.parent().is_some_and(Path::exists) {
            continue; // (an empty or older folder there too)
        }
        return name;
    }
    candidate(start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lynx-ui-o-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn legal_names() {
        // tests/DialogsTests84.inc (new_project_setup_and_templates)
        assert_eq!(legal_project_name("  My: song?. "), "My_ song_");
        assert_eq!(legal_project_name(" .. "), "Untitled");
        // round 190ue (PR #373): Windows' device names get a '_' (with or without an extension), other names stay
        assert_eq!(legal_project_name("CON"), "CON_");
        assert_eq!(legal_project_name("nul.mix"), "nul_.mix");
        assert_eq!(legal_project_name("com7"), "com7_");
        assert_eq!(legal_project_name("Console"), "Console");
        assert_eq!(legal_project_name("COM10"), "COM10");
        assert_eq!(legal_project_name("LPT"), "LPT");
        assert_eq!(legal_project_name("a/b:c"), "a_b_c");
        assert_eq!(legal_project_name(""), "Untitled");
        assert_eq!(legal_project_name("com0"), "com0");
        assert_eq!(legal_project_name("x\u{1}y"), "x_y");
    }

    #[test]
    fn project_paths() {
        // tests/DialogsTests84.inc (new_project_setup_and_templates / project_folder_save_path_190sq)
        assert_eq!(new_project_path("", "Night Drive", true, ".lynx"), "");
        assert_eq!(new_project_path("C:\\Music\\", "Night Drive", true, ".lynx"), "C:\\Music/Night Drive/Night Drive.lynx");
        assert_eq!(new_project_path("/home/x", "Night Drive", false, ".lynx"), "/home/x/Night Drive.lynx");
        assert_eq!(project_folder_save_path("/home/y/Desktop/test.lynx", ".lynx"), "/home/y/Desktop/test/test.lynx");
        assert_eq!(project_folder_save_path("/home/y/Desktop/test", ".lynx"), "/home/y/Desktop/test/test.lynx");
        assert_eq!(project_folder_save_path("/home/y/Desktop/Test.LYNX", ".lynx"), "/home/y/Desktop/Test/Test.lynx");
        assert_eq!(project_folder_save_path("/home/y/Desktop/test/test.lynx", ".lynx"), "/home/y/Desktop/test/test.lynx");
        assert_eq!(
            project_folder_save_path("/home/y/Desktop/my:song?. .lynx", ".lynx"),
            "/home/y/Desktop/my_song_/my_song_.lynx"
        );
        assert_eq!(project_folder_save_path("/home/y/Desktop/beat.v2.lynx", ".lynx"), "/home/y/Desktop/beat.v2/beat.v2.lynx");
        assert_eq!(project_folder_save_path("/home/y/Desktop/ .lynx", ".lynx"), "/home/y/Desktop/Untitled/Untitled.lynx");
        assert_eq!(
            project_folder_save_path("C:\\Users\\y\\Music\\Night Drive.lynx", ".lynx"),
            "C:/Users/y/Music/Night Drive/Night Drive.lynx"
        );
        assert_eq!(project_folder_save_path("/beat.lynx", ".lynx"), "/beat/beat.lynx");
    }

    // the reported HIGH bug: a byte suffix slice panicked inside a multi-byte character
    #[test]
    fn non_ascii_project_paths_do_not_panic() {
        assert_eq!(project_folder_save_path("/tmp/日本語", ".lynx"), "/tmp/日本語/日本語.lynx");
        assert_eq!(project_folder_save_path("/tmp/日本語.lynx", ".lynx"), "/tmp/日本語/日本語.lynx");
        assert_eq!(project_folder_save_path("/tmp/é.LYNX", ".lynx"), "/tmp/é/é.lynx");
        assert_eq!(project_folder_save_path("/tmp/Ж", ".lynx"), "/tmp/Ж/Ж.lynx");
        // a shorter non-ASCII name than the extension
        assert_eq!(project_folder_save_path("/tmp/é", ".dawproject"), "/tmp/é/é.dawproject");
    }

    #[test]
    fn free_names_avoid_what_exists() {
        // tests/DialogsTests84.inc (new_project_names_are_filled_in_and_never_clash)
        let dir = temp_dir("free-names");
        let folder = dir.to_string_lossy().to_string();
        assert_eq!(free_project_name(&folder, "", true, ".lynx"), "Project_1");
        assert_eq!(free_project_name(&folder, "  ", true, ".lynx"), "Project_1");
        std::fs::create_dir_all(dir.join("Project_1")).unwrap();
        std::fs::write(dir.join("Project_1/Project_1.lynx"), b"x").unwrap();
        assert_eq!(free_project_name(&folder, "", true, ".lynx"), "Project_2");
        std::fs::create_dir_all(dir.join("Project_2")).unwrap();
        std::fs::write(dir.join("Project_2/Project_2.lynx"), b"x").unwrap();
        assert_eq!(free_project_name(&folder, "", true, ".lynx"), "Project_3");
        // an empty folder counts as taken too: the new project gets a folder of its own
        std::fs::create_dir_all(dir.join("Project_3")).unwrap();
        assert_eq!(free_project_name(&folder, "", true, ".lynx"), "Project_4");

        // without the project's own folder only the project file matters
        let flat = dir.join("flat");
        std::fs::create_dir_all(&flat).unwrap();
        std::fs::write(flat.join("Project_1.lynx"), b"x").unwrap();
        let flat_str = flat.to_string_lossy().to_string();
        assert_eq!(free_project_name(&flat_str, "", false, ".lynx"), "Project_2");
        assert_eq!(free_project_name(&flat_str, "Sketch", false, ".lynx"), "Sketch");

        // a name typed by the user that is taken gets "_2", "_3"; illegal characters become '_'
        std::fs::create_dir_all(dir.join("My Song")).unwrap();
        std::fs::write(dir.join("My Song/My Song.lynx"), b"x").unwrap();
        assert_eq!(free_project_name(&folder, "My Song", true, ".lynx"), "My Song_2");
        std::fs::create_dir_all(dir.join("My Song_2")).unwrap();
        std::fs::write(dir.join("My Song_2/My Song_2.lynx"), b"x").unwrap();
        assert_eq!(free_project_name(&folder, "My Song", true, ".lynx"), "My Song_3");
        assert_eq!(free_project_name(&folder, "My: Song?", true, ".lynx"), "My_ Song_");

        // no folder yet: the name as it is
        assert_eq!(free_project_name("", "", true, ".lynx"), "Project_1");
        assert_eq!(free_project_name("", "Sketch", true, ".lynx"), "Sketch");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
