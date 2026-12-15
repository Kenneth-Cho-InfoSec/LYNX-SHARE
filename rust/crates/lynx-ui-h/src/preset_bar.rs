//! The ◀ ▶ preset arrows of a generator's channel window. Port of `core/PresetCycle.cpp` and the
//! list / menu logic of `ChannelPresetBar` in `src/ui/ChannelSettings.cpp`.
//!
//! FL's list is the plugin's preset folder (factory and user folders merged, subfolders included), then LYNX's
//! own bank, then the user's own presets. Without a current preset ▶ goes to the first and ◀ to the last; then
//! both wrap around.

use crate::geom::{contains, shrunk};
use lynx_platform::window_places::Rect;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preset {
    /// Full path of the file.
    pub path: String,
    /// Relative to the preset folder, '/' separated ("SFX/Waterphone.fst").
    pub relative: String,
    /// File name without the extension ("Waterphone").
    pub name: String,
}

/// The next index of the arrows: `current` < 0 (no preset yet): ▶ → 0, ◀ → count − 1; else
/// (current + delta) mod count. −1 when the list is empty.
pub fn step(current: i32, delta: i32, count: i32) -> i32 {
    if count <= 0 {
        return -1;
    }
    let mut current = current;
    if current < 0 || current >= count {
        current = if delta > 0 { -1 } else { 0 };
    }
    ((current + delta) % count + count) % count
}

/// FL's hint after a step: "<index + 1> / <count>".
pub fn position_text(index: i32, count: i32) -> String {
    format!("{} / {}", index + 1, count)
}

/// The index of the preset named `name` (case-insensitive), −1 when none.
pub fn index_of_name(list: &[Preset], name: &str) -> i32 {
    let wanted = name.to_lowercase();
    list.iter().position(|p| p.name.to_lowercase() == wanted).map_or(-1, |i| i as i32)
}

/// Natural, case-insensitive comparison (<0, 0, >0): digit runs compare by value, other characters without
/// letter case (ties broken by the exact bytes).
pub fn compare_natural(a: &str, b: &str) -> i32 {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0usize, 0usize);
    while i < ab.len() && j < bb.len() {
        if ab[i].is_ascii_digit() && bb[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < ab.len() && ab[i].is_ascii_digit() {
                i += 1;
            }
            while j < bb.len() && bb[j].is_ascii_digit() {
                j += 1;
            }
            let na: u64 = a[si..i].parse().unwrap_or(0);
            let nb: u64 = b[sj..j].parse().unwrap_or(0);
            if na != nb {
                return if na < nb { -1 } else { 1 };
            }
            continue;
        }
        let ca = ab[i].to_ascii_lowercase();
        let cb = bb[j].to_ascii_lowercase();
        if ca != cb {
            return if ca < cb { -1 } else { 1 };
        }
        i += 1;
        j += 1;
    }
    let rest = (ab.len() - i).cmp(&(bb.len() - j));
    if rest != std::cmp::Ordering::Equal {
        return if rest == std::cmp::Ordering::Less { -1 } else { 1 };
    }
    match a.cmp(b) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

/// FL's order of two preset paths relative to the preset folder: true when `a` comes first. The folder part is
/// compared first (a folder's own files before its subfolders), then the name without the extension, with
/// numbers compared as numbers ("Preset 2" before "Preset 10").
pub fn fl_less(a: &str, b: &str) -> bool {
    let (fa, na) = split_relative(a);
    let (fb, nb) = split_relative(b);
    if fa != fb {
        return compare_natural(fa, fb) < 0;
    }
    compare_natural(na, nb) < 0
}

fn split_relative(path: &str) -> (&str, &str) {
    let path = path.trim_start_matches(['/', '\\']);
    match path.rfind(['/', '\\']) {
        Some(i) => (&path[..i], &path[i + 1..]),
        None => ("", path),
    }
}

/// The folder of a preset's relative path ("" for the root).
pub fn folder_of(relative: &str) -> &str {
    split_relative(relative).0
}

