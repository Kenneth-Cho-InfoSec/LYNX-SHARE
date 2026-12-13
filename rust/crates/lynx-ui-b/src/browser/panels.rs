//! The Browser's collection and tag panel widgets as data (`src/ui/BrowserTagsLive.inc`'s `TagsPanel` and the
//! Live sidebar's Collections): the chip layout (Any / All first, the tag tree flattened, wrapped rows), the
//! clicks on them and their painting. The JUCE components stay the host.

use crate::geom::Rect;
use crate::render::RenderHost;

use super::collections::{self, Store as CollectionStore};
use super::tags::{self, Match, Store as TagStore, TagCount};

pub const CHIP_HEIGHT: i32 = 18;
pub const CHIP_GAP: i32 = 3;
pub const CHIP_PAD: i32 = 4;
pub const MAX_ROWS: i32 = 4;
pub const SIMPLE_MAX_ROWS: i32 = 9;

/// The tags panel's state: shown or not, Any / All, and the picked tags filtering the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagsPanel {
    pub shown: bool,
    pub match_: Match,
    pub picked: Vec<String>,
}

impl Default for TagsPanel {
    fn default() -> Self {
        Self { shown: false, match_: Match::Any, picked: Vec::new() }
    }
}

impl TagsPanel {
    /// The TAGS button: left click toggles the panel, right click edits the tags.
    pub fn toggle_button(&mut self, popup: bool) -> PanelAction {
        if popup {
            PanelAction::EditTags
        } else {
            self.shown = !self.shown;
            PanelAction::ShowChanged(self.shown)
        }
    }

    pub fn is_picked(&self, tag: &str) -> bool {
        let k = TagStore::key(tag);
        self.picked.iter().any(|t| TagStore::key(t) == k)
    }

    /// Picks or unpicks a tag for the filter.
    pub fn toggle_pick(&mut self, tag: &str) {
        let k = TagStore::key(tag);
        if let Some(at) = self.picked.iter().position(|t| TagStore::key(t) == k) {
            self.picked.remove(at);
        } else {
            self.picked.push(tag.to_string());
        }
    }

    /// The picked tags after a rename in the store (the panel menu's Rename).
    pub fn renamed(&mut self, from: &str, to: &str) {
        let k = TagStore::key(from);
        for t in &mut self.picked {
            if TagStore::key(t) == k {
                *t = tags::clean_tag(to);
            }
        }
    }

    pub fn unpicked(&mut self, tag: &str) {
        let k = TagStore::key(tag);
        self.picked.retain(|t| TagStore::key(t) != k);
    }

