//! Port of the JUCE-free logic of `src/ui/PluginPresetMenu.{h,cpp}` (and the preset-cycle
//! helpers of `core/PresetCycle.cpp` it uses): which files are plugin presets, the size limit of
//! a .lynxpreset, the entries of the preset bar (programs then user presets), stepping and its
//! hint, FL's natural order, the save wildcard and which plugin a preset belongs to.
//!
//! File access is behind [`PresetStore`]; the menus, applying a preset to a hosted plugin and
//! the core preset format (`src/core/PluginPresets.h`) are host glue / not ported.

/// The extensions a plugin preset can have.
pub const PRESET_EXTENSIONS: [&str; 4] = ["lynxpreset", "fxp", "fxb", "vstpreset"];

/// A .lynxpreset is refused above this size (64 MB).
pub const MAX_LYNXPRESET_BYTES: u64 = 64 * 1024 * 1024;

/// The first line of a LYNX plugin preset (`core/PluginPresets.cpp`).
pub const LYNXPRESET_HEADER: &str = "LYNX plugin preset 1";

fn extension(path: &str) -> Option<&str> {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.').map(|(_, ext)| ext)
}

fn stem(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    }
}

fn has_extension(path: &str, wanted: &str) -> bool {
    extension(path).is_some_and(|e| e.eq_ignore_ascii_case(wanted))
}

/// .lynxpreset (of a plugin), .fxp, .fxb or .vstpreset (case-insensitive, as JUCE's
/// File::hasFileExtension).
pub fn is_preset_file(path: &str) -> bool {
    extension(path).is_some_and(|ext| PRESET_EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// A .lynxpreset within the size limit is read; anything else is not.
pub fn is_readable_lynxpreset(path: &str, size: u64) -> bool {
    has_extension(path, "lynxpreset") && size <= MAX_LYNXPRESET_BYTES
}

/// The file formats the preset bar knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetFormat {
    LynxPreset,
    Fxp,
    Fxb,
    VstPreset,
}

pub fn format_of(path: &str) -> Option<PresetFormat> {
    let ext = extension(path)?;
    for (name, format) in [
        ("lynxpreset", PresetFormat::LynxPreset),
        ("fxp", PresetFormat::Fxp),
        ("fxb", PresetFormat::Fxb),
        ("vstpreset", PresetFormat::VstPreset),
    ] {
        if ext.eq_ignore_ascii_case(name) {
            return Some(format);
        }
    }
    None
}

/// The kind of hosted plugin, as far as the save formats go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginFormat {
    Other,
    Vst2,
    Vst3,
}

/// The formats "Save preset as..." offers: LYNX's own always, VST2's programs for a VST2,
/// VST3's preset for a VST3.
pub fn save_wildcard(format: PluginFormat) -> String {
    let mut w = "*.lynxpreset".to_owned();
    if format == PluginFormat::Vst2 {
        w.push_str(";*.fxp;*.fxb");
    }
    if format == PluginFormat::Vst3 {
        w.push_str(";*.vstpreset");
    }
    w
}

/// A .lynxpreset belongs to a plugin when it names it, or has no id and the same name.
pub fn belongs_to(preset_id: &str, preset_name: &str, plugin_id: &str, plugin_name: &str) -> bool {
    preset_id.is_empty() || preset_id == plugin_id || preset_name == plugin_name
}

/// What a preset file's read decided before the plugin touches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    NotAPluginPreset,
    TooLarge,
    Unreadable,
}

/// Checks a read file: a .lynxpreset must carry the plugin-preset header and stay under the
/// size limit, any other known preset format only has to be non-empty.
pub fn check_preset_file(path: &str, bytes: &[u8]) -> Result<PresetFormat, LoadError> {
    let format = format_of(path).ok_or(LoadError::NotAPluginPreset)?;
    if bytes.is_empty() {
        return Err(LoadError::Unreadable);
    }
    if format == PresetFormat::LynxPreset {
        if bytes.len() as u64 > MAX_LYNXPRESET_BYTES {
            return Err(LoadError::TooLarge);
        }
        let first_line = bytes.split(|b| *b == b'\n').next().unwrap_or_default();
        let first_line = String::from_utf8_lossy(first_line);
        if first_line.trim_end_matches('\r') != LYNXPRESET_HEADER {
            return Err(LoadError::NotAPluginPreset);
        }
    }
    Ok(format)
}

/// The preset files of one plugin's folder, sorted by file name in FL's natural order.
pub fn user_presets(store: &dyn PresetStore, folder: &str) -> Vec<String> {
    let mut files: Vec<String> = store
        .list_files(folder)
        .into_iter()
        .filter(|f| is_preset_file(f))
        .collect();
    files.sort_by(|a, b| natural_cmp(a, b));
    files
}

