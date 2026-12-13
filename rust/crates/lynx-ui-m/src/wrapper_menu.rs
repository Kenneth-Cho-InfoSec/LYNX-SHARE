//! Port of the menu model of `src/ui/WrapperMenu.h`: FL's plugin wrapper menu, the ▸ at the top left of a plugin or
//! channel window. The JUCE `PopupMenu` and the button's drawing are the host's.
//!
//! Every one of FL's items is listed in FL's order; an item the window can't do is shown greyed, never left out.

/// One menu entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Entry {
    Item(Item),
    Submenu(Submenu),
    Header(String),
    Separator,
    #[default]
    ColumnBreak,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    pub text: String,
    pub enabled: bool,
    pub ticked: bool,
    pub shortcut: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Submenu {
    pub text: String,
    pub entries: Vec<Entry>,
    pub enabled: bool,
}

/// A built menu.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    pub entries: Vec<Entry>,
}

impl Menu {
    pub fn item(&mut self, text: &str, enabled: bool, ticked: bool, shortcut: &str) {
        self.entries.push(Entry::Item(Item {
            text: text.into(),
            enabled,
            ticked,
            shortcut: shortcut.into(),
        }));
    }
    pub fn submenu(&mut self, text: &str, entries: Option<Menu>) {
        let enabled = entries.as_ref().is_some_and(|m| !m.entries.is_empty());
        self.entries.push(Entry::Submenu(Submenu {
            text: text.into(),
            entries: entries.map(|m| m.entries).unwrap_or_default(),
            enabled,
        }));
    }
    pub fn header(&mut self, text: &str) {
        self.entries.push(Entry::Header(text.into()));
    }
    pub fn separator(&mut self) {
        self.entries.push(Entry::Separator);
    }
    pub fn column_break(&mut self) {
        self.entries.push(Entry::ColumnBreak);
    }
}

/// What the window can do: `None` for an action it can't (the item is greyed), `Some(ticked)` for a toggle.
#[derive(Clone, Debug, Default)]
pub struct Spec {
    // first block
    pub piano_roll: bool,
    pub replace: Option<Menu>,
    pub remove: bool,
    // Presets
    pub presets: Option<Menu>,
    pub browse_presets: bool,
    pub save_preset_as: bool,
    pub add_to_database: bool,
    pub display_preset_name: Option<bool>,
    pub toggle_display_preset_name: bool,
    // Spare state
    pub store_spare: bool,
    pub flip_spare: bool,
    // Parameters
    pub link_all: bool,
    pub browse_parameters: bool,
    // CPU
    pub threaded: Option<bool>,
    pub smart_disable: Option<bool>,
    pub toggle_threaded: bool,
    pub toggle_smart_disable: bool,
    // the window
    pub thumbnail: bool,
    pub rename: bool,
    pub change_colour: Option<Menu>,
    pub random_colour: bool,
    pub change_icon: bool,
    pub scaling: Option<Menu>,
    pub detached: Option<bool>,
    pub toggle_detached: bool,
    pub help: bool,
    pub show_help: bool,
    // the Channel column (a channel's window only)
    pub channel: bool,
    pub save_channel_state: bool,
    pub browse_channel_states: bool,
    pub route_to_free_mixer_track: bool,
    pub sample: Option<Menu>,
    // LYNX's own items after FL's
    pub extra: Option<Menu>,
}

impl Spec {
    pub fn new() -> Self {
        Self { show_help: true, ..Default::default() }
    }
}

