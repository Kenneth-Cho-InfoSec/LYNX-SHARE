//! Port of the Browser's key, selection, focus and search-box decisions from
//! `src/ui/BrowserComponent.cpp`: stepping the list (Up / Down, Shift for loading), F3's search
//! match, type-to-jump, the location history, the selection key kept across rebuilds, the click
//! that leaves the search box, and the branch `runSearch` takes. The JUCE widgets, the engine and
//! the worker calls stay in the host.

use lynx_platform::type_ahead::{self, State};

// --- stepping the list (browser.previous / next, swapPrevious / next) -------------------------

/// A row as `step` sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StepRow {
    pub folder: bool,
    /// A row with a file to preview / load (the C++ asks `selectedFile().existsAsFile()`).
    pub has_file: bool,
}

/// What `step` did: the row left selected and whether the host previews / loads its file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StepOutcome {
    pub selected: i32,
    pub preview: bool,
    pub load: bool,
}

/// Up / Down (`delta` -1 / 1): the next row, previewing each file; with `load` (Shift) the folders
/// are skipped. A move off the list keeps the row where it was.
pub fn step(rows: &[StepRow], selected: i32, delta: i32, load: bool, on_load_into_channel: bool) -> StepOutcome {
    let count = rows.len() as i32;
    if count == 0 {
        return StepOutcome { selected, ..Default::default() };
    }
    let mut row = selected;
    let mut last = selected;
    for _ in 0..count {
        row = if row < 0 {
            if delta > 0 {
                0
            } else {
                count - 1
            }
        } else {
            row + delta
        };
        if row < 0 || row >= count {
            break;
        }
        last = row;
        if !load || !rows[row as usize].folder {
            break;
        }
    }
    let has_file = rows.get(last as usize).is_some_and(|r| r.has_file);
    StepOutcome {
        selected: last,
        preview: has_file,
        load: load && has_file && on_load_into_channel,
    }
}

// --- F3: the next / previous search result (round 190lr) -------------------------------------

/// The row F3 / Shift+F3 goes to: round to the first after the last, none without a search or rows.
pub fn find_match(has_query: bool, count: i32, selected: i32, delta: i32) -> Option<usize> {
    if !has_query || count <= 0 {
        return None;
    }
    let row = if selected < 0 {
        if delta > 0 {
            0
        } else {
            count - 1
        }
    } else {
        ((selected + delta) % count + count) % count
    };
    Some(row as usize)
}

// --- type-to-jump (issue #182; core/TypeAhead.h is lynx-platform's) ----------------------------

/// A typed character jumps to the row that starts with it, unless Ctrl / Cmd / Alt is down (then
/// the key is a shortcut) or it is a control character.
pub fn type_to_jump(
    state: &mut State,
    owner: usize,
    typed: char,
    ctrl: bool,
    command: bool,
    alt: bool,
    now_ms: u32,
    current: i32,
    rows: &[String],
) -> Option<usize> {
    if typed < ' ' || ctrl || command || alt {
        return None;
    }
    let row = type_ahead::find(state, owner, typed, now_ms, current, rows.len() as i32, |r| {
        rows[r as usize].to_lowercase().chars().collect()
    });
    (row >= 0).then_some(row as usize)
}

// --- the location history (round 190lr) -------------------------------------------------------

/// The folders opened, in order, and where in them the Browser is (the C++ keeps 64).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    pub locations: Vec<String>,
    pub at: i32,
}

pub const HISTORY_LIMIT: usize = 64;

impl History {
    /// A folder was opened: it is added unless the Browser is walking the history or it is the
    /// current place; a new place drops the forward part.
    pub fn note(&mut self, folder: &str, walking: bool) {
        if walking || folder.is_empty() {
            return;
        }
        if self.at >= 0 && (self.at as usize) < self.locations.len() && self.locations[self.at as usize] == folder {
            return;
        }
        self.locations.truncate((self.at + 1).max(0) as usize);
        self.locations.push(folder.to_string());
        if self.locations.len() > HISTORY_LIMIT {
            self.locations.remove(0);
        }
        self.at = self.locations.len() as i32 - 1;
    }

    /// Back / forward: the folder to show again, or None at an end.
    pub fn walk(&mut self, delta: i32) -> Option<String> {
        let to = self.at + delta;
        if to < 0 || to as usize >= self.locations.len() {
            return None;
        }
        self.at = to;
        Some(self.locations[to as usize].clone())
    }
}

// --- the selection kept across a rebuild -------------------------------------------------------

