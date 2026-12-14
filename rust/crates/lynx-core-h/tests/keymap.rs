//! Ported from the `findAction` checks in `tests/Details190ihTests.inc`, `tests/Details190ldTests.inc`
//! and `tests/Feat132Tests.inc`, plus the `conflicts().empty()` checks many C++ suites run on a default
//! KeyMap (here: on the defaults table). The remappable KeyMap class itself is not ported in this crate.

use lynx_core_h::keymap::{actions, find_action, Context, ACTIONS};
use lynx_platform::keys::{self, key, Chord};
use std::collections::HashSet;

// The FL-layout globals the Live/SessionKeys tests pin by their default chords
#[test]
fn find_action_defaults_for_the_fl_layout_globals() {
    let metronome = find_action("transport.metronome").expect("transport.metronome");
    assert_eq!(metronome.defaults[0], Chord::new('M' as i32, keys::CTRL));
    assert_eq!(metronome.context, Context::Global);

    let typing = find_action("view.typingPiano").expect("view.typingPiano");
    assert_eq!(typing.defaults[0], Chord::new('T' as i32, keys::CTRL));
    assert_eq!(typing.context, Context::Global);

    let from_start = find_action("transport.playFromStart").expect("transport.playFromStart");
    assert_eq!(from_start.defaults[0], Chord::new(key::SPACE, keys::SHIFT));
    assert_eq!(from_start.context, Context::Global);
}

// Details190ld: the tool actions' descriptions, and the Browser's live preview (Enter+Shift)
#[test]
fn find_action_tool_descriptions_and_browser_preview() {
    assert_eq!(find_action("pianoRoll.tool.pencil").unwrap().description, "Tool: Draw");
    assert_eq!(find_action("playlist.tool.knife").unwrap().description, "Tool: Slice");
    assert_eq!(find_action("playlist.tool.listen").unwrap().description, "Tool: Playback");

    let preview = find_action("browser.previewLive").expect("browser.previewLive");
    assert_eq!(preview.context, Context::Browser);
    assert_eq!(preview.defaults, &[Chord::new(key::ENTER, keys::SHIFT)]);
}

// Feat132: actions added in later rounds are findable
#[test]
fn find_action_feat132_actions_exist() {
    for id in ["view.audioEditor", "view.tempoTapper", "rack.pianoRollView"] {
        assert!(find_action(id).is_some(), "{id}");
    }
    // view.audioEditor has no key by default
    assert!(find_action("view.audioEditor").unwrap().defaults.is_empty());
}

// Unknown, empty, padded and differently-cased ids find nothing; a hit is the table's own entry
#[test]
fn find_action_misses_and_identity() {
    for id in ["", "nope", "transport", "transport.metronome ", " transport.metronome", "Transport.metronome", "transport.Metronome"] {
        assert!(find_action(id).is_none(), "{id:?}");
    }
    let a = find_action("transport.metronome").unwrap();
    assert!(ACTIONS.iter().any(|x| std::ptr::eq(x, a)));
    assert_eq!(actions(), ACTIONS);
}

// The table as a whole: 420 literal entries + 38 loop-generated (patterns, markers, rack mute/solo),
// unique ids, no shared default chord inside one context (the C++ suites' conflicts().empty())
#[test]
fn defaults_table_shape_and_no_conflicts() {
    assert_eq!(ACTIONS.len(), 458);
    assert_eq!(ACTIONS.first().unwrap().id, "transport.playStop");
    assert_eq!(ACTIONS.last().unwrap().id, "rack.solo10");

    let mut ids = HashSet::new();
    for a in ACTIONS {
        assert!(ids.insert(a.id), "duplicate id {}", a.id);
        assert!(!a.description.is_empty(), "{}", a.id);
        let mut chords = HashSet::new();
        for c in a.defaults {
            assert!(chords.insert(*c), "repeated chord in {}", a.id);
        }
    }

    for (i, a) in ACTIONS.iter().enumerate() {
        for b in &ACTIONS[i + 1..] {
            if a.context != b.context {
                continue;
            }
            for c in a.defaults {
                assert!(!b.defaults.contains(c), "{} and {} share {:?} in {:?}", a.id, b.id, c, a.context);
            }
        }
    }
}

// The loop-generated tail of makeActions(): numpad pattern selects, marker jumps (no keys), rack mute/solo
#[test]
fn defaults_table_loop_generated_tail() {
    for n in 1..=9 {
        let a = find_action(&format!("pattern.select{n}")).unwrap();
        assert_eq!(a.context, Context::Global);
        assert_eq!(a.defaults, &[Chord::new(key::NUMPAD0 + n, keys::NONE)]);
        let m = find_action(&format!("playlist.jumpMarker{n}")).unwrap();
        assert_eq!(m.context, Context::Playlist);
        assert!(m.defaults.is_empty());
    }
    for n in 1..=10 {
        let digit = if n == 10 { '0' as i32 } else { ('0' as i32) + n };
        let mute = find_action(&format!("rack.mute{n}")).unwrap();
        assert_eq!(mute.context, Context::ChannelRack);
        assert_eq!(mute.defaults, &[Chord::new(digit, keys::NONE)]);
        let solo = find_action(&format!("rack.solo{n}")).unwrap();
        assert_eq!(solo.context, Context::ChannelRack);
        assert_eq!(solo.defaults, &[Chord::new(digit, keys::CTRL)]);
    }
}

// Multi-chord defaults keep the C++ order; the piano flags match the table's counts (22 while, 3 before)
#[test]
fn defaults_table_multi_chord_and_piano_flags() {
    assert_eq!(
        find_action("playlist.zoom1").unwrap().defaults,
        &[Chord::new('1' as i32, keys::SHIFT), Chord::new('1' as i32, keys::NONE)]
    );
    assert_eq!(
        find_action("browser.historyBack").unwrap().defaults,
        &[Chord::new(key::BACKSPACE, keys::NONE), Chord::new('[' as i32, keys::CTRL)]
    );

    let toggle = find_action("transport.toggleMode").unwrap();
    assert!(toggle.while_piano && !toggle.before_piano);
    let pitch_up = find_action("playlist.pitchClipsUp").unwrap();
    assert!(pitch_up.while_piano && pitch_up.before_piano);
    let play_stop = find_action("transport.playStop").unwrap();
    assert!(!play_stop.while_piano && !play_stop.before_piano);

    assert_eq!(ACTIONS.iter().filter(|a| a.while_piano).count(), 22);
    assert_eq!(ACTIONS.iter().filter(|a| a.before_piano).count(), 3);
}