/// FL's wrapper menu for `s`.
pub fn build(s: &Spec) -> Menu {
    let mut m = Menu::default();
    m.item("Piano roll", s.piano_roll, false, "");
    m.submenu("Replace", s.replace.clone());
    m.item("Delete...", s.remove, false, "");

    m.header("Presets");
    m.submenu("Presets", s.presets.clone());
    m.item("Browse presets", s.browse_presets, false, "");
    m.item("Save preset as...", s.save_preset_as, false, "");
    m.item("Add to plugin database (flag as favorite)", s.add_to_database, false, "");
    m.item(
        "Display preset name in preset selector",
        s.toggle_display_preset_name,
        s.display_preset_name.unwrap_or(true),
        "",
    );

    m.header("Spare state");
    m.item("Store in spare state", s.store_spare, false, "");
    m.item("Flip with spare state", s.flip_spare, false, "");

    m.header("Parameters");
    m.item("Link all parameters...", s.link_all, false, "");
    m.item("Browse parameters", s.browse_parameters, false, "");

    m.header("CPU");
    m.item("Allow threaded processing", s.toggle_threaded, s.threaded.unwrap_or(false), "");
    m.item("Smart disable", s.toggle_smart_disable, s.smart_disable.unwrap_or(false), "");

    m.separator();
    m.item("Make editor thumbnail", s.thumbnail, false, "");
    m.item("Rename, color and icon...", s.rename, false, "F2");
    m.submenu("Change color...", s.change_colour.clone());
    m.item("Random color", s.random_colour, false, "");
    m.item("Change icon...", s.change_icon, false, "");

    m.separator();
    m.submenu("Scaling", s.scaling.clone());
    m.item("Detached", s.toggle_detached, s.detached.unwrap_or(false), "");
    if s.show_help {
        m.item("Help", s.help, false, "");
    }

    if let Some(extra) = &s.extra {
        if !extra.entries.is_empty() {
            m.separator();
            m.entries.extend(extra.entries.iter().cloned());
        }
    }

    if s.channel {
        m.column_break();
        m.header("Channel");
        m.item("Save channel state as...", s.save_channel_state, false, "");
        m.item("Browse channel states", s.browse_channel_states, false, "");
        m.separator();
        m.item("Route to free mixer track", s.route_to_free_mixer_track, false, "Ctrl+L");
        if s.sample.is_some() {
            m.submenu("Sample", s.sample.clone());
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(menu: &Menu) -> Vec<&str> {
        menu.entries
            .iter()
            .filter_map(|e| match e {
                Entry::Item(i) => Some(i.text.as_str()),
                Entry::Submenu(s) => Some(s.text.as_str()),
                Entry::Header(h) => Some(h.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_fl_item_is_listed_in_order() {
        let m = build(&Spec::new());
        assert_eq!(
            items(&m),
            [
                "Piano roll", "Replace", "Delete...", "Presets", "Presets", "Browse presets", "Save preset as...",
                "Add to plugin database (flag as favorite)", "Display preset name in preset selector", "Spare state",
                "Store in spare state", "Flip with spare state", "Parameters", "Link all parameters...",
                "Browse parameters", "CPU", "Allow threaded processing", "Smart disable", "Make editor thumbnail",
                "Rename, color and icon...", "Change color...", "Random color", "Change icon...", "Scaling", "Detached",
                "Help"
            ]
        );
    }

    #[test]
    fn an_action_the_window_cannot_do_is_greyed_not_left_out() {
        let m = build(&Spec::new());
        let Entry::Item(del) = &m.entries[2] else { panic!() };
        assert_eq!(del.text, "Delete...");
        assert!(!del.enabled);
        // a submenu with nothing in it is disabled
        let Entry::Submenu(replace) = &m.entries[1] else { panic!() };
        assert!(!replace.enabled && replace.entries.is_empty());
    }

    #[test]
    fn toggles_and_the_channel_column() {
        let mut s = Spec::new();
        s.threaded = Some(true);
        s.detached = Some(true);
        s.channel = true;
        s.sample = Some(Menu::default());
        s.extra = Some(Menu {
            entries: vec![Entry::Item(Item { text: "Pin on top...".into(), enabled: true, ..Default::default() })],
        });
        let m = build(&s);
        let find = |text: &str| {
            m.entries.iter().find_map(|e| match e {
                Entry::Item(i) if i.text == text => Some(i),
                _ => None,
            })
        };
        assert!(find("Allow threaded processing").unwrap().ticked);
        assert!(find("Detached").unwrap().ticked);
        // LYNX's own items come after FL's, under a line
        assert_eq!(find("Pin on top...").unwrap().text, "Pin on top...");
        // the Channel column starts with a column break
        let at = m.entries.iter().position(|e| *e == Entry::ColumnBreak).unwrap();
        assert_eq!(m.entries[at + 1], Entry::Header("Channel".into()));
        assert!(m.entries[at + 1..].iter().any(|e| matches!(e, Entry::Item(i) if i.shortcut == "Ctrl+L")));
        // the sample submenu is last in the Channel column
        assert!(matches!(m.entries.last(), Some(Entry::Submenu(s)) if s.text == "Sample"));
    }
}
