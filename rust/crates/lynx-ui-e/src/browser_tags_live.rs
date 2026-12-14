//! The remaining halves of `src/ui/BrowserTagsLive.inc` as data: the tab icons' geometry, the TAGS
//! button's states and hint, the tags panel's chip layout / mouse decisions / hints, and the
//! Live-style sidebar's row tops, labels, icons and hints. Drawing, popup menus and alerts stay the
//! host's; the models (`Store`, `tag_tree`, `sidebar`) are in `browser_tags` / `browser_places`.

use crate::browser_places::{category_label, Category, Entry, Group, Tab};
use crate::browser_tags::{tag_tree, Match, Store, TagCount, TagNode};

/// An integer box (the chips' and rows' coordinates).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RectI {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl RectI {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> RectI {
        RectI { x, y, width, height }
    }

    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.width && py < self.y + self.height
    }
}

// --- the six tab icons (fractions of the icon box) ----------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// One tab icon's vector geometry, in fractions of the square box the host draws it in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabIcon {
    /// A centre line and five waveform bars: (centre x, half-height) each.
    Waveform { bars: &'static [(f32, f32)] },
    /// Two sheets; the front polygon and its folded corner.
    Sheets {
        back: RectF,
        front: &'static [(f32, f32)],
        fold: &'static [(f32, f32)],
    },
    /// A plug: the cone polygon, the body and the two prongs (at `prong_ys`, width `prong_w`).
    Plug {
        cone: &'static [(f32, f32)],
        body: RectF,
        prong_x: f32,
        prong_w: f32,
        prong_ys: [f32; 2],
    },
    /// A globe: inset, the meridian ellipse's width fraction, the equator's thickness fraction.
    Globe { inset: f32, meridian_w: f32, equator: f32 },
    /// A cloud: three lobes and the rounded base.
    Cloud { lobes: &'static [RectF], base: RectF },
    /// A five-point star: centre offset (fractions of the box), inner / outer radius fractions.
    Star { y_offset: f32, inner: f32, outer: f32 },
}

pub fn tab_icon(tab: Tab) -> TabIcon {
    match tab {
        Tab::All => TabIcon::Waveform {
            bars: &[(0.30, 0.16), (0.42, 0.30), (0.50, 0.40), (0.58, 0.30), (0.70, 0.16)],
        },
        Tab::Project => TabIcon::Sheets {
            back: RectF { x: 0.18, y: 0.12, width: 0.46, height: 0.66 },
            front: &[(0.36, 0.24), (0.64, 0.24), (0.82, 0.42), (0.82, 0.90), (0.36, 0.90)],
            fold: &[(0.64, 0.24), (0.64, 0.42), (0.82, 0.42)],
        },
        Tab::Plugins => TabIcon::Plug {
            cone: &[(0.10, 0.38), (0.30, 0.38), (0.56, 0.16), (0.56, 0.84), (0.30, 0.62), (0.10, 0.62)],
            body: RectF { x: 0.62, y: 0.30, width: 0.12, height: 0.40 },
            prong_x: 0.74,
            prong_w: 0.18,
            prong_ys: [0.34, 0.66],
        },
        Tab::Presets => TabIcon::Globe { inset: 0.12, meridian_w: 0.46, equator: 0.42 },
        Tab::Sounds => TabIcon::Cloud {
            lobes: &[
                RectF { x: 0.10, y: 0.42, width: 0.34, height: 0.34 },
                RectF { x: 0.28, y: 0.24, width: 0.42, height: 0.42 },
                RectF { x: 0.56, y: 0.38, width: 0.34, height: 0.36 },
            ],
            base: RectF { x: 0.26, y: 0.52, width: 0.50, height: 0.24 },
        },
        Tab::Starred => TabIcon::Star { y_offset: 0.03, inner: 0.20, outer: 0.44 },
    }
}

/// The row's favourite star: (inner, outer) radius fractions of the row star's width, and whether
/// the host fills it (`on`) or strokes it.
pub fn row_star(on: bool) -> (f32, f32, bool) {
    (0.22, 0.50, on)
}

// --- the TAGS button ----------------------------------------------------------------------------

pub const TAGS_BUTTON_WIDTH: i32 = 40;
pub const TAGS_BUTTON_TEXT: &str = "TAGS";
pub const TAGS_BUTTON_HINT: &str =
    "Search by tags: show / hide the tags; the ones you pick filter the list (Any or All)  [RMB] edit tags";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagsButtonAction {
    TogglePanel,
    EditTags,
}

pub fn tags_button_action(popup: bool) -> TagsButtonAction {
    if popup { TagsButtonAction::EditTags } else { TagsButtonAction::TogglePanel }
}

/// The button's colours as theme token names: (outlined, text token). Hovering uses bg5 over bg3
/// at rest; the host picks the fill from `hover`.
pub fn tags_button_state(panel_shown: bool, filtering: bool) -> (bool, &'static str) {
    (
        panel_shown || filtering,
        if filtering {
            "accentHover"
        } else if panel_shown {
            "textPrimary"
        } else {
            "textSecondary"
        },
    )
}

// --- the tags panel -----------------------------------------------------------------------------

pub const CHIP_HEIGHT: i32 = 18;
pub const CHIP_GAP: i32 = 3;
pub const CHIP_PAD: i32 = 4;
pub const MAX_ROWS: i32 = 4;
/// The Simple layout lists more rows (the picked tags first, so a pick never falls off).
pub const SIMPLE_ROWS: i32 = 9;

pub fn rows_allowed(simple: bool) -> i32 {
    if simple { SIMPLE_ROWS } else { MAX_ROWS }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKind {
    Any,
    All,
    Tag,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    pub kind: ChipKind,
    pub tag: String,
    pub text: String,
    pub count: i32,
    /// Under a tag group ("a/b"): drawn darker.
    pub depth: i32,
    pub box_: RectI,
}

/// Is `tag` among the picked tags (ASCII case ignored, via the store's keys)?
pub fn tag_is_picked(picked: &[String], tag: &str) -> bool {
    let k = Store::key(tag);
    picked.iter().any(|t| Store::key(t) == k)
}

/// The picked list after clicking `tag`: picked once more takes it off, else it goes on.
pub fn toggle_picked(picked: &[String], tag: &str) -> Vec<String> {
    let k = Store::key(tag);
    if tag_is_picked(picked, tag) {
        picked.iter().filter(|t| Store::key(t) != k).cloned().collect()
    } else {
        let mut out = picked.to_vec();
        out.push(tag.to_string());
        out
    }
}

/// `all` as the panel shows it: the tag tree flattened depth-first (a group before its children),
/// picked tags first in the Simple layout.
pub fn tag_chip_order(all: &[TagCount], simple: bool, picked: &[String]) -> Vec<(TagNode, i32)> {
    fn walk(nodes: &[TagNode], depth: i32, out: &mut Vec<(TagNode, i32)>) {
        for n in nodes {
            out.push((n.clone(), depth));
            walk(&n.children, depth + 1, out);
        }
    }
    let mut order = Vec::new();
    walk(&tag_tree(all), 0, &mut order);
    if !simple {
        return order;
    }
    let mut out: Vec<(TagNode, i32)> = order.iter().filter(|(n, _)| tag_is_picked(picked, &n.path)).cloned().collect();
    out.extend(order.into_iter().filter(|(n, _)| !tag_is_picked(picked, &n.path)));
    out
}

/// A chip's text: the node's own name, with " ›" when it has children (a pickable group).
pub fn tag_chip_text(node: &TagNode) -> String {
    if node.children.is_empty() {
        node.name.clone()
    } else {
        format!("{} \u{203a}", node.name)
    }
}

#[derive(Clone, Debug)]
pub struct TagsPanelLayout {
    pub chips: Vec<Chip>,
    pub rows_used: i32,
    pub last_x: i32,
}

/// The panel's chips at `width` (`measure` = the host font's string width), wrapped at most
/// `rows_allowed(simple)` rows: Any, All, then the tags in `tag_chip_order`.
pub fn tags_panel_layout(
    width: i32,
    all: &[TagCount],
    simple: bool,
    picked: &[String],
    measure: impl Fn(&str) -> i32,
) -> TagsPanelLayout {
    let mut chips: Vec<Chip> = Vec::new();
    let mut rows_used = 1;
    let (mut x, mut y) = (CHIP_PAD, CHIP_PAD);
    let mut last_x = 0;
    let allowed = rows_allowed(simple);
    let mut place = |kind: ChipKind, tag: &str, text: &str, count: i32, depth: i32,
                     x: &mut i32, y: &mut i32, rows_used: &mut i32, last_x: &mut i32,
                     chips: &mut Vec<Chip>| {
        let w = measure(text) + 12;
        if *x > CHIP_PAD && *x + w > width - CHIP_PAD {
            if *rows_used == allowed {
                return;
            }
            *rows_used += 1;
            *x = CHIP_PAD;
            *y += CHIP_HEIGHT + CHIP_GAP;
        }
        let box_ = RectI::new(*x, *y, w.min((width - CHIP_PAD * 2).max(20)), CHIP_HEIGHT);
        *x += box_.width + CHIP_GAP;
        *last_x = *x;
        chips.push(Chip { kind, tag: tag.to_string(), text: text.to_string(), count, depth, box_ });
    };
    place(ChipKind::Any, "", "Any", 0, 0, &mut x, &mut y, &mut rows_used, &mut last_x, &mut chips);
    place(ChipKind::All, "", "All", 0, 0, &mut x, &mut y, &mut rows_used, &mut last_x, &mut chips);
    x += 4;
    for (node, depth) in tag_chip_order(all, simple, picked) {
        let text = tag_chip_text(&node);
        place(ChipKind::Tag, &node.path, &text, node.items, depth, &mut x, &mut y, &mut rows_used, &mut last_x, &mut chips);
    }
    TagsPanelLayout { chips, rows_used, last_x }
}

/// The height the panel needs for a layout: its chips wrapped, at most the allowed rows.
pub fn tags_panel_height(rows_used: i32) -> i32 {
    CHIP_PAD * 2 + rows_used * (CHIP_HEIGHT + CHIP_GAP) - CHIP_GAP
}

/// The "no tags yet" note beside the Any / All chips (with the x it starts at), when there are none.
pub fn tags_panel_empty_note(layout: &TagsPanelLayout) -> Option<(String, i32)> {
    if layout.chips.len() <= 2 {
        Some(("No tags yet: right-click a file > Add tag...".to_string(), layout.last_x + 6))
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TagsPanelAction {
    SetMatch(Match),
    TagMenu(String),
    ToggleTag(String),
    EditTags,
    None,
}

pub fn tags_panel_mouse_down(layout: &TagsPanelLayout, px: i32, py: i32, popup: bool) -> TagsPanelAction {
    for chip in &layout.chips {
        if chip.box_.contains(px, py) {
            return match chip.kind {
                ChipKind::Any => TagsPanelAction::SetMatch(Match::Any),
                ChipKind::All => TagsPanelAction::SetMatch(Match::All),
                ChipKind::Tag => {
                    if popup {
                        TagsPanelAction::TagMenu(chip.tag.clone())
                    } else {
                        TagsPanelAction::ToggleTag(chip.tag.clone())
                    }
                }
            };
        }
    }
    if popup { TagsPanelAction::EditTags } else { TagsPanelAction::None }
}

/// (hint text, the tag chip's item count, whether it has a menu) at a point.
pub fn tags_panel_hint(layout: &TagsPanelLayout, px: i32, py: i32) -> (String, Option<i32>, bool) {
    for chip in &layout.chips {
        if chip.box_.contains(px, py) {
            return match chip.kind {
                ChipKind::Any => ("Any: show items with any of the picked tags".into(), None, false),
                ChipKind::All => ("All: show only items with all the picked tags".into(), None, false),
                ChipKind::Tag => (
                    format!("Tag \"{}\": [LMB] pick / unpick it to filter the list  [RMB] rename or delete", chip.tag),
                    Some(chip.count),
                    true,
                ),
            };
        }
    }
    ("Tags: pick tags to filter the list  [RMB] edit tags".into(), None, false)
}

// --- the Live-style sidebar ---------------------------------------------------------------------

pub const SIDEBAR_ROW_PITCH: i32 = 19;
pub const SIDEBAR_HEADING_HEIGHT: i32 = 22;

/// Each entry's row top (a group's title before its first row) and the sidebar's height.
pub fn sidebar_tops(entries: &[Entry]) -> (Vec<i32>, i32) {
    let mut tops = Vec::with_capacity(entries.len());
    let mut y = 0;
    let mut group: Option<Group> = None;
    for e in entries {
        if group != Some(e.group) {
            group = Some(e.group);
            y += SIDEBAR_HEADING_HEIGHT;
        }
        tops.push(y);
        y += SIDEBAR_ROW_PITCH;
    }
    (tops, y + 6)
}

/// The entry whose row holds `y`, if any.
pub fn sidebar_entry_at(tops: &[i32], y: i32) -> Option<usize> {
    tops.iter().position(|&top| y >= top && y < top + SIDEBAR_ROW_PITCH)
}

pub fn sidebar_is_selected(entry: &Entry, selected: &Entry) -> bool {
    entry.category == selected.category
        && entry.collection == selected.collection
        && entry.path == selected.path
}

pub fn sidebar_group_title(group: Group) -> &'static str {
    match group {
        Group::Collections => "Collections",
        Group::Library => "Library",
        Group::Places => "Places",
    }
}

pub fn sidebar_label(entry: &Entry) -> String {
    if matches!(entry.category, Category::Folder | Category::Collection) {
        entry.label.clone()
    } else {
        category_label(entry.category).to_string()
    }
}

/// LYNX's vector icon names in the places of Live's line icons (host drawing).
pub fn sidebar_icon(category: Category) -> &'static str {
    match category {
        Category::All => "browser",
        Category::Sounds => "preset",
        Category::Drums => "drumBrush",
        Category::Instruments => "keyboard",
        Category::AudioEffects => "mixer",
        Category::MidiEffects => "note",
        Category::Modulators => "tweak",
        Category::MaxForLive | Category::PlugIns => "plugin",
        Category::Clips => "pattern",
        Category::Samples => "audioFile",
        Category::Grooves => "metronome",
        Category::Tunings => "tuningFork",
        Category::Templates => "newFile",
        Category::Packs | Category::UserLibrary | Category::Folder => "folder",
        Category::CurrentProject => "project",
        Category::AddFolder => "plus",
        Category::Collection => "none",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SidebarAction {
    ShowEntry(Entry),
    CollectionMenu(Entry),
    None,
}

pub fn sidebar_mouse_down(entries: &[Entry], tops: &[i32], y: i32, popup: bool) -> SidebarAction {
    let Some(i) = sidebar_entry_at(tops, y) else { return SidebarAction::None };
    let entry = &entries[i];
    if !entry.available {
        return SidebarAction::None;
    }
    if popup && entry.category == Category::Collection {
        SidebarAction::CollectionMenu(entry.clone())
    } else {
        SidebarAction::ShowEntry(entry.clone())
    }
}

pub fn sidebar_hint(entries: &[Entry], tops: &[i32], y: i32) -> String {
    let Some(i) = sidebar_entry_at(tops, y) else {
        return "Browser sidebar: Collections, Library and Places; the list beside it shows what you pick".into();
    };
    let e = &entries[i];
    if !e.available {
        if e.category == Category::Grooves {
            return "Grooves: the Groove Pool under the clip grid holds them".into();
        }
        return format!("{}: LYNX SHARE has none", sidebar_label(e));
    }
    if e.category == Category::AddFolder {
        return "Add a folder to the Browser's places".into();
    }
    if e.category == Category::Folder {
        return format!("{}: {}  [LMB] show it", sidebar_label(e), e.path);
    }
    format!("{}  [LMB] show it", sidebar_label(e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser_tags::Store;

    fn all_tags() -> Vec<TagCount> {
        let mut s = Store::default();
        s.add(&["a.wav".into(), "b.wav".into(), "c.wav".into()], "Drums/Kick, 808");
        s.add(&["d.wav".into()], "Drums/Snare");
        s.add(&["e.wav".into()], "Drums");
        s.all()
    }

    fn measure(text: &str) -> i32 {
        text.chars().count() as i32 * 10
    }

    #[test]
    fn tab_icons_are_the_six_vectors() {
        assert!(matches!(tab_icon(Tab::All), TabIcon::Waveform { bars } if bars.len() == 5 && bars[2] == (0.50, 0.40)));
        let sheets = tab_icon(Tab::Project);
        assert!(matches!(sheets, TabIcon::Sheets { back, .. } if back == (RectF { x: 0.18, y: 0.12, width: 0.46, height: 0.66 })));
        assert!(matches!(tab_icon(Tab::Plugins), TabIcon::Plug { prong_ys: [0.34, 0.66], .. }));
        assert!(matches!(tab_icon(Tab::Presets), TabIcon::Globe { inset: 0.12, meridian_w: 0.46, .. }));
        assert!(matches!(tab_icon(Tab::Sounds), TabIcon::Cloud { lobes, .. } if lobes.len() == 3));
        assert!(matches!(tab_icon(Tab::Starred), TabIcon::Star { y_offset: 0.03, inner: 0.20, outer: 0.44 }));
        assert_eq!(row_star(true), (0.22, 0.50, true));
        assert_eq!(row_star(false), (0.22, 0.50, false));
    }

    #[test]
    fn tags_button_states_and_actions() {
        assert_eq!(TAGS_BUTTON_WIDTH, 40);
        assert_eq!(tags_button_state(false, false), (false, "textSecondary"));
        assert_eq!(tags_button_state(true, false), (true, "textPrimary"));
        assert_eq!(tags_button_state(false, true), (true, "accentHover"));
        assert_eq!(tags_button_action(true), TagsButtonAction::EditTags);
        assert_eq!(tags_button_action(false), TagsButtonAction::TogglePanel);
        assert!(TAGS_BUTTON_HINT.contains("edit tags"));
    }

    #[test]
    fn tags_panel_chips_wrap_and_tree_flattens() {
        let layout = tags_panel_layout(200, &all_tags(), false, &[], measure);
        let tags: Vec<(&str, &str, i32, i32)> =
            layout.chips.iter().map(|c| (c.text.as_str(), c.tag.as_str(), c.count, c.depth)).collect();
        assert_eq!(
            tags,
            [
                ("Any", "", 0, 0),
                ("All", "", 0, 0),
                ("808", "808", 3, 0),
                ("Drums \u{203a}", "Drums", 1, 0),
                ("Kick", "Drums/Kick", 3, 1),
                ("Snare", "Drums/Snare", 1, 1),
            ]
        );
        assert_eq!(layout.chips[2].box_, RectI::new(98, 4, 42, 18));
        // "Drums ›" (82 px) no longer fits beside 808: it wraps, Kick follows it, Snare wraps again
        assert_eq!(layout.chips[3].box_, RectI::new(4, 25, 82, 18));
        assert_eq!(layout.chips[4].box_, RectI::new(89, 25, 52, 18));
        assert_eq!(layout.chips[5].box_, RectI::new(4, 46, 62, 18));
        assert_eq!(layout.rows_used, 3);
        assert_eq!(tags_panel_height(layout.rows_used), 8 + 3 * 21 - 3);
        assert!(tags_panel_empty_note(&layout).is_none());
    }

    #[test]
    fn tags_panel_simple_puts_picked_first_and_caps_rows() {
        let layout = tags_panel_layout(200, &all_tags(), true, &["Drums/Kick".into()], measure);
        let tags: Vec<&str> = layout.chips.iter().map(|c| c.tag.as_str()).collect();
        assert_eq!(tags, ["", "", "Drums/Kick", "808", "Drums", "Drums/Snare"]);
        assert_eq!(rows_allowed(true), 9);

        // a narrow panel: the chips that no longer fit in the allowed rows are dropped, not squeezed
        let narrow = tags_panel_layout(90, &all_tags(), false, &[], measure);
        assert_eq!(narrow.rows_used, MAX_ROWS);
        assert_eq!(tags_panel_height(narrow.rows_used), 8 + 4 * 21 - 3);
        assert!(narrow.chips.len() < 6);
    }

    #[test]
    fn tags_panel_empty_note_mouse_and_hints() {
        let empty = tags_panel_layout(200, &[], false, &[], measure);
        assert_eq!(empty.chips.len(), 2);
        let (note, x) = tags_panel_empty_note(&empty).unwrap();
        assert!(note.starts_with("No tags yet"));
        assert_eq!(x, empty.last_x + 6);

        let layout = tags_panel_layout(200, &all_tags(), false, &[], measure);
        let any = layout.chips[0].box_;
        let all = layout.chips[1].box_;
        let kick = layout.chips[4].box_;
        assert_eq!(tags_panel_mouse_down(&layout, any.x + 1, any.y + 1, false), TagsPanelAction::SetMatch(Match::Any));
        assert_eq!(tags_panel_mouse_down(&layout, all.x + 1, all.y + 1, true), TagsPanelAction::SetMatch(Match::All));
        assert_eq!(
            tags_panel_mouse_down(&layout, kick.x + 1, kick.y + 1, false),
            TagsPanelAction::ToggleTag("Drums/Kick".into())
        );
        assert_eq!(
            tags_panel_mouse_down(&layout, kick.x + 1, kick.y + 1, true),
            TagsPanelAction::TagMenu("Drums/Kick".into())
        );
        assert_eq!(tags_panel_mouse_down(&layout, 199, 199, true), TagsPanelAction::EditTags);
        assert_eq!(tags_panel_mouse_down(&layout, 199, 199, false), TagsPanelAction::None);

        assert_eq!(tags_panel_hint(&layout, any.x + 1, any.y + 1).0, "Any: show items with any of the picked tags");
        let (hint, count, menu) = tags_panel_hint(&layout, kick.x + 1, kick.y + 1);
        assert!(hint.contains("Drums/Kick") && count == Some(3) && menu);
        assert_eq!(tags_panel_hint(&layout, 199, 199).0, "Tags: pick tags to filter the list  [RMB] edit tags");

        assert_eq!(toggle_picked(&["a".into()], "A"), Vec::<String>::new());
        assert_eq!(toggle_picked(&[], "Drums/Kick"), vec!["Drums/Kick".to_string()]);
        assert!(tag_is_picked(&["drums".into()], "Drums"));
    }

    fn entry(group: Group, category: Category, label: &str) -> Entry {
        Entry { group, category, label: label.to_string(), available: true, path: String::new(), collection: -1 }
    }

    #[test]
    fn live_sidebar_tops_labels_icons_hints() {
        let mut fav = entry(Group::Collections, Category::Collection, "Favorites");
        fav.collection = 0;
        let grooves = Entry { available: false, ..entry(Group::Library, Category::Grooves, "Grooves") };
        let folder = Entry { path: "/home/u/Music".into(), ..entry(Group::Places, Category::Folder, "Music") };
        let entries = vec![
            fav.clone(),
            entry(Group::Collections, Category::Collection, "Blue"),
            entry(Group::Library, Category::All, "All"),
            grooves,
            folder.clone(),
            entry(Group::Places, Category::AddFolder, "Add Folder..."),
        ];
        let (tops, height) = sidebar_tops(&entries);
        // 22 (heading) + 19 + 19, then a heading before Library: 60 + 22 = 82, two rows, heading Places: 82+38+22 = 142
        assert_eq!(tops, [22, 41, 82, 101, 142, 161]);
        assert_eq!(height, 161 + 19 + 6);
        assert_eq!(sidebar_entry_at(&tops, 0), None);
        assert_eq!(sidebar_entry_at(&tops, 41 + 18), Some(1));
        assert_eq!(sidebar_group_title(Group::Library), "Library");

        assert!(sidebar_is_selected(&fav, &fav));
        assert!(!sidebar_is_selected(&folder, &fav));
        assert_eq!(sidebar_label(&folder), "Music");
        assert_eq!(sidebar_label(&entries[2]), "All");
        assert_eq!(sidebar_icon(Category::Drums), "drumBrush");
        assert_eq!(sidebar_icon(Category::Collection), "none");
        assert_eq!(sidebar_icon(Category::AddFolder), "plus");

        assert_eq!(sidebar_mouse_down(&entries, &tops, 25, false), SidebarAction::ShowEntry(fav.clone()));
        assert_eq!(sidebar_mouse_down(&entries, &tops, 25, true), SidebarAction::CollectionMenu(fav));
        assert_eq!(sidebar_mouse_down(&entries, &tops, 105, false), SidebarAction::None, "unavailable");
        assert_eq!(sidebar_mouse_down(&entries, &tops, 5, false), SidebarAction::None);

        assert_eq!(sidebar_hint(&entries, &tops, 5), "Browser sidebar: Collections, Library and Places; the list beside it shows what you pick");
        assert_eq!(sidebar_hint(&entries, &tops, 105), "Grooves: the Groove Pool under the clip grid holds them");
        assert_eq!(sidebar_hint(&entries, &tops, 145), "Music: /home/u/Music  [LMB] show it");
        assert_eq!(sidebar_hint(&entries, &tops, 165), "Add a folder to the Browser's places");
        assert_eq!(sidebar_hint(&entries, &tops, 85), "All  [LMB] show it");
    }
}