/// The file access the preset bar needs.
pub trait PresetStore {
    /// The files in `folder` (not recursive).
    fn list_files(&self, folder: &str) -> Vec<String>;
    /// The files under `folder`, subfolders included (the preset cycle walks the tree). A store
    /// that cannot walk overrides this; the default is the flat list.
    fn list_tree(&self, folder: &str) -> Vec<String> {
        self.list_files(folder)
    }
    fn read(&self, path: &str) -> Option<Vec<u8>>;
    fn write(&mut self, path: &str, bytes: &[u8]) -> bool;
}

/// One item of the preset bar: a factory program or a user preset file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub program: i32,       // a factory program, or
    pub file: Option<String>, // a user preset
    pub name: String,
}

/// The bar's list: the plugin's programs (when it has more than one), then the user presets.
pub fn entries(programs: &[String], files: &[String]) -> Vec<Entry> {
    let mut out = Vec::new();
    if programs.len() > 1 {
        for (i, name) in programs.iter().enumerate() {
            out.push(Entry {
                program: i as i32,
                file: None,
                name: if name.is_empty() { format!("Program {}", i + 1) } else { name.clone() },
            });
        }
    }
    for f in files {
        out.push(Entry { program: -1, file: Some(f.clone()), name: stem(f).to_owned() });
    }
    out
}

/// Which entry the bar shows now, -1 when none (a program with no file, or the current file).
pub fn current_index(entries: &[Entry], current_program: i32, current_file: Option<&str>) -> i32 {
    for (i, e) in entries.iter().enumerate() {
        let program = current_program >= 0 && e.program == current_program && e.file.is_none();
        let file = current_file.is_some() && e.file.as_deref() == current_file;
        if program || file {
            return i as i32;
        }
    }
    -1
}

/// The next index of the arrows: no preset yet → first (▶) / last (◀), then wraps. -1 when empty.
pub fn step_index(current: i32, delta: i32, count: i32) -> i32 {
    if count <= 0 {
        return -1;
    }
    let current = if current < 0 || current >= count { if delta > 0 { -1 } else { 0 } } else { current };
    ((current + delta) % count + count) % count
}

/// FL's hint after a step: "<index + 1> / <count>".
pub fn position_text(index: i32, count: i32) -> String {
    format!("{} / {}", index + 1, count)
}

/// An item of the preset bar's menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetMenuItem {
    Header(String),
    /// A factory program; `ticked` when it is current.
    Program { name: String, ticked: bool },
    /// Over 32 programs: the programs go into a submenu with this count.
    ProgramsSubmenu { count: i32 },
    /// A user preset file; `ticked` when it is current.
    User { name: String, ticked: bool },
    Separator,
    Save,
    Load,
    Export,
    /// The current file is inside the presets folder: delete it (its name).
    Delete(String),
    ShowFolder,
    /// An instrument only: play a note when a preset loads.
    Audition { ticked: bool },
    Randomize,
    Hybridize { ticked: bool },
}

/// The preset bar's menu (`PresetBar::presetsMenu`): the plugin's programs (a submenu over 32),
/// the user presets, the file actions, the audition (instruments) and Randomize / Hybridize.
pub fn preset_menu(
    entries: &[Entry],
    current_program: i32,
    current_file: Option<&str>,
    current_file_in_root: bool,
    is_instrument: bool,
    audition_on_load: bool,
    hybridize: bool,
) -> Vec<PresetMenuItem> {
    let mut menu = Vec::new();
    let factory = entries.iter().filter(|e| e.program >= 0).count() as i32;
    if factory > 0 {
        if factory <= 32 {
            menu.push(PresetMenuItem::Header("Plugin presets".to_owned()));
            for e in entries.iter().filter(|e| e.program >= 0) {
                menu.push(PresetMenuItem::Program {
                    name: e.name.clone(),
                    ticked: current_file.is_none() && e.program == current_program,
                });
            }
        } else {
            menu.push(PresetMenuItem::ProgramsSubmenu { count: factory });
        }
    }
    let mut users = false;
    for e in entries.iter().filter(|e| e.program < 0) {
        if !users {
            menu.push(PresetMenuItem::Header("Your presets".to_owned()));
            users = true;
        }
        menu.push(PresetMenuItem::User {
            name: e.name.clone(),
            ticked: e.file.as_deref() == current_file,
        });
    }
    menu.push(PresetMenuItem::Separator);
    menu.push(PresetMenuItem::Save);
    menu.push(PresetMenuItem::Load);
    menu.push(PresetMenuItem::Export);
    if let Some(file) = current_file {
        if current_file_in_root {
            menu.push(PresetMenuItem::Delete(stem(file).to_owned()));
        }
    }
    menu.push(PresetMenuItem::ShowFolder);
    if is_instrument {
        menu.push(PresetMenuItem::Separator);
        menu.push(PresetMenuItem::Audition { ticked: audition_on_load });
    }
    menu.push(PresetMenuItem::Separator);
    menu.push(PresetMenuItem::Randomize);
    menu.push(PresetMenuItem::Hybridize { ticked: hybridize });
    menu
}

