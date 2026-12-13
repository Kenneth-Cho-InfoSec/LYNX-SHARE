//! Port of `src/core/FlTrackMenus.h`: the fixed parts of FL Studio 2026's menus that round 190dx brought to LYNX.
//! JUCE-free menu models; the UI builds its menus from them.

/// One menu entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Item { text: String, is_default: bool },
    Caption(String),
    Separator,
    Submenu(String),
    /// A dynamic list slot (e.g. the generator list), named by kind.
    List(String),
}

impl Entry {
    fn item(text: &str, is_default: bool) -> Self {
        Self::Item { text: text.into(), is_default }
    }
    fn caption(text: &str) -> Self {
        Self::Caption(text.into())
    }
    fn submenu(text: &str) -> Self {
        Self::Submenu(text.into())
    }
    fn list(name: &str) -> Self {
        Self::List(name.into())
    }
}

/// Tools › One-click audio recording › (OneClickRecMenu [FORM], live 190cq)
pub fn one_click_recording() -> Vec<Entry> {
    vec![
        Entry::caption("I want to record audio..."),
        Entry::item("Into Edison audio editor/recorder", true),
        Entry::item("Into playlist as an audio clip", false),
    ]
}

/// The audio clip menu's Automate › (EEAUAutoMenu [FORM]: Panning Tag 0, Volume Tag 1 = Default)
pub fn automate() -> Vec<Entry> {
    vec![
        Entry::item("Panning", false),
        Entry::item("Volume", true),
    ]
}

/// The Playlist's "+" menu (AddInstrumentMenu [FORM]); `list` = FL's generator list
pub fn add_track() -> Vec<Entry> {
    vec![
        Entry::caption("Audio track"),
        Entry::item("Add audio track", true),
        Entry::caption("Instrument track"),
        Entry::item("More plugins...", false),
        Entry::Separator,
        Entry::list("generators"),
    ]
}

/// Track mode › Instrument track › (EEPLTrackModeInstrMenu [FORM])
pub fn instrument_track() -> Vec<Entry> {
    vec![
        Entry::submenu("Use existing channel"),
        Entry::Separator,
        Entry::item("More plugins...", true),
        Entry::Separator,
        Entry::list("generators"),
    ]
}

/// The Channel rack menu's item (LineAssignInstrTrackMenu; ChannelMenuPopup: Tag 1 text while the channel has one)
pub fn assign_instrument_track_text(has_instrument_track: bool) -> &'static str {
    if has_instrument_track {
        "Unassign from instrument track"
    } else {
        "Assign to new instrument track"
    }
}

/// Mixer › Disk recording › Options, FL's order (RecordingMenu [FORM]); LYNX lists the ones it has, in this order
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

    #[test]
    fn one_click_recording_model() {
        let m = one_click_recording();
        assert_eq!(m.len(), 3);
        assert_eq!(m[0], Entry::Caption("I want to record audio...".into()));
        assert_eq!(m[1], Entry::Item { text: "Into Edison audio editor/recorder".into(), is_default: true });
        assert_eq!(m[2], Entry::Item { text: "Into playlist as an audio clip".into(), is_default: false });
    }

    #[test]
    fn automate_volume_is_default() {
        let m = automate();
        assert_eq!(m, vec![
            Entry::Item { text: "Panning".into(), is_default: false },
            Entry::Item { text: "Volume".into(), is_default: true },
        ]);
    }

    #[test]
    fn add_track_structure() {
        let m = add_track();
        assert_eq!(m[0], Entry::Caption("Audio track".into()));
        assert_eq!(m[1], Entry::Item { text: "Add audio track".into(), is_default: true });
        assert_eq!(m[4], Entry::Separator);
        assert_eq!(m[5], Entry::List("generators".into()));
    }

    #[test]
    fn instrument_track_structure() {
        let m = instrument_track();
        assert_eq!(m[0], Entry::Submenu("Use existing channel".into()));
        assert_eq!(m[2], Entry::Item { text: "More plugins...".into(), is_default: true });
        assert_eq!(m[4], Entry::List("generators".into()));
    }

    #[test]
    fn assign_instrument_track_text_switches() {
        assert_eq!(assign_instrument_track_text(false), "Assign to new instrument track");
        assert_eq!(assign_instrument_track_text(true), "Unassign from instrument track");
    }

    #[test]
    fn disk_recording_options_order() {
        let o = disk_recording_options();
        assert_eq!(o.len(), 7);
        assert_eq!(o[0], "Auto-unarm");
        assert_eq!(o[6], "Apply track level and mute when recording");
    }

    /// Derived from `tests/FlPl190dxTests.inc` (`flpl190dx_menu_models_are_fls`).
    #[test]
    fn flpl190dx_menu_models_are_fls() {
        fn texts(entries: &[Entry]) -> Vec<String> {
            entries
                .iter()
                .map(|e| match e {
                    Entry::Separator => "-".into(),
                    Entry::Caption(t) => format!("[{t}]"),
                    Entry::Submenu(t) => format!("{t} >"),
                    Entry::List(t) => format!("<{t}>"),
                    Entry::Item { text, is_default } => {
                        if *is_default { format!("{text} (default)") } else { text.clone() }
                    }
                })
                .collect()
        }

        assert_eq!(
            texts(&one_click_recording()),
            vec![
                "[I want to record audio...]",
                "Into Edison audio editor/recorder (default)",
                "Into playlist as an audio clip",
            ]
        );
        assert_eq!(texts(&automate()), vec!["Panning", "Volume (default)"]);
        assert_eq!(
            texts(&add_track()),
            vec![
                "[Audio track]",
                "Add audio track (default)",
                "[Instrument track]",
                "More plugins...",
                "-",
                "<generators>",
            ]
        );
        assert_eq!(
            texts(&instrument_track()),
            vec!["Use existing channel >", "-", "More plugins... (default)", "-", "<generators>"]
        );
        assert_eq!(assign_instrument_track_text(false), "Assign to new instrument track");
        assert_eq!(assign_instrument_track_text(true), "Unassign from instrument track");
        let options = disk_recording_options();
        assert_eq!(options.len(), 7);
        assert_eq!(options[1], "Auto-create audio clip");
        assert_eq!(options[2], "Latency compensation");
    }
}
