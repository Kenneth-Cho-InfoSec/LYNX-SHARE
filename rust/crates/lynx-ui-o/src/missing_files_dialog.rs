//! Non-drawing logic of `src/ui/MissingFilesDialog.cpp` / `.h`: what the "Missing files" window shows and enables
//! (its three pages, summary, status lines and buttons), the translated "Used by" names, the remembered search
//! folders the window searches on open, and the streaming search handover. The window, its widgets, painting, the
//! search thread and the folder/file choosers stay with the host. Texts are English template keys, translated by
//! the host's `tr` (the `load_trace::describe_with` pattern).

use crate::missing_files::{
    list_row_entry, relocate_by_name, relocate_from_search, remember_folder, MissingFile, MissingPlugin,
};
use std::sync::Mutex;

/// The panel's size (`setSize (760, 560)`) and list row height.
pub const PANEL_WIDTH: i32 = 760;
pub const PANEL_HEIGHT: i32 = 560;
pub const ROW_HEIGHT: i32 = 46;
/// The window's resize limits (620x420 to 1600x1200).
pub const MIN_WIDTH: i32 = 620;
pub const MIN_HEIGHT: i32 = 420;
pub const MAX_WIDTH: i32 = 1600;
pub const MAX_HEIGHT: i32 = 1200;

/// What the "Missing files" window shows for an opened project (`MissingFilesInfo` in the header).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MissingFilesInfo {
    /// Samples not found.
    pub files: Vec<MissingFile>,
    /// Plugins not installed here, with what replaced them.
    pub plugins: Vec<MissingPlugin>,
    /// Found elsewhere when opening: saved path -> used path.
    pub auto_relocated: Vec<(String, String)>,
    pub project_name: String,
    /// Only an FL project "will not sound as in FL Studio".
    pub from_fl_studio: bool,
    /// Also searched when the window opens (the project's folder), not remembered.
    pub search_folders: Vec<String>,
}

/// The window's three pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Samples,
    Plugins,
    Found,
}

/// The page for a snapshot index: 1 plugins, 2 found, anything else samples (`showPageForSnapshot`).
pub fn page_for_snapshot(page: i32) -> Page {
    match page {
        1 => Page::Plugins,
        2 => Page::Found,
        _ => Page::Samples,
    }
}

/// Sample content for the snapshots: a project with missing, located, skipped and relocated files and missing
/// plugins (`missingFilesSnapshotInfo`).
pub fn snapshot_info() -> MissingFilesInfo {
    let file = |path: &str, used_by: &[&str], found: &str, skipped: bool| MissingFile {
        path: path.to_owned(),
        used_by: used_by.iter().map(|u| u.to_string()).collect(),
        found: found.to_owned(),
        skipped,
    };
    MissingFilesInfo {
        project_name: "Night Drive".into(),
        from_fl_studio: true,
        files: vec![
            file(
                "C:\\Users\\Producer\\Samples\\Drums\\Kicks\\Kick Punchy 04.wav",
                &["Kick"],
                "D:\\Library\\Drums\\Kicks\\Kick Punchy 04.wav",
                false,
            ),
            file(
                "C:\\Users\\Producer\\Samples\\Drums\\Snares\\Snare Tight 12.wav",
                &["Snare", "Snare 2"],
                "",
                false,
            ),
            file(
                "C:\\Users\\Producer\\Samples\\Vocals\\Hook take 3.wav",
                &["Audio clip: Hook take 3"],
                "",
                false,
            ),
            file("C:\\Users\\Producer\\Samples\\FX\\Riser long.wav", &["Riser"], "", true),
            file(
                "E:\\Old drive\\Loops\\Pad texture 90bpm.wav",
                &["Pad", "Insert 4: Newtone"],
                "D:\\Library\\Loops\\Pad texture 90bpm.wav",
                false,
            ),
        ],
        plugins: vec![
            MissingPlugin {
                name: "Serum".into(),
                used_by: vec!["Lead".into(), "Pluck".into()],
                replacement: "Built-in synth (a preset chosen by the channel name)".into(),
                replacement_arg: String::new(),
            },
            MissingPlugin {
                name: "ValhallaRoom".into(),
                used_by: vec!["Insert 3".into()],
                replacement: "Nothing: the slot was left out of the mixer".into(),
                replacement_arg: String::new(),
            },
        ],
        auto_relocated: vec![
            (
                "C:\\Users\\Studio PC\\Documents\\Image-Line\\FL Studio\\Audio\\Sliced audio\\Break 2.wav".into(),
                "C:\\Users\\me\\Documents\\Image-Line\\FL Studio\\Audio\\Sliced audio\\Break 2.wav".into(),
            ),
            (
                "C:\\Projects\\Night Drive\\Samples\\Chord stab.wav".into(),
                "D:\\Music\\Night Drive\\Samples\\Chord stab.wav".into(),
            ),
        ],
        search_folders: Vec::new(),
    }
}

