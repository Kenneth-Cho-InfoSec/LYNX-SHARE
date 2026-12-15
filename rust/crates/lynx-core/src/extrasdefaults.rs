//! Which LYNX extras are on by default, and how an existing profile follows a new default
//! (round 190qk): an extra may be on by default when it is visual or pure QoL and changes no
//! gesture, file or sound. An extra the user never set follows the running LYNX's default; one
//! the user set keeps the user's choice (`extrasUserSet=` in ui-options.txt). Port of
//! `src/core/ExtrasDefaults.h`; the items are `lynxextras::ITEMS`.
//!
//! The C++ keeps the user-set ids in a message-thread global; here the caller owns the set and
//! passes it in (same ownership, no global state to race).

use std::collections::BTreeSet;

use crate::lynxextras::{Item, ITEMS};

/// On by default since 0.1.32 (visual only, no gesture, file or sound change).
pub const ON_SINCE_0132: &[&str] = &[
    "pianoRoll.chordHighlight",
    "playlist.trackInserts",
    "simple.projectName",
    "controlBar.liveScale",
    "playlist.midiDrop",
    "theme.tracksFromAccent",
    "plugins.recent",
    "plugins.oneRow",
    "browser.midiPreview",
    "browser.tabCompletes",
    "playlist.gainHandleFollowsView",
    "project.clipLaunchStrips",
    "playlist.routingHints",
];

/// On by default since 0.1.33: new extras that show nothing until used, or take no FL gesture.
pub const ON_SINCE_0133: &[&str] = &[
    "playlist.pinnedTracks",
    "general.emptyDoubleClick",
    "toolbar.meterValues",
    "toolbar.pinnedActions",
    "toolbar.keyboardMiddleClick",
    "playlist.headerRoom",
    "playlist.sliceEscape",
    "playlist.sliceHoverLine",
    "playlist.fileMarkerHints",
    "playlist.stretchSpeeds",
    "playlist.stretchGripOther",
    "markers.commands",
    "markers.range",
    "general.escClearsSelection",
    "plugins.latencyTransportOther",
    "playlist.dragMovesTracks",
    "editing.pasteOsFiles",
    "mixer.slotDragCopy",
    "rack.shiftDragSelection",
];

/// On by default since 0.1.34.
pub const ON_SINCE_0134: &[&str] = &[
    "audio.autoWarpDropClipLaunch",
    "browser.recentDownloads",
    "patterns.cloneKeepsNames",
];

/// On before 0.1.32 too: FL Studio's own behaviour, the Simple layout's loops and the stretched clips' loop.
pub const ON_BEFORE_0132: &[&str] =
    &["general.escCloses", "general.startPage", "simple.loopDetect", "general.stretchedClipsLoop"];

/// What FL Studio does: on for the two that are FL's own; every other extra off.
pub const ON_IN_FL_EXACT: &[&str] = &["general.escCloses", "general.startPage"];

/// The default of a new profile (and of an extra the user never set).
pub fn default_on(id: &str) -> bool {
    ON_SINCE_0132.contains(&id) || ON_SINCE_0133.contains(&id) || ON_SINCE_0134.contains(&id) || ON_BEFORE_0132.contains(&id)
}

/// The default through 0.1.31 (files without the user-set list).
pub fn default_on_before_0132(id: &str) -> bool {
    ON_BEFORE_0132.contains(&id)
}

/// The page's "FL-exact" button.
pub fn fl_exact_on(id: &str) -> bool {
    ON_IN_FL_EXACT.contains(&id)
}

pub const USER_SET_KEY: &str = "extrasUserSet";

/// The ui-options.txt key of an extra ("ui-options.txt:shadeFadedAudio" -> "shadeFadedAudio");
/// empty when the preference lives in another file.
pub fn ui_key_of(item: &Item) -> &str {
    item.settings_key.strip_prefix("ui-options.txt:").unwrap_or("")
}

fn trimmed(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r'])
}

