//! Ported from `tests/Rollup027Tests.inc` (`rollup027_ableton_style_keys_do_not_hide_fl_layout_globals`),
//! `tests/Details190imTests.inc` (`details190im_live_keys_0_and_ctrl_e_only_in_clip_launch`) and
//! `tests/Q5fix190rsTests.inc` (`q5fix190rs_clip_launch_track_keys`): the `SessionKeys.h` parts.
//! The key-map halves of those tests (the globals the chords belong to) stay with the key map.

use lynx_core::layoutstyle::{self, Style};
use lynx_core_h::session_keys::{
    default_key_acts, default_key_acts_current, menu_key, menu_key_current, menu_key_on_os, Command, ALL,
};
use lynx_platform::modmap::Os;

// Round 190cm: the Ableton-style keys that clash with a global of the key map act as default keys only in the
// Clip-launch layout; in FL's layout (and Simple) the chord is not taken, so the global keeps it.
#[test]
fn rollup027_session_keys_only_in_clip_launch() {
    for c in [Command::GridNewMidiClip, Command::AudioInsertWarpMarkers, Command::AudioQuantize] {
        assert!(default_key_acts(c, Style::ClipLaunch));
        assert!(!default_key_acts(c, Style::Pattern) && !default_key_acts(c, Style::Simple));
        // the menu row shows a key only where it acts
        assert!(menu_key(c, Style::Pattern).is_empty() && menu_key(c, Style::Simple).is_empty());
        assert!(menu_key(c, Style::ClipLaunch).starts_with("\tCtrl+"));
    }
    assert_eq!(menu_key(Command::GridNewMidiClip, Style::ClipLaunch), "\tCtrl+Shift+M");
    assert_eq!(menu_key(Command::AudioInsertWarpMarkers, Style::ClipLaunch), "\tCtrl+I");
    assert_eq!(menu_key(Command::AudioQuantize, Style::ClipLaunch), "\tCtrl+U");
    // the style the main window shows is what the panels ask (Pattern until it says otherwise)
    let before = layoutstyle::current();
    layoutstyle::set_current(Style::Pattern);
    assert!(!default_key_acts_current(Command::AudioInsertWarpMarkers) && menu_key_current(Command::GridNewMidiClip).is_empty());
    layoutstyle::set_current(Style::ClipLaunch);
    assert!(default_key_acts_current(Command::AudioInsertWarpMarkers) && default_key_acts_current(Command::GridNewMidiClip));
    layoutstyle::set_current(before);
}

// Round 190im: 0 (deactivate the selected clip) and Ctrl+E (split) act only in the Clip-launch layout
#[test]
fn details190im_session_keys_0_and_ctrl_e_only_in_clip_launch() {
    for c in [Command::GridDeactivateClip, Command::SplitClips] {
        assert!(default_key_acts(c, Style::ClipLaunch));
        assert!(!default_key_acts(c, Style::Pattern) && !default_key_acts(c, Style::Simple));
        assert!(menu_key(c, Style::Pattern).is_empty() && menu_key(c, Style::Simple).is_empty());
    }
    assert_eq!(menu_key(Command::GridDeactivateClip, Style::ClipLaunch), "\t0");
    assert_eq!(menu_key(Command::SplitClips, Style::ClipLaunch), "\tCtrl+E");
}

// G-30 (round 190rs): Live's track keys in the clip grid, Clip-launch layout only
#[test]
fn q5fix190rs_clip_launch_track_keys() {
    assert_eq!(menu_key(Command::GridDuplicateTrack, Style::ClipLaunch), "\tCtrl+D");
    assert_eq!(menu_key(Command::GridDeleteTrack, Style::ClipLaunch), "\tDel");
    assert_eq!(menu_key(Command::GridInsertMidiTrack, Style::ClipLaunch), "\tCtrl+Shift+T");
    assert_eq!(menu_key(Command::GridInsertReturnTrack, Style::ClipLaunch), "\tCtrl+Alt+T");
    for c in [
        Command::GridDuplicateTrack,
        Command::GridDeleteTrack,
        Command::GridInsertMidiTrack,
        Command::GridInsertReturnTrack,
    ] {
        assert!(menu_key(c, Style::Pattern).is_empty() && menu_key(c, Style::Simple).is_empty());
    }
}