/// Fills `{0}` (and `{1}` when given) in a translated template.
fn fill(pattern: &str, arg0: &str, arg1: Option<&str>) -> String {
    let out = match arg1 {
        Some(a1) => pattern.replace("{1}", a1),
        None => pattern.to_owned(),
    };
    out.replace("{0}", arg0)
}

/// "Used by" names come from `core/MissingFiles` in English ("Audio clip: Hook", "Insert 3: effect", "Master:
/// effect"); `tr` translates the words ("effect" also when it is the ": effect" suffix).
pub fn user_name_with(user: &str, tr: impl Fn(&str) -> String) -> String {
    let (u, suffix) = match user.strip_suffix(": effect") {
        Some(rest) => (rest, format!(": {}", tr("effect"))),
        None => (user, String::new()),
    };
    let shown = if let Some(rest) = u.strip_prefix("Audio clip: ") {
        format!("{}: {}", tr("Audio clip"), rest)
    } else if u == "Master" {
        tr("Master")
    } else if let Some(rest) = u.strip_prefix("Insert ")
        && rest.chars().all(|c| c.is_ascii_digit())
    {
        fill(&tr("Insert {0}"), rest, None)
    } else {
        u.to_owned()
    };
    format!("{shown}{suffix}")
}

/// [`user_name_with`] without a translation.
pub fn user_name(user: &str) -> String {
    user_name_with(user, |t| t.to_owned())
}

/// Samples with no place and not skipped.
pub fn still_missing(files: &[MissingFile]) -> i32 {
    files.iter().filter(|m| m.found.is_empty() && !m.skipped).count() as i32
}

/// Samples with a place and not skipped.
pub fn found_count(files: &[MissingFile]) -> i32 {
    files.iter().filter(|m| !m.found.is_empty() && !m.skipped).count() as i32
}

/// Which files a search that is about to start may place: no place and not skipped when it began.
pub fn placed_by_search_initial(files: &[MissingFile]) -> Vec<bool> {
    files.iter().map(|m| m.found.is_empty() && !m.skipped).collect()
}

/// How many of the files the running search placed have a place now.
pub fn found_by_search(files: &[MissingFile], placed_by_search: &[bool]) -> i32 {
    files
        .iter()
        .zip(placed_by_search.iter())
        .filter(|(m, placed)| **placed && !m.found.is_empty())
        .count() as i32
}

/// The Browser's user folders (`browser-folders.txt`): its lines, trimmed, empty ones dropped (not deduplicated).
pub fn browser_search_folders(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| line.trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect()
}

/// The folders searched without asking when the window opens: the project's own, then the remembered ones, then
/// the Browser's; duplicates dropped (first spelling kept) and folders that are not there removed.
pub fn remembered_search(
    project_folders: &[String],
    remembered: &[String],
    browser: &[String],
    is_dir: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for folder in project_folders.iter().chain(remembered.iter()).chain(browser.iter()) {
        if !all.iter().any(|f| f == folder) {
            all.push(folder.clone());
        }
    }
    all.into_iter().filter(|f| is_dir(f)).collect()
}

/// The search matches handed over from the search thread as they are found (`SearchJob`): `take` drains them.
#[derive(Default)]
pub struct SearchHits {
    fresh: Mutex<Vec<String>>,
}

