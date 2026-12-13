//! Port of the non-drawing decisions of `src/ui/BrowserComponent.cpp`: the tabs, the saved view, the search box state,
//! the row list and its keys (step / find / open / load), the navigation history and the user folders. The file system,
//! the JUCE tree and painting stay the host.

use super::user_folders;
use super::view::{self, ContentFilter, View};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Main,
    Samples,
}

/// FL 2026's six tabs, in the left-to-right order `browserplaces::tabOrder`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    All,
    Project,
    Plugins,
    Presets,
    Sounds,
    Starred,
}

pub const TAB_ORDER: [Tab; 6] = [Tab::All, Tab::Project, Tab::Plugins, Tab::Presets, Tab::Sounds, Tab::Starred];
pub const TAB_COUNT: usize = 6;

impl Tab {
    pub fn index(self) -> i32 {
        TAB_ORDER.iter().position(|&t| t == self).unwrap() as i32
    }

    pub fn from_index(i: i32) -> Tab {
        TAB_ORDER[i.clamp(0, TAB_COUNT as i32 - 1) as usize]
    }
}

/// The Clip-launch layout's Live categories (no tabs there).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiveCategory {
    #[default]
    All,
    CurrentProject,
    Collection,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    /// The file a file row stands for (None for a folder).
    pub file: Option<String>,
    pub folder: bool,
    pub open: bool,
    /// The folder a row belongs to (for Left on a file / a closed folder).
    pub parent: Option<String>,
}

impl Row {
    pub fn is_folder(&self) -> bool {
        self.folder
    }

    pub fn exists_as_file(&self) -> bool {
        self.file.is_some()
    }
}

#[derive(Clone, Debug)]
pub struct Browser {
    pub role: Role,
    pub live_layout: bool,
    pub tab: Tab,
    pub live_category: LiveCategory,
    pub live_collection: i32,
    pub view: View,
    /// The search box's text and whether it has the keyboard.
    pub search_text: String,
    pub search_focused: bool,
    pub rows: Vec<Row>,
    pub selected: i32,
    pub preview_file: Option<String>,
    pub preview_volume: f32,
    pub user_folders: Vec<String>,
    /// The folders opened, in order (Backspace / Shift+Backspace walk them).
    pub locations: Vec<String>,
    pub history_at: i32,
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            role: Role::Main,
            live_layout: false,
            tab: Tab::All,
            live_category: LiveCategory::All,
            live_collection: 0,
            view: View::default(),
            search_text: String::new(),
            search_focused: false,
            rows: Vec::new(),
            selected: -1,
            preview_file: None,
            preview_volume: 1.0,
            user_folders: Vec::new(),
            locations: Vec::new(),
            history_at: -1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepOutcome {
    None,
    Preview,
    Load,
    PreviewAndLoad,
}

impl Browser {
    pub fn new(role: Role) -> Self {
        Self { role, ..Default::default() }
    }

    // --- tabs -----------------------------------------------------------------------------------------------------

    /// The tab the content acts as: in the Clip-launch layout (no tabs) PROJECT for Live's Current Project, else ALL.
    pub fn shown_tab(&self) -> Tab {
        if !self.live_layout {
            self.tab
        } else if self.live_category == LiveCategory::CurrentProject {
            Tab::Project
        } else {
            Tab::All
        }
    }

    /// Returns whether the shown tab changed.
    pub fn set_tab(&mut self, new_tab: i32) -> bool {
        let new_tab = Tab::from_index(new_tab);
        if self.live_layout {
            let (category, collection) = match new_tab {
                Tab::Project => (LiveCategory::CurrentProject, self.live_collection),
                Tab::Starred => (LiveCategory::Collection, 0),
                _ => (LiveCategory::All, self.live_collection),
            };
            let changed = category != self.live_category || collection != self.live_collection;
            self.live_category = category;
            self.live_collection = collection;
            return changed;
        }
        if new_tab == self.tab {
            return false;
        }
        self.tab = new_tab;
        true
    }

