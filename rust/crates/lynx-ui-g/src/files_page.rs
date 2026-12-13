//! Models for the Files settings page (`FolderList`, `FlFolderRow`, `TemplatesFolderRow` in
//! `ui/SettingsDialog.cpp`).

/// A single row's display data in [`FolderListModel`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderRowDisplay {
    Empty { text: &'static str },
    Item { text: String, missing: bool, selected: bool },
}

/// Model behind `FolderList` in `ui/SettingsDialog.cpp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderListModel {
    pub folders: Vec<String>,
    pub check_exists: bool,
    pub selected_row: Option<usize>,
}

impl FolderListModel {
    pub fn new(folders: Vec<String>, check_exists: bool) -> Self {
        Self { folders, check_exists, selected_row: None }
    }

    /// Least height that shows the heading, the note, two rows and every button.
    pub fn minimum_height(has_extra_button: bool) -> i32 {
        let buttons = if has_extra_button { 26 + 6 + 26 + 6 + 26 } else { 26 + 6 + 26 };
        28 + 4 + 20 + 4 + (2 * 24 + 2).max(buttons)
    }

    /// The number of rows shown in the list box (at least 1 for the `(none yet)` placeholder).
    pub fn row_count(&self) -> usize {
        self.folders.len().max(1)
    }

    /// Typing jumps to the folder whose file name starts with the typed prefix.
    pub fn name_for_row(&self, row: usize) -> &str {
        self.folders
            .get(row)
            .map(|p| file_name_component(p))
            .unwrap_or("")
    }

    pub fn remove_enabled(&self) -> bool {
        !self.folders.is_empty() && self.selected_row.is_some_and(|r| r < self.folders.len())
    }

    /// Adds `path` if `is_directory` is true and no case-insensitive duplicate is present.
    pub fn add_folder(&mut self, path: &str, is_directory: bool) -> bool {
        if !is_directory {
            return false;
        }
        if self.folders.iter().any(|existing| existing.eq_ignore_ascii_case(path)) {
            return false;
        }
        self.folders.push(path.to_string());
        true
    }

    /// Removes the currently selected folder and clears selection.
    pub fn remove_selected(&mut self) -> bool {
        let Some(row) = self.selected_row else {
            return false;
        };
        if row >= self.folders.len() {
            return false;
        }
        self.folders.remove(row);
        self.selected_row = None;
        true
    }

    pub fn display_rows(&self, is_dir: impl Fn(&str) -> bool) -> Vec<FolderRowDisplay> {
        if self.folders.is_empty() {
            return vec![FolderRowDisplay::Empty { text: "(none yet)" }];
        }
        self.folders
            .iter()
            .enumerate()
            .map(|(i, path)| {
                let exists = !self.check_exists || is_dir(path);
                let text = if exists { path.clone() } else { format!("{path}  (not found)") };
                FolderRowDisplay::Item {
                    text,
                    missing: !exists,
                    selected: self.selected_row == Some(i),
                }
            })
            .collect()
    }
}

fn file_name_component(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().unwrap_or("")
}

/// Where the active FL Studio installation came from (`FlStudioInstall::Source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlInstallSource {
    #[default]
    None,
    Variable,
    Setting,
    Detected,
}

/// Result status of checking an FL Studio installation candidate (`flinstall::Status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlCheckStatus {
    Ok,
    Several,
    NotReadable,
    UserData,
    #[default]
    Missing,
    NotFl,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FlInstallCheck {
    pub status: FlCheckStatus,
    pub folder: String,
    pub version: String,
    pub missing: String,
    pub candidates: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlDataLine {
    pub name: String,
    pub readable: bool,
}

/// Snapshot produced by `FlFolderRow::look()`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FlInstallFound {
    pub install_dir: String,
    pub install_dir_exists: bool,
    pub source: FlInstallSource,
    pub variable: String,
    pub setting: String,
    pub saved: FlInstallCheck,
    pub in_use: FlInstallCheck,
    pub data: Vec<FlDataLine>,
}

/// Action to take after checking a user-chosen FL Studio folder (`FlFolderRow::take`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlTakeAction {
    Save(String),
    Offer(Vec<String>),
    Status(String),
}

/// Action to take after auto-detecting FL Studio folders (`FlFolderRow::find`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlFindAction {
    Save(String),
    Offer(Vec<String>),
    Status(String),
}

pub const FL_SAVE_CHANGED_EXTRA: &str =
    "New instruments, presets and the Browser use it now. The open project's instruments follow when it is opened again, the metronome after a restart.";
pub const FL_SAVE_FAILED_TEXT: &str = "The setting could not be saved.";
pub const FL_READING_TEXT: &str = "Reading the folder...";

