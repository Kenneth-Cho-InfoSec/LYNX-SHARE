//! Port of `src/core/FlTrackMenus.h`: the fixed parts of FL 2026's menus as data (the UI builds its menus from
//! them). Tests from `tests/FlPl190dxTests.inc`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Item,
    Caption,
    Separator,
    Submenu,
    List,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub text: String,
    /// FL's Default item (drawn bold).
    pub is_default: bool,
}

impl Entry {
    pub fn item(text: &str, is_default: bool) -> Self {
        Self { kind: Kind::Item, text: text.to_string(), is_default }
    }
    pub fn of(kind: Kind, text: &str) -> Self {
        Self { kind, text: text.to_string(), is_default: false }
    }
}

/// Tools › One-click audio recording (OneClickRecMenu).
pub fn one_click_recording() -> Vec<Entry> {
    vec![
        Entry::of(Kind::Caption, "I want to record audio..."),
        Entry::item("Into Edison audio editor/recorder", true),
        Entry::item("Into playlist as an audio clip", false),
    ]
}

/// The audio clip menu's Automate › (Panning Tag 0, Volume Tag 1 = Default).
pub fn automate() -> Vec<Entry> {
    vec![Entry::item("Panning", false), Entry::item("Volume", true)]
}

/// The Playlist's "+" menu (AddInstrumentMenu); `generators` is FL's generator list entry.
pub fn add_track() -> Vec<Entry> {
    vec![
        Entry::of(Kind::Caption, "Audio track"),
        Entry::item("Add audio track", true),
        Entry::of(Kind::Caption, "Instrument track"),
        Entry::item("More plugins...", false),
        Entry::of(Kind::Separator, ""),
        Entry::of(Kind::List, "generators"),
    ]
}

/// Track mode › Instrument track › (EEPLTrackModeInstrMenu).
pub fn instrument_track() -> Vec<Entry> {
    vec![
        Entry::of(Kind::Submenu, "Use existing channel"),
        Entry::of(Kind::Separator, ""),
        Entry::item("More plugins...", true),
        Entry::of(Kind::Separator, ""),
        Entry::of(Kind::List, "generators"),
    ]
}

/// The Channel rack menu's item (LineAssignInstrTrackMenu).
pub fn assign_instrument_track_text(has_instrument_track: bool) -> &'static str {
    if has_instrument_track { "Unassign from instrument track" } else { "Assign to new instrument track" }
}

/// Mixer › Disk recording › Options, FL's order (RecordingMenu).
pub fn disk_recording_options() -> Vec<&'static str> {
    vec![
        "Auto-unarm",
        "Auto-create audio clip",
        "Latency compensation",
        "Ignore silent takes",
        "Auto name playlist tracks",
        "Group loop recorded takes",
        "Apply track level and mute when recording",
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e.kind {
                Kind::Separator => "-".to_string(),
                Kind::Caption => format!("[{}]", e.text),
                Kind::Submenu => format!("{} >", e.text),
                Kind::List => format!("<{}>", e.text),
                Kind::Item => {
                    if e.is_default {
                        format!("{} (default)", e.text)
                    } else {
                        e.text.clone()
                    }
                }
            })
            .collect()
    }

    #[test]
    fn menu_models_are_fls() {
        assert_eq!(
            texts(&one_click_recording()),
            vec!["[I want to record audio...]", "Into Edison audio editor/recorder (default)", "Into playlist as an audio clip"]
        );
        assert_eq!(texts(&automate()), vec!["Panning", "Volume (default)"]);
        assert_eq!(
            texts(&add_track()),
            vec!["[Audio track]", "Add audio track (default)", "[Instrument track]", "More plugins...", "-", "<generators>"]
        );
        assert_eq!(
            texts(&instrument_track()),
            vec!["Use existing channel >", "-", "More plugins... (default)", "-", "<generators>"]
        );
        assert_eq!(assign_instrument_track_text(false), "Assign to new instrument track");
        assert_eq!(assign_instrument_track_text(true), "Unassign from instrument track");
        let options = disk_recording_options();
        assert!(options.len() == 7 && options[1] == "Auto-create audio clip" && options[2] == "Latency compensation");
    }
}