/// FL's list order of a set of preset paths.
pub fn sort_fl(presets: &mut [Preset]) {
    presets.sort_by(|a, b| {
        if fl_less(&a.relative, &b.relative) {
            std::cmp::Ordering::Less
        } else if fl_less(&b.relative, &a.relative) {
            std::cmp::Ordering::Greater
        } else {
            a.name.cmp(&b.name)
        }
    });
}

/// The preset menu's folders, in their first appearance order: the folder ("" = root) and the indices in it.
pub fn group_by_folder(presets: &[Preset]) -> Vec<(String, Vec<usize>)> {
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, p) in presets.iter().enumerate() {
        let folder = folder_of(&p.relative).to_owned();
        match out.iter_mut().find(|(f, _)| *f == folder) {
            Some((_, items)) => items.push(i),
            None => out.push((folder, vec![i])),
        }
    }
    out
}

/// The parts of the preset bar in its title look: the name box and the two arrows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    None,
    Prev,
    Next,
    Name,
}

/// The bar's areas, laid out from the right in the title look (◀, ▶) or as a box with the buttons at each end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Areas {
    pub name: Rect,
    pub prev: Rect,
    pub next: Rect,
}

impl Areas {
    pub fn layout(bounds: Rect, title_look: bool) -> Self {
        let mut r = bounds;
        if title_look {
            let next = Rect::new(r.x + r.w - 16, r.y, 16.min(r.w.max(0)), r.h);
            r.w = (r.w - 16).max(0);
            let prev = Rect::new(r.x + r.w - 16, r.y, 16.min(r.w.max(0)), r.h);
            r.w = (r.w - 16).max(0);
            return Self { name: shrunk(r, 0, 0, 4, 0), prev, next };
        }
        let prev = Rect::new(r.x, r.y, 24.min(r.w.max(0)), r.h);
        r.x += prev.w;
        r.w = (r.w - prev.w).max(0);
        let next = Rect::new(r.x + (r.w - 24).max(0), r.y, 24.min(r.w.max(0)), r.h);
        r.w = (r.w - next.w).max(0);
        Self { name: shrunk(r, 4, 0, 4, 0), prev, next }
    }

    pub fn part_at(&self, title_look: bool, p: (i32, i32)) -> Part {
        let inside = |r: Rect| contains(r, p.0, p.1);
        if title_look && inside(self.prev) {
            return Part::Prev;
        }
        if title_look && inside(self.next) {
            return Part::Next;
        }
        if inside(self.name) { Part::Name } else { Part::None }
    }
}

/// A click that only brought the window to the front loads nothing: the arrows step only when the window
/// was already in front (300 ms).
pub fn arrows_armed(ms_since_front: Option<u64>) -> bool {
    match ms_since_front {
        Some(ms) => ms > 300,
        None => true,
    }
}

/// The part a mouse release acts on (the C++ `ChannelPresetBar::mouseUp`): none when the mouse dragged,
/// the window was just brought to front, or the release is not on the pressed part.
pub fn released_part(pressed: Part, released: Part, dragged: bool, armed: bool) -> Part {
    if dragged || !armed || pressed != released { Part::None } else { pressed }
}

/// Whether a channel shows the preset bar: its instrument has an FL preset folder or a LYNX bank.
pub fn wanted(has_preset_folder: bool, has_bank: bool) -> bool {
    has_preset_folder || has_bank
}

/// The bar's list: FL's presets, then LYNX's bank, then the user's own (from `user_from`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PresetList {
    pub presets: Vec<Preset>,
    pub user_from: usize,
}

impl PresetList {
    pub fn compose(fl: Vec<Preset>, bank: Vec<Preset>, user: Vec<Preset>) -> Self {
        let user_from = fl.len() + bank.len();
        let mut presets = fl;
        presets.extend(bank);
        presets.extend(user);
        Self { presets, user_from }
    }

    pub fn len(&self) -> usize {
        self.presets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.presets.is_empty()
    }

    /// The current preset of a channel named after it.
    pub fn current_for_name(&self, name: &str) -> i32 {
        index_of_name(&self.presets, name)
    }

    pub fn name_of(&self, index: i32) -> Option<&str> {
        self.presets.get(index as usize).map(|p| p.name.as_str())
    }
}