impl SearchHits {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&self, path: &str) {
        self.fresh.lock().unwrap().push(path.to_owned());
    }

    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.fresh.lock().unwrap())
    }
}

/// What the panel's `refresh()` shows and enables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelControls {
    pub search_visible: bool,
    pub locate_visible: bool,
    pub skip_visible: bool,
    pub stop_visible: bool,
    pub remember_visible: bool,
    pub search_enabled: bool,
    pub locate_enabled: bool,
    pub skip_enabled: bool,
    pub apply_enabled: bool,
    pub multiple_selection_enabled: bool,
}

/// The panel's state, as data. The host owns the widgets and mirrors the selection and the searching flag here.
#[derive(Clone, Debug)]
pub struct PanelState {
    pub info: MissingFilesInfo,
    pub page: Page,
    /// A folder search is running on its thread.
    pub searching: bool,
    /// The list-box selection (row indices of the samples page).
    pub selected: Vec<usize>,
    /// The remembered search folders, most recent first (loaded by the host when `persistent`).
    pub search_folders: Vec<String>,
    /// Snapshot panels are not persistent: nothing is loaded or saved.
    pub persistent: bool,
    /// "Remember the folders I search" (on by default).
    pub remember_on: bool,
    /// Every match the running search found so far.
    pub candidates: Vec<String>,
    /// Which files the running search may place.
    pub placed_by_search: Vec<bool>,
}

impl PanelState {
    /// The panel's constructor: the samples page when there are missing samples, else plugins, else found.
    pub fn new(info: MissingFilesInfo, persistent: bool, search_folders: Vec<String>) -> Self {
        let page = if !info.files.is_empty() {
            Page::Samples
        } else if !info.plugins.is_empty() {
            Page::Plugins
        } else {
            Page::Found
        };
        Self {
            info,
            page,
            searching: false,
            selected: Vec::new(),
            search_folders,
            persistent,
            remember_on: true,
            candidates: Vec::new(),
            placed_by_search: Vec::new(),
        }
    }

    pub fn still_missing(&self) -> i32 {
        still_missing(&self.info.files)
    }

    pub fn found_count(&self) -> i32 {
        found_count(&self.info.files)
    }

    pub fn found_by_search(&self) -> i32 {
        found_by_search(&self.info.files, &self.placed_by_search)
    }

    /// The rows the current page lists.
    pub fn num_rows(&self) -> i32 {
        match self.page {
            Page::Samples => self.info.files.len() as i32,
            Page::Plugins => self.info.plugins.len() as i32,
            Page::Found => self.info.auto_relocated.len() as i32,
        }
    }

    /// The sample row `row` shows; rows past the end show nothing (issue #165).
    pub fn file_at(&self, row: i32) -> Option<&MissingFile> {
        if self.page != Page::Samples {
            return None;
        }
        list_row_entry(&self.info.files, row)
    }

    pub fn plugin_at(&self, row: i32) -> Option<&MissingPlugin> {
        if self.page != Page::Plugins {
            return None;
        }
        list_row_entry(&self.info.plugins, row)
    }

    pub fn relocated_at(&self, row: i32) -> Option<&(String, String)> {
        if self.page != Page::Found {
            return None;
        }
        list_row_entry(&self.info.auto_relocated, row)
    }

    /// Switching page clears the selection; only the samples page allows multiple selection.
    pub fn show_page(&mut self, page: Page) {
        self.page = page;
        self.selected.clear();
    }

    /// `showPageForSnapshot`: the page by index, and row `row` selected when it exists.
    pub fn show_page_for_snapshot(&mut self, page: i32, row: i32) {
        self.show_page(page_for_snapshot(page));
        if row >= 0 && row < self.num_rows() {
            self.selected = vec![row as usize];
        }
    }

