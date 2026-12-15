//! The Ableton-style default keys must not hide FL-layout globals (round 190cm, coordinator's
//! decision, and the rounds that added to it: 190ef, 190ff, 190im, gap190og, 190rs, 190ug).
//! They act as default keys only in the Clip-launch (Ableton-style) layout: there the panel's
//! key wins, as in the reference. In FL's Pattern layout and in the Simple layout the commands
//! stay in their menus without a key, the chord is not taken and falls through to the key map.
//!
//! Port of `core/SessionKeys.h` (header-only in the C++).

use crate::layoutstyle::{self, Style};
use crate::modifiermap::{host_os, Os};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    GridNewMidiClip,
    AudioInsertWarpMarkers,
    AudioQuantize,
    GridInsertScene,
    GridCaptureInsertScene,
    GridRename,
    DrawMode,
    MidiMapMode,
    KeyMapMode,
    /// Round 190ff: Freeze / Unfreeze Track, the clip grid focused.
    FreezeTrack,
    /// Round 190im (R12): 0 = Deactivate / Activate the selected clip, the clip grid focused.
    GridDeactivateClip,
    /// Round 190im (R12): Ctrl+E = Split the Playlist's selected clips.
    SplitClips,
    /// Round gap190og (detail-020): Ctrl+Shift+J = Crop Clip on the selected MIDI clip.
    GridCropClip,
    // Round 190rs (G-30): Live's track keys, the clip grid focused.
    GridDuplicateTrack,
    GridDeleteTrack,
    GridInsertMidiTrack,
    GridInsertReturnTrack,
    /// Round 190ug (session-048): Ctrl+Shift+Enter = Create Follow Action Chain.
    GridFollowChain,
}

pub const ALL: [Command; 18] = [
    Command::GridNewMidiClip,
    Command::AudioInsertWarpMarkers,
    Command::AudioQuantize,
    Command::GridInsertScene,
    Command::GridCaptureInsertScene,
    Command::GridRename,
    Command::DrawMode,
    Command::MidiMapMode,
    Command::KeyMapMode,
    Command::FreezeTrack,
    Command::GridDeactivateClip,
    Command::SplitClips,
    Command::GridCropClip,
    Command::GridDuplicateTrack,
    Command::GridDeleteTrack,
    Command::GridInsertMidiTrack,
    Command::GridInsertReturnTrack,
    Command::GridFollowChain,
];

/// Every one of these commands' default key acts in the Clip-launch layout only: the style,
/// not the command, decides (the C++ overload ignores its command argument the same way).
pub fn default_key_acts(_command: Command, style: Style) -> bool {
    style == Style::ClipLaunch
}

/// … in the layout the main window shows now.
pub fn default_key_acts_current(command: Command) -> bool {
    default_key_acts(command, layoutstyle::current())
}

/// The key's text for a menu row (`"\tCtrl+I"`), empty where the key does not act. The OS is
/// asked because on a Mac ⌘M is macOS's Minimize, so MIDI Map Mode shows no key there
/// (round 190uk, issue #378).
pub fn menu_key_on(command: Command, style: Style, os: Os) -> &'static str {
    if !default_key_acts(command, style) {
        return "";
    }
    match command {
        Command::GridNewMidiClip => "\tCtrl+Shift+M",
        Command::AudioInsertWarpMarkers => "\tCtrl+I",
        Command::AudioQuantize => "\tCtrl+U",
        Command::GridInsertScene => "\tCtrl+I",
        Command::GridCaptureInsertScene => "\tCtrl+Shift+I",
        Command::GridRename => "\tCtrl+R",
        Command::DrawMode => "\tB",
        Command::MidiMapMode => {
            if os == Os::Mac {
                ""
            } else {
                "\tCtrl+M"
            }
        }
        Command::KeyMapMode => "\tCtrl+K",
        Command::FreezeTrack => "\tCtrl+Shift+Alt+F",
        Command::GridDeactivateClip => "\t0",
        Command::SplitClips => "\tCtrl+E",
        Command::GridCropClip => "\tCtrl+Shift+J",
        Command::GridDuplicateTrack => "\tCtrl+D",
        Command::GridDeleteTrack => "\tDel",
        Command::GridInsertMidiTrack => "\tCtrl+Shift+T",
        Command::GridInsertReturnTrack => "\tCtrl+Alt+T",
        Command::GridFollowChain => "\tCtrl+Shift+Enter",
    }
}

/// `menu_key_on` on the host OS, as the C++ `menuKey(c, style)` does.
pub fn menu_key(command: Command, style: Style) -> &'static str {
    menu_key_on(command, style, host_os())
}

/// … in the layout (and on the OS) the main window shows now.
pub fn menu_key_current(command: Command) -> &'static str {
    menu_key(command, layoutstyle::current())
}

#[cfg(test)]
mod tests {
    use super::*;

