//! The toolbar's "»" overflow (`src/ui/ToolbarOverflow.inc`): what its button says, and how its menu is
//! grouped. Port of the pure decisions of `MainComponent::placeOverflowButton`, `makeToolbarOverflowMenu`
//! and `addOverflowItem`. The real controls the menu hosts (tempo, time, knobs, menus) stay host glue.

use crate::toolbar_layout::{group_name, group_of, item_name, Group, Item, ITEMS};

/// One entry of the overflow menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverflowEntry {
    pub item: Item,
    /// The C++ menu text (translated by the host); the dynamic suffixes (": Pattern") are added there.
    pub label: &'static str,
    pub kind: OverflowKind,
}

/// How `addOverflowItem` builds an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverflowKind {
    /// Pattern and Song as two ticked rows.
    PatternSongPair,
    /// A live toolbar control (a fresh widget of the same kind).
    Widget(OverflowWidget),
    /// An entry with a submenu.
    SubMenu(OverflowSubMenu),
    /// A plain icon row (a button, a toggle or a menu opener).
    IconItem,
    /// The default branch: the item's own button, ticked and enabled as it is.
    ToggleItem,
}

/// The live controls the overflow hosts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverflowWidget {
    Tempo,
    Time,
    SongPosition,
    Master,
    Link,
}

/// The submenus the overflow hosts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverflowSubMenu {
    RecordOptions,
    Snap,
    Patterns,
    PatternOptions,
    PinnedActions,
}

/// One row of the overflow menu, in C++ order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverflowMenuRow {
    /// A section header with the group's name.
    Section(Group),
    Entry(OverflowEntry),
    Separator,
    /// "Customize toolbar...".
    Customize,
}

/// How one overflow item shows in the menu (`addOverflowItem`'s switch).
pub fn overflow_entry(item: Item) -> OverflowEntry {
    use Item::*;
    let kind = match item {
        PatternSong => OverflowKind::PatternSongPair,
        Tempo => OverflowKind::Widget(OverflowWidget::Tempo),
        Time => OverflowKind::Widget(OverflowWidget::Time),
        SongPosition => OverflowKind::Widget(OverflowWidget::SongPosition),
        MasterVolume | MasterPitch => OverflowKind::Widget(OverflowWidget::Master),
        Link => OverflowKind::Widget(OverflowWidget::Link),
        RecordMenu => OverflowKind::SubMenu(OverflowSubMenu::RecordOptions),
        Snap => OverflowKind::SubMenu(OverflowSubMenu::Snap),
        Pattern => OverflowKind::SubMenu(OverflowSubMenu::Patterns),
        PatternMenu => OverflowKind::SubMenu(OverflowSubMenu::PatternOptions),
        Pinned => OverflowKind::SubMenu(OverflowSubMenu::PinnedActions),
        MidiLight | Playlist | ChannelRack | PianoRoll | Mixer | Browser | PluginPicker | NewFile | Open | Save | ExportFile | Undo | Redo
        | Meters | Output | Chord | Key | Worktime => OverflowKind::IconItem,
        Play | Stop | Record | TapTempo | Metronome | WaitInput | CountIn | Blend | TypingPiano | LoopRecord | StepEdit | Punch | AudioEditor
        | Multilink => OverflowKind::ToggleItem,
    };
    OverflowEntry { item, label: item_name(item), kind }
}

/// The overflow list split into consecutive sections, as `makeToolbarOverflowMenu` adds a header whenever
/// the group changes.
pub fn overflow_sections(items: &[Item]) -> Vec<(Group, Vec<Item>)> {
    let mut out: Vec<(Group, Vec<Item>)> = Vec::new();
    for &item in items {
        let group = group_of(item);
        match out.last_mut() {
            Some((g, list)) if *g == group => list.push(item),
            _ => out.push((group, vec![item])),
        }
    }
    out
}

/// The names in the "»" button's hint (`placeOverflowButton`): a whole panel when every one of its items is
/// in the overflow, else each single switch's name; no name twice. The second time readout is added when the
/// toolbar had no room for it.
pub fn overflow_button_names(items: &[Item], secondary: bool) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut add = |name: String| {
        if !names.contains(&name) {
            names.push(name);
        }
    };
    for &item in items {
        let group = group_of(item);
        let in_overflow = items.iter().filter(|&&i| group_of(i) == group).count();
        let all = ITEMS.iter().filter(|&&i| group_of(i) == group).count();
        add(if in_overflow == all { group_name(group) } else { item_name(item) }.to_string());
    }
    if secondary {
        add("Second time readout (LYNX)".to_string());
    }
    names
}

/// The "»" button's hint text (`placeOverflowButton`).
pub fn overflow_button_tooltip(names: &[String]) -> String {
    format!(
        "More toolbar items: what this window size has no room for ({})",
        names.join(", ")
    )
}