    /// The summary lines under the title (the caller joins them with "\n"); when nothing is missing, one line
    /// says so. Always at least one line.
    pub fn summary_lines_with(&self, tr: impl Fn(&str) -> String) -> Vec<String> {
        let mut lines = Vec::new();
        if !self.info.files.is_empty() {
            let project = if self.info.project_name.is_empty() {
                tr("this project")
            } else {
                self.info.project_name.clone()
            };
            lines.push(fill(
                &tr("{0} sample(s) used by {1} could not be found on this PC."),
                &self.info.files.len().to_string(),
                Some(&project),
            ));
        }
        if !self.info.plugins.is_empty() {
            let key = if self.info.from_fl_studio {
                "{0} plugin(s) will not sound as in FL Studio (not installed, not loaded, or without their settings): see what LYNX SHARE did with each."
            } else {
                "{0} plugin(s) will not sound as they did when the project was saved (not installed, not loaded, or without their settings): see what LYNX SHARE did with each."
            };
            lines.push(fill(&tr(key), &self.info.plugins.len().to_string(), None));
        }
        if !self.info.auto_relocated.is_empty() {
            lines.push(fill(
                &tr("{0} file(s) were found automatically in another folder."),
                &self.info.auto_relocated.len().to_string(),
                None,
            ));
        }
        if lines.is_empty() {
            lines.push(tr("Nothing is missing: every sample and plugin this project uses was found."));
        }
        lines
    }

    pub fn summary_lines(&self) -> Vec<String> {
        self.summary_lines_with(|t| t.to_owned())
    }

    /// The header band's height: 28 px plus 18 px per summary line, at least one line.
    pub fn header_height(&self) -> i32 {
        28 + 18 * (self.summary_lines().len() as i32).max(1)
    }

    /// The three tab labels with their counts.
    pub fn tab_texts_with(&self, tr: impl Fn(&str) -> String) -> [String; 3] {
        [
            fill(&tr("Samples ({0})"), &self.info.files.len().to_string(), None),
            fill(&tr("Plugins ({0})"), &self.info.plugins.len().to_string(), None),
            fill(
                &tr("Found automatically ({0})"),
                &self.info.auto_relocated.len().to_string(),
                None,
            ),
        ]
    }

    pub fn tab_texts(&self) -> [String; 3] {
        self.tab_texts_with(|t| t.to_owned())
    }

    /// The status line `refresh()` sets when no search is running (while one runs, the timer sets it instead).
    pub fn refresh_status_with(&self, tr: impl Fn(&str) -> String) -> String {
        match self.page {
            Page::Samples => {
                if self.searching || self.info.files.is_empty() {
                    String::new()
                } else if self.still_missing() == 0 {
                    tr("Every sample has a place. Apply to use them.")
                } else {
                    fill(
                        &tr("{0} still missing, {1} found"),
                        &self.still_missing().to_string(),
                        Some(&self.found_count().to_string()),
                    )
                }
            }
            Page::Plugins => {
                if self.info.plugins.is_empty() {
                    String::new()
                } else {
                    tr("Install them, scan for plugins (Options menu), then open the project again.")
                }
            }
            Page::Found => {
                if self.info.auto_relocated.is_empty() {
                    String::new()
                } else {
                    tr("Already in use: nothing to do. Save the project to keep the new places.")
                }
            }
        }
    }

    pub fn refresh_status(&self) -> String {
        self.refresh_status_with(|t| t.to_owned())
    }

    /// The status line while a search runs: the folder (or "your search folders"), the entries looked at, and
    /// once something is placed, what is found and what is still missing.
    pub fn searching_status_with(
        &self,
        tr: impl Fn(&str) -> String,
        searched_folders: &[String],
        scanned: i32,
    ) -> String {
        let where_ = if searched_folders.len() == 1 {
            searched_folders[0].clone()
        } else {
            tr("your search folders")
        };
        let mut text = fill(
            &tr("Searching {0}... {1} files looked at"),
            &where_,
            Some(&scanned.to_string()),
        );
        let found = self.found_by_search();
        if found > 0 {
            text.push_str("  ");
            text.push_str(&fill(
                &tr("{0} found, {1} still missing"),
                &found.to_string(),
                Some(&self.still_missing().to_string()),
            ));
        }
        text
    }

    pub fn searching_status(&self, searched_folders: &[String], scanned: i32) -> String {
        self.searching_status_with(|t| t.to_owned(), searched_folders, scanned)
    }