/// Pure logic and state of `FlFolderRow` in `ui/SettingsDialog.cpp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlFolderRowState {
    pub persistent: bool,
    pub turns: u64,
    pub path_text: String,
    pub empty_placeholder: String,
    pub status_text: String,
    pub clear_enabled: bool,
}

impl FlFolderRowState {
    pub fn new(persistent: bool) -> Self {
        Self {
            persistent,
            turns: 0,
            path_text: String::new(),
            empty_placeholder: "(found automatically)".into(),
            status_text: String::new(),
            clear_enabled: false,
        }
    }

    pub fn height_for(status_text_height: f32, border_top_bottom: i32) -> i32 {
        let status_h = (status_text_height.ceil() as i32 + border_top_bottom + 4).max(36);
        28 + 4 + 20 + 4 + 26 + 6 + status_h
    }

    /// Whether the folder in use is already shown in the path box or `LYNX_FL_INSTALL` line.
    pub fn path_shown(f: &FlInstallFound) -> bool {
        f.source == FlInstallSource::Variable
            || f.source == FlInstallSource::Setting
            || (f.source == FlInstallSource::Detected && f.setting.is_empty())
            || (!f.setting.is_empty() && same_path(&f.setting, &f.install_dir))
    }

    /// Placeholder text for the empty path box.
    pub fn empty_box_placeholder(f: &FlInstallFound) -> String {
        let automatic =
            f.setting.is_empty() && f.source == FlInstallSource::Detected && f.install_dir_exists;
        if automatic {
            format!("{} (found automatically)", f.install_dir)
        } else {
            "(found automatically)".into()
        }
    }

    /// Multi-line status description of the FL Studio installation state.
    pub fn describe(f: &FlInstallFound) -> String {
        let mut lines = Vec::new();
        let by_variable = !f.variable.is_empty() && f.source == FlInstallSource::Variable;
        if by_variable {
            lines.push(format!(
                "The LYNX_FL_INSTALL variable is set and wins over this setting: {}",
                f.variable
            ));
        } else if !f.variable.is_empty() {
            lines.push(format!(
                "The LYNX_FL_INSTALL variable names a folder that is not there or is no FL Studio installation: {}",
                f.variable
            ));
        }
        if !f.setting.is_empty() && f.source != FlInstallSource::Setting && !by_variable {
            match f.saved.status {
                FlCheckStatus::NotReadable => lines.push(
                    "LYNX SHARE may not read the saved folder: check the drive's mount options and permissions. It is kept.".into(),
                ),
                FlCheckStatus::Missing => lines.push(
                    "The saved folder is not there now. It is kept and used again when the drive is mounted.".into(),
                ),
                _ => lines.push(
                    "The saved folder has no FL Studio installation in it. Choose the folder FL Studio is installed in.".into(),
                ),
            }
        }
        if !f.install_dir_exists {
            lines.push(
                "No FL Studio installation was found. The engines play LYNX SHARE's own data sets."
                    .into(),
            );
            return lines.join("\n");
        }
        if Self::path_shown(f) {
            if f.in_use.version.is_empty() {
                lines.push("FL Studio found.".into());
            } else {
                lines.push(format!("FL Studio {} found.", f.in_use.version));
            }
        } else if f.in_use.version.is_empty() {
            lines.push(format!("FL Studio found: {}", f.install_dir));
        } else {
            lines.push(format!("FL Studio {} found: {}", f.in_use.version, f.install_dir));
        }
        if !f.in_use.missing.is_empty() {
            lines.push(format!(
                "Its {} folder is missing or can't be read, so presets or engine data are missing.",
                f.in_use.missing
            ));
        }
        let yes: Vec<&str> = f.data.iter().filter(|d| d.readable).map(|d| d.name.as_str()).collect();
        let no: Vec<&str> = f.data.iter().filter(|d| !d.readable).map(|d| d.name.as_str()).collect();
        if !yes.is_empty() {
            lines.push(format!("Engine data found for: {}", yes.join(", ")));
        }
        if !no.is_empty() {
            lines.push(format!(
                "Not found, not readable or from another FL version: {}",
                no.join(", ")
            ));
        }
        lines.join("\n")
    }

    /// Starts an async lookup turn and returns its token.
    pub fn begin_async_check(&mut self) -> u64 {
        self.status_text = FL_READING_TEXT.into();
        self.turns += 1;
        self.turns
    }

    pub fn is_current_turn(&self, turn: u64) -> bool {
        self.turns == turn
    }