/// Steps the arrows, passing over presets that cannot be read in the same direction (at most one
/// round). `current` ends on the last one tried, as FL's bar does; true when one loaded.
pub fn step_skipping(current: &mut i32, delta: i32, count: i32, mut load: impl FnMut(i32) -> bool) -> bool {
    let mut at = step(*current, delta, count);
    for _ in 0..count.max(0) {
        if at < 0 {
            break;
        }
        let ok = load(at);
        *current = at;
        if ok {
            return true;
        }
        at = step(at, delta, count);
    }
    false
}

/// The list again with the user's presets as they are on disk now. A current user preset stays
/// selected by its path; one that is gone leaves no selection.
pub fn refresh_user_presets(list: &PresetList, current: i32, user: Vec<Preset>) -> (PresetList, i32) {
    let was = if current >= list.user_from as i32 && (current as usize) < list.presets.len() {
        list.presets[current as usize].path.clone()
    } else {
        String::new()
    };
    let mut next = PresetList { presets: list.presets[..list.user_from].to_vec(), user_from: list.user_from };
    next.presets.extend(user);
    let mut current = current;
    if !was.is_empty() {
        current = -1;
        for (i, p) in next.presets.iter().enumerate().skip(next.user_from) {
            if p.path == was {
                current = i as i32;
            }
        }
    }
    (next, current)
}

/// After a save or a delete: the user preset at `select` (a file path), or none.
pub fn relist_index(list: &PresetList, select: &str) -> i32 {
    if select.is_empty() {
        return -1;
    }
    let mut current = -1;
    for (i, p) in list.presets.iter().enumerate().skip(list.user_from) {
        if p.path == select {
            current = i as i32;
        }
    }
    current
}

/// The default name of "Save preset...": the shown preset's, else the channel's.
pub fn save_default_name(current: i32, current_name: &str, channel_name: &str) -> String {
    if current >= 0 { current_name.to_owned() } else { channel_name.to_owned() }
}

/// What a preset menu entry does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetMenuAction {
    Load(usize),
    Save,
    Delete(String),
    ShowFolder,
    /// A disabled entry: nothing happens.
    None,
}

/// A preset menu entry as planned (the host shows it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetMenuEntry {
    Item { label: String, enabled: bool, checked: bool, action: PresetMenuAction },
    SubMenu { label: String, items: Vec<PresetMenuEntry> },
    Header(&'static str),
    Separator,
}

fn preset_item(list: &PresetList, i: usize, current: i32, action: PresetMenuAction) -> PresetMenuEntry {
    PresetMenuEntry::Item { label: list.presets[i].name.clone(), enabled: true, checked: i as i32 == current, action }
}

/// FL's preset menu: the FL / bank presets grouped by folder (the root's items flat, other folders as
/// submenus, in first-appearance order), then the user's section, Save, Delete (of the current user
/// preset) and Show the presets folder.
pub fn menu_plan(list: &PresetList, current: i32, can_save: bool) -> Vec<PresetMenuEntry> {
    let mut folders: Vec<(String, Vec<usize>)> = Vec::new();
    for i in 0..list.user_from.min(list.presets.len()) {
        let folder = folder_of(&list.presets[i].relative).to_owned();
        match folders.iter_mut().find(|(f, _)| *f == folder) {
            Some((_, items)) => items.push(i),
            None => folders.push((folder, vec![i])),
        }
    }
    let mut menu = Vec::new();
    for (folder, items) in folders {
        if folder.is_empty() {
            for i in items {
                menu.push(preset_item(list, i, current, PresetMenuAction::Load(i)));
            }
        } else {
            let entries = items.into_iter().map(|i| preset_item(list, i, current, PresetMenuAction::Load(i))).collect();
            menu.push(PresetMenuEntry::SubMenu { label: folder, items: entries });
        }
    }
    if menu.is_empty() && list.user_from >= list.presets.len() {
        menu.push(PresetMenuEntry::Item {
            label: "No presets found (they come with FL Studio)".into(),
            enabled: false,
            checked: false,
            action: PresetMenuAction::None,
        });
    }
    if !can_save {
        return menu;
    }
    if list.user_from < list.presets.len() {
        menu.push(PresetMenuEntry::Header("Your presets"));
        for i in list.user_from..list.presets.len() {
            menu.push(preset_item(list, i, current, PresetMenuAction::Load(i)));
        }
    }
    menu.push(PresetMenuEntry::Separator);
    menu.push(PresetMenuEntry::Item {
        label: "Save preset...".into(),
        enabled: true,
        checked: false,
        action: PresetMenuAction::Save,
    });
    if current >= list.user_from as i32 && (current as usize) < list.presets.len() {
        let path = list.presets[current as usize].path.clone();
        menu.push(PresetMenuEntry::Item {
            label: format!("Delete preset \"{}\"", stem(file_name_of(&path))),
            enabled: true,
            checked: false,
            action: PresetMenuAction::Delete(path),
        });
    }
    menu.push(PresetMenuEntry::Item {
        label: "Show the presets folder".into(),
        enabled: true,
        checked: false,
        action: PresetMenuAction::ShowFolder,
    });
    menu
}

