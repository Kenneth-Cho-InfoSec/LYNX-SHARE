//! Port of the rules of `src/ui/PluginPresetMenu.cpp`: preset file kinds, the read limits, the VST2 preset load
//! decision, the preset list and the preset menu's structure.
//!
//! The plugin instance, the file system and the JUCE widgets are the host's. The ◀ ▶ stepping (core/PresetCycle) is
//! already ported in `lynx-ui-h`.

/// The largest LYNX preset file read (64 MiB).
pub const MAX_LYNX_PRESET_BYTES: u64 = 64 * 1024 * 1024;

/// The preset extensions in a plugin's folder.
pub fn is_preset_file(file_name: &str) -> bool {
    matches!(extension(file_name), Some("lynxpreset" | "fxp" | "fxb" | "vstpreset"))
}

fn extension(file_name: &str) -> Option<&str> {
    std::path::Path::new(file_name).extension().and_then(|e| e.to_str())
}

/// Whether a LYNX preset can be read: the right extension and at most [`MAX_LYNX_PRESET_BYTES`].
pub fn readable_lynx_preset(file_name: &str, size: u64) -> bool {
    extension(file_name) == Some("lynxpreset") && size <= MAX_LYNX_PRESET_BYTES
}

/// A parsed VST2 preset (`.fxp` / `.fxb`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FxInfo {
    pub plugin_id: i32,
    pub is_chunk: bool,
    pub is_bank: bool,
    pub current_program: i32,
    /// One entry per program: its parameter count.
    pub programs: Vec<usize>,
}

/// What loading a preset file into a VST2 plugin does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FxLoad {
    /// Not a VST2 preset LYNX can read.
    NotFx,
    /// Saved by another plugin.
    OtherPlugin,
    /// It holds the plugin's own data: only an in-process VST2 can read it.
    ChunkNeedsInProcess,
    /// The parameter counts differ (file, plugin).
    ParameterMismatch { file: usize, plugin: usize },
    /// The parameters were set.
    Loaded,
    /// Every program of the bank was set.
    BankLoaded,
}

/// `loadFx`'s decision. `unique_id` is the running plugin's VST2 id (`None`: not an in-process VST2).
pub fn load_fx(fx: Option<&FxInfo>, unique_id: Option<i32>, param_count: usize, num_programs: i32) -> FxLoad {
    let Some(fx) = fx else {
        return FxLoad::NotFx;
    };
    if let Some(id) = unique_id {
        if fx.plugin_id != 0 && fx.plugin_id != id {
            return FxLoad::OtherPlugin;
        }
    }
    if fx.is_chunk {
        if unique_id.is_none() {
            return FxLoad::ChunkNeedsInProcess;
        }
        return FxLoad::Loaded;
    }
    let file_params = fx.programs.first().copied().unwrap_or(0);
    if fx.programs.is_empty() || file_params != param_count {
        return FxLoad::ParameterMismatch { file: file_params, plugin: param_count };
    }
    if fx.is_bank && num_programs > 1 {
        FxLoad::BankLoaded
    } else {
        FxLoad::Loaded
    }
}

/// One row of the preset bar: a plugin program or a user preset file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// The plugin's program, or -1 for a file.
    pub program: i32,
    pub file: Option<String>,
    pub name: String,
}

/// The preset bar's list: the plugin's programs (when it has more than one), then the user's preset files.
pub fn entries(program_count: i32, program_name: impl Fn(i32) -> String, preset_files: &[String]) -> Vec<Entry> {
    let mut out = Vec::new();
    if program_count > 1 {
        for i in 0..program_count {
            let name = program_name(i);
            out.push(Entry {
                program: i,
                file: None,
                name: if name.is_empty() { format!("Program {}", i + 1) } else { name },
            });
        }
    }
    for file in preset_files {
        out.push(Entry {
            program: -1,
            file: Some(file.clone()),
            name: std::path::Path::new(file)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        });
    }
    out
}

/// The entry the arrows are at: the current program (while no file is current), or the current file.
pub fn current_index(entries: &[Entry], current_program: i32, current_file: Option<&str>) -> Option<usize> {
    entries.iter().position(|e| {
        (current_program >= 0 && e.program == current_program && current_file.is_none())
            || (current_file.is_some() && e.file.as_deref() == current_file)
    })
}

/// An item of the preset menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetMenuItem {
    Header(String),
    /// A program's item; `ticked` when it is current.
    Program { name: String, ticked: bool },
    /// Over 32 programs, the programs go into a submenu.
    ProgramsSubmenu { count: i32 },
    /// A user preset; `ticked` when it is current.
    User { name: String, ticked: bool },
    Separator,
    Save,
    Load,
    Export,
    /// Only for a current file inside the presets root.
    Delete(String),
    ShowFolder,
    /// An instrument only.
    Audition { ticked: bool },
    Randomize,
    Hybridize { ticked: bool },
}