    pub fn apply_found(&mut self, found: Option<&FlInstallFound>, extra: &str) {
        if !self.persistent {
            self.path_text = "/mnt/windows/Program Files/Image-Line/FL Studio 2026".into();
            self.status_text =
                "FL Studio 26.1 found.\nEngine data found for: Transistor Bass, Kepler, MiniSynth, Sawer"
                    .into();
            return;
        }
        let Some(f) = found else { return };
        self.path_text = f.setting.clone();
        self.clear_enabled = !self.path_text.is_empty();
        self.empty_placeholder = Self::empty_box_placeholder(f);
        let mut text = Self::describe(f);
        if !extra.is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(extra);
        }
        self.status_text = text;
    }

    pub fn take_action(folder: &str, check: &FlInstallCheck) -> FlTakeAction {
        match check.status {
            FlCheckStatus::Ok => FlTakeAction::Save(check.folder.clone()),
            FlCheckStatus::Several => FlTakeAction::Offer(check.candidates.clone()),
            FlCheckStatus::NotReadable => FlTakeAction::Status(format!(
                "LYNX SHARE may not read this folder: {folder}. Check the drive's mount options and permissions. Nothing was changed."
            )),
            FlCheckStatus::UserData => FlTakeAction::Status(
                "This is FL Studio's user data folder, not the installation. Choose the folder FL Studio is installed in. Nothing was changed.".into(),
            ),
            FlCheckStatus::Missing => FlTakeAction::Status(format!(
                "This folder is not there now: {folder}. Nothing was changed."
            )),
            FlCheckStatus::NotFl => FlTakeAction::Status(format!(
                "There is no FL Studio installation in this folder: {folder}. Choose the folder FL Studio is installed in. Nothing was changed."
            )),
        }
    }

    pub fn find_action(found: &[String]) -> FlFindAction {
        if found.is_empty() {
            FlFindAction::Status(
                "No FL Studio was found in the usual places or on mounted drives. Use Browse if it is somewhere else.".into(),
            )
        } else if found.len() == 1 {
            FlFindAction::Save(found[0].clone())
        } else {
            FlFindAction::Offer(found.to_vec())
        }
    }
}

fn same_path(a: &str, b: &str) -> bool {
    let na = a.trim_end_matches(['/', '\\']);
    let nb = b.trim_end_matches(['/', '\\']);
    na == nb
}

pub const TEMPLATES_ROW_HEIGHT: i32 = 28 + 4 + 34 + 4 + 26;
pub const NON_PERSISTENT_TEMPLATES_PATH: &str = "C:\\Users\\me\\Documents\\LYNX\\Templates";

/// Model behind `TemplatesFolderRow` in `ui/SettingsDialog.cpp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplatesFolderState {
    pub persistent: bool,
    pub shown_path: String,
    pub reset_enabled: bool,
}

impl TemplatesFolderState {
    pub fn new(persistent: bool, user_templates_folder: &str, chosen_templates_folder: &str) -> Self {
        let mut s = Self {
            persistent,
            shown_path: String::new(),
            reset_enabled: false,
        };
        s.refresh(user_templates_folder, chosen_templates_folder);
        s
    }

