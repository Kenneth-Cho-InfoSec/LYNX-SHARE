//! Ported from `tests/OsKeys190ukTests.inc` (platform defaults, reserved keys, keys.json migration),
//! `tests/KeySheet190sjTests.inc` (the F1 sheet), `tests/Round190vqTests.inc`
//! (`round190vq_shortcut_set`), `tests/Q5fix190rsTests.inc` (FL File keys), `tests/Issue12Tests.inc`
//! (user keys win, secondary windows), `tests/Issues167oTests.inc` (issue23), `tests/PrefsTests.inc`
//! (`keymap_shortcut_manager_helpers`) and the KeyMap checks of `tests/Typing168tTests.inc`.

use lynx_core_h::keymap::{self, sheet, find_action, settings_key_press, shortcut_set_from_id, shortcut_set_id, KeyMap, SettingsKey, ACTIONS};
use lynx_core_h::os_keys;
use lynx_platform::keys::{self, key, Chord};
use lynx_platform::modmap::Os;
use lynx_platform::os_keys_ui::{self, desktop_of, Desktop, Job, Platform, Raw};
use lynx_platform::shortcut_manager::ShortcutSet;

fn ch(key: i32, mods: u8) -> Chord {
    Chord::new(key, mods)
}

fn has(m: &KeyMap, id: &str, c: Chord) -> bool {
    m.chords_for(id).contains(&c)
}

const PLATFORMS: [Platform; 5] = [
    Platform { os: Os::Windows, desktop: Desktop::None },
    Platform { os: Os::Mac, desktop: Desktop::None },
    Platform { os: Os::Linux, desktop: Desktop::Other },
    Platform { os: Os::Linux, desktop: Desktop::Gnome },
    Platform { os: Os::Linux, desktop: Desktop::Kde },
];

#[test]
fn no_default_key_is_one_the_platform_keeps() {
    // OsKeys190uk oskeys190uk_no_default_key_is_one_the_platform_keeps
    for p in PLATFORMS {
        let m = KeyMap::with_platform(p);
        assert_eq!(m.platform(), p);
        assert!(m.conflicts().is_empty(), "{p:?}");
        for a in ACTIONS {
            for c in m.chords_for(a.id) {
                match os_keys::reserved_chord(c, p) {
                    None => {}
                    Some(r) => assert!(r.fl_keeps || r.lynx_action == Some(a.id), "{p:?} {} {:?}", a.id, c),
                }
            }
        }
        // FL's Alt+F4 ("Close FL Studio") is File › Exit on every platform
        assert!(has(&m, "file.exit", ch(key::F4, keys::ALT)), "{p:?}");
        // the keys nobody keeps stay FL's
        assert!(has(&m, "transport.playStop", ch(key::SPACE, keys::NONE)));
        assert!(has(&m, "file.save", ch('S' as i32, keys::CTRL)));
        assert!(has(&m, "panel.mixer", ch(key::F9, keys::NONE)));
    }
}

#[test]
fn fl_reference_windows_and_plain_linux_keep_fl_defaults() {
    // OsKeys190uk oskeys190uk_fl_reference_windows_and_plain_linux_keep_fl_defaults
    for p in [
        Platform::fl_reference(),
        Platform { os: Os::Windows, desktop: Desktop::None },
        Platform { os: Os::Linux, desktop: Desktop::Other },
    ] {
        let m = KeyMap::with_platform(p);
        for a in ACTIONS {
            assert_eq!(m.chords_for(a.id), a.defaults, "{}", a.id);
        }
    }
    assert_eq!(KeyMap::new().platform(), Platform::fl_reference());
}

#[test]
fn macos_keys_fl_for_mac_first() {
    // OsKeys190uk oskeys190uk_macos_keys_fl_for_mac_first
    let m = KeyMap::with_platform(Platform { os: Os::Mac, desktop: Desktop::None });
    // FL manual, Shortcuts: "Ctrl+Q/Cmd+Opt+Q Quick quantize"
    assert!(has(&m, "pianoRoll.quickQuantize", ch('Q' as i32, keys::CTRL | keys::ALT)));
    assert!(!has(&m, "pianoRoll.quickQuantize", ch('Q' as i32, keys::CTRL)));
    assert!(has(&m, "playlist.quantizeStarts", ch('Q' as i32, keys::CTRL | keys::ALT)));
    // no FL for Mac key: Shift added where free
    assert_eq!(m.chords_for("tools.stopSound"), &[ch('H' as i32, keys::CTRL | keys::SHIFT)][..]);
    assert_eq!(m.chords_for("transport.pause"), &[ch(key::SPACE, keys::CTRL | keys::SHIFT)][..]);
    assert_eq!(m.chords_for("edit.history"), &[ch('H' as i32, keys::CTRL | keys::SHIFT | keys::ALT)][..]);
    assert_eq!(m.chords_for("file.exportMaster"), &[ch('M' as i32, keys::CTRL | keys::SHIFT | keys::ALT)][..]);
    // Shift+Cmd+M is FL's Export MIDI: Metronome and the Piano roll's Import MIDI have no key
    assert!(m.chords_for("transport.metronome").is_empty() && m.chords_for("pianoRoll.importMidi").is_empty());
    assert!(has(&m, "file.exportMidi", ch('M' as i32, keys::CTRL | keys::SHIFT)));
    assert!(has(&m, "pianoRoll.exportMidi", ch('M' as i32, keys::CTRL | keys::SHIFT)));
    // Cmd+, is the app's Settings (LYNX's own key for it), F11 stays FL for Mac's Project info
    assert!(has(&m, "view.settings", ch(',' as i32, keys::CTRL)));
    assert!(has(&m, "view.projectInfo", ch(key::F11, keys::NONE)));
    // the reserved keys run nothing
    for c in [
        ch('Q' as i32, keys::CTRL), ch('H' as i32, keys::CTRL), ch('M' as i32, keys::CTRL),
        ch(key::SPACE, keys::CTRL), ch('H' as i32, keys::CTRL | keys::ALT),
        ch('M' as i32, keys::CTRL | keys::ALT), ch('W' as i32, keys::CTRL),
    ] {
        for ctx in [
            keymap::Context::Global, keymap::Context::PianoRoll, keymap::Context::Playlist,
            keymap::Context::ChannelRack, keymap::Context::Mixer, keymap::Context::Browser,
        ] {
            assert!(m.find(&c, ctx, false).is_empty(), "{ctx:?} {c:?}");
        }
    }
}

