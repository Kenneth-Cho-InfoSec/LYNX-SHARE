//! Port of the Browser's options menu in `src/ui/BrowserComponent.cpp` (`buildViewMenu` / `addViewItems`) as data:
//! the sections, items, enabled / checked state and what each runs. The host shows it as a `juce::PopupMenu`.

use super::view::{self, ContentFilter, View};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    FindPrevious,
    FindNext,
    HistoryBack,
    HistoryForward,
    SendPreviousToChannel,
    SendNextToChannel,
    CollapseStructure,
    SetContentFilter(ContentFilter),
    FileTypes,
    HiddenFolderNames,
    ShowFolders,
    ToggleAutoPreview,
    ToggleAutoHide,
    ToggleFullSamplePreview,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub enabled: bool,
    pub checked: bool,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuSection {
    pub header: Option<String>,
    pub items: Vec<MenuItem>,
}

/// What the menu reads.
pub struct MenuState<'a> {
    pub view: &'a View,
    pub searching: bool,
    /// The total of every file type the groups offer.
    pub every_type: usize,
    pub auto_preview: bool,
    pub auto_hide: bool,
    pub auto_hide_available: bool,
    pub full_sample_preview: bool,
    pub full_sample_preview_available: bool,
    /// The shortcut text of an action id ("" = none).
    pub key: &'a dyn Fn(&str) -> String,
}

fn with_key(label: &str, key: &dyn Fn(&str) -> String, id: &str) -> String {
    let text = key(id);
    if text.is_empty() || text.starts_with('\t') {
        format!("{label}{text}")
    } else {
        format!("{label}\t{text}")
    }
}

fn item(label: String, enabled: bool, checked: bool, action: Action) -> MenuItem {
    MenuItem { label, enabled, checked, action }
}

/// The "Show: <filter>" submenu and the file types / hidden folders entries.
pub fn view_items(st: &MenuState) -> Vec<MenuItem> {
    let mut out = Vec::new();
    for f in ContentFilter::ALL {
        out.push(item(
            format!("Show: {}", f.label()),
            true,
            st.view.filter == f,
            Action::SetContentFilter(f),
        ));
    }
    out.push(item(
        if st.view.types.is_empty() {
            "File types...".into()
        } else {
            format!("File types... ({} of {})", st.view.types.len(), st.every_type)
        },
        true,
        false,
        Action::FileTypes,
    ));
    let names = view::join_folder_names(&st.view.hidden_folder_names);
    out.push(item(
        if names.is_empty() {
            "Hide folders named...".into()
        } else if names.len() > 30 {
            format!("Hide folders named... ({})...", &names[..28])
        } else {
            format!("Hide folders named... ({names})")
        },
        true,
        false,
        Action::HiddenFolderNames,
    ));
    out.push(item("Show folders...".into(), true, false, Action::ShowFolders));
    out
}

/// The menu, top to bottom.
pub fn build_view_menu(st: &MenuState) -> Vec<MenuSection> {
    let key = st.key;
    let mut out = Vec::new();
    out.push(MenuSection {
        header: Some("Search".into()),
        items: vec![
            item(with_key("Find previous", key, "browser.findPrevious"), st.searching, false, Action::FindPrevious),
            item(with_key("Find next", key, "browser.findNext"), st.searching, false, Action::FindNext),
        ],
    });
    out.push(MenuSection {
        header: Some("Navigation history".into()),
        items: vec![
            item(with_key("Previous", key, "browser.historyBack"), true, false, Action::HistoryBack),
            item(with_key("Next", key, "browser.historyForward"), true, false, Action::HistoryForward),
        ],
    });
    out.push(MenuSection {
        header: Some("Actions".into()),
        items: vec![
            item(with_key("Send previous to selected channel", key, "browser.swapPrevious"), true, false, Action::SendPreviousToChannel),
            item(with_key("Send next to selected channel", key, "browser.swapNext"), true, false, Action::SendNextToChannel),
        ],
    });
    out.push(MenuSection {
        header: Some("Structure".into()),
        items: vec![item(with_key("Collapse structure", key, "browser.collapseAll"), true, false, Action::CollapseStructure)],
    });
    out.push(MenuSection { header: Some("Content".into()), items: view_items(st) });
    let mut tail = vec![item("Preview files when they are selected".into(), true, st.auto_preview, Action::ToggleAutoPreview)];
    if st.auto_hide_available {
        tail.push(item("Auto-hide".into(), true, st.auto_hide, Action::ToggleAutoHide));
    }
    if st.full_sample_preview_available {
        tail.push(item("Full sample preview".into(), true, st.full_sample_preview, Action::ToggleFullSamplePreview));
    }
    out.push(MenuSection { header: None, items: tail });
    out
}