/// Natural, case-insensitive comparison (FL's order): see [`crate::preset_cycle::compare_natural`].
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    crate::preset_cycle::compare_natural(a, b).cmp(&0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_files_by_extension() {
        assert!(is_preset_file("Warm pad.lynxpreset"));
        assert!(is_preset_file("bank.FXP"));
        assert!(is_preset_file("a/b/c.fxb"));
        assert!(is_preset_file("C:\\Presets\\x.vstpreset"));
        assert!(!is_preset_file("song.flp"));
        assert!(!is_preset_file("no-extension"));
        assert!(!is_preset_file("trailing."));
        // a dot in a folder does not count
        assert!(!is_preset_file("a.d/preset"));
    }

    #[test]
    fn lynxpreset_size_limit() {
        assert!(is_readable_lynxpreset("x.lynxpreset", 0));
        assert!(is_readable_lynxpreset("x.lynxpreset", MAX_LYNXPRESET_BYTES));
        assert!(!is_readable_lynxpreset("x.lynxpreset", MAX_LYNXPRESET_BYTES + 1));
        assert!(!is_readable_lynxpreset("x.fxp", 10));
    }

    #[test]
    fn formats_and_save_wildcards() {
        assert_eq!(format_of("a.fxp"), Some(PresetFormat::Fxp));
        assert_eq!(format_of("a.VSTPRESET"), Some(PresetFormat::VstPreset));
        assert_eq!(format_of("a.flp"), None);
        assert_eq!(save_wildcard(PluginFormat::Other), "*.lynxpreset");
        assert_eq!(save_wildcard(PluginFormat::Vst2), "*.lynxpreset;*.fxp;*.fxb");
        assert_eq!(save_wildcard(PluginFormat::Vst3), "*.lynxpreset;*.vstpreset");
    }

    #[test]
    fn preset_readiness() {
        let ok = format!("{}\nname = x\n", LYNXPRESET_HEADER);
        assert_eq!(check_preset_file("a.lynxpreset", ok.as_bytes()), Ok(PresetFormat::LynxPreset));
        assert_eq!(
            check_preset_file("a.lynxpreset", b"LYNX preset 1\nengine = Facet EQ\n"),
            Err(LoadError::NotAPluginPreset)
        );
        assert_eq!(check_preset_file("a.lynxpreset", b""), Err(LoadError::Unreadable));
        assert_eq!(check_preset_file("a.fxp", b"\x01\x02"), Ok(PresetFormat::Fxp));
        assert_eq!(check_preset_file("a.flp", b"x"), Err(LoadError::NotAPluginPreset));
        let huge = vec![b'x'; MAX_LYNXPRESET_BYTES as usize + 1];
        assert_eq!(check_preset_file("a.lynxpreset", &huge), Err(LoadError::TooLarge));
        // CRLF first line
        let crlf = format!("{}\r\nname = x\n", LYNXPRESET_HEADER);
        assert!(check_preset_file("a.lynxpreset", crlf.as_bytes()).is_ok());
    }

    #[test]
    fn a_preset_belongs_to_its_plugin() {
        assert!(belongs_to("VST3-A-1", "A", "VST3-A-1", "A"));
        assert!(belongs_to("", "A", "VST3-B-2", "A")); // no id: by name
        assert!(belongs_to("VST3-A-1", "A", "VST3-A-1", "renamed"));
        assert!(!belongs_to("VST3-A-1", "A", "VST3-B-2", "B"));
    }

    struct FakeStore(Vec<String>);
    impl PresetStore for FakeStore {
        fn list_files(&self, _folder: &str) -> Vec<String> {
            self.0.clone()
        }
        fn read(&self, _path: &str) -> Option<Vec<u8>> {
            None
        }
        fn write(&mut self, _path: &str, _bytes: &[u8]) -> bool {
            true
        }
    }

    #[test]
    fn user_presets_are_naturally_sorted() {
        let store = FakeStore(
            ["Preset 10.lynxpreset", "Preset 2.fxp", "notes.txt", "Bass.lynxpreset"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        );
        assert_eq!(
            user_presets(&store, "anywhere"),
            vec!["Bass.lynxpreset", "Preset 2.fxp", "Preset 10.lynxpreset"]
        );
    }

    #[test]
    fn natural_order() {
        use std::cmp::Ordering;
        assert_eq!(natural_cmp("Preset 2", "Preset 10"), Ordering::Less);
        assert_eq!(natural_cmp("Default", "Default (pad)"), Ordering::Less);
        assert_eq!(natural_cmp("abc", "ABC"), Ordering::Greater); // exact bytes break the tie
        assert_eq!(natural_cmp("Same", "Same"), Ordering::Equal);
        assert_eq!(natural_cmp("2", "02"), Ordering::Greater); // "2" vs "02": equal value, longer run? same; bytes tie → "02" < "2"
    }

    #[test]
    fn preset_bar_entries_and_stepping() {
        // one program: no program entries
        let files = vec!["Pad.lynxpreset".to_owned(), "Bass.fxp".to_owned()];
        assert_eq!(entries(&["Only".to_owned()], &files).len(), 2);
        let programs = vec!["Init".to_owned(), String::new()];
        let list = entries(&programs, &files);
        assert_eq!(list.len(), 4);
        assert_eq!(list[1].name, "Program 2");
        assert_eq!(list[2].name, "Pad");
        assert_eq!(current_index(&list, 1, None), 1);
        assert_eq!(current_index(&list, -1, Some("Bass.fxp")), 3);
        assert_eq!(current_index(&list, 7, None), -1);
        assert_eq!(step_index(-1, 1, 4), 0);
        assert_eq!(step_index(-1, -1, 4), 3);
        assert_eq!(step_index(3, 1, 4), 0);
        assert_eq!(step_index(0, -1, 4), 3);
        assert_eq!(step_index(0, 1, 0), -1);
        assert_eq!(step_index(9, 1, 4), 0);
        assert_eq!(position_text(0, 4), "1 / 4");
    }

    /// Derived from `PresetBar::presetsMenu` in `src/ui/PluginPresetMenu.cpp`.
    #[test]
    fn preset_menu_lists_programs_users_and_file_actions() {
        let list = entries(
            &["Init".to_owned(), "Pad".to_owned()],
            &["/root/User.lynxpreset".to_owned(), "/root/Bass.fxp".to_owned()],
        );
        let menu = preset_menu(&list, 0, None, false, true, true, false);
        assert_eq!(menu[0], PresetMenuItem::Header("Plugin presets".to_owned()));
        assert_eq!(menu[1], PresetMenuItem::Program { name: "Init".to_owned(), ticked: true });
        assert_eq!(menu[2], PresetMenuItem::Program { name: "Pad".to_owned(), ticked: false });
        assert_eq!(menu[3], PresetMenuItem::Header("Your presets".to_owned())); // once
        assert_eq!(menu[4], PresetMenuItem::User { name: "User".to_owned(), ticked: false });
        assert_eq!(menu[5], PresetMenuItem::User { name: "Bass".to_owned(), ticked: false });
        assert!(menu.contains(&PresetMenuItem::Audition { ticked: true }));
        assert!(menu.contains(&PresetMenuItem::Hybridize { ticked: false }));
        assert!(!menu.iter().any(|i| matches!(i, PresetMenuItem::Delete(_))));

        // a current file inside the presets folder can be deleted; an effect has no audition
        let menu = preset_menu(&list, 0, Some("/root/User.lynxpreset"), true, false, true, true);
        assert!(menu.contains(&PresetMenuItem::Delete("User".to_owned())));
        assert!(!menu.iter().any(|i| matches!(i, PresetMenuItem::Audition { .. })));
        assert!(menu.contains(&PresetMenuItem::Hybridize { ticked: true }));
        // a file loaded from elsewhere is never deleted
        let menu = preset_menu(&list, 0, Some("/elsewhere/User.lynxpreset"), false, false, false, false);
        assert!(!menu.iter().any(|i| matches!(i, PresetMenuItem::Delete(_))));

        // over 32 programs: only the submenu
        let many: Vec<Entry> = (0..33)
            .map(|i| Entry { program: i, file: None, name: format!("P{i}") })
            .collect();
        let menu = preset_menu(&many, 0, None, false, false, false, false);
        assert_eq!(menu[0], PresetMenuItem::ProgramsSubmenu { count: 33 });
        assert!(!menu.iter().any(|i| matches!(i, PresetMenuItem::Program { .. })));
        // no programs and no users: the file actions still make a menu
        let menu = preset_menu(&[], -1, None, false, false, false, false);
        assert_eq!(menu[0], PresetMenuItem::Separator);
        assert!(menu.contains(&PresetMenuItem::Save));
    }
}