#[test]
fn linux_desktops() {
    // OsKeys190uk oskeys190uk_linux_desktops
    assert_eq!(desktop_of("GNOME"), Desktop::Gnome);
    assert_eq!(desktop_of("ubuntu:GNOME"), Desktop::Gnome);
    assert_eq!(desktop_of("Budgie:GNOME"), Desktop::Gnome);
    assert_eq!(desktop_of("X-Cinnamon"), Desktop::Gnome);
    assert_eq!(desktop_of("XFCE"), Desktop::Gnome);
    assert_eq!(desktop_of("KDE"), Desktop::Kde);
    assert_eq!(desktop_of("kde"), Desktop::Kde);
    assert_eq!(desktop_of(""), Desktop::Other);
    assert_eq!(desktop_of("sway"), Desktop::Other);
    assert_eq!(desktop_of("GNOMEISH"), Desktop::Other);
    let gnome = KeyMap::with_platform(Platform { os: Os::Linux, desktop: Desktop::Gnome });
    let kde = KeyMap::with_platform(Platform { os: Os::Linux, desktop: Desktop::Kde });
    // mutter: Alt+F7 move, Alt+F8 resize; gnome-shell: Ctrl+Shift+Alt+R screen recording
    assert_eq!(gnome.chords_for("panel.browser"), &[ch(key::F8, keys::ALT | keys::SHIFT)][..]);
    assert_eq!(gnome.chords_for("view.touchKeyboard"), &[ch(key::F7, keys::ALT | keys::SHIFT)][..]);
    assert!(gnome.chords_for("record.captureMidi").is_empty());
    assert!(has(&gnome, "pattern.nextEmptyNoName", ch(key::F4, keys::CTRL))); // (Plasma's only)
    // KWin: Ctrl+F1..F4 desktops, Ctrl+F12 show desktop; Ctrl+Alt+L locks the screen
    assert_eq!(kde.chords_for("pattern.nextEmptyNoName"), &[ch(key::F4, keys::CTRL | keys::SHIFT)][..]);
    assert_eq!(kde.chords_for("view.closeUnfocusedWindows"), &[ch(key::F12, keys::CTRL | keys::SHIFT)][..]);
    assert_eq!(kde.chords_for("view.detailToggle"), &[ch('L' as i32, keys::CTRL | keys::SHIFT | keys::ALT)][..]);
    assert!(has(&kde, "panel.browser", ch(key::F8, keys::ALT))); // (GNOME's only)
}

#[test]
fn reserved_table_and_names() {
    // OsKeys190uk oskeys190uk_reserved_table_and_names
    let mac = Platform { os: Os::Mac, desktop: Desktop::None };
    let win = Platform { os: Os::Windows, desktop: Desktop::None };
    let quit = os_keys::reserved(&Raw { key: 'Q' as i32, command: true, ..Raw::default() }, mac).unwrap();
    assert_eq!(quit.job, Job::Quit);
    assert_eq!(
        os_keys::reserved(&Raw { key: 'F' as i32, control: true, command: true, ..Raw::default() }, mac).unwrap().job,
        Job::FullScreen
    ); // ⌃⌘F
    assert_eq!(
        os_keys::reserved(&Raw { key: 'F' as i32, function: true, ..Raw::default() }, mac).unwrap().job,
        Job::FullScreen
    ); // Fn+F
    assert!(os_keys::reserved(&Raw { key: key::F5, function: true, ..Raw::default() }, mac).is_none()); // (macOS's Fn with an F-key)
    assert!(os_keys::reserved(&Raw { key: 'Q' as i32, command: true, ..Raw::default() }, win).is_none());
    assert_eq!(
        os_keys::reserved(&Raw { key: key::SPACE, alt: true, ..Raw::default() }, win).unwrap().job,
        Job::System
    ); // Alt+Space
    assert_eq!(
        os_keys::reserved_chord(&ch(key::F4, keys::ALT), win).unwrap().lynx_action,
        Some("file.exit")
    );
    // FL's Ctrl is ⌘ on a Mac
    assert_eq!(
        os_keys_ui::raw_of(&ch('Q' as i32, keys::CTRL), Os::Mac),
        Raw { key: 'Q' as i32, command: true, ..Raw::default() }
    );
    assert_eq!(
        os_keys_ui::raw_of(&ch('Q' as i32, keys::CTRL), Os::Windows),
        Raw { key: 'Q' as i32, control: true, ..Raw::default() }
    );
    assert!(!os_keys_ui::chord_of(&Raw { key: 'F' as i32, control: true, command: true, ..Raw::default() }, Os::Mac).is_valid()); // (⌃: no key-map chord)
    assert_eq!(
        os_keys_ui::chord_of(&Raw { key: 'H' as i32, shift: true, command: true, ..Raw::default() }, Os::Mac),
        ch('H' as i32, keys::CTRL | keys::SHIFT)
    );
    assert_eq!(os_keys_ui::raw_text(&Raw { key: 'H' as i32, alt: true, command: true, ..Raw::default() }, Os::Mac), "⌥⌘H");
    assert_eq!(
        os_keys_ui::raw_text(&Raw { key: key::DEL, control: true, alt: true, ..Raw::default() }, Os::Windows),
        "Ctrl+Alt+Delete"
    );
    // every name has a translation key (the Shortcut manager's warning shows it)
    for p in PLATFORMS {
        for r in os_keys::reserved_keys(p) {
            assert!(r.what.len() > 2, "{p:?} {}", r.what);
        }
    }
}