    /// The status line when a search ends: stopped, then what it found and what is still missing. Ends the
    /// search in the state and returns how many the search placed.
    pub fn finish_search(&mut self) -> i32 {
        self.searching = false;
        self.found_by_search()
    }

    pub fn search_finished_status_with(&self, tr: impl Fn(&str) -> String, cancelled: bool) -> String {
        let prefix = if cancelled { format!("{} ", tr("Search stopped.")) } else { String::new() };
        format!(
            "{prefix}{}",
            fill(
                &tr("{0} found, {1} still missing"),
                &self.found_by_search().to_string(),
                Some(&self.still_missing().to_string()),
            )
        )
    }

    pub fn search_finished_status(&self, cancelled: bool) -> String {
        self.search_finished_status_with(|t| t.to_owned(), cancelled)
    }

    /// What `refresh()` shows and enables.
    pub fn controls(&self) -> PanelControls {
        let samples = self.page == Page::Samples;
        PanelControls {
            search_visible: samples,
            locate_visible: samples,
            skip_visible: samples,
            stop_visible: self.searching && samples,
            remember_visible: !self.info.files.is_empty(),
            search_enabled: !self.searching && self.still_missing() > 0,
            locate_enabled: !self.searching && !self.selected.is_empty(),
            skip_enabled: !self.selected.is_empty(),
            apply_enabled: self.found_count() > 0,
            multiple_selection_enabled: samples,
        }
    }

    pub fn apply_text_with(&self, tr: impl Fn(&str) -> String) -> String {
        let found = self.found_count();
        if found > 0 {
            fill(&tr("Apply ({0})"), &found.to_string(), None)
        } else {
            tr("Apply")
        }
    }

    pub fn apply_text(&self) -> String {
        self.apply_text_with(|t| t.to_owned())
    }

    pub fn close_text_with(&self, tr: impl Fn(&str) -> String) -> String {
        if self.found_count() > 0 {
            tr("Close without changes")
        } else {
            tr("Close")
        }
    }

    pub fn close_text(&self) -> String {
        self.close_text_with(|t| t.to_owned())
    }

    /// Skip toggles the selected rows: when every one is already skipped they come back; otherwise all are
    /// skipped (and lose their place).
    pub fn toggle_skip_selected(&mut self) {
        let rows = self.selected.clone();
        let all_skipped = rows.iter().all(|&r| self.info.files.get(r).is_some_and(|m| m.skipped));
        for r in rows {
            if let Some(m) = self.info.files.get_mut(r) {
                m.skipped = !all_skipped;
                if m.skipped {
                    m.found.clear();
                }
            }
        }
    }

    /// A file picked by hand for row `row`: used for that row, and its folder is looked at for the others.
    /// Returns how many more were found in the same folder (0 for a row past the end).
    pub fn located(&mut self, row: i32, file: &str, siblings: &[String]) -> i32 {
        let Some(m) = self.info.files.get_mut(row as usize).filter(|_| row >= 0) else {
            return 0;
        };
        m.found = file.to_owned();
        m.skipped = false;
        relocate_by_name(&mut self.info.files, siblings)
    }

    /// Whether picking or locating a folder is remembered (persistent panel, toggle on).
    pub fn should_remember(&self) -> bool {
        self.persistent && self.remember_on
    }

    /// Puts `folder` first among the remembered search folders (at most 20 kept); the host saves the list.
    /// Returns whether it was remembered.
    pub fn remember(&mut self, folder: &str) -> bool {
        if !self.should_remember() {
            return false;
        }
        remember_folder(&mut self.search_folders, folder, 20);
        true
    }

    /// The folders searched without asking, and whether the search should start (some folder, samples still
    /// missing).
    pub fn remembered_search(&self, browser: &[String], is_dir: impl Fn(&str) -> bool) -> Vec<String> {
        remembered_search(&self.info.search_folders, &self.search_folders, browser, is_dir)
    }

    pub fn should_search_remembered(&self, folders: &[String]) -> bool {
        !folders.is_empty() && self.still_missing() > 0
    }