/// A row's identity for `selectionKey`: a file row, or a Current-project item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionNode<'a> {
    File { path: &'a str, label: &'a str },
    Item { kind: i32, index: i32, slot: i32, path: &'a str, history: bool },
}

pub fn selection_key(node: SelectionNode<'_>) -> String {
    match node {
        SelectionNode::File { path, label } => format!("f:{path}{label}"),
        SelectionNode::Item { kind, index, slot, path, history } => {
            format!("i:{kind}:{index}:{slot}:{path}{}", if history { "h" } else { "" })
        }
    }
}

/// What restoring a key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionRestore {
    /// No key: the selection stays.
    Keep,
    Select(usize),
    /// The row is gone: nothing is selected.
    Clear,
}

/// `restoreSelection`: the first row with the key, else none.
pub fn restore_selection(keys: &[String], key: &str) -> SelectionRestore {
    if key.is_empty() {
        return SelectionRestore::Keep;
    }
    match keys.iter().position(|k| k == key) {
        Some(i) => SelectionRestore::Select(i),
        None => SelectionRestore::Clear,
    }
}

// --- the search box's focus -------------------------------------------------------------------

/// `FocusWatcher::mouseDown`: a click outside the search box takes the keyboard back from it. A
/// menu (an always-on-top window that is not a ResizableWindow) keeps it.
pub fn click_leaves_search(
    typing_in_search: bool,
    clicked_inside_search_box: bool,
    same_top_level: bool,
    top_is_always_on_top: bool,
    top_is_resizable_window: bool,
) -> bool {
    if !typing_in_search || clicked_inside_search_box {
        return false;
    }
    if !same_top_level && top_is_always_on_top && !top_is_resizable_window {
        return false;
    }
    true
}

// --- runSearch's branch -----------------------------------------------------------------------

/// What `runSearch` does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchRoute {
    /// The box still says "Similar to ...": `runSimilar`.
    Similar,
    /// The Loop Browser's list needs its search / its filter.
    LoopSearch,
    LoopFilter,
    /// Tags are picked (the panel or "#tag"): `runTagFilter`.
    TagFilter,
    /// No query: the tree shows, the results hide.
    Empty,
    /// The PROJECT tab: its own items, at once.
    Project,
    /// No folder to search: the collections by name.
    Collections,
    /// The background worker.
    Worker,
}

/// The search box's state the branch reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchInput {
    pub similar_to: bool,
    pub shown_tab_project: bool,
    pub box_text_is_similar_label: bool,
    pub loops_shown: bool,
    pub loop_infos_empty: bool,
    pub loops_answer: bool,
    pub tag_filter_active: bool,
    pub effective_query_empty: bool,
    pub scope_empty: bool,
}

/// The branch and whether similar mode ended (the host then cancels its worker).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchPlan {
    pub route: SearchRoute,
    pub cancel_similar: bool,
}