#[test]
fn keys_json_migration() {
    // OsKeys190uk oskeys190uk_keys_json_migration
    let mac = Platform { os: Os::Mac, desktop: Desktop::None };
    // an older LYNX's file (no "$keymap"; an early one wrote every action): FL's defaults where macOS's moved are moved
    let mut old = KeyMap::with_platform(mac);
    let mut errors = Vec::new();
    assert!(old.load_json(
        "{\"pianoRoll.quickQuantize\": [\"Ctrl+Q\"], \"tools.stopSound\": \"Ctrl+H\", \"transport.metronome\": [\"Ctrl+M\"], \"transport.playStop\": [\"Space\"], \"pattern.next\": [\"Ctrl+Shift+F9\"]}",
        &mut errors
    ));
    assert!(errors.is_empty(), "{errors:?}");
    assert!(old.is_default("pianoRoll.quickQuantize") && old.is_default("tools.stopSound") && old.is_default("transport.metronome"));
    assert!(has(&old, "pianoRoll.quickQuantize", ch('Q' as i32, keys::CTRL | keys::ALT)));
    assert_eq!(old.chords_for("pattern.next"), &[ch(key::F9, keys::CTRL | keys::SHIFT)][..]); // the user's own
    let json = old.overrides_json();
    assert_eq!(json, "{\n  \"$keymap\": \"2\",\n  \"pattern.next\": [\"Ctrl+Shift+F9\"]\n}\n");
    let mut back = KeyMap::with_platform(mac);
    let mut errors = Vec::new();
    assert!(back.load_json(&json, &mut errors) && errors.is_empty() && back.to_json() == old.to_json());
    // this version's file: Cmd+Q given back to Quick quantize is the user's choice, kept (and the user's key wins for it)
    let mut mine = KeyMap::with_platform(mac);
    assert!(mine.load_json("{\"$keymap\": \"2\", \"pianoRoll.quickQuantize\": [\"Ctrl+Q\"]}", &mut Vec::new()));
    assert!(mine.chords_for("pianoRoll.quickQuantize") == &[ch('Q' as i32, keys::CTRL)][..] && mine.user_binds(&ch('Q' as i32, keys::CTRL)));
    assert!(!mine.user_binds(&ch('Q' as i32, keys::CTRL | keys::ALT)));
    assert!(!KeyMap::with_platform(mac).user_binds(&ch('H' as i32, keys::CTRL | keys::SHIFT)));
    // on Windows the same old file changes nothing (FL's defaults are Windows')
    let mut win = KeyMap::with_platform(Platform { os: Os::Windows, desktop: Desktop::None });
    assert!(win.load_json("{\"pianoRoll.quickQuantize\": [\"Ctrl+Q\"]}", &mut Vec::new()));
    assert!(has(&win, "pianoRoll.quickQuantize", ch('Q' as i32, keys::CTRL)));
    // a key moved here that the user already uses for another action stays his; the moved default goes without it
    let mut taken = KeyMap::with_platform(mac);
    taken.set_chords("transport.metronome", vec![ch('H' as i32, keys::CTRL | keys::SHIFT)]);
    assert!(taken.chords_for("tools.stopSound").is_empty() && taken.is_default("tools.stopSound"));
    assert_eq!(taken.find(&ch('H' as i32, keys::CTRL | keys::SHIFT), keymap::Context::Global, false), "transport.metronome");
    taken.set_chords("transport.metronome", vec![]);
    assert_eq!(taken.chords_for("tools.stopSound"), &[ch('H' as i32, keys::CTRL | keys::SHIFT)][..]); // free again
    taken.reset_to_defaults();
    assert_eq!(taken.chords_for("tools.stopSound"), &[ch('H' as i32, keys::CTRL | keys::SHIFT)][..]);
}

#[test]
fn sheet_every_key_is_a_key_map_action() {
    // KeySheet190sj keysheet190sj_every_sheet_key_is_a_key_map_action
    let map = KeyMap::new();
    assert!(map.conflicts().is_empty());
    let mut key_rows = 0;
    for row in sheet::rows() {
        if row.actions.is_empty() {
            assert!(!row.gesture.is_empty()); // a mouse gesture / place, or the typing keyboard's notes
            continue;
        }
        key_rows += 1;
        let ctx = sheet::section_context(row.section);
        for id in row.actions {
            let a = find_action(id).unwrap_or_else(|| panic!("{id}"));
            assert!(a.context == ctx || a.context == keymap::Context::Global, "{id}");
            assert!(!map.chords_for(id).is_empty(), "{id}");
            // its key runs it where the sheet says (a panel's own action wins over a global one: FL's Ctrl+T)
            for c in map.chords_for(id) {
                let focus = if a.context == keymap::Context::Global {
                    keymap::Context::ChannelRack
                } else {
                    a.context
                };
                assert_eq!(map.find(c, focus, false), *id, "{id} {:?}", c);
            }
        }
    }
    assert_eq!(key_rows, 24);
}

