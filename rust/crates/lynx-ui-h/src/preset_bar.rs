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
}
