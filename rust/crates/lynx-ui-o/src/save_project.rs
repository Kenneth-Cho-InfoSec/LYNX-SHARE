//! Non-drawing logic of `src/ui/SaveProjectDialog.cpp` / `.h`: FL 2026's "Save as" window for a project that was never
//! saved. The name follows the location, the project folder / target file are computed from the fields, and the
//! questions asked before a taken name is used are decided here. The window, its widgets and their painting stay with
//! the host.

use crate::project_names::{free_project_name, legal_project_name};
use lynx_core::song::project::ProjectInfo;
use lynx_platform::paths::documents_folder;
use std::path::{Path, PathBuf};

/// The project file's extension (`engine/ProjectFile.h`).
pub const PROJECT_EXTENSION: &str = ".lynx";

/// LYNX's default folder for new projects `<Documents>/LYNX/Projects`: the window's Auto.
pub fn default_projects_folder() -> PathBuf {
    documents_folder().join("LYNX").join("Projects")
}

/// Which save opens the window (FL 2026): for a project never saved, unless "Don't show this in the future" turned
/// `ask_for_new` off; for a saved project's Save as..., only with the LYNX extra "file.saveWindowAlways".
pub fn save_opens_window(never_saved: bool, ask_for_new: bool, extra_on: bool) -> bool {
    if never_saved { ask_for_new } else { extra_on }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SaveProjectSetup {
    /// The Location offered (made when missing); empty: LYNX's default projects folder.
    pub folder: PathBuf,
    /// The name offered; empty: FL's "Project_N".
    pub name: String,
    /// "Create new project folder"
    pub own_folder: bool,
    /// "Copy used samples to the project folder" (FL's default)
    pub copy_samples: bool,
    /// 0 Move, 1 Copy, 2 Don't move or copy (FL's "files created for this project")
    pub created_files: i32,
    /// Information... (title, author, web link, genre)
    pub info: ProjectInfo,
    /// What Auto sets; empty: LYNX's default projects folder.
    pub default_folder: PathBuf,
}

impl Default for SaveProjectSetup {
    fn default() -> Self {
        Self { own_folder: true, copy_samples: true, created_files: 0, ..Self::new_empty() }
    }
}

impl SaveProjectSetup {
    fn new_empty() -> Self {
        Self {
            folder: PathBuf::new(),
            name: String::new(),
            own_folder: true,
            copy_samples: true,
            created_files: 0,
            info: ProjectInfo::default(),
            default_folder: PathBuf::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveProjectKind {
    /// Write `file`.
    Save,
    /// Skip: the regular file dialog instead.
    Skip,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SaveProjectRequest {
    pub kind: SaveProjectKind,
    /// Where the project is written (Kind::Save).
    pub file: PathBuf,
    /// The file is in a project folder of its own (`<location>/<name>/<name>.lynx`).
    pub own_folder: bool,
    /// Copy the samples used from outside the folder into it first (only with own_folder).
    pub copy_samples: bool,
    /// The recordings made for this project: 0 move, 1 copy, 2 leave (only with own_folder).
    pub created_files: i32,
    /// The Information fields as they were left.
    pub info: ProjectInfo,
    /// "Don't show this in the future" was ticked.
    pub dont_show_again: bool,
}

impl Default for SaveProjectRequest {
    fn default() -> Self {
        Self {
            kind: SaveProjectKind::Save,
            file: PathBuf::new(),
            own_folder: true,
            copy_samples: false,
            created_files: 2,
            info: ProjectInfo::default(),
            dont_show_again: false,
        }
    }
}

/// What the Save button does once the fields are read.
#[derive(Clone, Debug, PartialEq)]
pub enum CommitDecision {
    /// Nothing to save (an empty legal name).
    Nothing,
    /// A file where the project folder goes, or a folder named like the project file: refuse and say which path.
    Refuse(PathBuf),
    /// Ask "The selected project file already exists. Do you want to replace it?".
    AskReplace,
    /// Ask "The selected project folder is not empty. Do you want to use this folder as your project folder?".
    AskFolderNotEmpty,
    /// Go ahead: write this file.
    Go(PathBuf),
}

/// The window's fields and the path they give. The host sets the fields from its widgets and calls the methods.
#[derive(Clone, Debug)]
pub struct SaveProjectState {
    pub setup: SaveProjectSetup,
    pub folder: PathBuf,
    pub own_folder: bool,
    pub copy_samples: bool,
    /// The ComboBox's 0-based choice: 0 Move, 1 Copy, 2 Don't move or copy.
    pub created_files: i32,
    pub name: String,
    pub auto_name: String,
    pub info: ProjectInfo,
    pub dont_show_again: bool,
}

impl SaveProjectState {
    /// The panel's constructor: the folder offered is the setup's when absolute, else the default.
    pub fn new(mut setup: SaveProjectSetup) -> Self {
        if setup.default_folder == PathBuf::new() {
            setup.default_folder = default_projects_folder();
        }
        let folder = if setup.folder != PathBuf::new() && setup.folder.is_absolute() {
            setup.folder.clone()
        } else {
            setup.default_folder.clone()
        };
        Self {
            own_folder: setup.own_folder,
            copy_samples: setup.copy_samples,
            created_files: setup.created_files,
            info: setup.info.clone(),
            folder,
            name: String::new(),
            auto_name: String::new(),
            dont_show_again: false,
            setup,
        }
    }

    fn typed_name(&self) -> &str {
        self.name.trim()
    }

    pub fn legal_name(&self) -> String {
        let n = self.typed_name();
        legal_project_name(if n.is_empty() { &self.auto_name } else { n })
    }

    pub fn project_folder(&self) -> PathBuf {
        if self.own_folder { self.folder.join(self.legal_name()) } else { self.folder.clone() }
    }

    pub fn target_file(&self) -> PathBuf {
        self.project_folder().join(format!("{}{}", self.legal_name(), PROJECT_EXTENSION))
    }

    /// The name follows the location (and the folder switch) until the user types one of their own.
    pub fn refresh_auto_name(&mut self) {
        let typed = self.typed_name().to_owned();
        if !typed.is_empty() && typed != self.auto_name {
            return;
        }
        self.auto_name = free_project_name(
            &self.folder.to_string_lossy(),
            &self.setup.name,
            self.own_folder,
            PROJECT_EXTENSION,
        );
        self.name = self.auto_name.clone();
    }

    /// Recomputes the name and returns what the Location line shows (the folder, with a trailing separator).
    pub fn update_path(&mut self) -> String {
        self.refresh_auto_name();
        let mut location = self.project_folder().to_string_lossy().into_owned();
        if !location.ends_with(std::path::MAIN_SEPARATOR) {
            location.push(std::path::MAIN_SEPARATOR);
        }
        location
    }

    /// "Copy used samples" and the created-files choice are greyed without a project folder; Save needs a name.
    pub fn copy_samples_enabled(&self) -> bool {
        self.own_folder
    }

    pub fn created_files_enabled(&self) -> bool {
        self.own_folder
    }

    pub fn save_enabled(&self) -> bool {
        !self.legal_name().is_empty()
    }

    /// The commit decision: refuse a clash that is not a file, ask FL's two questions, else go.
    pub fn commit_decision(&self) -> CommitDecision {
        if self.legal_name().is_empty() {
            return CommitDecision::Nothing;
        }
        let file = self.target_file();
        let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
        if dir.is_file() || file.is_dir() {
            return CommitDecision::Refuse(if dir.is_file() { dir } else { file });
        }
        if file.is_file() {
            CommitDecision::AskReplace
        } else if self.own_folder && dir.is_dir() && std::fs::read_dir(&dir).map(|mut d| d.next().is_some()).unwrap_or(false) {
            CommitDecision::AskFolderNotEmpty
        } else {
            CommitDecision::Go(file)
        }
    }

    /// The request for the chosen kind (Save or Skip), with the fields as they were left.
    pub fn request(&self, kind: SaveProjectKind, file: PathBuf) -> SaveProjectRequest {
        SaveProjectRequest {
            kind,
            file,
            own_folder: self.own_folder,
            copy_samples: self.own_folder && self.copy_samples,
            created_files: if self.own_folder { self.created_files.clamp(0, 2) } else { 2 },
            info: ProjectInfo {
                title: self.info.title.trim().to_owned(),
                author: self.info.author.trim().to_owned(),
                url: self.info.url.trim().to_owned(),
                genre: self.info.genre.trim().to_owned(),
                ..self.info.clone()
            },
            dont_show_again: self.dont_show_again,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lynx-ui-o-save-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn state_in(folder: &Path) -> SaveProjectState {
        let mut setup = SaveProjectSetup { folder: folder.to_path_buf(), ..Default::default() };
        setup.default_folder = folder.to_path_buf();
        SaveProjectState::new(setup)
    }

    #[test]
    fn save_opens_the_window() {
        assert!(save_opens_window(true, true, false));
        assert!(!save_opens_window(true, false, true));
        assert!(!save_opens_window(false, true, false));
        assert!(save_opens_window(false, true, true));
    }

    #[test]
    fn name_follows_the_location_until_typed() {
        let dir = temp_dir("name");
        let mut s = state_in(&dir);
        let location = s.update_path();
        assert_eq!(s.name, "Project_1");
        assert!(location.ends_with(std::path::MAIN_SEPARATOR));
        assert!(location.contains("Project_1"));
        // a typed name stays
        s.name = "Mine".into();
        s.update_path();
        assert_eq!(s.name, "Mine");
        assert_eq!(s.legal_name(), "Mine");
        assert_eq!(s.target_file(), dir.join("Mine").join("Mine.lynx"));
        // the folder switch off: the file goes straight in the location
        s.own_folder = false;
        assert_eq!(s.target_file(), dir.join("Mine.lynx"));
        assert!(!s.copy_samples_enabled());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn commit_decisions() {
        let dir = temp_dir("commit");
        let mut s = state_in(&dir);
        s.update_path();
        assert_eq!(s.commit_decision(), CommitDecision::Go(dir.join("Project_1").join("Project_1.lynx")));
        // the project folder already has something in it: ask
        std::fs::create_dir_all(dir.join("Project_1")).unwrap();
        std::fs::write(dir.join("Project_1").join("x.txt"), b"x").unwrap();
        assert_eq!(s.commit_decision(), CommitDecision::AskFolderNotEmpty);
        // the project file already exists: ask to replace
        std::fs::write(dir.join("Project_1").join("Project_1.lynx"), b"x").unwrap();
        assert_eq!(s.commit_decision(), CommitDecision::AskReplace);
        // a file where the project folder goes: refuse
        s.name = "Clash".into();
        std::fs::write(dir.join("Clash"), b"x").unwrap();
        assert_eq!(s.commit_decision(), CommitDecision::Refuse(dir.join("Clash")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn request_carries_the_fields() {
        let dir = temp_dir("request");
        let mut s = state_in(&dir);
        s.update_path();
        s.own_folder = false;
        s.copy_samples = true;
        s.created_files = 1;
        s.info = ProjectInfo { title: " T ".into(), author: "A".into(), ..Default::default() };
        s.dont_show_again = true;
        let r = s.request(SaveProjectKind::Save, s.target_file());
        assert!(!r.own_folder && !r.copy_samples); // (both only with a project folder)
        assert_eq!(r.created_files, 2);
        assert_eq!(r.info.title, "T");
        assert!(r.dont_show_again);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