/// "key=value": the key and the value, trimmed (no '=': an empty key).
fn key_value(line: &str) -> (&str, &str) {
    match line.find('=') {
        Some(eq) => (trimmed(&line[..eq]), trimmed(&line[eq + 1..])),
        None => ("", ""),
    }
}

/// The ids in the saved user-set list.
pub fn parse_user_set(text: &str) -> BTreeSet<String> {
    text.split(',')
        .map(trimmed)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn user_set_text(ids: &BTreeSet<String>) -> String {
    ids.iter().cloned().collect::<Vec<_>>().join(",")
}

/// Loading ui-options.txt: reads the user-set list into `set` (or, from a file written before
/// 0.1.32, works it out from the values that differ from the old defaults), then puts each extra
/// the user never set at its default: its line gets the default's value. `lines` are changed in
/// place. A new profile (no lines) keeps every preference's own initial value, the default.
pub fn follow_defaults(lines: &mut [String], set: &mut BTreeSet<String>) {
    follow_defaults_with(lines, ITEMS, set);
}

pub fn follow_defaults_with(lines: &mut [String], items: &[Item], set: &mut BTreeSet<String>) {
    set.clear();
    let mut known = false;
    for line in lines.iter() {
        let (key, value) = key_value(line);
        if key == USER_SET_KEY {
            *set = parse_user_set(value);
            known = true;
        }
    }
    if !known {
        for item in items {
            let key = ui_key_of(item);
            if key.is_empty() {
                continue;
            }
            for line in lines.iter() {
                let (k, value) = key_value(line);
                if k == key && (value == "1") != default_on_before_0132(item.id) {
                    set.insert(item.id.to_string());
                }
            }
        }
    }
    for item in items {
        let key = ui_key_of(item);
        if key.is_empty() || set.contains(item.id) {
            continue;
        }
        let default = default_on(item.id);
        for line in lines.iter_mut() {
            let (k, value) = key_value(line);
            if k == key && (value == "1") != default {
                *line = format!("{key}={}", if default { "1" } else { "0" });
            }
        }
    }
}

/// Writing ui-options.txt: `text` is what is about to be written ("\nkey=value" lines); every
/// extra whose value there differs from its default joins `set`. Returns the line to append.
pub fn note_user_choices(text: &str, set: &mut BTreeSet<String>) -> String {
    note_user_choices_with(text, ITEMS, set)
}

pub fn note_user_choices_with(text: &str, items: &[Item], set: &mut BTreeSet<String>) -> String {
    let mut values = std::collections::BTreeMap::new();
    for line in text.split('\n') {
        let (k, value) = key_value(line);
        if !k.is_empty() {
            values.insert(k.to_string(), value.to_string());
        }
    }
    for item in items {
        let key = ui_key_of(item);
        if key.is_empty() {
            continue;
        }
        if let Some(v) = values.get(key) {
            if (v == "1") != default_on(item.id) {
                set.insert(item.id.to_string());
            }
        }
    }
    format!("\n{USER_SET_KEY}={}", user_set_text(set))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::pinnedtracks;
    use crate::viewextras::{emptyworkspace, toolbarextras};

    fn to_lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    // extras190qk_default_lists
    #[test]
    fn default_lists() {
        let ids: BTreeSet<&str> = ITEMS.iter().map(|i| i.id).collect();
        let mut named: BTreeSet<&str> = BTreeSet::new();
        for id in ON_SINCE_0132 {
            assert!(ids.contains(id) && named.insert(*id));
        }
        for id in ON_BEFORE_0132 {
            assert!(ids.contains(id) && named.insert(*id));
        }
        for id in ON_IN_FL_EXACT {
            assert!(ids.contains(id) && default_on_before_0132(id));
        }
        assert_eq!(ON_SINCE_0132.len(), 13);
        for id in ["pianoRoll.chordHighlight", "playlist.trackInserts", "simple.projectName", "controlBar.liveScale"] {
            assert!(default_on(id) && !default_on_before_0132(id) && !fl_exact_on(id), "{id}");
        }
        for id in [
            "playlist.midiDrop",
            "theme.tracksFromAccent",
            "plugins.recent",
            "plugins.oneRow",
            "browser.midiPreview",
            "browser.tabCompletes",
            "playlist.gainHandleFollowsView",
            "project.clipLaunchStrips",
            "playlist.routingHints",
        ] {
            assert!(default_on(id) && !default_on_before_0132(id) && !fl_exact_on(id), "{id}");
        }
        // The ones that change a gesture, a shortcut, a file or the sound stay off.
        for id in [
            "playlist.wheelZones",
            "editing.tempTools",
            "transport.wToStart",
            "detail.windowKey",
            "editing.muteKeyToggles",
            "editing.plainArrowsMove",
            "playlist.rulerSeeksAnyTool",
            "playlist.rangeEdits",
            "playlist.headerWidth",
            "playlist.pointerClick",
            "project.linkTracks",
            "mixer.followPlaylist",
            "mixer.keepLostLinks",
            "record.lastLoopPassPlays",
            "playlist.clipLanesFolded",
            "mixer.loudness",
            "midi.gamepad",
            "polyEdit.prepareOnOpen",
            "layout.trackOnly",
            "playlist.shadeFadedAudio",
            "general.hoverValues",
            "file.alwaysCollect",
            "export.noDialog",
            "editing.zoomAtSongPosition",
            "file.saveWindowAlways",
            "export.doneSound",
            "export.doneWindow",
            "audioEditor.wheelScrolls",
            "toolbar.grouped",
            "editing.zoomKeysLynx",
            "mixer.peakValues",
            "mixer.correlation",
            "playlist.dimUnselectedTracks",
            "browser.doubleClickAdds",
            "mixer.altClickDeletes",
            "editing.selectToolResizes",
            "pianoRoll.shiftSelectsInDraw",
        ] {
            assert!(!default_on(id) && !fl_exact_on(id), "{id}");
        }
        // FL-exact: FL's own two on, the stretched clips' loop off.
        assert!(fl_exact_on("general.escCloses") && fl_exact_on("general.startPage"));
        assert!(!fl_exact_on("general.stretchedClipsLoop") && default_on("general.stretchedClipsLoop"));
        // Every extra but the game controller and the Soft look is kept in ui-options.txt.
        for item in ITEMS {
            assert_eq!(
                ui_key_of(item).is_empty(),
                item.id == "midi.gamepad" || item.id == "theme.softLook" || item.id == "theme.tracksFromAccent",
                "{}",
                item.id
            );
        }
        assert!(!default_on("theme.softLook") && !fl_exact_on("theme.softLook"));
    }

    // extras190qk_user_set_list_text
    #[test]
    fn user_set_list_text() {
        assert!(parse_user_set("").is_empty());
        assert_eq!(parse_user_set(" a.b , c.d,,\r"), BTreeSet::from(["a.b".to_string(), "c.d".to_string()]));
        assert_eq!(user_set_text(&BTreeSet::from(["z.z".to_string(), "a.a".to_string()])), "a.a,z.z");
        assert_eq!(
            parse_user_set(&user_set_text(&BTreeSet::from(["x.y".to_string(), "p.q".to_string()]))),
            BTreeSet::from(["x.y".to_string(), "p.q".to_string()])
        );
    }

    // extras190qk_a_0131_profile_follows_the_new_defaults
    #[test]
    fn a_0131_profile_follows_the_new_defaults() {
        let mut set = BTreeSet::new();
        // A 0.1.31 file (no list): the user had switched the wheel zones on and Esc off.
        let mut lines = to_lines(&[
            "typingPiano=1",
            "wheelZones=1",
            "shadeFadedAudio=0",
            "hoverValues=0",
            "prChordHighlight=0",
            "trackInserts=0",
            "simpleProjectName=0",
            "liveScaleControl=0",
            "escClosesWindows=0",
            "startPage=1",
            "stretchedClipsLoop=1",
            "tempTools=0",
            "pointerClickButton=0",
            "pointerClick=0",
        ]);
        follow_defaults(&mut lines, &mut set);
        assert_eq!(set, BTreeSet::from(["general.escCloses".to_string(), "playlist.wheelZones".to_string()]));
        assert_eq!(
            lines,
            to_lines(&[
                "typingPiano=1",
                "wheelZones=1",
                "shadeFadedAudio=0",
                "hoverValues=0",
                "prChordHighlight=1",
                "trackInserts=1",
                "simpleProjectName=1",
                "liveScaleControl=1",
                "escClosesWindows=0",
                "startPage=1",
                "stretchedClipsLoop=1",
                "tempTools=0",
                "pointerClickButton=0",
                "pointerClick=0",
            ])
        );
        // Written again: the list holds the two the user set (and the values the defaults).
        let text = "\nwheelZones=1\nshadeFadedAudio=0\nescClosesWindows=0\ntempTools=0";
        assert_eq!(note_user_choices(text, &mut set), "\nextrasUserSet=general.escCloses,playlist.wheelZones");
    }

    // extras190qk_the_users_choice_stays
    #[test]
    fn the_users_choice_stays() {
        let mut set = BTreeSet::new();
        // 0.1.32's file: the user switched the inserts column off; the chord highlight was never set.
        let mut lines = to_lines(&["trackInserts=0", "prChordHighlight=0", "extrasUserSet=playlist.trackInserts"]);
        follow_defaults(&mut lines, &mut set);
        assert!(lines[0] == "trackInserts=0" && lines[1] == "prChordHighlight=1");
        assert_eq!(set, BTreeSet::from(["playlist.trackInserts".to_string()]));
        // An empty list (after Recommended): every extra at its default.
        let mut reset = to_lines(&["trackInserts=0", "wheelZones=1", "extrasUserSet="]);
        follow_defaults(&mut reset, &mut set);
        assert!(reset[0] == "trackInserts=1" && reset[1] == "wheelZones=0" && set.is_empty());
        // A value switched back to its default stays in the list, one away joins it.
        set.insert("playlist.trackInserts".to_string());
        assert_eq!(
            note_user_choices("\ntrackInserts=1\nprChordHighlight=0\nwheelZones=0", &mut set),
            "\nextrasUserSet=pianoRoll.chordHighlight,playlist.trackInserts"
        );
        // Keys are matched whole ("pointerClick" is not "pointerClickButton").
        set.clear();
        assert_eq!(note_user_choices("\npointerClick=1\npointerClickButton=0", &mut set), "\nextrasUserSet=");
        // A new profile: no lines, nothing to change, an empty list.
        let mut none: Vec<String> = Vec::new();
        follow_defaults(&mut none, &mut set);
        assert!(none.is_empty() && set.is_empty());
    }

    // extras190ro_mixer_extras_off_again
    #[test]
    fn mixer_extras_off_again() {
        let mut set = BTreeSet::new();
        assert!(!default_on("mixer.peakValues") && !default_on("mixer.correlation"));
        assert!(!default_on_before_0132("mixer.peakValues") && !fl_exact_on("mixer.correlation"));
        // A rollup build's file: both written at the old default (on), the user had only set the inserts column.
        let mut followed = to_lines(&["mixerPeakValues=1", "mixerCorrelation=1", "trackInserts=0", "extrasUserSet=playlist.trackInserts"]);
        follow_defaults(&mut followed, &mut set);
        assert_eq!(followed, to_lines(&["mixerPeakValues=0", "mixerCorrelation=0", "trackInserts=0", "extrasUserSet=playlist.trackInserts"]));
        // The user switched the peak values off and then on again (it stays in the list).
        let mut chosen = to_lines(&["mixerPeakValues=1", "mixerCorrelation=1", "extrasUserSet=mixer.peakValues"]);
        follow_defaults(&mut chosen, &mut set);
        assert!(chosen[0] == "mixerPeakValues=1" && chosen[1] == "mixerCorrelation=0");
        // A 0.1.31 file has neither key: nothing to change, nothing set.
        let mut old = to_lines(&["wheelZones=0"]);
        follow_defaults(&mut old, &mut set);
        assert!(old == to_lines(&["wheelZones=0"]) && set.is_empty());
        // Switched on from the page later: it joins the list when written.
        assert_eq!(note_user_choices("\nmixerPeakValues=1\nmixerCorrelation=0", &mut set), "\nextrasUserSet=mixer.peakValues");
    }

    // extras190ro_dim_unselected_off_again + extras190ti_darken_switched_off_tracks_off
    #[test]
    fn dim_and_darken_off_again() {
        let mut set = BTreeSet::new();
        assert!(!default_on("playlist.dimUnselectedTracks") && !default_on_before_0132("playlist.dimUnselectedTracks"));
        let mut followed = to_lines(&["dimUnselectedTracks=1", "darkenMutedTracks=1", "extrasUserSet=playlist.trackInserts"]);
        follow_defaults(&mut followed, &mut set);
        assert!(followed[0] == "dimUnselectedTracks=0" && followed[1] == "darkenMutedTracks=0");
        let mut chosen = to_lines(&["dimUnselectedTracks=1", "extrasUserSet=playlist.dimUnselectedTracks"]);
        follow_defaults(&mut chosen, &mut set);
        assert!(chosen[0] == "dimUnselectedTracks=1" && set.contains("playlist.dimUnselectedTracks"));
        set.clear();
        assert_eq!(note_user_choices("\ndimUnselectedTracks=1", &mut set), "\nextrasUserSet=playlist.dimUnselectedTracks");
        assert!(!default_on("playlist.darkenMutedTracks") && !default_on_before_0132("playlist.darkenMutedTracks"));
        let mut followed = to_lines(&["darkenMutedTracks=1", "extrasUserSet=playlist.trackInserts"]);
        follow_defaults(&mut followed, &mut set);
        assert_eq!(followed[0], "darkenMutedTracks=0");
        let mut chosen = to_lines(&["darkenMutedTracks=1", "extrasUserSet=playlist.darkenMutedTracks"]);
        follow_defaults(&mut chosen, &mut set);
        assert_eq!(chosen[0], "darkenMutedTracks=1");
    }

    // playlistview190so_extras_listed_and_defaults_match (the lines naming these switches)
    #[test]
    fn extras_listed_and_defaults_match() {
        for id in ["playlist.pinnedTracks", "playlist.mixerRows", "playlist.wideMeters", "toolbar.meterValues", "toolbar.secondaryTime", "playlist.markerNumberKeys", "general.emptyDoubleClick"] {
            assert!(ITEMS.iter().any(|i| i.id == id), "{id} listed");
        }
        assert!(pinnedtracks::enabled() == default_on("playlist.pinnedTracks") && pinnedtracks::enabled());
        assert!(emptyworkspace::double_click() == default_on("general.emptyDoubleClick") && emptyworkspace::double_click());
        assert!(toolbarextras::meter_values() == default_on("toolbar.meterValues") && toolbarextras::meter_values());
        assert!(!toolbarextras::secondary_time() && !default_on("toolbar.secondaryTime"));
        assert!(!fl_exact_on("playlist.pinnedTracks") && !fl_exact_on("general.emptyDoubleClick"));
        assert!(!default_on("playlist.alwaysPianoRoll"));
        // The second readout's unit.
        assert_eq!(toolbarextras::resolve(toolbarextras::Secondary::Automatic, false), toolbarextras::Secondary::Clock);
        assert_eq!(toolbarextras::resolve(toolbarextras::Secondary::Automatic, true), toolbarextras::Secondary::Bars);
        assert_eq!(toolbarextras::resolve(toolbarextras::Secondary::Smpte, false), toolbarextras::Secondary::Smpte);
        assert_eq!(toolbarextras::unit_from_int(99), toolbarextras::Secondary::Automatic);
    }
}