    /// Starts a search: remembers which files it may place and drops the matches found so far.
    pub fn start_search(&mut self) {
        self.searching = true;
        self.placed_by_search = placed_by_search_initial(&self.info.files);
        self.candidates.clear();
    }

    /// What the search found since the last look: the files it placed are picked again from every match so
    /// far. False when nothing is new.
    pub fn take_matches(&mut self, fresh: Vec<String>) -> bool {
        if fresh.is_empty() {
            return false;
        }
        self.candidates.extend(fresh);
        relocate_from_search(&mut self.info.files, &self.placed_by_search, &self.candidates.clone());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::missing_files::{add_missing_file, relocate_by_name};

    fn state(info: MissingFilesInfo) -> PanelState {
        PanelState::new(info, false, Vec::new())
    }

    // src/ui/MissingFilesDialog.cpp (userName): the words translate, the numbers stay
    #[test]
    fn user_names_translate_their_words() {
        let tr = |s: &str| match s {
            "effect" => "effet".to_owned(),
            "Audio clip" => "Clip audio".to_owned(),
            "Master" => "Principal".to_owned(),
            "Insert {0}" => "Ins{0}".to_owned(),
            other => other.to_owned(),
        };
        assert_eq!(user_name_with("Insert 3: effect", &tr), "Ins3: effet");
        assert_eq!(user_name_with("Insert 4: Newtone", &tr), "Insert 4: Newtone"); // ("4: Newtone" is not all digits)
        assert_eq!(user_name_with("Audio clip: Hook take 3", &tr), "Clip audio: Hook take 3");
        assert_eq!(user_name_with("Audio clip: Hook: effect", &tr), "Clip audio: Hook: effet");
        assert_eq!(user_name_with("Master", &tr), "Principal");
        assert_eq!(user_name_with("Master: effect", &tr), "Principal: effet");
        assert_eq!(user_name_with("Kick", &tr), "Kick");
        assert_eq!(user_name_with("Insert 4a", &tr), "Insert 4a");
        assert_eq!(user_name_with("Insert ", &tr), "Ins"); // (no digits: still the Insert form)
        assert_eq!(user_name("Insert 4: Newtone"), "Insert 4: Newtone");
        assert_eq!(user_name("Insert 3: effect"), "Insert 3: effect");
    }

    // src/ui/MissingFilesDialog.cpp (missingFilesSnapshotInfo, refresh): pages, counts, lines and controls
    #[test]
    fn snapshot_panel_counts_lines_and_controls() {
        let mut p = state(snapshot_info());
        assert_eq!(p.page, Page::Samples);
        assert_eq!(p.still_missing(), 2);
        assert_eq!(p.found_count(), 2);
        assert_eq!(p.num_rows(), 5);
        assert_eq!(p.tab_texts(), ["Samples (5)", "Plugins (2)", "Found automatically (2)"]);
        let lines = p.summary_lines();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "5 sample(s) used by Night Drive could not be found on this PC.");
        assert_eq!(
            lines[1],
            "2 plugin(s) will not sound as in FL Studio (not installed, not loaded, or without their settings): see what LYNX SHARE did with each."
        );
        assert_eq!(lines[2], "2 file(s) were found automatically in another folder.");
        assert_eq!(p.header_height(), 28 + 18 * 3);
        assert_eq!(p.refresh_status(), "2 still missing, 2 found");
        assert_eq!(p.apply_text(), "Apply (2)");
        assert_eq!(p.close_text(), "Close without changes");
        let c = p.controls();
        assert!(c.search_visible && c.remember_visible && c.apply_enabled && c.multiple_selection_enabled);
        assert!(c.search_enabled && !c.locate_enabled && !c.skip_enabled && !c.stop_visible);

        p.show_page(Page::Plugins);
        assert_eq!(p.num_rows(), 2);
        assert_eq!(p.refresh_status(), "Install them, scan for plugins (Options menu), then open the project again.");
        assert!(!p.controls().search_visible && !p.controls().multiple_selection_enabled);
        p.show_page(Page::Found);
        assert_eq!(p.num_rows(), 2);
        assert_eq!(p.refresh_status(), "Already in use: nothing to do. Save the project to keep the new places.");

        // nothing missing: one summary line, the samples page says every sample has a place
        let mut empty = state(MissingFilesInfo::default());
        assert_eq!(empty.page, Page::Found);
        assert_eq!(empty.summary_lines(), vec!["Nothing is missing: every sample and plugin this project uses was found."]);
        assert_eq!(empty.header_height(), 28 + 18);
        assert_eq!(empty.apply_text(), "Apply");
        assert_eq!(empty.close_text(), "Close");
        empty.show_page(Page::Samples);
        assert_eq!(empty.refresh_status(), "");
        let mut info = snapshot_info();
        info.files.iter_mut().for_each(|m| m.skipped = true);
        let done = state(info);
        assert_eq!(done.refresh_status(), "Every sample has a place. Apply to use them.");
    }