    pub fn refresh(&mut self, user_templates_folder: &str, chosen_templates_folder: &str) {
        self.shown_path = if self.persistent {
            user_templates_folder.to_string()
        } else {
            NON_PERSISTENT_TEMPLATES_PATH.to_string()
        };
        self.reset_enabled = self.persistent && !chosen_templates_folder.is_empty();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_list_minimum_height_and_empty_row() {
        assert_eq!(FolderListModel::minimum_height(false), 114);
        assert_eq!(FolderListModel::minimum_height(true), 146);

        let list = FolderListModel::new(vec![], true);
        assert_eq!(list.row_count(), 1);
        assert!(!list.remove_enabled());
        assert_eq!(list.name_for_row(0), "");
        assert_eq!(list.display_rows(|_| false), vec![FolderRowDisplay::Empty { text: "(none yet)" }]);
    }

    #[test]
    fn folder_list_add_deduplicates_case_insensitively_and_remove_clears_selection() {
        let mut list = FolderListModel::new(vec![], true);
        assert!(!list.add_folder("/missing", false));
        assert!(list.add_folder("/Audio/Samples", true));
        assert!(!list.add_folder("/audio/samples", true));
        assert!(list.add_folder("C:\\Sounds\\Kicks\\", true));
        assert_eq!(list.row_count(), 2);
        assert_eq!(list.name_for_row(0), "Samples");
        assert_eq!(list.name_for_row(1), "Kicks");

        list.selected_row = Some(0);
        assert!(list.remove_enabled());
        assert_eq!(
            list.display_rows(|p| p.starts_with('/')),
            vec![
                FolderRowDisplay::Item {
                    text: "/Audio/Samples".into(),
                    missing: false,
                    selected: true,
                },
                FolderRowDisplay::Item {
                    text: "C:\\Sounds\\Kicks\\  (not found)".into(),
                    missing: true,
                    selected: false,
                },
            ]
        );

        assert!(list.remove_selected());
        assert_eq!(list.selected_row, None);
        assert!(!list.remove_enabled());
        assert_eq!(list.folders, vec!["C:\\Sounds\\Kicks\\"]);
    }

    #[test]
    fn fl_folder_describe_covers_variable_saved_and_data_lines() {
        let mut f = FlInstallFound {
            install_dir: "/opt/fl24".into(),
            install_dir_exists: true,
            source: FlInstallSource::Detected,
            variable: String::new(),
            setting: String::new(),
            saved: FlInstallCheck::default(),
            in_use: FlInstallCheck {
                status: FlCheckStatus::Ok,
                folder: "/opt/fl24".into(),
                version: "24.2".into(),
                missing: "Artwork".into(),
                candidates: vec![],
            },
            data: vec![
                FlDataLine { name: "Transistor Bass".into(), readable: true },
                FlDataLine { name: "Sawer".into(), readable: false },
            ],
        };
        assert!(FlFolderRowState::path_shown(&f));
        assert_eq!(
            FlFolderRowState::empty_box_placeholder(&f),
            "/opt/fl24 (found automatically)"
        );
        assert_eq!(
            FlFolderRowState::describe(&f),
            "FL Studio 24.2 found.\n\
             Its Artwork folder is missing or can't be read, so presets or engine data are missing.\n\
             Engine data found for: Transistor Bass\n\
             Not found, not readable or from another FL version: Sawer"
        );

        // Saved folder missing on an unmounted drive, falling back to detected install.
        f.setting = "/mnt/win/FL".into();
        f.saved.status = FlCheckStatus::Missing;
        assert!(!FlFolderRowState::path_shown(&f));
        assert_eq!(FlFolderRowState::empty_box_placeholder(&f), "(found automatically)");
        let desc = FlFolderRowState::describe(&f);
        assert!(desc.contains("The saved folder is not there now."));
        assert!(desc.contains("FL Studio 24.2 found: /opt/fl24"));

        // Env variable overrides everything, and no FL found at all.
        f.source = FlInstallSource::Variable;
        f.variable = "/env/fl".into();
        f.install_dir_exists = false;
        assert_eq!(
            FlFolderRowState::describe(&f),
            "The LYNX_FL_INSTALL variable is set and wins over this setting: /env/fl\n\
             No FL Studio installation was found. The engines play LYNX SHARE's own data sets."
        );
    }

    #[test]
    fn fl_folder_take_find_and_async_turns() {
        assert_eq!(
            FlFolderRowState::take_action(
                "/x",
                &FlInstallCheck { status: FlCheckStatus::Ok, folder: "/x/FL".into(), ..Default::default() }
            ),
            FlTakeAction::Save("/x/FL".into())
        );
        assert_eq!(
            FlFolderRowState::take_action(
                "/x",
                &FlInstallCheck { status: FlCheckStatus::UserData, ..Default::default() }
            ),
            FlTakeAction::Status(
                "This is FL Studio's user data folder, not the installation. Choose the folder FL Studio is installed in. Nothing was changed.".into()
            )
        );
        assert_eq!(
            FlFolderRowState::find_action(&[]),
            FlFindAction::Status(
                "No FL Studio was found in the usual places or on mounted drives. Use Browse if it is somewhere else.".into()
            )
        );
        assert_eq!(
            FlFolderRowState::find_action(&["/a".into()]),
            FlFindAction::Save("/a".into())
        );
        assert_eq!(
            FlFolderRowState::find_action(&["/a".into(), "/b".into()]),
            FlFindAction::Offer(vec!["/a".into(), "/b".into()])
        );

        let mut row = FlFolderRowState::new(true);
        let t1 = row.begin_async_check();
        assert_eq!(row.status_text, FL_READING_TEXT);
        let t2 = row.begin_async_check();
        assert!(!row.is_current_turn(t1));
        assert!(row.is_current_turn(t2));
        assert_eq!(FlFolderRowState::height_for(20.0, 4), 124);
    }

    #[test]
    fn templates_folder_state_tracks_persistence_and_reset_enabled() {
        assert_eq!(TEMPLATES_ROW_HEIGHT, 96);
        let mut s = TemplatesFolderState::new(true, "/home/u/Documents/LYNX/Templates", "");
        assert_eq!(s.shown_path, "/home/u/Documents/LYNX/Templates");
        assert!(!s.reset_enabled);

        s.refresh("/mnt/sync/Templates", "/mnt/sync/Templates");
        assert_eq!(s.shown_path, "/mnt/sync/Templates");
        assert!(s.reset_enabled);

        let demo = TemplatesFolderState::new(false, "/ignored", "/ignored");
        assert_eq!(demo.shown_path, NON_PERSISTENT_TEMPLATES_PATH);
        assert!(!demo.reset_enabled);
    }
}