/// The overflow menu (`makeToolbarOverflowMenu`): a header per section, its entries, then the second time
/// readout (its own Transport section) when it is in the overflow, a separator and "Customize toolbar...".
pub fn overflow_menu(items: &[Item], secondary: bool) -> Vec<OverflowMenuRow> {
    let mut rows = Vec::new();
    for (group, list) in overflow_sections(items) {
        rows.push(OverflowMenuRow::Section(group));
        for item in list {
            rows.push(OverflowMenuRow::Entry(overflow_entry(item)));
        }
    }
    if secondary {
        rows.push(OverflowMenuRow::Section(Group::Transport));
        rows.push(OverflowMenuRow::Entry(OverflowEntry {
            item: Item::Time,
            label: "Second time readout (LYNX)",
            kind: OverflowKind::Widget(OverflowWidget::Time),
        }));
    }
    rows.push(OverflowMenuRow::Separator);
    rows.push(OverflowMenuRow::Customize);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_follow_the_group_changes() {
        // tests/Toolbar190qgTests.inc: the overflow order is the toolbar order
        let items = [Item::TypingPiano, Item::MidiLight, Item::AudioEditor];
        let s = overflow_sections(&items);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0], (Group::Record, vec![Item::TypingPiano, Item::MidiLight]));
        assert_eq!(s[1], (Group::File, vec![Item::AudioEditor]));
        // a group returning later gets a new section (the C++ adds a header whenever the group changes)
        let back = [Item::TypingPiano, Item::AudioEditor, Item::Metronome];
        assert_eq!(overflow_sections(&back).iter().map(|(g, _)| *g).collect::<Vec<_>>(), vec![Group::Record, Group::File, Group::Record]);
        assert!(overflow_sections(&[]).is_empty());
    }

    #[test]
    fn button_names_are_whole_panels_or_single_switches() {
        // two of the Record panel's items: their own names
        let items = [Item::TypingPiano, Item::MidiLight, Item::AudioEditor];
        assert_eq!(
            overflow_button_names(&items, false),
            vec!["Typing keyboard to piano", "MIDI input activity", "Audio editor"]
        );
        // every File item in the overflow: the panel's name, once
        let all_file: Vec<Item> = ITEMS.iter().copied().filter(|i| group_of(*i) == Group::File).collect();
        assert_eq!(overflow_button_names(&all_file, false), vec!["File and undo"]);
        // a name is added once even when the list repeats it
        assert_eq!(overflow_button_names(&[Item::Tempo, Item::Tempo], false), vec!["Tempo"]);
        // the second time readout
        assert_eq!(
            overflow_button_names(&[Item::AudioEditor], true),
            vec!["Audio editor", "Second time readout (LYNX)"]
        );
        assert!(overflow_button_names(&[], false).is_empty());
    }

    #[test]
    fn button_tooltip_lists_the_names() {
        assert_eq!(
            overflow_button_tooltip(&["Snap".to_string(), "Output monitor".to_string()]),
            "More toolbar items: what this window size has no room for (Snap, Output monitor)"
        );
        assert_eq!(
            overflow_button_tooltip(&[]),
            "More toolbar items: what this window size has no room for ()"
        );
    }

    #[test]
    fn menu_rows_sections_entries_and_footer() {
        let rows = overflow_menu(&[Item::TypingPiano, Item::AudioEditor], false);
        assert_eq!(rows[0], OverflowMenuRow::Section(Group::Record));
        assert_eq!(rows[1], OverflowMenuRow::Entry(overflow_entry(Item::TypingPiano)));
        assert_eq!(rows[2], OverflowMenuRow::Section(Group::File));
        assert_eq!(rows[3], OverflowMenuRow::Entry(overflow_entry(Item::AudioEditor)));
        assert_eq!(rows[rows.len() - 2], OverflowMenuRow::Separator);
        assert_eq!(rows[rows.len() - 1], OverflowMenuRow::Customize);
        // the second readout gets its own Transport section before the separator
        let with_second = overflow_menu(&[], true);
        assert_eq!(
            with_second,
            vec![
                OverflowMenuRow::Section(Group::Transport),
                OverflowMenuRow::Entry(OverflowEntry {
                    item: Item::Time,
                    label: "Second time readout (LYNX)",
                    kind: OverflowKind::Widget(OverflowWidget::Time),
                }),
                OverflowMenuRow::Separator,
                OverflowMenuRow::Customize,
            ]
        );
    }

    #[test]
    fn every_item_has_the_cpp_kind() {
        use OverflowKind::*;
        for item in ITEMS {
            let kind = overflow_entry(item).kind;
            let expected = match item {
                Item::PatternSong => PatternSongPair,
                Item::Tempo | Item::Time | Item::SongPosition | Item::MasterVolume | Item::MasterPitch | Item::Link => {
                    Widget(match item {
                        Item::Tempo => OverflowWidget::Tempo,
                        Item::Time => OverflowWidget::Time,
                        Item::SongPosition => OverflowWidget::SongPosition,
                        Item::Link => OverflowWidget::Link,
                        _ => OverflowWidget::Master,
                    })
                }
                Item::RecordMenu => SubMenu(OverflowSubMenu::RecordOptions),
                Item::Snap => SubMenu(OverflowSubMenu::Snap),
                Item::Pattern => SubMenu(OverflowSubMenu::Patterns),
                Item::PatternMenu => SubMenu(OverflowSubMenu::PatternOptions),
                Item::Pinned => SubMenu(OverflowSubMenu::PinnedActions),
                Item::MidiLight | Item::Playlist | Item::ChannelRack | Item::PianoRoll | Item::Mixer | Item::Browser | Item::PluginPicker
                | Item::NewFile | Item::Open | Item::Save | Item::ExportFile | Item::Undo | Item::Redo | Item::Meters | Item::Output
                | Item::Chord | Item::Key | Item::Worktime => IconItem,
                _ => ToggleItem,
            };
            assert_eq!(kind, expected, "{item:?}");
            assert_eq!(overflow_entry(item).label, item_name(item));
        }
    }
}