pub fn search_plan(i: SearchInput) -> SearchPlan {
    if i.similar_to {
        if !i.shown_tab_project && i.box_text_is_similar_label {
            return SearchPlan { route: SearchRoute::Similar, cancel_similar: false };
        }
        let route = if i.loops_shown {
            if i.loop_infos_empty && !i.loops_answer {
                SearchRoute::LoopSearch
            } else {
                SearchRoute::LoopFilter
            }
        } else if i.tag_filter_active {
            SearchRoute::TagFilter
        } else if i.effective_query_empty {
            SearchRoute::Empty
        } else if i.shown_tab_project {
            SearchRoute::Project
        } else if i.scope_empty {
            SearchRoute::Collections
        } else {
            SearchRoute::Worker
        };
        return SearchPlan { route, cancel_similar: true };
    }
    let route = if i.loops_shown {
        if i.loop_infos_empty && !i.loops_answer {
            SearchRoute::LoopSearch
        } else {
            SearchRoute::LoopFilter
        }
    } else if i.tag_filter_active {
        SearchRoute::TagFilter
    } else if i.effective_query_empty {
        SearchRoute::Empty
    } else if i.shown_tab_project {
        SearchRoute::Project
    } else if i.scope_empty {
        SearchRoute::Collections
    } else {
        SearchRoute::Worker
    };
    SearchPlan { route, cancel_similar: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(folder: bool, has_file: bool) -> StepRow {
        StepRow { folder, has_file }
    }

    #[test]
    fn stepping_walks_rows_and_shift_skips_folders() {
        let rows = [row(false, true), row(true, false), row(false, true)];
        // plain Down / Up: every row, previewing the files
        assert_eq!(step(&rows, -1, 1, false, true), StepOutcome { selected: 0, preview: true, load: false });
        assert_eq!(step(&rows, -1, -1, false, true), StepOutcome { selected: 2, preview: true, load: false });
        assert_eq!(step(&rows, 0, 1, false, true), StepOutcome { selected: 1, preview: false, load: false });
        // Shift: a folder is selected then skipped to the next file
        assert_eq!(step(&rows, 0, 1, true, true), StepOutcome { selected: 2, preview: true, load: true });
        assert_eq!(step(&rows, 2, -1, true, true), StepOutcome { selected: 0, preview: true, load: true });
        // no channel callback: no load
        assert_eq!(step(&rows, 0, 1, true, false), StepOutcome { selected: 2, preview: true, load: false });
        // off the end: the row stays
        assert_eq!(step(&rows, 2, 1, false, true), StepOutcome { selected: 2, preview: true, load: false });
        assert_eq!(step(&rows, 0, -1, false, true), StepOutcome { selected: 0, preview: true, load: false });
        // every row a folder: Shift ends on the last one, with nothing to load
        let folders = [row(true, false), row(true, false)];
        assert_eq!(step(&folders, -1, 1, true, true), StepOutcome { selected: 1, preview: false, load: false });
        // an empty list changes nothing
        assert_eq!(step(&[], 3, 1, false, true), StepOutcome { selected: 3, preview: false, load: false });
    }

    #[test]
    fn f3_wraps_and_needs_a_search() {
        assert_eq!(find_match(true, 5, -1, 1), Some(0));
        assert_eq!(find_match(true, 5, -1, -1), Some(4));
        assert_eq!(find_match(true, 5, 3, 1), Some(4));
        assert_eq!(find_match(true, 5, 4, 1), Some(0));
        assert_eq!(find_match(true, 5, 0, -1), Some(4));
        assert_eq!(find_match(false, 5, 0, 1), None);
        assert_eq!(find_match(true, 0, 0, 1), None);
    }

    #[test]
    fn typing_jumps_unless_a_shortcut_or_control_key() {
        let rows: Vec<String> = ["Alpha", "Beta", "Bravo"].iter().map(|s| s.to_string()).collect();
        let mut st = State::default();
        assert_eq!(type_to_jump(&mut st, 1, 'b', false, false, false, 0, -1, &rows), Some(1));
        assert_eq!(type_to_jump(&mut st, 1, 'r', false, false, false, 100, 1, &rows), Some(2));
        // the same letter again goes on
        let mut st = State::default();
        assert_eq!(type_to_jump(&mut st, 1, 'b', false, false, false, 0, -1, &rows), Some(1));
        assert_eq!(type_to_jump(&mut st, 1, 'b', false, false, false, 100, 1, &rows), Some(2));
        // a shortcut or a control key never types
        assert_eq!(type_to_jump(&mut st, 1, 'a', true, false, false, 200, 0, &rows), None);
        assert_eq!(type_to_jump(&mut st, 1, 'a', false, true, false, 200, 0, &rows), None);
        assert_eq!(type_to_jump(&mut st, 1, 'a', false, false, true, 200, 0, &rows), None);
        assert_eq!(type_to_jump(&mut st, 1, '\r', false, false, false, 200, 0, &rows), None);
        // nothing starts with it
        assert_eq!(type_to_jump(&mut st, 1, 'z', false, false, false, 5000, 0, &rows), None);
        assert_eq!(type_to_jump(&mut st, 1, 'a', false, false, false, 5100, 0, &[]), None);
    }

    #[test]
    fn history_keeps_the_forward_part_until_a_new_place() {
        let mut h = History::default();
        h.note("/a", false);
        h.note("/b", false);
        h.note("/c", false);
        h.note("/c", false); // the same place again: nothing
        h.note("/x", true); // walking the history: nothing
        assert_eq!(h.locations, ["/a", "/b", "/c"]);
        assert_eq!(h.at, 2);
        assert_eq!(h.walk(-2), Some("/a".to_string()));
        // a new place from the back position drops /b and /c
        h.note("/d", false);
        assert_eq!(h.locations, ["/a", "/d"]);
        assert_eq!(h.at, 1);
        assert_eq!(h.walk(1), None);
        assert_eq!(h.walk(-1), Some("/a".to_string()));
        assert_eq!(h.walk(-1), None);
        // an empty folder is not a place
        h.note("", false);
        assert_eq!(h.locations, ["/a", "/d"]);
    }

    #[test]
    fn history_drops_the_oldest_past_its_limit() {
        let mut h = History::default();
        for i in 0..(HISTORY_LIMIT + 2) {
            h.note(&format!("/f{i}"), false);
        }
        assert_eq!(h.locations.len(), HISTORY_LIMIT);
        assert_eq!(h.locations.first().unwrap(), "/f2");
        assert_eq!(h.at as usize, HISTORY_LIMIT - 1);
    }

    #[test]
    fn selection_keys_name_files_and_project_items() {
        assert_eq!(selection_key(SelectionNode::File { path: "/s/kick.wav", label: "Kick" }), "f:/s/kick.wavKick");
        assert_eq!(
            selection_key(SelectionNode::Item { kind: 2, index: 7, slot: 1, path: "/p/x.wav", history: false }),
            "i:2:7:1:/p/x.wav"
        );
        assert_eq!(
            selection_key(SelectionNode::Item { kind: 2, index: 7, slot: 1, path: "/p/x.wav", history: true }),
            "i:2:7:1:/p/x.wavh"
        );
        let keys = vec!["f:/a.wav".to_string(), "i:1:2:0:/b".to_string()];
        assert_eq!(restore_selection(&keys, ""), SelectionRestore::Keep);
        assert_eq!(restore_selection(&keys, "i:1:2:0:/b"), SelectionRestore::Select(1));
        assert_eq!(restore_selection(&keys, "f:/gone.wav"), SelectionRestore::Clear);
    }

    #[test]
    fn a_click_leaves_the_search_box_unless_it_is_a_menu() {
        // not typing or a click inside: nothing
        assert!(!click_leaves_search(false, false, false, true, false));
        assert!(!click_leaves_search(true, true, false, true, false));
        // a click elsewhere in the window leaves
        assert!(click_leaves_search(true, false, true, false, false));
        // an always-on-top window that is not a ResizableWindow (a menu) keeps it
        assert!(!click_leaves_search(true, false, false, true, false));
        // a dialog does not
        assert!(click_leaves_search(true, false, false, true, true));
        // the same top level is never the menu case
        assert!(click_leaves_search(true, false, true, true, false));
    }

    fn input() -> SearchInput {
        SearchInput { effective_query_empty: true, ..Default::default() }
    }

    #[test]
    fn search_route_follows_the_cpp_order() {
        assert_eq!(search_plan(input()).route, SearchRoute::Empty);
        // similar mode stays while the box says so (not on the PROJECT tab)
        let similar = SearchInput { similar_to: true, box_text_is_similar_label: true, ..input() };
        assert_eq!(search_plan(similar), SearchPlan { route: SearchRoute::Similar, cancel_similar: false });
        let similar_project = SearchInput { shown_tab_project: true, ..similar };
        assert_eq!(search_plan(similar_project), SearchPlan { route: SearchRoute::Empty, cancel_similar: true });
        // similar mode ends and the next branch runs, in order: loops, tags, query, project, scope
        let ended_loops = SearchInput { similar_to: true, loops_shown: true, loop_infos_empty: true, ..input() };
        assert_eq!(search_plan(ended_loops), SearchPlan { route: SearchRoute::LoopSearch, cancel_similar: true });
        let loops_filter = SearchInput { loops_shown: true, loop_infos_empty: false, ..input() };
        assert_eq!(search_plan(loops_filter).route, SearchRoute::LoopFilter);
        let loops_answer = SearchInput { loops_shown: true, loop_infos_empty: true, loops_answer: true, ..input() };
        assert_eq!(search_plan(loops_answer).route, SearchRoute::LoopFilter);
        let tagged = SearchInput { tag_filter_active: true, ..input() };
        assert_eq!(search_plan(tagged).route, SearchRoute::TagFilter);
        // a query with no scope, on the PROJECT tab and off it
        let asked = SearchInput { effective_query_empty: false, scope_empty: true, ..input() };
        assert_eq!(search_plan(asked).route, SearchRoute::Collections);
        let project = SearchInput { shown_tab_project: true, ..asked };
        assert_eq!(search_plan(project).route, SearchRoute::Project);
        let scoped = SearchInput { scope_empty: false, ..asked };
        assert_eq!(search_plan(scoped).route, SearchRoute::Worker);
        // the loops come before the tags and the query
        let loop_and_tag = SearchInput { loops_shown: true, loop_infos_empty: true, tag_filter_active: true, ..asked };
        assert_eq!(search_plan(loop_and_tag).route, SearchRoute::LoopSearch);
    }
}