    // --- view -----------------------------------------------------------------------------------------------------

    pub fn content_filter(&self) -> ContentFilter {
        self.view.filter
    }

    /// Returns whether the filter changed (a change rebuilds the tree and reruns the search).
    pub fn set_content_filter(&mut self, filter: ContentFilter) -> bool {
        if filter == self.view.filter {
            return false;
        }
        self.view.filter = filter;
        true
    }

    /// Returns whether the root's shown state changed.
    pub fn set_root_shown(&mut self, id: &str, shown: bool) -> bool {
        if self.view.shows(id) == shown {
            return false;
        }
        self.view.set_shown(id, shown);
        true
    }

    pub fn show_all_roots(&mut self) {
        self.view.hidden.clear();
        self.view.excluded.clear();
    }

    // --- search box -----------------------------------------------------------------------------------------------

    pub fn focus_search(&mut self) {
        self.search_focused = true;
    }

    pub fn is_typing_in_search(&self) -> bool {
        self.search_focused
    }

    pub fn leave_search_box(&mut self) {
        if !self.search_focused {
            return;
        }
        self.search_focused = false;
    }

    pub fn search_is_active(&self) -> bool {
        !self.search_text.trim().is_empty()
    }

    pub fn nothing_found_text(&self, query: &str, clip_launch: bool) -> String {
        if clip_launch { "No Results".into() } else { format!("Nothing found for \"{query}\".") }
    }

    // --- rows and keys --------------------------------------------------------------------------------------------

    pub fn row_count(&self) -> i32 {
        self.rows.len() as i32
    }

    pub fn selected_row(&self) -> Option<&Row> {
        self.rows.get(self.selected.max(0) as usize).filter(|_| self.selected >= 0)
    }

    pub fn selected_is_folder(&self) -> bool {
        self.selected_row().map(|r| r.is_folder()).unwrap_or(false)
    }

    pub fn selected_file(&self) -> Option<&str> {
        self.selected_row().and_then(|r| r.file.as_deref())
    }

    pub fn select(&mut self, row: i32, keep_preview: bool) {
        if row < 0 || row >= self.row_count() {
            return;
        }
        self.selected = row;
        if !keep_preview {
            self.preview_file = None;
        }
        if let Some(file) = self.selected_file().map(str::to_owned) {
            self.preview_file = Some(file);
        }
    }

    /// Up / Down: walks every row (folders too), previewing each sample; with `load`, skips the folders and loads each
    /// file into the channel.
    pub fn step(&mut self, delta: i32, load: bool) -> StepOutcome {
        let count = self.row_count();
        if count == 0 || delta == 0 {
            return StepOutcome::None;
        }
        let mut row = self.selected;
        for _ in 0..count {
            row = if row < 0 { if delta > 0 { 0 } else { count - 1 } } else { row + delta };
            if row < 0 || row >= count {
                return StepOutcome::None;
            }
            self.select(row, false);
            if !load || !self.selected_is_folder() {
                break;
            }
        }
        let file = self.selected_file().is_some();
        match (file, load) {
            (true, true) => StepOutcome::PreviewAndLoad,
            (true, false) => StepOutcome::Preview,
            (false, true) => StepOutcome::Load,
            (false, false) => StepOutcome::None,
        }
    }

    /// F3 / Shift+F3: the next (-1: previous) row of the results, round to the first after the last.
    pub fn find_match(&mut self, delta: i32) -> Option<i32> {
        if !self.search_is_active() {
            return None;
        }
        let count = self.row_count();
        if count == 0 {
            return None;
        }
        let at = self.selected;
        let row = if at < 0 { if delta > 0 { 0 } else { count - 1 } } else { ((at + delta) % count + count) % count };
        self.select(row, false);
        Some(row)
    }

    /// Left / Right on a folder row toggles it; returns whether a folder changed.
    pub fn open_folder(&mut self, open: bool) -> bool {
        let Some(row) = self.rows.get_mut(self.selected.max(0) as usize).filter(|_| self.selected >= 0) else {
            return false;
        };
        if !row.folder || row.open == open {
            return false;
        }
        row.open = open;
        true
    }