/// The preset menu (`PresetBar::presetsMenu`).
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
            menu.push(PresetMenuItem::Header("Plugin presets".into()));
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
            menu.push(PresetMenuItem::Header("Your presets".into()));
            users = true;
        }
        menu.push(PresetMenuItem::User { name: e.name.clone(), ticked: e.file.as_deref() == current_file });
    }
    menu.push(PresetMenuItem::Separator);
    menu.push(PresetMenuItem::Save);
    menu.push(PresetMenuItem::Load);
    menu.push(PresetMenuItem::Export);
    if let Some(file) = current_file {
        if current_file_in_root {
            let name = std::path::Path::new(file)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            menu.push(PresetMenuItem::Delete(name));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_kinds() {
        for f in ["a.lynxpreset", "a.fxp", "a.fxb", "a.vstpreset"] {
            assert!(is_preset_file(f), "{f}");
        }
        assert!(!is_preset_file("a.fst"));
        assert!(!is_preset_file("a.wav"));
        assert!(readable_lynx_preset("a.lynxpreset", MAX_LYNX_PRESET_BYTES));
        assert!(!readable_lynx_preset("a.lynxpreset", MAX_LYNX_PRESET_BYTES + 1));
        assert!(!readable_lynx_preset("a.fxp", 10));
    }

    #[test]
    fn vst2_load_decision() {
        assert_eq!(load_fx(None, Some(1), 2, 1), FxLoad::NotFx);
        let prog = FxInfo { plugin_id: 7, programs: vec![2], ..Default::default() };
        assert_eq!(load_fx(Some(&prog), Some(8), 2, 1), FxLoad::OtherPlugin);
        assert_eq!(load_fx(Some(&prog), Some(7), 2, 1), FxLoad::Loaded);
        assert_eq!(load_fx(Some(&prog), None, 2, 1), FxLoad::Loaded);
        assert_eq!(load_fx(Some(&prog), Some(7), 3, 1), FxLoad::ParameterMismatch { file: 2, plugin: 3 });
        let chunk = FxInfo { is_chunk: true, ..prog.clone() };
        assert_eq!(load_fx(Some(&chunk), None, 2, 1), FxLoad::ChunkNeedsInProcess);
        assert_eq!(load_fx(Some(&chunk), Some(7), 2, 1), FxLoad::Loaded);
        let bank = FxInfo { is_bank: true, programs: vec![2, 2], ..prog };
        assert_eq!(load_fx(Some(&bank), Some(7), 2, 2), FxLoad::BankLoaded);
        assert_eq!(load_fx(Some(&bank), Some(7), 2, 1), FxLoad::Loaded);
    }

    #[test]
    fn list_and_current_entry() {
        let list = entries(3, |i| if i == 1 { String::new() } else { format!("P{i}") }, &["/x/Bass.fxp".into()]);
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].name, "P0");
        assert_eq!(list[1].name, "Program 2");
        assert_eq!(list[3].name, "Bass");
        assert_eq!(current_index(&list, 1, None), Some(1));
        assert_eq!(current_index(&list, 1, Some("/x/Bass.fxp")), Some(3));
        assert_eq!(current_index(&list, -1, Some("/x/Nope.fxp")), None);
        // one program: no program rows
        assert_eq!(entries(1, |i| format!("P{i}"), &[]).len(), 0);
    }

    #[test]
    fn menu_structure() {
        let list = entries(2, |i| format!("P{i}"), &["/root/User.fxp".into()]);
        let menu = preset_menu(&list, 0, None, false, true, true, false);
        assert_eq!(menu[0], PresetMenuItem::Header("Plugin presets".into()));
        assert_eq!(menu[1], PresetMenuItem::Program { name: "P0".into(), ticked: true });
        assert_eq!(menu[3], PresetMenuItem::Header("Your presets".into()));
        assert_eq!(menu[4], PresetMenuItem::User { name: "User".into(), ticked: false });
        assert!(menu.contains(&PresetMenuItem::Audition { ticked: true }));
        assert!(menu.contains(&PresetMenuItem::Hybridize { ticked: false }));
        assert!(!menu.iter().any(|i| matches!(i, PresetMenuItem::Delete(_))));
        // a current file inside the root can be deleted; an effect has no audition
        let menu = preset_menu(&list, 0, Some("/root/User.fxp"), true, false, true, true);
        assert!(menu.contains(&PresetMenuItem::Delete("User".into())));
        assert!(!menu.iter().any(|i| matches!(i, PresetMenuItem::Audition { .. })));
        // over 32 programs: a submenu
        let many = entries(33, |i| format!("P{i}"), &[]);
        assert!(matches!(preset_menu(&many, 0, None, false, false, false, false)[0], PresetMenuItem::ProgramsSubmenu { count: 33 }));
    }
}
