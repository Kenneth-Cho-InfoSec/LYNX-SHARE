//! Port of the Browser's search scope from `src/ui/BrowserComponent.cpp`: `searchRoots` (which
//! folders a search covers), `showsRoot` / `activeFilter`, `FileTree::selectedRoot`, and the
//! merged-roots helpers `mergedInto` / `withMerged` (also `similarScope`). The tree, the view's
//! excluded set and the collection store stay data in the host; a folder's being a directory on
//! disk comes in as a predicate.

use lynx_ui_b::browser::view::{ContentFilter, RootKind, View, PLUGINS_ROOT_ID, PROJECT_ROOT_ID};

use crate::browser_collections::is_plugin_item;
use crate::browser_places::{category_filter, category_shows_root, tab_filter, tab_shows_root, Category, Tab};

/// One of the Browser's root folders and its kind (`allRoots` / `allRootKinds`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Root<'a> {
    pub path: &'a str,
    pub kind: RootKind,
}

/// A node on the walk from the selected row to the top (`selectedRoot`): its kind, depth and path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ancestor<'a> {
    pub fs_folder: bool,
    pub depth: i32,
    pub path: &'a str,
}

/// `FileTree::selectedRoot`: the top-level folder on disk holding the selection (none when the
/// selection is not under one).
pub fn selected_root<'a>(chain: &[Ancestor<'a>]) -> Option<&'a str> {
    chain
        .iter()
        .find(|n| n.fs_folder && n.depth == 0)
        .map(|n| n.path)
}

/// `BrowserComponent::showsRoot`: root `i` is one this Browser shows, and its kind is listed by
/// the Live entry (or the tab).
pub fn shows_root(
    i: i32,
    all_roots: &[Root<'_>],
    roots: &[&str],
    live_layout: bool,
    live_category: Category,
    live_path: &str,
    tab: Tab,
) -> bool {
    if !(0..all_roots.len() as i32).contains(&i) {
        return false; // hidden from this Browser / no such root
    }
    let root = &all_roots[i as usize];
    if !roots.contains(&root.path) {
        return false;
    }
    if live_layout {
        if live_category == Category::Folder {
            return root.path == live_path;
        }
        return category_shows_root(live_category, root.kind);
    }
    tab_shows_root(tab, root.kind)
}

/// `BrowserComponent::activeFilter`: the content filter the shown folders list with.
pub fn active_filter(
    live_layout: bool,
    live_category: Category,
    tab: Tab,
    view_filter: ContentFilter,
) -> ContentFilter {
    if live_layout {
        category_filter(live_category, view_filter)
    } else {
        tab_filter(tab, view_filter)
    }
}

/// `BrowserComponent::mergedInto`: the folders also shown under `root`, less the ones this view
/// leaves out (`view.excluded`).
pub fn merged_into<'a>(root: &str, root_also: &[(&str, &[&'a str])], excluded: &[&str]) -> Vec<&'a str> {
    match root_also.iter().find(|(path, _)| *path == root) {
        Some((_, folders)) => folders
            .iter()
            .copied()
            .filter(|f| !excluded.contains(f))
            .collect(),
        None => Vec::new(),
    }
}

/// `BrowserComponent::withMerged`: the folders plus each one's merged folders (no de-dup, and a
/// merged folder's own merged folders are not chased).
pub fn with_merged<'a>(
    folders: &[&'a str],
    root_also: &[(&str, &[&'a str])],
    excluded: &[&str],
) -> Vec<&'a str> {
    let mut out: Vec<&'a str> = folders.to_vec();
    for f in folders {
        out.extend(merged_into(f, root_also, excluded));
    }
    out
}

/// `BrowserComponent::similarScope`: every folder this Browser shows, wherever the sample is.
pub fn similar_scope<'a>(
    roots: &[&'a str],
    root_also: &[(&str, &[&'a str])],
    excluded: &[&str],
) -> Vec<&'a str> {
    with_merged(roots, root_also, excluded)
}

/// The state `searchRoots` reads.
#[derive(Clone, Copy)]
pub struct ScopeInput<'a> {
    /// `tree->selectedRoot()` and whether it is a directory on disk.
    pub selected_root: Option<(&'a str, bool)>,
    pub live_layout: bool,
    pub live_category: Category,
    pub live_path: &'a str,
    pub live_collection: i32,
    pub tab: Tab,
    pub all_roots: &'a [Root<'a>],
    /// This Browser's shown roots (`roots`).
    pub roots: &'a [&'a str],
    pub root_also: &'a [(&'a str, &'a [&'a str])],
    pub excluded: &'a [&'a str],
    /// The collections shown (`collectionStore().shown()`).
    pub shown_collections: &'a [i32],
    /// `collectionStore().itemsOf(c)`, by collection number.
    pub collection_items: &'a [(i32, &'a [&'a str])],
    pub user_templates_folder: &'a str,
    /// A path is a directory on disk (`juce::File::isDirectory`).
    pub is_directory: &'a dyn Fn(&str) -> bool,
}