#[test]
fn sheet_fl_keys_and_text() {
    // KeySheet190sj keysheet190sj_fl_keys_and_the_sheet_text
    let map = KeyMap::new();
    let text = |first_action: &str, os: Os| {
        for row in sheet::rows() {
            if !row.actions.is_empty() && row.actions[0] == first_action {
                return sheet::keys_text(row, &map, os, None);
            }
        }
        "(no row)".to_string()
    };
    assert_eq!(text("transport.playStop", Os::Windows), "Space");
    assert_eq!(text("edit.undo", Os::Windows), "Ctrl+Z/Y");
    assert_eq!(text("file.save", Os::Windows), "Ctrl+S / Ctrl+Shift+S");
    assert_eq!(text("view.typingPiano", Os::Windows), "Ctrl+T");
    assert_eq!(text("pattern.next", Os::Windows), "Numpad +/-");
    assert_eq!(text("pattern.insert", Os::Windows), "Ctrl+Shift+Insert");
    assert_eq!(text("rack.selectPrevious", Os::Windows), "Selector / Up/Down");
    assert_eq!(text("rack.moveUp", Os::Windows), "Alt+Up/Down");
    assert_eq!(text("rack.clone", Os::Windows), "Alt+C/Delete");
    assert_eq!(text("rack.mute1", Os::Windows), "1..0 / Ctrl+1..0");
    assert_eq!(text("pianoRoll.selectAll", Os::Windows), "Ctrl+A/C/X/V");
    assert_eq!(text("pianoRoll.duplicate", Os::Windows), "Ctrl+B/Q");
    assert_eq!(text("pianoRoll.muteNotes", Os::Windows), "Alt+M / Shift+Alt+M");
    assert_eq!(text("pianoRoll.portamento", Os::Windows), "Ctrl+P/D");
    assert_eq!(text("pianoRoll.transposeUp", Os::Windows), "Shift+Up/Down/Left/Right");
    assert_eq!(text("pianoRoll.octaveUp", Os::Windows), "Ctrl+Up/Down");
    assert_eq!(text("playlist.selectAll", Os::Windows), "Ctrl+A/C/X/V/B");
    // macOS: FL for Mac's keys in Apple's style (issue #393)
    assert_eq!(text("view.typingPiano", Os::Mac), "⌘T");
    assert_eq!(text("pianoRoll.octaveUp", Os::Mac), "⌘↑/↓");
    assert_eq!(text("pianoRoll.muteNotes", Os::Mac), "⌥M / ⌥⇧M");
    assert_eq!(text("pianoRoll.transposeUp", Os::Mac), "⇧↑/↓/←/→");

    // FL's editor keys: Shift+Up/Down a semitone, Ctrl+Up/Down an octave, Shift+Left/Right a grid step
    assert_eq!(map.find(&ch(key::UP, keys::SHIFT), keymap::Context::PianoRoll, false), "pianoRoll.transposeUp");
    assert_eq!(map.find(&ch(key::DOWN, keys::SHIFT), keymap::Context::PianoRoll, false), "pianoRoll.transposeDown");
    assert_eq!(map.find(&ch(key::UP, keys::CTRL), keymap::Context::PianoRoll, false), "pianoRoll.octaveUp");
    assert_eq!(map.find(&ch(key::DOWN, keys::CTRL), keymap::Context::PianoRoll, false), "pianoRoll.octaveDown");
    assert_eq!(map.find(&ch(key::LEFT, keys::SHIFT), keymap::Context::PianoRoll, false), "pianoRoll.shiftLeft");
    assert_eq!(map.find(&ch(key::RIGHT, keys::SHIFT), keymap::Context::PianoRoll, false), "pianoRoll.shiftRight");
    assert_eq!(map.find(&ch(key::RIGHT, keys::NONE), keymap::Context::PianoRoll, true), "pianoRoll.arrowRight");
    assert_eq!(map.find(&ch('M' as i32, keys::ALT), keymap::Context::PianoRoll, false), "pianoRoll.muteNotes");
    assert_eq!(map.find(&ch('M' as i32, keys::SHIFT | keys::ALT), keymap::Context::PianoRoll, false), "pianoRoll.unmuteNotes");
    assert_eq!(map.find(&ch('B' as i32, keys::CTRL), keymap::Context::Playlist, false), "playlist.duplicate");
    assert_eq!(map.find(&ch('B' as i32, keys::CTRL | keys::ALT), keymap::Context::Playlist, false), "playlist.duplicateLinked");
    // Ctrl+T: the editors' marker wins there; elsewhere the toggle; the sheet says so
    assert_eq!(map.find(&ch('T' as i32, keys::CTRL), keymap::Context::Playlist, false), "playlist.markerAuto");
    assert_eq!(map.find(&ch('T' as i32, keys::CTRL), keymap::Context::PianoRoll, false), "pianoRoll.markerAuto");
    for c in [keymap::Context::Global, keymap::Context::ChannelRack, keymap::Context::Mixer, keymap::Context::Browser] {
        assert_eq!(map.find(&ch('T' as i32, keys::CTRL), c, false), "view.typingPiano", "{c:?}");
    }
    let typing = sheet::rows()
        .iter()
        .find(|r| !r.actions.is_empty() && r.actions[0] == "view.typingPiano")
        .unwrap();
    assert!(sheet::description(typing, &map).contains("time marker"));
}

#[test]
fn sheet_remapped_keys_show() {
    // KeySheet190sj keysheet190sj_remapped_keys_show_and_manage_lists_them
    let mut map = KeyMap::new();
    assert!(find_action("pianoRoll.octaveUp").is_some() && find_action("pianoRoll.octaveDown").is_some());
    map.set_chords("pianoRoll.octaveUp", vec![ch(key::UP, keys::ALT | keys::SHIFT)]);
    assert!(map.find(&ch(key::UP, keys::CTRL), keymap::Context::PianoRoll, false).is_empty());
    assert_eq!(map.find(&ch(key::UP, keys::ALT | keys::SHIFT), keymap::Context::PianoRoll, false), "pianoRoll.octaveUp");
    assert!(map.overrides_json().contains("pianoRoll.octaveUp"));
    for row in sheet::rows() {
        if !row.actions.is_empty() && row.actions[0] == "pianoRoll.octaveUp" {
            assert_eq!(sheet::keys_text(row, &map, Os::Windows, None), "Shift+Alt+Up / Ctrl+Down");
        }
    }
    // the typing keyboard on another key: the sheet's note about the editors' Ctrl+T goes
    map.set_chords("view.typingPiano", vec![ch('K' as i32, keys::CTRL | keys::SHIFT)]);
    for row in sheet::rows() {
        if !row.actions.is_empty() && row.actions[0] == "view.typingPiano" {
            assert_eq!(sheet::description(row, &map), "Typing keyboard to piano on/off");
        }
    }
    // FL's File keys (Pattern layout): the New project / open row is Save new version's
    map.reset_to_defaults();
    map.set_fl_file_keys(true);
    for row in sheet::rows() {
        if !row.actions.is_empty() && row.actions[0] == "file.new" {
            assert_eq!(sheet::description(row, &map), "Save new version / open");
            assert_eq!(sheet::keys_text(row, &map, Os::Windows, None), "Ctrl+N/O");
        }
    }
}

