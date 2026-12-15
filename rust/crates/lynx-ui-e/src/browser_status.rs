//! Port of the status / view-button text and the small header decisions of
//! `src/ui/BrowserComponent.{h,cpp}` that no other module here covers: `searchIndexStatus`,
//! `refreshViewButton`'s toggle text, `similarLabel`, `toggleStarredItem`, and the inline
//! `previewWanted` / `effectiveQuery`. The worker, the button and the tree stay in the host;
//! the checked-at time arrives already formatted (`juce::Time::formatted ("%H:%M")`).

use lynx_ui_b::browser::view::{ContentFilter, View, PLUGINS_ROOT_ID, PROJECT_ROOT_ID};

use crate::browser_collections::Store;

/// `BrowserComponent::searchIndexStatus`: the search row's status line under the menu
/// ("Search index: 12 files in 3 folders (checked at 14:03)").
pub fn search_index_status(
    loaded: bool,
    files: i64,
    folders: i64,
    busy: bool,
    listed: i32,
    checked_at_ms: i64,
    checked_at_hh_mm: &str,
) -> String {
    if !loaded {
        return "Search index: loading...".to_string();
    }
    let mut text = format!("Search index: {files} files in {folders} folders");
    if busy {
        text.push_str(&format!(" (updating: {listed} folders read)"));
    } else if checked_at_ms > 0 {
        text.push_str(&format!(" (checked at {checked_at_hh_mm})"));
    }
    text
}

/// `BrowserComponent::refreshViewButton`: whether the options button is lit and its tooltip
/// ("Browser options: what to list, which folders to show", with what differs from the default
/// in parentheses). A hidden id counts when it is the project / plugin-database root or a
/// root folder of this Browser.
pub fn view_button_state(view: &View, all_root_paths: &[&str]) -> (bool, String) {
    let filtered = view.filter != ContentFilter::All;
    let hidden = view
        .hidden
        .iter()
        .filter(|id| {
            id.as_str() == PROJECT_ROOT_ID || id.as_str() == PLUGINS_ROOT_ID || all_root_paths.contains(&id.as_str())
        })
        .count();
    let own_types = !view.types.is_empty() || !view.hidden_folder_names.is_empty();
    let mut text = "Browser options: what to list, which folders to show".to_string();
    if filtered {
        text.push_str(&format!("  ({})", view.filter.label()));
    }
    if hidden > 0 {
        if hidden == 1 {
            text.push_str("  (1 folder hidden)");
        } else {
            text.push_str(&format!("  ({hidden} folders hidden)"));
        }
    }
    if !view.types.is_empty() {
        text.push_str("  (some file types)");
    }
    if !view.hidden_folder_names.is_empty() {
        text.push_str("  (folders hidden by name)");
    }
    (filtered || hidden > 0 || own_types, text)
}

/// `BrowserComponent::similarLabel`: the search box's text while similar samples are listed —
/// "Similar to <name without extension>".
pub fn similar_label(file_path: &str) -> String {
    let name = match file_path.rfind(['/', '\\']) {
        Some(cut) => &file_path[cut + 1..],
        None => file_path,
    };
    let stem = match name.rfind('.') {
        Some(dot) => &name[..dot],
        None => name,
    };
    format!("Similar to {stem}")
}

/// `BrowserComponent::toggleStarredItem`: the hover star puts the row's item in or out of
/// Starred (collection 0). An empty item does nothing.
pub fn toggle_starred_item(store: &mut Store, item: &str) {
    if !item.is_empty() {
        let on = !store.has(item, 0);
        store.set(item, 0, on);
    }
}

/// `BrowserComponent::previewWanted` (header): a preview plays when it was asked for and
/// either the automatic preview is on or this one was forced (Live's Shift+Enter / →).
pub fn preview_wanted(asked: bool, auto_preview: bool, force_preview: bool) -> bool {
    asked && (auto_preview || force_preview)
}

/// `BrowserComponent::effectiveQuery` (header): the search box's trimmed text, or the Live
/// category's query when the box is empty.
pub fn effective_query(search_box_text: &str, category_query: &str) -> String {
    let q = search_box_text.trim();
    if q.is_empty() {
        category_query.to_string()
    } else {
        q.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    // BrowserComponent::searchIndexStatus
    #[test]
    fn browser_status_search_index_status_text() {
        assert_eq!(search_index_status(false, 9, 9, true, 9, 9, "14:03"), "Search index: loading...");
        assert_eq!(
            search_index_status(true, 12345, 678, false, 0, 0, ""),
            "Search index: 12345 files in 678 folders"
        );
        assert_eq!(
            search_index_status(true, 5, 2, true, 1, 123, "14:03"),
            "Search index: 5 files in 2 folders (updating: 1 folders read)"
        );
        assert_eq!(
            search_index_status(true, 5, 2, false, 0, 123, "14:03"),
            "Search index: 5 files in 2 folders (checked at 14:03)"
        );
    }

    // BrowserComponent::refreshViewButton
    #[test]
    fn browser_status_view_button_lights_for_filter_hidden_and_own_types() {
        let roots = ["/music", "/packs"];
        let (on, text) = view_button_state(&View::default(), &roots);
        assert!(!on);
        assert_eq!(text, "Browser options: what to list, which folders to show");

        let mut view = View::default();
        view.filter = ContentFilter::Audio;
        view.hidden = [PROJECT_ROOT_ID.to_string(), "/music".to_string(), "/not-a-root".to_string()]
            .into_iter()
            .collect::<BTreeSet<_>>();
        view.types = ["wav".to_string()].into_iter().collect();
        view.hidden_folder_names = vec!["__MACOSX".to_string()];
        let (on, text) = view_button_state(&view, &roots);
        assert!(on);
        // the non-root hidden id does not count; the project root and /music do
        assert_eq!(
            text,
            "Browser options: what to list, which folders to show  (Audio files only)  (2 folders hidden)  \
             (some file types)  (folders hidden by name)"
        );

        let mut view = View::default();
        view.hidden = [PLUGINS_ROOT_ID.to_string()].into_iter().collect();
        let (on, text) = view_button_state(&view, &roots);
        assert!(on);
        assert!(text.ends_with("(1 folder hidden)"));
    }

    // BrowserComponent::similarLabel / toggleStarredItem / previewWanted / effectiveQuery
    #[test]
    fn browser_status_similar_label_star_and_preview_rules() {
        assert_eq!(similar_label("/lib/sub/Dark Pad 90.wav"), "Similar to Dark Pad 90");
        assert_eq!(similar_label("archive.tar.gz"), "Similar to archive.tar");
        assert_eq!(similar_label("/lib/noext"), "Similar to noext");

        let mut store = Store::default();
        toggle_starred_item(&mut store, "");
        assert_eq!(store.mask(""), 0);
        toggle_starred_item(&mut store, "/a.wav");
        assert!(store.has("/a.wav", 0));
        toggle_starred_item(&mut store, "/a.wav");
        assert!(!store.has("/a.wav", 0));

        assert!(!preview_wanted(false, true, false));
        assert!(preview_wanted(true, true, false));
        assert!(!preview_wanted(true, false, false));
        assert!(preview_wanted(true, false, true));

        assert_eq!(effective_query("  kick  ", "drum"), "kick");
        assert_eq!(effective_query("   ", "drum"), "drum");
        assert_eq!(effective_query("", ""), "");
    }
}