    /// Left on a file or a closed folder: to its folder.
    pub fn go_to_parent(&mut self) -> bool {
        let Some(parent) = self.selected_row().and_then(|r| r.parent.clone()) else {
            return false;
        };
        if let Some(i) = self.rows.iter().position(|r| r.folder && r.name == parent) {
            self.select(i as i32, false);
            return true;
        }
        false
    }

    /// Enter: toggles the selected folder (when the tree is shown); loads the selected file otherwise.
    pub fn load_selected(&mut self, tree_shown: bool) -> bool {
        if tree_shown && self.selected_is_folder() {
            let open = !self.selected_row().map(|r| r.open).unwrap_or(false);
            self.open_folder(open);
            return true;
        }
        self.selected_file().is_some()
    }

    // --- navigation history ---------------------------------------------------------------------------------------

    /// Notes a folder opened (Backspace / Shift+Backspace walk it). A new place drops the forward part; at most 64.
    pub fn note_location(&mut self, folder: &str) {
        if folder.is_empty() {
            return;
        }
        if self.history_at >= 0 && (self.history_at as usize) < self.locations.len() && self.locations[self.history_at as usize] == folder {
            return;
        }
        self.locations.truncate((self.history_at + 1).max(0) as usize);
        self.locations.push(folder.to_string());
        if self.locations.len() > 64 {
            self.locations.remove(0);
        }
        self.history_at = self.locations.len() as i32 - 1;
    }

    pub fn walk_history(&mut self, delta: i32) -> Option<String> {
        let to = self.history_at + delta;
        if to < 0 || to as usize >= self.locations.len() {
            return None;
        }
        self.history_at = to;
        Some(self.locations[to as usize].clone())
    }

    // --- user folders ---------------------------------------------------------------------------------------------

    /// The folders among `paths` not listed yet join the list; returns how many were added.
    pub fn add_user_folders(&mut self, paths: &[String], ignore_case: bool) -> usize {
        let added = user_folders::add(&mut self.user_folders, paths, ignore_case);
        if !added.is_empty() {
            self.tab = Tab::All;
        }
        added.len()
    }