#[test]
fn shortcut_set_live_reaper() {
    // Round190vq round190vq_shortcut_set
    let ctrl_d = ch('D' as i32, keys::CTRL);
    let ctrl_b = ch('B' as i32, keys::CTRL);
    let ctrl_shift_a = ch('A' as i32, keys::CTRL | keys::SHIFT);
    let mut map = KeyMap::new();
    assert_eq!(map.shortcut_set(), ShortcutSet::Fl);
    assert_eq!(map.find(&ctrl_d, keymap::Context::PianoRoll, false), "pianoRoll.deselect");
    assert_eq!(map.find(&ctrl_b, keymap::Context::PianoRoll, false), "pianoRoll.duplicate");
    let before = map.conflicts().len();

    map.set_shortcut_set(ShortcutSet::LiveReaper);
    for panel in ["pianoRoll.", "playlist."] {
        let context = if panel == "pianoRoll." { keymap::Context::PianoRoll } else { keymap::Context::Playlist };
        assert_eq!(map.find(&ctrl_d, context, false), format!("{panel}duplicate"));
        assert_eq!(map.find(&ctrl_b, context, false), format!("{panel}duplicate")); // (Ctrl+B still works)
        assert_eq!(map.find(&ctrl_shift_a, context, false), format!("{panel}deselect"));
        assert_eq!(map.chords_for(&format!("{panel}duplicate"))[0], ctrl_d); // (the menus and the F1 sheet show Ctrl+D)
        assert!(map.is_default(&format!("{panel}duplicate")) && map.is_default(&format!("{panel}deselect")));
    }
    assert_eq!(map.conflicts().len(), before); // no new clash
    assert!(!map.overrides_json().contains("duplicate")); // (the set's defaults are not written as overrides)
    // the F1 sheet's row follows the map
    for row in sheet::rows() {
        if !row.actions.is_empty() && row.actions[0] == "pianoRoll.duplicate" {
            assert!(sheet::keys_text(row, &map, Os::Windows, None).contains("Ctrl+D"));
        }
    }

    // the user's own keys stay on top of either set
    map.set_shortcut_set(ShortcutSet::Fl);
    let own = ch('Q' as i32, keys::CTRL | keys::ALT);
    map.set_chords("pianoRoll.deselect", vec![own]);
    map.set_shortcut_set(ShortcutSet::LiveReaper);
    assert_eq!(map.chords_for("pianoRoll.deselect"), &[own][..]);
    assert_eq!(map.find(&ctrl_d, keymap::Context::PianoRoll, false), "pianoRoll.duplicate");
    map.set_shortcut_set(ShortcutSet::Fl);
    assert_eq!(map.chords_for("pianoRoll.deselect"), &[own][..]);
    assert_eq!(map.chords_for("pianoRoll.duplicate"), &[ctrl_b][..]);
    assert_eq!(map.chords_for("playlist.deselect"), &[ctrl_d][..]);
    // a reload: keys.json read over FL's set, then the saved set applied
    map.set_shortcut_set(ShortcutSet::LiveReaper);
    let json = map.overrides_json();
    let mut again = KeyMap::new();
    assert!(again.load_json(&json, &mut Vec::new()));
    again.set_shortcut_set(ShortcutSet::LiveReaper);
    assert!(again.chords_for("pianoRoll.deselect") == map.chords_for("pianoRoll.deselect"));
    assert!(again.chords_for("playlist.duplicate") == map.chords_for("playlist.duplicate"));
    assert_eq!(again.chords_for("playlist.deselect"), &[ctrl_shift_a][..]);
    assert_eq!(shortcut_set_from_id(shortcut_set_id(ShortcutSet::LiveReaper)), ShortcutSet::LiveReaper);
    assert_eq!(shortcut_set_from_id("x"), ShortcutSet::Fl);
}

#[test]
fn ctrl_n_is_save_new_version_in_pattern_layout() {
    // Q5fix190rs q5fix190rs_ctrl_n_is_save_new_version_in_the_pattern_layout
    let ctrl_n = ch('N' as i32, keys::CTRL);
    let ctrl_alt_s = ch('S' as i32, keys::CTRL | keys::ALT);
    let mut m = KeyMap::new();
    assert_eq!(m.find(&ctrl_n, keymap::Context::Global, false), "file.new");
    m.set_fl_file_keys(true);
    assert_eq!(m.find(&ctrl_n, keymap::Context::Global, false), "file.saveNewVersion");
    assert_eq!(m.find(&ctrl_alt_s, keymap::Context::Global, false), "file.saveNewVersion"); // (LYNX's key stays too)
    assert!(m.chords_for("file.new").is_empty() && m.is_default("file.new") && m.is_default("file.saveNewVersion"));
    assert_eq!(m.overrides_json(), KeyMap::new().overrides_json()); // (nothing to save: the layout's defaults)
    assert!(m.conflicts().is_empty());
    m.set_fl_file_keys(false);
    assert_eq!(m.find(&ctrl_n, keymap::Context::Global, false), "file.new");
    assert_eq!(m.chords_for("file.saveNewVersion"), &[ctrl_alt_s][..]);

    // the user gave New project keys of his own (Ctrl+N among them): they stay, and Save new version doesn't take Ctrl+N
    let mut own = KeyMap::new();
    assert!(own.load_json("{\"file.new\": [\"Ctrl+N\", \"Ctrl+Shift+N\"]}", &mut Vec::new()));
    own.set_fl_file_keys(true);
    assert_eq!(own.chords_for("file.new").len(), 2);
    assert_eq!(own.find(&ctrl_n, keymap::Context::Global, false), "file.new");
    assert_eq!(own.chords_for("file.saveNewVersion"), &[ctrl_alt_s][..]);

    // Ctrl+N given to another action: that one keeps it; New project loses its default key in the Pattern layout
    let mut other = KeyMap::new();
    assert!(other.load_json("{\"file.saveAs\": [\"Ctrl+N\"]}", &mut Vec::new()));
    other.set_fl_file_keys(true);
    assert_eq!(other.find(&ctrl_n, keymap::Context::Global, false), "file.saveAs");
    assert_eq!(other.chords_for("file.saveNewVersion"), &[ctrl_alt_s][..]);

    // a choice made in the Pattern layout survives keys.json and the next start
    let mut pattern = KeyMap::new();
    pattern.set_fl_file_keys(true);
    pattern.set_chords("file.saveNewVersion", vec![ctrl_alt_s]);
    let mut next = KeyMap::new();
    assert!(next.load_json(&pattern.overrides_json(), &mut Vec::new()));
    next.set_fl_file_keys(true);
    assert_eq!(next.chords_for("file.saveNewVersion"), &[ctrl_alt_s][..]);
    assert!(next.find(&ctrl_n, keymap::Context::Global, false).is_empty());
    // "Reset to default" in the Pattern layout gives FL's keys back
    assert_eq!(next.defaults_for("file.saveNewVersion"), vec![ctrl_n, ctrl_alt_s]);
    assert!(next.defaults_for("file.new").is_empty());
}

