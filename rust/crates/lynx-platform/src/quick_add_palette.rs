//! The Quick-add palette's list model: the entries, the search filter (the query language of `core/SearchQuery.h`),
//! the selection and the key navigation between the instrument and effect lists. Port of the JUCE-free logic of
//! `src/ui/QuickAddPalette.cpp`; the list box and the window are host glue.

use crate::search_query;

/// One addable item. `action` is the id the host runs (it owns the engine call).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub detail: String,
    /// Its Plugin database key (a renamed one shows its new name).
    pub key: String,
    /// A copy at the top of the list: one of the plugins picked last (shown only while nothing is typed).
    pub recent: bool,
    pub action: String,
}

/// One list (instruments or effects) with its filter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryList {
    pub all: Vec<Entry>,
    pub shown: Vec<Entry>,
    pub selected: i32,
}

impl EntryList {
    pub fn new(all: Vec<Entry>) -> Self {
        Self { all, shown: Vec::new(), selected: -1 }
    }

    /// Narrows to the entries the query matches; a recent entry is skipped while something is typed.
    pub fn filter(&mut self, query: &str) {
        let q = search_query::parse(query);
        let typed = !query.trim().is_empty();
        self.shown = self
            .all
            .iter()
            .filter(|e| if e.recent { !typed } else { search_query::matches_query(&q, &format!("{} {}", e.name, e.detail)) })
            .cloned()
            .collect();
        self.selected = if self.shown.is_empty() { -1 } else { 0 };
    }

    pub fn choose_selected(&self) -> Option<&Entry> {
        if self.selected >= 0 && (self.selected as usize) < self.shown.len() {
            Some(&self.shown[self.selected as usize])
        } else {
            None
        }
    }

    pub fn move_selection(&mut self, delta: i32) {
        if self.shown.is_empty() {
            self.selected = -1;
            return;
        }
        let n = self.shown.len() as i32;
        self.selected = (self.selected + delta).rem_euclid(n);
    }
}

/// Which list has the keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Instruments,
    Effects,
}

/// What a key did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyAction {
    None,
    /// Adds the chosen entry (its action id).
    Add(String),
    SwitchList,
    Close,
}

/// The palette: both lists and the focus.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Palette {
    pub instruments: EntryList,
    pub effects: EntryList,
    pub focus: Focus,
    pub effects_only: bool,
}

impl Palette {
    pub fn new(instruments: Vec<Entry>, effects: Vec<Entry>, effects_only: bool) -> Self {
        Self {
            instruments: EntryList::new(instruments),
            effects: EntryList::new(effects),
            focus: if effects_only { Focus::Effects } else { Focus::Instruments },
            effects_only,
        }
    }

    pub fn filter(&mut self, query: &str) {
        self.instruments.filter(query);
        self.effects.filter(query);
    }

    fn focused(&self) -> &EntryList {
        match self.focus {
            Focus::Instruments => &self.instruments,
            Focus::Effects => &self.effects,
        }
    }

    fn focused_mut(&mut self) -> &mut EntryList {
        match self.focus {
            Focus::Instruments => &mut self.instruments,
            Focus::Effects => &mut self.effects,
        }
    }

    /// Enter adds the highlighted item, Up/Down move, Tab switches lists, Esc closes.
    pub fn key(&mut self, key: PaletteKey) -> KeyAction {
        match key {
            PaletteKey::Enter => match self.focused().choose_selected() {
                Some(e) => KeyAction::Add(e.action.clone()),
                None => KeyAction::None,
            },
            PaletteKey::Up => {
                self.focused_mut().move_selection(-1);
                KeyAction::None
            }
            PaletteKey::Down => {
                self.focused_mut().move_selection(1);
                KeyAction::None
            }
            PaletteKey::Tab => {
                if self.effects_only {
                    return KeyAction::None;
                }
                self.focus = match self.focus {
                    Focus::Instruments => Focus::Effects,
                    Focus::Effects => Focus::Instruments,
                };
                KeyAction::SwitchList
            }
            PaletteKey::Escape => KeyAction::Close,
        }
    }