    /// Whether the Browser lists a file of this type under its content filter.
    pub fn lists_file(&self, file_name: &str) -> bool {
        view::listed(file_name, self.view.filter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::view::{PROJECT_ROOT_ID, PLUGINS_ROOT_ID};

    fn rows(names: &[(&str, bool)]) -> Vec<Row> {
        names
            .iter()
            .map(|(n, folder)| Row { name: (*n).into(), file: if *folder { None } else { Some(format!("/x/{n}")) }, folder: *folder, open: false, parent: None })
            .collect()
    }

    #[test]
    fn tabs_and_live_layout() {
        let mut b = Browser::default();
        assert_eq!(b.shown_tab(), Tab::All);
        assert!(b.set_tab(Tab::Starred.index()));
        assert_eq!(b.tab, Tab::Starred);
        assert!(!b.set_tab(Tab::Starred.index()));
        b.live_layout = true;
        b.set_tab(Tab::Project.index());
        assert_eq!((b.live_category, b.shown_tab()), (LiveCategory::CurrentProject, Tab::Project));
        b.set_tab(Tab::Starred.index());
        assert_eq!((b.live_category, b.live_collection), (LiveCategory::Collection, 0));
        assert_eq!(Tab::from_index(-1), Tab::All);
        assert_eq!(Tab::from_index(99), Tab::Starred);
        assert_eq!(TAB_ORDER[0], Tab::All);
    }

    #[test]
    fn view_changes_only_when_they_change() {
        let mut b = Browser::default();
        assert!(b.set_content_filter(ContentFilter::Audio));
        assert!(!b.set_content_filter(ContentFilter::Audio));
        assert!(b.set_root_shown(PROJECT_ROOT_ID, false));
        assert!(!b.set_root_shown(PROJECT_ROOT_ID, false));
        assert!(!b.view.shows(PROJECT_ROOT_ID) && b.view.shows(PLUGINS_ROOT_ID));
        b.show_all_roots();
        assert!(b.view.shows(PROJECT_ROOT_ID));
    }

    #[test]
    fn stepping_walks_rows_and_skips_folders_when_loading() {
        let mut b = Browser::default();
        b.rows = rows(&[("a", false), ("dir", true), ("b", false)]);
        assert_eq!(b.step(1, false), StepOutcome::Preview);
        assert_eq!(b.selected, 0);
        assert_eq!(b.step(1, false), StepOutcome::None); // a folder: no preview
        assert_eq!(b.selected, 1);
        assert_eq!(b.step(1, true), StepOutcome::PreviewAndLoad);
        assert_eq!(b.selected, 2);
        assert_eq!(b.step(-1, true), StepOutcome::PreviewAndLoad);
        assert_eq!(b.selected, 0); // the folder skipped
        b.selected = -1;
        assert_eq!(b.step(-1, false), StepOutcome::Preview);
        assert_eq!(b.selected, 2);
        b.rows.clear();
        assert_eq!(b.step(1, false), StepOutcome::None);
    }

    #[test]
    fn find_match_wraps() {
        let mut b = Browser::default();
        b.rows = rows(&[("a", false), ("b", false), ("c", false)]);
        assert_eq!(b.find_match(1), None); // no search
        b.search_text = "x".into();
        b.selected = 2;
        assert_eq!(b.find_match(1), Some(0));
        assert_eq!(b.find_match(-1), Some(2));
    }

    #[test]
    fn folders_open_and_parents_are_found() {
        let mut b = Browser::default();
        b.rows = rows(&[("dir", true), ("file", false)]);
        b.selected = 0;
        assert!(b.open_folder(true));
        assert!(b.rows[0].open);
        assert!(!b.open_folder(true));
        b.selected = 1;
        b.rows[1].parent = Some("dir".into());
        assert!(b.go_to_parent());
        assert_eq!(b.selected, 0);
        assert!(b.load_selected(true));
        assert!(!b.rows[0].open);
        b.selected = 1;
        assert!(b.load_selected(true));
    }

    #[test]
    fn history_keeps_at_most_64_and_drops_the_forward_part() {
        let mut b = Browser::default();
        for i in 0..70 {
            b.note_location(&format!("f{i}"));
        }
        assert_eq!(b.locations.len(), 64);
        assert_eq!(b.history_at, 63);
        assert_eq!(b.walk_history(-1), Some(b.locations[62].clone()));
        b.note_location("new");
        assert_eq!(b.locations.last().unwrap(), "new");
        assert_eq!(b.locations.len(), 64);
        assert_eq!(b.walk_history(1), None);
        b.note_location("new"); // the same place: not again
        assert_eq!(b.locations.last().unwrap(), "new");
    }

    #[test]
    fn user_folders_add_and_switch_to_all() {
        let mut b = Browser::default();
        b.tab = Tab::Project;
        assert_eq!(b.add_user_folders(&["/a".into(), "/a/".into(), "/b".into()], false), 2);
        assert_eq!(b.user_folders, vec!["/a", "/b"]);
        assert_eq!(b.tab, Tab::All);
        assert_eq!(b.add_user_folders(&["/a".into()], false), 0);
    }

    #[test]
    fn search_box_state() {
        let mut b = Browser::default();
        assert!(!b.is_typing_in_search());
        b.focus_search();
        assert!(b.is_typing_in_search());
        b.leave_search_box();
        assert!(!b.is_typing_in_search());
        b.search_text = "  ".into();
        assert!(!b.search_is_active());
        b.search_text = "kick".into();
        assert!(b.search_is_active());
        assert_eq!(b.nothing_found_text("kick", false), "Nothing found for \"kick\".");
        assert_eq!(b.nothing_found_text("kick", true), "No Results");
    }
}