#[test]
fn user_key_wins_over_panel_default() {
    // Issue12 issue12_user_key_wins_over_a_panel_default
    let mut map = KeyMap::new();
    assert!(map.conflicts().is_empty());
    assert_eq!(map.find(&ch('C' as i32, keys::NONE), keymap::Context::Playlist, false), "playlist.tool.knife");
    assert_eq!(map.find(&ch('C' as i32, keys::NONE), keymap::Context::PianoRoll, false), "pianoRoll.tool.knife");
    assert_eq!(map.find(&ch('S' as i32, keys::NONE), keymap::Context::Playlist, false), "playlist.tool.slip");
    assert_eq!(map.find(&ch('S' as i32, keys::NONE), keymap::Context::PianoRoll, false), "pianoRoll.slide");
    assert_eq!(map.find(&ch('N' as i32, keys::NONE), keymap::Context::PianoRoll, false), "pianoRoll.tool.drumPaint");
    assert!(map.find(&ch('N' as i32, keys::NONE), keymap::Context::Playlist, false).is_empty()); // (no drum brush in the Playlist)
    assert!(map.find(&ch('C' as i32, keys::NONE), keymap::Context::Playlist, true).is_empty()); // typing piano on: the letter plays a note
    assert!(map.find_user_bound(&ch('C' as i32, keys::NONE), keymap::Context::Playlist, false).is_empty()); // nothing chosen by the user yet

    map.set_chords("transport.metronome", vec![ch('C' as i32, keys::NONE)]);
    for focus in [
        keymap::Context::Global, keymap::Context::ChannelRack, keymap::Context::PianoRoll,
        keymap::Context::Playlist, keymap::Context::Mixer, keymap::Context::Browser,
    ] {
        assert_eq!(map.find_user_bound(&ch('C' as i32, keys::NONE), focus, false), "transport.metronome", "{focus:?}");
    }
    assert!(map.find_user_bound(&ch('C' as i32, keys::NONE), keymap::Context::Playlist, true).is_empty()); // the typing piano still owns the letter
    assert!(map.find_user_bound(&ch('M' as i32, keys::CTRL), keymap::Context::Global, false).is_empty()); // the old default key is gone
    assert_eq!(map.shadowed_by(&ch('C' as i32, keys::NONE), "transport.metronome").len(), 2);

    // a tool moved to another key works there, and its old letter is free
    map.set_chords("playlist.tool.knife", vec![ch('X' as i32, keys::NONE)]);
    assert_eq!(map.find_user_bound(&ch('X' as i32, keys::NONE), keymap::Context::Playlist, false), "playlist.tool.knife");
    assert!(map.find_user_bound(&ch('X' as i32, keys::NONE), keymap::Context::PianoRoll, false).is_empty());
    // both the user's: the focused panel's wins in the panel
    map.set_chords("pianoRoll.tool.listen", vec![ch('C' as i32, keys::NONE)]);
    assert_eq!(map.find_user_bound(&ch('C' as i32, keys::NONE), keymap::Context::PianoRoll, false), "pianoRoll.tool.listen");
    assert_eq!(map.find_user_bound(&ch('C' as i32, keys::NONE), keymap::Context::Playlist, false), "transport.metronome");
}

#[test]
fn every_action_takes_a_user_key() {
    // Issue12 issue12_every_action_takes_a_user_key
    let picks = [
        ch('C' as i32, keys::NONE),
        ch('Q' as i32, keys::CTRL | keys::SHIFT),
        ch(key::F3, keys::ALT),
        ch('K' as i32, keys::CTRL),
    ];
    for a in ACTIONS {
        for c in picks {
            if a.defaults.contains(&c) {
                continue;
            }
            let mut map = KeyMap::new();
            map.set_chords(a.id, vec![c]);
            let focus = if a.context == keymap::Context::Global { keymap::Context::Playlist } else { a.context };
            assert_eq!(map.find_user_bound(&c, focus, false), a.id, "{} {:?}", a.id, c);
            assert!(map.find(&c, focus, false) == *a.id || map.find_user_bound(&c, focus, false) == *a.id, "{} {:?}", a.id, c);
        }
    }
}

#[test]
fn secondary_windows_run_global_shortcuts() {
    // Issue12 issue12_secondary_windows_run_the_global_shortcuts
    let mut map = KeyMap::new();
    assert_eq!(map.find_from_secondary_window(&ch(key::SPACE, keys::NONE), false, false), "transport.playStop");
    assert_eq!(map.find_from_secondary_window(&ch(key::F12, keys::NONE), false, false), "view.closeWindows");
    assert_eq!(map.find_from_secondary_window(&ch(key::F10, keys::NONE), false, false), "view.midiSettings");
    assert_eq!(map.find_from_secondary_window(&ch('M' as i32, keys::CTRL), false, false), "transport.metronome");
    assert!(map.find_from_secondary_window(&ch('C' as i32, keys::NONE), false, false).is_empty()); // the Playlist's Knife stays the Playlist's
    assert!(map.find_from_secondary_window(&ch(key::ESCAPE, keys::NONE), false, false).is_empty()); // Esc closes the window
    // the user's key for a global action works there too (the 'C' Metronome of the report)
    map.set_chords("transport.metronome", vec![ch('C' as i32, keys::NONE)]);
    assert_eq!(map.find_from_secondary_window(&ch('C' as i32, keys::NONE), false, false), "transport.metronome");
    // typing into a text field: its letters, Space, arrows, Enter are text; F-keys and Ctrl chords still work
    assert!(map.find_from_secondary_window(&ch('C' as i32, keys::NONE), true, false).is_empty());
    assert!(map.find_from_secondary_window(&ch(key::SPACE, keys::NONE), true, false).is_empty());
    assert!(map.find_from_secondary_window(&ch(key::LEFT, keys::NONE), true, false).is_empty());
    assert_eq!(map.find_from_secondary_window(&ch(key::F12, keys::NONE), true, false), "view.closeWindows");
    // the typing piano owns its letters
    assert!(map.find_from_secondary_window(&ch('C' as i32, keys::NONE), false, true).is_empty());
}