// Every command's menu key in the Clip-launch layout, from the C++ header's switch; empty in the other layouts.
// (MidiMapMode is on a non-Mac host here; the Mac branch is round 190uk, checked below per-OS.)
#[test]
fn session_keys_menu_key_per_command() {
    let keys = [
        (Command::GridInsertScene, "\tCtrl+I"),
        (Command::GridCaptureInsertScene, "\tCtrl+Shift+I"),
        (Command::GridRename, "\tCtrl+R"),
        (Command::DrawMode, "\tB"),
        (Command::MidiMapMode, "\tCtrl+M"),
        (Command::KeyMapMode, "\tCtrl+K"),
        (Command::FreezeTrack, "\tCtrl+Shift+Alt+F"),
        (Command::GridCropClip, "\tCtrl+Shift+J"),
        (Command::GridFollowChain, "\tCtrl+Shift+Enter"),
    ];
    for (c, key) in keys {
        assert_eq!(menu_key_on_os(c, Style::ClipLaunch, Os::Linux), key);
        assert_eq!(menu_key_on_os(c, Style::ClipLaunch, Os::Windows), key);
        assert!(menu_key_on_os(c, Style::Pattern, Os::Linux).is_empty());
        assert!(menu_key_on_os(c, Style::Simple, Os::Linux).is_empty());
    }
    for c in ALL {
        assert!(default_key_acts(c, Style::ClipLaunch));
        assert!(!default_key_acts(c, Style::Pattern) && !default_key_acts(c, Style::Simple));
        assert!(menu_key_on_os(c, Style::Pattern, Os::Linux).is_empty());
        assert!(menu_key_on_os(c, Style::Simple, Os::Linux).is_empty());
    }
    assert_eq!(ALL.len(), 18);
}

// Round 190uk affects MIDI Map Mode only: every other command keeps its key on a Mac, in every OS branch
#[test]
fn session_keys_mac_keeps_every_other_key() {
    for c in ALL {
        if c == Command::MidiMapMode {
            assert_eq!(menu_key_on_os(c, Style::ClipLaunch, Os::Mac), "");
        } else {
            assert_eq!(
                menu_key_on_os(c, Style::ClipLaunch, Os::Mac),
                menu_key_on_os(c, Style::ClipLaunch, Os::Linux),
                "{c:?}"
            );
            assert_eq!(menu_key_on_os(c, Style::ClipLaunch, Os::Mac), menu_key_on_os(c, Style::ClipLaunch, Os::Windows));
        }
        assert_eq!(menu_key_on_os(c, Style::Pattern, Os::Mac), "");
        assert_eq!(menu_key_on_os(c, Style::Simple, Os::Mac), "");
    }
}

// Ctrl+I is shared: insert warp markers (audio editor) and Insert Scene (clip grid) — the focused panel decides
#[test]
fn session_keys_ctrl_i_shared_by_two_commands() {
    assert_eq!(menu_key(Command::AudioInsertWarpMarkers, Style::ClipLaunch), "\tCtrl+I");
    assert_eq!(menu_key(Command::GridInsertScene, Style::ClipLaunch), "\tCtrl+I");
    assert_eq!(
        menu_key(Command::AudioInsertWarpMarkers, Style::ClipLaunch),
        menu_key(Command::GridInsertScene, Style::ClipLaunch)
    );
}

// The `_current` overloads follow the style the main window shows, for every command and layout
#[test]
fn session_keys_current_overloads_follow_every_layout() {
    let before = layoutstyle::current();
    for style in [Style::Pattern, Style::Simple] {
        layoutstyle::set_current(style);
        for c in ALL {
            assert!(!default_key_acts_current(c), "{c:?} in {style:?}");
            assert_eq!(menu_key_current(c), "", "{c:?} in {style:?}");
        }
    }
    layoutstyle::set_current(Style::ClipLaunch);
    for c in ALL {
        assert!(default_key_acts_current(c), "{c:?}");
        assert_eq!(menu_key_current(c), menu_key(c, Style::ClipLaunch), "{c:?}");
    }
    assert_eq!(menu_key_current(Command::GridNewMidiClip), "\tCtrl+Shift+M");
    layoutstyle::set_current(before);
}

// `menu_key` (no OS argument) is the host-OS branch: Ctrl+M anywhere but a Mac
#[test]
fn session_keys_menu_key_uses_host_os() {
    #[cfg(target_os = "macos")]
    assert_eq!(menu_key(Command::MidiMapMode, Style::ClipLaunch), "");
    #[cfg(not(target_os = "macos"))]
    assert_eq!(menu_key(Command::MidiMapMode, Style::ClipLaunch), "\tCtrl+M");
    assert_eq!(menu_key(Command::MidiMapMode, Style::Pattern), "");
}

// Round 190uk (issue #378): on a Mac ⌘M is macOS's Minimize, so MIDI Map Mode shows no menu key there
#[test]
fn session_keys_midi_map_mode_hidden_on_mac() {
    assert_eq!(menu_key_on_os(Command::MidiMapMode, Style::ClipLaunch, Os::Mac), "");
    assert_eq!(menu_key_on_os(Command::MidiMapMode, Style::ClipLaunch, Os::Windows), "\tCtrl+M");
    assert_eq!(menu_key_on_os(Command::MidiMapMode, Style::ClipLaunch, Os::Linux), "\tCtrl+M");
    // the other commands keep their key on a Mac
    assert_eq!(menu_key_on_os(Command::KeyMapMode, Style::ClipLaunch, Os::Mac), "\tCtrl+K");
    assert_eq!(menu_key_on_os(Command::GridFollowChain, Style::ClipLaunch, Os::Mac), "\tCtrl+Shift+Enter");
}
