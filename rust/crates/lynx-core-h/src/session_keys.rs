//! Port of `core/SessionKeys.h`.
//!
//! Round 190cm (the 0.1.27 rollup, coordinator's decision): the Ableton-style keys must not hide FL-layout globals.
//! Three of the reference DAW's keys clash with a global shortcut of LYNX's key map (core/KeyMap.cpp):
//!   Ctrl+Shift+M  new empty MIDI clip in the clip grid (round 190bv)      × file.exportMidi
//!   Ctrl+I        insert warp markers in the audio editor (round 190cg)   × record.waitForInput
//!   Ctrl+U        quantize audio in the audio editor (round 190cg)        (free in the key map today)
//! Round 190ef adds the reference's keys for the scene, draw and map commands:
//!   Ctrl+I        Insert Scene, with the clip grid focused                × record.waitForInput
//!   Ctrl+Shift+I  Capture and Insert Scene, with the clip grid focused    (free in the key map today)
//!   Ctrl+R        Rename the selected scene / track, clip grid focused    × file.export
//!   B             Draw Mode on / off                                      × playlist.tool.brush, pianoRoll.tool.brush
//!   Ctrl+M        MIDI Map Mode on / off                                  × transport.metronome
//!   Ctrl+K        Key Map Mode on / off                                   × rack.graphEditor (Channel Rack focus)
//! Round 190ff adds the reference's Freeze Track key:
//!   Ctrl+Shift+Alt+F  Freeze / Unfreeze the selected track, clip grid focused  (free in the key map today)
//! Round 190im adds two more of the reference's keys:
//!   0             Deactivate / Activate the selected clip, clip grid focused    (free in the key map today)
//!   Ctrl+E        Split the Playlist's selected clips                           × record.stepEdit
//! Round gap190og adds the reference's Crop Clip key:
//!   Ctrl+Shift+J  Crop Clip on the selected MIDI clip, clip grid focused         (free in the key map today)
//! Round 190ug adds the reference's Create Follow Action Chain key:
//!   Ctrl+Shift+Enter  Create Follow Action Chain on the selected clips, clip grid focused
//! Round 190rs (G-30): Live's track keys, the clip grid focused. With a track's title selected Ctrl+D
//! duplicates the track and Del deletes it; Ctrl+Shift+T inserts a MIDI track and Ctrl+Alt+T a return track.
//!
//! They act as default keys only in the Clip-launch (Ableton-style) layout: there the panel's key wins, as in the
//! reference. In FL's Pattern layout and in the Simple layout the commands stay in their menus without a key, the
//! chord is not taken and falls through to the key map — "Recording waits for input" keeps Ctrl+I and "Export a MIDI
//! file" keeps Ctrl+Shift+M. The same rule as the hot-swap key Q (core/HotSwap.h keyActsInLayout). No JUCE here.

use lynx_core::layoutstyle::{self, Style};
use lynx_platform::modmap::{self, Os};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    GridNewMidiClip,
    AudioInsertWarpMarkers,
    AudioQuantize,
    GridInsertScene,
    GridCaptureInsertScene,
    GridRename, // round 190ef
    DrawMode,
    MidiMapMode,
    KeyMapMode, // round 190ef
    FreezeTrack, // round 190ff: Freeze / Unfreeze Track, the clip grid focused
    GridDeactivateClip, // round 190im (R12): 0 = Deactivate / Activate the selected clip, the clip grid focused
    SplitClips, // round 190im (R12): Ctrl+E = Split the Playlist's selected clips
    GridCropClip, // round gap190og (detail-020): Ctrl+Shift+J = Crop Clip on the selected MIDI clip
    // round 190rs (G-30): Live's track keys, the clip grid focused
    GridDuplicateTrack,
    GridDeleteTrack,
    GridInsertMidiTrack,
    GridInsertReturnTrack,
    GridFollowChain, // round 190ug (session-048): Ctrl+Shift+Enter = Create Follow Action Chain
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

pub fn default_key_acts(_c: Command, style: Style) -> bool {
    style == Style::ClipLaunch
}

/// The layout the main window shows now.
pub fn default_key_acts_current(c: Command) -> bool {
    default_key_acts(c, layoutstyle::current())
}

/// The key's text for a menu row ("\tCtrl+I"), empty where the key does not act.
pub fn menu_key(c: Command, style: Style) -> &'static str {
    menu_key_on_os(c, style, modmap::host_os())
}

/// [`menu_key`] on a given host OS (round 190uk: on a Mac ⌘M is macOS's Minimize, so MIDI Map Mode shows no key).
pub fn menu_key_on_os(c: Command, style: Style, os: Os) -> &'static str {
    if !default_key_acts(c, style) {
        return "";
    }
    match c {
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

/// [`menu_key`] in the layout the main window shows now.
pub fn menu_key_current(c: Command) -> &'static str {
    menu_key(c, layoutstyle::current())
}