#[test]
fn f10_f11_and_function_key_bindings() {
    // Issues167o issue23_f10_f11_toggle_settings_like_fl + issue23_fl_function_keys_and_the_sheet_list
    assert_eq!(settings_key_press(false, -1, 5), SettingsKey::Open);
    assert_eq!(settings_key_press(true, 5, 5), SettingsKey::Close);
    assert_eq!(settings_key_press(true, 1, 5), SettingsKey::SwitchPage);

    let mut map = KeyMap::new();
    assert!(map.conflicts().is_empty());
    assert_eq!(map.find(&ch(key::F12, keys::CTRL), keymap::Context::Global, false), "view.closeUnfocusedWindows");
    assert_eq!(map.find(&ch(key::F7, keys::ALT), keymap::Context::Global, false), "view.touchKeyboard");
    assert_eq!(map.find(&ch(key::F8, keys::NONE), keymap::Context::Global, false), "view.pluginPicker");
    assert_eq!(map.find(&ch(key::F1, keys::NONE), keymap::Context::Global, false), "help.shortcuts");
    let list = map.function_key_bindings();
    assert!(list.len() >= 20);
    assert_eq!(list.first().unwrap().chord, ch(key::F1, keys::NONE));
    assert_eq!(list.first().unwrap().action_id, "help.shortcuts");
    assert_eq!(list.last().unwrap().chord.key, key::F12);
    for w in list.windows(2) {
        assert!(w[0].chord.key <= w[1].chord.key);
    }
    let at = |c: Chord| list.iter().position(|b| b.chord == c).map(|i| i as i32).unwrap_or(-1);
    assert!(at(ch(key::F4, keys::NONE)) >= 0 && at(ch(key::F4, keys::NONE)) < at(ch(key::F4, keys::SHIFT)));
    assert!(at(ch(key::F4, keys::SHIFT)) < at(ch(key::F4, keys::CTRL)));
    assert!(at(ch(key::F8, keys::NONE)) < at(ch(key::F8, keys::SHIFT)) && at(ch(key::F8, keys::SHIFT)) < at(ch(key::F8, keys::ALT)));
    assert!(at(ch(key::F2, keys::NONE)) >= 0); // the pattern's rename (global) and the Browser's / Mixer's own F2
    // a key the user chose shows up in place of the default
    map.set_chords("help.shortcuts", vec![ch(key::F3, keys::NONE)]);
    let changed = map.function_key_bindings();
    assert_eq!(changed.first().unwrap().chord, ch(key::F2, keys::NONE));
    assert!(changed.iter().any(|b| b.chord == ch(key::F3, keys::NONE) && b.action_id == "help.shortcuts"));
}

#[test]
fn shortcut_manager_helpers() {
    // PrefsTests keymap_shortcut_manager_helpers
    let mut map = KeyMap::new();
    assert_eq!(map.overrides_json(), "{\n}\n"); // nothing changed
    assert!(map.is_default("pattern.next"));

    // the chord of an existing global action, asked for another global action: reported as taken
    let play = map.chords_for("transport.playStop").to_vec();
    assert!(!play.is_empty());
    let users = map.actions_with(&play[0], keymap::Context::Global, "transport.pause");
    assert_eq!(users, vec!["transport.playStop".to_string()]);
    assert!(map.actions_with(&play[0], keymap::Context::Global, "transport.playStop").is_empty());

    let f9 = ch(key::F9, keys::CTRL | keys::SHIFT);
    assert!(map.actions_with(&f9, keymap::Context::Global, "").is_empty());
    map.set_chords("pattern.next", vec![f9]);
    assert!(!map.is_default("pattern.next"));
    let json = map.overrides_json();
    assert_eq!(json, "{\n  \"$keymap\": \"2\",\n  \"pattern.next\": [\"Ctrl+Shift+F9\"]\n}\n"); // (round 190uk: the file's version first)
    assert_eq!(map.actions_with(&f9, keymap::Context::Global, "").len(), 1);

    // the overrides read back give the same map
    let mut back = KeyMap::new();
    let mut errors = Vec::new();
    assert!(back.load_json(&json, &mut errors) && errors.is_empty());
    assert_eq!(back.chords_for("pattern.next"), map.chords_for("pattern.next"));
    assert_eq!(back.to_json(), map.to_json());

    // malformed JSON is refused, unknown/unreadable entries reported and skipped
    let mut bad = KeyMap::new();
    let mut errors = Vec::new();
    assert!(!bad.load_json("[1,2]", &mut errors));
    assert!(bad.load_json("{\"nope\": \"Ctrl+Q\", \"pattern.next\": \"F13\"}", &mut errors));
    assert_eq!(errors.len(), 2, "{errors:?}");

    map.set_chords("transport.playStop", vec![]);
    assert!(map.overrides_json().contains("\"transport.playStop\": []"));
}

#[test]
fn typing_piano_action_and_find() {
    // Typing168t (the KeyMap parts)
    let a = find_action("view.typingPiano").unwrap();
    assert!(a.description.starts_with("Typing keyboard to piano"));
    let map = KeyMap::new();
    let chords = map.chords_for("view.typingPiano");
    assert!(!chords.is_empty() && keys::to_string(&chords[0]) == "Ctrl+T");
    // Ctrl+T itself never plays a note, so it can always switch the piano off again
    assert!(!KeyMap::plays_note(&chords[0], true));
    // with the Playlist focused Ctrl+T adds an "Auto" time marker; piano on or off; elsewhere the toggle
    assert_eq!(map.find(&ch('T' as i32, keys::CTRL), keymap::Context::Playlist, true), "playlist.markerAuto");
    assert_eq!(map.find(&ch('T' as i32, keys::CTRL), keymap::Context::PianoRoll, true), "pianoRoll.markerAuto");
    assert_eq!(map.find(&ch('T' as i32, keys::CTRL), keymap::Context::ChannelRack, true), "view.typingPiano");
    assert_eq!(map.find(&ch('T' as i32, keys::CTRL), keymap::Context::Mixer, true), "view.typingPiano");
    // piano on: a non-note letter is swallowed too (FL: K, next channel, did nothing in the Piano roll)
    assert_eq!(map.find(&ch('K' as i32, keys::NONE), keymap::Context::PianoRoll, false), "pianoRoll.nextChannel");
    assert!(map.find(&ch('K' as i32, keys::NONE), keymap::Context::PianoRoll, true).is_empty());
    assert!(KeyMap::plays_note(&ch('P' as i32, keys::NONE), true) && KeyMap::plays_note(&ch('R' as i32, keys::NONE), true));
    assert!(KeyMap::secondary_window_plays_note(true, false) && !KeyMap::secondary_window_plays_note(true, true));
    // Alt + a tool letter picks the tool while the piano is on (FL 2026, round 190ri)
    assert_eq!(map.find_tool_with_alt(&ch('C' as i32, keys::ALT), keymap::Context::Playlist, true), "playlist.tool.knife");
    assert_eq!(map.find_tool_with_alt(&ch('E' as i32, keys::ALT), keymap::Context::Playlist, true), "playlist.tool.lasso");
    assert!(map.find_tool_with_alt(&ch('C' as i32, keys::ALT), keymap::Context::Playlist, false).is_empty());
    assert!(map.find_tool_with_alt(&ch('C' as i32, keys::ALT), keymap::Context::PianoRoll, true).is_empty()); // Alt+C colours notes there
}