    // rollup027_ableton_style_keys_do_not_hide_fl_layout_globals (Rollup027Tests.inc)
    #[test]
    fn ableton_style_keys_do_not_hide_fl_layout_globals() {
        for c in [Command::GridNewMidiClip, Command::AudioInsertWarpMarkers, Command::AudioQuantize] {
            assert!(default_key_acts(c, Style::ClipLaunch));
            assert!(!default_key_acts(c, Style::Pattern) && !default_key_acts(c, Style::Simple));
            // the menu row shows a key only where it acts
            assert!(menu_key_on(c, Style::Pattern, Os::LinuxOs).is_empty()
                && menu_key_on(c, Style::Simple, Os::LinuxOs).is_empty());
            assert!(menu_key_on(c, Style::ClipLaunch, Os::LinuxOs).rfind("\tCtrl+").is_some());
        }
        assert_eq!(menu_key(Command::GridNewMidiClip, Style::ClipLaunch), "\tCtrl+Shift+M");
        assert_eq!(menu_key(Command::AudioInsertWarpMarkers, Style::ClipLaunch), "\tCtrl+I");
        assert_eq!(menu_key(Command::AudioQuantize, Style::ClipLaunch), "\tCtrl+U");
        // the style the main window shows is what the panels ask (Pattern until it says otherwise);
        // saved and restored because `current` is process-wide
        let before = layoutstyle::current();
        layoutstyle::set_current(Style::Pattern);
        assert!(!default_key_acts_current(Command::AudioInsertWarpMarkers) && menu_key_current(Command::GridNewMidiClip).is_empty());
        layoutstyle::set_current(Style::ClipLaunch);
        assert!(default_key_acts_current(Command::AudioInsertWarpMarkers) && !menu_key_current(Command::GridNewMidiClip).is_empty());
        layoutstyle::set_current(before);
    }

    // details190im_live_keys_0_and_ctrl_e_only_in_clip_launch (Details190imTests.inc)
    #[test]
    fn live_keys_0_and_ctrl_e_only_in_clip_launch() {
        for c in [Command::GridDeactivateClip, Command::SplitClips] {
            assert!(default_key_acts(c, Style::ClipLaunch));
            assert!(!default_key_acts(c, Style::Pattern) && !default_key_acts(c, Style::Simple));
            assert!(menu_key(c, Style::Pattern).is_empty() && menu_key(c, Style::Simple).is_empty());
        }
        assert_eq!(menu_key(Command::GridDeactivateClip, Style::ClipLaunch), "\t0");
        assert_eq!(menu_key(Command::SplitClips, Style::ClipLaunch), "\tCtrl+E");
    }

    // q5fix190rs_clip_launch_track_keys (Q5fix190rsTests.inc)
    #[test]
    fn clip_launch_track_keys() {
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

    #[test]
    fn every_command_acts_only_in_clip_launch_and_menu_texts_match() {
        let expected: [(Command, &str); 18] = [
            (Command::GridNewMidiClip, "\tCtrl+Shift+M"),
            (Command::AudioInsertWarpMarkers, "\tCtrl+I"),
            (Command::AudioQuantize, "\tCtrl+U"),
            (Command::GridInsertScene, "\tCtrl+I"),
            (Command::GridCaptureInsertScene, "\tCtrl+Shift+I"),
            (Command::GridRename, "\tCtrl+R"),
            (Command::DrawMode, "\tB"),
            (Command::MidiMapMode, "\tCtrl+M"),
            (Command::KeyMapMode, "\tCtrl+K"),
            (Command::FreezeTrack, "\tCtrl+Shift+Alt+F"),
            (Command::GridDeactivateClip, "\t0"),
            (Command::SplitClips, "\tCtrl+E"),
            (Command::GridCropClip, "\tCtrl+Shift+J"),
            (Command::GridDuplicateTrack, "\tCtrl+D"),
            (Command::GridDeleteTrack, "\tDel"),
            (Command::GridInsertMidiTrack, "\tCtrl+Shift+T"),
            (Command::GridInsertReturnTrack, "\tCtrl+Alt+T"),
            (Command::GridFollowChain, "\tCtrl+Shift+Enter"),
        ];
        assert_eq!(ALL.len(), expected.len());
        for (c, text) in expected {
            assert!(default_key_acts(c, Style::ClipLaunch));
            assert!(!default_key_acts(c, Style::Pattern) && !default_key_acts(c, Style::Simple));
            assert_eq!(menu_key_on(c, Style::ClipLaunch, Os::LinuxOs), text);
            assert_eq!(menu_key_on(c, Style::ClipLaunch, Os::Windows), text);
            // on a Mac only MIDI Map Mode loses its key (⌘M is macOS's Minimize)
            let mac = menu_key_on(c, Style::ClipLaunch, Os::Mac);
            if c == Command::MidiMapMode {
                assert_eq!(mac, "");
            } else {
                assert_eq!(mac, text);
            }
        }
    }
}