fn items_of<'a>(input: &ScopeInput<'a>, collection: i32) -> &'a [&'a str] {
    input
        .collection_items
        .iter()
        .find(|(c, _)| *c == collection)
        .map(|(_, items)| *items)
        .unwrap_or(&[])
}

fn add_directory_items<'a>(input: &ScopeInput<'a>, collection: i32, out: &mut Vec<&'a str>) {
    for item in items_of(input, collection) {
        if !is_plugin_item(item) && (input.is_directory)(item) && !out.contains(item) {
            out.push(item);
        }
    }
}

/// `BrowserComponent::searchRoots`: the folders a search covers, in the C++ branch order.
pub fn search_roots<'a>(input: &ScopeInput<'a>) -> Vec<&'a str> {
    // the top-level folder holding the selection; nothing selected there: every folder
    if let Some((root, true)) = input.selected_root {
        return with_merged(&[root], input.root_also, input.excluded);
    }
    if input.live_layout && input.live_category == Category::Collection {
        let mut folders = Vec::new();
        add_directory_items(input, input.live_collection, &mut folders);
        return folders;
    }
    if input.live_layout || input.tab == Tab::Presets || input.tab == Tab::Sounds {
        let mut shown: Vec<&'a str> = Vec::new();
        for i in 0..input.all_roots.len() as i32 {
            if shows_root(
                i,
                input.all_roots,
                input.roots,
                input.live_layout,
                input.live_category,
                input.live_path,
                input.tab,
            ) {
                shown.push(input.all_roots[i as usize].path);
            }
        }
        if input.live_layout && input.live_category == Category::Templates {
            shown.push(input.user_templates_folder);
        }
        return with_merged(&shown, input.root_also, input.excluded);
    }
    if input.tab == Tab::Starred {
        let mut folders = Vec::new();
        for c in input.shown_collections {
            add_directory_items(input, *c, &mut folders);
        }
        return folders;
    }
    with_merged(input.roots, input.root_also, input.excluded)
}

/// `BrowserComponent::firstSampleFolder`: where a file dialog for samples should start — FL's
/// sample packs when FL Studio is installed, else the first folder the user added, else the
/// Music folder. May not exist (`None`).
pub fn first_sample_folder<'a>(all_roots: &[Root<'a>], is_directory: impl Fn(&str) -> bool) -> Option<&'a str> {
    for wanted in [RootKind::FlSamples, RootKind::User, RootKind::Music] {
        for root in all_roots {
            if root.kind == wanted && is_directory(root.path) {
                return Some(root.path);
            }
        }
    }
    None
}

/// `BrowserComponent::rootId`: the root's id (its path), empty if `folder` isn't a root.
pub fn root_id<'a>(folder: &str, all_roots: &[Root<'a>]) -> &'a str {
    all_roots.iter().find(|r| r.path == folder).map(|r| r.path).unwrap_or("")
}

/// One row of the "Show folders" window (`BrowserComponent::FolderEntry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderEntry {
    pub id: String,
    pub name: String,
    pub path: String,
    pub shown: bool,
    pub user: bool,
    /// Nothing in it is listed under the content filter.
    pub empty: bool,
}