#[test]
fn conflicts_same_context_one_pair_per_action_pair() {
    // KeyMap::conflicts (core/KeyMap.cpp): contextsOverlap is a == b, and a pair is listed once
    // however many chords the two actions share.
    let mut map = KeyMap::new();
    let k = ch('K' as i32, keys::CTRL | keys::SHIFT | keys::ALT);
    let l = ch('L' as i32, keys::CTRL | keys::SHIFT | keys::ALT);
    let a = "transport.playStop";
    let b = "transport.pause";
    let panel = "playlist.selectAll";
    map.set_chords(a, vec![k, l]);
    map.set_chords(b, vec![k, l]);
    map.set_chords(panel, vec![k]);

    let pairs = map.conflicts();
    let count = |x: &str, y: &str| {
        pairs.iter().filter(|(p, q)| (p == x && q == y) || (p == y && q == x)).count()
    };
    assert_eq!(count(a, b), 1); // one pair though two shared chords
    assert_eq!(count(a, panel), 0); // a global action and a panel's never conflict
    assert_eq!(count(b, panel), 0);

    for (i, (x, y)) in pairs.iter().enumerate() {
        assert_ne!(x, y);
        assert_eq!(find_action(x).unwrap().context, find_action(y).unwrap().context);
        assert!(map.chords_for(x).iter().any(|c| map.chords_for(y).contains(c)));
        assert!(!pairs[..i].contains(&(x.clone(), y.clone())));
    }
}

#[test]
fn shadowed_by_context_laws() {
    // KeyMap::shadowedBy (core/KeyMap.cpp): same-context actions are skipped, and two different
    // panels never meet; a global action meets every panel. One entry per action, not per chord.
    let mut map = KeyMap::new();
    let space = ch(key::SPACE, keys::NONE);
    let playlist = "playlist.selectAll";
    let piano = "pianoRoll.selectAll";
    map.set_chords(playlist, vec![space, space]);
    map.set_chords(piano, vec![space]);

    let owner = "transport.playStop";
    let got = map.shadowed_by(&space, owner);
    assert_eq!(got.iter().filter(|id| *id == playlist).count(), 1); // chord twice, action once
    assert!(got.contains(&piano.to_string()));
    assert!(!got.contains(&owner.to_string()));
    for id in &got {
        assert_ne!(find_action(id).unwrap().context, keymap::Context::Global);
        assert!(map.chords_for(id).contains(&space));
    }

    let got = map.shadowed_by(&space, playlist);
    assert!(got.contains(&owner.to_string()));
    assert!(!got.contains(&piano.to_string())); // another panel never meets this one
    assert!(!got.contains(&playlist.to_string()));
    for id in &got {
        let context = find_action(id).unwrap().context;
        assert!(context == keymap::Context::Global || context == keymap::Context::Playlist);
    }

    assert!(map.shadowed_by(&space, "no.such.action").is_empty());
    assert!(map.shadowed_by(&ch(0, keys::NONE), owner).is_empty());

    // the whole map: exactly the C++ loop's actions, in actions() order
    let current: Vec<Vec<Chord>> = ACTIONS.iter().map(|a| map.chords_for(a.id).to_vec()).collect();
    for (i, owner) in ACTIONS.iter().enumerate() {
        for c in &current[i] {
            let mut expected = Vec::new();
            for (j, other) in ACTIONS.iter().enumerate() {
                if other.id == owner.id || other.context == owner.context {
                    continue;
                }
                if owner.context != keymap::Context::Global && other.context != keymap::Context::Global {
                    continue;
                }
                if current[j].contains(c) {
                    expected.push(other.id.to_string());
                }
            }
            assert_eq!(map.shadowed_by(c, owner.id), expected, "{} {:?}", owner.id, c);
        }
    }
}

#[test]
fn actions_with_exact_context_and_except_laws() {
    // KeyMap::actionsWith (core/KeyMap.cpp): the same context only, `except` left out, one id per
    // action (not per chord), in actions() order.
    let map = KeyMap::new();
    for a in ACTIONS {
        let Some(&c) = map.chords_for(a.id).first() else { continue };
        let got = map.actions_with(&c, a.context, a.id);
        assert!(!got.contains(&a.id.to_string()));
        let expected: Vec<String> = ACTIONS
            .iter()
            .filter(|b| b.context == a.context && b.id != a.id && map.chords_for(b.id).contains(&c))
            .map(|b| b.id.to_string())
            .collect();
        assert_eq!(got, expected, "{} {:?}", a.id, c);
    }

    let mut map = KeyMap::new();
    let c = ch('K' as i32, keys::CTRL | keys::SHIFT | keys::ALT);
    map.set_chords("rack.clone", vec![c, c]);
    map.set_chords("rack.deleteSelected", vec![c]);
    let got = map.actions_with(&c, keymap::Context::ChannelRack, "");
    let expected: Vec<String> = ACTIONS
        .iter()
        .filter(|b| b.context == keymap::Context::ChannelRack && map.chords_for(b.id).contains(&c))
        .map(|b| b.id.to_string())
        .collect();
    assert_eq!(got, expected);
    assert_eq!(got.iter().filter(|id| *id == "rack.clone").count(), 1);
    assert!(!map.actions_with(&c, keymap::Context::ChannelRack, "rack.clone").contains(&"rack.clone".to_string()));
    assert!(map.actions_with(&ch(0, keys::NONE), keymap::Context::ChannelRack, "").is_empty());
}