    #[test]
    fn initial_page_and_snapshot_pages() {
        assert_eq!(page_for_snapshot(0), Page::Samples);
        assert_eq!(page_for_snapshot(1), Page::Plugins);
        assert_eq!(page_for_snapshot(2), Page::Found);
        assert_eq!(page_for_snapshot(99), Page::Samples);
        assert_eq!(page_for_snapshot(-1), Page::Samples);
        let mut only_plugins = MissingFilesInfo::default();
        only_plugins.plugins.push(MissingPlugin::default());
        assert_eq!(state(only_plugins).page, Page::Plugins);

        let mut p = state(snapshot_info());
        p.show_page_for_snapshot(1, 1);
        assert_eq!(p.page, Page::Plugins);
        assert_eq!(p.selected, vec![1]);
        p.show_page_for_snapshot(2, 99); // past the end: nothing selected
        assert_eq!(p.page, Page::Found);
        assert!(p.selected.is_empty());
    }

    // issue #165 (missingFilesSelfTest): rows past the end of each page show nothing, the rows that exist show
    #[test]
    fn rows_past_the_end_show_nothing() {
        let mut info = snapshot_info();
        info.files.truncate(1);
        info.plugins.truncate(1);
        info.auto_relocated.truncate(1);
        let mut p = state(info);
        for page in [Page::Samples, Page::Plugins, Page::Found] {
            p.show_page_for_snapshot(page as i32, -1);
            assert_eq!(p.num_rows(), 1);
            assert!(p.file_at(0).is_some() || p.plugin_at(0).is_some() || p.relocated_at(0).is_some());
            for row in [-1, 1, 2, 7] {
                assert!(p.file_at(row).is_none() && p.plugin_at(row).is_none() && p.relocated_at(row).is_none());
            }
        }
        assert!(list_row_entry(&[1, 2], 0).is_some());
        assert!(list_row_entry(&[1, 2], 2).is_none());
        assert!(list_row_entry(&[1, 2], -1).is_none());
    }

    // src/ui/MissingFilesDialog.cpp (toggleSkipSelected, located)
    #[test]
    fn skip_toggles_and_located_places_siblings() {
        let mut p = state(snapshot_info());
        p.selected = vec![1, 2];
        p.toggle_skip_selected();
        assert!(p.info.files[1].skipped && p.info.files[2].skipped);
        assert_eq!(p.still_missing(), 0);
        p.toggle_skip_selected();
        assert!(!p.info.files[1].skipped && !p.info.files[2].skipped);
        // mixed: all become skipped, and a placed file loses its place
        p.selected = vec![0, 3];
        p.toggle_skip_selected();
        assert!(p.info.files[0].skipped && p.info.files[0].found.is_empty());
        assert!(p.info.files[3].skipped);

        // located: the picked file lands, and its folder places the others
        let mut info = MissingFilesInfo::default();
        add_missing_file(&mut info.files, "C:\\Old\\Drums\\Snare.wav", "Snare");
        add_missing_file(&mut info.files, "C:\\Old\\Drums\\Kick.wav", "Kick");
        let mut p = state(info);
        let siblings = vec!["D:\\Lib\\Drums\\Snare.wav".to_owned(), "D:\\Lib\\Drums\\Kick.wav".to_owned()];
        assert_eq!(p.located(-1, "D:\\Lib\\Drums\\Snare.wav", &siblings), 0);
        assert_eq!(p.located(9, "D:\\Lib\\Drums\\Snare.wav", &siblings), 0);
        assert_eq!(p.located(0, "D:\\Lib\\Drums\\Snare.wav", &siblings), 1); // (one more: the picked row itself is not counted)
        assert_eq!(p.info.files[0].found, "D:\\Lib\\Drums\\Snare.wav");
        assert_eq!(p.info.files[1].found, "D:\\Lib\\Drums\\Kick.wav");
        assert_eq!(p.found_count(), 2);
    }