/// `BrowserComponent::folderEntries`: the Current-project and Plugin-database rows first, then
/// one per root. `merged_groups[i]` is root `i` with its merged folders (`withMerged`), and
/// `filter_hides` is `filterHides` — a root is empty when every folder of its group is hidden
/// by the filter (`std::all_of`).
pub fn folder_entries(
    view: &View,
    all_roots: &[Root<'_>],
    root_names: &[String],
    merged_groups: &[Vec<&str>],
    filter_hides: impl Fn(&str) -> bool,
) -> Vec<FolderEntry> {
    let mut out = vec![
        FolderEntry {
            id: PROJECT_ROOT_ID.to_string(),
            name: "Current project".to_string(),
            path: "the project's patterns, channels, samples and history".to_string(),
            shown: view.shows(PROJECT_ROOT_ID),
            user: false,
            empty: false,
        },
        FolderEntry {
            id: PLUGINS_ROOT_ID.to_string(),
            name: "Plugin database".to_string(),
            path: "LYNX SHARE's, FL's and your installed plugins".to_string(),
            shown: view.shows(PLUGINS_ROOT_ID),
            user: false,
            empty: false,
        },
    ];
    for (i, root) in all_roots.iter().enumerate() {
        let fallback = [root.path];
        let group: &[&str] = merged_groups.get(i).map(|g| g.as_slice()).unwrap_or(&fallback);
        out.push(FolderEntry {
            id: root.path.to_string(),
            name: root_names.get(i).cloned().unwrap_or_default(),
            path: root.path.to_string(),
            shown: view.shows(root.path),
            user: root.kind == RootKind::User,
            empty: group.iter().all(|f| filter_hides(f)),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(fs_folder: bool, depth: i32, path: &str) -> Ancestor<'_> {
        Ancestor { fs_folder, depth, path }
    }

    #[test]
    fn selected_root_is_the_first_top_level_folder_on_the_chain() {
        assert_eq!(selected_root(&[]), None);
        // a file, then its folders: the depth-0 folder is the root
        let chain = [node(false, 3, "/lib/kick.wav"), node(true, 2, "/lib/sub"), node(true, 0, "/lib")];
        assert_eq!(selected_root(&chain), Some("/lib"));
        // a depth-0 node that is not a folder on disk does not count
        let virtual_top = [node(false, 1, "kick.wav"), node(false, 0, "Packs")];
        assert_eq!(selected_root(&virtual_top), None);
        // a folder below the top is not the root
        assert_eq!(selected_root(&[node(true, 1, "/lib/sub")]), None);
    }

    #[test]
    fn merged_folders_drop_the_excluded_and_are_not_chased() {
        let also: &[(&str, &[&str])] = &[("/lib", &["/lib/a", "/hidden", "/lib/b"]), ("/lib/a", &["/lib/a/x"])];
        assert_eq!(merged_into("/lib", also, &["/hidden"]), ["/lib/a", "/lib/b"]);
        assert_eq!(merged_into("/elsewhere", also, &[]), Vec::<&str>::new());
        // duplicates stay, and /lib/a's own merged folders /lib/a/x are not chased
        assert_eq!(
            with_merged(&["/lib", "/lib"], also, &["/hidden"]),
            ["/lib", "/lib", "/lib/a", "/lib/b", "/lib/a", "/lib/b"]
        );
        assert_eq!(similar_scope(&["/lib"], also, &[]), ["/lib", "/lib/a", "/hidden", "/lib/b"]);
    }

    const ROOTS: &[Root<'static>] = &[
        Root { path: "/packs", kind: RootKind::FlSamples },
        Root { path: "/presets", kind: RootKind::FlPresets },
        Root { path: "/music", kind: RootKind::Music },
        Root { path: "/hidden", kind: RootKind::User },
    ];
    const SHOWN: &[&str] = &["/packs", "/presets", "/music"];
    const ALSO: &[(&str, &[&str])] = &[("/packs", &["/packs/extra", "/packs/secret"])];

    fn input() -> ScopeInput<'static> {
        ScopeInput {
            selected_root: None,
            live_layout: false,
            live_category: Category::All,
            live_path: "",
            live_collection: -1,
            tab: Tab::All,
            all_roots: ROOTS,
            roots: SHOWN,
            root_also: ALSO,
            excluded: &["/packs/secret"],
            shown_collections: &[0, 4],
            collection_items: &[
                (0, &["/music", "plugin:vst3:ABCD", "/packs/kick.wav", "/music"]),
                (4, &["/music", "/downloads"]),
            ],
            user_templates_folder: "/templates",
            is_directory: &|p: &str| ["/packs", "/presets", "/music", "/downloads", "/templates"].contains(&p),
        }
    }

    #[test]
    fn shows_root_needs_the_root_shown_and_the_kind_listed() {
        let s = |i, live: bool, cat, path, tab| shows_root(i, ROOTS, SHOWN, live, cat, path, tab);
        assert!(!s(-1, false, Category::All, "", Tab::All));
        assert!(!s(4, false, Category::All, "", Tab::All));
        assert!(!s(3, false, Category::All, "", Tab::All)); // /hidden is not this Browser's
        assert!(s(0, false, Category::All, "", Tab::All));
        assert!(!s(0, false, Category::All, "", Tab::Presets)); // FlSamples is no preset place
        assert!(s(1, false, Category::All, "", Tab::Presets));
        assert!(s(2, true, Category::Samples, "", Tab::All)); // Music is a samples place
        assert!(!s(1, true, Category::Samples, "", Tab::All));
        // a folder place lists only its own folder
        assert!(s(2, true, Category::Folder, "/music", Tab::All));
        assert!(!s(0, true, Category::Folder, "/music", Tab::All));
    }

    #[test]
    fn active_filter_follows_the_tab_or_the_live_entry() {
        assert_eq!(active_filter(false, Category::All, Tab::Sounds, ContentFilter::All), ContentFilter::Audio);
        assert_eq!(active_filter(false, Category::All, Tab::Presets, ContentFilter::Samples), ContentFilter::Presets);
        assert_eq!(active_filter(false, Category::All, Tab::All, ContentFilter::Samples), ContentFilter::Samples);
        assert_eq!(active_filter(true, Category::Clips, Tab::All, ContentFilter::All), ContentFilter::Projects);
        assert_eq!(active_filter(true, Category::Packs, Tab::All, ContentFilter::Samples), ContentFilter::Samples);
    }

    #[test]
    fn search_roots_the_selected_folder_wins_and_merges() {
        let mut i = input();
        i.selected_root = Some(("/packs", true));
        i.live_layout = true;
        i.live_category = Category::Collection;
        i.live_collection = 4;
        assert_eq!(search_roots(&i), ["/packs", "/packs/extra"]);
        // a selected root that is not a directory falls through to the later branches
        i.selected_root = Some(("/packs", false));
        assert_eq!(search_roots(&i), ["/music", "/downloads"]);
    }

    #[test]
    fn search_roots_a_live_collection_lists_its_folder_items_only() {
        let mut i = input();
        i.live_layout = true;
        i.live_category = Category::Collection;
        i.live_collection = 0;
        // the plugin item and the file go, the repeated folder is added once, no merging
        assert_eq!(search_roots(&i), ["/music"]);
    }

    #[test]
    fn search_roots_the_shown_places_of_the_tab_or_entry() {
        // PRESETS tab: only the preset places this Browser shows, merged
        let mut i = input();
        i.tab = Tab::Presets;
        assert_eq!(search_roots(&i), ["/presets"]);
        // SOUNDS tab: the sample places
        i.tab = Tab::Sounds;
        assert_eq!(search_roots(&i), ["/packs", "/music", "/packs/extra"]);
        // Live's Samples entry: the same places, by the entry's rules
        let mut i = input();
        i.live_layout = true;
        i.live_category = Category::Samples;
        assert_eq!(search_roots(&i), ["/packs", "/music", "/packs/extra"]);
        // Live's Templates entry adds the user's templates folder
        i.live_category = Category::Templates;
        assert_eq!(search_roots(&i), ["/templates"]);
    }

    #[test]
    fn first_sample_folder_prefers_fl_packs_then_user_then_music() {
        let roots = [
            Root { path: "/music", kind: RootKind::Music },
            Root { path: "/mine", kind: RootKind::User },
            Root { path: "/fl", kind: RootKind::FlSamples },
        ];
        // only /mine and /music exist: the user's folder wins over Music
        assert_eq!(first_sample_folder(&roots, |p| p != "/fl"), Some("/mine"));
        assert_eq!(first_sample_folder(&roots, |_| true), Some("/fl"));
        assert_eq!(first_sample_folder(&roots, |p| p == "/music"), Some("/music"));
        assert_eq!(first_sample_folder(&roots, |_| false), None);
        assert_eq!(root_id("/mine", &roots), "/mine");
        assert_eq!(root_id("/elsewhere", &roots), "");
    }

    #[test]
    fn folder_entries_put_project_and_plugins_first_and_mark_empty_roots() {
        let mut view = View::default();
        view.set_shown(PROJECT_ROOT_ID, false);
        let roots = [
            Root { path: "/packs", kind: RootKind::FlSamples },
            Root { path: "/mine", kind: RootKind::User },
        ];
        let names = ["Packs".to_string(), "My sounds".to_string()];
        // /packs merges /packs/extra; both are hidden by the filter, so the root is empty
        let merged = [vec!["/packs", "/packs/extra"], vec!["/mine"]];
        let entries = folder_entries(&view, &roots, &names, &merged, |p| p.starts_with("/packs"));
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].id, PROJECT_ROOT_ID);
        assert!(!entries[0].shown && !entries[0].empty && !entries[0].user);
        assert_eq!(entries[1].id, PLUGINS_ROOT_ID);
        assert!(entries[1].shown);
        assert_eq!(entries[2].name, "Packs");
        assert!(entries[2].shown && entries[2].empty && !entries[2].user);
        assert_eq!(entries[3].id, entries[3].path);
        assert!(entries[3].user && !entries[3].empty);
    }

    #[test]
    fn search_roots_starred_lists_shown_collections_and_all_lists_everything() {
        let mut i = input();
        i.tab = Tab::Starred;
        assert_eq!(search_roots(&i), ["/music", "/downloads"]);
        // any other tab: this Browser's roots, merged
        i.tab = Tab::All;
        assert_eq!(search_roots(&i), ["/packs", "/presets", "/music", "/packs/extra"]);
    }
}