/// Backspace goes back, Shift+Backspace forward (also Live's Ctrl+[ / Ctrl+]).
pub fn history_delta(shift: bool) -> i32 {
    if shift { 1 } else { -1 }
}

/// The first item of a section / the whole menu with an action.
pub fn action_item<'a>(sections: &'a [MenuSection], action: &Action) -> Option<&'a MenuItem> {
    sections.iter().flat_map(|s| &s.items).find(|i| &i.action == action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn key(id: &str) -> String {
        match id {
            "browser.findNext" => "F3".into(),
            "browser.historyBack" => "Backspace".into(),
            _ => String::new(),
        }
    }

    fn state<'a>(view: &'a View, searching: bool) -> MenuState<'a> {
        MenuState {
            view,
            searching,
            every_type: 25,
            auto_preview: true,
            auto_hide: false,
            auto_hide_available: true,
            full_sample_preview: false,
            full_sample_preview_available: true,
            key: &key,
        }
    }

    #[test]
    fn the_menu_follows_the_search_and_the_view() {
        let mut view = View::default();
        let sections = build_view_menu(&state(&view, false));
        assert_eq!(sections[0].header.as_deref(), Some("Search"));
        assert!(!action_item(&sections, &Action::FindNext).unwrap().enabled);
        assert_eq!(action_item(&sections, &Action::FindNext).unwrap().label, "Find next\tF3");
        assert_eq!(action_item(&sections, &Action::HistoryBack).unwrap().label, "Previous\tBackspace");

        let sections = build_view_menu(&state(&view, true));
        assert!(action_item(&sections, &Action::FindNext).unwrap().enabled);

        view.filter = ContentFilter::Samples;
        view.types.insert("wav".into());
        view.hidden_folder_names = vec!["Backup".into(), "old*".into()];
        let sections = build_view_menu(&state(&view, false));
        assert!(action_item(&sections, &Action::SetContentFilter(ContentFilter::Samples)).unwrap().checked);
        assert_eq!(action_item(&sections, &Action::FileTypes).unwrap().label, "File types... (1 of 25)");
        assert_eq!(action_item(&sections, &Action::HiddenFolderNames).unwrap().label, "Hide folders named... (Backup, old*)");
        view.hidden_folder_names = vec!["a very long folder name indeed!".into()];
        let sections = build_view_menu(&state(&view, false));
        assert_eq!(action_item(&sections, &Action::HiddenFolderNames).unwrap().label, "Hide folders named... (a very long folder name inde)...");

        let types: BTreeSet<String> = BTreeSet::new();
        view.types = types;
        let sections = build_view_menu(&state(&view, false));
        assert_eq!(action_item(&sections, &Action::FileTypes).unwrap().label, "File types...");
        assert!(action_item(&sections, &Action::ToggleAutoPreview).unwrap().checked);
        assert!(!action_item(&sections, &Action::ToggleAutoHide).unwrap().checked);
    }

    #[test]
    fn unavailable_toggles_are_left_out_and_history_maps_backspace() {
        let view = View::default();
        let mut st = state(&view, false);
        st.auto_hide_available = false;
        st.full_sample_preview_available = false;
        let sections = build_view_menu(&st);
        assert!(action_item(&sections, &Action::ToggleAutoHide).is_none());
        assert!(action_item(&sections, &Action::ToggleFullSamplePreview).is_none());
        assert_eq!(history_delta(false), -1);
        assert_eq!(history_delta(true), 1);
    }
}