    // src/ui/MissingFilesDialog.cpp (timerCallback, searchFinished, startSearch): the search status lines
    #[test]
    fn search_status_lines() {
        let mut info = MissingFilesInfo::default();
        add_missing_file(&mut info.files, "C:\\Old\\Genesis\\GenesiSF.sf2", "Soundfont player");
        add_missing_file(&mut info.files, "C:\\Old\\kick.wav", "Kick");
        let mut p = state(info);
        assert_eq!(p.searching_status(&["/d".into()], 12), "Searching /d... 12 files looked at");
        assert_eq!(
            p.searching_status(&["/d".into(), "/e".into()], 12),
            "Searching your search folders... 12 files looked at"
        );
        p.start_search();
        assert!(p.controls().stop_visible);
        assert_eq!(p.refresh_status(), ""); // (the timer line shows instead while searching)
        let hits = SearchHits::new();
        hits.add("/d/other/GenesiSF.sf2");
        assert!(!p.take_matches(Vec::new()));
        assert!(p.take_matches(hits.take()));
        assert_eq!(p.info.files[0].found, "/d/other/GenesiSF.sf2");
        assert_eq!(p.found_by_search(), 1);
        assert_eq!(p.searching_status(&["/d".into()], 30), "Searching /d... 30 files looked at  1 found, 1 still missing");
        assert_eq!(p.finish_search(), 1);
        assert!(!p.searching);
        assert_eq!(p.search_finished_status(false), "1 found, 1 still missing");
        assert_eq!(p.search_finished_status(true), "Search stopped. 1 found, 1 still missing");
    }

    // src/ui/MissingFilesDialog.cpp (browserSearchFolders, searchRememberedFolders, remember)
    #[test]
    fn search_folder_merging() {
        assert_eq!(browser_search_folders(" /a \r\n\n/b\t\n  \n/a\n"), vec!["/a", "/b", "/a"]); // (duplicates kept here)
        let merged = remembered_search(
            &["/proj".into()],
            &["/a".into(), "/proj".into(), "/gone".into(), "/b".into()],
            &["/b".into(), "/c".into()],
            |f| f != "/gone",
        );
        assert_eq!(merged, vec!["/proj", "/a", "/b", "/c"]);

        let mut info = snapshot_info();
        info.search_folders = vec!["/proj".into()];
        let mut p = PanelState::new(info, true, vec!["/a".into()]);
        assert!(p.should_remember());
        assert!(p.remember("/new"));
        assert_eq!(p.search_folders[0], "/new");
        p.remember_on = false;
        assert!(!p.remember("/other"));
        assert_eq!(p.search_folders[0], "/new");
        let folders = p.remembered_search(&["/c".into()], |_| true);
        assert_eq!(folders, vec!["/proj", "/new", "/a", "/c"]);
        assert!(p.should_search_remembered(&folders));
        assert!(!p.should_search_remembered(&[]));
    }

    #[test]
    fn relocated_rows_and_relocate_by_name_still_agree() {
        // (the sibling lookup `located` uses; pinned here against the core scoring)
        let mut files = vec![MissingFile { path: "C:\\Old\\Drums\\Kicks\\kick.wav".into(), ..Default::default() }];
        assert_eq!(relocate_by_name(&mut files, &["/new/other/kick.wav".into(), "/new/Kicks/kick.wav".into()]), 1);
        assert_eq!(files[0].found, "/new/Kicks/kick.wav");
    }
}