    /// The items passing the panel's filter (none picked: none, as `Store::filter`).
    pub fn filtered(&self, store: &TagStore) -> Vec<String> {
        let picked: Vec<&str> = self.picked.iter().map(String::as_str).collect();
        store.filter(&picked, self.match_)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKind {
    Any,
    All,
    Tag,
}

/// One chip of the tags panel: its text, painted box, tag path and tree depth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub kind: ChipKind,
    pub tag: String,
    pub text: String,
    pub items: i32,
    pub depth: i32,
    pub box_: Rect,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelAction {
    ShowChanged(bool),
    SetMatch(Match),
    ToggleTag(String),
    EditTags,
    TagMenu(String),
}

/// The flattened tag tree in panel order (depth-first, as the C++ walk).
fn flatten(nodes: &[tags::TagNode], depth: i32, out: &mut Vec<(tags::TagNode, i32)>) {
    for n in nodes {
        out.push((n.clone(), depth));
        flatten(&n.children, depth + 1, out);
    }
}

/// Lays out the panel's chips at `width` (Any, All, then the tags; in the Simple layout the picked tags come
/// first). `text_width` is the host font's measure, as the C++ `GlyphArrangement` width.
pub fn layout_chips(panel: &TagsPanel, all: &[TagCount], width: i32, simple_layout: bool, text_width: impl Fn(&str) -> i32) -> Vec<Chip> {
    let rows_allowed = if simple_layout { SIMPLE_MAX_ROWS } else { MAX_ROWS };
    let mut chips = Vec::new();
    let mut rows_used = 1;
    let (mut x, mut y) = (CHIP_PAD, CHIP_PAD);
    let mut place = |kind: ChipKind, tag: &str, text: String, items: i32, depth: i32, chips: &mut Vec<Chip>, x: &mut i32, y: &mut i32, rows_used: &mut i32| {
        let w = (text_width(&text) + 12).min((width - 2 * CHIP_PAD).max(20));
        if *x > CHIP_PAD && *x + w > width - CHIP_PAD {
            if *rows_used == rows_allowed {
                return;
            }
            *rows_used += 1;
            *x = CHIP_PAD;
            *y += CHIP_HEIGHT + CHIP_GAP;
        }
        chips.push(Chip { kind, tag: tag.into(), text, items, depth, box_: Rect::new(*x, *y, w, CHIP_HEIGHT) });
        *x += w + CHIP_GAP;
    };
    place(ChipKind::Any, "", "Any".into(), 0, 0, &mut chips, &mut x, &mut y, &mut rows_used);
    place(ChipKind::All, "", "All".into(), 0, 0, &mut chips, &mut x, &mut y, &mut rows_used);
    x += 4;
    let mut order = Vec::new();
    flatten(&tags::tag_tree(all), 0, &mut order);
    for pass in 0..2 {
        for (node, depth) in &order {
            if simple_layout && (pass == 0) != panel.is_picked(&node.path) {
                continue;
            }
            let mut text = node.name.clone();
            if !node.children.is_empty() {
                text += " ›";
            }
            place(ChipKind::Tag, &node.path, text, node.items, *depth, &mut chips, &mut x, &mut y, &mut rows_used);
        }
    }
    chips
}

/// The height the panel needs at `width`.
pub fn panel_height(chips: &[Chip]) -> i32 {
    let rows = chips.iter().map(|c| c.box_.y).max().map(|y| (y - CHIP_PAD) / (CHIP_HEIGHT + CHIP_GAP) + 1).unwrap_or(1);
    2 * CHIP_PAD + rows * (CHIP_HEIGHT + CHIP_GAP) - CHIP_GAP
}

/// A click on the panel: Any / All set the match, a tag (left) toggles its pick, (right) opens its menu.
pub fn press_chip(panel: &mut TagsPanel, chips: &[Chip], x: i32, y: i32, popup: bool) -> Option<PanelAction> {
    for chip in chips {
        if !chip.box_.contains(x, y) {
            continue;
        }
        return Some(match chip.kind {
            ChipKind::Any => {
                panel.match_ = Match::Any;
                PanelAction::SetMatch(Match::Any)
            }
            ChipKind::All => {
                panel.match_ = Match::All;
                PanelAction::SetMatch(Match::All)
            }
            ChipKind::Tag if popup => PanelAction::TagMenu(chip.tag.clone()),
            ChipKind::Tag => {
                panel.toggle_pick(&chip.tag);
                PanelAction::ToggleTag(chip.tag.clone())
            }
        });
    }
    if popup { Some(PanelAction::EditTags) } else { None }
}

/// The hint text for a point on the panel (C++ `TagsPanel::hintAt`); the count rides along for a tag.
pub fn chip_hint(panel: &TagsPanel, chips: &[Chip], x: i32, y: i32) -> (String, i32) {
    for chip in chips {
        if !chip.box_.contains(x, y) {
            continue;
        }
        return match chip.kind {
            ChipKind::Any => ("Any: show items with any of the picked tags".into(), 0),
            ChipKind::All => ("All: show only items with all the picked tags".into(), 0),
            ChipKind::Tag => (format!("Tag \"{}\": [LMB] pick / unpick it to filter the list  [RMB] rename or delete", chip.tag), chip.items),
        };
    }
    ("Tags: pick tags to filter the list  [RMB] edit tags".into(), 0)
}

/// Paints the panel: a chip in the accent when picked / the active match, darker with depth, text centred.
pub fn paint_tags(host: &mut dyn RenderHost, panel: &TagsPanel, chips: &[Chip], width: i32, accent: u32, resting: u32, deep: u32, text_argb: u32) {
    let h = panel_height(chips);
    host.fill_rect(Rect::new(0, 0, width, h), 0xff202020);
    for chip in chips {
        let on = match chip.kind {
            ChipKind::Any => panel.match_ == Match::Any,
            ChipKind::All => panel.match_ == Match::All,
            ChipKind::Tag => panel.is_picked(&chip.tag),
        };
        host.fill_rect(chip.box_, if on { accent } else if chip.depth > 0 { deep } else { resting });
        host.draw_text(chip.box_.x + 6, chip.box_.y + CHIP_HEIGHT / 2, &chip.text, text_argb);
    }
    if chips.len() <= 2 {
        host.draw_text(CHIP_PAD + 6, CHIP_PAD + CHIP_HEIGHT / 2, "No tags yet: right-click a file > Add tag...", 0xff888888);
    }
}

// --- the collections list (the STARRED tab's headings / Live's sidebar) ---

/// One collection row of the panel / sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionRow {
    pub collection: i32,
    pub name: String,
    pub colour: u32,
    pub items: i32,
    pub selected: bool,
}

pub const COLLECTION_ROW_HEIGHT: i32 = 19;

/// The shown collections in order, with the selected one marked (Live calls unrenamed Starred "Favorites").
pub fn collection_rows(store: &CollectionStore, selected: i32, live_layout: bool) -> Vec<CollectionRow> {
    store
        .shown()
        .iter()
        .map(|&c| CollectionRow {
            collection: c,
            name: if live_layout && c == 0 && !store.has_own_name(0) { "Favorites".into() } else { store.name(c) },
            colour: collections::colour_argb(c),
            items: store.count_of(c),
            selected: c == selected,
        })
        .collect()
}

/// The collection heading's menu as data (C++ Live sidebar / STARRED heading): (label, enabled, action).
pub fn collection_menu(store: &CollectionStore, collection: i32) -> Vec<(String, bool, &'static str)> {
    if !CollectionStore::valid(collection) {
        return Vec::new();
    }
    vec![
        ("Rename...".into(), true, "rename"),
        ("Hide this collection".into(), collection != 0 || store.shown().len() > 1, "hide"),
        ("Show / hide collections…".into(), true, "show"),
    ]
}

/// Paints the collection rows: the colour square, the name, the selected row lit.
pub fn paint_collections(host: &mut dyn RenderHost, rows: &[CollectionRow], width: i32, selected_argb: u32, text_argb: u32) {
    for (i, row) in rows.iter().enumerate() {
        let y = i as i32 * COLLECTION_ROW_HEIGHT;
        if row.selected {
            host.fill_rect(Rect::new(0, y, width, COLLECTION_ROW_HEIGHT), selected_argb);
        }
        host.fill_rect(Rect::new(8, y + 5, 9, 9), row.colour);
        let label = if row.items > 0 { format!("{} ({})", row.name, row.items) } else { row.name.clone() };
        host.draw_text(22, y + COLLECTION_ROW_HEIGHT / 2, &label, text_argb);
    }
}

/// The row under `y` in the collections list.
pub fn collection_at(y: i32, rows: &[CollectionRow]) -> Option<i32> {
    if y < 0 {
        return None;
    }
    rows.get((y / COLLECTION_ROW_HEIGHT) as usize).map(|r| r.collection)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::DisplayList;

    fn tags() -> TagStore {
        let mut s = TagStore::default();
        s.add(&["/a.wav"], "Drums/Kick,808");
        s.add(&["/b.wav"], "Drums,808");
        s.add(&["/c.wav"], "Bass");
        s
    }

    #[test]
    fn chips_layout_any_all_tree_and_wrap() {
        let s = tags();
        let panel = TagsPanel::default();
        let chips = layout_chips(&panel, &s.all(), 120, false, |t| t.len() as i32 * 7);
        assert_eq!((chips[0].kind, chips[0].text.as_str()), (ChipKind::Any, "Any"));
        assert_eq!(chips[1].kind, ChipKind::All);
        // the tree flattened depth-first, a group carrying " ›" and its child under it
        let texts: Vec<&str> = chips.iter().map(|c| c.text.as_str()).collect();
        assert!(texts.contains(&"Drums ›") && texts.contains(&"Kick"));
        let kick = chips.iter().find(|c| c.tag == "Drums/Kick").unwrap();
        assert_eq!((kick.depth, kick.items), (1, 1));
        let drums = chips.iter().find(|c| c.tag == "Drums").unwrap();
        assert_eq!(drums.items, 1);
        assert!(panel_height(&chips) > CHIP_HEIGHT);
        // narrow width wraps onto more rows, capped at the row allowance
        let narrow = layout_chips(&panel, &s.all(), 60, false, |t| t.len() as i32 * 7);
        let max_row = narrow.iter().map(|c| c.box_.y).max().unwrap();
        assert!((max_row - CHIP_PAD) / (CHIP_HEIGHT + CHIP_GAP) + 1 <= MAX_ROWS);
    }

    #[test]
    fn presses_pick_tags_set_match_and_open_menus() {
        let s = tags();
        let mut panel = TagsPanel::default();
        let chips = layout_chips(&panel, &s.all(), 400, false, |t| t.len() as i32 * 7);
        let at = |c: &Chip| (c.box_.x + 1, c.box_.y + 1);
        let (x, y) = at(&chips[1]);
        assert_eq!(press_chip(&mut panel, &chips, x, y, false), Some(PanelAction::SetMatch(Match::All)));
        assert_eq!(panel.match_, Match::All);
        let kick = chips.iter().find(|c| c.tag == "Drums/Kick").unwrap().clone();
        let (x, y) = at(&kick);
        assert_eq!(press_chip(&mut panel, &chips, x, y, false), Some(PanelAction::ToggleTag("Drums/Kick".into())));
        assert!(panel.is_picked("drums/kick"));
        assert_eq!(panel.filtered(&s), vec!["/a.wav".to_string()]);
        assert_eq!(press_chip(&mut panel, &chips, x, y, true), Some(PanelAction::TagMenu("Drums/Kick".into())));
        assert_eq!(press_chip(&mut panel, &chips, 999, 999, true), Some(PanelAction::EditTags));
        assert_eq!(press_chip(&mut panel, &chips, 999, 999, false), None);
        // a rename in the store follows the pick; a delete unpicks it
        panel.renamed("Drums/Kick", "Drums/Snare");
        assert!(panel.is_picked("Drums/Snare"));
        panel.unpicked("drums/snare");
        assert!(panel.picked.is_empty());
        let (hint, count) = chip_hint(&panel, &chips, x, y);
        assert!(hint.contains("Drums/Kick") && count == 1);
        assert!(chip_hint(&panel, &chips, 999, 999).0.contains("edit tags"));
    }

    #[test]
    fn simple_layout_puts_picked_tags_first_and_the_button_toggles() {
        let s = tags();
        let mut panel = TagsPanel { picked: vec!["Bass".into()], ..Default::default() };
        let chips = layout_chips(&panel, &s.all(), 400, true, |t| t.len() as i32 * 7);
        assert_eq!(chips[2].tag, "Bass"); // picked first, ahead of the rest of the tree
        assert_eq!(panel.toggle_button(false), PanelAction::ShowChanged(true));
        assert!(panel.shown);
        assert_eq!(panel.toggle_button(true), PanelAction::EditTags);
    }

    #[test]
    fn painting_and_collections_rows() {
        let s = tags();
        let panel = TagsPanel { picked: vec!["808".into()], ..Default::default() };
        let chips = layout_chips(&panel, &s.all(), 400, false, |t| t.len() as i32 * 7);
        let mut list = DisplayList::new(7);
        paint_tags(&mut list, &panel, &chips, 400, 0xff3366ff, 0xff363636, 0xff2c2c2c, 0xffffffff);
        assert!(list.commands.iter().any(|c| matches!(c, crate::render::Draw::FillRect(_, 0xff3366ff))));
        assert!(list.commands.iter().any(|c| matches!(c, crate::render::Draw::Text { text, .. } if text == "Any")));

        let mut store = CollectionStore::default();
        store.label("/a.wav", 0, true);
        store.label("/b.wav", 4, true);
        let rows = collection_rows(&store, 4, true);
        assert_eq!(rows[0].name, "Favorites"); // Live's name for unrenamed Starred
        assert_eq!((rows[1].collection, rows[1].items, rows[1].selected), (4, 1, true));
        assert_eq!(collection_rows(&store, 0, false)[0].name, "Starred");
        assert_eq!(collection_at(1, &rows), Some(0));
        assert_eq!(collection_at(COLLECTION_ROW_HEIGHT + 1, &rows), Some(4));
        assert_eq!(collection_at(-1, &rows), None);
        let menu = collection_menu(&store, 0);
        assert_eq!(menu[0].2, "rename");
        assert!(menu[1].1); // two shown: Starred may hide
        assert!(!collection_menu(&CollectionStore::default(), 0)[1].1); // the only shown one may not
        let mut list = DisplayList::new(7);
        paint_collections(&mut list, &rows, 200, 0xff637e86, 0xffffffff);
        assert!(list.commands.iter().any(|c| matches!(c, crate::render::Draw::FillRect(_, a) if *a == collections::colour_argb(4))));
        assert!(list.commands.iter().any(|c| matches!(c, crate::render::Draw::Text { text, .. } if text.contains("Blue (1)"))));
    }
}