fn file_name_of(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

fn stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) => &name[..i],
        None => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stem(name: &str) -> &str {
        match name.rfind('.') {
            Some(i) => &name[..i],
            None => name,
        }
    }

    fn preset(relative: &str) -> Preset {
        Preset { path: format!("/p/{relative}"), relative: relative.into(), name: stem(relative.rsplit('/').next().unwrap()).into() }
    }

    #[test]
    fn arrow_steps_wrap() {
        assert_eq!(step(-1, 1, 3), 0); // no preset yet, ▶: the first
        assert_eq!(step(-1, -1, 3), 2); // ◀: the last
        assert_eq!(step(2, 1, 3), 0);
        assert_eq!(step(0, -1, 3), 2);
        assert_eq!(step(9, 1, 3), 0);
        assert_eq!(step(0, 1, 0), -1);
        assert_eq!(position_text(0, 3), "1 / 3");
    }

    #[test]
    fn name_lookup_is_case_insensitive() {
        let list = [preset("Bass.fst"), preset("Pad.fst")];
        assert_eq!(index_of_name(&list, "pad"), 1);
        assert_eq!(index_of_name(&list, "PAD"), 1);
        assert_eq!(index_of_name(&list, "Kick"), -1);
    }

    #[test]
    fn natural_compare_numbers_as_numbers() {
        assert!(compare_natural("Preset 2", "Preset 10") < 0);
        assert!(compare_natural("Preset 2", "Preset 2") == 0);
        assert!(compare_natural("preset 2", "Preset 2") != 0); // ties broken by the exact bytes
        assert!(compare_natural("B", "a") > 0);
        assert!(compare_natural("Bass", "Bass") == 0);
        assert!(compare_natural("Bass", "Bass1") < 0);
    }

    #[test]
    fn fl_order_puts_a_folder_before_its_subfolders() {
        let mut list = vec![preset("Sub/Zed.fst"), preset("Bass.fst"), preset("Sub/Alpha.fst"), preset("Acid.fst")];
        sort_fl(&mut list);
        let names: Vec<&str> = list.iter().map(|p| p.relative.as_str()).collect();
        assert_eq!(names, ["Acid.fst", "Bass.fst", "Sub/Alpha.fst", "Sub/Zed.fst"]);
        assert!(fl_less("Preset 2.fst", "Preset 10.fst"));
    }

    #[test]
    fn menu_groups_keep_first_appearance_order() {
        let list = [preset("Bass/A.fst"), preset("Top.fst"), preset("Bass/B.fst"), preset("Pad/C.fst")];
        let groups = group_by_folder(&list);
        assert_eq!(groups, vec![("Bass".into(), vec![0, 2]), (String::new(), vec![1]), ("Pad".into(), vec![3])]);
    }

    #[test]
    fn title_bar_areas_hit_test() {
        let r = Rect::new(0, 0, 200, 22);
        let title = Areas::layout(r, true);
        assert_eq!(title.part_at(true, (190, 10)), Part::Next);
        assert_eq!(title.part_at(true, (170, 10)), Part::Prev);
        assert_eq!(title.part_at(true, (80, 10)), Part::Name);
        assert!(title.name.w <= 168);
        let boxed = Areas::layout(r, false);
        // in the box look the arrows are buttons of their own, not parts of this hit test
        assert_eq!(boxed.part_at(false, (5, 10)), Part::None);
        assert_eq!(boxed.part_at(false, (195, 10)), Part::None);
        assert_eq!(boxed.part_at(false, (100, 10)), Part::Name);
    }

    #[test]
    fn front_click_does_not_step() {
        assert!(arrows_armed(None));
        assert!(!arrows_armed(Some(10)));
        assert!(arrows_armed(Some(400)));
    }

    #[test]
    fn a_release_acts_only_on_the_pressed_part_of_an_armed_click() {
        // the press and the release on the same arrow, the window already in front
        assert_eq!(released_part(Part::Prev, Part::Prev, false, true), Part::Prev);
        assert_eq!(released_part(Part::Next, Part::Next, false, true), Part::Next);
        assert_eq!(released_part(Part::Name, Part::Name, false, true), Part::Name);
        // moved off the pressed part, dragged, or the click only brought the window to front
        assert_eq!(released_part(Part::Prev, Part::Next, false, true), Part::None);
        assert_eq!(released_part(Part::Prev, Part::Prev, true, true), Part::None);
        assert_eq!(released_part(Part::Prev, Part::Prev, false, false), Part::None);
        assert_eq!(released_part(Part::None, Part::None, false, true), Part::None);
    }

    #[test]
    fn the_bar_shows_only_for_a_preset_source() {
        assert!(wanted(true, false));
        assert!(wanted(false, true));
        assert!(!wanted(false, false));
    }

    #[test]
    fn the_list_is_fl_then_bank_then_user() {
        let list = PresetList::compose(vec![preset("Fl/Bass.fst")], vec![preset("Bank.fst")], vec![preset("Mine.fst")]);
        assert_eq!(list.len(), 3);
        assert_eq!(list.user_from, 2);
        assert_eq!(list.current_for_name("mine"), 2);
        assert_eq!(list.current_for_name("nope"), -1);
        assert_eq!(list.name_of(1), Some("Bank"));
        assert_eq!(list.name_of(9), None);
    }

    #[test]
    fn stepping_passes_over_unreadable_presets() {
        let mut current = -1;
        let mut tried = Vec::new();
        let ok = step_skipping(&mut current, 1, 3, |i| {
            tried.push(i);
            i == 2
        });
        assert!(ok);
        assert_eq!(current, 2);
        assert_eq!(tried, [0, 1, 2]);
        // every one unreadable: one round, on the last tried
        let mut current = 1;
        let mut count = 0;
        let ok = step_skipping(&mut current, -1, 3, |_| {
            count += 1;
            false
        });
        assert!(!ok);
        assert_eq!(count, 3);
        assert_eq!(current, 1); // 1 -> 0 -> 2 -> 1: one full round
        // an empty list tries nothing
        let mut current = -1;
        assert!(!step_skipping(&mut current, 1, 0, |_| panic!("no load")));
        assert_eq!(current, -1);
    }

    #[test]
    fn a_user_preset_stays_selected_by_its_path() {
        let list = PresetList::compose(vec![preset("Fl.fst")], vec![], vec![preset("Mine.fst"), preset("Gone.fst")]);
        let (next, current) = refresh_user_presets(&list, 1, vec![preset("Mine.fst"), preset("New.fst")]);
        assert_eq!(current, 1);
        assert_eq!(next.len(), 3);
        let (next, current) = refresh_user_presets(&list, 1, vec![preset("New.fst")]);
        assert_eq!(current, -1);
        assert_eq!(next.len(), 2);
        // a current FL preset is untouched
        let (_, current) = refresh_user_presets(&list, 0, vec![]);
        assert_eq!(current, 0);
        assert_eq!(relist_index(&list, "/p/Mine.fst"), 1);
        assert_eq!(relist_index(&list, "/p/Gone.fst"), 2); // a user preset too
        assert_eq!(relist_index(&list, "/p/Fl.fst"), -1); // only the user's presets
        assert_eq!(relist_index(&list, ""), -1);
        assert_eq!(save_default_name(1, "Mine", "Kick"), "Mine");
        assert_eq!(save_default_name(-1, "", "Kick"), "Kick");
    }

    #[test]
    fn the_menu_plan_groups_folders_and_adds_the_user_items() {
        let list = PresetList::compose(
            vec![preset("Bass/A.fst"), preset("Top.fst"), preset("Bass/B.fst"), preset("Pad/C.fst")],
            vec![],
            vec![preset("Mine.fst"), preset("Two.fst")],
        );
        let menu = menu_plan(&list, 4, true);
        // the folders in first appearance order; the root's items flat
        assert_eq!(menu[0], PresetMenuEntry::SubMenu { label: "Bass".into(), items: vec![
            PresetMenuEntry::Item { label: "A".into(), enabled: true, checked: false, action: PresetMenuAction::Load(0) },
            PresetMenuEntry::Item { label: "B".into(), enabled: true, checked: false, action: PresetMenuAction::Load(2) },
        ] });
        assert_eq!(menu[1], PresetMenuEntry::Item { label: "Top".into(), enabled: true, checked: false, action: PresetMenuAction::Load(1) });
        assert_eq!(menu[2], PresetMenuEntry::SubMenu { label: "Pad".into(), items: vec![
            PresetMenuEntry::Item { label: "C".into(), enabled: true, checked: false, action: PresetMenuAction::Load(3) },
        ] });
        assert_eq!(menu[3], PresetMenuEntry::Header("Your presets"));
        assert_eq!(menu[4], PresetMenuEntry::Item { label: "Mine".into(), enabled: true, checked: true, action: PresetMenuAction::Load(4) });
        assert_eq!(menu[5], PresetMenuEntry::Item { label: "Two".into(), enabled: true, checked: false, action: PresetMenuAction::Load(5) });
        assert_eq!(menu[6], PresetMenuEntry::Separator);
        assert_eq!(menu[7], PresetMenuEntry::Item { label: "Save preset...".into(), enabled: true, checked: false, action: PresetMenuAction::Save });
        assert_eq!(menu[8], PresetMenuEntry::Item { label: "Delete preset \"Mine\"".into(), enabled: true, checked: false, action: PresetMenuAction::Delete("/p/Mine.fst".into()) });
        assert_eq!(menu[9], PresetMenuEntry::Item { label: "Show the presets folder".into(), enabled: true, checked: false, action: PresetMenuAction::ShowFolder });
    }

    #[test]
    fn an_empty_menu_says_where_presets_come_from() {
        let list = PresetList::default();
        let menu = menu_plan(&list, -1, true);
        assert_eq!(menu[0], PresetMenuEntry::Item {
            label: "No presets found (they come with FL Studio)".into(),
            enabled: false,
            checked: false,
            action: PresetMenuAction::None,
        });
        assert!(menu.contains(&PresetMenuEntry::Separator));
        // a generator that cannot save: only the presets
        let list = PresetList::compose(vec![preset("Top.fst")], vec![], vec![]);
        assert_eq!(menu_plan(&list, 0, false), vec![PresetMenuEntry::Item {
            label: "Top".into(),
            enabled: true,
            checked: true,
            action: PresetMenuAction::Load(0),
        }]);
    }

    #[test]
    fn folders_and_empty_lists() {
        assert_eq!(folder_of("Bass.fst"), "");
        assert_eq!(folder_of("Pads/Bright.fst"), "Pads");
        assert_eq!(folder_of("Pads/Sub/Deep.fst"), "Pads/Sub");
        assert_eq!(folder_of(""), "");
        let empty = PresetList::compose(vec![], vec![], vec![]);
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        assert_eq!(empty.name_of(0), None);
        let one = PresetList::compose(vec![preset("A.fst")], vec![], vec![]);
        assert!(!one.is_empty());
        assert_eq!(one.name_of(-1), None);
        assert_eq!(one.name_of(1), None);
        assert_eq!(one.name_of(0), Some("A"));
    }
}