    /// The hint under the palette.
    pub fn hint(&self) -> &'static str {
        if self.effects_only {
            "Enter adds the highlighted effect, Up/Down move, Esc closes"
        } else {
            "Enter adds the highlighted item, Up/Down move, Tab switches lists, Esc closes"
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteKey {
    Enter,
    Up,
    Down,
    Tab,
    Escape,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, detail: &str) -> Entry {
        Entry { name: name.into(), detail: detail.into(), key: format!("k:{name}"), action: format!("add:{name}"), recent: false }
    }

    fn lists() -> (Vec<Entry>, Vec<Entry>) {
        let instruments = vec![entry("Synth", "built-in"), entry("Bass", "built-in"), entry("Kick", "built-in drum")];
        let effects = vec![entry("Reverb", "built-in"), entry("Delay", "built-in"), entry("Compressor", "built-in")];
        (instruments, effects)
    }

    #[test]
    fn filtering_uses_the_query_language() {
        let (i, e) = lists();
        let mut list = EntryList::new(i);
        list.filter("");
        assert_eq!(list.shown.len(), 3);
        assert_eq!(list.selected, 0);
        list.filter("synth");
        assert_eq!(list.shown.len(), 1);
        list.filter("bass OR kick");
        assert_eq!(list.shown.len(), 2);
        list.filter("built-in -drum");
        assert_eq!(list.shown.len(), 2);
        list.filter("nothing");
        assert!(list.shown.is_empty() && list.selected == -1);
    }

    #[test]
    fn recents_show_only_while_nothing_is_typed() {
        let mut recent = entry("Reverb", "built-in");
        recent.recent = true;
        let mut list = EntryList::new(vec![recent, entry("Delay", "built-in"), entry("Reverb", "installed plugin")]);
        list.filter("");
        assert_eq!(list.shown.len(), 3);
        list.filter(" ");
        assert_eq!(list.shown.len(), 3); // blanks are not typing
        list.filter("reverb");
        assert_eq!(list.shown.len(), 1); // the real entry, not the recent copy
        assert!(!list.shown[0].recent);
    }

    #[test]
    fn selection_wraps_and_chooses() {
        let (i, _) = lists();
        let mut list = EntryList::new(i);
        list.filter("");
        list.move_selection(-1);
        assert_eq!(list.selected, 2);
        list.move_selection(1);
        assert_eq!(list.selected, 0);
        assert_eq!(list.choose_selected().unwrap().name, "Synth");
        list.filter("nothing");
        list.move_selection(1);
        assert_eq!(list.selected, -1);
        assert!(list.choose_selected().is_none());
    }

    #[test]
    fn keys_add_move_switch_and_close() {
        let (i, e) = lists();
        let mut p = Palette::new(i, e, false);
        p.filter("");
        assert_eq!(p.key(PaletteKey::Down), KeyAction::None);
        assert_eq!(p.key(PaletteKey::Enter), KeyAction::Add("add:Bass".into()));
        assert_eq!(p.key(PaletteKey::Tab), KeyAction::SwitchList);
        assert_eq!(p.focus, Focus::Effects);
        assert_eq!(p.key(PaletteKey::Enter), KeyAction::Add("add:Reverb".into()));
        assert_eq!(p.key(PaletteKey::Escape), KeyAction::Close);
        assert_eq!(p.hint(), "Enter adds the highlighted item, Up/Down move, Tab switches lists, Esc closes");
        // effects only: no switching
        let (i, e) = lists();
        let _ = e;
        let mut only = Palette::new(i, e, true);
        assert_eq!(only.focus, Focus::Effects);
        assert_eq!(only.key(PaletteKey::Tab), KeyAction::None);
        assert_eq!(only.hint(), "Enter adds the highlighted effect, Up/Down move, Esc closes");
    }
}
